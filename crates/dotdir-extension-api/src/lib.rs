//! Data shared by extension importers and host services. Describing an entry
//! point never authorizes its execution. Policy and verification stay in the host.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub use dotdir_i18n as i18n;
pub mod access;
pub mod adapter;
mod format;
pub mod package;
pub mod providers;
pub mod services;

/// The source syntax is independent of the runtime. Native providers also ship
/// in marketplace packages, and a theme can have no executable entry at all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "format", rename_all = "camelCase")]
pub enum Identity {
    DotDir { id: String, version: Option<String> },
    Package(PackageIdentity),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageIdentity {
    pub publisher: String,
    pub name: String,
    pub version: String,
}
impl Identity {
    pub fn id(&self) -> String {
        match self {
            Self::Package(p) => package_id(&p.publisher, &p.name),
            Self::DotDir { id, .. } => id.clone(),
        }
    }
    pub fn version(&self) -> Option<&str> {
        match self {
            Self::Package(p) => Some(&p.version),
            Self::DotDir { version, .. } => version.as_deref(),
        }
    }
}
pub fn package_id(publisher: &str, name: &str) -> String {
    format!("{publisher}.{name}").to_ascii_lowercase()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Runtime {
    QuickJs {
        main: String,
    },
    Node {
        main: String,
        engine: Option<String>,
    },
    Browser {
        main: String,
    },
    Native {
        declaration: Value,
    },
}

pub type Dependencies = BTreeMap<String, Option<String>>;

/// Keep each contribution group under its original owner. Preserve unknown
/// payloads until the corresponding service translates them. A group can be
/// an object (menus), an array (commands), or another provider-defined value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionManifest {
    pub identity: Identity,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub api_version: Option<u32>,
    pub runtimes: Vec<Runtime>,
    pub permissions: access::Permissions,
    pub dependencies: Dependencies,
    pub contributions: Map<String, Value>,
}

fn dotdir_identity(value: &Value) -> Result<Identity> {
    Ok(Identity::DotDir {
        id: value["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .context("Missing extension ID")?
            .into(),
        version: value["version"].as_str().map(str::to_owned),
    })
}

impl ExtensionManifest {
    pub fn dotdir(value: Value) -> Result<Self> {
        format::import(value)
    }
}

#[cfg(test)]
mod tests;

/// Normalize YAML at the package boundary. Preserve the exact bytes separately
/// for signatures and local shell hook approvals.
pub fn manifest_bytes(bytes: &[u8]) -> Result<Value> {
    ensure!(bytes.len() <= 256 * 1024, "Oversized extension manifest");
    Ok(serde_saphyr::from_slice(bytes)?)
}
pub fn manifest_str(raw: &str) -> Result<Value> {
    manifest_bytes(raw.as_bytes())
}
#[test]
fn yaml_manifest_types_and_duplicate_keys() {
    let m = manifest_str("format: 1\nname: Example\nvalue: false\nversion: '1.0'\n").unwrap();
    assert_eq!(m["format"], 1);
    assert_eq!(m["value"], false);
    assert_eq!(m["version"], "1.0");
    assert!(manifest_str(r#"{"id":"a","id":"b"}"#).is_err());
    assert!(manifest_str("id: first\nid: second").is_err());
}
