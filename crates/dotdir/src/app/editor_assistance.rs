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

fn signature_hint(value: serde_json::Value) -> anyhow::Result<Option<SignatureHint>> {
    if value.get("signatures").is_none() {
        return Ok(serde_json::from_value(value)?);
    }
    let help: lsp_types::SignatureHelp = serde_json::from_value(value)?;
    let Some(signature) = help
        .signatures
        .get(help.active_signature.unwrap_or_default() as usize)
        .or_else(|| help.signatures.first())
    else {
        return Ok(None);
    };
    let index = signature
        .active_parameter
        .or(help.active_parameter)
        .unwrap_or_default() as usize;
    let label = &signature.label;
    let highlight = signature
        .parameters
        .as_ref()
        .and_then(|p| p.get(index))
        .and_then(|p| match &p.label {
            lsp_types::ParameterLabel::Simple(name) => {
                let base = label.find('(').map_or(0, |i| i + 1);
                let start = base + label[base..].find(name)?;
                Some([start, start + name.len()])
            }
            lsp_types::ParameterLabel::LabelOffsets([start, end]) => {
                let byte = |offset: u32| {
                    let mut units = 0;
                    for (i, c) in label.char_indices() {
                        if units == offset as usize {
                            return Some(i);
                        }
                        units += c.len_utf16();
                    }
                    (units == offset as usize).then_some(label.len())
                };
                (start <= end).then_some([byte(*start)?, byte(*end)?])
            }
        });
    Ok(Some(SignatureHint {
        label: label.clone(),
        highlight,
    }))
}

#[cfg(test)]
#[core::prelude::v1::test]
fn native_signature_uses_active_overload_and_utf16_parameter() {
    let hint=signature_hint(json!({"activeSignature":1,"activeParameter":0,"signatures":[{"label":"other()"},{"label":"f(😀, value)","activeParameter":1,"parameters":[{"label":"😀"},{"label":[6,11]}]}]})).unwrap().unwrap();
    let [a, b] = hint.highlight.unwrap();
    assert_eq!(&hint.label[a..b], "value");
    assert!(signature_hint(json!(null)).unwrap().is_none());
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
    #[serde(skip)]
    label: Option<dotdir_provider_api::component::CodeLabel>,
    kind: Option<i32>,
    name: String,
    container: Option<String>,
    uri: Option<lsp_types::Uri>,
    position: Option<lsp_types::Position>,
    resolve: Option<u64>,
}

pub(crate) struct SymbolSearch {
    id: u64,
    document: u64,
    buffer: Option<Rc<lsp::Buffer>>,
    version: u64,
    workspace: bool,
    query: Option<String>,
    rows: Vec<SymbolRow>,
    task: Option<Task<()>>,
}

// Normalize both flat SymbolInformation and hierarchical DocumentSymbol replies.
// Prefer the identifier range so jumping never selects the entire declaration.
fn standard_symbols(value: &serde_json::Value, uri: Option<&str>) -> Vec<SymbolRow> {
    fn collect(
        value: &serde_json::Value,
        uri: Option<&str>,
        parent: Option<&str>,
        rows: &mut Vec<SymbolRow>,
    ) {
        for item in value.as_array().into_iter().flatten() {
            let Some(name) = item["name"].as_str() else {
                continue;
            };
            let loc = &item["location"];
            let position = loc
                .pointer("/range/start")
                .or_else(|| item.pointer("/selectionRange/start"))
                .or_else(|| item.pointer("/range/start"));
            if let (Some(uri), Some(position)) = (
                loc["uri"].as_str().or(uri).and_then(|u| u.parse().ok()),
                position.and_then(|v| serde_json::from_value(v.clone()).ok()),
            ) {
                rows.push(SymbolRow {
                    name: name.into(),
                    uri: Some(uri),
                    position: Some(position),
                    container: item["containerName"].as_str().or(parent).map(str::to_owned),
                    kind: item["kind"].as_i64().and_then(|k| k.try_into().ok()),
                    label: None,
                    resolve: None,
                });
            }
            collect(&item["children"], uri, Some(name), rows);
        }
    }
    let mut rows = vec![];
    collect(value, uri, None, &mut rows);
    rows
}

#[cfg(test)]
#[core::prelude::v1::test]
fn nested_and_flat_symbols_preserve_the_identifier_location() {
    let rows = standard_symbols(
        &json!([{"name":"outer","kind":5,"range":{"start":{"line":0,"character":0}},"children":[{"name":"child","kind":6,"selectionRange":{"start":{"line":1,"character":4}}}]}]),
        Some("file:///a"),
    );
    assert_eq!(rows[1].position, Some(lsp_types::Position::new(1, 4)));
    assert_eq!(rows[1].container.as_deref(), Some("outer"));
    let workspace = standard_symbols(
        &json!([{"name":"x","location":{"uri":"file:///b","range":{"start":{"line":3,"character":2}}}},{"name":"invalid"}]),
        None,
    );
    assert_eq!(workspace.len(), 1);
    assert_eq!(workspace[0].uri.as_ref().unwrap().as_str(), "file:///b");
}

impl QuickPickAction {
    pub(crate) fn styled_symbol(&self, index: usize, cx: &App) -> Option<StyledText> {
        let Self::Symbols(search) = self else {
            return None;
        };
        let row = search.rows.get(index)?;
        lsp::labels::styled(
            row.label.as_ref()?,
            &search.buffer.as_ref()?.language,
            None,
            cx,
        )
    }

    pub(crate) fn empty_message(&self) -> &'static str {
        match self {
            Self::Arguments(picker) => picker.hint(),
            Self::Symbols(search) if search.task.is_some() => {
                tr_static!("editor-assistance-empty-message-searching-for-symbols")
            }
            Self::Symbols(search)
                if search.workspace && search.query.as_deref().unwrap_or("").trim().is_empty() =>
            {
                tr_static!("editor-assistance-empty-message-enter-a-symbol-name-to-search")
            }
            _ => tr_static!("editor-assistance-empty-message-no-matching-options"),
        }
    }

    pub(crate) fn matches(
        &self,
        request: &extension_adapter::QuickPick,
        query: &str,
    ) -> Vec<usize> {
        if matches!(self, Self::Arguments(_))
            || matches!(self, Self::Symbols(search) if search.workspace)
        {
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
            .and_then(|doc| {
                Some((
                    doc,
                    doc.services
                        .buffers
                        .iter()
                        .find(|b| b.providers.borrow().signature_help)?,
                ))
            })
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
                doc.services.buffers.iter().any(|b| {
                    let p = b.providers.borrow();
                    p.signature_triggers.contains(ch)
                        || retrigger && p.signature_retriggers.contains(ch)
                })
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
        let queries = doc
            .services
            .buffers
            .iter()
            .filter(|b| b.providers.borrow().signature_help)
            .map(|b| b.query(text, "textDocument/signatureHelp", params.clone(), cx))
            .collect::<Vec<_>>();
        self.signature.task = Some(cx.spawn_in(window, async move |this, cx| {
            let mut reply = Ok(None);
            for query in queries {
                reply = query.await.and_then(signature_hint);
                if matches!(reply, Ok(Some(_))) {
                    break;
                }
            }
            let _ = this.update_in(cx, |this, _, cx| {
                if this.signature.observed != Some(target) {
                    return;
                }
                this.signature.task = None;
                match reply {
                    Ok(hint) => {
                        this.signature.hint = hint;
                        if manual && this.signature.hint.is_none() {
                            this.status = tr_static!(
                                "editor-assistance-update-signature-no-signature-help-at-the-cursor"
                            )
                            .into();
                        }
                    }
                    Err(err) => {
                        this.signature.hint = None;
                        if manual {
                            this.report_error(
                                tr_static!("editor-assistance-update-signature-signature-help"),
                                &err,
                                cx,
                            );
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
        let buffer = doc
            .services
            .buffers
            .iter()
            .find(|b| {
                if workspace {
                    b.providers.borrow().workspace_symbols
                } else {
                    b.providers.borrow().document_symbols
                }
            })
            .cloned();
        if let Some(b) = &buffer {
            b.change(doc.input.read(cx).text().clone());
        } else if workspace
            || !self
                .native_services
                .grammars
                .contains_key(doc.editor_language())
        {
            return;
        }
        let version = doc.version;
        let search = SymbolSearch {
            version,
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
                request: extension_adapter::QuickPick {
                    title: Some(
                        if workspace {
                            tr_static!("editor-assistance-open-symbols-go-to-symbol-in-workspace")
                        } else {
                            tr_static!("editor-assistance-open-symbols-go-to-symbol-in-file")
                        }
                        .into(),
                    ),
                    place_holder: Some(
                        tr_static!("editor-assistance-open-symbols-type-a-symbol-name").into(),
                    ),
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
        let fallback = if buffer.is_none() {
            let Some(doc) = self.documents.get(&search.document) else {
                return;
            };
            let Some(grammar) = self
                .native_services
                .grammars
                .get(doc.editor_language())
                .cloned()
            else {
                return;
            };
            let text = doc.input.read(cx).text().clone();
            Some(cx.background_executor().spawn(async move {
                let source = text.to_string();
                let ranges = grammar.symbols(&source)?;
                Ok::<_, anyhow::Error>(
                    ranges
                        .into_iter()
                        .filter_map(|r| {
                            Some(SymbolRow {
                                label: None,
                                kind: None,
                                name: source.get(r.clone())?.to_string(),
                                container: None,
                                uri: None,
                                position: Some(lsp::wire_position(&text, r.start)),
                                resolve: None,
                            })
                        })
                        .collect::<Vec<_>>(),
                )
            }))
        } else {
            None
        };
        search.task = Some(cx.spawn_in(window, async move |this, cx| {
            let reply = if let Some(fallback) = fallback {
                fallback.await
            } else if let Some(buffer) = &buffer {
                let (method, params) = if workspace {
                    cx.background_executor()
                        .timer(Duration::from_millis(150))
                        .await;
                    (
                        if buffer.standard_lsp() {
                            "workspace/symbol"
                        } else {
                            "dotdir/workspaceSymbols"
                        },
                        json!({"query": query}),
                    )
                } else {
                    (
                        if buffer.standard_lsp() {
                            "textDocument/documentSymbol"
                        } else {
                            "dotdir/documentSymbols"
                        },
                        json!({"textDocument":{"uri":buffer.uri()}}),
                    )
                };
                let reply: anyhow::Result<Vec<SymbolRow>> = async {
                    use dotdir_provider_api::component::{LabelInput, LabelTarget};
                    let revision = buffer.revision();
                    let value = buffer.request(method, params)?.recv().await??;
                    if !buffer.standard_lsp() {
                        return Ok(serde_json::from_value(value)?);
                    }
                    let mut rows = standard_symbols(&value, (!workspace).then_some(buffer.uri()));
                    let labels = buffer
                        .labels(
                            LabelTarget::Symbols,
                            revision,
                            rows.iter().map(|r| LabelInput {
                                label: r.name.clone(),
                                kind: r.kind,
                                detail: None,
                                label_details: None,
                                insert_text_format: None,
                            }),
                            cx.background_executor(),
                        )
                        .await;
                    if revision != buffer.revision() {
                        return Ok(vec![]);
                    }
                    for (row, label) in rows.iter_mut().zip(labels) {
                        row.label = label;
                    }
                    Ok(rows)
                }
                .await;
                reply
            } else {
                return;
            };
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
                            .map(|row| extension_adapter::QuickPickItem {
                                label: row
                                    .label
                                    .as_ref()
                                    .and_then(|l| {
                                        Some(l.display()?.get(l.filter.clone())?.to_owned())
                                    })
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| row.name.clone()),
                                description: row.container.clone().filter(|s| !s.is_empty()),
                                detail: workspace
                                    .then(|| {
                                        buffer
                                            .as_ref()?
                                            .source_location(row.uri.as_ref()?)
                                            .map(|l| l.display())
                                    })
                                    .flatten(),
                                separator: false,
                            })
                            .collect();
                        search.rows = rows;
                    }
                    Err(err) => this.report_error(
                        tr_static!("editor-assistance-update-symbol-search-find-symbols"),
                        &err,
                        cx,
                    ),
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
        let Some(buffer) = search.buffer else {
            if self.active_document() == Some(search.document)
                && let Some(doc) = self.documents.get(&search.document)
                && doc.version == search.version
            {
                self.open_definition_preview(
                    self.active,
                    doc.path.clone(),
                    row.position,
                    window,
                    cx,
                );
            }
            return;
        };
        if let (Some(path), Some(pos)) = (
            row.uri.as_ref().and_then(|u| buffer.source_location(u)),
            row.position,
        ) {
            self.open_definition_preview(self.active, path, Some(pos), window, cx);
        } else if let Some(id) = row.resolve {
            let request = buffer.request("dotdir/resolveWorkspaceSymbol", json!({"id":id}));
            cx.spawn_in(window, async move |this, cx| {
                let result: anyhow::Result<_> = async {
                    let location: lsp_types::Location =
                        serde_json::from_value(request?.recv().await??)?;
                    let path = buffer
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
                        Err(err) => this.report_error(
                            tr_static!("editor-assistance-jump-to-symbol-go-to-symbol"),
                            &err,
                            cx,
                        ),
                    }
                });
            })
            .detach();
        } else {
            self.report_error(
                tr_static!("editor-assistance-jump-to-symbol-go-to-symbol"),
                &anyhow::anyhow!(
                    "Unsupported symbol location: {}",
                    row.uri.as_ref().map(|u| u.as_str()).unwrap_or_default()
                ),
                cx,
            );
        }
    }
}
