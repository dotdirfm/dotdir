//! The store owns document lifetime. Tabs and extensions hold stable IDs.
//! Returning released documents keeps cursor and language notifications in the UI.
use std::{
    collections::{HashMap, HashSet, hash_map},
    ops::Index,
};

pub trait LiveDocument {
    fn id(&self) -> u64;
    fn saving(&self) -> bool;
}

pub trait SavingDocument: LiveDocument {
    fn save_state(&self) -> &super::SaveState;
}

pub struct DocumentStore<D> {
    live: HashMap<u64, D>,
}
impl<D> Default for DocumentStore<D> {
    fn default() -> Self {
        Self {
            live: HashMap::new(),
        }
    }
}
impl<D> Index<&u64> for DocumentStore<D> {
    type Output = D;
    fn index(&self, id: &u64) -> &D {
        &self.live[id]
    }
}
impl<D> DocumentStore<D> {
    pub fn get(&self, id: &u64) -> Option<&D> {
        self.live.get(id)
    }
    pub fn get_mut(&mut self, id: &u64) -> Option<&mut D> {
        self.live.get_mut(id)
    }
    pub fn contains_key(&self, id: &u64) -> bool {
        self.live.contains_key(id)
    }
    pub fn keys(&self) -> impl Iterator<Item = &u64> {
        self.live.keys()
    }
    pub fn values(&self) -> hash_map::Values<'_, u64, D> {
        self.live.values()
    }
    pub fn values_mut(&mut self) -> hash_map::ValuesMut<'_, u64, D> {
        self.live.values_mut()
    }
    pub fn iter(&self) -> hash_map::Iter<'_, u64, D> {
        self.live.iter()
    }
}
impl<D: SavingDocument> DocumentStore<D> {
    /// Late callbacks may not settle another save or update its window state.
    pub fn pending_save(&mut self, id: u64, ticket: super::SaveTicket) -> Option<&mut D> {
        self.live
            .get_mut(&id)
            .filter(|d| d.save_state().ticket() == Some(ticket))
    }
}
impl<D: LiveDocument> DocumentStore<D> {
    pub fn register(&mut self, doc: D) {
        let hash_map::Entry::Vacant(slot) = self.live.entry(doc.id()) else {
            panic!("duplicate live document ID");
        };
        slot.insert(doc);
    }

    pub fn release_unused(
        &mut self,
        tabs: &HashSet<u64>,
        retained: impl Fn(u64) -> bool,
    ) -> Vec<D> {
        self.live
            .extract_if(|id, doc| !tabs.contains(id) && !retained(*id) && !doc.saving())
            .map(|(_, doc)| doc)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Draft(u64, bool);
    impl LiveDocument for Draft {
        fn id(&self) -> u64 {
            self.0
        }
        fn saving(&self) -> bool {
            self.1
        }
    }
    #[test]
    fn tabs_extensions_and_pending_saves_hold_independent_references() {
        let mut store = DocumentStore::default();
        for id in 1..=4 {
            store.register(Draft(id, id == 3));
        }
        let released = store.release_unused(&HashSet::from([1]), |id| id == 2);
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].id(), 4);
        assert_eq!(store.release_unused(&HashSet::new(), |_| false).len(), 2);
        store.get_mut(&3).unwrap().1 = false;
        assert_eq!(store.release_unused(&HashSet::new(), |_| false)[0].id(), 3);
        assert!(store.keys().next().is_none());
    }

    #[test]
    fn a_pending_save_retains_the_document_until_it_finishes() {
        use crate::document::{ContentHash, SaveState};

        struct Pending(u64, SaveState);
        impl LiveDocument for Pending {
            fn id(&self) -> u64 {
                self.0
            }
            fn saving(&self) -> bool {
                self.1.saving()
            }
        }

        impl SavingDocument for Pending {
            fn save_state(&self) -> &SaveState {
                &self.1
            }
        }
        let mut store = DocumentStore::default();
        let mut save = SaveState::new(ContentHash::new(b"on disk"), 1);
        assert!(save.claim());
        store.register(Pending(9, save));
        assert!(store.release_unused(&HashSet::new(), |_| false).is_empty());

        let first = store[&9].1.ticket().unwrap();
        store.pending_save(9, first).unwrap().1.cancel();
        assert!(store.get_mut(&9).unwrap().1.claim());
        let retry = store[&9].1.ticket().unwrap();
        assert!(store.pending_save(9, first).is_none());
        assert!(store.release_unused(&HashSet::new(), |_| false).is_empty());
        store.pending_save(9, retry).unwrap().1.fail();
        assert!(store.pending_save(9, retry).is_none());
        assert_eq!(store.release_unused(&HashSet::new(), |_| false)[0].id(), 9);
    }
}
