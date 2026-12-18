use super::*;
use gpui_kit::base::input::InjectionOwner;
use gpui_kit::component::input::Rope;
use lsp_types::Position;
use lsp_types::{InlayHint as Hint, InlayHintLabel as Label};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};
mod interactions;

#[derive(Clone, Copy)]
enum Action {
    Activate(usize),
    Apply,
}

struct Item {
    session: u64,
    revision: i32,
    generation: u64,
    hint: RefCell<Hint>,
    resolve: Cell<bool>,
    loading: Cell<bool>,
    pending: Cell<Option<Action>>,
    label: (usize, SharedString),
    parts: Vec<Range<usize>>,
}

fn display(h: &Hint, text: &Rope) -> Option<(usize, SharedString, Vec<Range<usize>>)> {
    let at = extension_adapter::offset_at(text, h.position)?;
    let mut label = String::new();
    if h.padding_left == Some(true) {
        label.push(' ');
    }
    let mut parts = Vec::new();
    let mut append = |s: &str| {
        let start = label.len();
        label.push_str(s);
        parts.push(start..label.len());
    };
    match &h.label {
        Label::String(s) => append(s),
        Label::LabelParts(items) => {
            for part in items {
                append(&part.value);
            }
        }
    }
    if parts.iter().all(Range::is_empty) || label.chars().any(char::is_control) {
        return None;
    }
    if h.padding_right == Some(true) {
        label.push(' ');
    }
    Some((at, label.into(), parts))
}

#[derive(PartialEq)]
struct Snapshot {
    unicode: crate::display_name::UnicodePolicy,
    debug: Vec<dotdir_extension_api::services::debug::InlineValue>,
    version: u64,
    providers: Vec<(u64, i32, u64)>,
    color: Hsla,
}

pub(super) struct View {
    editor: Entity<EditorState>,
    snapshot: Snapshot,
    rows: Range<usize>,
    items: Rc<RefCell<Vec<Rc<Item>>>>,
    revision: u64,
    _tasks: Vec<Task<()>>,
}

impl DotDir {
    pub(super) fn update_inlay_hints(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut visible = Vec::new();
        let color = self.palette.muted;
        for pane in 0..self.panes.len() {
            if !self.panels_visible {
                break;
            }
            let panel = &self.panes[pane];
            let TabContent::Document(id) = panel.tabs[panel.active].content else {
                continue;
            };
            let doc = &self.documents[&id];
            let debug = doc
                .path
                .local()
                .filter(|_| doc.restricted_folder.is_none())
                .map(|p| self.frame_values(p))
                .unwrap_or_default();
            let buffer = doc.services.primary().cloned();
            let enabled = buffer.as_ref().is_some_and(|buffer| {
                let setting = self.config_catalog.runtime_value(
                    "editor.inlayHints.enabled",
                    &self.settings.vscode,
                    Some(buffer.workspace_root()),
                    Some(&buffer.language),
                    doc.restricted_folder.is_none(),
                );
                !setting.as_ref().is_some_and(|v| v == false || v == "off")
            });
            let buffers: Vec<_> = doc
                .services
                .buffers
                .iter()
                .filter(|b| enabled && b.providers.borrow().inlay_hints)
                .cloned()
                .collect();
            let snapshot = Snapshot {
                unicode: crate::display_name::UnicodePolicy::new(
                    &self.settings.vscode.configuration,
                    "editor",
                ),
                debug,
                version: doc.version,
                providers: buffers
                    .iter()
                    .map(|b| {
                        (
                            b.session(),
                            b.revision(),
                            b.providers.borrow().inlay_generation,
                        )
                    })
                    .collect(),
                color,
            };
            let (editor, _) = self.editor_for_pane(pane, id, window, cx);
            let Some(rows) = editor
                .read(cx)
                .visible_row_range()
                .filter(|r| !r.is_empty())
            else {
                continue;
            };
            let key = editor.entity_id();
            let editor_revision = editor.read(cx).document_revision();
            visible.push(key);
            if self.inlay_views.get(&key).is_some_and(|v| {
                v.revision == editor_revision
                    && v.snapshot == snapshot
                    && v.rows.start <= rows.start
                    && v.rows.end >= rows.end
            }) {
                continue;
            }
            let text = editor.read(cx).text().clone();
            // Fetch a screen on either side so ordinary scrolling reuses the result.
            let margin = rows.len().min(100);
            let rows = rows.start.saturating_sub(margin)
                ..rows.end.saturating_add(margin).min(text.lines_len());
            let end = lsp::wire_position(
                &text,
                if rows.end >= text.lines_len() {
                    text.len()
                } else {
                    text.line_start_offset(rows.end)
                },
            );
            let mut markers = Vec::new();
            let mut budget = 256 * 1024;
            for row in rows.clone() {
                let line = text.slice_line(row);
                let count = line.len().min(budget);
                if count == 0 && budget == 0 {
                    break;
                }
                budget -= count;
                let line: String = line.chars().take(count).collect();
                for (i, c, _) in snapshot.unicode.warnings(&line, 256 - markers.len()) {
                    markers.push((
                        text.line_start_offset(row) + i,
                        format!("⟨U+{:04X}⟩", c as u32).into(),
                    ));
                }
                if markers.len() == 256 {
                    break;
                }
            }
            let marker_color = self.palette.error;
            let debug = debug_labels(&text, &snapshot.debug);
            // Reuse still-valid hit targets while fetching the next screen.
            let previous = self
                .inlay_views
                .get(&key)
                .filter(|v| v.revision == editor_revision && v.snapshot == snapshot);
            editor.update(cx, |state, cx| {
                state.set_injected_text(InjectionOwner::Unicode, markers, marker_color, cx);
                state.set_injected_text(InjectionOwner::Debug, debug, color, cx);
                if previous.is_none() {
                    state.set_inlay_hints(Vec::new(), color, cx);
                }
            });
            let items = previous.map(|view| view.items.clone()).unwrap_or_default();
            let results = Rc::new(RefCell::new(vec![Vec::new(); buffers.len()]));
            let mut tasks = Vec::new();
            for (index, buffer) in buffers.into_iter().enumerate() {
                let results = results.clone();
                let items = items.clone();
                let params = json!({
                    "textDocument": {"uri": buffer.uri()},
                    "range": {"start": Position::new(rows.start as u32, 0), "end": end}
                });
                let text = text.clone();
                let revision = buffer.revision();
                let generation = buffer.providers.borrow().inlay_generation;
                let target = editor.clone();
                let log = self.extension_logs.source(
                    buffer.extension_id(),
                    tr_static!("inlay-hints-update-inlay-hints-inlay-hints"),
                );
                let task = cx.spawn(async move |_, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(120))
                        .await;
                    // An extension may register before its project index is ready.
                    for attempt in 0..3 {
                        if attempt > 0 {
                            cx.background_executor()
                                .timer(Duration::from_millis(500 * attempt))
                                .await;
                        }
                        if buffer.revision() != revision
                            || buffer.providers.borrow().inlay_generation != generation
                        {
                            return;
                        }
                        let result: anyhow::Result<Vec<Hint>> = async {
                            let value = buffer
                                .request("textDocument/inlayHint", params.clone())?
                                .recv()
                                .await??;
                            Ok(value
                                .as_array()
                                .into_iter()
                                .flatten()
                                .take(1500)
                                .filter_map(|v| serde_json::from_value(v.clone()).ok())
                                .collect())
                        }
                        .await;
                        if buffer.revision() != revision
                            || buffer.providers.borrow().inlay_generation != generation
                        {
                            return;
                        }
                        let hints = match result {
                            Ok(h) if h.is_empty() && attempt < 2 => continue,
                            Ok(h) => h,
                            Err(_) if attempt < 2 => continue,
                            Err(error) => {
                                log.error(&format!("{error:#}"));
                                Vec::new()
                            }
                        };
                        results.borrow_mut()[index] = hints
                            .into_iter()
                            .filter_map(|h| {
                                let (at, label, parts) = display(&h, &text)?;
                                let resolve = if buffer.standard_lsp() {
                                    buffer.providers.borrow().inlay_resolve
                                } else {
                                    h.data.as_ref().is_some_and(|d| d["canResolve"] == true)
                                };
                                Some(Rc::new(Item {
                                    session: buffer.session(),
                                    revision,
                                    generation,
                                    hint: RefCell::new(h),
                                    resolve: Cell::new(resolve),
                                    loading: Cell::new(false),
                                    pending: Cell::new(None),
                                    label: (at, label),
                                    parts,
                                }))
                            })
                            .collect();
                        let merged = merge_labels(&results.borrow(), |i| i.label.clone());
                        target.update(cx, |state, cx| {
                            if state.document_revision() != editor_revision {
                                return;
                            }
                            state.set_inlay_hints(
                                merged.iter().map(|i| i.label.clone()).collect(),
                                color,
                                cx,
                            );
                            items.replace(merged);
                            cx.notify();
                        });
                        return;
                    }
                });
                tasks.push(task);
            }
            self.inlay_views.insert(
                key,
                View {
                    editor,
                    snapshot,
                    rows,
                    items,
                    revision: editor_revision,
                    _tasks: tasks,
                },
            );
        }
        self.inlay_views.retain(|key, view| {
            if visible.contains(key) {
                return true;
            }
            view.editor.update(cx, |state, cx| {
                state.set_inlay_hints(Vec::new(), color, cx);
                state.set_injected_text(InjectionOwner::Unicode, Vec::new(), color, cx);
                state.set_injected_text(InjectionOwner::Debug, Vec::new(), color, cx);
            });
            false
        });
    }
}

fn merge_labels<T: Clone>(groups: &[Vec<T>], key: impl Fn(&T) -> (usize, SharedString)) -> Vec<T> {
    let mut seen = std::collections::HashSet::new();
    let mut labels: Vec<_> = groups
        .iter()
        .flatten()
        .filter(|item| seen.insert(key(item)))
        .cloned()
        .collect();
    labels.sort_by_key(|item| key(item).0);
    labels
}
#[cfg(test)]
#[core::prelude::v1::test]
fn hints_keep_provider_order_at_equal_offsets() {
    let a = (2, "a".into());
    let b = (2, "b".into());
    let c = (1, "c".into());
    assert_eq!(
        merge_labels(
            &[vec![a.clone()], vec![b.clone(), c.clone(), a.clone()]],
            Clone::clone
        ),
        vec![c, a, b]
    );
}

fn debug_labels(
    text: &Rope,
    values: &[dotdir_extension_api::services::debug::InlineValue],
) -> Vec<(usize, SharedString)> {
    values
        .iter()
        .filter_map(|v| {
            let row = v.line.checked_sub(1)? as usize;
            if row >= text.lines_len() {
                return None;
            }
            let line = text.slice_line(row);
            if line.to_string().trim_end_matches(['\r', '\n']) != v.source {
                return None;
            }
            Some((
                text.line_start_offset(row) + v.source.len(),
                format!("  {}", v.text).into(),
            ))
        })
        .collect()
}
#[cfg(test)]
#[core::prelude::v1::test]
fn inline_value_matches_original_source_and_byte_offset() {
    let text = Rope::from("first\n🔎 a\nend");
    let mut value = dotdir_extension_api::services::debug::InlineValue {
        line: 2,
        source: "🔎 a".into(),
        text: "a = 42".into(),
    };
    assert_eq!(
        debug_labels(&text, std::slice::from_ref(&value))[0].0,
        "first\n🔎 a".len()
    );
    value.source = "old".into();
    assert!(debug_labels(&text, &[value]).is_empty());
}

#[cfg(test)]
#[core::prelude::v1::test]
fn parts_preserve_byte_ranges_and_utf16_anchors() {
    let mut hint:Hint=serde_json::from_value(json!({"position":{"line":0,"character":2},"paddingLeft":true,"paddingRight":true,"label":[{"value":"🦀"},{"value":"型"}]})).unwrap();
    let text = Rope::from("🔎a");
    let (at, label, parts) = display(&hint, &text).unwrap();
    assert_eq!(at, 4);
    assert_eq!(label.as_ref(), " 🦀型 ");
    assert_eq!(parts, vec![1..5, 5..8]);
    hint.position.character = 1;
    assert!(display(&hint, &text).is_none());
}

impl DotDir {
    pub(super) fn inspect_unicode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (scope, text) = if let Some(id) = self.active_document() {
            let (editor, _) = self.editor_for_pane(self.active, id, window, cx);
            let state = editor.read(cx);
            let row = state.text().offset_to_point(state.cursor()).row;
            (
                "editor",
                state
                    .text()
                    .slice_line(row)
                    .chars()
                    .take(262144)
                    .collect::<String>(),
            )
        } else if let Some(e) = self
            .directory(self.active)
            .and_then(|d| d.entries.get(d.cursor))
        {
            ("files", e.name.to_string())
        } else {
            return;
        };
        let policy =
            crate::display_name::UnicodePolicy::new(&self.settings.vscode.configuration, scope);
        let mut details = policy
            .warnings(&text, 16)
            .iter()
            .map(|&(_, c, r)| crate::display_name::detail(c, r))
            .collect::<Vec<_>>();
        if details.is_empty() {
            details.push(crate::tr!("unicode-empty").to_string());
        }
        let _answer = window.prompt(
            PromptLevel::Info,
            tr_static!("unicode-inspect"),
            Some(&details.join("\n")),
            &[PromptButton::new(crate::tr!("unicode-dismiss"))],
            cx,
        );
    }
}
