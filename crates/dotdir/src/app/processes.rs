use super::*;
use crate::native_package::{ProcessLayout, Service};
use crate::virtual_panel::{Cell, Key, Listing, Provider, Row};
use dotdir_provider_api::{
    Worker,
    processes::{Identity, Info, Request, Response},
};
const TITLE: &str = "processes://  ·  F3 details   Enter reveal executable   Delete terminate";
struct Monitor {
    root: Service,
    worker: Worker,
}
impl Monitor {
    fn start(root: Service) -> anyhow::Result<Self> {
        Ok(Self {
            worker: crate::extension_storage::worker(&root.root, &root.id, "panel")?,
            root,
        })
    }
    fn call(
        &mut self,
        request: Request,
        cancel: &dotdir_provider_api::Cancellation,
    ) -> anyhow::Result<Vec<Info>> {
        let context = if matches!(request, Request::Sample) {
            "Process sampling failed"
        } else {
            "Termination interrupted. Outcome unknown. Check the process before retrying"
        };
        self.worker
            .request::<Response>(&request, Duration::from_secs(5), cancel)
            .map_err(|e| anyhow::anyhow!("{context}: {e:#}"))?
            .map_err(|s| anyhow::anyhow!(s))
    }
}
// A restored tab can exist before extensions load. Populate columns on attachment.
static PROVIDER: Provider = Provider {
    title: "Processes",
    columns: &[("Process", 1.)],
    actions: &[],
};
impl Listing {
    pub(crate) fn process_table() -> Self {
        Listing::new(&PROVIDER, TITLE.into(), vec![])
    }
    // Walk already sorted siblings. Missing parents become roots, including
    // parents removed by filtering. Visit cyclic leftovers once as well.
    pub(crate) fn order_process_tree(&mut self) {
        use std::collections::HashMap;
        let ids: HashMap<_, _> = self
            .rows
            .iter()
            .filter_map(|r| match r.key {
                Key::Process(id) => Some((id.pid, id)),
                _ => None,
            })
            .collect();
        let mut children = HashMap::<_, Vec<_>>::new();
        let mut roots = Vec::new();
        for (i, r) in self.rows.iter().enumerate() {
            let Key::Process(id) = r.key else { continue };
            if let Some(parent) = self.parents.get(&id).and_then(|pid| ids.get(pid))
                && *parent != id
                && parent.started <= id.started
            {
                children.entry(*parent).or_default().push(i);
            } else {
                roots.push(i)
            }
        }
        let mut rows: Vec<_> = self.rows.drain(..).map(Some).collect();
        let mut stack = Vec::new();
        for root in roots.into_iter().chain(0..rows.len()) {
            stack.push((root, 0));
            while let Some((i, depth)) = stack.pop() {
                let Some(row) = rows[i].take() else { continue };
                if let Key::Process(id) = row.key
                    && let Some(group) = children.get(&id)
                {
                    stack.extend(group.iter().rev().map(|&j| (j, depth + 1)));
                }
                self.rows.push(row);
                self.depths.push(depth);
            }
        }
    }
    pub(crate) fn processes(&self) -> bool {
        self.is_provider(&PROVIDER)
    }
}
#[derive(Default)]
pub(super) struct State {
    provider: Option<(Service, ProcessLayout)>,
    generation: u64,
    monitor: Option<Monitor>,
    cancel: dotdir_provider_api::Cancellation,
    busy: bool,
    pub(super) last: Option<Instant>,
    entries: std::collections::HashMap<Identity, Info>,
}
impl State {
    pub(super) fn configure(&mut self, provider: Option<(Service, ProcessLayout)>) {
        self.cancel.cancel();
        *self = Self {
            provider,
            generation: self.generation.wrapping_add(1),
            ..Default::default()
        };
    }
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
            p.parent.map_or_else(
                || "—".to_owned().into(),
                |pid| Cell::number(pid.into(), pid.to_string()),
            ),
            Cell::number(
                p.uptime,
                format!(
                    "{}:{:02}:{:02}",
                    p.uptime / 3600,
                    (p.uptime / 60) % 60,
                    p.uptime % 60
                ),
            ),
            Cell::number(p.virtual_bytes, memory(p.virtual_bytes)),
            Cell::number(p.read_bytes, memory(p.read_bytes)),
            Cell::number(p.written_bytes, memory(p.written_bytes)),
        ],
    }
}
impl DotDir {
    pub(crate) fn has_process_provider(&self) -> bool {
        self.processes.provider.is_some()
    }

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
    fn process_package(&self) -> anyhow::Result<Service> {
        self.processes
            .provider
            .as_ref()
            .map(|(p, _)| p.clone())
            .ok_or_else(|| anyhow::anyhow!("Install and enable a process provider in F11 → .dir"))
    }
    pub(super) fn terminate_process(&self, identity: Identity, force: bool) -> anyhow::Result<()> {
        let host = std::process::id();
        anyhow::ensure!(
            self.processes.entries.contains_key(&identity)
                && identity.pid > 1
                && identity.pid != host
                && identity.started != 0,
            "Cannot stop this process"
        );
        Monitor::start(self.process_package()?)?.call(
            Request::Terminate {
                identity,
                force,
                host,
            },
            &self.processes.cancel,
        )?;
        Ok(())
    }
    pub(crate) fn open_processes(&mut self, pane: usize, w: &mut Window, cx: &mut Context<Self>) {
        if !self.has_process_provider() {
            return;
        }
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
                self.processes.monitor = None;
                self.processes.last = None;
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
        let generation = self.processes.generation;
        let cancel = self.processes.cancel.clone();
        let package = self.process_package();
        let sample = cx.background_executor().spawn(async move {
            let root = package?;
            let mut monitor = match monitor.filter(|m| m.root == root) {
                Some(m) => m,
                None => Monitor::start(root)?,
            };
            let rows = monitor.call(Request::Sample, &cancel)?;
            Ok::<_, anyhow::Error>((monitor, rows))
        });
        cx.spawn(async move |this, cx| {
            let result = sample.await;
            let _ = this.update(cx, |app, cx| {
                if app.processes.generation != generation {
                    return;
                }
                let layout = app.processes.provider.as_ref().map(|(_, l)| l.clone());
                let (entries, title) = match result {
                    Ok((monitor, entries)) => {
                        app.processes.monitor = Some(monitor);
                        (entries, TITLE.to_owned())
                    }
                    Err(e) => (vec![], format!("processes://  ·  {e:#}")),
                };
                app.processes.busy = false;
                for pane in 0..2 {
                    if let Some(list) = app.listing_mut(pane).filter(|l| l.processes()) {
                        if let Some(layout) = &layout {
                            list.apply_process_columns(layout);
                        }
                        list.title = title.clone();
                        list.parents = entries
                            .iter()
                            .filter_map(|p| Some((p.id, p.parent?)))
                            .collect();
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
                    "Process    {}\nPID        {}\nParent PID {}\nUser       {}\nStatus     {}\nCPU        {}\nMemory     {}\nUptime     {} seconds\nVirtual    {}\nRead       {}\nWritten    {}\nExecutable {}",
                    p.name,
                    p.id.pid,
                    p.parent.map_or_else(|| "—".into(), |v| v.to_string()),
                    p.user,
                    p.status,
                    cpu(p),
                    memory(p.bytes),
                    p.uptime,
                    memory(p.virtual_bytes),
                    memory(p.read_bytes),
                    memory(p.written_bytes),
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
            virtual_bytes: 0,
            read_bytes: 0,
            written_bytes: 0,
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
        list.parents.insert(p.id, other.id.pid);
        list.tree = true;
        list.refresh(vec![row(&p), row(&other)]);
        assert_eq!(list.depths, [0, 1]);
        assert_eq!(list.rows[list.cursor].key, old);
        list.parents.insert(other.id, p.id.pid);
        list.refresh(vec![row(&p), row(&other)]);
        assert_eq!(list.rows.len(), 2);
        list.filter_by("42");
        assert_eq!(list.depths, [0]);
        p.id.started += 1;
        assert_ne!(old, row(&p).key);
    }
}
