//! Only display data crosses the boundary. The provider retains the executable
//! task and receives an opaque id, or null on dismissal or workspace change.
use super::*;
use crate::extension_window::Reply;
use serde_json::Value;

#[derive(serde::Deserialize)]
struct Task {
    id: String,
    label: String,
    description: Option<String>,
    detail: Option<String>,
}

fn parse(tasks: Value) -> anyhow::Result<Vec<Task>> {
    let count = tasks.as_array().map_or(usize::MAX, Vec::len);
    anyhow::ensure!(count <= 2048, "Too many tasks or invalid task list");
    let tasks: Vec<Task> = serde_json::from_value(tasks)?;
    let mut ids = std::collections::HashSet::new();
    for task in &tasks {
        anyhow::ensure!(
            !task.id.trim().is_empty()
                && ids.insert(&task.id)
                && task.id.len() <= 256
                && !task.label.trim().is_empty()
                && task.label.len() <= 512
                && task.description.as_ref().is_none_or(|s| s.len() <= 1024)
                && task.detail.as_ref().is_none_or(|s| s.len() <= 4096),
            "Invalid or duplicate task"
        );
    }
    Ok(tasks)
}

pub(crate) struct Pending {
    reply: Option<Reply>,
    guest: bool,
    root: PathBuf,
    ids: Vec<String>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(reply) = self.reply.take() {
            reply.send(Value::Null)
        }
    }
}
impl Pending {
    pub(super) fn choose(mut self, app: &DotDir, index: usize) {
        if let Some(id) = self.ids.get(index)
            && let Some(reply) = self.reply.as_ref()
            && app.task_root(reply, self.guest) == Some(self.root.as_path())
        {
            self.reply.take().unwrap().send(json!(id));
        }
    }
}
impl DotDir {
    fn task_root(&self, reply: &Reply, guest: bool) -> Option<&Path> {
        if guest {
            self.vscode_host.workspace().filter(|_| {
                self.guest_workspace_trusted() && !crate::policy::current().restricts_packages()
            })
        } else {
            self.trusted_peer_root(&reply.peer)
        }
    }
    pub(super) fn confirm_adapter(
        &mut self,
        reply: Reply,
        owner: &str,
        target: &str,
        adapter: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.task_root(&reply, true).map(Path::to_owned) else {
            return reply.send(Value::Null);
        };
        if self.modal.is_some() {
            return reply.send(Value::Null);
        }
        let items = [
            (tr_static!("debug-decline"), None),
            (tr_static!("debug-allow-once"), Some(target.to_owned())),
        ]
        .into_iter()
        .map(|(label, detail)| extension_adapter::QuickPickItem {
            label: label.into(),
            description: detail.as_ref().map(|_| adapter.to_owned()),
            detail,
            separator: false,
        })
        .collect();
        self.show_modal(
            Modal::QuickPick {
                request: extension_adapter::QuickPick {
                    title: Some(crate::tr!(
                        "debug-confirm-title",
                        extension = owner.to_string()
                    )),
                    place_holder: Some(tr_static!("debug-confirm-warning").into()),
                    items,
                    match_on_description: false,
                    match_on_detail: false,
                },
                action: QuickPickAction::Task(Pending {
                    reply: Some(reply),
                    guest: true,
                    root,
                    ids: vec!["cancel".into(), "allow".into()],
                }),
            },
            window,
            cx,
        )
    }
    pub(super) fn pick_guest_task(
        &mut self,
        reply: Reply,
        guest: bool,
        tasks: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.task_root(&reply, guest).map(Path::to_owned) else {
            return reply.error(tr_static!(
                "task-picker-pick-guest-task-tasks-require-a-trusted-workspace"
            ));
        };
        let tasks = match parse(tasks) {
            Ok(t) => t,
            Err(e) => return reply.error(e),
        };
        if tasks.is_empty() || self.modal.is_some() {
            return reply.send(Value::Null);
        }
        let (ids, items) = tasks
            .into_iter()
            .map(|t| {
                (
                    t.id,
                    extension_adapter::QuickPickItem {
                        label: t.label,
                        description: t.description,
                        detail: t.detail,
                        separator: false,
                    },
                )
            })
            .unzip();
        self.show_modal(
            Modal::QuickPick {
                request: extension_adapter::QuickPick {
                    title: Some(tr_static!("task-picker-pick-guest-task-run-task").into()),
                    place_holder: Some(
                        tr_static!("task-picker-pick-guest-task-choose-a-task-to-run").into(),
                    ),
                    items,
                    match_on_description: true,
                    match_on_detail: true,
                },
                action: QuickPickAction::Task(Pending {
                    reply: Some(reply),
                    guest,
                    root,
                    ids,
                }),
            },
            window,
            cx,
        );
    }
}

#[cfg(test)]
#[core::prelude::v1::test]
fn task_choices_are_bounded_and_distinguished_by_id() {
    assert!(parse(json!([{"id":"a","label":"Test"},{"id":"a","label":"Build"}])).is_err());
    assert!(parse(json!([{"id":"a","label":"Test"},{"id":"b","label":"Test"}])).is_ok());
    assert!(parse(json!([{"id":"a","label":"x".repeat(513)}])).is_err());
    assert!(parse(json!([{"id":"a","label":"   "}])).is_err());
}
