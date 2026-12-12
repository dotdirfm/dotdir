//! Native transports are profile-local. A lease is a window's interest in a
//! wire document. Native notifications carry a wire ID, never a window ID.
use super::*;
use std::rc::Weak;
use std::sync::Mutex;

static NEXT: AtomicU64 = AtomicU64::new(1 << 40);
fn unique() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(PartialEq, Eq, Hash)]
struct Scope {
    provider: sessions::Provider,
    project: Project,
    inventory: u64,
    options: String,
}
#[derive(Clone, Default)]
pub(crate) struct NativePool(Rc<RefCell<HashMap<Scope, Weak<Session>>>>);

pub(super) struct Session {
    pub connection: Rc<Connection>,
    documents: RefCell<HashMap<String, Weak<BufferState>>>,
    routes: Routes,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.connection.stop();
    }
}

impl NativePool {
    pub(super) fn acquire(
        &self,
        provider: sessions::Provider,
        project: Project,
        inventory: u64,
        options: String,
        start: impl FnOnce(u64, Notify) -> Rc<Connection>,
    ) -> Rc<Session> {
        let scope = Scope {
            provider,
            project,
            inventory,
            options,
        };
        let mut pool = self.0.borrow_mut();
        pool.retain(|_, s| s.strong_count() > 0);
        if let Some(session) = pool.get(&scope).and_then(Weak::upgrade)
            && session.connection.running()
        {
            return session;
        }
        let routes = Routes::default();
        let dispatch = routes.clone();
        let session = Rc::new(Session {
            connection: start(unique(), Arc::new(move |notice| dispatch.send(notice))),
            documents: Default::default(),
            routes,
        });
        pool.insert(scope, Rc::downgrade(&session));
        session
    }
}

impl Session {
    pub(super) fn open(
        &self,
        local: u64,
        uri: String,
        text: Rope,
        language: &str,
        projection: Option<projection::Factory>,
        notify: Notify,
    ) -> Option<Rc<Buffer>> {
        let mut documents = self.documents.borrow_mut();
        documents.retain(|_, b| b.strong_count() > 0);
        if let Some(state) = documents.get(&uri).and_then(Weak::upgrade)
            && !state.closed.get()
        {
            // A recovered or separately edited draft must never replace a live URI.
            if state.language != language || *state.text.borrow() != text {
                return None;
            }
            let route = self.routes.register(state.id, local, notify);
            return Some(Rc::new(Buffer::view(state, Some(route))));
        }
        let wire = unique();
        let route = self.routes.register(wire, local, notify);
        let mut buffer = Buffer::open_with_provider(
            wire,
            uri.clone(),
            text,
            language,
            self.connection.clone(),
            projection,
        )
        .ok()?;
        Rc::get_mut(&mut buffer).unwrap().route = Some(route);
        documents.insert(uri, Rc::downgrade(&buffer.state));
        Some(buffer)
    }
}

#[derive(Clone)]
struct Target {
    wire: u64,
    local: u64,
    notify: Notify,
}
#[derive(Clone, Default)]
struct Routes(Arc<Mutex<std::collections::BTreeMap<u64, Target>>>);
pub(super) struct Route {
    routes: Routes,
    key: u64,
}
impl Route {
    pub(super) fn release(&self) -> bool {
        let mut targets = self.routes.0.lock().unwrap();
        let Some(old) = targets.remove(&self.key) else {
            return false;
        };
        !targets.values().any(|t| t.wire == old.wire)
    }
}
impl Drop for Route {
    fn drop(&mut self) {
        self.release();
    }
}
impl Routes {
    fn register(&self, wire: u64, local: u64, notify: Notify) -> Route {
        let key = unique();
        self.0.lock().unwrap().insert(
            key,
            Target {
                wire,
                local,
                notify,
            },
        );
        Route {
            routes: self.clone(),
            key,
        }
    }
    fn send(&self, mut notice: Notice) {
        let targets = self.0.lock().unwrap().values().cloned().collect::<Vec<_>>();
        let owners = |wire| targets.iter().filter(move |t| t.wire == wire);
        match notice {
            Notice::Ready { session, document } => {
                for t in owners(document) {
                    (t.notify)(Notice::Ready {
                        session,
                        document: t.local,
                    });
                }
            }
            Notice::Diagnostics {
                session,
                document,
                revision,
                items,
            } => {
                for t in owners(document) {
                    (t.notify)(Notice::Diagnostics {
                        session,
                        document: t.local,
                        revision,
                        items: items.clone(),
                    });
                }
            }
            Notice::EditorProviders {
                session,
                document,
                providers,
            } => {
                for t in owners(document) {
                    (t.notify)(Notice::EditorProviders {
                        session,
                        document: t.local,
                        providers: providers.clone(),
                    });
                }
            }
            Notice::Failed { session, error } => {
                for (index, t) in targets.iter().enumerate() {
                    if !targets[..index]
                        .iter()
                        .any(|p| Arc::ptr_eq(&p.notify, &t.notify))
                    {
                        (t.notify)(Notice::Failed {
                            session,
                            error: error.clone(),
                        });
                    }
                }
            }
            // Single-response requests must be answered exactly once.
            Notice::EditorEdit {
                ref mut document, ..
            }
            | Notice::PerformCodeAction {
                ref mut document, ..
            } => {
                if let Some(t) = owners(*document).next() {
                    *document = t.local;
                    (t.notify)(notice);
                }
            }
            _ => {
                if let Some(t) = targets.first() {
                    (t.notify)(notice);
                }
            }
        }
    }
}
