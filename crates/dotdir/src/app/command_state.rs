use super::*;

impl DotDir {
    pub fn filtered_commands(
        &self,
        window: &Window,
        cx: &App,
    ) -> Vec<(String, String, &'static str)> {
        let query = self.dialog_input.read(cx).value().to_lowercase();
        let state = self.command_state(cx);
        let values = self.vscode_context(window, cx);
        COMMANDS
            .iter()
            .filter(|command| command.available(&state))
            .filter(|c| {
                !matches!(c.id, "left-panel-menu" | "right-panel-menu" | "escape")
                    && crate::commands::panel::PanelCommand::parse(c.id)
                        .is_none_or(|command| command.in_palette())
            })
            .map(|c| {
                let original = self.panel_action_title(c.id).unwrap_or(c.title(&state));
                let title = match c.id {
                    "configure-display-language" => crate::tr!("language-command"),
                    "source-control" => crate::tr!("scm-open"),
                    "git-auto-fetch" => crate::tr!("scm-configure-fetch"),
                    _ => crate::translated_actions::title(original).to_owned(),
                };
                let alias = (title != original).then_some(original);
                (c.id.to_string(), title, "", alias)
            })
            .chain(self.native_services.panels().map(|(s, title)| {
                (
                    format!("panel:{}", s.id),
                    title.to_owned(),
                    tr_static!("extension-kind"),
                    None,
                )
            }))
            .chain(
                self.script_commands()
                    .filter(|(_, cmd)| cmd.in_palette(&values))
                    .map(|(_, cmd)| {
                        (
                            cmd.id.clone(),
                            cmd.title.clone(),
                            tr_static!("extension-kind"),
                            cmd.original_title.as_deref(),
                        )
                    }),
            )
            .chain(self.extensions.iter().flat_map(|e| {
                e.contributions
                    .iter()
                    .filter(move |c| {
                        c.viewer.is_none() && !self.declared_script_command(&e.manifest.id, &c.id)
                    })
                    .map(|c| {
                        (
                            c.id.clone(),
                            c.title.clone(),
                            tr_static!("extension-kind"),
                            None,
                        )
                    })
            }))
            .chain(
                self.vscode_commands()
                    .filter(|(_, cmd)| cmd.in_palette(&values))
                    .map(|(_, command)| {
                        (
                            command.id.clone(),
                            command.title.clone(),
                            "VS Code",
                            command.original_title.as_deref(),
                        )
                    }),
            )
            .chain(
                self.active_document()
                    .and_then(|id| self.documents.get(&id))
                    .filter(|d| !d.readonly && !d.saving())
                    .into_iter()
                    .flat_map(|doc| {
                        self.editor_snippets
                            .iter()
                            .filter(move |(_, s)| s.language == doc.editor_language())
                            .map(|(key, s)| {
                                (
                                    key.clone(),
                                    crate::tr!(
                                        "editor-insert-snippet",
                                        name = s.label.clone(),
                                        prefix = s.prefix.clone()
                                    ),
                                    tr_static!("extension-kind"),
                                    Some("Insert Snippet"),
                                )
                            })
                    }),
            )
            .filter(|(id, title, _, original)| {
                let id = id.to_lowercase();
                let title = title.to_lowercase();
                let original = original.map(str::to_lowercase);
                query.split_whitespace().all(|q| {
                    title.contains(q)
                        || id.contains(q)
                        || original.as_ref().is_some_and(|title| title.contains(q))
                })
            })
            .map(|(id, title, source, _)| (id, title, source))
            .collect()
    }
    pub fn command_state(&self, cx: &App) -> CommandState {
        let tab = self.panes[self.active]
            .tabs
            .get(self.panes[self.active].active)
            .map(|tab| &tab.content);
        let directory = self.directory(self.active).filter(|_| self.panels_visible);
        let entry = directory.and_then(Directory::focused);
        let document = self
            .active_document()
            .and_then(|id| self.documents.get(&id));
        let supports = |test: fn(&lsp::EditorProviders) -> bool| {
            document.is_some_and(|d| {
                d.services
                    .buffers
                    .iter()
                    .any(|b| test(&b.providers.borrow()))
            })
        };
        let editable = document.filter(|d| !d.readonly && !d.saving());
        let location = self.pane_location(self.active);
        CommandState {
            source_control_provider: self
                .native_services
                .matching(crate::native_package::Capability::SourceControl)
                .next()
                .is_some(),
            auto_fetch_setting: self.config_catalog.properties.contains_key("git.autofetch"),
            remote_provider: self.has_remote_provider(),
            saved_connections: !self.settings.remote_connections.is_empty(),
            panel_actions: self.listing(self.active).map_or([false; 4], |l| {
                crate::commands::ROW_COMMANDS.map(|id| l.row_command(id).is_some())
            }),
            listing: self.listing(self.active).is_some(),
            registered_panel: self
                .listing(self.active)
                .is_some_and(|l| l.native_owner.is_some()),
            collect_results: matches!(tab,Some(TabContent::References(page)) if page.has_results()),
            temp: self.temp(self.active).is_some(),
            file_listing: self.file_listing(self.active).is_some(),
            temp_entry: self
                .file_listing(self.active)
                .and_then(|l| l.focused_original())
                .is_some(),
            temp_destination: self.temp(1 - self.active).is_some(),
            real_destination: self.directory(1 - self.active).is_some(),
            temp_editable: self.file_listing(self.active).is_some_and(|l| {
                let Some(p) = l.focused_original() else {
                    return false;
                };
                !l.rows[l.cursor].folder
                    && (p.local().is_some() || p.editable() || self.can_edit_remote_document(p))
            }),
            panels_visible: self.panels_visible,
            directory: directory.is_some(),
            archive: matches!(location, Location::Archive { .. }),
            archive_editable: entry.is_some_and(|entry| {
                entry.path.archive_member().is_some() && entry.path.editable() && !entry.symlink
            }),
            archive_writable: matches!(location, Location::Archive { .. }) && location.editable(),
            opposite_archive_writable: self.opposite_archive_destination().is_some(),
            archive_creation: ARCHIVE_FORMATS.creators().next().is_some(),
            provider: matches!(location, Location::Provider(_)),
            remote_download: matches!(&location, Location::Provider(path)
                if self.filesystems.can_upload_to(path)),
            remote_editable: entry.is_some_and(|entry| self.can_edit_remote_document(&entry.path)),
            remote_create_file: matches!(&location, Location::Provider(path)
                if self.filesystems.can_create_remote_file(path)),
            entry: entry.is_some(),
            deleted_entry: directory
                .and_then(Directory::cursor_entry)
                .is_some_and(|e| e.deleted),
            previous_column: self.settings.presentation(self.active) == Presentation::Columns
                && self
                    .browser(self.active)
                    .is_some_and(|browser| browser.active > 0),
            real_entry: entry.is_some_and(|entry| !entry.parent),
            shell_file: self.selected_shell_file().is_some(),
            folder_entry: self.focused_folder(self.active).is_some(),
            file: entry.is_some_and(|entry| !entry.directory && !entry.parent),
            byte_viewer: self.panels_visible
                && self
                    .active_hex()
                    .is_some_and(|(_, view)| view.read(cx).readonly),
            items: directory.is_some_and(|d| d.entries.iter().any(|e| !e.parent)),
            selection: directory
                .is_some_and(|d| !d.marked.is_empty() || d.focused().is_some_and(|e| !e.parent)),
            file_tab: self.active_file_path().is_some(),
            parent: directory.is_some_and(|d| d.path.parent().is_some()),
            can_save: self.panels_visible
                && (matches!(self.panes[self.active].tabs.get(self.panes[self.active].active).map(|t| &t.content),Some(TabContent::Custom(v)) if v.editable)
                    || document.is_some_and(|d| !d.readonly && !d.saving())
                    || self.active_hex().is_some_and(|(_, view)| {
                        let view = view.read(cx);
                        !view.readonly && !view.buffer.read(cx).saving
                    })),
            navigate_back: self.can_navigate(true),
            navigate_forward: self.can_navigate(false),
            line_wrap: document.and_then(|doc| doc.line_wrap),
            show_keystrokes: self.keystrokes.enabled,
            inlay_hints: supports(|p| p.inlay_hints),
            signature_help: supports(|p| p.signature_help) && editable.is_some(),
            document_symbols: supports(|p| p.document_symbols)
                || document.is_some_and(|d| {
                    self.native_services
                        .grammars
                        .contains_key(d.editor_language())
                }),
            workspace_symbols: supports(|p| p.workspace_symbols),
            document_colors: supports(|p| p.document_colors),
            call_hierarchy: supports(|p| p.call_hierarchy),
            type_hierarchy: supports(|p| p.type_hierarchy),
            references: supports(|p| p.references),
            implementation: supports(|p| p.implementation),
            declaration: supports(|p| p.declaration),
            type_definition: supports(|p| p.type_definition),
            rename_symbol: supports(|p| p.rename) && document.is_some_and(|d| !d.readonly),
            native_language: document.is_some_and(|d| {
                d.services.buffers.iter().any(|b| {
                    self.config_catalog
                        .native_languages
                        .get(b.extension_id())
                        .is_some()
                })
            }),
            organize_imports: editable.is_some_and(|d| {
                d.services
                    .buffers
                    .iter()
                    .any(|b| b.supports_source("source.organizeImports"))
            }),
            sort_imports: editable.is_some_and(|d| {
                d.services
                    .buffers
                    .iter()
                    .any(|b| b.supports_source("source.sortImports"))
            }),
            remove_unused_imports: editable.is_some_and(|d| {
                d.services
                    .buffers
                    .iter()
                    .any(|b| b.supports_source("source.removeUnusedImports"))
            }),
            format_document: editable.is_some_and(|d| self.formatter(d, false).is_some()),
            format_selection: editable.is_some_and(|d| {
                !d.input.read(cx).selected_range().is_empty() && self.formatter(d, true).is_some()
            }),
            language_server: document.is_some_and(|d| d.services.primary().is_some()),
            has_tab: self.panels_visible
                && tab.is_some_and(|t| !matches!(t, TabContent::Welcome { .. })),
            multiple_tabs: self.panels_visible && self.panes[self.active].tabs.len() > 1,
            preview: self.preview_target().is_some(),
            operation_idle: self.operation.active().is_none() && self.saving_file.is_none(),
            media: match tab {
                Some(TabContent::Media { view, .. }) if self.panels_visible => {
                    Some(view.read(cx).command_state())
                }
                _ => None,
            },
        }
    }
    pub fn command_available(&self, id: &str, window: &Window, cx: &App) -> bool {
        if let Some(command) = COMMANDS.iter().find(|command| command.id == id) {
            return command.available(&self.command_state(cx));
        }
        if let Some(owner) = id.strip_prefix("panel:") {
            return self.native_services.panels().any(|(s, _)| s.id == owner);
        }
        if id.starts_with("quickjs:") {
            let values = self.vscode_context(window, cx);
            return self
                .script_commands()
                .any(|(_, cmd)| cmd.id == id && cmd.enabled.test(&values));
        }
        if id.starts_with("vscode:") {
            let values = self.vscode_context(window, cx);
            return self
                .vscode_commands()
                .any(|(_, cmd)| cmd.id == id && cmd.enabled.test(&values));
        }
        // API v1 extension commands are global; viewer registrations aren't
        // executable commands. They still obey the shared modal execution gate.
        self.extensions.iter().any(|extension| {
            extension.contributions.iter().any(|command| {
                command.id == id
                    && command.viewer.is_none()
                    && !self.declared_script_command(&extension.manifest.id, id)
            })
        })
    }
}
