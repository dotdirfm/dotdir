//! Both transports use the same marker discovery and signed package boundary.
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Feature {
    Diff,
    Staging,
    Commit,
    Branches,
    Remotes,
    Stash,
    History,
    GitExtension,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    pub label: String,
    pub marker: String,
    /// None selects the original one-shot protocol. A repository always supports status.
    pub repository: Option<Vec<Feature>>,
}

impl Declaration {
    pub fn read(contributes: &Value) -> Result<Option<Self>> {
        let current = contributes.get("dotdirSourceControl");
        if let Some(old) = contributes.get("dotdirGit") {
            ensure!(
                current.is_none() && old["version"] == 1,
                "Ambiguous or unsupported legacy repository"
            );
            use Feature::*;
            return Ok(Some(Self {
                label: "Git".into(),
                marker: ".git".into(),
                repository: Some(vec![
                    Diff,
                    Staging,
                    Commit,
                    Branches,
                    Remotes,
                    Stash,
                    History,
                    GitExtension,
                ]),
            }));
        }
        let Some(value) = current else {
            return Ok(None);
        };
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            version: u32,
            label: String,
            marker: String,
            #[serde(default)]
            capabilities: Vec<Feature>,
        }
        let Raw {
            version,
            label,
            marker,
            capabilities,
        } = serde_json::from_value(value.clone())?;
        ensure!(
            !label.trim().is_empty()
                && marker.starts_with('.')
                && marker.len() > 1
                && marker != ".."
                && marker
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)),
            "Invalid source control label or marker"
        );
        let repository = match version {
            1 if capabilities.is_empty() => None,
            2 => Some(capabilities),
            _ => anyhow::bail!("Unsupported source control declaration"),
        };
        Ok(Some(Self {
            label,
            marker,
            repository,
        }))
    }

    pub fn root<'a>(&self, folder: &'a Path) -> Option<&'a Path> {
        folder.ancestors().find(|p| {
            p.join(&self.marker)
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir() || (self.repository.is_some() && m.is_file()))
        })
    }
    pub fn supports(&self, feature: Feature) -> bool {
        self.repository
            .as_ref()
            .is_some_and(|features| features.contains(&feature))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn versions_and_boundaries() {
        let old = json!({"dotdirGit":{"version":1}});
        assert!(
            Declaration::read(&old)
                .unwrap()
                .unwrap()
                .supports(Feature::Staging)
        );
        let mut m = json!({"dotdirSourceControl":{"version":1,"label":"Example","marker":".repo"}});
        let simple = Declaration::read(&m).unwrap().unwrap();
        assert!(simple.repository.is_none());
        m["dotdirSourceControl"]["version"] = 2.into();
        m["dotdirSourceControl"]["capabilities"] = json!(["diff"]);
        let rich = Declaration::read(&m).unwrap().unwrap();
        assert!(rich.supports(Feature::Diff) && !rich.supports(Feature::Commit));
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("nested");
        std::fs::create_dir(dir.path().join(".repo")).unwrap();
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(nested.join(".repo"), "worktree").unwrap();
        assert_eq!(rich.root(&nested), Some(nested.as_path()));
        assert_eq!(simple.root(&nested), Some(dir.path()));
        for (key, value) in [
            ("marker", json!("../escape")),
            ("version", json!(3)),
            ("capabilities", json!(["unknown"])),
        ] {
            let mut bad = m.clone();
            bad["dotdirSourceControl"][key] = value;
            assert!(Declaration::read(&bad).is_err());
        }
        m["dotdirGit"] = old["dotdirGit"].clone();
        assert!(Declaration::read(&m).is_err());
    }
}
