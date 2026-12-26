//! # Copier Module
//!
//! A document drawn as a file for other programs, by a program apart: what is
//! in one, a book above all, is nobody's word, and is given that program and
//! nothing else of the library. It makes the file whole, and then tells it
//! part by part.

use std::collections::BTreeMap;
use std::io;
use std::io::Cursor;
use std::io::Read;
use std::iter;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use anyhow::Result;
use anyhow::anyhow;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use krilla::pdf::Pdf;
use krilla::pdf::PdfDocument;
use serde_json::Value as Json;
use serde_json::json;
use stepanova_core::applet::Applet;
use stepanova_core::applet::Value;
use stepanova_core::codec;
use stepanova_core::codec::Decode;
use stepanova_core::codec::Encode;
use stepanova_core::codec::Reader;
use stepanova_core::codec::Writer;
use stepanova_core::codec::bytes;
use stepanova_core::codec::whole;
use stepanova_core::geom::BP;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::profile::Size;
use stepanova_pdf::book::Book;
use stepanova_pdf::book::Bytes;
use stepanova_ui::bubble::applet::Things;
use stepanova_ui::leaf::Known;
use stepanova_ui::leaf::Leaves;

use crate::apart::Aide;
use crate::apart::Limits;
use crate::apart::Task;
use crate::apart::answer;
use crate::apart::given;
use crate::catalog::Catalog;
use crate::catalog::Held;
use crate::eye::things;
use crate::press::Source;

/* CONSTANTS */

/// The most memory it may take to draw a document, in bytes, and how long.
const LIMITS: Limits = (3 << 30, Duration::from_secs(300));
/// The most bytes of the file told at once.
const PART: usize = 3 << 20;
/// How far apart the pages of a book are laid, in points, for what is written
/// past the edge of one to show on no other.
const APART: i64 = 10_000;

/* API STRUCTURES */

/// What there is to know to draw a document.
pub(crate) struct Order {
    /// What the documents its interactive bubbles tell of are called.
    pub(crate) titles: BTreeMap<DocID, String>,
    /// The files it names.
    pub(crate) files: BTreeMap<Hash, Vec<u8>>,
    /// How what those bubbles are of is.
    pub(crate) values: Vec<Value>,
    /// How large its answers' text is.
    pub(crate) size: Size,
    pub(crate) card: Card,
    pub(crate) doc: Doc,
    pub(crate) id: DocID,
}

/// The file a document was drawn as, told by the program that has it.
pub(crate) struct Drawn {
    /// How many bytes it has.
    pub(crate) len: u64,
    /// How many pages.
    pub(crate) pages: usize,
    part: Cursor<Vec<u8>>,
    from: u64,
    aide: Aide,
}

/* IMPLEMENTATIONS */

impl Drawn {
    /// `order` drawn as a PDF, or why it cannot be.
    pub(crate) fn of(order: &Order) -> Result<Self> {
        let mut aide = Aide::at(Task::Copy, &bytes(order), LIMITS)?;
        let about = aide.ask(&json!({ "ask": "about" }))?;
        let count = |of: &str| {
            about[of]
                .as_u64()
                .context("It says no size.")
        };
        Ok(Self {
            pages: count("pages")? as usize,
            part: Cursor::default(),
            len: count("len")?,
            from: 0,
            aide,
        })
    }

    /// The part of the file that starts at byte `from`.
    fn part(&mut self) -> Result<Vec<u8>> {
        let part = json!({ "ask": "part", "from": self.from });
        let part = self.aide.ask(&part)?;
        let part = part
            .as_str()
            .context("It says nothing.")?;
        Ok(STANDARD.decode(part)?)
    }
}

impl Read for Drawn {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let read = self.part.read(into)?;
        if read > 0 || self.from >= self.len || into.is_empty() {
            return Ok(read);
        }
        let part = self
            .part()
            .map_err(io::Error::other)?;
        self.from += part.len() as u64;
        self.part = Cursor::new(part);
        match self.part.read(into)? {
            0 => Err(io::ErrorKind::UnexpectedEof.into()),
            read => Ok(read),
        }
    }
}

impl Encode for Order {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.titles);
        w.put(&self.files);
        w.put(&self.values);
        w.put(&self.size);
        w.put(&self.card);
        w.put(&self.doc.tree());
        w.uint(self.doc.next());
        w.put(&self.id);
    }
}

impl Decode for Order {
    fn decode(r: &mut Reader<'_>) -> codec::Result<Self> {
        Ok(Self {
            titles: r.get()?,
            files: r.get()?,
            values: r.get()?,
            size: r.get()?,
            card: r.get()?,
            doc: {
                let tree: Tree = r.get()?;
                let next = r.uint()?;
                Doc::from(tree, next).map_err(|_| codec::Error::Range)?
            },
            id: r.get()?,
        })
    }
}

impl Order {
    /// To draw `doc`, what `held` of `catalog` is, as it stands now.
    pub(crate) fn of(catalog: &Catalog, held: &Held, doc: Doc) -> Self {
        let files = doc
            .tree()
            .files()
            .into_iter()
            .filter_map(|name| Some((name, catalog.read(&name).ok()?)))
            .collect();
        let now = |value: &Value| catalog.now(value);
        let title = |doc| Some(catalog.holds(doc)?.title());
        let things = things(&applets(&doc), (&now, &title));
        Self {
            size: catalog.profile().settings.answers,
            card: held.card.clone(),
            titles: things.titles,
            values: things.values,
            id: held.id,
            files,
            doc,
        }
    }

    /// The PDF, and how many pages it has.
    fn drawn(&self) -> Result<(Vec<u8>, usize)> {
        let file = |name| self.files.get(&name).cloned();
        let media = match self.doc.body(GlyphID::ROOT) {
            Some(Body::Pdf(pdf)) => Some(pdf.media),
            _ => None,
        };
        let book = media
            .map(|media| {
                let bytes = file(media).context("It has no file.")?;
                opened(bytes, media)
            })
            .transpose()?;
        let (book, pages) = book.unzip();
        let things = Things {
            values: self.values.clone(),
            titles: self.titles.clone(),
            alone: false,
        };
        let known = Known {
            pages: &pages.unwrap_or_default(),
            things: &things,
            size: self.size,
            file: &file,
        };
        let leaves = Leaves::of(&self.doc, &known)
            .context("There is nothing in it to draw.")?;
        let source = Source {
            leaves: &leaves,
            card: &self.card,
            file: &file,
            id: self.id,
            book,
        };
        Ok((source.printed()?, leaves.leaves.len()))
    }
}

/* Utilities for Order */

/// The interactive bubbles of `doc`, first to last.
pub(crate) fn applets(doc: &Doc) -> Vec<&Applet> {
    doc.kids(GlyphID::ROOT)
        .iter()
        .flat_map(|turn| doc.kids(*turn))
        .filter_map(|id| match doc.body(*id)? {
            Body::Applet(applet) => Some(&**applet),
            _ => None,
        })
        .collect()
}

/// The PDF in `bytes`, stored as `media`, to print pages of, and where each of
/// them is laid, one under another.
fn opened(
    bytes: Vec<u8>,
    media: Hash,
) -> Result<(PdfDocument, Vec<(GlyphID, Rect)>)> {
    let bytes = Bytes::new(bytes);
    let book = Book::open(Arc::clone(&bytes), media)
        .context("Its PDF cannot be read.")?;
    let tops = iter::successors(Some(Sp(0)), |top| Some(*top + Sp(APART * BP)));
    let pages = book
        .sizes()
        .into_iter()
        .zip(tops)
        .zip(0..)
        .map(|(((wide, tall), top), n)| {
            let min = Point::new(Sp(0), top);
            let max = Point::new(wide, top + tall);
            (GlyphID::page(n), Rect { min, max })
        })
        .collect();
    let pdf = Pdf::new(bytes)
        .map_err(|why| anyhow!("Its PDF cannot be copied: {why:?}"))?;
    Ok((PdfDocument::new(Arc::new(pdf)), pages))
}

/* Utilities for Task */

/// Draws the document the program is given, and tells what it is asked of it.
pub(crate) fn attend() -> Result<()> {
    let order: Order = whole(&given()?)?;
    let drawn = order.drawn();
    answer(|question| {
        let (pdf, pages) = drawn
            .as_ref()
            .map_err(|why| anyhow!("{why:#}"))?;
        match question["ask"].as_str() {
            Some("about") => Ok(json!({ "len": pdf.len(), "pages": pages })),
            Some("part") => Ok(part(pdf, question)),
            _ => Err(anyhow!("There is no such thing to ask.")),
        }
    })
}

/// The part of `file` that `question` asks for, in base 64.
fn part(file: &[u8], question: &Json) -> Json {
    let from = question["from"]
        .as_u64()
        .unwrap_or_default() as usize;
    let rest = file
        .get(from..)
        .unwrap_or_default();
    let part = &rest[..rest.len().min(PART)];
    json!(STANDARD.encode(part))
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::edit::Edit;
    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Spot;
    use stepanova_core::glyph::Stroke;
    use stepanova_core::meta::Meta;
    use stepanova_core::richtext::Block;
    use stepanova_core::richtext::Inline;
    use stepanova_core::session;
    use stepanova_core::session::Answer;
    use stepanova_core::session::Cut;
    use stepanova_core::session::Params;
    use stepanova_core::session::Reply;
    use stepanova_core::session::Stage;
    use stepanova_core::session::Turn;
    use stepanova_core::version::Stamp;
    use stepanova_pdf::pack::printed;

    fn point(x: i64, y: i64) -> Point {
        Point::new(Sp(x * BP), Sp(y * BP))
    }

    /// A line written from `from` to `to`.
    fn line(id: u64, [from, to]: [Point; 2]) -> Tree {
        let brush = Brush {
            version: 1,
            min: Sp(BP),
            max: Sp(BP),
        };
        let paint = Paint { color: 0, tone: 0 };
        let spots = [from, to].map(|at| Spot { at, pressure: 0 });
        let stroke = Stroke::new(brush, paint, &spots).unwrap();
        Tree::leaf(GlyphID(id), Body::Stroke(stroke))
    }

    /// `doc`, which names `files`, drawn and read back.
    fn drawn(doc: Doc, files: BTreeMap<Hash, Vec<u8>>) -> Book {
        let order = Order {
            card: Meta::new("On Rivers".into(), Stamp::default()).card(),
            id: DocID::new([7; 16]),
            titles: BTreeMap::new(),
            values: Vec::new(),
            size: Size::Medium,
            files,
            doc,
        };
        let mut drawn = Drawn::of(&order).unwrap();
        let mut pdf = Vec::new();
        drawn
            .read_to_end(&mut pdf)
            .unwrap();
        assert_eq!(pdf.len() as u64, drawn.len);
        let pages = drawn.pages;
        let book = Book::open(Bytes::new(pdf), Hash::of(b"made")).unwrap();
        assert_eq!(book.count(), pages);
        book
    }

    /// What page `n` of `book` says.
    fn said(book: &Book, n: usize) -> String {
        book.text(n)
            .unwrap()
            .text
            .into_iter()
            .collect()
    }

    #[test]
    fn a_book_written_on_is_drawn_with_its_words_and_the_ink() {
        let file = printed(&["Rivers end.", "Lakes begin.", "Seas last."]);
        let media = Hash::of(&file);
        let mut doc = Doc::new(Body::pdf(media));
        let page = Tree {
            kids: vec![line(1, [point(100, 300), point(200, 300)])],
            ..Tree::leaf(GlyphID::page(1), Body::Page)
        };
        doc.apply(&Edit::insert(GlyphID::ROOT, 0, page))
            .unwrap();
        let book = drawn(doc, [(media, file.clone())].into());
        let came = Book::open(Bytes::new(file), media).unwrap();
        assert_eq!(book.sizes(), came.sizes());
        let words = |book: &Book| {
            (0..3)
                .map(|n| said(book, n))
                .collect()
        };
        let (made, known): (Vec<String>, Vec<String>) =
            (words(&book), words(&came));
        assert_eq!(made, known);
        let dark = |n, y| {
            let spot = Rect {
                min: point(150, y),
                max: point(151, y + 1),
            };
            let shown = book.picture(n, spot, 1.0).unwrap();
            shown.pixels()[0].red() < 60
        };
        let seen = [(0, 299), (1, 299), (1, 310), (2, 299)];
        let seen = seen.map(|(n, y)| dark(n, y));
        assert_eq!(
            seen,
            [false, true, false, false],
            "on its page alone"
        );
    }

    #[test]
    fn an_answer_is_drawn_as_words_that_can_be_read() {
        let mut doc = session::new(point(509, 0).x);
        let ink = line(2, [point(40, 80), point(300, 80)]);
        doc.apply(&Edit::insert(GlyphID(1), 0, ink))
            .unwrap();
        let cut = Cut {
            params: Params::default(),
            line: vec![point(0, 100), point(509, 100)],
        };
        let (version, ticket) = (Hash::of(b"version"), Hash::of(b"ticket"));
        let pending = Stage::Pending {
            cut: cut.clone(),
            version,
            ticket,
        };
        [Stage::Cut(cut), pending]
            .into_iter()
            .for_each(|stage| {
                let body = Body::Turn(Box::new(Turn::Ask(stage)));
                let id = GlyphID(1);
                doc.apply(&Edit::Set { id, body })
                    .unwrap();
            });
        let words = "The office of the finest river is to end.";
        let answer = Answer {
            reply: Reply {
                blocks: vec![Block::Para(vec![Inline::Text(words.into())])],
                source: words.into(),
            },
            label: "balanced \u{b7} medium".into(),
            context: Hash::of(b"context"),
            applets: Vec::new(),
        };
        let edit = session::answer(&doc, &ticket, answer).unwrap();
        doc.apply(&edit).unwrap();
        let book = drawn(doc, BTreeMap::new());
        let said = said(&book, 0);
        assert!(said.contains(words), "{said}");
        assert!(said.contains("balanced \u{b7} medium"), "{said}");
    }
}
