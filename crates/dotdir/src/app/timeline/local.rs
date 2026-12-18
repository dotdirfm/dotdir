use super::*;
use crate::encoding::Codec;
use crate::local_history::{Entry, Store};
use compare_files::Input;

#[derive(Default)]
pub(super) struct Local {
    pub all: bool,
    pub rows: Vec<Entry>,
    selected: usize,
    pub(super) loading: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Preview,
    Compare,
    Restore,
}

fn stamp(entry: &Entry) -> String {
    chrono::DateTime::from_timestamp_millis(entry.time)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

impl Local {
    pub fn render(&self, mut body: Div, app: &DotDir, cx: &Context<DotDir>) -> Div {
        if self.loading {
            return body.child(tr_static!("history-loading"));
        }
        if self.rows.is_empty() {
            return body;
        }
        let first = self.selected / 6 * 6;
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(tr_static!("history-local"))
                .child(format!("{} / {}", self.selected + 1, self.rows.len()))
                .child(app.button(
                    "history-prev",
                    "↑",
                    |app, w, cx| {
                        app.history_key("up", w, cx);
                    },
                    cx,
                ))
                .child(app.button(
                    "history-next",
                    "↓",
                    |app, w, cx| {
                        app.history_key("down", w, cx);
                    },
                    cx,
                )),
        );
        for (i, entry) in self.rows.iter().enumerate().skip(first).take(6) {
            let label = if self.all {
                format!("{}   {}", stamp(entry), entry.path.display())
            } else {
                stamp(entry)
            };
            body = body.child(
                app.button(
                    ("snapshot", i),
                    label,
                    move |app, _, cx| {
                        if let Some(Modal::Timeline(h)) = &mut app.modal {
                            h.local.selected = i;
                            cx.notify();
                        }
                    },
                    cx,
                )
                .when(i == self.selected, |d| {
                    d.bg(app.palette.selected).border_color(app.palette.accent)
                }),
            );
        }
        let mut buttons = div().flex().flex_wrap().gap_1();
        for (key, label, action) in [
            (
                "preview-history",
                tr_static!("history-preview"),
                Action::Preview,
            ),
            (
                "compare-history",
                tr_static!("compare-title"),
                Action::Compare,
            ),
            (
                "restore-history",
                tr_static!("history-restore"),
                Action::Restore,
            ),
        ] {
            buttons = buttons.child(app.button(
                key,
                label,
                move |app, w, cx| app.open_snapshot(action, w, cx),
                cx,
            ));
        }
        body.child(buttons)
    }
}

impl DotDir {
    pub(crate) fn history_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Modal::Timeline(view)) = &mut self.modal else {
            return false;
        };
        let local = &mut view.local;
        if local.rows.is_empty() {
            return false;
        }
        let max = local.rows.len() - 1;
        match key {
            "up" => local.selected = local.selected.saturating_sub(1),
            "down" => local.selected = (local.selected + 1).min(max),
            "pageup" => local.selected = local.selected.saturating_sub(6),
            "pagedown" => local.selected = (local.selected + 6).min(max),
            "f3" | "enter" => self.open_snapshot(Action::Preview, w, cx),
            "c" => self.open_snapshot(Action::Compare, w, cx),
            "r" => self.open_snapshot(Action::Restore, w, cx),
            _ => return false,
        }
        cx.notify();
        true
    }
    pub(in crate::app) fn local_history_command(
        &mut self,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match id {
            "history-browse" => {
                let id = self.id();
                self.show_modal(
                    Modal::Timeline(History {
                        id,
                        path: self.cwd(self.active),
                        workspace: false,
                        hosts: vec![],
                        local: Local {
                            all: true,
                            ..Default::default()
                        },
                    }),
                    w,
                    cx,
                );
                self.load_local_history(cx);
            }
            "history-disable" => {
                if let Err(e) = self.update_shared_settings(|s| s.local_history = false, cx) {
                    self.error(e, cx);
                }
            }
            _ => {
                let clear = id == "history-clear";
                let title = if clear {
                    tr_static!("history-clear")
                } else {
                    tr_static!("history-enable")
                };
                let detail = if clear {
                    tr_static!("history-clear-detail")
                } else {
                    tr_static!("history-enable-detail")
                };
                let answer = w.prompt(
                    PromptLevel::Warning,
                    title,
                    Some(detail),
                    &[
                        PromptButton::cancel(crate::tr!("dialogs-render-modal-cancel")),
                        PromptButton::new(title),
                    ],
                    cx,
                );
                let store = Store::new(&self.settings_path);
                cx.spawn_in(w, async move |this, cx| {
                    if !matches!(answer.await, Ok(1)) {
                        return;
                    }
                    let result = if clear {
                        cx.background_executor()
                            .spawn(async move { store.clear() })
                            .await
                    } else {
                        Ok(())
                    };
                    let _ = this.update_in(cx, |app, _, cx| {
                        let result = if clear {
                            result
                        } else {
                            app.update_shared_settings(|s| s.local_history = true, cx)
                        };
                        if let Err(err) = result {
                            app.error(err, cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }
    pub(super) fn load_local_history(&mut self, cx: &mut Context<Self>) {
        let Some(Modal::Timeline(view)) = &mut self.modal else {
            return;
        };
        if view.workspace {
            return;
        }
        let id = view.id;
        let path = (!view.local.all).then(|| view.path.clone());
        view.local.loading = true;
        let store = Store::new(&self.settings_path);
        let task = cx
            .background_executor()
            .spawn(async move { store.list(path.as_deref()) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(Modal::Timeline(view)) = &mut app.modal
                    && view.id == id
                {
                    view.local.loading = false;
                    match result {
                        Ok(rows) => view.local.rows = rows,
                        Err(err) => app.error(err, cx),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn open_snapshot(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Timeline(view)) = &self.modal else {
            return;
        };
        let id = view.id;
        let Some(entry) = view.local.rows.get(view.local.selected).cloned() else {
            return;
        };
        let store = Store::new(&self.settings_path);
        let task = cx
            .background_executor()
            .spawn(async move { (store.read(&entry), entry) });
        cx.spawn_in(w,async move|this,cx|{
            let (result,entry)=task.await;
            let _=this.update_in(cx,|app,w,cx|{
                if !matches!(&app.modal,Some(Modal::Timeline(h)) if h.id==id && h.local.rows.get(h.local.selected).is_some_and(|r|r.id==entry.id)){return}
                let text=match result{Ok(text)=>text,Err(err)=>return app.error(err,cx)};
                app.show_snapshot(action,entry,text,w,cx);
            });
        }).detach();
    }
    fn show_snapshot(
        &mut self,
        action: Action,
        entry: Entry,
        text: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.modal = None;
        if matches!(action, Action::Compare) {
            let current = self
                .active_document()
                .filter(|id| self.documents[id].path.local() == Some(entry.path.as_path()))
                .or_else(|| {
                    self.documents
                        .iter()
                        .find(|(_, d)| !d.readonly && d.path.local() == Some(entry.path.as_path()))
                        .map(|(id, _)| *id)
                })
                .and_then(|id| self.buffer_input(id, cx))
                .unwrap_or_else(|| Input::Disk(entry.path.clone(), Codec::default()));
            let label = format!("{} · {}", entry.path.display(), stamp(&entry));
            self.open_comparison([Input::Text(label, text.into()), current], w, cx);
            return;
        }
        let readonly = matches!(action, Action::Preview);
        let name = entry
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("snapshot.txt");
        let token = self.id();
        let path = ProviderPath::root("untitled")
            .checked_child(&token.to_string())
            .and_then(|p| p.checked_child(&format!("{}-{name}", entry.id)));
        let path = match path {
            Ok(path) => path,
            Err(err) => return self.error(err, cx),
        };
        let doc = self.create_text_document(
            Codec::default(),
            Location::Provider(path),
            text,
            ContentHash::new(b""),
            None,
            None,
            readonly,
            false,
            None,
            w,
            cx,
        );
        if !readonly {
            let d = self.documents.get_mut(&doc).unwrap();
            d.untitled = Some((format!("untitled:history-{token}"), "plaintext".into()));
            d.invalidate_saved_version();
            d.edited = true;
        }
        self.install_content(
            self.active,
            TabContent::Document(doc),
            FileTab::Permanent,
            w,
            cx,
        );
        cx.notify();
    }
}
