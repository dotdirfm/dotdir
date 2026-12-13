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
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListingAction {
    pub id: String,
    pub label: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualPanel {
    #[serde(default)]
    pub refresh_interval_ms: Option<u64>,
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
            if !valid(&a.id) || !valid(&a.label) || !ids.insert(&a.id) {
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
