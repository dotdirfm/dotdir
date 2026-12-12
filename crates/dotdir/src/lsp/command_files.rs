// File participants share the transfer worker's deadline and post-commit validation.
use super::{FileChange, MovePreparation, PreparedRename, RenameListeners, RenameReply};
use crate::{extension_commands::Catalog, extension_window::Peer};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(serde::Deserialize)]
pub(crate) struct Interest {
    active: bool,
    create: bool,
    delete: bool,
}
pub(super) type Participants = HashMap<(String, PathBuf), Peer>;

#[derive(Default)]
pub(crate) struct PendingFiles(Mutex<HashMap<String, (Instant, RenameReply)>>);
impl PendingFiles {
    pub fn expire(&self) {
        self.0
            .lock()
            .unwrap()
            .retain(|_, (end, _)| Instant::now() < *end)
    }
    pub fn finish(&self, id: &str, files: Value) {
        let Some((end, reply)) = self.0.lock().unwrap().remove(id) else {
            return;
        };
        if Instant::now() >= end {
            return;
        }
        if let Ok(files) =
            serde_json::from_value::<Vec<crate::extension_adapter::WorkspaceTextEdit>>(files)
            && !files.is_empty()
        {
            let _ = reply.ready.send(MovePreparation::Edits(PreparedRename {
                root: reply.root,
                files,
            }));
        }
    }
}

impl RenameListeners {
    pub(crate) fn collect_command(
        &mut self,
        peer: &Peer,
        catalog: &Catalog,
        source: &Path,
        destination: &Path,
        kind: Option<FileChange>,
        trusted: bool,
    ) {
        let Some(root) = catalog.project() else {
            return;
        };
        if catalog.language_trust().is_some()
            || !catalog.history_matches(source, trusted)
            || !destination.starts_with(root)
        {
            return;
        }
        for (owner, interest) in &catalog.files {
            if catalog.extensions.contains(owner)
                && match kind {
                    None => interest.active,
                    Some(FileChange::Create) => interest.create,
                    Some(FileChange::Delete) => interest.delete,
                }
            {
                self.commands
                    .entry((owner.clone(), root.to_owned()))
                    .or_insert_with(|| peer.clone());
            }
        }
    }
    pub(super) fn dispatch(
        &self,
        method: &str,
        files: &Value,
        ready: Option<&mpsc::Sender<MovePreparation>>,
    ) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        for (key, peer) in &self.commands {
            // The same package can activate in both processes. Prefer its language session.
            if self.has_language(key) {
                continue;
            }
            let Some(endpoint) = peer.upgrade() else {
                continue;
            };
            let (owner, root) = key;
            let id = ready.map(|ready| {
                let id = NEXT.fetch_add(1, Ordering::Relaxed).to_string();
                endpoint.3.0.lock().unwrap().insert(
                    id.clone(),
                    (
                        Instant::now() + Duration::from_secs(15),
                        RenameReply {
                            root: root.clone(),
                            ready: ready.clone(),
                        },
                    ),
                );
                id
            });
            (endpoint.0)(
                json!({"kind":"fileOperation","method":method,"files":files,"id":id,"owner":owner}),
            );
        }
    }
}

#[test]
fn command_file_events_are_scoped_deduplicated_and_bound_to_the_process() {
    use crate::extension_window::endpoint;
    use std::sync::Arc;
    let root = std::env::temp_dir();
    let a = root.join("one");
    let b = root.join("two");
    let (tx, rx) = mpsc::channel();
    let host = endpoint(move |v| tx.send(v).unwrap());
    let peer = Arc::downgrade(&host);
    let interest = json!({"active":true,"create":true,"delete":false});
    let catalog:Catalog=serde_json::from_value(json!({"extensions":["test.owner"],"commands":[],"documents":[],"root":root,"language":false,"trusted":true,"fileListeners":{"test.owner":interest,"other":interest}})).unwrap();
    let mut listeners = RenameListeners::default();
    listeners.collect_command(&peer, &catalog, &a, &b, None, false);
    listeners.collect_command(&peer, &catalog, &a, Path::new("outside"), None, true);
    listeners.collect_command(&peer, &catalog, &a, &a, Some(FileChange::Delete), true);
    assert!(listeners.commands.is_empty());
    for _ in 0..2 {
        listeners.collect_command(&peer, &catalog, &a, &b, None, true);
    }
    let (ready, wait) = mpsc::channel();
    listeners.prepare(&a, &b, ready);
    assert!(matches!(wait.recv(), Ok(MovePreparation::Listening)));
    let event = rx.recv().unwrap();
    assert_eq!(event["owner"], "test.owner");
    assert_eq!(event["method"], "dotdir/prepareRename");
    assert_eq!(event["files"][0]["newUri"], super::file_uri(&b).unwrap());
    assert!(rx.try_recv().is_err()); // Preparation alone never emits a did event.
    let id = event["id"].as_str().unwrap();
    endpoint(|_| {}).3.finish(id, json!([]));
    assert!(matches!(wait.try_recv(), Err(mpsc::TryRecvError::Empty)));
    host.3.finish(id, json!([]));
    assert!(matches!(
        wait.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    let mut listeners = RenameListeners::default();
    listeners.collect_command(&peer, &catalog, &a, &b, None, true);
    let paths = [
        (a.clone(), b.clone()),
        (root.join("three"), root.join("four")),
    ];
    let (ready, wait) = mpsc::channel();
    listeners.prepare_batch(&paths, ready);
    assert!(matches!(wait.recv(), Ok(MovePreparation::Listening)));
    let batch = rx.recv().unwrap();
    assert_eq!(batch["files"].as_array().unwrap().len(), 2);
    host.3.finish(batch["id"].as_str().unwrap(), json!([]));
    let mut listeners = RenameListeners::default();
    listeners.collect_command(&peer, &catalog, &a, &b, None, true);
    listeners.notify_batch(&paths, &[]);
    let notified = rx.recv().unwrap();
    assert_eq!(notified["files"], batch["files"]);
    assert_eq!(notified["method"], "dotdir/didRenameFiles");
    let mut listeners = RenameListeners::default();
    listeners.collect_command(&peer, &catalog, &a, &a, Some(FileChange::Create), true);
    let (ready, wait) = mpsc::channel();
    listeners.prepare_change(&a, FileChange::Create, ready);
    assert!(matches!(wait.recv(), Ok(MovePreparation::Listening)));
    drop(host);
    assert!(matches!(
        wait.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
}
