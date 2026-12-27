//! Native protocol v1. A service describes a role, never permission to call the host.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    Archive,
    Commands,
    ComponentRuntime,
    TreeSitter,
    Filesystem,
    Panel,
    SourceControl,
    Viewer,
    Language,
    ProjectedDocuments,
    Projection,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Execution {
    Worker,
    Library,
    LanguageServer,
    Stream,
}

impl Capability {
    pub fn execution(self) -> Execution {
        match self {
            Self::TreeSitter => Execution::Library,
            Self::Language | Self::ProjectedDocuments => Execution::LanguageServer,
            Self::Archive | Self::Filesystem => Execution::Stream,
            _ => Execution::Worker,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Providers(BTreeSet<Capability>);

impl Providers {
    pub fn contains(&self, capability: Capability) -> bool {
        self.0.contains(&capability)
    }
    pub fn iter(&self) -> impl Iterator<Item = Capability> + '_ {
        self.0.iter().copied()
    }

    pub fn parse(native: &serde_json::Value, groups: &serde_json::Value) -> Result<Self> {
        use Capability::*;
        ensure!(native["protocol"] == 1, "Unsupported provider protocol");
        let capabilities: Vec<String> = serde_json::from_value(native["capabilities"].clone())?;
        let mut declared = BTreeSet::new();
        let mut options = BTreeSet::new();
        for name in capabilities {
            if matches!(name.as_str(), "standardLibraries" | "readOnlyWorkspace") {
                ensure!(options.insert(name), "Repeated projection option");
            } else {
                let role: Capability = serde_json::from_value(name.into())?;
                ensure!(declared.insert(role), "Repeated provider {role:?}");
            }
        }
        let projected = declared.contains(&ProjectedDocuments);
        ensure!(
            options.len() == if projected { 2 } else { 0 },
            "Invalid projection options"
        );
        ensure!(!declared.is_empty(), "Missing provider capabilities");
        ensure!(
            declared.len() == 1 || !(declared.contains(&TreeSitter) || projected),
            "An in-process library or projected TypeScript service requires its own entry point"
        );
        let mut required = BTreeSet::new();
        for (field, role) in [
            ("archiveFormat", Archive),
            ("guestCommands", Commands),
            ("componentRuntime", ComponentRuntime),
            ("treeSitterGrammars", TreeSitter),
            ("remoteProtocols", Filesystem),
            ("virtualPanel", Panel),
            ("dotdirSourceControl", SourceControl),
            ("dotdirViewer", Viewer),
            ("dotdirVirtualDocuments", Projection),
        ] {
            if groups.get(field).is_some() {
                required.insert(role);
            }
        }
        let one = groups.get("languageService").is_some();
        let many = groups.get("languageServices").is_some();
        ensure!(!(one && many), "Ambiguous language service declarations");
        if projected {
            required.insert(ProjectedDocuments);
        } else if one || many {
            required.insert(Language);
        }
        ensure!(
            required == declared,
            "Provider mismatch: expected {required:?}, got {declared:?}"
        );
        Ok(Self(declared))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn services_are_order_independent_and_exact() {
        let groups = json!({"dotdirViewer":{},"archiveFormat":{}});
        let parse = |caps| Providers::parse(&json!({"protocol":1,"capabilities":caps}), &groups);
        let ok = parse(json!(["viewer", "archive"])).unwrap();
        assert!(ok.contains(Capability::Viewer) && ok.contains(Capability::Archive));
        for caps in [
            json!([]),
            json!(["viewer"]),
            json!(["archive", "viewer", "viewer"]),
            json!(["unknown"]),
            json!(["viewer", "archive", "panel"]),
        ] {
            assert!(parse(caps).is_err());
        }
        assert!(
            Providers::parse(
                &json!({"protocol":2,"capabilities":["viewer","archive"]}),
                &groups
            )
            .is_err()
        );
        assert!(
            Providers::parse(
                &json!({"protocol":1,"capabilities":["treeSitter","viewer"]}),
                &json!({"treeSitterGrammars":[],"dotdirViewer":{}})
            )
            .is_err()
        );
    }
}
