//! Numeric command-host observations only. Never retain arguments, settings,
//! log messages, stack traces, workspace names or document snapshots.
use super::*;
const MAX_ROWS: usize = 128;
#[derive(Default)]
pub(super) struct Row {
    activation: Option<(Reason, u64)>,
    commands: u64,
    last_ms: u64,
    errors: u64,
    stops: u64,
}
#[derive(Clone, Copy, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Reason {
    Command,
    Event,
    Dependency,
    Restore,
    Api,
}

#[derive(Default)]
pub(super) struct Metrics(BTreeMap<String, Row>);
impl Metrics {
    pub(super) fn row(&mut self, id: &str) -> Option<&mut Row> {
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return None;
        }
        if self.0.len() >= MAX_ROWS && !self.0.contains_key(id) {
            return None;
        }
        Some(self.0.entry(id.into()).or_default())
    }
    pub fn stopped(&mut self, id: &str) {
        if let Some(row) = self.0.get_mut(id) {
            row.stops += 1;
        }
    }
}

impl Host {
    pub fn activation_metric(
        &mut self,
        host: u64,
        id: &str,
        reason: Reason,
        elapsed: u64,
        failed: bool,
    ) {
        if self.routes.get(id) == Some(&host)
            && let Some(row) = self.metrics.row(id)
        {
            row.activation = Some((reason, elapsed));
            row.errors += u64::from(failed);
        }
    }
    pub fn finished_command(&mut self, p: &Pending, failed: bool) {
        if let Some(row) = self.metrics.row(&p.extension) {
            row.commands += 1;
            row.errors += u64::from(failed);
            row.last_ms = p.started.elapsed().as_millis() as u64;
        }
    }
    pub fn diagnostics(&self) -> String {
        let mut rows = serde_json::Map::new();
        for (id, row) in &self.metrics.0 {
            let pending = self.pending.as_ref().filter(|p| p.extension == *id);
            rows.insert(id.clone(),serde_json::json!({
                "sharedHost": self.routes.get(id).filter(|host|self.processes.contains_key(host)),
                "activationReason":row.activation.map(|v|v.0),
                "activationMs":row.activation.map(|v|v.1),
                "commands":row.commands,"lastCommandMs":row.last_ms,
                "pendingCommandMs":pending.map(|p|p.started.elapsed().as_millis() as u64),
                "failures":row.errors,"hostStops":row.stops
            }));
        }
        serde_json::to_string_pretty(
            &serde_json::json!({"activeCommandHosts":self.processes.len(),"extensions":rows}),
        )
        .unwrap()
    }
}

#[test]
fn report_is_bounded_and_drops_unknown_senders_and_paths() {
    let mut h = Host::new(
        Default::default(),
        Default::default(),
        Default::default(),
        |_| {},
    );
    h.routes.insert("fixture.slow".into(), 1);
    h.activation_metric(2, "fixture.slow", Reason::Api, 1, false);
    assert!(!h.diagnostics().contains("fixture.slow"));
    h.activation_metric(1, "fixture.slow", Reason::Event, 1300, true);
    h.disconnect(1);
    let json: serde_json::Value = serde_json::from_str(&h.diagnostics()).unwrap();
    let row = &json["extensions"]["fixture.slow"];
    assert_eq!(row["activationMs"], 1300);
    assert_eq!(row["failures"], 1);
    assert_eq!(row["hostStops"], 1);
    assert!(row["sharedHost"].is_null());
    assert!(h.metrics.row("/secret/path").is_none());
    for i in 0..200 {
        h.metrics.row(&format!("fixture.{i}"));
    }
    assert_eq!(h.metrics.0.len(), MAX_ROWS);
}
