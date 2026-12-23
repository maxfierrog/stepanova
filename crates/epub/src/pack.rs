//! # Pack Module
//!
//! Packs files into an EPUB, for tests: those here, and those of what reads
//! EPUBs.

use std::io::Write;
use std::iter;

use flate2::Compression;
use flate2::Crc;
use flate2::write::DeflateEncoder;
use tiny_skia::Color;
use tiny_skia::Pixmap;

/* CONSTANTS */

const CONTAINER: &str = "<container><rootfiles>\
    <rootfile full-path='book/a.opf'/></rootfiles></container>";

/* IMPLEMENTATIONS */

/// A PNG `wide` and `high`, all of `color`.
pub fn png((wide, high): (u32, u32), color: Color) -> Vec<u8> {
    let image = Pixmap::new(wide, high).map(|mut image| {
        image.fill(color);
        image.encode_png()
    });
    image
        .and_then(Result::ok)
        .unwrap_or_default()
}

/// An archive of `files`, each its name and what it holds.
pub fn pack(files: &[(&str, &[u8])]) -> Vec<u8> {
    let start = (Vec::new(), Vec::new());
    let (mut out, list) =
        files
            .iter()
            .fold(start, |(mut out, mut list), (name, held)| {
                let (fields, packed) = fields(name, held);
                let at = out.len() as u32;
                out.extend(b"PK\x03\x04");
                out.extend(&fields);
                out.extend(name.as_bytes());
                out.extend(packed);
                list.extend(b"PK\x01\x02\x14\x00");
                list.extend(&fields);
                list.extend([0; 10]);
                list.extend(at.to_le_bytes());
                list.extend(name.as_bytes());
                (out, list)
            });
    let count = (files.len() as u16).to_le_bytes();
    let at = out.len() as u32;
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([count, count].concat());
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

/// An EPUB called `title` by `author`, in English, its text `pages`, each
/// the inside of a page's body, with `extra` files beside them: `a.css`
/// styles the pages, `toc.ncx` lists the contents, and `cover.png` is the
/// cover, where they are there.
pub fn book(
    (title, author): (&str, &str),
    pages: &[&str],
    extra: &[(&str, &[u8])],
) -> Vec<u8> {
    let named = |n: usize| format!("p{n}.xhtml");
    let items: String = (0..pages.len())
        .map(|n| format!("<item id='p{n}' href='{}'/>", named(n)))
        .collect();
    let spine: String = (0..pages.len())
        .map(|n| format!("<itemref idref='p{n}'/>"))
        .collect();
    let package = format!(
        "<package xmlns:dc='dc'><metadata><dc:title>{title}</dc:title>\
         <dc:creator>{author}</dc:creator><dc:language>en-GB</dc:language>\
         <meta name='cover' content='cover'/></metadata><manifest>{items}\
         <item id='cover' href='cover.png' media-type='image/png'/>\
         <item id='toc' href='toc.ncx'/></manifest>\
         <spine toc='toc'>{spine}</spine></package>"
    );
    let own = [
        (
            "mimetype".to_owned(),
            b"application/epub+zip".to_vec(),
        ),
        (
            "META-INF/container.xml".to_owned(),
            CONTAINER.as_bytes().to_vec(),
        ),
        ("book/a.opf".to_owned(), package.into_bytes()),
    ];
    let pages = pages
        .iter()
        .enumerate()
        .map(|(n, page)| {
            let page = format!(
                "<html><head><link rel='stylesheet' href='a.css'/></head>\
             <body>{page}</body></html>"
            );
            (format!("book/{}", named(n)), page.into_bytes())
        });
    let extra = extra
        .iter()
        .map(|(name, held)| (format!("book/{name}"), held.to_vec()));
    let files: Vec<(String, Vec<u8>)> = own
        .into_iter()
        .chain(pages)
        .chain(extra)
        .collect();
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, held)| (name.as_str(), held.as_slice()))
        .collect();
    pack(&files)
}

/// What an archive says of a file `name` that holds `held`, both where the
/// file is and in its list, and the file packed.
fn fields(name: &str, held: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut packer = DeflateEncoder::new(Vec::new(), Compression::fast());
    let packed = packer
        .write_all(held)
        .and_then(|()| packer.finish())
        .unwrap_or_default();
    let mut sum = Crc::new();
    sum.update(held);
    let sizes = [sum.sum(), packed.len() as u32, held.len() as u32];
    let fields = [0x14, 0, 0, 0, 8, 0, 0, 0, 0, 0]
        .into_iter()
        .chain(
            sizes
                .into_iter()
                .flat_map(u32::to_le_bytes),
        )
        .chain((name.len() as u16).to_le_bytes())
        .chain(iter::repeat_n(0, 2))
        .collect();
    (fields, packed)
}
