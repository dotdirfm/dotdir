//! Progress belongs to the originating host. Closing a task's channel removes
//! its presentation, including when a process exits without sending an end.
use async_channel::{Receiver, Sender};
use gpui_kit::{
    component::{
        Sizable,
        button::Button,
        notification::{Notification, NotificationDelivery, NotificationList},
        progress::Progress,
        spinner::Spinner,
    },
    prelude::FluentBuilder,
    *,
};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Default, Deserialize)]
pub(crate) struct Report {
    pub message: String,
    pub percent: Option<f32>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum Request {
    Begin {
        id: u64,
        title: String,
        notification: bool,
        cancellable: bool,
        command: Option<u64>,
        activating: bool,
    },
    Report {
        id: u64,
        #[serde(flatten)]
        report: Report,
    },
    End {
        id: u64,
    },
}

struct Active {
    command: Option<u64>,
    activating: bool,
    reports: Sender<Report>,
}

#[derive(Default)]
pub(crate) struct Host(HashMap<u64, Active>);

pub(crate) struct Task {
    pub title: String,
    pub notification: bool,
    pub cancel: Option<Box<dyn FnOnce() + Send>>,
    pub reports: Receiver<Report>,
}

impl Host {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn waiting(&self, command: u64) -> bool {
        self.0.values().any(|task| task.command == Some(command))
    }

    pub fn activating(&self) -> bool {
        self.0.values().any(|task| task.activating)
    }

    pub fn receive(
        &mut self,
        request: Request,
        cancel: impl FnOnce(u64) + Send + 'static,
    ) -> Option<Task> {
        match request {
            Request::Begin {
                id,
                title,
                notification,
                cancellable,
                command,
                activating,
            } => {
                let (send, reports) = async_channel::bounded(1);
                self.0.insert(
                    id,
                    Active {
                        command,
                        activating,
                        reports: send,
                    },
                );
                Some(Task {
                    title,
                    notification,
                    reports,
                    cancel: (notification && cancellable)
                        .then(|| Box::new(move || cancel(id)) as _),
                })
            }
            Request::Report { id, report } => {
                if let Some(task) = self.0.get(&id) {
                    // Reports are snapshots. A busy extension only needs one pending repaint.
                    let _ = task.reports.force_send(report);
                }
                None
            }
            Request::End { id } => {
                self.0.remove(&id);
                None
            }
        }
    }
}

pub(crate) struct ProgressView {
    title: String,
    notification: bool,
    report: Report,
    cancel: Option<Box<dyn FnOnce() + Send>>,
}

impl Render for ProgressView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.notification {
            let label = if self.report.message.is_empty() {
                self.title.clone()
            } else {
                format!("{} · {}", self.title, self.report.message)
            };
            return div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_1()
                .child(Spinner::new().small())
                .child(div().truncate().child(label))
                .into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .when(!self.report.message.is_empty(), |body| {
                body.child(self.report.message.clone())
            })
            .child(
                Progress::new("extension-task-progress")
                    .loading(self.report.percent.is_none())
                    .value(self.report.percent.unwrap_or_default())
                    .accessibility_label(self.title.clone()),
            )
            .when(self.cancel.is_some(), |body| {
                body.child(
                    Button::new("cancel-extension-task")
                        .small()
                        .label("Cancel")
                        .on_click(cx.listener(|view, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(cancel) = view.cancel.take() {
                                cancel();
                                cx.notify();
                            }
                        })),
                )
            })
            .into_any_element()
    }
}

struct Presentation {
    reports: Receiver<Report>,
    view: Entity<ProgressView>,
    toast: Option<WeakEntity<Notification>>,
}

#[derive(Default)]
pub(crate) struct WindowProgress(Vec<Presentation>);

impl WindowProgress {
    pub fn open(
        &mut self,
        task: Task,
        list: &Entity<NotificationList>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if task.reports.is_closed() {
            return;
        }
        let title = task.title;
        let view = cx.new(|_| ProgressView {
            title: title.clone(),
            notification: task.notification,
            cancel: task.cancel,
            report: task.reports.try_recv().unwrap_or_default(),
        });
        let toast = if task.notification {
            let content = view.clone();
            let note = Notification::new()
                .title(title)
                .placement(Anchor::BottomRight)
                .delivery(NotificationDelivery::InApp)
                .autohide(false)
                .content(move |_, _, _| content.clone().into_any_element());
            list.update(cx, |list, cx| {
                list.push(note, window, cx);
                list.notifications().last().map(Entity::downgrade)
            })
        } else {
            None
        };
        self.0.push(Presentation {
            reports: task.reports,
            view,
            toast,
        });
    }

    pub fn status(&self, cx: &App) -> Option<Entity<ProgressView>> {
        self.0
            .iter()
            .rev()
            .find(|p| !p.view.read(cx).notification)
            .map(|p| p.view.clone())
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let before = self.0.len();
        self.0.retain(|p| {
            if p.reports.is_closed() {
                if let Some(note) = p.toast.as_ref().and_then(WeakEntity::upgrade) {
                    note.update(cx, |note, cx| note.dismiss(window, cx));
                }
                return false;
            }
            if let Ok(report) = p.reports.try_recv() {
                p.view.update(cx, |view, cx| {
                    view.report = report;
                    cx.notify();
                });
            }
            true
        });
        before != self.0.len()
    }
}

#[cfg(test)]
mod tests {
    use super::{Host, Request, Task};
    use crate::{
        extension_logs::ExtensionLogs,
        lsp::{LanguageServers, Notice},
        vscode,
    };
    use anyhow::{Context as _, Result, bail, ensure};
    use gpui_kit::component::input::Rope;
    use std::{
        fs,
        path::PathBuf,
        sync::mpsc,
        time::{Duration, Instant},
    };

    #[test]
    fn host_exit_closes_only_its_own_tasks() {
        let start = |host: &mut Host| {
            host.receive(
                Request::Begin {
                    id: 1,
                    title: "Work".into(),
                    notification: true,
                    cancellable: false,
                    command: Some(5),
                    activating: false,
                },
                |_| {},
            )
            .unwrap()
        };
        let mut a = Host::default();
        let mut b = Host::default();
        let first = start(&mut a);
        let second = start(&mut b);
        drop(a);
        assert!(first.reports.is_closed());
        assert!(!second.reports.is_closed() && b.waiting(5));
        b.receive(Request::End { id: 1 }, |_| {});
        assert!(second.reports.is_closed() && !b.waiting(5));
    }

    #[test]
    #[ignore = "set DOTDIR_TEST_PROGRESS_SAMPLE to the compiled Microsoft progress-sample directory"]
    fn microsoft_progress_sample_in_both_hosts() -> Result<()> {
        let sample = PathBuf::from(std::env::var("DOTDIR_TEST_PROGRESS_SAMPLE")?);
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let install = root.join("extensions/progress-sample");
        fs::create_dir_all(install.join("out"))?;
        for file in ["package.json", "out/extension.js"] {
            fs::copy(sample.join(file), install.join(file))?;
        }
        let settings = vscode::Settings {
            enabled: vec!["vscode-samples.progress-ts".into()],
            ..Default::default()
        };
        let extensions = vscode::discover(&root.join("extensions"), &settings);
        let extension = extensions.first().context("Sample not discovered")?;
        let command = &extension.commands[0];
        let path = root.join("source.ts");
        fs::write(&path, "")?;
        let text = Rope::from("");
        for language in [false, true] {
            let logs = ExtensionLogs::default();
            let (events, rx) = mpsc::channel();
            let mut host = vscode::Host::new(
                root.join("cache"),
                root.join("state.sqlite3"),
                logs.clone(),
                move |e| {
                    let _ = events.send(e);
                },
            );
            let (notices, nx) = mpsc::channel();
            let mut servers = LanguageServers::new(root.join("profile"), logs.clone(), move |e| {
                let _ = notices.send(e);
            });
            let deadline = Instant::now() + Duration::from_secs(20);
            let buffer = if language {
                let buffer = servers
                    .attach_extension(1, &path, text.clone(), "typescript", extension, &settings)
                    .context("Attach sample")?;
                while !buffer.command_available("extension.startTask") {
                    if let Notice::Failed { error, .. } =
                        nx.recv_timeout(deadline.saturating_duration_since(Instant::now()))?
                    {
                        bail!("{error}");
                    }
                }
                Some(buffer)
            } else {
                host.set_workspace(Some(root.clone()), true, &settings)?;
                let editor = vscode::Snapshot::new(&path, 1, &text, 0..0, false);
                host.run(
                    &settings,
                    &extensions,
                    extension.invocation(command, 1, editor),
                    1,
                    text.clone(),
                )?;
                None
            };
            let result = buffer
                .as_ref()
                .map(|b| b.execute_command("extension.startTask", &text, 0, 0))
                .transpose()?;
            let mut task: Option<Task> = None;
            let mut percentages = vec![];
            loop {
                ensure!(
                    Instant::now() < deadline,
                    "Progress timed out (language={language})\n{}",
                    logs.snapshot()
                );
                let start = if language {
                    match nx.recv_timeout(Duration::from_millis(25)) {
                        Ok(Notice::Progress(task)) => Some(task),
                        Ok(Notice::Failed { error, .. }) => bail!("{error}"),
                        _ => None,
                    }
                } else {
                    match rx
                        .recv_timeout(Duration::from_millis(25))
                        .ok()
                        .map(|event| event.reply)
                        .transpose()?
                    {
                        Some(vscode::Reply::Progress { request }) => host.progress(request),
                        Some(vscode::Reply::Log { extension, message }) => {
                            logs.append(&extension, &message);
                            None
                        }
                        Some(vscode::Reply::Done {
                            error: Some(error), ..
                        }) => return Err(error.into()),
                        _ => None,
                    }
                };
                if let Some(start) = start {
                    assert!(task.is_none() && start.notification);
                    assert_eq!(start.title, "I am long running!");
                    task = Some(start);
                }
                if let Some(task) = &mut task {
                    if let Ok(report) = task.reports.try_recv() {
                        let percent = report.percent.context("Missing percentage")?;
                        percentages.push(percent);
                        if percent == 10. {
                            assert!(report.message.contains("still going"));
                            task.cancel.take().context("Missing Cancel action")?();
                        }
                    }
                    if task.reports.is_closed() {
                        break;
                    }
                }
            }
            if let Some(result) = result {
                result.recv_blocking()??;
            }
            assert_eq!(percentages, [0., 10., 50., 100.]);
            assert_eq!(
                logs.snapshot()
                    .matches("User canceled the long running operation")
                    .count(),
                1
            );
        }
        Ok(())
    }
}
