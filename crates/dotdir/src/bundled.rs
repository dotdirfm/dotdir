//! Linked implementations are selected by the executable. External packages
//! cannot shadow them, even when a particular build omits an optional provider.
use anyhow::{Result, ensure};
use dotdir_extension_api::ExtensionManifest;

pub(crate) fn declaration(raw: &str) -> ExtensionManifest {
    let m =
        ExtensionManifest::dotdir(dotdir_extension_api::manifest_str(raw).expect("bundled YAML"))
            .expect("valid bundled manifest");
    assert!(m.runtimes.is_empty());
    m
}

use std::sync::LazyLock;

pub(crate) struct ReferenceBinding {
    pub provider: &'static dyn dotdir_provider_api::panel::references::ReferencePanel,
    pub schema: dotdir_provider_api::panel::VirtualPanel,
}
pub(crate) struct Linked {
    pub references: Option<ReferenceBinding>,
    pub contributions: serde_json::Map<String, serde_json::Value>,
    pub available: bool,
    id: String,
    pub version: String,
    name: String,
    pub description: Option<String>,
}
impl Linked {
    pub fn new(raw: &str, available: bool) -> Self {
        let m = ExtensionManifest::source(
            dotdir_extension_api::manifest_str(raw).expect("embedded YAML"),
        )
        .expect("valid native source manifest");
        assert!(matches!(
            m.runtimes.as_slice(),
            [dotdir_extension_api::Runtime::Native { .. }]
        ));
        assert_eq!(m.api_version, Some(1));
        assert!(
            m.dependencies.is_empty(),
            "linked dependencies must be compiled"
        );
        Self {
            references: None,
            id: m.identity.id(),
            version: m.identity.version().expect("linked version").into(),
            name: m.display_name.expect("linked name"),
            description: m.description,
            contributions: m.contributions,
            available,
        }
    }
    fn with_references(
        mut self,
        provider: &'static dyn dotdir_provider_api::panel::references::ReferencePanel,
    ) -> Self {
        let schema = provider.schema();
        schema.validate().expect("invalid linked panel schema");
        assert!(
            schema.rows.is_empty()
                && schema.refresh_interval_ms.is_none()
                && schema.default_action.is_none()
                && !schema.single_selection
        );
        assert!(
            schema
                .actions
                .iter()
                .all(|a| provider.action(&a.id).is_some())
        );
        assert!(self.contributions["virtualPanel"]["title"].is_string());
        self.references = Some(ReferenceBinding { provider, schema });
        self
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn name(&self) -> &str {
        match self.id() {
            "dotdir.image-viewer" => tr_static!("media-title"),
            "dotdir.temporary-panel" => tr_static!("dialogs-render-modal-temporary-panel"),
            _ => &self.name,
        }
    }
    pub fn require(&self, range: &node_semver::Range) -> Result<()> {
        ensure!(self.available, "{} is unavailable in this build", self.id);
        ensure!(
            node_semver::Version::parse(&self.version)?.satisfies(range),
            "Bundled {} {} does not satisfy {range}",
            self.id,
            self.version
        );
        Ok(())
    }
}

macro_rules! linked {
    ($($key:ident => $folder:literal, $available:expr $(, $provider:expr)?;)+) => {
        $(
            pub(crate) static $key: LazyLock<Linked> = LazyLock::new(|| {
                let raw = include_str!(concat!("../../../extensions/embedded/", $folder, "/extension.yaml"));
                Linked::new(raw, $available)$(.with_references($provider))?
            });
        )+
        pub(crate) fn all()->impl Iterator<Item=&'static Linked> {
            [$(&*$key),+].into_iter()
        }
    }
}
linked! {
    MEDIA => "image-viewer", true;
    TEMPORARY => "temporary-panel", true, &dotdir_temporary_panel::TemporaryPanel;
}
pub(crate) fn reference_panels() -> impl Iterator<Item = (&'static str, &'static str)> {
    all()
        .filter(|m| m.available && m.references.is_some())
        .map(|m| {
            (
                m.id(),
                if m.id() == "dotdir.temporary-panel" {
                    tr_static!("temporary-create")
                } else {
                    m.contributions["virtualPanel"]["title"].as_str().unwrap()
                },
            )
        })
}
pub(crate) fn find(id: &str) -> Option<&'static Linked> {
    all().find(|m| m.id().eq_ignore_ascii_case(id))
}

pub(crate) fn check_external(id: &str) -> Result<()> {
    ensure!(
        find(id).is_none()
            && !matches!(
                id.to_ascii_lowercase().as_str(),
                "dotdir.git" | "dotdir.remote" | "dotdir.processes"
            )
            && !id.eq_ignore_ascii_case("dotdir.disk-images")
            && !id.eq_ignore_ascii_case("dotdir.named-folders"),
        "{id} is bound to a built-in implementation"
    );
    Ok(())
}

/// Adapt to the older service readers without allowing a contribution to
/// replace the identity, API version or runtime of its owner.
pub(crate) fn service_data(raw: serde_json::Value) -> Result<serde_json::Value> {
    if raw.get("format").is_none() {
        return Ok(raw);
    }
    let m = ExtensionManifest::dotdir(raw)?;
    ensure!(m.runtimes.is_empty(), "Expected declarative contributions");
    Ok(service_groups(
        &m.identity.id(),
        &serde_json::Value::Object(m.contributions),
    ))
}

pub(crate) fn service_groups(id: &str, groups: &serde_json::Value) -> serde_json::Value {
    let mut data = serde_json::json!({"id":id,"api_version":1});
    for key in ["locationAliases", "keymaps", "workspaceRootMarkers"] {
        if let Some(group) = groups.get(key) {
            data[key] = group.clone();
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_rejects_linked_collisions_and_keeps_the_real_owner() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("extension");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            root.join("package.json"),
            r#"{"publisher":"DotDir","name":"IMAGE-VIEWER","version":"999.0.0","main":"fake.js"}"#,
        )
        .unwrap();
        assert!(crate::open_vsx::discover_package(temp.path()).is_none());
        let raw = serde_json::json!({"format":1,"api_version":1,"id":"example.tools","name":"Tools","version":"1.0.0","runtime":"declarative","contributes":{"id":"dotdir.zip","api_version":42,"keymaps":[]}});
        let data = service_data(raw).unwrap();
        assert_eq!(data["id"], "example.tools");
        assert_eq!(data["api_version"], 1);
        assert!(data["keymaps"].is_array());
    }
    #[test]
    fn external_packages_cannot_claim_linked_bindings() {
        assert!(check_external("DotDir.Git").is_err());
        let mut ids = std::collections::HashSet::new();
        for m in all() {
            assert!(ids.insert(m.id()));
            assert!(check_external(&m.id().to_uppercase()).is_err());
        }
        assert!(check_external("dotdir.disk-images").is_err());
        assert!(check_external("other.zip").is_ok());
    }
}

#[test]
fn every_embedded_directory_has_a_valid_source_manifest() -> Result<()> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/embedded");
    for entry in std::fs::read_dir(root)? {
        let path = entry?.path();
        if !path.is_dir() || path.file_name().unwrap().to_string_lossy().starts_with('.') {
            continue;
        }
        let raw: serde_json::Value =
            dotdir_extension_api::manifest_bytes(&std::fs::read(path.join("extension.yaml"))?)?;
        let manifest = ExtensionManifest::source(raw.clone())?;
        if raw["runtime"] == "native" {
            assert!(
                ExtensionManifest::dotdir(raw).is_err(),
                "unsigned source must not pass installed validation"
            );
            let m = find(&manifest.identity.id()).expect("registered native provider");
            assert_eq!(crate::open_vsx::Entry::bundled(m).id(), m.id());
            if m.available {
                assert!(!crate::open_vsx_features::bundled(m).is_empty());
            }
            assert!(m.require(&node_semver::Range::parse(">9999")?).is_err());
            assert_eq!(
                m.require(&node_semver::Range::parse("*")?).is_ok(),
                m.available
            );
        }
    }
    Ok(())
}
