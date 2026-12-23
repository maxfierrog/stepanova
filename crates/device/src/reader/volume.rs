//! # Volume Module
//!
//! A book open on the desk, whichever kind of file it is: a PDF, whose
//! pages are its own, or an EPUB, whose pages are as it is set. Each answers
//! alike what the reader asks of a book: how large its pages are, what they
//! say and where, and what they show.

use std::sync::Arc;

use derive_more::From;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::hash::Hash;
use stepanova_core::path::Heading;
use stepanova_core::path::Span;
use stepanova_pdf::book::Bitmap;
use stepanova_pdf::book::Book;
use stepanova_pdf::book::Bytes;
use stepanova_pdf::book::Press as Sheets;
use stepanova_pdf::text::Layer;
use tiny_skia::Pixmap;

use crate::reader::edition::Edition;
use crate::reader::edition::Galley;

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

/* IMPLEMENTATIONS */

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
    /// on it do.
    pub(crate) fn render(
        &self,
        n: usize,
        scale: f32,
        window: (i32, i32, i32, i32),
        shift: (f32, f32),
    ) -> Option<Bitmap> {
        match self {
            Press::Epub(galley) => galley.render(n, scale, window, shift),
            Press::Pdf(press) => press.render(n, scale, window, shift),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::reader::edition::test::set;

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
