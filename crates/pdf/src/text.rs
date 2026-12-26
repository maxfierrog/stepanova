//! # Text Module
//!
//! A page's text layer: its characters in the order the page draws them,
//! each with the box it sits in, in page space (origin at the top left, y
//! down). A line ends where a character leaves the line before it, and a
//! gap between words with no space drawn gets one, whichever way the text
//! runs, as a table's that is set sideways. Highlights cover and quote this
//! text, so these rules are versioned: [`EXTRACTOR`] changes
//! whenever they, or the engine, would read a page differently.

use hayro::hayro_interpret::BlendMode;
use hayro::hayro_interpret::CacheKey;
use hayro::hayro_interpret::ClipPath;
use hayro::hayro_interpret::Context;
use hayro::hayro_interpret::Device;
use hayro::hayro_interpret::DrawMode;
use hayro::hayro_interpret::DrawProps;
use hayro::hayro_interpret::Image;
use hayro::hayro_interpret::ImageDrawProps;
use hayro::hayro_interpret::InterpreterCache;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::Paint;
use hayro::hayro_interpret::SoftMask;
use hayro::hayro_interpret::font::Glyph;
use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::interpret_page;
use hayro::hayro_interpret::pattern::Pattern;
use hayro::hayro_interpret::shading::Shading;
use hayro::hayro_interpret::shading::ShadingType;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::Affine;
use hayro::kurbo::BezPath;
use hayro::kurbo::Rect as Frame;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::path::Extractor;
use stepanova_core::path::Span;
use stepanova_core::path::find;

use std::collections::HashMap;
use std::mem;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::panic::resume_unwind;

use crate::bulk::MOST;
use crate::bulk::bulk;

/* CONSTANTS */

/// What reads text here: hayro (engine 1), by these rules (version 4).
pub const EXTRACTOR: Extractor = Extractor {
    version: 4,
    engine: 1,
};

/// How much a page may ask to be drawn, in glyphs and paths. A small file
/// whose forms draw one another, and those others again, asks for more than
/// would ever be done.
const WORK: usize = 2_000_000;
const CHARS: usize = 200_000;
/// Of so many characters that a page's fonts do not name, one at least goes
/// by the code of a letter, where codes are letters: in a file whose codes
/// were given out anew, hardly any does.
const LETTERED: usize = 3;
const ADVANCE: f64 = 500.0;
const DESCENT: f64 = -200.0;
const ASCENT: f64 = 800.0;
const SPACE: f64 = 0.15;
/// How many times as far one way as the other text goes, to run that way.
const ASLANT: f64 = 8.0;
/// How many drawings a page may have within one another, each a glyph, the
/// tile of a pattern or a mask: one that draws itself has no end.
const DEEP: usize = 8;
/// What an image, or the tile of a pattern, takes to draw, in glyphs and
/// paths, besides its pixels.
const IMAGE: usize = 20;
/// What a triangle of a mesh takes, and how many of them a patch is.
const TRIANGLE: usize = 50;
const PATCH: usize = 200;
/// How many pixels of an image take as much as a glyph or a path. All of
/// them are held at once as it is drawn.
const PIXELS: u64 = 100;
/// And how many bytes that its own data makes, whatever the page says of it.
const BYTES: u64 = 1000;
/// How many pixels an image may have: more than a poster scanned finely.
const LARGEST: u64 = 100_000_000;
/// What a form, or a cut to a shape, takes: each mark of a plot of half a
/// million is a form.
const CLIP: usize = 2;
const BP: f64 = 65_536.0;

/* API STRUCTURES */

/// A page's text, with where each character sits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layer {
    /// One box per character, in page space; a line break's is empty.
    pub boxes: Vec<Rect>,
    /// The characters, a line break between lines.
    pub text: Vec<char>,
}

/* STRUCTURES */

/// The glyphs a page draws, as characters with boxes, in drawing order.
#[derive(Default)]
struct Reading {
    glyphs: Vec<Drawn>,
    /// What each drawing within it asks for, by its key and that of the
    /// pattern it is painted with.
    costs: HashMap<(u128, u128), usize>,
    /// How many glyphs only their code tells, and how many of those codes
    /// are letters'.
    codes: (usize, usize),
    /// How much it asked to be drawn, in glyphs and paths.
    asked: usize,
    /// How many drawings it is itself within.
    deep: usize,
    /// Whether what it draws is to be drawn, and not only read, so that what
    /// its images hold counts too.
    drawn: bool,
}

/// A character as it was drawn, and what turns the page for its text to run
/// from left to right.
struct Drawn {
    turn: Affine,
    frame: Frame,
    /// Whether only its glyph's code tells it.
    coded: bool,
    c: char,
}

/// A layer being laid out, with the box of the character last added, and what
/// turns the page for that, as [`Drawn`] has it.
struct Lines {
    last: Option<(Frame, Affine)>,
    layer: Layer,
}

/* IMPLEMENTATIONS */

/// The text of `page`; nothing if it asks for more than a page may.
pub fn read(page: &Page<'_>) -> Option<Layer> {
    let (w, h) = page.render_dimensions();
    let frame = Frame::new(0.0, 0.0, f64::from(w), f64::from(h));
    let reading = Reading::default().of(page, frame)?;
    let mut lines = Lines {
        layer: Layer::default(),
        last: None,
    };
    let meets = |g: &Frame| {
        g.x0 <= frame.x1
            && g.x1 >= frame.x0
            && g.y0 <= frame.y1
            && g.y1 >= frame.y0
    };
    let (codes, letters) = reading.codes;
    let spelled = letters * LETTERED >= codes;
    reading
        .glyphs
        .into_iter()
        .filter(|glyph| spelled || !glyph.coded)
        .filter(|glyph| meets(&glyph.frame))
        .for_each(|glyph| {
            lines.push(
                glyph.c,
                (glyph.frame.intersect(frame), glyph.turn),
            );
        });
    Some(lines.layer)
}

/// Whether `page` asks for no more than a page may, so can be drawn.
pub(crate) fn ends(page: &Page<'_>) -> bool {
    let reading = Reading {
        drawn: true,
        ..Reading::default()
    };
    reading
        .of(page, Frame::ZERO)
        .is_some()
}

impl Layer {
    /// The spans on page `page` of the characters `hit` accepts, white
    /// space at either end of each left out: one span for each run of
    /// lines where every line has a hit, from its first hit to its last, so
    /// lines drawn between two hit lines but never touched (another column,
    /// another table cell) are never covered. What a formula draws off its
    /// line, as a root, is, between two hits on that line.
    pub fn spans(
        &self,
        page: u32,
        hit: impl Fn(usize, &Rect) -> bool,
    ) -> Vec<Span> {
        let lines: Vec<usize> = self
            .text
            .iter()
            .scan(0, |line, c| {
                let here = *line;
                *line += usize::from(*c == '\n');
                Some(here)
            })
            .collect();
        let hits: Vec<usize> = (0..self.text.len())
            .filter(|n| {
                !self.text[*n].is_whitespace()
                    && hit(lines[*n], &self.boxes[*n])
            })
            .collect();
        let breaks = hits
            .windows(2)
            .filter(|pair| lines[pair[1]] > lines[pair[0]] + 1)
            .filter(|pair| !self.level(pair[0], pair[1]))
            .map(|pair| (pair[0], pair[1]));
        let starts = hits
            .first()
            .copied()
            .into_iter()
            .chain(breaks.clone().map(|(_, b)| b));
        let ends = breaks
            .map(|(a, _)| a)
            .chain(hits.last().copied());
        starts
            .zip(ends)
            .filter_map(|(from, last)| self.span(page, from, last + 1))
            .collect()
    }

    /// The span on page `page` of characters `from` up to `to`.
    pub fn span(&self, page: u32, from: usize, to: usize) -> Option<Span> {
        let quads = self
            .lines(from, to)
            .into_iter()
            .map(|quad| (page, quad))
            .collect();
        let chars = u32::try_from(from).ok()?..u32::try_from(to).ok()?;
        Some(Span {
            quads,
            ..Span::of(&self.text, chars, EXTRACTOR)
        })
    }

    /// The box around the first line of what `span` quotes, where the page
    /// says it, nearest to where `span` has it, if it does.
    pub fn first(&self, span: &Span) -> Option<Rect> {
        let said = &span.quote.exact;
        let from = find(&self.text, span.from, &span.quote)? as usize;
        self.lines(from, from + said.chars().count())
            .first()
            .copied()
    }

    /// The character that `spot` of the page leads to: the nearest below it
    /// and right of it, what is on its line before what is under that; the
    /// end, if there is none.
    pub fn near(&self, spot: Point) -> usize {
        let far = |area: &Rect| {
            let across = (area.min.x.0 - spot.x.0).max(0);
            let down = (area.min.y.0 - spot.y.0).max(0);
            across + 8 * down
        };
        self.boxes
            .iter()
            .enumerate()
            .filter(|(n, _)| !self.text[*n].is_whitespace())
            .filter(|(_, area)| area.max.x > spot.x && area.max.y > spot.y)
            .min_by_key(|(_, area)| far(area))
            .map_or(self.text.len(), |(n, _)| n)
    }

    /// Whether characters `from` and `to` stand on one line as it is seen,
    /// with all that is read between them there too, or just off that line.
    fn level(&self, from: usize, to: usize) -> bool {
        let (first, last) = (self.boxes[from], self.boxes[to]);
        let tall = |r: Rect| r.max.y.0 - r.min.y.0;
        let off = |r: Rect| {
            (r.min.y.0 + r.max.y.0 - first.min.y.0 - first.max.y.0).abs()
        };
        let most = tall(first).max(tall(last));
        let between = |r: Rect| {
            let middle = (r.min.x.0 + r.max.x.0) / 2;
            (first.min.x.0..=last.max.x.0).contains(&middle)
        };
        off(last) <= most
            && (from..to)
                .filter(|n| !self.text[*n].is_whitespace())
                .map(|n| self.boxes[n])
                .all(|r| between(r) && off(r) <= 3 * most)
    }

    /// The box around each line's characters from `from` up to `to`.
    fn lines(&self, from: usize, to: usize) -> Vec<Rect> {
        let chars: Vec<usize> = (from..to).collect();
        chars
            .split(|n| self.text[*n] == '\n')
            .filter_map(|run| {
                run.iter()
                    .map(|n| self.boxes[*n])
                    .reduce(join)
            })
            .collect()
    }
}

impl Lines {
    /// Adds `c`, drawn in `frame`, the page to be turned by `turn` for it,
    /// after a line break or a space if it starts a new line or a new word.
    fn push(&mut self, c: char, (frame, turn): (Frame, Affine)) {
        let after = self.layer.text.last().copied();
        let next = turn.transform_rect_bbox(frame);
        let last = self
            .last
            .map(|(last, was)| (turn.transform_rect_bbox(last), was == turn));
        match last {
            Some((last, same)) if !same || breaks(last, next) => {
                self.add('\n', Rect::default());
            },
            Some((last, _))
                if spaced(last, next) && c != ' ' && after != Some(' ') =>
            {
                let gap = Frame::new(last.x1, last.y0, next.x0, last.y1);
                let gap = turn
                    .inverse()
                    .transform_rect_bbox(gap);
                self.add(' ', rect(gap));
            },
            _ => {},
        }
        self.add(c, rect(frame));
        self.last = Some((frame, turn));
    }

    fn add(&mut self, c: char, at: Rect) {
        self.layer.text.push(c);
        self.layer.boxes.push(at);
    }
}

impl<'a> Device<'a> for Reading {
    fn draw_glyph_run(
        &mut self,
        run: &GlyphRun<'_, 'a>,
        props: DrawProps<'a>,
        _: &DrawMode,
    ) {
        self.ask(run.glyphs().len());
        self.mask(props.soft_mask.as_ref());
        run.glyphs()
            .iter()
            .for_each(|glyph| match &**glyph {
                Glyph::Outline(_) => self.fill(&props.paint),
                Glyph::Type3(drawn) => {
                    let key = (drawn.cache_key(), painted(&props.paint));
                    self.within(key, |inner| {
                        let at = Affine::IDENTITY;
                        drawn.interpret(inner, at, at, &props.paint);
                    });
                },
            });
        run.glyphs()
            .iter()
            .for_each(|glyph| {
                let advance = match &**glyph {
                    Glyph::Outline(o) => o.advance_width(),
                    Glyph::Type3(t) => t.advance_width(),
                };
                let width = advance.map_or(ADVANCE, f64::from);
                let em = Frame::new(0.0, DESCENT, width, ASCENT);
                let place = props.transform * glyph.transform();
                let frame = place.transform_rect_bbox(em);
                let place = (frame, turned(place));
                let code = bare(glyph);
                let letter = |code| {
                    char::from_u32(code)
                        .is_some_and(|c| c.is_ascii_alphabetic())
                };
                self.codes.0 += usize::from(code.is_some());
                self.codes.1 += usize::from(code.is_some_and(letter));
                let text = code.map_or_else(|| named(glyph), coded);
                self.take((&text, code.is_some()), place);
            });
    }

    fn draw_path(&mut self, _: &BezPath, props: DrawProps<'a>, _: &DrawMode) {
        self.ask(1);
        self.mask(props.soft_mask.as_ref());
        self.fill(&props.paint);
    }

    fn push_clip_path(&mut self, _: &ClipPath) {
        self.ask(CLIP);
    }

    fn push_transparency_group(
        &mut self,
        _: f32,
        mask: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
        self.mask(mask.as_ref());
    }

    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        let pixels = u64::from(image.width()) * u64::from(image.height());
        let work = usize::try_from(pixels / PIXELS).unwrap_or(WORK);
        self.ask(IMAGE + if pixels > LARGEST { WORK } else { work });
        if self.drawn {
            let held = bulk(&image);
            let work = usize::try_from(held / BYTES).unwrap_or(WORK);
            self.ask(if held > MOST { WORK } else { work });
        }
        self.mask(props.soft_mask.as_ref());
    }

    fn pop_clip(&mut self) {}

    fn pop_transparency_group(&mut self) {}
}

/* Utilities for Reading */

impl Reading {
    /// With what `page` draws, shown in `frame`, unless it asks for more
    /// than a page may.
    fn of(mut self, page: &Page<'_>, frame: Frame) -> Option<Self> {
        let cache = InterpreterCache::new();
        let transform = page
            .initial_transform(true)
            .to_kurbo();
        let settings = InterpreterSettings::default();
        let xref = page.xref();
        let mut context =
            Context::new(transform, frame, &cache, xref, settings);
        let read = || interpret_page(page, &mut context, &mut self);
        catch_unwind(AssertUnwindSafe(read)).ok()?;
        Some(self)
    }

    /// Asks for `work` more to be drawn. What reads the page cannot be told
    /// to end, so past what a page may ask it is unwound.
    fn ask(&mut self, work: usize) {
        self.asked += work;
        if self.asked > WORK {
            resume_unwind(Box::new(()));
        }
    }

    /// Asks for what `paint` takes: a pattern is drawn anew for each thing it
    /// fills.
    fn fill(&mut self, paint: &Paint<'_>) {
        let Paint::Pattern(pattern) = paint else {
            return;
        };
        let tile = match &**pattern {
            Pattern::Shading(shown) => {
                return self.ask(meshed(&shown.shading));
            },
            Pattern::Tiling(tile) => tile,
        };
        self.ask(IMAGE);
        self.within((pattern.cache_key(), 0), |inner| {
            tile.interpret(inner, Affine::IDENTITY);
        });
    }

    /// Asks for what `mask` takes, drawn anew for each thing it masks.
    fn mask(&mut self, mask: Option<&SoftMask<'_>>) {
        let Some(mask) = mask else {
            return;
        };
        self.ask(IMAGE);
        self.within((mask.cache_key(), 0), |inner| {
            mask.interpret(inner)
        });
    }

    /// Asks for all that `draw` draws, known by `key`, none of whose text is
    /// the page's. It is drawn to be weighed only once.
    fn within(&mut self, key: (u128, u128), draw: impl FnOnce(&mut Self)) {
        if let Some(cost) = self.costs.get(&key).copied() {
            return self.ask(cost);
        }
        if self.deep == DEEP {
            self.ask(WORK);
        }
        let mut inner = Self {
            costs: mem::take(&mut self.costs),
            drawn: self.drawn,
            deep: self.deep + 1,
            glyphs: Vec::new(),
            asked: self.asked,
            codes: (0, 0),
        };
        draw(&mut inner);
        self.costs = inner.costs;
        self.costs
            .insert(key, inner.asked - self.asked);
        self.asked = inner.asked;
    }

    /// Takes the characters of one glyph drawn in `frame`, and whether only
    /// its code tells them, sharing its width between them, up to the page's
    /// limit; `turn` turns the page for its text.
    fn take(
        &mut self,
        (text, coded): (&str, bool),
        (frame, turn): (Frame, Affine),
    ) {
        let frame = turn.transform_rect_bbox(frame);
        let back = turn.inverse();
        let count = text.chars().count();
        let room = CHARS.saturating_sub(self.glyphs.len());
        let share = frame.width() / count.max(1) as f64;
        let glyphs = text
            .chars()
            .take(room)
            .enumerate()
            .map(|(n, c)| {
                let x = frame.x0 + share * n as f64;
                let frame = Frame::new(x, frame.y0, x + share, frame.y1);
                Drawn {
                    frame: back.transform_rect_bbox(frame),
                    coded,
                    turn,
                    c,
                }
            });
        self.glyphs.extend(glyphs);
    }
}

/// What turns the page, by quarters, for text that `place` puts on it to run
/// from left to right: nothing, if it runs aslant, or is mirrored.
fn turned(place: Affine) -> Affine {
    let [right, down, over, up, ..] = place.as_coeffs();
    let along = right.abs() > ASLANT * down.abs();
    let across = down.abs() > ASLANT * right.abs();
    let turn = match (right > 0.0, down > 0.0) {
        (false, _) if along && up > 0.0 => [-1.0, 0.0, 0.0, -1.0, 0.0, 0.0],
        (_, false) if across && over < 0.0 => [0.0, 1.0, -1.0, 0.0, 0.0, 0.0],
        (_, true) if across && over > 0.0 => [0.0, -1.0, 1.0, 0.0, 0.0, 0.0],
        _ => return Affine::IDENTITY,
    };
    Affine::new(turn)
}

/// The characters that the font of `glyph` says it stands for, if any.
fn named(glyph: &Glyph<'_>) -> String {
    match glyph.as_unicode() {
        Some(BfString::String(s)) => s,
        Some(BfString::Char(c)) => c.to_string(),
        None => String::new(),
    }
}

/// The code of `glyph`, if its font names no character for it and draws it
/// by itself: a font of bitmaps, such as TeX makes.
fn bare(glyph: &Glyph<'_>) -> Option<u32> {
    match glyph {
        Glyph::Type3(drawn) if drawn.as_unicode().is_none() => {
            Some(drawn.char_code())
        },
        Glyph::Type3(_) | Glyph::Outline(_) => None,
    }
}

/// What `code` stands for in the fonts that TeX sets text in, the older and
/// the newer: nothing, if it is no letter, digit or mark.
fn coded(code: u32) -> String {
    let said = match code {
        11 | 27 => "ff",
        12 | 28 => "fi",
        13 | 29 => "fl",
        14 | 30 => "ffi",
        15 | 31 => "ffl",
        0x22 => "\u{201d}",
        0x27 => "\u{2019}",
        0x5c => "\u{201c}",
        0x60 => "\u{2018}",
        0x7b => "\u{2013}",
        0x7c => "\u{2014}",
        0x21..=0x7e => return char::from(code as u8).to_string(),
        _ => "",
    };
    said.to_owned()
}

/// What the mesh of `shading` takes to draw, if it is one.
fn meshed(shading: &Shading) -> usize {
    let triangles = match &*shading.shading_type {
        ShadingType::PatchMesh { patches, .. } => {
            patches.len().saturating_mul(PATCH)
        },
        ShadingType::TriangleMesh { triangles, .. } => triangles.len(),
        _ => 1,
    };
    triangles.saturating_mul(TRIANGLE)
}

/// What tells the pattern of `paint` from others; 0 if it is a color.
fn painted(paint: &Paint<'_>) -> u128 {
    match paint {
        Paint::Pattern(pattern) => pattern.cache_key(),
        Paint::Color(_) => 0,
    }
}

/// Whether `next` starts a new line after `last`: its middle is off the
/// last line, or it starts well back to the left.
fn breaks(last: Frame, next: Frame) -> bool {
    let height = last.height().min(next.height());
    let off = (next.center().y - last.center().y).abs() > height / 2.0;
    off || next.x0 < last.x0 - last.height()
}

/// Whether the gap from `last` to `next` is wide enough to part two words.
fn spaced(last: Frame, next: Frame) -> bool {
    next.x0 - last.x1 > SPACE * last.height()
}

/// A box in page points, in sp.
fn rect(frame: Frame) -> Rect {
    let sp = |v: f64| Sp((v * BP).round() as i64);
    Rect {
        min: Point::new(sp(frame.x0), sp(frame.y0)),
        max: Point::new(sp(frame.x1), sp(frame.y1)),
    }
}

fn join(a: Rect, b: Rect) -> Rect {
    let min = Point::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y));
    let max = Point::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y));
    Rect { min, max }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::codec::Writer;

    use stepanova_core::hash::Hash;

    use crate::book::Book;
    use crate::book::Bytes;
    use crate::pack::page;
    use crate::pack::sheet;
    use crate::pack::typeset;

    fn layer(content: &str) -> Layer {
        let bytes = Bytes::new(page(content));
        let book = Book::open(bytes, Hash::of(b"text")).unwrap();
        book.text(0).unwrap()
    }

    fn text(layer: &Layer) -> String {
        layer.text.iter().collect()
    }

    #[test]
    fn character_boxes_land_on_their_pixels_on_any_page() {
        let content = "BT /F1 60 Tf 150 500 Td (OOO) Tj ET";
        let extras = [
            "",
            "/Rotate 90",
            "/Rotate 270 /CropBox [36 36 576 756]",
            "/CropBox [100 200 500 700]",
            "/UserUnit 2",
        ];
        extras.iter().for_each(|extra| {
            let bytes = Bytes::new(sheet(content, extra));
            let book = Book::open(bytes, Hash::of(extra.as_bytes())).unwrap();
            let (w, h) = book.sizes()[0];
            let px = |sp: Sp| (sp.0 / 65_536) as i32;
            let window = (0, 0, px(w), px(h));
            let raster = book
                .render(0, 1.0, window, (0.0, 0.0))
                .unwrap();
            let o = book.text(0).unwrap().boxes[0];
            let (x0, y0) = (px(o.min.x), px(o.min.y));
            let (x1, y1) = (px(o.max.x), px(o.max.y));
            let inked = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y)));
            let dark = inked
                .filter(|(x, y)| {
                    *x >= 0
                        && *y >= 0
                        && *x < raster.size.0
                        && *y < raster.size.1
                })
                .filter(|(x, y)| {
                    let pixel =
                        raster.pixels[(*y * raster.size.0 + *x) as usize];
                    pixel & 0xff < 128
                })
                .count();
            let area = ((x1 - x0) * (y1 - y0)).max(1) as usize;
            assert!(dark * 10 > area, "{extra}: {dark} of {area} dark");
        });
    }

    /// What the extractor read from the fixture below, at the version
    /// pinned beside it: a change to the rules or the engine that changes
    /// it renumbers stored spans, so it must come with a new version.
    const READ: (Extractor, &str) = (
        Extractor {
            version: 4,
            engine: 1,
        },
        "82b7db64045ca7ec8edaf24ee3a49f157fda22effbf3d9c3b41ff0b063146690",
    );

    #[test]
    fn the_extractor_reads_what_its_version_pins() {
        let content = "BT /F1 20 Tf 72 700 Td (Outer measure, \\(fi\\)) Tj ET \
                       BT /F1 11 Tf 72 670 Td (is subadditive) Tj 40 0 Td \
                       (on sets) Tj ET";
        let layer = layer(content);
        let mut w = Writer::new();
        layer
            .text
            .iter()
            .for_each(|c| w.uint(u64::from(*c)));
        layer
            .boxes
            .iter()
            .for_each(|b| w.put(b));
        let read = Hash::of(&w.finish()).to_string();
        assert_eq!((EXTRACTOR, read.as_str()), READ);
    }

    #[test]
    fn a_line_with_a_root_in_it_is_covered_by_one_span() {
        let root = "BT /F1 10 Tf 1 0 0 1 72 700 Tm (divide each by) Tj \
                    1 0 0 1 137 708 Tm (V) Tj \
                    1 0 0 1 146 700 Tm (d, and apply it) Tj ET";
        let cells = "BT /F1 10 Tf 1 0 0 1 72 700 Tm (one) Tj \
                     1 0 0 1 137 600 Tm (two) Tj \
                     1 0 0 1 146 700 Tm (three) Tj ET";
        let covered = |content: &str| -> Vec<String> {
            let line = Sp((792 - 703) << 16);
            layer(content)
                .spans(0, |_, r| r.min.y <= line && line <= r.max.y)
                .into_iter()
                .map(|span| span.quote.exact)
                .collect()
        };
        assert_eq!(
            covered(root),
            ["divide each by V d, and apply it"]
        );
        assert_eq!(covered(cells), ["one", "three"]);
    }

    #[test]
    fn words_set_sideways_read_as_they_do_upright() {
        let read = |[a, b, c, d]: [i32; 4]| {
            let line = |(words, down): (&str, i32)| {
                let (x, y) = (300 + c * down, 400 + d * down);
                format!("{a} {b} {c} {d} {x} {y} Tm {words} ")
            };
            let lines = [
                ("(Mean yield per plot) Tj", 0),
                ("[(second) -600 (row) -600 (12.5)] TJ", -20),
            ];
            let lines = lines.map(line).concat();
            let layer = layer(&format!("BT /F1 12 Tf {lines}ET"));
            let span = layer.span(0, 0, 4).unwrap();
            let (_, Rect { min, max }) = span.quads[0];
            assert_eq!(span.quads.len(), 1);
            let tall = max.y.0 - min.y.0 > max.x.0 - min.x.0;
            assert_eq!(tall, a == 0, "it lies as it is drawn");
            text(&layer)
        };
        let ways = [
            [1, 0, 0, 1],
            [0, 1, -1, 0],
            [0, -1, 1, 0],
            [-1, 0, 0, -1],
        ];
        ways.map(read)
            .iter()
            .for_each(|said| {
                assert_eq!(said, "Mean yield per plot\nsecond row 12.5");
            });
    }

    /// The text of a page that shows `words`, by the codes of a font that
    /// names no character, as TeX makes them.
    fn unnamed(words: &str) -> String {
        let names: Vec<(u8, String)> = (1..=122)
            .map(|code| (code, format!("a{code}")))
            .collect();
        let content = format!("BT /F 10 Tf 72 700 Td {words} TJ ET");
        let bytes = typeset(&content, &names, "0 0 1000 1000 re f");
        let book = Book::open(Bytes::new(bytes), Hash::of(b"text")).unwrap();
        text(&book.text(0).unwrap())
    }

    #[test]
    fn a_font_of_bitmaps_is_read_by_its_codes_if_they_are_letters() {
        assert_eq!(
            unnamed("[(\\014rst) -500 (page 7)]"),
            "first page 7"
        );
        assert_eq!(
            unnamed("[(\\001\\002\\003) -500 (\\014\\004\\005A)]"),
            ""
        );
    }

    #[test]
    fn lines_break_and_words_part_as_drawn() {
        let content = "BT /F1 20 Tf 72 700 Td (Outer measure) Tj ET \
                       BT /F1 20 Tf 72 670 Td (is) Tj \
                       30 0 Td (subadditive) Tj ET";
        let layer = layer(content);
        assert_eq!(text(&layer), "Outer measure\nis subadditive");
        assert_eq!(layer.boxes.len(), layer.text.len());
        let o = layer.boxes[0];
        let top = Sp(72 * 65_536);
        assert!(o.min.x.0.abs_diff(top.0) < 65_536);
        assert!(o.min.y < Sp((792 - 700) * 65_536) && o.max.y > o.min.y);
    }

    #[test]
    fn a_span_runs_from_the_first_hit_to_the_last_across_lines() {
        let content = "BT /F1 20 Tf 72 700 Td (Outer measure) Tj ET \
                       BT /F1 20 Tf 72 670 Td (is subadditive) Tj ET";
        let layer = layer(content);
        let second = layer.boxes[8];
        let last = layer.boxes[18];
        let [span] = layer
            .spans(3, |_, r| *r == second || *r == last)
            .try_into()
            .unwrap();
        assert_eq!((span.from, span.to), (8, 19));
        assert_eq!(span.quote.exact, "asure is su");
        assert_eq!(span.quote.before, "Outer me");
        assert_eq!(span.quote.after, "badditive");
        assert_eq!(span.quads.len(), 2);
        assert!(
            span.quads
                .iter()
                .all(|(page, _)| *page == 3)
        );
        assert_eq!(span.extractor, EXTRACTOR);
        assert!(
            layer
                .spans(0, |_, _| false)
                .is_empty()
        );
    }

    #[test]
    fn lines_between_two_hit_lines_are_never_covered() {
        let content = "BT /F1 12 Tf 72 700 Td (left one) Tj ET \
                       BT /F1 12 Tf 72 686 Td (left two) Tj ET \
                       BT /F1 12 Tf 320 700 Td (right one) Tj ET \
                       BT /F1 12 Tf 320 686 Td (right two) Tj ET";
        let layer = layer(content);
        let text = text(&layer);
        let at = |word: &str| text.find(word).unwrap();
        let (left, right) = (
            layer.boxes[at("one")],
            layer.boxes[at("right") + 1],
        );
        let spans = layer.spans(0, |_, r| *r == left || *r == right);
        let exact: Vec<&str> = spans
            .iter()
            .map(|s| s.quote.exact.as_str())
            .collect();
        assert_eq!(
            exact,
            ["o", "i"],
            "two runs, nothing between them"
        );
    }
}
