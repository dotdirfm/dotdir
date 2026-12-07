//! Linked implementations are selected by the executable. External packages
//! cannot shadow them, even when a particular build omits an optional provider.
use anyhow::{Result, ensure};
use dotdir_extension_api::ExtensionManifest;

pub(crate) fn declaration(raw: &str) -> ExtensionManifest {
    let m = ExtensionManifest::dotdir(serde_json::from_str(raw).expect("bundled JSON"))
        .expect("valid bundled manifest");
    assert!(m.runtimes.is_empty());
    m
}

pub(crate) fn check_external(id: &str) -> Result<()> {
    let normalized = id.to_ascii_lowercase();
    ensure!(
        !crate::archive_extensions::OWNERS.contains(&normalized.as_str())
            && !matches!(
                normalized.as_str(),
                "dotdir.git"
                    | "dotdir.processes"
                    | "dotdir.remote"
                    | "dotdir.json-language"
                    | "dotdir.image-viewer"
                    | "dotdir.named-folders"
            ),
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
            r#"{"publisher":"DotDir","name":"ZIP","version":"999.0.0","main":"fake.js"}"#,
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
        for format in crate::archive_extensions::BUNDLED.iter() {
            // ISO is the historical session identifier, independent of package ID.
            assert!(
                check_external(if format.id == "iso" {
                    "dotdir.disk-images"
                } else {
                    format.id
                })
                .is_err()
            );
        }
        assert!(check_external("other.zip").is_ok());
    }
}
