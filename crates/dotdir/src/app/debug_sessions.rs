//! Interactive, peer-scoped debugger snapshots. Debug adapters stay in their host.
use super::*;
use crate::extension_window::{Peer, Reply};
use dotdir_extension_api::services::debug::{Snapshot, Status};

#[derive(Default)]
pub(super) struct Sessions(Vec<Session>);
struct Session {
    owner: Peer,
    snapshot: Snapshot,
    workspace: Option<PathBuf>,
    pending: Option<&'static str>,
    generation: u64,
}
pub(crate) struct Choice {
    generation: u64,
    action: Option<&'static str>,
}

impl Sessions {
    pub(super) fn retire(&mut self, peer: &Peer) {
        self.0.retain(|session| !session.owner.ptr_eq(peer));
    }

    fn update(
        &mut self,
        owner: Peer,
        snapshot: Snapshot,
        workspace: Option<PathBuf>,
        generation: u64,
    ) -> anyhow::Result<Option<&'static str>> {
        snapshot.validate()?;
        self.0.retain(|s| s.owner.strong_count() > 0);
        let index = self
            .0
            .iter()
            .position(|s| s.owner.ptr_eq(&owner) && s.snapshot.id == snapshot.id);
        if snapshot.status == Status::Ended {
            if let Some(i) = index {
                self.0.remove(i);
            }
            return Ok(None);
        }
        if let Some(i) = index {
            let session = &mut self.0[i];
            anyhow::ensure!(session.workspace == workspace, "Debug workspace changed");
            if snapshot.status != session.snapshot.status {
                session.generation = generation;
            }
            session.snapshot = snapshot;
            return Ok(session.pending.take());
        }
        anyhow::ensure!(self.0.len() < 64, "Too many active debug sessions");
        self.0.push(Session {
            owner,
            snapshot,
            workspace,
            pending: None,
            generation,
        });
        Ok(None)
    }
}
impl DotDir {
    pub(super) fn receive_debug(
        &mut self,
        reply: Reply,
        value: serde_json::Value,
        adapter: bool,
        cx: &mut Context<Self>,
    ) {
        let generation = self.id();
        let workspace = if adapter {
            None
        } else {
            self.vscode_host.workspace().map(Path::to_owned)
        };
        let result = serde_json::from_value(value)
            .map_err(anyhow::Error::from)
            .and_then(|snapshot| {
                self.debug_sessions
                    .update(reply.peer.clone(), snapshot, workspace, generation)
            });
        match result {
            Err(e) => reply.error(e),
            Ok(action) => {
                reply.send(json!(action));
                if matches!(
                    self.modal,
                    Some(Modal::QuickPick {
                        action: QuickPickAction::Debug(_),
                        ..
                    })
                ) {
                    self.modal = Some(self.debug_modal());
                    cx.notify();
                }
            }
        }
    }

    fn debugger_available(&self, session: &Session) -> bool {
        if session.workspace.is_none() {
            self.trusted_peer_root(&session.owner).is_some()
        } else {
            session.workspace.as_deref() == self.vscode_host.workspace()
                && self.guest_workspace_trusted()
                && session.owner.strong_count() > 0
                && !crate::policy::current().restricts_packages()
        }
    }

    pub(super) fn frame_values(
        &self,
        path: &Path,
    ) -> Vec<dotdir_extension_api::services::debug::InlineValue> {
        self.debug_sessions
            .0
            .iter()
            .filter(|s| self.debugger_available(s))
            .flat_map(|s| &s.snapshot.frames)
            .filter(|f| f.path.as_deref().map(Path::new) == Some(path))
            .flat_map(|f| f.values.iter().cloned())
            .collect()
    }

    fn debug_modal(&self) -> Modal {
        let mut items = vec![];
        let mut choices = vec![];
        for session in self
            .debug_sessions
            .0
            .iter()
            .filter(|s| self.debugger_available(s))
        {
            let state = &session.snapshot;
            let mut add = |label: String, detail: Option<String>, action: Option<&'static str>| {
                items.push(extension_adapter::QuickPickItem {
                    label,
                    description: Some(format!("{} · {:?}", state.label, state.status)),
                    detail,
                    separator: false,
                });
                choices.push(Choice {
                    generation: session.generation,
                    action,
                });
            };
            if state.status == Status::Stopped {
                for (title, name) in [
                    (
                        tr_static!("debug-sessions-debug-modal-continue"),
                        "continue",
                    ),
                    (tr_static!("debug-sessions-debug-modal-step-over"), "next"),
                    (tr_static!("debug-sessions-debug-modal-step-into"), "stepIn"),
                    (tr_static!("debug-sessions-debug-modal-step-out"), "stepOut"),
                ] {
                    add(title.into(), None, Some(name));
                }
            }
            add(
                tr_static!("debug-sessions-debug-modal-stop-debugging").into(),
                None,
                Some("disconnect"),
            );
            for frame in &state.frames {
                add(
                    frame.name.clone(),
                    frame
                        .path
                        .as_ref()
                        .map(|p| frame.line.map_or_else(|| p.clone(), |n| format!("{p}:{n}"))),
                    None,
                );
                for variable in &frame.variables {
                    add(
                        format!("  {variable}"),
                        Some(tr_static!("debug-sessions-debug-modal-variables").into()),
                        None,
                    );
                }
                for value in &frame.values {
                    add(format!("  {} · {}", value.line, value.text), None, None);
                }
            }
            for line in state
                .output
                .lines()
                .rev()
                .take(100)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                add(line.into(), None, None);
            }
        }
        Modal::QuickPick {
            request: extension_adapter::QuickPick {
                title: Some(
                    tr_static!("debug-sessions-debug-modal-debug-sessions-and-call-stack").into(),
                ),
                place_holder: Some(
                    if items.is_empty() {
                        tr_static!("debug-sessions-debug-modal-no-active-debug-sessions")
                    } else {
                        tr_static!("debug-sessions-debug-modal-filter-frames-output-and-actions")
                    }
                    .into(),
                ),
                items,
                match_on_description: true,
                match_on_detail: true,
            },
            action: QuickPickAction::Debug(choices),
        }
    }
    pub(super) fn show_debug(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_modal(self.debug_modal(), window, cx);
    }
    pub(super) fn debug_action(
        &mut self,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(action) = choice.action else {
            return;
        };
        let Some(index) = self
            .debug_sessions
            .0
            .iter()
            .position(|s| s.generation == choice.generation && self.debugger_available(s))
        else {
            return;
        };
        let session = &mut self.debug_sessions.0[index];
        if session.workspace.is_none() {
            if let Some(endpoint) = session.owner.upgrade() {
                (endpoint.0)(
                    json!({"kind":"debugAction","session":session.snapshot.id,"action":action}),
                );
            }
        } else {
            session.pending = Some(action);
        }
        self.show_debug(window, cx);
    }
}

#[::core::prelude::v1::test]
fn actions_and_exit_are_bound_to_debug_owner() {
    let a = crate::extension_window::endpoint(|_| {});
    let b = crate::extension_window::endpoint(|_| {});
    let mut sessions = Sessions::default();
    let mut snapshot: Snapshot =
        serde_json::from_value(json!({"id":"same","label":"Unit","status":"running"})).unwrap();
    let update = |owner: &Arc<_>, snapshot: &Snapshot, sessions: &mut Sessions| {
        sessions
            .update(
                Arc::downgrade(owner),
                snapshot.clone(),
                Some("/project".into()),
                1,
            )
            .unwrap()
    };
    update(&a, &snapshot, &mut sessions);
    sessions.0[0].pending = Some("disconnect");
    assert_eq!(update(&b, &snapshot, &mut sessions), None);
    assert_eq!(update(&a, &snapshot, &mut sessions), Some("disconnect"));
    assert_eq!(update(&a, &snapshot, &mut sessions), None);
    snapshot.status = Status::Ended;
    update(&a, &snapshot, &mut sessions);
    assert_eq!(sessions.0.len(), 1);
    assert!(sessions.0[0].owner.ptr_eq(&Arc::downgrade(&b)));
}
