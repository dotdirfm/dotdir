use super::*;
use serde::Deserialize;

#[derive(Clone, Copy, PartialEq, Eq)]
struct SignatureTarget {
    document: u64,
    session: u64,
    version: u64,
    offset: usize,
}

#[derive(Deserialize)]
struct SignatureHint {
    label: String,
    highlight: Option<[usize; 2]>,
}

#[derive(Default)]
pub(super) struct SignatureState {
    observed: Option<SignatureTarget>,
    hint: Option<SignatureHint>,
    task: Option<Task<()>>,
}

impl SignatureState {
    pub(super) fn dismiss(&mut self) -> bool {
        let pending = self.task.take().is_some();
        self.hint.take().is_some() || pending
    }
}

#[derive(Deserialize)]
struct SymbolRow {
    name: String,
    container: Option<String>,
    uri: lsp_types::Uri,
    position: Option<lsp_types::Position>,
    resolve: Option<u64>,
}

pub(crate) struct SymbolSearch {
    id: u64,
    document: u64,
    buffer: Rc<lsp::Buffer>,
    workspace: bool,
    query: Option<String>,
    rows: Vec<SymbolRow>,
    task: Option<Task<()>>,
}

impl QuickPickAction {
    pub(crate) fn empty_message(&self) -> &'static str {
        match self {
            Self::Symbols(search) if search.task.is_some() => "Searching for symbols…",
            Self::Symbols(search)
                if search.workspace && search.query.as_deref().unwrap_or("").trim().is_empty() =>
            {
                "Enter a symbol name to search the workspace"
            }
            _ => "No matching options",
        }
    }

    pub(crate) fn matches(&self, request: &vscode::QuickPick, query: &str) -> Vec<usize> {
        if matches!(self, Self::Symbols(search) if search.workspace) {
            (0..request.items.len()).collect()
        } else {
            request.matches(query)
        }
    }
}

impl DotDir {
    pub(super) fn update_signature(
        &mut self,
        manual: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let active = self
            .active_document()
            .and_then(|id| self.documents.get(&id));
        let Some((doc, buffer)) = active
            .and_then(|doc| Some((doc, doc.services.primary()?)))
            .filter(|(doc, b)| {
                !self.has_dialog()
                    && !doc.readonly
                    && b.providers.borrow().signature_help
                    && (manual || doc.input.read(cx).focus_handle(cx).is_focused(window))
            })
        else {
            self.signature.observed = None;
            return self.signature.dismiss();
        };
        let editor = doc.input.read(cx);
        let range = editor.selected_range();
        let offset = if editor.is_selection_reversed() {
            range.start
        } else {
            range.end
        };
        let target = SignatureTarget {
            document: doc.id,
            session: buffer.session(),
            version: doc.version,
            offset,
        };
        let previous = self.signature.observed.replace(target);
        if !manual && previous == Some(target) {
            return false;
        }
        let previous =
            previous.filter(|p| p.document == target.document && p.session == target.session);
        let cleared = previous.is_none() && self.signature.dismiss();
        let retrigger = self.signature.hint.is_some() || self.signature.task.is_some();
        let text = editor.text();
        let trigger = previous
            .filter(|p| p.version != target.version)
            .and_then(|_| text.chars_at(offset).reversed().next())
            .map(|ch| ch.to_string())
            .filter(|ch| {
                let p = buffer.providers.borrow();
                p.signature_triggers.contains(ch)
                    || retrigger && p.signature_retriggers.contains(ch)
            });
        if !manual && trigger.is_none() && !retrigger {
            return cleared;
        }
        let mut params = buffer.position_params(text, offset);
        let kind = if manual {
            1
        } else if trigger.is_some() {
            2
        } else {
            3
        };
        params["context"] = json!({"triggerKind":kind, "isRetrigger":retrigger});
        if !manual && let Some(ch) = trigger {
            params["context"]["triggerCharacter"] = json!(ch);
        }
        let query = buffer.query(text, "textDocument/signatureHelp", params, cx);
        self.signature.task = Some(cx.spawn_in(window, async move |this, cx| {
            let reply = query
                .await
                .and_then(|value| Ok(serde_json::from_value(value)?));
            let _ = this.update_in(cx, |this, _, cx| {
                if this.signature.observed != Some(target) {
                    return;
                }
                this.signature.task = None;
                match reply {
                    Ok(hint) => {
                        this.signature.hint = hint;
                        if manual && this.signature.hint.is_none() {
                            this.status = "No signature help at the cursor".into();
                        }
                    }
                    Err(err) => {
                        this.signature.hint = None;
                        if manual {
                            this.report_error("Signature Help", &err, cx);
                        }
                    }
                }
                cx.notify();
            });
        }));
        cleared
    }

    pub(crate) fn signature_label(
        &self,
        id: u64,
        active: bool,
        status: String,
        accent: Hsla,
    ) -> StyledText {
        let Some(hint) = self
            .signature
            .hint
            .as_ref()
            .filter(|_| active && self.signature.observed.is_some_and(|p| p.document == id))
        else {
            return StyledText::new(status);
        };
        let highlights = hint.highlight.into_iter().filter_map(|[start, end]| {
            hint.label.get(start..end)?;
            Some((
                start..end,
                HighlightStyle {
                    color: Some(accent),
                    font_weight: Some(FontWeight::BOLD),
                    ..Default::default()
                },
            ))
        });
        StyledText::new(hint.label.clone()).with_highlights(highlights)
    }

    pub(super) fn open_symbols(
        &mut self,
        workspace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.active_document() else {
            return;
        };
        let doc = &self.documents[&document];
        let Some(buffer) = doc.services.primary().cloned() else {
            return;
        };
        buffer.change(doc.input.read(cx).text().clone());
        let search = SymbolSearch {
            id: self.id(),
            document,
            buffer,
            workspace,
            query: None,
            rows: Vec::new(),
            task: None,
        };
        self.show_modal(
            Modal::QuickPick {
                request: vscode::QuickPick {
                    title: Some(
                        if workspace {
                            "Go to Symbol in Workspace"
                        } else {
                            "Go to Symbol in File"
                        }
                        .into(),
                    ),
                    place_holder: Some("Type a symbol name".into()),
                    items: Vec::new(),
                    match_on_description: true,
                    match_on_detail: false,
                },
                action: QuickPickAction::Symbols(search),
            },
            window,
            cx,
        );
        self.update_symbol_search(window, cx);
    }

    pub(super) fn update_symbol_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::QuickPick {
            request,
            action: QuickPickAction::Symbols(search),
        }) = &mut self.modal
        else {
            return;
        };
        let query = if search.workspace {
            self.dialog_input.read(cx).value().to_string()
        } else {
            String::new()
        };
        if search.query.as_ref() == Some(&query) {
            return;
        }
        search.query = Some(query.clone());
        search.task = None;
        search.rows.clear();
        request.items.clear();
        self.palette_cursor = 0;
        if search.workspace && query.trim().is_empty() {
            return;
        }
        let workspace = search.workspace;
        let id = search.id;
        let buffer = search.buffer.clone();
        search.task = Some(cx.spawn_in(window, async move |this, cx| {
            let (method, params) = if workspace {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                ("dotdir/workspaceSymbols", json!({"query": query}))
            } else {
                (
                    "dotdir/documentSymbols",
                    json!({"textDocument":{"uri":buffer.uri()}}),
                )
            };
            let reply: anyhow::Result<Vec<SymbolRow>> = async {
                let value = buffer.request(method, params)?.recv().await??;
                Ok(serde_json::from_value(value)?)
            }
            .await;
            let _ = this.update_in(cx, |this, _, cx| {
                let Some(Modal::QuickPick {
                    request,
                    action: QuickPickAction::Symbols(search),
                }) = &mut this.modal
                else {
                    return;
                };
                if search.id != id || search.query.as_ref() != Some(&query) {
                    return;
                }
                search.task = None;
                match reply {
                    Ok(rows) => {
                        request.items = rows
                            .iter()
                            .map(|row| vscode::QuickPickItem {
                                label: row.name.clone(),
                                description: row.container.clone().filter(|s| !s.is_empty()),
                                detail: workspace
                                    .then(|| buffer.source_location(&row.uri).map(|l| l.display()))
                                    .flatten(),
                                separator: false,
                            })
                            .collect();
                        search.rows = rows;
                    }
                    Err(err) => this.report_error("Find Symbols", &err, cx),
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn jump_to_symbol(
        &mut self,
        search: SymbolSearch,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = search.rows.into_iter().nth(index) else {
            return;
        };
        if let (Some(path), Some(pos)) = (search.buffer.source_location(&row.uri), row.position) {
            self.open_definition_preview(self.active, path, Some(pos), window, cx);
        } else if let Some(id) = row.resolve {
            let request = search
                .buffer
                .request("dotdir/resolveWorkspaceSymbol", json!({"id":id}));
            cx.spawn_in(window, async move |this, cx| {
                let result: anyhow::Result<_> = async {
                    let location: lsp_types::Location =
                        serde_json::from_value(request?.recv().await??)?;
                    let path = search
                        .buffer
                        .source_location(&location.uri)
                        .context("Unsupported symbol location")?;
                    Ok((path, location.range.start))
                }
                .await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.has_dialog() || this.active_document() != Some(search.document) {
                        return;
                    }
                    match result {
                        Ok((path, pos)) => {
                            this.open_definition_preview(this.active, path, Some(pos), window, cx)
                        }
                        Err(err) => this.report_error("Go to Symbol", &err, cx),
                    }
                });
            })
            .detach();
        } else {
            self.report_error(
                "Go to Symbol",
                &anyhow::anyhow!("Unsupported symbol location: {}", row.uri.as_str()),
                cx,
            );
        }
    }
}
