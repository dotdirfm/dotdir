//! One instance per profile. No window handle or input state is retained here.
use super::{text::TextSessions, watchers};
use crate::lsp::NativePool;
use std::{cell::RefCell, rc::Rc, sync::Arc};

pub(crate) struct Resources {
    pub texts: TextSessions,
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
