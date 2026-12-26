//! # Tome Module
//!
//! A book of the library as the agent reads it, part by part: a PDF by its
//! pages, and an EPUB, whose pages are only how a device sets it, by
//! sections: each a chapter, or as much of a long one as is read at once,
//! ending where a paragraph does. A page is looked at as it is, and a
//! section by the images in it, each read from the file as it is drawn. A
//! panic while an EPUB is read is caught: the file reads as unreadable.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::ops::Range;
use std::panic::catch_unwind;
use std::sync::Arc;
use std::sync::Mutex;

use stepanova_core::epub::BOOK;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::hash::Hash;
use stepanova_core::path::Extractor;
use stepanova_core::path::Quote;
use stepanova_core::path::find;
use stepanova_epub::book::Epub;
use stepanova_epub::plate;
use stepanova_epub::text::Kind;
use stepanova_epub::text::Para;
use stepanova_epub::text::READER;
use stepanova_epub::text::Text;
use stepanova_pdf::book::Book;
use stepanova_pdf::book::Bytes;
use tiny_skia::Pixmap;

use crate::locked;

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
    /// A PDF, with the text of the pages read so far.
    Pdf(Box<Book>, Mutex<HashMap<usize, Option<Arc<str>>>>),
}

/* API STRUCTURES */

/// The EPUB in `bytes`: its text, in sections, and every character of it;
/// its title, and who wrote it, if it says.
pub(crate) struct Prose {
    says: [Option<String>; 2],
    sections: Vec<Section>,
    plain: Vec<char>,
    bytes: Vec<u8>,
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
    /// The PDF or the EPUB in `bytes`, unless it is neither, or cannot be
    /// read, or has nothing in it.
    pub(crate) fn open(bytes: Vec<u8>) -> Option<Self> {
        let bytes = match Prose::open(bytes) {
            Ok(prose) => return Some(Tome::Epub(prose)),
            Err(bytes) => bytes,
        };
        let media = Hash::of(&bytes);
        let book = Book::open(Bytes::new(bytes), media)?;
        Some(Tome::Pdf(Box::new(book), Mutex::default()))
    }

    /// What it is called, and what its parts are.
    pub(crate) fn kind(&self) -> (&'static str, &'static str) {
        match self {
            Tome::Epub(_) => ("EPUB", "section"),
            Tome::Pdf(..) => ("PDF", "page"),
        }
    }

    /// The title of an EPUB, and who wrote it, if it says.
    pub(crate) fn says(&self) -> [Option<&str>; 2] {
        match self {
            Tome::Epub(prose) => prose
                .says
                .each_ref()
                .map(Option::as_deref),
            Tome::Pdf(..) => [None, None],
        }
    }

    /// How many parts it has.
    pub(crate) fn len(&self) -> usize {
        match self {
            Tome::Epub(prose) => prose.sections.len(),
            Tome::Pdf(book, _) => book.count(),
        }
    }

    /// The text of part `n`, from 0, blank if there is none, unless it
    /// cannot be read.
    pub(crate) fn text(&self, n: usize) -> Option<Arc<str>> {
        match self {
            Tome::Pdf(book, texts) => locked(texts)
                .entry(n)
                .or_insert_with(|| {
                    let text: String = book.text(n)?.text.iter().collect();
                    Some(text.into())
                })
                .clone(),
            Tome::Epub(prose) => prose
                .sections
                .get(n)
                .map(|section| section.text.as_str())
                .or(Some(""))
                .map(Into::into),
        }
    }

    /// What there is to see in part `n`, from 0, and where in its space: a
    /// PDF's page, or the images in a section, by their paths in the file,
    /// one under another, a pixel to the point.
    pub(crate) fn marks(&self, n: usize) -> Vec<(Rect, Option<String>)> {
        let prose = match self {
            Tome::Pdf(book, _) => {
                let page = book
                    .area(n)
                    .map(|area| (area, None));
                return page.into_iter().collect();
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
                Some((area, Some(path)))
            })
            .collect()
    }

    /// The picture of `area` of part `n`, `scale` pixels to the point, or of
    /// all of the image at `plate` in it.
    pub(crate) fn picture(
        &self,
        (n, plate): (usize, Option<&str>),
        area: Rect,
        scale: f64,
    ) -> Option<Pixmap> {
        match self {
            Tome::Epub(prose) => plate::decode(&prose.file(plate?)?),
            Tome::Pdf(book, _) => book.picture(n, area, scale as f32),
        }
    }

    /// Which part, from 0, the characters of an EPUB from `from` on, as `by`
    /// counted them, start in, and the byte of its text the paragraph does:
    /// where they say `quote`, or else, if `by` counts as this build does,
    /// where they are by its count.
    pub(crate) fn holds(
        &self,
        by: Extractor,
        from: u32,
        quote: &Quote,
    ) -> Option<(usize, usize)> {
        let prose = match self {
            Tome::Epub(prose) if by.engine == BOOK => prose,
            Tome::Epub(_) | Tome::Pdf(..) => return None,
        };
        let from = find(&prose.plain, from, quote)
            .or((by.version == READER).then_some(from))?;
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
            Tome::Pdf(..) => &[],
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
    /// The EPUB in `bytes`, or the bytes back, if it cannot be read or has no
    /// text.
    fn open(bytes: Vec<u8>) -> Result<Self, Vec<u8>> {
        let read = || {
            let mut book = Epub::open(&bytes).ok()?;
            let says = [book.title(), book.author()];
            Some((
                says.map(|said| said.map(str::to_owned)),
                book.text(),
            ))
        };
        let read = catch_unwind(read).ok().flatten();
        let (says, text) = read.unwrap_or_default();
        let sections = sections(&text);
        let plain = text.plain;
        match sections.is_empty() {
            true => Err(bytes),
            false => Ok(Self {
                sections,
                plain,
                bytes,
                says,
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
    use stepanova_pdf::pack::printed;

    fn tome(pages: &[&str]) -> Option<Tome> {
        Tome::open(pack::book(("On Rivers", "Ann"), pages, &[]))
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
        assert_eq!(&*tome.text(0).unwrap(), "For Ann.\n");
        assert_eq!(
            &*tome.text(1).unwrap(),
            "Springs\nThey rise.\n1. One\n"
        );
        assert_eq!(tome.contents(), [(1, "Springs"), (2, "Mouths")]);
        assert_eq!(tome.len(), 4, "the last chapter in two");
        assert!((0..4).all(|n| tome.text(n).unwrap().len() <= LONG));
        assert!(
            tome.text(3)
                .unwrap()
                .ends_with("The end.\n")
        );
        assert_eq!(&*tome.text(4).unwrap(), "", "no such section");
        assert!(tome.marks(1).is_empty(), "no images");
    }

    #[test]
    fn a_passage_is_found_in_its_section() {
        let tome = tome(&["<h1>One</h1><p>a</p>", "<h1>Two</h1>"]).unwrap();
        let holds = |from, engine| {
            let version = READER;
            let quote = Quote::default();
            tome.holds(Extractor { version, engine }, from, &quote)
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
        let holds = |version, exact: &str| {
            let engine = BOOK;
            let quote = Quote {
                exact: exact.into(),
                ..Quote::default()
            };
            Some(
                tome.holds(Extractor { version, engine }, 5, &quote)?
                    .0,
            )
        };
        assert_eq!(holds(READER - 1, ""), None, "it quotes nothing");
        assert_eq!(holds(READER - 1, "The end."), Some(1));
        assert_eq!(holds(READER - 1, "Not in it."), None);
        assert_eq!(
            holds(READER, "Not in it."),
            Some(0),
            "by its count"
        );
    }

    #[test]
    fn a_pdf_is_read_by_page_and_nothing_else_is() {
        let bytes = printed(&["One.", "Two."]);
        let tome = Tome::open(bytes).unwrap();
        assert_eq!((tome.kind(), tome.len()), (("PDF", "page"), 2));
        assert_eq!(&*tome.text(1).unwrap(), "Two.");
        assert_eq!(
            (tome.contents().len(), tome.marks(0).len()),
            (0, 1)
        );
        assert!(tome.marks(2).is_empty(), "no such page");
        assert!(Tome::open(b"a page".to_vec()).is_none());
    }
}
