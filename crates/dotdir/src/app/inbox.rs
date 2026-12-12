//! One consumer per window. Producers never wait for the UI thread.
use super::{DotDir, Message};
use gpui_kit::{Context, Window};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(crate) struct WindowSender(async_channel::Sender<Message>);

impl WindowSender {
    pub fn send(&self, message: Message) -> Result<(), async_channel::TrySendError<Message>> {
        self.0.try_send(message)
    }
}

pub(super) fn channel() -> (WindowSender, async_channel::Receiver<Message>) {
    let (tx, rx) = async_channel::unbounded();
    (WindowSender(tx), rx)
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
    rx: async_channel::Receiver<Message>,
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
                this.tick(batch(first, &rx), window, cx);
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
    fn closing_window_disconnects_producers() {
        let (tx, rx) = channel();
        drop(rx);
        assert!(tx.send(Message::MountedRoots(vec![])).is_err());
    }
}
