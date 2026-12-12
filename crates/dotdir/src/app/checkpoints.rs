//! Window recovery scheduling is independent of the database writer. Drafts
//! have a maximum wait, scrolling has a quiet period and a drag settles once.
use std::time::{Duration, Instant};

#[derive(PartialEq)]
pub(super) struct PanelPosition {
    pub directory: u64,
    pub cursor: usize,
    pub first: usize,
    pub columns: usize,
    pub scroll_x: f32,
}

#[derive(Default)]
pub(crate) struct Schedule {
    draft: Option<Instant>,
    layout: Option<Instant>,
    split: bool,
    positions: [Option<PanelPosition>; 2],
}

impl Schedule {
    pub(super) fn edited(&mut self, now: Instant) {
        let deadline = now + Duration::from_secs(1);
        self.draft = Some(self.draft.map_or(deadline, |due| due.min(deadline)));
    }
    pub(super) fn policy_changed(&mut self, now: Instant) {
        self.draft = Some(now);
    }
    pub(super) fn placement_changed(&mut self, now: Instant) {
        self.layout = Some(now + Duration::from_millis(200));
    }
    pub(crate) fn split_changed(&mut self) {
        self.split = true;
    }
    pub(super) fn failed(&mut self, now: Instant) {
        self.draft = Some(now + Duration::from_secs(15));
    }

    pub(super) fn take_due(
        &mut self,
        now: Instant,
        positions: [Option<PanelPosition>; 2],
        dragging: bool,
    ) -> bool {
        if self.positions != positions {
            self.positions = positions;
            self.placement_changed(now);
        }
        if self.draft.is_some_and(|t| t <= now)
            || self.layout.is_some_and(|t| t <= now)
            || (self.split && !dragging)
        {
            // Every snapshot contains both the layout and the current drafts.
            // A drag in progress still needs its final geometry recorded.
            self.draft = None;
            self.layout = None;
            self.split &= dragging;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn continuous_typing_has_a_deadline_even_during_a_drag() {
        let mut schedule = Schedule::default();
        let start = Instant::now();
        schedule.split_changed();
        for i in 0..10 {
            let now = start + Duration::from_millis(i * 100);
            schedule.edited(now);
            schedule.placement_changed(now);
            assert!(!schedule.take_due(now, [None, None], true));
        }
        let end = start + Duration::from_secs(1);
        assert!(schedule.take_due(end, [None, None], true));
        assert!(schedule.take_due(end, [None, None], false));
        assert!(!schedule.take_due(end + Duration::from_secs(1), [None, None], false));
    }
    #[test]
    fn scrolling_debounces_and_draft_edits_shorten_retries() {
        let mut schedule = Schedule::default();
        let start = Instant::now();
        let poll = |s: &mut Schedule, ms, first| {
            s.take_due(
                start + Duration::from_millis(ms),
                [
                    Some(PanelPosition {
                        directory: 1,
                        cursor: 0,
                        first,
                        columns: 1,
                        scroll_x: 0.,
                    }),
                    None,
                ],
                false,
            )
        };
        assert!(!poll(&mut schedule, 0, 1));
        assert!(!poll(&mut schedule, 175, 2));
        assert!(!poll(&mut schedule, 220, 2));
        assert!(poll(&mut schedule, 375, 2));
        schedule.failed(start + Duration::from_millis(375));
        schedule.edited(start + Duration::from_millis(400));
        assert!(!poll(&mut schedule, 1399, 2));
        assert!(poll(&mut schedule, 1400, 2));
        assert!(!poll(&mut schedule, 15500, 2));
    }
}
