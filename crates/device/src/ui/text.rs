//! # Text Module
//!
//! Type: Inter for the interface, and Literata, upright and italic, for
//! reading (both SIL OFL 1.1, bundled with their licenses in `fonts/`), at
//! any weight of their variable axes; Literata's optical size follows the
//! type's size on the panel. A character Literata lacks and Inter has, such
//! as an arrow or a check mark, is set in Inter in its place. Text is shaped
//! with harfrust and drawn as glyph outlines from skrifa, unhinted, as paths
//! for tiny-skia to fill.

use harfrust::Buffer;
use harfrust::ShapeOptions;
use harfrust::ShaperFont;
use harfrust::shape;
use skrifa::DrawMemory;
use skrifa::GlyphId;
use skrifa::ScalerFont;
use skrifa::font::Font;
use skrifa::font::glyph::outline::PathSink;
use tiny_skia::Path;
use tiny_skia::PathBuilder;

use std::sync::OnceLock;

/* CONSTANTS */

const INTER: &[u8] = include_bytes!("../../fonts/InterVariable.ttf");
const LITERATA: &[u8] = include_bytes!("../../fonts/Literata.ttf");
const ITALIC: &[u8] = include_bytes!("../../fonts/Literata-Italic.ttf");
/// Points per pixel on the panel: optical sizes are in points.
const POINT: f32 = 72.0 / 229.0;

/* ENUMERATIONS */

/// A typeface text is set in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Face {
    /// Literata Italic, for emphasis in reading.
    Italic,
    /// Literata, for reading.
    Serif,
    /// Inter, the interface's.
    Inter,
}

/* API STRUCTURES */

/// One line of shaped text, with its baseline at `y = 0` and its pen
/// starting at `x = 0`.
pub(crate) struct Line {
    pub(crate) path: Option<Path>,
    pub(crate) descent: f32,
    pub(crate) ascent: f32,
    pub(crate) width: f32,
}

/* STRUCTURES */

struct Sink {
    builder: PathBuilder,
    x: f32,
}

/* IMPLEMENTATIONS */

impl Line {
    /// Shapes `text` in Inter at `size` pixels per em and weight `weight`.
    pub(crate) fn new(text: &str, size: f32, weight: f32) -> Line {
        Line::set(Face::Inter, text, size, weight)
    }

    /// Shapes `text` in `face` at `size` pixels per em and weight
    /// `weight`, the characters `face` lacks and Inter has in Inter.
    pub(crate) fn set(face: Face, text: &str, size: f32, weight: f32) -> Line {
        let font = face.instance(size, weight);
        let scale = size / f32::from(font.units_per_em());
        let (ascent, descent) = extent(&font);
        let mut sink = Sink {
            builder: PathBuilder::new(),
            x: 0.0,
        };
        face.runs(text)
            .into_iter()
            .for_each(|(run, borrowed)| match borrowed {
                true => {
                    let inter = Face::Inter.instance(size, weight);
                    draw(&inter, run, size, &mut sink);
                },
                false => draw(&font, run, size, &mut sink),
            });
        Line {
            path: sink.builder.finish(),
            descent: descent * scale,
            ascent: ascent * scale,
            width: sink.x,
        }
    }
}

impl PathSink for Sink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.builder
            .move_to(self.x + x, -y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.builder
            .line_to(self.x + x, -y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.builder
            .quad_to(self.x + cx0, -cy0, self.x + x, -y);
    }

    fn curve_to(
        &mut self,
        cx0: f32,
        cy0: f32,
        cx1: f32,
        cy1: f32,
        x: f32,
        y: f32,
    ) {
        let o = self.x;
        self.builder
            .cubic_to(o + cx0, -cy0, o + cx1, -cy1, o + x, -y);
    }

    fn close(&mut self) {
        self.builder.close();
    }
}

/* Utilities for Line */

impl Face {
    /// The face at `size` pixels per em and weight `weight`: Literata's
    /// optical size follows the size.
    fn instance(self, size: f32, weight: f32) -> Font {
        let optical = ("opsz", size * POINT);
        let axes = match self {
            Face::Italic | Face::Serif => vec![("wght", weight), optical],
            Face::Inter => vec![("wght", weight)],
        };
        self.font()
            .instance_builder()
            .variations(axes)
            .build()
    }

    /// `text` in runs, each with whether Inter sets it in this face's
    /// place: the runs of characters this face lacks and Inter has.
    fn runs(self, text: &str) -> Vec<(&str, bool)> {
        if self == Face::Inter {
            return vec![(text, false)];
        }
        let (own, inter) = (
            self.font().charmap(),
            Face::Inter.font().charmap(),
        );
        let lacks = |ch: char| {
            own.map_unicode(ch).is_none() && inter.map_unicode(ch).is_some()
        };
        let marks: Vec<(usize, bool)> = text
            .char_indices()
            .map(|(at, ch)| (at, lacks(ch)))
            .collect();
        let starts: Vec<(usize, bool)> = marks
            .iter()
            .enumerate()
            .filter(|(n, mark)| *n == 0 || marks[n - 1].1 != mark.1)
            .map(|(_, mark)| *mark)
            .collect();
        starts
            .iter()
            .enumerate()
            .map(|(n, (at, borrowed))| {
                let end = starts
                    .get(n + 1)
                    .map_or(text.len(), |next| next.0);
                (&text[*at..end], *borrowed)
            })
            .collect()
    }

    fn font(self) -> &'static Font {
        static INTERS: OnceLock<Font> = OnceLock::new();
        static SERIFS: OnceLock<Font> = OnceLock::new();
        static ITALICS: OnceLock<Font> = OnceLock::new();
        let (cell, bytes) = match self {
            Face::Italic => (&ITALICS, ITALIC),
            Face::Serif => (&SERIFS, LITERATA),
            Face::Inter => (&INTERS, INTER),
        };
        cell.get_or_init(|| Font::new(bytes, 0).expect("a bundled font parses"))
    }
}

/// Shapes `text` in `font` at `size` pixels per em, drawing its outlines
/// into `sink` from where its pen stands, and moving the pen past them.
fn draw(font: &Font, text: &str, size: f32, sink: &mut Sink) {
    let scale = size / f32::from(font.units_per_em());
    let scaler = ScalerFont::unhinted(font.clone(), Some(size));
    glyphs(font, text)
        .into_iter()
        .for_each(|(glyph, advance)| {
            if let Some(outline) = scaler.outline(glyph) {
                let _ = outline.draw(DrawMemory::Scratch, &mut *sink);
            }
            sink.x += advance as f32 * scale;
        });
}

fn glyphs(font: &Font, text: &str) -> Vec<(GlyphId, i32)> {
    let shaper = ShaperFont::new(font);
    let mut buffer = Buffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    if shape(&shaper, &mut buffer, ShapeOptions::new()).is_err() {
        return Vec::new();
    }
    buffer
        .glyph_infos()
        .iter()
        .zip(buffer.glyph_positions())
        .map(|(info, pos)| (GlyphId::new(info.glyph_id), pos.x_advance))
        .collect()
}

fn extent(font: &Font) -> (f32, f32) {
    let metrics = font.metrics();
    metrics
        .hhea_line
        .or(metrics.typo_line)
        .map_or((0.0, 0.0), |line| {
            (line.ascender.to_f32(), line.descender.to_f32())
        })
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn shapes_digits_with_inter_metrics() {
        let line = Line::new("82", 20.0, 600.0);
        assert!(line.path.is_some());
        assert!(line.width > 20.0 && line.width < 30.0);
        assert!((line.ascent - line.descent - 24.2).abs() < 0.5);
    }

    #[test]
    fn literata_sets_reading_type_upright_and_italic() {
        let upright = Line::set(Face::Serif, "measure", 30.0, 400.0);
        let italic = Line::set(Face::Italic, "measure", 30.0, 400.0);
        let inter = Line::new("measure", 30.0, 400.0);
        assert!(upright.path.is_some() && italic.path.is_some());
        assert!(upright.width != inter.width, "another face");
        assert!(
            italic.width < upright.width,
            "italics run narrower"
        );
    }

    #[test]
    fn what_literata_lacks_inter_sets_in_its_place() {
        let set = |face, text| Line::set(face, text, 30.0, 400.0).width;
        assert_eq!(
            set(Face::Serif, "⇒✓✗★"),
            set(Face::Inter, "⇒✓✗★"),
            "symbols Literata lacks and Inter has"
        );
        assert_ne!(
            set(Face::Serif, "a"),
            set(Face::Inter, "a"),
            "its own"
        );
        let mixed = set(Face::Serif, "x ⇒ A");
        let parts = set(Face::Serif, "x ")
            + set(Face::Inter, "⇒")
            + set(Face::Serif, " A");
        assert!(
            (mixed - parts).abs() < 0.5,
            "{mixed} against {parts}"
        );
        assert_eq!(Face::Serif.runs("a⇒b").len(), 3);
        assert_eq!(Face::Inter.runs("a⇒b").len(), 1);
    }

    #[test]
    fn heavier_is_wider() {
        let light = Line::new("Stepanova", 30.0, 400.0);
        let heavy = Line::new("Stepanova", 30.0, 700.0);
        assert!(heavy.width > light.width);
    }
}
