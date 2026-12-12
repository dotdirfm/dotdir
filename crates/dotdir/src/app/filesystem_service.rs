//! Desktop adapter for the neutral workspace filesystem service.
//!
//! Local files stay inside the canonical command workspace and writes require
//! a trusted workspace. Provider URIs use the same mounted filesystem service
//! as the VS Code adapter and remain subject to its availability and writable
//! checks.

use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use dotdir_extension_api::services::Request;
use dotdir_extension_api::services::filesystem::{
    self, DIRECTORY, DirectoryEntry, FILE, MAX_TEXT_LIMIT, Metadata, SYMLINK,
};
use dotdir_storage::local;
use serde_json::{Value, json};
use std::{
    io::Read as _,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub(super) struct Files {
    filesystems: crate::filesystems::Filesystems,
    root: Option<PathBuf>,
    trusted: bool,
}

impl Files {
    pub(super) fn new(
        filesystems: crate::filesystems::Filesystems,
        root: Option<PathBuf>,
        trusted: bool,
    ) -> Self {
        Self {
            filesystems,
            root: root.and_then(|root| root.canonicalize().ok()),
            trusted,
        }
    }

    fn local_path(&self, uri: &str) -> Result<Option<PathBuf>, String> {
        self.resolve_path(uri, true)
    }

    // Deletes and transfers operate on the directory entry, not a link's referent.
    fn local_entry(&self, uri: &str) -> Result<Option<PathBuf>, String> {
        self.resolve_path(uri, false)
    }

    fn resolve_path(&self, uri: &str, follow_leaf: bool) -> Result<Option<PathBuf>, String> {
        let url = url::Url::parse(uri).map_err(|_| "Invalid file URI".to_owned())?;
        if url.scheme() != "file" {
            return Ok(None);
        }
        let root = self
            .root
            .as_deref()
            .ok_or_else(|| "No workspace folder is active".to_owned())?;
        let path = url
            .to_file_path()
            .map_err(|_| "Invalid local file URI".to_owned())?;
        if follow_leaf {
            return resolve_inside(root, &path).map(Some);
        }
        let name = path.file_name().ok_or("Expected a workspace entry")?;
        let parent = resolve_inside(root, path.parent().ok_or("Expected a parent")?)?;
        Ok(Some(parent.join(name)))
    }

    fn provider_call(&self, uri: &str, method: &str, extra: Value) -> Result<Value, String> {
        let mut params = extra;
        params["uri"] = json!(uri);
        params["method"] = json!(method);
        self.filesystems
            .workspace_fs(&params)
            .map_err(|error| format!("{error:#}"))
    }

    fn provider_read(&self, uri: &str, limit: usize) -> Result<Vec<u8>, String> {
        let data = self.provider_call(uri, "readFile", json!({}))?;
        let data = STANDARD
            .decode(data.as_str().ok_or("Invalid provider file contents")?)
            .map_err(|_| "Invalid provider file contents".to_owned())?;
        if data.len() > limit {
            return Err(format!("File exceeds the {limit}-byte read limit"));
        }
        Ok(data)
    }
}

impl filesystem::Service for Files {
    fn read_text(&mut self, uri: &str, limit: usize) -> Result<String, String> {
        String::from_utf8(self.read_file(uri, limit)?)
            .map_err(|_| "File is not valid UTF-8".to_owned())
    }

    fn read_file(&mut self, uri: &str, limit: usize) -> Result<Vec<u8>, String> {
        match self.local_path(uri)? {
            Some(path) => read_local(&path, limit),
            None => self.provider_read(uri, limit),
        }
    }

    fn write_text(&mut self, uri: &str, text: &str) -> Result<(), String> {
        self.write_file(uri, text.as_bytes())
    }

    fn write_file(&mut self, uri: &str, data: &[u8]) -> Result<(), String> {
        self.writable()?;
        if data.len() > MAX_TEXT_LIMIT as usize {
            return Err(format!("File write exceeds {MAX_TEXT_LIMIT} bytes"));
        }
        match self.local_path(uri)? {
            Some(path) => local::write(&path, data).map_err(io_error),
            None => {
                self.provider_call(uri, "writeFile", json!({"data": STANDARD.encode(data)}))?;
                Ok(())
            }
        }
    }

    fn stat(&mut self, uri: &str) -> Result<Metadata, String> {
        match self.local_path(uri)? {
            Some(path) => {
                let metadata = std::fs::metadata(&path).map_err(io_error)?;
                let kind = if metadata.is_dir() {
                    DIRECTORY
                } else if metadata.is_file() {
                    FILE
                } else {
                    0
                };
                Ok(Metadata {
                    kind,
                    size: metadata.len(),
                    ctime: millis(metadata.created()),
                    mtime: millis(metadata.modified()),
                })
            }
            None => {
                let value = self.provider_call(uri, "stat", json!({}))?;
                serde_json::from_value(value).map_err(|error| error.to_string())
            }
        }
    }

    fn read_directory(&mut self, uri: &str) -> Result<Vec<DirectoryEntry>, String> {
        match self.local_path(uri)? {
            Some(path) => {
                let mut entries = std::fs::read_dir(path)
                    .map_err(io_error)?
                    .map(|entry| {
                        let entry = entry.map_err(io_error)?;
                        let kind = entry.file_type().map_err(io_error).map(|kind| {
                            if kind.is_symlink() {
                                SYMLINK
                            } else if kind.is_dir() {
                                DIRECTORY
                            } else if kind.is_file() {
                                FILE
                            } else {
                                0
                            }
                        });
                        Ok((entry.file_name().to_string_lossy().into_owned(), kind?))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                Ok(entries)
            }
            None => {
                let value = self.provider_call(uri, "readDirectory", json!({}))?;
                serde_json::from_value(value).map_err(|error| error.to_string())
            }
        }
    }

    fn create_directory(&mut self, uri: &str) -> Result<(), String> {
        self.writable()?;
        match self.local_path(uri)? {
            Some(path) => std::fs::create_dir_all(path).map_err(io_error),
            None => {
                self.provider_call(uri, "createDirectory", json!({}))?;
                Ok(())
            }
        }
    }

    fn delete(&mut self, uri: &str, recursive: bool) -> Result<(), String> {
        self.writable()?;
        match self.local_entry(uri)? {
            Some(path) => remove_path(&path, recursive),
            None => {
                self.provider_call(uri, "delete", json!({"options":{"recursive":recursive}}))?;
                Ok(())
            }
        }
    }

    fn rename(&mut self, source: &str, target: &str, overwrite: bool) -> Result<(), String> {
        self.writable()?;
        match self.transfer_paths(source, target)? {
            (Some(source), Some(target)) => {
                local::rename(&source, &target, overwrite).map_err(io_error)
            }
            (None, None) => {
                self.provider_call(
                    source,
                    "rename",
                    json!({"target":target,"options":{"overwrite":overwrite}}),
                )?;
                Ok(())
            }
            _ => Err("Cannot transfer between local and provider files".into()),
        }
    }

    fn copy(&mut self, source: &str, target: &str, overwrite: bool) -> Result<(), String> {
        self.writable()?;
        match self.transfer_paths(source, target)? {
            (Some(source), Some(target)) => {
                local::copy(&source, &target, overwrite).map_err(io_error)
            }
            (None, None) => {
                self.provider_call(
                    source,
                    "copy",
                    json!({"target":target,"options":{"overwrite":overwrite}}),
                )?;
                Ok(())
            }
            _ => Err("Cannot transfer between local and provider files".into()),
        }
    }
}

impl Files {
    fn writable(&self) -> Result<(), String> {
        if self.trusted {
            Ok(())
        } else {
            Err("Workspace is not trusted".into())
        }
    }

    fn transfer_paths(
        &self,
        source: &str,
        target: &str,
    ) -> Result<(Option<PathBuf>, Option<PathBuf>), String> {
        let source = self.local_entry(source)?;
        let target = self.local_entry(target)?;
        if source.is_some() == target.is_some() {
            Ok((source, target))
        } else {
            Err("Cannot transfer between local and provider files".into())
        }
    }
}

fn read_local(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let mut file = std::fs::File::open(path).map_err(io_error)?;
    let mut data = Vec::new();
    file.by_ref()
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(io_error)?;
    if data.len() > limit {
        return Err(format!("File exceeds the {limit}-byte read limit"));
    }
    Ok(data)
}

fn remove_path(path: &Path, recursive: bool) -> Result<(), String> {
    let metadata = std::fs::symlink_metadata(path).map_err(io_error)?;
    if metadata.is_dir() {
        if recursive {
            std::fs::remove_dir_all(path).map_err(io_error)
        } else {
            std::fs::remove_dir(path).map_err(io_error)
        }
    } else {
        std::fs::remove_file(path).map_err(io_error)
    }
}

fn resolve_inside(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let mut missing = Vec::new();
    let mut current = path;
    let mut resolved = loop {
        match current.canonicalize() {
            Ok(canonical) => break canonical,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // A dangling symlink is an entry, not a missing path component.
                match current.symlink_metadata() {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    _ => return Err(io_error(error)),
                }
            }
            Err(error) => return Err(io_error(error)),
        }
        let name = current
            .file_name()
            .ok_or_else(|| "Invalid file path".to_owned())?;
        missing.push(name.to_os_string());
        current = current
            .parent()
            .ok_or_else(|| "Invalid file path".to_owned())?;
    };
    for part in missing.iter().rev() {
        resolved.push(part);
    }
    if resolved.starts_with(root) {
        Ok(resolved)
    } else {
        Err("Path is outside the workspace".into())
    }
}

fn millis(time: std::io::Result<std::time::SystemTime>) -> i64 {
    time.ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn io_error(error: std::io::Error) -> String {
    error.to_string()
}

impl DotDir {
    pub(super) fn quickjs_filesystem_request(
        &mut self,
        peer: crate::extension_window::Peer,
        id: u64,
        request: Request,
        cx: &mut Context<Self>,
    ) {
        let filesystems = self.filesystems.clone().without_password_prompts();
        let root = self.vscode_host.workspace().map(Path::to_owned);
        let trusted = self.vscode_host.trusted;
        let task = cx.background_executor().spawn(async move {
            let mut files = Files::new(filesystems, root, trusted);
            filesystem::dispatch(&mut files, &request)
        });
        cx.spawn(async move |_, _| {
            let reply = crate::extension_window::Reply { peer, id };
            match task.await {
                Some(Ok(value)) => reply.send(value),
                Some(Err(error)) => reply.error(error),
                None => reply.error("Unsupported filesystem request"),
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension_logs::ExtensionLogs;
    use dotdir_extension_api::services::filesystem::{DEFAULT_TEXT_LIMIT, Service as _};

    fn service(root: &Path, trusted: bool) -> Files {
        Files::new(
            crate::filesystems::Filesystems::new(ExtensionLogs::default()),
            Some(root.to_owned()),
            trusted,
        )
    }

    fn uri(path: &Path) -> String {
        url::Url::from_file_path(path).unwrap().to_string()
    }

    #[::core::prelude::v1::test]
    fn reads_writes_and_lists_text_inside_the_workspace() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("nested/a.txt");
        std::fs::create_dir(root.join("nested")).unwrap();
        std::fs::write(&path, "hello").unwrap();
        let mut files = service(&root, true);

        assert_eq!(files.read_text(&uri(&path), 16).unwrap(), "hello");
        files.write_text(&uri(&path), "next").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "next");

        let metadata = files.stat(&uri(&path)).unwrap();
        assert_eq!(metadata.kind, FILE);
        assert_eq!(metadata.size, 4);
        let entries = files.read_directory(&uri(&root)).unwrap();
        assert_eq!(entries, [("nested".into(), DIRECTORY)]);

        let binary = root.join("data.bin");
        files.write_file(&uri(&binary), &[0, 255, 1]).unwrap();
        assert_eq!(std::fs::read(&binary).unwrap(), [0, 255, 1]);
        assert_eq!(files.read_file(&uri(&binary), 3).unwrap(), [0, 255, 1]);
        assert!(files.read_file(&uri(&binary), 2).is_err());
    }

    #[::core::prelude::v1::test]
    fn rejects_paths_outside_the_workspace_and_untrusted_writes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let outside = outside.path().canonicalize().unwrap();
        let outside_file = outside.join("a.txt");
        std::fs::write(&outside_file, "outside").unwrap();

        let mut files = service(&root, true);
        assert!(
            files
                .read_text(&uri(&outside_file), DEFAULT_TEXT_LIMIT as usize)
                .unwrap_err()
                .contains("outside the workspace")
        );
        assert!(
            files
                .write_text(&uri(&root.join("../outside.txt")), "x")
                .unwrap_err()
                .contains("outside the workspace")
        );

        let mut untrusted = service(&root, false);
        assert!(
            untrusted
                .write_text(&uri(&root.join("a.txt")), "x")
                .unwrap_err()
                .contains("not trusted")
        );
    }

    #[::core::prelude::v1::test]
    fn enforces_text_limits_and_utf8() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("a.txt");
        std::fs::write(&path, "0123456789").unwrap();
        let mut files = service(&root, true);
        assert!(
            files
                .read_text(&uri(&path), 4)
                .unwrap_err()
                .contains("read limit")
        );
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(
            files
                .read_text(&uri(&path), 16)
                .unwrap_err()
                .contains("UTF-8")
        );
    }
    #[::core::prelude::v1::test]
    fn failed_overwrite_rename_preserves_destination() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let target = root.join("original");
        std::fs::write(&target, b"keep").unwrap();
        let mut files = service(&root, true);
        assert!(
            files
                .rename(&uri(&root.join("missing")), &uri(&target), true)
                .is_err()
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
    }

    #[cfg(unix)]
    #[::core::prelude::v1::test]
    fn entry_operations_preserve_link_targets_and_reject_dangling_writes() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let old = root.join("original");
        let link = root.join("link");
        let source = root.join("source");
        std::fs::write(&old, b"keep").unwrap();
        std::fs::write(&source, b"new").unwrap();
        let mut files = service(&root, true);
        symlink(&old, &link).unwrap();
        files.delete(&uri(&link), false).unwrap();
        assert_eq!(std::fs::read(&old).unwrap(), b"keep");
        symlink(&old, &link).unwrap();
        files.copy(&uri(&source), &uri(&link), true).unwrap();
        assert_eq!(std::fs::read(&old).unwrap(), b"keep");
        assert_eq!(std::fs::read(&link).unwrap(), b"new");
        let missing = root.join("missing");
        let dangling = root.join("dangling");
        symlink(&missing, &dangling).unwrap();
        assert!(files.write_text(&uri(&dangling), "data").is_err());
        assert!(!missing.exists());
        assert!(files.delete(&uri(&root), true).is_err());
    }

    #[cfg(unix)]
    #[::core::prelude::v1::test]
    fn failed_recursive_copy_preserves_both_trees() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let source = root.join("source");
        let target = root.join("target");
        std::fs::create_dir_all(source.join("nested")).unwrap();
        std::fs::write(source.join("file"), b"incoming").unwrap();
        std::os::unix::fs::symlink("../file", source.join("nested/link")).unwrap();
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("old"), b"keep").unwrap();
        let mut files = service(&root, true);
        assert!(files.copy(&uri(&source), &uri(&target), true).is_err());
        assert_eq!(std::fs::read(target.join("old")).unwrap(), b"keep");
        assert_eq!(
            std::fs::read(source.join("nested/link")).unwrap(),
            b"incoming"
        );
        assert_eq!(std::fs::read_dir(root).unwrap().count(), 2);
    }

    #[::core::prelude::v1::test]
    fn creates_copies_moves_and_deletes_inside_the_workspace() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let source = root.join("a.txt");
        std::fs::write(&source, "a").unwrap();
        let nested = root.join("nested");
        let mut files = service(&root, true);

        files.create_directory(&uri(&nested)).unwrap();
        assert!(nested.is_dir());
        let copied = nested.join("b.txt");
        files.copy(&uri(&source), &uri(&copied), false).unwrap();
        assert_eq!(std::fs::read_to_string(&copied).unwrap(), "a");
        assert!(
            files
                .copy(&uri(&source), &uri(&copied), false)
                .unwrap_err()
                .contains("already exists")
        );
        files.copy(&uri(&source), &uri(&copied), true).unwrap();

        let renamed = nested.join("c.txt");
        files.rename(&uri(&copied), &uri(&renamed), false).unwrap();
        assert!(!copied.exists());
        std::fs::write(&copied, "collision").unwrap();
        assert!(
            files
                .rename(&uri(&renamed), &uri(&copied), false)
                .unwrap_err()
                .contains("exists")
        );
        files.rename(&uri(&renamed), &uri(&copied), true).unwrap();
        assert_eq!(std::fs::read_to_string(&copied).unwrap(), "a");
        assert!(!renamed.exists());

        files.delete(&uri(&copied), false).unwrap();
        assert!(!copied.exists());
        files.delete(&uri(&nested), false).unwrap();
        assert!(!nested.exists());

        let tree = root.join("tree/child");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join("leaf.txt"), "leaf").unwrap();
        assert!(files.delete(&uri(&root.join("tree")), false).is_err());
        files.delete(&uri(&root.join("tree")), true).unwrap();
        assert!(!root.join("tree").exists());

        let outside = tempfile::tempdir().unwrap();
        let outside = outside.path().canonicalize().unwrap();
        assert!(
            files
                .copy(&uri(&source), &uri(&outside.join("a.txt")), true)
                .unwrap_err()
                .contains("outside the workspace")
        );

        let mut untrusted = service(&root, false);
        assert!(untrusted.create_directory(&uri(&root.join("x"))).is_err());
        assert!(untrusted.delete(&uri(&source), false).is_err());
        assert!(
            files
                .rename(&uri(&source), "fixture://bucket/a.txt", true)
                .unwrap_err()
                .contains("between local and provider")
        );
    }
}
