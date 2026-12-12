//! Bidirectional requests between a live extension host and DotDir filesystem mounts.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use dotdir_extension_api::services::FileRequest;
use serde_json::Value;
use std::sync::{
    OnceLock, Weak,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

pub type GitHandler = Arc<dyn Fn(Option<&Path>, bool, &Value) -> Result<Value> + Send + Sync>;

static GIT_HANDLER: OnceLock<GitHandler> = OnceLock::new();

pub fn install_git_handler(handler: GitHandler) {
    let _ = GIT_HANDLER.set(handler);
}

fn git_request(folder: Option<&Path>, trusted: bool, params: &Value) -> Result<Value> {
    let handler = GIT_HANDLER
        .get()
        .context("The VS Code Git provider is unavailable")?;
    handler(folder, trusted, params)
}

type PendingCalls = HashMap<u64, mpsc::Sender<Value>>;
struct Watch {
    owner: Weak<Endpoint>,
    scheme: String,
    id: u64,
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.upgrade() {
            (owner.send)(
                FileRequest::Unwatch {
                    scheme: self.scheme.clone(),
                    id: self.id,
                }
                .into_message(),
            );
        }
    }
}

type Scope = (Option<PathBuf>, bool);
type LocalRequest = (Scope, Value);

fn local_mutation(
    scope: &Scope,
    params: &Value,
    check: impl Fn() -> std::io::Result<()>,
) -> Result<Value> {
    use crate::local;
    use std::io::ErrorKind;
    let denied = || std::io::Error::from(ErrorKind::PermissionDenied);
    let root = scope
        .0
        .as_ref()
        .filter(|_| scope.1)
        .ok_or_else(denied)?
        .canonicalize()?;
    let resolve = |field: &str, follow| -> Result<PathBuf> {
        let path = url::Url::parse(params[field].as_str().context("Missing file URI")?)?
            .to_file_path()
            .map_err(|_| denied())?;
        Ok(local::resolve(&root, &path, follow)?)
    };
    let options = &params["options"];
    let overwrite = options["overwrite"] == true;
    check()?;
    match params["method"].as_str() {
        Some("writeFile") => {
            let path = resolve("uri", true)?;
            let bytes = STANDARD.decode(params["data"].as_str().context("Missing file data")?)?;
            local::write_checked(&path, &bytes, check)?;
        }
        Some("copy") => local::copy_checked(
            &resolve("uri", false)?,
            &resolve("target", false)?,
            overwrite,
            check,
        )?,
        Some("rename") => local::rename(
            &resolve("uri", false)?,
            &resolve("target", false)?,
            overwrite,
        )?,
        Some("createDirectory") => std::fs::create_dir_all(resolve("uri", true)?)?,
        Some("delete") if options["useTrash"] != true => {
            local::remove_path(&resolve("uri", false)?, options["recursive"] == true)?
        }
        _ => bail!("Unsupported local filesystem operation"),
    }
    Ok(Value::Null)
}

pub struct Endpoint {
    local_requests: OnceLock<mpsc::SyncSender<LocalRequest>>,
    pub workspace_scope: Arc<Mutex<(Option<PathBuf>, bool)>>,
    watches: Mutex<HashMap<u64, Watch>>,
    subscribers: Mutex<Vec<Weak<Endpoint>>>,
    send: Box<dyn Fn(Value) + Send + Sync>,
    calls: Mutex<PendingCalls>,
    next: AtomicU64,
    closed: AtomicBool,
}

impl Endpoint {
    pub fn new(send: impl Fn(Value) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            send: Box::new(send),
            workspace_scope: Default::default(),
            local_requests: Default::default(),
            watches: Default::default(),
            subscribers: Default::default(),
            calls: Mutex::default(),
            next: AtomicU64::new(1),
            closed: AtomicBool::new(false),
        })
    }

    pub fn disconnect(&self) {
        self.closed.store(true, Ordering::Release);
        self.watches.lock().unwrap().clear();
        self.calls.lock().unwrap().clear();
    }

    pub fn receive_result(self: &Arc<Self>, message: &mut Value) -> bool {
        // Like filesystem replies, Git requests must be serviced even while
        // the UI waits for extension activation. Keep protocol readers free.
        if message["op"] == "request"
            && (message["params"]["kind"] == "nativeGit"
                || message["params"]["uri"]
                    .as_str()
                    .is_some_and(|uri| uri.starts_with("file:")))
        {
            let worker = self.local_requests.get_or_init(|| {
                let endpoint = Arc::downgrade(self);
                let (tx, rx) = mpsc::sync_channel::<LocalRequest>(32);
                std::thread::spawn(move || {
                    for (scope, mut request) in rx {
                        let Some(host) = endpoint.upgrade() else {
                            return;
                        };
                        if host.closed.load(Ordering::Acquire) {
                            return;
                        }
                        let params = &request["params"];
                        let result = if params["kind"] == "nativeGit" {
                            let (folder, trusted) = host.workspace_scope.lock().unwrap().clone();
                            git_request(folder.as_deref(), trusted, params)
                        } else {
                            local_mutation(&scope, params, || {
                                if host.closed.load(Ordering::Acquire)
                                    || *host.workspace_scope.lock().unwrap() != scope
                                {
                                    return Err(std::io::ErrorKind::Interrupted.into());
                                }
                                Ok(())
                            })
                        };
                        let mut reply = json!({"op":"result","id":request["id"].take()});
                        match result {
                            Ok(value) => reply["value"] = value,
                            Err(error) => {
                                reply["error"] = json!(format!("{error:#}"));
                                reply["code"] = json!(fs_error_code(&error));
                            }
                        }
                        (host.send)(reply);
                    }
                });
                tx
            });
            let scope = self.workspace_scope.lock().unwrap().clone();
            let id = message["id"].clone();
            if worker.try_send((scope, message.take())).is_err() {
                (self.send)(
                    json!({"op":"result","id":id,"error":"Local worker unavailable","code":"Unavailable"}),
                );
            }
            return true;
        }
        if message["op"] != "result" {
            return false;
        }
        if let Some(id) = message["id"].as_u64()
            && let Some(reply) = self.calls.lock().unwrap().remove(&id)
        {
            let _ = reply.send(message.take());
        }
        true
    }

    fn call(&self, params: Value, cancel: &CancelToken) -> Result<Value> {
        ensure!(!cancel.is_cancelled(), "Filesystem operation cancelled");
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (send, recv) = mpsc::channel();
        {
            let mut calls = self.calls.lock().unwrap();
            ensure!(
                !self.closed.load(Ordering::Acquire),
                "Filesystem host disconnected"
            );
            calls.insert(id, send);
        }
        (self.send)(FileRequest::Call { id, params }.into_message());
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        let result = loop {
            match recv.recv_timeout(Duration::from_millis(100)) {
                Ok(message) => {
                    break if let Some(error) = message["error"].as_str() {
                        Err(anyhow::anyhow!("{}", error)
                            .context(message["code"].as_str().unwrap_or("Unavailable").to_owned()))
                    } else {
                        Ok(message["value"].clone())
                    };
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    break Err(anyhow::anyhow!("Filesystem host disconnected"));
                }
                Err(_) if cancel.is_cancelled() => {
                    break Err(anyhow::anyhow!("Filesystem operation cancelled"));
                }
                Err(_) if Instant::now() >= deadline => {
                    break Err(anyhow::anyhow!("Filesystem provider timed out"));
                }
                Err(_) => {}
            }
        };
        // Completed replies and disconnects already removed their entries.
        let abandoned = self.calls.lock().unwrap().remove(&id).is_some();
        if abandoned {
            (self.send)(FileRequest::Cancel { id }.into_message());
        }
        result
    }
}

#[derive(Clone)]
pub(super) struct ExtensionProvider {
    owner: Weak<Endpoint>,
    pub(super) writable: bool,
}

impl ExtensionProvider {
    pub(super) fn call(&self, params: Value, cancel: &CancelToken) -> Result<Value> {
        self.owner
            .upgrade()
            .context("Filesystem extension host has stopped")?
            .call(params, cancel)
    }
}

#[derive(Clone)]
pub struct ExtensionDocument {
    owner: Weak<Endpoint>,
    digest: String,
}

impl ExtensionProvider {
    pub(super) fn open_document(
        &self,
        path: &ProviderPath,
        cancel: &CancelToken,
    ) -> Result<(RemoteFile, Option<RemoteDocument>)> {
        let data = self.read_file(path, PREVIEW_LIMIT as usize, cancel)?;
        let target = self.writable.then(|| {
            RemoteDocument::Extension(ExtensionDocument {
                owner: self.owner.clone(),
                digest: format!("{:x}", Sha256::digest(&data)),
            })
        });
        Ok((
            RemoteFile {
                size: data.len() as u64,
                reader: Box::new(Cursor::new(data)),
            },
            target,
        ))
    }
}

impl ExtensionDocument {
    pub(super) fn save(
        mut self,
        fs: &Filesystems,
        path: &ProviderPath,
        data: Vec<u8>,
        cancel: &CancelToken,
    ) -> Result<RemoteDocument> {
        let provider = fs
            .extension_provider(&path.scheme)
            .filter(|p| p.writable && p.owner.ptr_eq(&self.owner))
            .context("The filesystem provider changed. Your edits are still open.")?;
        provider.call(json!({"method":"saveDocument","uri":panel_uri(path),"digest":self.digest,"data":STANDARD.encode(&data)}), cancel)?;
        self.digest = format!("{:x}", Sha256::digest(data));
        Ok(RemoteDocument::Extension(self))
    }
}

impl Provider for ExtensionProvider {
    fn read_directory(
        &self,
        path: &ProviderPath,
        cancel: &CancelToken,
    ) -> Result<Vec<ProviderEntry>> {
        Ok(serde_json::from_value(self.call(
            json!({"method":"panelDirectory","uri":panel_uri(path)}),
            cancel,
        )?)?)
    }
    fn read_file(
        &self,
        path: &ProviderPath,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<u8>> {
        let data = self.call(
            json!({"method":"readFile","uri":panel_uri(path),"limit":limit}),
            cancel,
        )?;
        Ok(STANDARD.decode(data.as_str().context("Invalid provider file contents")?)?)
    }
}

// Panel paths begin at the provider's authority-less root. Extension-to-extension
// requests carry the original URI, including its authority.
pub(super) fn panel_uri(path: &ProviderPath) -> String {
    let display = path.to_string();
    format!("{}:/{}", path.scheme, display.split_once("://").unwrap().1)
}

impl Filesystems {
    pub fn mount_extension(
        &self,
        scheme: &str,
        endpoint: &Arc<Endpoint>,
        writable: bool,
    ) -> Result<()> {
        ensure!(
            valid_scheme(scheme)
                && scheme == scheme.to_ascii_lowercase()
                && scheme != "file"
                && !self.providers.contains_key(scheme)
                && !self.remote.contains_key(scheme),
            "Unavailable filesystem scheme: {scheme}"
        );
        let mut mounts = self.extension_providers.lock().unwrap();
        if let Some(owner) = mounts.get(scheme).and_then(|provider| {
            provider
                .owner
                .upgrade()
                .filter(|p| !p.closed.load(Ordering::Acquire))
        }) {
            ensure!(
                Arc::ptr_eq(endpoint, &owner),
                "Another extension host provides {scheme}"
            );
        }
        mounts.insert(
            scheme.into(),
            ExtensionProvider {
                owner: Arc::downgrade(endpoint),
                writable,
            },
        );
        Ok(())
    }

    pub(super) fn extension_provider(&self, scheme: &str) -> Option<ExtensionProvider> {
        self.extension_providers
            .lock()
            .unwrap()
            .get(scheme)
            .filter(|mount| {
                mount
                    .owner
                    .upgrade()
                    .is_some_and(|p| !p.closed.load(Ordering::Acquire))
            })
            .cloned()
    }

    pub fn handle_extension_fs(
        &self,
        endpoint: Arc<Endpoint>,
        message: Value,
    ) -> Result<Option<String>> {
        let scheme = message["scheme"].as_str().unwrap_or_default();
        match message["op"].as_str() {
            Some("register") => {
                self.mount_extension(scheme, &endpoint, message["readonly"] == false)?
            }
            Some("dispose") => {
                self.extension_providers
                    .lock()
                    .unwrap()
                    .retain(|k, v| k != scheme || !v.owner.ptr_eq(&Arc::downgrade(&endpoint)));
            }
            Some("watch") => {
                let key = message["id"].as_u64().context("Missing watch id")?;
                let uri = message["uri"].as_str().context("Missing watch URI")?;
                ensure!(uri.starts_with(&format!("{scheme}:")), "Wrong watch scheme");
                let Some(owner) = self
                    .extension_provider(scheme)
                    .and_then(|p| p.owner.upgrade())
                else {
                    // Built-in mounts without change notifications still support search.
                    return Ok(None);
                };
                let id = owner.next.fetch_add(1, Ordering::Relaxed);
                let weak = Arc::downgrade(&endpoint);
                {
                    let mut subscribers = owner.subscribers.lock().unwrap();
                    subscribers.retain(|e| e.strong_count() > 0);
                    if !subscribers.iter().any(|e| e.ptr_eq(&weak)) {
                        subscribers.push(weak);
                    }
                }
                endpoint.watches.lock().unwrap().insert(
                    key,
                    Watch {
                        owner: Arc::downgrade(&owner),
                        scheme: scheme.into(),
                        id,
                    },
                );
                (owner.send)(
                    FileRequest::Watch {
                        scheme: scheme.into(),
                        uri: uri.into(),
                        id,
                    }
                    .into_message(),
                );
            }
            Some("unwatch") => {
                if let Some(id) = message["id"].as_u64() {
                    endpoint.watches.lock().unwrap().remove(&id);
                }
            }
            Some("changed") => {
                if self
                    .extension_provider(scheme)
                    .is_some_and(|v| v.owner.ptr_eq(&Arc::downgrade(&endpoint)))
                {
                    let owner = Arc::downgrade(&endpoint);
                    let subscribers = endpoint.subscribers.lock().unwrap().clone();
                    for receiver in subscribers.iter().filter_map(Weak::upgrade) {
                        if receiver
                            .watches
                            .lock()
                            .unwrap()
                            .values()
                            .any(|w| w.scheme == scheme && w.owner.ptr_eq(&owner))
                        {
                            (receiver.send)(message.clone());
                        }
                    }
                    return Ok(Some(scheme.to_owned()));
                }
            }
            Some("request") => {
                let files = self.without_password_prompts();
                std::thread::spawn(move || {
                    let id = &message["id"];
                    let reply = match files.workspace_fs(&message["params"]) {
                        Ok(value) => json!({"op":"result","id":id,"value":value}),
                        Err(error) => {
                            json!({"op":"result","id":id,"error":format!("{error:#}"),"code":fs_error_code(&error)})
                        }
                    };
                    (endpoint.send)(reply);
                });
            }
            _ => bail!("Unknown filesystem host message"),
        }
        Ok(None)
    }

    pub fn workspace_fs(&self, params: &Value) -> Result<Value> {
        let raw = params["uri"].as_str().context("Missing filesystem URI")?;
        let (scheme, tail) = raw.split_once(':').context("Invalid filesystem URI")?;
        let method = params["method"]
            .as_str()
            .context("Missing filesystem method")?;
        let cancel = CancelToken::new();
        ensure!(
            scheme != "file",
            "Local requests require a workspace endpoint"
        );
        if let Some(extension) = self.extension_provider(scheme) {
            let mut params = params.clone();
            params["limit"] = json!(PREVIEW_LIMIT);
            return extension.call(params, &cancel);
        }
        let path = ProviderPath::parse(&format!("{scheme}://{}", tail.trim_start_matches('/')))?
            .context("Invalid filesystem URI")?;
        self.check(&path)?;
        let entry = || -> Result<ProviderEntry> {
            match path.parent() {
                None => Ok(ProviderEntry {
                    name: String::new(),
                    directory: true,
                    size: 0,
                    modified_ms: 0,
                }),
                Some(parent) => self
                    .read_directory(&parent)?
                    .into_iter()
                    .find(|e| Some(e.name.as_str()) == path.name())
                    .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound).into()),
            }
        };
        match method {
            "stat" => {
                let e = entry()?;
                Ok(
                    json!({"type":if e.directory {2} else {1}, "size":e.size,"ctime":0,"mtime":e.modified_ms}),
                )
            }
            "readDirectory" => Ok(Value::Array(
                self.read_directory(&path)?
                    .into_iter()
                    .map(|e| json!([e.name, if e.directory { 2 } else { 1 }]))
                    .collect(),
            )),
            "readFile" => Ok(json!(STANDARD.encode(self.read_file(
                &path,
                PREVIEW_LIMIT as usize,
                &cancel
            )?))),
            _ if !self.can_change_remote(&path) => {
                Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into())
            }
            "createDirectory" => {
                self.create_remote_dir(&path, &cancel)?;
                Ok(Value::Null)
            }
            "writeFile" => {
                let data =
                    STANDARD.decode(params["data"].as_str().context("Missing file contents")?)?;
                let previous = self.upload_version(&path, &cancel)?;
                ensure!(
                    !previous.as_ref().is_some_and(|v| v.directory),
                    "FileIsADirectory"
                );
                self.upload(
                    &path,
                    Upload {
                        size: data.len() as u64,
                        reader: &mut Cursor::new(data),
                        previous: previous.as_ref(),
                        progress: &mut |_| {},
                    },
                    &cancel,
                )?;
                Ok(Value::Null)
            }
            "delete" => {
                let version = self
                    .upload_version(&path, &cancel)?
                    .ok_or(std::io::ErrorKind::NotFound)
                    .map_err(std::io::Error::from)?;
                ensure!(
                    !version.directory || self.read_directory(&path)?.is_empty(),
                    "Removal of non-empty remote folders through workspace.fs is unsupported"
                );
                self.remove_remote(&path, &version, &cancel)?;
                Ok(Value::Null)
            }
            "rename" | "copy" => {
                let target =
                    ProviderPath::parse(params["target"].as_str().context("Missing destination")?)?
                        .context("Invalid destination URI")?;
                ensure!(
                    self.same_remote_connection(&path, &target),
                    "Transfer requires the same connection"
                );
                if path == target {
                    return if method == "rename" {
                        Ok(Value::Null)
                    } else {
                        Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists).into())
                    };
                }
                ensure!(
                    !self.remote_within(&target, &path),
                    "The destination is inside the source"
                );
                let source = self
                    .upload_version(&path, &cancel)?
                    .ok_or(std::io::ErrorKind::NotFound)
                    .map_err(std::io::Error::from)?;
                let previous = self.upload_version(&target, &cancel)?;
                if previous.is_some() && params["options"]["overwrite"] != true {
                    return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists).into());
                }
                ensure!(
                    self.native_transfer(
                        &path,
                        &target,
                        NativeTransfer {
                            source: &source,
                            previous: previous.as_ref(),
                            moving: method == "rename"
                        },
                        &cancel
                    )?,
                    "Native transfer is unavailable"
                );
                Ok(Value::Null)
            }
            _ => bail!("Unsupported filesystem method: {method}"),
        }
    }
}

fn fs_error_code(error: &anyhow::Error) -> &str {
    use std::io::ErrorKind;
    match error.downcast_ref::<std::io::Error>().map(|e| e.kind()) {
        Some(ErrorKind::NotFound) => "FileNotFound",
        Some(ErrorKind::AlreadyExists) => "FileExists",
        Some(ErrorKind::PermissionDenied) => "NoPermissions",
        Some(ErrorKind::NotADirectory) => "FileNotADirectory",
        Some(ErrorKind::IsADirectory) => "FileIsADirectory",
        _ => match error.to_string().as_str() {
            "FileNotFound" => "FileNotFound",
            "FileExists" => "FileExists",
            "NoPermissions" => "NoPermissions",
            "FileNotADirectory" => "FileNotADirectory",
            "FileIsADirectory" => "FileIsADirectory",
            _ => "Unavailable",
        },
    }
}

#[test]
fn provider_changes_reach_subscribers_until_disconnect() -> Result<()> {
    let files = Filesystems::new(ExtensionLogs::default());
    let channel = || {
        let (tx, rx) = mpsc::channel();
        (
            Endpoint::new(move |m| {
                let _ = tx.send(m);
            }),
            rx,
        )
    };
    let (owner, requests) = channel();
    let (client, changes) = channel();
    files.mount_extension("sample", &owner, true)?;
    files.handle_extension_fs(
        client.clone(),
        json!({"op":"watch","scheme":"sample","uri":"sample:/src","id":42}),
    )?;
    let watch = requests.try_recv()?;
    assert_eq!(watch["op"], "watch");
    let event =
        json!({"op":"changed","scheme":"sample","changes":[{"type":2,"uri":"sample:/src/a"}]});
    files.handle_extension_fs(owner.clone(), event.clone())?;
    assert_eq!(changes.try_recv()?, event);
    client.disconnect();
    let stop = requests.try_recv()?;
    assert_eq!(stop["op"], "unwatch");
    assert_eq!(stop["id"], watch["id"]);
    files.handle_extension_fs(owner, event)?;
    assert!(changes.try_recv().is_err());
    Ok(())
}

#[test]
fn cancelled_calls_ignore_late_replies_and_disconnect_settles_waiters() -> Result<()> {
    let (tx, rx) = mpsc::channel();
    let endpoint = Endpoint::new(move |m| tx.send(m).unwrap());
    let cancel = CancelToken::new();
    let start = |token: CancelToken| {
        let host = endpoint.clone();
        std::thread::spawn(move || host.call(json!({"method":"stat"}), &token))
    };
    let first = start(cancel.clone());
    let call = rx.recv_timeout(Duration::from_secs(2))?;
    cancel.cancel();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2))?,
        json!({"op":"cancel","id":call["id"]})
    );
    assert!(
        first
            .join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    assert!(endpoint.call(Value::Null, &cancel).is_err());
    assert!(rx.try_recv().is_err());
    let next = start(CancelToken::new());
    let second = rx.recv_timeout(Duration::from_secs(2))?;
    assert_ne!(call["id"], second["id"]);
    assert!(endpoint.receive_result(&mut json!({"op":"result","id":call["id"],"value":"late"})));
    endpoint.disconnect();
    assert!(
        next.join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("disconnected")
    );
    assert!(endpoint.calls.lock().unwrap().is_empty());
    Ok(())
}

#[test]
fn local_requests_preserve_destinations_and_enforce_scope() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let workspace = dir.path().join("workspace");
    std::fs::create_dir(&workspace)?;
    let dest = workspace.join("data");
    let uri = |path: &Path| url::Url::from_file_path(path).unwrap().to_string();
    let (tx, rx) = mpsc::channel();
    let endpoint = Endpoint::new(move |message| tx.send(message).unwrap());
    let call = |params: Value| {
        assert!(endpoint.receive_result(&mut json!({"op":"request","id":1,"params":params})));
        rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap()
    };
    let write = json!({"method":"writeFile","uri":uri(&dest),"data":STANDARD.encode(b"keep")});
    *endpoint.workspace_scope.lock().unwrap() = (Some(workspace.clone()), false);
    assert_eq!(call(write.clone())["code"], "NoPermissions");
    endpoint.workspace_scope.lock().unwrap().1 = true;
    assert!(call(write.clone())["error"].is_null());
    let source = workspace.join("source");
    for method in ["rename", "copy"] {
        let mut transfer = json!({"method":method,"uri":uri(&source),"target":uri(&dest),"options":{"overwrite":true}});
        assert_eq!(call(transfer.clone())["code"], "FileNotFound");
        std::fs::write(&source, b"new")?;
        transfer["options"]["overwrite"] = false.into();
        assert_eq!(call(transfer.clone())["code"], "FileExists");
        transfer["target"] = uri(&dir.path().join("outside")).into();
        assert_eq!(call(transfer)["code"], "NoPermissions");
        std::fs::remove_file(&source)?;
        assert_eq!(std::fs::read(&dest)?, b"keep");
    }
    let mut changed = write;
    changed["data"] = STANDARD.encode(b"changed").into();
    let checks = std::cell::Cell::new(0);
    assert!(
        local_mutation(&(Some(workspace), true), &changed, || {
            if checks.replace(1) == 0 {
                Ok(())
            } else {
                Err(std::io::ErrorKind::Interrupted.into())
            }
        })
        .is_err()
    );
    assert_eq!(std::fs::read(dest)?, b"keep");
    Ok(())
}
