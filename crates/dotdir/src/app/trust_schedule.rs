//! Per-window scheduling for Workspace Trust. Settings still decide trust.
//! A requested folder is remembered immediately so a pending prompt cannot
//! be bypassed by following a definition into that folder or a related path.
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct TrustSchedule {
    pending: Option<PathBuf>,
    requested: HashSet<PathBuf>,
    last_path: Option<PathBuf>,
    check_after: Option<Instant>,
}

impl TrustSchedule {
    pub fn request(&mut self, root: &Path) {
        if self.pending.is_none() && self.requested.insert(root.to_owned()) {
            self.pending = Some(root.to_owned());
        }
    }

    pub fn blocks_automatic_trust(&self, root: &Path) -> bool {
        self.requested
            .iter()
            .any(|asked| asked.starts_with(root) || root.starts_with(asked))
    }

    pub fn cancel_pending(&mut self) {
        self.pending = None;
    }

    pub fn next_prompt(
        &mut self,
        dialog_open: bool,
        trusted: impl FnOnce(&Path) -> bool,
    ) -> Option<PathBuf> {
        if dialog_open {
            return None;
        }
        let folder = self.pending.take()?.canonicalize().ok()?;
        (!trusted(&folder)).then_some(folder)
    }

    /// Check immediately on focus changes, otherwise once per minute.
    /// A transition to None still runs maintenance to expire old grants.
    pub fn usage_due(&mut self, path: Option<&Path>, now: Instant) -> bool {
        if self.last_path.as_deref() == path && self.check_after.is_some_and(|next| now < next) {
            return false;
        }
        self.last_path = path.map(Path::to_owned);
        self.check_after = Some(now + Duration::from_secs(60));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_pending_prompt_survives_dialogs_without_suppressing_another_folder() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().canonicalize().unwrap();
        let second = first.join("nested");
        std::fs::create_dir(&second).unwrap();
        let mut schedule = TrustSchedule::default();
        schedule.request(&first);
        schedule.request(&second);
        assert!(
            schedule
                .next_prompt(true, |_| panic!("dialog still open"))
                .is_none()
        );
        assert_eq!(schedule.next_prompt(false, |_| false), Some(first.clone()));
        schedule.request(&first);
        assert!(schedule.next_prompt(false, |_| false).is_none());
        schedule.request(&second);
        assert_eq!(schedule.next_prompt(false, |_| false), Some(second));
    }

    #[test]
    fn revocation_cancels_prompts_without_permitting_automatic_trust() {
        let mut schedule = TrustSchedule::default();
        let folder = Path::new("projects/demo");
        schedule.request(folder);
        schedule.cancel_pending();
        assert!(
            schedule
                .next_prompt(false, |_| panic!("cancelled"))
                .is_none()
        );
        for related in ["projects", "projects/demo", "projects/demo/src"] {
            assert!(schedule.blocks_automatic_trust(Path::new(related)));
        }
        assert!(!schedule.blocks_automatic_trust(Path::new("projects/demo2")));
    }

    #[test]
    fn rechecks_current_grants_before_showing_a_deferred_prompt() {
        let temp = tempfile::tempdir().unwrap();
        let canonical = temp.path().canonicalize().unwrap();
        let mut schedule = TrustSchedule::default();
        schedule.request(temp.path());
        assert!(
            schedule
                .next_prompt(false, |folder| folder == canonical)
                .is_none()
        );
        assert!(schedule.next_prompt(false, |_| false).is_none());
    }

    #[test]
    fn usage_is_throttled_until_focus_changes_or_deadline_is_reached() {
        let mut schedule = TrustSchedule::default();
        let now = Instant::now();
        let active = Some(Path::new("work"));
        assert!(schedule.usage_due(None, now));
        assert!(schedule.usage_due(active, now));
        assert!(!schedule.usage_due(active, now + Duration::from_secs(59)));
        let later = now + Duration::from_secs(60);
        assert!(schedule.usage_due(active, later));
        assert!(schedule.usage_due(None, later));
        assert!(!schedule.usage_due(None, later));
    }
}
