use super::*;
use gpui_kit::component::input::Rope;

#[derive(Clone, Copy)]
enum Participant {
    Commands(u64),
    Language(usize),
    Formatter,
    Write,
}

fn prepare_batches(
    source: &Rope,
    groups: extension_adapter::SaveEdits,
) -> anyhow::Result<Vec<extension_adapter::EditBatch>> {
    let mut source = source.clone();
    let mut batches = Vec::new();
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        let batch = extension_adapter::EditBatch::prepare(
            &source,
            group.into_iter().map(Into::into).collect(),
        )
        .context("Invalid edits from onWillSaveTextDocument")?;
        source.remove(batch.range.clone());
        source.insert(batch.range.start, &batch.text);
        batches.push(batch);
    }
    Ok(batches)
}

impl DotDir {
    pub(super) fn save_to(
        &mut self,
        id: u64,
        path: Location,
        expected: Option<ContentHash>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        if doc.readonly
            || self.saving_file.is_some()
            || self.documents.values().any(|doc| doc.saving())
            || (doc.untitled.is_none()
                && !doc.path.editable()
                && (doc.remote_edit.is_none() || !doc.dirty()))
        {
            return;
        }
        if !self.documents.get_mut(&id).unwrap().claim_save() {
            return;
        }
        self.run_save_participant(id, path, expected, Participant::Commands(0), window, cx);
    }

    fn run_save_participant(
        &mut self,
        id: u64,
        path: Location,
        expected: Option<ContentHash>,
        mut participant: Participant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doc = &self.documents[&id];
        let input = doc.input.clone();
        let text = input.read(cx).text().clone();
        let sessions = doc
            .services
            .buffers
            .iter()
            .map(|b| b.session())
            .collect::<Vec<_>>();
        let command_root = self.vscode_host.workspace().map(Path::to_owned);
        let trusted = doc.restricted_folder.is_none();
        let (request, next, timeout) = loop {
            match participant {
                Participant::Commands(after) => {
                    participant = Participant::Language(0);
                    if let Some(local) = doc.path.local()
                        && let Some(process) = self.vscode_host.next_save_host(after)
                        && command_root
                            .as_deref()
                            .is_some_and(|root| local.starts_with(root))
                        && self.vscode_host.trusted == (trusted && self.settings.trusts(local))
                    {
                        let editor = input.read(cx);
                        let snapshot = extension_adapter::editor_snapshot(
                            local,
                            doc.version,
                            &text,
                            editor.selected_range(),
                            editor.is_selection_reversed(),
                        );
                        participant = Participant::Commands(process);
                        let receiver = self.vscode_host.will_save(snapshot, doc.dirty());
                        let source = text.clone();
                        let request = cx.spawn(async move |_, _| {
                            prepare_batches(
                                &source,
                                receiver?
                                    .recv()
                                    .await
                                    .context("Command host workspace changed")?,
                            )
                        });
                        break (request, participant, Duration::from_secs(2));
                    }
                }
                Participant::Language(index) => {
                    let Some(buffer) = doc.services.buffers.get(index) else {
                        participant = Participant::Formatter;
                        continue;
                    };
                    participant = Participant::Language(index + 1);
                    if buffer.providers.borrow().will_save {
                        buffer.change(text.clone());
                        let request = buffer.query(&text, "dotdir/willSave",
                            json!({"textDocument":{"uri":buffer.uri(),"version":buffer.revision()}}), cx);
                        let source = text.clone();
                        let request = cx.spawn(async move |_, _| {
                            prepare_batches(&source, serde_json::from_value(request.await?)?)
                        });
                        break (request, participant, Duration::from_secs(2));
                    }
                }
                Participant::Formatter => {
                    participant = Participant::Write;
                    if let Some(buffer) = self.formatter(doc, false)
                        && self.config_catalog.runtime_value(
                            "editor.formatOnSave",
                            &self.settings.vscode,
                            Some(buffer.workspace_root()),
                            Some(&buffer.language),
                            trusted,
                        ) == Some(json!(true))
                    {
                        let format = buffer.formatting(&text, None, cx);
                        let request =
                            cx.spawn(async move |_, _| Ok(format.await?.into_iter().collect()));
                        break (request, participant, Duration::from_secs(5));
                    }
                }
                Participant::Write => {
                    self.documents.get_mut(&id).unwrap().release_save();
                    self.write_document(id, path, expected, window, cx);
                    return;
                }
            }
        };
        let ticket = doc.save.ticket().expect("claimed save participants");
        let revision = input.read(cx).document_revision();
        let process = self.vscode_host.process_id();
        let timer = cx.background_executor().timer(timeout);
        cx.notify();
        let restricted = doc.restricted_folder.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = futures_lite::future::or(request, async {
                timer.await;
                anyhow::bail!("Save participant timed out")
            }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(doc) = this.documents.pending_save(id, ticket) else { return };
                let same_session=doc.services.buffers.iter().map(|b|b.session()).eq(sessions);
                let command_host_changed=matches!(next,Participant::Commands(_))
                    && (this.vscode_host.workspace() != command_root.as_deref()
                        || !process.is_some_and(|p|this.vscode_host.is_current(p)));
                if doc.peer_changed(cx) || input.read(cx).document_revision() != revision || !same_session
                    || doc.restricted_folder != restricted || command_host_changed
                {
                    doc.cancel_save();
                    doc.receive_text(window, cx);
                    this.finish_extension_save(id, false, cx);
                    this.release_unused_documents(cx);
                    this.status = tr_static!("save-participants-run-save-participant-document-or-workspace-changed-during-save").into();
                    cx.notify();
                    return;
                }
                match result {
                    Ok(batches) => {
                        for batch in batches {
                            input.update(cx, |editor, cx| batch.apply(editor, window, cx));
                        }
                    }
                    Err(error) => this.extension_logs.source("dotdir", tr_static!("save-participants-run-save-participant-save-participants")).error(&format!("{error:#}")),
                }
                this.run_save_participant(id, path, expected, next, window, cx);
            });
        }).detach();
    }
}
