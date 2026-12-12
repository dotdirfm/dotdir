// One serial worker per mount. Blocking provider reads never hold the editor's
// overlay lock or block LSP dispatch, including shutdown and cancellation.
use super::*;
use crate::filesystems::{ProviderEntry, ProviderPath};
use anyhow::ensure;
use dotdir_core::copy::CancelToken;
use std::sync::mpsc;

const FILE_LIMIT: usize = 4 * 1024 * 1024;
const CACHE_LIMIT: usize = 32 * 1024 * 1024;
const LIST_LIMIT: usize = 256;
const ENTRY_LIMIT: usize = 32_768;
enum Job {
    Read(Value, mpsc::Sender<Value>),
    Invalidate(ProviderPath),
}
pub(crate) struct Remote {
    jobs: mpsc::SyncSender<Job>,
    cancel: CancelToken,
}
impl Remote {
    pub fn new(root: ProviderPath, fs: Filesystems, open: OpenFiles) -> Self {
        let (jobs, rx) = mpsc::sync_channel(128);
        let cancel = CancelToken::new();
        let mut cache = Cache {
            root,
            fs,
            open,
            cancel: cancel.clone(),
            directories: HashMap::new(),
            files: HashMap::new(),
            bytes: 0,
            entries: 0,
        };
        std::thread::spawn(move || {
            while let Ok(job) = rx.recv() {
                if cache.cancel.is_cancelled() {
                    break;
                }
                match job {
                    Job::Invalidate(path) => {
                        if let Some(old) = cache.files.remove(&path) {
                            cache.bytes -= old.len()
                        }
                        if let Some(parent) = path.parent()
                            && let Some(old) = cache.directories.remove(&parent)
                        {
                            cache.entries -= old.len()
                        }
                    }
                    Job::Read(message, out) => {
                        let id = &message["id"];
                        let response = match cache.serve(&message["params"]) {
                            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                            Err(error) => {
                                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":error.to_string()}})
                            }
                        };
                        let _ = out.send(response);
                    }
                }
            }
        });
        Self { jobs, cancel }
    }
    pub fn request(&self, message: Value, out: mpsc::Sender<Value>) -> Result<()> {
        self.jobs
            .try_send(Job::Read(message, out))
            .map_err(|_| anyhow::anyhow!("Remote TypeScript request queue unavailable"))
    }
    pub fn invalidate(&self, path: ProviderPath) {
        if self.jobs.try_send(Job::Invalidate(path)).is_err() {
            self.cancel()
        }
    }
    pub fn cancel(&self) {
        self.cancel.cancel()
    }
}
struct Cache {
    root: ProviderPath,
    fs: Filesystems,
    open: OpenFiles,
    cancel: CancelToken,
    directories: HashMap<ProviderPath, HashMap<String, ProviderEntry>>,
    files: HashMap<ProviderPath, String>,
    bytes: usize,
    entries: usize,
}
impl Cache {
    fn list(&mut self, path: &ProviderPath) -> Result<&HashMap<String, ProviderEntry>> {
        if !self.directories.contains_key(path) {
            ensure!(
                self.directories.len() < LIST_LIMIT,
                "Remote directory budget reached"
            );
            let entries = self.fs.read_directory_cancellable(path, &self.cancel)?;
            ensure!(
                entries.len() <= ENTRY_LIMIT - self.entries,
                "Remote listing too large"
            );
            self.entries += entries.len();
            self.directories.insert(
                path.clone(),
                entries.into_iter().map(|e| (e.name.clone(), e)).collect(),
            );
        }
        Ok(&self.directories[path])
    }
    fn serve(&mut self, params: &Value) -> Result<Value> {
        let relative = params["path"].as_str().context("Missing path")?;
        let mut path = self.root.clone();
        let mut directory = true;
        let mut exists = true;
        for name in relative.split('/').filter(|_| !relative.is_empty()) {
            let child = path.checked_child(name)?;
            let entry = if directory {
                self.list(&path)?.get(name)
            } else {
                None
            };
            directory = entry.is_some_and(|e| e.directory);
            exists = entry.is_some();
            path = child;
        }
        let location = Location::Provider(path.clone());
        let overlay = self.open.read().unwrap().get(&location).cloned();
        let file = overlay.is_some() || (exists && !directory);
        Ok(match params["operation"].as_str() {
            Some("fileExists") => json!(file),
            Some("directoryExists") => json!(directory),
            Some("getAccessibleEntries") if directory => {
                // Only enumerate open branches during wildcard project discovery. Direct
                // imports and config lookups can still resolve sibling directories.
                let open = self
                    .open
                    .read()
                    .unwrap()
                    .keys()
                    .filter_map(|l| {
                        if let Location::Provider(p) = l {
                            Some(p.clone())
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                let mut files = Vec::new();
                let mut directories = Vec::new();
                for e in self.list(&path)?.values() {
                    if !e.directory {
                        files.push(&e.name)
                    } else if open.iter().any(|p| {
                        p.relative_to(&path)
                            .is_some_and(|parts| parts.first() == Some(&e.name))
                    }) {
                        directories.push(&e.name)
                    }
                }
                files.sort();
                directories.sort();
                json!({"files":files,"directories":directories})
            }
            Some("readFile") if file => {
                if let Some(text) = overlay {
                    return Ok(json!(text.to_string()));
                }
                if !self.files.contains_key(&path) {
                    let data = self.fs.read_file(
                        &path,
                        FILE_LIMIT.min(CACHE_LIMIT - self.bytes),
                        &self.cancel,
                    )?;
                    let text = String::from_utf8(data)?;
                    self.bytes += text.len();
                    self.files.insert(path.clone(), text);
                }
                json!(self.files[&path])
            }
            _ => Value::Null,
        })
    }
}
