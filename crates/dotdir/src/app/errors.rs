use super::*;

impl DotDir {
    pub fn error(&mut self, e: impl ToString, cx: &mut Context<Self>) {
        let message = e.to_string();
        self.log_error(
            ErrorMessage::new(tr_static!("errors-error-error"), message.clone()),
            &message,
            cx,
        );
    }
    pub(crate) fn report_error(
        &mut self,
        title: impl Into<String>,
        error: &anyhow::Error,
        cx: &mut Context<Self>,
    ) {
        let (message, details) = ErrorMessage::from_error(title, error);
        self.log_error(message, &details, cx);
    }
    pub(super) fn log_error(
        &mut self,
        message: ErrorMessage,
        details: &str,
        cx: &mut Context<Self>,
    ) {
        self.extension_logs
            .source("dotdir", "DotDir")
            .error(details);
        self.queue_error(message, cx);
    }
    pub(super) fn queue_error(&mut self, error: ErrorMessage, cx: &mut Context<Self>) {
        self.status.clear();
        if !self.error_messages.contains(&error) {
            self.dismiss_hover(cx);
            self.error_messages.push_back(error);
        }
        cx.notify();
    }
    pub(crate) fn overlay_visible(&self) -> bool {
        !self.error_messages.is_empty()
            || self.modal.is_none()
                && (self.operation.active().is_some() || self.saving_file.is_some())
    }
    pub(crate) fn has_dialog(&self) -> bool {
        self.modal.is_some() || self.overlay_visible()
    }
}
