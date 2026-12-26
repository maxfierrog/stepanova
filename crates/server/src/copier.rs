//! # Copier Module
//!
//! A document drawn as a file for other programs, by a program apart: what is
//! in one, a book above all, is nobody's word, and is given that program and
//! nothing else of the library. It makes the file whole, and then tells it
//! part by part, or draws any page of it as a picture. A document in words is
//! such a file too, and the pictures it names are its pages.

use std::cell::LazyCell;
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
use stepanova_core::epub::Epub as Root;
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
use stepanova_core::path::Heading;
use stepanova_core::profile::Size;
use stepanova_epub::book::Epub;
use stepanova_pdf::book::Book;
use stepanova_pdf::book::Bytes;
use stepanova_ui::book::edition::Spec;
use stepanova_ui::book::tome::Tome;
use stepanova_ui::bubble::applet::Things;
use stepanova_ui::column;
use stepanova_ui::column::Column;
use stepanova_ui::geom::PANEL;
use stepanova_ui::leaf::Known;
use stepanova_ui::leaf::Leaves;
use stepanova_ui::print::Bounds;
use stepanova_ui::print::PIXEL;

use crate::apart::Aide;
use crate::apart::Limits;
use crate::apart::Task;
use crate::apart::answer;
use crate::apart::given;
use crate::catalog::Catalog;
use crate::catalog::Held;
use crate::eye::things;
use crate::press::Paper;
use crate::press::Print;
use crate::press::Source;
use crate::prose;

/* CONSTANTS */

/// The most memory it may take to draw a document, in bytes, and how long.
const LIMITS: Limits = (3 << 30, Duration::from_secs(300));
/// The most bytes of the file told at once.
const PART: usize = 3 << 20;
/// How far apart the pages of a book are laid, in points, for what is written
/// past the edge of one to show on no other: no farther, as the finest a place
/// can be told to grows with how far down it is.
const APART: i64 = 1_000;
/// Why there is no picture of a page.
const UNSEEN: &str = "It cannot be read.";

/* API STRUCTURES */

/// What there is to know to draw a document.
pub(crate) struct Order {
    /// What the documents its interactive bubbles tell of are called.
    pub(crate) titles: BTreeMap<DocID, String>,
    /// The files it names.
    pub(crate) files: BTreeMap<Hash, Vec<u8>>,
    /// How what those bubbles are of is.
    pub(crate) values: Vec<Value>,
    /// Where documents leaving with it are, if it is wanted in words, as
    /// Markdown, not as it looks.
    pub(crate) beside: Option<BTreeMap<DocID, String>>,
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
    /// What the files it names are called, if it is in words: its pages as
    /// pictures, then its drawings.
    pub(crate) names: Vec<String>,
    /// How many pages.
    pub(crate) pages: usize,
    part: Cursor<Vec<u8>>,
    from: u64,
    aide: Aide,
}

/* STRUCTURES */

/// What the program made of a document.
struct Made {
    /// The drawings it names, as SVG.
    drawings: Vec<Vec<u8>>,
    /// What the files it names are called: a picture of each of its pages,
    /// then those drawings.
    names: Vec<String>,
    /// The PDF its pages are in, if it is not that itself.
    pages: Option<Vec<u8>>,
    /// The file.
    file: Vec<u8>,
    /// How many pages it has.
    count: usize,
}

/* IMPLEMENTATIONS */

impl Drawn {
    /// `order` drawn as a PDF, or put in words, or why it cannot be.
    pub(crate) fn of(order: &Order) -> Result<Self> {
        let mut aide = Aide::at(Task::Copy, &bytes(order), LIMITS)?;
        let about = aide.ask(&json!({ "ask": "about" }))?;
        let count = |of: &str| {
            about[of]
                .as_u64()
                .context("It says no size.")
        };
        let names = about["names"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|name| Some(name.as_str()?.to_owned()))
            .collect();
        Ok(Self {
            names,
            pages: count("pages")? as usize,
            part: Cursor::default(),
            len: count("len")?,
            from: 0,
            aide,
        })
    }

    /// Page `n`, from 0, as a PNG as fine as the panel; past the last, the
    /// drawings it names.
    pub(crate) fn picture(&mut self, n: usize) -> Result<Vec<u8>> {
        let page = json!({ "ask": "page", "page": n });
        self.told(&page)
    }

    /// The bytes `question` asks for.
    fn told(&mut self, question: &Json) -> Result<Vec<u8>> {
        let told = self.aide.ask(question)?;
        let told = told
            .as_str()
            .context("It says nothing.")?;
        Ok(STANDARD.decode(told)?)
    }

    /// The part of the file that starts at byte `from`.
    fn part(&mut self) -> Result<Vec<u8>> {
        let part = json!({ "ask": "part", "from": self.from });
        self.told(&part)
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
        w.put(&self.beside);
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
            beside: r.get()?,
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
    /// To draw `doc`, what `held` of `catalog` is, as it stands now, or to put
    /// it in words, for where the documents `beside` it are.
    pub(crate) fn of(
        catalog: &Catalog,
        held: &Held,
        (doc, beside): (Doc, Option<BTreeMap<DocID, String>>),
    ) -> Self {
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
            beside,
            files,
            doc,
        }
    }

    /// What it makes: a PDF nobody wrote on is its own.
    fn made(&self) -> Result<Made> {
        let file = |name| self.files.get(&name).cloned();
        let media = match self.doc.body(GlyphID::ROOT) {
            Some(Body::Epub(epub)) if self.beside.is_none() => {
                return self.set(epub);
            },
            Some(Body::Pdf(pdf)) => Some(pdf.media),
            _ => None,
        };
        let bare = self
            .doc
            .kids(GlyphID::ROOT)
            .is_empty();
        let book = media
            .map(|media| file(media).context("It has no file."))
            .transpose()?;
        let own = book
            .as_ref()
            .filter(|_| bare && self.beside.is_none());
        if let Some(book) = own {
            return Ok(Made::pdf(book.clone(), read(book)?.count()));
        }
        let book = book.map(opened).transpose()?;
        let (book, pages) = book.unzip();
        let things = Things {
            values: self.values.clone(),
            titles: self.titles.clone(),
            ..Things::default()
        };
        let known = Known {
            pages: &pages.unwrap_or_default(),
            things: &things,
            size: self.size,
            file: &file,
        };
        let leaves = Leaves::of(&self.doc, &known);
        if let Some(beside) = &self.beside {
            let leaves = leaves.unwrap_or_default();
            return self.told((leaves, beside), &known, book);
        }
        let leaves = leaves.context("There is nothing in it to draw.")?;
        let source = Source {
            leaves: &leaves,
            card: &self.card,
            file: &file,
            id: self.id,
            book,
        };
        Ok(Made::pdf(source.printed()?, leaves.leaves.len()))
    }

    /// The PDF of the EPUB it is, as an upright panel shows it.
    fn set(&self, epub: &Root) -> Result<Made> {
        let file = |name| self.files.get(&name).cloned();
        let bytes = file(epub.media).context("It has no file.")?;
        let tome = Tome::open(Bytes::new(bytes), epub.media)
            .context("Its EPUB cannot be read.")?;
        let spec = Spec {
            setting: epub.setting,
            size: PANEL,
        };
        tome.want(spec);
        let edition = tome
            .set(spec)
            .context("Its EPUB cannot be set.")?;
        let leaves = Leaves::set(&self.doc, &edition);
        let source = Source {
            book: Some(Paper::from(&edition)),
            leaves: &leaves,
            card: &self.card,
            file: &file,
            id: self.id,
        };
        Ok(Made::pdf(source.printed()?, leaves.leaves.len()))
    }

    /// It in words, `leaves` being what it shows, on the pages of `book` if it
    /// is one: what of it they name a picture of is a page.
    fn told(
        &self,
        (leaves, beside): (Leaves, &BTreeMap<DocID, String>),
        known: &Known,
        book: Option<Paper>,
    ) -> Result<Made> {
        let heads = match self.doc.body(GlyphID::ROOT) {
            Some(Body::Epub(epub)) => (known.file)(epub.media)
                .and_then(|file| headings(&file))
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let shown = column::Known {
            things: known.things,
            sheet: &|_| None,
            done: true,
        };
        let column = Column::new(&self.doc, (self.size, None), shown);
        let words = prose::Source {
            column: column.as_ref(),
            leaves: &leaves,
            card: &self.card,
            heads: &heads,
            beside,
            doc: &self.doc,
        };
        let prose = words.told();
        let (mut names, areas): (Vec<String>, Vec<Bounds>) =
            prose.pictures.into_iter().unzip();
        let source = Source {
            leaves: &Leaves {
                marks: leaves.marks,
                leaves: areas,
            },
            book: book.map(|book| Paper {
                contents: Vec::new(),
                leads: Vec::new(),
                print: book.print,
            }),
            card: &self.card,
            file: known.file,
            id: self.id,
        };
        let count = names.len();
        let pages = match count {
            0 => Vec::new(),
            _ => source.printed()?,
        };
        let (drawn, drawings): (Vec<String>, Vec<Vec<u8>>) = prose
            .drawings
            .into_iter()
            .filter_map(|(name, drawing)| Some((name, (known.file)(drawing)?)))
            .unzip();
        names.extend(drawn);
        Ok(Made {
            file: prose.text.into_bytes(),
            pages: Some(pages),
            drawings,
            names,
            count,
        })
    }
}

impl Made {
    /// The PDF `file`, of `count` pages.
    fn pdf(file: Vec<u8>, count: usize) -> Self {
        Self {
            drawings: Vec::new(),
            names: Vec::new(),
            pages: None,
            count,
            file,
        }
    }

    /// File `n` of those it names, or page `n`, `book` being the PDF its pages
    /// are in.
    fn picture(&self, n: usize, book: Option<&Book>) -> Result<Vec<u8>> {
        let drawing = n
            .checked_sub(self.count)
            .and_then(|n| self.drawings.get(n));
        match drawing {
            None => seen(book.context(UNSEEN)?, n),
            Some(drawing) => Ok(drawing.clone()),
        }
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

/// The headings of the EPUB `file`, if it can be read.
fn headings(file: &[u8]) -> Option<Vec<Heading>> {
    Some(Epub::open(file).ok()?.text().heads)
}

/// The PDF in `bytes`, to look at.
fn read(bytes: &[u8]) -> Result<Book> {
    let media = Hash::of(bytes);
    Book::open(Bytes::new(bytes.to_vec()), media)
        .context("Its PDF cannot be read.")
}

/// The PDF in `bytes`, to print pages of, with all that shows on them, and
/// where each of them is laid, one under another.
fn opened(bytes: Vec<u8>) -> Result<(Paper, Vec<(GlyphID, Rect)>)> {
    let book = read(&bytes)?;
    let sizes = book.sizes();
    let tallest = sizes
        .iter()
        .map(|(_, tall)| *tall)
        .max();
    let step = tallest.unwrap_or_default() + Sp(APART * BP);
    let tops = iter::successors(Some(Sp(0)), |top| Some(*top + step));
    let pages = sizes
        .into_iter()
        .zip(tops)
        .zip(0..)
        .map(|(((wide, tall), top), n)| {
            let min = Point::new(Sp(0), top);
            let max = Point::new(wide, top + tall);
            (GlyphID::page(n), Rect { min, max })
        })
        .collect();
    let bytes = book
        .flat()
        .map_or_else(|| book.bytes(), Bytes::new);
    let pdf = Pdf::new(bytes)
        .map_err(|why| anyhow!("Its PDF cannot be copied: {why:?}"))?;
    let paper = Paper {
        print: Print::Pdf(PdfDocument::new(Arc::new(pdf))),
        leads: book.leads(),
        contents: book
            .outline()
            .into_iter()
            .zip(book.starts())
            .collect(),
    };
    Ok((paper, pages))
}

/* Utilities for Task */

/// Draws the document the program is given, and tells what it is asked of it.
pub(crate) fn attend() -> Result<()> {
    let order: Order = whole(&given()?)?;
    let made = order.made();
    let book = LazyCell::new(|| {
        let made = made.as_ref().ok()?;
        read(
            made.pages
                .as_ref()
                .unwrap_or(&made.file),
        )
        .ok()
    });
    answer(|question| {
        let made = made
            .as_ref()
            .map_err(|why| anyhow!("{why:#}"))?;
        match question["ask"].as_str() {
            Some("about") => Ok(json!({
                "len": made.file.len(),
                "pages": made.count,
                "names": made.names,
            })),
            Some("part") => Ok(part(&made.file, question)),
            Some("page") => {
                let page = question["page"].as_u64();
                let page = page.context("Which page?")? as usize;
                let picture = made.picture(page, book.as_ref())?;
                Ok(json!(STANDARD.encode(picture)))
            },
            _ => Err(anyhow!("There is no such thing to ask.")),
        }
    })
}

/// Page `n` of `book` as a PNG as fine as the panel.
fn seen(book: &Book, n: usize) -> Result<Vec<u8>> {
    let area = book.area(n).context(UNSEEN)?;
    let scale = 1.0 / PIXEL;
    book.picture(n, area, scale)
        .context(UNSEEN)?
        .encode_png()
        .map_err(|_| anyhow!(UNSEEN))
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

    use std::time::Instant;

    use stepanova_core::digest::Print;
    use stepanova_core::edit::Edit;
    use stepanova_core::epub::BOOK;
    use stepanova_core::epub::Setting;
    use stepanova_core::geom::Shape;
    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Highlight;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Spot;
    use stepanova_core::glyph::Stroke;
    use stepanova_core::meta::Meta;
    use stepanova_core::path::Extractor;
    use stepanova_core::path::Path;
    use stepanova_core::path::Quote;
    use stepanova_core::path::Selector;
    use stepanova_core::path::Span;
    use stepanova_core::portal::Form;
    use stepanova_core::portal::Origin;
    use stepanova_core::portal::Portal;
    use stepanova_core::portal::Stamped;
    use stepanova_core::richtext::Block;
    use stepanova_core::richtext::Figure;
    use stepanova_core::richtext::Inline;
    use stepanova_core::session;
    use stepanova_core::session::Answer;
    use stepanova_core::session::Cut;
    use stepanova_core::session::Params;
    use stepanova_core::session::Reply;
    use stepanova_core::session::Stage;
    use stepanova_core::session::Turn;
    use stepanova_core::version::Semver;
    use stepanova_core::version::Stamp;
    use stepanova_epub::pack;
    use stepanova_pdf::outline::Goal;
    use stepanova_pdf::pack::document;
    use stepanova_pdf::pack::file;
    use stepanova_pdf::pack::printed;
    use stepanova_pdf::pack::sheet;
    use stepanova_pdf::pack::stream;
    use tiny_skia::Color;
    use tiny_skia::Pixmap;

    use std::mem;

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

    /// `doc`, which names `files`, drawn or put in words, and that file.
    fn made(
        (doc, beside): (Doc, Option<BTreeMap<DocID, String>>),
        files: BTreeMap<Hash, Vec<u8>>,
    ) -> (Drawn, Vec<u8>) {
        let order = Order {
            card: Meta::new("On Rivers".into(), Stamp::default()).card(),
            id: DocID::new([7; 16]),
            titles: BTreeMap::new(),
            values: Vec::new(),
            size: Size::Medium,
            beside,
            files,
            doc,
        };
        let mut drawn = Drawn::of(&order).unwrap();
        let mut file = Vec::new();
        drawn
            .read_to_end(&mut file)
            .unwrap();
        assert_eq!(file.len() as u64, drawn.len);
        (drawn, file)
    }

    /// `doc`, which names `files`, drawn and read back.
    fn drawn(doc: Doc, files: BTreeMap<Hash, Vec<u8>>) -> Book {
        let (Drawn { pages, .. }, pdf) = made((doc, None), files);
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

    /// The PDF `file`, a line written on its first page, drawn and read back,
    /// and as it was.
    fn copied(file: Vec<u8>, ink: Tree) -> [Book; 2] {
        let media = Hash::of(&file);
        let mut doc = Doc::new(Body::pdf(media));
        let page = Tree {
            kids: vec![ink],
            ..Tree::leaf(GlyphID::page(0), Body::Page)
        };
        doc.apply(&Edit::insert(GlyphID::ROOT, 0, page))
            .unwrap();
        let made = drawn(doc, [(media, file.clone())].into());
        [made, Book::open(Bytes::new(file), media).unwrap()]
    }

    /// How dark the darkest pixel of `area` is on the first page of `book`, in
    /// points: from the left and the top, across and down.
    fn darkest(book: &Book, (x, y, w, h): (i64, i64, i64, i64)) -> u8 {
        let area = Rect {
            min: point(x, y),
            max: point(x + w, y + h),
        };
        let shown = book.picture(0, area, 1.0).unwrap();
        let dark = shown
            .pixels()
            .iter()
            .map(|px| px.green());
        dark.min().unwrap()
    }

    #[test]
    fn what_was_on_a_book_before_it_came_leaves_with_it() {
        let look = |drawn: &str| {
            let head = "/Type /XObject /Subtype /Form /BBox [0 0 50 10] \
                        /Matrix [2 0 0 2 0 0] \
                        /Resources << /Font << /F1 5 0 R >> >>";
            stream(head, drawn)
        };
        let note = |kind: &str, foot: i64, look: &str| {
            format!(
                "<< /Subtype /{kind} /Rect [72 {foot} 172 {}] {look} >>",
                foot + 20
            )
        };
        let file = file(&[
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R \
             /Annots [6 0 R 7 0 R 8 0 R] >>"
                .to_owned(),
            stream(
                "",
                "q 3 0 0 3 0 0 cm BT /F1 9 Tf 9 230 Td (Rivers) Tj ET",
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            note("Highlight", 600, "/AP << /N 9 0 R >>"),
            note(
                "Widget",
                500,
                "/AS /On /AP << /N << /On 10 0 R >> >>",
            ),
            note("FreeText", 400, "/F 2 /AP << /N 9 0 R >>"),
            look("1 0 1 rg 0 0 50 10 re f"),
            look("BT /F1 8 Tf 0 2 Td (Ada) Tj ET"),
        ]);
        let ink = line(1, [point(300, 30), point(400, 30)]);
        let books = copied(file, ink);
        let shown = books.each_ref().map(|book| {
            [90, 172, 272, 372].map(|top| darkest(book, (27, top, 145, 20)))
        });
        assert_eq!(shown[0], shown[1], "as the tablet shows it");
        let [words, mark, field, hidden] = shown[0].map(|dark| dark < 128);
        assert_eq!(
            [words, mark, field, hidden],
            [true, true, true, false]
        );
    }

    #[test]
    fn a_book_of_the_newest_kind_of_pdf_leaves_too() {
        let mut file = sheet("BT /F1 12 Tf 72 700 Td (Rivers end.) Tj ET", "");
        file[5..8].copy_from_slice(b"2.0");
        let ink = line(1, [point(300, 30), point(400, 30)]);
        let [made, came] = copied(file, ink);
        assert_eq!(made.sizes(), came.sizes());
        assert_eq!(&made.bytes()[5..8], b"2.0");
    }

    #[test]
    fn writing_far_into_a_long_book_is_as_smooth_as_on_its_first_page() {
        let file = printed(&[""; 900]);
        let media = Hash::of(&file);
        let slope = |n: u32, id: u64| Tree {
            kids: vec![line(id, [point(100, 300), point(400, 303)])],
            ..Tree::leaf(GlyphID::page(n), Body::Page)
        };
        let mut doc = Doc::new(Body::pdf(media));
        [slope(0, 1), slope(899, 2)]
            .into_iter()
            .zip(0..)
            .for_each(|(page, n)| {
                doc.apply(&Edit::insert(GlyphID::ROOT, n, page))
                    .unwrap();
            });
        let made = drawn(doc, [(media, file)].into());
        let area = Rect {
            min: point(90, 290),
            max: point(410, 310),
        };
        let [first, last] = [0, 899].map(|n| {
            let shown = made.picture(n, area, 3.0).unwrap();
            shown
                .pixels()
                .iter()
                .map(|px| px.green())
                .collect::<Vec<u8>>()
        });
        let far = first
            .iter()
            .zip(&last)
            .map(|(a, b)| a.abs_diff(*b));
        assert!(far.max() < Some(80), "of 255");
    }

    #[test]
    fn the_links_and_the_contents_of_a_book_still_lead_where_they_did() {
        let catalog = "/Outlines 7 0 R";
        let extra = [
            "<< /Type /Outlines /First 8 0 R /Last 11 0 R /Count 4 >>",
            "<< /Title (Part) /Parent 7 0 R /Next 11 0 R /First 9 0 R \
             /Last 10 0 R >>",
            "<< /Title (One) /Parent 8 0 R /Next 10 0 R \
             /Dest [5 0 R /XYZ 0 500 null] >>",
            "<< /Title (Two) /Parent 8 0 R /Dest [6 0 R /Fit] >>",
            "<< /Title (End) /Parent 7 0 R /Dest [6 0 R /FitH 92] >>",
        ];
        let file = document(3, (612, 792), catalog, &extra);
        let inside = line(1, [point(100, 300), point(200, 300)]);
        let [made, came] = copied(file, inside);
        assert_eq!(made.outline()[1..], came.outline()[1..]);
        assert_eq!(made.starts()[1..], came.starts()[1..]);
        let part = (made.outline()[0].at, made.starts()[0]);
        assert_eq!(part, (Some(1), came.starts()[1]), "as its first");

        let notes = "/Annots [<< /Subtype /Link /Rect [72 700 172 712] \
                     /Dest [3 0 R /XYZ 100 500 null] >> \
                     << /Subtype /Link /Rect [72 600 172 612] \
                     /A << /S /URI /URI (https://example.org/) >> >>]";
        let inside = line(1, [point(100, 300), point(200, 300)]);
        let [made, came] = copied(sheet("", notes), inside);
        assert_eq!(made.leads(), came.leads());
        assert_eq!(made.leads()[0].len(), 2);
        let aside = line(1, [point(-100, 300), point(200, 300)]);
        let [made, came] = copied(sheet("", notes), aside);
        let moved = |book: &Book| book.leads()[0][0].area.min.x;
        let wider = made.sizes()[0].0 - came.sizes()[0].0;
        assert!(wider > Sp(100 * BP), "room for the ink");
        let off = moved(&made) - moved(&came) - wider;
        assert!(off.0.abs() < 10, "{off:?}");
    }

    #[test]
    fn a_page_turned_or_cropped_is_drawn_as_it_shows() {
        let content = "0 g 100 100 200 50 re f";
        let boxes = "/CropBox [50 60 500 700]";
        [
            "",
            "/Rotate 90",
            "/Rotate 180",
            "/Rotate 270",
            boxes,
        ]
        .map(str::to_owned)
        .into_iter()
        .chain([format!("/Rotate 90 {boxes}")])
        .for_each(|extra| {
            let ink = line(1, [point(9, 9), point(10, 9)]);
            let books = copied(sheet(content, &extra), ink);
            let [made, came] = books.map(|book| {
                let below = Point::new(Sp(0), Sp(20 * BP));
                let page = Rect {
                    min: below,
                    ..book.area(0).unwrap()
                };
                let seen = book.picture(0, page, 0.5).unwrap();
                let size = (seen.width(), seen.height());
                (size, seen.take())
            });
            assert_eq!(made.0, came.0, "{extra}");
            let far = made
                .1
                .iter()
                .zip(&came.1)
                .filter(|(a, b)| a.abs_diff(**b) > 40)
                .count();
            assert!(came.1.contains(&0), "{extra}");
            assert!(far < 400, "{extra}: {far} differ");
        });
    }

    /// `doc`, which names `files`, in words, and the files they name.
    fn worded(
        doc: Doc,
        files: BTreeMap<Hash, Vec<u8>>,
    ) -> (String, Vec<(String, Vec<u8>)>) {
        let lakes = (DocID::new([4; 16]), "../On (Lakes)/On.md".into());
        let beside = Some([lakes].into());
        let (mut drawn, text) = made((doc, beside), files);
        let named = mem::take(&mut drawn.names)
            .into_iter()
            .enumerate()
            .map(|(n, name)| (name, drawn.picture(n).unwrap()))
            .collect();
        (String::from_utf8(text).unwrap(), named)
    }

    /// Highlight `id` of `words`, characters from the `from`th, on page `on`
    /// if there are any.
    fn marked(id: u64, (words, from): (&str, u32), on: Option<u32>) -> Tree {
        let min = point(100, 100);
        let max = point(200, 112);
        let exact = words.to_owned();
        let span = Span {
            quads: on
                .map(|n| (n, Rect { min, max }))
                .into_iter()
                .collect(),
            to: from + words.len() as u32,
            extractor: Extractor {
                engine: BOOK,
                ..Extractor::default()
            },
            quote: Quote {
                exact,
                ..Quote::default()
            },
            from,
        };
        let paint = Paint { color: 0, tone: 1 };
        Tree::leaf(
            GlyphID(id),
            Body::Highlight(Highlight { paint, span }),
        )
    }

    /// Portal `id` holding `kid`, from page 3 of a book.
    fn pasted(id: u64, kid: Tree) -> Tree {
        let rect = Rect {
            min: point(0, 0),
            max: point(200, 200),
        };
        let portal = Portal {
            origin: Origin {
                version: Stamped {
                    number: Semver::default(),
                    head: Hash::of(b"head"),
                },
                path: Path {
                    chain: vec![GlyphID::page(2)],
                    doc: DocID::new([4; 16]),
                    sel: Selector::Whole,
                },
                cite: "On *Lakes*".into(),
                when: Stamp::default(),
            },
            mask: vec![Shape::Rect(rect)],
            taken: Print::new([0; 32]),
            form: Form::Passage,
            linked: false,
        };
        let snap = Tree {
            kids: vec![kid],
            ..Tree::leaf(GlyphID(id + 1), Body::Snap)
        };
        Tree {
            kids: vec![snap],
            ..Tree::leaf(GlyphID(id), Body::Portal(Box::new(portal)))
        }
    }

    #[test]
    fn a_book_in_words_is_what_is_marked_on_it() {
        let file = printed(&["Rivers end.", "Lakes begin.", "Seas last."]);
        let media = Hash::of(&file);
        let mut doc = Doc::new(Body::pdf(media));
        let later = marked(1, ("- end. #1", 7), Some(2));
        let first = marked(2, ("1. Rivers\nof <b>", 0), Some(2));
        let quoted = pasted(3, marked(5, ("[Still] water", 40), None));
        let page = |n, kids| Tree {
            kids,
            ..Tree::leaf(GlyphID::page(n), Body::Page)
        };
        let ink = line(6, [point(100, 300), point(200, 300)]);
        [
            page(2, vec![later, first]),
            page(0, vec![quoted, ink]),
        ]
        .into_iter()
        .for_each(|page| {
            doc.apply(&Edit::insert(GlyphID::ROOT, 0, page))
                .unwrap();
        });
        let (text, named) = worded(doc, [(media, file)].into());
        let whole = "# On Rivers\n\n\
                     ## Page 1\n\n\
                     > \\[Still\\] water\n>\n\
                     > \u{2014} [*On \\*Lakes\\**](../On%20%28Lakes%29/On.md), page 3\n\n\
                     ![Page 1](Page%201.png)\n\n\
                     ## Page 3\n\n\
                     > 1\\. Rivers of \\<b\\>\n\n\
                     > \\- end. \\#1\n";
        assert_eq!(text, whole);
        let [(name, picture)] = &named[..] else {
            panic!("{} files", named.len());
        };
        assert_eq!(name, "Page 1.png");
        let page = Pixmap::decode_png(picture).unwrap();
        assert!(page.width() > 1000, "as fine as the panel");
    }

    #[test]
    fn a_book_of_chapters_in_words_is_what_is_marked_in_each() {
        let pages = [
            "<h1>One</h1><p>Rivers end.</p>",
            "<h1>Two</h1><p>Seas</p>",
        ];
        let file = pack::book(("On Rivers", "Ada"), &pages, &[]);
        let media = Hash::of(&file);
        let mut doc = Doc::new(Body::epub(media));
        [
            marked(1, ("Seas", 20), None),
            marked(2, ("end", 11), None),
            marked(3, ("Rivers", 4), None),
        ]
        .into_iter()
        .for_each(|mark| {
            doc.apply(&Edit::insert(GlyphID::ROOT, 0, mark))
                .unwrap();
        });
        let (text, named) = worded(doc, [(media, file)].into());
        let whole = "# On Rivers\n\n\
                     ## One\n\n> Rivers\n\n> end\n\n\
                     ## Two\n\n> Seas\n";
        assert_eq!(text, whole);
        assert!(named.is_empty());
    }

    #[test]
    fn a_book_of_chapters_is_drawn_as_the_tablet_shows_it() {
        let filler = "All waters are on their way. ".repeat(30);
        let one = format!(
            "<h1>One</h1><p>Rivers <i>end</i> in \
             <a href='p1.xhtml#s'>the sea</a>. {filler}</p><hr/>\
             <p><img src='cover.png'/></p>"
        );
        let pages = [&*one, "<h1>Two</h1><p id='s'>Seas</p>"];
        let cover = pack::png((40, 30), Color::BLACK);
        let extra = [("cover.png", &cover[..])];
        let file = pack::book(("On Rivers", "Ada"), &pages, &extra);
        let media = Hash::of(&file);
        let tome = Tome::open(Bytes::new(file.clone()), media).unwrap();
        let spec = Spec {
            size: PANEL,
            setting: Setting {
                face: 1,
                ..Setting::default()
            },
        };
        tome.want(spec);
        let edition = tome.set(spec).unwrap();
        let mut doc = Doc::new(Body::Epub(Root {
            setting: spec.setting,
            media,
        }));
        let files = BTreeMap::from([(media, file)]);
        let bare = drawn(doc.clone(), files.clone());
        assert_eq!(bare.count(), edition.sizes().len());
        let shown = edition
            .galley()
            .render(0, 1.0 / PIXEL, (0, 0, 1620, 2160), (0.0, 0.0))
            .unwrap();
        let level = |book: &Book| {
            let whole = book.area(0).unwrap();
            let page = book
                .picture(0, whole, 1.0 / PIXEL)
                .unwrap();
            move |x: u32, y: u32| page.pixel(x, y).map(|p| p.red())
        };
        let seen = level(&bare);
        let drawn_there = |x: i32, y: i32| {
            let at = usize::try_from(y * PANEL.0 + x).ok();
            at.and_then(|at| shown.pixels.get(at))
                .is_some_and(|pixel| pixel & 0xff < 0x80)
        };
        let printed_there =
            |x: i32, y: i32| seen(x as u32, y as u32).is_some_and(|l| l < 0x80);
        let near = |on: &dyn Fn(i32, i32) -> bool, (x, y): (i32, i32)| {
            (y - 1..=y + 1).any(|y| (x - 1..=x + 1).any(|x| on(x, y)))
        };
        let dark: Vec<(i32, i32)> = (1..PANEL.1 - 1)
            .flat_map(|y| (1..PANEL.0 - 2).map(move |x| (x, y)))
            .filter(|(x, y)| drawn_there(*x, *y) || printed_there(*x, *y))
            .collect();
        assert!(dark.len() > 20_000, "{}", dark.len());
        let alone = dark.iter().find(|at| {
            !near(&drawn_there, **at) || !near(&printed_there, **at)
        });
        assert_eq!(alone, None, "on both or on none");
        let text = said(&bare, 0).replace('\n', " ");
        assert!(
            text.contains("Rivers end in the sea. All"),
            "{text}"
        );
        let titles: Vec<String> = bare
            .outline()
            .into_iter()
            .map(|entry| entry.title)
            .collect();
        assert_eq!(titles, ["One", "Two"]);
        let [lead] = &bare.leads()[0][..] else {
            panic!("one link");
        };
        assert!(matches!(lead.goal, Goal::Page(1, _)), "{lead:?}");
        let mark = marked(1, ("end", 11), None);
        let span = match &mark.body {
            Body::Highlight(highlight) => highlight.span.clone(),
            _ => unreachable!(),
        };
        doc.apply(&Edit::insert(GlyphID::ROOT, 0, mark))
            .unwrap();
        let lit = level(&drawn(doc, files));
        let (_, line) = edition.spots(&span)[0];
        let px = |v: Sp| (v.0 as f32 / BP as f32 / PIXEL) as u32;
        let (x, y) = (
            px(line.min.x) + 1,
            px(line.min.y + line.max.y) / 2,
        );
        assert_eq!(seen(x, px(line.min.y) + 4), Some(255));
        assert!(lit(x, y).unwrap() < 250, "darkened");
        assert_eq!(lit(x + 200, px(line.min.y) + 4), Some(255));
    }

    #[test]
    fn a_quotation_is_drawn_with_its_words_there_to_find_and_not_to_see() {
        let words = "Rivers end where the lakes begin, and lakes in the sea";
        let quoted = pasted(10, marked(12, (words, 3), None));
        let doc = Tree {
            kids: vec![line(1, [point(40, 300), point(300, 300)]), quoted],
            ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
        };
        let doc = Doc::from(doc, 13).unwrap();
        let book = drawn(doc, BTreeMap::new());
        let found: Vec<String> = said(&book, 0)
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        assert_eq!(found.join(" "), words);
        let area = Rect {
            min: point(0, 0),
            max: point(200, 200),
        };
        let shown = book.picture(0, area, 1.0).unwrap();
        let seen = shown
            .pixels()
            .iter()
            .any(|pixel| pixel.red() < 250);
        assert!(!seen);
    }

    #[test]
    fn a_note_in_words_is_a_picture_of_each_page_written_on() {
        let doc = Tree {
            kids: vec![line(1, [point(40, 80), point(300, 80)])],
            ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
        };
        let doc = Doc::from(doc, 2).unwrap();
        let (text, named) = worded(doc, BTreeMap::new());
        assert_eq!(text, "# On Rivers\n\n![Page 1](Page%201.png)\n");
        assert_eq!(named.len(), 1);
    }

    #[test]
    fn a_long_notebook_is_soon_put_in_words() {
        let kids = (0..40)
            .flat_map(|page| (0..300).map(move |n| (page, n)))
            .map(|(page, n)| {
                let x = 30 + n % 30 * 15;
                let y = page * 673 + 40 + n / 30 * 60;
                let id = (page * 300 + n + 1) as u64;
                line(id, [point(x, y), point(x + 9, y + 12)])
            })
            .collect();
        let doc = Tree {
            kids,
            ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
        };
        let order = Order {
            card: Meta::new("On Rivers".into(), Stamp::default()).card(),
            doc: Doc::from(doc, 1 << 40).unwrap(),
            beside: Some(BTreeMap::new()),
            id: DocID::new([7; 16]),
            titles: BTreeMap::new(),
            files: BTreeMap::new(),
            values: Vec::new(),
            size: Size::Medium,
        };
        let since = Instant::now();
        assert_eq!(order.made().unwrap().count, 40);
        assert!(since.elapsed() < Duration::from_secs(10));
    }

    /// A session with a question, and `reply` to it.
    fn answered(reply: Reply) -> Doc {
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
        let answer = Answer {
            label: "balanced \u{b7} medium".into(),
            context: Hash::of(b"context"),
            applets: Vec::new(),
            reply,
        };
        let edit = session::answer(&doc, &ticket, answer).unwrap();
        doc.apply(&edit).unwrap();
        doc
    }

    #[test]
    fn a_session_in_words_is_its_answers_and_pictures_of_the_rest() {
        let svg = b"<svg viewBox=\"0 0 9 9\"/>".to_vec();
        let object = Hash::of(&svg);
        let figure = Figure {
            height: Sp(90 * BP),
            width: Sp(90 * BP),
            object,
        };
        let code = Block::Code {
            text: "low = 0\n".into(),
            lang: "python".into(),
        };
        let source = "# Two\n\n```svg\n<svg/>\n```\n\nIts $a_1$ *ends*. [It](stepanova:04040404040404040404040404040404)\n\n\
                      ```python\nlow = 0\n```\n\n## Why";
        let doc = answered(Reply {
            blocks: vec![Block::Image(figure), code],
            source: source.into(),
        });
        let (text, named) = worded(doc, [(object, svg.clone())].into());
        let whole = "# On Rivers\n\n\
                     ## Question 1\n\n\
                     ![Question 1](Question%201.png)\n\n\
                     ## Answer 1\n\n\
                     ### Two\n\n\
                     ![Drawing 1](Drawing%201.svg)\n\n\
                     Its $a_1$ *ends*. [It](../On%20%28Lakes%29/On.md)\n\n\
                     ```python\nlow = 0\n```\n\n\
                     #### Why\n\n\
                     *balanced \u{b7} medium*\n";
        assert_eq!(text, whole);
        let names = named
            .iter()
            .map(|(name, _)| &**name);
        assert!(names.eq(["Question 1.png", "Drawing 1.svg"]));
        assert_eq!(named[1].1, svg);
    }

    #[test]
    fn an_answer_is_drawn_as_words_that_can_be_read() {
        let words = "The office of the finest river is to end.";
        let doc = answered(Reply {
            blocks: vec![Block::Para(vec![Inline::Text(words.into())])],
            source: words.into(),
        });
        let book = drawn(doc, BTreeMap::new());
        let said = said(&book, 0);
        assert!(said.contains(words), "{said}");
        assert!(said.contains("balanced \u{b7} medium"), "{said}");
    }
}
