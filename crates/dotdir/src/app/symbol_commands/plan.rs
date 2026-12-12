//! An ordered workspace edit. A successful resource change is a commit boundary.
//! Never apply an inverse rename or delete after a path could have been reused.
use super::{
    DiskEdit, WorkspaceTextEdit,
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
                format!("edits {first}–{}", first + files.len() - 1)
            }
            Work::Text(files) => format!("edit {first} ({})", files[0].uri.as_str()),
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
    Created,
    Removed,
    Moved(PathBuf),
}
impl Paths {
    fn exists(&self, path: &Path) -> Result<bool> {
        let mut path = path.to_owned();
        for (root, change) in self.0.iter().rev() {
            if let Ok(relative) = path.strip_prefix(root) {
                match change {
                    Effect::Created => return Ok(relative.as_os_str().is_empty()),
                    Effect::Removed => return Ok(false),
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
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
    fn check(&mut self, edit: &ResourceEdit) -> Result<()> {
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
                if let Some(data) = contents {
                    base64::engine::general_purpose::STANDARD.decode(data)?;
                }
                self.0.push((path, Effect::Created));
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
                self.0.push((path, Effect::Removed));
            }
        }
        Ok(())
    }
}

pub(super) fn prepare(changes: Vec<WorkspaceChange>) -> Result<Vec<Step>> {
    ensure!(!changes.is_empty(), "The language server returned no edits");
    let mut paths = Paths::default();
    let mut steps = Vec::new();
    for (i, change) in changes.into_iter().enumerate() {
        let number = i + 1;
        match change {
            WorkspaceChange::Text(file) => {
                ensure!(
                    lsp::uri_to_path(&file.uri).is_some(),
                    "Non-local target at step {number}"
                );
                if let Some(Step {
                    work: Work::Text(files),
                    ..
                }) = steps.last_mut()
                {
                    files.push(file);
                } else {
                    steps.push(Step {
                        number,
                        work: Work::Text(vec![file]),
                    });
                }
            }
            WorkspaceChange::Resource(edit) => {
                paths.check(&edit).with_context(|| {
                    format!("Step {number} failed preflight. No changes applied")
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
            self.committed
                .push(format!("{label} in {buffers} editor(s)"))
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
                Err(e) => self
                    .committed
                    .push(format!("{} (rollback skipped: {e:#})", edit.path.display())),
            }
        }
        let remaining = if self.committed.is_empty() {
            "none".into()
        } else {
            self.committed.join(", ")
        };
        anyhow::anyhow!(
            "Failed at {label}: {error:#}. Restored {restored} file(s). Prior effects remaining: {remaining}"
        )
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
        let edit = |name: &str| json!({"uri":uri(name),"digest":vec![0;32],"edits":[]});
        let rename =
            |name: &str| json!({"kind":"rename","uri":uri("one"),"newUri":uri(name),"options":{}});
        let prepare_json = |items| prepare(serde_json::from_value(items)?);
        let e = prepare_json(json!([edit("one"), rename("collision")]))
            .err()
            .unwrap();
        assert!(e.to_string().contains("Step 2"));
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
                .contains("Step 3")
        );
        assert_eq!(std::fs::read(path("one"))?, b"original");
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
        for s in [
            "delete 4",
            "rename 1",
            "editor",
            "rollback skipped",
            "Restored 1",
        ] {
            assert!(message.contains(s), "{message}");
        }
        assert_eq!(std::fs::read(dir.path().join("a"))?, b"old");
        assert_eq!(std::fs::read(dir.path().join("b"))?, b"later");
        Ok(())
    }
}
