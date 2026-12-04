use super::*;
use crate::extension_window::Peer;
use serde_json::Value;

#[derive(Default)]
pub(super) struct Bridge {
    owners: HashMap<u64, (Peer, u64)>,
    environments: Vec<(Peer, String, Vec<(String, u64, String)>)>,
    sent: Vec<(Peer, Value)>,
}

impl DotDir {
    fn terminal_root(&self, peer: &Peer) -> Option<&Path> {
        self.command_router
            .editor_peers()
            .find(|(p, _)| p.ptr_eq(peer))
            .and_then(|(_, c)| c.trusted_root())
            .filter(|root| self.settings.trust_source(root).is_some())
    }
    pub(super) fn spawn_shell(
        &self,
        id: u64,
        cwd: &Path,
        options: &Value,
    ) -> anyhow::Result<Terminal> {
        let mut env = vec![];
        if !options["strict"].as_bool().unwrap_or(false) {
            for (peer, _, values) in &self.terminal_bridge.environments {
                if self
                    .terminal_root(peer)
                    .is_some_and(|root| cwd.starts_with(root))
                {
                    env.extend_from_slice(values);
                }
            }
        }
        let mut options = options.clone();
        if !options["shell"].is_string()
            && let Some(shell) = self
                .settings
                .vscode
                .configuration
                .get("dotdir.shell")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        {
            options["shell"] = shell.into();
        }
        Terminal::configured(id, cwd, &options, &env)
    }
    pub(super) fn terminal_event(
        &mut self,
        peer: Peer,
        action: &str,
        data: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action == "environment" {
            let Some(extension) = data["extension"].as_str() else {
                return;
            };
            self.terminal_bridge
                .environments
                .retain(|(p, e, _)| !p.ptr_eq(&peer) || e != extension);
            let values = data["values"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    let v = &entry[1];
                    Some((
                        entry[0].as_str()?.into(),
                        v["type"].as_u64()?,
                        v["value"].as_str()?.into(),
                    ))
                })
                .collect();
            self.terminal_bridge
                .environments
                .push((peer, extension.into(), values));
            return;
        }
        let request = data["request"].as_u64();
        let mut failed = None;
        if self.terminal_root(&peer).is_none() {
            failed = request;
            self.status = "Extension terminals require a trusted workspace".into();
        } else if action == "create" {
            let Some(request) = request else { return };
            let root = self.terminal_root(&peer).unwrap().to_owned();
            let cwd = data["cwd"].as_str().map_or(root.clone(), |s| root.join(s));
            let id = self.id();
            let result = (|| -> anyhow::Result<_> {
                let cwd = cwd.canonicalize()?;
                anyhow::ensure!(
                    self.settings.trust_source(&cwd).is_some(),
                    "Trust the terminal directory first"
                );
                self.spawn_shell(id, &cwd, &data)
            })();
            match result {
                Ok(t) => {
                    self.terminals.push(t);
                    self.terminal_active = self.terminals.len() - 1;
                    self.terminal_bridge
                        .owners
                        .insert(id, (peer.clone(), request));
                }
                Err(e) => {
                    failed = Some(request);
                    self.error(e, cx);
                }
            }
        } else if let Some(i) = self.terminals.iter().position(|t| {
            Some(t.id) == data["id"].as_u64()
                || self
                    .terminal_bridge
                    .owners
                    .get(&t.id)
                    .is_some_and(|(p, r)| p.ptr_eq(&peer) && Some(*r) == request)
        }) {
            match action {
                "show" => {
                    self.terminal_active = i;
                    self.terminal_visible = true;
                    if data["preserveFocus"] != true {
                        self.terminal_focus.focus(window, cx);
                    }
                }
                "hide" if i == self.terminal_active => {
                    self.terminal_visible = false;
                    self.panels_visible = true;
                    self.focus_pane(self.active, window, cx);
                }
                "send" => {
                    if let Some(text) = data["text"].as_str() {
                        let mut bytes = text.replace("\r\n", "\n").replace('\n', "\r");
                        if data["shouldExecute"] != false && !bytes.ends_with('\r') {
                            bytes.push('\r');
                        }
                        if let Err(e) = self.terminals[i].send(bytes.as_bytes()) {
                            self.error(e, cx);
                        }
                    }
                }
                "dispose" => {
                    self.terminals.remove(i);
                    self.terminal_active = self
                        .terminal_active
                        .saturating_sub(usize::from(i < self.terminal_active))
                        .min(self.terminals.len().saturating_sub(1));
                }
                _ => {}
            }
        }
        self.publish_terminals();
        if let Some(request) = failed
            && let Some(endpoint) = peer.upgrade()
        {
            let mut event = self
                .terminal_bridge
                .sent
                .iter()
                .find(|(p, _)| p.ptr_eq(&peer))
                .map(|(_, v)| v.clone())
                .unwrap_or_else(|| json!({"kind":"terminals","items":[]}));
            event["failed"] = json!(request);
            (endpoint.0)(event);
        }
        cx.notify();
    }
    pub(super) fn publish_terminals(&mut self) {
        self.terminal_bridge
            .owners
            .retain(|id, _| self.terminals.iter().any(|t| t.id == *id));
        self.terminal_bridge
            .environments
            .retain(|(p, _, _)| p.strong_count() > 0);
        self.terminal_bridge
            .sent
            .retain(|(p, _)| p.strong_count() > 0);
        let streams: HashMap<_, _> = self
            .terminals
            .iter()
            .map(|t| (t.id, t.shell_events()))
            .collect();
        let finished: HashMap<_, _> = self
            .terminals
            .iter_mut()
            .filter_map(|t| t.exit_code().map(|code| (t.id, code)))
            .collect();
        for (peer, catalog) in self.command_router.editor_peers() {
            let Some(endpoint) = peer.upgrade() else {
                continue;
            };
            let allowed = catalog
                .trusted_root()
                .is_some_and(|root| self.settings.trust_source(root).is_some());
            let items:Vec<_>=self.terminals.iter().filter(|t|allowed && !finished.contains_key(&t.id)).map(|t|{
                let request=self.terminal_bridge.owners.get(&t.id).filter(|(p,_)|p.ptr_eq(peer)).map(|(_,r)|r);
                let visible=request.is_some()||catalog.trusted_root().is_some_and(|root|t.origin.starts_with(root));
                let (cwd,events)=&streams[&t.id];
                json!({"interacted":t.interacted,"cwd":visible.then_some(cwd),"events":visible.then_some(events),"id":t.id,"request":request,"name":t.title.lock().unwrap().clone(),"pid":t.pid(),"active":self.terminal_visible && self.terminals.get(self.terminal_active).is_some_and(|a|a.id==t.id)})
            }).collect();
            let active = items.iter().find(|v| v["active"] == true).map(|v| &v["id"]);
            let ended: Vec<_> = self
                .terminals
                .iter()
                .filter_map(|t| {
                    let code = finished.get(&t.id)?;
                    let (owner, request) = self.terminal_bridge.owners.get(&t.id)?;
                    owner
                        .ptr_eq(peer)
                        .then(|| json!({"id":t.id,"request":request,"pid":t.pid(),"code":code}))
                })
                .collect();
            let event = json!({"kind":"terminals","items":items,"active":active,"ended":ended});
            // Cache only state. Output chunks can repeat and must never be replayed.
            let mut snapshot = event.clone();
            let mut streaming = false;
            for item in snapshot["items"].as_array_mut().unwrap() {
                streaming |= item["events"].as_array().is_some_and(|v| !v.is_empty());
                item["events"] = Value::Null;
            }
            if let Some((_, old)) = self
                .terminal_bridge
                .sent
                .iter_mut()
                .find(|(p, _)| p.ptr_eq(peer))
            {
                if !streaming && *old == snapshot {
                    continue;
                }
                *old = snapshot;
            } else {
                self.terminal_bridge.sent.push((peer.clone(), snapshot));
            }
            (endpoint.0)(event);
        }
    }
}
