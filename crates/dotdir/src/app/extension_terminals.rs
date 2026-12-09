use super::*;
use crate::extension_window::Peer;
use dotdir_extension_api::services::ui::TerminalAction;
use serde_json::Value;

struct CachedPrompt {
    shell: String,
    profile: Option<PathBuf>,
    enabled: bool,
    template: crate::terminal::template::Template,
}

#[derive(Default)]
pub(crate) struct Bridge {
    clock_second: std::cell::Cell<Option<i64>>,
    prompt_cache: std::cell::RefCell<Option<CachedPrompt>>,
    providers: Providers,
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
    pub(super) fn configured_shell(&self) -> Option<&str> {
        self.settings
            .vscode
            .configuration
            .get("dotdir.shell")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    }
    pub(crate) fn spawn_shell(
        &self,
        id: u64,
        cwd: &Path,
        options: &Value,
    ) -> anyhow::Result<Terminal> {
        self.spawn_restored_shell(id, cwd, options, None)
    }
    fn spawn_restored_shell(
        &self,
        id: u64,
        cwd: &Path,
        options: &Value,
        saved: Option<&crate::terminal::session::Saved>,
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
            && let Some(shell) = self.configured_shell()
        {
            options["shell"] = shell.into();
        }
        let profile = self.shell_profile();
        let enabled = self
            .settings
            .vscode
            .configuration
            .get("dotdir.shellIntegration")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        Terminal::launch_restored(
            id,
            cwd,
            &options,
            &env,
            profile,
            enabled,
            options["request"].is_null()
                && self
                    .settings
                    .vscode
                    .configuration
                    .get("dotdir.integratedPrompt")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            saved,
        )
    }
    fn restore_terminals_enabled(&self) -> bool {
        self.settings
            .vscode
            .configuration
            .get("dotdir.restoreTerminals")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }

    pub(super) fn save_shells(&self, cx: &App) -> anyhow::Result<()> {
        let mut saved = crate::terminal::session::Sessions::default();
        if self.restore_terminals_enabled() {
            for (index, t) in self.terminals.iter().enumerate() {
                if self.terminal_bridge.owners.contains_key(&t.id)
                    || t.closed.load(std::sync::atomic::Ordering::Relaxed)
                {
                    continue;
                }
                let mut tab = t.save_shell();
                if index == self.terminal_active {
                    saved.active = saved.tabs.len();
                    tab.draft = self.command_line.read(cx).value().to_string();
                }
                saved.tabs.push(tab);
            }
        }
        self.workspace.save_terminals(self.window_id, &saved)
    }

    pub(super) fn restore_shells(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.restore_terminals_enabled() {
            if let Err(e) = self
                .workspace
                .save_terminals(self.window_id, &Default::default())
            {
                self.error(e, cx)
            }
            return;
        }
        let saved = match self.workspace.load_terminals(self.window_id) {
            Ok(saved) => saved,
            Err(e) => {
                self.error(e, cx);
                return;
            }
        };
        let mut installed = None;
        for (index, tab) in saved.tabs.into_iter().enumerate() {
            let cwd = if tab.cwd.is_absolute() && tab.cwd.is_dir() {
                tab.cwd.clone()
            } else {
                self.cwd(self.active)
            };
            let id = self.id();
            // Never execute an arbitrary path from a session snapshot.
            let shell = tab.picked_shell.as_ref().filter(|path| {
                installed
                    .get_or_insert_with(|| crate::terminal::installed_shells(self.shell_profile()))
                    .iter()
                    .any(|(_, candidate)| candidate == *path)
            });
            let options = shell.map(|path| json!({"shell":path})).unwrap_or_default();
            match self.spawn_restored_shell(id, &cwd, &options, Some(&tab)) {
                Ok(mut t) => {
                    t.picked_shell = shell.cloned();
                    if index == saved.active {
                        self.terminal_active = self.terminals.len()
                    }
                    self.terminals.push(t);
                }
                Err(e) => self.error(format!("Could not reopen terminal: {e}"), cx),
            }
        }
        if let Some(t) = self.terminals.get_mut(self.terminal_active) {
            self.command_owner = Some(t.id);
            let draft = std::mem::take(&mut t.prompt.draft);
            self.set_command_draft(draft, None, w, cx);
        }
    }

    pub(crate) fn terminal_event(
        &mut self,
        peer: Peer,
        action: TerminalAction,
        data: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use TerminalAction::*;
        if matches!(action, Providers | Links) {
            self.provider_response(peer, action == Providers, data);
            cx.notify();
            return;
        }
        if action == Environment {
            let Some(extension) = data["extension"].as_str() else {
                return;
            };
            if !peer.upgrade().is_some_and(|e| e.owns(extension))
                || !self.settings.vscode.enabled(extension)
            {
                return;
            }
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
        } else if action == Create {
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
                if data["pty"] == true {
                    return Ok(Terminal::virtual_tab(
                        id,
                        &cwd,
                        data["name"].as_str().unwrap_or("Extension"),
                    ));
                }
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
            if matches!(action, PtyWrite | PtyName | PtyExit)
                && !self
                    .terminal_bridge
                    .owners
                    .get(&self.terminals[i].id)
                    .is_some_and(|(p, r)| p.ptr_eq(&peer) && Some(*r) == request)
            {
                return;
            }
            match action {
                PtyWrite => {
                    self.terminals[i].virtual_output(data["text"].as_str().unwrap_or_default())
                }
                PtyName => {
                    if let Some(name) = data["name"].as_str() {
                        *self.terminals[i].title.lock().unwrap() = name.into()
                    }
                }
                PtyExit => {
                    self.terminals[i].virtual_finish(data["code"].as_u64().unwrap_or(1) as u32)
                }
                Show => {
                    self.terminal_active = i;
                    self.terminal_visible = true;
                    if data["preserveFocus"] != true {
                        self.terminal_focus.focus(window, cx);
                    }
                }
                Hide if i == self.terminal_active => {
                    self.terminal_visible = false;
                    self.panels_visible = true;
                    self.focus_pane(self.active, window, cx);
                }
                Send => {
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
                Dispose => self.remove_terminal(i, window, cx),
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
    pub(crate) fn publish_terminals(&mut self) {
        let state = &mut self.terminal_bridge.providers;
        if state.screen.as_ref().is_some_and(|(id, _)| {
            !self.terminal_visible || !self.terminals.iter().any(|t| t.id == *id)
        }) {
            state.screen = None;
            state.links.clear();
            state.generation = state.generation.wrapping_add(1);
            for (peer, _) in &state.peers {
                provider_send(peer, json!({"kind":"terminalProvider","action":"lines"}))
            }
        }
        self.terminal_bridge
            .owners
            .retain(|id, _| self.terminals.iter().any(|t| t.id == *id));
        self.terminal_bridge
            .environments
            .retain(|(p, _, _)| p.strong_count() > 0);
        self.terminal_bridge
            .sent
            .retain(|(p, _)| p.strong_count() > 0);
        let virtuals: HashMap<_, _> = self
            .terminals
            .iter()
            .filter_map(|t| t.virtual_info().map(|v| (t.id, v)))
            .collect();
        for t in &mut self.terminals {
            if virtuals.contains_key(&t.id)
                && !self
                    .terminal_bridge
                    .owners
                    .get(&t.id)
                    .is_some_and(|(p, _)| p.strong_count() > 0)
            {
                t.virtual_finish(1);
            }
        }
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
                let io=request.and_then(|_|virtuals.get(&t.id));
                json!({"dimensions":io.map(|v|&v.0),"input":io.map(|v|&v.1),"interacted":t.interacted,"cwd":visible.then_some(cwd),"events":visible.then_some(events),"id":t.id,"request":request,"name":t.title.lock().unwrap().clone(),"pid":t.pid(),"active":self.terminal_visible && self.terminals.get(self.terminal_active).is_some_and(|a|a.id==t.id)})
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
                streaming |= item["input"].as_array().is_some_and(|v| !v.is_empty());
                item["input"] = Value::Null;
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
#[derive(Default)]
struct Providers {
    peers: Vec<(Peer, Value)>,
    screen: Option<(u64, Vec<String>)>,
    generation: u64,
    links: HashMap<usize, Vec<Link>>,
}
#[derive(Clone)]
pub(crate) struct Link {
    pub start: usize,
    pub end: usize,
    pub tip: String,
    pub action: LinkAction,
}
#[derive(Clone)]
pub(crate) enum LinkAction {
    Url(String),
    Extension(Peer, u64),
}
fn provider_send(p: &Peer, event: Value) {
    if let Some(e) = p.upgrade() {
        (e.0)(event)
    }
}
pub(crate) enum Choice {
    Launch(Option<String>),
    Default(Option<String>),
    Extension(Peer, String),
}

impl DotDir {
    pub(super) fn prompt_clock_due(&self) -> bool {
        let clock = &self.terminal_bridge.clock_second;
        if clock
            .get()
            .is_some_and(|s| s != chrono::Utc::now().timestamp())
        {
            clock.set(None);
            return true;
        }
        false
    }

    pub(crate) fn command_prompt(&self, path: &str) -> crate::terminal::template::Prompt {
        let prompt = self.live_prompt(path);
        self.terminal_bridge.clock_second.set(prompt.clock_second);
        prompt
    }

    fn live_prompt(&self, path: &str) -> crate::terminal::template::Prompt {
        let settings = &self.settings.vscode.configuration;
        let presets = &self.config_catalog.prompts;
        let repo = if matches!(self.pane_location(self.active), Location::Provider(_)) {
            None
        } else {
            self.native_git.displayed_repository(&self.cwd(self.active))
        };
        if let Some(t) = self.terminals.get(self.terminal_active) {
            return t.formatted_prompt(path, settings, presets, repo);
        }
        // Avoid scanning installed integrations on each frame before the first tab opens.
        let shell = self
            .configured_shell()
            .map(str::to_owned)
            .unwrap_or_else(crate::terminal::system_shell);
        let profile = self.shell_profile();
        let enabled = settings
            .get("dotdir.shellIntegration")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let mut cache = self.terminal_bridge.prompt_cache.borrow_mut();
        if let Some(cached) = cache.as_ref()
            && cached.shell == shell
            && cached.profile.as_deref() == profile
            && cached.enabled == enabled
        {
            return cached
                .template
                .configured(path, settings, presets, repo, Default::default());
        }
        let template = crate::terminal::template::Template::discover(&shell, profile, enabled);
        let prompt = template.configured(path, settings, presets, repo, Default::default());
        *cache = Some(CachedPrompt {
            shell,
            profile: profile.map(Path::to_owned),
            enabled,
            template,
        });
        prompt
    }

    fn shell_profile(&self) -> Option<&Path> {
        self.settings_path
            .parent()
            .filter(|_| !crate::policy::current().restricts_packages())
    }

    pub(crate) fn pick_terminal(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.pick_shell(false, w, cx)
    }

    pub(super) fn pick_default_shell(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.pick_shell(true, w, cx)
    }

    fn pick_shell(&mut self, default: bool, w: &mut Window, cx: &mut Context<Self>) {
        let mut items = vec![];
        let mut choices = vec![];
        let mut add = |label: String, description: Option<String>, choice| {
            items.push(extension_adapter::QuickPickItem {
                label,
                description,
                detail: None,
                separator: false,
            });
            choices.push(choice);
        };
        let configured = self.configured_shell();
        let system = crate::terminal::system_shell();
        let choice = if default {
            Choice::Default
        } else {
            Choice::Launch
        };
        let first = if default {
            "System Default"
        } else {
            "Default Shell"
        };
        let path = if default {
            system.as_str()
        } else {
            configured.unwrap_or(&system)
        };
        add(first.into(), Some(path.into()), choice(None));
        for (label, path) in crate::terminal::installed_shells(self.shell_profile()) {
            let description = if default && configured == Some(path.as_str()) {
                format!("{path} · current default")
            } else {
                path.clone()
            };
            add(label, Some(description), choice(Some(path)));
        }
        if !default {
            let mut seen = std::collections::HashSet::new();
            for (peer, data) in &self.terminal_bridge.providers.peers {
                if self.terminal_root(peer).is_none() {
                    continue;
                }
                for p in data["profiles"].as_array().into_iter().flatten() {
                    let (Some(id), Some(title)) = (p[0].as_str(), p[1].as_str()) else {
                        continue;
                    };
                    if seen.insert(id) {
                        add(
                            title.into(),
                            None,
                            Choice::Extension(peer.clone(), id.into()),
                        );
                    }
                }
            }
        }
        if !default && choices.len() == 1 {
            self.select_terminal(Choice::Launch(None), w, cx);
            return;
        }
        self.show_modal(
            Modal::QuickPick {
                request: extension_adapter::QuickPick {
                    title: Some(
                        if default {
                            "Select Default Shell"
                        } else {
                            "New Terminal"
                        }
                        .into(),
                    ),
                    place_holder: Some("Search shells by name or path".into()),
                    items,
                    match_on_description: true,
                    match_on_detail: false,
                },
                action: QuickPickAction::TerminalProfile(choices),
            },
            w,
            cx,
        );
    }

    pub(super) fn select_terminal(
        &mut self,
        choice: Choice,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match choice {
            Choice::Extension(peer, id) => {
                if self.terminal_root(&peer).is_some() {
                    provider_send(
                        &peer,
                        json!({"kind":"terminalProvider","action":"profile","profile":id}),
                    )
                }
            }
            Choice::Launch(shell) => {
                if self.new_terminal_with(shell, cx) {
                    self.terminal_visible = true;
                    self.terminal_focus.focus(w, cx);
                }
            }
            Choice::Default(shell) => {
                if let Err(e) = self.update_shared_settings(
                    |settings| {
                        if let Some(path) = shell {
                            settings
                                .vscode
                                .configuration
                                .insert("dotdir.shell".into(), Value::String(path));
                        } else {
                            settings.vscode.configuration.remove("dotdir.shell");
                        }
                    },
                    cx,
                ) {
                    self.error(e, cx)
                }
            }
        }
        cx.notify();
    }
    fn provider_response(&mut self, p: Peer, providers: bool, data: Value) {
        if self.terminal_root(&p).is_none() {
            return;
        }
        let state = &mut self.terminal_bridge.providers;
        if providers {
            state
                .peers
                .retain(|(q, _)| !q.ptr_eq(&p) && q.strong_count() > 0);
            state.peers.push((p, data));
            state.screen = None;
            state.links.clear();
            return;
        }
        if data["generation"].as_u64() != Some(state.generation) {
            return;
        }
        let Some(row) = data["row"].as_u64().map(|v| v as usize) else {
            return;
        };
        for i in data["items"].as_array().into_iter().flatten() {
            if let (Some(start), Some(end), Some(handle)) =
                (i["start"].as_u64(), i["end"].as_u64(), i["handle"].as_u64())
            {
                state.links.entry(row).or_default().push(Link {
                    start: start as usize,
                    end: end as usize,
                    tip: i["tip"].as_str().unwrap_or("Open link").into(),
                    action: LinkAction::Extension(p.clone(), handle),
                });
            }
        }
    }
    pub(crate) fn terminal_lines(&mut self, id: u64, lines: Vec<String>) {
        let state = &self.terminal_bridge.providers;
        if state
            .screen
            .as_ref()
            .is_some_and(|(old, text)| *old == id && *text == lines)
        {
            return;
        }
        let generation = state.generation.wrapping_add(1);
        for (peer, data) in &state.peers {
            if data["links"] != true {
                continue;
            }
            let allowed = self.terminal_root(peer).is_some_and(|root| {
                self.terminals
                    .iter()
                    .any(|t| t.id == id && t.origin.starts_with(root))
                    || self
                        .terminal_bridge
                        .owners
                        .get(&id)
                        .is_some_and(|(p, _)| p.ptr_eq(peer))
            });
            provider_send(
                peer,
                json!({"kind":"terminalProvider","action":"lines","generation":generation,"id":allowed.then_some(id),"lines":allowed.then_some(&lines)}),
            );
        }
        let state = &mut self.terminal_bridge.providers;
        state.screen = Some((id, lines));
        state.generation = generation;
        state.links.clear();
    }
    pub(crate) fn line_links(&self, row: usize, line: &str) -> Vec<Link> {
        let links = self
            .terminal_bridge
            .providers
            .links
            .get(&row)
            .cloned()
            .unwrap_or_default();
        Self::merge_links(links, line)
    }
    fn merge_links(mut links: Vec<Link>, line: &str) -> Vec<Link> {
        for word in line.split_whitespace() {
            let url = word.trim_matches(|c: char| "()[]<>,.".contains(c));
            if url.starts_with("https://") || url.starts_with("http://") {
                let start = url.as_ptr() as usize - line.as_ptr() as usize;
                links.push(Link {
                    start,
                    end: start + url.len(),
                    tip: url.into(),
                    action: LinkAction::Url(url.into()),
                })
            }
        }
        links.sort_by_key(|l| l.start);
        let mut pos = 0;
        links.retain(|l| {
            if l.start < pos || l.end <= l.start || line.get(l.start..l.end).is_none() {
                return false;
            }
            pos = l.end;
            true
        });
        links
    }
    pub(crate) fn open_terminal_link(&mut self, action: &LinkAction, cx: &mut Context<Self>) {
        match action {
            LinkAction::Url(url) => cx.open_url(url),
            LinkAction::Extension(p, handle) if self.terminal_root(p).is_some() => provider_send(
                p,
                json!({"kind":"terminalProvider","action":"activate","handle":handle}),
            ),
            _ => {}
        }
    }
}

#[::core::prelude::v1::test]
fn ordinary_terminal_urls_survive_provider_disposal() {
    let links = DotDir::merge_links(vec![], "😀 (https://example.org). javascript:alert");
    assert_eq!(links.len(), 1);
    assert!(matches!(&links[0].action,LinkAction::Url(url) if url=="https://example.org"));
}
