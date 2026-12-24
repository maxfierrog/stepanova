//! # Edition Module
//!
//! An EPUB as it is set, at one setting for one screen: its pages, each as
//! large as the screen, and on them its lines, each word where it goes. A
//! word is kept by the characters of the book it is, so whatever is known
//! by its characters, such as a highlight, is found on whichever page it
//! now falls, and what is drawn over a page is known by characters again.
//! Pages are rendered from the words at any zoom.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result;
use std::ops::Range;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;

use stepanova_core::epub::BOOK;
use stepanova_core::epub::Setting;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Shape;
use stepanova_core::geom::Sp;
use stepanova_core::hash::Hash;
use stepanova_core::path::Extractor;
use stepanova_core::path::Quote;
use stepanova_core::path::Span;
use stepanova_core::path::under;
use stepanova_epub::plate;
use stepanova_epub::text;
use stepanova_epub::text::Case;
use stepanova_epub::text::Lead;
use stepanova_epub::text::READER;
use stepanova_pdf::book::Bitmap;
use stepanova_pdf::text::Layer;
use tiny_skia::Color;
use tiny_skia::FillRule;
use tiny_skia::FilterQuality;
use tiny_skia::Paint;
use tiny_skia::Pixmap;
use tiny_skia::PixmapPaint;
use tiny_skia::Rect as Frame;
use tiny_skia::Transform;

use crate::reader::tome::Tome;
use crate::ui::text::Face;
use crate::ui::text::Sort;
use crate::ui::token::TEXT_SECONDARY;

/* CONSTANTS */

/// Page units, a 65,536th of a point, in one of the screen's pixels.
const UNIT: f64 = 72.0 * 65_536.0 / 229.0;
/// Pixels of the screen in a point.
const POINT: f32 = 229.0 / 72.0;
/// How far a face without italics leans for them.
const LEAN: f32 = 0.2;
/// How far text reaches above and below its baseline, in ems, as a
/// highlight covers it.
const ABOVE: f32 = 0.8;
const BELOW: f32 = 0.24;
/// How thick the line under words that lead elsewhere is, in pixels.
const UNDER: f32 = 2.0;
/// How many characters around a passage are kept with it.
const CONTEXT: u32 = 32;

/* ENUMERATIONS */

/// What a line of a page shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Held {
    /// Words, and what hangs before them, such as an item's number.
    Words(Vec<Word>, Option<(String, Word)>),
    /// The image this file of the book is.
    Plate(String),
    /// A line across.
    Rule,
}

/* TYPE ALIASES */

/// Where passages asked for are: the page of each of their lines, and the
/// room they take there.
type Found = HashMap<Span, Vec<(usize, Rect)>>;

/// Words that lead elsewhere: the room each line of them takes on a page, and
/// the character it leads to.
type Leads = Vec<(Rect, u32)>;

/* API STRUCTURES */

/// What a book is set for: its setting, and the screen it is read on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Spec {
    pub(crate) setting: Setting,
    pub(crate) size: (i32, i32),
}

/// An EPUB, set.
pub(crate) struct Edition {
    /// What it was set for; none while it is not.
    spec: Option<Spec>,
    /// Those of each page, looked for once.
    leads: Vec<OnceLock<Leads>>,
    leaves: Vec<Leaf>,
    size: (i32, i32),
    looks: Vec<Look>,
    found: Mutex<Found>,
    tome: Arc<Tome>,
    key: Hash,
}

/// A page: its lines, and the first character on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Leaf {
    pub(crate) rows: Vec<Row>,
    pub(crate) from: u32,
}

/// A line of a page: its characters, what it shows, where its baseline is,
/// and the room it takes, `(x, y, width, height)`, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub(crate) area: (f32, f32, f32, f32),
    pub(crate) chars: Range<u32>,
    pub(crate) base: f32,
    pub(crate) held: Held,
}

/// Characters set together: which, in which of the edition's looks, how
/// wide, from where across, and whether a hyphen follows that is none of
/// the book's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Word {
    pub(crate) chars: Range<u32>,
    pub(crate) hyphen: bool,
    pub(crate) look: u16,
    pub(crate) wide: f32,
    pub(crate) x: f32,
}

/// How characters are set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    pub(crate) weight: f32,
    pub(crate) slant: bool,
    pub(crate) case: Case,
    pub(crate) face: Face,
    pub(crate) rise: f32,
    pub(crate) size: f32,
}

/// An edition's pages being rendered one after another, sharing its type.
pub(crate) struct Galley<'a> {
    sorts: Vec<OnceCell<Sort>>,
    edition: &'a Edition,
}

/* IMPLEMENTATIONS */

impl Look {
    /// `chars` in the letters it is set in.
    pub(crate) fn spell(&self, chars: &[char]) -> String {
        chars
            .iter()
            .flat_map(|c| self.cased(*c))
            .collect()
    }

    /// The type it is set in.
    pub(crate) fn sort(&self) -> Sort {
        Sort::new(self.face, self.size, self.weight)
    }

    /// `c` in the letters it is set in: none for a soft hyphen.
    fn cased(&self, c: char) -> Vec<char> {
        match self.case {
            _ if c == '\u{ad}' => Vec::new(),
            Case::Upper => c.to_uppercase().collect(),
            Case::Lower => c.to_lowercase().collect(),
            Case::Written => vec![c],
        }
    }
}

impl Debug for Edition {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        f.debug_struct("Edition")
            .field("spec", &self.spec)
            .field("pages", &self.leaves.len())
            .finish_non_exhaustive()
    }
}

impl PartialEq for Edition {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Edition {
    /// `tome` set for `spec`: its pages `leaves`, in `looks`.
    pub(crate) fn new(
        tome: Arc<Tome>,
        spec: Spec,
        (looks, leaves): (Vec<Look>, Vec<Leaf>),
    ) -> Self {
        let Spec { setting, size } = spec;
        let steps = [
            setting.leading,
            setting.margin,
            setting.size,
            setting.face,
        ];
        let sides = [size.0.to_le_bytes(), size.1.to_le_bytes()].concat();
        let parts = [&tome.media().bytes()[..], &steps, &sides].concat();
        Self {
            leads: leaves
                .iter()
                .map(|_| OnceLock::new())
                .collect(),
            key: Hash::of(&parts),
            found: Mutex::default(),
            spec: Some(spec),
            leaves,
            looks,
            size,
            tome,
        }
    }

    /// `tome` before it is set: one blank page, of a `size` screen.
    pub(crate) fn blank(tome: Arc<Tome>, size: (i32, i32)) -> Self {
        Self {
            leaves: vec![Leaf::default()],
            found: Mutex::default(),
            leads: Vec::new(),
            looks: Vec::new(),
            key: tome.media(),
            spec: None,
            size,
            tome,
        }
    }

    /// What it was set for; none while it is not.
    pub(crate) fn spec(&self) -> Option<Spec> {
        self.spec
    }

    /// The book.
    pub(crate) fn tome(&self) -> &Arc<Tome> {
        &self.tome
    }

    /// What tells it from any other.
    pub(crate) fn key(&self) -> Hash {
        self.key
    }

    /// How many pages it has.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.leaves.len()
    }

    /// Its pages.
    #[cfg(test)]
    pub(crate) fn leaves(&self) -> &[Leaf] {
        &self.leaves
    }

    /// Each page's width and height, in page space.
    pub(crate) fn sizes(&self) -> Vec<(Sp, Sp)> {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        vec![(sp(w), sp(h)); self.leaves.len()]
    }

    /// The page character `at` is on.
    pub(crate) fn leaf(&self, at: u32) -> usize {
        self.leaves
            .partition_point(|leaf| leaf.from <= at)
            .saturating_sub(1)
    }

    /// The characters of page `n`, up to the first of the next.
    pub(crate) fn range(&self, n: usize) -> Range<u32> {
        let from = |n: usize| {
            self.leaves
                .get(n)
                .map(|leaf| leaf.from)
        };
        let start = from(n).unwrap_or_default();
        start..from(n + 1).unwrap_or(u32::MAX)
    }

    /// The heading character `at` comes under, if any.
    pub(crate) fn chapter(&self, at: u32) -> Option<&str> {
        let heads = &self.tome.text().heads;
        Some(&heads[under(heads, at)?].title)
    }

    /// The text of page `n`, and which character of the book each of its
    /// is: of one the page adds, such as a line's end, the one after it.
    pub(crate) fn layer(&self, n: usize) -> (Layer, Vec<u32>) {
        let (mut layer, mut places) = (Layer::default(), Vec::new());
        let rows = self
            .leaves
            .get(n)
            .map(|leaf| &leaf.rows[..]);
        rows.unwrap_or_default()
            .iter()
            .for_each(|row| {
                let mut add = |c: char, area: Rect, at: u32| {
                    layer.text.push(c);
                    layer.boxes.push(area);
                    places.push(at);
                };
                self.letters(row)
                    .into_iter()
                    .for_each(|(c, area, at)| add(c, area, at));
                add('\n', Rect::default(), row.chars.end);
            });
        (layer, places)
    }

    /// `chars` without the words at its ends that are mostly outside it,
    /// and with all of those that are mostly in it; or, if no word is, with
    /// all of the words it touches.
    pub(crate) fn whole(&self, chars: Range<u32>) -> Range<u32> {
        let plain = &self.tome.text().plain;
        let (start, end) = (chars.start as usize, chars.end as usize);
        let first = word(plain, start);
        let last = word(plain, end.max(start + 1) - 1);
        let from = match 2 * (first.end - start) >= first.len() {
            false => first.end,
            true => first.start,
        };
        let to = match 2 * (end.saturating_sub(last.start)) >= last.len() {
            false => last.start,
            true => last.end,
        };
        let held = plain
            .get(from..to)
            .unwrap_or_default();
        let shown = |c: &char| !c.is_whitespace();
        let ends = held
            .iter()
            .position(shown)
            .zip(held.iter().rposition(shown));
        let (from, to) = match ends {
            Some((a, b)) => (from + a, from + b + 1),
            None => (first.start, last.end),
        };
        from as u32..to as u32
    }

    /// The span of the characters `chars`, with their words.
    pub(crate) fn span(&self, chars: Range<u32>) -> Span {
        let text = self.tome.text();
        let quote = |chars: Range<u32>| -> String {
            text.slice(chars)
                .iter()
                .map(|c| if matches!(c, '\n' | '\t') { ' ' } else { *c })
                .collect()
        };
        let before = chars.start.saturating_sub(CONTEXT);
        Span {
            extractor: Extractor {
                version: READER,
                engine: BOOK,
            },
            quote: Quote {
                after: quote(chars.end..chars.end.saturating_add(CONTEXT)),
                before: quote(before..chars.start),
                exact: quote(chars.clone()),
            },
            quads: Vec::new(),
            from: chars.start,
            to: chars.end,
        }
    }

    /// The characters `span` is of: those it counts, if they say what it
    /// quotes, or else the nearest that do, as when another reader counted
    /// them, or read less of the book; if none do, those it counts.
    pub(crate) fn find(&self, span: &Span) -> Range<u32> {
        let quote = span.quote.exact.as_str();
        let long = quote.chars().count() as u32;
        match text::find(&self.tome.text().plain, span.from, quote) {
            Some(at) if at != span.from => at..at + long,
            Some(_) | None => span.from..span.to,
        }
    }

    /// Where the characters `span` is of are, as [`Edition::lines`] has it:
    /// looked for once.
    pub(crate) fn spots(&self, span: &Span) -> Vec<(usize, Rect)> {
        let mut found = self
            .found
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(lines) = found.get(span) {
            return lines.clone();
        }
        let lines = self.lines(&self.find(span));
        found.insert(span.clone(), lines.clone());
        lines
    }

    /// Where the characters `chars` are: the page of each line they are on,
    /// and the room they take there.
    pub(crate) fn lines(&self, chars: &Range<u32>) -> Vec<(usize, Rect)> {
        if self.spec.is_none() || chars.is_empty() {
            return Vec::new();
        }
        let pages = self.leaf(chars.start)..=self.leaf(chars.end - 1);
        pages
            .filter_map(|n| Some((n, self.leaves.get(n)?)))
            .flat_map(|(n, leaf)| {
                leaf.rows
                    .iter()
                    .map(move |row| (n, row))
            })
            .filter(|(_, row)| {
                row.chars.start < chars.end && chars.start < row.chars.end
            })
            .filter_map(|(n, row)| Some((n, self.band(row, chars)?)))
            .collect()
    }

    /// The words of page `n` that lead elsewhere in the book.
    pub(crate) fn leads(&self, n: usize) -> &[(Rect, u32)] {
        let find = || self.led(&self.range(n), n);
        self.leads
            .get(n)
            .map_or(&[], |leads| leads.get_or_init(find))
    }

    /// The characters of page `n` from the first word with its middle in
    /// `shape`, in page space, to the last, if any has.
    pub(crate) fn within(&self, n: usize, shape: &Shape) -> Option<Range<u32>> {
        let words: Vec<Range<u32>> = self
            .words(n)
            .filter(|(_, area)| {
                let (min, max) = (area.min, area.max);
                shape.holds(Point::new(
                    Sp((min.x.0 + max.x.0) / 2),
                    Sp((min.y.0 + max.y.0) / 2),
                ))
            })
            .map(|(word, _)| word.chars.clone())
            .collect();
        Some(words.first()?.start..words.last()?.end)
    }

    /// The paragraph of the line of page `n` that `at`, in page space, is
    /// on, if it is on one.
    pub(crate) fn para(&self, n: usize, at: Point) -> Option<Range<u32>> {
        let (x, y) = (px(at.x), px(at.y));
        let row = self
            .leaves
            .get(n)?
            .rows
            .iter()
            .find(|row| {
                let (left, top, w, h) = row.area;
                (left..left + w).contains(&x) && (top..top + h).contains(&y)
            })?;
        let text = self.tome.text();
        let para = text
            .paras
            .get(text.para(row.chars.start))?;
        (!para.chars.is_empty()).then(|| para.chars.clone())
    }

    /// A galley for rendering its pages one after another.
    pub(crate) fn galley(&self) -> Galley<'_> {
        Galley {
            sorts: self
                .looks
                .iter()
                .map(|_| OnceCell::new())
                .collect(),
            edition: self,
        }
    }
}

impl Galley<'_> {
    /// The window `(x, y, w, h)` of page `n` at `scale` pixels per point,
    /// as [`stepanova_pdf::book::Press::render`] has it.
    pub(crate) fn render(
        &self,
        n: usize,
        scale: f32,
        window: (i32, i32, i32, i32),
        shift: (f32, f32),
    ) -> Option<Bitmap> {
        let draw = || self.draw(n, scale, window, shift);
        catch_unwind(AssertUnwindSafe(draw)).ok()?
    }
}

/* Utilities for Edition */

impl Edition {
    /// As [`Edition::leads`], of page `n`, which holds `chars`: the images
    /// that lead elsewhere, or what stands for them, come after the words.
    fn led(&self, chars: &Range<u32>, n: usize) -> Leads {
        let on = |lead: &&Lead| {
            lead.chars.start < chars.end && chars.start < lead.chars.end
        };
        let leads = &self.tome.text().leads;
        let rows = self
            .leaves
            .get(n)
            .into_iter()
            .flat_map(|leaf| &leaf.rows);
        let plates = rows
            .filter(|row| row.chars.is_empty() && !row.blank())
            .filter_map(|row| {
                let over = |lead: &&Lead| {
                    lead.chars
                        .contains(&row.chars.start)
                };
                let (x, y, w, h) = row.area;
                let area = Rect {
                    min: Point::new(sp(x), sp(y)),
                    max: Point::new(sp(x + w), sp(y + h)),
                };
                Some((area, leads.iter().find(over)?.to))
            });
        leads
            .iter()
            .filter(on)
            .flat_map(|lead| {
                let lines = self.lines(&lead.chars).into_iter();
                lines.map(|(page, area)| (page, (area, lead.to)))
            })
            .filter(|(page, _)| *page == n)
            .map(|(_, lead)| lead)
            .chain(plates)
            .collect()
    }

    /// The words of page `n`, each with the room it takes, in page space.
    fn words(&self, n: usize) -> impl Iterator<Item = (&Word, Rect)> {
        self.leaves
            .get(n)
            .into_iter()
            .flat_map(|leaf| &leaf.rows)
            .filter_map(|row| match &row.held {
                Held::Words(words, _) => Some((row, words)),
                Held::Plate(_) | Held::Rule => None,
            })
            .flat_map(|(row, words)| {
                words
                    .iter()
                    .map(move |word| (row, word))
            })
            .map(|(row, word)| {
                (
                    word,
                    self.room(row, word.look, (word.x, word.x + word.wide)),
                )
            })
    }

    /// The room between `ends`, across, on `row` for text in look `look`.
    fn room(&self, row: &Row, look: u16, ends: (f32, f32)) -> Rect {
        let look = self.looks.get(usize::from(look));
        let (size, rise) = look.map_or((0.0, 0.0), |l| (l.size, l.rise));
        let base = row.base - rise;
        Rect {
            min: Point::new(sp(ends.0), sp(base - ABOVE * size)),
            max: Point::new(sp(ends.1), sp(base + BELOW * size)),
        }
    }

    /// Where each character of `word` starts across, and last, where they
    /// end.
    fn edges(&self, word: &Word) -> Vec<f32> {
        let Some(look) = self
            .looks
            .get(usize::from(word.look))
        else {
            return Vec::new();
        };
        let chars = self
            .tome
            .text()
            .slice(word.chars.clone());
        let set = look
            .sort()
            .edges(&look.spell(chars));
        let starts = chars.iter().scan(0, |at, c| {
            let here = *at;
            *at += look.cased(*c).len();
            Some(here)
        });
        starts
            .chain([set.len() - 1])
            .map(|at| {
                word.x
                    + set
                        .get(at)
                        .copied()
                        .unwrap_or(word.wide)
            })
            .collect()
    }

    /// The characters of `row`, each with its room and which of the book's
    /// it is, those between its words among them.
    fn letters(&self, row: &Row) -> Vec<(char, Rect, u32)> {
        let Held::Words(words, _) = &row.held else {
            return Vec::new();
        };
        let mut letters: Vec<(char, Rect, u32)> = Vec::new();
        words.iter().for_each(|word| {
            let last = letters
                .last()
                .map(|(_, area, at)| (*area, at + 1));
            if let Some((area, at)) =
                last.filter(|(_, at)| *at < word.chars.start)
            {
                let gap = Rect {
                    min: Point::new(area.max.x, area.min.y),
                    max: Point::new(sp(word.x), area.max.y),
                };
                letters.push((' ', gap, at));
            }
            let edges = self.edges(word);
            let chars = self
                .tome
                .text()
                .slice(word.chars.clone());
            letters.extend(
                chars
                    .iter()
                    .zip(word.chars.clone())
                    .zip(edges.windows(2))
                    .map(|((c, at), ends)| {
                        let ends = (ends[0], ends[1]);
                        (*c, self.room(row, word.look, ends), at)
                    }),
            );
        });
        letters
    }

    /// The room those of `chars` on `row` take, if any show.
    fn band(&self, row: &Row, chars: &Range<u32>) -> Option<Rect> {
        let Held::Words(words, _) = &row.held else {
            return None;
        };
        let on = |word: &&Word| {
            word.chars.start < chars.end && chars.start < word.chars.end
        };
        let ends = |word: &Word| {
            let whole =
                chars.start <= word.chars.start && word.chars.end <= chars.end;
            if whole {
                return (word.x, word.x + word.wide);
            }
            let edges = self.edges(word);
            let edge = |at: u32| {
                let n = at.clamp(word.chars.start, word.chars.end);
                let n = (n - word.chars.start) as usize;
                edges
                    .get(n)
                    .copied()
                    .unwrap_or(word.x)
            };
            (edge(chars.start), edge(chars.end))
        };
        words
            .iter()
            .filter(on)
            .map(|word| self.room(row, word.look, ends(word)))
            .reduce(Rect::join)
    }
}

/* Utilities for Galley */

impl Galley<'_> {
    fn draw(
        &self,
        n: usize,
        scale: f32,
        (x, y, w, h): (i32, i32, i32, i32),
        shift: (f32, f32),
    ) -> Option<Bitmap> {
        let size = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
        let mut sheet = Pixmap::new(size.0, size.1)?;
        sheet.fill(Color::WHITE);
        let zoom = scale / POINT;
        let at = Transform::from_row(
            zoom,
            0.0,
            0.0,
            zoom,
            shift.0 - x as f32,
            shift.1 - y as f32,
        );
        let (top, foot) = (y as f32 / zoom, (y + h) as f32 / zoom);
        let leaf = self.edition.leaves.get(n)?;
        leaf.rows
            .iter()
            .filter(|row| {
                let (_, y, _, h) = row.area;
                y - h < foot && y + 2.0 * h > top
            })
            .for_each(|row| self.row(&mut sheet, row, at));
        let shade = TEXT_SECONDARY;
        let mut grey = Paint::default();
        grey.set_color_rgba8(shade, shade, shade, 255);
        self.edition
            .leads(n)
            .iter()
            .filter_map(|(area, _)| {
                let (x, y) = (px(area.min.x), px(area.max.y));
                Frame::from_xywh(x, y, px(area.max.x) - x, UNDER)
            })
            .for_each(|line| {
                sheet.fill_rect(line, &grey, at, None);
            });
        Some(bitmap(&sheet, (x, y), shift))
    }

    /// Draws `row` on `sheet` through `at`, which takes the page's pixels
    /// to the sheet's.
    fn row(&self, sheet: &mut Pixmap, row: &Row, at: Transform) {
        let black = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        let (x, y, w, h) = row.area;
        match &row.held {
            Held::Words(words, marker) => {
                let text = self.edition.tome.text();
                words.iter().for_each(|word| {
                    let chars = text.slice(word.chars.clone());
                    self.word(sheet, (chars, word), row.base, at);
                });
                if let Some((said, word)) = marker {
                    let chars: Vec<char> = said.chars().collect();
                    self.word(sheet, (&chars, word), row.base, at);
                }
            },
            Held::Plate(path) => {
                let file = self.edition.tome.file(path);
                let Some(image) = file.and_then(|f| plate::decode(&f)) else {
                    return;
                };
                let (wide, tall) = (image.width() as f32, image.height());
                let fit = at
                    .pre_translate(x, y)
                    .pre_scale(w / wide, h / tall as f32);
                let paint = PixmapPaint {
                    quality: FilterQuality::Bicubic,
                    ..PixmapPaint::default()
                };
                sheet.draw_pixmap(0, 0, image.as_ref(), &paint, fit, None);
            },
            Held::Rule => {
                if let Some(line) = Frame::from_xywh(x, row.base, w, 2.0) {
                    sheet.fill_rect(line, &black, at, None);
                }
            },
        }
    }

    /// Draws `word`, which says `chars`, on `sheet`, on the baseline `base`,
    /// through `at`.
    fn word(
        &self,
        sheet: &mut Pixmap,
        (chars, word): (&[char], &Word),
        base: f32,
        at: Transform,
    ) {
        let n = usize::from(word.look);
        let (Some(look), Some(sort)) =
            (self.edition.looks.get(n), self.sorts.get(n))
        else {
            return;
        };
        let mut said = look.spell(chars);
        said.extend(word.hyphen.then_some('-'));
        let line = sort
            .get_or_init(|| look.sort())
            .line(&said);
        let lean = if look.slant { -LEAN } else { 0.0 };
        let place = at
            .pre_translate(word.x, base - look.rise)
            .pre_concat(Transform::from_row(1.0, 0.0, lean, 1.0, 0.0, 0.0));
        let black = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(path) = line.path {
            sheet.fill_path(&path, &black, FillRule::Winding, place, None);
        }
    }
}

/// The word of `plain` that character `at` is in, or, if it is in none, it
/// alone.
fn word(plain: &[char], at: usize) -> Range<usize> {
    let inner = |c: &char| c.is_alphanumeric() || matches!(c, '\'' | '’');
    if !plain.get(at).is_some_and(inner) {
        return at..at + 1;
    }
    let before = plain[..at]
        .iter()
        .rev()
        .take_while(|c| inner(c))
        .count();
    let after = plain[at..]
        .iter()
        .take_while(|c| inner(c))
        .count();
    at - before..at + after
}

/// A length in pixels of the screen, in page space.
fn sp(pixels: f32) -> Sp {
    Sp((f64::from(pixels) * UNIT).round() as i64)
}

/// A length in page space, in pixels of the screen.
fn px(length: Sp) -> f32 {
    (length.0 as f64 / UNIT) as f32
}

/// `sheet` as the window at `at` of a page moved by `shift`.
pub(super) fn bitmap(
    sheet: &Pixmap,
    at: (i32, i32),
    shift: (f32, f32),
) -> Bitmap {
    let pixels = sheet
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|[r, g, b, _]| u32::from_be_bytes([255, *r, *g, *b]))
        .collect();
    Bitmap {
        size: (sheet.width() as i32, sheet.height() as i32),
        pixels,
        shift,
        at,
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use stepanova_epub::pack;
    use stepanova_pdf::book::Bytes;

    use crate::ui::geom::PANEL;

    /// The book of `pages`, by Ann, set at step `size` for an upright
    /// screen.
    pub(crate) fn set(pages: &[&str], size: u8) -> Edition {
        let bytes = pack::book(("A Book", "Ann"), pages, &[]);
        let tome = Tome::open(Bytes::new(bytes), Hash::of(b"t")).unwrap();
        let setting = Setting {
            size,
            ..Setting::default()
        };
        let spec = Spec {
            size: PANEL,
            setting,
        };
        tome.want(spec);
        tome.set(spec).unwrap()
    }

    /// Words enough for some pages, no two of them alike.
    pub(crate) fn counted(words: usize) -> String {
        (0..words)
            .map(|n| format!("word{n} "))
            .collect()
    }

    /// Where `said` is in the text of `edition`.
    pub(crate) fn sought(edition: &Edition, said: &str) -> Range<u32> {
        let plain: String = edition
            .tome()
            .text()
            .plain
            .iter()
            .collect();
        let at = plain.find(said).unwrap();
        let from = plain[..at].chars().count() as u32;
        from..from + said.chars().count() as u32
    }

    #[test]
    fn a_passage_is_found_on_whichever_page_it_is_set() {
        let page = format!("<h1>One</h1><p>{}</p>", counted(3_000));
        let (small, large) = (set(&[&page], 0), set(&[&page], 7));
        assert!(large.len() > 3 * small.len());
        assert_ne!(small.key(), large.key());
        let chars = sought(&small, "word1500 word1501");
        let span = small.span(chars.clone());
        assert_eq!(span.quote.exact, "word1500 word1501");
        [&small, &large]
            .into_iter()
            .for_each(|edition| {
                assert_eq!(edition.find(&span), chars);
                let page = edition.leaf(chars.start);
                assert!(
                    edition
                        .range(page)
                        .contains(&chars.start)
                );
                let lines = edition.lines(&chars);
                assert!(!lines.is_empty() && lines.len() < 3);
                assert_eq!(lines[0].0, page);
                let shape = Shape::Rect(lines[0].1);
                let within = edition
                    .within(page, &shape)
                    .unwrap();
                assert_eq!(within.start, chars.start);
            });
        assert_eq!(small.chapter(chars.start), Some("One"));
    }

    #[test]
    fn a_passage_counted_otherwise_is_found_by_what_it_says() {
        let page = format!("<p>{}</p>", counted(500));
        let edition = set(&[&page], 3);
        let chars = sought(&edition, "word300 word301");
        let mut span = edition.span(chars.clone());
        (span.from, span.to) = (span.from - 40, span.to - 40);
        assert_eq!(edition.find(&span), chars);
        "nothing says this".clone_into(&mut span.quote.exact);
        assert_eq!(edition.find(&span), span.from..span.to);
    }

    #[test]
    fn a_highlight_takes_the_words_it_is_mostly_over() {
        let edition = set(&["<p>Of truth—and lies, then.</p>"], 3);
        let whole = |said: &str| {
            let chars = edition.whole(sought(&edition, said));
            edition.span(chars).quote.exact
        };
        assert_eq!(whole("uth—an"), "truth—and");
        assert_eq!(whole("f truth—a"), "Of truth—");
        assert_eq!(whole("h—and l"), "—and");
        assert_eq!(whole("ie"), "lies");
        assert_eq!(whole("u"), "truth");
        assert_eq!(whole("lies, "), "lies,");
        assert_eq!(whole("then."), "then.");
    }

    #[test]
    fn a_page_tells_its_text_and_which_of_the_book_each_letter_is() {
        let page = format!("<p>{}</p>", counted(800));
        let edition = set(&[&page], 3);
        let (layer, places) = edition.layer(1);
        assert_eq!(layer.text.len(), layer.boxes.len());
        assert_eq!(layer.text.len(), places.len());
        let plain = &edition.tome().text().plain;
        let range = edition.range(1);
        layer
            .text
            .iter()
            .zip(&places)
            .filter(|(c, _)| !c.is_whitespace())
            .for_each(|(c, at)| {
                assert_eq!(plain[*at as usize], *c);
                assert!(range.contains(at));
            });
        let inked = layer
            .boxes
            .iter()
            .filter(|area| area.max.x > area.min.x);
        assert!(inked.count() > 500);
    }

    #[test]
    fn a_point_is_on_the_paragraph_of_its_line_or_on_none() {
        let edition = set(&["<p>one one</p><p>two two</p>"], 3);
        let two = sought(&edition, "two two");
        let area = edition.lines(&two)[0].1;
        let at = Point::new(area.max.x, area.max.y);
        assert_eq!(edition.para(0, at), Some(two));
        let below = Point::new(area.min.x, Sp(area.max.y.0 * 4));
        assert_eq!(edition.para(0, below), None);
    }

    #[test]
    fn a_page_is_drawn_alike_whole_and_in_part_at_any_zoom() {
        let page = format!("<p>{}</p><hr/>", counted(60));
        let edition = set(&[&page], 3);
        let galley = edition.galley();
        let whole = galley
            .render(0, POINT, (0, 0, 1620, 2160), (0.0, 0.0))
            .unwrap();
        let dark = whole
            .pixels
            .iter()
            .filter(|pixel| *pixel & 0xff < 0x40)
            .count();
        assert!(dark > 2_000, "{dark}");
        let part = galley
            .render(0, POINT, (200, 100, 400, 300), (0.0, 0.0))
            .unwrap();
        let row = |y: usize| 1620 * (100 + y) + 200;
        (0..300).for_each(|y| {
            let own = &part.pixels[400 * y..400 * (y + 1)];
            let same = &whole.pixels[row(y)..row(y) + 400];
            let far = own
                .iter()
                .zip(same)
                .map(|(a, b)| (a & 0xff).abs_diff(b & 0xff))
                .max();
            assert!(far < Some(0x20), "row {y}: {far:?}");
        });
    }

    #[test]
    fn an_image_that_is_a_link_leads_on_from_all_of_it() {
        let page = "<p>word</p><p><a href='#n'><img src='cover.png'/></a></p>\
                    <p id='n'>Next</p>";
        let edition = set(&[page], 3);
        let [(area, to)] = edition.leads(0) else {
            panic!("one link");
        };
        assert_eq!(*to, sought(&edition, "Next").start);
        let alone = |row: &&Row| row.chars.is_empty() && !row.blank();
        let mut rows = edition.leaves[0].rows.iter();
        let (x, y, w, h) = rows.find(alone).unwrap().area;
        assert_eq!((area.min.x, area.min.y), (sp(x), sp(y)));
        assert_eq!((area.max.x, area.max.y), (sp(x + w), sp(y + h)));
    }
}
