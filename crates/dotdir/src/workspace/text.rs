//! Shared contents and disk baseline. Selection, input and save tickets stay per view.
use crate::{document::ContentHash, encoding::Codec};
use gpui_kit::{App, AppContext as _, Entity, WeakEntity, component::input::Rope};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct TextSessions {
    texts: RefCell<BTreeMap<PathBuf, WeakEntity<Model>>>,
}

pub(crate) fn matches_saved(text: &Rope, codec: Codec, saved: ContentHash) -> bool {
    if codec == Codec::default() {
        saved.matches_chunks(text.len(), text.chunks())
    } else {
        codec
            .encode(&text.to_string())
            .is_ok_and(|bytes| ContentHash::new(&bytes) == saved)
    }
}

impl TextSessions {
    pub fn join(
        &self,
        path: &Path,
        codec: Codec,
        initial: Snapshot,
        cx: &mut App,
    ) -> Option<Revision> {
        let mut texts = self.texts.borrow_mut();
        texts.retain(|_, weak| weak.upgrade().is_some());
        if let Some(model) = texts.get(path).and_then(WeakEntity::upgrade) {
            let current = model.read(cx);
            if current.codec != codec
                || initial.saved != current.snapshot.saved
                || (initial.dirty && initial.text != current.snapshot.text)
            {
                return None;
            }
            let seen = if current.snapshot.dirty == initial.dirty
                && current.snapshot.text == initial.text
            {
                current.sequence
            } else {
                0
            };
            return Some(Revision { model, seen });
        }
        let model = cx.new(|_| Model {
            codec,
            snapshot: initial,
            sequence: 1,
        });
        texts.insert(path.to_owned(), model.downgrade());
        Some(Revision { model, seen: 1 })
    }
    pub fn relocate_model(&self, old: &Path, new: &Path) {
        let mut texts = self.texts.borrow_mut();
        if let Some(model) = texts.remove(old)
            && texts.get(new).and_then(WeakEntity::upgrade).is_none()
        {
            texts.insert(new.to_owned(), model);
        }
    }
}

#[derive(Clone)]
pub(crate) struct Snapshot {
    pub text: Rope,
    pub saved: ContentHash,
    pub dirty: bool,
}
pub(crate) struct Model {
    codec: Codec,
    sequence: u64,
    snapshot: Snapshot,
}
pub(crate) struct Revision {
    model: Entity<Model>,
    seen: u64,
}
impl Revision {
    pub fn observable(&self) -> &Entity<Model> {
        &self.model
    }
    pub fn take_change(&mut self, cx: &App) -> Option<Snapshot> {
        let current = self.model.read(cx);
        if self.seen == current.sequence {
            return None;
        }
        self.seen = current.sequence;
        Some(current.snapshot.clone())
    }
    pub fn has_change(&self, cx: &App) -> bool {
        self.seen != self.model.read(cx).sequence
    }

    /// A completed write advances the disk baseline, never the text. A peer may
    /// already have published a newer draft while this view deferred notifications.
    /// Leave that change unread so the saving view can catch up immediately.
    pub fn commit_save(
        &mut self,
        previous: ContentHash,
        saved: ContentHash,
        dirty: bool,
        cx: &mut App,
    ) -> bool {
        let current = self.model.read(cx);
        if current.snapshot.saved != previous {
            // A newer save/reload must not be rolled back by a late completion.
            return current.snapshot.saved == saved;
        }
        let behind = self.has_change(cx);
        let dirty = if behind {
            !matches_saved(&current.snapshot.text, current.codec, saved)
        } else {
            dirty
        };
        self.model.update(cx, |shared, cx| {
            shared.snapshot.saved = saved;
            shared.snapshot.dirty = dirty;
            shared.sequence += 1;
            if !behind {
                self.seen = shared.sequence;
            }
            cx.notify();
        });
        true
    }

    /// Reject stale edits. A rejected view retains its own draft.
    pub fn publish(&mut self, snapshot: Snapshot, cx: &mut App) -> bool {
        let current = self.model.read(cx);
        if current.sequence != self.seen {
            if current.snapshot.text != snapshot.text
                || current.snapshot.saved != snapshot.saved
                || current.snapshot.dirty != snapshot.dirty
            {
                return false;
            }
            self.seen = current.sequence;
            return true;
        }
        self.model.update(cx, |shared, cx| {
            shared.snapshot = snapshot;
            shared.sequence += 1;
            self.seen = shared.sequence;
            cx.notify();
        });
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[gpui_kit::test]
    fn undo_in_a_peer_uses_encoded_bytes_and_late_saves_cannot_rewind_the_baseline(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            let sessions = TextSessions::default();
            let codec = Codec::named("utf16le").unwrap();
            let hash = |text: &str| ContentHash::new(&codec.encode(text).unwrap());
            let previous = hash("before");
            let saved = hash("café");
            let draft = |text: &str| Snapshot {
                text: Rope::from(text),
                saved: previous,
                dirty: true,
            };
            let path = Path::new("/project/a");
            let mut writer = sessions.join(path, codec, draft("café"), cx).unwrap();
            let mut peer = sessions.join(path, codec, draft("café"), cx).unwrap();
            assert!(peer.publish(draft("different"), cx));
            assert!(peer.publish(draft("café"), cx));
            assert!(writer.commit_save(previous, saved, false, cx));
            assert!(!writer.take_change(cx).unwrap().dirty);
            assert!(!peer.commit_save(previous, hash("stale"), false, cx));
            let current = peer.take_change(cx).unwrap();
            assert_eq!(current.saved, saved);
            assert!(!current.dirty);
        });
    }

    #[gpui_kit::test]
    fn documents_survive_rename_and_retire_after_the_last_view(cx: &mut gpui_kit::TestAppContext) {
        let resources = TextSessions::default();
        let original = Path::new("/project/a");
        let target = Path::new("/project/b");
        let snapshot = |text: &str, dirty| Snapshot {
            text: Rope::from(text),
            saved: ContentHash::new(b"on disk"),
            dirty,
        };
        let old = cx.update(|cx| {
            let mut first = resources
                .join(original, Codec::default(), snapshot("on disk", false), cx)
                .unwrap();
            assert!(first.publish(snapshot("edit", true), cx));
            resources.relocate_model(original, target);
            let mut second = resources
                .join(target, Codec::default(), snapshot("on disk", false), cx)
                .unwrap();
            assert!(
                resources
                    .join(target, Codec::default(), snapshot("other draft", true), cx)
                    .is_none()
            );
            drop(first);
            assert_eq!(second.take_change(cx).unwrap().text.to_string(), "edit");
            second.model.downgrade()
        });
        cx.update(|cx| {
            assert!(old.upgrade().is_none());
            let mut fresh = resources
                .join(target, Codec::default(), snapshot("on disk", false), cx)
                .unwrap();
            assert!(fresh.take_change(cx).is_none());
        });
    }
}
