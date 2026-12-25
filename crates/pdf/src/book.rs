//! # Book Module
//!
//! PDF files, read with hayro: each page's size in page space (the crop box
//! after rotation, origin at the top left, y down), and a window of a page
//! rendered at a scale as opaque pixels on white, ready to copy into a
//! strip. Rendering a window rather than the page keeps memory bounded by
//! the window, whatever the zoom. A panic inside the engine, which a
//! malformed file can cause, is caught: the file reads as unreadable, or
//! the window as not rendered.

use hayro::RenderCache;
use hayro::RenderSettings;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::Affine;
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
use stepanova_core::path::Heading;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Deref;
use std::panic::AssertUnwindSafe;
use std::panic::RefUnwindSafe;
use std::panic::catch_unwind;
use std::sync::Arc;
use tiny_skia::Pixmap as Sheet;

use crate::flat;
use crate::outline;
use crate::outline::Lead;
use crate::text;
use crate::text::Layer;

/* CONSTANTS */

const BP: f64 = 65_536.0;
const EDGE: f32 = 4096.0;

/* API STRUCTURES */

/// A file's bytes, from wherever they are kept: mapped from the store, or
/// held in memory. They are shared between threads, and stay whole if a
/// reader panics.
pub struct Bytes(Box<dyn AsRef<[u8]> + Send + Sync + RefUnwindSafe>);

/// A PDF file, parsed.
pub struct Book {
    bytes: Arc<Bytes>,
    media: Hash,
    pdf: Pdf,
}

/// A book's pages being rendered one after another, sharing the fonts and
/// glyphs they decode, so each is decoded once per book, not once per page.
pub struct Press<'a> {
    cache: RenderCache<'a>,
    book: &'a Book,
    /// Whether each page asked for so far can be drawn at all.
    ends: RefCell<HashMap<usize, bool>>,
}

/// A window of a page's pixels.
pub struct Bitmap {
    /// The fraction of a pixel the page was moved by.
    pub shift: (f32, f32),
    /// They, row by row.
    pub pixels: Vec<u32>,
    /// How many across and down.
    pub size: (i32, i32),
    /// Its top left, from the page's.
    pub at: (i32, i32),
}

/* IMPLEMENTATIONS */

impl Bitmap {
    /// The pixels as an opaque sheet to draw or encode.
    pub fn sheet(&self) -> Option<Sheet> {
        let (w, h) = (
            self.size.0.max(0) as u32,
            self.size.1.max(0) as u32,
        );
        let mut sheet = Sheet::new(w, h)?;
        sheet
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&self.pixels)
            .for_each(|(px, rgb)| {
                let [b, g, r, _] = rgb.to_le_bytes();
                px.copy_from_slice(&[r, g, b, 255]);
            });
        Some(sheet)
    }
}

impl Bytes {
    /// The bytes of `source`, to share between threads.
    pub fn new<S>(source: S) -> Arc<Self>
    where
        S: AsRef<[u8]> + Send + Sync + RefUnwindSafe + 'static,
    {
        Arc::new(Self(Box::new(source)))
    }
}

impl Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        (*self.0).as_ref()
    }
}

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl Book {
    /// The PDF in `bytes`, stored as `media`, unless it cannot be read or
    /// has no pages.
    pub fn open(bytes: Arc<Bytes>, media: Hash) -> Option<Self> {
        let data = Arc::clone(&bytes);
        let pdf = catch_unwind(move || Pdf::new(data).ok()).ok()??;
        let pages = catch_unwind(AssertUnwindSafe(|| pdf.pages().len()));
        (pages.unwrap_or(0) > 0).then_some(Self { bytes, media, pdf })
    }

    /// The outline, in reading order, or nothing if it cannot be read.
    pub fn outline(&self) -> Vec<Heading> {
        self.entries()
            .into_iter()
            .map(|(entry, _)| entry)
            .collect()
    }

    /// The page each entry of the outline leads to, if any, and where on it.
    pub fn starts(&self) -> Vec<Option<(u32, Point)>> {
        self.entries()
            .into_iter()
            .map(|(entry, spot)| Some((entry.at?, spot)))
            .collect()
    }

    /// The links on each page, or none if they cannot be read.
    pub fn leads(&self) -> Vec<Vec<Lead>> {
        catch_unwind(AssertUnwindSafe(|| outline::leads(&self.pdf)))
            .unwrap_or_default()
    }

    /// The hash the store keeps the file under.
    pub fn media(&self) -> Hash {
        self.media
    }

    /// The file's bytes.
    pub fn bytes(&self) -> Arc<Bytes> {
        Arc::clone(&self.bytes)
    }

    /// The file, with what the annotations on its pages look like drawn by the
    /// pages themselves; none if there are none, or it cannot be done.
    pub fn flat(&self) -> Option<Vec<u8>> {
        let flat = || flat::flat(&self.bytes, &self.pdf);
        catch_unwind(AssertUnwindSafe(flat)).ok()?
    }

    /// Page `n`'s text, unless it cannot be read.
    pub fn text(&self, n: usize) -> Option<Layer> {
        let read = || text::read(self.pdf.pages().get(n)?);
        catch_unwind(AssertUnwindSafe(read)).ok()?
    }

    /// How many pages it has.
    pub fn count(&self) -> usize {
        self.pdf.pages().len()
    }

    /// Each page's width and height in page space.
    pub fn sizes(&self) -> Vec<(Sp, Sp)> {
        self.pdf
            .pages()
            .iter()
            .map(size)
            .collect()
    }

    /// All of page `n`, in its space, if it can be read.
    pub fn area(&self, n: usize) -> Option<Rect> {
        let page = self.pdf.pages().get(n)?;
        let (x, y) = catch_unwind(AssertUnwindSafe(|| size(page))).ok()?;
        let (min, max) = (Point::default(), Point::new(x, y));
        Some(Rect { min, max })
    }

    /// The window `(x, y, w, h)` of page `n` rendered at `scale` pixels per
    /// point, `(x, y)` from the page's top left pixel, with the page moved
    /// by `shift`, a fraction of a pixel, so its pixels fall where strokes
    /// on it do.
    pub fn render(
        &self,
        n: usize,
        scale: f32,
        window: (i32, i32, i32, i32),
        shift: (f32, f32),
    ) -> Option<Bitmap> {
        self.press()
            .render(n, scale, window, shift)
    }

    /// What page `n` shows within `region`, in the page's space, at `scale`
    /// pixels per point, or less so that no edge is longer than 4,096
    /// pixels.
    pub fn picture(&self, n: usize, region: Rect, scale: f32) -> Option<Sheet> {
        let points = |sp: Sp| sp.0 as f32 / BP as f32;
        let wide = points(region.max.x - region.min.x);
        let tall = points(region.max.y - region.min.y);
        let scale = scale.min(EDGE / wide.max(tall).max(1.0));
        let px = |v: f32| (v * scale).round() as i32;
        let (x, y) = (px(points(region.min.x)), px(points(region.min.y)));
        let (w, h) = (px(wide).max(1), px(tall).max(1));
        self.render(n, scale, (x, y, w, h), (0.0, 0.0))?
            .sheet()
    }

    /// A press for rendering its pages one after another.
    pub fn press(&self) -> Press<'_> {
        Press {
            cache: RenderCache::new(),
            ends: RefCell::default(),
            book: self,
        }
    }
}

impl Press<'_> {
    /// As [`Book::area`].
    pub fn area(&self, n: usize) -> Option<Rect> {
        self.book.area(n)
    }

    /// As [`Book::render`], with the fonts and glyphs decoded for earlier
    /// pages at hand.
    pub fn render(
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

/* Utilities for Press */

impl Press<'_> {
    fn draw(
        &self,
        n: usize,
        scale: f32,
        window: (i32, i32, i32, i32),
        shift: (f32, f32),
    ) -> Option<Bitmap> {
        let page = self.book.pdf.pages().get(n)?;
        let mut ends = self.ends.borrow_mut();
        if !*ends
            .entry(n)
            .or_insert_with(|| text::ends(page))
        {
            return None;
        }
        let (x, y, w, h) = window;
        let side = |v: i32| {
            u16::try_from(v)
                .ok()
                .filter(|v| *v > 0)
        };
        let (width, height) = (side(w)?, side(h)?);
        let mut ctx = RenderContext::new(width, height);
        let offset = Affine::translate((
            f64::from(shift.0) - f64::from(x),
            f64::from(shift.1) - f64::from(y),
        ));
        let zoom = Affine::scale(f64::from(scale));
        let transform = offset
            * zoom
            * page
                .initial_transform(true)
                .to_kurbo();
        render_into(
            page,
            &self.cache,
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
        let size = (i32::from(width), i32::from(height));
        let pixels = pixmap
            .data_as_u8_slice()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                let rgb = |c: u8, shift: u32| u32::from(c) << shift;
                0xff00_0000 | rgb(p[0], 16) | rgb(p[1], 8) | rgb(p[2], 0)
            })
            .collect();
        Some(Bitmap {
            at: (x, y),
            pixels,
            shift,
            size,
        })
    }
}

/* Utilities for Book */

impl Book {
    /// The entries of the outline, or none if it cannot be read.
    fn entries(&self) -> Vec<outline::Entry> {
        catch_unwind(AssertUnwindSafe(|| outline::read(&self.pdf)))
            .unwrap_or_default()
    }
}

/// How wide and high `page` is.
fn size(page: &Page<'_>) -> (Sp, Sp) {
    let (w, h) = page.render_dimensions();
    (sp(w), sp(h))
}

/// A length in points, in sp, rounded half away from zero.
pub(crate) fn sp(points: f32) -> Sp {
    Sp((f64::from(points) * BP).round() as i64)
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::pack::letter;
    use crate::pack::patterned;
    use crate::pack::sheets;
    use crate::pack::stamped;
    use crate::pack::swelling;

    #[test]
    fn a_window_renders_exactly_its_part_of_the_page() {
        let bytes = Bytes::new(letter(2));
        let book = Book::open(bytes, Hash::of(b"letter")).unwrap();
        assert_eq!(book.count(), 2);
        assert_eq!(
            book.sizes()[1],
            (Sp(612 * 65_536), Sp(792 * 65_536))
        );
        let raster = book
            .render(0, 1.0, (100, 492, 50, 40), (0.0, 0.0))
            .unwrap();
        assert_eq!((raster.size, raster.at), ((50, 40), (100, 492)));
        assert_eq!(raster.pixels.len(), 2000);
        let dark = raster
            .pixels
            .iter()
            .all(|p| p & 0xff_ffff < 0x10_1010);
        assert!(dark, "the square fills that window");
        assert!(
            book.render(0, 1.0, (0, 0, 0, 10), (0.0, 0.0))
                .is_none()
        );
    }

    #[test]
    fn a_region_of_a_page_is_pictured_no_wider_than_the_cap() {
        let bytes = Bytes::new(letter(1));
        let book = Book::open(bytes, Hash::of(b"letter")).unwrap();
        let point = |x: i64, y: i64| Point::new(Sp(x * 65_536), Sp(y * 65_536));
        let region = Rect {
            min: point(100, 492),
            max: point(150, 532),
        };
        let sheet = book
            .picture(0, region, 2.0)
            .unwrap();
        assert_eq!((sheet.width(), sheet.height()), (100, 80));
        let dark = sheet
            .pixels()
            .iter()
            .all(|p| p.red() < 0x10);
        assert!(dark, "the square, as the page shows it");
        let strip = Rect {
            min: point(100, 492),
            max: point(150, 493),
        };
        let wide = book
            .picture(0, strip, 100.0)
            .unwrap();
        assert_eq!(wide.width(), 4096, "capped");
    }

    #[test]
    fn a_page_too_tall_for_the_engine_never_takes_the_app_down() {
        let bytes = Bytes::new(sheets(1, (40, 14_400)));
        let book = Book::open(bytes, Hash::of(b"tall")).unwrap();
        let deep = book.render(0, 8.6, (0, 120_000, 345, 460), (0.0, 0.0));
        let top = book.render(0, 8.6, (0, 0, 345, 460), (0.0, 0.0));
        assert!(top.is_some() || deep.is_none());
    }

    #[test]
    fn a_page_made_to_be_drawn_for_ever_is_not_drawn_and_the_others_are() {
        let bytes = Bytes::new(swelling("Rivers end."));
        let book = Book::open(bytes, Hash::of(b"swelling")).unwrap();
        let window = (0, 0, 60, 80);
        let press = book.press();
        [false, true]
            .iter()
            .for_each(|again| {
                let drawn = press.render(1, 0.1, window, (0.0, 0.0));
                assert!(drawn.is_none(), "asked again: {again}");
            });
        let drawn = press.render(0, 0.1, window, (0.0, 0.0));
        assert!(drawn.is_some());
        assert_eq!(book.text(1), None);
        let said: String = book
            .text(0)
            .unwrap()
            .text
            .into_iter()
            .collect();
        assert_eq!(said, "Rivers end.");
    }

    /// Whether the page of the file of `bytes` is drawn.
    fn drawn(bytes: Vec<u8>) -> bool {
        let book = Book::open(Bytes::new(bytes), Hash::of(b"one")).unwrap();
        book.render(0, 0.1, (0, 0, 60, 80), (0.0, 0.0))
            .is_some()
    }

    #[test]
    fn a_page_of_patterns_made_of_patterns_is_not_drawn() {
        assert!(drawn(patterned(2)), "a few within another");
        assert!(!drawn(patterned(7)), "too many marks");
        assert!(!drawn(patterned(12)), "too deep");
    }

    #[test]
    fn a_page_is_drawn_by_what_its_glyphs_and_images_cost() {
        let image = |side: u32, data: &str| {
            format!(
                "q 1000 0 0 1000 0 0 cm BI /W {side} /H {side} /IM true \
                 /BPC 1 /D [1 0] ID {data} EI Q"
            )
        };
        let small = image(8, "\x18<f~~f<\x18");
        assert!(
            drawn(stamped(25_000, &small)),
            "a scan's many letters"
        );
        let marks = "0 0 9 9 re f ".repeat(1_000);
        assert!(
            !drawn(stamped(25_000, &marks)),
            "each of many marks"
        );
        assert!(
            !drawn(stamped(20, &image(20_000, "x"))),
            "too large"
        );
        let own = "BT /F 9 Tf (a) Tj ET";
        assert!(
            !drawn(stamped(20, own)),
            "a letter that draws itself"
        );
    }
}
