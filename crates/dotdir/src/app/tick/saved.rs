use super::*;

impl DotDir {
    pub(super) fn handle_saved_message(
        &mut self,
        id: u64,
        ticket: crate::document::SaveTicket,
        target: Location,
        version: u64,
        result: anyhow::Result<(ContentHash, Option<RemoteDocument>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.documents.pending_save(id, ticket).is_none() {
            return;
        }
        self.saving_file = None;
        let saved = result.is_ok();
        let saved_settings = result.is_ok() && self.is_settings_file(&target);
        let mut retargeted = false;
        if let Some(d) = self.documents.get_mut(&id) {
            match result {
                Ok((hash, remote_edit)) => {
                    retargeted = d.path != target;
                    if retargeted {
                        self.language_servers.virtual_text(&d.path, None);
                        d.clear_language_server(None, cx);
                    }
                    for buffer in &d.services.buffers {
                        buffer.save();
                    }
                    d.complete_save(target, version, hash, remote_edit, window, cx);
                    self.status = crate::tr!(
                        "saved-handle-saved-message-saved",
                        path = d.path.display().to_string()
                    );
                    if d.path.archive_member().is_some()
                        && let Some(host) = d.path.host_path().map(Path::to_path_buf)
                    {
                        self.refresh_directories(|path| {
                            path.host_path() == Some(host.as_path())
                                || path.local() == host.parent()
                        });
                    } else if d.remote_edit.is_some()
                        && let Some(parent) = d.path.parent()
                    {
                        self.refresh_directories(|directory| directory == &parent);
                    }
                }
                Err(error) if error.is::<UnlockCancelled>() => {
                    d.cancel_save();
                    self.status = tr_static!(
                        "saved-handle-saved-message-save-cancelled-your-edits-are-still"
                    )
                    .into();
                }
                Err(error) if error.is::<ExternalChange>() => {
                    d.fail_save();
                    d.edited = true;
                    let observed = error.downcast::<ExternalChange>().unwrap().0;
                    self.show_modal(
                        Modal::ExternalChange {
                            id,
                            target,
                            observed,
                        },
                        window,
                        cx,
                    );
                }
                Err(error) => {
                    d.fail_save();
                    self.report_error(
                        tr_static!("saved-handle-saved-message-could-not-save-file"),
                        &error,
                        cx,
                    )
                }
            }
        }
        if !saved && let Some(d) = self.documents.get_mut(&id) {
            d.receive_text(window, cx);
        }
        self.finish_extension_save(id, saved, cx);
        if self.modal.is_none() {
            self.release_unused_documents(cx);
        }
        if saved_settings {
            match self.workspace.reload_settings_file() {
                Ok(()) => {
                    self.sync_workspace(cx);
                }
                Err(e) => self.report_error(
                    tr_static!("saved-handle-saved-message-could-not-reload-settings"),
                    &e,
                    cx,
                ),
            }
        }
        if retargeted {
            self.join_text(id, window, cx);
            if !self.refresh_detected_language(id, cx) {
                self.configure_document(id, cx);
            }
            self.enable_language_server(id, cx);
        }
        if saved {
            self.persist(cx);
        }
        self.focus_pane(self.active, window, cx);
    }

    pub(super) fn handle_hex_saved_message(
        &mut self,
        result: anyhow::Result<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.saving_file.take() {
            match result {
                Ok(()) => {
                    self.status = crate::tr!(
                        "saved-handle-hex-saved-message-saved",
                        path = path.to_string()
                    )
                }
                Err(error) => self.report_error(
                    tr_static!("saved-handle-hex-saved-message-could-not-save-file"),
                    &error,
                    cx,
                ),
            }
        }
        self.focus_pane(self.active, window, cx);
    }
}
