//! Local JSON Schema support for the native YAML server.
//!
//! `rlsp-yaml` intentionally rejects relative and `file:` schema URLs. This
//! companion server adds the editor features that need them: validation,
//! enum completion and schema hover for trusted local projects.

use anyhow::{Context as _, Result};
use globset::{GlobBuilder, GlobMatcher};
use rlsp_yaml_parser::{Node, Span, loader};
use serde_json::{Map, Value};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tower_lsp::{
    Client, LanguageServer, LspService, Server,
    jsonrpc::Result as RpcResult,
    lsp_types::{
        CompletionItem, CompletionItemKind, CompletionOptions, CompletionParams,
        CompletionResponse, CompletionTextEdit, Diagnostic, DiagnosticSeverity,
        DidChangeConfigurationParams, DidChangeTextDocumentParams, DidCloseTextDocumentParams,
        DidOpenTextDocumentParams, DidSaveTextDocumentParams, Hover, HoverContents, HoverParams,
        HoverProviderCapability, InitializeParams, InitializeResult, MarkupContent, MarkupKind,
        Position, Range, ServerCapabilities, ServerInfo, TextDocumentSyncCapability,
        TextDocumentSyncKind, TextEdit, Url,
    },
};

const MODELINE: &str = "# yaml-language-server: $schema=";
const SCHEMA_LIMIT: u64 = 5 * 1024 * 1024;

#[derive(Clone)]
struct Document {
    text: String,
    version: i32,
}

struct Association {
    matcher: GlobMatcher,
    schema: PathBuf,
}

#[derive(Default)]
struct Settings {
    associations: Vec<Association>,
}

struct Backend {
    client: Client,
    root: Mutex<Option<PathBuf>>,
    documents: Mutex<HashMap<Url, Document>>,
    settings: Mutex<Settings>,
    validators: Mutex<HashMap<PathBuf, Arc<jsonschema::Validator>>>,
}

impl Backend {
    fn new(client: Client) -> Self {
        Self {
            client,
            root: Mutex::new(None),
            documents: Mutex::new(HashMap::new()),
            settings: Mutex::new(Settings::default()),
            validators: Mutex::new(HashMap::new()),
        }
    }

    async fn validate(&self, uri: &Url) {
        let Some((text, version)) = self
            .documents
            .lock()
            .ok()
            .and_then(|documents| documents.get(uri).cloned())
            .map(|document| (document.text, document.version))
        else {
            return;
        };
        let diagnostics = self.diagnostics(uri, &text).await;
        self.client
            .publish_diagnostics(uri.clone(), diagnostics, Some(version))
            .await;
    }

    async fn diagnostics(&self, uri: &Url, text: &str) -> Vec<Diagnostic> {
        let Ok(documents) = loader::load(text) else {
            return Vec::new();
        };
        let Some(document) = documents.first() else {
            return Vec::new();
        };
        let Some(schema_path) = self.schema_path(uri, text) else {
            return Vec::new();
        };
        let validator = match self.validator(&schema_path) {
            Ok(validator) => validator,
            Err(error) => {
                self.client
                    .log_message(
                        tower_lsp::lsp_types::MessageType::WARNING,
                        crate::tr!(
                            "schema-server-diagnostics-yaml-schema",
                            error = format!("{error:#}")
                        ),
                    )
                    .await;
                return Vec::new();
            }
        };
        let (value, spans) = value_and_spans(document);
        let mut diagnostics = Vec::new();
        for error in validator.iter_errors(&value).take(100) {
            let path = error.instance_path().to_string();
            let span = spans
                .get(&path)
                .copied()
                .unwrap_or(Span { start: 0, end: 0 });
            let mut diagnostic = Diagnostic::new(
                range(text, span),
                Some(DiagnosticSeverity::ERROR),
                None,
                Some(tr_static!("schema-server-diagnostics-yaml-schema-127").into()),
                error.to_string(),
                None,
                None,
            );
            diagnostic.data =
                Some(serde_json::json!({"schema": schema_path.display().to_string()}));
            diagnostics.push(diagnostic);
        }
        diagnostics
    }

    fn schema_path(&self, uri: &Url, text: &str) -> Option<PathBuf> {
        if let Some(raw) = modeline(text) {
            if raw.eq_ignore_ascii_case("none") {
                return None;
            }
            if is_remote(&raw) {
                return None;
            }
            return resolve_local(&raw, uri);
        }
        let document = uri.to_file_path().ok()?;
        let root = self.root.lock().ok().and_then(|root| root.clone());
        let settings = self.settings.lock().ok()?;
        settings
            .associations
            .iter()
            .find(|association| association.matches(&document, root.as_deref()))
            .map(|association| association.schema.clone())
    }

    fn validator(&self, path: &Path) -> Result<Arc<jsonschema::Validator>> {
        let path = path.canonicalize()?;
        if let Some(validator) = self
            .validators
            .lock()
            .ok()
            .and_then(|validators| validators.get(&path).cloned())
        {
            return Ok(validator);
        }
        let validator = load_validator(&path)?;
        if let Ok(mut validators) = self.validators.lock() {
            if validators.len() >= 64 {
                validators.clear();
            }
            validators.insert(path, validator.clone());
        }
        Ok(validator)
    }

    fn schema_for<'a>(
        &self,
        uri: &Url,
        text: &str,
        offset: usize,
    ) -> Option<(Value, HashMap<String, Span>, String)> {
        let documents = loader::load(text).ok()?;
        let document = documents.first()?;
        let path = self.schema_path(uri, text)?;
        let schema: Value =
            serde_json::from_slice(&fs::read(path.canonicalize().ok()?).ok()?).ok()?;
        let (_, spans) = value_and_spans(document);
        let (pointer, _) = node_at(&document.root, offset, "")?;
        Some((schema, spans, pointer))
    }

    fn completion(&self, uri: &Url, text: &str, position: Position) -> Option<CompletionResponse> {
        let offset = offset_at(text, position);
        let (schema, spans, pointer) = self.schema_for(uri, text, offset)?;
        let schema = schema_at(&schema, &pointer)?;
        let mut values = Vec::new();
        collect_enums(schema, &mut values);
        let mut seen = std::collections::HashSet::new();
        values.retain(|value| seen.insert(value.clone()));
        let span = spans.get(&pointer).copied();
        let range = span.map_or(Range::new(position, position), |span| range(text, span));
        let items = values
            .into_iter()
            .map(|value| {
                let mut item = CompletionItem::new_simple(
                    value.clone(),
                    tr_static!("schema-server-completion-yaml-schema-value").into(),
                );
                item.kind = Some(CompletionItemKind::VALUE);
                item.text_edit = Some(CompletionTextEdit::Edit(TextEdit::new(range, value)));
                item
            })
            .collect::<Vec<_>>();
        Some(CompletionResponse::Array(items))
    }

    fn hover(&self, uri: &Url, text: &str, position: Position) -> Option<Hover> {
        let offset = offset_at(text, position);
        let (schema, spans, pointer) = self.schema_for(uri, text, offset)?;
        let schema = schema_at(&schema, &pointer)?;
        let value = schema["description"]
            .as_str()
            .or_else(|| schema["title"].as_str())?
            .to_owned();
        let range = spans.get(&pointer).copied().map(|span| range(text, span));
        Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            }),
            range,
        })
    }
}

impl Association {
    fn matches(&self, document: &Path, root: Option<&Path>) -> bool {
        if self.matcher.is_match(document) {
            return true;
        }
        if let Some(root) = root
            && let Ok(relative) = document.strip_prefix(root)
            && self.matcher.is_match(relative)
        {
            return true;
        }
        document
            .file_name()
            .is_some_and(|name| self.matcher.is_match(name))
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    async fn initialize(&self, params: InitializeParams) -> RpcResult<InitializeResult> {
        let root = params
            .root_uri
            .and_then(|uri| uri.to_file_path().ok())
            .or_else(|| {
                params
                    .workspace_folders
                    .and_then(|folders| folders.into_iter().next())
                    .and_then(|folder| folder.uri.to_file_path().ok())
            });
        if let Ok(mut slot) = self.root.lock() {
            *slot = root;
        }
        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::FULL,
                )),
                completion_provider: Some(CompletionOptions {
                    trigger_characters: Some(vec![":".into(), " ".into()]),
                    ..CompletionOptions::default()
                }),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                ..ServerCapabilities::default()
            },
            server_info: Some(ServerInfo {
                name: "DotDir YAML Schema".into(),
                version: Some(env!("CARGO_PKG_VERSION").into()),
            }),
            offset_encoding: None,
        })
    }

    async fn initialized(&self, _: tower_lsp::lsp_types::InitializedParams) {}

    async fn shutdown(&self) -> RpcResult<()> {
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let document = params.text_document;
        if let Ok(mut documents) = self.documents.lock() {
            documents.insert(
                document.uri.clone(),
                Document {
                    text: document.text,
                    version: document.version,
                },
            );
        }
        self.validate(&document.uri).await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let Some(change) = params.content_changes.into_iter().last() else {
            return;
        };
        if let Ok(mut documents) = self.documents.lock()
            && let Some(document) = documents.get_mut(&params.text_document.uri)
        {
            document.text = change.text;
            document.version = params.text_document.version;
        }
        self.validate(&params.text_document.uri).await;
    }

    async fn did_save(&self, params: DidSaveTextDocumentParams) {
        self.validate(&params.text_document.uri).await;
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        if let Ok(mut documents) = self.documents.lock() {
            documents.remove(&params.text_document.uri);
        }
        self.client
            .publish_diagnostics(params.text_document.uri, Vec::new(), None)
            .await;
    }

    async fn did_change_configuration(&self, params: DidChangeConfigurationParams) {
        let root = self.root.lock().ok().and_then(|root| root.clone());
        let settings = parse_settings(&params.settings, root.as_deref());
        if let Ok(mut slot) = self.settings.lock() {
            *slot = settings;
        }
        let uris = self
            .documents
            .lock()
            .map(|documents| documents.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        for uri in uris {
            self.validate(&uri).await;
        }
    }

    async fn completion(&self, params: CompletionParams) -> RpcResult<Option<CompletionResponse>> {
        let uri = params.text_document_position.text_document.uri;
        let position = params.text_document_position.position;
        let Some(text) = self
            .documents
            .lock()
            .ok()
            .and_then(|documents| documents.get(&uri).map(|document| document.text.clone()))
        else {
            return Ok(None);
        };
        Ok(self.completion(&uri, &text, position))
    }

    async fn hover(&self, params: HoverParams) -> RpcResult<Option<Hover>> {
        let uri = params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;
        let Some(text) = self
            .documents
            .lock()
            .ok()
            .and_then(|documents| documents.get(&uri).map(|document| document.text.clone()))
        else {
            return Ok(None);
        };
        Ok(self.hover(&uri, &text, position))
    }
}

pub fn serve() -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let (service, socket) = LspService::new(Backend::new);
        Server::new(tokio::io::stdin(), tokio::io::stdout(), socket)
            .serve(service)
            .await;
        Ok::<_, anyhow::Error>(())
    })
}

fn modeline(text: &str) -> Option<String> {
    text.lines().take(10).find_map(|line| {
        line.trim()
            .strip_prefix(MODELINE)
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .map(str::to_owned)
    })
}

fn is_remote(raw: &str) -> bool {
    raw.starts_with("http://") || raw.starts_with("https://")
}

fn resolve_local(raw: &str, uri: &Url) -> Option<PathBuf> {
    if let Ok(url) = Url::parse(raw)
        && url.scheme() == "file"
    {
        return url.to_file_path().ok();
    }
    let document = uri.to_file_path().ok()?;
    let path = Path::new(raw);
    Some(if path.is_absolute() {
        path.to_owned()
    } else {
        document.parent()?.join(path)
    })
}

fn parse_settings(value: &Value, root: Option<&Path>) -> Settings {
    let mut settings = Settings::default();
    let Some(schemas) = value.get("schemas").and_then(Value::as_object) else {
        return settings;
    };
    for (schema, globs) in schemas {
        if is_remote(schema) {
            continue;
        }
        let Some(schema) = local_settings_path(schema, root) else {
            continue;
        };
        let patterns: Vec<&str> = match globs {
            Value::String(pattern) => vec![pattern],
            Value::Array(patterns) => patterns.iter().filter_map(Value::as_str).collect(),
            _ => continue,
        };
        for pattern in patterns {
            if pattern.starts_with('!') || pattern.is_empty() {
                continue;
            }
            let pattern = pattern.trim_start_matches('/');
            let Ok(matcher) = GlobBuilder::new(pattern).literal_separator(true).build() else {
                continue;
            };
            settings.associations.push(Association {
                matcher: matcher.compile_matcher(),
                schema: schema.clone(),
            });
        }
    }
    settings
}

fn local_settings_path(raw: &str, root: Option<&Path>) -> Option<PathBuf> {
    let path = Path::new(raw);
    Some(if path.is_absolute() {
        path.to_owned()
    } else {
        root?.join(path)
    })
}

fn load_validator(path: &Path) -> Result<Arc<jsonschema::Validator>> {
    let metadata = fs::metadata(path)?;
    anyhow::ensure!(
        metadata.is_file() && metadata.len() <= SCHEMA_LIMIT,
        "Schema file is unavailable or too large"
    );
    let bytes = fs::read(path)?;
    let schema: Value = serde_json::from_slice(&bytes).with_context(|| {
        crate::tr!(
            "schema-server-load-validator-could-not-parse-schema",
            name = path.display().to_string()
        )
    })?;
    Ok(Arc::new(jsonschema::validator_for(&schema).with_context(
        || {
            crate::tr!(
                "schema-server-load-validator-could-not-compile-schema",
                name = path.display().to_string()
            )
        },
    )?))
}

fn value_and_spans(document: &rlsp_yaml_parser::Document<Span>) -> (Value, HashMap<String, Span>) {
    let mut spans = HashMap::new();
    let value = node_value(&document.root, "", &mut spans);
    (value, spans)
}

fn node_value(node: &Node<Span>, path: &str, spans: &mut HashMap<String, Span>) -> Value {
    match node {
        Node::Scalar {
            value, tag, loc, ..
        } => {
            spans.insert(path.to_owned(), *loc);
            scalar_value(value, tag.as_deref())
        }
        Node::Mapping { entries, loc, .. } => {
            spans.insert(path.to_owned(), *loc);
            let mut map = Map::new();
            for (key, value) in entries {
                let Node::Scalar { value: key, .. } = key else {
                    continue;
                };
                let child = format!("{path}/{}", escape_pointer(key));
                map.insert(key.clone(), node_value(value, &child, spans));
            }
            Value::Object(map)
        }
        Node::Sequence { items, loc, .. } => {
            spans.insert(path.to_owned(), *loc);
            Value::Array(
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| node_value(item, &format!("{path}/{index}"), spans))
                    .collect(),
            )
        }
        Node::Alias { loc, .. } => {
            spans.insert(path.to_owned(), *loc);
            Value::Null
        }
    }
}

fn scalar_value(value: &str, tag: Option<&str>) -> Value {
    match tag.unwrap_or_default() {
        tag if tag.ends_with(":int") => value
            .replace('_', "")
            .parse::<i64>()
            .map(Value::from)
            .unwrap_or_else(|_| Value::String(value.into())),
        tag if tag.ends_with(":float") => value
            .replace('_', "")
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .unwrap_or_else(|| Value::String(value.into())),
        tag if tag.ends_with(":bool") => Value::Bool(value == "true"),
        tag if tag.ends_with(":null") => Value::Null,
        _ => Value::String(value.into()),
    }
}

fn escape_pointer(value: &str) -> String {
    value.replace('~', "~0").replace('/', "~1")
}

fn unescape_pointer(value: &str) -> String {
    value.replace("~1", "/").replace("~0", "~")
}

fn schema_at<'a>(schema: &'a Value, pointer: &str) -> Option<&'a Value> {
    let mut node = schema;
    for part in pointer.split('/').skip(1) {
        let part = unescape_pointer(part);
        node = if let Some(properties) = node.get("properties") {
            properties.get(&part)?
        } else if let Some(items) = node.get("items") {
            items.get(part.parse::<usize>().ok()?)?
        } else if let Some(branches) = node.get("oneOf").and_then(Value::as_array)
            && let Some(found) = branches
                .iter()
                .find_map(|branch| schema_at(branch, &format!("/{part}")))
        {
            found
        } else {
            return None;
        };
    }
    Some(node)
}

fn collect_enums(schema: &Value, values: &mut Vec<String>) {
    if let Some(enums) = schema.get("enum").and_then(Value::as_array) {
        for value in enums {
            values.push(match value {
                Value::String(value) => value.clone(),
                value => value.to_string(),
            });
        }
    }
    for key in ["oneOf", "anyOf", "allOf"] {
        if let Some(branches) = schema.get(key).and_then(Value::as_array) {
            for branch in branches {
                collect_enums(branch, values);
            }
        }
    }
}

fn node_at<'a>(node: &'a Node<Span>, offset: usize, path: &str) -> Option<(String, bool)> {
    match node {
        Node::Scalar { loc, .. } => (loc.start as usize <= offset && offset <= loc.end as usize)
            .then(|| (path.to_owned(), false)),
        Node::Mapping { entries, loc, .. } => {
            for (key_node, value) in entries {
                let Node::Scalar { value: key, .. } = key_node else {
                    continue;
                };
                let child = format!("{path}/{}", escape_pointer(key));
                if let Some(found) = node_at(value, offset, &child) {
                    return Some(found);
                }
                if let Node::Scalar { loc, .. } = key_node
                    && loc.start as usize <= offset
                    && offset <= loc.end as usize
                {
                    return Some((child, true));
                }
            }
            (loc.start as usize <= offset && offset <= loc.end as usize)
                .then(|| (path.to_owned(), false))
        }
        Node::Sequence { items, loc, .. } => {
            for (index, item) in items.iter().enumerate() {
                if let Some(found) = node_at(item, offset, &format!("{path}/{index}")) {
                    return Some(found);
                }
            }
            (loc.start as usize <= offset && offset <= loc.end as usize)
                .then(|| (path.to_owned(), false))
        }
        Node::Alias { loc, .. } => (loc.start as usize <= offset && offset <= loc.end as usize)
            .then(|| (path.to_owned(), false)),
    }
}

fn offset_at(text: &str, position: Position) -> usize {
    let mut line_start = 0;
    for _ in 0..position.line {
        let Some(index) = text[line_start..].find('\n') else {
            return text.len();
        };
        line_start += index + 1;
    }
    let mut units = 0;
    for (offset, ch) in text[line_start..].char_indices() {
        if units >= position.character as usize {
            return line_start + offset;
        }
        units += ch.len_utf16();
        if units > position.character as usize {
            return line_start + offset;
        }
    }
    text.len()
}

fn range(text: &str, span: Span) -> Range {
    let start = position_at(text, span.start as usize);
    let end = position_at(text, span.end as usize);
    Range::new(start, end)
}

fn position_at(text: &str, offset: usize) -> Position {
    let offset = offset.min(text.len());
    let before = &text[..offset];
    let line = before.bytes().filter(|byte| *byte == b'\n').count() as u32;
    let line_start = before.rfind('\n').map_or(0, |index| index + 1);
    let character = text[line_start..offset].encode_utf16().count() as u32;
    Position::new(line, character)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_enum_values_from_a_local_schema() {
        let temp = tempfile::tempdir().unwrap();
        let schema = temp.path().join("dressSize.json");
        fs::write(
            &schema,
            r#"{
              "$schema": "https://json-schema.org/draft-07/schema#",
              "properties": {"dress": {"properties": {"size": {"oneOf": [
                {"type": "integer", "minimum": 0},
                {"type": "string", "enum": ["S", "M", "L"]}
              ]}}}}
            }"#,
        )
        .unwrap();
        let source = temp.path().join("sample.yaml");
        let text = "# yaml-language-server: $schema=./dressSize.json\ndress:\n  size: -2\n";
        fs::write(&source, text).unwrap();
        let documents = loader::load(text).unwrap();
        let document = documents.first().unwrap();
        let (value, spans) = value_and_spans(document);
        let validator = load_validator(&schema).unwrap();
        let errors: Vec<_> = validator.iter_errors(&value).collect();
        assert_eq!(errors.len(), 1);
        let path = errors[0].instance_path().to_string();
        assert_eq!(path, "/dress/size");
        assert!(spans.contains_key(&path));
        let pointer = node_at(&document.root, text.find("-2").unwrap(), "").unwrap();
        assert_eq!(pointer.0, "/dress/size");
        let schema_value: Value = serde_json::from_slice(&fs::read(&schema).unwrap()).unwrap();
        let mut values = Vec::new();
        collect_enums(schema_at(&schema_value, &pointer.0).unwrap(), &mut values);
        assert_eq!(values, ["S", "M", "L"]);
    }

    #[test]
    fn resolves_relative_and_workspace_schema_paths() {
        let temp = tempfile::tempdir().unwrap();
        let document = temp.path().join("sample.yaml");
        let uri = Url::from_file_path(&document).unwrap();
        assert_eq!(
            resolve_local("./dressSize.json", &uri).unwrap(),
            temp.path().join("dressSize.json")
        );
        let settings = parse_settings(
            &serde_json::json!({"schemas": {"dressSize.json": "sample.yaml"}}),
            Some(temp.path()),
        );
        assert!(
            settings.associations[0].matches(&document, Some(temp.path())),
            "settings association did not match {}",
            document.display()
        );
    }
}
