//! Runtime-independent test discovery and execution snapshots.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Controller {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default)]
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub coverage: Vec<Coverage>,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub disposed: bool,
    #[serde(default)]
    pub run: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub path: String,
    pub covered: u32,
    pub total: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub label: String,
    pub command: Option<String>,
    pub tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub parent: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub state: State,
    #[serde(default)]
    pub message: String,
}
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum State {
    #[default]
    Idle,
    Queued,
    Running,
    Passed,
    Failed,
    Skipped,
    Errored,
    Cancelled,
}

impl Controller {
    pub fn validate(&self) -> Result<()> {
        let valid = |id: &str| {
            !id.trim().is_empty() && id.len() <= 4096 && !id.chars().any(char::is_control)
        };
        ensure!(valid(&self.id), "Invalid test controller id");
        if self.disposed {
            return Ok(());
        }
        ensure!(
            valid(&self.label)
                && self.coverage.len() <= 512
                && self
                    .coverage
                    .iter()
                    .all(|c| valid(&c.path) && c.covered <= c.total)
                && self.items.len() <= 20_000
                && self.profiles.len() <= 128
                && self.profiles.len().saturating_mul(self.items.len()) <= 50000
                && self.output.len() <= 65536,
            "Invalid test controller"
        );
        let mut ids = HashSet::new();
        for p in &self.profiles {
            ensure!(
                valid(&p.id)
                    && valid(&p.label)
                    && ids.insert(&p.id)
                    && p.command.as_deref().is_none_or(valid),
                "Invalid test profile"
            );
        }
        let mut levels = HashMap::new();
        for item in &self.items {
            let depth = match &item.parent {
                None => 0,
                Some(parent) => {
                    *levels
                        .get(parent)
                        .ok_or_else(|| anyhow::anyhow!("Unknown test parent"))?
                        + 1
                }
            };
            ensure!(
                depth <= 64
                    && valid(&item.id)
                    && valid(&item.label)
                    && item.message.len() <= 8192
                    && levels.insert(&item.id, depth).is_none(),
                "Invalid or duplicate test item"
            );
        }
        Ok(())
    }
}

#[test]
fn rejects_broken_test_trees() {
    let mut c:Controller=serde_json::from_str(r#"{"id":"suite","label":"Unit","items":[{"id":"s","label":"Suite"},{"id":"s/a","parent":"s","label":"A","state":"passed"}]}"#).unwrap();
    c.validate().unwrap();
    c.items.reverse();
    assert!(c.validate().is_err());
    c.items.reverse();
    c.items.push(c.items[1].clone());
    assert!(c.validate().is_err());
}
