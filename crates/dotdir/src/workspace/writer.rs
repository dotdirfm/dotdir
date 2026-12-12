//! Only routine checkpoints are asynchronous. Before a synchronous exit
//! checkpoint or removal, fence the window so no older write can follow it.
use super::{CursorPosition, SavedLocation, StateDb, WindowSession};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

struct Snapshot {
    session: WindowSession,
    cursors: Vec<(SavedLocation, CursorPosition)>,
}

#[derive(Default)]
struct Queue {
    latest: BTreeMap<u64, Snapshot>,
    failures: BTreeMap<u64, String>,
}

enum Command {
    Wake,
    Fence(u64, mpsc::Sender<()>),
}

pub(super) struct Writer {
    queue: Arc<Mutex<Queue>>,
    sender: mpsc::Sender<Command>,
}

impl Writer {
    pub fn new(mut db: StateDb) -> Self {
        let queue = Arc::new(Mutex::new(Queue::default()));
        let (sender, receiver) = mpsc::channel();
        let pending = queue.clone();
        std::thread::spawn(move || {
            let mut committed = BTreeMap::new();
            let mut retry = false;
            loop {
                let cmd = if retry {
                    receiver.recv_timeout(Duration::from_millis(500))
                } else {
                    receiver
                        .recv()
                        .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                };
                match cmd {
                    Ok(Command::Fence(id, ack)) => {
                        let mut q = pending.lock().unwrap();
                        q.latest.remove(&id);
                        q.failures.remove(&id);
                        committed.remove(&id);
                        let _ = ack.send(());
                        continue;
                    }
                    Ok(Command::Wake) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
                // Never hold the queue lock while waiting for SQLite.
                let batch = std::mem::take(&mut pending.lock().unwrap().latest);
                retry = false;
                for (id, snapshot) in batch {
                    match db.save_session(
                        &snapshot.session,
                        snapshot.cursors.iter().cloned(),
                        committed.get(&id),
                        None,
                    ) {
                        Ok(()) => {
                            committed.insert(id, snapshot.session);
                            pending.lock().unwrap().failures.remove(&id);
                        }
                        Err(error) => {
                            let mut q = pending.lock().unwrap();
                            if !q.failures.contains_key(&id) {
                                eprintln!("Retrying window recovery checkpoint: {error:#}");
                            }
                            q.failures.insert(id, error.to_string());
                            q.latest.entry(id).or_insert(snapshot);
                            retry = true;
                        }
                    }
                }
            }
        });
        Self { queue, sender }
    }

    pub fn schedule(
        &self,
        session: WindowSession,
        cursors: impl Iterator<Item = (SavedLocation, CursorPosition)>,
    ) -> anyhow::Result<()> {
        let id = session.id;
        let snapshot = Snapshot {
            session,
            cursors: cursors.collect(),
        };
        let mut q = self.queue.lock().unwrap();
        if q.latest.insert(id, snapshot).is_none() {
            self.sender
                .send(Command::Wake)
                .map_err(|_| anyhow::anyhow!("Profile writer stopped"))?;
        }
        Ok(())
    }

    pub fn failure(&self, id: u64) -> Option<String> {
        self.queue.lock().unwrap().failures.remove(&id)
    }

    // Only the UI thread enqueues snapshots. Its final synchronous write
    // supersedes any queued retry for this window, including unsaved drafts.
    pub fn fence(&self, id: u64) -> anyhow::Result<()> {
        let (reply, wait) = mpsc::channel();
        self.sender
            .send(Command::Fence(id, reply))
            .map_err(|_| anyhow::anyhow!("Profile writer stopped"))?;
        Ok(wait.recv()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Settings;

    #[test]
    fn failed_checkpoint_retries_latest_only_and_respects_close() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state.sqlite3");
        let db = StateDb::open(&path)?;
        let writer = Writer::new(db.writer_connection()?);
        let lock = rusqlite::Connection::open(&path)?;
        lock.execute_batch("BEGIN IMMEDIATE")?;
        let mut session = WindowSession::from_settings(&Settings::default());
        let id = session.id;
        let wait_until = |predicate: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(4);
            while !predicate() {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        writer.schedule(session.clone(), std::iter::empty())?;
        wait_until(&|| writer.failure(id).is_some());
        session.split = 0.7;
        writer.schedule(session.clone(), std::iter::empty())?;
        lock.execute_batch("ROLLBACK")?;
        wait_until(&|| {
            db.windows()
                .unwrap()
                .get(&id)
                .is_some_and(|s| s.split == 0.7)
        });
        lock.execute_batch("BEGIN IMMEDIATE")?;
        writer.schedule(session, std::iter::empty())?;
        writer.fence(id)?;
        lock.execute_batch("ROLLBACK")?;
        db.remove_window(id)?;
        std::thread::sleep(Duration::from_millis(600));
        assert!(db.windows()?.is_empty());
        Ok(())
    }
}
