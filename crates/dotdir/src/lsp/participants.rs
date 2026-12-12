//! Every native project partition gets its own file events. Adapter hosts
//! for the same package and workspace elect a single owner of the request.
use super::*;

#[derive(Clone, Hash, PartialEq, Eq)]
enum Participant {
    Native(u64),
    Adapter(String, PathBuf),
}
impl Participant {
    fn for_connection(c: &Connection) -> Self {
        match c.protocol {
            Protocol::Standard => Self::Native(c.id),
            Protocol::ExtensionHost => Self::Adapter(c.extension.clone(), c.root.clone()),
        }
    }
}

#[derive(Default)]
pub struct RenameListeners {
    languages: HashMap<Participant, Rc<Connection>>,
    pub(super) commands: command_files::Participants,
    ranks: HashMap<Participant, u8>,
}

impl RenameListeners {
    pub(super) fn include(&mut self, c: &Rc<Connection>) {
        self.languages
            .entry(Participant::for_connection(c))
            .or_insert_with(|| c.clone());
    }
    pub(super) fn has_language(&self, key: &(String, PathBuf)) -> bool {
        self.languages
            .values()
            .any(|c| c.extension == key.0 && c.root == key.1)
    }
    /// Prefer the live owner of the source, then an unsaved importer. A
    /// session with many unrelated documents has no special authority.
    pub fn prefer_owner(&mut self, buffer: &Buffer, source: bool, dirty: bool) {
        let connection = &buffer.connection;
        let key = Participant::for_connection(connection);
        let rank = u8::from(source) * 2 + u8::from(dirty);
        if rank == 0
            || !connection.running()
            || !connection.commands.read().unwrap().listens_for_rename
        {
            return;
        }
        if let Some(selected) = self.languages.get_mut(&key)
            && rank > self.ranks.get(&key).copied().unwrap_or_default()
        {
            *selected = connection.clone();
            self.ranks.insert(key, rank);
        }
    }

    pub fn prepare(self, source: &Path, destination: &Path, ready: mpsc::Sender<MovePreparation>) {
        let (Some(old_uri), Some(new_uri)) = (file_uri(source), file_uri(destination)) else {
            return;
        };
        let files = json!([{"oldUri":old_uri, "newUri":new_uri}]);
        self.prepare_files(files, "dotdir/prepareRename", ready)
    }
    pub fn prepare_batch(self, paths: &[(PathBuf, PathBuf)], ready: mpsc::Sender<MovePreparation>) {
        // Standard language servers may require per-file invalidation to
        // compute the next edit. The adapter exposes array-based file events.
        if self
            .languages
            .values()
            .any(|c| matches!(c.protocol, Protocol::Standard))
        {
            return;
        }
        if let Some(files) = rename_uris(paths) {
            self.prepare_files(files, "dotdir/prepareRename", ready);
        }
    }

    pub fn notify_batch(self, paths: &[(PathBuf, PathBuf)], changed: &[String]) {
        if let Some(files) = rename_uris(paths) {
            self.dispatch("dotdir/didRenameFiles", &files, None);
            for connection in self.languages.into_values() {
                if matches!(connection.protocol, Protocol::ExtensionHost) {
                    let _ = connection.send(Event::BatchRenamed(files.clone()));
                } else {
                    for (old, new) in paths {
                        if let (Some(old_uri), Some(new_uri)) = (file_uri(old), file_uri(new)) {
                            let _ = connection.send(Event::FilesRenamed {
                                old_uri,
                                new_uri,
                                changed: changed.to_vec(),
                            });
                        }
                    }
                }
            }
        }
    }

    pub fn prepare_change(
        self,
        path: &Path,
        kind: FileChange,
        ready: mpsc::Sender<MovePreparation>,
    ) {
        if let Some(uri) = file_uri(path) {
            self.prepare_files(
                json!([uri]),
                match kind {
                    FileChange::Create => "dotdir/prepareCreate",
                    FileChange::Delete => "dotdir/prepareDelete",
                },
                ready,
            )
        }
    }
    pub fn committed(self, path: &Path, kind: FileChange) {
        if let Some(uri) = file_uri(path) {
            self.dispatch(
                match kind {
                    FileChange::Create => "dotdir/didCreate",
                    FileChange::Delete => "dotdir/didDelete",
                },
                &json!([uri]),
                None,
            );
            for c in self.languages.into_values() {
                let _ = c.send(Event::Committed(kind, uri.clone()));
            }
        }
    }
    fn prepare_files(
        self,
        files: Value,
        method: &'static str,
        ready: mpsc::Sender<MovePreparation>,
    ) {
        // Signal interest, then retain a sender until each host has synchronized.
        if !self.languages.is_empty() || !self.commands.is_empty() {
            let _ = ready.send(MovePreparation::Listening);
        }
        self.dispatch(method, &files, Some(&ready));
        for connection in self.languages.into_values() {
            let reply = RenameReply {
                ready: ready.clone(),
                root: connection.root.clone(),
            };
            let _ = connection.send(Event::PrepareRename {
                method,
                files: files.clone(),
                reply,
            });
        }
    }

    pub fn notify(self, source: &Path, destination: &Path, changed: &[String]) {
        if let (Some(old_uri), Some(new_uri)) = (file_uri(source), file_uri(destination)) {
            self.dispatch(
                "dotdir/didRenameFiles",
                &json!([{"oldUri":old_uri,"newUri":new_uri}]),
                None,
            );
            for connection in self.languages.into_values() {
                let _ = connection.send(Event::FilesRenamed {
                    old_uri: old_uri.clone(),
                    new_uri: new_uri.clone(),
                    changed: changed.to_vec(),
                });
            }
        }
    }
}

fn rename_uris(paths: &[(PathBuf, PathBuf)]) -> Option<Value> {
    let files = paths
        .iter()
        .map(|(old, new)| {
            let old_uri = file_uri(old)?;
            let new_uri = file_uri(new)?;
            Some(json!({"oldUri":old_uri,"newUri":new_uri}))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Value::Array(files))
}
