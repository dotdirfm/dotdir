//! Shared cache for the SchemaStore catalog and its schemas.
//!
//! The catalog is fetched by DotDir in the background. Language services read
//! the same files, so JSON, YAML and TOML do not each keep their own copy.
//!
//! Layout under the cache root:
//!
//! - `catalog.json` — the last catalog response.
//! - `catalog.meta.json` — HTTP validators and fetch time.
//! - `schemas/<sha256>.json` — a fetched schema document.
//! - `schemas/<sha256>.meta.json` — validators and fetch time.

use anyhow::{Context as _, Result, ensure};
use reqwest::{StatusCode, header};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use url::Url;

pub const CATALOG_URL: &str = "https://www.schemastore.org/api/json/catalog.json";
pub const CATALOG_LIMIT: u64 = 2 * 1024 * 1024;
pub const SCHEMA_LIMIT: u64 = 5 * 1024 * 1024;
pub const CATALOG_TTL: Duration = Duration::from_secs(24 * 60 * 60);
pub const SCHEMA_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The process-wide default cache location. `DOTDIR_SCHEMA_STORE` overrides
/// it for tests and isolated profiles.
pub fn default_root() -> PathBuf {
    env::var_os("DOTDIR_SCHEMA_STORE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs::cache_dir()
                .unwrap_or_else(env::temp_dir)
                .join("DotDir")
                .join("schema-store")
        })
}

#[derive(Clone, Debug)]
pub struct Store {
    root: Arc<PathBuf>,
}

impl Default for Store {
    fn default() -> Self {
        Self::new(default_root())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Meta {
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    last_modified: Option<String>,
    #[serde(default)]
    fetched_at: u64,
}

impl Meta {
    fn fresh(&self, ttl: Duration) -> bool {
        now_secs().saturating_sub(self.fetched_at) < ttl.as_secs()
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Catalog {
    #[serde(default)]
    pub schemas: Vec<Entry>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub file_match: Vec<String>,
    #[serde(default)]
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refresh {
    Fresh,
    NotModified,
    Updated,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: Arc::new(root.into()),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn catalog_path(&self) -> PathBuf {
        self.root.join("catalog.json")
    }

    pub fn catalog_meta_path(&self) -> PathBuf {
        self.root.join("catalog.meta.json")
    }

    /// The schema document cache path for a URL, without its fragment.
    pub fn schema_path(&self, url: &Url) -> PathBuf {
        let key = schema_key(url);
        self.root.join("schemas").join(format!("{key}.json"))
    }

    fn schema_meta_path(&self, url: &Url) -> PathBuf {
        let key = schema_key(url);
        self.root.join("schemas").join(format!("{key}.meta.json"))
    }

    /// The raw cached catalog, if one has been fetched.
    pub fn catalog_value(&self) -> Option<Value> {
        let path = self.catalog_path();
        let metadata = fs::metadata(&path).ok()?;
        if metadata.len() > CATALOG_LIMIT {
            return None;
        }
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    /// Parse the cached catalog.
    pub fn catalog(&self) -> Option<Catalog> {
        serde_json::from_value(self.catalog_value()?).ok()
    }

    pub fn catalog_modified(&self) -> Option<SystemTime> {
        fs::metadata(self.catalog_path())
            .and_then(|metadata| metadata.modified())
            .ok()
    }

    pub fn catalog_fresh(&self) -> bool {
        self.catalog().is_some()
            && read_meta(&self.catalog_meta_path()).is_some_and(|meta| meta.fresh(CATALOG_TTL))
    }

    /// Refresh the catalog unless it is still fresh. A successful conditional
    /// request updates the fetch time without rewriting the catalog body.
    pub async fn refresh_catalog(&self) -> Result<Refresh> {
        let meta = read_meta(&self.catalog_meta_path()).unwrap_or_default();
        let has_catalog = self.catalog().is_some();
        if has_catalog && meta.fresh(CATALOG_TTL) {
            return Ok(Refresh::Fresh);
        }

        let client = dotdir_http::client()
            .timeout(Duration::from_secs(15))
            .user_agent("DotDir")
            .build()?;
        let mut request = client.get(CATALOG_URL);
        if has_catalog {
            if let Some(etag) = meta.etag.as_deref() {
                request = request.header(header::IF_NONE_MATCH, etag);
            }
            if let Some(last_modified) = meta.last_modified.as_deref() {
                request = request.header(header::IF_MODIFIED_SINCE, last_modified);
            }
        }
        let response = request.send().await.map_err(reqwest::Error::without_url)?;
        if response.status() == StatusCode::NOT_MODIFIED && has_catalog {
            write_meta(
                &self.catalog_meta_path(),
                &Meta {
                    fetched_at: now_secs(),
                    ..meta
                },
            )?;
            return Ok(Refresh::NotModified);
        }

        let next_meta = response_meta(&response, meta);
        let mut bytes = Vec::new();
        dotdir_http::copy(response, CATALOG_LIMIT, &mut bytes).await?;
        let value: Value = serde_json::from_slice(&bytes).context("Invalid SchemaStore catalog")?;
        let catalog: Catalog =
            serde_json::from_value(value).context("Invalid SchemaStore catalog")?;
        ensure!(!catalog.schemas.is_empty(), "SchemaStore catalog is empty");
        write_atomic(&self.catalog_path(), &bytes)?;
        write_meta(&self.catalog_meta_path(), &next_meta)?;
        Ok(Refresh::Updated)
    }

    /// A cached schema document, regardless of its age.
    pub fn cached_schema(&self, url: &Url) -> Option<Value> {
        let url = cache_url(url).ok()?;
        let path = self.schema_path(&url);
        let metadata = fs::metadata(&path).ok()?;
        if metadata.len() > SCHEMA_LIMIT {
            return None;
        }
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    /// Load a schema, preferring the cache. Network access is only used when
    /// `allow_network` is true; otherwise a stale cached copy is still usable.
    pub async fn schema(&self, url: &Url, allow_network: bool) -> Result<Value> {
        let url = cache_url(url)?;
        let cached = self.cached_schema(&url);
        let meta = read_meta(&self.schema_meta_path(&url)).unwrap_or_default();
        if meta.fresh(SCHEMA_TTL)
            && let Some(cached) = &cached
        {
            return Ok(cached.clone());
        }
        if !allow_network {
            return cached.context("Schema is not cached and network access is disabled");
        }

        let fetched = async {
            let client = dotdir_http::client()
                .timeout(Duration::from_secs(15))
                .user_agent("DotDir")
                .build()?;
            let mut request = client.get(url.clone());
            if let Some(etag) = meta.etag.as_deref() {
                request = request.header(header::IF_NONE_MATCH, etag);
            }
            if let Some(last_modified) = meta.last_modified.as_deref() {
                request = request.header(header::IF_MODIFIED_SINCE, last_modified);
            }
            let response = request.send().await.map_err(reqwest::Error::without_url)?;
            if response.status() == StatusCode::NOT_MODIFIED {
                write_meta(
                    &self.schema_meta_path(&url),
                    &Meta {
                        fetched_at: now_secs(),
                        ..meta
                    },
                )?;
                return Ok(None);
            }

            let next_meta = response_meta(&response, meta);
            let mut bytes = Vec::new();
            dotdir_http::copy(response, SCHEMA_LIMIT, &mut bytes).await?;
            let value: Value = serde_json::from_slice(&bytes).context("Invalid schema document")?;
            write_atomic(&self.schema_path(&url), &bytes)?;
            write_meta(&self.schema_meta_path(&url), &next_meta)?;
            Ok(Some(value))
        }
        .await;
        match fetched {
            Ok(Some(value)) => Ok(value),
            Ok(None) => cached.context("Schema was not modified but is missing from the cache"),
            // A network failure should not discard a previously fetched copy.
            Err(error) => cached.ok_or(error),
        }
    }
}

fn cache_url(url: &Url) -> Result<Url> {
    let mut url = url.clone();
    url.set_fragment(None);
    if url.scheme() == "http" {
        url.set_scheme("https")
            .map_err(|_| anyhow::anyhow!("Invalid schema URL"))?;
    }
    ensure!(url.scheme() == "https", "Unsupported schema URL");
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "Schema URLs cannot include credentials"
    );
    Ok(url)
}

fn schema_key(url: &Url) -> String {
    let mut hasher = Sha256::new();
    hasher.update(url.as_str().as_bytes());
    format!("{:x}", hasher.finalize())
}

fn response_meta(response: &reqwest::Response, previous: Meta) -> Meta {
    let header_value = |name: header::HeaderName| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    Meta {
        etag: header_value(header::ETAG).or(previous.etag),
        last_modified: header_value(header::LAST_MODIFIED).or(previous.last_modified),
        fetched_at: now_secs(),
    }
}

fn read_meta(path: &Path) -> Option<Meta> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn write_meta(path: &Path, meta: &Meta) -> Result<()> {
    write_atomic(path, &serde_json::to_vec(meta)?)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension(format!(
        "tmp-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&temporary, bytes)?;
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(path);
        fs::rename(&temporary, path)
            .with_context(|| format!("Could not install {} after {error}", path.display()))?;
    }
    Ok(())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_and_schema_cache_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let catalog = serde_json::json!({
            "schemas": [{
                "name": "Cargo",
                "description": "Cargo manifest",
                "fileMatch": ["Cargo.toml"],
                "url": "https://www.schemastore.org/cargo.json"
            }]
        });
        write_atomic(
            &store.catalog_path(),
            &serde_json::to_vec(&catalog).unwrap(),
        )
        .unwrap();
        write_meta(
            &store.catalog_meta_path(),
            &Meta {
                fetched_at: now_secs(),
                ..Meta::default()
            },
        )
        .unwrap();
        let parsed = store.catalog().unwrap();
        assert_eq!(parsed.schemas[0].file_match, ["Cargo.toml"]);
        assert_eq!(
            parsed.schemas[0].url,
            "https://www.schemastore.org/cargo.json"
        );

        let url = Url::parse("https://www.schemastore.org/cargo.json").unwrap();
        write_atomic(
            &store.schema_path(&url),
            br#"{"type":"object","additionalProperties":false}"#,
        )
        .unwrap();
        assert_eq!(
            store.cached_schema(&url).unwrap()["additionalProperties"],
            false
        );
    }

    #[test]
    fn catalog_urls_are_https_and_fragment_free() {
        let url = Url::parse("http://example.com/schema.json#/definitions/x").unwrap();
        assert_eq!(
            cache_url(&url).unwrap().as_str(),
            "https://example.com/schema.json"
        );
        assert!(cache_url(&Url::parse("file:///tmp/schema.json").unwrap()).is_err());
    }

    #[test]
    #[ignore = "downloads the live SchemaStore catalog"]
    fn refreshes_the_live_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let refresh = dotdir_http::run(store.refresh_catalog()).unwrap();
        assert!(matches!(refresh, Refresh::Updated | Refresh::NotModified));
        let catalog = store.catalog().expect("catalog parses");
        assert!(catalog.schemas.iter().any(|entry| {
            entry
                .file_match
                .iter()
                .any(|pattern| pattern == "Cargo.toml")
        }));
    }

    #[test]
    fn missing_or_oversized_catalogs_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        assert!(store.catalog_value().is_none());
        fs::create_dir_all(store.root()).unwrap();
        fs::write(store.catalog_path(), vec![b'x'; CATALOG_LIMIT as usize + 1]).unwrap();
        assert!(store.catalog_value().is_none());
    }
}
