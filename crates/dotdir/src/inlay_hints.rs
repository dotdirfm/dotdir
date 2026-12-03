use super::*;
use gpui_kit::component::input::Rope;
use lsp_types::Position;
use serde::Deserialize;
use std::ops::Range;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hint {
    position: Position,
    label: String,
    padding_left: bool,
    padding_right: bool,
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
    session: u64,
    revision: i32,
    generation: u64,
    color: Hsla,
}

pub(super) struct View {
    editor: Entity<EditorState>,
    snapshot: Snapshot,
    rows: Range<usize>,
    _task: Task<()>,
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
            let Some(buffer) = doc.services.primary().cloned() else {
                continue;
            };
            let setting = self.config_catalog.runtime_value(
                "editor.inlayHints.enabled",
                &self.settings.vscode,
                Some(buffer.workspace_root()),
                Some(&buffer.language),
                doc.restricted_folder.is_none(),
            );
            if setting.as_ref().is_some_and(|v| v == false || v == "off") {
                continue;
            }
            let providers = buffer.providers.borrow();
            if !providers.inlay_hints {
                continue;
            }
            let snapshot = Snapshot {
                session: buffer.session(),
                revision: buffer.revision(),
                generation: providers.inlay_generation,
                color,
            };
            drop(providers);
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
            let params = json!({"textDocument":{"uri":buffer.uri()}, "range":{"start":Position::new(rows.start as u32,0),"end":end}});
            let revision = snapshot.revision;
            let generation = snapshot.generation;
            let target = editor.clone();
            let log = self
                .extension_logs
                .source(buffer.extension_id(), "Inlay hints");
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
                        Ok(serde_json::from_value(value)?)
                    }
                    .await;
                    if buffer.revision() != revision
                        || buffer.providers.borrow().inlay_generation != generation
                    {
                        return;
                    }
                    match result {
                        Ok(hints) => {
                            if hints.is_empty() && attempt < 2 {
                                continue;
                            }
                            let labels = hints
                                .into_iter()
                                .filter_map(|hint| hint.into_label(&text))
                                .collect();
                            let _ = target
                                .update(cx, |state, cx| state.set_inlay_hints(labels, color, cx));
                            return;
                        }
                        Err(error) if attempt == 2 => {
                            log.error(&format!("{error:#}"));
                        }
                        Err(_) => {}
                    }
                }
            });
            self.inlay_views.insert(
                key,
                View {
                    editor,
                    snapshot,
                    rows,
                    _task: task,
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
