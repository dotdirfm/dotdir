use super::*;
use gpui_kit::component::tooltip::Tooltip;
use lsp_types::{
    InlayHintLabelPart, InlayHintLabelPartTooltip as PartTip, InlayHintTooltip as Tip,
};

fn part(h: &Hint, index: usize) -> Option<&InlayHintLabelPart> {
    let Label::LabelParts(parts) = &h.label else {
        return None;
    };
    parts.get(index)
}
fn tooltip(h: &Hint, index: usize) -> Option<String> {
    let p = part(h, index);
    p.and_then(|p| p.tooltip.as_ref())
        .map(|t| match t {
            PartTip::String(s) => s.clone(),
            PartTip::MarkupContent(m) => m.value.clone(),
        })
        .or_else(|| {
            h.tooltip.as_ref().map(|t| match t {
                Tip::String(s) => s.clone(),
                Tip::MarkupContent(m) => m.value.clone(),
            })
        })
        .or_else(|| p?.command.as_ref().map(|c| c.title.clone()))
}

#[derive(Clone)]
struct Target {
    pane: usize,
    id: u64,
    editor: Entity<EditorState>,
    item: Rc<Item>,
}
impl DotDir {
    fn interact_hint(
        &mut self,
        target: Target,
        action: Option<Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Target {
            pane,
            id,
            editor,
            item,
        } = &target;
        let (pane, id) = (*pane, *id);
        let Some(panel) = self.panes.get(pane) else {
            return;
        };
        if !matches!(panel.tabs.get(panel.active).map(|t|&t.content),Some(TabContent::Document(d)) if *d==id)
        {
            return;
        }
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        let Some(b) = doc.services.session(item.session) else {
            return;
        };
        let Some(view) = self.inlay_views.get(&editor.entity_id()) else {
            return;
        };
        use dotdir_editor_core::HintRevision;
        let issued = HintRevision {
            document: view.snapshot.version,
            editor: view.revision,
            buffer: item.revision,
            provider: item.generation,
        };
        let current = HintRevision {
            document: doc.version,
            editor: editor.read(cx).document_revision(),
            buffer: b.revision(),
            provider: b.providers.borrow().inlay_generation,
        };
        let attached = view.items.borrow().iter().any(|it| Rc::ptr_eq(it, item));
        if doc.restricted_folder.is_some() || !issued.accepts(current, attached) {
            return;
        }
        if item.loading.get() || item.resolve.replace(false) {
            if action.is_some() {
                item.pending.set(action);
            }
            if item.loading.get() {
                return;
            }
            let Ok(reply) = b.request("inlayHint/resolve", json!(&*item.hint.borrow())) else {
                return;
            };
            item.loading.set(true);
            cx.spawn_in(window, async move |this, cx| {
                let resolved = reply
                    .recv()
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .and_then(|v| serde_json::from_value::<Hint>(v).ok());
                let _ = this.update_in(cx, |this, window, cx| {
                    let item = &target.item;
                    item.loading.set(false);
                    let action = item.pending.take();
                    if let Some(h) = resolved {
                        // A resolver can fill in actions but cannot move the hit targets.
                        if display(&h, target.editor.read(cx).text()).is_none_or(
                            |(at, text, parts)| {
                                at != item.label.0 || text != item.label.1 || parts != item.parts
                            },
                        ) {
                            return;
                        }
                        item.hint.replace(h);
                        cx.notify();
                    }
                    if action.is_some() {
                        this.interact_hint(target, action, window, cx);
                    }
                });
            })
            .detach();
            return;
        }
        let Some(action) = action else { return };
        let hint = item.hint.borrow();
        let input = editor.read(cx);
        match action {
            Action::Apply => {
                if doc.readonly || doc.saving() || !self.settings.trusts(b.workspace_root()) {
                    return;
                }
                let Some(edits) = hint.text_edits.as_ref().filter(|e| !e.is_empty()) else {
                    return;
                };
                if let Some(batch) = extension_adapter::EditBatch::prepare(
                    input.text(),
                    edits.iter().cloned().map(Into::into).collect(),
                ) {
                    self.focus_pane(pane, window, cx);
                    editor.update(cx, |e, cx| batch.apply(e, window, cx));
                }
            }
            Action::Activate(i) => {
                let Some(part) = part(&hint, i) else {
                    return;
                };
                if let Some(cmd) = &part.command {
                    if doc.readonly || !self.settings.trusts(b.workspace_root()) {
                        return;
                    }
                    if b.standard_lsp() {
                        let params = json!({
                            "command":cmd.command,
                            "arguments":cmd.arguments.as_deref().unwrap_or_default()
                        });
                        if let Ok(reply) = b.request("workspace/executeCommand", params) {
                            cx.spawn(async move |_, _| {
                                let _ = reply.recv().await;
                            })
                            .detach();
                        }
                    } else {
                        let Some(key) = hint.data.as_ref().and_then(|v| v["dotdirHint"].as_u64())
                        else {
                            return;
                        };
                        let mut params =
                            b.command_params(input.text(), input.cursor(), input.cursor());
                        params["command"] = json!("dotdir.runHint");
                        params["hint"] = json!({"id":key,"part":i});
                        let result = b.request("dotdir/executeCommand", params);
                        self.focus_pane(pane, window, cx);
                        let request = self.id();
                        self.finish_language_command(
                            request,
                            id,
                            item.session,
                            cmd.title.clone(),
                            result,
                            window,
                            cx,
                        );
                    }
                } else if let Some(loc) = &part.location
                    && let Some(path) = b.source_location(&loc.uri)
                {
                    self.open_source_at(pane, path, Some(loc.range.start), window, cx);
                }
            }
        }
    }

    pub(crate) fn hint_overlay(
        &self,
        pane: usize,
        id: u64,
        editor: &Entity<EditorState>,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let view = self.inlay_views.get(&editor.entity_id())?;
        if view.items.borrow().is_empty() {
            return None;
        }
        Some(
            deferred(Overlay {
                editor: editor.clone(),
                pane,
                id,
                owner: cx.weak_entity(),
                items: view.items.clone(),
                hover: self.palette.selected,
            })
            .with_priority(gpui_kit::base::POPUP_PRIORITY - 1),
        )
    }
}

struct Overlay {
    editor: Entity<EditorState>,
    pane: usize,
    id: u64,
    owner: WeakEntity<DotDir>,
    items: Rc<RefCell<Vec<Rc<Item>>>>,
    hover: Hsla,
}
impl Element for Overlay {
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (w.request_layout(Style::default(), [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let mut result = vec![];
        let editor = self.editor.read(cx);
        let bounds = editor.input_bounds();
        let items = self.items.borrow();
        editor.visit_injected_text(|layer, index, origin, height, line| {
            if layer != InjectionOwner::Hint {
                return;
            }
            let Some(item) = items.get(index) else {
                return;
            };
            if line.text != item.label.1 {
                return;
            }
            let hint = item.hint.borrow();
            for (i, r) in item.parts.iter().enumerate() {
                let left = (origin.x + line.x_for_index(r.start)).max(bounds.left());
                let right = (origin.x + line.x_for_index(r.end)).min(bounds.right());
                let top = origin.y.max(bounds.top());
                let bottom = (origin.y + height).min(bounds.bottom());
                if right <= left || bottom <= top {
                    continue;
                }
                let size = size(right - left, bottom - top);
                let target = Target {
                    pane: self.pane,
                    id: self.id,
                    editor: self.editor.clone(),
                    item: item.clone(),
                };
                let owner = self.owner.clone();
                let hover = self.hover;
                let lazy = item.resolve.get() || item.loading.get();
                let link =
                    part(&hint, i).is_some_and(|p| p.location.is_some() || p.command.is_some());
                let edit = hint.text_edits.as_ref().is_some_and(|e| !e.is_empty());
                let tip = tooltip(&hint, i);
                if !lazy && !link && !edit && tip.is_none() {
                    continue;
                }
                let mut hit = div()
                    .id(SharedString::from(format!(
                        "hint-{}-{}-{index}-{i}",
                        self.pane, self.id
                    )))
                    .w(size.width)
                    .h(size.height);
                if let Some(tip) = tip {
                    hit = hit.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx));
                }
                if lazy {
                    let t = target.clone();
                    let app = owner.clone();
                    hit = hit.on_hover(move |over, w, cx| {
                        if *over {
                            let _ = app
                                .update(cx, |this, cx| this.interact_hint(t.clone(), None, w, cx));
                        }
                    });
                }
                if link || edit || lazy {
                    hit = hit
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover.opacity(0.35)))
                        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                            let modifier = if cfg!(target_os = "macos") {
                                e.modifiers.platform
                            } else {
                                e.modifiers.control
                            };
                            let action = if modifier && (link || lazy) {
                                Action::Activate(i)
                            } else if e.click_count == 2 && (edit || lazy) {
                                Action::Apply
                            } else {
                                return;
                            };
                            cx.stop_propagation();
                            let _ = owner.update(cx, |this, cx| {
                                this.interact_hint(target.clone(), Some(action), w, cx)
                            });
                        });
                }
                result.push((point(left, top), size, hit.into_any_element()));
            }
        });
        result
            .into_iter()
            .map(|(origin, size, mut hit)| {
                hit.prepaint_as_root(origin, size.into(), w, cx);
                hit
            })
            .collect()
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        rows: &mut Vec<AnyElement>,
        w: &mut Window,
        cx: &mut App,
    ) {
        for row in rows {
            row.paint(w, cx)
        }
    }
}

#[cfg(test)]
#[core::prelude::v1::test]
fn part_metadata_survives_round_trip_and_tooltips_fall_back() {
    let hint:Hint=serde_json::from_value(json!({
      "position":{"line":0,"character":1},
      "label":[{"value":"type","tooltip":{"kind":"markdown","value":"detail"},
       "command":{"title":"Inspect","command":"inspect","arguments":[{"key":1}]}},
       {"value":"name","location":{"uri":"file:///type.rs","range":{"start":{"line":1,"character":0},"end":{"line":2,"character":0}}}}],
      "tooltip":"fallback","data":{"provider":"opaque"}
    })).unwrap();
    assert_eq!(tooltip(&hint, 0).as_deref(), Some("detail"));
    assert_eq!(tooltip(&hint, 1).as_deref(), Some("fallback"));
    let wire = json!(hint);
    assert_eq!(wire["label"][0]["command"]["arguments"][0]["key"], 1);
    assert_eq!(wire["label"][1]["location"]["uri"], "file:///type.rs");
    assert_eq!(wire["data"]["provider"], "opaque");
}
