//! An ordered workspace edit. A successful resource change is a commit boundary.
//! Never apply an inverse rename or delete after a path could have been reused.
pub(super) mod review;
use super::{
    DiskEdit, PrepareWorkspaceEdit, Rope, WorkspaceTextEdit,
    extension_adapter::{ResourceEdit, WorkspaceChange},
    lsp,
};
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

pub(super) enum Work {
    Text(Vec<WorkspaceTextEdit>),
    Resource(ResourceEdit),
}

pub(super) struct Step {
    pub number: usize,
    pub work: Work,
}
impl Step {
    pub fn label(&self) -> String {
        let first = self.number;
        match &self.work {
            Work::Text(files) if files.len() > 1 => {
                crate::tr!(
                    "plan-label-edits",
                    first = first.to_string(),
                    last = (first + files.len() - 1).to_string()
                )
            }
            Work::Text(files) => crate::tr!(
                "plan-label-edit",
                first = first.to_string(),
                label = (files[0].uri.as_str()).to_string()
            ),
            Work::Resource(edit) => {
                let (kind, uri) = match edit {
                    ResourceEdit::Create { uri, .. } => ("create", uri),
                    ResourceEdit::Delete { uri, .. } => ("delete", uri),
                    ResourceEdit::Rename { uri, .. } => ("rename", uri),
                };
                format!("{kind} {first} ({})", uri.as_str())
            }
        }
    }
}

// Resolve existence against earlier operations in reverse order. A directory
// rename redirects the entire subtree. No speculative operations touch disk.
#[derive(Default)]
struct Paths(Vec<(PathBuf, Effect)>);
enum Effect {
    Created(Vec<u8>),
    Edited(String),
    Removed,
    Moved(PathBuf),
}
enum Origin<'a> {
    Disk(PathBuf),
    Data(&'a [u8]),
}
impl Paths {
    fn exists(&self, path: &Path) -> Result<bool> {
        Ok(self.origin(path)?.is_some())
    }

    fn text(&self, path: &Path, open: &[super::background::Open]) -> Result<String> {
        match self.origin(path)?.with_context(|| {
            crate::tr!(
                "plan-text-does-not-exist",
                path = path.display().to_string()
            )
        })? {
            Origin::Data(data) => Ok(std::str::from_utf8(data)?.to_owned()),
            Origin::Disk(original) => {
                let canonical = original.canonicalize()?;
                if let Some(text) = super::background::buffer_for_preflight(&canonical, open)? {
                    return Ok(text);
                }
                let meta = canonical.metadata()?;
                ensure!(
                    meta.is_file() && !meta.permissions().readonly(),
                    "Not a writable file: {}",
                    original.display()
                );
                let mut file = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(canonical)?;
                file.try_lock()?;
                let mut text = String::new();
                std::io::Read::read_to_string(&mut file, &mut text)?;
                Ok(text)
            }
        }
    }

    fn origin(&self, path: &Path) -> Result<Option<Origin<'_>>> {
        let mut path = path.to_owned();
        for (root, change) in self.0.iter().rev() {
            if let Ok(relative) = path.strip_prefix(root) {
                match change {
                    Effect::Created(data) => {
                        return Ok(relative
                            .as_os_str()
                            .is_empty()
                            .then_some(Origin::Data(data)));
                    }
                    Effect::Edited(text) => {
                        return Ok(relative
                            .as_os_str()
                            .is_empty()
                            .then_some(Origin::Data(text.as_bytes())));
                    }
                    Effect::Removed => return Ok(None),
                    Effect::Moved(old) => {
                        path = if relative.as_os_str().is_empty() {
                            old.clone()
                        } else {
                            old.join(relative)
                        }
                    }
                }
            }
        }
        match path.symlink_metadata() {
            Ok(_) => Ok(Some(Origin::Disk(path))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn check(&mut self, edit: &ResourceEdit, open: &[super::background::Open]) -> Result<()> {
        let guard = |path: &Path, moving: bool| -> Result<()> {
            if let Some(Origin::Disk(original)) = self.origin(path)? {
                super::background::check_resource_targets(&original, moving, open)?;
            }
            Ok(())
        };
        use base64::Engine;
        let local = |uri: &lsp_types::Uri| -> Result<PathBuf> {
            let path = lsp::uri_to_path(uri).context("Expected local file")?;
            ensure!(
                path.file_name().is_some(),
                "Cannot change a filesystem root"
            );
            Ok(path)
        };
        match edit {
            ResourceEdit::Create {
                uri,
                options,
                contents,
            } => {
                let path = local(uri)?;
                if !options.overwrite && self.exists(&path)? {
                    ensure!(
                        options.ignore_if_exists,
                        "{} already exists",
                        path.display()
                    );
                    return Ok(());
                }
                guard(&path, false)?;
                ensure!(
                    !matches!(self.origin(&path)?,Some(Origin::Disk(p)) if p.is_dir()),
                    "Cannot overwrite directory {}",
                    path.display()
                );
                let data = base64::engine::general_purpose::STANDARD
                    .decode(contents.as_deref().unwrap_or_default())?;
                self.0.push((path, Effect::Created(data)));
            }
            ResourceEdit::Rename {
                uri,
                new_uri,
                options,
            } => {
                let from = local(uri)?;
                let to = local(new_uri)?;
                ensure!(self.exists(&from)?, "{} does not exist", from.display());
                if from == to {
                    return Ok(());
                }
                ensure!(
                    !to.starts_with(&from),
                    "Cannot move a directory into itself"
                );
                if !options.overwrite && self.exists(&to)? {
                    ensure!(options.ignore_if_exists, "{} already exists", to.display());
                    return Ok(());
                }
                guard(&from, true)?;
                guard(&to, false)?;
                let parent = to.parent().context("Missing rename parent")?;
                ensure!(
                    matches!(self.origin(parent)?,Some(Origin::Disk(p)) if p.is_dir())
                        || self
                            .0
                            .iter()
                            .any(|(path, effect)| matches!(effect, Effect::Created(_))
                                && path.starts_with(parent)
                                && path != parent),
                    "Missing destination folder {}",
                    parent.display()
                );
                self.0.push((to, Effect::Moved(from.clone())));
                self.0.push((from, Effect::Removed));
            }
            ResourceEdit::Delete { uri, options } => {
                let path = local(uri)?;
                if !self.exists(&path)? {
                    ensure!(
                        options.ignore_if_not_exists,
                        "{} does not exist",
                        path.display()
                    );
                    return Ok(());
                }
                guard(&path, false)?;
                self.0.push((path, Effect::Removed));
            }
        }
        Ok(())
    }
}

pub(super) fn prepare(
    changes: Vec<WorkspaceChange>,
    open: &[super::background::Open],
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<Step>> {
    ensure!(!changes.is_empty(), "The language server returned no edits");
    let mut paths = Paths::default();
    let mut steps = Vec::new();
    // A single text batch already validates every target before the first write.
    // Simulate mixed plans and repeated documents in their original order.
    let mut seen = std::collections::HashSet::new();
    let simulate = changes.iter().any(|change| match change {
        WorkspaceChange::Text(file) => !seen.insert(file.uri.as_str()),
        WorkspaceChange::Resource(_) => true,
    });
    let mut originals = std::collections::HashMap::<PathBuf, (usize, lsp_types::Position)>::new();
    for (i, change) in changes.into_iter().enumerate() {
        super::background::check(cancel)?;
        let number = i + 1;
        match change {
            WorkspaceChange::Text(file) => {
                let path = lsp::uri_to_path(&file.uri).with_context(|| {
                    crate::tr!("plan-prepare-non-local-target-at-step", number = number)
                })?;
                if !matches!(
                    steps.last(),
                    Some(Step {
                        work: Work::Text(_),
                        ..
                    })
                ) {
                    steps.push(Step {
                        number,
                        work: Work::Text(Vec::new()),
                    });
                }
                let Work::Text(files) = &mut steps.last_mut().unwrap().work else {
                    unreachable!()
                };
                if simulate {
                    let mut text = paths.text(&path, open).with_context(|| {
                        crate::tr!(
                            "plan-prepare-step-failed-preflight-no-changes-applied",
                            number = number
                        )
                    })?;
                    let source = Rope::from(text.as_str());
                    let batch = file.prepare(&source).with_context(|| {
                        crate::tr!(
                            "plan-prepare-step-failed-preflight-no-changes-applied",
                            number = number
                        )
                    })?;
                    text.replace_range(batch.range, &batch.text);
                    if let Some(&(index, end)) = originals.get(&path) {
                        // Consecutive revisions of one URI publish together against the initial digest.
                        files[index].edits = vec![lsp_types::TextEdit::new(
                            lsp_types::Range::new(lsp_types::Position::new(0, 0), end),
                            text.clone(),
                        )];
                    } else {
                        originals.insert(
                            path.clone(),
                            (
                                files.len(),
                                super::extension_adapter::position_at(&source, source.len()),
                            ),
                        );
                        files.push(file);
                    }
                    paths.0.push((path, Effect::Edited(text)));
                } else {
                    files.push(file);
                }
            }
            WorkspaceChange::Resource(edit) => {
                originals.clear();
                paths.check(&edit, open).with_context(|| {
                    crate::tr!(
                        "plan-prepare-step-failed-preflight-no-changes-applied",
                        number = number
                    )
                })?;
                steps.push(Step {
                    number,
                    work: Work::Resource(edit),
                });
            }
        }
    }
    Ok(steps)
}

#[derive(Default)]
pub(super) struct Effects {
    committed: Vec<String>,
    disk: Vec<DiskEdit>,
}
impl Effects {
    pub fn text(&mut self, label: String, disk: Vec<DiskEdit>, buffers: usize) {
        if buffers > 0 {
            self.committed.push(crate::tr!(
                "plan-text-in-editor-s",
                label = label.to_string(),
                buffers = buffers
            ))
        }
        self.disk = disk;
    }
    pub fn resource(&mut self, label: String, applied: bool) {
        self.committed
            .extend(self.disk.drain(..).map(|d| d.path.display().to_string()));
        if applied {
            self.committed.push(label);
        }
    }
    pub fn failure(mut self, label: &str, error: anyhow::Error) -> anyhow::Error {
        let mut restored = 0;
        for mut edit in self.disk.drain(..).rev() {
            match edit.publish(true) {
                Ok(()) => restored += 1,
                Err(e) => self.committed.push(crate::tr!(
                    "plan-failure-rollback-skipped",
                    message = edit.path.display().to_string(),
                    e = format!("{e:#}")
                )),
            }
        }
        let remaining = if self.committed.is_empty() {
            tr_static!("edit-plan-no-effects").into()
        } else {
            self.committed.join(", ")
        };
        anyhow::anyhow!(crate::tr!(
            "edit-plan-failed",
            label = label,
            error = format!("{error:#}"),
            restored = restored,
            remaining = remaining
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn preflight_models_rename_and_rejects_late_conflicts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = |n: &str| dir.path().join(n);
        let uri = |n: &str| url::Url::from_file_path(path(n)).unwrap().to_string();
        std::fs::write(path("one"), "original")?;
        std::fs::write(path("collision"), "existing")?;
        use sha2::Digest;
        let edit = |name: &str| json!({"uri":uri(name),"digest":<[u8;32]>::from(sha2::Sha256::digest("original")),"edits":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":0}},"newText":"ok"}]});
        let rename =
            |name: &str| json!({"kind":"rename","uri":uri("one"),"newUri":uri(name),"options":{}});
        let prepare_json = |items| prepare(serde_json::from_value(items)?, &[], &false.into());
        let e = prepare_json(json!([edit("one"), rename("collision")]))
            .err()
            .unwrap();
        assert!(e.to_string().contains(&crate::tr!(
            "plan-prepare-step-failed-preflight-no-changes-applied",
            number = 2
        )));
        let delete = json!({"kind":"delete","uri":uri("two"),"options":{}});
        assert_eq!(
            prepare_json(json!([rename("two"), edit("two"), delete]))?.len(),
            3
        );
        assert!(
            prepare_json(json!([rename("two"), delete, delete]))
                .err()
                .unwrap()
                .to_string()
                .contains(&crate::tr!(
                    "plan-prepare-step-failed-preflight-no-changes-applied",
                    number = 3
                ))
        );
        assert_eq!(std::fs::read(path("one"))?, b"original");
        Ok(())
    }
    #[test]
    fn preflight_checks_ordered_text_revisions_and_subtrees() -> Result<()> {
        use sha2::Digest;
        let dir = tempfile::tempdir()?;
        let path = |name: &str| dir.path().join(name);
        let uri = |name: &str| url::Url::from_file_path(path(name)).unwrap().to_string();
        let change = |name: &str, original: &str, end: u32, new: &str| json!({"uri":uri(name),"digest":<[u8;32]>::from(sha2::Sha256::digest(original.as_bytes())),"edits":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":end}},"newText":new}]});
        let run = |items| prepare(serde_json::from_value(items)?, &[], &false.into());
        let delete = json!({"kind":"delete","uri":uri("a"),"options":{}});
        std::fs::write(path("a"), "keep")?;
        std::fs::create_dir(path("src"))?;
        std::fs::write(path("src/b"), "abc")?;
        for bad in [
            change("missing", "", 0, "x"),
            change("src/b", "stale", 1, "x"),
            change("src/b", "abc", 8, "x"),
        ] {
            assert!(run(json!([delete, bad])).is_err());
            assert_eq!(std::fs::read(path("a"))?, b"keep");
        }
        let rename = json!({"kind":"rename","uri":uri("src"),"newUri":uri("new"),"options":{}});
        let create = json!({"kind":"create","uri":uri("created"),"options":{},"contents":"YWJj"});
        let steps = run(json!([
            create,
            change("created", "abc", 1, "x"),
            rename,
            change("new/b", "abc", 1, "x"),
            change("new/b", "xbc", 2, "y")
        ]))?;
        let Work::Text(files) = &steps.last().unwrap().work else {
            panic!()
        };
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].edits[0].new_text, "yc");
        assert!(!path("created").exists() && !path("new").exists());
        assert_eq!(std::fs::read(path("src/b"))?, b"abc");
        Ok(())
    }

    #[test]
    fn rollback_preserves_intervening_edits_and_reports_partial_effects() -> Result<()> {
        use sha2::Digest;
        let dir = tempfile::tempdir()?;
        let mut files = vec![];
        for name in ["a", "b"] {
            let path = dir.path().join(name);
            std::fs::write(&path, "old")?;
            let edit = serde_json::from_value(
                json!({"uri":url::Url::from_file_path(&path).unwrap().as_str(),
                "digest":<[u8;32]>::from(sha2::Sha256::digest(b"old")),
                "edits":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":3}},"newText":"new"}]}),
            )?;
            files.push(DiskEdit::prepare(path, edit)?);
        }
        DiskEdit::commit(&mut files)?;
        use std::io::{Seek, Write};
        files[1].file.rewind()?;
        files[1].file.write_all(b"later")?;
        let mut effects = Effects::default();
        effects.resource("rename 1".into(), true);
        effects.text("edit 2".into(), files, 1);
        let message = effects
            .failure("delete 4", anyhow::anyhow!("denied"))
            .to_string();
        let details = match dotdir_i18n::locale() {
            "ru" => ["редакторов: 1", "откат пропущен", "Восстановлено файлов: 1"],
            "zh-CN" => ["1 个编辑器", "已跳过回滚", "已恢复 1 个文件"],
            _ => ["editor", "rollback skipped", "Restored 1"],
        };
        for s in ["delete 4", "rename 1"].into_iter().chain(details) {
            assert!(message.contains(s), "{message}");
        }
        assert_eq!(std::fs::read(dir.path().join("a"))?, b"old");
        assert_eq!(std::fs::read(dir.path().join("b"))?, b"later");
        Ok(())
    }
}
