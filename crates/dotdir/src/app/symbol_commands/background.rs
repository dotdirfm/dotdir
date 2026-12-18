//! Capture editor identities on the UI thread, prepare text on a worker and
//! validate again before publishing. No filesystem lock crosses a GPUI await.
mod review;
use super::*;
use extension_adapter::{EditBatch, ResourceEdit, WorkspaceChange};
use std::sync::atomic::{AtomicBool, Ordering};
type Key = (u64, u64);
type Moves = HashMap<u64, HashMap<u64, PathBuf>>;
type Updates = Vec<(Key, EditBatch)>;

#[derive(Clone, PartialEq, Eq)]
struct Version {
    window: u64,
    document: Option<u64>,
    revision: u64,
    path: PathBuf,
    busy: bool,
    writable: bool,
}
#[derive(Clone)]
pub(super) struct Open {
    version: Version,
    text: Option<Rope>,
}

pub(super) fn check(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Acquire), "Workspace edit cancelled");
    Ok(())
}
fn await_slot(lock: &std::sync::Mutex<()>, cancel: &AtomicBool) -> Result<()> {
    loop {
        check(cancel)?;
        match lock.try_lock() {
            Ok(_) => return Ok(()),
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(Duration::from_millis(8))
            }
            Err(_) => anyhow::bail!("Save lock poisoned"),
        }
    }
}

pub(super) fn check_resource_targets(path: &Path, moving: bool, open: &[Open]) -> Result<()> {
    let canonical = path.canonicalize()?;
    for o in open {
        let v = &o.version;
        if v.path.starts_with(path)
            || v.path
                .canonicalize()
                .is_ok_and(|p| p.starts_with(&canonical))
        {
            ensure!(
                moving && v.document.is_some() && !v.busy,
                "Close open tabs under {} before replacing or deleting them",
                path.display()
            );
        }
    }
    Ok(())
}

pub(super) fn buffer_for_preflight(path: &Path, open: &[Open]) -> Result<Option<String>> {
    let mut current = None;
    for o in open.iter().filter(|o| o.version.writable || o.version.busy) {
        let v = &o.version;
        if v.path != path && v.path.canonicalize().as_deref().ok() != Some(path) {
            continue;
        }
        ensure!(!v.busy, "Editor busy: {}", path.display());
        let text = o.text.as_ref().context("Editor closed")?.to_string();
        ensure!(
            current.as_ref().is_none_or(|value| value == &text),
            "Editors disagree about {}",
            path.display()
        );
        current = Some(text);
    }
    Ok(current)
}

fn prepare_text(
    files: Vec<WorkspaceTextEdit>,
    open: &[Open],
    cancel: &AtomicBool,
) -> Result<(Vec<DiskEdit>, Updates)> {
    let mut seen = HashSet::new();
    let mut buffers = Vec::new();
    let mut disk = Vec::new();
    let mut editors = HashMap::<PathBuf, Vec<_>>::new();
    for entry in open {
        check(cancel)?;
        let v = &entry.version;
        if v.busy || v.writable {
            editors
                .entry(v.path.canonicalize().unwrap_or_else(|_| v.path.clone()))
                .or_default()
                .push(entry);
        }
    }
    for edits in files {
        check(cancel)?;
        let path = lsp::uri_to_path(&edits.uri)
            .context("Expected local target")?
            .canonicalize()?;
        ensure!(
            seen.insert(path.clone()),
            "Duplicate workspace edit target: {}",
            path.display()
        );
        if let Some(matches) = editors.remove(&path) {
            for editor in matches {
                let v = &editor.version;
                ensure!(
                    !v.busy,
                    "Pending changes or a save in progress for {}",
                    path.display()
                );
                let batch = edits
                    .prepare(editor.text.as_ref().context("Editor closed")?)
                    .with_context(|| path.display().to_string())?;
                buffers.push((
                    (v.window, v.document.context("Expected text editor")?),
                    batch,
                ));
            }
        } else {
            disk.push(
                DiskEdit::prepare(path.clone(), edits)
                    .with_context(|| path.display().to_string())?,
            );
        }
    }
    Ok((disk, buffers))
}

enum Prepared {
    Text(Vec<DiskEdit>, Updates),
    Resource(ResourceEdit),
}

// Publication is the commit point. A late cancellation can prevent the
// next step, but cannot leave this batch half-applied.
fn publish(disk: &mut [DiskEdit], cancel: &AtomicBool) -> Result<()> {
    let _guard = LOCAL_SAVE_LOCK
        .try_lock()
        .map_err(|_| anyhow::anyhow!("A save started during preparation"))?;
    check(cancel)?;
    DiskEdit::commit(disk)
}

fn resource(edit: ResourceEdit, open: &[Open], cancel: &AtomicBool) -> Result<(bool, Moves)> {
    let mut moved = Moves::new();
    let _guard = LOCAL_SAVE_LOCK
        .try_lock()
        .map_err(|_| anyhow::anyhow!("A save started during preparation"))?;
    check(cancel)?;
    let applied = edit.apply(|path, destination| {
        let canonical = local_entry_path(path);
        for entry in open {
            let v = &entry.version;
            let resolved = v.path.canonicalize().unwrap_or_else(|_| v.path.clone());
            let Some(relative) = v
                .path
                .strip_prefix(path)
                .ok()
                .or_else(|| resolved.strip_prefix(&canonical).ok())
            else {
                continue;
            };
            if let (Some(to), Some(id), false) = (destination, v.document, v.busy) {
                let target = if relative.as_os_str().is_empty() {
                    to.to_owned()
                } else {
                    to.join(relative)
                };
                moved.entry(v.window).or_default().insert(id, target);
            } else {
                anyhow::bail!(
                    "Close open tabs under {} before replacing or deleting them",
                    path.display()
                )
            }
        }
        check(cancel)
    })?;
    Ok((applied, moved))
}

// Index aliases on the worker. Compare only the files and subtrees involved
// in this step. Preserve the guard against a new editor appearing mid-write.
struct Targets {
    roots: HashSet<PathBuf>,
    aliases: HashSet<PathBuf>,
    known: HashSet<PathBuf>,
}
impl Targets {
    fn new(work: &plan::Work, open: &[Open]) -> Result<Self> {
        let mut roots = HashSet::new();
        let mut add = |uri: &lsp_types::Uri| -> Result<()> {
            let path = lsp::uri_to_path(uri).context("Expected local target")?;
            roots.insert(
                path.canonicalize()
                    .unwrap_or_else(|_| local_entry_path(&path)),
            );
            roots.insert(path);
            Ok(())
        };
        match work {
            plan::Work::Text(files) => {
                for f in files {
                    add(&f.uri)?;
                }
            }
            plan::Work::Resource(ResourceEdit::Rename { uri, new_uri, .. }) => {
                add(uri)?;
                add(new_uri)?;
            }
            plan::Work::Resource(
                ResourceEdit::Delete { uri, .. } | ResourceEdit::Create { uri, .. },
            ) => add(uri)?,
        }
        let known: HashSet<_> = open.iter().map(|o| o.version.path.clone()).collect();
        let aliases = known
            .iter()
            .filter(|p| {
                p.canonicalize()
                    .is_ok_and(|c| c.ancestors().any(|a| roots.contains(a)))
            })
            .cloned()
            .collect();
        Ok(Self {
            roots,
            aliases,
            known,
        })
    }
    fn matches(&self, path: &Path) -> bool {
        self.aliases.contains(path) || path.ancestors().any(|p| self.roots.contains(p))
    }
    fn unchanged(&self, before: &[Open], after: &[Open]) -> Result<()> {
        let affected = |o: &&Open| self.matches(&o.version.path);
        ensure!(
            before
                .iter()
                .filter(affected)
                .map(|o| &o.version)
                .eq(after.iter().filter(affected).map(|o| &o.version))
                && after.iter().all(|o| self.known.contains(&o.version.path)),
            "An editor changed during workspace edit preparation. Retry the edit."
        );
        Ok(())
    }
}

impl DotDir {
    fn open_for_edit(&self, cx: &App) -> Vec<Open> {
        let mut open = Vec::new();
        let mut collect = |view: &DotDir| {
            // The store includes leased hidden documents. A document can also
            // have multiple tabs, which must receive only one edit.
            for doc in view.documents.values() {
                let Some(path) = doc.path.local() else {
                    continue;
                };
                let input = doc.input.read(cx);
                open.push(Open {
                    version: Version {
                        window: view.window_id,
                        document: Some(doc.id),
                        revision: input.document_revision(),
                        path: path.to_owned(),
                        busy: doc.saving(),
                        writable: !doc.readonly,
                    },
                    text: Some(input.text().clone()),
                });
            }
            for tab in view.panes.iter().flat_map(|p| &p.tabs) {
                if matches!(tab.content, TabContent::Document(_)) {
                    continue;
                }
                let Some((location, saving, dirty)) = view.file_changes(&tab.content, cx) else {
                    continue;
                };
                let Some(path) = location.local() else {
                    continue;
                };
                open.push(Open {
                    version: Version {
                        window: view.window_id,
                        document: None,
                        revision: 0,
                        path: path.to_owned(),
                        busy: saving || dirty,
                        writable: false,
                    },
                    text: None,
                });
            }
        };
        collect(self);
        for other in self
            .workspace
            .other_windows(self.window_id)
            .into_iter()
            .filter_map(|w| w.upgrade())
        {
            collect(other.read(cx));
        }
        open.sort_by_key(|e| (e.version.window, e.version.document));
        open
    }
    fn reconcile(
        &mut self,
        updates: Updates,
        applied: &mut usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        for ((owner, id), batch) in updates {
            let view = self
                .workspace
                .other_windows(self.window_id)
                .into_iter()
                .filter_map(|w| w.upgrade())
                .find(|w| w.read(cx).window_id == owner);
            let doc = if owner == self.window_id {
                &*self
            } else {
                view.as_ref().context("Editor window closed")?.read(cx)
            };
            let handle = doc.window_handle;
            let input = doc
                .documents
                .get(&id)
                .context("Editor closed")?
                .input
                .clone();
            if owner == self.window_id {
                input.update(cx, |editor, cx| batch.apply(editor, window, cx));
            } else {
                handle.update(cx, |_, window, cx| {
                    input.update(cx, |editor, cx| batch.apply(editor, window, cx))
                })?;
            }
            *applied += 1;
        }
        Ok(())
    }

    pub(in crate::app) fn edit_text(
        &mut self,
        files: Vec<WorkspaceTextEdit>,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<usize>, &mut Context<Self>) + 'static,
    ) {
        self.edit_workspace(
            files.into_iter().map(WorkspaceChange::Text).collect(),
            window,
            cx,
            done,
        );
    }

    pub(in crate::app) fn edit_workspace(
        &mut self,
        changes: Vec<WorkspaceChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<usize>, &mut Context<Self>) + 'static,
    ) {
        let Some(cancel) = self.workspace.resources().claim_edit(self.window_id) else {
            done(
                self,
                Err(anyhow::anyhow!("Another workspace edit is running")),
                cx,
            );
            return;
        };
        let pool = cx.background_executor().clone();
        let mut open = self.open_for_edit(cx);
        let count = changes.len();
        let generation = self.extension_generation;
        let snapshot = open.clone();
        let stop = cancel.clone();
        // Replace in Files and extension edits can span many short writes.
        // Cover the whole batch, including rollback, with a single lease.
        let lease = crate::power::file_operation();
        let preflight = pool.spawn(async move { plan::prepare(changes, &snapshot, &stop) });
        cx.spawn_in(window, async move |this, cx| {
            let _awake = lease;
            let mut effects = plan::Effects::default();
            let mut label = String::from("preflight");
            let result = async {
                for step in preflight.await? {
                    label = step.label();
                    let stop = cancel.clone();
                    let snapshot = open.clone();
                    let (targets, prepared) = pool
                        .spawn(async move {
                            await_slot(&LOCAL_SAVE_LOCK, &stop)?;
                            let targets = Targets::new(&step.work, &snapshot)?;
                            Ok::<_, anyhow::Error>((
                                targets,
                                match step.work {
                                    plan::Work::Text(files) => {
                                        let (disk, updates) =
                                            prepare_text(files, &snapshot, &stop)?;
                                        Prepared::Text(disk, updates)
                                    }
                                    plan::Work::Resource(edit) => Prepared::Resource(edit),
                                },
                            ))
                        })
                        .await?;
                    this.update_in(cx, |view, _, cx| {
                        ensure!(
                            view.extension_generation == generation,
                            "Extension inventory changed"
                        );
                        targets.unchanged(&open, &view.open_for_edit(cx))
                    })??;
                    check(&cancel)?;
                    let stop = cancel.clone();
                    match prepared {
                        Prepared::Text(mut disk, updates) => {
                            if !disk.is_empty() {
                                disk = pool
                                    .spawn(async move {
                                        publish(&mut disk, &stop)?;
                                        Ok::<_, anyhow::Error>(disk)
                                    })
                                    .await?;
                            }
                            let mut applied = 0;
                            let result = this.update_in(cx, |view, w, cx| {
                                targets.unchanged(&open, &view.open_for_edit(cx))?;
                                view.reconcile(updates, &mut applied, w, cx)
                            });
                            effects.text(label.clone(), disk, applied);
                            result??;
                        }
                        Prepared::Resource(edit) => {
                            let (applied, mut moved) = pool
                                .spawn(async move { resource(edit, &open, &stop) })
                                .await?;
                            effects.resource(label.clone(), applied);
                            if applied && !moved.is_empty() {
                                this.update_in(cx, |view, _, cx| {
                                    view.retarget_workspace_documents(&mut moved, cx);
                                    for other in view
                                        .workspace
                                        .other_windows(view.window_id)
                                        .into_iter()
                                        .filter_map(|w| w.upgrade())
                                    {
                                        other.update(cx, |v, cx| {
                                            v.retarget_workspace_documents(&mut moved, cx)
                                        });
                                    }
                                })?;
                            }
                        }
                    }
                    open = this.update_in(cx, |view, _, cx| view.open_for_edit(cx))?;
                }
                Ok(count)
            }
            .await;
            let result = match result {
                Err(error) => Err(pool
                    .spawn(async move { effects.failure(&label, error) })
                    .await),
                Ok(count) => {
                    pool.spawn(async move { drop(effects) }).await;
                    Ok(count)
                }
            };
            drop(cancel);
            let _ = this.update_in(cx, |view, _, cx| {
                done(view, result, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Open, Rope, Targets, Version, WorkspaceTextEdit, await_slot, prepare_text, publish,
    };
    use anyhow::Result;
    use gpui_kit::TestAppContext;
    use sha2::Digest;
    use std::{
        fs,
        path::Path,
        sync::{
            Mutex,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    };

    fn edit(path: &Path) -> WorkspaceTextEdit {
        serde_json::from_value(serde_json::json!({
            "uri":url::Url::from_file_path(path).unwrap().as_str(),
            "digest":<[u8;32]>::from(sha2::Sha256::digest(b"old")),
            "edits":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":3}},"newText":"new"}]
        })).unwrap()
    }

    #[test]
    fn watches_both_unsaved_editors_through_publication() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("shared");
        fs::write(&path, "disk")?;
        let open = [1, 2].map(|window| Open {
            version: Version {
                window,
                document: Some(1),
                revision: 1,
                path: path.clone(),
                busy: false,
                writable: true,
            },
            text: Some(Rope::from("old")),
        });
        let (disk, updates) = prepare_text(vec![edit(&path)], &open, &AtomicBool::new(false))?;
        assert!(disk.is_empty());
        assert_eq!(
            updates.iter().map(|u| u.0).collect::<Vec<_>>(),
            [(1, 1), (2, 1)]
        );
        let targets = Targets::new(&super::plan::Work::Text(vec![edit(&path)]), &open)?;
        let mut changed = open.clone();
        changed[1].version.revision += 1;
        assert!(targets.unchanged(&open, &changed).is_err());
        assert!(targets.unchanged(&open, &open[..1]).is_err());
        let mut unrelated = open.clone();
        unrelated[1].version.path = dir.path().join("unrelated");
        let targets = Targets::new(&super::plan::Work::Text(vec![edit(&path)]), &unrelated)?;
        let mut changed = unrelated.clone();
        changed[1].version.revision += 1;
        targets.unchanged(&unrelated, &changed)?;
        targets.unchanged(&unrelated, &changed[..1])?;
        assert_eq!(fs::read(path)?, b"disk");
        Ok(())
    }

    #[test]
    fn replace_many_files_observes_cancellation_at_commit_boundary() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let paths = (0..64)
            .map(|i| dir.path().join(i.to_string()))
            .collect::<Vec<_>>();
        let mut files = vec![];
        for path in &paths {
            fs::write(path, "old")?;
            files.push(edit(path));
        }
        let cancel = AtomicBool::new(false);
        let (mut disk, updates) = prepare_text(files, &[], &cancel)?;
        assert!(updates.is_empty());
        cancel.store(true, Ordering::Release);
        assert!(publish(&mut disk, &cancel).is_err());
        for path in &paths {
            assert_eq!(fs::read(path)?, b"old");
        }
        cancel.store(false, Ordering::Release);
        publish(&mut disk, &cancel)?;
        cancel.store(true, Ordering::Release);
        drop(disk);
        for path in paths {
            assert_eq!(fs::read(path)?, b"new");
        }
        Ok(())
    }

    #[gpui_kit::test]
    fn ui_can_cancel_while_worker_waits_for_save(cx: &mut TestAppContext) {
        let lock = Mutex::new(());
        let cancel = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let (send, recv) = mpsc::channel();
            let held = &lock;
            scope.spawn(move || {
                let _guard = held.lock().unwrap();
                send.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(100));
            });
            recv.recv().unwrap();
            let start = Instant::now();
            let worker = scope.spawn(|| await_slot(&lock, &cancel));
            cx.update(|_| cancel.store(true, Ordering::Release));
            let probe = start.elapsed();
            assert!(worker.join().unwrap().is_err());
            // Compare the old synchronous lock path under the same contention.
            drop(lock.lock().unwrap());
            eprintln!(
                "UI probe {probe:?}, synchronous lock acquired at {:?}",
                start.elapsed()
            );
        });
    }
}
