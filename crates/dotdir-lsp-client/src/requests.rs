//! Pending request bookkeeping shared by every connection.
//!
//! IDs are allocated per table, so two independent servers can both start at
//! one. Taking an entry removes it, which makes a response settle a request at
//! most once even when a late reply arrives after a timeout or a cancel.

use std::collections::BTreeMap;
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct Entry<P> {
    pub deadline: Instant,
    pub pending: P,
}

pub struct Requests<P> {
    next: u64,
    pending: BTreeMap<u64, Entry<P>>,
}

impl<P> Default for Requests<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P> Requests<P> {
    pub fn new() -> Self {
        Self {
            next: 1,
            pending: BTreeMap::new(),
        }
    }

    /// Reserve the next outgoing request ID. IDs are never reused by the same
    /// table, including when the write fails before an entry is inserted.
    pub fn next_id(&mut self) -> u64 {
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        id
    }

    pub fn insert(&mut self, id: u64, deadline: Instant, pending: P) {
        debug_assert!(
            !self.pending.contains_key(&id),
            "request ID {id} is already pending"
        );
        self.pending.insert(id, Entry { deadline, pending });
    }

    /// Allocate an ID and insert its pending state in one step.
    pub fn reserve(&mut self, deadline: Instant, pending: P) -> u64 {
        let id = self.next_id();
        self.insert(id, deadline, pending);
        id
    }

    /// Remove a pending request. A late or repeated response gets `None`.
    pub fn take(&mut self, id: u64) -> Option<Entry<P>> {
        self.pending.remove(&id)
    }

    pub fn get(&self, id: u64) -> Option<&Entry<P>> {
        self.pending.get(&id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Entry<P>> {
        self.pending.get_mut(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (u64, &Entry<P>)> {
        self.pending.iter().map(|(&id, entry)| (id, entry))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (u64, &mut Entry<P>)> {
        self.pending.iter_mut().map(|(&id, entry)| (id, entry))
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn expire(&mut self, now: Instant) -> Vec<(u64, Entry<P>)> {
        self.expire_by(|_, entry| entry.deadline <= now)
    }

    /// Remove every entry matching a caller policy, such as a stale
    /// projection epoch or a receiver that was dropped.
    pub fn expire_by(
        &mut self,
        mut predicate: impl FnMut(u64, &Entry<P>) -> bool,
    ) -> Vec<(u64, Entry<P>)> {
        let expired = self
            .pending
            .iter()
            .filter_map(|(&id, entry)| predicate(id, entry).then_some(id))
            .collect::<Vec<_>>();
        expired
            .into_iter()
            .filter_map(|id| self.pending.remove(&id).map(|entry| (id, entry)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(seconds: u64) -> Instant {
        Instant::now() + Duration::from_secs(seconds)
    }

    #[test]
    fn ids_are_independent_per_connection_and_not_reused_after_removal() {
        let mut first = Requests::<&str>::new();
        let mut second = Requests::<()>::new();
        assert_eq!(first.next_id(), 1);
        assert_eq!(second.next_id(), 1);
        assert_eq!(first.next_id(), 2);
        first.insert(2, at(1), "pending");
        assert_eq!(first.take(2).unwrap().pending, "pending");
        // Consuming an ID without an entry (a failed write) does not rewind.
        assert_eq!(first.next_id(), 3);
    }

    #[test]
    fn a_response_settles_once() {
        let mut requests = Requests::new();
        let id = requests.reserve(at(1), "first");
        assert_eq!(requests.len(), 1);
        assert_eq!(requests.take(id).unwrap().pending, "first");
        assert!(requests.take(id).is_none());
        assert!(requests.is_empty());
    }

    #[test]
    fn expiry_uses_deadlines_and_a_caller_policy() {
        let mut requests = Requests::new();
        let now = Instant::now();
        let later = now + Duration::from_secs(10);
        let early = requests.reserve(now, "early");
        let late = requests.reserve(later, "late");
        let stale = requests.reserve(later, "stale");

        let expired = requests.expire(now + Duration::from_secs(1));
        assert_eq!(expired.len(), 1);
        assert_eq!(expired[0].0, early);
        assert_eq!(requests.len(), 2);

        let expired = requests.expire_by(|id, _| id == stale);
        assert_eq!(expired.len(), 1);
        assert_eq!(expired[0].0, stale);
        assert!(requests.get(late).is_some());
        assert!(!requests.is_empty());
    }

    #[test]
    fn deadlines_can_be_refreshed_in_place() {
        let mut requests = Requests::new();
        let id = requests.reserve(Instant::now(), ());
        let refreshed = Instant::now() + Duration::from_secs(60);
        requests.get_mut(id).unwrap().deadline = refreshed;
        assert!(requests.expire(Instant::now()).is_empty());
        assert_eq!(requests.iter().count(), 1);
        assert_eq!(requests.expire(refreshed + Duration::from_secs(1)).len(), 1);
    }
}
