use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, Weak};

pub(crate) use dotdir_extension_api::services::ui::{MarketAction, OutputAction};
pub(crate) struct Channel {
    pub name: String,
    pub owner: String,
    pub dirty: bool,
    pub text: String,
}
impl Channel {
    pub fn append(&mut self, value: &str) {
        self.text.push_str(value);
        const LIMIT: usize = 4 * 1024 * 1024;
        if self.text.len() > LIMIT {
            let start = self.text.ceil_char_boundary(self.text.len() - LIMIT);
            self.text.drain(..start);
        }
    }
}

/// The only strong reference to this endpoint belongs to the running host.
pub(crate) struct Endpoint(
    pub Box<dyn Fn(Value) + Send + Sync>,
    std::sync::atomic::AtomicUsize,
    std::sync::OnceLock<Authority>,
    pub crate::lsp::command_files::PendingFiles,
);
// Only the desktop grants identities. A catalog describes availability inside
// that grant and cannot promote a restricted host or claim another host's IDs.
struct Authority {
    database: Option<std::path::PathBuf>,
    language: bool,
    trusted: bool,
    owners: std::sync::RwLock<std::collections::BTreeSet<String>>,
}
impl Endpoint {
    pub fn authorize(
        &self,
        language: bool,
        trusted: bool,
        database: Option<std::path::PathBuf>,
        owners: impl IntoIterator<Item = String>,
    ) {
        assert!(
            self.2
                .set(Authority {
                    database,
                    language,
                    trusted,
                    owners: std::sync::RwLock::new(owners.into_iter().collect())
                })
                .is_ok()
        );
    }
    pub fn storage_database(&self) -> Option<&std::path::Path> {
        self.2.get()?.database.as_deref()
    }
    pub fn is_adapter(&self) -> bool {
        self.2.get().is_some()
    }
    pub fn allow_dependency(&self, id: &str) {
        if let Some(grant) = self.2.get().filter(|g| g.language) {
            grant.owners.write().unwrap().insert(id.into());
        }
    }
    pub fn owns(&self, id: &str) -> bool {
        self.2
            .get()
            .is_some_and(|g| g.owners.read().unwrap().contains(id))
    }
    pub fn allows_catalog(
        &self,
        language: bool,
        trusted: bool,
        ids: &std::collections::BTreeSet<String>,
    ) -> bool {
        self.2.get().is_some_and(|g| {
            g.language == language
                && (!trusted || g.trusted)
                && ids.is_subset(&g.owners.read().unwrap())
        })
    }

    pub fn waiting_for_path(&self) -> bool {
        self.1.load(std::sync::atomic::Ordering::Relaxed) > 0
    }
}
pub struct PathPrompt(Peer);
impl PathPrompt {
    pub fn new(peer: Peer) -> Self {
        if let Some(endpoint) = peer.upgrade() {
            endpoint
                .1
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        Self(peer)
    }
}
impl Drop for PathPrompt {
    fn drop(&mut self) {
        if let Some(endpoint) = self.0.upgrade() {
            endpoint
                .1
                .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
}
pub(crate) type Peer = Weak<Endpoint>;

pub(crate) struct Reply {
    pub peer: Peer,
    pub id: u64,
}
impl Reply {
    pub fn send(self, value: Value) {
        if let Some(endpoint) = self.peer.upgrade() {
            (endpoint.0)(json!({"kind":"documentResponse","id":self.id,"value":value}));
        }
    }
    pub fn error(self, message: impl std::fmt::Display) {
        if let Some(endpoint) = self.peer.upgrade() {
            (endpoint.0)(
                json!({"kind":"documentResponse","id":self.id,"error":message.to_string()}),
            );
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Event {
    Marketplace {
        id: u64,
        action: MarketAction,
        query: String,
        owner: String,
    },
    OptionalPackage {
        id: u64,
        extension: String,
        node: String,
    },
    EditorRegistrations {
        docs: Vec<crate::lsp::command::Registration>,
    },
    FileEdits {
        id: String,
        files: Value,
    },
    EditorResult {
        id: String,
        #[serde(default)]
        result: Value,
        error: Option<String>,
    },
    TransferProviders {
        docs: Vec<crate::app::transfers::Registration>,
    },
    TransferOffers {
        id: String,
        offers: Vec<crate::app::transfers::Offer>,
    },
    TransferResult {
        id: String,
        #[serde(default)]
        files: Vec<crate::extension_adapter::WorkspaceTextEdit>,
        error: Option<String>,
    },
    Review {
        handle: u64,
        value: Option<crate::app::reviews::Thread>,
    },
    ReviewSent {
        handle: u64,
        text: String,
    },
    Timeline {
        #[serde(flatten)]
        page: crate::app::timeline::Page,
    },
    FileDecorations {
        handle: u64,
        generation: u64,
        action: String,
        #[serde(default)]
        roots: Vec<std::path::PathBuf>,
        #[serde(default)]
        items: Vec<crate::file_decorations::Decoration>,
    },
    Webview {
        host: String,
        action: String,
        #[serde(flatten)]
        data: Value,
    },
    Custom {
        handle: u64,
        action: String,
        #[serde(flatten)]
        data: Value,
    },
    Storage {
        id: u64,
        extension: String,
        data: Value,
    },
    Secret {
        id: u64,
        extension: String,
        key: String,
        action: String,
        value: Option<String>,
    },
    Terminal {
        action: dotdir_extension_api::services::ui::TerminalAction,
        data: Value,
    },
    Diagnostics {
        uri: String,
        items: Vec<Value>,
    },
    Folds {
        uri: String,
        revision: Option<String>,
        ranges: Vec<(usize, usize)>,
    },
    Decorations {
        key: String,
        uri: Option<String>,
        #[serde(default)]
        data: Value,
    },
    Document {
        id: u64,
        owner: Option<String>,
        #[serde(flatten)]
        request: crate::app::extension_documents::Request,
    },
    Catalog {
        catalog: crate::extension_commands::Catalog,
    },
    Route {
        id: u64,
        command: String,
        args: Value,
        uri: Option<String>,
        path: Option<std::path::PathBuf>,
    },
    Result {
        id: u64,
        #[serde(default)]
        value: Value,
        error: Option<String>,
    },
    Output {
        handle: u64,
        #[serde(flatten)]
        action: OutputAction,
    },
    Status {
        handle: u64,
        value: Option<Status>,
    },
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    #[serde(default)]
    extension: String,
    #[serde(default)]
    optional: bool,
    repository_root: Option<std::path::PathBuf>,
    #[serde(skip)]
    pub session: Option<u64>,
    pub text: String,
    pub tooltip: String,
    #[serde(default)]
    pub markdown: bool,
    #[serde(default)]
    pub icons: bool,
    #[serde(default)]
    pub commands: Value,
    #[serde(default)]
    pub revision: u64,
    pub alignment: u8,
    pub priority: f64,
    pub selector: Option<Value>,
    pub severity: u8,
    pub busy: bool,
    pub clickable: bool,
}
fn matches(selector: &Value, language: &str, scheme: &str, path: &str) -> bool {
    match selector {
        Value::Array(v) => v.iter().any(|s| matches(s, language, scheme, path)),
        Value::String(s) => s == "*" || s == language,
        Value::Object(v) => {
            ["language", "scheme", "pattern"]
                .iter()
                .any(|k| v.contains_key(*k))
                && [("language", language), ("scheme", scheme)]
                    .into_iter()
                    .all(|(k, actual)| {
                        v.get(k)
                            .and_then(Value::as_str)
                            .is_none_or(|s| s == "*" || s == actual)
                    })
                && v.get("pattern").is_none_or(|pattern| {
                    let mut path = std::path::Path::new(path);
                    if let Some(base) = pattern.get("base").and_then(Value::as_str) {
                        let Ok(relative) = path.strip_prefix(base) else {
                            return false;
                        };
                        path = relative;
                    }
                    pattern
                        .as_str()
                        .or_else(|| pattern["pattern"].as_str())
                        .and_then(|s| globset::Glob::new(s).ok())
                        .is_some_and(|g| g.compile_matcher().is_match(path))
                })
        }
        _ => false,
    }
}
// Git and canonical Win32 paths can differ in drive case and verbatim prefix.
#[cfg(windows)]
fn repository_path(path: &std::path::Path) -> std::path::PathBuf {
    crate::archive::display_local_path(path)
        .to_lowercase()
        .into()
}

/// Handles are unique only within one host. Preserve registration order
/// (later language rules take precedence) without keeping a host alive.
pub(crate) struct Registrations<T>(Vec<(Peer, u64, T)>);
impl<T> Default for Registrations<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}
impl<T> Registrations<T> {
    pub fn update(&mut self, peer: Peer, handle: u64, value: Option<T>) {
        self.0.retain(|(p, h, _)| !p.ptr_eq(&peer) || *h != handle);
        if let Some(value) = value {
            self.0.push((peer, handle, value));
        }
    }
    pub fn refresh(&mut self) -> bool {
        let n = self.0.len();
        self.0.retain(|(p, _, _)| p.strong_count() > 0);
        n != self.0.len()
    }
    pub fn iter(&self) -> impl Iterator<Item = &(Peer, u64, T)> {
        self.0.iter().filter(|(p, _, _)| p.strong_count() > 0)
    }
    fn sort_by(
        &mut self,
        compare: impl FnMut(&(Peer, u64, T), &(Peer, u64, T)) -> std::cmp::Ordering,
    ) {
        self.0.sort_by(compare)
    }
    pub fn get_mut(&mut self, peer: &Peer, handle: u64) -> Option<&mut T> {
        let _live = peer.upgrade()?;
        self.0
            .iter_mut()
            .find(|(p, h, _)| p.ptr_eq(peer) && *h == handle)
            .map(|(_, _, v)| v)
    }
}
#[test]
fn registrations_isolate_reused_handles_and_expire_disconnected_hosts() {
    let a = endpoint(|_| {});
    let b = endpoint(|_| {});
    let mut entries = Registrations::default();
    entries.update(Arc::downgrade(&a), 1, Some("a"));
    entries.update(Arc::downgrade(&b), 1, Some("b"));
    entries.update(Arc::downgrade(&a), 1, Some("updated"));
    assert_eq!(entries.iter().count(), 2);
    let first = Arc::downgrade(&a);
    assert_eq!(entries.get_mut(&first, 1).as_deref(), Some(&"updated"));
    drop(a);
    assert!(entries.get_mut(&first, 1).is_none());
    assert_eq!(entries.iter().count(), 1);
    assert!(entries.refresh());
    assert!(!entries.refresh());
    assert_eq!(entries.get_mut(&Arc::downgrade(&b), 1).unwrap(), &"b");
    entries.update(Arc::downgrade(&b), 1, None);
    assert_eq!(entries.iter().count(), 0);
}

#[derive(Default)]
pub(crate) struct Items(Registrations<Status>);
impl Status {
    pub fn guest(owner: &str, text: String, tooltip: String) -> Self {
        Self {
            extension: owner.into(),
            optional: false,
            repository_root: None,
            session: None,
            text,
            tooltip,
            markdown: false,
            icons: true,
            commands: Value::Null,
            revision: 0,
            alignment: 2,
            priority: 0.,
            selector: None,
            severity: 0,
            busy: false,
            clickable: false,
        }
    }
}
impl Items {
    pub fn status(&mut self, peer: Peer, handle: u64, value: Option<Status>) {
        #[cfg(windows)]
        let value = value.map(|mut item| {
            item.repository_root = item.repository_root.as_deref().map(repository_path);
            item
        });
        self.0.update(peer, handle, value);
        self.0
            .sort_by(|a, b| b.2.priority.total_cmp(&a.2.priority).then(a.1.cmp(&b.1)));
    }
    pub fn has_repository(&self, root: &std::path::Path, sessions: &[u64]) -> bool {
        #[cfg(windows)]
        let normalized = repository_path(root);
        #[cfg(windows)]
        let root = normalized.as_path();
        self.0.iter().any(|(_, _, s)| {
            s.repository_root.as_deref() == Some(root)
                && s.session.is_none_or(|id| sessions.contains(&id))
        })
    }
    pub fn refresh(&mut self) -> bool {
        self.0.refresh()
    }
    pub fn visible(
        &self,
        alignment: u8,
        active_sessions: &[u64],
        doc: Option<(&str, &str, &str)>,
        folder: Option<&std::path::Path>,
    ) -> impl Iterator<
        Item = (
            &Status,
            impl Fn(Option<String>) + Clone + Send + Sync + 'static,
        ),
    > {
        #[cfg(windows)]
        let normalized = folder.map(repository_path);
        #[cfg(windows)]
        let folder = normalized.as_deref();
        let active = move |s: &Status| s.session.is_none_or(|id| active_sessions.contains(&id));
        // A nested repository owns its subtree even while its parent stays open.
        let repository = self
            .0
            .iter()
            .filter(|(_, _, s)| active(s))
            .filter_map(|(_, _, s)| s.repository_root.as_deref())
            .filter(|root| folder.is_some_and(|dir| dir.starts_with(root)))
            .max_by_key(|root| root.components().count());
        let visible = move |s: &Status| {
            active(s)
                && (s.repository_root.is_none() || s.repository_root.as_deref() == repository)
                && s.alignment == alignment
                && s.selector.as_ref().is_none_or(|sel| {
                    doc.is_some_and(|(l, scheme, path)| matches(sel, l, scheme, path))
                })
        };
        self.0.iter().filter(move |(_,_,s)| {
            visible(s) && (!s.optional || !self.0.iter().any(|(_,_,other)| {
                !other.optional && other.extension == s.extension && visible(other)
            }))
        })
            .map(|(peer, h, s)| {
                let peer = peer.clone();
                let handle = *h;
                let revision = s.revision;
                (s, move |link| {
                    if let Some(p) = peer.upgrade() {
                        (p.0)(json!({"kind":"statusClick","handle":handle,"link":link,"revision":revision}));
                    }
                })
            })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repository_status_follows_the_active_folder() {
        let host = endpoint(|event| assert_eq!(event["handle"], 2));
        let mut items = Items::default();
        for (handle, root) in [
            (1, Some("repo")),
            (2, Some("repo/nested")),
            (3, Some("other")),
            (4, None),
        ] {
            let item = serde_json::from_value(json!({"text":handle.to_string(),"repositoryRoot":root,
                "alignment":1,"priority":0,"tooltip":"","busy":false,"severity":0,"clickable":true})).unwrap();
            items.status(Arc::downgrade(&host), handle, Some(item));
        }
        let labels = |dir: Option<&str>| {
            items
                .visible(1, &[], None, dir.map(std::path::Path::new))
                .map(|(item, _)| item.text.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(Some("repo/src")), ["1", "4"]);
        assert_eq!(labels(Some("repo/nested/src")), ["2", "4"]);
        assert_eq!(labels(Some("other")), ["3", "4"]);
        assert_eq!(labels(Some("repo-copy")), ["4"]);
        assert_eq!(labels(None), ["4"]);
        items
            .visible(1, &[], None, Some("repo/nested".as_ref()))
            .next()
            .unwrap()
            .1(None);
    }

    #[test]
    fn switching_projects_only_shows_the_active_language_session() {
        let first = endpoint(|_| panic!("inactive project received click"));
        let second = endpoint(|event| assert_eq!(event["handle"], 1));
        let mut items = Items::default();
        for (host, session) in [(&first, 11), (&second, 22)] {
            items.status(
                Arc::downgrade(host),
                1,
                Some(Status {
                    extension: "fixture.provider".into(),
                    optional: session == 22,
                    repository_root: None,
                    session: Some(session),
                    text: "local".into(),
                    tooltip: session.to_string(),
                    markdown: false,
                    icons: false,
                    commands: Value::Null,
                    revision: 0,
                    alignment: 2,
                    priority: 0.,
                    selector: Some(json!(["typescript"])),
                    severity: 0,
                    busy: false,
                    clickable: true,
                }),
            );
        }
        let doc = Some(("typescript", "file", "index.ts"));
        assert_eq!(items.visible(2, &[11], doc, None).count(), 1);
        // Prefer the primary provider, but keep its optional instance visible
        // when that is the only host serving the active document.
        assert_eq!(items.visible(2, &[11, 22], doc, None).count(), 1);
        assert_eq!(
            items
                .visible(2, &[11, 22], doc, None)
                .next()
                .unwrap()
                .0
                .session,
            Some(11)
        );
        let mut visible = items.visible(2, &[22], doc, None);
        let (item, click) = visible.next().unwrap();
        assert_eq!(item.tooltip, "22");
        click(None);
        assert!(visible.next().is_none());
        assert_eq!(items.visible(2, &[], doc, None).count(), 0);
    }

    #[test]
    fn status_items_follow_selection_and_host_lifetime() {
        let host = endpoint(|e| assert_eq!(e["handle"], 1));
        let peer = Arc::downgrade(&host);
        let mut items = Items::default();
        for (id, priority, selector) in [
            (
                1,
                10,
                json!([{"language":"go","scheme":"file","pattern":"**/*.go"}]),
            ),
            (2, 0, Value::Null),
        ] {
            let item=serde_json::from_value(json!({"text":id.to_string(),"alignment":1,"priority":priority,"tooltip":"","selector":selector,"busy":false,"severity":0,"clickable":true})).unwrap();
            items.status(peer.clone(), id, Some(item));
        }
        let doc = Some(("go", "file", "/tmp/main.go"));
        assert_eq!(
            items
                .visible(1, &[], doc, None)
                .map(|(item, _)| item.text.as_str())
                .collect::<Vec<_>>(),
            ["1", "2"]
        );
        items.visible(1, &[], doc, None).next().unwrap().1(None);
        assert_eq!(items.visible(1, &[], None, None).count(), 1);
        assert_eq!(items.visible(2, &[], doc, None).count(), 0);
        items.status(peer, 2, None);
        drop(host);
        assert!(items.refresh());
        assert_eq!(items.visible(1, &[], doc, None).count(), 0);
    }
}
pub(crate) fn endpoint(send: impl Fn(Value) + Send + Sync + 'static) -> Arc<Endpoint> {
    Arc::new(Endpoint(
        Box::new(send),
        Default::default(),
        Default::default(),
        Default::default(),
    ))
}

#[test]
fn catalog_cannot_grant_trust_change_role_or_borrow_another_hosts_identity() {
    let a = endpoint(|_| {});
    let b = endpoint(|_| {});
    let ids = std::collections::BTreeSet::from(["example.a".to_string()]);
    assert!(!a.allows_catalog(true, false, &ids));
    a.authorize(true, false, None, ids.clone());
    b.authorize(false, true, None, ["example.b".into()]);
    assert!(a.allows_catalog(true, false, &ids));
    assert!(!a.allows_catalog(true, true, &ids));
    assert!(!a.allows_catalog(false, false, &ids));
    assert!(!b.allows_catalog(false, true, &ids));
    b.allow_dependency("example.a");
    assert!(!b.owns("example.a"));
    a.allow_dependency("example.optional");
    assert!(a.owns("example.optional"));
    assert!(!b.owns("example.optional"));
}
