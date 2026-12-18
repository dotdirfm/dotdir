use super::*;

impl DotDir {
    pub(super) fn handle_lsp_notice(
        &mut self,
        notice: lsp::Notice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match notice {
            lsp::Notice::ShowVirtualDocument {
                source,
                document,
                subscription,
                respond,
            } => {
                respond(self.show_virtual_document(source, document, subscription, window, cx));
            }
            lsp::Notice::VirtualDocumentChanged {
                session,
                view,
                text,
            } => {
                for tab in self.panes.iter().flat_map(|pane| &pane.tabs) {
                    if let TabContent::Virtual {
                        subscription: Some(subscription),
                        input,
                        ..
                    } = &tab.content
                        && subscription.session == session
                        && subscription.view == view
                    {
                        input.update(cx, |editor, cx| {
                            let cursor = CursorPosition::capture(editor);
                            editor.set_value(text.clone(), window, cx);
                            cursor.restore(editor, cx);
                        });
                    }
                }
            }
            lsp::Notice::Filesystem { endpoint, message } => {
                self.handle_extension_fs(endpoint, message)
            }
            lsp::Notice::CommandsChanged => {}
            lsp::Notice::EditorEdit {
                document,
                session,
                revision,
                edits,
                respond,
            } => {
                let accepted = self.active_document() == Some(document)
                    && self
                        .vscode_language_command
                        .is_some_and(|(_, owner)| owner == session)
                    && self.documents.get(&document).is_some_and(|doc| {
                        let Some(buffer) = doc.services.session(session) else {
                            return false;
                        };
                        if doc.readonly {
                            return false;
                        }
                        doc.input.update(cx, |editor, cx| {
                            buffer.change(editor.text().clone());
                            if buffer.revision() != revision {
                                return false;
                            }
                            let Some(batch) =
                                extension_adapter::EditBatch::prepare(editor.text(), edits)
                            else {
                                return false;
                            };
                            batch.apply(editor, window, cx);
                            true
                        })
                    });
                respond(accepted);
            }
            lsp::Notice::Window(peer, event) => {
                self.handle_extension_window(peer, event, window, cx)
            }
            lsp::Notice::Progress(task) => {
                self.extension_progress
                    .open(task, &self.notifications, window, cx)
            }
            lsp::Notice::Notification(toast) => toast.present(&self.notifications, window, cx),
            lsp::Notice::Prompt(update) => self.extension_prompt(update, window, cx),
            lsp::Notice::EditorProviders {
                session,
                document,
                providers,
            } => {
                if let Some(buffer) = self
                    .documents
                    .get(&document)
                    .and_then(|doc| doc.services.session(session))
                {
                    let changed = {
                        let old = buffer.providers.borrow();
                        old.language_configuration != providers.language_configuration
                            || old.linked_editing != providers.linked_editing
                            || old.editing_generation != providers.editing_generation
                    };
                    buffer.providers.replace(providers);
                    if changed {
                        self.documents
                            .get_mut(&document)
                            .unwrap()
                            .refresh_editing(cx);
                        self.poll_linked_editing(cx);
                    }
                }
            }
            lsp::Notice::Ready { session, document } => {
                if let Some(doc) = self.documents.get_mut(&document)
                    && let Some(buffer) = doc.services.session(session)
                {
                    buffer.ready.set(true);
                    doc.lsp_status = Some(doc.services.status());
                }
            }
            lsp::Notice::Diagnostics {
                session,
                document,
                revision,
                items,
            } => {
                if let Some(doc) = self.documents.get_mut(&document)
                    && let Some(buffer) = doc
                        .services
                        .session(session)
                        .filter(|b| b.revision() == revision)
                {
                    if buffer.standard_lsp() {
                        let text = doc.input.read(cx).text();
                        let reports = items
                            .iter()
                            .cloned()
                            .map(|mut item| {
                                item.range.start = lsp::wire_position(
                                    text,
                                    text.position_to_offset(&item.range.start),
                                );
                                item.range.end = lsp::wire_position(
                                    text,
                                    text.position_to_offset(&item.range.end),
                                );
                                let mut value = json!(item);
                                value["severity"] = json!(
                                    value["severity"].as_u64().unwrap_or(1).saturating_sub(1)
                                );
                                value
                            })
                            .collect();
                        self.command_router.native_report(
                            session,
                            buffer.uri().to_owned(),
                            revision,
                            doc.restricted_folder.is_none(),
                            reports,
                        );
                    }
                    buffer.report.replace(items);
                    buffer.invalidate_code_actions();
                    doc.services.merge_diagnostics();
                    doc.lsp_status = Some(doc.services.status());
                    doc.refresh_diagnostic_decorations(cx);
                    self.refresh_hover_diagnostics(document);
                }
            }
            lsp::Notice::Failed { session, error } => {
                let ids = self
                    .documents
                    .values()
                    .filter(|d| d.services.session(session).is_some())
                    .map(|d| d.id)
                    .collect::<Vec<_>>();
                for id in ids {
                    let doc = self.documents.get_mut(&id).unwrap();
                    doc.services.remove(session, &error);
                    doc.refresh_editing(cx);
                    doc.services.merge_diagnostics();
                    doc.refresh_diagnostic_decorations(cx);
                    self.bind_language_services(id, cx);
                    self.refresh_hover_diagnostics(id);
                }
            }
            lsp::Notice::PerformCodeAction {
                session,
                document,
                action,
            } => {
                if self.active_document() != Some(document)
                    || self.vscode_language_command.is_some()
                    || self.has_dialog()
                {
                    return;
                }
                let id = self.id();
                let Some(doc) = self.documents.get(&document).filter(|doc| !doc.readonly) else {
                    return;
                };
                let Some(buffer) = doc.services.session(session) else {
                    return;
                };
                let editor = doc.input.read(cx);
                buffer.change(editor.text().clone());
                let data = action.data.unwrap_or_default();
                if data["revision"].as_i64() != Some(i64::from(buffer.revision())) {
                    self.error(
                        tr_static!(
                            "lsp-messages-handle-lsp-notice-the-document-changed-open-code-actions"
                        ),
                        cx,
                    );
                    return;
                }
                if buffer.standard_lsp() {
                    match serde_json::from_value(data["wire"].clone()) {
                        Ok(files) => self.review_workspace(
                            files,
                            false,
                            window,
                            cx,
                            move |view, result, cx| match result {
                                Ok(_) => view.status = action.title,
                                Err(e) => view.report_error(
                                    tr_static!("lsp-messages-handle-lsp-notice-code-action"),
                                    &e,
                                    cx,
                                ),
                            },
                        ),
                        Err(e) => self.report_error(
                            tr_static!("lsp-messages-handle-lsp-notice-code-action"),
                            &e.into(),
                            cx,
                        ),
                    }
                    return;
                }
                let range = editor.selected_range();
                let (anchor, active) = if editor.is_selection_reversed() {
                    (range.end, range.start)
                } else {
                    (range.start, range.end)
                };
                let mut params = buffer.command_params(editor.text(), anchor, active);
                params["action"] = data["wire"].clone();
                let result = buffer.request("dotdir/performCodeAction", params);
                self.finish_language_command(
                    id,
                    document,
                    session,
                    action.title,
                    result,
                    window,
                    cx,
                );
            }
            lsp::Notice::UserConfiguration {
                session,
                update,
                respond,
            } => {
                let result = match self.language_servers.extension_session_trust(session) {
                    Some(trusted) => self.update_user_configuration(update, trusted, cx),
                    None => json!({"error":"Extension session closed"}),
                };
                respond(result);
            }
            lsp::Notice::WorkspaceEdit {
                session,
                origin,
                files,
                respond,
            } => {
                let result = (|| -> anyhow::Result<_> {
                    match origin {
                        lsp::WorkspaceEditOrigin::FileRename => self
                            .language_servers
                            .validate_rename_edits(session, &files)?,
                        lsp::WorkspaceEditOrigin::Command { document, revision } => {
                            anyhow::ensure!(
                                self.active_document() == Some(document)
                                    && self
                                        .vscode_language_command
                                        .is_some_and(|(_, owner)| owner == session),
                                "The originating command is no longer active"
                            );
                            let doc = self.documents.get(&document).context("Editor closed")?;
                            let buffer = doc
                                .services
                                .session(session)
                                .context("Language server changed")?;
                            buffer.change(doc.input.read(cx).text().clone());
                            anyhow::ensure!(
                                !doc.readonly && buffer.revision() == revision,
                                "The source document changed"
                            );
                        }
                    }
                    let uris: std::collections::HashSet<_> = files
                        .iter()
                        .filter_map(|f| match f {
                            extension_adapter::WorkspaceChange::Text(f) => {
                                Some(f.uri.as_str().to_owned())
                            }
                            _ => None,
                        })
                        .collect();
                    Ok(uris)
                })();
                let uris = match result {
                    Ok(uris) => uris,
                    Err(error) => {
                        if matches!(origin, lsp::WorkspaceEditOrigin::FileRename) {
                            self.report_error(
                                tr_static!(
                                    "lsp-messages-handle-lsp-notice-could-not-update-imports"
                                ),
                                &error,
                                cx,
                            );
                        }
                        respond(serde_json::json!({"error":format!("{error:#}")}));
                        return;
                    }
                };
                self.review_workspace(
                    files,
                    matches!(origin, lsp::WorkspaceEditOrigin::FileRename),
                    window,
                    cx,
                    move |view, applied, cx| {
                        let result = (|| -> anyhow::Result<_> {
                            applied?;
                            let mut updated = Vec::new();
                            for doc in view.documents.values() {
                                if let Some(buffer) = doc
                                    .services
                                    .session(session)
                                    .filter(|b| uris.contains(b.uri()))
                                {
                                    let text = doc.input.read(cx).text();
                                    updated.push(buffer.acknowledge_workspace_text(text)?);
                                }
                            }
                            Ok(serde_json::Value::Array(updated))
                        })();
                        respond(result.unwrap_or_else(|error| {
                            if matches!(origin, lsp::WorkspaceEditOrigin::FileRename) {
                                view.report_error(
                                    tr_static!(
                                        "lsp-messages-handle-lsp-notice-could-not-update-imports"
                                    ),
                                    &error,
                                    cx,
                                );
                            }
                            serde_json::json!({"error":format!("{error:#}")})
                        }));
                    },
                );
            }
        }
    }
}
