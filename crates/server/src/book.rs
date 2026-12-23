//! # Book Module
//!
//! PDFs as the agent reads them: each page's text, its characters in the
//! order the page draws them, with a line's end and a gap between words
//! told by where they sit; and the picture of any part of a page, as sharp as
//! asked, on white. A panic
//! inside the engine, which a malformed file can cause, is caught: the file
//! reads as unreadable, or the page as blank. The device reads the same
//! text, by the same rules, with where each character sits (its reader's
//! text module).

use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::sync::Arc;
use std::sync::Mutex;

use hayro::RenderCache;
use hayro::RenderSettings;
use hayro::hayro_interpret::BlendMode;
use hayro::hayro_interpret::ClipPath;
use hayro::hayro_interpret::Context;
use hayro::hayro_interpret::Device;
use hayro::hayro_interpret::DrawMode;
use hayro::hayro_interpret::DrawProps;
use hayro::hayro_interpret::Image;
use hayro::hayro_interpret::ImageDrawProps;
use hayro::hayro_interpret::InterpreterCache;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::SoftMask;
use hayro::hayro_interpret::font::Glyph;
use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::interpret_page;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::Affine;
use hayro::kurbo::BezPath;
use hayro::kurbo::Rect as Frame;
use hayro::render_into;
use hayro::vello_cpu::Pixmap;
use hayro::vello_cpu::RasterizerSettings;
use hayro::vello_cpu::RenderContext;
use hayro::vello_cpu::Resources;
use hayro::vello_cpu::TargetInit;
use hayro::vello_cpu::color::palette::css::WHITE;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::hash::Hash;
use tiny_skia::Pixmap as Sheet;

use crate::locked;

/* CONSTANTS */

const CHARS: usize = 200_000;
const ADVANCE: f64 = 500.0;
const DESCENT: f64 = -200.0;
const ASCENT: f64 = 800.0;
const SPACE: f64 = 0.15;
const BP: f64 = 65_536.0;

/* API STRUCTURES */

/// A PDF, parsed, with the text of the pages read so far.
pub(crate) struct Book {
    texts: Mutex<HashMap<usize, Arc<str>>>,
    media: Hash,
    pdf: Pdf,
}

/* STRUCTURES */

/// The characters a page draws, with their boxes, in drawing order.
#[derive(Default)]
struct Reading {
    glyphs: Vec<(char, Frame)>,
}

/* IMPLEMENTATIONS */

impl Book {
    /// The PDF in `bytes`, stored as `media`, unless it cannot be read or
    /// has no pages.
    pub(crate) fn open(bytes: Vec<u8>, media: Hash) -> Option<Self> {
        let data = Arc::new(bytes);
        let pdf = catch_unwind(move || Pdf::new(data).ok()).ok()??;
        let pages = catch_unwind(AssertUnwindSafe(|| pdf.pages().len()));
        let texts = Mutex::default();
        (pages.unwrap_or(0) > 0).then_some(Self { texts, media, pdf })
    }

    /// The hash its file is stored under.
    pub(crate) fn media(&self) -> Hash {
        self.media
    }

    /// How many pages it has.
    pub(crate) fn len(&self) -> usize {
        self.pdf.pages().len()
    }

    /// Page `n`'s text, blank if it cannot be read.
    pub(crate) fn text(&self, n: usize) -> Arc<str> {
        if let Some(text) = locked(&self.texts).get(&n) {
            return Arc::clone(text);
        }
        let read = || self.pdf.pages().get(n).map(text);
        let text: Arc<str> = catch_unwind(AssertUnwindSafe(read))
            .ok()
            .flatten()
            .unwrap_or_default()
            .into();
        locked(&self.texts).insert(n, Arc::clone(&text));
        text
    }

    /// All of page `n`, in its space.
    pub(crate) fn area(&self, n: usize) -> Option<Rect> {
        let page = self.pdf.pages().get(n)?;
        let size = || page.render_dimensions();
        let (wide, high) = catch_unwind(AssertUnwindSafe(size)).ok()?;
        let sp = |side: f32| Sp((f64::from(side) * BP).round() as i64);
        Some(Rect {
            max: Point::new(sp(wide), sp(high)),
            min: Point::default(),
        })
    }

    /// The picture of `area` of page `n`, `scale` pixels to the point.
    pub(crate) fn picture(
        &self,
        n: usize,
        area: Rect,
        scale: f64,
    ) -> Option<Sheet> {
        let page = self.pdf.pages().get(n)?;
        let draw = || picture(page, area, scale);
        catch_unwind(AssertUnwindSafe(draw)).ok()?
    }
}

impl<'a> Device<'a> for Reading {
    fn draw_glyph_run(
        &mut self,
        run: &GlyphRun<'_, 'a>,
        props: DrawProps<'a>,
        _: &DrawMode,
    ) {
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
                let text = match glyph.as_unicode() {
                    Some(BfString::Char(c)) => c.to_string(),
                    Some(BfString::String(s)) => s,
                    None => String::new(),
                };
                self.take(&text, frame);
            });
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}

    fn push_clip_path(&mut self, _: &ClipPath) {}

    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }

    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}

    fn pop_clip(&mut self) {}

    fn pop_transparency_group(&mut self) {}
}

/* Utilities for Reading */

impl Reading {
    /// Takes the characters of one glyph drawn in `frame`, sharing its
    /// width between them, up to the page's limit.
    fn take(&mut self, text: &str, frame: Frame) {
        let count = text.chars().count();
        let room = CHARS.saturating_sub(self.glyphs.len());
        let share = frame.width() / count.max(1) as f64;
        let glyphs = text
            .chars()
            .take(room)
            .enumerate()
            .map(|(n, c)| {
                let x = frame.x0 + share * n as f64;
                (c, Frame::new(x, frame.y0, x + share, frame.y1))
            });
        self.glyphs.extend(glyphs);
    }
}

/* Utilities for Book */

/// The text of `page`, but for what lies off it.
fn text(page: &Page<'_>) -> String {
    let cache = InterpreterCache::new();
    let (w, h) = page.render_dimensions();
    let frame = Frame::new(0.0, 0.0, f64::from(w), f64::from(h));
    let transform = page
        .initial_transform(true)
        .to_kurbo();
    let settings = InterpreterSettings::default();
    let xref = page.xref();
    let mut context = Context::new(transform, frame, &cache, xref, settings);
    let mut reading = Reading::default();
    interpret_page(page, &mut context, &mut reading);
    let meets = |g: &Frame| {
        g.x0 <= frame.x1
            && g.x1 >= frame.x0
            && g.y0 <= frame.y1
            && g.y1 >= frame.y0
    };
    let mut last: Option<Frame> = None;
    reading
        .glyphs
        .into_iter()
        .filter(|(_, glyph)| meets(glyph))
        .fold(String::new(), |mut text, (c, glyph)| {
            let glyph = glyph.intersect(frame);
            let parted = |last| spaced(last, glyph) && c != ' ';
            match last.replace(glyph) {
                Some(last) if breaks(last, glyph) => text.push('\n'),
                Some(last) if parted(last) && !text.ends_with(' ') => {
                    text.push(' ');
                },
                _ => {},
            }
            text.push(c);
            text
        })
}

/// The picture of `area` of `page`, `scale` pixels to the point.
fn picture(page: &Page<'_>, area: Rect, scale: f64) -> Option<Sheet> {
    let pt = |side: Sp| side.0 as f64 / BP;
    let px = |from: Sp, to: Sp| {
        (pt(to - from) * scale)
            .round()
            .max(1.0) as u16
    };
    let width = px(area.min.x, area.max.x);
    let height = px(area.min.y, area.max.y);
    let mut ctx = RenderContext::new(width, height);
    let transform = Affine::scale(scale)
        * Affine::translate((-pt(area.min.x), -pt(area.min.y)))
        * page
            .initial_transform(true)
            .to_kurbo();
    render_into(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &mut ctx,
        transform,
    );
    ctx.flush();
    let mut pixmap = Pixmap::new(width, height);
    let settings = RasterizerSettings {
        target_init: TargetInit::Clear(WHITE),
        ..RasterizerSettings::default()
    };
    ctx.render_with(&mut pixmap, &mut Resources::default(), settings);
    let mut sheet = Sheet::new(width.into(), height.into())?;
    sheet
        .data_mut()
        .copy_from_slice(pixmap.data_as_u8_slice());
    Some(sheet)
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

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    /// A PDF with a Letter page for each of `texts`, each line of it set
    /// in Helvetica down the page.
    pub(crate) fn printed(texts: &[&str]) -> Vec<u8> {
        let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";
        let kids: Vec<String> = (0..texts.len())
            .map(|n| format!("{} 0 R", 4 + 2 * n))
            .collect();
        let pages = texts
            .iter()
            .enumerate()
            .flat_map(|(n, text)| {
                let lines: String = text
                    .lines()
                    .map(|line| format!("({line}) Tj 0 -16 Td "))
                    .collect();
                let drawn = format!("BT /F1 12 Tf 72 700 Td {lines}ET");
                [
                    format!(
                        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
                     /Resources << /Font << /F1 3 0 R >> >> \
                     /Contents {} 0 R >>",
                        5 + 2 * n
                    ),
                    format!(
                        "<< /Length {} >>\nstream\n{drawn}\nendstream",
                        drawn.len()
                    ),
                ]
            });
        let objects: Vec<String> = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            format!(
                "<< /Type /Pages /Kids [{}] /Count {} >>",
                kids.join(" "),
                texts.len()
            ),
            font.to_owned(),
        ]
        .into_iter()
        .chain(pages)
        .collect();
        let mut file = "%PDF-1.7\n".to_owned();
        let starts: Vec<usize> = objects
            .iter()
            .enumerate()
            .map(|(n, object)| {
                let start = file.len();
                file += &format!("{} 0 obj\n{object}\nendobj\n", n + 1);
                start
            })
            .collect();
        let size = objects.len() + 1;
        let xref = file.len();
        file += &format!("xref\n0 {size}\n0000000000 65535 f \n");
        starts
            .iter()
            .for_each(|start| file += &format!("{start:010} 00000 n \n"));
        file += &format!(
            "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n\
             %%EOF\n"
        );
        file.into_bytes()
    }

    #[test]
    fn a_page_reads_as_text_and_as_a_picture() {
        let bytes = printed(&["Outer measure\nis subadditive", "Two"]);
        let book = Book::open(bytes, Hash::of(b"book")).unwrap();
        assert_eq!(book.len(), 2);
        assert_eq!(&*book.text(0), "Outer measure\nis subadditive");
        assert_eq!(&*book.text(1), "Two");
        assert_eq!(&*book.text(7), "", "no such page");
        let area = book.area(0).unwrap();
        assert_eq!(area.max, Point::new(Sp(612 << 16), Sp(792 << 16)));
        let dark = |area: Rect, scale: f64| {
            let sheet = book
                .picture(0, area, scale)
                .unwrap();
            let dark = |p: &&[u8]| p[0] < 128;
            let count = sheet
                .data()
                .chunks(4)
                .filter(dark)
                .count();
            ((sheet.width(), sheet.height()), count)
        };
        let (size, small) = dark(area, 1.0);
        assert_eq!(size, (612, 792));
        let (_, large) = dark(area, 2.0);
        assert!(
            large > 3 * small && small > 0,
            "{small}, then {large}"
        );
        let at = |x: i64, y: i64| Point::new(Sp(x << 16), Sp(y << 16));
        let half = |top: i64| Rect {
            max: at(612, top + 396),
            min: at(0, top),
        };
        let ((_, high), above) = dark(half(0), 2.0);
        assert_eq!((high, above), (792, large), "all of it is above");
        assert_eq!(dark(half(396), 2.0).1, 0, "and none below");
        assert!(book.area(7).is_none());
        assert!(Book::open(b"%PDF-1.7".to_vec(), Hash::of(b"")).is_none());
    }
}
