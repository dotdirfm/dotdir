//! Window services for command guests. Handle numbers are scoped to one endpoint.
use super::*;
use crate::{
    extension_window::{Reply, Status},
    notifications::{MessageRequest, Severity, Toast},
};
use dotdir_extension_api::services::ui::{GuestWindow, Level};

impl DotDir {
    pub(super) fn guest_window_call(
        &mut self,
        owner: &str,
        reply: Reply,
        action: GuestWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            GuestWindow::Status {
                handle,
                text,
                tooltip,
            } => {
                let value = text.map(|text| Status::guest(owner, text, tooltip));
                self.extension_status
                    .status(reply.peer.clone(), handle, value);
            }
            GuestWindow::Progress { request } => {
                let peer = reply.peer.clone();
                let tasks = self.guest_progress.entry(owner.into()).or_default();
                if let Some(task) = tasks.receive(request, move |id| {
                    if let Some(endpoint) = peer.upgrade() {
                        (endpoint.0)(serde_json::json!({"kind":"cancelProgress","id":id}));
                    }
                }) {
                    self.extension_progress
                        .open(task, &self.notifications, window, cx);
                }
                if tasks.is_empty() {
                    self.guest_progress.remove(owner);
                }
            }
            GuestWindow::OpenTerminal { name, placement } => {
                let Some(root) = self
                    .vscode_host
                    .workspace()
                    .filter(|_| self.guest_workspace_trusted())
                    .map(Path::to_owned)
                else {
                    return reply.error(tr_static!(
                        "guest-window-guest-window-call-a-terminal-needs-a-trusted-workspace"
                    ));
                };
                let id = self.id();
                // Only the configured shell and trusted root, never guest-supplied arguments.
                let terminal =
                    match self.spawn_shell(id, &root, &json!({"name":name, "request":id})) {
                        Ok(t) => t,
                        Err(error) => return reply.error(error),
                    };
                self.place_terminal(terminal, placement, window, cx);
                if placement == dotdir_extension_api::services::ui::TerminalPlacement::Panel {
                    self.terminal_visible = true;
                    self.terminal_focus.focus(window, cx);
                }
            }
            GuestWindow::Notify { message, severity } => {
                let severity = match severity {
                    Level::Info => Severity::Info,
                    Level::Warning => Severity::Warning,
                    Level::Error => Severity::Error,
                };
                let request = MessageRequest {
                    id: reply.id,
                    command: None,
                    activating: false,
                    severity,
                    extension: owner.into(),
                    message,
                    detail: None,
                    actions: vec![],
                };
                let (choice, _) = async_channel::bounded(1);
                Toast { choice, request }.present(&self.notifications, window, cx);
            }
        }
        cx.notify();
        reply.send(serde_json::Value::Null);
    }
}
