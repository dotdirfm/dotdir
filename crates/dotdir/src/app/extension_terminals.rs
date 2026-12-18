use super::*;
use crate::extension_window::Peer;
use dotdir_extension_api::services::ui::{TerminalAction, TerminalPlacement};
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
    pub(super) editors: HashMap<u64, Terminal>,
    environments: Vec<(Peer, String, Vec<(String, u64, String)>)>,
    sent: Vec<(Peer, Value)>,
}

impl Bridge {
    pub(super) fn editor_title(&self, id: u64) -> String {
        self.editors
            .get(&id)
            .map(|t| t.title.lock().unwrap().clone())
            .unwrap_or_else(|| tr_static!("extension-terminals-editor-title-terminal").into())
    }
}

impl DotDir {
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
                    .trusted_peer_root(peer)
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
        self.workspace
            .save_terminals(self.window_id, &self.shell_snapshot(cx))
    }
    pub(super) fn shell_snapshot(&self, cx: &App) -> crate::terminal::session::Sessions {
        let mut saved = crate::terminal::session::Sessions::default();
        if self.restore_terminals_enabled() {
            saved = self.terminals.snapshot(
                |id| !self.terminal_bridge.owners.contains_key(&id),
                || self.command_line.read(cx).value().to_string(),
            );
        }
        saved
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
                    self.terminals.insert(t, index == saved.active);
                }
                Err(e) => self.error(
                    crate::tr!(
                        "extension-terminals-restore-shells-could-not-reopen-terminal",
                        e = e.to_string()
                    ),
                    cx,
                ),
            }
        }
        if let Some(t) = self.terminals.active_mut() {
            self.command_owner = Some(t.id);
            let draft = std::mem::take(&mut t.prompt.draft);
            self.set_command_draft(draft, None, w, cx);
        }
    }

    pub(crate) fn editor_terminal_title(&self, id: u64) -> String {
        self.terminal_bridge.editor_title(id)
    }
    pub(crate) fn editor_terminal(&self, id: u64) -> Option<&Terminal> {
        self.terminal_bridge.editors.get(&id)
    }
    pub(crate) fn editor_terminal_mut(&mut self, id: u64) -> Option<&mut Terminal> {
        self.terminal_bridge.editors.get_mut(&id)
    }

    pub(super) fn place_terminal(
        &mut self,
        t: Terminal,
        placement: TerminalPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match placement {
            TerminalPlacement::Editor { preserve_focus, .. } => {
                let id = t.id;
                let pane = placement.editor_pane(self.active).unwrap();
                self.terminal_bridge.editors.insert(id, t);
                self.panes[pane].tabs.push(Tab::new(TabContent::Terminal {
                    id,
                    focus: cx.focus_handle(),
                }));
                self.show_editor_terminal(id, preserve_focus, window, cx);
            }
            TerminalPlacement::Panel => self.terminals.insert(t, true),
        }
    }

    fn show_editor_terminal(
        &mut self,
        id: u64,
        preserve: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((pane, index)) = self.tab_position(id) else {
            return;
        };
        self.panels_visible = true;
        if !preserve {
            self.set_tab(pane, index, window, cx);
        } else if pane != self.active {
            self.panes[pane].select(index);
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
        if self.trusted_peer_root(&peer).is_none() {
            failed = request;
            self.status = tr_static!("extension-terminal-trust-required").into();
        } else if action == Create {
            let Some(request) = request else { return };
            let root = self.trusted_peer_root(&peer).unwrap().to_owned();
            let cwd = data["cwd"].as_str().map_or(root.clone(), |s| root.join(s));
            let id = self.id();
            let result = (|| -> anyhow::Result<_> {
                let mut placement = data
                    .get("placement")
                    .cloned()
                    .map(serde_json::from_value::<TerminalPlacement>)
                    .transpose()?
                    .unwrap_or_default();
                if let Some(parent) = data.get("parent") {
                    let parent_id = parent["id"]
                        .as_u64()
                        .or_else(|| {
                            let request = parent["request"].as_u64()?;
                            self.terminal_bridge
                                .owners
                                .iter()
                                .find_map(|(&id, (p, r))| {
                                    (*r == request && p.ptr_eq(&peer)).then_some(id)
                                })
                        })
                        .context("Unknown parent terminal")?;
                    if self.terminal_bridge.editors.contains_key(&parent_id) {
                        let (pane, _) = self
                            .tab_position(parent_id)
                            .context("Parent terminal closed")?;
                        placement = TerminalPlacement::Editor {
                            column: Some((2 - pane) as i32),
                            preserve_focus: false,
                        };
                    } else {
                        anyhow::ensure!(
                            self.terminals.position(parent_id).is_some(),
                            "Parent terminal closed"
                        );
                    }
                }
                let cwd = cwd.canonicalize()?;
                anyhow::ensure!(
                    self.settings.trust_source(&cwd).is_some(),
                    "Trust the terminal directory first"
                );
                if data["pty"] == true {
                    return Ok((
                        placement,
                        Terminal::virtual_tab(
                            id,
                            &cwd,
                            data["name"].as_str().unwrap_or(tr_static!(
                                "extension-terminals-terminal-event-extension"
                            )),
                        ),
                    ));
                }
                Ok((placement, self.spawn_shell(id, &cwd, &data)?))
            })();
            match result {
                Ok((placement, t)) => {
                    self.place_terminal(t, placement, window, cx);
                    self.terminal_bridge
                        .owners
                        .insert(id, (peer.clone(), request));
                }
                Err(e) => {
                    failed = Some(request);
                    self.error(e, cx);
                }
            }
        } else if let Some(id) = data["id"].as_u64().or_else(|| {
            self.terminal_bridge
                .owners
                .iter()
                .find_map(|(&id, (p, r))| (p.ptr_eq(&peer) && Some(*r) == request).then_some(id))
        }) {
            let index = self.terminals.position(id);
            let selected = index == Some(self.terminals.selected());
            let Some(t) = (match index {
                Some(i) => Some(&mut self.terminals[i]),
                None => self.terminal_bridge.editors.get_mut(&id),
            }) else {
                return;
            };
            if matches!(action, PtyWrite | PtyName | PtyExit)
                && !self
                    .terminal_bridge
                    .owners
                    .get(&id)
                    .is_some_and(|(p, r)| p.ptr_eq(&peer) && Some(*r) == request)
            {
                return;
            }
            match action {
                PtyWrite => t.virtual_output(data["text"].as_str().unwrap_or_default()),
                PtyName => {
                    if let Some(name) = data["name"].as_str() {
                        *t.title.lock().unwrap() = name.into()
                    }
                }
                PtyExit => t.virtual_finish(data["code"].as_u64().unwrap_or(1) as u32),
                Show => {
                    if let Some(i) = index {
                        self.terminals.select(i);
                        self.terminal_visible = true;
                        if data["preserveFocus"] != true {
                            self.terminal_focus.focus(window, cx);
                        }
                    } else {
                        self.show_editor_terminal(id, data["preserveFocus"] == true, window, cx);
                    }
                }
                Hide if index.is_none() => {
                    if let Some((pane, slot)) = self.tab_position(id)
                        && self.panes[pane].active == slot
                        && self.panes[pane].tabs.len() > 1
                    {
                        self.set_tab(pane, if slot == 0 { 1 } else { slot - 1 }, window, cx);
                    }
                }
                Hide if selected => {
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
                        if let Err(e) = t.send(bytes.as_bytes()) {
                            self.error(e, cx);
                        }
                    }
                }
                Dispose => {
                    if let Some(i) = index {
                        self.remove_terminal(i, window, cx);
                    } else if let Some((pane, _)) = self.tab_position(id) {
                        self.close_editor_terminal(pane, id, window, cx);
                    }
                }
                _ => {}
            }
        }
        self.publish_terminals(window, cx);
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
    pub(crate) fn publish_terminals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        // The tab owns the session. A tab can be removed through more than one UI path.
        self.terminal_bridge
            .editors
            .retain(|id, _| Pane::position(&self.panes, *id).is_some());
        let editor = self.panes[self.active]
            .tabs
            .get(self.panes[self.active].active)
            .and_then(|tab| match &tab.content {
                TabContent::Terminal { id, .. }
                    if self.panels_visible && !self.terminal_focus.is_focused(window) =>
                {
                    Some(*id)
                }
                _ => None,
            });
        let active_id = editor.or_else(|| {
            self.terminals
                .active()
                .filter(|_| self.terminal_visible)
                .map(|t| t.id)
        });
        self.terminal_bridge.owners.retain(|id, _| {
            self.terminal_bridge.editors.contains_key(id)
                || self.terminals.iter().any(|t| t.id == *id)
        });
        self.terminal_bridge
            .environments
            .retain(|(p, _, _)| p.strong_count() > 0);
        self.terminal_bridge
            .sent
            .retain(|(p, _)| p.strong_count() > 0);
        let virtuals: HashMap<_, _> = self
            .terminals
            .iter()
            .chain(self.terminal_bridge.editors.values())
            .filter_map(|t| t.virtual_info().map(|v| (t.id, v)))
            .collect();
        for t in self
            .terminals
            .iter_mut()
            .chain(self.terminal_bridge.editors.values_mut())
        {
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
            .chain(self.terminal_bridge.editors.values())
            .map(|t| (t.id, t.shell_events()))
            .collect();
        let finished: HashMap<_, _> = self
            .terminals
            .iter_mut()
            .chain(self.terminal_bridge.editors.values_mut())
            .filter_map(|t| t.exit_code().map(|code| (t.id, code)))
            .collect();
        for (peer, catalog) in self.command_router.editor_peers() {
            let Some(endpoint) = peer.upgrade() else {
                continue;
            };
            let allowed = catalog
                .trusted_root()
                .is_some_and(|root| self.settings.trust_source(root).is_some());
            let items:Vec<_>=self.terminals.iter().chain(self.terminal_bridge.editors.values()).filter(|t|allowed && !finished.contains_key(&t.id)).map(|t|{
                let request=self.terminal_bridge.owners.get(&t.id).filter(|(p,_)|p.ptr_eq(peer)).map(|(_,r)|r);
                let visible=request.is_some()||catalog.trusted_root().is_some_and(|root|t.origin.starts_with(root));
                let (cwd,events)=&streams[&t.id];
                let io=request.and_then(|_|virtuals.get(&t.id));
                json!({"dimensions":io.map(|v|&v.0),"input":io.map(|v|&v.1),"interacted":t.interacted,"cwd":visible.then_some(cwd),"events":visible.then_some(events),"id":t.id,"request":request,"name":t.title.lock().unwrap().clone(),"pid":t.pid(),"active":active_id == Some(t.id)})
            }).collect();
            let active = items.iter().find(|v| v["active"] == true).map(|v| &v["id"]);
            let ended: Vec<_> = self
                .terminals
                .iter()
                .chain(self.terminal_bridge.editors.values())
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
        // Send the final output and exit code before releasing the tab and its owner.
        for id in finished.into_keys() {
            if self.terminal_bridge.editors.contains_key(&id)
                && let Some((pane, _)) = self.tab_position(id)
            {
                self.close_editor_terminal(pane, id, window, cx);
            }
        }
    }

    fn close_editor_terminal(
        &mut self,
        pane: usize,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.terminal_bridge.editors.remove(&id);
        self.terminal_bridge.owners.remove(&id);
        let panel = &mut self.panes[pane];
        let Some(index) = panel.tabs.iter().position(|tab| tab.id() == id) else {
            return;
        };
        if matches!(&panel.tabs[index].content, TabContent::Terminal{focus,..} if focus.is_focused(window))
        {
            self.close_tab(pane, id, window, cx);
        } else {
            // A background exit must not steal focus from an editor or dialog.
            let fallback = self.pane_location(pane);
            self.panes[pane].remove_tab(index);
            self.ensure_directory_tab(pane, fallback);
            self.persist(cx);
            cx.notify();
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
        if let Some(t) = self.terminals.active() {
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
            tr_static!("extension-terminals-pick-shell-system-default")
        } else {
            tr_static!("extension-terminals-pick-shell-default-shell")
        };
        let path = if default {
            system.as_str()
        } else {
            configured.unwrap_or(&system)
        };
        add(first.into(), Some(path.into()), choice(None));
        for (label, path) in crate::terminal::installed_shells(self.shell_profile()) {
            let description = if default && configured == Some(path.as_str()) {
                crate::tr!(
                    "extension-terminals-pick-shell-current-default",
                    path = path.to_string()
                )
            } else {
                path.clone()
            };
            add(label, Some(description), choice(Some(path)));
        }
        if !default {
            let mut seen = std::collections::HashSet::new();
            for (peer, data) in &self.terminal_bridge.providers.peers {
                if self.trusted_peer_root(peer).is_none() {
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
                            tr_static!("extension-terminals-pick-shell-select-default-shell")
                        } else {
                            tr_static!("extension-terminals-pick-shell-new-terminal")
                        }
                        .into(),
                    ),
                    place_holder: Some(
                        tr_static!("extension-terminals-pick-shell-search-shells-by-name-or-path")
                            .into(),
                    ),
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
                if self.trusted_peer_root(&peer).is_some() {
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
        if self.trusted_peer_root(&p).is_none() {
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
                    tip: i["tip"]
                        .as_str()
                        .unwrap_or(tr_static!(
                            "extension-terminals-provider-response-open-link"
                        ))
                        .into(),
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
            let allowed = self.trusted_peer_root(peer).is_some_and(|root| {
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
            LinkAction::Extension(p, handle) if self.trusted_peer_root(p).is_some() => {
                provider_send(
                    p,
                    json!({"kind":"terminalProvider","action":"activate","handle":handle}),
                )
            }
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
