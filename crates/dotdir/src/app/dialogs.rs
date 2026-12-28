use super::*;

impl DotDir {
    pub(super) fn prompt_file_transfer(
        &mut self,
        moving: bool,
        sources: Vec<Location>,
        from: &Location,
        destination: Option<Location>,
        single: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rename = single && moving;
        let verb = if rename {
            tr_static!("dialogs-prompt-file-transfer-rename-or-move")
        } else if moving {
            tr_static!("dialogs-prompt-file-transfer-move")
        } else {
            tr_static!("dialogs-prompt-file-transfer-copy")
        };
        let description = if sources.len() == 1 {
            format!("{verb} {}", sources[0].label())
        } else {
            crate::tr!(
                "dialogs-prompt-file-transfer-items",
                verb = verb.to_string(),
                count = sources.len()
            )
        };
        let (mode, key, value) = transfer_defaults(single, moving, &sources, destination.as_ref());
        self.path_input = Some(PathInput::new(
            mode,
            key,
            from.clone(),
            destination.as_ref(),
            &self.workspace.path_history(key),
        ));
        let virtual_destination = destination.filter(|path| path.local().is_none());
        let kind = match sources.first() {
            _ if moving => OperationKind::Move,
            Some(Location::Provider(_)) if virtual_destination.is_none() => OperationKind::Download,
            Some(Location::Archive { .. }) if virtual_destination.is_none() => {
                OperationKind::Extract
            }
            _ => OperationKind::Copy,
        };
        self.prompt(
            PromptKind::Transfer { kind, sources },
            if rename { "Rename/Move" } else { kind.title() },
            description,
            value,
            window,
            cx,
        );
        if single {
            self.dialog_input
                .update(cx, |input, cx| input.select_all(window, cx));
        }
    }

    pub fn prompt(
        &mut self,
        kind: PromptKind,
        title: &str,
        description: String,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            &kind,
            PromptKind::CloseTerminal(_) | PromptKind::Quit | PromptKind::QuitApplication { .. }
        ) {
            self.exit_focus = window.focused(cx);
        }
        if matches!(&kind, PromptKind::Mkdir(_)) {
            self.mkdir_multiple = false;
        }
        if matches!(&kind, PromptKind::Rename(_) | PromptKind::Transfer { .. }) {
            self.update_imports = true;
        }
        if matches!(&kind, PromptKind::Transfer { .. }) {
            self.modal_dropdown_open = None;
            self.copy_multiple = false;
            self.copy_options.remove_quarantine = false;
            self.copy_use_filter = false;
            self.copy_options.conflict_policy = ConflictPolicy::Ask;
            self.move_options.conflict_policy = ConflictPolicy::Ask;
            self.copy_filter
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        if matches!(
            kind,
            PromptKind::Location | PromptKind::Mkdir(_) | PromptKind::NewFile(_)
        ) {
            let mode = if matches!(kind, PromptKind::NewFile(_)) {
                PathMode::File
            } else {
                PathMode::Directory
            };
            self.path_input = Some(PathInput::new(
                mode,
                "location",
                self.pane_location(self.active),
                None,
                &[],
            ));
        }
        let has_input = !matches!(
            &kind,
            PromptKind::CloseTerminal(_)
                | PromptKind::ZedPreview(_)
                | PromptKind::PanelAction(_)
                | PromptKind::RemoveLocal { .. }
                | PromptKind::DeleteArchive(_)
                | PromptKind::DeleteRemote(_)
                | PromptKind::CloseTab { .. }
                | PromptKind::CloseOtherTabs { .. }
                | PromptKind::QuitApplication { .. }
                | PromptKind::Quit
                | PromptKind::OpenExternal { .. }
        );
        let source_watch = match Self::watch_prompt(&kind, window, cx) {
            Ok(watch) => watch,
            Err(error) => {
                self.report_error(
                    tr_static!("dialogs-prompt-cannot-access-selection"),
                    &error.into(),
                    cx,
                );
                return;
            }
        };
        self.modal = Some(Modal::Prompt {
            source_watch,
            kind,
            title: title.into(),
            description,
        });
        self.dialog_input.update(cx, |s, cx| {
            s.set_placeholder("", window, cx);
            s.set_value(value, window, cx);
            if has_input {
                s.set_scroll_offset(point(px(f32::MIN), px(0.)), cx);
                s.focus(window, cx);
            }
        });
        if !has_input {
            self.focus_modal(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn dialog_transfer_options_mut(&mut self) -> &mut CopyOptions {
        if matches!(
            self.modal,
            Some(Modal::Prompt {
                kind: PromptKind::Transfer {
                    kind: OperationKind::Move,
                    ..
                },
                ..
            })
        ) {
            &mut self.move_options
        } else {
            &mut self.copy_options
        }
    }

    pub(crate) fn transfer_supports_policy(
        &self,
        kind: OperationKind,
        sources: &[Location],
        destination: Option<&Location>,
        policy: ConflictPolicy,
    ) -> bool {
        match policy {
            ConflictPolicy::Append => {
                !matches!(
                    kind,
                    OperationKind::Move | OperationKind::Download | OperationKind::Upload
                ) && sources
                    .iter()
                    .all(|source| !matches!(source, Location::Provider(_)))
                    && !matches!(destination, Some(Location::Provider(_)))
            }
            ConflictPolicy::Resume => {
                matches!(kind, OperationKind::Copy)
                    && destination.is_none_or(|path| path.local().is_some())
                    && sources.iter().all(|source| source.local().is_some())
            }
            _ => true,
        }
    }

    pub(crate) fn set_copy_multiple(
        &mut self,
        multiple: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self.dialog_input.read(cx).value();
        let value = if multiple && value.contains([',', ';', '"']) {
            quote_copy_destination(&value)
        } else if !multiple {
            parse_copy_destinations(&value)
                .ok()
                .and_then(|paths| paths.into_iter().next())
                .unwrap_or_else(|| value.to_string())
        } else {
            value.to_string()
        };
        if let Some(input) = &mut self.path_input {
            input.close();
        }
        self.copy_multiple = multiple;
        self.dialog_input
            .update(cx, |input, cx| input.set_value(value, window, cx));
        cx.notify();
    }

    pub(super) fn prompt_create_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(directory) = self.directory(self.active) else {
            return;
        };
        let Some(format) = ARCHIVE_FORMATS.creators().next() else {
            return;
        };
        let sources: Vec<_> = directory
            .selected()
            .into_iter()
            .map(|entry| entry.path)
            .collect();
        if sources.is_empty() {
            return;
        }
        let name = if sources.len() == 1 {
            sources[0].label()
        } else {
            directory.path.label()
        };
        let name = if valid_name(&name) {
            name
        } else {
            tr_static!("dialogs-prompt-create-archive-archive").into()
        };
        let filename = format!("{name}.{}", format.creation().unwrap().suffix);
        let path = self.cwd(self.active).join(filename);
        self.show_modal(
            Modal::CreateArchive(ArchiveDialog {
                sources,
                format,
                options: ArchiveDialog::fields(format, window, cx),
            }),
            window,
            cx,
        );
        self.dialog_input.update(cx, |input, cx| {
            input.set_value(path.to_string_lossy().into_owned(), window, cx);
        });
    }

    pub(crate) fn select_archive_format(
        &mut self,
        format: &'static dyn ArchiveFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal::CreateArchive(dialog)) = &mut self.modal else {
            return;
        };
        if dialog.format.info().id == format.info().id {
            return;
        }
        let old_suffix = dialog.output_suffix();
        dialog.clear_secrets(window, cx);
        dialog.format = format;
        dialog.options = ArchiveDialog::fields(format, window, cx);
        let new_suffix = dialog.output_suffix();
        self.update_archive_suffix(old_suffix, new_suffix, window, cx);
        cx.notify();
    }

    pub(crate) fn select_archive_option(
        &mut self,
        index: usize,
        value: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal::CreateArchive(dialog)) = &mut self.modal else {
            return;
        };
        let old_suffix = dialog.output_suffix();
        let Some(option @ ArchiveOption::Choice(_)) = dialog.options.get_mut(index) else {
            return;
        };
        *option = ArchiveOption::Choice(value);
        let new_suffix = dialog.output_suffix();
        self.update_archive_suffix(old_suffix, new_suffix, window, cx);
        cx.notify();
    }

    pub(super) fn update_archive_suffix(
        &self,
        old: &str,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if old != new
            && let Some(stem) = strip_archive_suffix(&self.dialog_input.read(cx).value(), old)
        {
            let path = format!("{stem}.{new}");
            self.dialog_input.update(cx, |input, cx| {
                input.set_value(path, window, cx);
            });
        }
    }

    pub(super) fn accept_create_archive(
        &mut self,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal::CreateArchive(dialog)) = &self.modal else {
            return;
        };
        let result = (|| -> anyhow::Result<_> {
            anyhow::ensure!(
                self.operation.active().is_none(),
                "Wait for the current operation to finish"
            );
            let mut path = self.resolve_path(value.trim());
            anyhow::ensure!(
                !value.trim().is_empty()
                    && !value.trim().ends_with(std::path::is_separator)
                    && path.file_name().is_some()
                    && !path.is_dir(),
                "Enter a file name or path for the archive"
            );
            let creation = dialog.format.creation().unwrap();
            let suffix = dialog.output_suffix();
            let name = path.file_name().unwrap().to_string_lossy();
            let stem = dialog
                .format
                .info()
                .suffixes
                .iter()
                .filter_map(|ending| strip_archive_suffix(&name, ending))
                .min_by_key(|stem| stem.len())
                .unwrap_or(&name);
            anyhow::ensure!(!stem.is_empty(), "Enter a name before the .{suffix} suffix");
            if strip_archive_suffix(&name, suffix).is_none() {
                path.set_file_name(format!("{stem}.{suffix}"));
            }
            anyhow::ensure!(
                path.parent().is_some_and(Path::is_dir),
                "Destination folder does not exist"
            );
            match path.symlink_metadata() {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
                Ok(_) => anyhow::bail!("Archive already exists: {}", path.display()),
            }
            let options = creation
                .fields
                .iter()
                .zip(&dialog.options)
                .map(|(field, value)| {
                    let value = match value {
                        ArchiveOption::Choice(value) => (*value).into(),
                        ArchiveOption::Text(input) if matches!(field.kind, OptionKind::Secret) => {
                            OptionValue::Secret(read_password(input.read(cx)))
                        }
                        ArchiveOption::Text(input) => {
                            OptionValue::Text(input.read(cx).value().to_string())
                        }
                    };
                    (field.id, value)
                })
                .collect();
            Ok((path, dialog.format, dialog.sources.clone(), options))
        })();
        match result {
            Ok((path, format, sources, options)) => {
                self.dismiss(window, cx);
                let id = self.id();
                if let Err(error) = self.operation.start(|| {
                    Operation::create_archive(
                        id,
                        sources,
                        path,
                        format,
                        options,
                        self.filesystems.clone(),
                    )
                }) {
                    self.report_error(
                        tr_static!("dialogs-accept-create-archive-file-operation"),
                        &error,
                        cx,
                    );
                };
            }
            Err(error) => self.report_error(
                tr_static!("dialogs-accept-create-archive-create-archive"),
                &error,
                cx,
            ),
        }
        cx.notify();
    }

    pub fn show_modal(&mut self, modal: Modal, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = if matches!(&modal, Modal::Toolbar(_)) {
            tr_static!("dialogs-show-modal-search-commands-to-add")
        } else {
            ""
        };
        let has_input = matches!(
            &modal,
            Modal::Palette
                | Modal::Toolbar(_)
                | Modal::FileGroup(_)
                | Modal::Search
                | Modal::NodeRuntime
                | Modal::QuickPick { .. }
                | Modal::CreateArchive(_)
        );
        if matches!(modal, Modal::Palette) {
            self.command_scroll = UniformListScrollHandle::new();
            self.palette_bindings = crate::commands::palette_bindings(
                &cx.key_bindings().borrow(),
                &window.context_stack(),
            );
            self.palette_editor_focus = self
                .vscode_document()
                .is_some_and(|doc| doc.input.read(cx).focus_handle(cx).is_focused(window));
        }
        self.end_picker_preview(cx);
        self.modal = Some(modal);
        self.palette_cursor = 0;
        self.dialog_input.update(cx, |s, cx| {
            s.set_placeholder(placeholder, window, cx);
            s.set_value("", window, cx);
            if has_input {
                s.focus(window, cx);
            }
        });
        if matches!(self.modal, Some(Modal::Search)) {
            self.init_find(window, cx);
        }
        if !has_input {
            self.focus_modal(window, cx);
        }
        cx.notify();
    }

    pub fn accept_quick_pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.modal,
            Some(Modal::QuickPick {
                action: QuickPickAction::Arguments(_),
                ..
            })
        ) {
            self.accept_arguments(index, window, cx);
            return;
        }
        if !matches!(self.modal, Some(Modal::QuickPick { .. })) {
            return;
        }
        let Some(Modal::QuickPick { action, .. }) = self.modal.take() else {
            return;
        };
        self.dismiss(window, cx);
        match action {
            QuickPickAction::Arguments(_) => unreachable!(),
            QuickPickAction::CopyOutput(text, sections) => {
                let range = if index == 0 {
                    Some(0..text.len())
                } else {
                    sections.get(index - 1).map(|s| s.range.clone())
                };
                if let Some(value) = range.and_then(|r| text.get(r)) {
                    cx.write_to_clipboard(ClipboardItem::new_string(value.to_owned()));
                }
            }
            QuickPickAction::Notebook(items) => {
                if let Some(choice) = items.into_iter().nth(index) {
                    self.notebook_action(choice, window, cx);
                }
            }
            QuickPickAction::Debug(items) => {
                if let Some(choice) = items.into_iter().nth(index) {
                    self.debug_action(choice, window, cx);
                }
            }
            QuickPickAction::Task(pending) => pending.choose(self, index),
            QuickPickAction::Tests(items) => {
                if let Some(choice) = items.into_iter().nth(index) {
                    self.test_action(choice, window, cx);
                }
            }
            QuickPickAction::TerminalProfile(items) => {
                if let Some(choice) = items.into_iter().nth(index) {
                    self.select_terminal(choice, window, cx)
                }
            }
            QuickPickAction::Formatter(id, sessions) => {
                if self.active_document() == Some(id)
                    && let Some(&session) = sessions.get(index)
                {
                    self.format_active_document(false, Some(session), window, cx)
                }
            }
            QuickPickAction::FileLanguage(id, ids) => {
                let Some(doc) = self.documents.get(&id) else {
                    return;
                };
                let choice = index.checked_sub(1).and_then(|i| ids.get(i)).cloned();
                if doc.untitled.is_none() {
                    if let Err(e) = self
                        .workspace
                        .set_file_language(&SavedLocation::from(&doc.path), choice.as_deref())
                    {
                        self.error(e, cx);
                        return;
                    }
                }
                let doc = self.documents.get_mut(&id).unwrap();
                doc.clear_language_server(None, cx);
                doc.language_override = doc.untitled.is_some().then_some(choice).flatten();
                if !self.refresh_detected_language(id, cx) {
                    self.configure_document(id, cx);
                }
                self.enable_language_server(id, cx);
                cx.notify();
            }
            QuickPickAction::Transfer => self.transfer_choose(index, window, cx),
            QuickPickAction::Collections(ids) => {
                if let Some(&id) = ids.get(index) {
                    self.open_collection(id, window, cx)
                }
            }
            QuickPickAction::Locations(id, locations) => {
                if let Some(target) = locations.into_iter().nth(index) {
                    self.open_symbol_target(id, target, window, cx);
                }
            }
            QuickPickAction::Symbols(search) => self.jump_to_symbol(search, index, window, cx),
            QuickPickAction::Preferences(choices) => {
                if let Some(choice) = choices.into_iter().nth(index) {
                    self.apply_preference_choice(choice, window, cx);
                }
            }
        }
    }

    pub(crate) fn run_palette_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(id, "settings" | "extensions") {
            self.dismiss(window, cx);
        } else {
            self.dismiss_to_workspace(window, cx);
        }
        if let Some(snippet) = self.editor_snippets.get(id) {
            if let Some(doc) = self
                .active_document()
                .and_then(|id| self.documents.get(&id))
                .filter(|d| !d.readonly && !d.saving() && d.editor_language() == snippet.language)
            {
                doc.input.update(cx, |editor, cx| {
                    editor.insert_snippets(
                        vec![(
                            editor.selected_range(),
                            snippet.body.clone(),
                            Default::default(),
                        )],
                        vec![],
                        true,
                        true,
                        window,
                        cx,
                    );
                });
            }
            return;
        }
        self.run(id, window, cx);
    }

    pub(crate) fn dismiss_to_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_floating(cx);
        self.dismiss(window, cx);
    }

    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.error_messages.pop_front().is_some() {
            self.focus_pane(self.active, window, cx);
            return;
        }
        if self.modal.is_none()
            && let Some(operation) = self.operation.active()
        {
            operation.token.cancel();
            cx.notify();
            window.refresh();
            return;
        }
        if self.modal.is_none() && self.saving_file.is_some() {
            return;
        }
        self.close_modal(window, cx);
    }
    pub(crate) fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.modal,
            Some(Modal::RemoteConnections { busy: true, .. })
        ) {
            return;
        }
        self.end_picker_preview(cx);
        self.modal_dropdown_open = None;
        self.path_input = None;
        match self.modal.take() {
            Some(Modal::Prompt {
                kind:
                    PromptKind::CloseTerminal(_) | PromptKind::Quit | PromptKind::QuitApplication { .. },
                ..
            }) => {
                if let Some(focus) = self.exit_focus.take().filter(|f| f.is_rendered(window)) {
                    focus.focus(window, cx);
                    cx.notify();
                    return;
                }
            }

            #[cfg(windows)]
            Some(Modal::DeleteLocked { .. }) => {
                if let Some(op) = self.operation.active() {
                    op.token.cancel();
                }
            }
            Some(Modal::Conflict { reply, .. }) => {
                let _ = reply.send(ConflictResolution::Cancel);
                if let Some(op) = self.operation.active() {
                    op.token.cancel();
                }
            }
            Some(Modal::SshPrompt { request, input, .. }) => {
                request.cancel.cancel();
                input.update(cx, |input, cx| input.set_value("", window, cx));
            }
            Some(Modal::ArchivePassword { request, input }) => {
                request.cancel.cancel();
                input.update(cx, |input, cx| input.set_value("", window, cx));
            }
            Some(Modal::CreateArchive(dialog)) => dialog.clear_secrets(window, cx),
            Some(Modal::NodeRuntime) if std::mem::take(&mut self.node_ui.return_to_tools) => {
                self.show_modal(Modal::ExtensionTools, window, cx);
                return;
            }
            _ => {}
        }
        self.focus_pane(self.active, window, cx);
    }
}

fn transfer_defaults(
    single: bool,
    moving: bool,
    sources: &[Location],
    destination: Option<&Location>,
) -> (PathMode, &'static str, String) {
    if single && let [source] = sources {
        let key = if moving {
            "transfer/rename"
        } else {
            "transfer/copy"
        };
        (PathMode::File, key, source.label())
    } else {
        (
            PathMode::Directory,
            "transfer",
            destination.map(Location::input_path).unwrap_or_default(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Location, PathBuf, PathMode, transfer_defaults};
    #[test]
    fn cursor_transfers_start_with_the_filename_only() {
        let source = [Location::from(PathBuf::from("src").join("types.ts"))];
        let other = Location::from(PathBuf::from("other"));
        for moving in [false, true] {
            let (mode, _, value) = transfer_defaults(true, moving, &source, Some(&other));
            assert!(mode == PathMode::File);
            assert_eq!(value, "types.ts");
            let (mode, _, value) = transfer_defaults(false, moving, &source, Some(&other));
            assert!(mode == PathMode::Directory);
            assert_eq!(value, other.input_path());
        }
    }
}
