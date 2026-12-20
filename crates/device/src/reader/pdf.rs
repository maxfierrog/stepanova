//! # PDF Module
//!
//! PDF files, read with hayro: each page's size in page space (the crop box
//! after rotation, origin at the top left, y down), and a page rendered at a
//! scale as opaque pixels on white, ready to copy into a strip.

use hayro::PixmapSettings;
use hayro::RenderCache;
use hayro::RenderSettings;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::render;
use hayro::vello_cpu::color::palette::css::WHITE;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::Hash;

use std::sync::Arc;

/* CONSTANTS */

const BP: f64 = 65_536.0;

/* API STRUCTURES */

/// A PDF file, parsed.
pub(crate) struct Book {
    bytes: Arc<Vec<u8>>,
    media: Hash,
    pdf: Pdf,
}

/// A page's pixels, row by row.
pub(crate) struct Raster {
    pub(crate) pixels: Vec<u32>,
    pub(crate) size: (i32, i32),
}

/* IMPLEMENTATIONS */

impl Book {
    /// The PDF in `bytes`, stored as `media`, unless it cannot be read or
    /// has no pages.
    pub(crate) fn open(bytes: Arc<Vec<u8>>, media: Hash) -> Option<Self> {
        let pdf = Pdf::new(Arc::clone(&bytes)).ok()?;
        (!pdf.pages().is_empty()).then_some(Self { bytes, media, pdf })
    }

    /// The hash the store keeps the file under.
    pub(crate) fn media(&self) -> Hash {
        self.media
    }

    /// The file's bytes.
    pub(crate) fn bytes(&self) -> Arc<Vec<u8>> {
        Arc::clone(&self.bytes)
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

    /// Page `n` rendered at `scale` pixels per point.
    pub(crate) fn render(&self, n: usize, scale: f32) -> Option<Raster> {
        let page = self.pdf.pages().get(n)?;
        let cache = RenderCache::new();
        let settings = PixmapSettings {
            bg_color: WHITE,
            x_scale: scale,
            y_scale: scale,
        };
        let pixmap = render(
            page,
            &cache,
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &settings,
        );
        let size = (
            i32::from(pixmap.width()),
            i32::from(pixmap.height()),
        );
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
        Some(Raster { pixels, size })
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
