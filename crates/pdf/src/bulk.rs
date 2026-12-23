//! # Bulk Module
//!
//! How much memory an image takes as its page is drawn, told by its own data
//! and not by the page, which may say far less: a file of a kilobyte can
//! hold an image of gigabytes. Each kind of data is measured as hayro
//! unpacks it, without keeping what comes out, and what cannot be measured
//! counts as too much.

use flate2::read::DeflateDecoder;
use hayro::hayro_interpret::Image;
use hayro::hayro_syntax::Filter;
use hayro::hayro_syntax::bit_reader::BitReader;
use hayro::hayro_syntax::object::Array;
use hayro::hayro_syntax::object::Dict;
use hayro::hayro_syntax::object::Object;
use hayro::hayro_syntax::object::Stream;
use hayro_jbig2::DecodeSettings as Bilevel;
use hayro_jbig2::Page;
use hayro_jpeg2000::DecodeSettings as Waves;
use hayro_jpeg2000::Image as Wavelets;

use std::borrow::Cow;
use std::io::Cursor;
use std::io::Read;
use std::iter;
use std::iter::repeat_n;

/* CONSTANTS */

/// The most bytes an image and what masks it may take: a color scan of a
/// large page, as fine as they come, takes a quarter of it.
pub(crate) const MOST: u64 = 600_000_000;
/// The most bytes that are unpacked only to be unpacked once more.
const TWICE: u64 = 1 << 27;
/// How many bytes each pixel takes as an image of JPEG 2000 is drawn, as
/// measured, and as one of another kind is.
const WAVELET: u64 = 13;
const PIXEL: u64 = 4;
/// How many bytes run-length encoding makes of one at most.
const RUN: u64 = 64;
/// How many codes LZW starts with, and may have; and those of them that
/// start it anew and end it.
const CODES: usize = 4096;
const START: usize = 258;
const CLEAR: usize = 256;
const END: usize = 257;
/// How far back deflated data may refer. What is before its start is read
/// as zeros, which are put there as a block that is not packed.
const WINDOW: usize = 32_768;
const PLAIN: [u8; 5] = [0, 0, 0x80, 0xff, 0x7f];
/// How wide a fax is that does not say.
const FAX: u64 = 1728;

/* IMPLEMENTATIONS */

/// How many bytes `image`, with what masks it, takes as it is drawn; more
/// than [`MOST`] if that cannot be told.
pub(crate) fn bulk(image: &Image<'_, '_>) -> u64 {
    let stream = match image {
        Image::Stencil(image) => image.stream(),
        Image::Raster(image) => image.stream(),
    };
    let masks = [&b"SMask"[..], b"Mask"]
        .into_iter()
        .filter_map(|key| {
            stream
                .dict()
                .get::<Stream<'_>>(key)
        });
    iter::once(stream.clone())
        .chain(masks)
        .map(|stream| held(&stream).unwrap_or(u64::MAX))
        .fold(0, u64::saturating_add)
}

/* Utilities for bulk */

/// How many bytes what `stream` holds takes, unless that cannot be told.
fn held(stream: &Stream<'_>) -> Option<u64> {
    let filters = stream.filters();
    let raw = stream.raw_data();
    let Some((last, before)) = filters.split_last() else {
        return Some(raw.len() as u64);
    };
    let data = before
        .iter()
        .try_fold(raw, |data, filter| match filter {
            Filter::Crypt => Some(data),
            filter => unpacked(*filter, &data).map(Cow::Owned),
        })?;
    let size = data.len() as u64;
    let area = area(stream.dict(), *last);
    Some(match last {
        Filter::FlateDecode => grown(length(inflated(&data).take(MOST))),
        Filter::LzwDecode => grown(coded(&data, 0).max(coded(&data, 1))),
        Filter::CcittFaxDecode | Filter::DctDecode => area,
        Filter::Crypt | Filter::AsciiHexDecode => size,
        Filter::RunLengthDecode => grown(size * RUN),
        Filter::Ascii85Decode => size * PIXEL,
        Filter::Jbig2Decode => bilevel(&data),
        Filter::JpxDecode => wavelets(&data),
    })
}

/// What `filter` makes of `data`, which another is to unpack: nothing if it
/// is no filter others follow, or makes too much of it.
fn unpacked(filter: Filter, data: &[u8]) -> Option<Vec<u8>> {
    match filter {
        Filter::Ascii85Decode => Some(letters(data)),
        Filter::AsciiHexDecode => Some(digits(data)),
        Filter::FlateDecode => {
            let mut all = Vec::new();
            let _ = inflated(data)
                .take(TWICE)
                .read_to_end(&mut all);
            (all.len() as u64 != TWICE).then_some(all)
        },
        _ => None,
    }
}

/// `size` bytes, and what is held as they are unpacked and drawn.
fn grown(size: u64) -> u64 {
    size + size / 2
}

/// How many bytes an image takes that is as large as `dict`, its own, and
/// what unpacks it by `filter` are told.
fn area(dict: &Dict<'_>, filter: Filter) -> u64 {
    let side = |keys: [&[u8]; 2]| {
        keys.iter()
            .find_map(|key| dict.get::<u32>(*key))
            .map_or(0, u64::from)
    };
    let wide = match filter {
        Filter::CcittFaxDecode => faxed(dict),
        _ => side([b"W", b"Width"]),
    };
    wide.saturating_mul(side([b"H", b"Height"]))
        .saturating_mul(PIXEL)
}

/// How wide `dict`, that of an image, says the fax it holds is.
fn faxed(dict: &Dict<'_>) -> u64 {
    let keys = [&b"DP"[..], b"DecodeParms"];
    let listed = keys
        .iter()
        .filter_map(|key| dict.get::<Array<'_>>(*key))
        .flat_map(|list| {
            list.iter::<Object<'_>>()
                .filter_map(Object::into_dict)
                .collect::<Vec<Dict<'_>>>()
        });
    keys.iter()
        .filter_map(|key| dict.get::<Dict<'_>>(*key))
        .chain(listed)
        .filter_map(|params| params.get::<usize>(&b"Columns"[..]))
        .map(|wide| wide as u64)
        .fold(FAX, u64::max)
}

/// How many bytes the JBIG2 image in `data` takes; none if it is none.
fn bilevel(data: &[u8]) -> u64 {
    Page::new_embedded(data, None, &Bilevel::default())
        .map_or(0, |page| {
            u64::from(page.width()) * u64::from(page.height())
        })
        .saturating_mul(PIXEL)
}

/// How many bytes the JPEG 2000 image in `data` takes; none if it is none.
fn wavelets(data: &[u8]) -> u64 {
    let settings = Waves::default();
    Wavelets::new(data, &settings)
        .or_else(|_| Wavelets::from_codestream(data, 1, &settings))
        .map_or(0, |image| {
            u64::from(image.width()) * u64::from(image.height())
        })
        .saturating_mul(WAVELET)
}

/// What `data` inflates to, as far as it can be read.
fn inflated(data: &[u8]) -> impl Read {
    let headed = matches!(data, [first, second, ..]
        if first & 0x0f == 8
            && u16::from_be_bytes([*first, *second]).is_multiple_of(31)
            && second & 0x20 == 0);
    let body = &data[if headed { 2 } else { 0 }..];
    let zeros = PLAIN
        .into_iter()
        .chain(repeat_n(0, WINDOW))
        .collect::<Vec<u8>>();
    let mut inflated = DeflateDecoder::new(Cursor::new(zeros).chain(body));
    let _ = inflated.read_exact(&mut [0; WINDOW]);
    inflated
}

/// How many bytes `data` gives until it ends or fails.
fn length(mut data: impl Read) -> u64 {
    let mut some = vec![0; WINDOW];
    iter::from_fn(|| data.read(&mut some).ok())
        .take_while(|size| *size > 0)
        .map(|size| size as u64)
        .sum()
}

/// How many bytes LZW makes of `data`, which takes a longer code `early`
/// codes before it has to: one code may stand for thousands.
fn coded(data: &[u8], early: usize) -> u64 {
    let mut reader = BitReader::new(data);
    let mut sizes: Vec<u64> = Vec::new();
    let mut last = None;
    let codes = iter::from_fn(|| {
        let known = START + sizes.len();
        let code = reader.read(match known + early {
            2048.. => 12,
            1024.. => 11,
            512.. => 10,
            _ => 9,
        })? as usize;
        if code == CLEAR {
            sizes.clear();
            last = None;
            return Some(0);
        }
        let before = last.map(|size: u64| size + 1);
        let size = match code {
            END => return None,
            code if code < CLEAR => 1,
            code if code == known => before?,
            code => *sizes.get(code - START)?,
        };
        sizes.extend(before.filter(|_| known < CODES));
        last = Some(size);
        last
    });
    codes.fold(0, u64::saturating_add)
}

/// The bytes that `data` writes as numbers of two digits.
fn digits(data: &[u8]) -> Vec<u8> {
    let digits: Vec<u8> = data
        .iter()
        .take_while(|c| **c != b'>')
        .filter_map(|c| char::from(*c).to_digit(16))
        .map(|digit| digit as u8)
        .collect();
    digits
        .chunks(2)
        .map(|pair| pair[0] << 4 | pair.get(1).unwrap_or(&0))
        .collect()
}

/// The bytes that `data` writes as five letters for each four.
fn letters(data: &[u8]) -> Vec<u8> {
    let digits: Vec<u32> = data
        .iter()
        .take_while(|c| **c != b'~')
        .filter(|c| !c.is_ascii_whitespace() && **c != 0)
        .flat_map(|c| repeat_n(*c, if *c == b'z' { 5 } else { 1 }))
        .map(|c| match c {
            b'z' => 0,
            c => u32::from(c.saturating_sub(b'!')),
        })
        .collect();
    digits
        .chunks(5)
        .flat_map(|five| {
            let digit = |n: usize| five.get(n).unwrap_or(&84);
            let number = (0..5).fold(0_u32, |number, n| {
                number
                    .wrapping_mul(85)
                    .wrapping_add(*digit(n))
            });
            number
                .to_be_bytes()
                .into_iter()
                .take(five.len() - 1)
        })
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use stepanova_core::hash::Hash;

    use std::io::Write;

    use crate::book::Book;
    use crate::book::Bytes;
    use crate::pack::page;

    fn deflated(data: &[u8]) -> Vec<u8> {
        let mut into = ZlibEncoder::new(Vec::new(), Compression::fast());
        into.write_all(data).unwrap();
        into.finish().unwrap()
    }

    /// Whether a page is drawn that shows `data` as an image it says is of
    /// ten by ten pixels, unpacked by `filters`.
    fn drawn(filters: &str, data: &[u8]) -> bool {
        let hex: String = data
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let bytes = page(&format!(
            "q 90 0 0 90 9 9 cm BI /W 10 /H 10 /BPC 8 /CS /G \
             /F [/AHx {filters}] /DP [null << /Columns 4000000000 >>] \
             ID {hex}>\nEI Q"
        ));
        let book = Book::open(Bytes::new(bytes), Hash::of(data)).unwrap();
        book.render(0, 1.0, (0, 0, 50, 50), (0.0, 0.0))
            .is_some()
    }

    /// The start of a JPEG 2000 image of `side` by `side` gray pixels.
    fn waves(side: u32) -> Vec<u8> {
        let sides = [side, side, 0, 0, side, side, 0, 0];
        let siz = [0xff, 0x4f, 0xff, 0x51, 0, 41, 0, 0]
            .into_iter()
            .chain(
                sides
                    .iter()
                    .flat_map(|n| n.to_be_bytes()),
            )
            .chain([0, 1, 7, 1, 1]);
        let rest = [
            0xff, 0x52, 0, 12, 0, 0, 0, 1, 0, 1, 4, 4, 0, 1, 0xff, 0x5c, 0, 7,
            0x40, 0x40, 0x48, 0x48, 0x50, 0xff, 0x90, 0, 10, 0, 0, 0, 0, 0, 0,
            0, 1, 0xff, 0x93, 0xff, 0xd9,
        ];
        siz.chain(rest).collect()
    }

    #[test]
    fn an_image_larger_than_its_page_says_is_not_drawn() {
        assert!(drawn("/Fl", &deflated(&[9; 100])));
        let much = deflated(&[129, 0].repeat(4_000_000));
        assert!(
            !drawn("/Fl /RL", &much),
            "a few bytes, packed twice"
        );
        assert!(
            !drawn("/CCF", &[0; 20]),
            "a fax as wide as it says"
        );
        assert_eq!(wavelets(&waves(10_000)), 100_000_000 * WAVELET);
        assert!(!drawn("/JPXDecode", &waves(10_000)));
        assert!(drawn("/JPXDecode", &waves(100)));
    }

    #[test]
    fn packed_data_is_measured_without_unpacking_it() {
        let book = [
            0x80, 0x0b, 0x60, 0x50, 0x22, 0x0c, 0x0c, 0x85, 0x01,
        ];
        assert_eq!(coded(&book, 1), 10, "the example of the PDF book");
        let zeros = vec![0; 5_000_000];
        assert_eq!(length(inflated(&deflated(&zeros))), 5_000_000);
        let early = [0b0000_0011, 0x02, 0];
        assert!(
            length(inflated(&early)) > 0,
            "it repeats what is before it"
        );
        assert_eq!(digits(b"4 1 4>zz"), b"A@");
        assert_eq!(letters(b"87cUR\nD]j7~>"), b"Hello w");
        assert_eq!(letters(b"z~>"), [0; 4]);
    }
}
