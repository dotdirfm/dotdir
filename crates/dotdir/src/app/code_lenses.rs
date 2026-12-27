use super::*;
use gpui_kit::component::tooltip::Tooltip;
use std::collections::BTreeMap;

#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct Lens {
    line: usize,
    title: String,
    tooltip: Option<String>,
    clickable: bool,
    index: usize,
    version: i32,
    generation: u64,
}

pub(super) struct View {
    rows: Vec<usize>,
    providers: Vec<(u64, i32, u64)>,
    actions: BTreeMap<u64, Vec<Lens>>,
    _tasks: Vec<Task<()>>,
}

impl DotDir {
    pub(super) fn update_lenses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut visible = Vec::new();
        for pane in 0..self.panes.len() {
            if !self.pane_visible(pane) {
                continue;
            }
            let p = &self.panes[pane];
            let TabContent::Document(id) = p.tabs[p.active].content else {
                continue;
            };
            let doc = &self.documents[&id];
            let buffers: Vec<_> = doc
                .services
                .buffers
                .iter()
                .filter(|b| b.providers.borrow().code_lens)
                .cloned()
                .collect();
            let Some(first) = buffers.first() else {
                continue;
            };
            if self.config_catalog.runtime_value(
                "editor.codeLens",
                &self.settings.vscode,
                Some(first.workspace_root()),
                Some(&first.language),
                doc.restricted_folder.is_none(),
            ) == Some(json!(false))
            {
                continue;
            }
            let editor = self.editor_for_pane(pane, id, window, cx).0;
            let rows = editor.read(cx).visible_buffer_rows();
            if rows.is_empty() {
                continue;
            }
            let key = editor.entity_id();
            visible.push(key);
            let providers: Vec<_> = buffers
                .iter()
                .map(|b| {
                    (
                        b.session(),
                        b.revision(),
                        b.providers.borrow().lens_generation,
                    )
                })
                .collect();
            let old = self
                .lens_views
                .get(&key)
                .filter(|v| v.providers == providers);
            if old.is_some_and(|v| v.rows == rows) {
                continue;
            }
            let mut actions = old.map(|v| v.actions.clone()).unwrap_or_default();
            for list in actions.values_mut() {
                list.retain(|a| rows.contains(&a.line));
            }
            let mut tasks = Vec::new();
            for (b, &(session, version, generation)) in buffers.into_iter().zip(&providers) {
                let params = json!({"textDocument":{"uri":b.uri()},"version":version,"generation":generation,"rows":rows});
                let log = self.extension_logs.source(b.extension_id(), "CodeLens");
                let requested = rows.clone();
                tasks.push(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(75))
                        .await;
                    let result: anyhow::Result<Vec<Lens>> = async {
                        Ok(serde_json::from_value(
                            b.request("dotdir/visibleLenses", params)?.recv().await??,
                        )?)
                    }
                    .await;
                    let list = result.unwrap_or_else(|e| {
                        log.error(&format!("{e:#}"));
                        vec![]
                    });
                    let _ = this.update(cx, |this, cx| {
                        if let Some(view) = this.lens_views.get_mut(&key)
                            && view.rows == requested
                            && view.providers.contains(&(session, version, generation))
                        {
                            view.actions.insert(session, list);
                            cx.notify();
                        }
                    });
                }));
            }
            self.lens_views.insert(
                key,
                View {
                    rows,
                    providers,
                    actions,
                    _tasks: tasks,
                },
            );
            cx.notify();
        }
        let count = self.lens_views.len();
        self.lens_views.retain(|k, _| visible.contains(k));
        if count != self.lens_views.len() {
            cx.notify();
        }
    }

    pub(crate) fn lens_overlay(
        &self,
        pane: usize,
        id: u64,
        editor: &Entity<EditorState>,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let view = self.lens_views.get(&editor.entity_id())?;
        let mut lines = BTreeMap::new();
        for (&session, items) in &view.actions {
            for lens in items {
                let action = lens.clone();
                let owner = cx.weak_entity();
                let hover = self.palette.selected;
                let mut label = div()
                    .id(SharedString::from(format!(
                        "code-lens-{pane}-{session}-{}",
                        lens.index
                    )))
                    .text_color(self.palette.muted)
                    .text_size(px(11.))
                    .whitespace_nowrap()
                    .px_1()
                    .child(lens.title.clone());
                if let Some(tip) = lens.tooltip.clone() {
                    label = label.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx));
                }
                if lens.clickable {
                    label = label
                        .occlude()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            let _ = owner.update(cx, |this, cx| {
                                let Some(doc) = this.documents.get(&id) else {
                                    return;
                                };
                                let Some(b) = doc.services.session(session) else {
                                    return;
                                };
                                if b.revision() != action.version
                                    || b.providers.borrow().lens_generation != action.generation
                                {
                                    return;
                                }
                                let editor = doc.input.read(cx);
                                let mut params = b.command_params(
                                    editor.text(),
                                    editor.cursor(),
                                    editor.cursor(),
                                );
                                params["command"] = json!("dotdir.runLens");
                                params["lens"] = json!(action);
                                let result = b.request("dotdir/executeCommand", params);
                                this.focus_pane(pane, w, cx);
                                let request = this.id();
                                this.finish_language_command(
                                    request,
                                    id,
                                    session,
                                    action.title.clone(),
                                    result,
                                    w,
                                    cx,
                                );
                            });
                        });
                }
                lines
                    .entry(lens.line)
                    .or_insert_with(Vec::new)
                    .push(label.into_any_element());
            }
        }
        Some(
            deferred(Overlay {
                editor: editor.clone(),
                lines,
            })
            .with_priority(gpui_kit::base::POPUP_PRIORITY - 1),
        )
    }
}

// Position after layout so scrolling and wrapping use the editor's own geometry.
// No synthetic text or extra rows enter the buffer, selection or undo history.
struct Overlay {
    editor: Entity<EditorState>,
    lines: BTreeMap<usize, Vec<AnyElement>>,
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
        for (line, labels) in std::mem::take(&mut self.lines) {
            let editor = self.editor.read(cx);
            if editor.row_bounds(line).is_none() || line >= editor.text().lines_len() {
                continue;
            }
            let end = editor.text().line_end_offset(line);
            let Some(rect) = editor.range_to_bounds(&(end..end)) else {
                continue;
            };
            let input = editor.input_bounds();
            let origin = point(
                rect.right() + editor.scroll_offset().x + px(12.),
                rect.top(),
            );
            let width = input.right() - origin.x - px(14.);
            if width <= px(0.)
                || origin.x < input.left()
                || origin.y < input.top()
                || rect.bottom() > input.bottom()
            {
                continue;
            }
            let mut row = div()
                .flex()
                .items_center()
                .overflow_hidden()
                .w(width)
                .h(rect.size.height)
                .children(labels)
                .into_any_element();
            row.prepaint_as_root(origin, size(width, rect.size.height).into(), w, cx);
            result.push(row);
        }
        result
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
