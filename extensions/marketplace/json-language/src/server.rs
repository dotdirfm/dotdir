#[path = "editing.rs"]
mod editing;
#[path = "schema.rs"]
mod schema;

use anyhow::{Context as _, Result, ensure};
use dotdir_language_protocol::{read_message, write_message};
use editing::{
    Cursor, description, diagnostic_offsets, diagnostic_range, position_offset, wire_range,
};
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
    jsonl: bool,
}

impl Document {
    fn parse_options(&self) -> ParseOptions {
        dotdir_json_syntax::options(self.jsonc)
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
            return dotdir_json_syntax::schema_uri(ast);
        }
        // Keep the schema available while the user is still typing its document.
        static SCHEMA: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r#"(?m)^[ \t]*"\$schema"\s*:\s*("(?:\\.|[^"\\])*")"#).unwrap()
        });
        serde_json::from_str(SCHEMA.captures(&self.text)?.get(1)?.as_str()).ok()
    }
}

/// Validate the resolved schema URL even when `$schema` uses a relative path.
/// Without this, the draft-07 meta-schema reports the author's relative path as
/// an invalid `uri` format.
fn absolutize_schema_reference(value: &mut Value, document: &Url, explicit: Option<&str>) {
    let Some(explicit) = explicit else {
        return;
    };
    if Url::parse(explicit).is_ok() {
        return;
    }
    let Ok(resolved) = document.join(explicit) else {
        return;
    };
    if let Some(field) = value.get_mut("$schema")
        && field.is_string()
    {
        *field = Value::String(resolved.to_string());
    }
}

#[cfg(feature = "wasm")]
const SYNTAX_GUEST: &[u8] = include_bytes!(concat!(
    env!("OUT_DIR"),
    "/wasm32-unknown-unknown/release/dotdir_json_syntax.wasm"
));

struct Service {
    #[cfg(feature = "wasm")]
    syntax: dotdir_wasm::Plugin,
    documents: HashMap<String, Document>,
    schemas: Schemas,
}

impl Service {
    fn new() -> Result<Self> {
        Ok(Self {
            #[cfg(feature = "wasm")]
            syntax: dotdir_wasm::Runtime::new(None)?.compile(SYNTAX_GUEST)?,
            documents: HashMap::new(),
            schemas: Schemas::new(&Value::Null),
        })
    }

    fn inspect<'a>(
        &self,
        document: &'a Document,
    ) -> Result<(dotdir_json_syntax::Report, Option<Ast<'a>>)> {
        #[cfg(feature = "wasm")]
        {
            let bytes = self.syntax.call(
                document.text.as_bytes(),
                u32::from(document.jsonc),
                &self.syntax.token(),
            )?;
            Ok((serde_json::from_slice(&bytes)?, None))
        }
        #[cfg(not(feature = "wasm"))]
        Ok(dotdir_json_syntax::inspect_with_ast(
            &document.text,
            document.jsonc,
        ))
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
        if document.jsonl && method == "textDocument/diagnostic" {
            return Ok(json!({
                "kind":"full",
                "items": jsonl_diagnostics(&mut self.schemas, document, &url)?
            }));
        }
        if method == "textDocument/diagnostic" {
            let (report, parsed) = self.inspect(document)?;
            let mut diagnostics: Vec<_> = report
                .issues
                .into_iter()
                .map(|issue| diagnostic(&document.text, issue.start..issue.end, 1, issue.message))
                .collect();
            // The guest cannot open files or access the network. The host
            // only needs an AST here to locate schema validation errors.
            if report.valid {
                let explicit = report.schema;
                let schemas = self.schemas.for_document(&url, explicit.as_deref());
                if !schemas.is_empty() {
                    let ast = match parsed {
                        Some(ast) => ast,
                        None => document.ast()?.context("Missing syntax tree")?,
                    };
                    let mut value: Value = jsonc_parser::parse_to_serde_value(
                        &document.text,
                        &document.parse_options(),
                    )?;
                    // The meta-schema for draft-07 requires an absolute URI,
                    // while editors commonly write a relative schema path.
                    absolutize_schema_reference(&mut value, &url, explicit.as_deref());
                    let mut seen = std::collections::BTreeSet::new();
                    for schema in &schemas {
                        let validator = match self.schemas.validator(schema) {
                            Ok(validator) => validator,
                            Err(error) => {
                                diagnostics.push(diagnostic(
                                    &document.text,
                                    0..0,
                                    2,
                                    crate::tr!(
                                        "server-request-could-not-load-json-schema",
                                        error = format!("{error:#}")
                                    ),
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
                                    "range": diagnostic_range(&document.text, &ast, &path),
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
                }
            }
            return Ok(json!({"kind":"full","items":diagnostics}));
        }
        let ast: Result<Option<Ast<'_>>, _> = if document.jsonl {
            Ok(None)
        } else {
            document.ast()
        };
        let parsed = ast.as_ref().ok().and_then(Option::as_ref);
        let explicit = if document.jsonl {
            None
        } else {
            document.explicit_schema(parsed)
        };
        let schemas = self.schemas.for_document(&url, explicit.as_deref());
        let position: Position = serde_json::from_value(params["position"].clone())?;
        let (cursor, source, line) = if document.jsonl {
            let Some(offset) = position_offset(&document.text, position) else {
                return Ok(Value::Null);
            };
            let line_start = document.text[..offset]
                .rfind('\n')
                .map_or(0, |index| index + 1);
            let line_end = document.text[offset..]
                .find('\n')
                .map_or(document.text.len(), |index| offset + index);
            let line = document.text[line_start..line_end].trim_end_matches('\r');
            (
                Cursor::at(line, offset - line_start),
                line,
                Some(position.line),
            )
        } else {
            (
                position_offset(&document.text, position)
                    .and_then(|offset| Cursor::at(&document.text, offset)),
                document.text.as_str(),
                None,
            )
        };
        match method {
            "textDocument/completion" => {
                let mut items = cursor
                    .map(|cursor| {
                        let candidates = self.schemas.at(&schemas, cursor.schema_path());
                        cursor.complete(source, &candidates)
                    })
                    .unwrap_or_default();
                if let Some(line) = line {
                    shift_completion_lines(&mut items, line);
                }
                Ok(json!({"isIncomplete":false,"items":items}))
            }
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
                Ok(contents.map_or(Value::Null, |contents| {
                    let mut range = cursor.hover_range(source);
                    if let Some(line) = line {
                        shift_range(&mut range, line);
                    }
                    json!({"contents":contents,"range":range})
                }))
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
                        jsonl: uri.ends_with(".jsonl") || uri.ends_with(".ndjson"),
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

fn duplicate_keys_at(text: &str, value: &Ast<'_>, base: usize) -> Vec<Value> {
    dotdir_json_syntax::duplicates(value)
        .into_iter()
        .map(|issue| diagnostic(text, base + issue.start..base + issue.end, 1, issue.message))
        .collect()
}

fn jsonl_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut offset = 0;
    text.split_inclusive('\n').map(move |line| {
        let start = offset;
        offset += line.len();
        let line = line.strip_suffix('\n').unwrap_or(line);
        (start, line.strip_suffix('\r').unwrap_or(line))
    })
}

fn shift_completion_lines(items: &mut [Value], line: u32) {
    for item in items {
        if let Some(range) = item
            .get_mut("textEdit")
            .and_then(|edit| edit.get_mut("range"))
        {
            shift_range(range, line);
        }
    }
}

fn shift_range(range: &mut Value, line: u32) {
    for key in ["start", "end"] {
        if let Some(value) = range[key]["line"].as_u64() {
            range[key]["line"] = json!(value + u64::from(line));
        }
    }
}

fn jsonl_diagnostics(schemas: &mut Schemas, document: &Document, url: &Url) -> Result<Vec<Value>> {
    let associations = schemas.for_document(url, None);
    let options = document.parse_options();
    let mut diagnostics = Vec::new();
    for (base, line) in jsonl_lines(&document.text) {
        if line.trim().is_empty() {
            continue;
        }
        let ast = match jsonc_parser::parse_to_ast(line, &CollectOptions::default(), &options) {
            Ok(ast) => ast.value,
            Err(error) => {
                let range = error.range();
                diagnostics.push(diagnostic(
                    &document.text,
                    base + range.start..base + range.end,
                    1,
                    error.to_string(),
                ));
                continue;
            }
        };
        let Some(ast) = ast else {
            continue;
        };
        diagnostics.extend(duplicate_keys_at(&document.text, &ast, base));
        if associations.is_empty() {
            continue;
        }
        let value: Value = jsonc_parser::parse_to_serde_value(line, &options)?;
        let mut seen = std::collections::BTreeSet::new();
        for schema in &associations {
            let validator = match schemas.validator(schema) {
                Ok(validator) => validator,
                Err(error) => {
                    if diagnostics.len() < 100 {
                        diagnostics.push(diagnostic(
                            &document.text,
                            base..base,
                            2,
                            crate::tr!(
                                "server-jsonl-diagnostics-could-not-load-json-schema",
                                error = format!("{error:#}")
                            ),
                        ));
                    }
                    continue;
                }
            };
            for error in validator.iter_errors(&value).take(100) {
                let path = error.instance_path().to_string();
                let message = error.to_string();
                if seen.insert((path.clone(), message.clone())) {
                    let offsets = diagnostic_offsets(&ast, &path);
                    diagnostics.push(diagnostic(
                        &document.text,
                        base + offsets.start..base + offsets.end,
                        1,
                        message,
                    ));
                }
                if diagnostics.len() >= 100 {
                    break;
                }
            }
        }
    }
    Ok(diagnostics)
}

pub(crate) fn serve() -> Result<()> {
    let mut service = Service::new()?;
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

    fn duplicate_a_message() -> &'static str {
        match dotdir_i18n::locale() {
            "ru" => "Повторяющийся ключ объекта «a».",
            "zh-CN" => "对象键“a”重复。",
            _ => "Duplicate object key \"a\".",
        }
    }

    #[test]
    fn syntax_keeps_jsonc_and_utf16_locations() -> Result<()> {
        let mut service = Service::new()?;
        let uri = "file:///example.jsonc";
        let text = r#"{"🦀":1,"a":2,"a":3, /* note */ }"#;
        service.documents.insert(
            uri.into(),
            Document {
                text: text.into(),
                jsonc: true,
                jsonl: false,
            },
        );
        let params = json!({"textDocument":{"uri":uri}});
        let report = service.request("textDocument/diagnostic", &params)?;
        let items = report["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["message"], duplicate_a_message());
        let prefix = &text[..text.rfind("\"a\"").unwrap()];
        assert_eq!(
            items[0]["range"]["start"]["character"],
            prefix.encode_utf16().count()
        );
        service.documents.get_mut(uri).unwrap().jsonc = false;
        let strict = service.request("textDocument/diagnostic", &params)?;
        assert_ne!(strict, report);
        assert_eq!(strict["items"].as_array().unwrap().len(), 1);
        Ok(())
    }

    #[cfg(feature = "wasm")]
    #[test]
    #[ignore = "measures cold compilation and repeated syntax requests"]
    fn measure_syntax() -> Result<()> {
        use std::{hint::black_box, time::Instant};
        fn rss() -> Option<usize> {
            let output = std::process::Command::new("ps")
                .args(["-o", "rss=", "-p", &std::process::id().to_string()])
                .output()
                .ok()?;
            std::str::from_utf8(&output.stdout)
                .ok()?
                .trim()
                .parse()
                .ok()
        }
        let cache = tempfile::tempdir()?;
        let runtime = dotdir_wasm::Runtime::new(Some(cache.path()))?;
        let before = rss();
        let start = Instant::now();
        drop(runtime.compile(SYNTAX_GUEST)?);
        let cold = start.elapsed();
        let start = Instant::now();
        let plugin = runtime.compile(SYNTAX_GUEST)?;
        let warm = start.elapsed();
        assert!(runtime.hits() > 0);
        let sample = r#"{"a":1,"a":2,"tags":["🦀","b"],"valid":true}"#;
        let text = format!("[{}]", vec![sample; 64].join(","));
        let call = || -> Result<dotdir_json_syntax::Report> {
            Ok(serde_json::from_slice(&plugin.call(
                text.as_bytes(),
                0,
                &plugin.token(),
            )?)?)
        };
        assert_eq!(dotdir_json_syntax::inspect(&text, false), call()?);
        let start = Instant::now();
        for _ in 0..100 {
            black_box(call()?);
        }
        let guest = start.elapsed() / 100;
        let start = Instant::now();
        for _ in 0..100 {
            black_box(dotdir_json_syntax::inspect(&text, false));
        }
        let native = start.elapsed() / 100;
        let live = rss();
        drop(plugin);
        assert_eq!(runtime.active(), 0);
        drop(runtime);
        eprintln!(
            "{} byte guest, {} byte input, cold {cold:?}, warm {warm:?}, guest {guest:?}, native {native:?}, RSS KiB before {before:?} loaded {live:?} unloaded {:?}",
            SYNTAX_GUEST.len(),
            text.len(),
            rss()
        );
        // Measure in one process. A fresh runtime per cycle also catches
        // engine, cache and worker lifetime leaks across provider restarts.
        for cycle in 1..=1000 {
            let runtime = dotdir_wasm::Runtime::new(Some(cache.path()))?;
            let plugin = runtime.compile(SYNTAX_GUEST)?;
            assert!(runtime.hits() > 0);
            black_box(plugin.call(text.as_bytes(), 0, &plugin.token())?);
            assert_eq!(runtime.active(), 0);
            drop(plugin);
            drop(runtime);
            if matches!(
                cycle,
                1 | 10 | 25 | 50 | 100 | 200 | 250 | 255 | 256 | 260 | 275 | 300 | 500 | 750 | 1000
            ) {
                eprintln!("after {cycle} reloads, RSS KiB {:?}", rss());
            }
        }
        Ok(())
    }

    #[test]
    fn validates_completes_and_hovers_with_a_schema_in_jsonc() -> Result<()> {
        let mut service = Service::new()?;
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

    #[test]
    fn reports_duplicate_keys_and_hides_used_keys_from_completion() -> Result<()> {
        let mut service = Service::new()?;
        service.request(
            "initialize",
            &json!({
                "initializationOptions": {
                    "trusted": true,
                    "schemas": [{
                        "uri":"dotdir://schemas/test",
                        "fileMatch":["test.json"],
                        "schema":{"type":"object","properties":{"a":{},"b":{},"c":{}}}
                    }]
                }
            }),
        )?;
        let uri = "file:///test/test.json";
        let mut out = Vec::new();
        service.notify(
            "textDocument/didOpen",
            &json!({"textDocument":{
                "uri":uri,"languageId":"json","text":"{\"a\": 1, \"a\": 2, \"b\": 3}"
            }}),
            &mut out,
        )?;
        let diagnostics = service.request(
            "textDocument/diagnostic",
            &json!({"textDocument":{"uri":uri}}),
        )?;
        assert_eq!(diagnostics["items"].as_array().unwrap().len(), 1);
        assert_eq!(diagnostics["items"][0]["source"], "JSON");
        assert_eq!(diagnostics["items"][0]["message"], duplicate_a_message());

        let text = "{\"a\": 1, \"b\": 2, \"\"}";
        let offset = text.find("\"\"").unwrap() + 1;
        service.notify(
            "textDocument/didChange",
            &json!({
                "textDocument":{"uri":uri},
                "contentChanges":[{"text":text}]
            }),
            &mut out,
        )?;
        let completion = service.request(
            "textDocument/completion",
            &json!({
                "textDocument":{"uri":uri},
                "position":{"line":0,"character":offset}
            }),
        )?;
        let labels: Vec<_> = completion["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect();
        assert_eq!(labels, ["c"]);
        Ok(())
    }

    #[test]
    fn jsonl_reports_duplicate_keys_and_completes_per_line() -> Result<()> {
        let mut service = Service::new()?;
        service.request(
            "initialize",
            &json!({
                "initializationOptions": {
                    "trusted": true,
                    "schemas": [{
                        "uri":"dotdir://schemas/test",
                        "fileMatch":["*.jsonl"],
                        "schema":{"type":"object","properties":{"a":{},"b":{},"c":{}}}
                    }]
                }
            }),
        )?;
        let uri = "file:///test/data.jsonl";
        let mut out = Vec::new();
        service.notify(
            "textDocument/didOpen",
            &json!({"textDocument":{
                "uri":uri,"languageId":"json","text":"{\"a\": 1, \"a\": 2}\n{\"b\": 3}\n"
            }}),
            &mut out,
        )?;
        let diagnostics = service.request(
            "textDocument/diagnostic",
            &json!({"textDocument":{"uri":uri}}),
        )?;
        let items = diagnostics["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["message"], duplicate_a_message());
        assert_eq!(items[0]["range"]["start"]["line"], 0);

        let text = "{\"a\": 1}\n{\"b\": 3, \"\"}\n";
        let offset = text.find("\"\"}").unwrap() + 1;
        service.notify(
            "textDocument/didChange",
            &json!({
                "textDocument":{"uri":uri},
                "contentChanges":[{"text":text}]
            }),
            &mut out,
        )?;
        let completion = service.request(
            "textDocument/completion",
            &json!({
                "textDocument":{"uri":uri},
                "position":{"line":1,"character":offset - text.find('\n').unwrap() - 1}
            }),
        )?;
        let items = completion["items"].as_array().unwrap();
        let labels: Vec<_> = items
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect();
        assert_eq!(labels, ["a", "c"]);
        assert_eq!(items[0]["textEdit"]["range"]["start"]["line"], 1);
        Ok(())
    }

    #[test]
    fn relative_schema_reference_validates_against_a_local_meta_schema() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{
                "$schema": "http://json-schema.org/draft-07/schema#",
                "$id": "https://example.invalid/meta",
                "type": "object",
                "properties": {
                    "$schema": {"type": "string", "format": "uri"},
                    "type": {"type": "string"}
                }
            }"#,
        )?;
        let mut service = Service::new()?;
        service.request(
            "initialize",
            &json!({
                "rootUri": Url::from_directory_path(dir.path().canonicalize()?)
                    .unwrap()
                    .to_string(),
                "initializationOptions": {"trusted": true, "schemas": [], "extensionRoots": []}
            }),
        )?;
        let uri = Url::from_file_path(dir.path().join("schema.json"))
            .unwrap()
            .to_string();
        let mut out = Vec::new();
        service.notify(
            "textDocument/didOpen",
            &json!({"textDocument":{
                "uri": uri,
                "languageId": "json",
                "text": "{\n  \"$schema\": \"./meta.json\",\n  \"type\": 4\n}"
            }}),
            &mut out,
        )?;
        let diagnostics = service.request(
            "textDocument/diagnostic",
            &json!({"textDocument":{"uri":uri}}),
        )?;
        let items = diagnostics["items"].as_array().unwrap();
        assert!(items.iter().all(|item| {
            !item["message"]
                .as_str()
                .unwrap()
                .contains("is not a \"uri\"")
        }));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["range"]["start"]["line"], 2);
        Ok(())
    }
}
