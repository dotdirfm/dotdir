use super::*;
use gpui_kit::component::input::Rope;
use serde_json::Value;
use std::ops::Range;

#[derive(Default)]
pub(crate) struct Registry {
    ids: std::collections::BTreeSet<String>,
    rules: HashMap<String, Value>,
    extensions: HashMap<String, String>,
    names: HashMap<String, String>,
}
impl Registry {
    pub fn register(&mut self, root: &Path, languages: &Value) {
        for lang in languages.as_array().into_iter().flatten() {
            let Some(id) = lang["id"].as_str() else {
                continue;
            };
            self.ids.insert(id.into());
            for (key, map) in [
                ("extensions", &mut self.extensions),
                ("filenames", &mut self.names),
            ] {
                for name in lang[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    map.insert(name.to_lowercase(), id.into());
                }
            }
            let Some(file) = lang["configuration"].as_str() else {
                continue;
            };
            let Ok(path) = root.join(file).canonicalize() else {
                continue;
            };
            if !path.starts_with(root) {
                continue;
            }
            let Ok(source) = std::fs::read_to_string(path) else {
                continue;
            };
            if let Ok(value) = jsonc_parser::parse_to_serde_value::<Value>(
                source.trim_start_matches('\u{feff}'),
                &Default::default(),
            ) {
                if value["comments"].is_object() {
                    self.rules.insert(id.into(), value["comments"].clone());
                }
            }
        }
    }
    pub(super) fn languages(&self) -> std::collections::BTreeSet<String> {
        let mut ids = self.ids.clone();
        ids.extend("plaintext rust javascript javascriptreact typescript typescriptreact json jsonc toml yaml css markdown shellscript bash c go python perl html".split_whitespace().map(String::from));
        ids
    }
    pub(super) fn language(&self, path: &Path) -> Option<&str> {
        let name = path.file_name()?.to_str()?.to_lowercase();
        self.names
            .get(&name)
            .or_else(|| {
                self.extensions
                    .iter()
                    .filter(|(suffix, _)| name.ends_with(suffix.as_str()))
                    .max_by_key(|(suffix, _)| suffix.len())
                    .map(|(_, id)| id)
            })
            .map(String::as_str)
    }
}
fn defaults(id: &str) -> Value {
    match id {
        "javascript" | "typescript" | "javascriptreact" | "typescriptreact" | "tsx" | "jsx"
        | "rust" | "go" | "java" | "c" | "cpp" | "csharp" | "swift" | "jsonc" | "zig" => {
            serde_json::json!({"lineComment":"//","blockComment":["/*","*/"]})
        }
        "python" | "ruby" | "shellscript" | "bash" | "toml" | "yaml" => {
            serde_json::json!({"lineComment":"#"})
        }
        "html" | "xml" | "markdown" | "svelte" | "vue" => {
            serde_json::json!({"blockComment":["<!--","-->"]})
        }
        "css" => serde_json::json!({"blockComment":["/*","*/"]}),
        _ => Value::Null,
    }
}
fn toggle(
    text: &Rope,
    selection: Range<usize>,
    rules: &Value,
    block: bool,
) -> Option<vscode::EditBatch> {
    let first = text.offset_to_point(selection.start).row;
    let mut last = text.offset_to_point(selection.end).row;
    if last > first && text.line_start_offset(last) == selection.end {
        last -= 1
    }
    let mut edits = vec![];
    let mut replace = |r: Range<usize>, s: String| {
        edits.push(
            lsp_types::TextEdit::new(
                lsp_types::Range::new(
                    lsp::wire_position(text, r.start),
                    lsp::wire_position(text, r.end),
                ),
                s,
            )
            .into(),
        )
    };
    let line = &rules["lineComment"];
    let token = line
        .as_str()
        .or_else(|| line["comment"].as_str())
        .filter(|t| !t.is_empty());
    if let Some(token) = token.filter(|_| !block) {
        let mut lines = vec![];
        for row in first..=last {
            let start = text.line_start_offset(row);
            let value = text.slice(start..text.line_end_offset(row)).to_string();
            let trimmed = value.trim_start_matches([' ', '\t']);
            if first != last && trimmed.trim().is_empty() {
                continue;
            }
            let indent = if line["noIndent"] == true {
                0
            } else {
                value.len() - trimmed.len()
            };
            lines.push((start, indent, value));
        }
        let common = lines.iter().map(|(_, indent, _)| *indent).min()?;
        let remove = lines
            .iter()
            .all(|(_, indent, s)| s[*indent..].starts_with(token));
        for (start, indent, s) in lines {
            if remove {
                let end = indent + token.len();
                replace(
                    start + indent..start + end + usize::from(s[end..].starts_with(' ')),
                    String::new(),
                );
            } else {
                let at = start + common;
                replace(at..at, format!("{token} "));
            }
        }
    } else {
        let open = rules["blockComment"][0]
            .as_str()
            .filter(|s| !s.is_empty())?;
        let close = rules["blockComment"][1]
            .as_str()
            .filter(|s| !s.is_empty())?;
        let mut r = if selection.is_empty() || !block {
            text.line_start_offset(first)..text.line_end_offset(last)
        } else {
            selection
        };
        let s = text.slice(r.clone()).to_string();
        r.start += s.len() - s.trim_start().len();
        r.end = r.start + s.trim().len();
        let before = format!("{open} ");
        let after = format!(" {close}");
        if let Some(inner) = s
            .trim()
            .strip_prefix(open)
            .and_then(|v| v.strip_suffix(close))
        {
            let pad =
                usize::from(inner.starts_with(' ') && inner.ends_with(' ') && inner.len() >= 2);
            replace(r.start..r.start + open.len() + pad, String::new());
            replace(r.end - close.len() - pad..r.end, String::new());
        } else if r.start >= before.len()
            && r.end + after.len() <= text.len()
            && text.slice(r.start - before.len()..r.start).to_string() == before
            && text.slice(r.end..r.end + after.len()).to_string() == after
        {
            replace(r.start - before.len()..r.start, String::new());
            replace(r.end..r.end + after.len(), String::new());
        } else {
            replace(r.start..r.start, before);
            replace(r.end..r.end, after);
        }
    }
    vscode::EditBatch::prepare(text, edits)
}
impl DotDir {
    pub(super) fn toggle_comment(
        &mut self,
        block: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self
            .active_document()
            .and_then(|id| self.documents.get(&id))
            .filter(|d| !d.readonly)
        else {
            return;
        };
        let registry = &self.config_catalog.languages;
        let path = doc.path.name_path();
        let id = doc
            .language_override
            .as_deref()
            .or_else(|| doc.services.primary().map(|b| b.language.as_str()))
            .or_else(|| registry.language(path))
            .unwrap_or_else(|| vscode::language_id(path));
        let mut rules = registry
            .rules
            .get(id)
            .cloned()
            .unwrap_or_else(|| defaults(id));
        for (peer, _, language, value) in &self.comment_rules {
            if language == id && peer.strong_count() > 0 {
                rules = value.clone()
            }
        }
        for buffer in doc.services.buffers.iter().rev() {
            if let Some(config) = &buffer.providers.borrow().language_configuration
                && config["comments"].is_object()
            {
                rules = config["comments"].clone();
            }
        }
        doc.input.update(cx, |editor, cx| {
            let selection = editor.selected_range();
            if let Some(batch) = toggle(editor.text(), selection.clone(), &rules, block) {
                let reversed = editor.is_selection_reversed();
                let mut translated =
                    batch.translate(selection.start)..batch.translate(selection.end);
                // Keep both delimiters selected so a second toggle removes the pair.
                if (block || rules["lineComment"].is_null()) && batch.text.len() > batch.range.len()
                {
                    if !selection.is_empty() {
                        translated.start = selection.start;
                    } else if batch.range.end == selection.end
                        && let Some(close) = rules["blockComment"][1].as_str()
                    {
                        let cursor = translated.end.saturating_sub(close.len() + 1);
                        translated = cursor..cursor;
                    }
                }
                if batch.apply(editor, window, cx) {
                    editor.set_selected_range_with_direction(translated, reversed, cx);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Rope, Value, toggle};
    use serde_json::json;
    fn apply(source: &str, rules: &Value, block: bool) -> String {
        let batch = toggle(&Rope::from(source), 0..source.len(), rules, block).unwrap();
        let mut result = source.to_string();
        result.replace_range(batch.range, &batch.text);
        result
    }
    #[test]
    fn comment_roundtrip() {
        let source = "  one\n    two\n\n  three\n";
        for (rule, expected) in [
            (json!("//"), "  // one\n  //   two\n\n  // three\n"),
            (
                json!({"comment":"!","noIndent":true}),
                "!   one\n!     two\n\n!   three\n",
            ),
        ] {
            let rules = json!({"lineComment":rule});
            assert_eq!(apply(source, &rules, false), expected);
            assert_eq!(apply(expected, &rules, false), source);
        }
        let rules = json!({"blockComment":["<!--","-->"]});
        let commented = apply(source, &rules, true);
        assert_eq!(commented, "  <!-- one\n    two\n\n  three -->\n");
        assert_eq!(apply(&commented, &rules, true), source);
    }
}
