use super::{CORNER_RADIUS, Surface};
use gpui_kit::{App, AppContext, RenderImage, Window};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[cfg_attr(target_os = "macos", path = "snapshot/macos.rs")]
#[cfg_attr(target_os = "windows", path = "snapshot/windows.rs")]
#[cfg_attr(target_os = "linux", path = "snapshot/linux.rs")]
mod platform;

pub(super) use platform::round;
type Sender = async_channel::Sender<Option<image::RgbaImage>>;

pub(super) struct Snapshot {
    pending: Option<async_channel::Receiver<Option<image::RgbaImage>>>,
    started: Instant,
    frame: Option<Arc<RenderImage>>,
}

impl Surface {
    // Capture once per modal. Keep the live view visible until its replacement is ready.
    pub(crate) fn backdrop(&self, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
        self.set_active(false);
        let mut slot = self.snapshot.borrow_mut();
        let snapshot = slot.get_or_insert_with(|| {
            let (send, recv) = async_channel::bounded(1);
            platform::capture(&self.view, send);
            cx.new(|cx| {
                cx.on_release(|snapshot: &mut Snapshot, cx| {
                    if let Some(frame) = snapshot.frame.take() {
                        cx.drop_image(frame, None);
                    }
                })
                .detach();
                Snapshot {
                    pending: Some(recv),
                    started: Instant::now(),
                    frame: None,
                }
            })
        });
        let state = snapshot.read(cx);
        if let Some(pending) = &state.pending {
            match pending.try_recv() {
                Err(async_channel::TryRecvError::Empty)
                    if state.started.elapsed() < Duration::from_secs(2) =>
                {
                    // Keep the dialog usable even if a busy browser needs longer to reply.
                    if state.started.elapsed() >= Duration::from_millis(150) {
                        self.hide_native();
                    }
                    window.request_animation_frame();
                    return None;
                }
                result => {
                    snapshot.update(cx, |state, _| {
                        state.pending = None;
                        state.frame = result.ok().flatten().map(|pixels| {
                            Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
                                pixels
                            )]))
                        });
                    });
                    self.hide_native();
                }
            }
        }
        snapshot.read(cx).frame.clone()
    }
}
