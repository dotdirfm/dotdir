//! Text projection only. The serializer retains metadata and binary outputs.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    pub language: String,
    pub text: String,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub executable: bool,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notebook {
    pub id: String,
    pub label: String,
    pub version: u64,
    #[serde(default)]
    pub cells: Vec<Cell>,
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub dirty: bool,
    #[serde(default)]
    pub show: bool,
}
impl Notebook {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.id.is_empty()
                && self.id.len() <= 4096
                && !self.label.trim().is_empty()
                && self.label.len() <= 512,
            "Invalid notebook identity"
        );
        ensure!(
            self.cells.len() <= 4096
                && self.cells.iter().all(|c| c.language.len() <= 128)
                && self
                    .cells
                    .iter()
                    .map(|c| c.text.len() + c.output.len())
                    .sum::<usize>()
                    <= 3 * 1024 * 1024,
            "Notebook preview too large"
        );
        Ok(())
    }
}
