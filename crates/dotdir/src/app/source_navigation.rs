use super::*;

impl DotDir {
    pub(crate) fn open_source_location(
        &mut self,
        pane: usize,
        path: PathBuf,
        position: Option<lsp_types::Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_source_at(pane, path.into(), position, window, cx);
    }

    pub(super) fn virtual_editor(
        &self,
        name: &str,
        text: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        let path = Path::new(name);
        let input = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language_for(path))
                .soft_wrap(false)
                .line_number(false)
                .default_value(text)
        });
        input.update(cx, |state, cx| self.grammars.configure(path, state, cx));
        input
    }

    pub(super) fn show_virtual_document(
        &mut self,
        source: u64,
        doc: lsp::VirtualDocument,
        subscription: lsp::VirtualSubscription,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if self
            .documents
            .get(&source)?
            .services
            .session(subscription.session)
            .is_none()
        {
            return None;
        }
        let source_pane = [self.active, 1 - self.active].into_iter().find(|&p| {
            let pane = &self.panes[p];
            pane.tabs
                .get(pane.active)
                .is_some_and(|tab| matches!(tab.content, TabContent::Document(id) if id == source))
        })?;
        let source_tab = self.panes[source_pane].tabs[self.panes[source_pane].active].id();
        let pane = match doc.column {
            -2 => 1 - source_pane,
            1 => 0,
            2 => 1,
            _ => source_pane,
        };
        let tabs = &self.panes[pane].tabs;
        let existing = tabs
            .iter()
            .enumerate()
            .find_map(|(i, tab)| match &tab.content {
                TabContent::Virtual {
                    uri,
                    subscription: Some(owner),
                    input,
                    ..
                } if *uri == doc.uri && owner.session == subscription.session => {
                    Some((i, input.clone()))
                }
                _ => None,
            });
        let existing_index = existing.as_ref().map(|(i, _)| *i);
        let slot =
            existing_index.or_else(|| tabs.iter().position(|tab| doc.preview && tab.preview));
        let id = slot
            .map(|i| self.panes[pane].tabs[i].id())
            .unwrap_or_else(|| self.id());
        let input = if let Some((_, input)) = existing {
            input.update(cx, |editor, cx| {
                if editor.value().as_ref() != doc.text {
                    let cursor = CursorPosition::capture(editor);
                    editor.set_value(doc.text, window, cx);
                    cursor.restore(editor, cx);
                }
            });
            input
        } else {
            self.virtual_editor(&doc.name, doc.text.into(), window, cx)
        };
        if let Some(range) = doc.selection {
            input.update(cx, |editor, cx| {
                let text = editor.text();
                let offset =
                    |position| text.position_to_offset(&lsp::editor_position(text, position));
                editor.set_selected_range(offset(range.start)..offset(range.end), cx);
            });
        }
        let content = TabContent::Virtual {
            id,
            uri: doc.uri,
            name: doc.name,
            input,
            subscription: Some(Rc::new(subscription)),
        };
        let mut tab = Tab::new(content);
        tab.preview =
            doc.preview && existing_index.is_none_or(|i| self.panes[pane].tabs[i].preview);
        if tab.preview && pane != source_pane {
            tab.preview_source = Some(source_tab);
        }
        if let Some(i) = slot {
            self.panes[pane].tabs[i] = tab;
            self.panes[pane].active = i;
        } else {
            self.panes[pane].insert_after_active(tab);
        }
        if doc.preview && pane == source_pane {
            let selected = self.panes[pane].active;
            self.panes[pane].activate_preview(selected, Some(source_tab));
        }
        self.release_unused_documents(cx);
        if !doc.preserve_focus || pane == source_pane {
            self.focus_pane(pane, window, cx);
        }
        cx.notify();
        Some(pane + 1)
    }

    pub(super) fn open_definition_preview(
        &mut self,
        pane: usize,
        path: Location,
        position: Option<lsp_types::Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_position_preview(pane, path, position, PositionSource::Definition, window, cx);
    }
    pub(super) fn open_position_preview(
        &mut self,
        pane: usize,
        path: Location,
        position: Option<lsp_types::Position>,
        source: PositionSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = match path {
            Location::Local(path) => Location::Local(path.canonicalize().unwrap_or(path)),
            path => path,
        };
        // F4 after F3 must acquire an editable remote snapshot. Never replace
        // an existing editable document, which may have an unsaved draft.
        let edit_remote = matches!(
            &source,
            PositionSource::RemoteResult {
                readonly: false,
                ..
            }
        );
        if !edit_remote && self.jump_in_active_document(pane, &path, position, window, cx) {
            return;
        }
        self.keep_entry_for_navigation(pane);
        // Clicking an inactive results pane can leave the destination editor
        // focused. It is still a result visit, not a definition from that editor.
        let view_only = matches!(&source, PositionSource::RemoteResult { readonly: true, .. });
        let (encoding, history, after) = match source {
            PositionSource::Definition => {
                (None, self.document_history(cx), self.preview_origin(pane))
            }
            PositionSource::Result(encoding) | PositionSource::RemoteResult { encoding, .. } => {
                (encoding, Default::default(), None)
            }
        };
        let existing = self.panes[pane].tabs.iter().position(|tab| {
            matches!(tab.content, TabContent::Document(id) if self.documents[&id].path == path && !(edit_remote && self.documents[&id].readonly))
        });
        let index = if let Some(index) = existing.or_else(|| {
            self.panes[pane]
                .tabs
                .iter()
                .position(Tab::is_definition_preview)
        }) {
            index
        } else {
            let id = self.id();
            let mut tab = Tab::new(TabContent::Pending {
                id,
                path: None,
                error: None,
            });
            tab.preview = true;
            self.panes[pane].insert_after_active(tab);
            self.panes[pane].active
        };
        let index = if after.is_some() {
            self.panes[pane].activate_preview(index, after);
            self.panes[pane].active
        } else {
            index
        };
        self.panes[pane].tabs[index].navigation = history;
        if existing.is_some() {
            self.panes[pane].tabs[index].source_position = position;
            self.release_unused_documents(cx);
            self.set_tab(pane, index, window, cx);
            return;
        }
        let tab = &mut self.panes[pane].tabs[index];
        tab.opposite_file = None;
        tab.begin_preview_load(Some(path.clone()), 0, Instant::now());
        tab.source_position = position;
        let id = tab.id();
        self.release_unused_documents(cx);
        self.set_tab(pane, index, window, cx);
        // Archive rewrites currently encode text as UTF-8. Keep other encodings read-only.
        let readonly = view_only || (encoding.is_some() && path.archive_source().is_some());
        let target = encoding.map_or(FileTab::Existing(id), |e| FileTab::EncodedPreview(id, e));
        self.open_document_into(pane, path, readonly, target, window, cx);
    }

    pub(super) fn open_source_at(
        &mut self,
        pane: usize,
        path: Location,
        position: Option<lsp_types::Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = match path {
            Location::Local(path) => Location::Local(path.canonicalize().unwrap_or(path)),
            path => path,
        };
        if self.jump_in_active_document(pane, &path, position, window, cx) {
            return;
        }
        if position.is_some() {
            self.panes[pane].opening.pending_navigation =
                Some((self.panes[pane].request() + 1, self.document_history(cx)));
        }
        self.open_document_into(pane, path.clone(), false, FileTab::Permanent, window, cx);
        if let Some(position) = position {
            let selected = &self.panes[pane].tabs[self.panes[pane].active];
            if let TabContent::Document(id) = selected.content
                && self.documents[&id].path == path
            {
                self.reveal_source_position(id, position, window, cx);
            } else {
                self.panes[pane].opening.source_jump = Some((self.panes[pane].request(), position));
            }
        }
    }

    pub(super) fn reveal_source_position(
        &mut self,
        id: u64,
        position: lsp_types::Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(doc) = self.documents.get_mut(&id) {
            let centered = doc.input.update(cx, |editor, cx| {
                let position = lsp::editor_position(editor.text(), position);
                editor.unfold_at(position, cx);
                editor.set_cursor_position(position, window, cx);
                let offset = editor.text().position_to_offset(&position);
                editor.reveal_offsets(offset..offset, 1, cx)
            });
            // A new preview may not have a viewport yet. Retry through the
            // same post-layout path used by TextEditor.revealRange(InCenter).
            doc.editor_options.reveal =
                (!centered).then_some((lsp_types::Range::new(position, position), 1));
        }
    }
}
