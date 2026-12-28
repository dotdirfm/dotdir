use super::*;

impl DotDir {
    pub fn accept_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.error_messages.is_empty() {
            self.dismiss(window, cx);
            return;
        }
        if let Some(Modal::ExtensionPrompt(form)) = &mut self.modal {
            form.accept(cx);
            return;
        }
        if matches!(self.modal, Some(Modal::RemoteConnections { .. })) {
            self.save_remote_connection(window, cx);
            return;
        }
        if matches!(self.modal, Some(Modal::SshPrompt { .. })) {
            if let Some(Modal::SshPrompt {
                request,
                input,
                remember,
            }) = self.modal.take()
            {
                let answer = read_password(input.read(cx));
                input.update(cx, |input, cx| input.set_value("", window, cx));
                let _ = request.reply.send((answer.to_vec().into(), remember));
                self.focus_pane(self.active, window, cx);
                cx.notify();
            }
            return;
        }
        if matches!(self.modal, Some(Modal::ArchivePassword { .. })) {
            if let Some(Modal::ArchivePassword { request, input }) = self.modal.take() {
                let password = read_password(input.read(cx));
                input.update(cx, |input, cx| input.set_value("", window, cx));
                let _ = request.reply.send(password);
                self.focus_pane(self.active, window, cx);
                cx.notify();
            }
            return;
        }
        let value = self.dialog_input.read(cx).value().to_string();
        if matches!(self.modal, Some(Modal::CreateArchive(_))) {
            self.accept_create_archive(&value, window, cx);
            return;
        }
        if matches!(self.modal, Some(Modal::NodeRuntime)) {
            self.list_node_versions(cx);
            return;
        }
        if let Some(Modal::QuickPick { request, action }) = &self.modal {
            if let Some(&index) = action.matches(request, &value).get(self.palette_cursor) {
                self.accept_quick_pick(index, window, cx);
            }
            return;
        }
        if matches!(self.modal, Some(Modal::Toolbar(_))) {
            self.apply_toolbar(window, cx);
            return;
        }
        if matches!(self.modal, Some(Modal::Palette)) {
            let commands = self.filtered_commands(window, cx);
            if let Some((id, _, _)) = commands.get(self.palette_cursor).cloned() {
                self.run_palette_command(&id, window, cx);
            }
            return;
        }
        if matches!(self.modal, Some(Modal::FileGroup(_))) {
            self.apply_group(window, cx);
            return;
        }
        if matches!(self.modal, Some(Modal::Search)) {
            self.begin_search(window, cx);
            return;
        }
        if matches!(self.modal, Some(Modal::ExternalChange { .. })) {
            self.resolve_external_change(self.palette_cursor, window, cx);
            return;
        }
        if matches!(self.modal, Some(Modal::Conflict { .. })) {
            let choice = match self.palette_cursor {
                0 => ConflictResolution::Overwrite,
                1 => ConflictResolution::Skip,
                2 => ConflictResolution::OverwriteAll,
                3 => ConflictResolution::SkipAll,
                _ => ConflictResolution::Cancel,
            };
            if let Some(Modal::Conflict { reply, .. }) = self.modal.take() {
                let _ = reply.send(choice);
            }
            self.focus_pane(self.active, window, cx);
            return;
        }
        #[cfg(windows)]
        if matches!(self.modal, Some(Modal::DeleteLocked { confirm: None, .. })) {
            if let Some(Modal::DeleteLocked { reply, .. }) = self.modal.take() {
                let _ = reply.send(crate::delete_lock::Resolution::Retry);
            }
            self.focus_pane(self.active, window, cx);
            return;
        }
        if !matches!(self.modal, Some(Modal::Prompt { .. })) {
            return;
        }
        let Some(Modal::Prompt {
            source_watch,
            kind,
            title,
            description,
        }) = self.modal.take()
        else {
            return;
        };
        let revisions = source_watch
            .as_ref()
            .map(|(r, _)| r.clone())
            .unwrap_or_default();
        let result = (|| -> anyhow::Result<()> {
            match kind.clone() {
                PromptKind::EditCell(choice, input) => {
                    self.update_cell(choice, input.read(cx).value().to_string(), window, cx)?;
                }
                PromptKind::RenameSymbol {
                    id,
                    session,
                    revision,
                    offset,
                } => {
                    anyhow::ensure!(!value.trim().is_empty(), "Enter a symbol name");
                    let doc = self.documents.get(&id).context("Editor closed")?;
                    let buffer = doc
                        .services
                        .session(session)
                        .context("Language server disconnected")?;
                    buffer.change(doc.input.read(cx).text().clone());
                    anyhow::ensure!(
                        buffer.session() == session && buffer.revision() == revision,
                        "Document changed. Start Rename Symbol again."
                    );
                    self.request_symbol(
                        id,
                        offset,
                        "dotdir/renameSymbol",
                        Some(&value),
                        Some(session),
                        window,
                        cx,
                    );
                }
                PromptKind::SaveAs(id) => {
                    anyhow::ensure!(!value.trim().is_empty(), "Enter a destination filename");
                    let document = self.documents.get(&id).context("The editor was closed")?;
                    let base = document
                        .path
                        .host_path()
                        .and_then(Path::parent)
                        .map(Path::to_owned)
                        .unwrap_or_else(|| self.cwd(self.active));
                    let path = base.join(value.trim());
                    let path = if path.exists() {
                        path.canonicalize()?
                    } else {
                        path.parent()
                            .context("Missing destination folder")?
                            .canonicalize()?
                            .join(path.file_name().context("Enter a filename")?)
                    };
                    let target = Location::Local(path);
                    anyhow::ensure!(
                        !self
                            .documents
                            .values()
                            .any(|d| d.id != id && d.path == target),
                        "The destination is already open in this window"
                    );
                    self.write_document(id, target, None, window, cx);
                }
                PromptKind::SaveCollection => self.name_collection(value.trim(), cx)?,
                PromptKind::ForgetCollection(id, name) => {
                    use dotdir_temporary_panel::collections::Collections;
                    self.workspace
                        .panel_db(|db| db.delete_collection(id, &name, &value))?;
                    self.sync_collection(id, None, cx);
                }
                PromptKind::IconTheme => {
                    self.choose_icon_theme(self.resolve_path(value.trim()), window, cx)?;
                }
                PromptKind::ColorTheme => {
                    anyhow::ensure!(
                        !value.trim().is_empty(),
                        "Enter a theme file or extension folder"
                    );
                    self.choose_color_theme(self.resolve_path(value.trim()), window, cx)?;
                }
                PromptKind::ArchiveCache => {
                    let minutes = value
                        .trim()
                        .parse::<u64>()
                        .map_err(|_| anyhow::anyhow!("Enter a whole number of minutes, or 0"))?;
                    self.update_shared_settings(
                        |settings| settings.archive_password_cache_minutes = minutes,
                        cx,
                    )?;
                }
                PromptKind::SshForward(profile) => {
                    let ports = dotdir_remote::forward::Ports::parse(&value)
                        .context(tr_static!("ssh-forward-invalid"))?;
                    anyhow::ensure!(
                        self.settings.remote_connections.contains(&profile),
                        tr_static!("ssh-select")
                    );
                    self.ssh_forward =
                        Some(dotdir_remote::forward::Forward::start(profile, ports)?);
                }
                PromptKind::RemoteArchiveCache => {
                    let megabytes = value
                        .trim()
                        .parse::<u64>()
                        .map_err(|_| anyhow::anyhow!("Enter a whole number of megabytes, or 0"))?;
                    self.update_shared_settings(
                        |settings| settings.remote_archive_cache_mb = megabytes.min(512),
                        cx,
                    )?;
                }
                PromptKind::SaveAlias(path) => self.save_alias(value.trim(), path, cx)?,
                PromptKind::ZedSource => self.preview_zed(value.trim().to_owned(), window, cx),
                PromptKind::ZedPreview(preview) => {
                    if preview.supported {
                        self.import_zed(preview, cx);
                    }
                }
                PromptKind::Location => {
                    let location = self.resolve_directory(&value, true)?;
                    self.navigate(self.active, location, window, cx);
                }
                PromptKind::Mkdir(directory) | PromptKind::NewFile(directory) => {
                    let name = value.trim();
                    anyhow::ensure!(!name.is_empty(), "Enter a file or folder path");
                    let folder = matches!(kind, PromptKind::Mkdir(_));
                    let names = if folder && self.mkdir_multiple {
                        parse_copy_destinations(name)?
                    } else {
                        vec![name.to_owned()]
                    };
                    let mut targets = Vec::new();
                    for name in &names {
                        let expanded = crate::path_input::expand_variables(name);
                        let name = expanded.as_ref();
                        anyhow::ensure!(!name.is_empty(), "Enter a file or folder path");
                        let target = if let Some(target) = self.alias_target(name, false)? {
                            target
                        } else {
                            match &directory {
                                Location::Archive { archive, member } => archive
                                    .location(member.join(crate::archive_ops::entry_path(name)?)),
                                Location::Provider(base) => {
                                    let mut path = base.clone();
                                    for part in std::path::Path::new(name).components() {
                                        let std::path::Component::Normal(part) = part else {
                                            anyhow::bail!(
                                                "Enter a relative path inside this folder"
                                            )
                                        };
                                        path = path.checked_child(
                                            part.to_str().context("Invalid path component")?,
                                        )?;
                                    }
                                    Location::Provider(path)
                                }
                                Location::Local(_) => self.resolve_path(name).into(),
                            }
                        };
                        if !targets.contains(&target) {
                            targets.push(target);
                        }
                    }
                    let id = self.id();
                    self.operation.start(|| {
                        Operation::create_entry(
                            id,
                            directory,
                            targets,
                            folder,
                            self.filesystems.clone(),
                        )
                    })?;
                }
                PromptKind::Rename(source) => {
                    if !valid_name(&value) {
                        anyhow::bail!("Enter one valid file name");
                    }
                    let id = self.id();
                    self.operation.start(|| {
                        Operation::rename(id, revisions, source, value.clone())
                            .with_import_updates(self.update_imports)
                    })?;
                }
                PromptKind::Transfer { kind, sources, .. } => {
                    anyhow::ensure!(
                        self.operation.active().is_none(),
                        "Wait for the current operation to finish"
                    );
                    if value.trim().is_empty() {
                        anyhow::bail!("Enter a destination path");
                    }
                    let local_copy = matches!(kind, OperationKind::Copy)
                        && sources.iter().all(|source| source.local().is_some());
                    let input = self
                        .path_input
                        .as_ref()
                        .context("Missing destination input")?;
                    if input.mode == PathMode::File
                        && sources.first().is_some_and(|s| s.label() == value)
                    {
                        anyhow::ensure!(
                            matches!(kind, OperationKind::Move),
                            "Choose a different filename or destination for the copy"
                        );
                        self.path_input = None;
                        return Ok(());
                    }
                    let key = input.history_key;
                    let values = if self.copy_multiple {
                        parse_copy_destinations(&value)?
                    } else if input.mode == PathMode::File {
                        vec![value.clone()]
                    } else {
                        vec![value.trim().to_owned()]
                    };
                    let values: Vec<_> = values
                        .iter()
                        .map(|v| crate::path_input::expand_variables(v))
                        .collect();
                    anyhow::ensure!(
                        values.iter().all(|v| !v.is_empty()),
                        "Enter a destination path"
                    );
                    let filename = sources.len() == 1
                        && !self.copy_multiple
                        && !values[0].ends_with(std::path::is_separator);
                    let destinations = values
                        .iter()
                        .map(|v| match self.alias_target(v, false)? {
                            Some(path) => Ok(path),
                            None => input.resolve(v),
                        })
                        .collect::<anyhow::Result<Vec<_>>>()?;
                    let virtual_destination = destinations
                        .first()
                        .filter(|path| path.local().is_none())
                        .cloned();
                    anyhow::ensure!(
                        !self.copy_multiple || destinations.iter().all(|d| d.local().is_some()),
                        "Multiple destinations require local folders"
                    );
                    if let Some(Location::Provider(path)) = &virtual_destination {
                        anyhow::ensure!(sources.iter().all(|source| source.local().is_some() || matches!(source, Location::Provider(path) if self.filesystems.can_change_remote(path))), "Choose local files or entries inside a remote connection");
                        anyhow::ensure!(
                            self.filesystems.can_upload_to(path),
                            "Choose a remote connection or folder"
                        );
                    }
                    let mut options = if matches!(kind, OperationKind::Move) {
                        self.move_options.clone()
                    } else {
                        self.copy_options.clone()
                    };
                    if local_copy && virtual_destination.is_none() {
                        if self.copy_use_filter {
                            let pattern = self.copy_filter.read(cx).value();
                            anyhow::ensure!(
                                !pattern.trim().is_empty(),
                                "Enter a file filter pattern"
                            );
                            copy::validate_copy_filter(pattern.trim())?;
                            options.filter = Some(pattern.trim().to_owned());
                        }
                    }
                    let target_folder = !filename
                        || destinations.first().is_some_and(|target| {
                            input.listing.as_ref().is_some_and(|(_, _, entries)| {
                                let path = target.input_path();
                                entries
                                    .iter()
                                    .any(|entry| entry.folder && entry.value == path)
                            }) || (0..2).filter_map(|pane| self.directory(pane)).any(|dir| {
                                dir.path.input_path() == target.input_path()
                                    || dir.entries.iter().any(|entry| {
                                        entry.directory
                                            && (entry.path == *target
                                                || sources.first() == Some(&entry.path))
                                    })
                            })
                        });
                    let id = self.id();
                    if self.copy_multiple {
                        anyhow::ensure!(local_copy, "Multiple destinations require a local copy");
                        let local_destinations = destinations
                            .iter()
                            .map(|d| d.local().unwrap().to_owned())
                            .collect();
                        let sources = sources
                            .into_iter()
                            .map(|s| s.local().unwrap().to_owned())
                            .collect();
                        self.operation.start(|| {
                            Operation::copy(id, revisions, sources, local_destinations, options)
                        })?;
                    } else {
                        let destination = destinations[0].clone();
                        if !self.transfer_supports_policy(
                            kind,
                            &sources,
                            Some(&destination),
                            options.conflict_policy,
                        ) {
                            options.conflict_policy = ConflictPolicy::Ask;
                        }
                        self.operation.start(|| {
                            Operation::transfer(
                                id,
                                revisions,
                                kind,
                                sources,
                                destination,
                                options,
                                self.filesystems.clone(),
                                filename,
                            )
                            .with_import_updates(self.update_imports)
                        })?;
                    }
                    self.workspace.update_path_history(|history| {
                        for path in &destinations {
                            history.record(key, path, target_folder);
                        }
                    });
                    self.path_input = None;
                }
                PromptKind::DeleteArchive(sources) => {
                    anyhow::ensure!(
                        self.operation.active().is_none(),
                        "Wait for the current operation to finish"
                    );
                    let id = self.id();
                    self.operation.start(|| {
                        Operation::delete_entries(id, revisions, sources, self.filesystems.clone())
                    })?;
                }
                PromptKind::DeleteRemote(sources) => {
                    anyhow::ensure!(
                        self.operation.active().is_none(),
                        "Wait for the current operation to finish"
                    );
                    let id = self.id();
                    self.operation.start(|| {
                        Operation::delete_remote(id, sources, self.filesystems.clone())
                    })?;
                }
                PromptKind::CloseTerminal(id) => {
                    if let Some(i) = self.terminals.iter().position(|t| t.id == id) {
                        self.remove_terminal(i, window, cx)
                    }
                }
                PromptKind::PanelAction(target) => self.dispatch_row_action(target)?,
                PromptKind::RemoveLocal { paths, permanent } => {
                    let id = self.id();
                    self.operation.start(|| {
                        Operation::start(
                            id,
                            revisions,
                            if permanent {
                                OperationKind::DeletePermanently
                            } else {
                                OperationKind::Trash
                            },
                            paths,
                            PathBuf::new(),
                            CopyOptions::default(),
                        )
                    })?;
                }
                PromptKind::CloseTab { pane, id } => self.close_tab(pane, id, window, cx),
                PromptKind::CloseOtherTabs { pane, keep, ids } => {
                    self.close_tabs(pane, &ids, Some(keep), window, cx);
                }
                PromptKind::OpenExternal {
                    path,
                    target,
                    can_skip,
                } => {
                    if can_skip && self.skip_run_confirmation {
                        self.update_shared_settings(
                            |settings| settings.confirm_run_programs = false,
                            cx,
                        )?;
                    }
                    self.launch_target(path, target, window, cx)?;
                }
                PromptKind::QuitApplication { action } => {
                    self.exit_application(true, action, window, cx)
                }
                PromptKind::Quit => {
                    if let Some(op) = self.operation.active() {
                        op.token.cancel();
                        self.quit_pending = true;
                        self.status = tr_static!(
                            "modal-actions-accept-modal-cancelling-the-operation-before-closing"
                        )
                        .into();
                    } else {
                        self.finish_close_window(window, cx);
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.modal = Some(Modal::Prompt {
                source_watch,
                kind,
                title,
                description,
            });
            self.report_error(tr_static!("modal-actions-accept-modal-error"), &e, cx);
            self.focus_modal(window, cx);
        } else if !self.shutting_down && self.modal.is_none() {
            self.path_input = None;
            if !matches!(
                kind,
                PromptKind::OpenExternal {
                    target: LaunchTarget::Shell { .. },
                    ..
                }
            ) {
                self.focus_pane(self.active, window, cx);
            }
        }
        cx.notify();
    }
}
