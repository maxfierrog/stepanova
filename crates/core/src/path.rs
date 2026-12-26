//! # Path Module
//!
//! Places within documents. A [`Path`] names a glyph by the chain of glyphs
//! from its document's root down to it, and what of the glyph is meant: all
//! of it, or what a shape drawn over it holds. Spans of a page's text, as
//! highlights hold them, say which characters, where they sit on their
//! pages, and the words themselves with a little context on either side,
//! so a highlight still reads right if the text under it can no longer be
//! extracted the same way. The stored quads and quote are authoritative for
//! display. A book that is set anew for every screen has no quads: there a
//! span is its characters, and its quote says which they were.

use std::cmp::Reverse;
use std::ops::Range;

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::codec::bytes;
use crate::codec::record;
use crate::codec::tagged;
use crate::codec::whole;
use crate::geom::Rect;
use crate::geom::Shape;
use crate::glyph::GlyphID;
use crate::hash::DocID;

/* CONSTANTS */

/// The kind a passage is written as.
const PASSAGE: u64 = 3;
/// How many characters a span quotes on either side of its own.
const CONTEXT: u32 = 32;

/* ENUMERATIONS */

/// What of a glyph a path means.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Selector {
    /// What this shape, in the glyph's own space, holds of it.
    Shape(Shape),
    /// This run of its text, of which only the characters and the words are
    /// said, not where they sit.
    Passage(Span),
    /// All of it.
    Whole,
    /// A selector of a kind a newer build writes, in the frame kept for
    /// kinds added after the format froze: its kind and what it holds,
    /// kept as they came; taken to mean all of the glyph.
    Unknown {
        /// What it holds, as the build that knows its kind writes it.
        bytes: Vec<u8>,
        /// Its kind, as that build numbers it.
        kind: u64,
    },
}

/* API STRUCTURES */

/// Where something is: in document `doc`, the glyph at the end of `chain`,
/// the ids from the root's kid down to it, and what of it `sel` says.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Path {
    /// The glyphs from the root's kid down to the one meant; empty for the
    /// root itself.
    pub chain: Vec<GlyphID>,
    /// What of the glyph is meant.
    pub sel: Selector,
    /// The document.
    pub doc: DocID,
}

/// A run of text: characters `from` up to `to` of what `extractor` read.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    /// Where it sits: on each page (from 0), one box per line.
    pub quads: Vec<(u32, Rect)>,
    /// What read the text.
    pub extractor: Extractor,
    /// The text, and the text around it.
    pub quote: Quote,
    /// Its first character.
    pub from: u32,
    /// Just past its last character.
    pub to: u32,
}

/// A span's words, with a little of the text before and after them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Quote {
    /// The text just before it.
    pub before: String,
    /// The text just after it.
    pub after: String,
    /// The text itself.
    pub exact: String,
}

/// What read a document's text: the engine, and its version, since another
/// version may number the characters differently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Extractor {
    /// Which version of it.
    pub version: u32,
    /// Which engine.
    pub engine: u8,
}

/// An entry of a book's contents, or of any list of places in one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Heading {
    /// The place it leads to, if that is there: a character of an EPUB, or
    /// a page of a PDF.
    pub at: Option<u32>,
    /// What it says.
    pub title: String,
    /// How deep it is, from 0.
    pub depth: u8,
}

/* IMPLEMENTATIONS */

/// Which of `entries` place `at` comes under, if any: the last that leads
/// there or to a place before.
pub fn under(entries: &[Heading], at: u32) -> Option<usize> {
    latest(
        entries
            .iter()
            .map(|entry| entry.at),
        at,
    )
}

/// Which of `starts` is the last at `at` or before it, if any is; of those
/// at one place, the last listed.
pub fn latest<T, I>(starts: I, at: T) -> Option<usize>
where
    I: IntoIterator<Item = Option<T>>,
    T: Ord,
{
    starts
        .into_iter()
        .enumerate()
        .filter_map(|(n, start)| Some((start?, n)))
        .filter(|(start, _)| *start <= at)
        .max()
        .map(|(_, n)| n)
}

impl Path {
    /// What `sel` takes of glyph `kid`, the root of `doc` or a kid of it.
    pub fn new((doc, kid): (DocID, GlyphID), sel: Selector) -> Path {
        let chain = Some(kid)
            .filter(|kid| *kid != GlyphID::ROOT)
            .into_iter()
            .collect();
        Path { chain, sel, doc }
    }

    /// The glyph it means something of.
    pub fn leaf(&self) -> GlyphID {
        self.chain
            .last()
            .copied()
            .unwrap_or(GlyphID::ROOT)
    }
}

impl From<DocID> for Path {
    fn from(doc: DocID) -> Self {
        Self::new((doc, GlyphID::ROOT), Selector::Whole)
    }
}

impl Span {
    /// The characters `chars` of `text`, as `extractor` read it, with their
    /// words and a few of those around them, all on one line; not where they
    /// sit, which only the reader of a page knows.
    pub fn of(text: &[char], chars: Range<u32>, extractor: Extractor) -> Span {
        let (from, to) = (chars.start, chars.end);
        let said = |from: u32, to: u32| -> String {
            let to = (to as usize).min(text.len());
            text[(from as usize).min(to)..to]
                .iter()
                .map(|c| if matches!(c, '\n' | '\t') { ' ' } else { *c })
                .collect()
        };
        Span {
            quote: Quote {
                before: said(from.saturating_sub(CONTEXT), from),
                after: said(to, to.saturating_add(CONTEXT)),
                exact: said(from, to),
            },
            quads: Vec::new(),
            extractor,
            from,
            to,
        }
    }
}

/// Where in `plain`, a book's characters, `quote` stands: at `from`, amid what
/// was around it; or else, as when another reader numbered the characters, or
/// read less of the book, of the places that say it the one with the most of
/// that around it, and of those the nearest; if it says something, and stands
/// anywhere.
pub fn find(plain: &[char], from: u32, quote: &Quote) -> Option<u32> {
    let blank = |c: char| if c.is_whitespace() { ' ' } else { c };
    let sought: Vec<char> = quote
        .exact
        .chars()
        .map(blank)
        .collect();
    if sought.is_empty() {
        return None;
    }
    let says = |held: &[char]| {
        held.len() >= sought.len()
            && held
                .iter()
                .zip(&sought)
                .all(|(held, sought)| blank(*held) == *sought)
    };
    let same = |(held, was): &(&char, char)| blank(**held) == blank(*was);
    let around = |at: usize| {
        let (before, after) = (&plain[..at], &plain[at + sought.len()..]);
        let before = before
            .iter()
            .rev()
            .zip(quote.before.chars().rev());
        let after = after
            .iter()
            .zip(quote.after.chars());
        before.take_while(same).count() + after.take_while(same).count()
    };
    let here = from as usize;
    let whole = quote.before.chars().count() + quote.after.chars().count();
    if plain.get(here..).is_some_and(says) && around(here) == whole {
        return Some(from);
    }
    plain
        .windows(sought.len())
        .enumerate()
        .filter(|(_, held)| says(held))
        .map(|(at, _)| {
            (
                Reverse(around(at)),
                (at as u32).abs_diff(from),
                at,
            )
        })
        .min()
        .map(|(_, _, at)| at as u32)
}

record!(Path { doc, chain, sel } ext);

tagged!(Selector {
    0 => Whole,
    1 => Shape(shape),
    2 => Unknown { kind, bytes },
} (framed, known) { Passage });

impl Selector {
    /// It in the frame of kinds added after the format froze, if it is one
    /// of them.
    fn framed(&self) -> Selector {
        match self {
            Selector::Passage(span) => Selector::Unknown {
                bytes: bytes(span),
                kind: PASSAGE,
            },
            sel => sel.clone(),
        }
    }

    /// `sel`, out of its frame if this build knows the kind framed.
    fn known(sel: Selector) -> Result<Selector> {
        match sel {
            Selector::Unknown {
                kind: PASSAGE,
                bytes,
            } => {
                let span: Span = whole(&bytes)?;
                match span.quads.is_empty() {
                    true => Ok(Selector::Passage(span)),
                    false => Err(Error::Range),
                }
            },
            sel => Ok(sel),
        }
    }
}

impl Encode for Span {
    fn encode(&self, w: &mut Writer) {
        w.put(&(self.from, self.to));
        w.put(&self.quads);
        w.put(&self.quote);
        w.uint(u64::from(self.extractor.engine));
        w.put(&self.extractor.version);
    }
}

impl Decode for Span {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let (from, to): (u32, u32) = r.get()?;
        if from > to {
            return Err(Error::Range);
        }
        let quads = r.get()?;
        let quote = r.get()?;
        let engine = r.small()?;
        let version = r.get()?;
        Ok(Span {
            extractor: Extractor { version, engine },
            quads,
            quote,
            from,
            to,
        })
    }
}

record!(Quote {
    before,
    exact,
    after
});

#[cfg(test)]
mod test {
    use super::*;

    use crate::geom::Point;
    use crate::geom::Sp;

    #[test]
    fn a_place_is_under_the_last_entry_before_it_however_they_are_listed() {
        let starts = [Some(0), Some(100), Some(5_000), None, Some(20)];
        let found = [0, 50, 100, 6_000].map(|at| latest(starts, at));
        assert_eq!(found, [Some(0), Some(4), Some(1), Some(2)]);
        assert_eq!(latest([Some(7), Some(7)], 7), Some(1), "the last");
    }

    #[test]
    fn a_quote_is_found_where_it_is_counted_or_else_the_nearest() {
        let plain: Vec<char> = "one two\none two"
            .chars()
            .collect();
        let bare = |from: u32, exact: &str| {
            let quote = Quote {
                exact: exact.into(),
                ..Quote::default()
            };
            find(&plain, from, &quote)
        };
        assert_eq!(bare(8, "one"), Some(8));
        assert_eq!(bare(9, "one two"), Some(8));
        assert_eq!(bare(1, "one"), Some(0));
        assert_eq!(bare(90, "two one"), Some(4), "over a line");
        assert_eq!(bare(0, "three"), None);
        assert_eq!(bare(3, ""), None, "it quotes nothing");
    }

    #[test]
    fn a_word_said_often_is_found_by_what_is_around_it() {
        let read = |text: &str| text.chars().collect::<Vec<char>>();
        let was = read("A = 1, A = 2, A = 3");
        let now = read("In all: A = 1, A = 2, A = 3");
        let extractor = Extractor::default();
        let place = |chars| {
            let span = Span::of(&was, chars, extractor);
            find(&now, span.from, &span.quote)
        };
        let places = [0..1, 7..8, 14..15].map(place);
        assert_eq!(places, [Some(8), Some(15), Some(22)]);
    }

    #[test]
    fn spans_round_trip_and_refuse_reversed_ranges() {
        let corner = |x, y| Point::new(Sp(x), Sp(y));
        let quad = Rect {
            min: corner(-5, 10),
            max: corner(400, 30),
        };
        let span = Span {
            quads: vec![(0, quad), (3, quad)],
            extractor: Extractor {
                version: 10,
                engine: 1,
            },
            quote: Quote {
                before: "the ".into(),
                after: " of".into(),
                exact: "measure".into(),
            },
            from: 4,
            to: 11,
        };
        let mut w = Writer::new();
        w.put(&span);
        let bytes = w.finish();
        assert_eq!(
            Reader::new(&bytes).get::<Span>(),
            Ok(span.clone())
        );
        let reversed = Span { from: 12, ..span };
        let mut w = Writer::new();
        w.put(&reversed);
        let bytes = w.finish();
        assert_eq!(
            Reader::new(&bytes).get::<Span>(),
            Err(Error::Range)
        );
    }
}
