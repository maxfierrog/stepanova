//! # Plate Module
//!
//! The images in an EPUB, PNG, JPEG or GIF, whose sizes are read, and bounded,
//! before any is decoded: a file may claim any size. Of one that moves, the
//! first image is shown.

use std::panic::catch_unwind;

use gif::ColorOutput;
use gif::DecodeOptions;
use tiny_skia::IntSize;
use tiny_skia::Pixmap;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/* CONSTANTS */

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG: &[u8] = b"\xff\xd8\xff";
const GIF: &[u8] = b"GIF8";
/// The most pixels an image may have.
const MOST: u64 = 24_000_000;

/* IMPLEMENTATIONS */

/// The width and height of the image `file` is, if it is one that can be
/// shown.
pub fn size(file: &[u8]) -> Option<(u32, u32)> {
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
        _ if file.starts_with(GIF) => {
            let side = |at: usize| {
                let bytes = file
                    .get(at..at + 2)?
                    .try_into()
                    .ok()?;
                Some(u32::from(u16::from_le_bytes(bytes)))
            };
            (side(6)?, side(8)?)
        },
        _ => return None,
    };
    let count = u64::from(w) * u64::from(h);
    (1..=MOST)
        .contains(&count)
        .then_some((w, h))
}

/// The image `file` is, if it is one that can be shown.
pub fn decode(file: &[u8]) -> Option<Pixmap> {
    let (w, h) = size(file)?;
    if file.starts_with(PNG) {
        let read = || Pixmap::decode_png(file).ok();
        return catch_unwind(read).ok()?;
    }
    if file.starts_with(GIF) {
        let read = || still(file, (w, h));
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

/// The first image of the GIF `file`, which is `size`.
fn still(file: &[u8], (w, h): (u32, u32)) -> Option<Pixmap> {
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::RGBA);
    let mut decoder = options.read_info(file).ok()?;
    let frame = decoder.read_next_frame().ok()??;
    let [left, top, wide] =
        [frame.left, frame.top, frame.width].map(usize::from);
    let mut image = Pixmap::new(w, h)?;
    let room = (w as usize)
        .saturating_sub(left)
        .min(wide);
    image
        .data_mut()
        .chunks_exact_mut(4 * w as usize)
        .skip(top)
        .zip(frame.buffer.chunks_exact(4 * wide))
        .for_each(|(row, line)| {
            row.as_chunks_mut::<4>().0[left.min(w as usize)..]
                .iter_mut()
                .zip(&line.as_chunks::<4>().0[..room])
                .filter(|(_, shown)| shown[3] == u8::MAX)
                .for_each(|(dot, shown)| *dot = *shown);
        });
    Some(image)
}

#[cfg(test)]
mod test {
    use super::*;

    use tiny_skia::Color;

    use crate::pack::png;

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
        assert!(decode(b"GIF89a").is_none(), "nothing in it");
        assert!(decode(&JPEG.repeat(9)).is_none());
        assert!(decode(&file[..30]).is_none(), "cut short");
    }

    #[test]
    fn a_gif_shows_its_first_image_where_that_stands() {
        let head = b"GIF89a\x03\0\x02\0\x80\0\0\xff\0\0\0\0\xff";
        let clear = b"\x21\xf9\x04\x01\0\0\x01\0";
        let frame = b"\x2c\x01\0\x01\0\x02\0\x01\0\0\x02\x02\x44\x0a\0\x3b";
        let file = [&head[..], clear, frame].concat();
        assert_eq!(size(&file), Some((3, 2)));
        let image = decode(&file).unwrap();
        let at = |x, y| {
            let dot = image.pixel(x, y).unwrap();
            (dot.red(), dot.blue(), dot.alpha())
        };
        assert_eq!(at(1, 1), (255, 0, 255));
        assert_eq!(at(2, 1), (0, 0, 0), "seen through");
        assert_eq!(at(1, 0), (0, 0, 0), "out of the image");
    }
}
