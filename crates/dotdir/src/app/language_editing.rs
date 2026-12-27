use super::*;
use gpui_kit::{
    base::input::{
        AutoClosingPair, BracketPair, IndentationRules, SyntaxContext,
        language_config::LanguageConfig,
    },
    component::input::Rope,
};
use regex::Regex;
use serde_json::Value;
use std::ops::Range;

fn pair(v: &Value) -> Option<(&str, &str)> {
    Some((
        v.get("open").or_else(|| v.get(0))?.as_str()?,
        v.get("close").or_else(|| v.get(1))?.as_str()?,
    ))
}
fn rules(v: &Value) -> LanguageConfig {
    let mut config = LanguageConfig::default();
    if let Some(list) = v["brackets"].as_array() {
        config.brackets = list
            .iter()
            .filter_map(pair)
            .map(|(a, b)| BracketPair::new(a.to_owned(), b.to_owned()))
            .collect();
        config.auto_closing_pairs = None;
    }
    if let Some(list) = v["autoClosingPairs"].as_array() {
        config.auto_closing_pairs = Some(
            list.iter()
                .filter_map(|item| {
                    let (a, b) = pair(item)?;
                    Some(
                        AutoClosingPair::new(a.to_owned(), b.to_owned()).not_in(
                            item["notIn"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|v| match v.as_str()? {
                                    "string" => Some(SyntaxContext::String),
                                    "comment" => Some(SyntaxContext::Comment),
                                    "regex" => Some(SyntaxContext::Regex),
                                    "other" => Some(SyntaxContext::Code),
                                    _ => None,
                                })
                                .collect::<Vec<_>>(),
                        ),
                    )
                })
                .collect(),
        );
    }
    if let Some(chars) = v["autoCloseBefore"].as_str() {
        config.auto_close_before = chars.to_owned().into();
    }
    let pattern = |value: &Value| Regex::new(value.as_str()?).ok().map(Arc::new);
    config.word_pattern = pattern(&v["wordPattern"]);
    config.line_comment = v["comments"]["lineComment"]
        .as_str()
        .or_else(|| v["comments"]["lineComment"]["comment"].as_str())
        .map(str::to_owned);
    config.block_comment = pair(&v["comments"]["blockComment"]).map(|(a, b)| (a.into(), b.into()));
    for rule in v["onEnterRules"].as_array().into_iter().flatten() {
        let action = &rule["action"];
        let Some(before) = pattern(&rule["beforeText"]) else {
            continue;
        };
        let after = pattern(&rule["afterText"]);
        let previous = pattern(&rule["previousLineText"]);
        if (!rule["afterText"].is_null() && after.is_none())
            || (!rule["previousLineText"].is_null() && previous.is_none())
        {
            continue;
        }
        config
            .enter_rules
            .push(gpui_kit::base::input::language_config::EnterRule {
                before,
                after,
                previous,
                indent: action["indentAction"].as_u64().unwrap_or_default(),
                append: action["appendText"].as_str().unwrap_or_default().into(),
                remove: action["removeText"].as_u64().unwrap_or_default() as usize,
            });
    }
    let patterns = &v["indentationRules"];
    let compile = |key: &str| Regex::new(patterns[key].as_str()?).ok().map(Arc::new);
    let mut indent = IndentationRules::default();
    indent.increase_indent_pattern = compile("increaseIndentPattern");
    indent.decrease_indent_pattern = compile("decreaseIndentPattern");
    if indent.increase_indent_pattern.is_some() || indent.decrease_indent_pattern.is_some() {
        config.indentation_rules = Some(indent);
    }
    config
}

#[derive(Default)]
pub(super) struct Editing {
    requested: Option<(u64, u64, u64, usize)>,
    links: Option<Links>,
}
struct Links {
    revision: u64,
    ranges: Vec<Range<usize>>,
    pattern: Regex,
}
impl Links {
    fn parse(text: &Rope, revision: u64, at: usize, value: Value) -> Option<Self> {
        let mut ranges = serde_json::from_value::<Vec<lsp_types::Range>>(value["ranges"].clone())
            .ok()?
            .into_iter()
            .map(|r| {
                Some(
                    extension_adapter::offset_at(text, r.start)?
                        ..extension_adapter::offset_at(text, r.end)?,
                )
            })
            .collect::<Option<Vec<_>>>()?;
        ranges.sort_by_key(|r| r.start);
        if ranges.len() < 2
            || ranges.iter().any(Range::is_empty)
            || ranges.windows(2).any(|r| r[0].end > r[1].start)
            || !ranges.iter().any(|r| r.start <= at && at <= r.end)
        {
            return None;
        }
        let word = text.slice(ranges[0].clone()).to_string();
        if ranges
            .iter()
            .any(|r| !text.slice(r.clone()).bytes().eq(word.bytes()))
        {
            return None;
        }
        let pattern = Regex::new(&format!(
            "^(?:{})$",
            value["wordPattern"].as_str().unwrap_or(r"[\w:.$-]+")
        ))
        .ok()?;
        Some(Self {
            revision,
            ranges,
            pattern,
        })
    }
    // The source edit is already in the rope. Translate the remaining ranges
    // through it before building the mirror edits, then track all updated spans.
    fn mirror(
        &mut self,
        text: &Rope,
        revision: u64,
        old: Range<usize>,
        end: usize,
    ) -> Option<extension_adapter::EditBatch> {
        if self.revision.checked_add(1) != Some(revision) {
            return None;
        }
        let source = self
            .ranges
            .iter()
            .position(|r| r.start <= old.start && old.end <= r.end)?;
        let delta = end as isize - old.end as isize;
        let r = &self.ranges[source];
        let word = text
            .slice(r.start..r.end.checked_add_signed(delta)?)
            .to_string();
        if !word.is_empty() && !self.pattern.is_match(&word) {
            return None;
        }
        let mut edits = vec![];
        for (i, r) in self.ranges.iter_mut().enumerate() {
            if i != source {
                let shift = if i > source { delta } else { 0 };
                let range = lsp_types::Range::new(
                    lsp::wire_position(text, r.start.checked_add_signed(shift)?),
                    lsp::wire_position(text, r.end.checked_add_signed(shift)?),
                );
                edits.push(lsp_types::TextEdit::new(range, word.clone()).into());
            }
            r.start = r.start.checked_add_signed(delta.checked_mul(i as isize)?)?;
            r.end = r.start + word.len();
        }
        extension_adapter::EditBatch::prepare(text, edits)
    }
}
impl Document {
    pub(super) fn refresh_editing(&mut self, cx: &mut App) {
        self.editing = Editing::default();
        let grammar = crate::wasm_grammars::find(self.editor_language());
        let mut merged = grammar
            .as_ref()
            .and_then(|g| g.editing.as_object())
            .cloned()
            .unwrap_or_default();
        for buffer in &self.services.buffers {
            if let Some(Value::Object(fields)) = &buffer.providers.borrow().language_configuration {
                merged.extend(fields.clone());
            }
        }
        let mut config = (!merged.is_empty()).then(|| rules(&Value::Object(merged)));
        if let (Some(grammar), Some(c)) = (grammar, config.as_mut())
            && c.indentation_rules.is_none()
        {
            c.set_indent_query(move |text| grammar.indent_after(text));
        }
        self.input
            .update(cx, |e, _| e.set_document_language_config(config));
    }
}
impl DotDir {
    pub(super) fn poll_linked_editing(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.active_document() else {
            return;
        };
        let Some(doc) = self.documents.get_mut(&id).filter(|d| !d.readonly) else {
            return;
        };
        let Some(buffer) = doc
            .services
            .buffers
            .iter()
            .find(|b| b.providers.borrow().linked_editing)
            .cloned()
        else {
            return;
        };
        let editor = doc.input.read(cx);
        let at = editor.cursor();
        let revision = editor.document_revision();
        let key = (
            buffer.session(),
            buffer.providers.borrow().editing_generation,
            revision,
            at,
        );
        if doc.editing.requested == Some(key) {
            return;
        }
        doc.editing.requested = Some(key);
        if doc.editing.links.as_ref().is_some_and(|links| {
            links.revision == revision && links.ranges.iter().any(|r| r.start <= at && at <= r.end)
        }) {
            return;
        }
        doc.editing.links = None;
        let text = editor.text().clone();
        let request = buffer.query(
            &text,
            "textDocument/linkedEditingRange",
            buffer.position_params(&text, at),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let Ok(value) = request.await else { return };
            let links = Links::parse(&text, revision, at, value);
            let _ = this.update(cx, |this, cx| {
                if let Some(doc) = this.documents.get_mut(&id)
                    && doc.editing.requested == Some(key)
                    && doc.input.read(cx).document_revision() == revision
                    && doc.input.read(cx).cursor() == at
                {
                    doc.editing.links = links;
                }
            });
        })
        .detach();
    }
    pub(super) fn typing_edit(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self
            .documents
            .get_mut(&id)
            .filter(|d| !d.readonly && !d.saving())
        else {
            return;
        };
        let input = doc.input.clone();
        let editor = input.read(cx);
        let Some((old, end)) = editor.last_user_change() else {
            return;
        };
        if end > editor.text().len() {
            return;
        }
        let mut inserted = editor.text().slice(old.start..end).chars();
        let trigger = inserted
            .next()
            .filter(|ch| *ch == '\n' || inserted.next().is_none());
        if let Some(mut links) = doc.editing.links.take()
            && let Some(batch) = links.mirror(editor.text(), editor.document_revision(), old, end)
        {
            input.update(cx, |e, cx| {
                e.with_followup_edit(|e| {
                    batch.apply(e, window, cx);
                })
            });
            links.revision = input.read(cx).document_revision();
            doc.editing.links = Some(links);
        }
        let Some(ch) = trigger.map(|c| c.to_string()) else {
            return;
        };
        let Some(buffer) = doc
            .services
            .buffers
            .iter()
            .find(|b| b.providers.borrow().on_type_triggers.contains(&ch))
            .cloned()
        else {
            return;
        };
        let generation = buffer.providers.borrow().editing_generation;
        let editor = input.read(cx);
        let revision = editor.document_revision();
        let text = editor.text().clone();
        let mut params = buffer.formatting_params(&text, None).1;
        params["position"] = json!(lsp::wire_position(&text, editor.cursor()));
        params["ch"] = json!(ch);
        let request = buffer.query(&text, "textDocument/onTypeFormatting", params, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(value) = request.await else { return };
            let Ok(edits) = serde_json::from_value::<Vec<lsp_types::TextEdit>>(value) else {
                return;
            };
            let Some(batch) = extension_adapter::EditBatch::prepare(
                &text,
                edits.into_iter().map(Into::into).collect(),
            ) else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(doc) = this.documents.get(&id) else {
                    return;
                };
                if doc.readonly
                    || doc.saving()
                    || doc.input != input
                    || input.read(cx).document_revision() != revision
                    || !doc.services.session(buffer.session()).is_some_and(|b| {
                        Rc::ptr_eq(b, &buffer)
                            && b.providers.borrow().editing_generation == generation
                    })
                {
                    return;
                }
                input.update(cx, |e, cx| {
                    e.with_followup_edit(|e| {
                        batch.apply(e, window, cx);
                    })
                });
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Links, Rope, Value, json, rules};
    fn tags() -> Value {
        json!({"ranges":[{"start":{"line":0,"character":3},"end":{"line":0,"character":6}},{"start":{"line":0,"character":9},"end":{"line":0,"character":12}}],"wordPattern":"[a-z]+"})
    }
    #[test]
    fn linked_names_track_both_directions_and_utf16() {
        let mut links = Links::parse(&Rope::from("😀<tag></tag>"), 1, 5, tags()).unwrap();
        let mut text = "😀<tags></tag>".to_owned();
        let batch = links
            .mirror(&Rope::from(text.as_str()), 2, 8..8, 9)
            .unwrap();
        text.replace_range(batch.range, &batch.text);
        assert_eq!(text, "😀<tags></tags>");
        links.revision = 3;
        text.remove(15);
        let batch = links
            .mirror(&Rope::from(text.as_str()), 4, 15..16, 15)
            .unwrap();
        text.replace_range(batch.range, &batch.text);
        assert_eq!(text, "😀<tag></tag>");
    }
    #[test]
    fn rejects_stale_invalid_or_divergent_links() {
        let text = Rope::from("😀<tag></tag>");
        let mut links = Links::parse(&text, 1, 5, tags()).unwrap();
        assert!(links.mirror(&text, 3, 6..6, 6).is_none());
        assert!(
            links
                .mirror(&Rope::from("😀<t ag></tag>"), 2, 6..6, 7)
                .is_none()
        );
        assert!(Links::parse(&Rope::from("😀<tag></bad>"), 1, 5, tags()).is_none());
        let mut invalid = tags();
        invalid["ranges"][1] = invalid["ranges"][0].clone();
        assert!(Links::parse(&text, 1, 5, invalid).is_none());
    }
    #[test]
    fn programmatic_rules_reach_the_editor() {
        let c = rules(
            &json!({"wordPattern":"[a-z-]+","comments":{"lineComment":"#"},
            "autoClosingPairs":[{"open":"[","close":"]","notIn":["string","comment","regex"]}],
            "onEnterRules":[{"beforeText":"BEGIN$","afterText":"^END","action":{"indentAction":2,"appendText":"x"}}]}),
        );
        let excluded = &c.auto_closing_pairs.as_ref().unwrap()[0].not_in;
        for text in ["# note", "let s = 'x", "return /[a/b]", "/* comment\nline"] {
            assert!(excluded.contains(&c.lexical_context(text)), "{text}");
        }
        assert!(!excluded.contains(&c.lexical_context("x / y")));
        assert_eq!(
            c.enter("BEGIN", "END", "", "  "),
            Some(("\n  x\n".into(), 4))
        );
        assert_eq!(c.enter("BEGIN", "other", "", "  "), None);
        assert_eq!(
            c.word_pattern.unwrap().find("one-two").unwrap().as_str(),
            "one-two"
        );
    }
    #[test]
    fn parses_document_rules() {
        let config = rules(
            &json!({"autoClosingPairs":[{"open":"«","close":"»"}],"indentationRules":{"increaseIndentPattern":"BEGIN$"}}),
        );
        assert_eq!(config.auto_closing_pairs.unwrap().len(), 1);
        assert!(
            config
                .indentation_rules
                .unwrap()
                .increase_indent_pattern
                .unwrap()
                .is_match("BEGIN")
        );
    }
}
