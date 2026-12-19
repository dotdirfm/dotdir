use super::*;

impl Document {
    pub(super) fn protected_on_close(&self, keep: bool) -> bool {
        keep && self.recoverable()
    }

    pub(super) fn recovery_draft(&self, keep: bool, cx: &App) -> Option<SavedTab> {
        if !self.dirty() || !self.protected_on_close(keep) {
            return None;
        }
        let input = self.input.read(cx);
        let mut cache = self.draft_cache.borrow_mut();
        if cache.as_ref().is_none_or(|(v, _)| *v != self.version) {
            *cache = Some((self.version, input.value().to_string().into()));
        }
        Some(SavedTab::Draft(Box::new(workspace::TextDraft {
            id: self.id,
            target: match (&self.path, &self.untitled) {
                (Location::Local(path), None) => workspace::DraftTarget::Local(path.clone()),
                (Location::Provider(path), Some((uri, language))) => {
                    workspace::DraftTarget::Untitled {
                        path: path.clone(),
                        uri: uri.clone(),
                        language: language.clone(),
                    }
                }
                _ => return None,
            },
            codec: self.codec,
            saved: self.saved(),
            settings_root: self.settings_draft_root.clone(),
            language: self.language_override.clone(),
            forced_text: self.forced_text,
            cursor: CursorPosition::capture(input),
            text: cache.as_ref().unwrap().1.clone(),
        })))
    }
    fn recoverable(&self) -> bool {
        !self.readonly
            && matches!(
                (&self.path, &self.untitled),
                (Location::Local(_), None) | (Location::Provider(_), Some(_))
            )
    }
}

impl DotDir {
    pub(super) fn hot_exit(&self) -> &str {
        self.settings
            .vscode
            .configuration
            .get("files.hotExit")
            .and_then(|v| v.as_str())
            .unwrap_or("onExit")
    }
    pub(super) fn keep_on_window_close(&self) -> bool {
        match self.hot_exit() {
            "off" => false,
            "onExitAndWindowClose" => true,
            _ => self.workspace.other_windows(self.window_id).is_empty(),
        }
    }
    pub(super) fn has_unprotected_changes(&self, keep: bool, cx: &App) -> bool {
        self.panes.iter().flat_map(|p| &p.tabs).any(|tab| {
            if let TabContent::Document(id) = tab.content
                && self
                    .documents
                    .get(&id)
                    .is_some_and(|doc| doc.protected_on_close(keep))
            {
                return false;
            }
            self.file_changes(&tab.content, cx)
                .is_some_and(|(_, _, dirty)| dirty)
        })
    }
    pub(super) fn draft_tab(&self, tab: &Tab, cx: &App) -> Option<SavedTab> {
        let TabContent::Document(id) = tab.content else {
            return None;
        };
        let doc = self.documents.get(&id)?;
        doc.recovery_draft(self.hot_exit() != "off", cx)
    }
    pub(super) fn restore_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut restored = std::collections::HashMap::new();
        for pane in 0..self.panes.len() {
            for index in 0..self.panes[pane].tabs.len() {
                let Some(d) = self.panes[pane].tabs[index].draft.take() else {
                    continue;
                };
                let id = if let Some(&id) = restored.get(&d.id) {
                    id
                } else {
                    // Never require the original file to exist. Its saved hash remains the
                    // conflict baseline even if another program changed it during shutdown.
                    let (path, untitled) = match d.target {
                        workspace::DraftTarget::Local(path) => (Location::Local(path), None),
                        workspace::DraftTarget::Untitled {
                            path,
                            uri,
                            language,
                        } => (Location::Provider(path), Some((uri, language))),
                    };
                    let id = self.create_text_document(
                        d.codec,
                        path,
                        d.text.to_string(),
                        d.saved,
                        None,
                        None,
                        false,
                        d.forced_text,
                        d.settings_root,
                        window,
                        cx,
                    );
                    let doc = self.documents.get_mut(&id).unwrap();
                    doc.invalidate_saved_version();
                    doc.edited = true;
                    doc.untitled = untitled;
                    doc.language_override = d.language;
                    doc.draft_cache.replace(Some((doc.version, d.text)));
                    doc.input
                        .update(cx, |editor, cx| d.cursor.restore(editor, cx));
                    restored.insert(d.id, id);
                    id
                };
                self.panes[pane].tabs[index].content = TabContent::Document(id);
            }
        }
        if !restored.is_empty() {
            self.status = crate::tr!(
                "recovery-restore-drafts-unsaved-drafts-restored",
                count = restored.len()
            );
        }
    }
}
