use super::*;

impl DotDir {
    pub(super) fn create_text_document(
        &mut self,
        codec: crate::encoding::Codec,
        path: Location,
        text: String,
        hash: ContentHash,
        disk_revision: Option<DiskRevision>,
        remote_edit: Option<RemoteDocument>,
        readonly: bool,
        forced_text: bool,
        settings_draft_root: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let id = self.id();
        let detected_language = self.detect_language(&path, &text);
        let language = language_for(path.name_path());
        let cursor = self.workspace.restore_cursor(&SavedLocation::from(&path));
        let input = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .soft_wrap(false)
                .line_number(false)
                .default_value(text)
        });
        input.update(cx, |state, cx| {
            self.grammars
                .configure_as(path.name_path(), detected_language.as_deref(), state, cx)
        });
        if let Some(cursor) = cursor {
            input.update(cx, |editor, cx| cursor.restore(editor, cx));
        }
        let subscription = cx.subscribe_in(
            &input,
            window,
            move |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.typing_edit(id, window, cx);
                    // Bound the crash-loss interval even during continuous typing.
                    this.draft_due
                        .get_or_insert_with(|| Instant::now() + Duration::from_secs(1));
                }
                if matches!(event, InputEvent::Change)
                    && let Some(doc) = this.documents.get_mut(&id)
                {
                    let was_dirty = doc.dirty();
                    doc.version += 1;
                    doc.edited = true;
                    doc.reload_error = None;
                    doc.clear_diagnostic_decorations(cx);
                    if let Some(view) = &doc.inactive_view {
                        let text = input.read(cx).value();
                        view.input.update(cx, |editor, cx| {
                            let scroll = editor.scroll_offset();
                            editor.set_value(text, window, cx);
                            editor.set_scroll_offset(scroll, cx);
                        });
                    }
                    let text = input.read(cx).text().clone();
                    if doc.path.local().is_none() && !doc.readonly {
                        this.language_servers
                            .virtual_text(&doc.path, Some(text.clone()));
                    }
                    let history = input.read(cx).history_change().map(|(_, action)| action);
                    for buffer in &doc.services.buffers {
                        buffer.change_with_history(text.clone(), history);
                    }
                    if this.hover.is_for_document(id) && this.hover.clear() {
                        cx.notify();
                    }
                    // The editor redraws itself. Rebuild the surrounding
                    // panes only when their modified indicator changes.
                    if !was_dirty && doc.dirty() {
                        let mut pinned = false;
                        for tab in this.panes.iter_mut().flat_map(|pane| &mut pane.tabs) {
                            if matches!(tab.content, TabContent::Document(doc) if doc == id) {
                                pinned |= tab.preview;
                                tab.mark_edited();
                            }
                        }
                        if pinned {
                            this.persist(cx);
                        }
                        cx.notify();
                    }
                }
            },
        );
        let mut gutter = vcs_gutter::Gutter::default();
        gutter.attach(&input, cx);
        self.documents.register(Document {
            gutter_provider: Default::default(),
            gutter,
            draft_cache: Default::default(),
            id,
            path,
            input,
            inactive_view: None,
            diagnostics: DiagnosticDecorations::default(),
            vim: Default::default(),
            settings_draft_root,
            language_override: None,
            detected_language,
            untitled: None,
            forced_text,
            codec,
            save: document::SaveState::new(hash, 1),
            remote_edit,
            version: 1,
            readonly,
            line_wrap: Some(false),
            editor_options: Default::default(),
            line_numbers: false,
            edited: false,
            last_disk_revision: disk_revision,
            reload_error: None,
            services: Default::default(),
            editing: Default::default(),
            native_language: None,
            lsp_status: None,
            restricted_folder: None,
            _subscription: subscription,
        });
        id
    }
    pub(super) fn release_unused_documents(&mut self, cx: &App) {
        let used = self
            .panes
            .iter()
            .flat_map(|pane| &pane.tabs)
            .flat_map(|tab| {
                std::iter::once(&tab.content).chain(
                    tab.previous_preview
                        .as_ref()
                        .map(|previous| &previous.content),
                )
            })
            .filter_map(|content| match content {
                TabContent::Document(id) => Some(*id),
                _ => None,
            })
            .collect::<std::collections::HashSet<_>>();
        for document in self
            .documents
            .release_unused(&used, |id| self.extension_documents.retains(id))
        {
            self.workspace.remember_cursor(
                SavedLocation::from(&document.path),
                CursorPosition::capture(document.input.read(cx)),
            );
            if !document.readonly || document.services.primary().is_some() {
                self.language_servers.virtual_text(&document.path, None);
            }
        }
    }
    pub(super) fn has_tab_focus(&self, pane: usize, id: u64, window: &Window, cx: &App) -> bool {
        let tab = &self.panes[pane].tabs[self.panes[pane].active];
        if self.active != pane || self.has_dialog() || tab.id() != id {
            return false;
        }
        if tab.previous_preview.is_some() {
            return self.focus.contains_focused(window, cx);
        }
        match &tab.content {
            TabContent::Document(id) => self.documents.get(id).is_some_and(|document| {
                document
                    .input
                    .read(cx)
                    .focus_handle(cx)
                    .contains_focused(window, cx)
            }),
            TabContent::Media { view, .. } => {
                view.read(cx).focus_handle(cx).contains_focused(window, cx)
            }
            TabContent::Hex { view, .. } => {
                view.read(cx).focus_handle().contains_focused(window, cx)
            }
            _ => self.focus.contains_focused(window, cx),
        }
    }

    pub(super) fn install_content(
        &mut self,
        pane: usize,
        content: TabContent,
        target: FileTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.install_content_with_focus(pane, content, target, true, window, cx);
    }

    pub(super) fn install_content_with_focus(
        &mut self,
        pane: usize,
        content: TabContent,
        target: FileTab,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = target.existing() {
            let refocus = self.has_tab_focus(pane, id, window, cx);
            if let Some(tab) = self.panes[pane].tabs.iter_mut().find(|tab| tab.id() == id) {
                if !matches!(content, TabContent::Media { .. }) {
                    tab.previous_preview = None;
                }
                tab.content = content;
                tab.pending_view = None;
            }
            self.release_unused_documents(cx);
            if refocus {
                self.focus_pane(pane, window, cx);
            }
            cx.notify();
            return;
        }
        let existing =
            self.panes[pane]
                .tabs
                .iter()
                .position(|tab| match (&tab.content, &content) {
                    (TabContent::Document(existing), TabContent::Document(id)) => existing == id,
                    (TabContent::Image { path: existing, .. }, TabContent::Image { path, .. })
                    | (TabContent::Media { path: existing, .. }, TabContent::Media { path, .. })
                        if matches!(
                            target,
                            FileTab::Preview { .. }
                                | FileTab::ByteMatch(_)
                                | FileTab::OppositeEdit { .. }
                        ) =>
                    {
                        existing == path
                    }
                    (
                        TabContent::Hex {
                            path: existing_path,
                            view: existing,
                            ..
                        },
                        TabContent::Hex { path, view, .. },
                    ) => {
                        existing_path == path
                            && existing.read(cx).readonly == view.read(cx).readonly
                    }
                    _ => false,
                });
        let tab = if matches!(content, TabContent::Document(_)) {
            Tab::with_id(self.id(), content)
        } else {
            Tab::new(content)
        };
        if matches!(
            target,
            FileTab::Preview { .. } | FileTab::ByteMatch(_) | FileTab::OppositeEdit { .. }
        ) {
            let after = match target {
                FileTab::Preview { after } => after,
                _ => None,
            };
            let dirty = self
                .file_changes(&tab.content, cx)
                .is_some_and(|(_, _, dirty)| dirty);
            self.panes[pane].show_file_preview(tab, existing, dirty, after);
            if let FileTab::OppositeEdit { source } = target {
                let panel = &mut self.panes[pane];
                panel.tabs[panel.active].opposite_file = Some(OppositeFile {
                    source,
                    modified: dirty,
                });
            }
            self.release_unused_documents(cx);
        } else if let Some(index) = existing {
            self.panes[pane].tabs[index].make_permanent();
            self.panes[pane].active = index;
        } else {
            self.panes[pane].insert_after_active(tab);
        }
        let panel = &mut self.panes[pane];
        let tab = &mut panel.tabs[panel.active];
        if matches!(tab.content, TabContent::Document(_)) {
            // Direct opens (including an already open F3/F4 target) start fresh.
            // Only an explicit jump or traversal carries a trail across the read.
            tab.navigation = self.pending_navigation[pane]
                .take()
                .filter(|(request, _)| *request == self.open_request[pane])
                .map(|(_, history)| history)
                .unwrap_or_default();
        }
        if focus {
            self.focus_pane(pane, window, cx);
        }
        self.persist(cx);
    }

    pub(super) fn hex_content(
        &self,
        id: u64,
        path: Location,
        buffer: Entity<HexBuffer>,
        readonly: bool,
        mode: ByteViewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TabContent {
        let readonly = readonly || path.local().is_none();
        let view =
            cx.new(|cx| HexView::new(buffer.clone(), readonly, mode, self.palette, window, cx));
        let subscription = cx.observe(&buffer, move |this, buffer, cx| {
            if !readonly
                && buffer.read(cx).dirty()
                && let Some((pane, index)) = this.tab_position(id)
                && this.panes[pane].tabs[index].preview
            {
                this.panes[pane].tabs[index].mark_edited();
                this.persist(cx);
            }
            cx.notify();
        });
        TabContent::Hex {
            id,
            path,
            view,
            _subscription: subscription,
        }
    }
}
