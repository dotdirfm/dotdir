//! Window-local editor views subscribe to a profile-owned text revision.
//! The last view releases the document. No GPUI input, cursor or scroll
//! handle crosses a window boundary.
use super::*;
use gpui_kit::component::input::Rope;

pub(crate) struct Model {
    text: Rope,
    codec: crate::encoding::Codec,
    saved: ContentHash,
    dirty: bool,
    revision: u64,
}

pub(super) struct Link {
    model: Entity<Model>,
    seen: u64,
    _subscription: Subscription,
}

impl Document {
    pub(super) fn publish_text(&mut self, cx: &mut App) {
        let saved = self.saved();
        let dirty = self.dirty();
        let Some(link) = &mut self.shared_text else {
            return;
        };
        let text = self.input.read(cx).text().clone();
        if link.model.read(cx).revision != link.seen && link.model.read(cx).text != text {
            // Never replace a concurrent user edit or a restored draft.
            self.shared_text = None;
            self.clear_language_server(None, cx);
            self.reload_error =
                Some("Concurrent edits in another window. This copy was kept separately.".into());
            return;
        }
        link.model.update(cx, |shared, cx| {
            shared.text = text;
            shared.saved = saved;
            shared.dirty = dirty;
            shared.revision += 1;
            link.seen = shared.revision;
            cx.notify();
        });
    }

    pub(super) fn receive_text(&mut self, window: &mut Window, cx: &mut App) -> bool {
        if self.saving() {
            return false;
        }
        let Some(link) = &mut self.shared_text else {
            return false;
        };
        let model = link.model.read(cx);
        if model.revision == link.seen {
            return false;
        }
        let (revision, text, saved, dirty) =
            (model.revision, model.text.clone(), model.saved, model.dirty);
        self.shared_text.as_mut().unwrap().seen = revision;
        if self.input.read(cx).text() != &text {
            let value: SharedString = text.to_string().into();
            for input in std::iter::once(&self.input).chain(self.inactive_editor()) {
                input.update(cx, |editor, cx| {
                    let cursor = CursorPosition::capture(editor);
                    let (anchor, caret) = editor.selection_offsets()[0];
                    editor.set_value(value.clone(), window, cx);
                    editor.set_selected_range_with_direction(
                        anchor.min(caret)..anchor.max(caret),
                        caret < anchor,
                        cx,
                    );
                    cursor.restore_scroll(editor, cx);
                });
            }
            self.version += 1;
            self.clear_diagnostic_decorations(cx);
            self.draft_cache.replace(None);
            for b in &self.services.buffers {
                b.change(text.clone());
            }
        }
        self.save = document::SaveState::new(saved, self.version);
        if dirty {
            self.invalidate_saved_version();
        }
        self.edited = dirty;
        self.last_disk_revision = None;
        true
    }
}

impl DotDir {
    pub(super) fn join_text(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        if doc.shared_text.is_some()
            || doc.readonly
            || doc.untitled.is_some()
            || doc.settings_draft_root.is_some()
        {
            return;
        }
        let Some(path) = doc.path.local() else { return };
        let key = path.to_owned();
        let initial = Model {
            text: doc.input.read(cx).text().clone(),
            saved: doc.saved(),
            dirty: doc.dirty(),
            codec: doc.codec,
            revision: 1,
        };
        let model = self.workspace.local_model(key, cx, initial);
        let current = model.read(cx);
        if current.codec != doc.codec
            || current.saved != doc.saved()
            || (doc.dirty() && doc.input.read(cx).text() != &current.text)
        {
            return;
        }
        let seen = if current.dirty == doc.dirty() && current.text == *doc.input.read(cx).text() {
            current.revision
        } else {
            0
        };
        let subscription = cx.observe_in(&model, window, move |this, _, window, cx| {
            let Some(doc) = this.documents.get_mut(&id) else {
                return;
            };
            if doc.receive_text(window, cx) {
                this.draft_due
                    .get_or_insert_with(|| Instant::now() + Duration::from_secs(1));
                cx.notify();
            }
        });
        doc.shared_text = Some(Link {
            model,
            seen,
            _subscription: subscription,
        });
        doc.receive_text(window, cx);
    }
}

#[cfg(test)]
pub(super) fn pair(first: &mut Document, second: &mut Document, cx: &mut App) {
    let model = cx.new(|cx| Model {
        text: first.input.read(cx).text().clone(),
        codec: first.codec,
        saved: first.saved(),
        dirty: false,
        revision: 1,
    });
    for doc in [first, second] {
        doc.shared_text = Some(Link {
            model: model.clone(),
            seen: 1,
            _subscription: Subscription::new(|| {}),
        });
    }
}
