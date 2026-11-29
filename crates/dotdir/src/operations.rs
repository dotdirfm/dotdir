use crate::{
    archive::{Location, SourceStamp},
    archive_ops::{self, TransferContext},
    filesystems::Filesystems,
    remote_transfer,
    text_file::{ContentHash, ExternalChange},
};
use anyhow::{Context, bail};
use dotdir_archive_api::{ArchiveFormat, CreationOptions};
use dotdir_core::{
    copy::{self, CancelToken, ConflictResolution, CopyEvent, CopyOptions},
    move_op::{self, MoveOptions},
};
use std::{
    fs::OpenOptions,
    io::{Seek, Write},
    path::{Path, PathBuf},
    sync::{Mutex, mpsc},
    time::Duration,
};

#[derive(Clone, Copy, Debug)]
pub enum OperationKind {
    Copy,
    Download,
    Upload,
    Move,
    Trash,
    DeletePermanently,
    #[cfg(target_os = "macos")]
    RemoveQuarantine,
    Extract,
    DeleteEntries,
    DeleteRemote,
    Rename,
    CreateFolder,
    CreateFile,
    CreateEntry,
    CreateArchive,
}
impl OperationKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Copy => "Copy",
            Self::Download => "Download",
            Self::Upload => "Upload",
            Self::Move => "Move",
            Self::Trash => "Move to Trash",
            #[cfg(target_os = "macos")]
            Self::RemoveQuarantine => "Remove Quarantine",
            Self::DeletePermanently => "Delete Permanently",
            Self::Extract => "Extract Archive",
            Self::DeleteEntries => "Delete Archive Entries",
            Self::DeleteRemote => "Delete Remote Entries",
            Self::Rename => "Rename",
            Self::CreateFolder => "Create Folder",
            Self::CreateFile => "Create File",
            Self::CreateEntry => "Create Archive Entry",
            Self::CreateArchive => "Create Archive",
        }
    }
}
pub enum OperationEvent {
    Progress(CopyEvent),
    Conflict {
        source: PathBuf,
        destination: PathBuf,
        reply: mpsc::Sender<ConflictResolution>,
    },
    Settled(anyhow::Result<()>),
}
pub struct Operation {
    pub id: u64,
    pub kind: OperationKind,
    pub token: CancelToken,
    pub events: mpsc::Receiver<OperationEvent>,
    pub progress: String,
    pub fraction: Option<f32>,
}
impl Operation {
    #[cfg(target_os = "macos")]
    pub fn remove_quarantine(id: u64, paths: Vec<PathBuf>) -> Self {
        Self::spawn(
            id,
            OperationKind::RemoveQuarantine,
            move |cancel, emit, _| {
                for (index, path) in paths.iter().enumerate() {
                    if cancel.is_cancelled() {
                        break;
                    }
                    dotdir_core::provenance::remove_quarantine(path)
                        .with_context(|| format!("Removing quarantine from {}", path.display()))?;
                    emit(CopyEvent::Progress(copy::CopyProgress {
                        current_file: path.display().to_string(),
                        files_total: paths.len() as u32,
                        files_done: index as u32 + 1,
                        bytes_copied: 0,
                        bytes_total: 0,
                    }));
                }
                Ok(())
            },
        )
    }

    pub fn rename(id: u64, source: PathBuf, name: String) -> Self {
        Self::spawn(id, OperationKind::Rename, move |cancel, _, _| {
            if !cancel.is_cancelled() {
                move_op::rename_item(&source, &name)?;
            }
            Ok(())
        })
    }

    pub fn create_folder(id: u64, path: PathBuf) -> Self {
        Self::spawn(id, OperationKind::CreateFolder, move |cancel, _, _| {
            if !cancel.is_cancelled() {
                std::fs::create_dir(&path)
                    .with_context(|| format!("Creating {}", path.display()))?;
            }
            Ok(())
        })
    }

    pub fn create_file(
        id: u64,
        path: Location,
        filesystems: Filesystems,
        opened: impl FnOnce(Location) + Send + 'static,
    ) -> Self {
        Self::spawn(id, OperationKind::CreateFile, move |cancel, _, _| {
            if !cancel.is_cancelled() {
                match &path {
                    Location::Local(local) => match std::fs::OpenOptions::new()
                        .create_new(true)
                        .write(true)
                        .open(local)
                    {
                        Ok(_) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                        Err(error) => {
                            return Err(error)
                                .with_context(|| format!("Creating {}", local.display()));
                        }
                    },
                    Location::Provider(remote) => {
                        filesystems.open_or_create_remote_file(remote, cancel)?
                    }
                    Location::Archive { .. } => bail!("Use archive entry creation for this path"),
                }
                if !cancel.is_cancelled() {
                    opened(path);
                }
            }
            Ok(())
        })
    }

    pub fn update_progress(&mut self, p: copy::CopyProgress) {
        self.fraction = progress_fraction(&p);
        let mut parts = Vec::new();
        if p.files_total > 0 {
            parts.push(format!("{} / {} files", p.files_done, p.files_total));
        }
        if p.bytes_total > 0 {
            parts.push(format!(
                "{} / {}",
                crate::model::human_size(p.bytes_copied),
                crate::model::human_size(p.bytes_total)
            ));
        }
        if !p.current_file.is_empty() {
            parts.push(p.current_file);
        }
        if !parts.is_empty() {
            self.progress = parts.join(" · ");
        }
    }

    pub fn copy(
        id: u64,
        sources: Vec<PathBuf>,
        destinations: Vec<PathBuf>,
        options: CopyOptions,
    ) -> Self {
        Self::spawn(id, OperationKind::Copy, move |cancel, emit, conflict| {
            copy::copy_to_directories(&sources, &destinations, &options, cancel, emit, conflict)?;
            Ok(())
        })
    }

    pub fn start(
        id: u64,
        kind: OperationKind,
        sources: Vec<PathBuf>,
        destination: PathBuf,
        options: CopyOptions,
    ) -> Self {
        Self::spawn(id, kind, move |cancel, emit, conflict| {
            for p in &sources {
                if p.parent().is_none() || p.file_name().is_none() {
                    anyhow::bail!("Filesystem roots cannot be transferred or removed");
                }
            }
            if sources.is_empty() {
                return Ok(());
            }
            match kind {
                OperationKind::Copy => {
                    copy::copy_tree(&sources, &destination, &options, cancel, emit, conflict)?;
                }
                OperationKind::Move => {
                    move_op::move_tree(
                        &sources,
                        &destination,
                        &MoveOptions {
                            conflict_policy: options.conflict_policy,
                        },
                        cancel,
                        emit,
                        conflict,
                    )?;
                }
                OperationKind::Trash | OperationKind::DeletePermanently => {
                    for (i, path) in sources.iter().enumerate() {
                        if cancel.is_cancelled() {
                            break;
                        }
                        if matches!(kind, OperationKind::Trash) {
                            trash::delete(path)?;
                        } else {
                            remove_permanently(path)
                                .with_context(|| format!("Deleting {}", path.display()))?;
                        }
                        emit(CopyEvent::Progress(copy::CopyProgress {
                            bytes_copied: 0,
                            bytes_total: 0,
                            files_done: i as u32 + 1,
                            files_total: sources.len() as u32,
                            current_file: path.to_string_lossy().into_owned(),
                        }));
                    }
                }
                _ => bail!("This operation needs an archive"),
            }
            Ok(())
        })
    }

    pub fn transfer(
        id: u64,
        kind: OperationKind,
        sources: Vec<Location>,
        destination: Location,
        options: CopyOptions,
        filesystems: Filesystems,
    ) -> Self {
        let remote_source = sources
            .iter()
            .any(|source| matches!(source, Location::Provider(_)));
        if remote_source || matches!(destination, Location::Provider(_)) {
            let moving = matches!(kind, OperationKind::Move);
            let label = match (&destination, moving, remote_source) {
                (_, true, _) => OperationKind::Move,
                (Location::Local(_), false, true) => OperationKind::Download,
                (Location::Provider(_), false, false) => OperationKind::Upload,
                _ => OperationKind::Copy,
            };
            return Self::spawn(id, label, move |cancel, emit, conflict| {
                remote_transfer::transfer(
                    sources,
                    &destination,
                    moving,
                    options.conflict_policy,
                    &TransferContext {
                        remove_quarantine: !moving && options.remove_quarantine,
                        filesystems: &filesystems,
                        cancel,
                        emit,
                        conflict,
                    },
                )
            });
        }
        if let Location::Local(directory) = &destination
            && sources.iter().all(|source| source.local().is_some())
        {
            let paths = sources
                .into_iter()
                .map(|source| source.local().unwrap().to_path_buf())
                .collect();
            return Self::start(id, kind, paths, directory.clone(), options);
        }
        let moving = matches!(kind, OperationKind::Move);
        let kind = if !moving && destination.local().is_some() {
            OperationKind::Extract
        } else {
            kind
        };
        Self::spawn(id, kind, move |cancel, emit, conflict| {
            let filesystems = filesystems.archive_operation();
            let ctx = TransferContext {
                remove_quarantine: !moving && options.remove_quarantine,
                filesystems: &filesystems,
                cancel,
                emit,
                conflict,
            };
            match destination {
                Location::Archive { .. } => archive_ops::transfer_into(
                    &sources,
                    &destination,
                    moving,
                    options.conflict_policy,
                    &ctx,
                ),
                Location::Local(path) => {
                    let Some(Location::Archive { archive, .. }) = sources.first() else {
                        bail!("Expected an archive source");
                    };
                    let members = sources
                        .iter()
                        .map(|source| {
                            source
                                .archive_member()
                                .map(Path::to_path_buf)
                                .context("Expected an archive entry")
                        })
                        .collect::<anyhow::Result<_>>()?;
                    archive_ops::extract(
                        archive,
                        members,
                        &path,
                        moving,
                        options.conflict_policy,
                        &ctx,
                    )
                }
                Location::Provider(_) => bail!("Destination filesystem is read-only"),
            }
        })
    }

    pub fn delete_remote(id: u64, sources: Vec<Location>, filesystems: Filesystems) -> Self {
        Self::spawn(
            id,
            OperationKind::DeleteRemote,
            move |cancel, emit, conflict| {
                remote_transfer::delete(
                    sources,
                    &TransferContext {
                        remove_quarantine: false,
                        filesystems: &filesystems,
                        cancel,
                        emit,
                        conflict,
                    },
                )
            },
        )
    }

    pub fn delete_entries(id: u64, sources: Vec<Location>, filesystems: Filesystems) -> Self {
        Self::spawn(id, OperationKind::DeleteEntries, move |cancel, _, _| {
            let filesystems = filesystems.archive_operation();
            let Some(Location::Archive { archive, .. }) = sources.first() else {
                bail!("Expected an archive source");
            };
            let members = sources
                .iter()
                .map(|source| {
                    source
                        .archive_member()
                        .map(Path::to_path_buf)
                        .context("Expected an archive entry")
                })
                .collect::<anyhow::Result<Vec<_>>>()?;
            archive_ops::delete(archive, &members, &filesystems, cancel)
        })
    }

    pub fn create_entry(
        id: u64,
        directory: Location,
        name: String,
        folder: bool,
        filesystems: Filesystems,
        opened: impl FnOnce(Location) + Send + 'static,
    ) -> Self {
        Self::spawn(id, OperationKind::CreateEntry, move |cancel, _, _| {
            let path = archive_ops::create_entry(
                &directory,
                &name,
                folder,
                &filesystems.archive_operation(),
                cancel,
            )?;
            if !folder && !cancel.is_cancelled() {
                opened(path);
            }
            Ok(())
        })
    }

    pub fn create_archive(
        id: u64,
        sources: Vec<Location>,
        destination: PathBuf,
        format: &'static dyn ArchiveFormat,
        options: CreationOptions,
        filesystems: Filesystems,
    ) -> Self {
        Self::spawn(
            id,
            OperationKind::CreateArchive,
            move |cancel, emit, conflict| {
                let filesystems = filesystems.archive_operation();
                let ctx = TransferContext {
                    remove_quarantine: false,
                    filesystems: &filesystems,
                    cancel,
                    emit,
                    conflict,
                };
                archive_ops::create(&sources, &destination, format, &options, &ctx)
            },
        )
    }

    fn spawn(
        id: u64,
        kind: OperationKind,
        work: impl FnOnce(
            &CancelToken,
            &dyn Fn(CopyEvent),
            &dyn Fn(&Path, &Path) -> ConflictResolution,
        ) -> anyhow::Result<()>
        + Send
        + 'static,
    ) -> Self {
        let (tx, events) = mpsc::channel();
        let token = CancelToken::new();
        let cancel = token.clone();
        std::thread::spawn(move || {
            let emit = |event| {
                let _ = tx.send(OperationEvent::Progress(event));
            };
            let conflict = |source: &std::path::Path, destination: &std::path::Path| {
                let (reply, rx) = mpsc::channel();
                let _ = tx.send(OperationEvent::Conflict {
                    source: source.into(),
                    destination: destination.into(),
                    reply,
                });
                loop {
                    if cancel.is_cancelled() {
                        return ConflictResolution::Cancel;
                    }
                    match rx.recv_timeout(Duration::from_millis(50)) {
                        Ok(answer) => return answer,
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            return ConflictResolution::Cancel;
                        }
                        Err(_) => {}
                    }
                }
            };
            let result = work(&cancel, &emit, &conflict);
            let _ = tx.send(OperationEvent::Settled(result));
        });
        Self {
            id,
            kind,
            token,
            events,
            progress: "Working…".into(),
            fraction: None,
        }
    }
}

fn remove_permanently(path: &Path) -> std::io::Result<()> {
    let kind = path.symlink_metadata()?.file_type();
    #[cfg(windows)]
    if std::os::windows::fs::FileTypeExt::is_symlink_dir(&kind) {
        return std::fs::remove_dir(path);
    }
    if kind.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

fn progress_fraction(p: &copy::CopyProgress) -> Option<f32> {
    let (done, total) = if p.bytes_total > 0 {
        (p.bytes_copied, p.bytes_total)
    } else {
        (u64::from(p.files_done), u64::from(p.files_total))
    };
    (total > 0).then(|| (done as f32 / total as f32).clamp(0., 1.))
}
impl Drop for Operation {
    fn drop(&mut self) {
        self.token.cancel();
    }
}

pub(crate) static LOCAL_SAVE_LOCK: Mutex<()> = Mutex::new(());

/// Check the disk version under the lock shared by all windows and hex editors.
pub fn save_document(
    path: &Path,
    expected: impl Into<Option<ContentHash>>,
    text: &str,
) -> anyhow::Result<()> {
    let expected = expected.into();
    let _guard = LOCAL_SAVE_LOCK.lock().unwrap();
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // FILE_SHARE_READ
    }
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if expected.is_some() {
                return Err(ExternalChange(None).into());
            }
            let mut staged = tempfile::NamedTempFile::new_in(
                path.parent().context("Missing destination directory")?,
            )?;
            staged.write_all(text.as_bytes())?;
            staged.persist_noclobber(path)?;
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    #[cfg(unix)]
    file.try_lock()
        .map_err(|error| anyhow::anyhow!("Could not lock the file for saving: {error}"))?;
    let stamp = SourceStamp::from_file(&file)?;
    let current = ContentHash::from_file(&mut file)?;
    stamp.check(path)?;
    if Some(current) != expected {
        return Err(ExternalChange(Some(current)).into());
    }
    file.rewind()?;
    file.write_all(text.as_bytes())?;
    file.set_len(text.len() as u64)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_windows_cannot_both_save_against_the_same_local_file_version() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("shared.txt");
        std::fs::write(&path, "original").unwrap();
        let hash = ContentHash::new(b"original");
        let saved = std::thread::scope(|scope| {
            let first = scope.spawn(|| save_document(&path, hash, "first edit"));
            let second = scope.spawn(|| save_document(&path, hash, "second edit"));
            [first.join().unwrap(), second.join().unwrap()]
        });
        assert_eq!(saved.iter().filter(|result| result.is_ok()).count(), 1);
        assert!(matches!(
            std::fs::read_to_string(path).unwrap().as_str(),
            "first edit" | "second edit"
        ));
    }
    #[test]
    fn progress_uses_item_counts_when_byte_totals_are_unavailable() {
        let mut progress = copy::CopyProgress {
            bytes_copied: 0,
            bytes_total: 0,
            files_done: 0,
            files_total: 0,
            current_file: String::new(),
        };
        assert_eq!(progress_fraction(&progress), None);
        progress.files_done = 1;
        progress.files_total = 2;
        assert_eq!(progress_fraction(&progress), Some(0.5));
        progress.bytes_copied = 256;
        progress.bytes_total = 1024;
        assert_eq!(progress_fraction(&progress), Some(0.25));
        progress.bytes_copied = 2048;
        assert_eq!(progress_fraction(&progress), Some(1.));
    }

    #[test]
    fn save_rejects_external_changes() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("a");
        std::fs::write(&p, "external").unwrap();
        let conflict = save_document(&p, ContentHash::new(b"original"), "mine")
            .unwrap_err()
            .downcast::<ExternalChange>()
            .unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "external");
        std::fs::write(&p, "changed again").unwrap();
        let second = save_document(&p, conflict.0, "mine")
            .unwrap_err()
            .downcast::<ExternalChange>()
            .unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "changed again");
        save_document(&p, second.0, "mine").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "mine");
    }
    #[test]
    fn permanent_deletion_removes_selected_files_and_folder_contents() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("file");
        let folder = temp.path().join("folder");
        let keep = temp.path().join("keep");
        std::fs::create_dir_all(folder.join("nested")).unwrap();
        for path in [&file, &folder.join("nested/child"), &keep] {
            std::fs::write(path, "sample").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(temp.path(), folder.join("link")).unwrap();
        let op = Operation::start(
            1,
            OperationKind::DeletePermanently,
            vec![file.clone(), folder.clone()],
            PathBuf::new(),
            CopyOptions::default(),
        );
        loop {
            if let OperationEvent::Settled(result) =
                op.events.recv_timeout(Duration::from_secs(5)).unwrap()
            {
                result.unwrap();
                break;
            }
        }
        assert!(!file.exists() && !folder.exists());
        assert!(keep.is_file());
    }

    #[test]
    fn transfer_conflict_is_resolved_on_worker_and_settles() {
        let t = tempfile::tempdir().unwrap();
        let source = t.path().join("a");
        let dest = t.path().join("dest");
        std::fs::create_dir(&dest).unwrap();
        std::fs::write(&source, "new").unwrap();
        std::fs::write(dest.join("a"), "old").unwrap();
        let op = Operation::start(
            1,
            OperationKind::Copy,
            vec![source],
            dest.clone(),
            CopyOptions::default(),
        );
        loop {
            match op.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                OperationEvent::Conflict { reply, .. } => {
                    reply.send(ConflictResolution::Skip).unwrap()
                }
                OperationEvent::Settled(r) => {
                    r.unwrap();
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(std::fs::read_to_string(dest.join("a")).unwrap(), "old");
    }
    #[test]
    fn cancellation_interrupts_a_pending_conflict() {
        let t = tempfile::tempdir().unwrap();
        let source = t.path().join("a");
        let dest = t.path().join("dest");
        std::fs::create_dir(&dest).unwrap();
        std::fs::write(&source, "new").unwrap();
        std::fs::write(dest.join("a"), "old").unwrap();
        let op = Operation::start(
            1,
            OperationKind::Copy,
            vec![source],
            dest.clone(),
            CopyOptions::default(),
        );
        let mut pending_reply = None;
        loop {
            match op.events.recv_timeout(Duration::from_secs(3)).unwrap() {
                OperationEvent::Conflict { reply, .. } => {
                    pending_reply = Some(reply);
                    op.token.cancel();
                }
                OperationEvent::Settled(_) => break,
                _ => {}
            }
        }
        assert!(pending_reply.is_some());
        assert_eq!(std::fs::read_to_string(dest.join("a")).unwrap(), "old");
    }
}
