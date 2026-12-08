use super::extension_window::Peer;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
};

#[derive(Deserialize)]
pub(crate) struct Catalog {
    #[serde(default)]
    pub extensions: BTreeSet<String>,
    #[serde(default, rename = "fileListeners")]
    pub files: HashMap<String, crate::lsp::command_files::Interest>,
    commands: BTreeSet<String>,
    documents: BTreeSet<String>,
    root: Option<PathBuf>,
    language: bool,
    trusted: bool,
}
impl Catalog {
    pub fn authorized_by(&self, endpoint: &super::extension_window::Endpoint) -> bool {
        endpoint.allows_catalog(self.language, self.trusted, &self.extensions)
    }

    pub fn history_matches(&self, path: &std::path::Path, trusted: bool) -> bool {
        self.trusted == trusted
            && self
                .root
                .as_ref()
                .is_some_and(|root| path.starts_with(root))
    }
    pub fn project(&self) -> Option<&std::path::Path> {
        self.root.as_deref()
    }
    pub fn language_trust(&self) -> Option<bool> {
        self.language.then_some(self.trusted)
    }
    pub fn allows_extension(&self, requires_trust: bool) -> bool {
        !requires_trust || self.trusted
    }
    pub fn trusted_root(&self) -> Option<&std::path::Path> {
        self.root.as_deref().filter(|_| self.trusted)
    }
    pub fn sees_editor(&self, uri: &str, path: Option<&std::path::Path>, trusted: bool) -> bool {
        if self.language {
            return self.documents.contains(uri);
        }
        if self.trusted {
            return trusted;
        }
        self.root
            .as_deref()
            .is_some_and(|root| !trusted && path.is_some_and(|path| path.starts_with(root)))
    }

    fn score(&self, uri: Option<&str>, path: Option<&std::path::Path>) -> Option<usize> {
        if !self.language {
            return Some(0);
        }
        if uri.is_some_and(|uri| self.documents.contains(uri)) {
            return Some(usize::MAX);
        }
        self.root
            .as_ref()
            .filter(|root| path.is_some_and(|path| path.starts_with(root)))
            .map(|root| root.components().count() + 1)
    }
}
#[derive(Default)]
pub(crate) struct Router {
    reports: Vec<(Peer, String, Vec<Value>)>,
    native: HashMap<(u64, String), (i32, bool, Vec<Value>)>,
    delivered: Vec<(Peer, HashMap<String, Vec<Value>>)>,
    hosts: Vec<(Peer, Catalog)>,
    pending: HashMap<u64, (Peer, u64, Peer)>,
    next: u64,
}
fn send(peer: &Peer, event: Value) {
    if let Some(peer) = peer.upgrade() {
        (peer.0)(event);
    }
}
impl Router {
    pub fn diagnostics(&mut self, peer: Peer, uri: String, items: Vec<Value>) {
        self.reports
            .retain(|(p, key, _)| !p.ptr_eq(&peer) || *key != uri);
        if !items.is_empty() {
            self.reports.push((peer, uri, items));
        }
        self.relay_diagnostics();
    }

    pub fn native_report(
        &mut self,
        session: u64,
        uri: String,
        revision: i32,
        trusted: bool,
        items: Vec<Value>,
    ) {
        self.native.remove(&(session, uri.clone()));
        if !items.is_empty() {
            self.native
                .insert((session, uri), (revision, trusted, items));
        }
        self.relay_diagnostics();
    }
    pub fn retain_native(&mut self, mut live: impl FnMut(u64, &str, i32) -> bool) {
        let n = self.native.len();
        self.native
            .retain(|(session, uri), (revision, _, _)| live(*session, uri, *revision));
        if n != self.native.len() {
            self.relay_diagnostics();
        }
    }

    fn relay_diagnostics(&mut self) {
        self.reports.retain(|(peer, _, _)| peer.strong_count() > 0);
        self.delivered.retain(|(peer, _)| peer.strong_count() > 0);
        for (peer, host) in &self.hosts {
            let accepts = |uri: &str, trusted: bool| {
                if host.trusted != trusted {
                    return false;
                }
                let path = url::Url::parse(uri)
                    .ok()
                    .and_then(|u| u.to_file_path().ok());
                (!host.language && trusted)
                    || host.documents.contains(uri)
                    || host
                        .root
                        .as_ref()
                        .is_some_and(|root| path.is_some_and(|p| p.starts_with(root)))
            };
            let mut next: HashMap<String, Vec<Value>> = HashMap::new();
            for (owner, uri, items) in &self.reports {
                if owner.ptr_eq(peer) {
                    continue;
                }
                if self
                    .hosts
                    .iter()
                    .any(|(p, c)| p.ptr_eq(owner) && accepts(uri, c.trusted))
                {
                    next.entry(uri.clone())
                        .or_default()
                        .extend_from_slice(items);
                }
            }
            for ((_, uri), (_, trusted, items)) in &self.native {
                if accepts(uri, *trusted) {
                    next.entry(uri.clone())
                        .or_default()
                        .extend_from_slice(items);
                }
            }
            let mut prior = self
                .delivered
                .iter()
                .position(|(p, _)| p.ptr_eq(peer))
                .map(|i| self.delivered.swap_remove(i).1)
                .unwrap_or_default();
            for (uri, items) in &next {
                if prior.remove(uri).as_ref() != Some(items) {
                    send(peer, json!({"kind":"diagnostics","uri":uri,"items":items}));
                }
            }
            for uri in prior.keys() {
                send(peer, json!({"kind":"diagnostics","uri":uri,"items":[]}));
            }
            self.delivered.push((peer.clone(), next));
        }
    }

    pub fn editor_peers(&self) -> impl Iterator<Item = (&Peer, &Catalog)> {
        self.hosts.iter().map(|(peer, c)| (peer, c))
    }
    pub fn publish(&mut self, peer: Peer, catalog: Catalog) {
        self.hosts.retain(|(p, _)| !p.ptr_eq(&peer));
        self.hosts.push((peer, catalog));
        self.broadcast();
        self.relay_diagnostics();
    }
    fn broadcast(&self) {
        for (peer, own) in &self.hosts {
            let names: BTreeSet<_> = self
                .hosts
                .iter()
                .filter(|(p, c)| !p.ptr_eq(peer) && own.trusted == c.trusted)
                .flat_map(|(_, c)| &c.commands)
                .collect();
            send(peer, json!({"kind":"remoteCommands","names":names}));
        }
    }
    pub fn route(
        &mut self,
        from: Peer,
        id: u64,
        command: String,
        args: Value,
        uri: Option<String>,
        path: Option<PathBuf>,
    ) {
        let Some((_, origin)) = self.hosts.iter().find(|(p, _)| p.ptr_eq(&from)) else {
            send(
                &from,
                json!({"kind":"commandResponse","id":id,"error":"Command host is no longer registered"}),
            );
            return;
        };
        let path = path.as_deref().or(origin.root.as_deref());
        let target = self
            .hosts
            .iter()
            .filter(|(p, c)| {
                !p.ptr_eq(&from)
                    && p.strong_count() > 0
                    && c.trusted == origin.trusted
                    && c.commands.contains(&command)
            })
            .filter_map(|(p, c)| Some((c.score(uri.as_deref(), path)?, p)))
            .max_by_key(|(score, _)| *score);
        let Some((_, target)) = target else {
            send(
                &from,
                json!({"kind":"commandResponse","id":id,"missing":true}),
            );
            return;
        };
        self.next += 1;
        self.pending.insert(self.next, (from, id, target.clone()));
        send(
            target,
            json!({"kind":"invokeCommand","id":self.next,"command":command,"args":args}),
        );
    }
    pub fn result(&mut self, peer: &Peer, call: u64, value: Value, error: Option<String>) {
        if self
            .pending
            .get(&call)
            .is_some_and(|(_, _, target)| target.ptr_eq(peer))
        {
            let (origin, id, _) = self.pending.remove(&call).unwrap();
            send(
                &origin,
                json!({"kind":"commandResponse","id":id,"value":value,"error":error}),
            );
        }
    }
    pub fn refresh(&mut self) {
        let before = self.hosts.len();
        self.hosts.retain(|(p, _)| p.strong_count() > 0);
        if before != self.hosts.len() {
            self.broadcast();
            self.relay_diagnostics();
        }
        self.pending.retain(|_, (origin, id, target)| {
            if target.strong_count() == 0 {
                send(
                    origin,
                    json!({"kind":"commandResponse","id":id,"error":"The command host exited"}),
                );
                return false;
            }
            origin.strong_count() > 0
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension_window::endpoint;
    use std::sync::{Arc, mpsc};
    fn catalog(root: Option<&str>, commands: &[&str]) -> Catalog {
        Catalog {
            files: Default::default(),
            extensions: Default::default(),
            commands: commands.iter().map(|s| s.to_string()).collect(),
            documents: Default::default(),
            root: root.map(PathBuf::from),
            language: root.is_some(),
            trusted: true,
        }
    }
    #[test]
    fn standalone_language_host_can_discover_trusted_extensions_without_a_root() {
        let mut host = catalog(None, &[]);
        host.language = true;
        assert!(host.allows_extension(true));
        assert_eq!(host.trusted_root(), None);
        host.trusted = false;
        assert!(!host.allows_extension(true));
        assert!(host.allows_extension(false));
    }

    #[test]
    fn diagnostics_merge_without_echo_and_clear_on_disconnect() {
        let mut router = Router::default();
        let (tx, rx) = mpsc::channel();
        let receiver = endpoint(move |event| {
            if event["kind"] == "diagnostics" {
                tx.send(event).unwrap();
            }
        });
        let owner = endpoint(|_| {});
        let uri = "file:///project/a.ts";
        router.publish(Arc::downgrade(&receiver), catalog(None, &[]));
        router.publish(Arc::downgrade(&owner), catalog(Some("/project"), &[]));
        router.diagnostics(
            Arc::downgrade(&owner),
            uri.into(),
            vec![json!({"source":"extension"})],
        );
        assert_eq!(rx.try_recv().unwrap()["items"][0]["source"], "extension");
        router.native_report(1, uri.into(), 1, true, vec![json!({"source":"native"})]);
        assert_eq!(rx.try_recv().unwrap()["items"].as_array().unwrap().len(), 2);
        drop(owner);
        router.refresh();
        assert_eq!(
            rx.try_recv().unwrap()["items"],
            json!([{"source":"native"}])
        );
        router.retain_native(|_, _, _| false);
        assert_eq!(rx.try_recv().unwrap()["items"], json!([]));
    }

    #[test]
    fn routes_by_workspace_and_settles_calls_when_the_recipient_exits() {
        let mut router = Router::default();
        let host = || {
            let (tx, rx) = mpsc::channel();
            (
                endpoint(move |e| {
                    let _ = tx.send(e);
                }),
                rx,
            )
        };
        let (cmd, calls) = host();
        let (a, ar) = host();
        let (b, br) = host();
        let cmd = Arc::downgrade(&cmd);
        let pa = Arc::downgrade(&a);
        let pb = Arc::downgrade(&b);
        router.publish(cmd.clone(), catalog(None, &["UI"]));
        router.publish(pa.clone(), catalog(Some("/a"), &["inspect"]));
        router.publish(pb.clone(), catalog(Some("/b"), &["inspect"]));
        let invoke = |router: &mut Router, path: &str| {
            router.route(
                cmd.clone(),
                7,
                "inspect".into(),
                json!([42]),
                None,
                Some(path.into()),
            )
        };
        invoke(&mut router, "/b/main.rs");
        let invocation = br
            .try_iter()
            .find(|e| e["kind"] == "invokeCommand")
            .unwrap();
        assert_eq!(invocation["args"], json!([42]));
        assert!(ar.try_iter().all(|e| e["kind"] != "invokeCommand"));
        router.result(&pa, invocation["id"].as_u64().unwrap(), json!(false), None);
        assert!(calls.try_iter().all(|e| e["kind"] != "commandResponse"));
        drop(b);
        router.refresh();
        assert_eq!(
            calls
                .try_iter()
                .find(|e| e["kind"] == "commandResponse")
                .unwrap()["error"],
            "The command host exited"
        );
        let (new_b, new_calls) = host();
        router.publish(Arc::downgrade(&new_b), catalog(Some("/b"), &["inspect"]));
        invoke(&mut router, "/b/main.rs");
        let invocation = new_calls
            .try_iter()
            .find(|e| e["kind"] == "invokeCommand")
            .unwrap();
        router.result(
            &Arc::downgrade(&new_b),
            invocation["id"].as_u64().unwrap(),
            json!(42),
            None,
        );
        assert_eq!(
            calls
                .try_iter()
                .find(|e| e["kind"] == "commandResponse")
                .unwrap()["value"],
            42
        );
    }
}
