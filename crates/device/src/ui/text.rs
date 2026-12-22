//! # Text Module
//!
//! Type: Inter for the interface, and Literata, upright and italic, for
//! reading, at any weight of their variable axes; Literata's optical size
//! follows the type's size on the panel. A character Literata lacks and
//! Inter has, such as an arrow or a check mark, is set in Inter in its
//! place, and one neither has, such as ∈ or ℝ, in Noto Sans Math. Code is
//! in JetBrains Mono, without its ligatures: `!=` is two characters. All
//! four are SIL OFL 1.1, bundled with their licenses in `fonts/`. Text is
//! shaped with harfrust and drawn as glyph outlines from skrifa, unhinted,
//! as paths for tiny-skia to fill.

use harfrust::Buffer;
use harfrust::Feature;
use harfrust::ShapeOptions;
use harfrust::ShaperFont;
use harfrust::Tag;
use harfrust::shape;
use skrifa::DrawMemory;
use skrifa::GlyphId;
use skrifa::ScalerFont;
use skrifa::font::Font;
use skrifa::font::glyph::outline::PathSink;
use tiny_skia::Path;
use tiny_skia::PathBuilder;

use std::iter;
use std::sync::OnceLock;

/* CONSTANTS */

const INTER: &[u8] = include_bytes!("../../fonts/InterVariable.ttf");
const LITERATA: &[u8] = include_bytes!("../../fonts/Literata.ttf");
const ITALIC: &[u8] = include_bytes!("../../fonts/Literata-Italic.ttf");
const MONO: &[u8] = include_bytes!("../../fonts/JetBrainsMono.ttf");
const MATH: &[u8] = include_bytes!("../../fonts/NotoSansMath-Regular.ttf");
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
    /// Inter with every character told from every other, such as `l`, `I`
    /// and `1`, or `O` and `0`: its disambiguation set.
    Exact,
    /// Inter, the interface's.
    Inter,
    /// Noto Sans Math, for the symbols the others lack.
    Math,
    /// JetBrains Mono, for code: every character as wide as another.
    Mono,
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
    /// `weight`, the characters `face` lacks in the first face after it
    /// that has them (see [`Face::runs`]).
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
            .for_each(|(run, by)| match by == face {
                false => {
                    let font = by.instance(size, weight);
                    draw((by, &font), run, size, &mut sink);
                },
                true => draw((by, &font), run, size, &mut sink),
            });
        Line {
            path: sink.builder.finish(),
            descent: descent * scale,
            ascent: ascent * scale,
            width: sink.x,
        }
    }
}

impl Line {
    /// How wide `text` is in `face` at `size` pixels per em and weight
    /// `weight`, as [`Line::set`] sets it, without drawing it: the
    /// advances of its glyphs alone, each run in the face that sets it.
    pub(crate) fn measure(
        face: Face,
        text: &str,
        size: f32,
        weight: f32,
    ) -> f32 {
        face.runs(text)
            .into_iter()
            .map(|(run, by)| {
                let font = by.instance(size, weight);
                let scale = size / f32::from(font.units_per_em());
                glyphs((by, &font), run)
                    .iter()
                    .map(|(_, advance)| *advance as f32 * scale)
                    .sum::<f32>()
            })
            .sum()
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
            Face::Inter | Face::Exact | Face::Mono => vec![("wght", weight)],
            Face::Math => Vec::new(),
        };
        self.font()
            .instance_builder()
            .variations(axes)
            .build()
    }

    /// `text` in runs, each with the face that sets it: this face, where
    /// it has the characters; else the first after it that has them,
    /// Inter then Noto Sans Math; else this face, which draws its box.
    fn runs(self, text: &str) -> Vec<(&str, Face)> {
        let after: &[Face] = match self {
            Face::Italic | Face::Serif | Face::Mono => {
                &[Face::Inter, Face::Math]
            },
            Face::Inter | Face::Exact => &[Face::Math],
            Face::Math => &[],
        };
        let maps: Vec<(Face, _)> = iter::once(self)
            .chain(after.iter().copied())
            .map(|face| (face, face.font().charmap()))
            .collect();
        let by = |ch: char| {
            maps.iter()
                .find(|(_, map)| map.map_unicode(ch).is_some())
                .map_or(self, |(face, _)| *face)
        };
        let marks: Vec<(usize, usize, Face)> = text
            .char_indices()
            .map(|(at, ch)| (at, at + ch.len_utf8(), by(ch)))
            .collect();
        marks
            .chunk_by(|a, b| a.2 == b.2)
            .filter_map(|run| {
                let ((from, _, face), (_, to, _)) = (run.first()?, run.last()?);
                Some((&text[*from..*to], *face))
            })
            .collect()
    }

    fn font(self) -> &'static Font {
        static INTERS: OnceLock<Font> = OnceLock::new();
        static SERIFS: OnceLock<Font> = OnceLock::new();
        static ITALICS: OnceLock<Font> = OnceLock::new();
        static MATHS: OnceLock<Font> = OnceLock::new();
        static MONOS: OnceLock<Font> = OnceLock::new();
        let (cell, bytes) = match self {
            Face::Italic => (&ITALICS, ITALIC),
            Face::Serif => (&SERIFS, LITERATA),
            Face::Inter | Face::Exact => (&INTERS, INTER),
            Face::Math => (&MATHS, MATH),
            Face::Mono => (&MONOS, MONO),
        };
        cell.get_or_init(|| Font::new(bytes, 0).expect("a bundled font parses"))
    }
}

/// Shapes `text` in `font`, a face's, at `size` pixels per em, drawing its
/// outlines into `sink` from where its pen stands, and moving the pen past
/// them.
fn draw((face, font): (Face, &Font), text: &str, size: f32, sink: &mut Sink) {
    let scale = size / f32::from(font.units_per_em());
    let scaler = ScalerFont::unhinted(font.clone(), Some(size));
    glyphs((face, font), text)
        .into_iter()
        .for_each(|(glyph, advance)| {
            if let Some(outline) = scaler.outline(glyph) {
                let _ = outline.draw(DrawMemory::Scratch, &mut *sink);
            }
            sink.x += advance as f32 * scale;
        });
}

fn glyphs((face, font): (Face, &Font), text: &str) -> Vec<(GlyphId, i32)> {
    let shaper = ShaperFont::new(font);
    let mut buffer = Buffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    let apart = Feature::new(Tag::new(b"ss02"), 1, ..);
    let single = Feature::new(Tag::new(b"calt"), 0, ..);
    let features = match face {
        Face::Exact => &[apart][..],
        Face::Mono => &[single][..],
        _ => &[],
    };
    let options = ShapeOptions::new().features(features);
    if shape(&shaper, &mut buffer, options).is_err() {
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
    fn exact_type_tells_every_character_from_every_other() {
        let drawn = |face, text| Line::set(face, text, 40.0, 400.0).path;
        ["l", "I", "0"]
            .into_iter()
            .for_each(|text| {
                assert!(
                    drawn(Face::Exact, text) != drawn(Face::Inter, text),
                    "{text}"
                );
            });
        assert!(drawn(Face::Exact, "a") == drawn(Face::Inter, "a"));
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
    fn code_is_set_with_every_character_as_wide_and_none_joined() {
        let set = |text| Line::set(Face::Mono, text, 30.0, 400.0);
        assert_eq!(set("iiii").width, set("WWWW").width);
        assert_eq!(set("a != b").width, set("abcdef").width);
        let apart = set("!=").path.unwrap().len();
        let alone = |text| set(text).path.unwrap().len();
        assert_eq!(apart, alone("!") + alone("="), "two characters");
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
    fn what_neither_reading_face_has_noto_sans_math_sets() {
        let symbols = "∈∀∃ℝℕ";
        let runs = Face::Serif.runs(symbols);
        assert_eq!(runs, [(symbols, Face::Math)]);
        assert_eq!(Face::Inter.runs(symbols), [(symbols, Face::Math)]);
        let said = Face::Italic.runs("x ∈ A");
        let faces: Vec<Face> = said
            .iter()
            .map(|(_, face)| *face)
            .collect();
        assert_eq!(faces, [Face::Italic, Face::Math, Face::Italic]);
        let boxed = "中";
        assert_eq!(Face::Serif.runs(boxed), [(boxed, Face::Serif)]);
        let line = Line::set(Face::Serif, symbols, 30.0, 400.0);
        assert!(line.path.is_some() && line.width > 5.0 * 10.0);
    }

    #[test]
    fn a_measure_is_as_wide_as_the_line_it_would_set() {
        let texts = ["Stepanova", "x ⇒ A", "∀ ε ∈ ℝ", "中", ""];
        let faces = [Face::Serif, Face::Italic, Face::Inter, Face::Math];
        faces.into_iter().for_each(|face| {
            texts.into_iter().for_each(|text| {
                let set = Line::set(face, text, 30.0, 450.0).width;
                let measured = Line::measure(face, text, 30.0, 450.0);
                assert!((set - measured).abs() < 0.01, "{face:?} {text}");
            });
        });
    }

    #[test]
    fn heavier_is_wider() {
        let light = Line::new("Stepanova", 30.0, 400.0);
        let heavy = Line::new("Stepanova", 30.0, 700.0);
        assert!(heavy.width > light.width);
    }
}
