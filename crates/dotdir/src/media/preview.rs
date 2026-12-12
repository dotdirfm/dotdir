//! One preview at a time. A file watch can replace an in-flight read even when
//! the path hasn't changed, so completions are identified by generation.
use super::{image_format, is_video};
use crate::{
    archive::{Location, PREVIEW_LIMIT, VirtualFile},
    filesystems::Filesystems,
};
use anyhow::{Result, ensure};
use dotdir_core::copy::CancelToken;
use dotdir_image_viewer::{StillFormat, decode_bgra};
use gpui_kit::{Image, ImageFormat, RenderImage, SvgRenderer};
use std::{io::BufReader, sync::Arc};

pub(super) enum MediaData {
    Image(Arc<RenderImage>),
    Avif(Vec<u8>),
    Video(VirtualFile, String),
}

#[derive(Default)]
pub(super) struct Preview {
    epoch: usize,
    cancel: CancelToken,
    detected: Option<StillFormat>,
    bytes: Option<Vec<u8>>,
}

impl Preview {
    pub fn new(preloaded: Option<(StillFormat, Vec<u8>)>) -> Self {
        let (detected, bytes) = preloaded.unzip();
        Self {
            detected,
            bytes,
            epoch: 0,
            cancel: CancelToken::new(),
        }
    }

    pub fn epoch(&self) -> usize {
        self.epoch
    }

    pub fn navigate(&mut self) {
        self.detected = None;
        self.bytes = None;
    }

    pub fn begin(&mut self, path: &Location) -> Request {
        self.cancel.cancel();
        self.cancel = CancelToken::new();
        self.epoch = self.epoch.wrapping_add(1);
        let format = self.detected.or_else(|| image_format(path));
        let kind = match format {
            Some(format) => Kind::Still(format),
            None if is_video(path.name_path()) => Kind::Video,
            None if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("avif")) =>
            {
                Kind::Avif
            }
            None => Kind::Unknown,
        };
        Request {
            path: path.clone(),
            kind,
            bytes: self.bytes.take(),
            cancel: self.cancel.clone(),
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

enum Kind {
    Still(StillFormat),
    Avif,
    Video,
    Unknown,
}

pub(super) struct Request {
    path: Location,
    kind: Kind,
    bytes: Option<Vec<u8>>,
    cancel: CancelToken,
}

impl Request {
    pub fn video(&self) -> bool {
        matches!(self.kind, Kind::Video)
    }

    pub fn native_path(&self) -> Option<&std::path::Path> {
        match self.kind {
            Kind::Avif => self.path.local(),
            Kind::Video if !cfg!(any(windows, target_os = "linux")) => self.path.local(),
            _ => None,
        }
    }

    pub fn read(self, fs: &Filesystems, svg: SvgRenderer) -> Result<MediaData> {
        let Self {
            path,
            kind,
            bytes,
            cancel,
        } = self;
        ensure!(!cancel.is_cancelled(), "Preview cancelled");
        let stream_local = path.local().is_some() && bytes.is_none();
        let read_bytes = || match (bytes, path.local()) {
            (Some(bytes), _) => Ok(bytes),
            (_, Some(local)) => Ok(std::fs::read(local)?),
            _ => path.read_limited(fs, PREVIEW_LIMIT, &cancel),
        };
        match kind {
            Kind::Video => {
                let extension = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .unwrap_or_default();
                Ok(MediaData::Video(
                    path.open_seekable(fs, &cancel)?,
                    extension.to_ascii_lowercase(),
                ))
            }
            Kind::Still(StillFormat::Raster(codec)) => {
                let file = if stream_local {
                    path.open_seekable(fs, &cancel)?
                } else {
                    VirtualFile::memory(read_bytes()?)
                };
                let frames = decode_bgra(BufReader::new(file), codec, || cancel.is_cancelled())?;
                Ok(MediaData::Image(Arc::new(RenderImage::new(frames))))
            }
            Kind::Still(StillFormat::Svg) => Ok(MediaData::Image(
                Image::from_bytes(ImageFormat::Svg, read_bytes()?).to_image_data(svg)?,
            )),
            Kind::Avif => Ok(MediaData::Avif(read_bytes()?)),
            Kind::Unknown => anyhow::bail!("Unsupported image format"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::Archive;
    use std::io::{Cursor, Write};

    fn png() -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image::RgbaImage::new(1, 1)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    fn load(request: Request) -> Result<MediaData> {
        request.read(
            &Filesystems::new(Default::default()),
            SvgRenderer::new(Arc::new(())),
        )
    }

    #[test]
    fn reload_consumes_detected_bytes_once_and_cancels_stale_requests() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("misnamed.mp4");
        let path = Location::Local(file.clone());
        let mut preview = Preview::new(Some((
            dotdir_image_viewer::image_extension("png").unwrap(),
            png(),
        )));
        assert!(matches!(
            load(preview.begin(&path)),
            Ok(MediaData::Image(_))
        ));
        std::fs::write(&file, b"broken").unwrap();
        assert!(load(preview.begin(&path)).is_err());
        let stale = preview.begin(&path);
        let epoch = preview.epoch();
        std::fs::write(&file, png()).unwrap();
        assert!(matches!(
            load(preview.begin(&path)),
            Ok(MediaData::Image(_))
        ));
        assert_ne!(epoch, preview.epoch());
        assert!(stale.cancel.is_cancelled());
        preview.navigate();
        let video = preview.begin(&path);
        assert!(video.video());
        drop(preview);
        assert!(video.cancel.is_cancelled());
    }

    #[test]
    fn previews_nested_archive_images_without_extracting_to_disk() {
        fn zip(name: &str, data: &[u8]) -> Vec<u8> {
            let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
            writer.finish().unwrap().into_inner()
        }
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("outer.zip");
        std::fs::write(&file, zip("inner.zip", &zip("image.png", &png()))).unwrap();
        let mount = |path| Archive::mount_location(path, &dotdir_zip::ZIP).unwrap();
        let outer = mount(file.into());
        let inner = mount(outer.resolve_archive_member("inner.zip").unwrap());
        let path = inner.resolve_archive_member("image.png").unwrap();
        let mut preview = Preview::default();
        assert!(matches!(
            load(preview.begin(&path)),
            Ok(MediaData::Image(_))
        ));
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
    }
}
