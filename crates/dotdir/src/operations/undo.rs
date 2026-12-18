//! Per-window inverse moves. Never remove a destination, even when a late
//! conflict appears between preflight and publication.
use super::*;
use anyhow::{Result, ensure};
use std::{fs, io, sync::Arc};

#[derive(Default)]
pub(super) struct Recorder {
    pending: Option<(PathBuf, PathBuf, fs::Metadata)>,
    entries: Vec<Entry>,
    blocked: bool,
    remaining: Option<usize>,
}

struct Entry {
    original: PathBuf,
    current: PathBuf,
    revision: fs::Metadata,
    #[cfg(windows)]
    identity: same_file::Handle,
    created: bool,
    parents: [Parent; 2],
    children: SourceRevisions,
}
pub(crate) struct Group(Vec<Entry>);

#[cfg(windows)]
fn identity(path: &Path) -> Result<same_file::Handle> {
    use std::os::windows::fs::OpenOptionsExt;
    // Open the reparse point itself, including for directory junctions.
    let file = fs::OpenOptions::new()
        .access_mode(0x80)
        .custom_flags(0x0020_0000 | 0x0200_0000)
        .open(path)?;
    Ok(same_file::Handle::from_file(file)?)
}

fn vacant(p: &Path) -> bool {
    matches!(p.symlink_metadata(),Err(e) if e.kind()==io::ErrorKind::NotFound)
}
fn same(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (a.dev(), a.ino()) != (b.dev(), b.ino()) {
            return false;
        }
    }
    a.file_type() == b.file_type()
        && (a.is_dir() || (a.len() == b.len() && a.modified().ok() == b.modified().ok()))
        && a.created().ok() == b.created().ok()
}

#[cfg(unix)]
type Parent = (u64, u64);
#[cfg(not(unix))]
type Parent = same_file::Handle;
fn parent(path: &Path) -> Result<Parent> {
    let dir = path.parent().context("parent")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = dir.metadata()?;
        Ok((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    Ok(same_file::Handle::from_path(dir)?)
}

fn parents(a: &Path, b: &Path) -> Result<[Parent; 2]> {
    Ok([parent(a)?, parent(b)?])
}

fn descendants(root: &Path, remaining: &mut usize) -> Result<SourceRevisions> {
    let mut paths = Vec::new();
    let mut queue = vec![root.to_owned()];
    while let Some(path) = queue.pop() {
        for child in fs::read_dir(path)? {
            let child = child?;
            ensure!(*remaining > 0, "tree too large");
            *remaining -= 1;
            if child.file_type()?.is_dir() {
                queue.push(child.path());
            }
            paths.push(child.path());
        }
    }
    Ok(SourceRevisions::capture(paths)?)
}

impl Recorder {
    pub(super) fn observe(&mut self, event: &CopyEvent) {
        if self.blocked {
            return;
        }
        match event {
            CopyEvent::PreparingMove {
                source,
                destination,
            } => {
                self.pending = source
                    .symlink_metadata()
                    .ok()
                    .filter(|_| vacant(destination))
                    .map(|m| (source.clone(), destination.clone(), m));
            }
            CopyEvent::Moved {
                source,
                destination,
            } => {
                if self.record(source, destination).is_err() {
                    self.blocked = true;
                    self.entries.clear()
                }
            }
            _ => {}
        }
    }
    fn record(&mut self, a: &Path, b: &Path) -> Result<()> {
        let (src, dst, meta) = self.pending.take().context("untracked")?;
        ensure!(
            src == a && dst == b && vacant(a) && self.entries.len() < 128,
            "unsafe move"
        );
        let revision = b.symlink_metadata()?;
        ensure!(same(&meta, &revision), "changed");
        let children = if revision.is_dir() {
            descendants(b, self.remaining.get_or_insert(10000))?
        } else {
            SourceRevisions::default()
        };
        self.entries.push(Entry {
            #[cfg(windows)]
            identity: identity(b)?,
            original: src,
            created: false,
            current: dst,
            revision,
            parents: parents(a, b)?,
            children,
        });
        Ok(())
    }
    pub(super) fn created(&mut self, path: &Path, meta: Option<&fs::Metadata>) {
        if self.blocked {
            return;
        }
        if self.collect_created(path, meta).is_err() {
            self.blocked = true;
            self.entries.clear()
        }
    }

    fn collect_created(&mut self, path: &Path, meta: Option<&fs::Metadata>) -> Result<()> {
        let current = path.symlink_metadata()?;
        ensure!(same(meta.context("overwritten")?, &current), "changed");
        // Copies arrive postorder. Collapse children only when every actual
        // entry has our receipt. Never adopt an unrelated file in the tree.
        let mut children = SourceRevisions::default();
        if current.is_dir() {
            let mut owned = std::collections::HashSet::new();
            for child in self
                .entries
                .iter()
                .filter(|e| e.created && e.current.parent() == Some(path))
            {
                child.check()?;
                owned.insert(child.current.clone());
            }
            for child in fs::read_dir(path)? {
                ensure!(owned.remove(&child?.path()), "unowned child")
            }
            ensure!(owned.is_empty(), "missing child");
            children = descendants(path, self.remaining.get_or_insert(10000))?;
            self.entries.retain(|e| e.current.parent() != Some(path));
        }
        ensure!(self.entries.len() < 128, "group too large");
        self.entries.push(Entry {
            #[cfg(windows)]
            identity: identity(path)?,
            original: path.into(),
            current: path.into(),
            created: true,
            revision: current,
            parents: parents(path, path)?,
            children,
        });
        Ok(())
    }

    pub(super) fn finish(self) -> Option<Arc<Group>> {
        (!self.blocked && !self.entries.is_empty()).then(|| Arc::new(Group(self.entries)))
    }
}

impl Entry {
    fn check(&self) -> Result<()> {
        ensure!(
            (self.created || vacant(&self.original))
                && self.parents == parents(&self.original, &self.current)?,
            "{}",
            tr_static!("undo-path-conflict")
        );
        #[cfg(windows)]
        ensure!(
            identity(&self.current)? == self.identity,
            "{}",
            tr_static!("undo-path-conflict")
        );
        dotdir_core::replacement::check_source(&self.current, &self.revision)?;
        self.children.check_all()?;
        Ok(())
    }
}

impl Group {
    pub(crate) fn preview(&self) -> String {
        self.0
            .iter()
            .rev()
            .map(|e| {
                format!(
                    "{} → {}",
                    crate::display_name::display_name(&e.current.to_string_lossy()),
                    if e.created {
                        OperationKind::Trash.title().to_owned()
                    } else {
                        crate::display_name::display_name(&e.original.to_string_lossy())
                            .into_owned()
                    }
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    #[cfg(test)]
    fn reverse(&self, cancel: &CancelToken, emit: &dyn Fn(CopyEvent)) -> Result<Option<Location>> {
        self.apply(cancel, emit, &mpsc::channel().0)
    }
    fn apply(
        &self,
        cancel: &CancelToken,
        emit: &dyn Fn(CopyEvent),
        events: &mpsc::Sender<OperationEvent>,
    ) -> Result<Option<Location>> {
        for e in &self.0 {
            e.check()?;
        }
        for e in self.0.iter().rev() {
            let source = e.current.clone();
            if e.created {
                let edits = prepare_change(events, cancel, FileChange::Delete, &source);
                if cancel.is_cancelled() {
                    return Ok(None);
                }
                e.check()?;
                trash::delete(&source)?;
                let _ = events.send(OperationEvent::Committed(FileChange::Delete, source, edits));
                continue;
            }
            let destination = e.original.clone();
            emit(CopyEvent::PreparingMove {
                source: source.clone(),
                destination: destination.clone(),
            });
            if cancel.is_cancelled() {
                return Ok(None);
            }
            e.check()?;
            dotdir_core::rename_no_replace(&source, &destination)?;
            emit(CopyEvent::Moved {
                source,
                destination,
            });
        }
        Ok((!self.0[0].created).then(|| self.0[0].original.clone().into()))
    }
}

impl TransferManager {
    pub(crate) fn undo_group(&self) -> Option<Arc<Group>> {
        self.history.last().cloned()
    }
    pub(crate) fn undo(&mut self, id: u64, group: Arc<Group>, imports: bool) -> Result<()> {
        ensure!(
            self.undo_group().is_some_and(|g| Arc::ptr_eq(&g, &group)),
            "{}",
            tr_static!("undo-path-conflict")
        );
        self.start(|| {
            Operation::spawn_located(
                id,
                OperationKind::Move,
                move |cancel, emit, _, events, _| group.apply(cancel, emit, events),
            )
            .with_import_updates(imports)
        })?;
        self.undoing = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(r: &mut Recorder, a: PathBuf, b: PathBuf) {
        r.observe(&CopyEvent::PreparingMove {
            source: a.clone(),
            destination: b.clone(),
        });
        dotdir_core::rename_no_replace(&a, &b).unwrap();
        r.observe(&CopyEvent::Moved {
            source: a,
            destination: b,
        });
    }

    #[test]
    fn group_checks_every_path_before_changing_anything() -> Result<()> {
        let d = tempfile::tempdir()?;
        let [a, b, c, dest] = ["a", "b", "c", "dest"].map(|s| d.path().join(s));
        fs::write(&a, "first")?;
        fs::write(&c, "second")?;
        let mut r = Recorder::default();
        moved(&mut r, a.clone(), b.clone());
        moved(&mut r, c.clone(), dest.clone());
        let group = r.finish().unwrap();
        fs::write(&a, "other")?;
        let reverse = || group.reverse(&CancelToken::new(), &|_| {});
        assert!(reverse().is_err());
        assert_eq!(fs::read(&a)?, b"other");
        assert_eq!(fs::read(&dest)?, b"second");
        fs::remove_file(&a)?;
        reverse()?;
        assert_eq!(fs::read(&a)?, b"first");
        assert_eq!(fs::read(&c)?, b"second");
        assert!(vacant(&b) && vacant(&dest));
        Ok(())
    }

    #[test]
    fn changed_child_and_late_conflict_survive() -> Result<()> {
        let d = tempfile::tempdir()?;
        let a = d.path().join("a");
        let b = d.path().join("b");
        fs::create_dir(&a)?;
        fs::write(a.join("child"), "initial")?;
        let mut r = Recorder::default();
        moved(&mut r, a.clone(), b.clone());
        fs::write(b.join("child"), "modified")?;
        assert!(
            r.finish()
                .unwrap()
                .reverse(&CancelToken::new(), &|_| {})
                .is_err()
        );
        let mut r = Recorder::default();
        moved(&mut r, b.clone(), a.clone());
        assert!(
            r.finish()
                .unwrap()
                .reverse(&CancelToken::new(), &|_| fs::create_dir(&b).unwrap())
                .is_err()
        );
        assert!(b.is_dir());
        assert_eq!(fs::read(a.join("child"))?, b"modified");
        Ok(())
    }

    #[test]
    fn swaps_and_partial_moves_cannot_overwrite_other_entries() -> Result<()> {
        let d = tempfile::tempdir()?;
        let [a, b, c] = ["a", "b", "c"].map(|s| d.path().join(s));
        fs::write(&a, "A")?;
        fs::write(&b, "B")?;
        let mut r = Recorder::default();
        moved(&mut r, a.clone(), c.clone());
        moved(&mut r, b.clone(), a.clone());
        moved(&mut r, c.clone(), b.clone());
        assert!(
            r.finish()
                .unwrap()
                .reverse(&CancelToken::new(), &|_| {})
                .is_err()
        );
        assert_eq!(fs::read(&a)?, b"B");
        assert_eq!(fs::read(&b)?, b"A");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn dangling_link_is_moved_as_a_link() -> Result<()> {
        let d = tempfile::tempdir()?;
        let a = d.path().join("link");
        let b = d.path().join("other");
        std::os::unix::fs::symlink("missing", &a)?;
        let mut r = Recorder::default();
        moved(&mut r, a.clone(), b);
        r.finish().unwrap().reverse(&CancelToken::new(), &|_| {})?;
        assert_eq!(fs::read_link(a)?, Path::new("missing"));
        Ok(())
    }
}

// Only record a recoverable trash operation when the platform returns the
// actual destination. Looking it up by filename can select someone else's file.
#[cfg(target_os = "macos")]
pub(super) fn trash(path: &Path, recorder: &std::cell::RefCell<Recorder>) -> Result<()> {
    use objc2_foundation::{NSFileManager, NSURL};
    let meta = path.symlink_metadata()?;
    let url = NSURL::from_file_path(path).context("Invalid file URL")?;
    let mut result = None;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut result))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut recorder = recorder.borrow_mut();
    if let Some(to) = result.and_then(|u| u.to_file_path()) {
        recorder.pending = Some((path.into(), to.clone(), meta));
        if recorder.record(path, &to).is_ok() {
            return Ok(());
        }
    }
    recorder.blocked = true;
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub(super) fn trash(path: &Path, _: &std::cell::RefCell<Recorder>) -> Result<()> {
    trash::delete(path)?;
    Ok(())
}

#[cfg(test)]
mod creation_tests {
    use super::*;
    use std::cell::RefCell;
    #[test]
    fn copy_receipts_exclude_unowned_items_and_changed_children() -> Result<()> {
        let d = tempfile::tempdir()?;
        let src = d.path().join("a");
        let dst = d.path().join("b");
        fs::create_dir(&src)?;
        fs::write(src.join("child"), "hello")?;
        let recorder = RefCell::new(Recorder::default());
        copy::copy_tree(
            &[src],
            &dst,
            &CopyOptions::default(),
            &CancelToken::new(),
            &|e| {
                if let CopyEvent::Published { path, meta } = e {
                    recorder.borrow_mut().created(&path, meta.as_ref());
                }
            },
            &|_, _| ConflictResolution::Cancel,
        )?;
        let group = recorder.into_inner().finish().unwrap();
        assert_eq!(group.0.len(), 1);
        assert!(group.0[0].created);
        group.0[0].check()?;
        fs::write(dst.join("a/child"), "edited")?;
        assert!(group.0[0].check().is_err());
        let mut foreign = Recorder::default();
        foreign.created(&dst, Some(&dst.symlink_metadata()?));
        assert!(foreign.finish().is_none());
        Ok(())
    }
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "moves a disposable file to the macOS Trash, then restores it"]
    fn mac_trash_roundtrip() -> Result<()> {
        let d = tempfile::tempdir()?;
        let a = d
            .path()
            .canonicalize()?
            .join(format!("dotdir-fixture-{}", std::process::id()));
        fs::write(&a, "fixture")?;
        let recorder = RefCell::new(Recorder::default());
        trash(&a, &recorder)?;
        assert!(vacant(&a));
        let group = recorder
            .into_inner()
            .finish()
            .context("Trash destination unavailable")?;
        group.reverse(&CancelToken::new(), &|_| {})?;
        assert_eq!(fs::read(a)?, b"fixture");
        Ok(())
    }
}
