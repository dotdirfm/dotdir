//! Save and revision baseline. Keeping these transitions together lets edits
//! and undo during a pending write stay consistent with the saved snapshot.
//!
//! UI effects (status, dialogs, focus, language notifications) stay in the app.

use super::ContentHash;
use std::sync::atomic::{AtomicU64, Ordering};

/// Identifies one write or participant chain, even for retries of the same version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveTicket(u64);

#[derive(Debug, Clone, Copy)]
pub struct SaveState {
    saved: ContentHash,
    saved_version: u64,
    pending: Option<SaveTicket>,
}

impl SaveState {
    pub fn new(saved: ContentHash, version: u64) -> Self {
        Self {
            saved,
            saved_version: version,
            pending: None,
        }
    }

    /// Hash of the bytes the document was last known to match. Save paths use
    /// it as the expected on-disk revision.
    pub fn saved(&self) -> ContentHash {
        self.saved
    }

    pub fn saving(&self) -> bool {
        self.pending.is_some()
    }

    pub fn ticket(&self) -> Option<SaveTicket> {
        self.pending
    }

    pub fn dirty(&self, version: u64, readonly: bool) -> bool {
        !readonly && version != self.saved_version
    }

    /// Claim the single in-flight write for this document.
    pub fn claim(&mut self) -> bool {
        if self.saving() {
            return false;
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        self.pending = Some(SaveTicket(NEXT.fetch_add(1, Ordering::Relaxed)));
        true
    }

    /// Drop the claim before the write starts, such as when save participants
    /// hand off to the writer.
    pub fn release(&mut self) {
        self.pending = None;
    }

    /// Record a successful write. `version` is the document version captured
    /// when the bytes were read, not the current version.
    pub fn commit(&mut self, version: u64, saved: ContentHash) {
        self.pending = None;
        self.saved = saved;
        self.saved_version = version;
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    pub fn fail(&mut self) {
        self.pending = None;
    }

    /// Adopt the current version when the live text still matches the bytes
    /// that were written. Returns whether the baseline moved.
    pub fn reconcile(&mut self, version: u64, matches: bool) -> bool {
        if self.saved_version == version || !matches {
            return false;
        }
        self.saved_version = version;
        true
    }

    /// External reloads replace the baseline without moving the version.
    pub fn set_saved(&mut self, saved: ContentHash) {
        self.saved = saved;
    }

    /// Force the next dirty check to report edits, as for recovered drafts.
    pub fn invalidate(&mut self) {
        self.saved_version = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(bytes: &[u8]) -> ContentHash {
        ContentHash::new(bytes)
    }

    #[test]
    fn only_one_write_can_be_in_flight() {
        let mut save = SaveState::new(hash(b"one"), 1);
        assert!(save.claim());
        assert!(!save.claim());
        save.release();
        assert!(save.claim());
    }

    #[test]
    fn edits_made_during_a_save_keep_the_document_dirty() {
        let mut save = SaveState::new(hash(b"old"), 1);
        assert!(save.claim());
        let written = hash(b"written");
        save.commit(3, written);
        assert!(!save.saving());
        assert_eq!(save.saved(), written);
        assert!(save.dirty(5, false));
        assert!(!save.dirty(5, true));
    }

    #[test]
    fn reconcile_adopts_undoes_and_retypes_only_when_the_text_matches() {
        let mut save = SaveState::new(hash(b"old"), 1);
        save.claim();
        let written = hash(b"written");
        save.commit(3, written);

        // An edit and its undo leave a later version with the same bytes.
        assert!(save.reconcile(5, true));
        assert!(!save.dirty(5, false));
        assert!(!save.reconcile(5, true));

        // Different bytes keep the saved baseline and the dirty marker.
        save.claim();
        save.commit(5, written);
        assert!(!save.reconcile(7, false));
        assert!(save.dirty(7, false));
    }

    #[test]
    fn cancel_and_failure_leave_the_saved_baseline_unchanged() {
        for abort in [SaveState::cancel, SaveState::fail] {
            let mut save = SaveState::new(hash(b"saved"), 2);
            save.claim();
            abort(&mut save);
            assert!(!save.saving());
            assert_eq!(save.saved(), hash(b"saved"));
            assert!(!save.dirty(2, false));
            assert!(save.dirty(3, false));
        }
    }

    #[test]
    fn invalidate_and_set_saved_update_the_baseline() {
        let mut save = SaveState::new(hash(b"opened"), 1);
        save.set_saved(hash(b"reloaded"));
        assert_eq!(save.saved(), hash(b"reloaded"));
        assert!(!save.dirty(1, false));
        save.invalidate();
        assert!(save.dirty(1, false));
    }
}
