use anyhow::{Context as _, Result, ensure};
use dotdir_schema_store::Store;
use globset::{GlobBuilder, GlobMatcher};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};
use url::Url;

const SCHEMA_LIMIT: u64 = 5 * 1024 * 1024;

#[derive(Clone, Default)]
struct Retriever {
    roots: Vec<PathBuf>,
    trusted: bool,
    store: Option<Store>,
    cache: Arc<Mutex<HashMap<String, Arc<Value>>>>,
}

impl Retriever {
    fn load(&self, uri: &Url) -> Result<Arc<Value>> {
        let mut uri = uri.clone();
        uri.set_fragment(None);
        let key = uri.to_string();
        if let Some(schema) = self.cache.lock().unwrap().get(&key).cloned() {
            return Ok(schema);
        }
        let bytes = match uri.scheme() {
            "file" => {
                let path = uri
                    .to_file_path()
                    .ok()
                    .context("Invalid schema file URL")?
                    .canonicalize()?;
                ensure!(
                    self.roots.iter().any(|root| path.starts_with(root)),
                    "Schema is outside the permitted folders"
                );
                let file = File::open(path)?;
                let metadata = file.metadata()?;
                ensure!(
                    metadata.is_file() && metadata.len() <= SCHEMA_LIMIT,
                    "Schema exceeds the file limit"
                );
                let mut bytes = Vec::new();
                file.take(SCHEMA_LIMIT + 1).read_to_end(&mut bytes)?;
                ensure!(
                    bytes.len() as u64 <= SCHEMA_LIMIT,
                    "Schema exceeds the file limit"
                );
                bytes
            }
            "http" | "https" => {
                ensure!(
                    uri.username().is_empty() && uri.password().is_none(),
                    "Schema URLs cannot include credentials"
                );
                if let Some(store) = &self.store {
                    // The shared cache is the only source for SchemaStore
                    // schemas. Network access still requires trust; an
                    // untrusted workspace may use an already cached copy.
                    let schema = Arc::new(dotdir_http::run(store.schema(&uri, self.trusted))?);
                    let mut cache = self.cache.lock().unwrap();
                    if cache.len() < 64 {
                        cache.insert(key, schema.clone());
                    }
                    return Ok(schema);
                }
                ensure!(self.trusted, "Remote schemas require a trusted workspace");
                if uri.scheme() == "http" {
                    uri.set_scheme("https")
                        .map_err(|_| anyhow::anyhow!("Invalid HTTPS schema URL"))?;
                }
                dotdir_http::run(async {
                    let client = dotdir_http::client()
                        .timeout(Duration::from_secs(7))
                        .redirect(reqwest::redirect::Policy::custom(|redirect| {
                            let url = redirect.url();
                            if redirect.previous().len() >= 6
                                || url.scheme() != "https"
                                || !url.username().is_empty()
                                || url.password().is_some()
                            {
                                redirect.stop()
                            } else {
                                redirect.follow()
                            }
                        }))
                        .build()?;
                    let response = client
                        .get(uri.clone())
                        .send()
                        .await
                        .map_err(reqwest::Error::without_url)?;
                    let mut bytes = Vec::new();
                    dotdir_http::copy(response, SCHEMA_LIMIT, &mut bytes).await?;
                    Ok(bytes)
                })?
            }
            _ => anyhow::bail!("Unsupported schema URL"),
        };
        let schema = Arc::new(serde_json::from_slice::<Value>(&bytes)?);
        let mut cache = self.cache.lock().unwrap();
        if cache.len() < 64 {
            cache.insert(key, schema.clone());
        }
        Ok(schema)
    }
}

impl jsonschema::Retrieve for Retriever {
    fn retrieve(
        &self,
        uri: &jsonschema::Uri<String>,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        Ok((*self.load(&Url::parse(uri.as_str())?)?).clone())
    }
}

struct Association {
    uri: Url,
    patterns: Vec<(GlobMatcher, bool)>,
}

fn association_matches(association: &Association, path: &Path) -> bool {
    association
        .patterns
        .iter()
        .rev()
        .find(|(matcher, _)| matcher.is_match(path))
        .is_some_and(|(_, included)| *included)
}

fn compile_file_match(items: Option<&[Value]>) -> Vec<(GlobMatcher, bool)> {
    items
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(compile_pattern)
        .collect()
}

fn compile_file_match_from_strings(items: &[String]) -> Vec<(GlobMatcher, bool)> {
    items
        .iter()
        .map(String::as_str)
        .filter_map(compile_pattern)
        .collect()
}

fn compile_pattern(pattern: &str) -> Option<(GlobMatcher, bool)> {
    let (pattern, include) = match pattern.strip_prefix('!') {
        Some(pattern) => (pattern, false),
        None => (pattern, true),
    };
    let pattern = pattern.trim_start_matches('/');
    let pattern = if matches!(pattern, "*" | "**") {
        "**".into()
    } else if pattern.starts_with("**/") {
        pattern.to_owned()
    } else {
        format!("**/{pattern}")
    };
    let glob = GlobBuilder::new(&pattern)
        .literal_separator(true)
        .build()
        .ok()?;
    Some((glob.compile_matcher(), include))
}

pub(super) struct Schemas {
    retriever: Retriever,
    associations: Vec<Association>,
    catalog: Vec<Association>,
    catalog_path: Option<PathBuf>,
    catalog_modified: Option<SystemTime>,
    validators: HashMap<Url, Arc<jsonschema::Validator>>,
}

impl Schemas {
    pub fn new(params: &Value) -> Self {
        let options = &params["initializationOptions"];
        let trusted = options["trusted"] == true;
        let root = params["rootUri"].as_str().filter(|_| trusted);
        let roots = options["extensionRoots"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .chain(root)
            .filter_map(|uri| {
                Url::parse(uri)
                    .ok()?
                    .to_file_path()
                    .ok()?
                    .canonicalize()
                    .ok()
            })
            .collect();
        let store = options["schemaStore"]["root"].as_str().map(Store::new);
        let catalog_path = options["schemaStore"]["catalog"]
            .as_str()
            .map(PathBuf::from)
            .or_else(|| store.as_ref().map(Store::catalog_path));
        let retriever = Retriever {
            roots,
            trusted,
            store,
            ..Retriever::default()
        };
        let mut associations = Vec::new();
        for entry in options["schemas"].as_array().into_iter().flatten() {
            let Some(uri) = entry["uri"].as_str().and_then(|uri| Url::parse(uri).ok()) else {
                continue;
            };
            if let Some(schema) = entry.get("schema") {
                retriever
                    .cache
                    .lock()
                    .unwrap()
                    .insert(uri.to_string(), Arc::new(schema.clone()));
            }
            let patterns = compile_file_match(entry["fileMatch"].as_array().map(Vec::as_slice));
            if !patterns.is_empty() {
                associations.push(Association { uri, patterns });
            }
        }
        let mut schemas = Self {
            retriever,
            associations,
            catalog: Vec::new(),
            catalog_path,
            catalog_modified: None,
            validators: HashMap::new(),
        };
        schemas.reload_catalog();
        schemas
    }

    /// Reload the shared SchemaStore catalog when DotDir has refreshed it.
    fn reload_catalog(&mut self) {
        let Some(path) = &self.catalog_path else {
            return;
        };
        self.catalog_modified = fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .ok();
        self.catalog.clear();
        let Some(store) = self.retriever.store.clone() else {
            return;
        };
        let Some(catalog) = store.catalog() else {
            return;
        };
        for entry in catalog.schemas {
            let Some(uri) = Url::parse(&entry.url).ok() else {
                continue;
            };
            if !matches!(uri.scheme(), "http" | "https") {
                continue;
            }
            let patterns = compile_file_match_from_strings(&entry.file_match);
            if !patterns.is_empty() {
                self.catalog.push(Association { uri, patterns });
            }
        }
    }

    pub fn for_document(&mut self, document: &Url, explicit: Option<&str>) -> Vec<Url> {
        if let Some(path) = &self.catalog_path {
            let modified = fs::metadata(path)
                .and_then(|metadata| metadata.modified())
                .ok();
            if modified != self.catalog_modified {
                self.reload_catalog();
            }
        }
        if let Some(uri) = explicit
            .filter(|uri| !uri.is_empty())
            .and_then(|uri| document.join(uri).ok())
        {
            return vec![uri];
        }
        let path = document
            .to_file_path()
            .unwrap_or_else(|_| PathBuf::from(document.path()));
        let declared: Vec<_> = self
            .associations
            .iter()
            .filter(|association| association_matches(association, &path))
            .map(|association| association.uri.clone())
            .collect();
        if !declared.is_empty() {
            return declared;
        }
        self.catalog
            .iter()
            .find(|association| {
                association_matches(association, &path)
                    && (self.retriever.trusted
                        || self
                            .retriever
                            .store
                            .as_ref()
                            .is_some_and(|store| store.cached_schema(&association.uri).is_some()))
            })
            .map(|association| association.uri.clone())
            .into_iter()
            .collect()
    }

    pub fn validator(&mut self, uri: &Url) -> Result<Arc<jsonschema::Validator>> {
        if let Some(validator) = self.validators.get(uri) {
            return Ok(validator.clone());
        }
        let schema = self.retriever.load(uri)?;
        let validator = Arc::new(
            jsonschema::options()
                .with_base_uri(uri.as_str())
                .with_retriever(self.retriever.clone())
                .build(fragment(uri, &schema).context("Schema fragment not found")?)?,
        );
        if self.validators.len() >= 64 {
            self.validators.clear();
        }
        self.validators.insert(uri.clone(), validator.clone());
        Ok(validator)
    }

    pub fn invalidate(&mut self, uri: &str) -> bool {
        if self.retriever.cache.lock().unwrap().remove(uri).is_some() {
            self.validators.clear();
            true
        } else {
            false
        }
    }

    pub fn at(&self, schemas: &[Url], path: &[String]) -> Vec<Value> {
        let mut found = Vec::new();
        let mut budget = 128;
        for uri in schemas {
            if let Ok(root) = self.retriever.load(uri)
                && let Some(node) = fragment(uri, &root)
            {
                self.walk(uri, node, path, &mut found, &mut budget);
            }
        }
        found
    }

    fn walk(
        &self,
        base: &Url,
        node: &Value,
        path: &[String],
        found: &mut Vec<Value>,
        budget: &mut usize,
    ) {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let base = node
            .get("$id")
            .and_then(Value::as_str)
            .and_then(|id| base.join(id).ok())
            .unwrap_or_else(|| base.clone());
        if let Some(uri) = node
            .get("$ref")
            .and_then(Value::as_str)
            .and_then(|uri| base.join(uri).ok())
            && let Ok(root) = self.retriever.load(&uri)
            && let Some(target) = fragment(&uri, &root)
        {
            self.walk(&uri, target, path, found, budget);
        }
        for kind in ["allOf", "anyOf", "oneOf", "then", "else"] {
            match &node[kind] {
                Value::Array(children) => {
                    for child in children {
                        self.walk(&base, child, path, found, budget);
                    }
                }
                Value::Object(_) => self.walk(&base, &node[kind], path, found, budget),
                _ => {}
            }
        }
        let Some((key, rest)) = path.split_first() else {
            if node.is_object() {
                found.push(node.clone());
            }
            return;
        };
        let child = node["properties"]
            .get(key)
            .or_else(|| {
                node["patternProperties"]
                    .as_object()?
                    .iter()
                    .find(|(pattern, _)| {
                        regex::Regex::new(pattern).is_ok_and(|regex| regex.is_match(key))
                    })
                    .map(|(_, schema)| schema)
            })
            .or_else(|| {
                let index = key.parse::<usize>().ok()?;
                node["prefixItems"]
                    .get(index)
                    .or_else(|| node["items"].get(index))
                    .or_else(|| node.get("items").filter(|schema| schema.is_object()))
            })
            .or_else(|| node.get("additionalProperties"));
        if let Some(child) = child {
            self.walk(&base, child, rest, found, budget);
        }
    }
}

fn fragment<'a>(uri: &Url, root: &'a Value) -> Option<&'a Value> {
    match uri.fragment().filter(|part| !part.is_empty()) {
        Some(part) if part.starts_with('/') => root.pointer(part),
        Some(_) => None,
        None => Some(root),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn catalog_associations_use_the_shared_schema_cache() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let schema_url = Url::parse("https://www.schemastore.org/cargo.json").unwrap();
        let catalog = json!({
            "schemas": [{
                "name": "Cargo",
                "fileMatch": ["Cargo.toml"],
                "url": schema_url.as_str(),
            }]
        });
        fs::create_dir_all(store.root()).unwrap();
        fs::write(store.catalog_path(), serde_json::to_vec(&catalog).unwrap()).unwrap();
        let schema = json!({
            "type": "object",
            "properties": {"package": {"type": "object"}},
            "additionalProperties": false
        });
        let schema_path = store.schema_path(&schema_url);
        fs::create_dir_all(schema_path.parent().unwrap()).unwrap();
        fs::write(&schema_path, serde_json::to_vec(&schema).unwrap()).unwrap();

        let params = json!({
            "rootUri": null,
            "initializationOptions": {
                "trusted": false,
                "schemas": [],
                "extensionRoots": [],
                "schemaStore": {
                    "root": store.root().to_string_lossy(),
                    "catalog": store.catalog_path().to_string_lossy(),
                }
            }
        });
        let mut schemas = Schemas::new(&params);
        let document = Url::parse("file:///project/Cargo.toml").unwrap();
        assert_eq!(
            schemas.for_document(&document, None),
            vec![schema_url.clone()]
        );

        let validator = schemas.validator(&schema_url).unwrap();
        assert!(
            validator
                .iter_errors(&json!({"package": {}, "typo": 1}))
                .next()
                .is_some()
        );
    }
}
