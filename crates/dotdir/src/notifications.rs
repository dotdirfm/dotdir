//! VS Code message requests and their in-window toast presentation.
use crate::markdown_view::extension_markdown;
use async_channel::{Receiver, Sender, TryRecvError};
use gpui_kit::{
    component::{
        Sizable,
        button::Button,
        notification::{Notification, NotificationDelivery, NotificationList, NotificationType},
    },
    prelude::FluentBuilder as _,
    *,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Deserialize)]
pub(crate) struct MessageRequest {
    pub id: u64,
    pub command: Option<u64>,
    #[serde(default)]
    pub activating: bool,
    pub severity: Severity,
    pub extension: String,
    pub message: String,
    pub detail: Option<String>,
    pub actions: Vec<String>,
}

impl MessageRequest {
    pub fn log_to(&self, log: &crate::extension_logs::LogSource) {
        match self.severity {
            Severity::Error => log.error(&self.message),
            _ => log.append(&self.message),
        }
    }
}

pub(crate) struct Toast {
    pub request: MessageRequest,
    pub choice: Sender<Option<usize>>,
}

struct Waiting {
    id: u64,
    command: Option<u64>,
    activating: bool,
    choice: Receiver<Option<usize>>,
}

/// Each Node process owns its pending replies. Dropping it closes the channels
/// and removes any remaining toasts from that window.
#[derive(Default)]
pub(crate) struct MessageRequests(Vec<Waiting>);

impl MessageRequests {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn open(&mut self, request: MessageRequest) -> Toast {
        let (choice, receive) = async_channel::bounded(1);
        self.0.push(Waiting {
            id: request.id,
            command: request.command,
            activating: request.activating,
            choice: receive,
        });
        Toast { request, choice }
    }

    pub fn waiting_on_command(&self, command: u64) -> bool {
        self.0
            .iter()
            .any(|message| message.command == Some(command))
    }

    pub fn waiting_on_activation(&self) -> bool {
        self.0.iter().any(|message| message.activating)
    }

    pub fn take_answers(&mut self) -> Vec<(u64, Option<usize>)> {
        let mut answers = Vec::new();
        self.0.retain(|message| {
            let choice = match message.choice.try_recv() {
                Ok(index) => index,
                Err(TryRecvError::Closed) => None,
                Err(TryRecvError::Empty) => return true,
            };
            answers.push((message.id, choice));
            false
        });
        answers
    }
}

impl Toast {
    pub fn present(self, list: &Entity<NotificationList>, window: &mut Window, cx: &mut App) {
        let Self { request, choice } = self;
        let message = match request.detail.filter(|s| !s.is_empty()) {
            Some(detail) => format!("{}\n\n{detail}", request.message),
            None => request.message,
        };
        let severity = match request.severity {
            Severity::Info => NotificationType::Info,
            Severity::Warning => NotificationType::Warning,
            Severity::Error => NotificationType::Error,
        };
        let message = SharedString::from(message);
        let dismissed = choice.clone();
        let selected = choice.clone();
        let note = Notification::new()
            .with_type(severity)
            .title(request.extension)
            .placement(Anchor::BottomRight)
            .delivery(NotificationDelivery::InApp)
            .autohide(request.actions.is_empty())
            .on_close(move |_, _| {
                let _ = dismissed.try_send(None);
            })
            .content(move |_, window, cx| {
                let body = extension_markdown("notification-message", message.clone());
                div()
                    .min_w_0()
                    .text_sm()
                    .child(
                        div()
                            .id("notification-body")
                            .max_h(window.viewport_size().height * 0.45)
                            .overflow_y_scroll()
                            .child(body),
                    )
                    .when(!request.actions.is_empty(), |panel| {
                        panel.child(div().flex().flex_wrap().gap_1().mt_2().children(
                            request.actions.iter().enumerate().map(|(index, label)| {
                                let selected = selected.clone();
                                Button::new(("notification-action", index))
                                    .small()
                                    .label(label.clone())
                                    .on_click(cx.listener(move |note, _, window, cx| {
                                        cx.stop_propagation();
                                        let _ = selected.try_send(Some(index));
                                        note.dismiss(window, cx);
                                    }))
                            }),
                        ))
                    })
                    .into_any_element()
            });
        list.update(cx, |list, cx| {
            list.push(note, window, cx);
            if let Some(note) = list.notifications().last() {
                let note = note.downgrade();
                cx.spawn_in(window, async move |_, cx| {
                    choice.closed().await;
                    let _ = note.update_in(cx, |note, window, cx| note.dismiss(window, cx));
                })
                .detach();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Severity, Toast};
    use crate::{
        extension_adapter,
        extension_logs::ExtensionLogs,
        lsp::{LanguageServers, Notice},
    };
    use anyhow::{Result, bail};
    use gpui_kit::component::input::Rope;
    use std::{
        fs,
        sync::mpsc,
        time::{Duration, Instant},
    };

    #[test]
    fn notification_links_keep_the_full_destination() {
        for url in [
            "https://developers.redhat.com/articles/tool-data-collection?from=redhat.vscode-yaml",
            "https://github.com/redhat-developer/vscode-redhat-telemetry#how-to-disable-telemetry-reporting?from=redhat.vscode-yaml",
            "http://example.org",
            "mailto:support@example.org",
        ] {
            assert_eq!(
                crate::markdown_view::external_url(url),
                Some(url::Url::parse(url).unwrap().into())
            );
        }
        for url in [
            "command:workbench.action.quit",
            "file:///private/example",
            "relative.md",
            "javascript:void(0)",
        ] {
            assert_eq!(crate::markdown_view::external_url(url), None);
        }
    }

    struct Answers {
        pending: Option<Toast>,
        count: usize,
    }

    impl Answers {
        fn answer(&mut self, toast: Toast) -> Result<()> {
            assert_eq!(toast.request.extension, "fixture.messages");
            match (&toast.request.severity, toast.request.message.as_str()) {
                (Severity::Info, "Activation prompt") => {
                    assert_eq!(toast.request.actions, ["Continue"]);
                    toast.choice.try_send(Some(0))?;
                }
                (Severity::Warning, "Pick an action") => {
                    assert_eq!(toast.request.actions, ["Open", "Open"]);
                    assert_eq!(toast.request.detail.as_deref(), Some("Extra context"));
                    self.pending = Some(toast);
                }
                (Severity::Error, "Dismiss this") => {
                    toast.choice.try_send(None)?;
                    self.pending.take().unwrap().choice.try_send(Some(1))?;
                }
                (Severity::Info, "Finished") => {
                    assert!(toast.request.actions.is_empty());
                    // Dropping the UI sender also dismisses the notification.
                }
                _ => bail!("Unexpected notification: {:?}", toast.request),
            }
            self.count += 1;
            Ok(())
        }
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer"]
    fn vscode_notification_actions_in_both_hosts() -> Result<()> {
        run_ui_fixture(include_str!("../tests/fixtures/notifications.cjs"), false)
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer"]
    fn extension_quick_inputs_in_both_hosts() -> Result<()> {
        run_ui_fixture(include_str!("../tests/fixtures/prompts.cjs"), true)
    }

    #[test]
    #[ignore = "requires Node.js"]
    fn path_pickers_in_both_hosts() -> Result<()> {
        run_ui_fixture(include_str!("../tests/fixtures/path-pickers.cjs"), true)
    }

    fn answer_picker(
        peer: crate::extension_window::Peer,
        event: crate::extension_window::Event,
        root: &std::path::Path,
    ) {
        use crate::{app::extension_documents::Request, extension_window::Event};
        use serde_json::json;
        let Event::Document {
            owner: _,
            id,
            request:
                Request::PickPaths {
                    save,
                    directory,
                    filters,
                    files,
                    folders,
                    multiple,
                    ..
                },
        } = event
        else {
            return;
        };
        let value = if multiple {
            assert!(files && !folders && !save);
            assert_eq!(directory.as_deref(), Some(root));
            assert_eq!(filters["TypeScript"], ["ts", "tsx"]);
            json!([root.join("source.ts"), root.join("two #.tsx")])
        } else if folders {
            assert!(!files && !save);
            json!([root])
        } else if let Some(path) = directory {
            assert!(save);
            assert_eq!(path, root.join("new.ts"));
            json!([path])
        } else {
            json!(null)
        };
        (peer.upgrade().unwrap().0)(json!({"kind":"documentResponse","id":id,"value":value}));
    }

    fn run_ui_fixture(source: &str, prompts: bool) -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let extension = root.join("extension");
        fs::create_dir(&extension)?;
        fs::write(extension.join("main.cjs"), source)?;
        let path = root.join("source.ts");
        fs::write(&path, "")?;
        let settings = extension_adapter::Settings {
            enabled: vec!["fixture.messages".into()],
            ..Default::default()
        };
        for language in [false, true] {
            let events = if language {
                vec!["onLanguage:typescript"]
            } else {
                vec![]
            };
            fs::write(extension.join("package.json"), serde_json::json!({
                "name":"messages","publisher":"fixture","version":"1.0.0","main":"main.cjs",
                "activationEvents":events,"contributes":{"commands":[{"command":"fixture.messages","title":"Messages"}]}
            }).to_string())?;
            let extensions = extension_adapter::discover(&root, &settings);
            let ext = &extensions[0];
            let text = Rope::from("");
            let mut answers = Answers {
                pending: None,
                count: 0,
            };
            let deadline = Instant::now() + Duration::from_secs(10);
            if language {
                let (tx, rx) = mpsc::channel();
                let mut servers = LanguageServers::new(
                    root.join("profile"),
                    ExtensionLogs::default(),
                    move |event| {
                        let _ = tx.send(event);
                    },
                );
                let buffer = servers
                    .attach_extension(1, &path, text.clone(), "typescript", ext, &settings)
                    .unwrap();
                let mut result = None;
                loop {
                    if result.is_none() && buffer.command_available("fixture.messages") {
                        result = Some(buffer.execute_command("fixture.messages", &text, 0, 0)?);
                    }
                    if let Some(result) = &result
                        && let Ok(done) = result.try_recv()
                    {
                        done?;
                        break;
                    }
                    match rx.recv_timeout(Duration::from_millis(25)) {
                        Ok(Notice::Window(peer, event)) => answer_picker(peer, event, &root),
                        Ok(Notice::Notification(toast)) => answers.answer(toast)?,
                        Ok(Notice::Prompt(update)) => crate::prompts::tests::answer(update),
                        Ok(Notice::Failed { error, .. }) => bail!("{error}"),
                        _ => {}
                    }
                    anyhow::ensure!(Instant::now() < deadline, "Language notification timed out");
                }
            } else {
                let (tx, rx) = mpsc::channel();
                let mut host = extension_adapter::Host::new(
                    root.join("cache"),
                    root.join("state.sqlite3"),
                    ExtensionLogs::default(),
                    move |event| {
                        let _ = tx.send(event);
                    },
                );
                host.set_workspace(Some(root.to_owned()), true, &settings)?;
                let editor = extension_adapter::editor_snapshot(&path, 1, &text, 0..0, false);
                host.run(
                    &settings,
                    &extensions,
                    ext.invocation(&ext.commands[0], 1, editor),
                    1,
                    text,
                )?;
                loop {
                    let event =
                        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))?;
                    match event.reply? {
                        extension_adapter::Reply::Window { event } => {
                            answer_picker(host.window_peer().unwrap(), event, &root)
                        }
                        extension_adapter::Reply::Prompt { request } => {
                            if let Some(update) = host.prompt(request) {
                                crate::prompts::tests::answer(update)
                            }
                        }
                        extension_adapter::Reply::ShowMessage { request } => {
                            answers.answer(host.notification(request).unwrap())?
                        }
                        extension_adapter::Reply::Done { error: None, .. } => break,
                        extension_adapter::Reply::Done {
                            error: Some(error), ..
                        } => return Err(error.into()),
                        _ => {}
                    }
                    assert!(host.expire().is_none());
                }
            }
            assert_eq!(answers.count, if prompts { 0 } else { 4 });
        }
        Ok(())
    }
}
