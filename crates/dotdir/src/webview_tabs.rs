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
    pub surface: Rc<Surface>,
    state: Cell<Option<(bool, bool, usize)>>,
}

fn reply(peer: &Peer, host: &str, data: Value) {
    if let Some(endpoint) = peer.upgrade() {
        (endpoint.0)(json!({"kind":"webview","host":host,"data":data}));
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.surface.hide();
        reply(&self.peer, &self.host, json!({"event":"closed"}));
    }
}

impl Panel {
    pub fn layout(&self, visible: bool, active: bool, pane: usize, obscured: bool) {
        if !visible {
            self.surface.hide();
        } else if !obscured || self.surface.composed() {
            self.surface.resume(active && !obscured);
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
    pub(crate) fn poll_webview_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut closed = Vec::new();
        let mut interaction = None;
        for (pane, panel) in self.panes.iter().enumerate() {
            for (index, tab) in panel.tabs.iter().enumerate() {
                if let Some(view) = tab.content.webview() {
                    if panel.active == index && self.panels_visible && !self.has_dialog() {
                        view.surface.apply_theme(self.palette);
                    }
                    if view.peer.strong_count() == 0
                        && matches!(tab.content, TabContent::Webview(_))
                    {
                        closed.push((pane, tab.id()));
                    }
                    if let Some(action) = view.surface.interaction.take()
                        && panel.active == index
                        && self.panels_visible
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
        let position = self.panes.iter().enumerate().find_map(|(pane, panel)| {
            let index = panel.tabs.iter().position(|tab| {
                tab.content
                    .webview()
                    .is_some_and(|view| view.host == host && view.peer.ptr_eq(&peer))
            })?;
            Some((pane, index))
        });
        if action == "open" {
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
                    view.surface.hide();
                    view.surface = surface;
                    view.icon = icon;
                }
                cx.notify();
                return;
            }
            let panel = Panel {
                icon,
                view_type: data["viewType"].as_str().unwrap_or_default().into(),
                title: config["title"].as_str().unwrap_or("Webview").into(),
                host,
                peer,
                surface,
                state: Cell::new(None),
            };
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
            let pane = if data["column"].as_i64() == Some(-2) {
                1 - self.active
            } else {
                self.active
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
            "icon" => {
                view.icon = serde_json::from_value(data["value"].clone()).ok();
                cx.notify();
            }
            "title" => {
                if let Some(title) = data["value"].as_str() {
                    view.title = title.into();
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
                if let Err(error) = view.surface.update(&action, &data["value"]) {
                    self.error(error, cx);
                }
            }
            _ => {}
        }
    }
}
