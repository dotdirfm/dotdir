mod selection;
mod undo;
pub(crate) use selection::SourceRevisions;
pub(crate) mod moves;
use crate::{
    archive::{Location, SourceStamp},
    archive_ops::{self, TransferContext},
    document::{ContentHash, ExternalChange},
    filesystems::Filesystems,
    lsp::{FileChange, MovePreparation, PreparedRename},
    remote_transfer,
};
use anyhow::{Context, bail};
use dotdir_archive_api::{ArchiveFormat, CreationOptions};
use dotdir_core::{
    copy::{self, CancelToken, ConflictResolution, CopyEvent, CopyOptions},
    move_op,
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
    CreateArchive,
}
impl OperationKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Copy => tr_static!("operations-title-copy"),
            Self::Download => tr_static!("operations-title-download"),
            Self::Upload => tr_static!("operations-title-upload"),
            Self::Move => tr_static!("operations-title-move"),
            Self::Trash => tr_static!("operations-title-move-to-trash"),
            #[cfg(target_os = "macos")]
            Self::RemoveQuarantine => tr_static!("operations-title-remove-quarantine"),
            Self::DeletePermanently => tr_static!("operations-title-delete-permanently"),
            Self::Extract => tr_static!("operations-title-extract-archive"),
            Self::DeleteEntries => tr_static!("operations-title-delete-archive-entries"),
            Self::DeleteRemote => tr_static!("operations-title-delete-remote-entries"),
            Self::Rename => tr_static!("operations-title-rename"),
            Self::CreateFolder => tr_static!("operations-title-create-folder"),
            Self::CreateFile => tr_static!("operations-title-create-file"),
            Self::CreateArchive => tr_static!("operations-title-create-archive"),
        }
    }
}
pub enum OperationEvent {
    RemovedSource(Location),
    PrepareChange(FileChange, PathBuf, mpsc::Sender<MovePreparation>),
    Committed(FileChange, PathBuf, Vec<PreparedRename>),
    PrepareLocalBatch {
        paths: moves::Paths,
        ready: mpsc::Sender<MovePreparation>,
    },
    LocalBatchCommitted {
        paths: moves::Paths,
        edits: Option<Vec<PreparedRename>>,
        reconciled: mpsc::Sender<()>,
    },
    PrepareLocalMove {
        source: PathBuf,
        destination: PathBuf,
        ready: mpsc::Sender<MovePreparation>,
    },
    LocalMoveCommitted {
        source: PathBuf,
        destination: PathBuf,
        edits: Vec<PreparedRename>,
        reconciled: mpsc::Sender<()>,
    },
    Progress(CopyEvent),
    Conflict {
        source: PathBuf,
        destination: PathBuf,
        reply: mpsc::Sender<ConflictResolution>,
    },
    #[cfg(windows)]
    DeleteLocked {
        path: PathBuf,
        message: String,
        lockers: Vec<crate::delete_lock::Locker>,
        reply: mpsc::Sender<crate::delete_lock::Resolution>,
    },
    Settled(anyhow::Result<Option<Location>>),
}
/// One foreground filesystem worker per window. The factory is deliberately
/// lazy: constructing an Operation already starts a worker.
#[derive(Default)]
pub(crate) struct TransferManager {
    active: Option<Operation>,
    history: Vec<std::sync::Arc<undo::Group>>,
    undoing: bool,
}

/// UI projection. Only the manager can consume worker events.
pub(crate) struct ActiveTransfer<'a> {
    pub id: u64,
    pub kind: OperationKind,
    pub token: &'a CancelToken,
    pub progress: &'a str,
    pub fraction: Option<f32>,
}

impl TransferManager {
    pub fn active(&self) -> Option<ActiveTransfer<'_>> {
        self.active.as_ref().map(|op| ActiveTransfer {
            id: op.id,
            kind: op.kind,
            token: &op.token,
            progress: &op.progress,
            fraction: op.fraction,
        })
    }
    pub fn start(&mut self, launch: impl FnOnce() -> Operation) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.active.is_none(),
            "Wait for the current operation to finish"
        );
        self.active = Some(launch());
        Ok(())
    }
    pub fn poll(&mut self) -> Option<(u64, OperationEvent)> {
        let op = self.active.as_mut()?;
        let event = match op.events.try_recv() {
            Ok(event) => event,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                OperationEvent::Settled(Err(anyhow::anyhow!("The operation stopped unexpectedly")))
            }
        };
        // Dropping the preparation sender releases the worker immediately.
        // Committed moves still retarget editors and notify file watchers.
        if !op.update_imports
            && matches!(
                event,
                OperationEvent::PrepareLocalMove { .. } | OperationEvent::PrepareLocalBatch { .. }
            )
        {
            return None;
        }
        match &event {
            OperationEvent::Committed(..) => op.changed = true,
            OperationEvent::LocalMoveCommitted { .. } => op.outcome.moved += 1,
            OperationEvent::LocalBatchCommitted { paths, .. } => op.outcome.moved += paths.len(),
            OperationEvent::Progress(CopyEvent::Progress(p)) => op.update_progress(p.clone()),
            OperationEvent::Progress(CopyEvent::Error { message }) => {
                op.progress.clone_from(message)
            }
            _ => {}
        }
        Some((op.id, event))
    }
    pub fn failed_imports(&mut self) {
        if let Some(op) = &mut self.active {
            op.outcome.failed_edits = true;
        }
    }

    pub fn settle(&mut self, id: u64) -> Option<Operation> {
        let op = self.active.take_if(|op| op.id == id)?;
        if std::mem::take(&mut self.undoing) {
            if op.outcome.moved > 0 || op.changed {
                self.history.pop();
            }
        } else if let Ok(Some(group)) = op.inverse.try_recv() {
            if self.history.len() == 16 {
                self.history.remove(0);
            }
            self.history.push(group);
        } else if op.outcome.moved > 0 || op.changed || matches!(op.kind, OperationKind::Copy) {
            self.history.clear();
        }
        Some(op)
    }
}

pub struct Operation {
    inverse: mpsc::Receiver<Option<std::sync::Arc<undo::Group>>>,
    changed: bool,
    pub outcome: moves::Outcome,
    update_imports: bool,
    pub id: u64,
    pub kind: OperationKind,
    pub token: CancelToken,
    pub events: mpsc::Receiver<OperationEvent>,
    pub progress: String,
    pub fraction: Option<f32>,
}
fn prepare_change(
    tx: &mpsc::Sender<OperationEvent>,
    cancel: &CancelToken,
    kind: FileChange,
    path: &Path,
) -> Vec<PreparedRename> {
    let (ready, wait) = mpsc::channel();
    let _ = tx.send(OperationEvent::PrepareChange(kind, path.into(), ready));
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let mut edits = vec![];
    while !cancel.is_cancelled() && std::time::Instant::now() < deadline {
        match wait.recv_timeout(Duration::from_millis(50)) {
            Ok(MovePreparation::Edits(batch)) => edits.push(batch),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            _ => {}
        }
    }
    edits
}
impl Operation {
    pub fn with_import_updates(mut self, enabled: bool) -> Self {
        self.update_imports = enabled;
        self
    }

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
                    dotdir_core::provenance::remove_quarantine(path).with_context(|| {
                        crate::tr!(
                            "operations-remove-quarantine-removing-quarantine-from",
                            path = path.display().to_string()
                        )
                    })?;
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

    pub fn rename(id: u64, revisions: SourceRevisions, source: PathBuf, name: String) -> Self {
        Self::spawn_located(
            id,
            OperationKind::Rename,
            move |cancel, emit, _, _events, _| {
                if cancel.is_cancelled() {
                    return Ok(None);
                }
                revisions.check(&source)?;
                emit(CopyEvent::PreparingMove {
                    source: source.clone(),
                    destination: source.with_file_name(&name),
                });
                if cancel.is_cancelled() {
                    return Ok(None);
                }
                revisions.check(&source)?;
                let destination = move_op::rename_item(&source, &name)?;
                if source != destination {
                    emit(CopyEvent::Moved {
                        source,
                        destination: destination.clone(),
                    });
                }
                Ok(Some(destination.into()))
            },
        )
    }

    pub fn create_entry(
        id: u64,
        directory: Location,
        paths: Vec<Location>,
        folder: bool,
        filesystems: Filesystems,
    ) -> Self {
        let kind = if folder {
            OperationKind::CreateFolder
        } else {
            OperationKind::CreateFile
        };
        Self::spawn_located(id, kind, move |cancel, _, _, events, recorder| {
            for path in &paths {
                if cancel.is_cancelled() {
                    return Ok(None);
                }
                match (&directory, path) {
                    (_, Location::Local(local)) => {
                        let parent = local
                            .parent()
                            .context("Enter a path with a file or folder name")?;
                        let creating = !local.try_exists()?;
                        let edits = if creating {
                            prepare_change(events, cancel, FileChange::Create, local)
                        } else {
                            vec![]
                        };
                        if cancel.is_cancelled() {
                            return Ok(None);
                        }
                        std::fs::create_dir_all(parent)?;
                        let created = if folder {
                            (if paths.len() > 1 && !creating {
                                std::fs::create_dir_all(local)
                            } else {
                                std::fs::create_dir(local)
                            })
                            .with_context(|| {
                                crate::tr!(
                                    "operations-create-entry-creating",
                                    path = local.display().to_string()
                                )
                            })?;
                            local.symlink_metadata().ok()
                        } else {
                            match OpenOptions::new().create_new(true).write(true).open(local) {
                                Ok(file) => file.metadata().ok(),
                                Err(error)
                                    if error.kind() == std::io::ErrorKind::AlreadyExists
                                        && local.is_file() =>
                                {
                                    continue;
                                }
                                Err(error) => {
                                    return Err(error).with_context(|| {
                                        crate::tr!(
                                            "operations-create-entry-creating",
                                            path = local.display().to_string()
                                        )
                                    });
                                }
                            }
                        };
                        if creating {
                            recorder.borrow_mut().created(local, created.as_ref());
                            let _ = events.send(OperationEvent::Committed(
                                FileChange::Create,
                                local.clone(),
                                edits,
                            ));
                        }
                    }
                    (Location::Provider(base), Location::Provider(remote)) => {
                        let mut parents = Vec::new();
                        let mut parent = remote.parent().context("Enter a remote filename")?;
                        while &parent != base {
                            parents.push(parent.clone());
                            parent = parent.parent().context("Invalid remote path")?;
                        }
                        for parent in parents.iter().rev() {
                            filesystems.create_remote_dir(parent, cancel)?;
                        }
                        if folder {
                            filesystems.create_remote_dir(remote, cancel)?;
                        } else {
                            filesystems.open_or_create_remote_file(remote, cancel)?;
                        }
                    }
                    (Location::Archive { member: base, .. }, Location::Archive { member, .. }) => {
                        let name = member
                            .strip_prefix(base)?
                            .to_str()
                            .context("Invalid archive entry name")?;
                        archive_ops::create_entry(
                            &directory,
                            name,
                            folder,
                            &filesystems.archive_operation(),
                            cancel,
                        )?;
                    }
                    _ => bail!("Invalid creation path"),
                }
            }
            Ok(paths.into_iter().next())
        })
    }

    pub fn update_progress(&mut self, p: copy::CopyProgress) {
        self.fraction = progress_fraction(&p);
        let mut parts = Vec::new();
        if p.files_total > 0 {
            parts.push(crate::tr!(
                "operations-update-progress-files",
                done = p.files_done,
                total = p.files_total
            ));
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
        revisions: SourceRevisions,
        sources: Vec<PathBuf>,
        destinations: Vec<PathBuf>,
        options: CopyOptions,
    ) -> Self {
        Self::spawn(id, OperationKind::Copy, move |cancel, emit, conflict| {
            revisions.check_all()?;
            copy::copy_to_directories(&sources, &destinations, &options, cancel, emit, conflict)?;
            Ok(())
        })
    }

    pub fn start(
        id: u64,
        revisions: SourceRevisions,
        kind: OperationKind,
        sources: Vec<PathBuf>,
        destination: PathBuf,
        options: CopyOptions,
    ) -> Self {
        Self::spawn_located(id, kind, move |cancel, emit, conflict, events, recorder| {
            revisions.check_all()?;
            for p in &sources {
                if p.parent().is_none() || p.file_name().is_none() {
                    anyhow::bail!("Filesystem roots cannot be transferred or removed");
                }
            }
            if sources.is_empty() {
                return Ok(None);
            }
            match kind {
                OperationKind::Copy => {
                    copy::copy_tree(&sources, &destination, &options, cancel, emit, conflict)?;
                }
                OperationKind::Move => {
                    let result = move_op::move_to(
                        &sources,
                        &destination,
                        None,
                        &options,
                        cancel,
                        emit,
                        conflict,
                    )?;
                    return Ok(result.first_destination.map(Location::from));
                }
                OperationKind::Trash | OperationKind::DeletePermanently => {
                    for (i, path) in sources.iter().enumerate() {
                        if cancel.is_cancelled() {
                            break;
                        }
                        let edits = prepare_change(events, cancel, FileChange::Delete, path);
                        if cancel.is_cancelled() {
                            break;
                        }
                        let delete = || -> anyhow::Result<()> {
                            revisions.check(path)?;
                            if matches!(kind, OperationKind::Trash) {
                                undo::trash(path, recorder)?;
                            } else {
                                remove_permanently(path)?;
                            }
                            Ok(())
                        };
                        #[cfg(windows)]
                        if !crate::delete_lock::delete_with_recovery(path, cancel, events, delete)
                            .with_context(|| format!("{}: {}", kind.title(), path.display()))?
                        {
                            break;
                        }
                        #[cfg(not(windows))]
                        delete()
                            .with_context(|| format!("{}: {}", kind.title(), path.display()))?;
                        let _ = events.send(OperationEvent::Committed(
                            FileChange::Delete,
                            path.clone(),
                            edits,
                        ));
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
            Ok(None)
        })
    }

    pub fn transfer(
        id: u64,
        revisions: SourceRevisions,
        kind: OperationKind,
        sources: Vec<Location>,
        destination: Location,
        options: CopyOptions,
        filesystems: Filesystems,
        allow_filename: bool,
    ) -> Self {
        let moving = matches!(kind, OperationKind::Move);
        let remote_source = sources
            .iter()
            .any(|source| matches!(source, Location::Provider(_)));
        let remote = remote_source || matches!(destination, Location::Provider(_));
        let label = match (&destination, moving, remote_source) {
            (_, true, _) => OperationKind::Move,
            (Location::Local(_), false, true) => OperationKind::Download,
            (Location::Provider(_), false, false) => OperationKind::Upload,
            (Location::Local(_), false, _)
                if sources.iter().any(|s| s.archive_member().is_some()) =>
            {
                OperationKind::Extract
            }
            _ => kind,
        };
        Self::spawn_located(
            id,
            label,
            move |cancel, emit, conflict, events, recorder| {
                let filesystems = filesystems.archive_operation();
                let mut directory = destination;
                let mut root_name = None;
                if allow_filename {
                    anyhow::ensure!(
                        sources.len() == 1,
                        "Choose one entry for a named destination"
                    );
                    if moving && directory == sources[0] {
                        return Ok(None);
                    }
                    let is_dir = match &directory {
                        Location::Local(path) => path.is_dir(),
                        Location::Archive { member, .. } => {
                            member.as_os_str().is_empty()
                                || directory
                                    .archive_metadata(&filesystems)?
                                    .is_some_and(|entry| entry.directory)
                        }
                        Location::Provider(path) if filesystems.can_change_remote(path) => {
                            let version = filesystems.upload_version(path, cancel)?;
                            if let Some(version) = version {
                                version.directory
                            } else {
                                // Some providers expose directories without a marker object.
                                let parent = path.parent().context("Missing destination parent")?;
                                filesystems
                                    .read_directory_cancellable(&parent, cancel)?
                                    .iter()
                                    .any(|e| e.directory && Some(e.name.as_str()) == path.name())
                            }
                        }
                        Location::Provider(_) => true,
                    };
                    if !is_dir {
                        let name = directory.label();
                        anyhow::ensure!(crate::model::valid_name(&name), "Enter a valid filename");
                        root_name = Some(name);
                        directory = directory
                            .parent()
                            .context("Choose a destination with a parent folder")?;
                    }
                }
                revisions.check_all()?;
                if let Location::Local(path) = &directory {
                    if !remote && sources.iter().all(|s| s.local().is_some()) {
                        let paths = sources
                            .iter()
                            .map(|s| s.local().unwrap().to_owned())
                            .collect::<Vec<_>>();
                        let name = root_name.as_deref().map(std::ffi::OsStr::new);
                        if moving {
                            return moves::run(
                                &paths, path, name, &options, cancel, emit, conflict, events,
                                recorder,
                            );
                        }
                        copy::copy_to(
                            &paths,
                            std::slice::from_ref(path),
                            name,
                            &options,
                            cancel,
                            emit,
                            conflict,
                        )?;
                        return Ok(None);
                    }
                    std::fs::create_dir_all(path).with_context(|| {
                        crate::tr!(
                            "operations-transfer-creating",
                            path = path.display().to_string()
                        )
                    })?;
                }
                let moved = std::cell::OnceCell::new();
                let ctx = TransferContext {
                    removed: &|path| {
                        let _ = events.send(OperationEvent::RemovedSource(path));
                    },
                    moved: &|path| {
                        let _ = moved.set(path);
                    },
                    root_name: root_name.as_deref(),
                    remove_quarantine: !moving && options.remove_quarantine,
                    filesystems: &filesystems,
                    cancel,
                    emit,
                    conflict,
                };
                if remote {
                    remote_transfer::transfer(
                        sources,
                        &directory,
                        moving,
                        options.conflict_policy,
                        &ctx,
                    )?;
                    return Ok(moved.into_inner());
                }
                let destination = directory;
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
                }?;
                Ok(moved.into_inner())
            },
        )
    }

    pub fn delete_remote(id: u64, sources: Vec<Location>, filesystems: Filesystems) -> Self {
        Self::spawn(
            id,
            OperationKind::DeleteRemote,
            move |cancel, emit, conflict| {
                remote_transfer::delete(
                    sources,
                    &TransferContext {
                        removed: &|_| {},
                        moved: &|_| {},
                        root_name: None,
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

    pub fn delete_entries(
        id: u64,
        revisions: SourceRevisions,
        sources: Vec<Location>,
        filesystems: Filesystems,
    ) -> Self {
        Self::spawn(id, OperationKind::DeleteEntries, move |cancel, _, _| {
            revisions.check_all()?;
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
                    removed: &|_| {},
                    moved: &|_| {},
                    root_name: None,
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
        Self::spawn_located(id, kind, move |cancel, emit, conflict, _events, _| {
            work(cancel, emit, conflict).map(|()| None)
        })
    }

    fn spawn_located(
        id: u64,
        kind: OperationKind,
        work: impl FnOnce(
            &CancelToken,
            &dyn Fn(CopyEvent),
            &dyn Fn(&Path, &Path) -> ConflictResolution,
            &mpsc::Sender<OperationEvent>,
            &std::cell::RefCell<undo::Recorder>,
        ) -> anyhow::Result<Option<Location>>
        + Send
        + 'static,
    ) -> Self {
        let (done, inverse) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let token = CancelToken::new();
        let cancel = token.clone();
        std::thread::spawn(move || {
            // Only wait for preparation once per folder pair when no extension subscribes.
            let unobserved = std::cell::RefCell::new(None::<(PathBuf, PathBuf)>);
            let staged = std::cell::RefCell::new(Vec::new());
            let recorder = std::cell::RefCell::new(undo::Recorder::default());
            let emit = |event| {
                if let CopyEvent::Published { path, meta } = &event {
                    if matches!(kind, OperationKind::Copy) {
                        recorder.borrow_mut().created(path, meta.as_ref());
                    }
                    return;
                }
                recorder.borrow_mut().observe(&event);
                if let CopyEvent::PreparingMove {
                    source,
                    destination,
                } = event
                {
                    staged.borrow_mut().clear();
                    let parents = source.parent().zip(destination.parent());
                    if unobserved
                        .borrow()
                        .as_ref()
                        .is_some_and(|(a, b)| parents == Some((a.as_path(), b.as_path())))
                    {
                        return;
                    }
                    let parents = parents.map(|(a, b)| (a.to_owned(), b.to_owned()));
                    let (ready, wait) = mpsc::channel();
                    let _ = tx.send(OperationEvent::PrepareLocalMove {
                        source,
                        destination,
                        ready,
                    });
                    let deadline = std::time::Instant::now() + Duration::from_secs(15);
                    let mut observed = false;
                    while !cancel.is_cancelled() && std::time::Instant::now() < deadline {
                        match wait.recv_timeout(Duration::from_millis(50)) {
                            Ok(MovePreparation::Listening) => observed = true,
                            Ok(MovePreparation::Edits(edits)) => staged.borrow_mut().push(edits),
                            Err(mpsc::RecvTimeoutError::Disconnected) => {
                                *unobserved.borrow_mut() = if observed { None } else { parents };
                                break;
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                        }
                    }
                } else if let CopyEvent::Moved {
                    source,
                    destination,
                } = event
                {
                    // Preparing another move against the same importer before
                    // these edits land would capture a stale revision.
                    let (reconciled, wait) = mpsc::channel();
                    let edits = staged.take();
                    let needs_edits = !edits.is_empty();
                    let _ = tx.send(OperationEvent::LocalMoveCommitted {
                        source,
                        destination,
                        edits,
                        reconciled,
                    });
                    if needs_edits {
                        // Closing the window drops the reply and releases us.
                        // A cancelled transfer still owes edits for committed files.
                        let _ = wait.recv();
                    }
                } else {
                    let _ = tx.send(OperationEvent::Progress(event));
                }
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
            let _awake = crate::power::file_operation();
            let result = work(&cancel, &emit, &conflict, &tx, &recorder);
            let _ = done.send(recorder.into_inner().finish());
            let _ = tx.send(OperationEvent::Settled(result));
        });
        Self {
            id,
            kind,
            token,
            events,
            inverse,
            changed: false,
            outcome: Default::default(),
            update_imports: true,
            progress: tr_static!("operations-spawn-located-working").into(),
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
    save_bytes(path, expected, text.as_bytes())
}
pub fn save_bytes(
    path: &Path,
    expected: impl Into<Option<ContentHash>>,
    text: &[u8],
) -> anyhow::Result<()> {
    save_with(path, expected.into(), |file| file.write_all(text))
}

fn save_with(
    path: &Path,
    expected: Option<ContentHash>,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> anyhow::Result<()> {
    let _guard = LOCAL_SAVE_LOCK.lock().unwrap();
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1 | 4); // Allow replacement, exclude concurrent writers.
    }
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if expected.is_some() {
                return Err(ExternalChange(None).into());
            }
            let mut staged = tempfile::NamedTempFile::new_in(
                path.parent().context("Missing destination folder")?,
            )?;
            write(staged.as_file_mut())?;
            staged.as_file().sync_all()?;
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
    dotdir_core::replacement::replace_existing(
        path,
        &file.try_clone()?,
        |out| Ok(write(out)?),
        |_| {
            file.rewind()?;
            let latest = ContentHash::from_file(&mut file)?;
            if latest != current {
                return Err(ExternalChange(Some(latest)).into());
            }
            stamp.check(path)?;
            Ok(())
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabling_imports_skips_preparation_but_keeps_move_notification() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("types.ts");
        std::fs::write(&source, "").unwrap();
        let mut manager = TransferManager::default();
        manager
            .start(|| {
                Operation::rename(
                    1,
                    SourceRevisions::capture([source.clone()]).unwrap(),
                    source.clone(),
                    "renamed.ts".into(),
                )
                .with_import_updates(false)
            })
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            assert!(std::time::Instant::now() < deadline);
            match manager.poll() {
                Some((
                    _,
                    OperationEvent::LocalMoveCommitted {
                        destination, edits, ..
                    },
                )) => {
                    assert!(edits.is_empty());
                    assert!(destination.exists());
                    break;
                }
                None => std::thread::sleep(Duration::from_millis(2)),
                _ => panic!("expected only a committed move"),
            }
        }
    }

    #[test]
    fn foreground_worker_rejects_overlap_and_stale_settlement() {
        let mut manager = TransferManager::default();
        let (tx, events) = mpsc::channel();
        manager
            .start(|| Operation {
                id: 2,
                inverse: mpsc::channel().1,
                changed: false,
                outcome: Default::default(),
                update_imports: true,
                kind: OperationKind::Copy,
                token: CancelToken::new(),
                events,
                progress: String::new(),
                fraction: None,
            })
            .unwrap();
        assert!(
            manager
                .start(|| panic!("must not launch a second worker"))
                .is_err()
        );
        assert!(manager.settle(1).is_none());
        assert!(manager.poll().is_none());
        drop(tx);
        assert!(matches!(
            manager.poll(),
            Some((2, OperationEvent::Settled(Err(_))))
        ));
        assert!(manager.settle(2).is_some());
        assert!(manager.poll().is_none());
    }

    #[test]
    fn move_waits_for_importer_before_next_preparation_and_settlement() {
        let operation = Operation::spawn(1, OperationKind::Move, |_, emit, _| {
            for name in ["types.ts", "other.ts"] {
                let source = PathBuf::from(name);
                let destination = PathBuf::from("model").join(name);
                emit(CopyEvent::PreparingMove {
                    source: source.clone(),
                    destination: destination.clone(),
                });
                emit(CopyEvent::Moved {
                    source,
                    destination,
                });
            }
            Ok(())
        });
        let event = || {
            operation
                .events
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
        };
        for index in 0..2 {
            let OperationEvent::PrepareLocalMove { ready, .. } = event() else {
                panic!("expected preparation")
            };
            ready.send(MovePreparation::Listening).unwrap();
            ready
                .send(MovePreparation::Edits(PreparedRename::empty_for_test()))
                .unwrap();
            drop(ready);
            let OperationEvent::LocalMoveCommitted { reconciled, .. } = event() else {
                panic!("expected commit")
            };
            assert!(matches!(
                operation.events.recv_timeout(Duration::from_millis(50)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ));
            if index == 0 {
                reconciled.send(()).unwrap();
            } else {
                drop(reconciled);
            }
        }
        assert!(matches!(event(), OperationEvent::Settled(Ok(_))));
    }

    #[test]
    fn move_events_report_only_committed_paths_after_conflict_resolution() {
        let temp = tempfile::tempdir().unwrap();
        let dest = temp.path().join("dest");
        std::fs::create_dir(&dest).unwrap();
        let names = ["rename.txt", "skip.txt", "cancel.txt"];
        let sources: Vec<_> = names
            .iter()
            .map(|name| {
                let path = temp.path().join(name);
                std::fs::write(&path, "source").unwrap();
                std::fs::write(dest.join(name), "existing").unwrap();
                Location::from(path)
            })
            .collect();
        let operation = Operation::transfer(
            1,
            Default::default(),
            OperationKind::Move,
            sources,
            dest.clone().into(),
            Default::default(),
            Filesystems::new(Default::default()),
            false,
        );
        let mut moved = Vec::new();
        loop {
            match operation
                .events
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
            {
                OperationEvent::Conflict { source, reply, .. } => {
                    let resolution = match source.file_name().unwrap().to_str().unwrap() {
                        "rename.txt" => ConflictResolution::Rename("actual.txt".into()),
                        "skip.txt" => ConflictResolution::Skip,
                        "cancel.txt" => ConflictResolution::Cancel,
                        other => panic!("Unexpected conflict for {other}"),
                    };
                    reply.send(resolution).unwrap();
                }
                OperationEvent::LocalMoveCommitted {
                    source,
                    destination,
                    ..
                } => moved.push((source, destination)),
                OperationEvent::Settled(_) => break,
                _ => {}
            }
        }
        assert_eq!(
            moved,
            vec![(temp.path().join(names[0]), dest.join("actual.txt"))]
        );
        assert_eq!(
            std::fs::read_to_string(dest.join("actual.txt")).unwrap(),
            "source"
        );
        for name in &names[1..] {
            assert!(temp.path().join(name).exists());
        }
        for name in names {
            assert_eq!(
                std::fs::read_to_string(dest.join(name)).unwrap(),
                "existing"
            );
        }
    }

    #[test]
    fn transfer_creates_parent_directories_and_honors_filename_intent() {
        let temp = tempfile::tempdir().unwrap();
        let original = temp.path().join("original.txt");
        std::fs::write(&original, b"sample").unwrap();
        let filesystems = Filesystems::new(Default::default());
        let transfer = |kind, source: &Path, dest: &Path, named| {
            let operation = Operation::transfer(
                1,
                Default::default(),
                kind,
                vec![source.into()],
                dest.into(),
                Default::default(),
                filesystems.clone(),
                named,
            );
            loop {
                match operation
                    .events
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                {
                    OperationEvent::Settled(result) => break result,
                    OperationEvent::Conflict { .. } => panic!("unexpected conflict"),
                    _ => {}
                }
            }
        };
        let folder = temp.path().join("missing/dir");
        transfer(OperationKind::Copy, &original, &folder, false).unwrap();
        let copied = folder.join("original.txt");
        assert_eq!(std::fs::read(&copied).unwrap(), b"sample");
        let named = temp.path().join("new/parent/renamed.txt");
        transfer(OperationKind::Copy, &original, &named, true).unwrap();
        assert_eq!(std::fs::read(&named).unwrap(), b"sample");
        let next = temp.path().join("moved/new");
        assert_eq!(
            transfer(OperationKind::Move, &named, &next, false).unwrap(),
            Some(next.join("renamed.txt").into())
        );
        let target = temp.path().join("another/new/moved.txt");
        assert_eq!(
            transfer(OperationKind::Move, &copied, &target, true).unwrap(),
            Some(target.clone().into())
        );
        assert!(target.is_file() && !copied.exists());
        let inside = folder.join("should/not/exist");
        assert!(transfer(OperationKind::Copy, &folder, &inside, false).is_err());
        assert!(!folder.join("should").exists());
    }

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
    fn partial_write_and_concurrent_edit_leave_disk_contents_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc");
        std::fs::write(&path, "original").unwrap();
        let expected = Some(ContentHash::new(b"original"));
        assert!(
            save_with(&path, expected, |out| {
                out.write_all(b"partial")?;
                Err(std::io::ErrorKind::StorageFull.into())
            })
            .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        #[cfg(unix)]
        {
            assert!(
                save_with(&path, expected, |out| {
                    out.write_all(b"mine")?;
                    std::fs::write(&path, "external")
                })
                .is_err()
            );
            assert_eq!(std::fs::read(&path).unwrap(), b"external");
        }
    }

    #[cfg(unix)]
    #[test]
    fn save_follows_symlink_preserves_mode_and_refuses_hard_links() {
        use std::{
            fs,
            os::unix::fs::{PermissionsExt, symlink},
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc");
        let link = dir.path().join("link");
        fs::write(&path, "original").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o750)).unwrap();
        symlink("doc", &link).unwrap();
        save_document(&link, ContentHash::new(b"original"), "updated").unwrap();
        assert!(link.is_symlink());
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o750
        );
        fs::hard_link(&path, dir.path().join("alias")).unwrap();
        assert!(save_document(&path, ContentHash::new(b"updated"), "broken").is_err());
        assert_eq!(fs::read(path).unwrap(), b"updated");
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
    fn delete_rechecks_after_extension_preparation() {
        for kind in [OperationKind::Trash, OperationKind::DeletePermanently] {
            let temp = tempfile::tempdir().unwrap();
            let source = temp.path().join("selected");
            std::fs::write(&source, "selected").unwrap();
            let revisions = SourceRevisions::capture([source.clone()]).unwrap();
            let operation = Operation::start(
                1,
                revisions,
                kind,
                vec![source.clone()],
                PathBuf::new(),
                CopyOptions::default(),
            );
            let mut prepared = false;
            loop {
                match operation
                    .events
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                {
                    OperationEvent::PrepareChange(_, path, ready) => {
                        assert_eq!(path, source);
                        std::fs::rename(&source, temp.path().join("original")).unwrap();
                        std::fs::write(&source, "replacement").unwrap();
                        prepared = true;
                        drop(ready);
                    }
                    OperationEvent::Committed(..) => panic!("stale deletion committed"),
                    OperationEvent::Settled(result) => {
                        assert!(prepared && result.is_err());
                        break;
                    }
                    _ => {}
                }
            }
            assert_eq!(std::fs::read(source).unwrap(), b"replacement");
        }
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
            SourceRevisions::capture([file.clone(), folder.clone()]).unwrap(),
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
            Default::default(),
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
            Default::default(),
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

#[cfg(test)]
mod remote_transfer_tests {
    use super::*;
    use crate::extension_logs::ExtensionLogs;
    use crate::filesystems::ProviderPath;
    use dotdir_core::copy::{CancelToken, ConflictPolicy, CopyOptions};
    use std::fs;

    #[test]
    #[ignore = "requires local writable servers configured in DOTDIR_TEST_LOCAL_TRANSFERS"]
    fn transfers_and_deletes_between_local_protocol_servers() {
        let config = std::env::var_os("DOTDIR_TEST_LOCAL_TRANSFERS").unwrap();
        let profiles: Vec<dotdir_remote::Profile> =
            serde_json::from_slice(&fs::read(config).unwrap()).unwrap();
        for profile in &profiles {
            assert!(
                profile
                    .endpoint()
                    .split_once("://")
                    .unwrap()
                    .1
                    .starts_with("127.0.0.1:")
            );
        }
        let scratch = tempfile::tempdir().unwrap();
        let mut filesystems = Filesystems::new(ExtensionLogs::default());
        filesystems.set_remote_profiles(&profiles, &scratch.path().join("settings.json"));
        filesystems
            .use_test_remote_credentials(&profiles, "local-test-only")
            .unwrap();
        let local = scratch.path().join("workspace");
        fs::create_dir(&local).unwrap();
        let bytes = b"DotDir streaming transfer fixture";
        fs::write(local.join("example.txt"), bytes).unwrap();
        fs::write(local.join("empty.txt"), []).unwrap();
        let wait = |operation: Operation| loop {
            match operation
                .events
                .recv_timeout(Duration::from_secs(40))
                .unwrap()
            {
                OperationEvent::Settled(result) => break result.map(|_| ()),
                OperationEvent::Conflict { .. } => panic!("Unexpected conflict prompt"),
                _ => {}
            }
        };
        let transfer = |kind, from: Location, to: Location, policy| {
            wait(Operation::transfer(
                1,
                Default::default(),
                kind,
                vec![from],
                to,
                CopyOptions {
                    conflict_policy: policy,
                    ..Default::default()
                },
                filesystems.clone(),
                false,
            ))
        };
        let cancel = CancelToken::new();
        let root = |profile: &dotdir_remote::Profile| {
            ProviderPath::root(&profile.protocol).child(profile.name.clone())
        };
        let read = |file: &ProviderPath| filesystems.read_file(file, bytes.len(), &cancel).unwrap();

        for profile in &profiles {
            let root = root(profile);
            let base = root.child(format!(
                "transfer-{}-{}",
                profile.name,
                scratch.path().file_name().unwrap().to_string_lossy()
            ));
            transfer(
                OperationKind::Copy,
                local.clone().into(),
                Location::Provider(base.clone()),
                ConflictPolicy::Ask,
            )
            .unwrap_or_else(|e| panic!("{} upload: {e:#}", profile.name));
            let source = base.child("workspace".into()).child("example.txt".into());
            let first = base.child("first".into());
            let second = base.child("second".into());
            transfer(
                OperationKind::Copy,
                Location::Provider(source.clone()),
                Location::Provider(first.clone()),
                ConflictPolicy::Ask,
            )
            .unwrap_or_else(|e| panic!("{} copy: {e:#}", profile.name));
            let copied = first.child("example.txt".into());
            assert_eq!(read(&copied), bytes);
            transfer(
                OperationKind::Move,
                Location::Provider(source.clone()),
                Location::Provider(first.clone()),
                ConflictPolicy::Skip,
            )
            .unwrap();
            assert_eq!(read(&source), bytes);
            assert!(
                transfer(
                    OperationKind::Move,
                    Location::Provider(copied.clone()),
                    Location::Provider(first),
                    ConflictPolicy::Overwrite
                )
                .is_err()
            );
            transfer(
                OperationKind::Move,
                Location::Provider(copied.clone()),
                Location::Provider(second.clone()),
                ConflictPolicy::Ask,
            )
            .unwrap_or_else(|e| panic!("{} move: {e:#}", profile.name));
            assert!(
                filesystems
                    .upload_version(&copied, &cancel)
                    .unwrap()
                    .is_none()
            );
            assert_eq!(read(&second.child("example.txt".into())), bytes);
            wait(Operation::delete_remote(
                1,
                vec![Location::Provider(second.clone())],
                filesystems.clone(),
            ))
            .unwrap_or_else(|e| panic!("{} delete: {e:#}", profile.name));
            assert!(
                filesystems
                    .upload_version(&second, &cancel)
                    .unwrap()
                    .is_none()
            );
            if profile.protocol == "webdav" {
                let folder = base.child("workspace".into());
                let destination = base.child("folder-move".into());
                transfer(
                    OperationKind::Move,
                    Location::Provider(folder.clone()),
                    Location::Provider(destination.clone()),
                    ConflictPolicy::Ask,
                )
                .unwrap();
                assert!(
                    filesystems
                        .upload_version(&folder, &cancel)
                        .unwrap()
                        .is_none()
                );
                assert_eq!(
                    read(
                        &destination
                            .child("workspace".into())
                            .child("example.txt".into())
                    ),
                    bytes
                );
            }
            println!("{} upload, copy, move, and delete passed", profile.name);
        }

        let pairs: Vec<_> = profiles
            .windows(2)
            .map(|pair| [&pair[0], &pair[1]])
            .collect();
        for pair in pairs {
            let first = root(&pair[0]).child(format!(
                "stream-{}",
                scratch.path().file_name().unwrap().to_string_lossy()
            ));
            let second = root(&pair[1]).child(format!(
                "stream-{}",
                scratch.path().file_name().unwrap().to_string_lossy()
            ));
            // Adjacent profiles may target the same fixture on distinct protocols.
            let second = second.child(pair[1].name.clone());
            let file = local.join("example.txt");
            transfer(
                OperationKind::Copy,
                file.into(),
                Location::Provider(first.clone()),
                ConflictPolicy::Ask,
            )
            .unwrap();
            let source = first.child("example.txt".into());
            transfer(
                OperationKind::Move,
                Location::Provider(source.clone()),
                Location::Provider(second.clone()),
                ConflictPolicy::Overwrite,
            )
            .unwrap_or_else(|e| panic!("{} to {}: {e:#}", pair[0].name, pair[1].name));
            assert!(
                filesystems
                    .upload_version(&source, &cancel)
                    .unwrap()
                    .is_none()
            );
            assert_eq!(read(&second.child("example.txt".into())), bytes);
            println!("{} to {} streamed move passed", pair[0].name, pair[1].name);
        }
    }
}

#[cfg(test)]
mod download_tests {
    use super::*;
    use crate::remote_transfer::transfer;
    use crate::{
        extension_logs::ExtensionLogs,
        filesystems::{Filesystems, ProviderPath},
    };
    use anyhow::Result;
    use dotdir_core::copy::{CancelToken, ConflictPolicy, ConflictResolution};
    use std::io::{Read, Seek, SeekFrom};

    fn download(
        sources: Vec<Location>,
        destination: &Path,
        policy: ConflictPolicy,
        ctx: &TransferContext<'_>,
    ) -> Result<()> {
        transfer(sources, &Location::from(destination), false, policy, ctx)
    }

    #[test]
    #[ignore = "requires the anonymous test WebDAV server in DOTDIR_TEST_WEBDAV"]
    fn previews_and_downloads_a_remote_folder() {
        let scratch = tempfile::tempdir().unwrap();
        let profile: dotdir_remote::Profile = serde_json::from_value(serde_json::json!({
            "protocol": "webdav",
            "name": "fixture",
            "endpoint": std::env::var("DOTDIR_TEST_WEBDAV").unwrap(),
        }))
        .unwrap();
        let mut filesystems = Filesystems::new(ExtensionLogs::default());
        filesystems.set_remote_profiles(&[profile], &scratch.path().join("settings.json"));
        let folder = ProviderPath::root("webdav")
            .child("fixture".into())
            .child("folder".into());
        let file = Location::Provider(folder.child("sample.bin".into()));
        let cancel = CancelToken::new();
        let ctx = TransferContext {
            removed: &|_| {},
            moved: &|_| {},
            root_name: None,
            remove_quarantine: false,
            filesystems: &filesystems,
            cancel: &cancel,
            emit: &|_| {},
            conflict: &|_, _| ConflictResolution::Overwrite,
        };
        let mut preview = file.open_seekable(&filesystems, &cancel).unwrap();
        preview.seek(SeekFrom::End(-17)).unwrap();
        let mut suffix = [0; 17];
        preview.read_exact(&mut suffix).unwrap();

        let expected: Vec<_> = (0..2 * 1024 * 1024 + 17).map(|i| (i % 251) as u8).collect();
        assert_eq!(suffix, expected[expected.len() - 17..]);
        let download_folder = || vec![Location::Provider(folder.clone())];
        download(download_folder(), scratch.path(), ConflictPolicy::Ask, &ctx).unwrap();
        let output = scratch.path().join("folder/sample.bin");
        assert_eq!(std::fs::read(&output).unwrap(), expected);

        std::fs::write(&output, "existing file").unwrap();
        download(
            download_folder(),
            scratch.path(),
            ConflictPolicy::Skip,
            &ctx,
        )
        .unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), b"existing file");
        cancel.cancel();
        download(
            download_folder(),
            scratch.path(),
            ConflictPolicy::Overwrite,
            &ctx,
        )
        .unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), b"existing file");
    }
}
