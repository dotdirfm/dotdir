use crate::{
    advisory::{self, Versions},
    features::{Audit, Item, Settings, actions},
    network::Http,
    project,
    registry::Registry,
};
use anyhow::Result;
use dotdir_language_protocol::{read_message, write_message};
use lsp_types::{Position, Range};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{task::JoinSet, time::sleep};
use url::Url;

fn send(message: Value) -> Result<()> {
    write_message(&mut io::stdout().lock(), &message)
}

fn reply(id: &Value, result: Value) -> Result<()> {
    send(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

fn local(uri: &str) -> Option<PathBuf> {
    Url::parse(uri).ok()?.to_file_path().ok()
}

#[derive(Default)]
struct Snapshot {
    items: Vec<Item>,
    changed: Arc<tokio::sync::Notify>,
    loaded: bool,
    closed: bool,
}

struct Document {
    uri: String,
    text: String,
    version: i64,
    state: Arc<Mutex<Snapshot>>,
    worker: tokio::task::JoinHandle<()>,
}
impl Drop for Document {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap();
        state.closed = true;
        state.changed.notify_waiters();
        self.worker.abort();
    }
}

impl Document {
    fn completion(&self, id: Value, pos: Position) {
        let state = self.state.clone();
        tokio::spawn(async move {
            // Keep the protocol reader responsive while a cold lookup is pending.
            let ready = async {
                loop {
                    let changed = {
                        let state = state.lock().unwrap();
                        if state.closed {
                            return vec![];
                        }
                        if state.loaded {
                            let Some(item) = state
                                .items
                                .iter()
                                .find(|i| i.dep.value.start <= pos && pos <= i.dep.value.end)
                            else {
                                return vec![];
                            };
                            if item.meta.is_some()
                                || item.failed
                                || item.dep.registry.is_none()
                                || item.dep.catalog.is_some()
                            {
                                return item.complete(pos);
                            }
                        }
                        state.changed.clone().notified_owned()
                    };
                    changed.await;
                }
            };
            let items = tokio::time::timeout(Duration::from_secs(2), ready)
                .await
                .unwrap_or_default();
            let _ = reply(&id, Value::Array(items));
        });
    }

    fn query(&self, method: &str, params: &Value, settings: &Settings) -> Result<Value> {
        let snapshot = self.state.lock().unwrap();
        let items = &snapshot.items;
        Ok(match method {
            "textDocument/inlayHint" => {
                let range = serde_json::from_value(params["range"].clone())?;
                Value::Array(
                    items
                        .iter()
                        .filter_map(|i| i.hint(&settings.inlay_hints, range))
                        .collect(),
                )
            }
            "textDocument/hover" => {
                let pos: Position = serde_json::from_value(params["position"].clone())?;
                items
                    .iter()
                    .find(|i| i.dep.span.start <= pos && pos <= i.dep.span.end)
                    .map(Item::hover)
                    .unwrap_or_default()
            }
            "textDocument/codeAction" => {
                let range: Range = serde_json::from_value(params["range"].clone())?;
                Value::Array(actions(&self.uri, self.version, items, range))
            }
            _ => Value::Null,
        })
    }
}

struct Analysis {
    state: Arc<Mutex<Snapshot>>,
    uri: String,
    version: i64,
    http: Arc<Http>,
    settings: Settings,
}

impl Analysis {
    // All publications are serialized with document replacement. A stale
    // worker cannot clear a newer document's diagnostics, even after reopen.
    fn publish(&self, change: impl FnOnce(&mut Snapshot)) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut state = self.state.lock().unwrap();
        if state.closed {
            return;
        }
        change(&mut state);
        state.changed.notify_waiters();
        let diagnostics = state
            .items
            .iter()
            .flat_map(Item::diagnostics)
            .collect::<Vec<_>>();
        let _ = send(
            json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{
                "uri":self.uri,"version":self.version,"diagnostics":diagnostics
            }}),
        );
        let _ = send(
            json!({"jsonrpc":"2.0","method":"workspace/inlayHint/refresh","id":NEXT.fetch_add(1,Ordering::Relaxed)}),
        );
    }

    async fn analyze(self, root: PathBuf, path: PathBuf, text: String) {
        sleep(Duration::from_millis(110)).await;
        let Ok(deps) =
            tokio::task::spawn_blocking(move || project::load(&root, &path, &text)).await
        else {
            return;
        };
        let mut groups: HashMap<Registry, Versions> = HashMap::new();
        let mut tasks = JoinSet::new();
        let mut items = vec![];
        for dep in deps {
            let mut audit = Audit::Off;
            if self.settings.registry
                && let Some(reg) = &dep.registry
            {
                let names = groups.entry(reg.clone()).or_default();
                if !names.contains_key(&dep.name) {
                    let (http, registry, name) = (self.http.clone(), reg.clone(), dep.name.clone());
                    tasks.spawn(async move {
                        let meta = http.metadata(&registry, &name).await;
                        Update::Package(name, meta)
                    });
                }
                let versions = names.entry(dep.name.clone()).or_default();
                if self.settings.audit {
                    for v in dep.versions() {
                        let version = v.to_string();
                        if !versions.contains(&version) {
                            versions.push(version)
                        }
                    }
                    if !versions.is_empty() {
                        audit = Audit::Pending
                    }
                }
            }
            items.push(Item {
                dep,
                meta: None,
                audit,
                failed: !self.settings.registry,
            });
        }
        self.publish(|s| {
            s.items = items;
            s.loaded = true
        });
        for (reg, mut versions) in groups {
            versions.retain(|_, values| !values.is_empty());
            if versions.is_empty() {
                continue;
            }
            let http = self.http.clone();
            tasks.spawn(async move {
                let reports = http.audit(reg.clone(), versions).await;
                Update::Audit(reg, reports)
            });
        }
        while let Some(update) = tasks.join_next().await {
            let Ok(update) = update else { continue };
            sleep(Duration::from_millis(35)).await;
            self.publish(|s| {
                update.apply(&mut s.items);
                while let Some(Ok(next)) = tasks.try_join_next() {
                    next.apply(&mut s.items)
                }
            })
        }
        if self.settings.osv_fallback {
            let candidates = self
                .state
                .lock()
                .unwrap()
                .items
                .iter()
                .filter(|i| {
                    matches!(i.audit, Audit::Unavailable)
                        && !i.dep.name.starts_with('@')
                        && i.dep.registry.as_ref().is_some_and(Registry::public)
                        && i.meta.as_ref().is_some_and(|m| {
                            i.dep
                                .versions()
                                .all(|v| m.releases.iter().any(|r| &r.version == v))
                        })
                })
                .map(|i| {
                    (
                        i.dep.name.clone(),
                        i.dep
                            .versions()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>();
            for (name, versions) in candidates {
                if let Some(reports) = advisory::osv(&self.http, &name, &versions).await {
                    let checked = Arc::new(advisory::Reports::from([(name.clone(), reports)]));
                    self.publish(|s| {
                        for i in &mut s.items {
                            if i.dep.name == name && matches!(i.audit, Audit::Unavailable) {
                                i.audit = Audit::Checked(checked.clone())
                            }
                        }
                    });
                }
            }
        }
    }
}

enum Update {
    Package(String, Option<Arc<crate::network::Metadata>>),
    Audit(Registry, Option<Arc<advisory::Reports>>),
}
impl Update {
    fn apply(self, items: &mut [Item]) {
        for i in items {
            match &self {
                Self::Package(name, meta) if i.dep.name == *name && !i.dep.local => {
                    i.failed = meta.is_none();
                    i.meta = meta.clone();
                }
                Self::Audit(reg, reports)
                    if i.dep.registry.as_ref() == Some(reg)
                        && matches!(i.audit, Audit::Pending) =>
                {
                    i.audit = reports.clone().map_or(Audit::Unavailable, Audit::Checked);
                }
                _ => {}
            }
        }
    }
}

struct Server {
    root: Option<PathBuf>,
    settings: Settings,
    http: Arc<Http>,
    docs: HashMap<String, Document>,
}

impl Server {
    fn open(&mut self, uri: &str, version: i64, text: String) {
        let (Some(root), Some(path)) = (self.root.clone(), local(uri)) else {
            return;
        };
        if !path.starts_with(&root)
            || path
                .file_name()
                .is_none_or(|name| name != "package.json" && name != "pnpm-workspace.yaml")
        {
            return;
        }
        self.docs.remove(uri);
        let state = Arc::new(Mutex::new(Snapshot::default()));
        let analysis = Analysis {
            state: state.clone(),
            uri: uri.into(),
            version,
            http: self.http.clone(),
            settings: self.settings.clone(),
        };
        let worker = tokio::spawn(analysis.analyze(root, path, text.clone()));
        self.docs.insert(
            uri.into(),
            Document {
                uri: uri.into(),
                text,
                version,
                state,
                worker,
            },
        );
    }
    fn reload(&mut self, uri: &str) {
        if let Some(doc) = self.docs.get(uri) {
            self.open(uri, doc.version, doc.text.clone())
        }
    }
    fn handle(&mut self, msg: Value) -> Result<()> {
        let Some(method) = msg["method"].as_str() else {
            return Ok(());
        };
        let params = &msg["params"];
        let doc = &params["textDocument"];
        let uri = doc["uri"].as_str().unwrap_or_default();
        let id = &msg["id"];
        match method {
            "initialize" => {
                self.root = params["rootUri"].as_str().and_then(local);
                reply(
                    id,
                    json!({"capabilities":{
                        "textDocumentSync":{"openClose":true,"change":1,"save":true},
                        "hoverProvider":true,"inlayHintProvider":true,
                        "codeActionProvider":{"codeActionKinds":["quickfix"]},
                        "completionProvider":{"triggerCharacters":["\"","'","^","~","."," "]}
                    }}),
                )?;
            }
            "workspace/didChangeConfiguration" | "workspace/didChangeWatchedFiles" => {
                if let Some(settings) = params.get("settings") {
                    self.settings =
                        serde_json::from_value(settings.clone()).unwrap_or_else(|_| Settings {
                            registry: false,
                            ..Default::default()
                        });
                }
                for uri in self.docs.keys().cloned().collect::<Vec<_>>() {
                    self.reload(&uri)
                }
            }
            "textDocument/didOpen" | "textDocument/didChange" => {
                if let Some(text) = doc["text"]
                    .as_str()
                    .or_else(|| params["contentChanges"].as_array()?.last()?["text"].as_str())
                {
                    self.open(uri, doc["version"].as_i64().unwrap_or(0), text.into());
                }
            }
            "textDocument/didSave" if uri.ends_with("/pnpm-workspace.yaml") => {
                for key in self.docs.keys().cloned().collect::<Vec<_>>() {
                    self.reload(&key)
                }
            }
            "textDocument/didSave" => self.reload(uri),
            "textDocument/didClose" => {
                self.docs.remove(uri);
            }
            "shutdown" => {
                self.docs.clear();
                reply(id, Value::Null)?
            }
            _ if !id.is_null() => {
                if let Some(document) = self.docs.get(uri) {
                    if method == "textDocument/completion"
                        && self.settings.registry
                        && let Ok(pos) = serde_json::from_value(params["position"].clone())
                    {
                        document.completion(id.clone(), pos)
                    } else {
                        reply(
                            id,
                            document
                                .query(method, params, &self.settings)
                                .unwrap_or_default(),
                        )?
                    }
                } else {
                    reply(id, Value::Null)?
                }
            }
            _ => {}
        }
        Ok(())
    }
}

pub fn run() -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let _guard = runtime.enter();
    let mut server = Server {
        root: None,
        settings: Settings::default(),
        http: Arc::new(Http::new()?),
        docs: HashMap::new(),
    };
    let mut stdin = io::stdin().lock();
    while let Ok(message) = read_message(&mut stdin) {
        if message["method"] == "exit" {
            break;
        }
        server.handle(message)?;
    }
    Ok(())
}
