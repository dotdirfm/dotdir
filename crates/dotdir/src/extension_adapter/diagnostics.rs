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
    last_host: Option<u64>,
    restarts: u64,
}
impl Row {
    pub(super) fn running(&mut self, host: u64) {
        if self.last_host.replace(host).is_some_and(|old| old != host) {
            self.restarts += 1;
            self.activation = None;
        }
    }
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

pub(super) fn enabled() -> bool {
    std::env::var_os("DOTDIR_DISABLE_HOST_METRICS").is_none()
}

pub(super) struct Metrics {
    rows: BTreeMap<String, Row>,
    enabled: bool,
}
impl Default for Metrics {
    fn default() -> Self {
        Self {
            rows: Default::default(),
            enabled: enabled(),
        }
    }
}
impl Metrics {
    pub(super) fn row(&mut self, id: &str) -> Option<&mut Row> {
        if !self.enabled
            || id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return None;
        }
        if self.rows.len() >= MAX_ROWS && !self.rows.contains_key(id) {
            return None;
        }
        if !self.rows.contains_key(id) {
            self.rows.insert(id.into(), Row::default());
        }
        self.rows.get_mut(id)
    }
    pub fn stopped(&mut self, id: &str) {
        if let Some(row) = self.rows.get_mut(id) {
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
            row.running(host);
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
        for (id, row) in &self.metrics.rows {
            let pending = self.pending.as_ref().filter(|p| p.extension == *id);
            rows.insert(id.clone(),serde_json::json!({
                "sharedHost": self.routes.get(id).filter(|host|self.processes.contains_key(host)),
                "activationReason":row.activation.map(|v|v.0),
                "activationMs":row.activation.map(|v|v.1),
                "commands":row.commands,"lastCommandMs":row.last_ms,
                "pendingCommandMs":pending.map(|p|p.started.elapsed().as_millis() as u64),
                "failures":row.errors,"hostStops":row.stops,"hostRestarts":row.restarts
            }));
        }
        serde_json::to_string_pretty(
            &serde_json::json!({"collectionEnabled":self.metrics.enabled,"activeCommandHosts":self.processes.len(),"extensions":rows}),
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
    h.metrics.enabled = true;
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
    assert_eq!(h.metrics.rows.len(), MAX_ROWS);
}

#[test]
fn stalled_host_restart_and_disposal() {
    use std::time::{Duration, Instant};
    let mut h = Host::new(
        Default::default(),
        Default::default(),
        Default::default(),
        |_| {},
    );
    h.metrics.enabled = true;
    let id = "test.slow";
    h.routes.insert(id.into(), 1);
    h.activation_metric(1, id, Reason::Command, 2100, false);
    h.pending = Some(Pending {
        id: 2,
        document: None,
        version: 1,
        text: "private contents".into(),
        extension: id.into(),
        command: "private token".into(),
        started: Instant::now() - Duration::from_secs(3),
        deadline: Instant::now(),
    });
    let report = || serde_json::from_str::<serde_json::Value>(&h.diagnostics()).unwrap();
    assert!(
        report()["extensions"][id]["pendingCommandMs"]
            .as_u64()
            .unwrap()
            >= 3000
    );
    assert!(!h.diagnostics().contains("private"));
    assert!(h.disconnect(1).is_some());
    h.routes.insert(id.into(), 2);
    h.activation_metric(2, id, Reason::Restore, 5, false);
    h.reset();
    let json: serde_json::Value = serde_json::from_str(&h.diagnostics()).unwrap();
    let row = &json["extensions"][id];
    assert_eq!(row["hostRestarts"], 1);
    assert_eq!(row["hostStops"], 2);
    assert!(row["pendingCommandMs"].is_null());
    assert_eq!(row["failures"], 1);
    assert_eq!(row["activationMs"], 5);
    h.metrics.enabled = false;
    assert!(h.metrics.row(id).is_none());
}

#[test]
#[ignore = "report-only timing sample"]
fn inspector_collection_overhead() {
    use std::{hint::black_box, time::Instant};
    for enabled in [false, true] {
        let mut metrics = Metrics {
            enabled,
            rows: Default::default(),
        };
        let start = Instant::now();
        for _ in 0..100000 {
            if let Some(row) = black_box(&mut metrics).row(black_box("test.command")) {
                row.running(1);
                row.commands += 1;
            }
        }
        eprintln!(
            "metrics enabled={enabled} 100000 updates {:?}",
            start.elapsed()
        );
        assert_eq!(metrics.rows.len(), usize::from(enabled));
    }
}
