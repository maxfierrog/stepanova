//! # Outline Module
//!
//! A PDF's outline (its bookmarks): each entry's title, nesting depth, and
//! where it goes, read from the document catalog. Destinations may be
//! explicit, named in the catalog's `Dests`, or named in the `Dests` name
//! tree, directly or through a go-to action. Reading is bounded in depth and
//! size and survives cycles, so a malformed outline yields what could be
//! read.

use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object;
use hayro::hayro_syntax::object::Array;
use hayro::hayro_syntax::object::Dict;
use hayro::hayro_syntax::object::Object;
use hayro::hayro_syntax::object::ObjectIdentifier;
use hayro::kurbo;
use stepanova_core::geom::Point;
use stepanova_core::path::Heading;

use std::collections::HashMap;
use std::collections::HashSet;
use std::iter;

use crate::book::sp;

/* CONSTANTS */

const PUNCTUATION: [char; 33] = [
    '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”',
    '‘', '’', '‚', '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š',
    'ž', '\u{fffd}', '€',
];
const ACCENTS: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
const ENTRIES: usize = 2000;
const DEPTH: u8 = 8;

/* TYPE ALIASES */

/// An entry of an outline, and where on its page it goes: the page's top left
/// corner, where that is not told.
pub type Entry = (Heading, Point);

/* STRUCTURES */

/// What reading an outline needs at hand.
struct Reading<'a> {
    pages: HashMap<ObjectIdentifier, usize>,
    seen: HashSet<ObjectIdentifier>,
    catalog: Dict<'a>,
    out: Vec<Entry>,
    pdf: &'a Pdf,
}

/* IMPLEMENTATIONS */

/// The outline of `pdf`, in reading order.
pub fn read(pdf: &Pdf) -> Vec<Entry> {
    let xref = pdf.xref();
    let Some(catalog) = xref.get::<Dict>(xref.root_id()) else {
        return Vec::new();
    };
    let pages = pdf
        .pages()
        .iter()
        .enumerate()
        .filter_map(|(n, page)| Some((page.raw().obj_id()?, n)))
        .collect();
    let first = catalog
        .get::<Dict>(b"Outlines")
        .and_then(|o| o.get::<Dict>(b"First"));
    let mut reading = Reading {
        seen: HashSet::new(),
        out: Vec::new(),
        catalog,
        pages,
        pdf,
    };
    reading.walk(first, 0);
    reading.out
}

/* Utilities for read */

impl Reading<'_> {
    /// Reads `item` and the siblings after it, each followed by its kids.
    fn walk(&mut self, item: Option<Dict<'_>>, depth: u8) {
        let siblings: Vec<Dict> = iter::successors(item, |i| i.get(b"Next"))
            .take(ENTRIES)
            .collect();
        siblings
            .into_iter()
            .for_each(|item| {
                let fresh = item
                    .obj_id()
                    .is_none_or(|id| self.seen.insert(id));
                if !fresh || self.out.len() >= ENTRIES {
                    return;
                }
                let title = item
                    .get::<object::String>(b"Title")
                    .map_or(String::new(), |t| text(t.as_bytes()));
                let goal = self.target(&item);
                let at = goal.map(|(n, _)| n as u32);
                let spot = goal.map_or(Point::default(), |(_, spot)| spot);
                self.out
                    .push((Heading { title, at, depth }, spot));
                if depth + 1 < DEPTH {
                    self.walk(item.get::<Dict>(b"First"), depth + 1);
                }
            });
    }

    /// The page an outline item goes to, and where on it.
    fn target(&self, item: &Dict<'_>) -> Option<(usize, Point)> {
        let dest = item
            .get::<Object>(b"Dest")
            .or_else(|| {
                item.get::<Dict>(b"A")?
                    .get::<Object>(b"D")
            })?;
        self.page(dest, 0)
    }

    /// The page a destination goes to, and where on it: an explicit
    /// destination, a name, or a dictionary holding one.
    fn page(&self, dest: Object<'_>, hops: u8) -> Option<(usize, Point)> {
        if hops > 4 {
            return None;
        }
        match dest {
            Object::Array(array) => {
                let n = self.first(&array)?;
                Some((n, self.spot(n, &array)))
            },
            Object::Dict(dict) => {
                self.page(dict.get::<Object>(b"D")?, hops + 1)
            },
            Object::Name(name) => {
                let dests = self
                    .catalog
                    .get::<Dict>(b"Dests")?;
                self.page(dests.get::<Object>(name.as_ref())?, hops + 1)
            },
            Object::String(name) => {
                let tree = self
                    .catalog
                    .get::<Dict>(b"Names")?
                    .get::<Dict>(b"Dests")?;
                let mut seen = HashSet::new();
                let found = lookup(&tree, name.as_bytes(), 0, &mut seen)?;
                self.page(found, hops + 1)
            },
            _ => None,
        }
    }

    /// The page an explicit destination's first element refers to.
    fn first(&self, array: &Array<'_>) -> Option<usize> {
        let Some(page) = array.iter::<Dict>().next() else {
            let n = array.iter::<i32>().next()?;
            return usize::try_from(n)
                .ok()
                .filter(|n| *n < self.pages.len());
        };
        self.pages
            .get(&page.obj_id()?)
            .copied()
    }

    /// Where on its page `n` an explicit destination goes, in the page's
    /// space: its top left corner, if it tells of no height.
    fn spot(&self, n: usize, array: &Array<'_>) -> Point {
        let mut parts = array.iter::<Object>().skip(1);
        let kind = parts.next();
        let told: Vec<Option<f64>> = parts
            .map(|part| match part {
                Object::Number(n) => Some(n.as_f64()),
                _ => None,
            })
            .collect();
        let told = |n: usize| told.get(n).copied().flatten();
        let (x, y) = match &kind {
            Some(Object::Name(kind)) => match kind.as_ref() {
                b"FitH" | b"FitBH" => (None, told(0)),
                b"FitR" => (told(0), told(3)),
                b"XYZ" => (told(0), told(1)),
                _ => (None, None),
            },
            _ => (None, None),
        };
        let page = self.pdf.pages().get(n);
        page.zip(y)
            .map(|(page, y)| {
                let at = kurbo::Point::new(x.unwrap_or(0.0), y);
                let at = page
                    .initial_transform(true)
                    .to_kurbo()
                    * at;
                Point::new(sp(at.x as f32), sp(at.y as f32))
            })
            .unwrap_or_default()
    }
}

/// The value of `key` in the name tree under `node`. Each node is read at
/// most once, and kids whose limits exclude the key are skipped, so a tree
/// that repeats or nests itself cannot stall the reader.
fn lookup<'a>(
    node: &Dict<'a>,
    key: &[u8],
    depth: u8,
    seen: &mut HashSet<ObjectIdentifier>,
) -> Option<Object<'a>> {
    let fresh = node
        .obj_id()
        .is_none_or(|id| seen.insert(id));
    if depth > DEPTH || !fresh || !within(node, key) {
        return None;
    }
    let names: Vec<Object> = node
        .get::<Array>(b"Names")
        .map_or(Vec::new(), |names| {
            names.iter::<Object>().collect()
        });
    let found = names
        .as_chunks::<2>()
        .0
        .iter()
        .find_map(|[name, value]| match name {
            Object::String(name) if name.as_bytes() == key => {
                Some(value.clone())
            },
            _ => None,
        });
    if found.is_some() {
        return found;
    }
    node.get::<Array>(b"Kids")?
        .iter::<Dict>()
        .find_map(|kid| lookup(&kid, key, depth + 1, seen))
}

/// Whether `key` falls within a name tree node's limits, if it has any.
fn within(node: &Dict<'_>, key: &[u8]) -> bool {
    let limits: Vec<object::String> = node
        .get::<Array>(b"Limits")
        .map_or(Vec::new(), |l| {
            l.iter::<object::String>()
                .collect()
        });
    match limits.as_slice() {
        [low, high] => low.as_bytes() <= key && key <= high.as_bytes(),
        _ => true,
    }
}

/// A PDF text string: UTF-16 or UTF-8 after a byte order mark, else
/// PDFDocEncoding; control characters read as spaces, and runs of spaces
/// as one.
fn text(bytes: &[u8]) -> String {
    match bytes {
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into(),
        [0xfe, 0xff, rest @ ..] => {
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect();
            String::from_utf16_lossy(&units)
        },
        [0xff, 0xfe, rest @ ..] => {
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            String::from_utf16_lossy(&units)
        },
        _ => bytes
            .iter()
            .map(|b| doc(*b))
            .collect(),
    }
    .chars()
    .map(|c| if c.is_control() { ' ' } else { c })
    .flat_map(spelled)
    .collect::<String>()
    .split_whitespace()
    .collect::<Vec<&str>>()
    .join(" ")
}

/// A character as a title shows it: ligatures as their letters, which the
/// interface's faces have.
fn spelled(c: char) -> Vec<char> {
    match c {
        'ﬃ' => vec!['f', 'f', 'i'],
        'ﬄ' => vec!['f', 'f', 'l'],
        'ﬀ' => vec!['f', 'f'],
        'ﬁ' => vec!['f', 'i'],
        'ﬂ' => vec!['f', 'l'],
        _ => vec![c],
    }
}

/// A PDFDocEncoding byte: Latin-1, but for accents at 0x18 to 0x1f and
/// punctuation, ligatures, and letters at 0x80 to 0xa0.
fn doc(byte: u8) -> char {
    match byte {
        0x18..=0x1f => ACCENTS[usize::from(byte - 0x18)],
        0x80..=0xa0 => PUNCTUATION[usize::from(byte - 0x80)],
        0xad => char::REPLACEMENT_CHARACTER,
        _ => char::from(byte),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::hash::Hash;

    use crate::book::Book;
    use crate::book::Bytes;
    use crate::pack::document;
    use crate::pack::pages;

    #[test]
    fn entries_go_to_explicit_named_and_tree_destinations() {
        let catalog = "/Outlines 7 0 R /Dests << /sec [5 0 R /XYZ 0 0 0] >> \
                       /Names << /Dests << /Names [(two) [6 0 R /Fit]] >> >>";
        let extra = [
            "<< /Type /Outlines /First 8 0 R /Last 11 0 R /Count 5 >>",
            "<< /Title (Chapter 1) /Parent 7 0 R /Next 10 0 R /First 9 0 R \
             /Last 9 0 R /Dest [4 0 R /Fit] >>",
            "<< /Title (Section) /Parent 8 0 R /Dest /sec >>",
            "<< /Title <FEFF0043006800200032> /Parent 7 0 R /Prev 8 0 R \
             /Next 11 0 R /A << /S /GoTo /D (two) >> >>",
            "<< /Title (By number) /Parent 7 0 R /Next 12 0 R \
             /Dest [1 /Fit] >>",
            "<< /Title (Past the end) /Parent 7 0 R /Dest [3 /Fit] >>",
        ];
        let bytes = Bytes::new(document(3, (612, 792), catalog, &extra));
        let book = Book::open(bytes, Hash::of(b"outline")).unwrap();
        let entry = |title: &str, page, depth| Heading {
            title: title.to_owned(),
            at: page,
            depth,
        };
        let expected = [
            entry("Chapter 1", Some(0), 0),
            entry("Section", Some(1), 1),
            entry("Ch 2", Some(2), 0),
            entry("By number", Some(1), 0),
            entry("Past the end", None, 0),
        ];
        assert_eq!(book.outline(), expected);
    }

    #[test]
    fn an_entry_starts_at_the_text_it_leads_to() {
        let extra = [
            "<< /Type /Outlines /First 6 0 R /Last 8 0 R /Count 3 >>",
            "<< /Title (Whole) /Parent 5 0 R /Next 7 0 R /Dest [0 /Fit] >>",
            "<< /Title (Right) /Parent 5 0 R /Next 8 0 R \
             /Dest [0 /XYZ 300 712 null] >>",
            "<< /Title (Low) /Parent 5 0 R /Dest [0 /FitH 510] >>",
        ];
        let catalog = "/Outlines 5 0 R";
        let bytes = Bytes::new(document(1, (612, 792), catalog, &extra));
        let book = Book::open(bytes, Hash::of(b"starts")).unwrap();
        let (x, y) = (sp(300.0), sp(80.0));
        let spots = [
            Point::default(),
            Point::new(x, y),
            Point::new(sp(0.0), sp(282.0)),
        ];
        assert_eq!(book.starts(), spots.map(|spot| Some((0, spot))));
        let text = [
            "BT /F1 12 Tf 72 700 Td (left) Tj ET",
            "BT /F1 12 Tf 310 700 Td (right) Tj ET",
            "BT /F1 12 Tf 72 500 Td (low) Tj ET",
        ];
        let bytes = Bytes::new(pages(&[&text.join(" ")]));
        let book = Book::open(bytes, Hash::of(b"text")).unwrap();
        let layer = book.text(0).unwrap();
        let begins = |spot| {
            layer.text[layer.near(spot)..]
                .first()
                .copied()
        };
        assert_eq!(spots.map(begins), ['l', 'r', 'l'].map(Some));
        assert_eq!(
            layer.near(spots[2]),
            layer.text.len() - 3,
            "the low one"
        );
        let past = Point::new(x, sp(700.0));
        assert_eq!(
            layer.near(past),
            layer.text.len(),
            "nothing there"
        );
    }

    #[test]
    fn titles_read_as_utf16_utf8_or_pdf_doc_encoding() {
        assert_eq!(text(b"\xfe\xff\x00M\x00\xe9"), "Mé");
        assert_eq!(text(b"\xff\xfeM\x00\xe9\x00"), "Mé");
        assert_eq!(
            text(b"\xef\xbb\xbfMesure \xe2\x80\x94 \xc3\xa9"),
            "Mesure — é"
        );
        assert_eq!(text(b" Measure \xe9"), "Measure é");
        assert_eq!(
            text(b"\x8dOuter\x8e \x84 \x93rst \x80 \xa0"),
            "“Outer” — first • €"
        );
        assert_eq!(text(b"Chapter\x0a\x091\x07"), "Chapter 1");
    }

    #[test]
    fn name_trees_that_repeat_themselves_end_quickly() {
        let kids = vec!["7 0 R"; 64].join(" ");
        let repeat = format!("<< /Kids [{kids}] >>");
        let catalog = "/Outlines 5 0 R /Names << /Dests 7 0 R >>";
        let extra = [
            "<< /Type /Outlines /First 6 0 R /Last 6 0 R /Count 1 >>",
            "<< /Title (Lost) /Parent 5 0 R /Dest (nowhere) >>",
            repeat.as_str(),
        ];
        let bytes = Bytes::new(document(1, (612, 792), catalog, &extra));
        let book = Book::open(bytes, Hash::of(b"loop")).unwrap();
        let heading = Heading {
            title: "Lost".into(),
            at: None,
            depth: 0,
        };
        assert_eq!(book.outline(), [heading]);
    }
}
