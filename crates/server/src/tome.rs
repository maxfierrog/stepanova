//! # Tome Module
//!
//! A book of the library as the agent reads it, part by part: a PDF by its
//! pages, and an EPUB, whose pages are only how a device sets it, by
//! sections: each a chapter, or as much of a long one as is read at once,
//! ending where a paragraph does. A page is looked at as it is, and a
//! section by the images in it, each read from the file as it is drawn. A
//! panic while an EPUB is read is caught: the file reads as unreadable.

use std::collections::BTreeMap;
use std::ops::Range;
use std::panic::catch_unwind;
use std::sync::Arc;

use stepanova_core::epub::BOOK;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::hash::Hash;
use stepanova_core::path::Span;
use stepanova_epub::book::Epub;
use stepanova_epub::plate;
use stepanova_epub::text;
use stepanova_epub::text::Kind;
use stepanova_epub::text::Para;
use stepanova_epub::text::READER;
use stepanova_epub::text::Text;

use crate::book::Book;
use crate::ink::Mark;
use crate::ink::Painter;

/* CONSTANTS */

/// The most bytes of text a section holds, but for one of a single longer
/// paragraph: fewer than are given at once.
const LONG: usize = 30_000;
/// The most images of a section there are to see.
const PLATES: usize = 24;
/// The room between them, in sp.
const GAP: i64 = 24 << 16;

/* ENUMERATIONS */

/// A book, open.
pub(crate) enum Tome {
    /// An EPUB.
    Epub(Prose),
    /// A PDF.
    Pdf(Box<Book>),
}

/* API STRUCTURES */

/// The EPUB in `bytes`, stored as `media`: its text, in sections, and every
/// character of it.
pub(crate) struct Prose {
    sections: Vec<Section>,
    plain: Vec<char>,
    bytes: Vec<u8>,
    media: Hash,
}

/* STRUCTURES */

/// A part of an EPUB: its characters, its text, the heading it comes under,
/// with whether that starts it, its paragraphs: the characters before the
/// end of each, and the byte of its text each starts at; and the images in
/// it, by their paths in the file.
#[derive(Default)]
struct Section {
    heading: Option<(String, bool)>,
    paras: Vec<(u32, usize)>,
    plates: Vec<String>,
    chars: Range<u32>,
    text: String,
}

/* IMPLEMENTATIONS */

impl Tome {
    /// The PDF or the EPUB in `bytes`, stored as `media`, unless it is
    /// neither, or cannot be read, or has nothing in it.
    pub(crate) fn open(bytes: Vec<u8>, media: Hash) -> Option<Self> {
        let bytes = match Prose::open(bytes, media) {
            Ok(prose) => return Some(Tome::Epub(prose)),
            Err(bytes) => bytes,
        };
        let book = Book::open(bytes, media)?;
        Some(Tome::Pdf(Box::new(book)))
    }

    /// The hash its file is stored under.
    pub(crate) fn media(&self) -> Hash {
        match self {
            Tome::Epub(prose) => prose.media,
            Tome::Pdf(book) => book.media(),
        }
    }

    /// What it is called, and what its parts are.
    pub(crate) fn kind(&self) -> (&'static str, &'static str) {
        match self {
            Tome::Epub(_) => ("EPUB", "section"),
            Tome::Pdf(_) => ("PDF", "page"),
        }
    }

    /// How many parts it has.
    pub(crate) fn len(&self) -> usize {
        match self {
            Tome::Epub(prose) => prose.sections.len(),
            Tome::Pdf(book) => book.len(),
        }
    }

    /// The text of part `n`, from 0, blank if there is none.
    pub(crate) fn text(&self, n: usize) -> Arc<str> {
        match self {
            Tome::Pdf(book) => book.text(n),
            Tome::Epub(prose) => prose
                .sections
                .get(n)
                .map(|section| section.text.as_str())
                .unwrap_or_default()
                .into(),
        }
    }

    /// What there is to see in part `n`, from 0, in its space: a PDF's page,
    /// or the images in a section, one under another, a pixel to the point.
    pub(crate) fn marks(self: &Arc<Self>, n: usize) -> Vec<Mark> {
        let prose = match &**self {
            Tome::Pdf(book) => {
                let tome = Arc::clone(self);
                let paint: Painter = Box::new(move |area, scale| {
                    let Tome::Pdf(book) = &*tome else {
                        return None;
                    };
                    Some((book.picture(n, area, scale)?, area))
                });
                let page = book.area(n);
                return page
                    .map(|area| Mark::Page(paint, area))
                    .into_iter()
                    .collect();
            },
            Tome::Epub(prose) => prose,
        };
        let plates = prose
            .sections
            .get(n)
            .map(|section| section.plates.as_slice())
            .unwrap_or_default();
        let sized = plates.iter().filter_map(|path| {
            let size = plate::size(&prose.file(path)?)?;
            Some((path.clone(), size))
        });
        sized
            .take(PLATES)
            .scan(0, |top, (path, (wide, high))| {
                let px = |side: u32| i64::from(side) << 16;
                let area = Rect {
                    max: Point::new(Sp(px(wide)), Sp(*top + px(high))),
                    min: Point::new(Sp(0), Sp(*top)),
                };
                *top += px(high) + GAP;
                let tome = Arc::clone(self);
                let paint: Painter = Box::new(move |_, _| {
                    let Tome::Epub(prose) = &*tome else {
                        return None;
                    };
                    Some((plate::decode(&prose.file(&path)?)?, area))
                });
                Some(Mark::Page(paint, area))
            })
            .collect()
    }

    /// Which part, from 0, `span` starts in, and the byte of its text the
    /// paragraph does, if it is of the characters of an EPUB: where they say
    /// what it quotes, or else, if it counts them as this build does, where
    /// they are by its count.
    pub(crate) fn holds(&self, span: &Span) -> Option<(usize, usize)> {
        let by = &span.extractor;
        let prose = match self {
            Tome::Epub(prose) if by.engine == BOOK => prose,
            Tome::Epub(_) | Tome::Pdf(_) => return None,
        };
        let from = text::find(&prose.plain, span.from, &span.quote.exact)
            .or((by.version == READER).then_some(span.from))?;
        prose
            .sections
            .iter()
            .enumerate()
            .find_map(|(n, section)| {
                let mut paras = section.paras.iter();
                let (_, at) = paras.find(|(end, _)| from < *end)?;
                Some((n, *at))
            })
    }

    /// The headings of an EPUB, with the part, from 0, each starts.
    pub(crate) fn contents(&self) -> Vec<(usize, &str)> {
        let sections = match self {
            Tome::Epub(prose) => prose.sections.as_slice(),
            Tome::Pdf(_) => &[],
        };
        let headed = sections
            .iter()
            .enumerate()
            .filter_map(|(n, section)| Some((n, section.heading.as_ref()?)));
        headed
            .filter(|(_, (_, starts))| *starts)
            .map(|(n, (heading, _))| (n, heading.as_str()))
            .collect()
    }
}

/* Utilities for Prose */

impl Prose {
    /// The EPUB in `bytes`, stored as `media`, or the bytes back, if it
    /// cannot be read or has no text.
    fn open(bytes: Vec<u8>, media: Hash) -> Result<Self, Vec<u8>> {
        let read = || Some(Epub::open(&bytes).ok()?.text());
        let text = catch_unwind(read).ok().flatten();
        let text = text.unwrap_or_default();
        let sections = sections(&text);
        let plain = text.plain;
        match sections.is_empty() {
            true => Err(bytes),
            false => Ok(Self {
                sections,
                plain,
                bytes,
                media,
            }),
        }
    }

    /// The file at `path` in it, if it can be read.
    fn file(&self, path: &str) -> Option<Vec<u8>> {
        let read = || {
            Epub::open(&self.bytes)
                .ok()?
                .file(path)
        };
        catch_unwind(read).ok()?
    }
}

/// `text` in sections.
fn sections(text: &Text) -> Vec<Section> {
    let heads: BTreeMap<usize, &str> = text
        .heads
        .iter()
        .rev()
        .filter_map(|head| Some((text.para(head.at?), head.title.trim())))
        .collect();
    let mut sections: Vec<Section> = Vec::new();
    text.paras
        .iter()
        .enumerate()
        .for_each(|(n, para)| {
            let head = heads.get(&n);
            let said = said(text, para);
            let full = sections
                .last()
                .is_none_or(|last| last.text.len() + said.len() > LONG);
            if head.is_some() || full {
                let under = sections
                    .last()
                    .and_then(|last| last.heading.clone())
                    .map(|(heading, _)| (heading, false));
                sections.push(Section {
                    heading: head
                        .map(|head| ((*head).to_owned(), true))
                        .or(under),
                    chars: para.chars.clone(),
                    ..Section::default()
                });
            }
            if let Some(last) = sections.last_mut() {
                last.chars.end = para.chars.end + 1;
                last.paras
                    .push((last.chars.end, last.text.len()));
                last.text.push_str(&said);
                last.plates
                    .extend(match &para.kind {
                        Kind::Image(path, _) => Some(path.clone()),
                        Kind::Rule | Kind::Text => None,
                    });
            }
        });
    sections
}

/// What `para` of `text` says, on lines of its own.
fn said(text: &Text, para: &Para) -> String {
    let words: String = text
        .slice(para.chars.clone())
        .iter()
        .collect();
    match (&para.kind, &para.marker) {
        (Kind::Image(_, alt), _) if alt.is_empty() => "(A picture.)\n".into(),
        (Kind::Image(_, alt), _) => format!("(A picture: {alt}.)\n"),
        (Kind::Text, Some(marker)) => format!("{marker} {words}\n"),
        (Kind::Text, None) => format!("{words}\n"),
        (Kind::Rule, _) => "---\n".into(),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_epub::pack;

    use crate::book::test::printed;

    fn tome(pages: &[&str]) -> Option<Tome> {
        let bytes = pack::book(("On Rivers", "Ann"), pages, &[]);
        let media = Hash::of(&bytes);
        Tome::open(bytes, media)
    }

    #[test]
    fn an_epub_is_read_by_chapter_and_a_long_one_in_parts() {
        let line = "Every river ends in the sea. ".repeat(50);
        let long = format!("<p>{line}</p>").repeat(40);
        let tome = tome(&[
            "<p>For Ann.</p>",
            "<h1>Springs</h1><p>They rise.</p><ol><li>One</li></ol>",
            &format!("<h1>Mouths</h1>{long}<p>The end.</p>"),
        ])
        .unwrap();
        assert_eq!(tome.kind(), ("EPUB", "section"));
        assert_eq!(&*tome.text(0), "For Ann.\n");
        assert_eq!(&*tome.text(1), "Springs\nThey rise.\n1. One\n");
        assert_eq!(tome.contents(), [(1, "Springs"), (2, "Mouths")]);
        assert_eq!(tome.len(), 4, "the last chapter in two");
        assert!((0..4).all(|n| tome.text(n).len() <= LONG));
        assert!(
            tome.text(3)
                .ends_with("The end.\n")
        );
        assert_eq!(&*tome.text(4), "", "no such section");
        assert!(Arc::new(tome).marks(1).is_empty(), "no images");
    }

    #[test]
    fn a_passage_is_found_in_its_section() {
        let tome = tome(&["<h1>One</h1><p>a</p>", "<h1>Two</h1>"]).unwrap();
        let holds = |from, engine| {
            let mut span = Span {
                extractor: Default::default(),
                quote: Default::default(),
                quads: Vec::new(),
                to: from + 1,
                from,
            };
            span.extractor.version = READER;
            span.extractor.engine = engine;
            tome.holds(&span)
        };
        assert_eq!(
            holds(4, BOOK),
            Some((0, 4)),
            "One, a line's end, a"
        );
        assert_eq!(holds(6, BOOK), Some((1, 0)));
        assert_eq!(holds(600, BOOK), None);
        assert_eq!(holds(4, 0), None, "counted otherwise");
    }

    #[test]
    fn a_passage_another_build_counted_is_found_by_what_it_quotes() {
        let pages = [
            "<h1>One</h1><p>a long one</p>",
            "<h1>Two</h1><p>The end.</p>",
        ];
        let tome = tome(&pages).unwrap();
        let mut span = Span {
            extractor: Default::default(),
            quote: Default::default(),
            quads: Vec::new(),
            from: 5,
            to: 13,
        };
        span.extractor.engine = BOOK;
        span.extractor.version = READER - 1;
        assert_eq!(tome.holds(&span), None, "it quotes nothing");
        span.quote.exact = "The end.".into();
        assert_eq!(tome.holds(&span).unwrap().0, 1);
        span.quote.exact = "Not in it.".into();
        assert_eq!(tome.holds(&span), None);
        span.extractor.version = READER;
        assert_eq!(tome.holds(&span).unwrap().0, 0, "by its count");
    }

    #[test]
    fn a_pdf_is_read_by_page_and_nothing_else_is() {
        let bytes = printed(&["One.", "Two."]);
        let tome = Arc::new(Tome::open(bytes, Hash::of(b"")).unwrap());
        assert_eq!((tome.kind(), tome.len()), (("PDF", "page"), 2));
        assert_eq!(&*tome.text(1), "Two.");
        assert_eq!(
            (tome.contents().len(), tome.marks(0).len()),
            (0, 1)
        );
        assert!(tome.marks(2).is_empty(), "no such page");
        assert!(Tome::open(b"a page".to_vec(), Hash::of(b"")).is_none());
    }
}
