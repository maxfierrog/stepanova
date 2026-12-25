//! # Volume Module
//!
//! A book open on the desk, whichever kind of file it is: a PDF, whose
//! pages are its own, or an EPUB, whose pages are as it is set. Each answers
//! alike what the reader asks of a book: how large its pages are, what they
//! say and where, and what they show.

use std::ops::Range;
use std::sync::Arc;

use derive_more::From;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::hash::Hash;
use stepanova_core::path::Heading;
use stepanova_core::path::Span;
use stepanova_core::path::latest;
use stepanova_core::path::under;
use stepanova_core::words::found;
use stepanova_core::words::told;
use stepanova_epub::text::Text;
use stepanova_pdf::book::Bitmap;
use stepanova_pdf::book::Book;
use stepanova_pdf::book::Bytes;
use stepanova_pdf::book::Press as Sheets;
use stepanova_pdf::text::Layer;
use stepanova_ui::book::edition::Edition;
use stepanova_ui::book::edition::Galley;
use stepanova_ui::book::edition::bitmap;
use stepanova_ui::token::TEXT_SECONDARY;
use tiny_skia::Color;
use tiny_skia::Paint;
use tiny_skia::PathBuilder;
use tiny_skia::Pixmap;
use tiny_skia::Stroke;
use tiny_skia::Transform;

/* CONSTANTS */

const BP: f32 = 65_536.0;

/// The most places that a search of a book gives.
pub(crate) const MOST: usize = 500;
/// How much of the text before and after what was looked for is given with
/// it, in characters.
const AROUND: (usize, usize) = (60, 160);

/* ENUMERATIONS */

/// A book, open.
#[derive(From)]
pub(crate) enum Volume {
    /// An EPUB, as it is set.
    Epub(Arc<Edition>),
    /// A PDF.
    Pdf(Book),
}

/// What a volume is opened from, on any thread.
#[derive(Clone)]
pub(crate) enum Source {
    /// An EPUB, as it is set.
    Epub(Arc<Edition>),
    /// A PDF's bytes, and the hash the store keeps them under.
    Pdf(Arc<Bytes>, Hash),
}

/// A volume's pages being rendered one after another, sharing the type they
/// are in.
pub(crate) enum Press<'a> {
    /// An EPUB's.
    Epub(Galley<'a>),
    /// A PDF's.
    Pdf(Sheets<'a>),
}

/* API STRUCTURES */

/// A place where a book says what was looked for in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Said {
    /// The characters of `told` that are what was looked for.
    pub(crate) mark: Range<usize>,
    /// What it says there and around it, on one line.
    pub(crate) told: String,
    /// What was looked for, as it is said there.
    pub(crate) span: Span,
    /// Which entry of the outline it comes under, if any.
    pub(crate) under: Option<usize>,
    /// Where it is said, as an outline has it: from which character of an
    /// EPUB, or on which page of a PDF.
    pub(crate) at: u32,
}

/* IMPLEMENTATIONS */

impl Said {
    /// The characters `chars` of `text`, `span` of the book, at place `at`,
    /// `under` an entry of its outline.
    fn new(
        text: &[char],
        chars: Range<usize>,
        span: Span,
        (at, under): (u32, Option<usize>),
    ) -> Self {
        let from = chars
            .start
            .saturating_sub(AROUND.0);
        let to = text
            .len()
            .min(chars.end + AROUND.1);
        let before = told(&text[from..chars.start]);
        let before = before.trim_start();
        let said = told(&text[chars.clone()]);
        let start = before.chars().count();
        let after = told(&text[chars.end..to]);
        Self {
            mark: start..start + said.chars().count(),
            told: format!("{before}{said}{}", after.trim_end()),
            under,
            span,
            at,
        }
    }
}

impl Source {
    /// The volume, unless it cannot be read.
    pub(crate) fn open(&self) -> Option<Volume> {
        match self {
            Source::Pdf(bytes, media) => {
                Book::open(Arc::clone(bytes), *media).map(Volume::Pdf)
            },
            Source::Epub(edition) => Some(Arc::clone(edition).into()),
        }
    }

    /// Whether `other` opens the very same volume: not one read from another
    /// file of the same name, as from one that was damaged since.
    pub(crate) fn is(&self, other: &Source) -> bool {
        match (self, other) {
            (Source::Epub(one), Source::Epub(other)) => Arc::ptr_eq(one, other),
            (Source::Pdf(one, _), Source::Pdf(other, _)) => {
                Arc::ptr_eq(one, other)
            },
            _ => false,
        }
    }

    /// What tells its pages from any other volume's.
    pub(crate) fn key(&self) -> Hash {
        match self {
            Source::Epub(edition) => edition.key(),
            Source::Pdf(_, media) => *media,
        }
    }
}

impl Volume {
    /// What it is opened from.
    pub(crate) fn source(&self) -> Source {
        match self {
            Volume::Epub(edition) => Source::Epub(Arc::clone(edition)),
            Volume::Pdf(book) => Source::Pdf(book.bytes(), book.media()),
        }
    }

    /// The EPUB, as it is set, if it is one.
    pub(crate) fn edition(&self) -> Option<&Arc<Edition>> {
        match self {
            Volume::Epub(edition) => Some(edition),
            Volume::Pdf(_) => None,
        }
    }

    /// The outline, in reading order.
    pub(crate) fn outline(&self) -> Vec<Heading> {
        match self {
            Volume::Epub(edition) => match edition.spec() {
                Some(_) => edition.tome().text().heads.clone(),
                None => Vec::new(),
            },
            Volume::Pdf(book) => book.outline(),
        }
    }

    /// The words of page `n` that lead elsewhere in it: the room each line of
    /// them takes, in page space, and the place it leads to.
    pub(crate) fn leads(&self, n: usize) -> &[(Rect, u32)] {
        match self {
            Volume::Epub(edition) => edition.leads(n),
            Volume::Pdf(_) => &[],
        }
    }

    /// The page place `at` is on: a character of an EPUB, or itself a page of
    /// a PDF.
    pub(crate) fn leaf(&self, at: u32) -> usize {
        match self {
            Volume::Epub(edition) => edition.leaf(at),
            Volume::Pdf(_) => at as usize,
        }
    }

    /// Page `n`'s text, none if it cannot be read.
    pub(crate) fn text(&self, n: usize) -> Layer {
        match self {
            Volume::Epub(edition) => edition.layer(n).0,
            Volume::Pdf(book) => book.text(n).unwrap_or_default(),
        }
    }

    /// The first places it says `sought`, in order, whatever its capitals
    /// and accents.
    pub(crate) fn says(&self, sought: &str) -> Vec<Said> {
        match self {
            Volume::Epub(edition) => {
                let Text { plain, heads, .. } = edition.tome().text();
                found(plain, sought)
                    .into_iter()
                    .take(MOST)
                    .map(|chars| {
                        let at = chars.start as u32;
                        let span = edition.span(at..chars.end as u32);
                        let under = under(heads, at);
                        Said::new(plain, chars, span, (at, under))
                    })
                    .collect()
            },
            Volume::Pdf(book) => {
                let starts = book.starts();
                (0..book.count())
                    .flat_map(|n| {
                        spoken(&self.text(n), (n as u32, &starts), sought)
                    })
                    .take(MOST)
                    .collect()
            },
        }
    }

    /// What a highlight of `span`, of the text of page `n`, keeps: in an
    /// EPUB, the words of the book it covers, wherever they are set.
    pub(crate) fn marked(&self, n: usize, span: Span) -> Option<Span> {
        let Volume::Epub(edition) = self else {
            return Some(span);
        };
        let (_, places) = edition.layer(n);
        let last = span.to.checked_sub(1)?;
        let from = *places.get(span.from as usize)?;
        let to = *places.get(last as usize)?;
        Some(edition.span(edition.whole(from..to + 1)))
    }

    /// Each page's width and height in page space.
    pub(crate) fn sizes(&self) -> Vec<(Sp, Sp)> {
        match self {
            Volume::Epub(edition) => edition.sizes(),
            Volume::Pdf(book) => book.sizes(),
        }
    }

    /// As [`Book::picture`].
    pub(crate) fn picture(
        &self,
        n: usize,
        region: Rect,
        scale: f32,
    ) -> Option<Pixmap> {
        match self {
            Volume::Pdf(book) => book.picture(n, region, scale),
            Volume::Epub(_) => None,
        }
    }

    /// A press for rendering its pages one after another.
    pub(crate) fn press(&self) -> Press<'_> {
        match self {
            Volume::Epub(edition) => Press::Epub(edition.galley()),
            Volume::Pdf(book) => Press::Pdf(book.press()),
        }
    }
}

impl Press<'_> {
    /// The window `(x, y, w, h)` of page `n` rendered at `scale` pixels per
    /// point, `(x, y)` from the page's top left pixel, with the page moved
    /// by `shift`, a fraction of a pixel, so its pixels fall where strokes
    /// on it do. A page of a PDF that cannot be drawn is crossed out, not to
    /// be taken for an empty one.
    pub(crate) fn render(
        &self,
        n: usize,
        scale: f32,
        window: (i32, i32, i32, i32),
        shift: (f32, f32),
    ) -> Option<Bitmap> {
        match self {
            Press::Epub(galley) => galley.render(n, scale, window, shift),
            Press::Pdf(press) => press
                .render(n, scale, window, shift)
                .or_else(|| crossed(press.area(n)?, scale, window, shift)),
        }
    }
}

/* Utilities for Press */

/// The `window` of a page of `area` with a line from each of its corners to
/// the one across, at `scale` and moved by `shift`.
fn crossed(
    area: Rect,
    scale: f32,
    (x, y, w, h): (i32, i32, i32, i32),
    shift: (f32, f32),
) -> Option<Bitmap> {
    let size = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
    let mut sheet = Pixmap::new(size.0, size.1)?;
    sheet.fill(Color::WHITE);
    let (wide, tall) = (
        (area.max.x - area.min.x).0 as f32 / BP,
        (area.max.y - area.min.y).0 as f32 / BP,
    );
    let mut lines = PathBuilder::new();
    lines.move_to(0.0, 0.0);
    lines.line_to(wide, tall);
    lines.move_to(wide, 0.0);
    lines.line_to(0.0, tall);
    let (dx, dy) = (shift.0 - x as f32, shift.1 - y as f32);
    let at = Transform::from_row(scale, 0.0, 0.0, scale, dx, dy);
    let shade = TEXT_SECONDARY;
    let mut grey = Paint::default();
    grey.set_color_rgba8(shade, shade, shade, 255);
    sheet.stroke_path(
        &lines.finish()?,
        &grey,
        &Stroke::default(),
        at,
        None,
    );
    Some(bitmap(&sheet, (x, y), shift))
}

/* Utilities for says */

/// The places on page `n` of a PDF whose text is `layer`, the entries of
/// whose outline lead to `starts`, that say `sought`.
fn spoken(
    layer: &Layer,
    (n, starts): (u32, &[Option<(u32, Point)>]),
    sought: &str,
) -> Vec<Said> {
    let places = found(&layer.text, sought);
    if places.is_empty() {
        return Vec::new();
    }
    let starts: Vec<Option<(u32, usize)>> = starts
        .iter()
        .map(|start| {
            let (at, spot) = (*start)?;
            Some((at, if at == n { layer.near(spot) } else { 0 }))
        })
        .collect();
    places
        .into_iter()
        .filter_map(|chars| {
            let under = latest(starts.iter().copied(), (n, chars.start));
            let span = layer.span(n, chars.start, chars.end)?;
            Some(Said::new(&layer.text, chars, span, (n, under)))
        })
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_pdf::pack::patterned;
    use stepanova_ui::book::pack::set;

    #[test]
    fn a_page_that_cannot_be_drawn_is_crossed_out() {
        let bytes = Bytes::new(patterned(12));
        let volume = Source::Pdf(bytes, Hash::of(b"bad"))
            .open()
            .unwrap();
        let window = (0, 396, 306, 396);
        let page = volume
            .press()
            .render(0, 1.0, window, (0.0, 0.0));
        let page = page.unwrap();
        assert_eq!((page.at, page.size), ((0, 396), (306, 396)));
        let ink = |x: usize, y: usize| page.pixels[y * 306 + x] & 0xff < 200;
        assert!(ink(304, 2), "where the two lines meet");
        assert!(
            (151..155).any(|x| ink(x, 198)),
            "along one of them"
        );
        assert!(!ink(20, 20));
    }

    #[test]
    fn a_page_of_an_epub_is_told_from_the_same_page_set_otherwise() {
        let key = |size| {
            let volume = Volume::from(Arc::new(set(&["<p>a</p>"], size)));
            volume.source().key()
        };
        assert_eq!(key(3), key(3));
        assert_ne!(key(3), key(4));
    }
}
