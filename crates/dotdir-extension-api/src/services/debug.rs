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
