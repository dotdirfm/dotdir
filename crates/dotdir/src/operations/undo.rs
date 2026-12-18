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
    parents: [Parent; 2],
    children: SourceRevisions,
}
pub(crate) struct Group(Vec<Entry>);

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
        && a.len() == b.len()
        && a.modified().ok() == b.modified().ok()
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
            original: src,
            current: dst,
            revision,
            parents: parents(a, b)?,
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
            vacant(&self.original) && self.parents == parents(&self.original, &self.current)?,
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
                    crate::display_name::display_name(&e.original.to_string_lossy())
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn reverse(&self, cancel: &CancelToken, emit: &dyn Fn(CopyEvent)) -> Result<Option<Location>> {
        for e in &self.0 {
            e.check()?;
        }
        for e in self.0.iter().rev() {
            let source = e.current.clone();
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
        Ok(Some(self.0[0].original.clone().into()))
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
            Operation::spawn_located(id, OperationKind::Move, move |cancel, emit, _, _, _| {
                group.reverse(cancel, emit)
            })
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
