//! A debug backend owns its adapter connection. The desktop owns interaction.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub id: i64,
    pub name: String,
    pub path: Option<String>,
    pub line: Option<u32>,
    #[serde(default)]
    pub values: Vec<InlineValue>,
    #[serde(default)]
    pub variables: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InlineValue {
    /// One-based, like stack frame lines.
    pub line: u32,
    pub text: String,
    /// Suppress stale values after a line changes.
    pub source: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Starting,
    Running,
    Stopped,
    Ended,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub id: String,
    pub label: String,
    pub status: Status,
    #[serde(default)]
    pub frames: Vec<Frame>,
    #[serde(default)]
    pub output: String,
}
impl Snapshot {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.id.is_empty()
                && self.id.len() <= 256
                && !self.label.trim().is_empty()
                && self.label.len() <= 512,
            "Invalid session identity"
        );
        ensure!(
            self.frames.len() <= 256
                && self.output.len() <= 65536
                && self.frames.iter().all(
                    |f| f.name.len() <= 1024 && f.path.as_ref().is_none_or(|s| s.len() <= 4096)
                ),
            "Debug snapshot too large"
        );
        let variables = self.frames.iter().flat_map(|f| &f.variables);
        ensure!(
            variables.clone().count() <= 128
                && variables
                    .clone()
                    .all(|s| s.len() <= 1024 && !s.chars().any(char::is_control)),
            "Invalid debug variables"
        );
        let values = self.frames.iter().flat_map(|f| &f.values);
        ensure!(
            values.clone().count() <= 128
                && values.clone().all(|v| v.line > 0
                    && !v.text.is_empty()
                    && v.text.len() <= 1024
                    && !v.text.chars().any(char::is_control))
                && values.map(|v| v.source.len() + v.text.len()).sum::<usize>() <= 128 * 1024,
            "Invalid debug values"
        );
        ensure!(
            self.status == Status::Stopped || self.frames.is_empty(),
            "Running session has stale frames"
        );
        Ok(())
    }
}
#[test]
fn rejects_stale_debug_frames() {
    let mut snapshot: Snapshot = serde_json::from_str(
        r#"{"id":"a","label":"Unit","status":"stopped","frames":[{"id":1,"name":"fn"}]}"#,
    )
    .unwrap();
    snapshot.validate().unwrap();
    snapshot.status = Status::Running;
    assert!(snapshot.validate().is_err());
}

#[test]
fn inline_values_are_bounded_single_line_and_one_based() {
    let mut snapshot:Snapshot=serde_json::from_str(r#"{"id":"a","label":"Unit","status":"stopped","frames":[{"id":1,"name":"main","values":[{"line":1,"text":"x = 2","source":"return x"}]}]}"#).unwrap();
    snapshot.validate().unwrap();
    snapshot.frames[0].values[0].line = 0;
    assert!(snapshot.validate().is_err());
    snapshot.frames[0].values[0].line = 1;
    snapshot.frames[0].values[0].text.push('\n');
    assert!(snapshot.validate().is_err());
}
