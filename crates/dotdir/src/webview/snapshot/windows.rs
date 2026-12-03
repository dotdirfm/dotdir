use super::{CORNER_RADIUS, Sender};
use webview2_com::{
    CapturePreviewCompletedHandler,
    Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
};
use windows::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn},
    System::Com::{IStream, STREAM_SEEK_END, STREAM_SEEK_SET},
    UI::{HiDpi::GetDpiForWindow, Shell::SHCreateMemStream, WindowsAndMessaging::GetClientRect},
};
use wry::WebViewExtWindows;

pub(crate) fn round(view: &wry::WebView, _: wry::Rect) {
    let hwnd = view.hwnd();
    let mut bounds = RECT::default();
    // Wry owns this borderless child HWND. Windows takes ownership of the region on success.
    unsafe {
        if GetClientRect(hwnd, &mut bounds).is_err() {
            return;
        }
        let diameter = (2. * CORNER_RADIUS * GetDpiForWindow(hwnd) as f32 / 96.).round() as i32;
        let region = CreateRoundRectRgn(
            0,
            0,
            bounds.right + 1,
            bounds.bottom + 1,
            diameter,
            diameter,
        );
        if !region.is_invalid() && SetWindowRgn(hwnd, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
        }
    }
}

pub(super) fn capture(view: &wry::WebView, send: Sender) {
    let Some(stream) = (unsafe { SHCreateMemStream(None) }) else {
        return;
    };
    let output = stream.clone();
    let done = CapturePreviewCompletedHandler::create(Box::new(move |status| {
        if status.is_ok()
            && !send.is_closed()
            && let Some(bytes) = read_png(&output)
        {
            // Keep COM on the UI thread and decode the captured PNG off-thread.
            std::thread::spawn(move || {
                let pixels = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
                    .ok()
                    .map(|image| {
                        let mut pixels = image.into_rgba8();
                        for pixel in pixels.pixels_mut() {
                            pixel.0.swap(0, 2);
                        }
                        pixels
                    });
                let _ = send.try_send(pixels);
            });
        }
        Ok(())
    }));
    unsafe {
        let _ = view.webview().CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
            &stream,
            &done,
        );
    }
}

fn read_png(stream: &IStream) -> Option<Vec<u8>> {
    let mut size = 0;
    let mut read = 0;
    // CapturePreview has finished writing. Read exactly the stream length into owned memory.
    unsafe {
        stream.Seek(0, STREAM_SEEK_END, Some(&mut size)).ok()?;
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let len = u32::try_from(size).ok()?;
        let mut bytes = vec![0; len as usize];
        stream
            .Read(bytes.as_mut_ptr().cast(), len, Some(&mut read))
            .ok()
            .ok()?;
        (read == len).then_some(bytes)
    }
}
