use anyhow::{Result, ensure};
use image::{
    AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader,
    codecs::{gif::GifDecoder, webp::WebPDecoder},
};
use std::io::{BufRead, Seek};

// Limit retained preview pixels across the entire animation, independently of
// the host's encoded file limit. A small compressed file can expand many times.
const MAX_FRAME_BYTES: u64 = 256 * 1024 * 1024;

fn frame_bytes((width, height): (u32, u32)) -> Result<u64> {
    let pixels = u64::from(width) * u64::from(height);
    ensure!(
        (1..=MAX_FRAME_BYTES / 4).contains(&pixels),
        "Image exceeds preview dimensions"
    );
    Ok(pixels * 4)
}

/// Decode into tightly packed BGRA frames, preserving animation delays and EXIF orientation.
pub fn decode_bgra(
    source: impl BufRead + Seek,
    format_hint: ImageFormat,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<Frame>> {
    ensure!(!cancelled(), "Image preview cancelled");
    // Gallery navigation may only have a filename hint. Check the header
    // before choosing a decoder so mislabeled animations keep their frames.
    let reader = ImageReader::with_format(source, format_hint).with_guessed_format()?;
    match reader.format() {
        Some(ImageFormat::Gif) => animation(GifDecoder::new(reader.into_inner())?, cancelled),
        Some(ImageFormat::WebP) => {
            let mut decoder = WebPDecoder::new(reader.into_inner())?;
            if decoder.has_animation() {
                let _ = decoder.set_background_color(image::Rgba([0; 4]));
                animation(decoder, cancelled)
            } else {
                still(decoder, cancelled)
            }
        }
        _ => still(reader.into_decoder()?, cancelled),
    }
}

/// Speculative reads are limited to stills. Check the decoded size before
/// allocating pixels and leave animated formats to the foreground decoder.
pub fn prefetch_bgra(
    source: impl BufRead + Seek,
    format_hint: ImageFormat,
    max_bytes: u64,
    cancelled: impl Fn() -> bool,
) -> Result<Option<Vec<Frame>>> {
    if cancelled() {
        return Ok(None);
    }
    let reader = ImageReader::with_format(source, format_hint).with_guessed_format()?;
    if matches!(reader.format(), Some(ImageFormat::Gif | ImageFormat::WebP)) {
        return Ok(None);
    }
    let decoder = reader.into_decoder()?;
    if frame_bytes(decoder.dimensions())? > max_bytes || cancelled() {
        return Ok(None);
    }
    still(decoder, cancelled).map(Some)
}

fn still(mut decoder: impl ImageDecoder, cancelled: impl Fn() -> bool) -> Result<Vec<Frame>> {
    frame_bytes(decoder.dimensions())?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    ensure!(!cancelled(), "Image preview cancelled");
    image.apply_orientation(orientation);
    Ok(vec![bgra(Frame::new(image.into_rgba8()))])
}

fn animation<'a>(
    decoder: impl AnimationDecoder<'a> + ImageDecoder,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<Frame>> {
    frame_bytes(decoder.dimensions())?;
    let mut frames = Vec::new();
    let mut remaining = MAX_FRAME_BYTES;
    let mut stream = decoder.into_frames();
    loop {
        ensure!(!cancelled(), "Image preview cancelled");
        let Some(frame) = stream.next() else { break };
        let frame = frame?;
        let size = frame_bytes(frame.buffer().dimensions())?;
        ensure!(size <= remaining, "Animation exceeds preview limit");
        remaining -= size;
        frames.push(bgra(frame));
    }
    ensure!(!frames.is_empty(), "Animation contains no frames");
    Ok(frames)
}

fn bgra(mut frame: Frame) -> Frame {
    for pixel in frame.buffer_mut().as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, Rgba, RgbaImage, codecs::gif::GifEncoder};
    use std::{
        cell::Cell,
        io::{BufReader, Cursor},
    };

    #[test]
    fn seekable_preview_preserves_alpha_and_converts_channels() {
        let mut bytes = Cursor::new(Vec::new());
        RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 4]))
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        let file = dotdir_archive_api::VirtualFile::memory(bytes.into_inner());
        let frames = decode_bgra(BufReader::new(file), ImageFormat::Png, || false).unwrap();
        assert_eq!(frames[0].buffer().as_raw(), &[3, 2, 1, 4]);
    }

    #[test]
    fn prefetch_respects_decoded_budget_and_signature() {
        let mut bytes = Cursor::new(Vec::new());
        RgbaImage::new(4, 4)
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        let read = |limit| {
            prefetch_bgra(
                Cursor::new(bytes.get_ref()),
                ImageFormat::Jpeg,
                limit,
                || false,
            )
            .unwrap()
        };
        assert!(read(63).is_none());
        assert_eq!(read(64).unwrap()[0].buffer().dimensions(), (4, 4));
    }

    #[test]
    fn animation_preserves_timing_and_can_be_cancelled_between_frames() {
        let mut bytes = Vec::new();
        let delay = Delay::from_numer_denom_ms(90, 1);
        let frame = Frame::from_parts(
            RgbaImage::from_pixel(1, 1, Rgba([255, 0, 0, 255])),
            0,
            0,
            delay,
        );
        GifEncoder::new(&mut bytes)
            .encode_frames([frame.clone(), frame])
            .unwrap();
        assert!(
            prefetch_bgra(Cursor::new(&bytes), ImageFormat::Png, 1024, || false)
                .unwrap()
                .is_none()
        );
        let frames = decode_bgra(Cursor::new(&bytes), ImageFormat::Png, || false).unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[1].delay(), delay);
        assert_eq!(frames[0].buffer().as_raw(), &[0, 0, 255, 255]);
        let calls = Cell::new(0);
        let error = decode_bgra(Cursor::new(bytes), ImageFormat::Gif, || {
            calls.set(calls.get() + 1);
            calls.get() > 2
        })
        .err()
        .expect("cancelled");
        assert!(error.to_string().contains("cancelled"));
    }

    #[test]
    fn rejects_invalid_data_and_oversized_dimensions() {
        assert!(decode_bgra(Cursor::new([1, 2, 3]), ImageFormat::Png, || false).is_err());
        assert!(frame_bytes((u32::MAX, u32::MAX)).is_err());
        assert!(frame_bytes((0, 100)).is_err());
    }
}
