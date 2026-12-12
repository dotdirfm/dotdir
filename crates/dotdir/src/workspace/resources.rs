//! One instance per profile. No window handle or input state is retained here.
use super::watchers;
use crate::{document::ContentHash, encoding::Codec, lsp::NativePool};
use gpui_kit::{App, AppContext as _, Entity, WeakEntity, component::input::Rope};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

pub(crate) struct Resources {
    texts: RefCell<BTreeMap<PathBuf, WeakEntity<Model>>>,
    native: NativePool,
    watches: Option<Rc<watchers::DirectoryWatches>>,
    edit: RefCell<PendingEdit>,
}
impl Resources {
    pub fn new() -> Self {
        Self {
            texts: Default::default(),
            native: Default::default(),
            watches: watchers::DirectoryWatches::new(),
            edit: Default::default(),
        }
    }
    pub fn watch_window(
        &self,
        id: u64,
        callback: dotdir_core::watch::EventCallback,
    ) -> Option<watchers::WindowWatches> {
        Some(self.watches.as_ref()?.subscribe(id, callback))
    }
    pub fn native_pool(&self) -> NativePool {
        self.native.clone()
    }
    pub fn claim_edit(&self, owner: u64) -> Option<Arc<std::sync::atomic::AtomicBool>> {
        self.edit.borrow_mut().claim(owner)
    }
    pub fn cancel_edit(&self, owner: u64) -> bool {
        self.edit.borrow().cancel(owner)
    }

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
    /// Reject stale writes, including a save completion for a superseded
    /// baseline. A rejected view retains its own draft.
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
// Shared across windows. A cancellation request cannot release the lease
// until the worker has finished publication or rollback.
#[derive(Default)]
struct PendingEdit {
    owner: u64,
    token: std::sync::Weak<std::sync::atomic::AtomicBool>,
}
impl PendingEdit {
    fn claim(&mut self, owner: u64) -> Option<Arc<std::sync::atomic::AtomicBool>> {
        if self.token.upgrade().is_some() {
            return None;
        }
        let token = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.owner = owner;
        self.token = Arc::downgrade(&token);
        Some(token)
    }
    fn cancel(&self, owner: u64) -> bool {
        if self.owner == owner
            && let Some(token) = self.token.upgrade()
        {
            token.store(true, std::sync::atomic::Ordering::Release);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod pending_edit_tests {
    #[test]
    fn cancellation_keeps_overlapping_edits_out_until_settled() {
        let mut pending = super::PendingEdit::default();
        let lease = pending.claim(1).unwrap();
        assert!(pending.claim(1).is_none());
        assert!(!pending.cancel(2));
        assert!(!lease.load(std::sync::atomic::Ordering::Acquire));
        assert!(pending.cancel(1));
        assert!(lease.load(std::sync::atomic::Ordering::Acquire));
        assert!(pending.claim(1).is_none());
        drop(lease);
        assert!(!pending.cancel(1));
        assert!(pending.claim(1).is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[gpui_kit::test]
    fn documents_survive_rename_and_retire_after_the_last_view(cx: &mut gpui_kit::TestAppContext) {
        let resources = Resources::new();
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
