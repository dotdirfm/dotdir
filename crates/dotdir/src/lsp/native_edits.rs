use super::*;
use sha2::{Digest, Sha256};
use std::time::SystemTime;

pub(super) enum Response {
    Prepare(Rope),
    Rename(Baseline),
    Actions(Baseline),
}

pub(super) struct Baseline {
    started: SystemTime,
    open: HashMap<PathBuf, (i32, Rope)>,
}

impl Baseline {
    pub(super) fn capture(documents: &HashMap<u64, TrackedDocument>) -> Self {
        Self {
            started: SystemTime::now(),
            open: documents
                .values()
                .filter_map(|doc| {
                    let path = uri_to_path(&doc.uri.parse().ok()?)?;
                    Some((
                        path.canonicalize().unwrap_or(path),
                        (doc.revision, doc.text.clone()),
                    ))
                })
                .collect(),
        }
    }

    // Use the request's unsaved text. The shared edit pipeline checks this digest
    // again against every editor and disk target before committing any writes.
    fn digest(&self, uri: &lsp_types::Uri, version: Option<i32>) -> Result<[u8; 32]> {
        let path = uri_to_path(uri)
            .context("Workspace edit requires local files")?
            .canonicalize()?;
        let mut hash = Sha256::new();
        if let Some((revision, text)) = self.open.get(&path) {
            ensure!(
                version.is_none_or(|v| v == *revision),
                "Workspace edit refers to an outdated document"
            );
            for chunk in text.chunks() {
                hash.update(chunk.as_bytes());
            }
        } else {
            ensure!(
                version.is_none(),
                "Workspace edit refers to an unknown document version"
            );
            let bytes = std::fs::read(&path)?;
            ensure!(
                std::fs::metadata(&path)?.modified()? <= self.started,
                "{} changed during workspace edit",
                path.display()
            );
            hash.update(bytes);
        }
        Ok(hash.finalize().into())
    }

    pub(super) fn edits(&self, value: Value) -> Result<Value> {
        use lsp_types::{DocumentChanges, OneOf, WorkspaceEdit};
        // Untagged TextEdit can otherwise deserialize an annotated edit
        // while silently discarding its annotationId.
        if value.get("changeAnnotations").is_some_and(|v| !v.is_null())
            || value
                .get("documentChanges")
                .and_then(Value::as_array)
                .is_some_and(|items| {
                    items.iter().any(|item| {
                        item.get("annotationId").is_some()
                            || item
                                .get("edits")
                                .and_then(Value::as_array)
                                .is_some_and(|edits| {
                                    edits.iter().any(|e| e.get("annotationId").is_some())
                                })
                    })
                })
        {
            bail!("{}", tr_static!("review-annotations"));
        }
        let edit: WorkspaceEdit = serde_json::from_value(value)?;
        let mut files = Vec::new();
        let mut add =
            |uri: lsp_types::Uri, version, edits: Vec<lsp_types::TextEdit>| -> Result<()> {
                if !edits.is_empty() {
                    let digest = self.digest(&uri, version)?;
                    files.push(json!({"uri":uri,"digest":digest,"edits":edits}));
                }
                Ok(())
            };
        match (edit.changes, edit.document_changes) {
            (Some(changes), None) => {
                for (uri, edits) in changes {
                    add(uri, None, edits)?;
                }
            }
            (None, Some(DocumentChanges::Edits(changes))) => {
                for change in changes {
                    let edits = change
                        .edits
                        .into_iter()
                        .map(|edit| match edit {
                            OneOf::Left(text) => Ok(text),
                            OneOf::Right(_) => bail!("Annotated edits require review"),
                        })
                        .collect::<Result<Vec<_>>>()?;
                    add(
                        change.text_document.uri,
                        change.text_document.version,
                        edits,
                    )?;
                }
            }
            _ => bail!("Expected a text-only workspace edit"),
        }

        Ok(Value::Array(files))
    }
}

impl Response {
    pub(super) fn convert(self, value: Value) -> Result<Value> {
        use lsp_types::PrepareRenameResponse as Prepare;
        if !matches!(self, Self::Actions(_)) {
            ensure!(!value.is_null(), "This symbol cannot be renamed");
        }
        match self {
            Self::Actions(base) => {
                let mut actions = Vec::new();
                for mut action in
                    serde_json::from_value::<Option<Vec<Value>>>(value)?.unwrap_or_default()
                {
                    // The editor must apply the checked edits once, through the owning session.
                    // Skip disabled actions and actions requiring additional commands.
                    if !action["disabled"].is_null() || !action["command"].is_null() {
                        continue;
                    }
                    let Some(edit) = action
                        .as_object_mut()
                        .and_then(|a| a.remove("edit"))
                        .filter(|e| !e.is_null())
                    else {
                        continue;
                    };
                    let files = base.edits(edit)?;
                    if files.as_array().is_some_and(Vec::is_empty) {
                        continue;
                    }
                    action["data"] = files;
                    actions.push(action);
                }
                Ok(Value::Array(actions))
            }
            Self::Rename(base) => {
                let files = base.edits(value)?;
                ensure!(
                    !files.as_array().is_some_and(Vec::is_empty),
                    "No rename edits returned"
                );
                Ok(files)
            }
            Self::Prepare(text) => match serde_json::from_value(value)? {
                Prepare::RangeWithPlaceholder { placeholder, .. } => Ok(json!(placeholder)),
                Prepare::DefaultBehavior {
                    default_behavior: true,
                } => Ok(Value::Null),
                Prepare::DefaultBehavior { .. } => bail!("This symbol cannot be renamed"),
                Prepare::Range(range) => {
                    let start = extension_adapter::offset_at(&text, range.start)
                        .context("Invalid rename start")?;
                    let end = extension_adapter::offset_at(&text, range.end)
                        .context("Invalid rename end")?;
                    ensure!(start <= end, "Invalid rename range");
                    Ok(json!(text.slice(start..end).to_string()))
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension_adapter::PrepareWorkspaceEdit;
    #[test]
    fn native_actions_hide_disabled_empty_and_command_dependent_edits() {
        let base = Baseline::capture(&HashMap::new());
        let actions = Response::Actions(base)
            .convert(json!([
                {"title":"disabled","disabled":{"reason":"unavailable"},"edit":{}},
                {"title":"command","command":"run"},
                {"title":"partial","command":{"title":"follow up","command":"run"},"edit":{}},
                {"title":"empty","edit":{"changes":{}}},
                {"title":"unresolved","data":42}
            ]))
            .unwrap();
        assert_eq!(actions, json!([]));
        assert!(kind_matches("source.sortImports.ts", "source.sortImports"));
        assert!(!kind_matches(
            "source.sortImportsExtra",
            "source.sortImports"
        ));
    }

    #[test]
    fn prepare_handles_utf16_and_refusal() {
        let prepare = || Response::Prepare(Rope::from("😀 name"));
        assert_eq!(
            prepare()
                .convert(json!({"start":{"line":0,"character":3},"end":{"line":0,"character":7}}))
                .unwrap(),
            "name"
        );
        assert!(prepare().convert(Value::Null).is_err());
    }
    #[test]
    fn closed_edits_reject_changed_files_and_virtual_targets() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let uri = file_uri(tmp.path()).unwrap().parse().unwrap();
        let base = Baseline {
            started: SystemTime::UNIX_EPOCH,
            open: HashMap::new(),
        };
        assert_eq!(
            base.edits(json!({"documentChanges":[{"edits":[{"annotationId":"linked"}]}]}))
                .unwrap_err()
                .to_string(),
            tr_static!("review-annotations")
        );
        assert!(
            base.digest(&uri, None)
                .unwrap_err()
                .to_string()
                .contains("changed during workspace edit")
        );
        assert!(
            base.digest(&"bundled:///libs/lib.es5.d.ts".parse().unwrap(), None)
                .is_err()
        );
    }

    #[test]
    fn versioned_edits_use_unsaved_text_and_reject_stale_versions() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let path = tmp.path().canonicalize().unwrap();
        let uri = file_uri(&path).unwrap();
        let base = Baseline {
            started: SystemTime::now(),
            open: HashMap::from([(path, (4, Rope::from("draft")))]),
        };
        let edit = |version| json!({"documentChanges":[{"textDocument":{"uri":uri,"version":version},"edits":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":5}},"newText":"next"}]}]});
        assert!(base.edits(edit(3)).is_err());
        let files: Vec<extension_adapter::WorkspaceTextEdit> =
            serde_json::from_value(base.edits(edit(4)).unwrap()).unwrap();
        assert!(files[0].prepare(&Rope::from("draft")).is_ok());
        assert!(files[0].prepare(&Rope::from("changed")).is_err());
        assert!(
            base.edits(json!({"documentChanges":[{"kind":"delete","uri":uri}]}))
                .is_err()
        );
    }
}
