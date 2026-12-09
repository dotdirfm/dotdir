use jsonc_parser::{ast::Value as Ast, common::Ranged};
use lsp_types::Position;
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::BTreeMap, ops::Range, sync::LazyLock};

enum Slot {
    Key,
    Colon(String),
    Value(String),
    After,
    Item(usize),
}

struct Frame {
    segment: Option<String>,
    slot: Slot,
    keys: Vec<String>,
}

pub(super) struct Cursor {
    path: Vec<String>,
    range: Range<usize>,
    prefix: String,
    token: Option<String>,
    key: bool,
    has_colon: bool,
    existing: Vec<String>,
}

impl Cursor {
    pub fn at(text: &str, offset: usize) -> Option<Self> {
        static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r#"(?s)//[^\r\n]*|/\*.*?(?:\*/|$)|"(?:\\.|[^"\\\r\n])*"?|[{}\[\]:,]|[^\s{}\[\]:,"]+"#,
        ).unwrap()
        });
        let mut frames: Vec<Frame> = Vec::new();
        let mut active = None;
        for token in TOKENS.find_iter(text) {
            if token.start() > offset {
                break;
            }
            let value = token.as_str();
            let comment = value.starts_with("//") || value.starts_with("/*");
            let delimiter = matches!(value, "{" | "[" | "}" | "]" | "," | ":");
            if token.end() > offset || token.end() == offset && !delimiter {
                if comment {
                    return None;
                }
                if !delimiter {
                    active = Some(token);
                }
                break;
            }
            if comment {
                continue;
            }
            match value {
                "{" | "[" => {
                    let segment = frames.last_mut().and_then(|frame| match &frame.slot {
                        Slot::Value(key) => {
                            let key = key.clone();
                            frame.slot = Slot::After;
                            Some(key)
                        }
                        Slot::Item(index) => Some(index.to_string()),
                        _ => None,
                    });
                    let slot = if value == "{" {
                        Slot::Key
                    } else {
                        Slot::Item(0)
                    };
                    frames.push(Frame {
                        segment,
                        slot,
                        keys: Vec::new(),
                    });
                }
                "}" | "]" => {
                    frames.pop();
                }
                ":" => {
                    if let Some(frame) = frames.last_mut()
                        && let Slot::Colon(key) = &frame.slot
                    {
                        frame.slot = Slot::Value(key.clone());
                    }
                }
                "," => {
                    if let Some(frame) = frames.last_mut() {
                        frame.slot = match frame.slot {
                            Slot::Item(index) => Slot::Item(index + 1),
                            _ => Slot::Key,
                        };
                    }
                }
                other => {
                    if let Some(frame) = frames.last_mut() {
                        match frame.slot {
                            Slot::Key => {
                                let key = token_value(other);
                                frame.slot = Slot::Colon(key.clone());
                                frame.keys.push(key);
                            }
                            Slot::Value(_) => frame.slot = Slot::After,
                            _ => {}
                        }
                    }
                }
            }
        }
        let mut path: Vec<_> = frames
            .iter()
            .filter_map(|frame| frame.segment.clone())
            .collect();
        let key = match frames.last().map(|frame| &frame.slot) {
            Some(Slot::Key) => true,
            Some(Slot::Value(name)) => {
                path.push(name.clone());
                false
            }
            Some(Slot::Item(index)) => {
                path.push(index.to_string());
                false
            }
            Some(Slot::Colon(_) | Slot::After) => return None,
            None => false,
        };
        let range = active
            .as_ref()
            .map_or(offset..offset, |token| token.range());
        let prefix = token_value(&text[range.start..offset.min(range.end)]);
        let has_colon = text[range.end..].trim_start().starts_with(':');
        let existing = if key {
            frames
                .last()
                .map(|frame| frame.keys.clone())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Some(Self {
            path,
            range,
            prefix,
            token: active.map(|token| token_value(token.as_str())),
            key,
            has_colon,
            existing,
        })
    }

    pub fn schema_path(&self) -> &[String] {
        &self.path
    }

    pub fn hover_path(&self) -> Option<Vec<String>> {
        let token = self.token.as_ref()?;
        let mut path = self.path.clone();
        if self.key {
            path.push(token.clone());
        }
        Some(path)
    }

    pub fn hover_range(&self, text: &str) -> Value {
        wire_range(text, self.range.clone())
    }

    pub fn complete(&self, text: &str, schemas: &[Value]) -> Vec<Value> {
        let range = wire_range(text, self.range.clone());
        let prefix = self.prefix.to_ascii_lowercase();
        let mut candidates = BTreeMap::<String, Value>::new();
        for schema in schemas {
            if self.key {
                let Some(properties) = schema["properties"].as_object() else {
                    continue;
                };
                for (name, spec) in properties {
                    if !name.to_ascii_lowercase().starts_with(&prefix)
                        || (self.existing.iter().any(|key| key == name)
                            && self.token.as_deref() != Some(name))
                    {
                        continue;
                    }
                    let mut replacement = Value::String(name.clone()).to_string();
                    if !self.has_colon {
                        replacement.push_str(": ");
                        replacement.push_str(&suggested_value(spec).to_string());
                    }
                    candidates
                        .entry(name.clone())
                        .or_insert_with(|| Self::item(&range, name, &replacement, spec, 10));
                }
            } else {
                for value in values(schema) {
                    let replacement = value.to_string();
                    let label = value.as_str().unwrap_or(&replacement).to_owned();
                    candidates
                        .entry(label.clone())
                        .or_insert_with(|| Self::item(&range, &label, &replacement, schema, 12));
                }
            }
        }
        if !self.key && candidates.is_empty() {
            for keyword in ["false", "null", "true"] {
                candidates.insert(
                    keyword.into(),
                    Self::item(&range, keyword, keyword, &Value::Null, 14),
                );
            }
        }
        candidates
            .into_iter()
            .filter(|(label, _)| label.to_ascii_lowercase().starts_with(&prefix))
            .take(200)
            .map(|(_, item)| item)
            .collect()
    }

    fn item(range: &Value, label: &str, replacement: &str, schema: &Value, kind: u8) -> Value {
        json!({
            "label": label,
            "kind": kind,
            "filterText": replacement,
            "documentation": description(schema),
            "textEdit": { "range": range, "newText": replacement }
        })
    }
}

fn token_value(token: &str) -> String {
    if token.starts_with('"') {
        serde_json::from_str::<String>(token).unwrap_or_else(|_| token.trim_matches('"').into())
    } else {
        token.to_owned()
    }
}

fn values(schema: &Value) -> Vec<Value> {
    let mut values: Vec<_> = schema
        .get("const")
        .into_iter()
        .chain(schema["enum"].as_array().into_iter().flatten())
        .chain(schema["examples"].as_array().into_iter().flatten())
        .chain(schema.get("default"))
        .cloned()
        .collect();
    if values.is_empty() && schema["type"] == "boolean" {
        values.extend([json!(false), json!(true)]);
    }
    values
}

fn suggested_value(schema: &Value) -> Value {
    schema
        .get("default")
        .cloned()
        .or_else(|| values(schema).into_iter().next())
        .unwrap_or_else(|| match schema["type"].as_str() {
            Some("object") => json!({}),
            Some("array") => json!([]),
            Some("number" | "integer") => json!(0),
            Some("null") => Value::Null,
            _ => json!(""),
        })
}

pub(super) fn description(schema: &Value) -> Option<Value> {
    if let Some(markdown) = schema["markdownDescription"].as_str() {
        Some(json!({"kind":"markdown","value":markdown}))
    } else {
        schema["description"]
            .as_str()
            .map(|text| json!({"kind":"plaintext","value":text}))
    }
}

pub(super) fn at_path<'a, 'text>(
    mut node: &'a Ast<'text>,
    path: &[String],
) -> Option<&'a Ast<'text>> {
    for key in path {
        node = match node {
            Ast::Object(object) => &object.get(key)?.value,
            Ast::Array(array) => array.elements.get(key.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(node)
}

pub(super) fn diagnostic_offsets(document: &Ast<'_>, pointer: &str) -> std::ops::Range<usize> {
    let mut path: Vec<_> = pointer
        .split('/')
        .skip(1)
        .map(|key| key.replace("~1", "/").replace("~0", "~"))
        .collect();
    while at_path(document, &path).is_none() {
        path.pop();
    }
    let node = at_path(document, &path).unwrap_or(document);
    let span = node.range();
    let end = match node {
        Ast::Object(_) | Ast::Array(_) => (span.start + 1).min(span.end),
        _ => span.end,
    };
    span.start..end
}

pub(super) fn diagnostic_range(text: &str, document: &Ast<'_>, pointer: &str) -> Value {
    wire_range(text, diagnostic_offsets(document, pointer))
}

pub(super) fn position_offset(text: &str, position: Position) -> Option<usize> {
    let mut start = 0;
    for _ in 0..position.line {
        start += text[start..].find('\n')? + 1;
    }
    let line = text[start..].split('\n').next()?.trim_end_matches('\r');
    let mut units = 0;
    for (offset, ch) in line.char_indices() {
        if units == position.character {
            return Some(start + offset);
        }
        units += ch.len_utf16() as u32;
        if units > position.character {
            return None;
        }
    }
    (units == position.character).then_some(start + line.len())
}

pub(super) fn wire_range(text: &str, offsets: Range<usize>) -> Value {
    let position = |offset: usize| {
        let offset = offset.min(text.len());
        let end = (0..=offset)
            .rev()
            .find(|&at| text.is_char_boundary(at))
            .unwrap_or(0);
        let prefix = &text[..end];
        let line = prefix.bytes().filter(|&b| b == b'\n').count();
        let character = prefix
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .encode_utf16()
            .count();
        json!({"line":line,"character":character})
    };
    json!({"start":position(offsets.start),"end":position(offsets.end)})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_tracks_nested_incomplete_input_and_replaces_the_token() {
        let text = "{ \"items\": [ { \"st\" } ] }";
        let offset = text.find("st").unwrap() + 2;
        let cursor = Cursor::at(text, offset).unwrap();
        assert_eq!(cursor.schema_path(), ["items", "0"]);
        assert_eq!(&text[cursor.range.clone()], "\"st\"");
        let items = cursor.complete(
            text,
            &[json!({"properties":{"style":{"enum":["dark"]},"count":{"type":"number"}}})],
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["textEdit"]["newText"], "\"style\": \"dark\"");
    }

    #[test]
    fn completion_hides_keys_already_used_in_an_incomplete_object() {
        let text = "{ \"a\": 1, \"b\": 2, \"\" }";
        let offset = text.find("\"\"").unwrap() + 1;
        let cursor = Cursor::at(text, offset).unwrap();
        assert!(cursor.key);
        let items = cursor.complete(text, &[json!({"properties":{"a":{},"b":{},"c":{}}})]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["label"], "c");
    }

    #[test]
    fn respects_utf16_and_comments() {
        let text = "{\r\n  \"😀\": // no suggestions\r\n}";
        assert_eq!(
            position_offset(text, Position::new(1, 5)),
            Some(text.find("😀").unwrap() + 4)
        );
        assert!(position_offset(text, Position::new(1, 4)).is_none());
        assert!(Cursor::at(text, text.find("no suggestions").unwrap()).is_none());
    }
}
