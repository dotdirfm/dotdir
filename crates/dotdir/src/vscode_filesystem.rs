//! Bidirectional requests between a live VS Code host and DotDir filesystem mounts.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::sync::{
    Weak,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

type PendingCalls = HashMap<u64, mpsc::Sender<Value>>;
pub(crate) struct Endpoint {
    send: Box<dyn Fn(Value) + Send + Sync>,
    calls: Mutex<PendingCalls>,
    next: AtomicU64,
    closed: AtomicBool,
}

impl Endpoint {
    pub fn new(send: impl Fn(Value) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            send: Box::new(send),
            calls: Mutex::default(),
            next: AtomicU64::new(1),
            closed: AtomicBool::new(false),
        })
    }

    pub fn disconnect(&self) {
        self.closed.store(true, Ordering::Release);
        self.calls.lock().unwrap().clear();
    }

    pub fn receive_result(&self, message: &mut Value) -> bool {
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
        (self.send)(json!({"op":"call","id":id,"params":params}));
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
        self.calls.lock().unwrap().remove(&id);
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
            .vscode_provider(&path.scheme)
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
    pub(crate) fn mount_vscode(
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
        let mut mounts = self.vscode.lock().unwrap();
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

    pub(super) fn vscode_provider(&self, scheme: &str) -> Option<ExtensionProvider> {
        self.vscode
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

    pub(crate) fn handle_vscode_fs(
        &self,
        endpoint: Arc<Endpoint>,
        message: Value,
    ) -> Result<Option<String>> {
        let scheme = message["scheme"].as_str().unwrap_or_default();
        match message["op"].as_str() {
            Some("register") => {
                self.mount_vscode(scheme, &endpoint, message["readonly"] == false)?
            }
            Some("dispose") => {
                self.vscode
                    .lock()
                    .unwrap()
                    .retain(|k, v| k != scheme || !v.owner.ptr_eq(&Arc::downgrade(&endpoint)));
            }
            Some("changed") => {
                if self
                    .vscode_provider(scheme)
                    .is_some_and(|v| v.owner.ptr_eq(&Arc::downgrade(&endpoint)))
                {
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

    pub(crate) fn workspace_fs(&self, params: &Value) -> Result<Value> {
        let raw = params["uri"].as_str().context("Missing filesystem URI")?;
        let (scheme, tail) = raw.split_once(':').context("Invalid filesystem URI")?;
        let method = params["method"]
            .as_str()
            .context("Missing filesystem method")?;
        let cancel = CancelToken::new();
        if scheme == "file" && method == "rename" {
            let from = url::Url::parse(raw)?
                .to_file_path()
                .map_err(|_| anyhow::anyhow!("Invalid local URI"))?;
            let to = url::Url::parse(params["target"].as_str().context("Missing destination")?)?
                .to_file_path()
                .map_err(|_| anyhow::anyhow!("Invalid local destination"))?;
            if params["options"]["overwrite"] == true {
                std::fs::rename(from, to)?;
            } else {
                dotdir_core::rename_no_replace(&from, &to)?;
            }
            return Ok(Value::Null);
        }
        if let Some(extension) = self.vscode_provider(scheme) {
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
