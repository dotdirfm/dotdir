use super::{CORNER_RADIUS, Sender};
use objc2_app_kit::NSImage;
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
};
use objc2_foundation::{NSError, NSPoint, NSRect, NSSize};
use wry::WebViewExtMacOS;

pub(crate) fn round(view: &wry::WebView, _: wry::Rect) {
    let native = view.webview();
    native.setWantsLayer(true);
    if let Some(layer) = native.layer() {
        layer.setCornerRadius(CORNER_RADIUS.into());
        layer.setMasksToBounds(true);
    }
}

pub(super) fn capture(view: &wry::WebView, send: Sender) {
    let completion = block2::RcBlock::new(move |image: *mut NSImage, _: *mut NSError| {
        // WebKit supplies a borrowed image valid for the duration of this callback.
        if send.is_closed() {
            return;
        }
        let frame = unsafe { image.as_ref() }.and_then(render_image);
        let _ = send.try_send(frame);
    });
    unsafe {
        view.webview()
            .takeSnapshotWithConfiguration_completionHandler(None, &completion)
    };
}

fn render_image(image: &NSImage) -> Option<image::RgbaImage> {
    // Request the original backing resolution and draw directly into GPUI's BGRA buffer.
    let source =
        unsafe { image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None) }?;
    let width = CGImage::width(Some(&source));
    let height = CGImage::height(Some(&source));
    let stride = width.checked_mul(4)?;
    let mut pixels = vec![0u8; stride.checked_mul(height)?];
    let rgb = CGColorSpace::new_device_rgb()?;
    let format = CGImageByteOrderInfo::Order32Little.0 | CGImageAlphaInfo::PremultipliedFirst.0;
    // The context borrows pixels exclusively until dropped below.
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            width,
            height,
            8,
            stride,
            Some(&rgb),
            format,
        )
    }?;
    let rect = NSRect::new(
        NSPoint::new(0., 0.),
        NSSize::new(width as f64, height as f64),
    );
    CGContext::draw_image(Some(&context), rect, Some(&source));
    drop(context);
    image::RgbaImage::from_raw(width.try_into().ok()?, height.try_into().ok()?, pixels)
}
