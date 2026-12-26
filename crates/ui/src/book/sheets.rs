//! # Sheets Module
//!
//! The pages of an EPUB as marks for a file: each as large as the screen it
//! is set for, as the panel shows it, with what is highlighted on it. A line
//! of text is kept together, its gaps as spaces, so that whoever reads the
//! file finds words and not letters.

use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Highlight;
use stepanova_core::path::Span;
use tiny_skia::Rect as Frame;
use tiny_skia::Transform;

use crate::book::edition::Edition;
use crate::book::edition::Galley;
use crate::book::edition::Held;
use crate::book::edition::Row;
use crate::book::edition::UNDER;
use crate::book::edition::Word;
use crate::leaf::Leaves;
use crate::print;
use crate::print::Ink;
use crate::print::Mark;
use crate::print::PIXEL;
use crate::print::Printed;
use crate::print::Space;
use crate::scene::Look;
use crate::text::Run;
use crate::token::TEXT_SECONDARY;

/* CONSTANTS */

/// How far apart the pages are laid, to their height.
const APART: i64 = 2;
/// How thick a line across a page is, in pixels.
const RULE: f32 = 2.0;
/// How far above its baseline and below it text may reach, in ems.
const REACH: (f32, f32) = (1.2, 0.5);
/// A hyphen that is there only because a line ends.
const SOFT: &str = "\u{ad}";

/* STRUCTURES */

/// A part of a line set alike: from where across, how far above the line's
/// baseline, how large, how far it leans, and what it says.
struct Set {
    runs: Vec<Run>,
    lean: f32,
    rise: f32,
    size: f32,
    x: f32,
}

/* IMPLEMENTATIONS */

impl Leaves {
    /// What `doc`, an EPUB, shows, set as `edition` has it: a leaf for each
    /// page.
    pub fn set(doc: &Doc, edition: &Edition) -> Self {
        let sizes = edition.sizes();
        let galley = edition.galley();
        let pages: Vec<Space> = sizes
            .iter()
            .zip(0..)
            .map(|((_, tall), n)| {
                Space::of(Point::new(Sp(0), Sp(n * APART * tall.0)))
            })
            .collect();
        let text = pages
            .iter()
            .enumerate()
            .flat_map(|(n, page)| galley.marks(n, page));
        let lit = doc
            .kids(GlyphID::ROOT)
            .iter()
            .filter_map(|id| match doc.body(*id)? {
                Body::Highlight(highlight) => Some((*id, highlight)),
                _ => None,
            })
            .flat_map(|(id, highlight)| {
                let lines = edition
                    .spots(&highlight.span)
                    .into_iter();
                lines.map(move |(n, line)| (id, highlight, n, line))
            })
            .filter_map(|(id, highlight, n, line)| {
                Some((id, lit(highlight, line, pages.get(n)?)))
            })
            .flat_map(|(id, bands)| {
                bands
                    .into_iter()
                    .map(move |b| (id, b))
            });
        Self {
            marks: text
                .map(|mark| (GlyphID::ROOT, mark))
                .chain(lit)
                .collect(),
            leaves: pages
                .iter()
                .zip(&sizes)
                .map(|(page, (wide, tall))| {
                    page.rect(Rect {
                        max: Point::new(*wide, *tall),
                        min: Point::default(),
                    })
                })
                .collect(),
            bubbles: Vec::new(),
        }
    }
}

/* Utilities for Leaves */

/// The marks of `highlight` on `line`, of the page whose space is `page`.
fn lit(highlight: &Highlight, line: Rect, page: &Space) -> Vec<Printed> {
    let band = Highlight {
        span: Span {
            quads: vec![(0, line)],
            ..highlight.span.clone()
        },
        ..highlight.clone()
    };
    print::bands(&band, page)
}

impl Galley<'_> {
    /// What the book shows on page `n`, whose space is `page`.
    fn marks(&self, n: usize, page: &Space) -> Vec<Printed> {
        let at = page
            .points()
            .pre_scale(PIXEL, PIXEL);
        let edition = self.edition();
        let rows = edition
            .rows(n)
            .iter()
            .flat_map(|row| self.printed(row, at));
        let ways = edition
            .leads(n)
            .iter()
            .flat_map(|(area, _)| {
                let line = Look::fill(TEXT_SECONDARY, 0.0);
                let way = page.rect(*area);
                let under = (way.left, way.foot, way.size().0, UNDER * PIXEL);
                print::look(&line, under, Transform::identity())
            });
        rows.chain(ways).collect()
    }

    /// The marks of `row` of a page that `at` takes to the document.
    fn printed(&self, row: &Row, at: Transform) -> Vec<Printed> {
        let (x, y, wide, tall) = row.area;
        match &row.held {
            Held::Words(words, marker) => {
                let marker = marker.iter().map(|(said, word)| {
                    let chars: Vec<char> = said.chars().collect();
                    self.set(&chars, word, None)
                });
                let nexts = words.iter().skip(1).map(Some);
                let text = self.edition().tome().text();
                let words = words
                    .iter()
                    .zip(nexts.chain([None]))
                    .map(|(word, next)| {
                        let chars = text.slice(word.chars.clone());
                        self.set(chars, word, next)
                    });
                let set: Vec<Set> = marker
                    .chain(words)
                    .flatten()
                    .collect();
                set.chunk_by(Set::joins)
                    .filter_map(|part| part[0].printed(part, row.base, at))
                    .collect()
            },
            Held::Plate(path) => {
                let area = Frame::from_xywh(x, y, wide, tall);
                let mark = Mark::Part(path.clone());
                area.and_then(|area| Printed::new(mark, area, at))
                    .into_iter()
                    .collect()
            },
            Held::Rule => {
                let line = Look::fill(0, 0.0);
                print::look(&line, (x, row.base, wide, RULE), at)
            },
        }
    }

    /// `word`, which says `chars`, as it is set, and the space after it, if
    /// there is one before `next`: as wide as the gap to that is.
    fn set(
        &self,
        chars: &[char],
        word: &Word,
        next: Option<&Word>,
    ) -> Option<Set> {
        let gap = next.filter(|next| next.chars.start > word.chars.end);
        let space = gap.is_some().then_some(' ');
        let (look, lean, mut line) = self.line(word, chars, space)?;
        let last = line.runs.last_mut()?;
        if let Some((next, cast)) = gap.zip(last.glyphs.last_mut()) {
            cast.advance += next.x - word.x - line.width;
        }
        if word.hyphen && gap.is_none() {
            let said = last.text.strip_suffix('-')?;
            last.text = format!("{said}{SOFT}").into();
        }
        Some(Set {
            runs: line.runs,
            size: look.size,
            rise: look.rise,
            x: word.x,
            lean,
        })
    }
}

impl Set {
    /// Whether `next`, after it on its line, goes on where it ends, on the
    /// same baseline, leaning alike.
    fn joins(&self, next: &Self) -> bool {
        let far = next.x - self.x - self.wide();
        far.abs() < 1.0 && self.lean == next.lean && self.rise == next.rise
    }

    /// How far across it goes.
    fn wide(&self) -> f32 {
        self.runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|cast| cast.advance)
            .sum()
    }

    /// The mark of `part`, which it is the first of, on the baseline `base` of
    /// a page that `at` takes to the document.
    fn printed(
        &self,
        part: &[Self],
        base: f32,
        at: Transform,
    ) -> Option<Printed> {
        let at = at
            .pre_translate(self.x, base - self.rise)
            .pre_concat(Transform::from_row(
                1.0, 0.0, self.lean, 1.0, 0.0, 0.0,
            ));
        let size = part
            .iter()
            .map(|set| set.size)
            .fold(0.0, f32::max);
        let wide = part.iter().map(Self::wide).sum();
        let bounds =
            Frame::from_ltrb(0.0, -REACH.0 * size, wide, REACH.1 * size)?;
        let runs: Vec<Run> = part
            .iter()
            .flat_map(|set| set.runs.clone())
            .collect();
        print::words(&runs, Ink::grey(0), (bounds, at))
    }
}
