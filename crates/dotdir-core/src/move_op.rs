/// Move/Rename engine.
///
/// Same-filesystem moves use `fs::rename()` (atomic, instant).
/// Cross-filesystem moves fall back to copy + delete, reusing the copy engine
/// for progress reporting and platform fast paths.
use crate::copy::{
    self, CancelToken, ConflictPolicy, ConflictResolution, CopyEvent, CopyOptions, CopyProgress,
};
use crate::error::FsError;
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
    let pre = copy::pre_walk(sources);
    debug!(
        "[move] starting: {} files, {} bytes",
        pre.total_files, pre.total_bytes
    );

    let bytes_moved = Cell::new(0u64);
    let files_done = Cell::new(0u32);
    let mut override_all: Option<ConflictResolution> = None;

    let mut read_only_override = None;

    let mut first_destination = None;
    for source in sources {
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

        let expected_destination = copy::existing(&actual_dest)?;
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

        // If dest already exists and we're overwriting, remove it first for rename to work
        let current_destination = copy::existing(&actual_dest)?;
        if !copy::same_destination(expected_destination.as_ref(), current_destination.as_ref()) {
            return Err(FsError::Io(std::io::Error::other(format!(
                "Destination changed while preparing move: {}",
                actual_dest.display()
            ))));
        }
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
                fs::remove_dir_all(&actual_dest).map_err(FsError::from_io)?;
            } else {
                fs::remove_file(&actual_dest).map_err(FsError::from_io)?;
            }
        }

        // Try rename first (same filesystem, atomic)
        match fs::rename(source, &actual_dest) {
            Ok(()) => {
                // Instant success — count all bytes/files
                if meta.is_dir() {
                    // Count the pre-walked contents
                    let sub_pre = copy::pre_walk(&[source.to_path_buf()]);
                    bytes_moved.set(bytes_moved.get() + sub_pre.total_bytes);
                    files_done.set(files_done.get() + sub_pre.total_files);
                } else if meta.file_type().is_symlink() {
                    files_done.set(files_done.get() + 1);
                } else {
                    bytes_moved.set(bytes_moved.get() + meta.len());
                    files_done.set(files_done.get() + 1);
                }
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

        // Cross-device fallback: copy + delete
        if meta.file_type().is_symlink() {
            copy::copy_symlink(source, &actual_dest)?;
            let _ = crate::provenance::inherit(source, &actual_dest);
            if token.is_cancelled() {
                break;
            }
            fs::remove_file(source).map_err(FsError::from_io)?;
            files_done.set(files_done.get() + 1);
        } else if meta.is_dir() {
            let mut visited_dirs = HashSet::new();
            if let Ok(canonical) = source.canonicalize() {
                visited_dirs.insert(canonical);
            }
            copy_dir_for_move(
                source,
                &actual_dest,
                options,
                token,
                &bytes_moved,
                &files_done,
                pre.total_files,
                pre.total_bytes,
                on_progress,
                &mut visited_dirs,
            )?;
            // Delete original directory tree
            if token.is_cancelled() {
                break;
            }
            fs::remove_dir_all(source).map_err(FsError::from_io)?;
        } else {
            copy::copy_single_file(source, &actual_dest, options, token, &|delta| {
                bytes_moved.set(bytes_moved.get() + delta);
                on_progress(CopyEvent::Progress(CopyProgress {
                    bytes_copied: bytes_moved.get(),
                    bytes_total: pre.total_bytes,
                    files_done: files_done.get(),
                    files_total: pre.total_files,
                    current_file: source_name.clone(),
                }));
            })?;
            if token.is_cancelled() {
                break;
            }
            fs::remove_file(source).map_err(FsError::from_io)?;
            files_done.set(files_done.get() + 1);
        }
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
