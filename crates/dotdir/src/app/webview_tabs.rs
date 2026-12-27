use crate::{
    app::{DotDir, Tab, TabContent},
    extension_window::Peer,
    webview::{Interaction, Surface},
};
use gpui_kit::{Context, Window};
use serde_json::{Value, json};
use std::{cell::Cell, rc::Rc};

pub(crate) struct View {
    pub id: u64,
    pub location: crate::archive::Location,
    pub panel: Panel,
}

pub(crate) struct Panel {
    pub title: String,
    pub icon: Option<crate::prompts::Icon>,
    pub view_type: String,
    host: String,
    peer: Peer,
    pub surface: Option<Rc<Surface>>,
    owner: Option<String>,
    saved: Value,
    restore: Option<String>,
    requested: bool,
    pub(crate) failed: bool,
    state: Cell<Option<(bool, bool, usize)>>,
}

fn reply(peer: &Peer, host: &str, data: Value) {
    if let Some(endpoint) = peer.upgrade() {
        (endpoint.0)(json!({"kind":"webview","host":host,"data":data}));
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        if let Some(surface) = &self.surface {
            surface.hide()
        }
        reply(&self.peer, &self.host, json!({"event":"closed"}));
    }
}

impl Panel {
    pub fn pending(owner: String, title: String, view_type: String, saved: Value) -> Self {
        Self {
            owner: Some(owner),
            title,
            view_type,
            saved,
            restore: Some(crate::callback::token()),
            requested: false,
            failed: false,
            host: String::new(),
            peer: Peer::new(),
            surface: None,
            state: Cell::new(None),
            icon: None,
        }
    }
    pub fn saved(&self, path: crate::archive::SavedLocation) -> Option<crate::workspace::SavedTab> {
        Some(crate::workspace::SavedTab::Webview {
            path,
            owner: self.owner.clone()?,
            title: self.title.clone(),
            view_type: self.view_type.clone(),
            state: self.saved.clone(),
        })
    }
    pub fn restore_message(&self) -> String {
        if self.failed {
            crate::tr!(
                "webview-tabs-restore-message-could-not-restore-check-that",
                name = self.title.to_string(),
                provider = (self
                    .owner
                    .as_deref()
                    .unwrap_or(tr_static!("webview-tabs-restore-message-the-extension")))
                .to_string()
            )
        } else {
            crate::tr!(
                "webview-tabs-restore-message-restoring",
                name = self.title.to_string()
            )
        }
    }
    pub fn layout(&self, visible: bool, active: bool, pane: usize, obscured: bool) {
        let Some(surface) = &self.surface else { return };
        if !visible {
            surface.hide();
        } else if !obscured || surface.composed() {
            surface.resume(active && !obscured);
        }
        let state = (visible, active, pane);
        if self.state.replace(Some(state)) != Some(state) {
            reply(
                &self.peer,
                &self.host,
                json!({"event":"state","active":active,"visible":visible,"column":pane+1}),
            );
        }
    }
}

impl TabContent {
    pub(crate) fn webview(&self) -> Option<&Panel> {
        match self {
            Self::Webview(view) => Some(&view.panel),
            Self::Custom(view) => view.webview.as_deref(),
            _ => None,
        }
    }

    fn webview_mut(&mut self) -> Option<&mut Panel> {
        match self {
            Self::Webview(view) => Some(&mut view.panel),
            Self::Custom(view) => view.webview.as_deref_mut(),
            _ => None,
        }
    }
}

impl DotDir {
    pub(crate) fn retry_webview(&mut self, id: u64, cx: &mut Context<Self>) {
        for tab in self.panes.iter_mut().flat_map(|p| &mut p.tabs) {
            if tab.id() == id
                && let Some(panel) = tab.content.webview_mut()
                && panel.failed
            {
                panel.restore = Some(crate::callback::token());
                panel.failed = false;
                panel.requested = false;
                cx.notify();
                return;
            }
        }
    }
    pub(crate) fn poll_webview_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A custom editor can retain unsaved state. Keep its tab, but detach
        // the native page as soon as the owning extension host is gone.
        for tab in self.panes.iter_mut().flat_map(|pane| &mut pane.tabs) {
            if let TabContent::Custom(editor) = &mut tab.content
                && let Some(view) = editor.webview.as_mut()
                && view.peer.strong_count() == 0
                && let Some(surface) = view.surface.take()
            {
                surface.hide();
                view.failed = true;
                cx.notify();
            }
        }
        let mut pending = Vec::new();
        for (pane, p) in self.panes.iter().enumerate() {
            for (index, tab) in p.tabs.iter().enumerate() {
                if let Some(view) = tab.content.webview()
                    && !view.requested
                    && let (Some(token), Some(owner)) = (&view.restore, &view.owner)
                {
                    pending.push((pane,index,owner.clone(),json!({"restore":token,"extension":owner,"viewType":view.view_type,"title":view.title,"column":pane+1,"state":view.saved})));
                }
            }
        }
        if !pending.is_empty() {
            self.check_extension_workspace(cx)
        }
        for (pane, index, id, data) in pending {
            let trusted = self.vscode_host.trusted;
            let ext = self
                .vscode_extensions
                .iter()
                .find(|e| e.id == id && self.settings.vscode.enabled(&id) && e.available(trusted));
            let ok = match ext {
                Some(e) if e.provides_language() => {
                    self.vscode_host.callback_root().is_some_and(|root| {
                        self.language_servers
                            .restore_panel(e, root, trusted, &self.settings.vscode, data)
                            .is_ok()
                    })
                }
                Some(_) => self
                    .vscode_host
                    .restore_panel(&self.settings.vscode, &self.vscode_extensions, &id, data)
                    .is_ok(),
                None => false,
            };
            if let Some(view) = self.panes[pane].tabs[index].content.webview_mut() {
                view.failed = !ok;
                view.requested = true;
                cx.notify();
            }
        }
        let mut closed = Vec::new();
        let mut interaction = None;
        for (pane, panel) in self.panes.iter().enumerate() {
            for (index, tab) in panel.tabs.iter().enumerate() {
                if let Some(view) = tab.content.webview() {
                    let Some(surface) = &view.surface else {
                        continue;
                    };
                    if panel.active == index && self.pane_visible(pane) && !self.has_dialog() {
                        surface.apply_theme(self.palette);
                    }
                    if view.peer.strong_count() == 0
                        && matches!(tab.content, TabContent::Webview(_))
                    {
                        closed.push((pane, tab.id()));
                    }
                    if let Some(action) = surface.interaction.take()
                        && panel.active == index
                        && self.pane_visible(pane)
                        && !self.has_dialog()
                    {
                        interaction = Some((pane, action));
                    }
                }
            }
        }
        for (pane, id) in closed {
            self.close_tab(pane, id, window, cx);
        }
        if let Some((pane, action)) = interaction {
            if pane != self.active {
                self.focus_pane(pane, window, cx);
            }
            match action {
                Interaction::Activate => (),
                Interaction::Palette => self.run("palette", window, cx),
                Interaction::SwitchPanel => self.run("switch", window, cx),
            }
        }
        #[cfg(target_os = "linux")]
        if gtk::is_initialized_main_thread() {
            for _ in 0..32 {
                if !gtk::events_pending() {
                    break;
                }
                gtk::main_iteration_do(false);
            }
        }
    }

    pub(crate) fn webview_event(
        &mut self,
        peer: Peer,
        host: String,
        action: String,
        data: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if peer.strong_count() == 0 {
            return;
        }
        let position = self.panes.iter().enumerate().find_map(|(pane, panel)| {
            let index = panel.tabs.iter().position(|tab| {
                tab.content
                    .webview()
                    .is_some_and(|view| view.host == host && view.peer.ptr_eq(&peer))
            })?;
            Some((pane, index))
        });
        let restore = if action == "restoreFailed" {
            Some(host.as_str())
        } else {
            data["restore"].as_str()
        };
        let slot = restore.and_then(|key| {
            self.panes.iter().enumerate().find_map(|(p, pane)| {
                pane.tabs
                    .iter()
                    .position(|tab| {
                        tab.content
                            .webview()
                            .is_some_and(|v| v.restore.as_deref() == Some(key))
                    })
                    .map(|i| (p, i))
            })
        });
        if action == "restoreFailed" {
            if let Some((p, i)) = slot
                && let Some(v) = self.panes[p].tabs[i].content.webview_mut()
            {
                if let Some(surface) = v.surface.take() {
                    surface.hide()
                }
                v.peer = Peer::new();
                v.failed = true;
                cx.notify();
            }
            return;
        }
        if action == "open" {
            if restore.is_some() && position.is_none() && slot.is_none() {
                reply(&peer, &host, json!({"event":"closed"}));
                return;
            }
            let config = &data["config"];
            if config["host"].as_str() != Some(&host) {
                return;
            }
            #[cfg(target_os = "linux")]
            if !Surface::supports_window(window) {
                reply(&peer, &host, json!({"event":"fallback"}));
                return;
            }
            let target = peer.clone();
            let key = host.clone();
            let surface =
                match Surface::new(config, window, cx, move |event| reply(&target, &key, event)) {
                    Ok(surface) => Rc::new(surface),
                    Err(error) => {
                        reply(&peer, &host, json!({"event":"closed"}));
                        self.error(error, cx);
                        return;
                    }
                };
            let icon = serde_json::from_value(data["icon"].clone()).ok();
            if let Some((pane, index)) = position {
                if let Some(view) = self.panes[pane].tabs[index].content.webview_mut() {
                    if let Some(old) = view.surface.replace(surface) {
                        old.hide()
                    }
                    view.icon = icon;
                }
                cx.notify();
                return;
            }
            let panel = Panel {
                icon,
                view_type: data["viewType"].as_str().unwrap_or_default().into(),
                title: config["title"].as_str().unwrap_or("Webview").into(),
                host: host.clone(),
                peer,
                surface: Some(surface),
                owner: if data["serializable"] == true {
                    data["owner"].as_str().map(str::to_owned)
                } else {
                    None
                },
                saved: config["savedState"].clone(),
                restore: restore.map(str::to_owned),
                requested: true,
                failed: false,
                state: Cell::new(None),
            };
            if let Some((p, i)) = slot {
                if let Some(v) = self.panes[p].tabs[i].content.webview_mut()
                    && v.owner == panel.owner
                    && v.view_type == panel.view_type
                {
                    *v = panel;
                    self.persist(cx);
                    cx.notify()
                }
                return;
            }
            if let Some(handle) = data["customHandle"].as_u64() {
                for tab in self.panes.iter_mut().flat_map(|pane| &mut pane.tabs) {
                    if let TabContent::Custom(view) = &mut tab.content
                        && view.handle == handle
                        && view.peer.ptr_eq(&panel.peer)
                    {
                        view.webview = Some(Box::new(panel));
                        cx.notify();
                        return;
                    }
                }
                return;
            }
            let pane = match data["column"].as_i64() {
                Some(-2) => 1 - self.active,
                Some(1) => 0,
                Some(2) => 1,
                _ => self.active,
            };
            let view = View {
                id: self.id(),
                location: self.pane_location(self.active),
                panel,
            };
            self.panes[pane].insert_after_active(Tab::new(TabContent::Webview(Box::new(view))));
            self.set_tab(pane, self.panes[pane].active, window, cx);
            return;
        }
        let Some((pane, index)) = position else {
            return;
        };
        let tab = &mut self.panes[pane].tabs[index];
        let Some(view) = tab.content.webview_mut() else {
            return;
        };
        match action.as_str() {
            "serializer" => {
                view.owner = data["owner"]
                    .as_str()
                    .filter(|_| data["serializable"] == true)
                    .map(str::to_owned);
                view.saved = data["value"].clone();
                self.persist(cx);
            }
            "saveState" if view.owner.is_some() => {
                view.saved = data["value"].clone();
                self.persist(cx);
            }
            "icon" => {
                view.icon = serde_json::from_value(data["value"].clone()).ok();
                cx.notify();
            }
            "title" => {
                if let Some(title) = data["value"].as_str() {
                    view.title = title.into();
                    self.persist(cx);
                }
                cx.notify();
            }
            "reveal" => {
                if data["preserveFocus"] == true && self.active != pane {
                    self.panes[pane].active = index;
                    cx.notify();
                } else {
                    self.set_tab(pane, index, window, cx);
                }
            }
            "dispose" => {
                let id = tab.id();
                self.close_tab(pane, id, window, cx);
            }
            "post" | "html" => {
                if let Some(surface) = &view.surface
                    && let Err(error) = surface.update(&action, &data["value"])
                {
                    self.error(error, cx);
                }
            }
            _ => {}
        }
    }
}
