// A registration lives in its original command process. Use the same editor
// Buffer interface while sending only queries over the existing window channel.
use super::*;
use crate::extension_window::Peer;

#[derive(Clone, serde::Deserialize)]
pub(crate) struct Registration {
    pub handle: u64,
    pub owner: String,
    pub uri: String,
    pub revision: String,
    pub providers: EditorProviders,
}
struct Request {
    reply: Reply,
    started: Instant,
    unsent: Option<Value>,
}
pub(super) struct Route {
    pub peer: Peer,
    handle: u64,
    session: u64,
    uri: String,
    notify: Notify,
    revision: RefCell<Option<String>>,
    next: Cell<u64>,
    pending: RefCell<HashMap<String, Request>>,
}
impl Route {
    fn post(&self, message: Value) -> Result<()> {
        let endpoint = self.peer.upgrade().context("Command host disconnected")?;
        (endpoint.0)(message);
        Ok(())
    }
    pub(super) fn send(&self, event: Event) -> Result<()> {
        match event {
            Event::Query {
                method,
                params,
                reply,
                ..
            } => {
                let serial = self.next.get() + 1;
                self.next.set(serial);
                let id = format!("{}:{serial}", self.session);
                let message = json!({"kind":"editorRequest","id":id,"handle":self.handle,"uri":self.uri,"method":method,"params":params});
                self.pending.borrow_mut().insert(
                    id,
                    Request {
                        reply,
                        started: Instant::now(),
                        unsent: Some(message),
                    },
                );
                self.poll();
            }
            Event::PerformCodeAction(document, action) => {
                (self.notify)(Notice::PerformCodeAction {
                    session: self.session,
                    document,
                    action,
                })
            }
            Event::Close(_) | Event::Stop => {
                self.revision.replace(None);
                self.poll();
                self.pending.borrow_mut().clear();
            }
            Event::Change { .. } => {
                self.revision.replace(None);
                self.poll();
            }
            // The existing editor snapshot stream owns document synchronization.
            Event::Open { .. } | Event::Save(_) | Event::Flush(_) => (),
            _ => anyhow::bail!("Unsupported command provider event"),
        }
        Ok(())
    }
    fn poll(&self) {
        if self.peer.upgrade().is_none() {
            self.pending.borrow_mut().clear();
            return;
        }
        self.pending.borrow_mut().retain(|id, req| {
            let revision = self.revision.borrow();
            if req.reply.is_closed()
                || req.started.elapsed() > Duration::from_secs(30)
                || (revision.is_none() && req.unsent.is_none())
            {
                if req.unsent.is_none() {
                    let _ = self.post(json!({"kind":"editorRequest","id":id,"cancel":true}));
                }
                return false;
            }
            if let Some(revision) = revision.as_ref()
                && let Some(mut message) = req.unsent.take()
            {
                message["revision"] = json!(revision);
                return self.post(message).is_ok();
            }
            true
        });
    }
}
impl LanguageServers {
    pub(crate) fn command_buffer(
        &mut self,
        peer: Peer,
        registration: &Registration,
        id: u64,
        root: PathBuf,
        text: Rope,
        language: &str,
    ) -> Result<Rc<Buffer>> {
        let session = self.sessions.allocate_id();
        let route = Route {
            peer,
            handle: registration.handle,
            session,
            uri: registration.uri.clone(),
            notify: self.notify.clone(),
            revision: RefCell::new(Some(registration.revision.clone())),
            next: Cell::new(0),
            pending: RefCell::default(),
        };
        let connection = Rc::new(Connection {
            protocol: Protocol::ExtensionHost,
            root,
            documents: Cell::new(0),
            idle_until: Cell::new(None),
            id: session,
            extension: registration.owner.clone(),
            name: registration.owner.clone(),
            events: Transport::Command(route),
            launch_stop: Default::default(),
            running: Arc::new(AtomicBool::new(true)),
            commands: Default::default(),
            virtual_workspace: None,
        });
        let b = Buffer::open(id, registration.uri.clone(), text, language, connection)?;
        b.ready.set(true);
        b.providers.replace(registration.providers.clone());
        Ok(b)
    }
}
impl Buffer {
    pub(crate) fn command_registration(&self) -> Option<(&Peer, u64)> {
        match &self.connection.events {
            Transport::Command(r) => Some((&r.peer, r.handle)),
            _ => None,
        }
    }
    pub(crate) fn sync_command(&self, registration: &Registration, current: bool) {
        if let Transport::Command(r) = &self.connection.events {
            if current {
                r.revision.replace(Some(registration.revision.clone()));
            }
            self.providers.replace(registration.providers.clone());
            r.poll();
        }
    }
    pub(crate) fn command_reply(
        &self,
        peer: &Peer,
        id: &str,
        result: &Value,
        error: Option<&str>,
    ) -> bool {
        let Transport::Command(r) = &self.connection.events else {
            return false;
        };
        if !r.peer.ptr_eq(peer) {
            return false;
        }
        let Some(request) = r.pending.borrow_mut().remove(id) else {
            return false;
        };
        let _ = request.reply.try_send(match error {
            Some(e) => Err(anyhow!("{e}")),
            None => Ok(result.clone()),
        });
        true
    }
}

#[test]
fn command_queries_follow_the_owning_peer_and_snapshot() {
    let (tx, rx) = mpsc::channel();
    let endpoint = crate::extension_window::endpoint(move |value| tx.send(value).unwrap());
    let other = crate::extension_window::endpoint(|_| {});
    let peer = Arc::downgrade(&endpoint);
    let mut servers = LanguageServers::new(PathBuf::new(), ExtensionLogs::default(), |_| {});
    let mut r = Registration {
        handle: 1,
        owner: "fixture.command".into(),
        uri: "file:///example".into(),
        revision: "4:0".into(),
        providers: Default::default(),
    };
    let b = servers
        .command_buffer(
            peer.clone(),
            &r,
            4,
            PathBuf::new(),
            Rope::from("a"),
            "plaintext",
        )
        .unwrap();
    assert!(!b.command_available("dotdir.hierarchy.incoming-calls"));
    r.providers.call_hierarchy = true;
    b.sync_command(&r, true);
    assert!(b.command_available("dotdir.hierarchy.incoming-calls"));
    assert!(!b.command_available("dotdir.hierarchy.subtypes"));
    let first = b.request("textDocument/completion", Value::Null).unwrap();
    let msg = rx.try_recv().unwrap();
    let id = msg["id"].as_str().unwrap();
    assert!(!b.command_reply(&Arc::downgrade(&other), id, &Value::Null, None));
    b.change(Rope::from("ab"));
    assert_eq!(rx.try_recv().unwrap()["cancel"], true);
    assert!(first.is_closed());
    let second = b.request("textDocument/completion", Value::Null).unwrap();
    assert!(rx.try_recv().is_err());
    r.revision = "4:1".into();
    b.sync_command(&r, true);
    let msg = rx.try_recv().unwrap();
    assert_eq!(msg["revision"], "4:1");
    assert!(b.command_reply(&peer, msg["id"].as_str().unwrap(), &json!("fresh"), None));
    assert_eq!(second.try_recv().unwrap().unwrap(), "fresh");
    let pending = b.request("textDocument/completion", Value::Null).unwrap();
    drop(endpoint);
    b.sync_command(&r, true);
    assert!(pending.is_closed());
    b.close();
}
