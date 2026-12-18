//! A rename participant can propose one edit for a whole selection. Such
//! edits are indivisible. A failed second move must never rewrite imports
//! for files which are still in their original location.
use super::*;
use std::cell::{Cell, RefCell};

pub(crate) type Paths = Vec<(PathBuf, PathBuf)>;

#[derive(Default)]
pub(crate) struct Outcome {
    pub moved: usize,
    pub failed_edits: bool,
}

impl Outcome {
    pub fn status(&self, cancelled: bool, failed: bool) -> Option<String> {
        if self.moved == 0 {
            return None;
        }
        let reason = match (cancelled, failed, self.failed_edits) {
            (true, _, true) => tr_static!("moves-status-cancelled-import-updates-incomplete"),
            (_, true, true) => tr_static!("moves-status-move-and-import-updates-incomplete"),
            (_, _, true) => "import updates incomplete",
            (true, _, _) => "cancelled",
            (_, true, _) => tr_static!("moves-status-move-incomplete"),
            _ => return None,
        };
        Some(crate::tr!(
            "moves-status-moved",
            path = self.moved.to_string(),
            reason = reason.to_string()
        ))
    }
}

struct Batch {
    planned: Paths,
    edits: Vec<PreparedRename>,
    committed: RefCell<Paths>,
}

impl Batch {
    fn prepare(
        paths: &[PathBuf],
        dir: &Path,
        cancel: &CancelToken,
        tx: &mpsc::Sender<OperationEvent>,
    ) -> anyhow::Result<Option<Self>> {
        if paths.len() < 2 || paths.iter().any(|p| p.parent() != paths[0].parent()) {
            return Ok(None);
        }
        let mut planned = vec![];
        let mut originals = vec![];
        for path in paths {
            let dest = dir.join(path.file_name().context("Missing file name")?);
            if !matches!(dest.symlink_metadata(), Err(e) if e.kind()==std::io::ErrorKind::NotFound)
            {
                return Ok(None);
            }
            originals.push(path.symlink_metadata()?);
            planned.push((path.clone(), dest));
        }
        let (ready, wait) = mpsc::channel();
        tx.send(OperationEvent::PrepareLocalBatch {
            paths: planned.clone(),
            ready,
        })
        .map_err(|_| anyhow::anyhow!("Window closed"))?;
        let mut listening = false;
        let mut edits = vec![];
        let start = std::time::Instant::now();
        while !cancel.is_cancelled() {
            match wait.recv_timeout(Duration::from_millis(50)) {
                Ok(MovePreparation::Listening) => listening = true,
                Ok(MovePreparation::Edits(edit)) => edits.push(edit),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => anyhow::ensure!(
                    start.elapsed() < Duration::from_secs(15),
                    "Timed out preparing import updates"
                ),
            }
        }
        for (path, meta) in paths.iter().zip(originals) {
            dotdir_core::replacement::Expected::Existing(&meta)
                .check(path)
                .with_context(|| {
                    crate::tr!(
                        "moves-prepare-move-source-changed",
                        path = path.display().to_string()
                    )
                })?;
        }
        Ok(listening.then(|| Self {
            planned,
            edits,
            committed: Default::default(),
        }))
    }
}

pub(super) fn run(
    paths: &[PathBuf],
    dir: &Path,
    name: Option<&std::ffi::OsStr>,
    options: &CopyOptions,
    cancel: &CancelToken,
    emit: &dyn Fn(CopyEvent),
    conflict: &dyn Fn(&Path, &Path) -> ConflictResolution,
    tx: &mpsc::Sender<OperationEvent>,
    recorder: &RefCell<undo::Recorder>,
) -> anyhow::Result<Option<Location>> {
    let Some(batch) = Batch::prepare(paths, dir, cancel, tx)? else {
        return Ok(
            move_op::move_to(paths, dir, name, options, cancel, emit, conflict)?
                .first_destination
                .map(Location::from),
        );
    };
    let late_conflict = Cell::new(false);
    let result = move_op::move_to(
        paths,
        dir,
        name,
        &CopyOptions {
            conflict_policy: copy::ConflictPolicy::Ask,
            ..options.clone()
        },
        cancel,
        &|event| {
            recorder.borrow_mut().observe(&event);
            match event {
                CopyEvent::PreparingMove { .. } => {}
                CopyEvent::Moved {
                    source,
                    destination,
                } => batch.committed.borrow_mut().push((source, destination)),
                event => emit(event),
            }
        },
        &|_, _| {
            late_conflict.set(true);
            ConflictResolution::Cancel
        },
    );
    let paths = batch.committed.into_inner();
    if !paths.is_empty() {
        let complete = paths == batch.planned;
        let edits = if complete { Some(batch.edits) } else { None };
        let (reconciled, wait) = mpsc::channel();
        let _ = tx.send(OperationEvent::LocalBatchCommitted {
            paths,
            edits,
            reconciled,
        });
        let _ = wait.recv();
    }
    anyhow::ensure!(
        !late_conflict.get(),
        "A move destination appeared during preparation"
    );
    Ok(result?.first_destination.map(Location::from))
}

#[test]
fn batch_reconciles_only_committed_paths_and_reports_partial_outcomes() {
    for fail_second in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("model");
        std::fs::create_dir(&out).unwrap();
        let paths = ["one", "two"].map(|name| tmp.path().join(name));
        for p in &paths {
            std::fs::write(p, "source").unwrap();
        }
        let mut manager = TransferManager::default();
        manager
            .start(|| {
                Operation::transfer(
                    1,
                    Default::default(),
                    OperationKind::Move,
                    paths.iter().cloned().map(Location::from).collect(),
                    out.clone().into(),
                    CopyOptions {
                        conflict_policy: copy::ConflictPolicy::Overwrite,
                        ..Default::default()
                    },
                    Filesystems::new(Default::default()),
                    false,
                )
            })
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut reconciled_once = false;
        loop {
            assert!(std::time::Instant::now() < deadline);
            let Some((id, event)) = manager.poll() else {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };
            match event {
                OperationEvent::PrepareLocalBatch { paths, ready } => {
                    assert_eq!(paths.len(), 2);
                    if fail_second {
                        std::fs::write(out.join("two"), "late").unwrap();
                    }
                    ready.send(MovePreparation::Listening).unwrap();
                    ready
                        .send(MovePreparation::Edits(PreparedRename::empty_for_test()))
                        .unwrap();
                }
                OperationEvent::LocalBatchCommitted {
                    paths,
                    edits,
                    reconciled,
                } => {
                    assert!(!reconciled_once);
                    reconciled_once = true;
                    assert_eq!(paths.len(), if fail_second { 1 } else { 2 });
                    assert_eq!(edits.is_none(), fail_second);
                    if fail_second {
                        manager.failed_imports();
                    }
                    reconciled.send(()).unwrap();
                }
                OperationEvent::Settled(result) => {
                    let done = manager.settle(id).unwrap();
                    assert!(reconciled_once);
                    assert_eq!(result.is_err(), fail_second);
                    assert_eq!(
                        done.outcome.status(false, result.is_err()).is_some(),
                        fail_second
                    );
                    break;
                }
                OperationEvent::Progress(_) => {}
                _ => panic!("unexpected individual operation"),
            }
        }
        if fail_second {
            assert_eq!(std::fs::read(out.join("two")).unwrap(), b"late");
            assert!(paths[1].exists());
        }
    }
}
