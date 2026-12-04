use super::*;
use crate::virtual_panel::{Cell, Key, Listing, Provider, Row};
use dotdir_processes::{Identity, Info, Monitor};

static PROVIDER: Provider = Provider {
    title: "Processes",
    columns: &[
        ("Process", 0.33),
        ("PID", 0.11),
        ("CPU", 0.11),
        ("Memory", 0.16),
        ("User", 0.15),
        ("Status", 0.14),
    ],
    actions: &[],
};
impl Listing {
    pub(crate) fn process_table() -> Self {
        Listing::new(
            &PROVIDER,
            "processes://  ·  F3 details   Enter reveal executable   Delete terminate".into(),
            vec![],
        )
    }
    pub(crate) fn processes(&self) -> bool {
        std::ptr::eq(self.provider, &PROVIDER)
    }
}
#[derive(Default)]
pub(super) struct State {
    monitor: Option<Monitor>,
    busy: bool,
    pub(super) last: Option<Instant>,
    entries: std::collections::HashMap<Identity, Info>,
}
fn memory(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / 1048576.)
}
fn cpu(p: &Info) -> String {
    p.cpu.map_or_else(|| "—".into(), |v| format!("{v:.1}%"))
}
fn row(p: &Info) -> Row {
    Row {
        key: Key::Process(p.id),
        folder: false,
        cells: vec![
            p.name.clone().into(),
            Cell::number(p.id.pid.into(), p.id.pid.to_string()),
            Cell::number((p.cpu.unwrap_or_default() * 100.) as u64, cpu(p)),
            Cell::number(p.bytes, memory(p.bytes)),
            p.user.clone().into(),
            p.status.clone().into(),
        ],
    }
}
impl DotDir {
    pub(crate) fn process_list(&self, pane: usize) -> Option<&Listing> {
        let panel = &self.panes[pane];
        match &panel.tabs.get(panel.active)?.content {
            TabContent::Listing { snapshot, .. } if snapshot.processes() => Some(snapshot),
            _ => None,
        }
    }
    pub(super) fn current_process(&self) -> Option<&Info> {
        let list = self.process_list(self.active)?;
        let Key::Process(id) = list.rows.get(list.cursor)?.key else {
            return None;
        };
        self.processes.entries.get(&id)
    }
    pub(crate) fn open_processes(&mut self, pane: usize, w: &mut Window, cx: &mut Context<Self>) {
        let index = if let Some(i) = self.panes[pane].tabs.iter().position(
            |t| matches!(&t.content,TabContent::Listing{snapshot,..} if snapshot.processes()),
        ) {
            i
        } else {
            let id = self.id();
            let snapshot = Listing::process_table();
            let tabs = &mut self.panes[pane].tabs;
            tabs.push(Tab::new(TabContent::Listing { id, snapshot }));
            tabs.len() - 1
        };
        self.set_tab(pane, index, w, cx);
        self.processes.last = None;
        self.sample_processes(cx);
    }
    pub(super) fn sample_processes(&mut self, cx: &mut Context<Self>) {
        if self.processes.busy {
            return;
        }
        if !self.panels_visible || !(0..2).any(|i| self.process_list(i).is_some()) {
            if self.processes.monitor.is_some() {
                self.processes = State::default();
            }
            return;
        }
        if self
            .processes
            .last
            .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        self.processes.busy = true;
        self.processes.last = Some(Instant::now());
        let monitor = self.processes.monitor.take();
        let sample = cx.background_executor().spawn(async move {
            let mut monitor = monitor.unwrap_or_default();
            let rows = monitor.sample();
            (monitor, rows)
        });
        cx.spawn(async move |this, cx| {
            let (monitor, entries) = sample.await;
            let _ = this.update(cx, |app, cx| {
                app.processes.monitor = Some(monitor);
                app.processes.busy = false;
                for pane in 0..2 {
                    if let Some(list) = app.listing_mut(pane).filter(|l| l.processes()) {
                        list.refresh(entries.iter().map(row).collect());
                    }
                }
                app.processes.entries = entries.into_iter().map(|p| (p.id, p)).collect();
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn process_command(
        &mut self,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if id == "processes" {
            self.open_processes(self.active, w, cx);
            return true;
        }
        if self.process_list(self.active).is_none() {
            return false;
        }
        if id == "refresh" {
            self.processes.last = None;
            return true;
        }
        let Some(p) = self.current_process() else {
            return false;
        };
        match id {
            "trash" | "delete-permanently" => {
                let force = id == "delete-permanently" || cfg!(windows);
                let verb = if force {
                    "Force terminate"
                } else {
                    "Terminate"
                };
                let title = format!("{verb} process?");
                let description = format!(
                    "{verb} {} (PID {})? Unsaved work may be lost.",
                    crate::display_name::display_name(&p.name),
                    p.id.pid
                );
                self.prompt(
                    PromptKind::Terminate {
                        identity: p.id,
                        force,
                    },
                    &title,
                    description,
                    String::new(),
                    w,
                    cx,
                );
            }
            "open" => {
                if let Some(exe) = p.exe.clone()
                    && let Some(parent) = exe.parent()
                {
                    let pane = 1 - self.active;
                    self.navigate(pane, parent.into(), w, cx);
                    if let Some(dir) = self.directory_mut(pane) {
                        if let Some(i) = dir
                            .entries
                            .iter()
                            .position(|e| e.path.local() == Some(exe.as_path()))
                        {
                            dir.cursor = i
                        } else {
                            dir.restore_name =
                                exe.file_name().map(|n| n.to_string_lossy().into_owned());
                        }
                    }
                    self.reveal_column(pane, false);
                    cx.notify();
                } else {
                    self.error("Executable location is unavailable for this process", cx)
                }
            }
            "view" => {
                let name = format!("{} ({})", p.name, p.id.pid);
                let uri = format!("processes://{}/{}", p.id.pid, p.id.started);
                let details = format!(
                    "Process    {}\nPID        {}\nParent PID {}\nUser       {}\nStatus     {}\nCPU        {}\nMemory     {}\nUptime     {} seconds\nExecutable {}",
                    p.name,
                    p.id.pid,
                    p.parent.map_or_else(|| "—".into(), |v| v.to_string()),
                    p.user,
                    p.status,
                    cpu(p),
                    memory(p.bytes),
                    p.uptime,
                    p.exe
                        .as_deref()
                        .map_or_else(|| "—".into(), |v| v.display().to_string())
                );
                let input = self.virtual_editor("process.txt", details.into(), w, cx);
                let id = self.id();
                let pane = self.active;
                let source = self.panes[pane].tabs[self.panes[pane].active].id();
                let mut tab = Tab::new(TabContent::Virtual {
                    id,
                    uri,
                    name,
                    input,
                    subscription: None,
                });
                tab.preview = true;
                self.panes[pane].insert_after_active(tab);
                let selected = self.panes[pane].active;
                self.panes[pane].activate_preview(selected, Some(source));
                self.release_unused_documents(cx);
                self.focus_pane(pane, w, cx);
                cx.notify();
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Identity, Info, Listing, row};
    #[test]
    fn process_refresh_tracks_identity_and_updates_metrics() {
        let mut list = Listing::process_table();
        let mut p = Info {
            id: Identity {
                pid: 42,
                started: 100,
            },
            name: "worker".into(),
            cpu: None,
            bytes: 0,
            user: String::new(),
            status: String::new(),
            exe: None,
            parent: None,
            uptime: 0,
        };
        list.refresh(vec![row(&p)]);
        let old = list.rows[0].key.clone();
        p.cpu = Some(12.5);
        let mut other = p.clone();
        other.id.pid = 43;
        list.refresh(vec![row(&other), row(&p)]);
        assert_eq!(list.cursor, 1);
        assert_eq!(list.rows[1].cells[2].text, "12.5%");
        p.id.started += 1;
        assert_ne!(old, row(&p).key);
    }
}
