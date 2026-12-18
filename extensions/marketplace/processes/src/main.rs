//! Native process sampling. Keep one System across samples for CPU deltas.
#[macro_use(tr_static)]
extern crate dotdir_i18n;
use dotdir_i18n::tr;
dotdir_i18n::catalog!("ru", "zh-CN");

use anyhow::{Context, Result, ensure};

use std::path::PathBuf;
use sysinfo::{
    Pid, Process, ProcessRefreshKind, ProcessesToUpdate, Signal, System, UpdateKind, Users,
};

mod panel;
use dotdir_provider_api::{
    panel::{Request, Response},
    recv, send,
};
fn main() -> Result<()> {
    ensure!(
        std::env::args().nth(1).as_deref() == Some("--dotdir-v1"),
        "Expected provider protocol v1"
    );
    let mut provider = panel::Processes::default();
    let mut input = std::io::stdin().lock();
    while !std::io::BufRead::fill_buf(&mut input)?.is_empty() {
        let request: Request = recv(&mut input)?;
        let reply: Response = provider.handle(request).map_err(|e| e.to_string());
        send(std::io::stdout(), &reply)?;
    }
    Ok(())
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct Identity {
    pid: u32,
    started: u64,
}
#[derive(Clone)]
struct Info {
    id: Identity,
    name: String,
    cpu: Option<f32>,
    bytes: u64,
    virtual_bytes: u64,
    read_bytes: u64,
    written_bytes: u64,
    user: String,
    status: String,
    exe: Option<PathBuf>,
    parent: Option<u32>,
    uptime: u64,
}

impl Identity {
    fn can_stop(self) -> bool {
        self.pid > 1 && self.pid != std::process::id() && self.started != 0
    }
    fn of(p: &Process) -> Self {
        Self {
            pid: p.pid().as_u32(),
            started: p.start_time(),
        }
    }
    fn terminate(self, force: bool) -> Result<()> {
        ensure!(
            self.can_stop(),
            "This process cannot be stopped from DotDir"
        );
        let mut sys = System::new();
        let pid = Pid::from_u32(self.pid);
        sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), ProcessRefreshKind::new());
        let p = sys.process(pid).context("The process has already exited")?;
        ensure!(
            Self::of(p) == self,
            "The process has changed. Refresh the list and try again."
        );
        let signal = if force || cfg!(windows) {
            Signal::Kill
        } else {
            Signal::Term
        };
        let sent = p
            .kill_with(signal)
            .context("This system does not support the requested signal")?;
        ensure!(
            sent,
            "Could not stop the process. It may have exited or require additional permissions."
        );
        Ok(())
    }
}
struct Monitor {
    sys: System,
    users: Users,
    previous: std::collections::HashSet<Identity>,
}
impl Default for Monitor {
    fn default() -> Self {
        Self {
            sys: System::new(),
            users: Users::new_with_refreshed_list(),
            previous: Default::default(),
        }
    }
}
impl Monitor {
    fn sample(&mut self) -> Vec<Info> {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            ProcessRefreshKind::new()
                .with_cpu()
                .with_disk_usage()
                .with_memory()
                .with_user(UpdateKind::OnlyIfNotSet)
                .with_exe(UpdateKind::OnlyIfNotSet),
        );
        let mut rows: Vec<_> = self
            .sys
            .processes()
            .values()
            .filter(|p| p.thread_kind().is_none())
            .map(|p| {
                let id = Identity::of(p);
                Info {
                    id,
                    name: p.name().to_string_lossy().into_owned(),
                    cpu: self.previous.contains(&id).then(|| p.cpu_usage()),
                    bytes: p.memory(),
                    virtual_bytes: p.virtual_memory(),
                    read_bytes: p.disk_usage().total_read_bytes,
                    written_bytes: p.disk_usage().total_written_bytes,
                    user: p
                        .user_id()
                        .and_then(|u| self.users.get_user_by_id(u))
                        .map_or_else(|| "—".into(), |u| u.name().to_owned()),
                    status: p.status().to_string(),
                    exe: p
                        .exe()
                        .filter(|p| p.to_str().is_some())
                        .map(ToOwned::to_owned),
                    parent: p.parent().map(Pid::as_u32),
                    uptime: p.run_time(),
                }
            })
            .collect();
        self.previous = rows.iter().map(|r| r.id).collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.pid.cmp(&b.id.pid)));
        rows
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn samples_self_but_protects_it() {
        let mut monitor = Monitor::default();
        let current = monitor
            .sample()
            .into_iter()
            .find(|r| r.id.pid == std::process::id())
            .unwrap();
        assert!(current.cpu.is_none());
        assert!(!current.id.can_stop());
        assert!(current.id.terminate(true).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn rejects_stale_identity_and_terminates_only_our_fixture() {
        let mut child = std::process::Command::new("sleep")
            .arg("15")
            .spawn()
            .unwrap();
        let id = Monitor::default()
            .sample()
            .into_iter()
            .find(|r| r.id.pid == child.id())
            .unwrap()
            .id;
        assert!(
            Identity {
                started: id.started + 1,
                ..id
            }
            .terminate(false)
            .is_err()
        );
        assert!(child.try_wait().unwrap().is_none());
        id.terminate(false).unwrap();
        assert!(!child.wait().unwrap().success());
    }
}
