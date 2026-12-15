use super::*;
use gpui_kit::component::input::Rope;
use lsp_types::Position;
use serde::Deserialize;
use std::ops::Range;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hint {
    position: Position,
    #[serde(deserialize_with = "hint_label")]
    label: String,
    #[serde(default)]
    padding_left: bool,
    #[serde(default)]
    padding_right: bool,
}

fn hint_label<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    struct Part {
        value: String,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Label {
        Text(String),
        Parts(Vec<Part>),
    }
    Ok(match Label::deserialize(d)? {
        Label::Text(text) => text,
        Label::Parts(parts) => parts.into_iter().map(|p| p.value).collect(),
    })
}

impl Hint {
    fn into_label(self, text: &Rope) -> Option<(usize, SharedString)> {
        let row = self.position.line as usize;
        if row >= text.lines_len()
            || self.label.is_empty()
            || self.label.chars().any(char::is_control)
        {
            return None;
        }
        let line = text.slice_line(row);
        let col = self.position.character as usize;
        if col > line.len_utf16() {
            return None;
        }
        let byte = line.utf16_to_byte_idx(col);
        if line.byte_to_utf16_idx(byte) != col {
            return None;
        }
        let mut label = self.label;
        if self.padding_left {
            label.insert(0, ' ');
        }
        if self.padding_right {
            label.push(' ');
        }
        Some((text.line_start_offset(row) + byte, label.into()))
    }
}

#[derive(PartialEq)]
struct Snapshot {
    debug: Vec<dotdir_extension_api::services::debug::InlineValue>,
    version: u64,
    providers: Vec<(u64, i32, u64)>,
    color: Hsla,
}

pub(super) struct View {
    editor: Entity<EditorState>,
    snapshot: Snapshot,
    rows: Range<usize>,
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
            if buffers.is_empty() && debug.is_empty() {
                continue;
            }
            let snapshot = Snapshot {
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
            visible.push(key);
            if self.inlay_views.get(&key).is_some_and(|v| {
                v.snapshot == snapshot && v.rows.start <= rows.start && v.rows.end >= rows.end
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
            let params = buffer.map(|buffer|json!({"textDocument":{"uri":buffer.uri()}, "range":{"start":Position::new(rows.start as u32,0),"end":end}}));
            let debug = debug_labels(&text, &snapshot.debug);
            if !debug.is_empty()
                || self
                    .inlay_views
                    .get(&key)
                    .is_some_and(|v| !v.snapshot.debug.is_empty())
            {
                editor.update(cx, |state, cx| {
                    state.set_inlay_hints(debug.clone(), color, cx)
                });
            }
            let results =
                std::rc::Rc::new(std::cell::RefCell::new(vec![Vec::new(); buffers.len()]));
            results.borrow_mut().push(debug);
            let mut tasks = Vec::new();
            for (index, buffer) in buffers.into_iter().enumerate() {
                let results = results.clone();
                let Some(params) = params.clone() else {
                    continue;
                };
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
                            Ok(serde_json::from_value::<Option<Vec<Hint>>>(value)?
                                .unwrap_or_default())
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
                            .filter_map(|h| h.into_label(&text))
                            .collect();
                        let labels = merge_labels(&results.borrow());
                        let _ =
                            target.update(cx, |state, cx| state.set_inlay_hints(labels, color, cx));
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
                    _tasks: tasks,
                },
            );
        }
        self.inlay_views.retain(|key, view| {
            if visible.contains(key) {
                return true;
            }
            view.editor
                .update(cx, |state, cx| state.set_inlay_hints(Vec::new(), color, cx));
            false
        });
    }
}

fn merge_labels(groups: &[Vec<(usize, SharedString)>]) -> Vec<(usize, SharedString)> {
    let mut seen = std::collections::HashSet::new();
    let mut labels: Vec<_> = groups
        .iter()
        .flatten()
        .filter(|item| seen.insert(*item))
        .cloned()
        .collect();
    labels.sort_by_key(|item| item.0);
    labels
}
#[cfg(test)]
#[core::prelude::v1::test]
fn hints_keep_provider_order_at_equal_offsets() {
    let a = (2, "a".into());
    let b = (2, "b".into());
    let c = (1, "c".into());
    assert_eq!(
        merge_labels(&[vec![a.clone()], vec![b.clone(), c.clone(), a.clone()]]),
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
