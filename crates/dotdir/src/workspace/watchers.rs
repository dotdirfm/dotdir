//! A single OS watch per canonical directory, with window-local subscription IDs.
use dotdir_core::watch::{EventCallback, FsWatcher};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::{Arc, Mutex},
};

type Listeners = Arc<Mutex<HashMap<u64, EventCallback>>>;

pub(crate) struct DirectoryWatches {
    watcher: FsWatcher,
    listeners: Listeners,
}

impl DirectoryWatches {
    pub fn new() -> Option<Rc<Self>> {
        let listeners = Listeners::default();
        let routes = listeners.clone();
        let watcher = FsWatcher::new(Arc::new(move |key, event, file| {
            let Some((id, local)) = key.split_once('/') else {
                return;
            };
            let Ok(id) = id.parse::<u64>() else { return };
            let listener = routes.lock().unwrap().get(&id).cloned();
            if let Some(callback) = listener {
                callback(local, event, file);
            }
        }))
        .ok()?;
        Some(Rc::new(Self { watcher, listeners }))
    }
    pub fn subscribe(self: &Rc<Self>, id: u64, callback: EventCallback) -> WindowWatches {
        self.listeners.lock().unwrap().insert(id, callback);
        WindowWatches {
            id,
            subscriptions: Default::default(),
            shared: self.clone(),
        }
    }
}

pub(crate) struct WindowWatches {
    id: u64,
    subscriptions: RefCell<HashSet<String>>,
    shared: Rc<DirectoryWatches>,
}
impl WindowWatches {
    pub fn add(&self, local: &str, path: &str) {
        let key = format!("{}/{local}", self.id);
        if self.shared.watcher.add(&key, path) {
            self.subscriptions.borrow_mut().insert(key);
        }
    }
    pub fn remove(&self, local: &str) {
        let key = format!("{}/{local}", self.id);
        self.subscriptions.borrow_mut().remove(&key);
        self.shared.watcher.remove(&key);
    }
}
impl Drop for WindowWatches {
    fn drop(&mut self) {
        self.shared.listeners.lock().unwrap().remove(&self.id);
        for key in self.subscriptions.get_mut().drain() {
            self.shared.watcher.remove(&key);
        }
    }
}

#[test]
fn same_tab_number_in_two_windows_has_independent_lifetime() {
    let dir = tempfile::tempdir().unwrap();
    let shared = DirectoryWatches::new().unwrap();
    let a = shared.subscribe(1, Arc::new(|_, _, _| {}));
    let b = shared.subscribe(2, Arc::new(|_, _, _| {}));
    a.add("1", dir.path().to_str().unwrap());
    b.add("1", dir.path().to_str().unwrap());
    drop(a);
    assert_eq!(shared.listeners.lock().unwrap().len(), 1);
    assert!(b.subscriptions.borrow().contains("2/1"));
    drop(b);
    assert!(shared.listeners.lock().unwrap().is_empty());
}
