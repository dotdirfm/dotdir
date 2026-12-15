//! Window-local editor views subscribe to a profile-owned text revision.
//! The last view releases the document. No GPUI input, cursor or scroll
//! handle crosses a window boundary.
use super::*;
use crate::workspace::text::{Revision, Snapshot};

pub(super) struct Link {
    revision: Revision,
    _subscription: Subscription,
}

impl Document {
    fn snapshot_for_peer(&self, cx: &App) -> Snapshot {
        Snapshot {
            text: self.input.read(cx).text().clone(),
            saved: self.saved(),
            dirty: self.dirty(),
        }
    }
    pub(super) fn publish_text(&mut self, cx: &mut App) {
        if self.shared_text.is_none() {
            return;
        }
        let snapshot = self.snapshot_for_peer(cx);
        if let Some(link) = &mut self.shared_text
            && !link.revision.publish(snapshot, cx)
        {
            self.detach_conflict(cx);
        }
    }

    pub(super) fn peer_changed(&self, cx: &App) -> bool {
        self.shared_text
            .as_ref()
            .is_some_and(|link| link.revision.has_change(cx))
    }

    pub(super) fn commit_shared_save(
        &mut self,
        previous: ContentHash,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (saved, dirty) = (self.saved(), self.dirty());
        let Some(link) = &mut self.shared_text else {
            return;
        };
        if link.revision.commit_save(previous, saved, dirty, cx) {
            self.receive_text(window, cx);
        } else {
            self.detach_conflict(cx);
        }
    }

    fn detach_conflict(&mut self, cx: &mut App) {
        // Never replace a concurrent user edit or a restored draft.
        self.shared_text = None;
        self.clear_language_server(None, cx);
        self.reload_error = Some(
            tr_static!("shared-text-detach-conflict-concurrent-edits-in-another-window-this")
                .into(),
        );
    }

    pub(super) fn receive_text(&mut self, window: &mut Window, cx: &mut App) -> bool {
        if self.saving() {
            return false;
        }
        let Some(link) = &mut self.shared_text else {
            return false;
        };
        let Some(Snapshot { text, saved, dirty }) = link.revision.take_change(cx) else {
            return false;
        };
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
        let Some(revision) =
            self.workspace
                .resources()
                .texts
                .join(path, doc.codec, doc.snapshot_for_peer(cx), cx)
        else {
            return;
        };
        let subscription =
            cx.observe_in(revision.observable(), window, move |this, _, window, cx| {
                let Some(doc) = this.documents.get_mut(&id) else {
                    return;
                };
                if doc.receive_text(window, cx) {
                    this.checkpoints.edited(Instant::now());
                    cx.notify();
                }
            });
        doc.shared_text = Some(Link {
            revision,
            _subscription: subscription,
        });
        doc.receive_text(window, cx);
    }
}

#[cfg(test)]
pub(super) fn pair(first: &mut Document, second: &mut Document, cx: &mut App) {
    let resources = crate::workspace::text::TextSessions::default();
    for doc in [first, second] {
        let revision = resources
            .join(
                doc.path.local().unwrap(),
                doc.codec,
                doc.snapshot_for_peer(cx),
                cx,
            )
            .unwrap();
        doc.shared_text = Some(Link {
            revision,
            _subscription: Subscription::new(|| {}),
        });
    }
}
