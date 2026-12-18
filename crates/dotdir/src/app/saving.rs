use super::*;

impl DotDir {
    pub fn reconcile_after_history(&self, id: u64, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get(&id) else {
            return;
        };
        let before = document.version;
        let view = cx.weak_entity();
        // This listener runs during action capture. Queue behind the change events
        // emitted by the editor during the subsequent action dispatch.
        cx.defer(move |cx| {
            cx.defer(move |cx| {
                let _ = view.update(cx, |this, cx| {
                    if let Some(document) = this.documents.get_mut(&id)
                        && document.version != before
                        && document.reconcile_saved_text(cx)
                    {
                        document.publish_text(cx);
                        cx.notify();
                    }
                });
            });
        });
    }

    pub fn resolve_external_change(
        &mut self,
        choice: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal::ExternalChange {
            id,
            target,
            observed,
        }) = self.modal.take()
        else {
            return;
        };
        match choice {
            // The initial save already applied its participants before finding the conflict.
            0 => self.write_document(id, target, observed, window, cx),
            1 => {
                let suggested = target.local().map(Path::to_owned).unwrap_or_else(|| {
                    self.cwd(self.active)
                        .join(target.file_name().unwrap_or_default())
                });
                self.prompt(
                    PromptKind::SaveAs(id),
                    tr_static!("saving-resolve-external-change-save-as"),
                    tr_static!("saving-resolve-external-change-destination-filename").into(),
                    suggested.display().to_string(),
                    window,
                    cx,
                );
            }
            2 if observed.is_some() && target.local().is_some() => {
                if let (Some(path), Some(buffer)) = (target.local(), self.buffer_input(id, cx)) {
                    self.open_comparison(
                        [
                            compare_files::Input::Disk(path.to_owned(), self.documents[&id].codec),
                            buffer,
                        ],
                        window,
                        cx,
                    );
                }
            }
            _ => self.focus_pane(self.active, window, cx),
        }
        cx.notify();
    }

    pub fn save(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .documents
            .get(&id)
            .is_some_and(|doc| doc.untitled.is_some())
        {
            self.choose_document_destination(id, None, window, cx);
            return;
        }
        if let Some(doc) = self.documents.get(&id) {
            self.save_to(
                id,
                doc.path.clone(),
                doc.settings_draft_root.is_none().then_some(doc.saved()),
                window,
                cx,
            );
        }
    }

    pub(super) fn write_document(
        &mut self,
        id: u64,
        path: Location,
        expected: Option<ContentHash>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings_file = self.is_settings_file(&path);
        let history = (self.settings.local_history && !settings_file).then(|| {
            (
                crate::local_history::Store::new(&self.settings_path),
                self.settings.local_history_exclude.clone(),
            )
        });
        if let Some(d) = self.documents.get_mut(&id) {
            if d.readonly || d.saving() {
                return;
            }
            if d.untitled.is_none() && !d.path.editable() && (d.remote_edit.is_none() || !d.dirty())
            {
                return;
            }
            let snapshot = d.input.read(cx).text().clone();
            let codec = d.codec;
            if !d.claim_save() {
                return;
            }
            let ticket = d.save.ticket().expect("claimed document save");
            let version = d.version;
            self.saving_file = Some(path.display());
            let draft_root = d.settings_draft_root.clone().filter(|_| path == d.path);
            let remote_edit = d.remote_edit.clone();
            let filesystems = self.filesystems.clone();
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let _awake = crate::power::file_operation();
                let mut warning = None;
                let result = (|| -> anyhow::Result<_> {
                    let text = snapshot.to_string();
                    if settings_file {
                        serde_json::from_str::<Settings>(&text).context("Invalid settings.json")?;
                    }
                    let bytes = codec.encode(&text)?;
                    let hash = ContentHash::new(&bytes);
                    let remote = match &path {
                        Location::Local(local) => (|| {
                            if let Some(root) = draft_root {
                                let path = crate::project_settings::checked_path(&root)?;
                                std::fs::create_dir_all(path.parent().unwrap())?;
                            }
                            if let Some((store, excludes)) = history {
                                warning =
                                    store.save(local, expected, &bytes, &text, codec, &excludes)?;
                            } else {
                                crate::operations::save_bytes(local, expected, &bytes)?;
                            }
                            Ok(None)
                        })(),
                        Location::Archive { .. } => expected
                            .context("Missing archive entry version")
                            .and_then(|expected| {
                                path.save_archive_member(expected, &text, &filesystems)
                            })
                            .map(|()| None),
                        Location::Provider(provider) => remote_edit
                            .context("Missing the original remote ETag")
                            .and_then(|document| {
                                filesystems.save_remote_document(
                                    provider,
                                    document,
                                    text.as_bytes().to_vec(),
                                    &CancelToken::new(),
                                )
                            })
                            .map(Some),
                    }?;
                    Ok((hash, remote))
                })();
                let _ = tx.send(Message::Saved {
                    id,
                    ticket,
                    target: path,
                    version,
                    result,
                });
                if let Some(error) = warning {
                    let _ = tx.send(Message::HistoryWarning(error));
                }
            });
            self.focus_modal(window, cx);
            cx.notify();
        }
    }
}
