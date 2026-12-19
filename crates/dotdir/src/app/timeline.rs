use super::*;
mod local;
use crate::extension_window::Peer;
use gpui_kit::{
    component::menu::{ContextMenuExt, PopupMenuItem},
    prelude::FluentBuilder,
};
use serde_json::{Value, json};

#[derive(serde::Deserialize)]
pub(crate) struct Item {
    key: u64,
    label: String,
    timestamp: i64,
    description: Option<String>,
    tooltip: Option<String>,
    icon: Option<crate::prompts::Icon>,
    context: Option<String>,
    action: bool,
}
#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Page {
    pub view: u64,
    pub handle: u64,
    pub remove: bool,
    label: String,
    source: String,
    busy: bool,
    more: bool,
    error: Option<String>,
    items: Vec<Item>,
}
struct Host {
    peer: Peer,
    pages: std::collections::BTreeMap<u64, Page>,
}
pub(crate) struct History {
    id: u64,
    path: PathBuf,
    workspace: bool,
    hosts: Vec<Host>,
    local: local::Local,
}
fn send(peer: &Peer, message: Value) {
    if let Some(endpoint) = peer.upgrade() {
        (endpoint.0)(message)
    }
}
impl Drop for History {
    fn drop(&mut self) {
        for host in &self.hosts {
            send(
                &host.peer,
                json!({"kind":"timeline","action":"close","view":self.id}),
            )
        }
    }
}
impl History {
    #[cfg(test)]
    pub(super) fn has_snapshots(&self) -> bool {
        !self.local.loading && !self.local.rows.is_empty()
    }

    pub fn title(&self) -> String {
        if self.local.all {
            return tr_static!("history-browse").into();
        }
        crate::tr!(
            "timeline-title-history",
            scope = (if self.workspace {
                tr_static!("timeline-title-workspace")
            } else {
                tr_static!("timeline-title-file")
            })
            .to_string(),
            name = self.path.display().to_string()
        )
    }
    pub fn update(&mut self, peer: Peer, page: Page) {
        if page.view != self.id {
            return;
        }
        if let Some(host) = self.hosts.iter_mut().find(|h| h.peer.ptr_eq(&peer)) {
            if page.remove {
                host.pages.remove(&page.handle);
            } else if page.busy {
                host.pages.entry(page.handle).or_default().busy = true;
            } else {
                host.pages.insert(page.handle, page);
            }
        }
    }
    pub fn render(&self, app: &DotDir, w: &Window, cx: &Context<DotDir>) -> Div {
        let p = app.palette;
        let mut body = div().flex().flex_col().gap_1().flex_shrink_0();
        let mut rows = vec![];
        let mut more = vec![];
        let mut context = app.vscode_context(w, cx);
        for host in &self.hosts {
            for page in host.pages.values() {
                if page.busy {
                    body = body.child(crate::tr!(
                        "timeline-render-loading",
                        name = page.label.to_string()
                    ));
                }
                if let Some(error) = &page.error {
                    body = body.child(div().text_color(p.error).child(error.clone()));
                }
                if page.more && !page.busy {
                    more.push((host.peer.clone(), page.handle, page.label.clone()));
                }
                for item in &page.items {
                    rows.push((item, page, host.peer.clone()));
                }
            }
        }
        rows.sort_by_key(|(item, _, _)| std::cmp::Reverse(item.timestamp));
        body = self.local.render(body, app, cx);
        if rows.is_empty() && self.local.rows.is_empty() && !self.local.loading {
            body = body.child(tr_static!("timeline-render-no-history-entries-to-show"))
        }
        for (index, (item, page, peer)) in rows.into_iter().enumerate() {
            context.insert("timelineItem".into(), json!(item.context));
            context.insert("timeline".into(), json!(page.source));
            let actions = app.timeline_actions(&context);
            let time = chrono::DateTime::from_timestamp_millis(item.timestamp)
                .map(|t| {
                    t.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            let request = json!({"kind":"timeline","action":"run","view":self.id,"handle":page.handle,"key":item.key});
            let primary = peer.clone();
            let run = request.clone();
            let entity = cx.weak_entity();
            let row = div()
                .id(("history", index))
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .hover(move |s| s.bg(p.selected))
                .child(
                    item.icon
                        .as_ref()
                        .and_then(|icon| app.prompt_icon(icon))
                        .unwrap_or_else(|| prompt_ui::icon_label("$(history)").into_any_element()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(crate::ui::text(item.label.clone()))
                        .child(
                            crate::ui::text(item.description.clone().unwrap_or_default())
                                .text_color(p.muted),
                        ),
                )
                .child(
                    div()
                        .text_color(p.muted)
                        .child(page.label.clone())
                        .child(time),
                )
                .when_some(item.tooltip.clone(), |row, tip| {
                    row.tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                    })
                })
                .when(item.action, |row| {
                    row.cursor_pointer()
                        .on_click(cx.listener(move |this, _, w, cx| {
                            send(&primary, run.clone());
                            this.dismiss(w, cx)
                        }))
                })
                .context_menu(move |mut menu, _, _| {
                    for (label, command) in &actions {
                        let mut msg = request.clone();
                        msg["command"] = json!(command);
                        let peer = peer.clone();
                        let entity = entity.clone();
                        menu = menu.item(PopupMenuItem::new(label.clone()).on_click(
                            move |_, w, cx| {
                                send(&peer, msg.clone());
                                let _ = entity.update(cx, |this, cx| this.dismiss(w, cx));
                            },
                        ));
                    }
                    menu
                });
            body = body.child(row);
        }
        let view = self.id;
        for (i, (peer, handle, label)) in more.into_iter().enumerate() {
            body = body.child(app.button(
                ("timeline-more", i),
                crate::tr!("timeline-render-load-more", label = label.to_string()),
                move |_, _, _| {
                    send(
                        &peer,
                        json!({"kind":"timeline","action":"more","view":view,"handle":handle}),
                    )
                },
                cx,
            ));
        }
        body
    }
}
impl DotDir {
    pub(super) fn open_history(&mut self, workspace: bool, w: &mut Window, cx: &mut Context<Self>) {
        let path = if workspace {
            self.active_trust_folder()
        } else {
            let pane = &self.panes[self.active];
            match &pane.tabs[pane.active].content {
                TabContent::Directory(d) => d
                    .current()
                    .entries
                    .get(d.current().cursor)
                    .and_then(|e| e.path.local())
                    .map(Path::to_owned),
                other => other
                    .location(&self.documents)
                    .and_then(Location::local)
                    .map(Path::to_owned),
            }
        };
        let Some(path) = path else { return };
        let id = self.id();
        self.show_modal(
            Modal::Timeline(History {
                id,
                path,
                workspace,
                hosts: vec![],
                local: Default::default(),
            }),
            w,
            cx,
        );
        self.load_local_history(cx);
        self.sync_history();
    }
    pub(super) fn sync_history(&mut self) -> bool {
        let Some(Modal::Timeline(view)) = &mut self.modal else {
            return false;
        };
        if view.local.all {
            return false;
        }
        let count = view.hosts.len();
        let trusted = self.settings.trusts(&view.path);
        let peers: Vec<_> = self
            .command_router
            .editor_peers()
            .filter(|(_, c)| c.history_matches(&view.path, trusted))
            .map(|(p, _)| p.clone())
            .collect();
        view.hosts.retain(|h| {
            let keep = peers.iter().any(|p| p.ptr_eq(&h.peer)) && h.peer.strong_count() > 0;
            if !keep {
                send(
                    &h.peer,
                    json!({"kind":"timeline","action":"close","view":view.id}),
                )
            }
            keep
        });
        for peer in peers {
            if view.hosts.iter().any(|h| h.peer.ptr_eq(&peer)) {
                continue;
            }
            send(
                &peer,
                json!({"kind":"timeline","action":"open","view":view.id,"workspace":view.workspace,"uri":url::Url::from_file_path(&view.path).ok().map(String::from)}),
            );
            view.hosts.push(Host {
                peer,
                pages: Default::default(),
            });
        }
        count != view.hosts.len()
    }
}
