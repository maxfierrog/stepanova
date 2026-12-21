//! # PDF Module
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
use hayro::kurbo::Affine;
use hayro::render_into;
use hayro::vello_cpu::Pixmap;
use hayro::vello_cpu::RasterizerSettings;
use hayro::vello_cpu::RenderContext;
use hayro::vello_cpu::Resources;
use hayro::vello_cpu::TargetInit;
use hayro::vello_cpu::color::palette::css::WHITE;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::Hash;

use std::ops::Deref;
use std::panic::AssertUnwindSafe;
use std::panic::RefUnwindSafe;
use std::panic::catch_unwind;
use std::sync::Arc;
use tiny_skia::Pixmap as Sheet;

use crate::reader::outline;
use crate::reader::outline::Heading;
use crate::reader::text;
use crate::reader::text::Layer;

/* CONSTANTS */

const BP: f64 = 65_536.0;
const EDGE: f32 = 4096.0;

/* API STRUCTURES */

/// A file's bytes, from wherever they are kept: mapped from the store, or
/// held in memory. They are shared between threads, and stay whole if a
/// reader panics.
pub(crate) struct Bytes(Box<dyn AsRef<[u8]> + Send + Sync + RefUnwindSafe>);

/// A PDF file, parsed.
pub(crate) struct Book {
    bytes: Arc<Bytes>,
    media: Hash,
    pdf: Pdf,
}

/// A book's pages being rendered one after another, sharing the fonts and
/// glyphs they decode, so each is decoded once per book, not once per page.
pub(crate) struct Press<'a> {
    cache: RenderCache<'a>,
    book: &'a Book,
}

/// A window of a page's pixels, row by row: `size` pixels whose top left is
/// `at` from the page's top left.
pub(crate) struct Bitmap {
    pub(crate) shift: (f32, f32),
    pub(crate) pixels: Vec<u32>,
    pub(crate) size: (i32, i32),
    pub(crate) at: (i32, i32),
}

/* IMPLEMENTATIONS */

impl Bitmap {
    /// The pixels as an opaque sheet to draw or encode.
    pub(crate) fn sheet(&self) -> Option<Sheet> {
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
    pub(crate) fn new<S>(source: S) -> Arc<Self>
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
    pub(crate) fn open(bytes: Arc<Bytes>, media: Hash) -> Option<Self> {
        let data = Arc::clone(&bytes);
        let pdf = catch_unwind(move || Pdf::new(data).ok()).ok()??;
        let pages = catch_unwind(AssertUnwindSafe(|| pdf.pages().len()));
        (pages.unwrap_or(0) > 0).then_some(Self { bytes, media, pdf })
    }

    /// The outline, in reading order, or nothing if it cannot be read.
    pub(crate) fn outline(&self) -> Vec<Heading> {
        catch_unwind(AssertUnwindSafe(|| outline::read(&self.pdf)))
            .unwrap_or_default()
    }

    /// The hash the store keeps the file under.
    pub(crate) fn media(&self) -> Hash {
        self.media
    }

    /// The file's bytes.
    pub(crate) fn bytes(&self) -> Arc<Bytes> {
        Arc::clone(&self.bytes)
    }

    /// Page `n`'s text, or none if it cannot be read.
    pub(crate) fn text(&self, n: usize) -> Layer {
        let read = || Some(text::read(self.pdf.pages().get(n)?));
        catch_unwind(AssertUnwindSafe(read))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// How many pages it has.
    pub(crate) fn len(&self) -> usize {
        self.pdf.pages().len()
    }

    /// Each page's width and height in page space.
    pub(crate) fn sizes(&self) -> Vec<(Sp, Sp)> {
        self.pdf
            .pages()
            .iter()
            .map(|page| {
                let (w, h) = page.render_dimensions();
                (sp(w), sp(h))
            })
            .collect()
    }

    /// The window `(x, y, w, h)` of page `n` rendered at `scale` pixels per
    /// point, `(x, y)` from the page's top left pixel, with the page moved
    /// by `shift`, a fraction of a pixel, so its pixels fall where strokes
    /// on it do.
    pub(crate) fn render(
        &self,
        n: usize,
        scale: f32,
        window: (i32, i32, i32, i32),
        shift: (f32, f32),
    ) -> Option<Bitmap> {
        self.press()
            .render(n, scale, window, shift)
    }

    /// The PNG of what page `n` shows within `region`, in the page's space,
    /// at `scale` pixels per point, or less so that no edge is longer than
    /// 4,096 pixels: its bytes, and the image they encode.
    pub(crate) fn png(
        &self,
        n: usize,
        region: Rect,
        scale: f32,
    ) -> Option<(Vec<u8>, Sheet)> {
        let points = |sp: Sp| sp.0 as f32 / BP as f32;
        let wide = points(Sp(region.max.x.0 - region.min.x.0));
        let tall = points(Sp(region.max.y.0 - region.min.y.0));
        let scale = scale.min(EDGE / wide.max(tall).max(1.0));
        let px = |v: f32| (v * scale).round() as i32;
        let (x, y) = (px(points(region.min.x)), px(points(region.min.y)));
        let (w, h) = (px(wide).max(1), px(tall).max(1));
        let bitmap = self.render(n, scale, (x, y, w, h), (0.0, 0.0))?;
        let sheet = bitmap.sheet()?;
        let png = sheet.encode_png().ok()?;
        Some((png, sheet))
    }

    /// A press for rendering its pages one after another.
    pub(crate) fn press(&self) -> Press<'_> {
        Press {
            cache: RenderCache::new(),
            book: self,
        }
    }
}

impl Press<'_> {
    /// As [`Book::render`], with the fonts and glyphs decoded for earlier
    /// pages at hand.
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

/// The file of `doc`, if it is a PDF.
pub(crate) fn media(doc: &Doc) -> Option<Hash> {
    match doc.body(GlyphID::ROOT)? {
        Body::Pdf(pdf) => Some(pdf.media),
        _ => None,
    }
}

/// A length in points, in sp, rounded half away from zero.
fn sp(points: f32) -> Sp {
    Sp((f64::from(points) * BP).round() as i64)
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use stepanova_core::geom::Point;

    /// A PDF of `pages` Letter pages, each with a filled square.
    pub(crate) fn letter(pages: usize) -> Vec<u8> {
        sheets(pages, (612, 792))
    }

    /// A PDF of `pages` pages of `size` points, each with a filled square.
    fn sheets(pages: usize, size: (u32, u32)) -> Vec<u8> {
        document(pages, size, "", &[])
    }

    /// A PDF of `pages` pages of `size` points, each with a filled square,
    /// with `catalog` added to its catalog and `extra` objects numbered
    /// from just after the pages.
    pub(crate) fn document(
        pages: usize,
        size: (u32, u32),
        catalog: &str,
        extra: &[&str],
    ) -> Vec<u8> {
        let (w, h) = size;
        let content = "0 g 100 100 200 200 re f";
        let mut objects = vec![
            format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"),
            String::new(),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
        ];
        let kids: Vec<String> = (0..pages)
            .map(|n| {
                objects.push(format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] \
                     /Contents 3 0 R >>"
                ));
                format!("{} 0 R", 4 + n)
            })
            .collect();
        objects[1] = format!(
            "<< /Type /Pages /Kids [{}] /Count {pages} >>",
            kids.join(" ")
        );
        objects.extend(
            extra
                .iter()
                .map(|o| (*o).to_owned()),
        );
        file(&objects)
    }

    /// A one-page Letter PDF drawing `content`, with Helvetica as `/F1`.
    pub(crate) fn page(content: &str) -> Vec<u8> {
        sheet(content, "")
    }

    /// As [`page`], with `extra` added to the page's dictionary.
    pub(crate) fn sheet(content: &str, extra: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
                 /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R \
                 {extra} >>"
            ),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        file(&objects)
    }

    /// A Letter PDF with one page per item of `contents`, each drawn with
    /// Helvetica as `/F1`.
    pub(crate) fn pages(contents: &[&str]) -> Vec<u8> {
        let kids: Vec<String> = (0..contents.len())
            .map(|n| format!("{} 0 R", 4 + 2 * n))
            .collect();
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            format!(
                "<< /Type /Pages /Kids [{}] /Count {} >>",
                kids.join(" "),
                contents.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        contents
            .iter()
            .enumerate()
            .for_each(|(n, content)| {
                objects.push(format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
                 /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
                    5 + 2 * n
                ));
                objects.push(format!(
                    "<< /Length {} >>\nstream\n{content}\nendstream",
                    content.len()
                ));
            });
        file(&objects)
    }

    /// A PDF file of `objects`, numbered from 1, the first its catalog.
    fn file(objects: &[String]) -> Vec<u8> {
        let mut body = b"%PDF-1.4\n".to_vec();
        let offsets: Vec<usize> = objects
            .iter()
            .enumerate()
            .map(|(n, object)| {
                let at = body.len();
                let text = format!("{} 0 obj\n{object}\nendobj\n", n + 1);
                body.extend(text.as_bytes());
                at
            })
            .collect();
        let xref = body.len();
        let count = objects.len() + 1;
        let mut table = format!("xref\n0 {count}\n0000000000 65535 f \n");
        offsets
            .iter()
            .for_each(|at| table.push_str(&format!("{at:010} 00000 n \n")));
        let trailer = format!("<< /Size {count} /Root 1 0 R >>");
        table.push_str(&format!(
            "trailer\n{trailer}\nstartxref\n{xref}\n%%EOF\n"
        ));
        body.extend(table.as_bytes());
        body
    }

    #[test]
    fn a_window_renders_exactly_its_part_of_the_page() {
        let bytes = Bytes::new(letter(2));
        let book = Book::open(bytes, Hash::of(b"letter")).unwrap();
        assert_eq!(book.len(), 2);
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
    fn a_region_of_a_page_encodes_as_a_png_no_wider_than_the_cap() {
        let bytes = Bytes::new(letter(1));
        let book = Book::open(bytes, Hash::of(b"letter")).unwrap();
        let point = |x: i64, y: i64| Point::new(Sp(x * 65_536), Sp(y * 65_536));
        let region = Rect {
            min: point(100, 492),
            max: point(150, 532),
        };
        let (png, image) = book.png(0, region, 2.0).unwrap();
        let px = (image.width(), image.height());
        assert_eq!(px, (100, 80));
        let sheet = Sheet::decode_png(&png).unwrap();
        assert_eq!((sheet.width(), sheet.height()), px);
        let dark = sheet
            .pixels()
            .iter()
            .all(|p| p.red() < 0x10);
        assert!(dark, "the square, as the page shows it");
        let strip = Rect {
            min: point(100, 492),
            max: point(150, 493),
        };
        let (_, wide) = book.png(0, strip, 100.0).unwrap();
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
}
