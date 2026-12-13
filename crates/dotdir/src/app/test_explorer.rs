//! Test trees belong to the publishing endpoint (or signed guest) and workspace.
use super::*;
use crate::extension_window::{Peer, Reply};
use dotdir_extension_api::services::testing::{Controller, State};
use serde_json::Value;

#[derive(Clone)]
enum Owner {
    Adapter(Peer),
    Guest(String, PathBuf),
}
impl Owner {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Adapter(a), Self::Adapter(b)) => a.ptr_eq(b),
            (Self::Guest(a, root), Self::Guest(b, other)) => a == b && root == other,
            _ => false,
        }
    }
}
struct Entry {
    owner: Owner,
    key: u64,
    tree: Controller,
    cancelled: bool,
}
#[derive(Default)]
pub(super) struct Explorer(Vec<Entry>);
pub(crate) struct Choice {
    key: u64,
    run: Option<u64>,
    profile: Option<String>,
    item: Option<String>,
}
impl Explorer {
    pub(super) fn clear_guests(&mut self) {
        self.0
            .retain(|entry| matches!(entry.owner, Owner::Adapter(_)));
    }

    fn finish(&mut self, extension: &str, run: u64, error: Option<String>) {
        let Some(entry) = self.0.iter_mut().find(|e| {
            matches!(&e.owner,Owner::Guest(name,_) if name==extension)
                && e.tree.run == Some(run)
                && e.tree.running
        }) else {
            return;
        };
        let message =
            error.unwrap_or_else(|| "Test command ended without a final result".to_string());
        entry.tree.output = message;
        entry.tree.running = false;
        for item in &mut entry.tree.items {
            if matches!(item.state, State::Running | State::Queued) {
                item.state = if entry.cancelled {
                    State::Cancelled
                } else {
                    State::Errored
                };
            }
        }
        entry.cancelled = false;
    }

    fn update(&mut self, owner: Owner, key: u64, tree: Controller) -> anyhow::Result<bool> {
        tree.validate()?;
        self.0
            .retain(|e| !matches!(&e.owner,Owner::Adapter(peer) if peer.strong_count()==0));
        let index = self
            .0
            .iter()
            .position(|entry| entry.owner.same(&owner) && entry.tree.id == tree.id);
        if tree.run.is_some() && index.is_some_and(|i| self.0[i].tree.run != tree.run) {
            return Ok(true);
        }
        if tree.disposed {
            if let Some(index) = index {
                self.0.remove(index);
            }
            return Ok(false);
        }
        if let Some(i) = index {
            let entry = &mut self.0[i];

            if entry.tree.running && entry.tree.run.is_some() && tree.run.is_none() {
                return Ok(false);
            }
            let cancelled = entry.cancelled;
            if !tree.running {
                entry.cancelled = false;
            }
            entry.tree = tree;
            return Ok(cancelled);
        }
        anyhow::ensure!(tree.run.is_none(), "Test run expired");
        anyhow::ensure!(self.0.len() < 64, "Too many test controllers");
        self.0.push(Entry {
            owner,
            key,
            tree,
            cancelled: false,
        });
        Ok(false)
    }
}

impl DotDir {
    fn test_owner_available(&self, owner: &Owner) -> bool {
        match owner {
            Owner::Adapter(p) => self.trusted_peer_root(p).is_some(),
            Owner::Guest(name, root) => {
                self.guest_workspace_trusted()
                    && self.vscode_host.workspace() == Some(root.as_path())
                    && !crate::policy::current().restricts_packages()
                    && self.extensions.iter().any(|e| {
                        e.manifest.id == *name
                            && e.manifest
                                .permissions
                                .contains(&dotdir_extension_api::access::Permission::Testing)
                    })
            }
        }
    }
    pub(super) fn receive_tests(
        &mut self,
        reply: Reply,
        guest: Option<String>,
        value: Value,
        cx: &mut Context<Self>,
    ) {
        let owner = match guest {
            Some(guest) => {
                let Some(root) = self.vscode_host.workspace() else {
                    return reply.error("Missing test workspace");
                };
                Owner::Guest(guest, root.to_owned())
            }
            None => Owner::Adapter(reply.peer.clone()),
        };
        if !self.test_owner_available(&owner) {
            return reply.error("Tests require a trusted workspace");
        }
        let key = self.id();
        let result = serde_json::from_value(value)
            .map_err(anyhow::Error::from)
            .and_then(|tree| self.test_explorer.update(owner, key, tree));
        match result {
            Err(e) => reply.error(e),
            Ok(cancelled) => {
                reply.send(json!(cancelled));
                if matches!(
                    self.modal,
                    Some(Modal::QuickPick {
                        action: QuickPickAction::Tests(_),
                        ..
                    })
                ) {
                    self.modal = Some(self.test_modal());
                    cx.notify();
                }
            }
        }
    }
    pub(super) fn finish_test_command(&mut self, name: &str, run: u64, error: Option<String>) {
        self.test_explorer.finish(name, run, error);
        if matches!(
            self.modal,
            Some(Modal::QuickPick {
                action: QuickPickAction::Tests(_),
                ..
            })
        ) {
            self.modal = Some(self.test_modal());
        }
    }
    fn test_modal(&self) -> Modal {
        let mut items = Vec::new();
        let mut choices = Vec::new();
        for entry in self
            .test_explorer
            .0
            .iter()
            .filter(|e| self.test_owner_available(&e.owner))
        {
            let c = &entry.tree;
            let mut add = |label: String,
                           description: String,
                           detail: Option<String>,
                           profile: Option<String>,
                           item: Option<String>| {
                items.push(extension_adapter::QuickPickItem {
                    label,
                    description: Some(description),
                    detail,
                    separator: false,
                });
                choices.push(Choice {
                    key: entry.key,
                    run: c.run,
                    profile,
                    item,
                });
            };
            let output = c
                .output
                .lines()
                .last()
                .map(|line| line.chars().take(240).collect::<String>());
            if c.running {
                add(
                    if entry.cancelled {
                        "Cancelling…"
                    } else {
                        "Cancel run"
                    }
                    .into(),
                    c.label.clone(),
                    output.clone(),
                    None,
                    None,
                );
            }
            let mut depths = HashMap::new();
            for item in &c.items {
                let depth = item
                    .parent
                    .as_ref()
                    .and_then(|id| depths.get(id))
                    .map_or(0, |n: &usize| n + 1);
                depths.insert(&item.id, depth);
                let label = format!("{}{}", "  ".repeat(depth), item.label);
                let detail = (!item.message.is_empty()).then(|| item.message.clone());
                let mut selectable = false;
                if !c.running {
                    for p in &c.profiles {
                        if p.tag.as_ref().is_some_and(|tag| !item.tags.contains(tag)) {
                            continue;
                        }
                        selectable = true;
                        add(
                            label.clone(),
                            format!("{} · {} · {:?}", c.label, p.label, item.state),
                            detail.clone(),
                            Some(p.id.clone()),
                            Some(item.id.clone()),
                        );
                    }
                }
                if !selectable {
                    add(
                        label,
                        format!("{} · {:?}", c.label, item.state),
                        detail,
                        None,
                        Some(item.id.clone()),
                    );
                }
            }
            if !c.running {
                for p in &c.profiles {
                    add(
                        format!("{} · All tests", p.label),
                        c.label.clone(),
                        output.clone(),
                        Some(p.id.clone()),
                        None,
                    );
                }
            }
            for file in &c.coverage {
                let fraction = (file.covered as f64) / (file.total.max(1) as f64);
                let n = (fraction * 10.0).round() as usize;
                let label = if file.total == 0 {
                    "No statements".into()
                } else {
                    format!(
                        "{}{} {:.0}%",
                        "▰".repeat(n),
                        "▱".repeat(10 - n),
                        fraction * 100.0
                    )
                };
                add(
                    format!("{label}  {}", file.path),
                    format!("{}/{} statements", file.covered, file.total),
                    None,
                    None,
                    Some(String::new()),
                );
            }
            for line in c
                .output
                .lines()
                .rev()
                .take(100)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                add(
                    line.into(),
                    format!("{} · Output", c.label),
                    None,
                    None,
                    Some(String::new()),
                );
            }
        }
        Modal::QuickPick {
            request: extension_adapter::QuickPick {
                title: Some("Test Explorer".into()),
                place_holder: Some(
                    if items.is_empty() {
                        "No tests discovered in trusted workspaces"
                    } else {
                        "Select a test and profile, or cancel a running test"
                    }
                    .into(),
                ),
                items,
                match_on_description: true,
                match_on_detail: true,
            },
            action: QuickPickAction::Tests(choices),
        }
    }
    pub(super) fn show_tests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_modal(self.test_modal(), window, cx);
    }
    pub(super) fn test_action(
        &mut self,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self
            .test_explorer
            .0
            .iter()
            .position(|e| e.key == choice.key && e.tree.run == choice.run)
        else {
            return;
        };
        let entry = &self.test_explorer.0[index];
        if !self.test_owner_available(&entry.owner) {
            return;
        }
        let owner = entry.owner.clone();
        let controller = entry.tree.id.clone();
        let (command, event) = if let Some(profile) = choice.profile {
            let Some(p) = entry.tree.profiles.iter().find(|p| p.id == profile) else {
                return;
            };
            if entry.tree.running
                || choice
                    .item
                    .as_ref()
                    .is_some_and(|id| !entry.tree.items.iter().any(|i| i.id == *id))
            {
                return;
            }
            let command = p.command.clone();
            if let Owner::Guest(name, _) = &owner
                && !command
                    .as_ref()
                    .is_some_and(|cmd| self.declared_script_command(name, cmd))
            {
                return;
            }
            let run = self.id();
            let entry = &mut self.test_explorer.0[index];
            entry.cancelled = false;
            entry.tree.running = true;
            entry.tree.run = Some(run);
            entry.tree.output.clear();
            for item in &mut entry.tree.items {
                if choice.item.as_ref().is_none_or(|id| id == &item.id) {
                    item.state = State::Queued;
                    item.message.clear();
                }
            }
            (
                command,
                json!({"kind":"testAction","type":"testRun","controller":controller,"run":run,"profile":profile,"item":choice.item}),
            )
        } else {
            if !entry.tree.running || choice.item.is_some() {
                return;
            }
            self.test_explorer.0[index].cancelled = true;
            (
                None,
                json!({"kind":"testAction","type":"cancel","controller":controller,"run":choice.run}),
            )
        };
        match owner {
            Owner::Adapter(peer) => {
                if let Some(endpoint) = peer.upgrade() {
                    (endpoint.0)(event);
                }
            }
            Owner::Guest(name, _) => {
                if let Some(command) = command {
                    let run = event["run"].as_u64().unwrap();
                    let before = self.pending_extensions.len();
                    self.queue_extension(name.clone(), command, controller, event, None, false);
                    if before == self.pending_extensions.len() {
                        self.finish_test_command(
                            &name,
                            run,
                            Some("Test worker unavailable".into()),
                        );
                    }
                }
            }
        }
        self.show_tests(window, cx);
    }
}

#[::core::prelude::v1::test]
fn controllers_are_scoped_and_expired_runs_cannot_replace_or_dispose_current_results() {
    let owner = Owner::Guest("demo".into(), "/project".into());
    let other = Owner::Guest("other".into(), "/project".into());
    let tree: Controller = serde_json::from_value(
        json!({"id":"same","label":"Unit","items":[{"id":"a","label":"A","state":"running"}]}),
    )
    .unwrap();
    let mut explorer = Explorer::default();
    explorer.update(owner.clone(), 1, tree.clone()).unwrap();
    explorer.update(other.clone(), 2, tree.clone()).unwrap();
    explorer.0[0].tree.run = Some(7);
    explorer.0[0].tree.running = true;
    explorer.0[0].cancelled = true;
    let mut late = tree.clone();
    late.run = Some(6);
    late.disposed = true;
    assert!(explorer.update(owner.clone(), 3, late).unwrap());
    assert_eq!(explorer.0.len(), 2);
    let mut current = tree.clone();
    current.run = Some(7);
    current.running = true;
    assert!(explorer.update(owner.clone(), 3, current).unwrap());
    explorer.finish("other", 7, None);
    assert!(explorer.0[0].tree.running);
    explorer.finish("demo", 7, None);
    assert_eq!(explorer.0[0].tree.items[0].state, State::Cancelled);
    let mut removed = tree;
    removed.disposed = true;
    explorer.update(owner, 4, removed).unwrap();
    assert_eq!(explorer.0.len(), 1);
    assert_eq!(explorer.0[0].key, 2);
}
