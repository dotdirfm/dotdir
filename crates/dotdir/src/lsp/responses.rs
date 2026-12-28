use super::*;

#[derive(Default)]
pub(super) struct Formatters {
    pub(super) initial: bool,
    ids: std::collections::BTreeSet<String>,
}

impl Formatters {
    // Validate the entire batch before committing. Never widen a document
    // selector into an unconditional formatter for all files in the session.
    fn apply(&mut self, batch: &Value, register: bool) -> Option<bool> {
        let mut ids = self.ids.clone();
        for entry in batch.as_array()? {
            match entry["method"].as_str()? {
                "workspace/didChangeConfiguration" | "workspace/didChangeWorkspaceFolders" => {}
                "textDocument/formatting" => {
                    let id = entry["id"].as_str()?;
                    if id.is_empty()
                        || id.len() > 256
                        || !entry["registerOptions"]["documentSelector"].is_null()
                    {
                        return None;
                    }
                    if register {
                        ids.insert(id.to_owned());
                        if ids.len() > 128 {
                            return None;
                        }
                    } else {
                        ids.remove(id);
                    }
                }
                _ => return None,
            }
        }
        self.ids = ids;
        Some(self.initial || !self.ids.is_empty())
    }
}

#[test]
fn dynamic_formatters_are_atomic_scoped_and_preserve_static_support() {
    let mut f = Formatters::default();
    let a = json!({"method":"textDocument/formatting","id":"a"});
    let b = json!({"method":"textDocument/formatting","id":"b"});
    assert_eq!(f.apply(&json!([a, {}]), true), None);
    assert_eq!(f.apply(&json!([]), true), Some(false));
    assert_eq!(f.apply(&json!([{"id":"a","method":"textDocument/formatting","registerOptions":{"documentSelector":[{"language":"rust"}]}}]),true),None);
    assert_eq!(
        f.apply(
            &json!([a,b,{"method":"workspace/didChangeConfiguration"}]),
            true
        ),
        Some(true)
    );
    assert_eq!(f.apply(&json!([a]), false), Some(true));
    assert_eq!(f.apply(&json!([b]), false), Some(false));
    f.initial = true;
    assert_eq!(f.apply(&json!([a]), false), Some(true));
}

impl Server {
    pub(super) fn handle_message(&mut self, message: Value, notify: &Notify) -> Result<()> {
        if let Some(method) = message["method"].as_str() {
            if !allows_host_method(
                self.window.is_adapter(),
                self.virtual_workspace.is_some(),
                method,
            ) {
                self.respond_error(
                    &message["id"],
                    -32601,
                    tr_static!("responses-handle-message-host-service-unavailable"),
                )?;
                return Ok(());
            }
            match method {
                "dotdir/updateUserConfiguration" if self.standard_providers.is_none() => {
                    match serde_json::from_value(message["params"].clone()) {
                        Ok(update) => {
                            let outgoing = self.session.sender();
                            let id = message["id"].clone();
                            notify(Notice::UserConfiguration {
                                session: self.id,
                                update,
                                respond: Box::new(move |result| {
                                    let _ = outgoing
                                        .send(json!({"jsonrpc":"2.0", "id":id, "result":result}));
                                }),
                            });
                        }
                        Err(error) => self.respond(&message, json!({"error":error.to_string()}))?,
                    }
                }
                "dotdir/updateConfiguration" => {
                    let result = match serde_json::from_value::<crate::project_settings::Update>(
                        message["params"].clone(),
                    ) {
                        Ok(update) => update.reply(
                            self.settings_root.as_deref(),
                            self.settings_fallback.as_ref(),
                            &self.excluded_settings,
                        ),
                        Err(error) => json!({"error":error.to_string()}),
                    };
                    self.respond(&message, result)?;
                }
                "dotdir/archiveFile" if !message["id"].is_null() => {
                    if let Some(remote) = self
                        .virtual_workspace
                        .as_ref()
                        .and_then(|w| w.remote.as_ref())
                    {
                        return remote.request(message, self.session.sender());
                    }
                    let result = self
                        .virtual_workspace
                        .as_ref()
                        .context("No virtual workspace")
                        .and_then(|workspace| workspace.serve(&message["params"]));
                    match result {
                        Ok(value) => self.respond(&message, value)?,
                        Err(error) => {
                            self.respond_error(&message["id"], -32000, format!("{error:#}"))?
                        }
                    }
                }
                "dotdir/filesystem" => notify(Notice::Filesystem {
                    endpoint: self.filesystem.clone(),
                    message: message["params"].clone(),
                }),
                "dotdir/workspaceEdit" => {
                    let params = &message["params"];
                    let origin = if params["rename"].as_u64().is_some_and(|id| {
                        self.requests
                            .get(id)
                            .is_some_and(|entry| matches!(entry.pending, Pending::FileRename))
                    }) {
                        Some(WorkspaceEditOrigin::FileRename)
                    } else {
                        self.command_edit_origin(params)
                            .map(|(document, revision)| WorkspaceEditOrigin::Command {
                                document,
                                revision,
                            })
                    };
                    if let Some(origin) = origin
                        && let Ok(files) = serde_json::from_value(params["files"].clone())
                    {
                        let outgoing = self.session.sender();
                        let id = message["id"].clone();
                        notify(Notice::WorkspaceEdit {
                            origin,
                            session: self.id,
                            files,
                            respond: Box::new(move |result| {
                                let _ = outgoing
                                    .send(json!({"jsonrpc":"2.0", "id":id, "result":result}));
                            }),
                        });
                    } else {
                        self.respond(
                            &message,
                            json!({"error":"The command or source document changed"}),
                        )?;
                    }
                }
                "dotdir/editorEdit" => {
                    let params = &message["params"];
                    if let Some((document, revision)) = self.command_edit_origin(params)
                        && let Ok(edits) = serde_json::from_value(params["edits"].clone())
                    {
                        let outgoing = self.session.sender();
                        let id = message["id"].clone();
                        notify(Notice::EditorEdit {
                            document,
                            session: self.id,
                            revision,
                            edits,
                            respond: Box::new(move |accepted| {
                                let _ = outgoing
                                    .send(json!({"jsonrpc":"2.0","id":id,"result":accepted}));
                            }),
                        });
                    } else {
                        self.respond(&message, json!(false))?;
                    }
                }
                "dotdir/showVirtualDocument" => {
                    if let Ok(document) =
                        serde_json::from_value::<VirtualDocument>(message["params"].clone())
                        && let Some((&source, _)) = self
                            .documents
                            .iter()
                            .find(|(_, doc)| doc.uri == document.source)
                    {
                        let outgoing = self.session.sender();
                        let id = message["id"].clone();
                        let subscription = VirtualSubscription {
                            session: self.id,
                            view: document.view,
                            outgoing: outgoing.clone(),
                        };
                        notify(Notice::ShowVirtualDocument {
                            source,
                            document,
                            subscription,
                            respond: Box::new(move |column| {
                                let _ =
                                    outgoing.send(json!({"jsonrpc":"2.0","id":id,"result":column}));
                            }),
                        });
                    } else {
                        self.respond(&message, Value::Null)?;
                    }
                }
                "dotdir/virtualDocumentChanged" => {
                    let params = &message["params"];
                    if let (Some(view), Some(text)) =
                        (params["view"].as_u64(), params["text"].as_str())
                    {
                        notify(Notice::VirtualDocumentChanged {
                            session: self.id,
                            view,
                            text: text.into(),
                        });
                    }
                }
                "dotdir/window" => {
                    let mut event =
                        dotdir_extension_api::services::decode(message["params"].clone())?;
                    if let crate::extension_window::Event::Status {
                        value: Some(item), ..
                    } = &mut event
                    {
                        item.session = Some(self.id);
                    }
                    if let crate::extension_window::Event::Storage {
                        id,
                        extension,
                        data,
                    } = &event
                    {
                        crate::extension_storage::serve(&self.window, *id, extension, data);
                    } else {
                        notify(Notice::Window(Arc::downgrade(&self.window), event));
                    }
                }
                "dotdir/progress" => {
                    let outgoing = self.session.sender();
                    if let Some(task) = self.progress.receive(serde_json::from_value(message["params"].clone())?, move |id| {
                        let _ = outgoing.send(json!({"jsonrpc":"2.0","method":"dotdir/cancelProgress","params":{"id":id}}));
                    }) {
                        notify(Notice::Progress(task));
                    }
                }
                "dotdir/showMessage" => {
                    let request: MessageRequest =
                        serde_json::from_value(message["params"].clone())?;
                    request.log_to(&self.log);
                    notify(Notice::Notification(self.messages.open(request)));
                }
                "dotdir/prompt" => {
                    if let Some(update) = self
                        .prompts
                        .receive(serde_json::from_value(message["params"].clone())?)
                    {
                        notify(Notice::Prompt(update));
                    }
                }
                "dotdir/editorProviders" => {
                    let params = &message["params"];
                    if let Some((&document, _)) = self
                        .documents
                        .iter()
                        .find(|(_, doc)| Some(doc.uri.as_str()) == params["uri"].as_str())
                    {
                        if let Ok(providers) = serde_json::from_value(params.clone()) {
                            notify(Notice::EditorProviders {
                                session: self.id,
                                document,
                                providers,
                            });
                        }
                    }
                }
                "dotdir/setContext" => {
                    if let Some(key) = message["params"]["key"].as_str() {
                        let mut state = self.commands.write().unwrap();
                        if let Some(value) = message["params"].get("value").filter(|v| !v.is_null())
                        {
                            state.context.insert(key.into(), value.clone());
                        } else {
                            state.context.remove(key);
                        }
                        drop(state);
                        notify(Notice::CommandsChanged);
                    }
                }
                "dotdir/renameListener" => {
                    let mut state = self.commands.write().unwrap();
                    state.listens_for_rename = message["params"]["active"] == true;
                    state.creates = message["params"]["create"] == true;
                    state.deletes = message["params"]["delete"] == true;
                }
                "dotdir/commandsChanged" => {
                    if let Ok(commands) =
                        serde_json::from_value(message["params"]["commands"].clone())
                    {
                        self.commands.write().unwrap().ids = commands;
                        notify(Notice::CommandsChanged);
                    }
                }
                "dotdir/documentReady" => {
                    if let Some((&document, tracked)) =
                        self.documents.iter_mut().find(|(_, tracked)| {
                            tracked.ready_deadline.is_some()
                                && Some(tracked.uri.as_str()) == message["params"]["uri"].as_str()
                        })
                    {
                        tracked.ready_deadline = None;
                        self.log.append("Language client ready");
                        notify(Notice::Ready {
                            session: self.id,
                            document,
                        });
                    }
                }
                "dotdir/activationFailed" => {
                    return Err(extension_adapter::host_error(
                        message["params"]["message"].as_str().unwrap_or(tr_static!(
                            "responses-handle-message-extension-activation-failed"
                        )),
                        message["params"]["stack"].as_str(),
                    ));
                }
                "window/logMessage" => {
                    let params = &message["params"];
                    if let Some(message) = params["message"].as_str() {
                        if params["type"].as_u64() == Some(1) {
                            self.log.error(message);
                        } else {
                            self.log.append(message);
                        }
                    }
                }
                "workspace/configuration" => {
                    let values = message["params"]["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|item| {
                            item["section"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .map_or(&self.configuration, |section| {
                                    section
                                        .split('.')
                                        .fold(&self.configuration, |v, key| &v[key])
                                })
                                .clone()
                        })
                        .collect();
                    self.respond(&message, Value::Array(values))?;
                }
                "client/registerCapability" | "client/unregisterCapability" => {
                    let register = method == "client/registerCapability";
                    let params = &message["params"];
                    let batch = if register {
                        &params["registrations"]
                    } else {
                        // The misspelling is part of the LSP wire format.
                        params
                            .get("unregisterations")
                            .unwrap_or(&params["unregistrations"])
                    };
                    let Some(enabled) = self.formatters.apply(batch, register) else {
                        return self.respond_error(
                            &message["id"],
                            -32602,
                            "Unsupported capability registration",
                        );
                    };
                    if let Some(providers) = self.standard_providers.as_mut()
                        && enabled != providers.formatting
                    {
                        providers.formatting = enabled;
                        for (&document, tracked) in &self.documents {
                            notify(Notice::EditorProviders {
                                session: self.id,
                                document,
                                providers: if tracked.view.is_some() {
                                    projection::capabilities(providers)
                                } else {
                                    providers.clone()
                                },
                            });
                        }
                    }
                    self.respond(&message, Value::Null)?;
                }
                "workspace/workspaceFolders" => {
                    self.respond(&message, self.workspace_folders.clone())?
                }
                "workspace/inlayHint/refresh" => {
                    self.refresh_inlays(notify);
                    self.respond(&message, Value::Null)?;
                }
                "workspace/semanticTokens/refresh" => {
                    if let Some(providers) = self.standard_providers.as_mut()
                        && providers.semantic_tokens.is_some()
                    {
                        providers.semantic_generation += 1;
                        for &document in self.documents.keys() {
                            notify(Notice::EditorProviders {
                                session: self.id,
                                document,
                                providers: providers.clone(),
                            });
                        }
                    }
                    self.respond(&message, Value::Null)?;
                }
                "workspace/diagnostic/refresh" => {
                    for document in self.documents.values_mut() {
                        document.due = Some(Instant::now() + DEBOUNCE);
                    }
                    self.respond(&message, Value::Null)?;
                }
                "textDocument/publishDiagnostics" => {
                    if !self.pull_diagnostics {
                        let params = serde_json::from_value::<lsp_types::PublishDiagnosticsParams>(
                            message["params"].clone(),
                        )?;
                        let key = document_key(params.uri.as_str());
                        if let Some((&id, document)) =
                            self.documents.iter().find(|(_, doc)| doc.uri == key)
                            && document.pending.is_none()
                            && params.version.is_none_or(|v| v == document.revision)
                        {
                            send_diagnostics(
                                notify,
                                self.id,
                                id,
                                document,
                                document.revision,
                                params.diagnostics,
                            );
                        }
                    }
                }
                _ if !message["id"].is_null() => self.respond_error(
                    &message["id"],
                    -32601,
                    crate::tr!(
                        "responses-handle-message-dotdir-does-not-support",
                        method = method.to_string()
                    ),
                )?,
                _ => {}
            }
            return Ok(());
        }
        if let Some(request) = message["id"].as_u64()
            && let Some(entry) = self.requests.take(request)
        {
            let result = response_result(message);
            match entry.pending {
                Pending::PrepareRename(reply, baseline) => {
                    match result.and_then(|value| {
                        let value = match baseline {
                            Some(_) if value.is_null() || value == json!({}) => json!([]),
                            Some(base) => base.edits(value)?,
                            None => value,
                        };
                        Ok(serde_json::from_value::<
                            Vec<extension_adapter::WorkspaceTextEdit>,
                        >(value)?)
                    }) {
                        Ok(files) if !files.is_empty() => {
                            let _ = reply.ready.send(MovePreparation::Edits(PreparedRename {
                                root: reply.root,
                                files,
                            }));
                        }
                        Ok(_) => {}
                        Err(error) => self.log.error(&crate::tr!(
                            "responses-handle-message-could-not-prepare-import-updates",
                            error = format!("{error:#}")
                        )),
                    }
                }
                Pending::FileRename => {
                    if let Err(error) = result {
                        self.log.error(&format!("Import update failed: {error:#}"));
                    }
                }
                Pending::Query {
                    reply,
                    native,
                    projection,
                    ..
                } => {
                    let result = if let Some((id, method, epoch)) = projection {
                        result.and_then(|value| self.project_reply(id, &method, epoch, value))
                    } else {
                        result
                    };
                    let result = if let Some(adapter) = native {
                        result.and_then(|value| adapter.convert(value))
                    } else {
                        result
                    };
                    let _ = reply.try_send(result);
                }
                Pending::Diagnostic {
                    document: id,
                    revision,
                } => {
                    if let Some(document) = self.documents.get_mut(&id) {
                        document.diagnostic = None;
                        if document.pending.is_none()
                            && document.revision == revision
                            && let Ok(report) = result
                            && let Some(items) = report.get("items").cloned()
                            && let Ok(items) = serde_json::from_value::<Vec<Diagnostic>>(items)
                        {
                            send_diagnostics(notify, self.id, id, document, revision, items);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
