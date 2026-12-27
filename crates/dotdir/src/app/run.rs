//! Command-id dispatch shared by keys, menus, and extensions.

use super::*;

mod app_commands;
mod editor_commands;
mod escape;
mod file_ops;
mod panel_commands;
mod view_commands;

impl DotDir {
    pub fn run(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.floating.page.is_some() && !self.has_dialog() {
            match id {
                "escape" | "close-tab" => return self.close_floating(window, cx),
                "settings" | "extensions" | "quit" | "quit-app" | "palette" => {}
                _ => return,
            }
        }
        // GPUI dispatches the global F3 binding before raw dialog key events.
        if id == "view" && !self.overlay_visible() && self.history_key("f3", window, cx) {
            return;
        }
        if matches!(id, "view" | "edit")
            && self.remote_result_key(if id == "view" { "f3" } else { "f4" }, window, cx)
        {
            return;
        }
        let switches_panel_menu = matches!(self.modal, Some(Modal::PanelMenu(_)))
            && matches!(id, "left-panel-menu" | "right-panel-menu");
        if self.has_dialog()
            && !matches!(id, "escape" | "quit" | "quit-app")
            && (self.overlay_visible() || !switches_panel_menu && id != "palette")
        {
            return;
        }
        if !self.has_dialog()
            && let Some(list) = self.listing_mut(self.active)
            && list.move_cursor(id)
        {
            cx.notify();
            return;
        }
        if !self.command_available(id, window, cx) {
            return;
        }
        if !self.has_dialog()
            && let Some(TabContent::Media { view, .. }) = self.panes[self.active]
                .tabs
                .get(self.panes[self.active].active)
                .map(|tab| &tab.content)
        {
            let view = view.clone();
            if view.update(cx, |view, cx| view.command(id, window, cx)) {
                return;
            }
        }
        if self.virtual_command(id, window, cx) {
            return;
        }
        if self.temp_command(id, window, cx) {
            return;
        }
        let panel = crate::commands::panel::PanelCommand::parse(id);
        if !panel.is_some_and(|command| command.extends_selection()) {
            self.end_shift_selection();
        }
        if let Some(command) = panel {
            self.run_panel_command(command, window, cx);
            cx.notify();
            return;
        }
        match id {
            "navigate-back" | "navigate-forward" => {
                self.navigate_history(id == "navigate-back", window, cx)
            }
            "selection.summary" => {
                let (pane, entries) = self.extension_selection();
                let location = self.pane_location(pane);
                let path = location
                    .local()
                    .map_or_else(|| location.display(), crate::archive::display_local_path);
                self.status = crate::tr!(
                    "run-run-item-s-selected-in",
                    count = entries.len(),
                    path = path.to_string()
                );
            }
            "jump-to" => self.open_jump(window, cx),
            "duplicate-panel-tab" => self.duplicate_panel_tab(self.active, window, cx),
            "left-panel-menu" => self.open_panel_menu(0, window, cx),
            "right-panel-menu" => self.open_panel_menu(1, window, cx),
            "unicode-inspect" => self.inspect_unicode(window, cx),
            "undo-files" => self.undo_files(window, cx),
            "bisect" => self.bisect_command(false, window, cx),
            "bisect-reset" => self.bisect_command(true, window, cx),
            "ssh-forward" => self.ssh_forward(window, cx),
            "ssh-terminal" => self.ssh_terminal(window, cx),
            "ssh-connect" => self.open_ssh_form(window, cx),
            "remote-connections" => self.open_remote_connections(window, cx),
            "keep-preview" => {
                if let Some((pane, index)) = self.preview_target() {
                    self.panes[pane].tabs[index].make_permanent();
                }
            }
            "switch" => {
                let pane = 1 - self.active;
                let index = self.panes[self.active].opposite_tab(&self.panes[pane]);
                self.set_tab(pane, index, window, cx);
            }
            "open-folder-tab" | "open-folder-opposite-tab" => {
                if let Some(path) = self.focused_folder(self.active).cloned() {
                    let pane = if id == "open-folder-opposite-tab" {
                        1 - self.active
                    } else {
                        self.active
                    };
                    self.open_directory_tab(pane, path, window, cx);
                }
            }
            "notebook-cells" => self.show_books(window, cx),
            "debug-sessions" => self.show_debug(window, cx),
            "test-explorer" => self.show_tests(window, cx),
            "new-terminal" => self.pick_terminal(window, cx),
            "select-default-shell" => self.pick_default_shell(window, cx),
            "run-in-terminal" | "source-in-current-shell" => {
                if let Some(path) = self.selected_shell_file().map(Path::to_owned) {
                    self.request_shell_file(path, id == "source-in-current-shell", window, cx);
                }
            }
            "open-system" => {
                if let Some((path, current_folder)) = self
                    .directory(self.active)
                    .and_then(Directory::system_open_target)
                {
                    self.open_system_location(&path, current_folder, window, cx);
                }
            }
            "open" => {
                if let Some(e) = self
                    .directory(self.active)
                    .and_then(Directory::cursor_entry)
                    .cloned()
                {
                    self.open_entry(self.active, e, true, window, cx);
                }
            }
            "parent" => {
                if let Some(path) = self.directory(self.active).and_then(|d| d.path.parent()) {
                    self.navigate(self.active, path, window, cx);
                }
            }
            "home" => {
                if let Some(p) = dirs::home_dir() {
                    self.navigate(self.active, p.into(), window, cx);
                }
            }
            "refresh" => {
                self.reconnect_remote_editors(cx);
                if let Some(d) = self.directory(self.active) {
                    self.reload(d.id);
                }
            }
            "hidden" => {
                self.settings.show_hidden = !self.settings.show_hidden;
                self.refresh_all();
                self.persist(cx);
            }
            "new-tab" => {
                let path = self.pane_location(self.active);
                self.open_directory_tab(self.active, path, window, cx);
            }
            "next-tab" => {
                let p = &self.panes[self.active];
                let i = (p.active + 1) % p.tabs.len();
                self.set_tab(self.active, i, window, cx);
            }
            "close-tab" => {
                let p = &self.panes[self.active];
                let id = p.tabs[p.active].id();
                self.request_close_tab(self.active, id, window, cx);
            }
            "location" => {
                let location = self.pane_location(self.active);
                let path = if matches!(location, Location::Provider(_)) {
                    location.display()
                } else {
                    self.cwd(self.active).display().to_string()
                };
                self.prompt(
                    PromptKind::Location,
                    tr_static!("run-run-go-to-folder"),
                    tr_static!("run-run-enter-a-folder-archive-or-filesystem").into(),
                    path,
                    window,
                    cx,
                );
            }
            "mkdir" => self.prompt(
                PromptKind::Mkdir(self.pane_location(self.active)),
                tr_static!("run-run-new-folder"),
                String::new(),
                String::new(),
                window,
                cx,
            ),
            "new-file" => self.prompt(
                PromptKind::NewFile(self.pane_location(self.active)),
                tr_static!("run-run-open-create-file"),
                self.pane_location(self.active).input_path(),
                String::new(),
                window,
                cx,
            ),
            "create-archive" => self.prompt_create_archive(window, cx),
            "rename" if self.directory(self.active).is_some() => {
                if let Some(e) = self
                    .directory(self.active)
                    .and_then(Directory::focused)
                    .filter(|e| !e.parent)
                    .and_then(|e| Some((e.path.local()?.to_path_buf(), e.name.clone())))
                {
                    self.prompt(
                        PromptKind::Rename(e.0),
                        tr_static!("run-run-rename"),
                        e.1.clone(),
                        e.1,
                        window,
                        cx,
                    );
                }
            }
            "rename" | "save" => {
                if let Some(TabContent::Custom(v)) = self.panes[self.active]
                    .tabs
                    .get(self.panes[self.active].active)
                    .map(|t| &t.content)
                {
                    v.send("save");
                } else if let Some(id) = self.active_document() {
                    self.save(id, window, cx);
                } else if let Some((path, view)) = self.active_hex()
                    && let Some(local) = path.local().map(Path::to_path_buf)
                    && !view.read(cx).readonly
                {
                    let buffer = view.read(cx).buffer.clone();
                    let tx = self.tx.clone();
                    let started = buffer.update(cx, |buffer, cx| {
                        buffer.save(
                            local,
                            move |result| {
                                let _ = tx.send(Message::HexSaved(result));
                            },
                            cx,
                        )
                    });
                    if started {
                        self.saving_file = Some(path.display());
                        self.focus_modal(window, cx);
                        cx.notify();
                    }
                }
            }
            _ if editor_commands::handles(id) => self.run_editor_command(id, window, cx),
            _ if view_commands::handles(id) => {
                if self.run_view_command(id, window, cx) {
                    return;
                }
            }
            "insert-file-name" | "insert-file-path" => {
                if let Err(error) = self.insert_prompt_file(id == "insert-file-path", window, cx) {
                    self.error(error, cx);
                }
            }
            "copy-path" => {
                let paths = if let Some(directory) = self.directory(self.active) {
                    directory
                        .selected()
                        .into_iter()
                        .map(|entry| entry.path.display())
                        .collect::<Vec<_>>()
                } else {
                    self.active_file_path()
                        .map(Location::display)
                        .into_iter()
                        .collect()
                };
                if paths.is_empty() {
                    return;
                }
                self.status = if paths.len() == 1 {
                    tr_static!("run-run-path-copied").into()
                } else {
                    crate::tr!("run-run-paths-copied", count = paths.len())
                };
                cx.write_to_clipboard(ClipboardItem::new_string(paths.join("\n")));
            }
            "copy" | "copy-cursor" | "move" | "rename-move" | "trash" | "delete-permanently" => {
                self.run_file_operation(id, window, cx)
            }
            "sync" => {
                if let Some(path) = self.directory(self.active).map(|d| d.path.clone()) {
                    self.navigate(1 - self.active, path, window, cx);
                }
            }
            "toggle-line-wrap" => {
                let Some(doc) = self
                    .active_document()
                    .and_then(|id| self.documents.get_mut(&id))
                else {
                    return;
                };
                let Some(wrapped) = doc.line_wrap else {
                    return;
                };
                doc.line_wrap = Some(!wrapped);
                for editor in std::iter::once(&doc.input).chain(doc.inactive_editor()) {
                    editor.update(cx, |state, cx| state.set_soft_wrap(!wrapped, window, cx));
                }
                self.dismiss_hover(cx);
            }
            "toggle-line-numbers" => {
                let Some(doc) = self
                    .active_document()
                    .and_then(|id| self.documents.get_mut(&id))
                else {
                    return;
                };
                doc.line_numbers = !doc.line_numbers;
                doc.editor_options.lines = Some(doc.line_numbers);
                let shown = doc.line_numbers;
                for editor in std::iter::once(&doc.input).chain(doc.inactive_editor()) {
                    editor.update(cx, |state, cx| state.set_line_number(shown, window, cx));
                }
                self.dismiss_hover(cx);
            }
            _ if app_commands::handles(id) => self.run_app_command(id, window, cx),
            "find-in-files" | "replace-in-files" => {
                self.find.replace = id == "replace-in-files";
                self.show_modal(Modal::Search, window, cx);
                self.search_content.update(cx, |s, cx| s.focus(window, cx));
            }
            "find" => {
                self.find.replace = false;
                self.show_modal(Modal::Search, window, cx)
            }
            "focus-terminal" => {
                if self.terminal_has_focus(window, cx) || !self.panels_visible {
                    if !self.panels_visible {
                        self.panels_visible = true;
                        self.persist(cx);
                    }
                    self.focus_pane(self.active, window, cx);
                } else if self.terminal_visible {
                    self.focus_terminal_input(window, cx);
                } else {
                    self.command_line.update(cx, |s, cx| s.focus(window, cx));
                }
            }
            "terminal" => {
                if self.terminal_visible {
                    let focused = self.terminal_has_focus(window, cx);
                    self.terminal_visible = false;
                    self.panels_visible = true;
                    if focused {
                        self.command_line.update(cx, |s, cx| s.focus(window, cx));
                    } else {
                        self.focus_pane(self.active, window, cx);
                    }
                } else if self.ensure_terminal(cx) {
                    self.terminal_visible = true;
                    self.focus_terminal_input(window, cx);
                }
                self.persist(cx);
            }
            "panels" => {
                if self.panels_visible && !self.ensure_terminal(cx) {
                    return;
                }
                self.panels_visible = !self.panels_visible;
                if !self.panels_visible {
                    self.terminal_visible = true;
                    self.terminal_focus.focus(window, cx);
                } else {
                    self.focus_pane(self.active, window, cx);
                }
                self.persist(cx);
            }
            "command-line" if self.terminal_visible && self.shell_busy() => {
                self.focus_running_terminal(window, cx)
            }
            "command-line" => {
                if self.terminal_visible
                    && let Some(t) = self.terminals.active_mut()
                {
                    t.scroll_to_bottom();
                    cx.notify();
                }
                self.command_line.update(cx, |s, cx| s.focus(window, cx))
            }
            "escape" => self.run_escape(window, cx),
            "new-window" => self.open_new_window(None, window, cx),
            "quit" => self.request_close_window(window, cx),
            "quit-app" => self.request_quit_application(false, window, cx),
            id if id.starts_with("quickjs:") => {
                let values = self.vscode_context(window, cx);
                self.run_script_action(id, None, &values, cx);
            }
            id if id.starts_with("vscode:") => self.invoke_vscode(id, None, window, cx),
            _ => {
                if let Some((ext, c)) = self.extensions.iter().find_map(|e| {
                    e.contributions
                        .iter()
                        .find(|c| c.id == id && !self.declared_script_command(&e.manifest.id, id))
                        .map(|c| (e.manifest.id.clone(), c.clone()))
                }) {
                    if let Some(spec) = c.arguments {
                        self.open_arguments(ext, c.id, c.title, spec, window, cx);
                    } else {
                        self.invoke_extension(ext, c.id, c.title, json!(null), cx);
                    }
                }
            }
        }
        cx.notify();
    }
}

impl DotDir {
    fn undo_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.directory(self.active).is_none() || self.has_dialog() {
            return;
        }
        let Some(group) = self.operation.undo_group() else {
            return self.error(tr_static!("undo-no-files"), cx);
        };
        let answer = w.prompt(
            PromptLevel::Info,
            tr_static!("undo-files"),
            Some(&group.preview()),
            &[
                PromptButton::cancel(crate::tr!("dialogs-render-modal-cancel")),
                PromptButton::new(crate::tr!("undo-files")),
            ],
            cx,
        );
        cx.spawn_in(w, async move |this, cx| {
            if matches!(answer.await, Ok(1)) {
                let _ = this.update(cx, |app, cx| {
                    let id = app.id();
                    if let Err(e) = app.operation.undo(id, group, app.update_imports) {
                        app.error(e, cx)
                    }
                });
            }
        })
        .detach();
    }
}
