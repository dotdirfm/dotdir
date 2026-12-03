use super::*;
use gpui_kit::component::input::Rope;
use lsp_types::{Position, Range, SemanticTokens, SemanticTokensLegend};
use serde::Deserialize;
use std::ops::Range as Rows;

#[derive(Deserialize)]
pub(crate) struct Tokens {
    #[serde(default)]
    language: String,
    legend: SemanticTokensLegend,
    #[serde(flatten)]
    tokens: SemanticTokens,
}

impl Tokens {
    #[cfg(test)]
    pub(crate) fn highlights(&self, text: &Rope) -> Vec<(Range, SharedString)> {
        self.decode(text, |kind, _| {
            Some(crate::semantic_theme::capture(kind).to_owned().into())
        })
    }

    fn styled(
        &self,
        text: &Rope,
        resolver: &crate::semantic_theme::Resolver,
    ) -> (
        Vec<(Range, SharedString)>,
        HashMap<SharedString, HighlightStyle>,
    ) {
        let mut palette = HashMap::new();
        let ranges = self.decode(text, |kind, modifiers| {
            let style = resolver.resolve(kind, modifiers, &self.language)?;
            let key: SharedString = format!("semantic.{}", palette.len()).into();
            palette.insert(key.clone(), style);
            Some(key)
        });
        (ranges, palette)
    }

    fn decode(
        &self,
        text: &Rope,
        mut classify: impl FnMut(&str, &[&str]) -> Option<SharedString>,
    ) -> Vec<(Range, SharedString)> {
        let mut cache = HashMap::new();
        let mut line = 0u32;
        let mut column = 0u32;
        let mut styles = Vec::with_capacity(self.tokens.data.len());
        let lines = text.lines_len();
        for token in &self.tokens.data {
            if token.delta_line != 0 {
                let Some(next) = line.checked_add(token.delta_line) else {
                    break;
                };
                line = next;
                column = 0;
            }
            let Some(start) = column.checked_add(token.delta_start) else {
                break;
            };
            column = start;
            if line as usize >= lines {
                break;
            }
            let Some(kind) = self.legend.token_types.get(token.token_type as usize) else {
                continue;
            };
            let Some(capture) = cache
                .entry((token.token_type, token.token_modifiers_bitset))
                .or_insert_with(|| {
                    let modifiers: Vec<_> = self
                        .legend
                        .token_modifiers
                        .iter()
                        .take(32)
                        .enumerate()
                        .filter(|(i, _)| token.token_modifiers_bitset & (1u32 << i) != 0)
                        .map(|(_, m)| m.as_str())
                        .collect();
                    classify(kind.as_str(), &modifiers)
                })
            else {
                continue;
            };
            let Some(end) = start.checked_add(token.length) else {
                continue;
            };
            let row = text.slice_line(line as usize);
            if start == end || end as usize > row.len_utf16() {
                continue;
            }
            let start_byte = row.utf16_to_byte_idx(start as usize);
            let end_byte = row.utf16_to_byte_idx(end as usize);
            if row.byte_to_utf16_idx(start_byte) != start as usize
                || row.byte_to_utf16_idx(end_byte) != end as usize
            {
                continue;
            }
            let range = Range::new(
                Position::new(line, row.byte_to_char_idx(start_byte) as u32),
                Position::new(line, row.byte_to_char_idx(end_byte) as u32),
            );
            styles.push((range, capture.clone()));
        }
        styles
    }
}

pub(super) struct View {
    editor: Entity<EditorState>,
    session: u64,
    revision: i32,
    generation: u64,
    appearance: u64,
    extensions: u64,
    rows: Rows<usize>,
    _task: Task<()>,
}

impl DotDir {
    pub(super) fn update_semantic_highlights(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut visible = Vec::new();
        for pane in 0..self.panes.len() {
            if !self.panels_visible {
                break;
            }
            let panel = &self.panes[pane];
            let TabContent::Document(id) = panel.tabs[panel.active].content else {
                continue;
            };
            let Some(buffer) = self.documents[&id]
                .services
                .buffers
                .iter()
                .find(|b| b.providers.borrow().semantic_tokens.is_some())
                .cloned()
            else {
                continue;
            };
            let root = Some(buffer.workspace_root());
            let language = Some(buffer.language.as_str());
            let enabled = self.config_catalog.runtime_value(
                "editor.semanticHighlighting.enabled",
                &self.settings.vscode,
                root,
                language,
                self.documents[&id].restricted_folder.is_none(),
            );
            if enabled.as_ref().and_then(serde_json::Value::as_bool) == Some(false) {
                continue;
            }
            let providers = buffer.providers.borrow();
            let Some(mode) = providers.semantic_tokens else {
                continue;
            };
            let generation = providers.semantic_generation;
            drop(providers);
            let (editor, _) = self.editor_for_pane(pane, id, window, cx);
            let state = editor.read(cx);
            let text = state.text();
            let rows = match mode {
                lsp::SemanticMode::Range => {
                    let Some(rows) = state.visible_row_range().filter(|r| !r.is_empty()) else {
                        continue;
                    };
                    rows
                }
                lsp::SemanticMode::Full => 0..text.lines_len(),
            };
            let key = editor.entity_id();
            visible.push(key);
            let session = buffer.session();
            let revision = buffer.revision();
            let previous = self.semantic_views.get(&key);
            let current = previous.is_some_and(|view| {
                (view.session, view.revision, view.generation) == (session, revision, generation)
                    && view.appearance == self.appearance_revision
                    && view.extensions == self.extensions_revision
            });
            if current
                && previous
                    .is_some_and(|view| view.rows.start <= rows.start && view.rows.end >= rows.end)
            {
                continue;
            }
            let margin = rows.len().min(100);
            let rows = rows.start.saturating_sub(margin)
                ..rows.end.saturating_add(margin).min(text.lines_len());
            let text = text.clone();
            let end = if rows.end >= text.lines_len() {
                text.len()
            } else {
                text.line_start_offset(rows.end)
            };
            let range = Range::new(
                Position::new(rows.start as u32, 0),
                lsp::wire_position(&text, end),
            );
            let params = json!({"textDocument":{"uri":buffer.uri()}, "version":revision, "generation":generation,"range":range});
            if !current {
                editor.update(cx, |s, cx| s.set_semantic_highlights(Vec::new(), cx));
            }
            let mut rules = cx
                .try_global::<crate::semantic_theme::ThemeRules>()
                .cloned()
                .unwrap_or_default();
            if let Some(custom) = self.config_catalog.runtime_value(
                crate::configuration::SEMANTIC,
                &self.settings.vscode,
                root,
                language,
                self.documents[&id].restricted_folder.is_none(),
            ) {
                rules.customize(
                    &custom,
                    self.color_theme_name
                        .as_deref()
                        .unwrap_or(&self.settings.theme),
                );
            }
            if enabled
                .as_ref()
                .and_then(serde_json::Value::as_bool)
                .or(rules.enabled)
                == Some(false)
            {
                visible.retain(|id| *id != key);
                continue;
            }
            let resolver = crate::semantic_theme::Resolver {
                contributions: self.grammars.semantics.clone(),
                rules,
                textmate: cx
                    .try_global::<crate::textmate::ActiveTheme>()
                    .and_then(|t| t.0.clone()),
                editor: gpui_kit::component::Theme::global(cx)
                    .highlight_theme
                    .clone(),
            };
            let target = editor.clone();
            let log = self
                .extension_logs
                .source(buffer.extension_id(), "Semantic highlighting");
            let task = cx.spawn(async move |_, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                let result: anyhow::Result<Option<_>> = async {
                    let reply = buffer
                        .request("dotdir/semanticTokens", params)?
                        .recv()
                        .await??;
                    cx.background_executor()
                        .spawn(async move {
                            let tokens: Option<Tokens> = serde_json::from_value(reply)?;
                            Ok(tokens.map(|tokens| tokens.styled(&text, &resolver)))
                        })
                        .await
                }
                .await;
                if buffer.revision() != revision
                    || buffer.providers.borrow().semantic_generation != generation
                {
                    return;
                }
                match result {
                    Ok(Some((highlights, palette))) => {
                        let _ = target.update(cx, |state, cx| {
                            state.set_styled_semantic_highlights(highlights, palette, cx)
                        });
                    }
                    Ok(None) => {}
                    Err(error) => log.error(&format!("{error:#}")),
                }
            });
            self.semantic_views.insert(
                key,
                View {
                    editor,
                    session,
                    revision,
                    generation,
                    appearance: self.appearance_revision,
                    extensions: self.extensions_revision,
                    rows,
                    _task: task,
                },
            );
        }
        self.semantic_views.retain(|key, view| {
            if visible.contains(key) {
                return true;
            }
            view.editor.update(cx, |state, cx| {
                state.set_semantic_highlights(Vec::new(), cx)
            });
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Rope, RopeExt, Tokens};
    use serde_json::json;

    #[test]
    fn resolves_modifier_bits_using_the_document_providers_legend() {
        let text = Rope::from("abc");
        let tokens: Tokens = serde_json::from_value(json!({
            "language":"java", "legend":{"tokenTypes":["record"],"tokenModifiers":["private","public"]},
            "data":[0,0,1,0,2, 0,1,1,0,1, 0,1,1,0,2]
        })).unwrap();
        let mut rules = crate::semantic_theme::ThemeRules::default();
        rules.extend(
            None,
            &json!({"*.private:java":"#123456","*.public:java":"#654321"}),
        );
        let resolver = crate::semantic_theme::Resolver {
            rules,
            contributions: Default::default(),
            textmate: None,
            editor: gpui_kit::component::highlighter::HighlightTheme::default_dark(),
        };
        let (ranges, styles) = tokens.styled(&text, &resolver);
        assert_eq!(ranges.len(), 3);
        assert_eq!(ranges[0].1, ranges[2].1);
        assert_eq!(
            styles[&ranges[0].1].color,
            crate::vscode_theme::parse_color("#654321")
        );
        assert_eq!(
            styles[&ranges[1].1].color,
            crate::vscode_theme::parse_color("#123456")
        );
    }

    #[test]
    fn decodes_delta_tokens_and_skips_invalid_utf16_boundaries() {
        let text = Rope::from("🦀 Ab.x\n C");
        let tokens: Tokens = serde_json::from_value(json!({
            "legend": { "tokenTypes": ["class","property"], "tokenModifiers":[] },
            "data": [
                0, 1, 1, 0, 0,
                0, 2, 2, 0, 0,
                0, 3, 1, 1, 0,
                0, 1, 1, 0, 0,
                1, 1, 1, 0, 0
            ]
        }))
        .unwrap();
        let styles = tokens.highlights(&text);
        let expected = [("Ab", "type"), ("x", "property"), ("C", "type")];
        assert_eq!(styles.len(), expected.len());
        for ((range, capture), (symbol, kind)) in styles.iter().zip(expected) {
            let bytes = text.position_to_offset(&range.start)..text.position_to_offset(&range.end);
            assert_eq!(text.slice(bytes).to_string(), symbol);
            assert_eq!(capture.as_ref(), kind);
        }
    }
}
