//! Translate OS samples into a provider-owned, interactive listing.
use super::{Identity, Info, Monitor};
use anyhow::{Context, Result, bail, ensure};
use dotdir_provider_api::panel::{
    ListingAction, ListingColumn, ListingRow, Reply, Request, RowPresentation, VirtualPanel,
};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Processes {
    monitor: Monitor,
    host: Option<u32>,
    rows: HashMap<String, Info>,
}

impl Processes {
    pub(super) fn handle(&mut self, request: Request) -> Result<Reply> {
        match request {
            Request::Refresh { host } => {
                self.host = Some(host);
                let samples = self.monitor.sample();
                let panel = snapshot(&samples, host);
                self.rows = samples.into_iter().map(|p| (p.id.key(), p)).collect();
                Ok(Reply::Snapshot(panel))
            }
            Request::Action {
                id,
                focused,
                selected,
            } => {
                let host = self.host.context("Refresh the process list first")?;
                let key = focused.context("Select a process")?;
                ensure!(
                    selected.as_slice() == [key.as_str()],
                    "Select exactly one process"
                );
                let p = self
                    .rows
                    .get(&key)
                    .context("The process has exited. Refresh the list.")?;
                match id.as_str() {
                    "details" => Ok(Reply::Preview {
                        name: format!("{} ({})", label(&p.name), p.id.pid),
                        text: details(p),
                    }),
                    "reveal" => Ok(Reply::Reveal(
                        p.exe.clone().context("Executable location unavailable")?,
                    )),
                    "terminate" | "force" => {
                        ensure!(p.id.allowed(host), "This process is protected");
                        p.id.terminate(id == "force")?;
                        self.rows.remove(&key);
                        Ok(Reply::Refresh)
                    }
                    _ => bail!("Unknown process action"),
                }
            }
        }
    }
}

impl Identity {
    fn key(self) -> String {
        format!("{}:{}", self.pid, self.started)
    }
    fn allowed(self, host: u32) -> bool {
        self.pid != host && self.can_stop()
    }
}

fn label(name: &str) -> String {
    name.chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .take(96)
        .collect()
}
fn cpu(p: &Info) -> String {
    p.cpu.map_or_else(|| "—".into(), |v| format!("{v:.1}%"))
}
fn memory(n: u64) -> Value {
    json!({"value":n,"text":size(n)})
}
fn actions(p: &Info, host: u32) -> Vec<ListingAction> {
    let mut actions = vec![];
    let mut add = |id: &str, command: &str, title: &str, confirmation: Option<String>| {
        actions.push(ListingAction {
            id: id.into(),
            command: Some(command.into()),
            label: title.into(),
            confirmation,
        });
    };
    add(
        "details",
        "view",
        tr_static!("panel-actions-view-process-information"),
        None,
    );
    if p.exe.is_some() {
        add(
            "reveal",
            "open",
            tr_static!("panel-actions-reveal-executable"),
            None,
        );
    }
    if p.id.allowed(host) {
        for (command, force) in [("trash", cfg!(windows)), ("delete-permanently", true)] {
            let verb = if force {
                tr_static!("panel-actions-force-terminate")
            } else {
                tr_static!("panel-actions-terminate")
            };
            let question = crate::tr!(
                "panel-actions-pid-unsaved-work-may-be",
                verb = verb.to_string(),
                name = (label(&p.name)).to_string(),
                pid = p.id.pid.to_string()
            );
            add(
                if command == "trash" {
                    "terminate"
                } else {
                    "force"
                },
                command,
                &crate::tr!("panel-actions-process", verb = verb.to_string()),
                Some(question),
            );
        }
    }
    actions
}

fn snapshot(samples: &[Info], host: u32) -> VirtualPanel {
    let ids: HashMap<_, _> = samples.iter().map(|p| (p.id.pid, p.id)).collect();
    let columns = [
        (tr_static!("panel-snapshot-process"), 33),
        ("PID", 11),
        ("CPU", 11),
        (tr_static!("panel-snapshot-memory"), 16),
        (tr_static!("panel-snapshot-user"), 15),
        (tr_static!("panel-snapshot-status"), 14),
        (tr_static!("panel-snapshot-parent-pid"), 12),
        (tr_static!("panel-snapshot-uptime"), 15),
        (tr_static!("panel-snapshot-virtual"), 16),
        (tr_static!("panel-snapshot-read"), 16),
        (tr_static!("panel-snapshot-written"), 16),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (label, width))| ListingColumn {
        label: label.into(),
        width,
        hidden: i >= 6,
    })
    .collect();
    let rows = samples
        .iter()
        .map(|p| {
            // PID reuse can make a new process look like an older process's parent.
            let parent = p
                .parent
                .and_then(|pid| ids.get(&pid))
                .filter(|&&id| id != p.id && id.started <= p.id.started);
            let uptime = format!(
                "{}:{:02}:{:02}",
                p.uptime / 3600,
                (p.uptime / 60) % 60,
                p.uptime % 60
            );
            ListingRow {
                id: p.id.key(),
                parent_id: parent.map(|i| i.key()),
                file_ref: None,
                presentation: RowPresentation {
                    icon: Some("server-process".into()),
                    color: None,
                    actions: actions(p, host),
                },
                cells: vec![
                    label(&p.name).into(),
                    p.id.pid.into(),
                    json!({"value":p.cpu.unwrap_or_default(),"text":cpu(p)}),
                    memory(p.bytes),
                    p.user.clone().into(),
                    p.status.clone().into(),
                    p.parent.map_or_else(|| "—".into(), Value::from),
                    json!({"value":p.uptime,"text":uptime}),
                    memory(p.virtual_bytes),
                    memory(p.read_bytes),
                    memory(p.written_bytes),
                ],
            }
        })
        .collect();
    VirtualPanel {
        columns,
        rows,
        description: tr_static!("panel-snapshot-f3-details-enter-reveal-executable").into(),
        single_selection: true,
        refresh_interval_ms: Some(1000),
        actions: vec![],
        default_action: None,
    }
}

fn details(p: &Info) -> String {
    crate::tr!(
        "panel-details-process-pid-parent-pid-user-status",
        name = (label(&p.name)).to_string(),
        pid = p.id.pid.to_string(),
        parent = (p.parent.map_or_else(|| "—".into(), |v| v.to_string())).to_string(),
        user = p.user.to_string(),
        status = p.status.to_string(),
        cpu = (cpu(p)).to_string(),
        memory = (size(p.bytes)).to_string(),
        seconds = p.uptime,
        virtualSize = (size(p.virtual_bytes)).to_string(),
        read = (size(p.read_bytes)).to_string(),
        written = (size(p.written_bytes)).to_string(),
        path = (p
            .exe
            .as_deref()
            .map_or_else(|| "—".into(), |v| v.display().to_string()))
        .to_string()
    )
}
fn size(n: u64) -> String {
    format!("{:.1} MiB", n as f64 / 1048576.)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tree_links_only_to_a_parent_that_existed_at_start() {
        let mut samples = Monitor::default().sample();
        let mut p = samples.pop().unwrap();
        p.name = "example".into();
        p.id = Identity {
            pid: 42,
            started: 100,
        };
        p.parent = Some(41);
        let mut parent = p.clone();
        parent.id = Identity {
            pid: 41,
            started: 99,
        };
        parent.parent = None;
        let panel = snapshot(&[p.clone(), parent.clone()], 42);
        assert_eq!(panel.rows[0].parent_id.as_deref(), Some("41:99"));
        parent.id.started += 2;
        let panel = snapshot(&[p, parent], 42);
        assert!(panel.rows[0].parent_id.is_none());
        assert_eq!(panel.rows[0].id, "42:100");
    }
}
