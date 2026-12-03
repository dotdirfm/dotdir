use super::{CORNER_RADIUS, Sender};
use gtk::{
    cairo::{Format, ImageSurface, RectangleInt, Region},
    prelude::*,
};
use webkit2gtk::{SnapshotOptions, SnapshotRegion, WebViewExt};
use wry::WebViewExtUnix;

pub(crate) fn round(view: &wry::WebView, rect: wry::Rect) {
    // Wry wraps the X11 child window in a GTK toplevel. GDK scales its logical region.
    let Some(container) = view.webview().toplevel() else {
        return;
    };
    let size = rect.size.to_logical::<i32>(container.scale_factor() as f64);
    let (width, height) = (size.width, size.height);
    let radius = (CORNER_RADIUS as i32).min(width / 2).min(height / 2);
    if radius <= 0 {
        container.shape_combine_region(None);
        return;
    }
    let mut rows = vec![RectangleInt::new(0, radius, width, height - 2 * radius)];
    for y in 0..radius {
        let dy = (radius - y) as f32 - 0.5;
        let inset = (radius as f32 - ((radius * radius) as f32 - dy * dy).sqrt()).round() as i32;
        for row in [y, height - 1 - y] {
            rows.push(RectangleInt::new(inset, row, width - 2 * inset, 1));
        }
    }
    container.shape_combine_region(Some(&Region::create_rectangles(&rows)));
}

pub(super) fn capture(view: &wry::WebView, send: Sender) {
    view.webview().snapshot(
        SnapshotRegion::Visible,
        SnapshotOptions::empty(),
        None::<&gtk::gio::Cancellable>,
        move |result| {
            if !send.is_closed() {
                let pixels = result
                    .ok()
                    .and_then(|surface| ImageSurface::try_from(surface).ok())
                    .and_then(pixels);
                let _ = send.try_send(pixels);
            }
        },
    );
}

fn pixels(surface: ImageSurface) -> Option<image::RgbaImage> {
    let format = surface.format();
    if !matches!(format, Format::ARgb32 | Format::Rgb24) {
        return None;
    }
    let width = surface.width() as u32;
    let height = surface.height() as u32;
    let mut output = image::RgbaImage::new(width, height);
    surface
        .with_data(|bytes| {
            // Cairo stores native-endian ARGB words with an optional unused alpha byte.
            for (row, dest) in bytes
                .chunks_exact(surface.stride() as usize)
                .zip(output.rows_mut())
            {
                for (src, pixel) in row.chunks_exact(4).zip(dest) {
                    let mut bgra = u32::from_ne_bytes(src.try_into().unwrap()).to_le_bytes();
                    if format == Format::Rgb24 {
                        bgra[3] = 255;
                    }
                    pixel.0 = bgra;
                }
            }
        })
        .ok()?;
    Some(output)
}
