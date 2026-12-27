//! Native media provider. The host supplies readers and presents decoded frames.
mod raster;
pub use raster::{decode_bgra, prefetch_bgra};

#[cfg(any(windows, target_os = "linux", test))]
pub mod mpv;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaDeclaration<'a> {
    pub priority: i32,
    #[serde(borrow)]
    pub images: Vec<&'a str>,
    #[serde(borrow)]
    videos: Vec<&'a str>,
    #[serde(borrow)]
    mpv_videos: Vec<&'a str>,
}
impl<'a> MediaDeclaration<'a> {
    pub fn video_extensions(&self) -> impl Iterator<Item = &'a str> {
        let extra = if cfg!(any(windows, target_os = "linux")) {
            self.mpv_videos.as_slice()
        } else {
            &[]
        };
        self.videos.iter().chain(extra).copied()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StillFormat {
    Raster(image::ImageFormat),
    Svg,
}

pub fn image_extension(ext: &str) -> Option<StillFormat> {
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some(StillFormat::Raster(image::ImageFormat::Png)),
        "jpg" | "jpeg" => Some(StillFormat::Raster(image::ImageFormat::Jpeg)),
        "gif" => Some(StillFormat::Raster(image::ImageFormat::Gif)),
        "webp" => Some(StillFormat::Raster(image::ImageFormat::WebP)),
        "bmp" => Some(StillFormat::Raster(image::ImageFormat::Bmp)),
        "ico" => Some(StillFormat::Raster(image::ImageFormat::Ico)),
        "svg" => Some(StillFormat::Svg),
        "tif" | "tiff" => Some(StillFormat::Raster(image::ImageFormat::Tiff)),
        _ => None,
    }
}
