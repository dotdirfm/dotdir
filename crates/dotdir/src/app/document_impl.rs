use super::*;

impl Document {
    pub(crate) fn requested_language(&self) -> Option<&str> {
        self.language_override
            .as_deref()
            .or(self.detected_language.as_deref())
    }
    pub(crate) fn vim_label(&self) -> &'static str {
        self.vim.label()
    }

    pub(crate) fn deleted_on_disk(&self) -> bool {
        self.path.local().is_some()
            && matches!(
                self.last_disk_revision,
                Some(Err(std::io::ErrorKind::NotFound))
            )
    }

    pub(super) fn can_reload(&self) -> bool {
        !self.edited && !self.saving()
    }

    pub(super) fn reload(&mut self, update: TextUpdate, window: &mut Window, cx: &mut App) {
        let TextUpdate {
            text,
            hash,
            appended_lines,
        } = update;
        let text: SharedString = text.into();
        for editor in std::iter::once(&self.input).chain(self.inactive_editor()) {
            editor.update(cx, |editor, cx| {
                let cursor = CursorPosition::capture(editor);
                let last = editor.text().offset_to_position(editor.text().len()).line;
                let last_content_line = if editor.text().line_len(last as usize) == 0 {
                    last.saturating_sub(1)
                } else {
                    last
                };
                let follow = appended_lines
                    && editor.selected_range().is_empty()
                    && editor.cursor_position().line >= last_content_line;
                editor.set_value(text.clone(), window, cx);
                if follow {
                    let end = editor.text().len();
                    editor.set_selected_range(end..end, cx);
                    cursor.restore_scroll(editor, cx);
                    editor.set_scroll_y_f64(-f64::from(f32::MAX), cx);
                } else {
                    cursor.restore(editor, cx);
                }
            });
        }
        self.save.set_saved(hash);
        self.publish_text(cx);
        self.clear_diagnostic_decorations(cx);
    }

    pub(super) fn enable_editing(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.untitled.is_some() || self.path.editable() || self.remote_edit.is_some(),
            "The remote server did not provide a usable ETag for editing."
        );
        self.readonly = false;
        Ok(())
    }

    pub(crate) fn inactive_editor(&self) -> Option<&Entity<EditorState>> {
        self.inactive_view.as_ref().map(|view| &view.input)
    }

    pub(super) fn diagnostic_styles(&self, cx: &App) -> DiagnosticStyles {
        self.services
            .primary()
            .and_then(|buffer| {
                let diagnostics = buffer.diagnostics();
                diagnostics
                    .as_ref()
                    .map(|set| DiagnosticStyles::new(self.input.read(cx).text(), set, cx))
            })
            .unwrap_or_default()
    }

    pub(super) fn refresh_diagnostic_decorations(&mut self, cx: &mut App) {
        let styles = self.diagnostic_styles(cx);
        if let Some(view) = &mut self.inactive_view {
            view.diagnostics.set(&view.input, styles.clone(), cx);
        }
        self.diagnostics.set(&self.input, styles, cx);
    }

    pub(super) fn clear_diagnostic_decorations(&mut self, cx: &mut App) {
        self.diagnostics.clear(cx);
        if let Some(view) = &mut self.inactive_view {
            view.diagnostics.clear(cx);
        }
    }

    pub(super) fn clear_language_server(&mut self, status: Option<String>, cx: &mut App) {
        self.services.clear();
        self.refresh_editing(cx);
        self.restricted_folder = None;
        self.lsp_status = status;
        self.input.update(cx, |state, cx| {
            state.dismiss_lsp_overlays(cx);
            let lsp = state.lsp_mut();
            lsp.completion_provider = None;
            lsp.hover_provider = None;
            lsp.definition_provider = None;
            lsp.code_action_providers.clear();
            lsp.show_definition = None;
            cx.notify();
        });
        self.clear_diagnostic_decorations(cx);
    }

    pub fn dirty(&self) -> bool {
        self.save.dirty(self.version, self.readonly)
    }

    pub(crate) fn saved(&self) -> ContentHash {
        self.save.saved()
    }

    pub(crate) fn saving(&self) -> bool {
        self.save.saving()
    }

    pub(crate) fn claim_save(&mut self) -> bool {
        self.save.claim()
    }

    pub(crate) fn release_save(&mut self) {
        self.save.release();
    }

    pub(crate) fn cancel_save(&mut self) {
        self.save.cancel();
    }

    pub(crate) fn fail_save(&mut self) {
        self.save.fail();
    }

    pub(crate) fn invalidate_saved_version(&mut self) {
        self.save.invalidate();
    }

    pub(super) fn reconcile_saved_text(&mut self, cx: &App) -> bool {
        if !self.dirty() {
            return false;
        }
        let text = self.input.read(cx).text();
        let matches = crate::workspace::text::matches_saved(text, self.codec, self.saved());
        self.save.reconcile(self.version, matches)
    }

    /// Apply a successful write. Path retargeting, draft cleanup and baseline
    /// reconciliation are document state; the caller keeps LSP, status and
    /// focus effects.
    pub(super) fn complete_save(
        &mut self,
        target: Location,
        version: u64,
        saved: ContentHash,
        remote_edit: Option<RemoteDocument>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let previous = self.saved();
        if self.path != target {
            self.shared_text = None;
        }
        self.save.commit(version, saved);
        retarget_document(&mut self.path, &mut self.untitled, target);
        self.settings_draft_root = None;
        self.draft_cache.replace(None);
        self.remote_edit = remote_edit;
        // An edit and its Undo can both finish while a save is pending.
        self.reconcile_saved_text(cx);
        self.edited = self.dirty();
        self.last_disk_revision = None;
        self.commit_shared_save(previous, window, cx);
    }
}

/// Move a saved document to its new target, dropping an untitled marker.
/// Returns whether the target changed. UI effects stay with the caller.
fn retarget_document(
    path: &mut Location,
    untitled: &mut Option<(String, String)>,
    target: Location,
) -> bool {
    if *path == target {
        return false;
    }
    *path = target;
    *untitled = None;
    true
}

#[cfg(test)]
mod tests {
    // Import explicitly. A glob from the parent module brings GPUI's `test`
    // macro into scope, which shadows Rust's built-in #[test] during macro
    // expansion and recurses inside `#[gpui_kit::test]`.
    use super::retarget_document;
    use crate::app::Document;
    use crate::app::vcs_gutter::Gutter;
    use crate::archive::Location;
    use crate::diagnostics::DiagnosticDecorations;
    use crate::document::{ContentHash, SaveState};
    use crate::filesystems::ProviderPath;
    use gpui_kit::component::input::EditorState;
    use gpui_kit::{
        AppContext as _, Context, IntoElement, Render, Subscription, TestAppContext, Window, div,
    };

    struct Harness {
        document: Document,
    }
    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn document(
        window: &mut Window,
        cx: &mut Context<Harness>,
        path: Location,
        untitled: Option<(String, String)>,
        text: &str,
    ) -> Document {
        let input = cx.new(|cx| EditorState::new(window, cx).default_value(text.to_string()));
        Document {
            shared_text: None,
            gutter: Gutter::default(),
            gutter_provider: Default::default(),
            draft_cache: Default::default(),
            id: 1,
            path,
            input,
            inactive_view: None,
            diagnostics: DiagnosticDecorations::default(),
            vim: Default::default(),
            codec: Default::default(),
            save: SaveState::new(ContentHash::new(text.as_bytes()), 1),
            settings_draft_root: None,
            language_override: None,
            detected_language: None,
            untitled,
            remote_edit: None,
            version: 1,
            readonly: false,
            forced_text: false,
            line_wrap: None,
            editor_options: Default::default(),
            line_numbers: false,
            edited: false,
            last_disk_revision: None,
            reload_error: None,
            services: Default::default(),
            editing: Default::default(),
            native_language: None,
            lsp_status: None,
            restricted_folder: None,
            _subscription: Subscription::new(|| {}),
        }
    }

    #[::core::prelude::v1::test]
    fn save_completion_retargets_to_a_new_path() {
        let mut path = Location::Local("/tmp/old.txt".into());
        let mut untitled = Some(("untitled:Untitled-1".into(), "plaintext".into()));
        let target = Location::Local("/tmp/new.txt".into());
        assert!(retarget_document(&mut path, &mut untitled, target.clone()));
        assert_eq!(path, target);
        assert!(untitled.is_none());
        assert!(!retarget_document(&mut path, &mut untitled, target));
        assert!(untitled.is_none());
    }

    #[gpui_kit::test]
    fn extension_selections_are_directional_versioned_and_atomic(cx: &mut TestAppContext) {
        cx.add_window(|window, cx| {
            let doc = document(
                window,
                cx,
                Location::Local("sample.txt".into()),
                None,
                "a😀bcdef",
            );
            let range = |a, b| {
                lsp_types::Range::new(
                    lsp_types::Position::new(0, a),
                    lsp_types::Position::new(0, b),
                )
            };
            assert!(doc.apply_selections(doc.version, &[range(3, 0), range(4, 5)], cx));
            assert_eq!(doc.input.read(cx).selection_offsets(), vec![(5, 0), (6, 7)]);
            assert!(!doc.apply_selections(doc.version + 1, &[range(0, 0)], cx));
            assert!(!doc.apply_selections(doc.version, &[range(1, 1), range(3, 99)], cx));
            assert_eq!(doc.input.read(cx).selection_offsets(), vec![(5, 0), (6, 7)]);
            Harness { document: doc }
        });
    }

    #[gpui_kit::test]
    fn missing_dirty_document_keeps_its_buffer(cx: &mut TestAppContext) {
        cx.add_window(|window, cx| {
            let mut doc = document(
                window,
                cx,
                Location::Local("draft.txt".into()),
                None,
                "unsaved",
            );
            doc.edited = true;
            doc.last_disk_revision = Some(Err(std::io::ErrorKind::PermissionDenied));
            assert!(!doc.deleted_on_disk());
            doc.last_disk_revision = Some(Err(std::io::ErrorKind::NotFound));
            assert!(doc.deleted_on_disk());
            assert!(!doc.can_reload());
            doc.last_disk_revision = None;
            assert!(!doc.deleted_on_disk());
            assert_eq!(doc.input.read(cx).text().to_string(), "unsaved");
            Harness { document: doc }
        });
    }

    #[gpui_kit::test]
    fn cancelled_untitled_save_as_and_late_success_keep_latest_draft(cx: &mut TestAppContext) {
        use crate::workspace::{DraftTarget, SavedTab};
        let handle = cx.add_window(|w, cx| Harness {
            document: document(
                w,
                cx,
                Location::Provider(
                    ProviderPath::root("untitled")
                        .checked_child("draft")
                        .unwrap(),
                ),
                Some(("untitled:draft".into(), "rust".into())),
                "",
            ),
        });
        handle
            .update(cx, |h, w, cx| {
                let mut store = crate::document::DocumentStore::default();
                let placeholder = document(w, cx, Location::Local("other".into()), None, "");
                store.register(std::mem::replace(&mut h.document, placeholder));
                let doc = store.get_mut(&1).unwrap();
                doc.input
                    .update(cx, |input, cx| input.set_value("first", w, cx));
                doc.version += 1;
                assert!(doc.claim_save());
                let old = doc.save.ticket().unwrap();
                assert!(doc.recovery_draft(true, cx).is_some());
                doc.cancel_save();
                assert!(doc.dirty() && !doc.saving());
                assert!(!doc.protected_on_close(false));
                assert!(doc.recovery_draft(false, cx).is_none());
                assert!(doc.claim_save());
                let retry = doc.save.ticket().unwrap();
                doc.input
                    .update(cx, |input, cx| input.set_value("later edit", w, cx));
                doc.version += 1;
                assert!(store.pending_save(1, old).is_none());
                assert!(
                    store
                        .release_unused(&Default::default(), |_| false)
                        .is_empty()
                );
                let doc = store.pending_save(1, retry).unwrap();
                doc.fail_save();
                assert!(doc.dirty() && !doc.saving());
                assert_eq!(doc.saved(), ContentHash::new(b""));
                let Some(SavedTab::Draft(d)) = doc.recovery_draft(true, cx) else {
                    panic!("lost draft")
                };
                assert_eq!(&*d.text, "later edit");
                assert!(matches!(&d.target,DraftTarget::Untitled{uri,..} if uri=="untitled:draft"));
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn failed_publish_keeps_local_buffer_and_external_bytes(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("target");
        let alias = dir.path().join("alias");
        std::fs::write(&path, "baseline").unwrap();
        std::fs::hard_link(&path, &alias).unwrap();
        let original = Location::Local(path.clone());
        let handle = cx.add_window(move |w, cx| Harness {
            document: document(w, cx, original, None, "baseline"),
        });
        handle
            .update(cx, |h, w, cx| {
                let doc = &mut h.document;
                doc.input
                    .update(cx, |input, cx| input.set_value("mine", w, cx));
                doc.version += 1;
                for expected in ["baseline", "external"] {
                    assert!(doc.claim_save());
                    assert!(crate::operations::save_document(&path, doc.saved(), "mine").is_err());
                    doc.fail_save();
                    assert!(doc.dirty() && !doc.saving());
                    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
                    assert_eq!(doc.input.read(cx).value().to_string(), "mine");
                    if expected == "baseline" {
                        assert_eq!(std::fs::read(&alias).unwrap(), b"baseline");
                        std::fs::remove_file(&alias).unwrap();
                        std::fs::write(&path, "external").unwrap();
                    }
                }
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn save_as_retargets_and_clears_the_untitled_marker(cx: &mut TestAppContext) {
        let target = Location::Local(std::path::PathBuf::from("/tmp/dotdir-save-as.txt"));
        let handle = cx.add_window(move |window, cx| {
            let path = ProviderPath::root("untitled")
                .checked_child("1")
                .and_then(|path| path.checked_child("Untitled-1"))
                .unwrap();
            Harness {
                document: document(
                    window,
                    cx,
                    Location::Provider(path),
                    Some(("untitled:Untitled-1".into(), "plaintext".into())),
                    "draft",
                ),
            }
        });
        handle
            .update(cx, |harness, window, cx| {
                let doc = &mut harness.document;
                assert!(doc.claim_save());
                doc.complete_save(
                    target.clone(),
                    1,
                    ContentHash::new(b"draft"),
                    None,
                    window,
                    cx,
                );
                assert_eq!(doc.path, target);
                assert!(doc.untitled.is_none());
                assert!(!doc.saving());
                assert!(!doc.dirty());
                assert_eq!(doc.saved(), ContentHash::new(b"draft"));
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn completed_save_leaves_edits_made_during_the_write_dirty(cx: &mut TestAppContext) {
        let path = Location::Local(std::path::PathBuf::from("/tmp/dotdir-dirty.txt"));
        let handle = cx.add_window(move |window, cx| Harness {
            document: document(window, cx, path, None, "saved"),
        });
        handle
            .update(cx, |harness, window, cx| {
                let doc = &mut harness.document;
                assert!(doc.claim_save());
                doc.input.update(cx, |editor, cx| {
                    editor.set_value("saved plus edit", window, cx)
                });
                doc.version += 1;
                doc.complete_save(
                    Location::Local(std::path::PathBuf::from("/tmp/dotdir-dirty.txt")),
                    1,
                    ContentHash::new(b"saved"),
                    None,
                    window,
                    cx,
                );
                assert!(doc.dirty());
                assert!(!doc.saving());
                assert_eq!(doc.saved(), ContentHash::new(b"saved"));
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn failed_save_preserves_the_target_and_baseline(cx: &mut TestAppContext) {
        let path = Location::Local(std::path::PathBuf::from("/tmp/dotdir-failed.txt"));
        let handle = cx.add_window(move |window, cx| Harness {
            document: document(window, cx, path.clone(), None, "text"),
        });
        handle
            .update(cx, |harness, _window, _cx| {
                let doc = &mut harness.document;
                assert!(doc.claim_save());
                doc.fail_save();
                assert!(!doc.saving());
                assert_eq!(
                    doc.path,
                    Location::Local(std::path::PathBuf::from("/tmp/dotdir-failed.txt"))
                );
                assert!(doc.untitled.is_none());
                assert_eq!(doc.saved(), ContentHash::new(b"text"));
                assert!(!doc.dirty());
            })
            .unwrap();
    }

    fn edit(
        doc: &mut Document,
        value: &'static str,
        window: &mut Window,
        cx: &mut Context<Harness>,
    ) {
        doc.input.update(cx, |e, cx| e.set_value(value, window, cx));
        doc.version += 1;
        doc.publish_text(cx);
    }

    #[gpui_kit::test]
    fn peer_edit_during_save_keeps_both_views_and_updates_the_disk_baseline(
        cx: &mut TestAppContext,
    ) {
        let handle = cx.add_window(|window, cx| Harness {
            document: document(
                window,
                cx,
                Location::Local("/tmp/view".into()),
                None,
                "disk",
            ),
        });
        handle
            .update(cx, |harness, window, cx| {
                let a = &mut harness.document;
                let mut b = document(window, cx, a.path.clone(), None, "disk");
                crate::app::shared_text::pair(a, &mut b, cx);
                edit(a, "writing", window, cx);
                assert!(b.receive_text(window, cx));
                assert!(a.claim_save());
                let version = a.version;
                edit(&mut b, "new draft", window, cx);
                assert!(!a.receive_text(window, cx));
                let saved = ContentHash::new(b"writing");
                a.complete_save(a.path.clone(), version, saved, None, window, cx);
                assert!(a.shared_text.is_some() && a.reload_error.is_none());
                assert!(b.receive_text(window, cx));
                for doc in [&*a, &b] {
                    assert_eq!(doc.saved(), saved);
                    assert!(doc.dirty());
                    assert_eq!(doc.input.read(cx).text().to_string(), "new draft");
                }
                edit(a, "more", window, cx);
                assert!(b.receive_text(window, cx));
                assert_eq!(b.input.read(cx).text().to_string(), "more");
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn shared_edits_keep_selection_propagate_save_and_preserve_collisions(cx: &mut TestAppContext) {
        let handle = cx.add_window(|window, cx| Harness {
            document: document(
                window,
                cx,
                Location::Local("/tmp/view".into()),
                None,
                "test",
            ),
        });
        handle
            .update(cx, |harness, window, cx| {
                let a = &mut harness.document;
                let mut b = document(window, cx, a.path.clone(), None, "test");
                crate::app::shared_text::pair(a, &mut b, cx);
                b.input
                    .update(cx, |input, cx| input.set_selected_range(1..3, cx));
                edit(a, "hello", window, cx);
                assert!(b.receive_text(window, cx));
                assert_eq!(b.input.read(cx).text().to_string(), "hello");
                assert_eq!(b.input.read(cx).selected_range(), 1..3);
                assert!(b.dirty());
                assert!(b.claim_save());
                b.complete_save(
                    b.path.clone(),
                    b.version,
                    ContentHash::new(b"hello"),
                    None,
                    window,
                    cx,
                );
                assert!(a.receive_text(window, cx));
                assert!(!a.dirty() && !b.dirty());
                edit(a, "left", window, cx);
                edit(&mut b, "right", window, cx);
                assert!(b.shared_text.is_none() && b.reload_error.is_some());
                assert_eq!(b.input.read(cx).text().to_string(), "right");
                assert_eq!(a.input.read(cx).text().to_string(), "left");
            })
            .unwrap();
    }
}
