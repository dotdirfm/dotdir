#[path = "editing.rs"]
mod editing;
#[path = "schema.rs"]
mod schema;

use anyhow::{Context as _, Result, ensure};
use dotdir_language_protocol::{read_message, write_message};
use editing::{Cursor, description, diagnostic_range, position_offset, wire_range};
use jsonc_parser::{CollectOptions, ParseOptions, ast::Value as Ast};
use lsp_types::{Position, Range};
use schema::Schemas;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, BufRead, Write},
    sync::LazyLock,
};
use url::Url;

const DOCUMENT_LIMIT: usize = 16 * 1024 * 1024;

struct Document {
    text: String,
    jsonc: bool,
}

impl Document {
    fn parse_options(&self) -> ParseOptions {
        ParseOptions {
            allow_comments: self.jsonc,
            allow_trailing_commas: self.jsonc,
            allow_loose_object_property_names: false,
            allow_missing_commas: false,
            allow_single_quoted_strings: false,
            allow_hexadecimal_numbers: false,
            allow_unary_plus_numbers: false,
            allow_bare_decimal_point_numbers: false,
            allow_non_finite_numbers: false,
            allow_extended_string_escapes: false,
        }
    }

    fn ast(&self) -> Result<Option<Ast<'_>>, jsonc_parser::errors::ParseError> {
        Ok(jsonc_parser::parse_to_ast(
            &self.text,
            &CollectOptions::default(),
            &self.parse_options(),
        )?
        .value)
    }

    fn change(&mut self, changes: &[Value]) -> Result<()> {
        for change in changes {
            let text = change["text"]
                .as_str()
                .context("Missing JSON document edit")?;
            if let Some(range) = change.get("range").filter(|value| !value.is_null()) {
                let range: Range = serde_json::from_value(range.clone())?;
                let start =
                    position_offset(&self.text, range.start).context("Invalid JSON edit start")?;
                let end =
                    position_offset(&self.text, range.end).context("Invalid JSON edit end")?;
                ensure!(start <= end, "Invalid JSON edit range");
                ensure!(
                    self.text.len() - (end - start) + text.len() <= DOCUMENT_LIMIT,
                    "JSON document exceeds the editor service limit"
                );
                self.text.replace_range(start..end, text);
            } else {
                ensure!(
                    text.len() <= DOCUMENT_LIMIT,
                    "JSON document exceeds the editor service limit"
                );
                self.text = text.to_owned();
            }
        }
        Ok(())
    }

    fn explicit_schema(&self, ast: Option<&Ast<'_>>) -> Option<String> {
        if let Some(ast) = ast {
            return Some(
                ast.as_object()?
                    .get("$schema")?
                    .value
                    .as_string_lit()?
                    .value
                    .to_string(),
            );
        }
        // Keep the schema available while the user is still typing its document.
        static SCHEMA: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r#"(?m)^[ \t]*"\$schema"\s*:\s*("(?:\\.|[^"\\])*")"#).unwrap()
        });
        serde_json::from_str(SCHEMA.captures(&self.text)?.get(1)?.as_str()).ok()
    }
}

struct Service {
    documents: HashMap<String, Document>,
    schemas: Schemas,
}

impl Service {
    fn new() -> Self {
        Self {
            documents: HashMap::new(),
            schemas: Schemas::new(&Value::Null),
        }
    }

    fn request(&mut self, method: &str, params: &Value) -> Result<Value> {
        match method {
            "initialize" => {
                self.schemas = Schemas::new(params);
                return Ok(json!({"capabilities":{
                    "textDocumentSync": { "openClose":true, "change":2, "save":true },
                    "completionProvider":{"triggerCharacters":["\"",":"]},
                    "hoverProvider":true,
                    "diagnosticProvider":{"interFileDependencies":true,"workspaceDiagnostics":false}
                }}));
            }
            "shutdown" | "textDocument/definition" => return Ok(Value::Null),
            _ => {}
        }
        let uri = params["textDocument"]["uri"]
            .as_str()
            .context("Missing JSON document URI")?;
        let Some(document) = self.documents.get(uri) else {
            return Ok(match method {
                "textDocument/diagnostic" => json!({"kind":"full","items":[]}),
                "textDocument/completion" => json!({"isIncomplete":false,"items":[]}),
                _ => Value::Null,
            });
        };
        let url = Url::parse(uri)?;
        let ast = document.ast();
        let parsed = ast.as_ref().ok().and_then(Option::as_ref);
        let explicit = document.explicit_schema(parsed);
        let schemas = self.schemas.for_document(&url, explicit.as_deref());
        if method == "textDocument/diagnostic" {
            let diagnostics = match &ast {
                Err(error) => {
                    let range = error.range();
                    vec![diagnostic(
                        &document.text,
                        range.start..range.end,
                        1,
                        error.to_string(),
                    )]
                }
                Ok(Some(ast)) if !schemas.is_empty() => {
                    let value: Value = jsonc_parser::parse_to_serde_value(
                        &document.text,
                        &document.parse_options(),
                    )?;
                    let mut diagnostics = Vec::new();
                    let mut seen = std::collections::BTreeSet::new();
                    for schema in &schemas {
                        let validator = match self.schemas.validator(schema) {
                            Ok(validator) => validator,
                            Err(error) => {
                                diagnostics.push(diagnostic(
                                    &document.text,
                                    0..0,
                                    2,
                                    format!("Could not load JSON schema: {error:#}"),
                                ));
                                continue;
                            }
                        };
                        for error in validator
                            .iter_errors(&value)
                            .take(100 - diagnostics.len().min(100))
                        {
                            let path = error.instance_path().to_string();
                            let message = error.to_string();
                            if seen.insert((path.clone(), message.clone())) {
                                diagnostics.push(json!({
                                    "range": diagnostic_range(&document.text, ast, &path),
                                    "severity": 1,
                                    "source": "JSON Schema",
                                    "message": message,
                                }));
                            }
                        }
                        if diagnostics.len() >= 100 {
                            break;
                        }
                    }
                    diagnostics
                }
                _ => Vec::new(),
            };
            return Ok(json!({"kind":"full","items":diagnostics}));
        }
        let position: Position = serde_json::from_value(params["position"].clone())?;
        let cursor = position_offset(&document.text, position)
            .and_then(|offset| Cursor::at(&document.text, offset));
        match method {
            "textDocument/completion" => Ok(json!({"isIncomplete":false,"items": cursor
                    .map(|cursor| {
                        let candidates = self.schemas.at(&schemas, cursor.schema_path());
                        cursor.complete(&document.text, &candidates, parsed)
                    })
                    .unwrap_or_default()
            })),
            "textDocument/hover" => {
                let Some(cursor) = cursor else {
                    return Ok(Value::Null);
                };
                let Some(path) = cursor.hover_path() else {
                    return Ok(Value::Null);
                };
                let contents = self
                    .schemas
                    .at(&schemas, &path)
                    .iter()
                    .find_map(description);
                Ok(contents.map_or(Value::Null, |contents| json!({"contents":contents,"range":cursor.hover_range(&document.text)})))
            }
            _ => Ok(Value::Null),
        }
    }

    fn notify(&mut self, method: &str, params: &Value, output: &mut impl Write) -> Result<()> {
        let doc = &params["textDocument"];
        let Some(uri) = doc["uri"].as_str() else {
            return Ok(());
        };
        match method {
            "textDocument/didOpen" => {
                let text = doc["text"].as_str().context("Missing JSON document text")?;
                ensure!(
                    text.len() <= DOCUMENT_LIMIT,
                    "JSON document exceeds the editor service limit"
                );
                self.documents.insert(
                    uri.to_owned(),
                    Document {
                        text: text.to_owned(),
                        jsonc: doc["languageId"] == "jsonc",
                    },
                );
            }
            "textDocument/didChange" => {
                if let Some(document) = self.documents.get_mut(uri) {
                    let changes = params["contentChanges"]
                        .as_array()
                        .context("Missing JSON content changes")?;
                    document.change(changes)?;
                }
            }
            "textDocument/didClose" => {
                self.documents.remove(uri);
            }
            "textDocument/didSave" => {
                if self.schemas.invalidate(uri) {
                    write_message(
                        output,
                        &json!({"jsonrpc":"2.0","id":"json-schema-refresh","method":"workspace/diagnostic/refresh"}),
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn diagnostic(text: &str, offsets: std::ops::Range<usize>, severity: u8, message: String) -> Value {
    json!({"range":wire_range(text, offsets),"severity":severity,"source":"JSON","message":message})
}

pub(crate) fn serve() -> Result<()> {
    let mut service = Service::new();
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    while !input.fill_buf()?.is_empty() {
        let message = read_message(&mut input)?;
        let Some(method) = message["method"].as_str() else {
            continue;
        };
        if method == "exit" {
            break;
        }
        let params = &message["params"];
        if let Some(id) = message.get("id") {
            let reply = match service.request(method, params) {
                Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                Err(error) => {
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":format!("{error:#}")}})
                }
            };
            write_message(&mut output, &reply)?;
        } else if let Err(error) = service.notify(method, params, &mut output) {
            eprintln!("{error:#}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_completes_and_hovers_with_a_schema_in_jsonc() -> Result<()> {
        let mut service = Service::new();
        service.request("initialize", &json!({
            "initializationOptions": {
                "schemas": [{
                    "uri":"dotdir://schemas/settings", "fileMatch":["settings.json"],
                    "schema": {
                        "type":"object", "properties":{
                            "editor.profile":{"$ref":"#/$defs/profile"}
                        },
                        "$defs":{"profile":{"type":"string","enum":["default","native"],"description":"Editor profile"}}
                    }
                }]
            }
        }))?;
        let uri = "file:///test/settings.json";
        let mut out = Vec::new();
        service.notify("textDocument/didOpen", &json!({"textDocument":{
            "uri":uri,"languageId":"jsonc","text":"{\n // retained\n \"editor.profile\": \"unknown\",\n}\n"
        }}), &mut out)?;
        let diagnostics = service.request(
            "textDocument/diagnostic",
            &json!({"textDocument":{"uri":uri}}),
        )?;
        assert_eq!(diagnostics["items"].as_array().unwrap().len(), 1);
        assert_eq!(diagnostics["items"][0]["source"], "JSON Schema");
        assert_eq!(diagnostics["items"][0]["range"]["start"]["line"], 2);
        let hover = service.request(
            "textDocument/hover",
            &json!({"textDocument":{"uri":uri},"position":{"line":2,"character":6}}),
        )?;
        assert_eq!(hover["contents"]["value"], "Editor profile");
        service.notify(
            "textDocument/didChange",
            &json!({
                "textDocument":{"uri":uri},
                "contentChanges":[{"text":"{\n \"editor.profile\": \"na"}]
            }),
            &mut out,
        )?;
        let completion = service.request(
            "textDocument/completion",
            &json!({"textDocument":{"uri":uri},"position":{"line":1,"character":22}}),
        )?;
        assert_eq!(completion["items"][0]["label"], "native");
        Ok(())
    }
}
