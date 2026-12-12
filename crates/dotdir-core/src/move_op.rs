/// Move/Rename engine.
///
/// Same-filesystem moves use `fs::rename()` (atomic, instant).
/// Cross-filesystem moves fall back to copy + delete, reusing the copy engine
/// for progress reporting and platform fast paths.
use crate::copy::{
    self, CancelToken, ConflictPolicy, ConflictResolution, CopyEvent, CopyOptions, CopyProgress,
};
use crate::error::FsError;
use crate::replacement::Expected;
use log::debug;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

// ── Types ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveOptions {
    #[serde(default)]
    pub conflict_policy: ConflictPolicy,
}

impl Default for MoveOptions {
    fn default() -> Self {
        Self {
            conflict_policy: ConflictPolicy::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct MoveResult {
    pub first_destination: Option<PathBuf>,
    pub files_moved: u32,
    pub bytes_moved: u64,
}

// ── Cross-device detection ──────────────────────────────────────────

fn is_cross_device_error(e: &std::io::Error) -> bool {
    #[cfg(unix)]
    {
        e.raw_os_error() == Some(libc::EXDEV)
    }
    #[cfg(windows)]
    {
        e.raw_os_error() == Some(17) // ERROR_NOT_SAME_DEVICE
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = e;
        false
    }
}

// ── Rename (in-place) ───────────────────────────────────────────────

/// Rename a file or directory within the same parent directory.
pub fn rename_item(source: &Path, new_name: &str) -> Result<PathBuf, FsError> {
    let parent = source.parent().ok_or(FsError::InvalidInput)?;
    let dest = parent.join(new_name);
    crate::rename::rename_no_replace(source, &dest).map_err(FsError::from_io)?;
    Ok(dest)
}

// ── Move tree ───────────────────────────────────────────────────────

/// Move one or more source paths into dest_dir.
///
/// Tries `fs::rename()` first. Falls back to copy + delete for cross-device moves.
pub fn move_tree(
    sources: &[PathBuf],
    dest_dir: &PathBuf,
    options: &MoveOptions,
    token: &CancelToken,
    on_progress: &dyn Fn(CopyEvent),
    on_conflict: &dyn Fn(&Path, &Path) -> ConflictResolution,
) -> Result<MoveResult, FsError> {
    move_to(
        sources,
        dest_dir,
        None,
        &CopyOptions {
            conflict_policy: options.conflict_policy,
            copy_xattrs: true,
            ask_read_only: false,
            ..Default::default()
        },
        token,
        on_progress,
        on_conflict,
    )
}

pub fn move_to(
    sources: &[PathBuf],
    dest_dir: &Path,
    target_name: Option<&std::ffi::OsStr>,
    options: &CopyOptions,
    token: &CancelToken,
    on_progress: &dyn Fn(CopyEvent),
    on_conflict: &dyn Fn(&Path, &Path) -> ConflictResolution,
) -> Result<MoveResult, FsError> {
    // Self-move detection
    if target_name
        .is_some_and(|name| sources.len() != 1 || Path::new(name).file_name() != Some(name))
    {
        return Err(FsError::InvalidInput);
    }
    let canonical_dest = copy::destination_path(dest_dir)?;
    for source in sources {
        let canonical_src = source.canonicalize().unwrap_or_else(|_| source.clone());
        if canonical_src.is_dir() && canonical_dest.starts_with(&canonical_src) {
            return Err(FsError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "Cannot move '{}' into itself ('{}')",
                    source.display(),
                    dest_dir.display()
                ),
            )));
        }
    }

    if token.is_cancelled() {
        return Err(FsError::Io(std::io::Error::from(
            std::io::ErrorKind::Interrupted,
        )));
    }
    fs::create_dir_all(dest_dir).map_err(FsError::from_io)?;
    let counts: Vec<_> = sources
        .iter()
        .map(|p| copy::pre_walk(std::slice::from_ref(p)))
        .collect();
    let pre = copy::PreWalkResult {
        total_files: counts.iter().map(|c| c.total_files).sum(),
        total_bytes: counts.iter().map(|c| c.total_bytes).sum(),
    };
    debug!(
        "[move] starting: {} files, {} bytes",
        pre.total_files, pre.total_bytes
    );

    let bytes_moved = Cell::new(0u64);
    let files_done = Cell::new(0u32);
    let mut override_all: Option<ConflictResolution> = None;

    let mut read_only_override = None;

    let mut first_destination = None;
    for (source, count) in sources.iter().zip(counts) {
        if token.is_cancelled() {
            break;
        }
        let source_name = source
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();

        let meta = fs::symlink_metadata(source).map_err(FsError::from_io)?;
        let dest_path = dest_dir.join(
            target_name
                .or(source.file_name())
                .ok_or(FsError::InvalidInput)?,
        );

        if same_file::is_same_file(source, &dest_path).unwrap_or(false) || source == &dest_path {
            return Err(FsError::InvalidInput);
        }

        let before_conflict = copy::existing(&dest_path)?;
        // Defer traversal errors until overwrite is chosen. Skipping and
        // choosing another name must still work for unreadable directories.
        let observed = if matches!(
            options.conflict_policy,
            ConflictPolicy::Skip | ConflictPolicy::Rename
        ) {
            Ok(DestinationTree::default())
        } else {
            DestinationTree::observe(&dest_path, before_conflict.as_ref(), || {
                token.is_cancelled()
            })
        };
        // Handle conflict
        let read_only = options.ask_read_only
            && matches!(
                options.conflict_policy,
                ConflictPolicy::Ask | ConflictPolicy::Overwrite | ConflictPolicy::OnlyNewer
            )
            && fs::symlink_metadata(&dest_path).is_ok_and(|dest| {
                !dest.is_symlink()
                    && dest.permissions().readonly()
                    && (options.conflict_policy != ConflictPolicy::OnlyNewer
                        || copy::mtime_ms(&meta) > copy::mtime_ms(&dest))
            });
        let ask = CopyOptions {
            conflict_policy: ConflictPolicy::Ask,
            ..options.clone()
        };
        let actual_dest = copy::handle_conflict(
            source,
            &dest_path,
            if read_only { &ask } else { options },
            on_conflict,
            if read_only {
                &mut read_only_override
            } else {
                &mut override_all
            },
            token,
        )?;
        let actual_dest = match actual_dest {
            Some(d) => d,
            None => continue, // skipped
        };

        let (expected, tree) = if actual_dest == dest_path {
            (before_conflict, observed?)
        } else {
            // A conflict rename only authorizes a new sibling name.
            if actual_dest.parent() != dest_path.parent() || actual_dest.file_name().is_none() {
                return Err(FsError::InvalidInput);
            }
            (None, DestinationTree::default())
        };
        on_progress(CopyEvent::PreparingMove {
            source: source.clone(),
            destination: actual_dest.clone(),
        });
        if token.is_cancelled() {
            break;
        }

        on_progress(CopyEvent::Progress(CopyProgress {
            bytes_copied: bytes_moved.get(),
            bytes_total: pre.total_bytes,
            files_done: files_done.get(),
            files_total: pre.total_files,
            current_file: source_name.clone(),
        }));

        if token.is_cancelled() {
            break;
        }
        let approval = Expected::from(expected.as_ref());
        let current_destination = approval.check(&actual_dest).map_err(FsError::from_io)?;
        if let Some(dest_meta) = current_destination {
            if dest_meta.is_dir() {
                let source_parent = source
                    .parent()
                    .ok_or(FsError::InvalidInput)?
                    .canonicalize()
                    .map_err(FsError::from_io)?;
                if source_parent.starts_with(actual_dest.canonicalize().map_err(FsError::from_io)?)
                {
                    return Err(FsError::InvalidInput);
                }
            }
        }

        tree.validate(&actual_dest)?;
        // The conflict dialog and rename listeners can both run arbitrary
        // work. The original source path may now name a different entry.
        CopiedSources::check(source, &meta).map_err(FsError::from_io)?;
        let result = tree.rename_entry(source, &actual_dest, &meta, approval);
        match result {
            Ok(()) => {
                bytes_moved.set(bytes_moved.get() + count.total_bytes);
                files_done.set(files_done.get() + count.total_files);
                on_progress(CopyEvent::Moved {
                    source: source.clone(),
                    destination: actual_dest.clone(),
                });
                first_destination.get_or_insert(actual_dest);
                continue;
            }
            Err(e) if is_cross_device_error(&e) => {
                // Fall through to copy + delete
            }
            Err(e) => return Err(FsError::from_io(e)),
        }

        let stage = tempfile::Builder::new()
            .prefix(".dotdir-move-")
            .tempdir_in(dest_dir)
            .map_err(FsError::from_io)?;
        let staged = stage.path().join("data");
        let mut copied = CopiedSources(vec![(source.clone(), meta.clone())]);
        // Keep provisional progress separate from committed totals.
        let bytes = Cell::new(bytes_moved.get());
        let files = Cell::new(files_done.get());
        if meta.is_symlink() {
            copy::copy_symlink(source, &staged)?;
            let _ = crate::provenance::inherit(source, &staged);
            files.set(files.get() + 1);
        } else if meta.is_dir() {
            let mut visited = HashSet::from([source.canonicalize().map_err(FsError::from_io)?]);
            copy_dir_for_move(
                source,
                &staged,
                options,
                token,
                &bytes,
                &files,
                pre.total_files,
                pre.total_bytes,
                on_progress,
                &mut visited,
                &mut copied,
            )?;
        } else {
            copy::copy_single_file(source, &staged, options, token, &|delta| {
                bytes.set(bytes.get() + delta);
                on_progress(CopyEvent::Progress(CopyProgress {
                    bytes_copied: bytes.get(),
                    bytes_total: pre.total_bytes,
                    files_done: files.get(),
                    files_total: pre.total_files,
                    current_file: source_name.clone(),
                }));
            })?;
            files.set(files.get() + 1);
        }
        if token.is_cancelled() {
            break;
        }
        copied.validate().map_err(FsError::from_io)?;
        if token.is_cancelled() {
            break;
        }
        approval.check(&actual_dest).map_err(FsError::from_io)?;
        tree.publish_with_backup(&staged, &actual_dest, expected.is_some(), || {
            copied.cleanup()
        })
        .map_err(FsError::from_io)?;
        bytes_moved.set(bytes.get());
        files_done.set(files.get());
        on_progress(CopyEvent::Moved {
            source: source.clone(),
            destination: actual_dest.clone(),
        });
        first_destination.get_or_insert(actual_dest);
    }

    let result = MoveResult {
        first_destination,
        files_moved: files_done.get(),
        bytes_moved: bytes_moved.get(),
    };
    on_progress(CopyEvent::Done {
        files_done: files_done.get(),
        bytes_copied: bytes_moved.get(),
    });
    debug!(
        "[move] done: {} files, {} bytes",
        result.files_moved, result.bytes_moved
    );
    Ok(result)
}

// Captured before each read, parents first. Editing a child need not change
// any ancestor's metadata. Never rediscover entries for destructive cleanup.
struct CopiedSources(Vec<(PathBuf, fs::Metadata)>);

impl CopiedSources {
    fn check(path: &Path, meta: &fs::Metadata) -> std::io::Result<()> {
        Expected::Existing(meta)
            .check(path)
            .map(|_| ())
            .map_err(|e| {
                std::io::Error::new(
                    e.kind(),
                    format!(
                        "Source changed or became inaccessible during move: {}",
                        path.display()
                    ),
                )
            })
    }

    fn validate(&self) -> std::io::Result<()> {
        for (path, meta) in &self.0 {
            Self::check(path, meta)?;
        }
        Ok(())
    }

    fn cleanup(&self) -> std::io::Result<()> {
        // Publication may have taken time. Check the entire tree again before
        // deleting even one entry, then narrow the race for each leaf.
        self.validate()?;
        #[cfg(unix)]
        let mut unlinked = std::collections::HashMap::<(u64, u64), u64>::new();
        for (path, meta) in self.0.iter().rev() {
            if meta.is_dir() {
                // Removing children changes directory revisions. Only rmdir
                // can safely refuse newly arrived, unrecorded children.
                fs::remove_dir(path)?;
            } else {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    if meta.nlink() > 1 {
                        // Unlinking an earlier alias changes ctime and link count.
                        // Accept only the expected count change on the same inode.
                        let removed = unlinked.entry((meta.dev(), meta.ino())).or_default();
                        if *removed > 0 {
                            let now = path.symlink_metadata()?;
                            if now.dev() != meta.dev()
                                || now.ino() != meta.ino()
                                || now.nlink().checked_add(*removed) != Some(meta.nlink())
                                || now.mode() != meta.mode()
                                || now.len() != meta.len()
                                || now.modified()? != meta.modified()?
                            {
                                return Err(std::io::Error::other(format!(
                                    "Source changed during move: {}",
                                    path.display()
                                )));
                            }
                            fs::remove_file(path)?;
                            *removed += 1;
                            continue;
                        }
                        *removed = 1;
                    }
                }
                Self::check(path, meta)?;
                #[cfg(windows)]
                {
                    use std::os::windows::fs::FileTypeExt;
                    if meta.file_type().is_symlink_dir() {
                        fs::remove_dir(path)?;
                        continue;
                    }
                }
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }
}

/// Copy a directory recursively for cross-device move (no conflict handling — already resolved).
fn copy_dir_for_move(
    src_dir: &Path,
    dest_dir: &Path,
    options: &CopyOptions,
    token: &CancelToken,
    bytes_copied: &Cell<u64>,
    files_done: &Cell<u32>,
    files_total: u32,
    bytes_total: u64,
    on_progress: &dyn Fn(CopyEvent),
    visited_dirs: &mut HashSet<PathBuf>,
    copied: &mut CopiedSources,
) -> Result<(), FsError> {
    if token.is_cancelled() {
        return Ok(());
    }

    fs::create_dir_all(dest_dir).map_err(FsError::from_io)?;
    let _ = crate::provenance::inherit(src_dir, dest_dir);

    let entries = fs::read_dir(src_dir).map_err(FsError::from_io)?;
    for entry in entries {
        if token.is_cancelled() {
            break;
        }
        let entry = entry.map_err(FsError::from_io)?;
        let src_path = entry.path();
        let dest_path = dest_dir.join(entry.file_name());
        let entry_name = entry.file_name().to_string_lossy().into_owned();

        let meta = fs::symlink_metadata(&src_path).map_err(FsError::from_io)?;

        copied.0.push((src_path.clone(), meta.clone()));
        if meta.file_type().is_symlink() {
            copy::copy_symlink(&src_path, &dest_path)?;
            let _ = crate::provenance::inherit(&src_path, &dest_path);
            files_done.set(files_done.get() + 1);
        } else if meta.is_dir() {
            let canonical = src_path.canonicalize().map_err(FsError::from_io)?;
            if !visited_dirs.insert(canonical) {
                return Err(FsError::InvalidInput);
            }
            copy_dir_for_move(
                &src_path,
                &dest_path,
                options,
                token,
                bytes_copied,
                files_done,
                files_total,
                bytes_total,
                on_progress,
                visited_dirs,
                copied,
            )?;
        } else {
            on_progress(CopyEvent::Progress(CopyProgress {
                bytes_copied: bytes_copied.get(),
                bytes_total,
                files_done: files_done.get(),
                files_total,
                current_file: entry_name.clone(),
            }));
            copy::copy_single_file(&src_path, &dest_path, options, token, &|delta| {
                bytes_copied.set(bytes_copied.get() + delta);
                on_progress(CopyEvent::Progress(CopyProgress {
                    bytes_copied: bytes_copied.get(),
                    bytes_total,
                    files_done: files_done.get(),
                    files_total,
                    current_file: entry_name.clone(),
                }));
            })?;
            files_done.set(files_done.get() + 1);
        }
    }
    if options.copy_xattrs {
        copy::copy_xattrs(src_dir, dest_dir)?;
    }
    if options.copy_permissions {
        copy::copy_permissions(src_dir, dest_dir)?;
    }
    Ok(())
}

/// Revisions relative to a directory about to be *replaced*, never merged.
/// Moving the root into the backup changes its ctime, but not its children.
#[derive(Default)]
pub struct DestinationTree(Vec<(PathBuf, fs::Metadata)>);

impl DestinationTree {
    pub fn observe(
        root: &Path,
        meta: Option<&fs::Metadata>,
        cancelled: impl Fn() -> bool,
    ) -> std::io::Result<Self> {
        let mut entries = Vec::new();
        if meta.is_some_and(fs::Metadata::is_dir) {
            let mut pending = vec![PathBuf::new()];
            while let Some(parent) = pending.pop() {
                for entry in fs::read_dir(root.join(&parent))? {
                    if cancelled() {
                        return Err(std::io::ErrorKind::Interrupted.into());
                    }
                    let entry = entry?;
                    let path = parent.join(entry.file_name());
                    let metadata = entry.path().symlink_metadata()?;
                    if metadata.is_dir() {
                        pending.push(path.clone());
                    }
                    entries.push((path, metadata));
                }
            }
        }
        Ok(Self(entries))
    }

    fn validate(&self, root: &Path) -> std::io::Result<()> {
        for (path, meta) in &self.0 {
            Expected::Existing(meta).check(&root.join(path))?;
        }
        Ok(())
    }

    fn discard(&self, old: &Path) -> std::io::Result<()> {
        // Never recursively delete a rediscovered tree. A late addition
        // makes rmdir fail and remains available in the private backup.
        let mut entries = vec![(old.to_owned(), old.symlink_metadata()?)];
        entries.extend(self.0.iter().map(|(p, m)| (old.join(p), m.clone())));
        CopiedSources(entries).cleanup()
    }

    /// Publish one entry on the same filesystem. The caller must rule out
    /// overlapping trees and authorize the observed destination before calling.
    pub fn rename_entry(
        &self,
        source: &Path,
        dest: &Path,
        source_meta: &fs::Metadata,
        expected: Expected<'_>,
    ) -> std::io::Result<()> {
        match expected.check(dest)? {
            None => crate::rename_no_replace(source, dest),
            Some(old) if source_meta.is_dir() || old.is_dir() => {
                self.move_over_directory_conflict(source, dest)
            }
            Some(_) => fs::rename(source, dest),
        }
    }

    // Probe the rename into a private sibling first. Permission errors and EXDEV
    // must leave even a nonempty destination directory in place.
    fn move_over_directory_conflict(&self, source: &Path, dest: &Path) -> std::io::Result<()> {
        let dir = tempfile::Builder::new()
            .prefix(".dotdir-rename-")
            .tempdir_in(dest.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?
            .keep();
        let staged = dir.join("incoming");
        let result = crate::rename_no_replace(source, &staged).and_then(|()| {
            self.publish_with_backup(&staged, dest, true, || Ok(()))
                .map_err(|error| match crate::rename_no_replace(&staged, source) {
                    Ok(()) => error,
                    Err(restore) => std::io::Error::other(format!(
                        "Move failed ({error}), restore failed ({restore}). Source retained at {}",
                        staged.display()
                    )),
                })
        });
        let _ = fs::remove_dir(dir);
        result
    }

    // Never put the only copy of user data under an auto-deleting TempDir.
    // If recursive source cleanup fails, some children may already be gone:
    // keep the complete published tree as well as the previous destination.
    fn publish_with_backup(
        &self,
        source: &Path,
        dest: &Path,
        overwrite: bool,
        cleanup: impl FnOnce() -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        use crate::rename_no_replace;
        use std::io::Error;
        let backup = if overwrite {
            self.validate(dest)?;
            let dir = tempfile::Builder::new()
                .prefix(".dotdir-backup-")
                .tempdir_in(dest.parent().unwrap())?
                .keep();
            let old = dir.join("previous");
            if let Err(e) = rename_no_replace(dest, &old) {
                let _ = fs::remove_dir(dir);
                return Err(e);
            }
            Some((dir, old))
        } else {
            None
        };
        if let Err(error) = backup
            .as_ref()
            .map_or(Ok(()), |(_, old)| self.validate(old))
            .and_then(|_| rename_no_replace(source, dest))
        {
            if let Some((dir, old)) = backup {
                rename_no_replace(&old, dest).map_err(|restore| {
                Error::other(format!(
                    "Move failed ({error}), restore failed ({restore}). Original retained at {}",
                    old.display()
                ))
            })?;
                let _ = fs::remove_dir(dir);
            }
            return Err(error);
        }
        if let Err(error) = cleanup() {
            if let Some((dir, old)) = backup {
                // Restore the previous name even if deleting the source failed
                // halfway. Retain the complete incoming copy for recovery.
                let incoming = dir.join("incoming");
                rename_no_replace(dest, &incoming).map_err(|e| {
                Error::other(format!(
                    "Source cleanup failed ({error}), rollback failed ({e}). Previous destination retained at {}",
                    old.display()
                ))
            })?;
                rename_no_replace(&old, dest).map_err(|e| {
                Error::other(format!(
                    "Source cleanup failed ({error}), rollback failed ({e}). Both versions retained in {}",
                    dir.display()
                ))
            })?;
                return Err(Error::other(format!(
                    "Source cleanup failed ({error}). Destination restored. Complete copy retained at {}",
                    incoming.display()
                )));
            }
            return Err(Error::other(format!(
                "Copied to {} but source cleanup failed: {error}.",
                dest.display()
            )));
        }
        if let Some((dir, old)) = backup {
            if let Err(error) = self.discard(&old).and_then(|_| fs::remove_dir(&dir)) {
                log::warn!(
                    "Move completed but backup cleanup failed at {}: {error}",
                    dir.display()
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overwrite(
        source: &Path,
        dir: &Path,
        token: &CancelToken,
        progress: &dyn Fn(CopyEvent),
    ) -> Result<MoveResult, FsError> {
        move_to(
            &[source.to_owned()],
            dir,
            None,
            &CopyOptions {
                conflict_policy: ConflictPolicy::Overwrite,
                ask_read_only: false,
                ..Default::default()
            },
            token,
            progress,
            &|_, _| panic!("unexpected conflict"),
        )
    }

    #[test]
    fn changing_nested_destination_during_confirmation_aborts_move() {
        for action in ["edit", "remove", "add"] {
            let tmp = tempfile::tempdir().unwrap();
            let src = tmp.path().join("tree");
            let out = tmp.path().join("out");
            let nested = out.join("tree/nested");
            fs::create_dir(&src).unwrap();
            fs::create_dir_all(&nested).unwrap();
            fs::write(nested.join("file"), "before").unwrap();
            let result = move_to(
                std::slice::from_ref(&src),
                &out,
                None,
                &CopyOptions {
                    conflict_policy: ConflictPolicy::Ask,
                    ..Default::default()
                },
                &CancelToken::new(),
                &|_| {},
                &|_, _| {
                    match action {
                        "edit" => fs::write(nested.join("file"), "new edits").unwrap(),
                        "remove" => fs::remove_file(nested.join("file")).unwrap(),
                        _ => fs::write(nested.join("extra"), "new").unwrap(),
                    }
                    ConflictResolution::Overwrite
                },
            );
            assert!(result.is_err(), "{action}");
            assert!(src.is_dir() && nested.is_dir());
            match action {
                "edit" => assert_eq!(fs::read(nested.join("file")).unwrap(), b"new edits"),
                "remove" => assert!(!nested.join("file").exists()),
                _ => assert!(nested.join("extra").is_file()),
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn overwriting_directory_does_not_follow_links() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("tree");
        let out = tmp.path().join("out");
        fs::create_dir(&src).unwrap();
        fs::create_dir_all(out.join("tree")).unwrap();
        std::os::unix::fs::symlink(tmp.path(), out.join("tree/loop")).unwrap();
        fs::write(tmp.path().join("outside"), "safe").unwrap();
        overwrite(&src, &out, &CancelToken::new(), &|_| {}).unwrap();
        assert_eq!(fs::read(tmp.path().join("outside")).unwrap(), b"safe");
        assert!(!out.join("tree/loop").exists());
    }

    #[test]
    fn late_edits_survive_backup_cleanup() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("old");
        fs::create_dir(&old).unwrap();
        fs::write(old.join("file"), "before").unwrap();
        let tree =
            DestinationTree::observe(&old, Some(&old.metadata().unwrap()), || false).unwrap();
        fs::write(old.join("file"), "new edits").unwrap();
        assert!(tree.discard(&old).is_err());
        assert_eq!(fs::read(old.join("file")).unwrap(), b"new edits");
    }

    #[test]
    fn directory_replacement_counts_original_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("tree");
        let out = tmp.path().join("out");
        fs::create_dir_all(src.join("nested")).unwrap();
        fs::write(src.join("nested/file"), "12345").unwrap();
        fs::create_dir_all(out.join("tree")).unwrap();
        fs::write(out.join("tree/old"), "old").unwrap();
        let result = overwrite(&src, &out, &CancelToken::new(), &|_| {}).unwrap();
        assert_eq!((result.files_moved, result.bytes_moved), (1, 5));
        assert!(!src.exists() && !out.join("tree/old").exists());
        assert_eq!(fs::read(out.join("tree/nested/file")).unwrap(), b"12345");
    }

    #[test]
    fn source_replaced_while_waiting_does_not_overwrite_destination() {
        for during_prompt in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let src = tmp.path().join("item");
            let aside = tmp.path().join("original");
            let out = tmp.path().join("out");
            fs::create_dir(&out).unwrap();
            fs::write(&src, "selected").unwrap();
            fs::write(out.join("item"), "old").unwrap();
            let swap = || {
                fs::rename(&src, &aside).unwrap();
                fs::write(&src, "replacement").unwrap();
            };
            let result = move_to(
                std::slice::from_ref(&src),
                &out,
                None,
                &CopyOptions {
                    conflict_policy: ConflictPolicy::Ask,
                    ..Default::default()
                },
                &CancelToken::new(),
                &|event| {
                    if !during_prompt && matches!(event, CopyEvent::PreparingMove { .. }) {
                        swap();
                    }
                    assert!(!matches!(event, CopyEvent::Moved { .. }));
                },
                &|_, _| {
                    if during_prompt {
                        swap();
                    }
                    ConflictResolution::Overwrite
                },
            );
            assert!(result.unwrap_err().to_string().contains("Source changed"));
            assert_eq!(fs::read(&aside).unwrap(), b"selected");
            assert_eq!(fs::read(&src).unwrap(), b"replacement");
            assert_eq!(fs::read(out.join("item")).unwrap(), b"old");
        }
    }

    #[test]
    fn failed_rename_keeps_destination() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("file");
        let out = tmp.path().join("out");
        fs::create_dir(&out).unwrap();
        fs::write(&src, "new").unwrap();
        fs::write(out.join("file"), "old").unwrap();
        assert!(
            overwrite(&src, &out, &CancelToken::new(), &|event| {
                if matches!(event, CopyEvent::PreparingMove { .. }) {
                    fs::rename(&src, tmp.path().join("elsewhere")).unwrap();
                }
            })
            .is_err()
        );
        assert_eq!(fs::read(out.join("file")).unwrap(), b"old");
    }

    #[test]
    fn failed_publish_and_failed_cleanup_restore_previous_destination() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("incoming");
        let dest = tmp.path().join("existing");
        fs::write(&dest, "old").unwrap();
        assert!(
            DestinationTree::default()
                .publish_with_backup(&src, &dest, true, || panic!())
                .is_err()
        );
        assert_eq!(fs::read(&dest).unwrap(), b"old");
        fs::write(&src, "new").unwrap();
        assert!(
            DestinationTree::default()
                .publish_with_backup(&src, &dest, true, || Err(
                    std::io::ErrorKind::PermissionDenied.into()
                ))
                .is_err()
        );
        assert_eq!(fs::read(&dest).unwrap(), b"old");
        assert!(
            tmp.path()
                .read_dir()
                .unwrap()
                .flatten()
                .any(|e| fs::read(e.path().join("incoming")).is_ok_and(|v| v == b"new"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn unwritable_source_parent_preserves_both_files() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().join("locked");
        fs::create_dir(&parent).unwrap();
        let src = parent.join("file");
        let dest = tmp.path().join("file");
        fs::write(&src, "new").unwrap();
        fs::write(&dest, "old").unwrap();
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o555)).unwrap();
        let result = overwrite(&src, tmp.path(), &CancelToken::new(), &|_| {});
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(result.is_err());
        assert_eq!(fs::read(src).unwrap(), b"new");
        assert_eq!(fs::read(dest).unwrap(), b"old");
    }

    #[test]
    fn cleanup_checks_all_children_before_removing_any() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_owned();
        let a = root.join("a");
        let b = root.join("b");
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        let copied = CopiedSources(
            [&root, &a, &b]
                .into_iter()
                .map(|p| (p.clone(), p.symlink_metadata().unwrap()))
                .collect(),
        );
        copied.validate().unwrap();
        fs::write(&a, "changed after validation").unwrap();
        assert!(copied.cleanup().is_err());
        assert_eq!(fs::read(a).unwrap(), b"changed after validation");
        assert_eq!(fs::read(b).unwrap(), b"b");
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_handles_multiple_names_for_one_inode() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a");
        let b = tmp.path().join("b");
        fs::write(&a, "data").unwrap();
        fs::hard_link(&a, &b).unwrap();
        let copied = CopiedSources(
            [&a, &b]
                .into_iter()
                .map(|p| (p.clone(), p.symlink_metadata().unwrap()))
                .collect(),
        );
        copied.cleanup().unwrap();
        assert!(!a.exists() && !b.exists());
    }

    #[cfg(unix)]
    fn volumes() -> (tempfile::TempDir, tempfile::TempDir) {
        use std::os::unix::fs::MetadataExt;
        let tmp = tempfile::tempdir().unwrap();
        let other =
            std::env::var_os("DOTDIR_TEST_SECOND_VOLUME").unwrap_or_else(|| "/dev/shm".into());
        let out = tempfile::tempdir_in(other)
            .expect("set DOTDIR_TEST_SECOND_VOLUME to a writable second volume");
        assert_ne!(
            tmp.path().metadata().unwrap().dev(),
            out.path().metadata().unwrap().dev(),
            "test requires distinct filesystems"
        );
        (tmp, out)
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "requires DOTDIR_TEST_SECOND_VOLUME or /dev/shm"]
    fn cross_volume_preserves_edit_after_child_copy() {
        let (tmp, out) = volumes();
        let tree = tmp.path().join("tree");
        let nested = tree.join("nested");
        let dest = out.path().join("tree");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir(&dest).unwrap();
        fs::write(dest.join("old"), "original").unwrap();
        for name in ["a", "b"] {
            fs::write(nested.join(name), "initial").unwrap();
        }
        let edited = Cell::new(None);
        let moved = Cell::new(false);
        let result = overwrite(
            &tree,
            out.path(),
            &CancelToken::new(),
            &|event| match event {
                CopyEvent::Progress(p) if p.files_done == 1 && edited.get().is_none() => {
                    // Directory enumeration order is unspecified. The other file is complete.
                    let first = if p.current_file == "a" { "b" } else { "a" };
                    fs::write(nested.join(first), "new edit").unwrap();
                    edited.set(Some(first));
                }
                CopyEvent::Moved { .. } => moved.set(true),
                _ => {}
            },
        );
        let first = edited.get().expect("edited a previously copied child");
        assert!(result.is_err());
        assert!(!moved.get());
        assert_eq!(fs::read(nested.join(first)).unwrap(), b"new edit");
        assert_eq!(nested.read_dir().unwrap().count(), 2);
        assert_eq!(fs::read(dest.join("old")).unwrap(), b"original");
        assert_eq!(out.path().read_dir().unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "requires DOTDIR_TEST_SECOND_VOLUME or /dev/shm"]
    fn cross_volume_cancel_and_overwrite() {
        let (tmp, out) = volumes();
        let src = tmp.path().join("file");
        let dest = out.path().join("file");
        fs::write(&src, "new").unwrap();
        fs::write(&dest, "old").unwrap();
        let token = CancelToken::new();
        let _ = overwrite(&src, out.path(), &token, &|event| {
            if matches!(event, CopyEvent::Progress(p) if p.bytes_copied > 0) {
                token.cancel();
            }
        });
        assert!(token.is_cancelled());
        assert_eq!(fs::read(&src).unwrap(), b"new");
        assert_eq!(fs::read(&dest).unwrap(), b"old");
        assert_eq!(out.path().read_dir().unwrap().count(), 1);
        assert!(
            overwrite(&src, out.path(), &CancelToken::new(), &|event| {
                if matches!(event, CopyEvent::Progress(p) if p.bytes_copied > 0) {
                    fs::write(&dest, "external edit").unwrap();
                }
            })
            .is_err()
        );
        assert_eq!(fs::read(&dest).unwrap(), b"external edit");
        assert_eq!(fs::read(&src).unwrap(), b"new");
        overwrite(&src, out.path(), &CancelToken::new(), &|_| {}).unwrap();
        assert!(!src.exists());
        assert_eq!(fs::read(dest).unwrap(), b"new");

        let tree = tmp.path().join("tree");
        let previous = out.path().join("tree");
        fs::create_dir(&tree).unwrap();
        fs::create_dir(&previous).unwrap();
        fs::write(tree.join("child"), "hello").unwrap();
        fs::write(previous.join("old"), "old").unwrap();
        let result = overwrite(&tree, out.path(), &CancelToken::new(), &|_| {}).unwrap();
        assert_eq!((result.files_moved, result.bytes_moved), (1, 5));
        assert!(!tree.exists() && !previous.join("old").exists());
        assert_eq!(fs::read(previous.join("child")).unwrap(), b"hello");
    }
}
