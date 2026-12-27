use super::*;

impl Server {
    pub(super) fn handle_event(&mut self, event: Event, notify: &Notify) -> Result<()> {
        match event {
            Event::PerformCodeAction(document, action) => {
                notify(Notice::PerformCodeAction {
                    session: self.id,
                    document,
                    action,
                });
            }
            Event::GuestConfiguration(service, stop) => {
                let input = service.configuration_input();
                if self.guest_input.as_ref() != Some(&input) {
                    let values = crate::native_package::component::configuration(&service, &stop)?;
                    self.guest_input = Some(input);
                    self.handle_event(Event::StandardConfiguration(values), notify)?;
                }
            }
            Event::StandardConfiguration(values) => {
                if self.configuration != values {
                    self.configuration = values;
                    self.notify(
                        "workspace/didChangeConfiguration",
                        json!({"settings":self.configuration}),
                    )?;
                    self.refresh_inlays(notify);
                }
            }
            Event::UserConfiguration(values) => {
                self.notify("dotdir/userConfigurationChanged", values)?
            }
            Event::WorkspaceConfiguration(values) => {
                if self.standard_providers.is_none() {
                    self.notify("dotdir/configurationChanged", values)?;
                }
            }
            Event::RestorePanel(params) => self.notify("dotdir/restorePanel", params)?,
            Event::UriCallback(params) => self.notify("dotdir/uriCallback", params)?,
            Event::Activate => self.notify("dotdir/activate", Value::Null)?,
            Event::VirtualChanged(path) => {
                if self.standard_providers.is_some() {
                    self.notify(
                        "workspace/didChangeWatchedFiles",
                        json!({"changes":[{"uri":file_uri(&path),"type":2}]}),
                    )?;
                } else {
                    self.notify("dotdir/archiveChanged", json!({"uri": file_uri(&path)}))?;
                }
            }
            Event::Open {
                provider,
                id,
                uri,
                language,
                text,
            } => {
                let view = if let Some(provider) = provider {
                    self.projection_epoch += 1;
                    Some(projection::View::new(
                        provider,
                        uri.clone(),
                        &text,
                        self.settings_root.as_deref(),
                    )?)
                } else {
                    None
                };
                let uri = if view.is_some() {
                    format!("{uri}.tsx")
                } else {
                    uri
                };
                let wire = view.as_ref().map_or(&text, |v| &v.text);
                let projected = view.is_some();
                let language = if projected {
                    "typescriptreact"
                } else {
                    &language
                };
                if self.dependencies.remove(&uri).is_some()
                    && let Some(params) = self.sync.close(&uri)
                {
                    self.notify("textDocument/didClose", params)?;
                }
                // A server tracks documents by URI. Retire any older buffer
                // before opening its replacement, even if the editor still
                // holds references to the older buffer.
                if let Some(old) = self
                    .documents
                    .iter()
                    .find_map(|(&id, document)| (document.uri == uri).then_some(id))
                {
                    self.close_document(old)?;
                }
                if let Some(params) = self.sync.open(&uri, language, &wire.to_string()) {
                    self.notify("textDocument/didOpen", params)?;
                }
                self.documents.insert(
                    id,
                    TrackedDocument {
                        view,
                        uri,
                        text,
                        revision: 1,
                        pending: None,
                        due: Some(Instant::now()),
                        diagnostic: None,
                        ready_deadline: self
                            .standard_providers
                            .is_none()
                            .then(|| Instant::now() + ACTIVATION_TIMEOUT),
                    },
                );
                if let Some(providers) = &self.standard_providers {
                    notify(Notice::EditorProviders {
                        session: self.id,
                        document: id,
                        providers: if projected {
                            projection::capabilities(providers)
                        } else {
                            providers.clone()
                        },
                    });
                    notify(Notice::Ready {
                        session: self.id,
                        document: id,
                    });
                }
            }
            Event::Change {
                id,
                revision,
                text,
                history,
            } => {
                // Keep history operations separate from adjacent debounced typing.
                let history = history.filter(|_| self.standard_providers.is_none());
                if history.is_some() {
                    self.flush_document(id)?;
                }
                if let Some(document) = self.documents.get_mut(&id) {
                    if document.view.is_some() {
                        self.projection_epoch += 1;
                    }
                    document.pending = Some((revision, text));
                    document.due = Some(Instant::now() + DEBOUNCE);
                    if let Some(request) = document.diagnostic.take() {
                        self.requests.take(request);
                        self.notify("$/cancelRequest", json!({"id": request}))?;
                    }
                }
                if history.is_some() {
                    self.flush_history(id, history)?;
                }
            }
            Event::Flush(id) => self.flush_document(id)?,
            Event::Save(id) => {
                self.flush_document(id)?;
                if let Some(document) = self.documents.get_mut(&id) {
                    let uri = document.uri.clone();
                    document.due = Some(Instant::now());
                    if let Some(params) = self.sync.save(&uri, &document.text.to_string()) {
                        self.notify("textDocument/didSave", params)?;
                    }
                }
            }
            Event::Close(id) => {
                self.close_document(id)?;
            }
            Event::Committed(kind, uri) => {
                self.flush_pending_documents()?;
                let method = match kind {
                    FileChange::Create => "dotdir/didCreate",
                    FileChange::Delete => "dotdir/didDelete",
                };
                let id = self.request(method, json!({"files":[uri]}))?;
                self.requests
                    .insert(id, Instant::now() + REQUEST_TIMEOUT, Pending::FileRename);
            }
            Event::PrepareRename {
                method,
                files,
                reply,
            } => {
                self.flush_pending_documents()?;
                let baseline = self
                    .standard_providers
                    .is_some()
                    .then(|| native_edits::Baseline::capture(&self.documents));
                let method = if baseline.is_some() {
                    "workspace/willRenameFiles"
                } else {
                    method
                };
                let id = self.request(method, json!({"files":files}))?;
                self.requests.insert(
                    id,
                    Instant::now() + REQUEST_TIMEOUT,
                    Pending::PrepareRename(reply, baseline),
                );
            }
            Event::BatchRenamed(files) => {
                self.flush_pending_documents()?;
                let id = self.request("dotdir/didRenameFiles", json!({"files":files}))?;
                self.requests
                    .insert(id, Instant::now() + REQUEST_TIMEOUT, Pending::FileRename);
            }
            Event::FilesRenamed {
                old_uri,
                new_uri,
                changed,
            } => {
                self.flush_pending_documents()?;
                if self.standard_providers.is_some() {
                    // Closed importers are edited on disk and have no didChange.
                    // Invalidate them too so a subsequent move sees the new imports.
                    let mut changes = vec![
                        json!({"uri":old_uri,"type":3}),
                        json!({"uri":new_uri,"type":1}),
                    ];
                    changes.extend(
                        changed
                            .iter()
                            .filter(|uri| **uri != new_uri && **uri != old_uri)
                            .map(|uri| json!({"uri":uri,"type":2})),
                    );
                    self.notify(
                        "workspace/didChangeWatchedFiles",
                        json!({"changes":changes}),
                    )?;
                    return Ok(());
                }
                let id = self.request(
                    "dotdir/didRenameFiles",
                    json!({"files":[{"oldUri":old_uri,"newUri":new_uri}]}),
                )?;
                self.requests
                    .insert(id, Instant::now() + REQUEST_TIMEOUT, Pending::FileRename);
            }
            Event::Query {
                id,
                method,
                params,
                reply,
            } => {
                if !reply.is_closed() && self.documents.contains_key(&id) {
                    if self.documents[&id].view.is_some()
                        || matches!(
                            method.as_str(),
                            "textDocument/references"
                                | "textDocument/prepareRename"
                                | "textDocument/codeAction"
                                | "dotdir/performCodeAction"
                                | "dotdir/executeCommand"
                                | "dotdir/workspaceSymbols"
                                | "dotdir/renameSymbol"
                                | "textDocument/implementation"
                                | "textDocument/declaration"
                                | "textDocument/typeDefinition"
                        )
                    {
                        self.flush_pending_documents()?;
                    } else {
                        self.flush_document(id)?;
                    }
                    if self.documents[&id].view.is_some() {
                        self.sync_dependencies()?;
                    }
                    let mut params = params;
                    if method == "textDocument/definition"
                        && let Some(location) = self.documents[&id].import_definition(&params)
                    {
                        let _ = reply.try_send(Ok(location));
                        return Ok(());
                    }
                    let projection = self.documents[&id]
                        .view
                        .as_ref()
                        .map(|_| (id, method.clone(), self.projection_epoch));
                    if self.documents[&id]
                        .project_request(&method, &mut params)
                        .is_none()
                    {
                        let _ = reply.try_send(Ok(Value::Null));
                        return Ok(());
                    }
                    let (method, native) =
                        match (self.standard_providers.is_some(), method.as_str()) {
                            (true, "textDocument/prepareRename") => {
                                if !self.prepare_rename {
                                    let _ = reply.try_send(Ok(Value::Null));
                                    return Ok(());
                                }
                                (
                                    "textDocument/prepareRename",
                                    Some(native_edits::Response::Prepare(
                                        self.documents[&id].text.clone(),
                                    )),
                                )
                            }
                            (true, "textDocument/codeAction") => (
                                "textDocument/codeAction",
                                Some(native_edits::Response::Actions(
                                    native_edits::Baseline::capture(&self.documents),
                                )),
                            ),
                            (true, "dotdir/renameSymbol") => (
                                "textDocument/rename",
                                Some(native_edits::Response::Rename(
                                    native_edits::Baseline::capture(&self.documents),
                                )),
                            ),
                            _ => (method.as_str(), None),
                        };
                    let request = self.request(method, params)?;
                    self.requests.insert(
                        request,
                        Instant::now() + REQUEST_TIMEOUT,
                        Pending::Query {
                            document: id,
                            projection,
                            reply,
                            native,
                            command_document: matches!(
                                method,
                                "dotdir/executeCommand" | "dotdir/performCodeAction"
                            )
                            .then_some(id),
                        },
                    );
                }
            }
            Event::Message(message) => self.handle_message(message, notify)?,
            Event::Disconnected(error) => bail!("{error}"),
            Event::Stop => {}
        }
        Ok(())
    }
}
