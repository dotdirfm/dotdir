//! One consumer per window. Producers never wait for the UI thread.
use super::{DotDir, Message};
use gpui_kit::{Context, Window};
use std::time::{Duration, Instant};

use crate::folder_sizes::FolderSizeEvent;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

// Only idempotent invalidations and absolute progress are replaceable. One
// FIFO token per key retains the earliest wakeup. Requests, completions and
// ordered protocol traffic always keep their individual positions in the FIFO.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Key {
    Watch(u64),
    Scan(u64),
    Stale(u64),
}
impl Key {
    fn classify(message: &Message) -> Option<(Self, u64)> {
        match message {
            Message::Watch(id) => Some((Self::Watch(*id), 0)),
            Message::FolderSize(FolderSizeEvent::Progress(id, bytes)) => {
                Some((Self::Scan(*id), *bytes))
            }
            Message::FolderSize(FolderSizeEvent::Changed(id)) => Some((Self::Stale(*id), 0)),
            _ => None,
        }
    }
}
type Pending = Arc<Mutex<HashMap<Key, u64>>>;
#[derive(Clone)]
pub(crate) struct WindowSender {
    tx: async_channel::Sender<Message>,
    pending: Pending,
}
pub(super) struct WindowReceiver {
    rx: async_channel::Receiver<Message>,
    pending: Pending,
}
impl WindowSender {
    pub fn send(&self, message: Message) -> Result<(), async_channel::TrySendError<Message>> {
        let Some((key, value)) = Key::classify(&message) else {
            return self.tx.try_send(message);
        };
        let mut pending = self.pending.lock().unwrap();
        if self.tx.is_closed() {
            return Err(async_channel::TrySendError::Closed(message));
        }
        if pending.insert(key, value).is_some() {
            return Ok(());
        }
        self.tx.try_send(message).inspect_err(|_| {
            pending.remove(&key);
        })
    }
}
impl WindowReceiver {
    fn take(&self, mut message: Message) -> Message {
        if let Some((key, _)) = Key::classify(&message) {
            let latest = self.pending.lock().unwrap().remove(&key);
            if let (Message::FolderSize(FolderSizeEvent::Progress(_, bytes)), Some(value)) =
                (&mut message, latest)
            {
                *bytes = value;
            }
        }
        message
    }
}
impl Drop for WindowReceiver {
    fn drop(&mut self) {
        self.rx.close();
        self.pending.lock().unwrap().clear();
    }
}
pub(super) fn channel() -> (WindowSender, WindowReceiver) {
    let (tx, rx) = async_channel::unbounded();
    let pending = Pending::default();
    (
        WindowSender {
            tx,
            pending: pending.clone(),
        },
        WindowReceiver { rx, pending },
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
            let first = if baseline || !rx.is_empty() {
                cx.background_executor().timer(ACTIVE).await;
                None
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
            if first.is_some()
                && let Some(rest) = Duration::from_millis(8).checked_sub(waiting.elapsed())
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
        assert!(tx.pending.lock().unwrap().is_empty());
        assert!(tx.send(Message::Watch(2)).is_ok());
        assert_eq!(inbox.rx.len(), 1);
    }
    #[test]
    fn closing_window_disconnects_producers() {
        let (tx, rx) = channel();
        assert!(tx.send(Message::Watch(7)).is_ok());
        drop(rx);
        assert!(tx.pending.lock().unwrap().is_empty());
        assert!(tx.send(Message::Watch(7)).is_err());
        assert!(tx.send(Message::MountedRoots(vec![])).is_err());
    }
}
