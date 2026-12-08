//! Only the host selects an importer. A package cannot register executable
//! import code by declaring an adapter ID in its own manifest.
use crate::{ExtensionManifest, Identity, package};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

pub const PROTOCOL: u32 = 1;

pub struct Importer {
    pub id: &'static str,
    pub filename: &'static str,
    identify: fn(&Value) -> Result<Identity>,
    normalize: fn(Value) -> Result<ExtensionManifest>,
}

const BUILTINS: &[Importer] = &[
    Importer {
        id: "dotdir",
        filename: "extension.yaml",
        identify: crate::dotdir_identity,
        normalize: ExtensionManifest::dotdir,
    },
    // This reader also handles historical DotDir packages. The host decides
    // which runtimes a verified package may use, independently of the reader.
    Importer {
        id: "package",
        filename: "package.json",
        identify: |v| Ok(Identity::Package(package::identity(v)?)),
        normalize: package::import,
    },
];

pub fn resolve(filename: &str, protocol: u32) -> Result<&'static Importer> {
    ensure!(
        protocol == PROTOCOL,
        "Unsupported extension importer protocol {protocol}"
    );
    BUILTINS
        .iter()
        .find(|a| a.filename == filename)
        .context("No importer for this manifest")
}

impl Importer {
    /// Lightweight inventory, including damaged packages that must remain removable.
    pub fn identify(&self, raw: &Value) -> Result<Identity> {
        (self.identify)(raw)
    }

    pub fn import(&self, raw: Value) -> Result<ExtensionManifest> {
        let expected = self.identify(&raw)?;
        let manifest = (self.normalize)(raw)?;
        ensure!(
            expected == manifest.identity,
            "Importer changed extension identity"
        );
        Ok(manifest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn dispatch_is_host_selected_and_versioned() {
        assert!(resolve("package.json", PROTOCOL + 1).is_err());
        assert!(resolve("../package.json", PROTOCOL).is_err());
        assert!(resolve("unknown", PROTOCOL).is_err());
        let raw = json!({"adapter":"dotdir","id":"spoof","publisher":"Example","name":"Tools","version":"1","main":"missing.js"});
        let package = resolve("package.json", PROTOCOL).unwrap();
        assert_eq!(
            package.import(raw.clone()).unwrap().identity.id(),
            "example.tools"
        );
        assert_eq!(
            resolve("extension.yaml", PROTOCOL)
                .unwrap()
                .import(raw)
                .unwrap()
                .identity
                .id(),
            "spoof"
        );
    }
    #[test]
    fn inconsistent_importer_cannot_reassign_ownership() {
        let bad = Importer {
            id: "test",
            filename: "test.json",
            identify: crate::dotdir_identity,
            normalize: package::import,
        };
        assert!(
            bad.import(json!({"id":"one","publisher":"other","name":"two","version":"1"}))
                .is_err()
        );
    }
}
