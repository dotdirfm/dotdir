use super::*;

impl DotDir {
    fn preferred_formatter(&self, doc: &Document) -> Option<String> {
        let primary = doc.services.primary()?;
        self.config_catalog
            .runtime_value(
                "editor.defaultFormatter",
                &self.settings.vscode,
                Some(primary.workspace_root()),
                Some(doc.requested_language().unwrap_or(&primary.language)),
                doc.restricted_folder.is_none(),
            )?
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    }

    pub(super) fn formatter(&self, doc: &Document, selection: bool) -> Option<Rc<lsp::Buffer>> {
        let preferred = self.preferred_formatter(doc);
        doc.services
            .buffers
            .iter()
            .find(|b| {
                let p = b.providers.borrow();
                preferred
                    .as_deref()
                    .is_none_or(|id| b.extension_id().eq_ignore_ascii_case(id))
                    && if selection {
                        p.range_formatting
                    } else {
                        p.formatting
                    }
            })
            .cloned()
    }

    pub(crate) fn format_from_menu(
        &mut self,
        pane: usize,
        id: u64,
        choose: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = &self.panes[pane];
        if !panel
            .tabs
            .get(panel.active)
            .is_some_and(|t| matches!(t.content,TabContent::Document(d) if d==id))
        {
            return;
        }
        self.focus_pane(pane, window, cx);
        if !choose {
            return self.format_active_document(false, None, window, cx);
        }
        let doc = &self.documents[&id];
        let preferred = self.preferred_formatter(doc);
        let (sessions, items) = doc
            .services
            .buffers
            .iter()
            .filter(|b| b.providers.borrow().formatting)
            .map(|b| {
                let default = preferred
                    .as_deref()
                    .is_some_and(|v| v.eq_ignore_ascii_case(b.extension_id()));
                (
                    b.session(),
                    extension_adapter::QuickPickItem {
                        label: b.server_name().to_owned(),
                        description: Some(format!(
                            "{}{}",
                            b.extension_id(),
                            if default { " (default)" } else { "" }
                        )),
                        detail: None,
                        separator: false,
                    },
                )
            })
            .unzip();
        self.show_modal(
            Modal::QuickPick {
                request: extension_adapter::QuickPick {
                    title: Some(
                        tr_static!("document-format-format-from-menu-format-code-with").into(),
                    ),
                    place_holder: Some(
                        tr_static!(
                            "document-format-format-from-menu-choose-a-formatter-for-this-operation"
                        )
                        .into(),
                    ),
                    items,
                    match_on_description: true,
                    match_on_detail: false,
                },
                action: QuickPickAction::Formatter(id, sessions),
            },
            window,
            cx,
        )
    }

    pub(super) fn run_native_source_action(
        &mut self,
        kind: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self
            .active_document()
            .and_then(|id| self.documents.get(&id))
            .filter(|doc| !doc.readonly)
        else {
            return;
        };
        let Some(buffer) = doc
            .services
            .buffers
            .iter()
            .find(|b| b.supports_source(kind))
            .cloned()
        else {
            return;
        };
        let document = doc.id;
        let text = doc.input.read(cx).text();
        let range = lsp_types::Range::new(
            lsp_types::Position::new(0, 0),
            lsp::wire_position(text, text.len()),
        );
        let Some(params) = buffer.native_action_params(range, kind) else {
            return;
        };
        let request = buffer.query(text, "textDocument/codeAction", params, cx);
        let revision = buffer.revision();
        let kind = kind.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.active_document() != Some(document) {
                    return;
                }
                let result = (|| -> anyhow::Result<String> {
                    let doc = &this.documents[&document];
                    anyhow::ensure!(
                        !doc.readonly
                            && doc
                                .services
                                .session(buffer.session())
                                .is_some_and(|b| Rc::ptr_eq(b, &buffer)),
                        "Language provider changed"
                    );
                    buffer.change(doc.input.read(cx).text().clone());
                    anyhow::ensure!(
                        buffer.revision() == revision,
                        "Document changed. Run the command again."
                    );
                    let actions: Vec<lsp_types::CodeAction> = serde_json::from_value(result?)?;
                    let Some(action) = actions.into_iter().find(|a| {
                        a.kind
                            .as_ref()
                            .is_some_and(|k| lsp::kind_matches(k.as_str(), &kind))
                    }) else {
                        return Ok(tr_static!(
                            "document-format-run-native-source-action-no-import-changes"
                        )
                        .into());
                    };
                    let files =
                        serde_json::from_value(action.data.context("Missing workspace edits")?)?;
                    this.edit_workspace(files, window, cx, move |view, result, cx| match result {
                        Ok(_) => view.status = action.title,
                        Err(e) => view.report_error(
                            tr_static!("document-format-run-native-source-action-source-action"),
                            &e,
                            cx,
                        ),
                    });
                    Ok(
                        tr_static!("document-format-run-native-source-action-applying-changes")
                            .to_string(),
                    )
                })();
                match result {
                    Ok(status) => this.status = status,
                    Err(error) => this.report_error(
                        tr_static!("document-format-run-native-source-action-source-action"),
                        &error,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn format_active_document(
        &mut self,
        selection_only: bool,
        session: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(doc) = self
            .active_document()
            .and_then(|id| self.documents.get(&id))
            && !doc.readonly
            && !doc.saving()
            && let Some(buffer) = (match session {
                Some(session) => doc
                    .services
                    .session(session)
                    .filter(|b| b.providers.borrow().formatting)
                    .cloned(),
                None => self.formatter(doc, selection_only),
            })
        {
            let input = doc.input.clone();
            let document = doc.id;
            let editor = input.read(cx);
            let selection = selection_only.then(|| editor.selected_range());
            let request = buffer.formatting(editor.text(), selection, cx);
            let revision = buffer.revision();
            cx.spawn_in(window, async move |this, cx| {
                let result = request.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let Some(doc) = this.documents.get(&document) else {
                        return;
                    };
                    if !doc
                        .services
                        .session(buffer.session())
                        .is_some_and(|b| Rc::ptr_eq(b, &buffer))
                    {
                        return;
                    }
                    buffer.change(input.read(cx).text().clone());
                    let result = result.and_then(|batch| {
                        anyhow::ensure!(
                            !doc.readonly && !doc.saving() && buffer.revision() == revision,
                            "The document changed. Run the formatter again."
                        );
                        let changed = batch.is_some_and(|batch| {
                            input.update(cx, |editor, cx| batch.apply(editor, window, cx))
                        });
                        this.status = if changed {
                            tr_static!("document-format-format-active-document-formatting-applied")
                        } else {
                            tr_static!("document-format-format-active-document-formatter-returned-no-changes")
                        }
                        .into();
                        Ok(())
                    });
                    if let Err(error) = result {
                        this.report_error(tr_static!("document-format-format-active-document-formatting"), &error, cx);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub(super) fn apply_vscode_edit(
        &mut self,
        id: u64,
        version: u64,
        edits: Vec<extension_adapter::Edit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<extension_adapter::Snapshot> {
        let pending = self.vscode_host.pending.as_mut()?;
        if id != pending.id || version != pending.version {
            return None;
        }
        let document = self
            .documents
            .get(&pending.document?)
            .filter(|doc| !doc.readonly)?;
        let path = document.path.local()?;
        document.input.update(cx, |editor, cx| {
            if editor.text() != &pending.text {
                return None;
            }
            let batch = extension_adapter::EditBatch::prepare(editor.text(), edits)?;
            if batch.apply(editor, window, cx) {
                pending.version += 1;
                pending.text = editor.text().clone();
            }
            Some(extension_adapter::editor_snapshot(
                path,
                pending.version,
                editor.text(),
                editor.selected_range(),
                editor.is_selection_reversed(),
            ))
        })
    }
}
