//! Dispatch queued background messages to focused handlers.

use super::*;

mod directory;
mod extensions;
mod lsp_messages;
mod opened;
mod saved;

impl DotDir {
    pub(super) fn process_messages(
        &mut self,
        messages: impl Iterator<Item = Message>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut changed = false;
        for message in messages {
            if !message.from_current_host(self.extension_generation) {
                continue;
            }
            changed = true;
            match message {
                #[cfg(debug_assertions)]
                Message::TimingProbe(start) => {
                    eprintln!(
                        "window-probe {} {}",
                        self.window_id,
                        start.elapsed().as_micros()
                    );
                    continue;
                }
                Message::Market(event) => self.handle_marketplace(event, cx),
                Message::MountedRoots(roots) => self.mounted_roots = roots,
                Message::IconTheme(request, result) => {
                    if !self.workspace.is_current_icon_request(request) {
                        continue;
                    }
                    match result {
                        Ok(theme) => {
                            self.status = crate::tr!(
                                "tick-process-messages-file-icons",
                                name = theme.name.to_string(),
                                version = theme.version.to_string()
                            );
                            if let Err(error) = self.workspace.set_icon_theme(Some(*theme)) {
                                self.report_error(
                                    tr_static!("tick-process-messages-could-not-set-file-icons"),
                                    &error,
                                    cx,
                                );
                            } else {
                                self.sync_workspace(cx);
                            }
                        }
                        Err(error) => self.error(
                            crate::tr!(
                                "tick-process-messages-icon-theme",
                                error = format!("{error:#}")
                            ),
                            cx,
                        ),
                    }
                }
                Message::ColorTheme(request, result) => {
                    if !self.workspace.is_current_color_request(request) {
                        continue;
                    }
                    match result {
                        Ok(theme) => {
                            self.status = crate::tr!(
                                "tick-process-messages-color-theme",
                                name = theme.name.to_string()
                            );
                            if let Err(error) = self.workspace.use_color_theme(*theme, cx) {
                                self.report_error(
                                    tr_static!("tick-process-messages-could-not-set-color-theme"),
                                    &error,
                                    cx,
                                );
                            } else {
                                self.sync_workspace(cx);
                            }
                        }
                        Err(error) => self.error(
                            crate::tr!(
                                "tick-process-messages-color-theme-error",
                                error = format!("{error:#}")
                            ),
                            cx,
                        ),
                    }
                }
                Message::Lsp(notice) => self.handle_lsp_notice(notice, window, cx),
                Message::MissingDirectory {
                    id,
                    generation,
                    parent,
                } => self.recover_listing(id, generation, parent, cx),
                Message::Directory(
                    id,
                    generation,
                    interactive,
                    canonical_folder,
                    git_root,
                    settings_root,
                    result,
                ) => self.handle_directory_message(
                    id,
                    generation,
                    interactive,
                    canonical_folder,
                    git_root,
                    settings_root,
                    result,
                    window,
                    cx,
                ),
                Message::IconThemeChanged(old, new) => {
                    self.workspace.refresh_icon_theme(&old, new);
                    changed |= self.sync_workspace(cx);
                }
                Message::ProjectSaved(root, result) => {
                    let Some(count) = self.project_writes.get_mut(&root) else {
                        continue;
                    };
                    *count -= 1;
                    let latest = *count == 0;
                    if latest {
                        self.project_writes.remove(&root);
                        self.project_revisions.remove(&root);
                    }
                    match result {
                        Err(error) => self.report_error(
                            tr_static!("tick-process-messages-could-not-save-setting"),
                            &error,
                            cx,
                        ),
                        Ok(values) if latest => self.apply_project_settings(&root, &values, cx),
                        Ok(_) => {}
                    }
                    changed = true;
                }
                Message::ProjectSettings(changes) => {
                    self.next_project_poll = Some(Instant::now() + Duration::from_millis(450));
                    for change in changes {
                        if self.project_writes.contains_key(&change.root)
                            || self.project_revisions.get(&change.root).copied() != change.previous
                        {
                            continue;
                        }
                        self.project_revisions
                            .insert(change.root.clone(), change.revision);
                        match change.values {
                            Ok(values) => self.apply_project_settings(&change.root, &values, cx),
                            Err(e) => self.report_error(
                                tr_static!("tick-process-messages-invalid-workspace-settings"),
                                &e,
                                cx,
                            ),
                        }
                        changed = true;
                    }
                }
                Message::Watch(id) => {
                    self.pending_watch.entry(id).or_insert_with(Instant::now);
                }
                Message::FilePresence { id, path, missing } => {
                    if let Some(doc) = self.documents.get_mut(&id)
                        && doc.path == path
                        && !doc.can_reload()
                    {
                        doc.last_disk_revision =
                            missing.then_some(Err(std::io::ErrorKind::NotFound));
                        if !missing {
                            doc.reload_error = None;
                        }
                        changed = true;
                    }
                }
                Message::Reloaded {
                    id,
                    previous,
                    revision,
                    result,
                } => {
                    if let Some(doc) = self.documents.get_mut(&id)
                        && doc.can_reload()
                        && doc.saved() == previous
                    {
                        changed = true;
                        doc.last_disk_revision = Some(revision);
                        match result {
                            Ok(update) => {
                                doc.reload_error = None;
                                if let Some(update) = update {
                                    doc.reload(update, window, cx);
                                    if doc.path.local().is_none() && !doc.readonly {
                                        let text = doc.input.read(cx).text().clone();
                                        self.language_servers.virtual_text(&doc.path, Some(text));
                                    }
                                    for buffer in &doc.services.buffers {
                                        buffer.change(doc.input.read(cx).text().clone());
                                    }
                                    if self.hover.is_for_document(id) {
                                        self.hover.clear();
                                    }
                                }
                            }
                            Err(error) => doc.reload_error = Some(error.to_string()),
                        }
                    }
                }
                Message::FolderSize(event) => {
                    if let Err(error) = self.folder_sizes.update(event)
                        && !error.is::<UnlockCancelled>()
                    {
                        self.error(format!("{error:#}"), cx);
                    }
                }
                Message::SshPrompt(request) => self.ssh_requests.push_back(request),
                Message::ArchivePassword(request) => self.password_requests.push_back(request),
                Message::Opened {
                    request,
                    pane,
                    path,
                    readonly,
                    target,
                    byte_mode,
                    hint,
                    result,
                } => self.handle_opened_message(
                    request, pane, path, readonly, target, byte_mode, hint, result, window, cx,
                ),
                Message::HistoryWarning(err) => {
                    self.report_error(tr_static!("history-write-warning"), &err, cx)
                }
                Message::Saved {
                    id,
                    ticket,
                    target,
                    version,
                    result,
                } => self.handle_saved_message(id, ticket, target, version, result, window, cx),
                Message::HexSaved(result) => self.handle_hex_saved_message(result, window, cx),
                Message::Inventory(_, snapshot) => {
                    if self.apply_inventory(snapshot, cx) {
                        self.reconnect_remote_editors(cx);
                        self.refresh_provider_directories();
                        self.refresh_vscode_language_servers(cx);
                    }
                }
                Message::Extension(_, result) => {
                    if crate::policy::current().restricts_packages() {
                        continue;
                    }
                    match result {
                        Ok(e) => {
                            self.line_state.invalidate();
                            self.extension_logs.register(&e.manifest.id);
                            if let Some(i) = self
                                .extensions
                                .iter()
                                .position(|x| x.manifest.id == e.manifest.id)
                            {
                                self.extensions[i] = e;
                            } else {
                                self.extensions.push(e);
                            }
                            self.refresh_directories(|path| matches!(path, Location::Provider(address) if address.is_log()));
                        }
                        Err(e) => self.report_extension_error(e.to_string()),
                    }
                }
                Message::GuestService {
                    generation: _,
                    extension,
                    id,
                    request,
                } => self.handle_guest_service(&extension, id, request, window, cx),
                Message::ExtensionActivation(generation, event) => {
                    if !self
                        .activation_scan
                        .as_ref()
                        .is_some_and(|scan| scan.generation == generation)
                    {
                        continue;
                    }
                    let trusted_location = self.activation_scan.as_ref().unwrap().trusted_location;
                    let (extension, root) = match event {
                        crate::activation::Event::Workspace(root) => {
                            self.set_command_workspace(root, trusted_location);
                            continue;
                        }
                        crate::activation::Event::Activate(id, root) => (id, root),
                    };
                    let root = root.and_then(|p| p.canonicalize().ok());
                    let trusted = trusted_location
                        && root
                            .as_ref()
                            .is_some_and(|p| self.settings.trust_source(p).is_some());
                    if let Some(ext) = self.vscode_extensions.iter().find(|e| {
                        e.id == extension
                            && self.settings.vscode.enabled(&e.id)
                            && e.available(trusted)
                    }) {
                        if ext.provides_language() {
                            let Some(root) = root else {
                                continue;
                            };
                            let detached = self.language_servers.activate_extension(
                                ext,
                                root,
                                trusted,
                                &self.settings.vscode,
                            );
                            if !detached.is_empty() {
                                let mut reopen = Vec::new();
                                for doc in self.documents.values_mut().filter(|doc| {
                                    doc.services
                                        .buffers
                                        .iter()
                                        .any(|buffer| detached.contains(&buffer.session()))
                                }) {
                                    doc.clear_language_server(None, cx);
                                    reopen.push(doc.id);
                                }
                                for id in reopen {
                                    self.enable_language_server(id, cx);
                                }
                            }
                        } else if (trusted || !self.vscode_host.trusted)
                            && ext.available(self.vscode_host.trusted)
                            && let Err(error) = self.vscode_host.activate(
                                &self.settings.vscode,
                                &self.vscode_extensions,
                                &extension,
                            )
                        {
                            self.report_extension_error(format!("{extension}: {error:#}"));
                        }
                    }
                }
                Message::VsCode(event) => self.handle_vscode(event, window, cx),
                Message::ExtensionReply {
                    target: Some(id), ..
                } if self.tab_position(id).is_none() => continue,
                Message::ExtensionReply {
                    generation: _,
                    origin,
                    notify,
                    opening,
                    files,
                    target,
                    extension,
                    command,
                    title,
                    result,
                } => self.handle_extension_reply(
                    origin, notify, opening, files, target, extension, command, title, result,
                    window, cx,
                ),
            }
        }
        changed
    }
}

impl DotDir {
    pub(super) fn tick(
        &mut self,
        messages: impl Iterator<Item = Message>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(message) = self.workspace.checkpoint_failure(self.window_id) {
            self.status = crate::tr!(
                "tick-tick-retrying-window-recovery-checkpoint",
                message = message.to_string()
            );
            cx.notify();
        }
        let mut changed = self.sync_workspace(cx);
        changed |= self.prompt_clock_due();
        if self.terminal_visible
            && self.terminal_focus.is_focused(window)
            && window.is_window_active()
            && self.terminal_caret().blink
        {
            if self.terminal_cursor_since.elapsed() >= Duration::from_millis(500) {
                self.terminal_cursor_hidden = !self.terminal_cursor_hidden;
                self.terminal_cursor_since = Instant::now();
                changed = true;
            }
        } else {
            self.terminal_cursor_since = Instant::now();
            changed |= std::mem::take(&mut self.terminal_cursor_hidden);
        }
        let policy = crate::policy::current();
        if !std::sync::Arc::ptr_eq(&self.extension_policy, &policy) {
            let old = &self.extension_policy.policy.distribution;
            let new = &policy.policy.distribution;
            if old.marketplace != new.marketplace
                || old.allowed_marketplaces != new.allowed_marketplaces
            {
                self.close_market_media(cx);
                self.market_search_task = None;
                self.market.reset_catalog();
                *self.workspace.updates().borrow_mut() =
                    crate::updates::State::new(Default::default());
            }
            self.extension_policy = policy;
            self.workspace
                .refresh_approved_themes(&self.extension_logs, cx);
            self.sync_workspace(cx);
            self.load_extensions(cx);
            self.refresh_market_installed();
            self.refresh_provider_directories();
            self.refresh_vscode_language_servers(cx);
            changed = true;
        }
        self.poll_desktop_update(window, cx);
        self.restore_listing_layouts(cx);
        self.poll_extensions();
        self.poll_extension_package(self.window_id, window, cx);
        self.poll_callback(window, cx);
        self.poll_transfers(window, cx);
        let before = self.reviews.len();
        self.reviews.retain(reviews::Review::live);
        if before != self.reviews.len() {
            cx.notify()
        }
        self.poll_native_panels(window, cx);
        if !self.settings.trusted_folders.is_empty() {
            let pane = &self.panes[self.active];
            let path = window
                .is_window_active()
                .then(|| pane.tabs.get(pane.active))
                .flatten()
                .and_then(|tab| tab.content.location(&self.documents))
                .and_then(Location::local);
            if self.trust_schedule.usage_due(path, Instant::now()) {
                let active = path.and_then(|p| p.canonicalize().ok());
                if let Err(e) = self.workspace.record_trust_usage(active.as_slice()) {
                    self.report_error(tr_static!("tick-tick-workspace-trust"), &e, cx);
                }
            }
        }
        self.output_channels.refresh();
        if self
            .output_view
            .as_ref()
            .is_some_and(|(p, _, _)| p.strong_count() == 0)
        {
            self.hide_output(window, cx);
        }
        if let Some((peer, handle, editor)) = &self.output_view
            && let Some(channel) = self
                .output_channels
                .get_mut(peer, *handle)
                .filter(|c| c.dirty)
        {
            channel.dirty = false;
            editor.update(cx, |e, cx| {
                let cursor = CursorPosition::capture(e);
                e.set_value(channel.text.clone(), window, cx);
                cursor.restore(e, cx);
            });
        }
        self.poll_extension_documents(cx);
        self.command_router.refresh();
        self.command_router.retain_native(|session, uri, revision| {
            self.documents.values().any(|doc| {
                doc.services
                    .session(session)
                    .is_some_and(|b| b.uri() == uri && b.revision() == revision)
            })
        });
        self.sync_editor_options(window, cx);
        self.publish_editors(window.is_window_active(), cx);
        self.sync_custom(window, cx);
        self.poll_webview_tabs(window, cx);
        // Dispatch queued commands before an idle prompt returns focus to the command line.
        for i in 0..self.terminals.len() {
            match self.terminals.take_ready_command(i) {
                Ok(Some((cwd, command))) => {
                    if let Err(e) = self.submit_shell_line(i, &cwd, &command, window) {
                        self.error(e, cx);
                    }
                    changed = true;
                }
                Ok(None) => {}
                Err(e) => self.error(e, cx),
            }
            match self.terminals.poll_pending_command(i) {
                Ok(submitted) => changed |= submitted,
                Err(e) => self.error(e, cx),
            }
        }
        self.sync_shell_prompt(window, cx);
        // A shell can exit without its tab being closed. Keep its final output
        // visible until dismissal, but remove it from the restart snapshot.
        #[cfg(target_os = "macos")]
        let foreground = crate::taskbar::dock::active();
        #[cfg(not(target_os = "macos"))]
        let foreground = window.is_window_active();
        let (updated, exited) = self.terminals.observe(
            foreground,
            window.is_window_active() && self.terminal_visible,
        );
        changed |= updated;
        if exited {
            changed = true;
            if let Err(e) = self.save_shells(cx) {
                self.report_error(
                    tr_static!("tick-tick-could-not-update-saved-terminals"),
                    &e,
                    cx,
                );
            }
        }
        self.publish_terminals(window, cx);
        self.refresh_extension_decorations(cx);
        self.prune_interactions(cx);
        changed |= self.sync_history();
        changed |= self.file_decorations.sync();
        changed |= self.extension_status.refresh();
        if self.poll_native_git(cx) {
            self.sync_deleted_entries(None);
            changed = true;
        }
        self.poll_gutters(cx);
        self.poll_auto_fetch(window, cx);
        changed |= self.poll_git_diffs(cx);
        changed |= self.extension_progress.refresh(window, cx);
        self.poll_project_settings(cx);
        if let Some(folder) = self
            .trust_schedule
            .next_prompt(self.modal.is_some(), |folder| {
                self.settings.trust_source(folder).is_some()
            })
        {
            self.open_workspace_trust(Some(folder), window, cx);
        }
        if matches!(&self.modal,Some(Modal::ExtensionPrompt(form)) if form.route.closed()) {
            self.close_modal(window, cx);
        }
        if self.theme_preview_task.is_some()
            && !matches!(
                self.modal,
                Some(Modal::QuickPick {
                    action: QuickPickAction::Preferences(_),
                    ..
                })
            )
        {
            self.end_picker_preview(cx);
        }
        self.check_extension_workspace(cx);
        self.language_servers.expire_idle(Instant::now());
        // Editor selection and native focus can change without a pane redraw.
        let editor_state = self
            .vscode_document()
            .map(|d| {
                let input = d.input.read(cx);
                (
                    input.focus_handle(cx).is_focused(window),
                    !input.selected_range().is_empty(),
                )
            })
            .unwrap_or_default();
        changed |= self.shortcut_editor_state != editor_state;
        self.shortcut_editor_state = editor_state;
        let positions = std::array::from_fn(|pane| {
            let browser = self.browser(pane)?;
            let dir = browser.current();
            Some(checkpoints::PanelPosition {
                directory: dir.id,
                cursor: dir.cursor,
                first: dir.top,
                columns: browser.columns.len(),
                scroll_x: self
                    .panel_scrolls
                    .get(&browser.id)
                    .map_or(browser.restored_scroll, ColumnScroll::saved_offset),
            })
        });
        let now = Instant::now();
        if self
            .checkpoints
            .take_due(now, positions, cx.has_active_drag())
            && let Err(error) = self.persist_checked(cx)
        {
            self.checkpoints.failed(now);
            self.status = crate::tr!(
                "tick-tick-window-recovery-unavailable",
                error = error.to_string()
            );
            cx.notify();
        }
        changed |= self.process_messages(messages, window, cx);
        self.refresh_visible_listings();
        let ready = self
            .pending_watch
            .iter()
            .filter(|(_, t)| t.elapsed() > Duration::from_millis(100))
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in ready {
            self.pending_watch.remove(&id);
            self.reload_directory(id, false);
            changed = true;
        }
        let mut settled = None;
        let mut focus_conflict = false;
        let mut removed = vec![];
        let mut moves = Vec::new();
        let mut preparation = None;
        let mut changes = vec![];
        let mut prepare_change = None;
        if self.modal.is_none() && self.error_messages.is_empty() {
            for _ in 0..100 {
                let Some((operation_id, event)) = self.operation.poll() else {
                    break;
                };
                changed = true;
                match event {
                    OperationEvent::RemovedSource(path) => removed.push(path),
                    OperationEvent::PrepareChange(kind, path, ready) => {
                        prepare_change = Some((kind, path, ready));
                        break;
                    }
                    OperationEvent::Committed(kind, path, edits) => {
                        changes.push((kind, path, edits))
                    }
                    OperationEvent::PrepareLocalBatch { paths, ready } => {
                        self.prepare_batch(&paths, ready, cx);
                        break;
                    }
                    OperationEvent::LocalBatchCommitted {
                        paths,
                        edits,
                        reconciled,
                    } => moves.push((paths, edits, reconciled)),
                    OperationEvent::PrepareLocalMove {
                        source,
                        destination,
                        ready,
                    } => {
                        preparation = Some((source, destination, ready));
                        break;
                    }
                    OperationEvent::LocalMoveCommitted {
                        source,
                        destination,
                        edits,
                        reconciled,
                    } => moves.push((vec![(source, destination)], Some(edits), reconciled)),
                    OperationEvent::Conflict {
                        source,
                        destination,
                        reply,
                    } => {
                        if self
                            .operation
                            .active()
                            .is_some_and(|op| op.token.is_cancelled())
                        {
                            let _ = reply.send(ConflictResolution::Cancel);
                            continue;
                        }
                        self.palette_cursor = 0;
                        self.modal = Some(Modal::Conflict {
                            source,
                            destination,
                            reply,
                        });
                        focus_conflict = true;
                        break;
                    }
                    #[cfg(windows)]
                    OperationEvent::DeleteLocked {
                        path,
                        message,
                        lockers,
                        reply,
                    } => {
                        if self
                            .operation
                            .active()
                            .is_some_and(|op| op.token.is_cancelled())
                        {
                            continue;
                        }
                        self.modal = Some(Modal::DeleteLocked {
                            path,
                            message,
                            lockers,
                            reply,
                            confirm: None,
                        });
                        focus_conflict = true;
                        break;
                    }
                    OperationEvent::Settled(result) => {
                        settled = Some((operation_id, result));
                        break;
                    }
                    _ => {}
                }
            }
        }
        for (kind, path, edits) in changes {
            self.committed_change(kind, &path, edits, window, cx);
        }
        if let Some((kind, path, ready)) = prepare_change {
            self.prepare_change(kind, &path, ready, cx);
        }
        for (paths, edits, reconciled) in moves {
            removed.extend(
                paths
                    .iter()
                    .map(|(source, _)| Location::from(source.as_path())),
            );
            self.local_files_moved(paths, edits, reconciled, window, cx);
        }
        self.forget_moved(&removed, cx);
        if let Some((source, destination, ready)) = preparation {
            self.prepare_local_move(&source, &destination, ready, cx);
        }
        if focus_conflict {
            self.focus_modal(window, cx);
        }
        if let Some((id, result)) = settled
            && let Some(operation) = self.operation.settle(id)
        {
            let cancelled = operation.token.is_cancelled();
            let partial = operation.outcome.status(cancelled, result.is_err());
            match result {
                Ok(_) if cancelled => self.status = operation_cancelled().into(),
                Ok(target) => {
                    self.status = tr_static!("tick-tick-operation-completed").into();
                    if let Some(target) = target {
                        self.follow_operation(operation.kind, target, window, cx);
                    }
                }
                Err(error) if operation_was_cancelled(&error, cancelled) => {
                    self.status = operation_cancelled().into();
                }
                Err(error) => {
                    #[cfg(any(windows, target_os = "macos"))]
                    self.taskbar.failed();
                    self.report_error(
                        crate::tr!(
                            "tick-tick-failed",
                            name = operation.kind.title().to_string()
                        ),
                        &error,
                        cx,
                    )
                }
            }
            if let Some(message) = partial {
                self.status = message;
            }
            self.refresh_all();
            self.reconnect_remote_editors(cx);
            if self.quit_pending && self.error_messages.is_empty() {
                self.finish_close_window(window, cx);
                return;
            }
            self.quit_pending = false;
            self.focus_pane(self.active, window, cx);
        }
        #[cfg(any(windows, target_os = "macos"))]
        {
            let waiting = matches!(
                self.modal,
                Some(
                    Modal::Conflict { .. }
                        | Modal::SshPrompt { .. }
                        | Modal::ArchivePassword { .. }
                )
            );
            #[cfg(windows)]
            let waiting = waiting || matches!(self.modal, Some(Modal::DeleteLocked { .. }));
            let file = self
                .operation
                .active()
                .filter(|op| !op.token.is_cancelled())
                .map(|op| crate::taskbar::FileProgress {
                    fraction: op.fraction,
                    waiting,
                });
            let jobs = self.taskbar.jobs(
                foreground,
                crate::terminal::TerminalTabs::jobs(&self.terminals),
                file,
            );
            #[cfg(windows)]
            self.taskbar.sync(window, jobs);
            #[cfg(target_os = "macos")]
            crate::taskbar::dock::update(self.window_id, Some(jobs));
        }
        self.poll_updates(window, cx);
        self.poll_linked_editing(cx);
        self.check_node_prompt(window, cx);
        if let Some(pending) = self.vscode_host.expire() {
            self.report_vscode_error(
                &pending.extension,
                &pending.command,
                anyhow::anyhow!("Command timed out"),
                cx,
            );
        }
        if matches!(&self.modal,Some(Modal::SshPrompt{request,..}) if request.cancel.is_cancelled())
        {
            self.close_modal(window, cx);
            changed = true;
        }
        if self.modal.is_none() && self.error_messages.is_empty() && !self.quit_pending {
            while let Some(request) = self.ssh_requests.pop_front() {
                if request.cancel.is_cancelled() {
                    continue;
                }
                let input = cx.new(|cx| InputState::new(window, cx).masked(true));
                self.modal = Some(Modal::SshPrompt {
                    request,
                    input,
                    remember: false,
                });
                self.focus_modal(window, cx);
                changed = true;
                break;
            }
        }
        self.filesystems.archive_passwords.expire();
        if matches!(self.modal.as_ref(), Some(Modal::ArchivePassword { request, .. }) if request.cancel.is_cancelled())
        {
            self.close_modal(window, cx);
            changed = true;
        }
        if self.modal.is_none() && self.error_messages.is_empty() && !self.quit_pending {
            while let Some(request) = self.password_requests.pop_front() {
                if request.cancel.is_cancelled() {
                    continue;
                }
                let input = cx.new(|cx| InputState::new(window, cx).masked(true));
                self.modal = Some(Modal::ArchivePassword { request, input });
                self.focus_modal(window, cx);
                changed = true;
                break;
            }
        }
        if self.overlay_visible() && !self.overlay_focus.contains_focused(window, cx) {
            self.focus_modal(window, cx);
        }
        self.sync_previews(window, cx);
        let now = std::time::Instant::now();
        for terminal in self
            .terminals
            .iter()
            .chain(self.terminal_bridge.editors.values())
        {
            changed |= terminal.poll_output(now);
        }
        let logs_changed = if matches!(self.modal, Some(Modal::ExtensionLogs)) {
            changed |= self.vscode_host.pending.is_some();
            let revision = self.extension_logs.revision();
            let changed = self.extension_log_revision != revision;
            self.extension_log_revision = revision;
            changed
        } else {
            false
        };
        if logs_changed
            && self.extension_log_scroll.offset().y + self.extension_log_scroll.max_offset().y
                <= px(4.)
        {
            self.extension_log_scroll.scroll_to_bottom();
        }
        self.update_semantic_highlights(window, cx);
        self.update_inlay_hints(window, cx);
        self.update_lenses(window, cx);
        changed |= self.update_signature(false, window, cx);
        changed |= self.update_quick_actions(window, cx);
        if changed || logs_changed {
            cx.notify();
            window.refresh();
        }
    }
}
