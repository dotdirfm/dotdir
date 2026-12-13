//! Shared snapshot format for interactive file-style listings.
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListingColumn {
    pub label: String,
    #[serde(default = "unit_width")]
    pub width: u16,
    #[serde(default)]
    pub hidden: bool,
}
fn unit_width() -> u16 {
    1
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RowPresentation {
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub actions: Vec<ListingAction>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListingRow {
    #[serde(flatten)]
    pub presentation: RowPresentation,
    #[serde(rename = "parentId", default)]
    pub parent_id: Option<String>,
    #[serde(rename = "fileRef", default)]
    pub file_ref: Option<String>,
    pub id: String,
    pub cells: Vec<Value>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListingAction {
    pub id: String,
    pub label: String,
    /// Optional file-panel command for the focused row.
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub confirmation: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Request {
    Refresh {
        host: u32,
    },
    Action {
        id: String,
        focused: Option<String>,
        selected: Vec<String>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reply {
    Snapshot(VirtualPanel),
    Preview { name: String, text: String },
    Reveal(std::path::PathBuf),
    Refresh,
}
pub type Response = Result<Reply, String>;
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualPanel {
    #[serde(default)]
    pub refresh_interval_ms: Option<u64>,
    #[serde(default)]
    pub single_selection: bool,
    #[serde(default)]
    pub description: String,
    pub columns: Vec<ListingColumn>,
    pub rows: Vec<ListingRow>,
    #[serde(default)]
    pub actions: Vec<ListingAction>,
    #[serde(default)]
    pub default_action: Option<String>,
}
impl VirtualPanel {
    pub fn validate(&self) -> Result<()> {
        use std::collections::HashSet;
        if self
            .refresh_interval_ms
            .is_some_and(|ms| !(250..=86_400_000).contains(&ms))
        {
            bail!("refreshIntervalMs must be between 250 and 86400000")
        }
        let valid = |id: &str| {
            !id.trim().is_empty() && id.len() <= 512 && !id.chars().any(char::is_control)
        };
        if self.columns.iter().all(|c| c.hidden)
            || !(1..=32).contains(&self.columns.len())
            || self
                .columns
                .iter()
                .any(|c| !valid(&c.label) || c.width == 0)
            || self.rows.len() > 10000
            || self.actions.len() > 16
        {
            bail!("Invalid virtual panel dimensions or column")
        }
        let mut ids = HashSet::new();
        for row in &self.rows {
            let style = &row.presentation;
            let mut actions = HashSet::new();
            let mut commands = HashSet::new();
            for a in &style.actions {
                if let Some(command) = &a.command {
                    if !matches!(
                        command.as_str(),
                        "open" | "view" | "trash" | "delete-permanently"
                    ) || !commands.insert(command)
                    {
                        bail!("Invalid or duplicate row command");
                    }
                    if matches!(command.as_str(), "trash" | "delete-permanently")
                        && a.confirmation.is_none()
                    {
                        bail!("Destructive row command requires confirmation");
                    }
                }
                if a.confirmation.as_deref().is_some_and(|s| !valid(s)) {
                    bail!("Invalid row confirmation");
                }
            }
            if style.icon.iter().chain(&style.color).any(|v| !valid(v))
                || style.actions.len() > 16
                || style
                    .actions
                    .iter()
                    .any(|a| !valid(&a.id) || !valid(&a.label) || !actions.insert(&a.id))
            {
                bail!("Invalid virtual panel row presentation or duplicate row action")
            }
            if row.parent_id.as_ref().is_some_and(|id| !valid(id))
                || !valid(&row.id)
                || !ids.insert(&row.id)
                || row.cells.len() != self.columns.len()
                || row.cells.iter().any(|v| {
                    !v.is_string()
                        && !v.is_number()
                        && !(v["text"].is_string() && v["value"].is_number())
                })
            {
                bail!("Invalid or duplicate virtual panel row")
            }
        }
        ids.clear();
        for a in &self.actions {
            if a.command.is_some()
                || a.confirmation.is_some()
                || !valid(&a.id)
                || !valid(&a.label)
                || !ids.insert(&a.id)
            {
                bail!("Invalid or duplicate virtual panel action")
            }
        }
        if self
            .default_action
            .as_ref()
            .is_some_and(|id| !ids.contains(id))
        {
            bail!("Unknown default virtual panel action")
        }
        Ok(())
    }
}
#[test]
fn rejects_broken_cell_or_schema() {
    let mut panel:VirtualPanel=serde_json::from_value(serde_json::json!({"columns":[{"label":"X"}],"rows":[{"id":"a","cells":[{"value":3,"text":"3s"}]}]})).unwrap();
    panel.validate().unwrap();
    panel.columns[0].hidden = true;
    assert!(panel.validate().is_err());
    panel.columns[0].hidden = false;
    panel.rows[0].cells[0]["value"] = "3".into();
    assert!(panel.validate().is_err());
}

#[test]
fn destructive_bindings_are_unambiguous_and_confirmed() {
    let mut v:VirtualPanel=serde_json::from_value(serde_json::json!({"columns":[{"label":"Item"}],"rows":[{"id":"a","cells":[1],"actions":[{"id":"del","command":"trash","label":"Delete"}]}]})).unwrap();
    assert!(v.validate().is_err());
    v.rows[0].presentation.actions[0].confirmation = Some("Delete?".into());
    v.validate().unwrap();
    let mut duplicate = v.rows[0].presentation.actions[0].clone();
    duplicate.id = "other".into();
    v.rows[0].presentation.actions.push(duplicate);
    assert!(v.validate().is_err());
}

/// Linked providers operate on a single edit at a time. Handles are scoped
/// to the call. Display strings never grant access to filesystem locations.
pub mod references {
    use super::VirtualPanel;
    use std::collections::HashSet;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct Handle(pub usize);
    pub struct Entry {
        pub handle: Handle,
        pub name: String,
        pub display_path: String,
        pub directory: bool,
        pub missing: bool,
    }
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Row {
        pub handle: Handle,
        pub cells: Vec<String>,
    }
    pub enum Edit {
        Add(Vec<Entry>),
        Restore(Vec<Entry>),
        Remove(HashSet<Handle>),
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Action {
        SaveAs,
        OpenCollection,
        Reveal,
        RemoveReferences,
    }
    /// The host owns focus, persistence and filesystem operations. A linked
    /// provider defines the schema, collection policy and toolbar intents.
    pub trait ReferencePanel: Send + Sync {
        fn schema(&self) -> VirtualPanel;
        fn update(&self, current: Vec<Row>, edit: Edit) -> Vec<Row>;
        fn action(&self, id: &str) -> Option<Action>;
    }
}

/// Scoped, opaque persistent records for a linked panel. The host chooses how
/// to encode locations and supplies only the panel's own storage.
pub trait NamedRecords {
    type Item;
    fn names(&self) -> Result<Vec<(i64, String)>>;
    fn insert(&self, name: &str, data: &[Self::Item]) -> Result<Option<i64>>;
    fn replace(&self, id: i64, data: &[Self::Item]) -> Result<bool>;
    fn remove_named(&self, id: i64, name: &str) -> Result<bool>;
    fn read_named(&self, id: i64) -> Result<(String, Vec<Self::Item>)>;
}
