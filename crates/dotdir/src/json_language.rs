//! Schema associations are declarative contributions, including from packages with no entry point.
use crate::{configuration::Catalog, extension_adapter, lsp::Launch};
use globset::{GlobBuilder, GlobMatcher};
use serde_json::{Map, Value, json};
use std::{collections::BTreeSet, path::Path};

// DotDir owns configuration and trust. The enabled worker owns JSON parsing.
pub(crate) struct Provider {
    pub service: crate::native_package::Service,
    pub name: String,
    pub restricted: bool,
    extensions: std::collections::BTreeMap<String, &'static str>,
}
pub(crate) fn validate(value: &Value) -> anyhow::Result<()> {
    anyhow::ensure!(
        value["protocol"] == "jsonSchemaV1"
            && value["restrictedMode"].is_boolean()
            && value["extensions"]
                .as_object()
                .is_some_and(|map| !map.is_empty()
                    && map.iter().all(|(ext, lang)| !ext.is_empty()
                        && matches!(lang.as_str(), Some("json" | "jsonc")))),
        "Invalid JSON schema language service"
    );
    Ok(())
}
#[derive(Default)]
pub(crate) struct Associations {
    pub provider: Option<Provider>,
    schemas: Vec<Value>,
    patterns: Vec<Vec<(GlobMatcher, bool)>>,
    extension_roots: BTreeSet<String>,
    languages: BTreeSet<String>,
}

impl Associations {
    #[cfg(test)]
    pub(crate) fn with_test_provider(extensions: &[(&str, &'static str)]) -> Self {
        Self {
            provider: Some(Provider {
                service: crate::native_package::Service {
                    id: "test.json-language".into(),
                    root: std::path::PathBuf::new(),
                },
                name: "Test JSON Language Service".into(),
                restricted: false,
                extensions: extensions
                    .iter()
                    .map(|(extension, language)| ((*extension).into(), *language))
                    .collect(),
            }),
            ..Default::default()
        }
    }

    pub fn offer(&mut self, id: &str, root: &Path, m: &Value) {
        if self.provider.is_some() || !crate::native_package::is_schema_service(id, root, m) {
            return;
        }
        let spec = &m["contributes"]["languageService"];
        let extensions = spec["extensions"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| {
                (
                    k.to_ascii_lowercase(),
                    if v == "jsonc" { "jsonc" } else { "json" },
                )
            })
            .collect();
        self.provider = Some(Provider {
            service: crate::native_package::Service {
                id: id.into(),
                root: root.into(),
            },
            name: m["displayName"].as_str().unwrap_or(id).into(),
            restricted: spec["restrictedMode"] == true,
            extensions,
        });
    }

    pub fn register(&mut self, root: &Path, contributes: &Value) {
        for language in contributes["languages"].as_array().into_iter().flatten() {
            if let Some(id) = language["id"].as_str() {
                self.languages.insert(id.to_owned());
            }
        }
        for item in contributes["jsonValidation"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(url) = item["url"].as_str() else {
                continue;
            };
            let uri = match url::Url::parse(url) {
                Ok(uri) if matches!(uri.scheme(), "https" | "http") => uri,
                Err(url::ParseError::RelativeUrlWithoutBase) => {
                    let Ok(base) = url::Url::from_directory_path(root) else {
                        continue;
                    };
                    let Ok(uri) = base.join(url) else { continue };
                    if !uri.as_str().starts_with(base.as_str()) {
                        continue;
                    }
                    self.extension_roots.insert(base.to_string());
                    uri
                }
                _ => continue,
            };
            let patterns: Vec<&str> = item["fileMatch"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_else(|| std::slice::from_ref(&item["fileMatch"]))
                .iter()
                .filter_map(Value::as_str)
                .filter(|p| !p.is_empty())
                .collect();
            let matches: Vec<_> = patterns
                .iter()
                .filter_map(|pattern| {
                    let excluded = pattern.starts_with('!');
                    let glob = pattern.trim_start_matches('!').trim_start_matches('/');
                    let matcher = GlobBuilder::new(&format!("**/{glob}"))
                        .literal_separator(true)
                        .build()
                        .ok()?
                        .compile_matcher();
                    Some((matcher, !excluded))
                })
                .collect();
            if !matches.is_empty() {
                self.patterns.push(matches);
                self.schemas
                    .push(json!({"uri":uri.as_str(),"fileMatch":patterns}));
            }
        }
    }

    pub fn associated(&self, path: &Path) -> bool {
        self.patterns.iter().any(|patterns| {
            patterns
                .iter()
                .rev()
                .find(|(matcher, _)| matcher.is_match(path))
                .is_some_and(|(_, include)| *include)
        })
    }

    pub fn language(&self, path: &Path) -> Option<&'static str> {
        let provider = self.provider.as_ref()?;
        if path.ends_with(".vscode/settings.json") {
            return Some("jsonc");
        }
        if let Some(ext) = path.extension().and_then(|s| s.to_str())
            && let Some(&language) = provider.extensions.get(&ext.to_ascii_lowercase())
        {
            return Some(language);
        }
        self.associated(path).then_some("json")
    }
}

fn settings_schema(catalog: &Catalog, workspace: bool, definition: &str) -> Value {
    let mut properties: Map<String, Value> = catalog
        .properties
        .iter()
        .filter(|(k, p)| {
            !k.starts_with('[')
                && !(workspace
                    && matches!(p.schema["scope"].as_str(), Some("machine" | "application")))
        })
        .map(|(k, p)| (k.clone(), p.schema.clone()))
        .collect();
    // F9 resolves language overrides using the same workspace-eligible setting IDs.
    let language_schema =
        json!({"type":"object","properties":properties,"additionalProperties":false});
    let reference = json!({"$ref":format!("#/definitions/{definition}")});
    for id in catalog.json.languages.iter().map(String::as_str).chain([
        "json",
        "jsonc",
        "rust",
        "go",
        "typescript",
        "javascript",
        "python",
        "c",
        "csharp",
        "typescriptreact",
        "javascriptreact",
        "yaml",
        "toml",
        "markdown",
        "css",
        "perl",
        "shellscript",
        "plaintext",
    ]) {
        properties.insert(format!("[{id}]"), reference.clone());
    }
    properties.insert(
        "$schema".into(),
        json!({"type":"string","format":"uri-reference"}),
    );
    json!({"type":"object", "properties":properties, "additionalProperties":false,
        "patternProperties":{r"^(\[[^\[\]]+\])+$":reference}, "definitions":{(definition):language_schema}})
}

fn profile_schema(catalog: &Catalog) -> Value {
    // Draft 7 also describes fixed-length tuples in a form the JSON language service understands.
    let generator = schemars::generate::SchemaSettings::draft07().into_generator();
    let mut schema =
        serde_json::to_value(generator.into_root_schema_for::<crate::model::Settings>())
            .expect("Settings schema is JSON");
    for (key, workspace) in [("configuration", false), ("workspaces", true)] {
        let definition = format!("{key}Language");
        let mut layer = settings_schema(catalog, workspace, &definition);
        let definitions = layer
            .as_object_mut()
            .unwrap()
            .remove("definitions")
            .unwrap();
        schema["definitions"][&definition] = definitions[&definition].clone();
        schema["definitions"]["VSCodeSettings"]["properties"][key] = if workspace {
            json!({"type":"object","additionalProperties":layer})
        } else {
            layer
        };
    }
    schema
}

pub fn launch(provider: &Provider, catalog: &Catalog, trusted: bool, profile: bool) -> Launch {
    let schemas = if profile {
        vec![
            json!({"uri":"dotdir://schemas/settings","fileMatch":["*"],"schema":profile_schema(catalog)}),
        ]
    } else {
        let mut schemas = catalog.json.schemas.clone();
        schemas.push(json!({"uri":"vscode://schemas/settings/folder","fileMatch":[".vscode/settings.json"],"schema":settings_schema(catalog, true, "language")}));
        schemas
    };
    let service = provider.service.clone();
    let store = crate::schema_store::Store::default();
    Launch {
        protocol: crate::lsp::Protocol::Standard,
        name: provider.name.clone(),
        script: None,
        command: Box::new(move |_| {
            Ok(extension_adapter::background_command(
                &service.language_binary()?,
            ))
        }),
        options: json!({
            "schemas": schemas,
            "extensionRoots": catalog.json.extension_roots,
            "trusted": trusted,
            "schemaStore": {
                "root": store.root().to_string_lossy(),
                "catalog": store.catalog_path().to_string_lossy(),
            },
        }),
        uri_aliases: Default::default(),
    }
}
