//! # Plate Module
//!
//! The images in a book, PNG or JPEG, whose sizes are read, and bounded,
//! before any is decoded: a file may claim any size.

use std::panic::catch_unwind;

use tiny_skia::IntSize;
use tiny_skia::Pixmap;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/* CONSTANTS */

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG: &[u8] = b"\xff\xd8\xff";
/// The most pixels an image may have.
const MOST: u64 = 24_000_000;

/* IMPLEMENTATIONS */

/// The width and height of the image `file` is, if it is one that can be
/// shown.
pub(crate) fn size(file: &[u8]) -> Option<(u32, u32)> {
    let (w, h) = match file {
        _ if file.starts_with(PNG) => {
            let side = |at: usize| {
                let bytes = file
                    .get(at..at + 4)?
                    .try_into()
                    .ok()?;
                Some(u32::from_be_bytes(bytes))
            };
            (side(16)?, side(20)?)
        },
        _ if file.starts_with(JPEG) => {
            let read = || {
                let mut decoder = JpegDecoder::new(ZCursor::new(file));
                decoder.decode_headers().ok()?;
                decoder.info()
            };
            let info = catch_unwind(read).ok()??;
            (u32::from(info.width), u32::from(info.height))
        },
        _ => return None,
    };
    let count = u64::from(w) * u64::from(h);
    (1..=MOST)
        .contains(&count)
        .then_some((w, h))
}

/// The image `file` is, if it is one that can be shown.
pub(crate) fn decode(file: &[u8]) -> Option<Pixmap> {
    let (w, h) = size(file)?;
    if file.starts_with(PNG) {
        let read = || Pixmap::decode_png(file).ok();
        return catch_unwind(read).ok()?;
    }
    let options =
        DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let read = || {
        let file = ZCursor::new(file);
        JpegDecoder::new_with_options(file, options)
            .decode()
            .ok()
    };
    let bytes = catch_unwind(read).ok()??;
    Pixmap::from_vec(bytes, IntSize::from_wh(w, h)?)
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use tiny_skia::Color;

    /// A PNG `w` wide and `h` tall, all of `color`.
    pub(crate) fn png((w, h): (u32, u32), color: Color) -> Vec<u8> {
        let mut image = Pixmap::new(w, h).unwrap();
        image.fill(color);
        image.encode_png().unwrap()
    }

    #[test]
    fn an_image_is_measured_before_it_is_decoded() {
        let file = png((30, 20), Color::BLACK);
        assert_eq!(size(&file), Some((30, 20)));
        let image = decode(&file).unwrap();
        assert_eq!((image.width(), image.height()), (30, 20));
        let mut vast = file.clone();
        vast[16..24].copy_from_slice(&[0, 1, 0, 0, 0, 1, 0, 0]);
        assert_eq!(size(&vast), None, "4 billion pixels");
        assert!(decode(&vast).is_none());
        assert!(decode(b"GIF89a").is_none());
        assert!(decode(&JPEG.repeat(9)).is_none());
        assert!(decode(&file[..30]).is_none(), "cut short");
    }
}
