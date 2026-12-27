//! Speculative reads stay off the UI thread, including the final freshness check.
//! Navigation takes ownership of a matching task, even if it is still decoding.
use super::{Gallery, Location, StillFormat, image_format};
use dotdir_core::{copy::CancelToken, replacement::check_source};
use gpui_kit::{BackgroundExecutor, Priority, RenderImage, Task};
use std::{
    fs::{File, Metadata},
    io::BufReader,
    path::{Path, PathBuf},
    sync::Arc,
};

// Two speculative frames plus the previous frame, at most 96 MiB extra.
// The current frame only shares ownership of the displayed pixels.
const SLOT_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Prefetch {
    direction: isize,
    queued: Vec<Pending>,
    current: Option<Pending>,
    previous: Option<Pending>,
}

impl Prefetch {
    pub fn navigate(&mut self, delta: isize, path: &Location) -> Option<Pending> {
        self.direction = delta.signum();
        let previous = std::mem::replace(&mut self.previous, self.current.take());
        let local = path.local()?;
        if let Some(previous) = previous.filter(|p| p.path == local) {
            return Some(previous);
        }
        let index = self.queued.iter().position(|p| p.path == local)?;
        Some(self.queued.swap_remove(index))
    }

    pub fn displayed(
        &mut self,
        location: &Location,
        revision: Option<Metadata>,
        image: &Arc<RenderImage>,
    ) {
        self.current = None;
        let (Some(path), Some(revision)) = (location.local(), revision) else {
            return;
        };
        if revision.is_file()
            && image.frame_count() == 1
            && image
                .as_bytes(0)
                .is_some_and(|pixels| pixels.len() as u64 <= SLOT_BYTES)
        {
            self.current = Some(Pending {
                path: path.to_owned(),
                task: Task::ready(Some((revision, image.clone()))),
                cancel: CancelToken::new(),
            });
        }
    }

    pub fn clear(&mut self) {
        self.current = None;
        self.previous = None;
        self.queued.clear();
    }

    pub fn schedule(&mut self, gallery: &Gallery, executor: &BackgroundExecutor) {
        if gallery.index.is_none() {
            self.clear();
            return;
        }
        // With no navigation history either neighbor is equally likely.
        let offsets = match self.direction {
            0 => [1, -1],
            step => [step, 2 * step],
        };
        let mut old = std::mem::take(&mut self.queued);
        for offset in offsets {
            let Some(location) = gallery.neighbor(offset) else {
                continue;
            };
            let (Some(StillFormat::Raster(codec)), Location::Local(path)) =
                (image_format(&location), location)
            else {
                continue;
            };
            if let Some(i) = old.iter().position(|p| p.path == path) {
                self.queued.push(old.swap_remove(i));
                continue;
            }
            let cancel = CancelToken::new();
            let token = cancel.clone();
            let file = path.clone();
            let task = executor
                .spawn_with_priority(Priority::Low, async move { decode(&file, codec, &token) });
            self.queued.push(Pending { path, task, cancel });
        }
    }
}

pub(super) struct Pending {
    path: PathBuf,
    task: Task<Option<(Metadata, Arc<RenderImage>)>>,
    cancel: CancelToken,
}

impl Pending {
    pub async fn image(mut self) -> Option<(Metadata, Arc<RenderImage>)> {
        let (revision, image) = (&mut self.task).await?;
        check_source(&self.path, &revision).ok()?;
        Some((revision, image))
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

fn decode(
    path: &Path,
    codec: image::ImageFormat,
    cancel: &CancelToken,
) -> Option<(Metadata, Arc<RenderImage>)> {
    let revision = path.symlink_metadata().ok()?;
    if !revision.is_file() || revision.len() > SLOT_BYTES || cancel.is_cancelled() {
        return None;
    }
    let file = File::open(path).ok()?;
    let frames =
        dotdir_image_viewer::prefetch_bgra(BufReader::new(file), codec, SLOT_BYTES, || {
            cancel.is_cancelled()
        })
        .ok()??;
    Some((revision, Arc::new(RenderImage::new(frames))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;

    fn names(queue: &Prefetch) -> Vec<&str> {
        queue
            .queued
            .iter()
            .map(|p| p.path.file_name().unwrap().to_str().unwrap())
            .collect()
    }

    #[gpui_kit::test]
    fn follows_arrows_reuses_overlapping_work_and_cancels_on_reversal(cx: &mut TestAppContext) {
        let temp = tempfile::tempdir().unwrap();
        let mut gallery = Gallery {
            paths: (0..7)
                .map(|i| Location::Local(temp.path().join(format!("{i}.png"))))
                .collect(),
            index: Some(2),
        };
        let mut queue = Prefetch::default();
        queue.schedule(&gallery, &cx.executor());
        assert_eq!(names(&queue), ["3.png", "1.png"]);
        let left = queue.queued[1].cancel.clone();
        let next = queue.navigate(1, &gallery.paths[3]).unwrap();
        gallery.index = Some(3);
        queue.schedule(&gallery, &cx.executor());
        assert!(left.is_cancelled());
        assert!(!next.cancel.is_cancelled());
        assert_eq!(names(&queue), ["4.png", "5.png"]);
        let fifth = queue.queued[1].cancel.clone();
        gallery.index = Some(4);
        drop(queue.navigate(1, &gallery.paths[4]).unwrap());
        queue.schedule(&gallery, &cx.executor());
        assert_eq!(names(&queue), ["5.png", "6.png"]);
        assert!(!fifth.is_cancelled());
        gallery.index = Some(3);
        queue.navigate(-1, &gallery.paths[3]);
        queue.schedule(&gallery, &cx.executor());
        assert_eq!(names(&queue), ["2.png", "1.png"]);
        assert!(fifth.is_cancelled());
        let remaining = queue.queued[0].cancel.clone();
        drop(queue);
        assert!(remaining.is_cancelled());
    }

    #[gpui_kit::test]
    async fn uses_pending_reads_and_rejects_replaced_files(cx: &mut TestAppContext) {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("neighbor.png");
        image::RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]))
            .save(&path)
            .unwrap();
        let gallery = Gallery {
            paths: vec![
                temp.path().join("first.jpg").into(),
                Location::Local(path.clone()),
                temp.path().join("clip.mp4").into(),
            ],
            index: Some(0),
        };
        let mut queue = Prefetch::default();
        queue.schedule(&gallery, &cx.executor());
        let pending = queue.navigate(1, &gallery.paths[1]).unwrap();
        let (revision, image) = pending.image().await.unwrap();
        assert_eq!(image.as_bytes(0).unwrap(), [3, 2, 1, 255]);
        queue.displayed(&gallery.paths[1], Some(revision), &image);
        assert!(queue.navigate(-1, &gallery.paths[0]).is_none());
        let back = queue.navigate(1, &gallery.paths[1]).unwrap();
        let (_, cached) = back.image().await.unwrap();
        assert!(Arc::ptr_eq(&cached, &image));
        queue.schedule(&gallery, &cx.executor());
        assert_eq!(names(&queue), ["neighbor.png"]);
        cx.executor().run_until_parked();
        std::fs::write(&path, "replaced").unwrap();
        assert!(
            queue
                .navigate(1, &gallery.paths[1])
                .unwrap()
                .image()
                .await
                .is_none()
        );
    }
}
