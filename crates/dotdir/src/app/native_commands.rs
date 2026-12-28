//! Signed command workers share the guest endpoint with QuickJS. Each
//! invocation owns one framed process and may make nested service requests.
mod debug;
use crate::native_package::{Capability, Service, Services};
use anyhow::{Context, Result, ensure};
use dotdir_extension_api::access::Permission;
use dotdir_extension_host::{
    Contribution, ExtensionReply, LoadedExtension, Manifest, ServiceCall, ServiceHandler,
};
use dotdir_provider_api::{
    Cancellation, Worker,
    component::{ArgumentSpec, Reply},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub(crate) fn contributions(m: &Value) -> Result<Vec<Contribution>> {
    let list: Vec<Contribution> =
        serde_json::from_value(m["contributes"]["guestCommands"].clone())?;
    ensure!(
        !list.is_empty() && list.len() <= 256,
        "Invalid guest commands"
    );
    let mut ids = BTreeSet::new();
    for c in &list {
        ensure!(
            !c.id.trim().is_empty()
                && c.id.len() <= 128
                && !c.title.trim().is_empty()
                && c.title.len() <= 256
                && c.arguments
                    .as_ref()
                    .is_none_or(|spec| spec.valid()
                        && m["dotdirNative"]["component"]["world"] == "zed@0.7.0")
                && !c.panel
                && c.viewer.is_none()
                && ids.insert(&c.id),
            "Invalid or duplicate command"
        );
    }
    Ok(list)
}

#[derive(Default)]
pub(super) struct Commands(BTreeMap<String, Arc<Instance>>);
impl Drop for Commands {
    fn drop(&mut self) {
        for instance in self.0.values() {
            instance.stop.cancel();
        }
    }
}
impl Commands {
    pub fn register(
        &mut self,
        services: &Services,
        handler: ServiceHandler,
    ) -> Result<Vec<LoadedExtension>> {
        let mut loaded = vec![];
        for (service, m) in services.matching(Capability::Commands) {
            let permissions = serde_json::from_value(
                m.get("dotdirPermissions")
                    .cloned()
                    .unwrap_or_else(|| json!([])),
            )?;
            let manifest = Manifest {
                id: service.id.clone(),
                name: m["displayName"].as_str().unwrap_or(&service.id).into(),
                version: m["version"].as_str().unwrap_or_default().into(),
                api_version: 1,
                main: String::new(),
                permissions,
            };
            let contributions = contributions(m)?;
            self.0.insert(
                service.id.clone(),
                Arc::new(Instance {
                    service: service.clone(),
                    manifest: manifest.clone(),
                    digest: m["dotdirManifestSha256"].clone(),
                    commands: contributions
                        .iter()
                        .map(|c| (c.id.clone(), c.arguments.clone()))
                        .collect(),
                    handler: handler.clone(),
                    stop: Default::default(),
                    next: AtomicU64::new(1),
                    session: Default::default(),
                    responses: Default::default(),
                    cancelled: Default::default(),
                }),
            );
            loaded.push(LoadedExtension {
                manifest,
                contributions,
                command_line: Default::default(),
                cache_hit: false,
            });
        }
        Ok(loaded)
    }
    pub fn get(&self, owner: &str) -> Option<&Arc<Instance>> {
        self.0.get(owner)
    }
}

struct PendingCall {
    reply: mpsc::Sender<Value>,
    deadline: Instant,
    invocation: Cancellation,
    claimed: bool,
}
impl PendingCall {
    fn claim(&mut self, now: Instant) -> bool {
        if self.claimed || now >= self.deadline || self.invocation.cancelled() {
            return false;
        }
        self.claimed = true;
        true
    }
    fn timeout(&self) -> &'static str {
        if self.claimed {
            tr_static!("native-commands-timeout-guest-service-timed-out-after-dispatch")
        } else {
            tr_static!("native-commands-timeout-guest-service-expired-before-dispatch")
        }
    }
}

pub(super) struct Instance {
    service: Service,
    manifest: Manifest,
    digest: Value,
    commands: BTreeMap<String, Option<ArgumentSpec>>,
    handler: ServiceHandler,
    stop: Cancellation,
    next: AtomicU64,
    session: Mutex<()>,
    responses: Mutex<BTreeMap<u64, PendingCall>>,
    cancelled: Mutex<BTreeSet<u64>>,
}
impl Instance {
    // Generation and extension identity select this instance. Claiming under
    // the same lock as expiry makes the transition to dispatch unambiguous.
    pub fn claim(&self, id: u64) -> bool {
        !self.stop.cancelled()
            && self
                .responses
                .lock()
                .unwrap()
                .get_mut(&id)
                .is_some_and(|call| call.claim(Instant::now()))
    }
    pub fn respond(&self, frame: Value) {
        let Some(id) = frame["id"].as_u64() else {
            return;
        };
        if frame["kind"] == "cancelProgress" {
            self.cancelled.lock().unwrap().insert(id);
        } else if let Some(tx) = self.responses.lock().unwrap().remove(&id) {
            let _ = tx.reply.send(frame);
        }
    }
    fn call(
        &self,
        workspace: Option<&str>,
        request: Value,
        invocation: &Cancellation,
        until: Instant,
    ) -> Result<Value> {
        ensure!(
            !self.stop.cancelled()
                && !invocation.cancelled()
                && Instant::now() < until
                && !crate::policy::current().restricts_packages(),
            "Extension retired"
        );
        if let Some(id) = request["cancelled"].as_u64() {
            return Ok(json!(self.cancelled.lock().unwrap().contains(&id)));
        }
        if let Some(storage) = request.get("storage") {
            Permission::Storage.authorize(&self.manifest.permissions, true, false)?;
            return crate::extension_storage::native(&self.service.id, workspace, storage.clone());
        }
        ensure!(
            request["event"]["action"] != "watch",
            "A one-shot command cannot subscribe to changes"
        );
        let (tx, rx) = mpsc::channel();
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let deadline = if request.get("__debugConsent").is_some() {
            until
        } else {
            until.min(Instant::now() + Duration::from_secs(10))
        };
        self.responses.lock().unwrap().insert(
            id,
            PendingCall {
                reply: tx,
                deadline,
                invocation: invocation.clone(),
                claimed: false,
            },
        );
        (self.handler)(ServiceCall {
            extension: self.service.id.clone(),
            id,
            request,
        });
        let mut frame = match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(frame) => frame,
            Err(_) => {
                if let Some(call) = self.responses.lock().unwrap().remove(&id) {
                    anyhow::bail!(call.timeout())
                }
                // respond won the lock just as recv_timeout returned.
                rx.try_recv().context("Guest service outcome is unknown")?
            }
        };
        if let Some(e) = frame["error"].as_str() {
            anyhow::bail!("{e}")
        }
        Ok(frame["value"].take())
    }
    pub(super) fn arguments(
        &self,
        id: String,
        args: Vec<String>,
        complete: bool,
        trusted: bool,
        stop: &Cancellation,
    ) -> Result<Reply> {
        let spec = self
            .commands
            .get(&id)
            .and_then(Option::as_ref)
            .context("Unavailable command")?;
        ensure!(
            trusted && spec.accepts(&args, complete),
            "Untrusted workspace or invalid arguments"
        );
        let policy = crate::policy::current();
        let current = || {
            !self.stop.cancelled()
                && !stop.cancelled()
                && Arc::ptr_eq(&policy, &crate::policy::current())
        };
        ensure!(current(), "Command retired");
        let launch = crate::native_package::provider_launch(
            &self.service.root,
            &self.service.id,
            Capability::Commands,
        )?;
        ensure!(
            current()
                && launch.permissions == self.manifest.permissions
                && launch.digest == self.digest,
            "Command registration changed"
        );
        let reply = launch.component.context("Missing component")?.arguments(
            &launch.binary,
            id,
            spec.clone(),
            args,
            complete,
            stop,
        )?;
        ensure!(current(), "Command retired");
        Ok(reply)
    }

    pub fn invoke(
        self: &Arc<Self>,
        command: String,
        mut context: Value,
        event: Value,
        trusted: bool,
    ) -> mpsc::Receiver<Result<ExtensionReply>> {
        let (tx, rx) = mpsc::channel();
        let this = self.clone();
        #[cfg(test)]
        let key = crate::native_package::FIXTURE_KEY.with(|k| k.borrow().clone());
        std::thread::spawn(move || {
            #[cfg(test)]
            crate::native_package::FIXTURE_KEY.with(|k| *k.borrow_mut() = key);
            let result = (|| {
                let _guard = this
                    .session
                    .try_lock()
                    .map_err(|_| anyhow::anyhow!("Command worker busy"))?;
                ensure!(
                    matches!(this.commands.get(&command), Some(None)) && !this.stop.cancelled(),
                    "Unavailable native command"
                );
                let policy = crate::policy::current();
                let crate::native_package::ProviderLaunch {
                    binary,
                    permissions,
                    digest,
                    component,
                } = crate::native_package::provider_launch(
                    &this.service.root,
                    &this.service.id,
                    Capability::Commands,
                )?;
                ensure!(
                    permissions == this.manifest.permissions && digest == this.digest,
                    "Command registration changed"
                );
                if let Some(component) = component {
                    ensure!(trusted, "Component requires Workspace Trust");
                    let settings = if permissions.contains(&Permission::Context) {
                        context["configuration"].take()
                    } else {
                        Value::Null
                    };
                    ensure!(
                        Arc::ptr_eq(&policy, &crate::policy::current()),
                        "Component retired"
                    );
                    if let Some(adapter) = component.adapter(&command) {
                        Permission::Debugging.authorize(&permissions, true, trusted)?;
                        let root = context["__workspace"]
                            .as_str()
                            .context("Missing debug workspace")?;
                        let config = settings[&adapter.setting].clone();
                        ensure!(
                            config.is_object(),
                            "{}",
                            crate::tr!("debug-config-required", setting = adapter.setting.clone())
                        );
                        let reply =
                            component.debug(&binary, adapter, config.clone(), &this.stop)?;
                        let launch = debug::Launch::validate(adapter, root, &config, reply)?;
                        let current = || {
                            !this.stop.cancelled()
                                && Arc::ptr_eq(&policy, &crate::policy::current())
                        };
                        let service = |mut request: Value| {
                            ensure!(current(), "Debug session retired");
                            request["__debugWorkspace"] = json!(root);
                            this.call(
                                Some(root),
                                request,
                                &this.stop,
                                Instant::now() + Duration::from_secs(120),
                            )
                        };
                        launch.start(&this.manifest.id, service, current)?;
                        return Ok(ExtensionReply::default());
                    }
                    let message = component.command(&binary, command, settings, &this.stop)?;
                    ensure!(
                        !this.stop.cancelled() && Arc::ptr_eq(&policy, &crate::policy::current()),
                        "Component retired"
                    );
                    return Ok(ExtensionReply {
                        message: Some(message),
                        ..Default::default()
                    });
                }
                let workspace = context
                    .as_object_mut()
                    .and_then(|o| o.remove("__workspace"));
                let callback = this.clone();
                this.cancelled.lock().unwrap().clear();
                let timeout = Duration::from_secs(60);
                let until = Instant::now() + timeout;
                let invocation = Cancellation::default();
                let token = invocation.clone();
                let mut worker =
                    Worker::start(&binary, "commands")?.with_callback(move |_, request| {
                        callback.call(
                            workspace.as_ref().and_then(Value::as_str),
                            request,
                            &token,
                            until,
                        )
                    });
                let result = worker.request::<Result<ExtensionReply, String>>(
                    &json!({"protocol":1,"command":command,"context":context,"event":event}),
                    timeout,
                    &this.stop,
                );
                invocation.cancel();
                let reply = result?.map_err(anyhow::Error::msg)?;
                ensure!(
                    reply.listing.is_none() && reply.panel.is_none() && reply.refresh.is_empty(),
                    "Unexpected native command result"
                );
                Ok(reply)
            })();
            let _ = tx.send(result);
        });
        rx
    }
}

#[test]
#[cfg(unix)]
fn signed_command_invokes_services_and_detects_replacement() -> Result<()> {
    use crate::native_package::{FIXTURE_KEY, hash, sign_fixture};
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::fs;
    let profile = tempfile::tempdir()?;
    let dir = profile.path().canonicalize()?.join("extensions");
    let root = dir.join("test").join("extension");
    let platform = crate::open_vsx::target_platform().unwrap();
    let bin = root.join("bin").join(platform);
    fs::create_dir_all(&bin)?;
    let executable = bin.join("dotdir-worker");
    fs::write(
        &executable,
        r#"#!/usr/bin/env python3
import sys,struct,json,os
def read():
    return json.loads(sys.stdin.buffer.read(struct.unpack('<I',sys.stdin.buffer.read(4))[0]))
def send(data):
    raw=json.dumps(data).encode()
    sys.stdout.buffer.write(struct.pack('<I',len(raw))+raw)
    sys.stdout.buffer.flush()
def callback(data):
    sys.stdout.buffer.write(bytes(4))
    send(dict(request=data))
    return read()
assert os.environ['DOTDIR_SERVICE']=='commands'
command=read()
assert command['command']=='demo' and '__workspace' not in command['context']
assert 'Err' in callback(dict(storage=dict(action='keys')))
for action in ['snapshot','status','progress']:
    assert callback(dict(protocol=1,event=dict(action=action))) == dict(Ok=True)
assert callback(dict(cancelled=7))==dict(Ok=True)
send(dict(Ok=dict(message='finished')))
"#,
    )?;
    let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    FIXTURE_KEY.with(|k| *k.borrow_mut() = Some(pair.public_key().as_ref().to_vec()));
    let m = json!({"name":"worker","publisher":"demo","version":"1.0.0","dotdirPermissions":["documentsRead","status","progress"],"dotdirNative":{"protocol":1,"capabilities":["commands"],"platforms":{(platform):hash(&executable)?}},"contributes":{"guestCommands":[{"id":"demo","title":"Demo"}]}});
    sign_fixture(&root, &m, &pair)?;
    let mut commands = Commands::default();
    let (tx, rx) = mpsc::channel();
    let registered = commands.register(
        &Services::discover(&dir, &["demo.worker".into()]),
        Arc::new(move |call| tx.send(call).unwrap()),
    )?;
    assert_eq!(registered.len(), 1);
    let worker = commands.get("demo.worker").unwrap().clone();
    let run = || {
        worker.invoke(
            "demo".into(),
            json!({"__workspace":"/demo"}),
            Value::Null,
            true,
        )
    };
    let result = run();
    for action in ["snapshot", "status", "progress"] {
        let request = rx.recv_timeout(Duration::from_secs(8))?;
        assert_eq!(request.extension, "demo.worker");
        assert!(worker.claim(request.id));
        assert!(!worker.claim(request.id));
        assert_eq!(request.request["event"]["action"], action);
        if action == "progress" {
            worker.respond(json!({"kind":"cancelProgress","id":7}));
        }
        worker.respond(json!({"id":request.id,"value":true}));
    }
    assert_eq!(
        result
            .recv_timeout(Duration::from_secs(3))??
            .message
            .as_deref(),
        Some("finished")
    );
    fs::write(executable, "changed")?;
    assert!(run().recv_timeout(Duration::from_secs(3))?.is_err());
    drop(commands);
    assert!(worker.stop.cancelled());
    FIXTURE_KEY.with(|k| *k.borrow_mut() = None);
    Ok(())
}

#[test]
#[ignore = "run scripts/test-guest-services.py to compile both guests"]
fn command_sdk_conformance() -> Result<()> {
    use dotdir_extension_host::ExtensionHost;
    use std::{env, fs};
    for stale in [false, true] {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("quick");
        fs::create_dir(&root)?;
        fs::write(
            root.join("extension.yaml"),
            r#"{"format":1,"api_version":1,"name":"Insert","version":"1.0.0","id":"example.insert","runtime":"quickjs","main":"insert.js","permissions":["documentsRead","documentsWrite","storage","status","progress"]}"#,
        )?;
        fs::copy(env::var("DOTDIR_TEST_JS")?, root.join("insert.js"))?;
        let (tx, rx) = mpsc::channel();
        let storage = tx.clone();
        let host = ExtensionHost::with_services(
            dir.path().join("cache"),
            Some(Arc::new(move |_, _, v| {
                storage.send(json!({"storage":v}))?;
                Ok(Value::Null)
            })),
            Some(Arc::new(move |c| {
                tx.send(json!({"call":c.id,"event":c.request["event"]}))
                    .unwrap()
            })),
        );
        host.load(root).recv_timeout(Duration::from_secs(5))??;
        let reply = host.invoke(
            "example.insert".into(),
            "example.insert".into(),
            json!({}),
            Value::Null,
        );
        let mut expected = Vec::new();
        let handle = move |call: &Value| {
            let event = &call["event"];
            match event["action"].as_str() {
                Some("snapshot") => {
                    json!({"uri":"file:///sample","revision":"doc:1","text":"","languageId":"plaintext","isDirty":false})
                }
                Some("edit") => {
                    assert_eq!(event["revision"], "doc:1");
                    assert_eq!(event["edits"][0]["text"], "Hello ");
                    if stale {
                        Value::Null
                    } else {
                        json!({"uri":"file:///sample","revision":"doc:2","text":"Hello ","languageId":"plaintext","isDirty":true})
                    }
                }
                _ => Value::Null,
            }
        };
        let normalize = |mut v: Value| {
            let event = &mut v["event"];
            if let Some(fields) = event.as_object_mut() {
                fields.remove("handle");
                if let Some(req) = fields.get_mut("request").and_then(Value::as_object_mut) {
                    req.remove("id");
                }
            }
            v.as_object_mut().unwrap().remove("call");
            v
        };
        for _ in 0..if stale { 6 } else { 7 } {
            let v = rx.recv_timeout(Duration::from_secs(4))?;
            if !v["call"].is_null() {
                host.respond(
                    "example.insert".into(),
                    json!({"id":v["call"],"value":handle(&v)}),
                );
            } else {
                assert_eq!(v["storage"]["value"], "file:///sample");
            }
            expected.push(normalize(v));
        }
        let js = reply.recv_timeout(Duration::from_secs(4))?;
        assert_eq!(js.is_err(), stale);
        let (tx, rx) = mpsc::channel();
        let mut worker = Worker::start(
            std::path::Path::new(&env::var("DOTDIR_TEST_RUST")?),
            "commands",
        )?
        .with_callback(move |_, mut call| {
            let value = handle(&call);
            call.as_object_mut().unwrap().remove("protocol");
            tx.send(normalize(call))?;
            Ok(value)
        });
        let result: Result<Value, String> = worker.request(
            &json!({"protocol":1,"command":"example.insert","context":{},"event":null}),
            Duration::from_secs(5),
            &Default::default(),
        )?;
        assert_eq!(result.is_err(), stale, "{result:?}");
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), expected);
        assert!(expected.last().unwrap()["event"]["text"].is_null());
        assert_eq!(expected.iter().any(|e| e.get("storage").is_some()), !stale);
        if !stale {
            assert_eq!(result.unwrap()["message"], js?.message.unwrap());
        }
    }
    Ok(())
}

#[test]
fn queued_service_deadlines_and_claims_are_per_invocation() {
    let now = Instant::now();
    let pending = || PendingCall {
        reply: mpsc::channel().0,
        invocation: Cancellation::default(),
        claimed: false,
        deadline: now + Duration::from_secs(10),
    };
    let mut late = pending();
    let mut cancelled = pending();
    let mut next = pending();
    assert!(!late.claim(late.deadline));
    assert_eq!(
        late.timeout(),
        tr_static!("native-commands-timeout-guest-service-expired-before-dispatch")
    );
    cancelled.invocation.cancel();
    assert!(!cancelled.claim(now));
    assert!(next.claim(now));
    assert!(!next.claim(now));
    next.invocation.cancel();
    assert_eq!(
        next.timeout(),
        tr_static!("native-commands-timeout-guest-service-timed-out-after-dispatch")
    );
}

#[test]
#[ignore = "scripts/test-components.py runs this with isolated policy state and two real components"]
fn component_desktop_broker() -> Result<()> {
    use crate::native_package::{FIXTURE_KEY, hash, sign_fixture};
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::fs;
    let profile = tempfile::tempdir()?;
    let dir = profile.path().canonicalize()?.join("extensions");
    let root = dir.join("component").join("extension");
    let platform = crate::open_vsx::target_platform().unwrap();
    fs::create_dir_all(&root)?;
    let runtime = dir.join("runtime/extension");
    let bin = runtime.join("bin").join(platform);
    fs::create_dir_all(&bin)?;
    let executable = bin.join(format!(
        "dotdir-wasm-runtime{}",
        std::env::consts::EXE_SUFFIX
    ));
    fs::copy(std::env::var("DOTDIR_TEST_WORKER")?, &executable)?;
    let module = root.join("extension.wasm");
    fs::copy(std::env::var("DOTDIR_TEST_DOTDIR_COMPONENT")?, &module)?;
    let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    FIXTURE_KEY.with(|k| *k.borrow_mut() = Some(pair.public_key().as_ref().to_vec()));
    let runtime_manifest = json!({
        "name":"wasm-runtime","publisher":"dotdirfm","version":"1.0.0",
        "dotdirNative":{"protocol":1,"capabilities":["componentRuntime"],"platforms":{(platform):hash(&executable)?}},
        "contributes":{"componentRuntime":{"protocol":1}}
    });
    let mut m = json!({
        "dotdirDependencies":{"dotdirfm.wasm-runtime":"^1.0.0"},
        "name":"component","publisher":"demo","version":"1.0.0","dotdirPermissions":["context"],
        "dotdirNative":{"protocol":1,"capabilities":["commands"],
            "component":{"world":"dotdir@1.0.0","sha256":hash(&module)?}},
        "contributes":{"guestCommands":[{"id":"greet","title":"Greet"},{"id":"spin","title":"Spin"}]}
    });
    let register = |manifest: &Value| -> Result<_> {
        sign_fixture(&root, manifest, &pair)?;
        let mut commands = Commands::default();
        let registered = commands.register(
            &Services::discover(&dir, &["demo.component".into()]),
            Arc::new(|_| panic!("unexpected callback")),
        )?;
        assert_eq!(registered.len(), 1);
        Ok(commands)
    };
    let commands = register(&m)?;
    let worker = commands.get("demo.component").unwrap().clone();
    let call = |worker: &Arc<Instance>, trusted| -> Result<_> {
        let result = worker.invoke(
            "greet".into(),
            json!({"configuration":{"example.greeting":"Welcome"}}),
            Value::Null,
            trusted,
        );
        Ok(result.recv_timeout(Duration::from_secs(30))??.message)
    };
    assert!(
        worker
            .invoke("trap".into(), json!({}), Value::Null, true)
            .recv_timeout(Duration::from_secs(3))?
            .err()
            .unwrap()
            .to_string()
            .contains("Unavailable native command")
    );
    assert!(call(&worker, true).is_err());
    sign_fixture(&runtime, &runtime_manifest, &pair)?;
    assert!(call(&worker, false).is_err());
    assert_eq!(call(&worker, true)?.as_deref(), Some("Welcome"));
    crate::policy::set_test_machine(r#"{"AllowedExtensions":{"demo.component":false}}"#);
    assert!(call(&worker, true).is_err());
    crate::policy::set_test_machine("{}");
    let spinning = worker.invoke("spin".into(), json!({}), Value::Null, true);
    std::thread::sleep(Duration::from_millis(100));
    drop(commands);
    assert!(spinning.recv_timeout(Duration::from_secs(5))?.is_err());
    assert!(call(&worker, true).is_err());
    m["dotdirPermissions"] = json!([]);
    let commands = register(&m)?;
    let worker = commands.get("demo.component").unwrap();
    assert_eq!(call(worker, true)?.as_deref(), Some("Hello"));
    fs::write(&module, b"replacement")?;
    assert!(call(worker, true).is_err());

    fs::copy(std::env::var("DOTDIR_TEST_ZED_GRANTS")?, &module)?;
    m["dotdirNative"]["component"] = json!({"world":"zed@0.7.0","sha256":hash(&module)?});
    m["contributes"]["guestCommands"] = json!([{"id":"city","title":"Choose city","arguments":{"description":"Insert city","required":true,"tooltip":"City"}}]);
    let commands = register(&m)?;
    let worker = commands.get("demo.component").unwrap().clone();
    let invoke = |complete, trusted, stop: &Cancellation| {
        worker.arguments(
            "city".into(),
            vec!["San José".into()],
            complete,
            trusted,
            stop,
        )
    };
    let cancel = Cancellation::default();
    assert!(invoke(true, false, &cancel).is_err());
    assert!(
        matches!(invoke(true,true,&cancel)?,Reply::Suggestions{items} if items[0].run && items[0].text=="San José")
    );
    assert!(
        matches!(invoke(false,true,&cancel)?,Reply::Output{text,sections} if text=="San José" && sections[0].label=="City")
    );
    cancel.cancel();
    assert!(invoke(true, true, &cancel).is_err());
    drop(commands);
    assert!(invoke(false, true, &Cancellation::default()).is_err());

    fs::copy(std::env::var("DOTDIR_TEST_ZED_COMPONENT")?, &module)?;
    m["dotdirNative"]["capabilities"] = json!(["language"]);
    m["dotdirNative"]["component"] = json!({"world":"zed@0.7.0","sha256":hash(&module)?,"server":{
        "binary":"vscode-html-language-server","id":"html","args":["--stdio"]}});
    m["contributes"] = json!({"languages":[{"id":"html","extensions":[".html"]}],
        "languageService":{"protocol":"lspV1","languages":["html"],"executableSetting":"demo.html.path"}});
    let service = |manifest: &Value| -> Result<_> {
        sign_fixture(&root, manifest, &pair)?;
        let inventory = dotdir_extension_host::discovery::inventory_bytes(&fs::read(
            root.join("extension.yaml"),
        )?)?;
        Ok(
            crate::native_language::Service::from_manifest("demo.component", &root, &inventory)
                .unwrap(),
        )
    };
    let mut receiver = m.clone();
    receiver["name"] = json!("receiver");
    receiver["contributes"]["languageService"]["settings"] = json!({"prefixes":["html.validate"]});
    receiver["dotdirNative"]["component"]["server"]["settingsFrom"] = json!({
        "demo.component":{"initialization":["target","provideFormatter"],"workspace":["html.scope.root","html.project","html.validate"]}
    });
    let target_dir = dir.join("receiver/extension");
    fs::create_dir_all(&target_dir)?;
    fs::copy(&module, target_dir.join("extension.wasm"))?;
    sign_fixture(&target_dir, &receiver, &pair)?;
    let target_manifest = dotdir_extension_host::discovery::inventory_bytes(&fs::read(
        target_dir.join("extension.yaml"),
    )?)?;
    let receiver = crate::native_language::Service::from_manifest(
        "demo.receiver",
        &target_dir,
        &target_manifest,
    )
    .unwrap();
    let mut html = service(&m)?;
    assert!(html.launch(None).test_command().is_err());
    let configured = std::env::current_exe()?;
    html.external_executable = Some(configured.clone());
    let mut launch = html.launch(None);
    let stop = Cancellation::default();
    assert!(
        (html.launch(None).command)(crate::lsp::LaunchContext {
            trusted: false,
            options: &mut json!({}),
            stop: &stop
        })
        .is_err()
    );
    let prepared = (launch.command)(crate::lsp::LaunchContext {
        trusted: true,
        options: &mut launch.options,
        stop: &stop,
    })?;
    assert_eq!(prepared.get_program(), configured);
    assert_eq!(prepared.get_args().collect::<Vec<_>>(), ["--stdio"]);
    assert_eq!(launch.options["provideFormatter"], true);
    assert!(!root.join("bin").exists());
    assert_eq!(
        fs::read_dir(profile.path().join("native-cache"))?.count(),
        1
    );
    fs::write(&executable, b"tampered")?;
    assert!(html.launch(None).test_command().is_err());
    fs::copy(std::env::var("DOTDIR_TEST_WORKER")?, &executable)?;
    // Only the explicit setup path may authorize the signed script.
    let script = root.join("server.cjs");
    fs::write(&script, b"process.exit(0)")?;
    let helper = root.join("scan-helper.js");
    fs::write(&helper, b"// helper")?;
    m["dotdirNative"]["component"]["server"]["tool"] = json!({
        "node":">=22.15.0", "sha256":hash(&script)?,
        "helpers": {"scan-helper.js": hash(&helper)?}
    });
    let mut bundled = service(&m)?;
    assert!(bundled.launch(None).test_command().is_err());
    let settings = crate::extension_adapter::Settings {
        enabled: vec!["demo.component".into()],
        ..Default::default()
    };
    let setup = |s: &crate::native_language::Service| {
        crate::native_package::component::tools::install(s, &settings)
    };
    crate::policy::set_test_machine(r#"{"AllowedExtensions":{"demo.component":false}}"#);
    assert!(setup(&bundled).is_err());
    crate::policy::set_test_machine("{}");
    // This opt-in test must never trigger a download.
    ensure!(
        crate::node_runtime::choose(&crate::node_runtime::inventory(None), None, &[])?.is_some(),
        "Install Node.js 22.15+ for this test"
    );
    let grant = setup(&bundled)?;
    bundled.server_approval = Some(grant.clone());
    let prepared = bundled.launch(None).test_command()?;
    assert_eq!(prepared.get_program(), grant.node);
    assert_eq!(
        prepared.get_args().collect::<Vec<_>>(),
        [script.as_os_str(), std::ffi::OsStr::new("--stdio")]
    );
    fs::write(&helper, b"changed")?;
    assert!(bundled.launch(None).test_command().is_err());
    fs::write(&helper, b"// helper")?;
    fs::write(&script, b"changed")?;
    assert!(bundled.launch(None).test_command().is_err());
    fs::write(&script, b"process.exit(0)")?;
    bundled.external_executable = Some("relative".into());
    assert!(bundled.launch(None).test_command().is_err());
    bundled.external_executable = None;
    assert!(bundled.launch(None).test_command().is_ok());
    m["dotdirNative"]["component"]["server"]["tool"]["node"] = json!(">=23");
    let updated = service(&m)?;
    assert!(!grant.matches(&updated));
    m["dotdirNative"]["component"]["server"]["args"] = json!([]);
    let mut mismatch = service(&m)?;
    mismatch.external_executable = Some(configured);
    assert!(mismatch.launch(None).test_command().is_err());
    assert!(html.launch(None).test_command().is_err());

    use crate::native_package::component::configuration;
    fs::copy(std::env::var("DOTDIR_TEST_ZED_GRANTS")?, &module)?;
    m["dotdirPermissions"] = json!(["context", "filesystemRead"]);
    m["dotdirNative"]["component"]["sha256"] = json!(hash(&module)?);
    let server = &mut m["dotdirNative"]["component"]["server"];
    server["tool"]["node"] = json!(">=22.15.0");
    server["tool"]["source"] =
        json!("https://github.com/example/server/releases/download/v1.2.3/server.cjs");
    server["tool"]["npm"] = json!({"name":"@example/server","version":"1.2.3","entry":"cli.js"});
    server["workspaceConfiguration"] = json!(true);
    server["id"] = json!("probe");
    server["settingsFor"] = json!(["demo.receiver"]);
    server["labels"] = json!(["symbols"]);
    server["worktreeFiles"] = json!(["package.json"]);
    server["args"] = json!(["--stdio"]);
    m["contributes"]["languageService"]["settings"] =
        json!({"prefixes":["fixture."],"stripPrefix":"fixture"});
    let mut probe = service(&m)?;
    use dotdir_provider_api::component::{LabelInput, LabelTarget};
    let label = |target| {
        crate::native_package::component::labels(
            &probe,
            target,
            vec![LabelInput {
                label: "abc".into(),
                kind: Some(5),
                detail: None,
                label_details: None,
                insert_text_format: None,
            }],
            &stop,
        )
    };
    assert!(label(LabelTarget::Completions).is_err());
    assert_eq!(
        label(LabelTarget::Symbols)?[0]
            .as_ref()
            .unwrap()
            .display()
            .unwrap(),
        "abc"
    );
    probe.component_workspace = Some(profile.path().to_owned());
    fs::write(profile.path().join("package.json"), "A")?;
    assert!(configuration(&probe, &stop).is_err());
    assert!(probe.launch(None).test_command().is_err());
    probe.server_approval = Some(setup(&probe)?);
    let command = probe.launch(None).test_command()?;
    assert_eq!(
        command.get_program(),
        probe.server_approval.as_ref().unwrap().node
    );
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [script.as_os_str(), std::ffi::OsStr::new("--stdio")]
    );
    let mut revoked = probe.clone();
    revoked.server_approval = None;
    assert!(revoked.launch(None).test_command().is_err());
    for project in ["A", "B"] {
        let dir = tempfile::tempdir()?;
        probe.component_workspace = Some(dir.path().to_owned());
        fs::write(dir.path().join("package.json"), project)?;
        probe.component_settings = json!({"root":project});
        assert_eq!(
            configuration(&probe, &stop)?,
            json!({"project":project,"settings":{"root":project}})
        );
    }
    let mut catalog = crate::configuration::Catalog::builtin();
    catalog.native_languages = crate::native_language::Registry::test(vec![probe.clone()]);
    let mut settings = settings;
    settings
        .configuration
        .insert("html.validate".into(), json!(true));
    for project in ["first", "second"] {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("package.json"), project)?;
        let mut target = receiver.for_project(&catalog, &settings, dir.path(), "html");
        assert_eq!(target.peers.len(), 1);
        target.external_executable = Some(std::env::current_exe()?);
        assert_eq!(target.component_settings["html"]["validate"], true);
        let mut launch = target.launch(None);
        let command = (launch.command)(crate::lsp::LaunchContext {
            trusted: true,
            options: &mut launch.options,
            stop: &stop,
        })?;
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["--stdio"]);
        assert_eq!(launch.options["provideFormatter"], true);
        assert_eq!(launch.options["target"], "html");
        assert!(launch.options.get("command").is_none());
        for scope in ["local", "updated"] {
            let previous = target.configuration_input();
            settings.project_layers.insert(
                dir.path().to_owned(),
                serde_json::from_value(json!({"fixture.root":scope,"fixture.private":true}))
                    .unwrap(),
            );
            target.configure(&catalog, &settings, dir.path());
            assert_ne!(target.configuration_input(), previous);
            assert_eq!(
                configuration(&target, &stop)?,
                json!({"html":{"scope":{"root":scope},"project":project,"validate":true}})
            );
            println!("Peer settings verified for project {project}, scope {scope}");
        }
        target.peers[0].component_workspace = Some(profile.path().to_owned());
        assert_eq!(configuration(&target, &stop)?, target.component_settings);
        target.peers[0].component_workspace = target.component_workspace.clone();
        crate::policy::set_test_machine(
            r#"{"AllowedExtensions":{"demo.component":false,"demo.receiver":true,"dotdirfm.wasm-runtime":true}}"#,
        );
        assert_eq!(configuration(&target, &stop)?, target.component_settings);
        crate::policy::set_test_machine("{}");
        target.configure(&catalog, &Default::default(), dir.path());
        assert!(target.peers.is_empty());
        assert_eq!(configuration(&target, &stop)?, target.component_settings);
    }
    stop.cancel();
    assert!(configuration(&probe, &stop).is_err());
    Ok(())
}
