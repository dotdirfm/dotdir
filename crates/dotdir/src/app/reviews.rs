use super::*;
use crate::extension_window::Peer;
use gpui_kit::component::input::Input;
use serde_json::{Value, json};

#[derive(serde::Deserialize)]
pub(crate) struct Thread {
    owner: String,
    controller: String,
    label: String,
    uri: String,
    range: Option<lsp_types::Range>,
    context: Option<String>,
    reply: bool,
    resolved: bool,
    expanded: bool,
    comments: Vec<Comment>,
}
#[derive(serde::Deserialize)]
struct Comment {
    author: String,
    body: String,
    markdown: bool,
    context: Option<String>,
}
pub(super) struct Review {
    peer: Peer,
    handle: u64,
    thread: Thread,
    input: Entity<InputState>,
}
impl Review {
    pub fn focused(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }
    pub fn live(&self) -> bool {
        self.peer.strong_count() > 0
    }
    fn send(&self, mut event: Value) {
        if let Some(endpoint) = self.peer.upgrade() {
            event["kind"] = json!("review");
            event["handle"] = json!(self.handle);
            (endpoint.0)(event)
        }
    }
}
impl DotDir {
    pub(super) fn review_update(
        &mut self,
        peer: Peer,
        handle: u64,
        value: Option<Thread>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let slot = self
            .reviews
            .iter()
            .position(|r| r.peer.ptr_eq(&peer) && r.handle == handle);
        match (slot, value) {
            (Some(i), Some(thread)) => self.reviews[i].thread = thread,
            (Some(i), None) => {
                self.reviews.remove(i);
            }
            (None, Some(thread)) => {
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr_static!("reviews-review-update-reply"))
                });
                self.reviews.push(Review {
                    peer,
                    handle,
                    thread,
                    input,
                })
            }
            _ => {}
        }
        cx.notify()
    }
    pub(super) fn review_sent(
        &mut self,
        peer: Peer,
        handle: u64,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(r) = self
            .reviews
            .iter()
            .find(|r| r.peer.ptr_eq(&peer) && r.handle == handle)
            && r.input.read(cx).value().as_str() == text
        {
            r.input.update(cx, |s, cx| s.set_value("", window, cx))
        }
    }
    pub(crate) fn review_panel(
        &self,
        id: u64,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let doc = self.documents.get(&id)?;
        let uri = doc.extension_uri()?;
        let mut rows = div()
            .id(("reviews", id))
            .max_h(px(280.))
            .overflow_y_scroll()
            .flex_shrink_0();
        let mut any = false;
        for r in self
            .reviews
            .iter()
            .filter(|r| r.live() && r.thread.uri == uri)
        {
            any = true;
            let t = &r.thread;
            let key = r.input.entity_id();
            let mut values = self.document_context(Some(doc), doc.path.local(), window, cx);
            values.insert("commentController".into(), json!(t.controller));
            values.insert("commentThread".into(), json!(t.context));
            values.insert(
                "commentThreadState".into(),
                json!(if t.resolved { "resolved" } else { "unresolved" }),
            );
            let expanded = t.expanded;
            let mut header = div()
                .flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(self.button(
                    SharedString::from(format!("expand-{key:?}")),
                    format!(
                        "{} {} · {}",
                        if expanded { "−" } else { "+" },
                        t.label,
                        if t.resolved {
                            tr_static!("reviews-review-panel-resolved")
                        } else {
                            tr_static!("reviews-review-panel-unresolved")
                        }
                    ),
                    move |this, _, _| {
                        if let Some(r) = this.reviews.iter().find(|r| r.input.entity_id() == key) {
                            r.send(json!({"expand":!expanded}))
                        }
                    },
                    cx,
                ));
            if let Some(range) = t.range {
                let a = range.start;
                let b = range.end;
                header = header.child(self.button(
                    SharedString::from(format!("range-{key:?}")),
                    format!(
                        "{}:{}–{}:{}",
                        a.line + 1,
                        a.character + 1,
                        b.line + 1,
                        b.character + 1
                    ),
                    move |this, w, cx| this.reveal_source_position(id, a, w, cx),
                    cx,
                ));
            }
            let actions = |menu: &str,
                           values: &serde_json::Map<String, Value>,
                           index: Option<usize>,
                           reply: bool| {
                self.comment_actions(&t.owner, menu, values)
                    .into_iter()
                    .map(|(title, command)| {
                        self.button(
                            SharedString::from(format!("{key:?}-{menu}-{index:?}-{command}")),
                            title,
                            move |this, _, cx| {
                                if let Some(r) =
                                    this.reviews.iter().find(|r| r.input.entity_id() == key)
                                {
                                    let mut event = json!({"command":command});
                                    if let Some(i) = index {
                                        event["index"] = json!(i)
                                    }
                                    if reply {
                                        let text = r.input.read(cx).value();
                                        if text.trim().is_empty() {
                                            return;
                                        }
                                        event["text"] = json!(text.to_string())
                                    }
                                    r.send(event)
                                }
                            },
                            cx,
                        )
                    })
                    .collect::<Vec<_>>()
            };
            header = header.children(actions(
                "comments/commentThread/title",
                &values,
                None,
                false,
            ));
            let mut card = div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .flex_shrink_0()
                .child(header);
            if expanded {
                for (i, c) in t.comments.iter().enumerate() {
                    let mut context = values.clone();
                    context.insert("comment".into(), json!(c.context));
                    card = card.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(c.author.clone()),
                            )
                            .children(actions("comments/comment/title", &context, Some(i), false))
                            .children(actions(
                                "comments/comment/context",
                                &context,
                                Some(i),
                                false,
                            )),
                    );
                    if c.markdown {
                        card = card.child(crate::markdown_view::extension_markdown(
                            SharedString::from(format!("review-{key:?}-{i}")),
                            c.body.clone(),
                        ))
                    } else {
                        card = card.child(c.body.clone())
                    }
                }
                let buttons = actions("comments/commentThread/context", &values, None, t.reply);
                if t.reply && !buttons.is_empty() {
                    card = card.child(Input::new(&r.input))
                }
                card = card.child(div().flex().gap_2().flex_wrap().children(buttons));
            }
            rows = rows.child(card);
        }
        any.then(|| rows.into_any_element())
    }
}
