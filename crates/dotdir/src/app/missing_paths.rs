//! Recover a listing by its own identity, without focusing the owning tab.
//! Filesystem probes run on workers. Permission errors and other transient
//! failures do not imply that a path was removed.
use super::*;
use std::io::ErrorKind;

fn absent(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

pub(super) fn missing_parent(path: &Path) -> Option<PathBuf> {
    match std::fs::metadata(path) {
        Ok(info) if info.is_dir() => return None,
        Err(error) if !absent(&error) => return None,
        _ => {}
    }
    for ancestor in path.ancestors().skip(1) {
        match std::fs::metadata(ancestor) {
            Ok(info) if info.is_dir() => return Some(ancestor.to_owned()),
            Err(error) if !absent(&error) => return None,
            _ => {}
        }
    }
    None
}

fn recover(
    browser: &mut DirectoryBrowser,
    id: u64,
    generation: u64,
    parent: &Path,
) -> Option<(u64, Vec<u64>)> {
    let index = browser
        .columns
        .iter()
        .position(|dir| dir.id == id && dir.generation == generation)?;
    let removed;
    let reload;
    if let Some(depth) = browser.columns[..index]
        .iter()
        .rposition(|d| d.path.local() == Some(parent))
    {
        removed = browser.columns.drain(depth + 1..).map(|d| d.id).collect();
        browser.active = browser.active.min(depth);
        reload = browser.columns[depth].id;
    } else {
        removed = browser.columns.drain(1..).map(|d| d.id).collect();
        browser.active = 0;
        browser
            .current_mut()
            .navigate(Location::Local(parent.to_owned()));
        reload = browser.current().id;
    }
    Some((reload, removed))
}

fn source_paths(kind: &PromptKind) -> Vec<PathBuf> {
    match kind {
        PromptKind::Transfer { sources, .. } | PromptKind::DeleteArchive(sources) => sources
            .iter()
            .filter_map(|s| s.host_path().map(Path::to_owned))
            .collect(),
        PromptKind::RemoveLocal { paths, .. } => paths.clone(),
        PromptKind::Rename(path) => vec![path.clone()],
        _ => vec![],
    }
}

impl DotDir {
    pub(super) fn recover_listing(
        &mut self,
        id: u64,
        generation: u64,
        parent: PathBuf,
        cx: &mut Context<Self>,
    ) {
        for (pane, p) in self.panes.iter_mut().enumerate() {
            for (index, tab) in p.tabs.iter_mut().enumerate() {
                let TabContent::Directory(browser) = &mut tab.content else {
                    continue;
                };
                let Some((reload, removed)) = recover(browser, id, generation, &parent) else {
                    continue;
                };
                let visible = p.active == index;
                self.unwatch_removed_columns(removed);
                self.reload_directory(reload, false);
                if visible {
                    self.reveal_column(pane, false);
                }
                self.persist(cx);
                cx.notify();
                return;
            }
        }
    }

    /// The prompt owns the task. Replacing, accepting or dismissing it drops
    /// the task, so a late probe cannot dismiss a subsequent dialog.
    pub(super) fn watch_prompt(
        kind: &PromptKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> std::io::Result<Option<(crate::operations::SourceRevisions, Task<()>)>> {
        let paths = source_paths(kind);
        if paths.is_empty() {
            return Ok(None);
        }
        let revisions = crate::operations::SourceRevisions::capture(paths)?;
        let observed = revisions.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(350))
                    .await;
                let sources = observed.clone();
                let changed = cx
                    .background_executor()
                    .spawn(async move { sources.changed().map(Path::to_owned) })
                    .await;
                if let Some(path) = changed {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.close_modal(window, cx);
                        this.status = crate::tr!(
                            "missing-paths-watch-prompt-source-changed-or-no-longer-exists",
                            path = path.display().to_string()
                        );
                        // A whole parent can disappear without a child event.
                        this.refresh_directories(|loc| {
                            loc.local().is_some_and(|p| path.starts_with(p))
                        });
                        cx.notify();
                    });
                    return;
                }
            }
        });
        Ok(Some((revisions, task)))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Directory, DirectoryBrowser, Location, OperationKind, PromptKind, missing_parent, recover,
        source_paths,
    };
    use std::{fs, path::Path};
    #[test]
    fn only_the_owner_recovers_and_stale_failures_are_ignored() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("a/b");
        fs::create_dir_all(&dir).unwrap();
        let mut left = DirectoryBrowser::new(1, dir.clone().into());
        let mut right = DirectoryBrowser::new(2, root.path().into());
        assert_eq!(missing_parent(&dir), None);
        fs::remove_dir_all(root.path().join("a")).unwrap();
        let parent = missing_parent(&dir).unwrap();
        let generation = left.current().generation;
        assert!(recover(&mut right, 1, generation, &parent).is_none());
        assert!(recover(&mut left, 1, generation + 1, &parent).is_none());
        assert_eq!(left.current().path.local(), Some(dir.as_path()));
        assert_eq!(
            recover(&mut left, 1, generation, &parent),
            Some((1, vec![]))
        );
        assert_eq!(left.current().path.local(), Some(root.path()));
    }
    #[test]
    fn columns_keep_existing_root_and_drop_missing_branch() {
        let mut b = DirectoryBrowser::new(1, Path::new("/a").into());
        for (id, p) in [(2, "/a/b"), (3, "/a/b/c"), (4, "/a/b/c/d")] {
            b.columns.push(Directory::new(id, Path::new(p).into()));
        }
        b.active = 3;
        let generation = b.current().generation;
        assert_eq!(
            recover(&mut b, 4, generation, Path::new("/a/b")),
            Some((2, vec![3, 4]))
        );
        assert_eq!(b.active, 1);
        assert_eq!(b.columns[0].id, 1);
        assert_eq!(b.current().id, 2);
    }
    #[test]
    fn prompts_track_original_selection_and_missing_parents() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let folder = dir.path().join("folder");
        let second = folder.join("second");
        fs::create_dir(&folder).unwrap();
        fs::write(&first, "a").unwrap();
        fs::write(&second, "b").unwrap();
        let sources = vec![
            Location::Local(first.clone()),
            Location::Local(second.clone()),
        ];
        let kinds = [
            PromptKind::Transfer {
                kind: OperationKind::Copy,
                sources: sources.clone(),
            },
            PromptKind::Transfer {
                kind: OperationKind::Move,
                sources,
            },
            PromptKind::RemoveLocal {
                paths: vec![first.clone(), second.clone()],
                permanent: false,
            },
        ];
        use crate::operations::SourceRevisions;
        let snapshots = kinds
            .iter()
            .map(|kind| SourceRevisions::capture(source_paths(kind)).unwrap())
            .collect::<Vec<_>>();
        for selection in &snapshots {
            assert!(selection.changed().is_none());
        }
        fs::remove_dir_all(&folder).unwrap();
        for selection in &snapshots {
            assert_eq!(selection.changed(), Some(second.as_path()));
        }
        fs::create_dir(&folder).unwrap();
        fs::write(&second, "unrelated").unwrap();
        for selection in &snapshots {
            assert_eq!(selection.changed(), Some(second.as_path()));
            assert!(selection.check_all().is_err());
        }
        fs::remove_dir_all(&folder).unwrap();
        assert!(source_paths(&PromptKind::Quit).is_empty());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&second, &folder).unwrap();
            assert!(
                SourceRevisions::capture([folder])
                    .unwrap()
                    .changed()
                    .is_none()
            );
        }
    }
}
