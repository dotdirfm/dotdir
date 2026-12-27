// Render from the editor's live selection so lazy completion/resolve responses
// update documentation without rebuilding the list or resetting its selection.
use crate::{app::DotDir, markdown_view::extension_markdown, theme::Palette};
use gpui_kit::{component::input::EditorState, prelude::FluentBuilder as _, *};
use lsp_types::{CompletionItem, Documentation, MarkupKind};

const ROW: f32 = 27.;
const GAP: f32 = 5.;

impl DotDir {
    pub(crate) fn render_completions(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        let editor = self.documents.get(&self.active_document()?)?.input.clone();
        let state = editor.read(cx);
        if state.snippet_choices().is_none() {
            state.custom_completion_menu()?;
        }
        if !state.focus_handle(cx).is_focused(window) {
            return None;
        }
        let palette = self.palette;
        // Deferred prepaint sees the current caret after scrolling and wrapping.
        Some(
            deferred(
                canvas(
                    move |_, window, cx| layout(&editor, palette, window, cx),
                    |_, elements, window, cx| {
                        for mut element in elements {
                            element.paint(window, cx);
                        }
                    },
                )
                .absolute()
                .size_0(),
            )
            .with_priority(base::POPUP_PRIORITY)
            .into_any_element(),
        )
    }
}

fn surface(p: Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .bg(p.dropdown_bg)
        .text_color(p.fg)
        .text_sm()
        .border_1()
        .border_color(p.border)
        .rounded_md()
        .shadow_md()
        .overflow_hidden()
}

fn content(
    key: SharedString,
    item: &CompletionItem,
    p: Palette,
    width: Pixels,
    height: Pixels,
) -> Option<AnyElement> {
    let detail = item
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut markdown = false;
    let docs = match item.documentation.as_ref() {
        Some(Documentation::MarkupContent(m)) => {
            markdown = m.kind == MarkupKind::Markdown;
            m.value.trim()
        }
        Some(Documentation::String(s)) => s.trim(),
        None => "",
    };
    if detail.is_none() && docs.is_empty() {
        return None;
    }
    let body = surface(p)
        .w(width)
        .max_h(height)
        .id(key)
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation()
        })
        .child(
            div()
                .id("completion-info-scroll")
                .min_h_0()
                .overflow_y_scroll()
                .p_2()
                .when_some(detail, |el, s| {
                    el.child(div().font_family("Menlo").child(s.to_owned()))
                })
                .when(!docs.is_empty() && Some(docs) != detail, |el| {
                    el.child(
                        div()
                            .when(detail.is_some(), |d| {
                                d.mt_2().pt_2().border_t_1().border_color(p.border)
                            })
                            .map(|d| {
                                if markdown {
                                    d.child(extension_markdown(
                                        "completion-markdown",
                                        docs.to_owned(),
                                    ))
                                } else {
                                    d.child(docs.to_owned())
                                }
                            }),
                    )
                }),
        );
    Some(body.into_any_element())
}

fn layout(
    editor: &Entity<EditorState>,
    p: Palette,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let state = editor.read(cx);
    if let Some(choices) = state
        .snippet_choices()
        .filter(|_| state.custom_completion_menu().is_none())
    {
        let Some(g) = state.prepaint_caret_geometry() else {
            return vec![];
        };
        let caret = g.cursor_bounds();
        let viewport = window.viewport_size();
        let mut list = surface(p)
            .id("snippet-options")
            .max_h(viewport.height * 0.4)
            .overflow_y_scroll()
            .children(choices.iter().enumerate().map(|(i, v)| {
                let editor = editor.clone();
                let value = v.clone();
                div()
                    .id(("choice", i))
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .hover(|s| s.bg(p.border))
                    .child(v.clone())
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        editor.update(cx, |s, cx| s.choose_snippet(value.clone(), window, cx));
                    })
            }))
            .into_any_element();
        let size = list.layout_as_root(viewport.map(AvailableSpace::Definite), window, cx);
        list.prepaint_at(
            point(
                caret.left().min(viewport.width - size.width).max(px(0.)),
                (caret.bottom() + g.scroll_offset().y).min(viewport.height - size.height),
            ),
            window,
            cx,
        );
        return vec![list];
    }
    let Some((menu, selected)) = state.custom_completion_menu() else {
        return vec![];
    };
    let Some(g) = state.prepaint_caret_geometry() else {
        return vec![];
    };
    let caret = g.cursor_bounds();
    let y = caret.top() + g.scroll_offset().y;
    let viewport = window.viewport_size();
    let gap = px(GAP);
    let width = (viewport.width - gap * 2.).max(px(1.));
    let narrow = width < px(460.);
    let list_width = if narrow {
        width.min(px(320.))
    } else {
        (width * 0.45).min(px(320.))
    };
    let mut x = (caret.left() - gap)
        .max(gap)
        .min(viewport.width - gap - list_width);
    // Near the middle of a small window, shift the list just enough to
    // leave room for the hint. Keep that position even while docs resolve.
    let needed = px(210.) + gap;
    if width >= list_width + needed && x - gap < needed && width + gap - x - list_width < needed {
        x = if x + list_width / 2. > viewport.width / 2. {
            gap + needed
        } else {
            width + gap - list_width - needed
        };
    }
    let below = y + g.line_height() + gap;
    let above = y - gap;
    let room = (viewport.height - below).max(above);
    let count = menu.items.len();
    let rows = (((f32::from(room) - 10.) / ROW).floor() as usize)
        .clamp(1, 9)
        .min(count);
    let first = selected.saturating_sub(rows - 1);
    let revision = menu.revision();
    let mut list = surface(p)
        .w(list_width)
        .p_1()
        .id("completion-list")
        .occlude();
    let target = editor.clone();
    list = list.on_scroll(move |e, w, cx| {
        let delta = f32::from(e.delta.pixel_delta(px(ROW)).y);
        if delta != 0. {
            target.update(cx, |state, cx| {
                if let Some((m, i)) = state.custom_completion_menu() {
                    let step = (delta.abs() / ROW).round().max(1.) as usize;
                    let next = if delta > 0. {
                        i.saturating_sub(step)
                    } else {
                        i.saturating_add(step).min(m.items.len() - 1)
                    };
                    state.select_completion(next, w, cx);
                }
            });
        }
        cx.stop_propagation();
    });
    for index in first..first + rows {
        let item = &menu.items[index];
        let highlights = base::input::highlight_characters(&menu.query, item)
            .into_iter()
            .map(|range| {
                (
                    range,
                    HighlightStyle {
                        color: Some(p.accent),
                        ..Default::default()
                    },
                )
            });
        let label = crate::lsp::labels::completion(item, &menu.query, p.accent, cx)
            .unwrap_or_else(|| StyledText::new(item.label.clone()).with_highlights(highlights));
        let target = editor.clone();
        list = list.child(
            div()
                .id(("completion", index))
                .flex()
                .items_center()
                .h(px(ROW))
                .px_2()
                .gap_2()
                .rounded_sm()
                .cursor_pointer()
                .when(index == selected, |d| {
                    d.bg(p.selected).text_color(p.selected_fg.unwrap_or(p.fg))
                })
                .hover(|d| d.bg(p.selected))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .when_some(
                    item.label_details
                        .as_ref()
                        .and_then(|v| v.description.clone()),
                    |d, s| {
                        d.child(
                            div()
                                .max_w(list_width * 0.4)
                                .truncate()
                                .text_color(p.secondary)
                                .child(s),
                        )
                    },
                )
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    w.prevent_default();
                    cx.stop_propagation();
                    target.update(cx, |s, cx| {
                        if s.custom_completion_menu()
                            .is_some_and(|(m, _)| m.revision() == revision)
                        {
                            s.accept_completion(index, w, cx)
                        }
                    });
                }),
        );
    }
    let left = x - gap * 2.;
    let right = viewport.width - x - list_width - gap * 2.;
    let use_left = right < px(300.) && left > right;
    let available = if use_left { left } else { right };
    let stacked = available < px(210.);
    let doc_width = if stacked {
        list_width
    } else {
        available.min(px(410.))
    };
    let item = menu.items[selected].clone();
    let space = viewport.map(AvailableSpace::Definite);
    let mut list = list.into_any_element();
    let size = list.layout_as_root(space, window, cx);
    let top = if below + size.height > viewport.height && above > viewport.height - below {
        above - size.height
    } else {
        below
    };
    let top = top.max(gap);
    list.prepaint_at(point(x, top), window, cx);
    let mut result = vec![list];
    let max_height = if stacked {
        (top.max(viewport.height - top - size.height) - gap * 2.)
            .min(viewport.height * 0.3)
            .max(px(1.))
    } else {
        viewport.height * 0.47
    };
    let key = format!(
        "completion-info-{}-{revision}-{selected}",
        editor.entity_id()
    )
    .into();
    if let Some(mut docs) = content(key, &item, p, doc_width, max_height) {
        let size_doc = docs.layout_as_root(space, window, cx);
        let (dx, dy) = if stacked {
            let bottom = top + size.height + gap;
            (
                x,
                if bottom + size_doc.height <= viewport.height {
                    bottom
                } else {
                    top - size_doc.height - gap
                },
            )
        } else {
            (
                if use_left {
                    x - gap - doc_width
                } else {
                    x + list_width + gap
                },
                top + px(ROW * (selected - first) as f32),
            )
        };
        docs.prepaint_at(
            point(dx, dy.min(viewport.height - gap - size_doc.height).max(gap)),
            window,
            cx,
        );
        result.push(docs);
    }
    result
}
