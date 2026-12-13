//! Keep small, time-limited results in this language server only. Never cache
//! credentials or private package metadata on disk.
use crate::{
    advisory::{self, Reports, Versions},
    registry::Registry,
};
use node_semver::Version;
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap},
    hash::Hash,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

#[derive(Default, Deserialize)]
struct Package {
    versions: BTreeMap<String, Entry>,
    #[serde(default, rename = "dist-tags")]
    tags: BTreeMap<String, String>,
    #[serde(default)]
    time: BTreeMap<String, String>,
}
#[derive(Deserialize)]
struct Entry {
    deprecated: Option<String>,
}

pub struct Release {
    pub version: Version,
    pub date: Option<String>,
    pub deprecated: Option<String>,
}

pub struct Metadata {
    pub releases: Vec<Release>,
    pub tags: BTreeMap<String, Version>,
}

impl Metadata {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let package: Package = serde_json::from_slice(bytes).ok()?;
        let mut releases = package
            .versions
            .into_iter()
            .filter_map(|(name, entry)| {
                let version = Version::parse(&name).ok()?;
                let date = package
                    .time
                    .get(&name)
                    .and_then(|v| v.get(..10))
                    .map(str::to_string);
                Some(Release {
                    version,
                    date,
                    deprecated: entry.deprecated.filter(|d| !d.is_empty()),
                })
            })
            .collect::<Vec<_>>();
        releases.sort_unstable_by(|a, b| b.version.cmp(&a.version));
        let tags = package
            .tags
            .into_iter()
            .filter_map(|(key, value)| {
                if key.is_empty()
                    || !key
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                {
                    return None;
                }
                Some((key, Version::parse(value).ok()?))
            })
            .collect();
        Some(Self { releases, tags })
    }
}

struct Cache<K, V>(Mutex<HashMap<K, (Instant, Arc<V>)>>);
impl<K: Eq + Hash, V> Cache<K, V> {
    fn new() -> Self {
        Self(Mutex::new(HashMap::new()))
    }
    fn get(&self, key: &K) -> Option<Arc<V>> {
        let cache = self.0.lock().unwrap();
        let (stamp, value) = cache.get(key)?;
        (stamp.elapsed() < Duration::from_secs(300)).then(|| value.clone())
    }
    fn put(&self, key: K, value: V) -> Arc<V> {
        let mut cache = self.0.lock().unwrap();
        if cache.len() >= 256
            && let Some(oldest) = cache.values().map(|(stamp, _)| *stamp).min()
        {
            cache.retain(|_, (stamp, _)| *stamp > oldest);
        }
        let value = Arc::new(value);
        cache.insert(key, (Instant::now(), value.clone()));
        value
    }
}

pub struct Http {
    pub client: Client,
    slots: Semaphore,
    packages: Cache<(Registry, String), Metadata>,
    reports: Cache<(Registry, Versions), Reports>,
}

impl Http {
    pub fn new() -> anyhow::Result<Self> {
        // Registry validation permits plaintext only for local mirrors.
        let client = dotdir_http::client()
            .https_only(false)
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("DotDir-npm/1.0")
            .build()?;
        Ok(Self {
            client,
            slots: Semaphore::new(6),
            packages: Cache::new(),
            reports: Cache::new(),
        })
    }
    async fn fetch(&self, request: RequestBuilder) -> Option<Vec<u8>> {
        let _slot = self.slots.acquire().await.ok()?;
        let mut data = vec![];
        dotdir_http::copy(request.send().await.ok()?, 16 * 1024 * 1024, &mut data)
            .await
            .ok()?;
        Some(data)
    }

    pub async fn post(
        &self,
        request: RequestBuilder,
        body: &impl serde::Serialize,
    ) -> Option<Vec<u8>> {
        self.fetch(
            request
                .header("content-type", "application/json")
                .body(serde_json::to_vec(body).ok()?),
        )
        .await
    }

    pub async fn metadata(&self, registry: &Registry, name: &str) -> Option<Arc<Metadata>> {
        let key = (registry.clone(), name.to_owned());
        if let Some(m) = self.packages.get(&key) {
            return Some(m);
        }
        let data = self.fetch(registry.metadata(&self.client, name)).await?;
        Some(self.packages.put(key, Metadata::parse(&data)?))
    }

    pub async fn audit(&self, registry: Registry, versions: Versions) -> Option<Arc<Reports>> {
        let key = (registry, versions);
        if let Some(r) = self.reports.get(&key) {
            return Some(r);
        }
        let data = self.post(key.0.bulk(&self.client), &key.1).await?;
        Some(self.reports.put(key, advisory::parse(&data)?))
    }
}
