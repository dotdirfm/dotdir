//! One consumer per window. Bound background traffic without blocking the UI sender.
use super::{DotDir, Message};
use gpui_kit::{Context, Window};
use std::time::{Duration, Instant};

use crate::folder_sizes::FolderSizeEvent;
use std::{
    collections::HashMap,
    sync::{Arc, Condvar, Mutex},
};

// Only idempotent invalidations and absolute progress are replaceable. One
// FIFO token per key retains the earliest wakeup. Requests, completions and
// ordered protocol traffic always keep their individual positions in the FIFO.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Key {
    Watch(u64),
    Scan(u64),
    Stale(u64),
    Diagnostics(u64, u64, i32),
}
impl Key {
    fn classify(message: &Message) -> Option<Self> {
        match message {
            Message::Watch(id) => Some(Self::Watch(*id)),
            Message::FolderSize(FolderSizeEvent::Progress(id, _)) => Some(Self::Scan(*id)),
            Message::FolderSize(FolderSizeEvent::Changed(id)) => Some(Self::Stale(*id)),
            Message::Lsp(crate::lsp::Notice::Diagnostics {
                session,
                document,
                revision,
                ..
            }) => Some(Self::Diagnostics(*session, *document, *revision)),
            _ => None,
        }
    }
}

// One FIFO. Keep slots free for completions and for reentrant UI sends. A
// blocked worker owns its payload and wakes on consumption or receiver drop.
const NORMAL: usize = LIMIT;
const COMPLETION: usize = NORMAL + 64;
const CAPACITY: usize = COMPLETION + 64;

#[derive(Default)]
struct State {
    replacements: HashMap<Key, Option<Message>>,
    high_water: [usize; 4],
    waits: [usize; 4],
}
struct Queue {
    owner: std::thread::ThreadId,
    state: Mutex<State>,
    room: Condvar,
}
#[derive(Clone)]
pub(crate) struct WindowSender {
    tx: async_channel::Sender<Message>,
    queue: Arc<Queue>,
}
pub(super) struct WindowReceiver {
    rx: async_channel::Receiver<Message>,
    queue: Arc<Queue>,
}
impl WindowSender {
    pub fn send(&self, message: Message) -> Result<(), async_channel::TrySendError<Message>> {
        let (source, limit) = if std::thread::current().id() == self.queue.owner {
            (0, CAPACITY)
        } else {
            match &message {
                Message::Saved { .. }
                | Message::HexSaved(_)
                | Message::ProjectSaved(..)
                | Message::ExtensionReply { .. }
                | Message::SshPrompt(_)
                | Message::ArchivePassword(_) => (1, COMPLETION),
                Message::Lsp(_) | Message::GuestService { .. } | Message::VsCode(_) => (2, NORMAL),
                _ => (3, NORMAL),
            }
        };
        let key = Key::classify(&message);
        let mut state = self.queue.state.lock().unwrap();
        loop {
            if self.tx.is_closed() {
                return Err(async_channel::TrySendError::Closed(message));
            }
            if let Some(key) = key
                && let Some(slot) = state.replacements.get_mut(&key)
            {
                *slot = Some(message);
                return Ok(());
            }
            if self.tx.len() < limit || source == 0 {
                break;
            }
            state.waits[source] += 1;
            state = self.queue.room.wait(state).unwrap();
        }
        self.tx.try_send(message)?;
        state.high_water[source] = state.high_water[source].max(self.tx.len());
        if let Some(key) = key {
            state.replacements.insert(key, None);
        }
        Ok(())
    }
}
impl WindowReceiver {
    fn take(&self, message: Message) -> Message {
        let mut state = self.queue.state.lock().unwrap();
        let latest = Key::classify(&message)
            .and_then(|key| state.replacements.remove(&key))
            .flatten();
        self.queue.room.notify_all();
        latest.unwrap_or(message)
    }
}
impl Drop for WindowReceiver {
    fn drop(&mut self) {
        let mut state = self.queue.state.lock().unwrap();
        self.rx.close();
        state.replacements.clear();
        self.queue.room.notify_all();
        #[cfg(debug_assertions)]
        if state.waits.iter().any(|count| *count > 0) {
            eprintln!(
                "window queue [UI, completion, protocol, other] high water {:?}, waits {:?}",
                state.high_water, state.waits
            );
        }
    }
}
pub(super) fn channel() -> (WindowSender, WindowReceiver) {
    let (tx, rx) = async_channel::bounded(CAPACITY);
    let queue = Arc::new(Queue {
        owner: std::thread::current().id(),
        state: Mutex::default(),
        room: Condvar::new(),
    });
    (
        WindowSender {
            tx,
            queue: queue.clone(),
        },
        WindowReceiver { rx, queue },
    )
}

pub(super) const ACTIVE: Duration = Duration::from_millis(33);
pub(super) const IDLE: Duration = Duration::from_millis(100);
pub(super) const LIMIT: usize = 200;

pub(super) fn batch<T>(
    first: Option<T>,
    rx: &async_channel::Receiver<T>,
) -> impl Iterator<Item = T> + '_ {
    first
        .into_iter()
        .chain(std::iter::from_fn(|| rx.try_recv().ok()))
        .take(LIMIT)
}

// Present the requested file as soon as it reaches the front. Regular
// bursts still yield between batches and retain their original FIFO order.
fn batch_delay(first: &Message, queued: bool) -> Duration {
    if matches!(first, Message::Opened { .. }) {
        Duration::ZERO
    } else if queued {
        ACTIVE
    } else {
        Duration::from_millis(8)
    }
}

pub(super) fn start(
    #[cfg(debug_assertions)] tx: &WindowSender,
    inbox: WindowReceiver,
    window: &mut Window,
    cx: &mut Context<DotDir>,
) {
    #[cfg(debug_assertions)]
    let benchmark = crate::window_benchmark();
    #[cfg(debug_assertions)]
    if benchmark.is_some() {
        let input = tx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(10));
            for _ in 0..60 {
                if input.send(Message::TimingProbe(Instant::now())).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(71));
            }
        });
    }
    cx.spawn_in(window, async move |this, cx| {
        let rx = &inbox.rx;
        let mut delay = ACTIVE;
        loop {
            let waiting = Instant::now();
            #[cfg(debug_assertions)]
            let baseline = benchmark.as_deref() == Some("fixed");
            #[cfg(not(debug_assertions))]
            let baseline = false;
            // Coalesce bursts. A full batch yields to GPUI before taking more.
            let queued = !rx.is_empty();
            // GPUI tests must only wake the scheduler from its owner thread.
            // Poll worker completions on the test clock instead of registering a channel waker.
            let first = if cfg!(test) && !queued {
                cx.background_executor().timer(ACTIVE).await;
                rx.try_recv().ok()
            } else if baseline {
                cx.background_executor().timer(ACTIVE).await;
                None
            } else if queued {
                rx.try_recv().ok()
            } else {
                futures_lite::future::or(async { rx.recv().await.ok() }, async {
                    cx.background_executor().timer(delay).await;
                    None
                })
                .await
            };
            if rx.is_closed() && first.is_none() {
                break;
            }
            // Bound the rate of full housekeeping passes when notifications
            // arrive one by one just after the previous batch drained.
            if let Some(message) = &first
                && let Some(rest) = batch_delay(message, queued).checked_sub(waiting.elapsed())
                && !rest.is_zero()
            {
                cx.background_executor().timer(rest).await;
            }
            let result = this.update_in(cx, |this, window, cx| {
                #[cfg(debug_assertions)]
                let start = Instant::now();
                this.tick(
                    batch(first, rx).map(|message| inbox.take(message)),
                    window,
                    cx,
                );
                #[cfg(debug_assertions)]
                if benchmark.is_some() {
                    eprintln!(
                        "window-tick {} {} {} {} {}",
                        this.window_id,
                        start.elapsed().as_micros(),
                        this.terminals.len(),
                        this.documents.values().count(),
                        this.extensions.len()
                    );
                }
                if this.operation.active().is_some()
                    || this.terminal_has_focus(window, cx)
                    || this.terminals.iter().any(|t| t.command_running())
                    || this.redraw_deadline.is_some()
                    || cx.has_active_drag()
                {
                    ACTIVE
                } else {
                    IDLE
                }
            });
            let Ok(next) = result else {
                break;
            };
            delay = next;
        }
    })
    .detach();
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_a_file_skips_both_batching_delays() {
        for readonly in [true, false] {
            let opened = Message::Opened {
                request: 1,
                pane: 0,
                path: super::super::Location::Local("types.ts".into()),
                readonly,
                target: super::super::FileTab::Permanent,
                byte_mode: super::super::ByteViewMode::Dump,
                hint: None,
                result: Err(anyhow::anyhow!("read error")),
            };
            assert_eq!(batch_delay(&opened, false), Duration::ZERO);
            assert_eq!(batch_delay(&opened, true), Duration::ZERO);
        }
        assert_eq!(batch_delay(&Message::Watch(1), true), ACTIVE);
        assert_eq!(
            batch_delay(&Message::Watch(1), false),
            Duration::from_millis(8)
        );
    }
    #[test]
    fn wakeup_counts_toward_limit_and_overflow_remains_ordered() {
        let (tx, rx) = async_channel::unbounded();
        for n in 0..=LIMIT {
            tx.try_send(n).unwrap();
        }
        let first = rx.try_recv().ok();
        assert!(batch(first, &rx).eq(0..LIMIT));
        assert!(batch(None, &rx).eq([LIMIT]));
        assert!(batch(None, &rx).next().is_none());
    }
    #[test]
    fn bursts_keep_latest_progress_and_ordered_completions_in_one_batch() {
        use FolderSizeEvent::*;
        let (tx, inbox) = channel();
        for n in 0..100_000 {
            assert!(tx.send(Message::Watch(n % 4)).is_ok());
            assert!(tx.send(Message::FolderSize(Progress(1, n))).is_ok());
        }
        assert!(tx.send(Message::HexSaved(Ok(()))).is_ok());
        assert!(
            tx.send(Message::FolderSize(Finished(1, Ok((100_000, None)))))
                .is_ok()
        );
        assert_eq!(inbox.rx.len(), 7);
        let mut received = batch(None, &inbox.rx).map(|v| inbox.take(v));
        assert!(matches!(received.next(), Some(Message::Watch(0))));
        assert!(matches!(
            received.next(),
            Some(Message::FolderSize(Progress(1, 99999)))
        ));
        for id in 1..4 {
            assert!(matches!(received.next(),Some(Message::Watch(i)) if i==id));
        }
        assert!(matches!(received.next(), Some(Message::HexSaved(Ok(())))));
        assert!(matches!(
            received.next(),
            Some(Message::FolderSize(Finished(1, _)))
        ));
        assert!(received.next().is_none());
        assert!(tx.queue.state.lock().unwrap().replacements.is_empty());
        assert!(tx.send(Message::Watch(2)).is_ok());
        assert_eq!(inbox.rx.len(), 1);
    }
    fn diagnostics(document: u64, revision: i32) -> Message {
        Message::Lsp(crate::lsp::Notice::Diagnostics {
            session: 1,
            document,
            revision,
            items: vec![],
        })
    }
    #[test]
    fn slow_consumer_preserves_replies_and_throttles_workers() {
        let (tx, inbox) = channel();
        let producer = tx.clone();
        let task = std::thread::spawn(move || {
            for id in 0..NORMAL as u64 {
                producer
                    .send(Message::GuestService {
                        generation: 0,
                        extension: "test".into(),
                        id,
                        request: serde_json::Value::Null,
                    })
                    .unwrap();
            }
            producer.send(diagnostics(1, 2)).unwrap();
        });
        let until = Instant::now() + Duration::from_secs(3);
        while tx.queue.state.lock().unwrap().waits[2] == 0 {
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
        assert_eq!(inbox.rx.len(), NORMAL);
        let save = tx.clone();
        std::thread::spawn(move || save.send(Message::HexSaved(Ok(()))).unwrap())
            .join()
            .unwrap();
        for n in 0..1000 {
            tx.send(diagnostics(1, 1)).unwrap();
            tx.send(Message::FolderSize(FolderSizeEvent::Progress(1, n)))
                .unwrap();
        }
        assert_eq!(inbox.rx.len(), NORMAL + 3);
        let recv = || inbox.take(inbox.rx.recv_blocking().unwrap());
        for index in 0..NORMAL as u64 {
            assert!(matches!(recv(),Message::GuestService{id,..} if id==index));
        }
        task.join().unwrap();
        assert!(matches!(recv(), Message::HexSaved(Ok(()))));
        assert!(matches!(
            recv(),
            Message::Lsp(crate::lsp::Notice::Diagnostics { revision: 1, .. })
        ));
        assert!(matches!(
            recv(),
            Message::FolderSize(FolderSizeEvent::Progress(1, 999))
        ));
        assert!(matches!(
            recv(),
            Message::Lsp(crate::lsp::Notice::Diagnostics { revision: 2, .. })
        ));
        assert!(inbox.rx.is_empty());
    }
    #[test]
    fn dropping_a_full_window_releases_waiters() {
        let (tx, inbox) = channel();
        for n in 0..NORMAL {
            tx.send(diagnostics(n as u64, 0)).unwrap();
        }
        let worker = std::thread::spawn(move || tx.send(diagnostics(1, 2)).is_err());
        drop(inbox);
        assert!(worker.join().unwrap());
    }
    #[test]
    fn closing_window_disconnects_producers() {
        let (tx, rx) = channel();
        assert!(tx.send(Message::Watch(7)).is_ok());
        drop(rx);
        assert!(tx.queue.state.lock().unwrap().replacements.is_empty());
        assert!(tx.send(Message::Watch(7)).is_err());
        assert!(tx.send(Message::MountedRoots(vec![])).is_err());
    }
}
