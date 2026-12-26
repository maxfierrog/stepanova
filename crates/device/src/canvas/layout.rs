//! # Layout Module
//!
//! Where a document's frames sit in document space: a PDF's pages, read
//! in a column, one under the other, centred on the widest, a small gap
//! apart; or a session's turns, as the session arranges them. A frame keeps
//! its own space; the layout is only how the view arranges frames, so it
//! is never stored. That of an EPUB, whose pages come and go as it is set,
//! also tells where on them characters of its text are.

use std::collections::HashMap;
use std::sync::Arc;

use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::GlyphID;
use stepanova_core::path::Span;
use stepanova_ui::book::edition::Edition;

/* CONSTANTS */

const GAP: i64 = 18 * 65_536;

/* API STRUCTURES */

/// The frames' places in document space: each a glyph whose kids are in
/// its own space, such as a PDF's pages; and whether they are all there is,
/// as a book's are, or go on, as a session's do.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Layout {
    frames: Vec<(GlyphID, Point, (Sp, Sp))>,
    index: HashMap<GlyphID, usize>,
    edition: Option<Arc<Edition>>,
    ends: bool,
}

/* IMPLEMENTATIONS */

impl Layout {
    /// The `frames`, each a glyph, the top left corner of its space, and
    /// its size, from the top down, more to come under them.
    pub(crate) fn new(frames: Vec<(GlyphID, Point, (Sp, Sp))>) -> Self {
        debug_assert!(
            frames
                .windows(2)
                .all(|pair| pair[0].1.y <= pair[1].1.y),
            "frames from the top down"
        );
        let index = frames
            .iter()
            .enumerate()
            .map(|(n, (id, ..))| (*id, n))
            .collect();
        Self {
            edition: None,
            ends: false,
            frames,
            index,
        }
    }

    /// Pages of `sizes`, in order, in a column, all of them.
    pub(crate) fn column(sizes: &[(Sp, Sp)]) -> Self {
        let width = sizes
            .iter()
            .map(|(w, _)| w.0)
            .max()
            .unwrap_or(0);
        let frames = sizes
            .iter()
            .zip(0..)
            .scan(0, |top, (&(w, h), n)| {
                let at = Point::new(Sp((width - w.0) / 2), Sp(*top));
                *top += h.0 + GAP;
                Some((GlyphID::page(n), at, (w, h)))
            })
            .collect();
        Self {
            ends: true,
            ..Self::new(frames)
        }
    }

    /// Whether the last frame is the end of it all.
    pub(crate) fn ends(&self) -> bool {
        self.ends
    }

    /// The layout of the pages of `edition`, telling where its text is.
    pub(crate) fn telling(self, edition: Arc<Edition>) -> Self {
        Self {
            edition: Some(edition),
            ..self
        }
    }

    /// Where the characters that `span` is of are: the room they take on each
    /// of their lines, as it says itself of a PDF's pages; none if they are
    /// not set.
    pub(crate) fn lines(&self, span: &Span) -> Vec<Rect> {
        let Some(edition) = &self.edition else {
            return span
                .quads
                .iter()
                .map(|(n, quad)| quad.moved(self.corner(*n as usize)))
                .collect();
        };
        edition
            .spots(span)
            .into_iter()
            .map(|(page, rect)| rect.moved(self.corner(page)))
            .collect()
    }

    /// How many frames there are.
    pub(crate) fn len(&self) -> usize {
        self.frames.len()
    }

    /// The width most frames have, or near it: the middle one of all.
    pub(crate) fn usual(&self) -> Sp {
        let mut widths: Vec<Sp> = self
            .frames
            .iter()
            .map(|(.., (w, _))| *w)
            .collect();
        widths.sort_unstable();
        widths
            .get(widths.len() / 2)
            .copied()
            .unwrap_or_default()
    }

    /// The top left corner of frame `id`, which its space starts from, if
    /// it is a frame.
    pub(crate) fn offset(&self, id: GlyphID) -> Option<Point> {
        let (_, at, _) = self
            .frames
            .get(*self.index.get(&id)?)?;
        Some(*at)
    }

    /// The frame under `at`, as [`Layout::at`] has it, and where it starts.
    pub(crate) fn under(&self, at: Point) -> Option<(GlyphID, Point)> {
        let frame = self.at(at)?;
        Some((frame, self.offset(frame)?))
    }

    /// The size of frame `id`, if it is a frame.
    pub(crate) fn size(&self, id: GlyphID) -> Option<(Sp, Sp)> {
        let (.., size) = self
            .frames
            .get(*self.index.get(&id)?)?;
        Some(*size)
    }

    /// The room of frame `id`, if it is a frame.
    pub(crate) fn rect(&self, id: GlyphID) -> Option<Rect> {
        let (at, (w, h)) = (self.offset(id)?, self.size(id)?);
        Some(Rect {
            max: Point::new(Sp(at.x.0 + w.0), Sp(at.y.0 + h.0)),
            min: at,
        })
    }

    /// The room all the frames take, if there are any.
    pub(crate) fn bounds(&self) -> Option<Rect> {
        self.frames
            .iter()
            .filter_map(|(id, ..)| self.rect(*id))
            .reduce(Rect::join)
    }

    /// The top left corner of the `n`th frame, from 0: in a book, page `n`.
    pub(crate) fn corner(&self, n: usize) -> Point {
        self.frames
            .get(n)
            .map(|(_, at, _)| *at)
            .unwrap_or_default()
    }

    /// The size of the `n`th frame, from 0.
    pub(crate) fn extent(&self, n: usize) -> (Sp, Sp) {
        self.frames
            .get(n)
            .map(|(.., size)| *size)
            .unwrap_or((Sp(0), Sp(0)))
    }

    /// The number, from 0, of the frame nearest to `at`, vertically.
    pub(crate) fn page(&self, at: Point) -> usize {
        self.at(at)
            .and_then(|id| self.index.get(&id))
            .copied()
            .unwrap_or(0)
    }

    /// The frame nearest to `at`, vertically, if there is one.
    pub(crate) fn at(&self, at: Point) -> Option<GlyphID> {
        let below = self
            .frames
            .partition_point(|(_, top, _)| top.y.0 <= at.y.0);
        let Some(above) = below.checked_sub(1) else {
            return self
                .frames
                .first()
                .map(|(id, ..)| *id);
        };
        let (id, top, (_, h)) = self.frames[above];
        let next = self.frames.get(below);
        match next {
            Some((after, at_next, _))
                if at_next.y.0 - at.y.0 < at.y.0 - top.y.0 - h.0 =>
            {
                Some(*after)
            },
            _ => Some(id),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const LETTER: (Sp, Sp) = (Sp(612 * 65_536), Sp(792 * 65_536));
    const NARROW: (Sp, Sp) = (Sp(400 * 65_536), Sp(600 * 65_536));

    #[test]
    fn pages_stack_centred_with_a_gap() {
        let layout = Layout::column(&[LETTER, NARROW, LETTER]);
        let page = |n| {
            layout
                .offset(GlyphID::page(n))
                .unwrap()
        };
        assert_eq!(page(0), Point::default());
        let second = page(1);
        assert_eq!(second.x.0, 106 * 65_536);
        assert_eq!(second.y.0, (792 + 18) * 65_536);
        assert_eq!(layout.usual(), LETTER.0);
        let narrow = layout
            .rect(GlyphID::page(1))
            .unwrap();
        assert_eq!(narrow.min, second);
        assert_eq!(narrow.max.x.0, 506 * 65_536);
        let all = layout.bounds().unwrap();
        assert_eq!((all.min, all.max.x), (Point::default(), LETTER.0));
        assert!(
            layout
                .rect(GlyphID::page(3))
                .is_none()
        );
    }

    #[test]
    fn a_point_belongs_to_the_nearest_page() {
        let layout = Layout::column(&[LETTER, LETTER]);
        let at = |y: i64| {
            let frame = layout.at(Point::new(Sp(0), Sp(y * 65_536)));
            frame.and_then(GlyphID::number)
        };
        assert_eq!(at(-50), Some(0));
        assert_eq!(at(500), Some(0));
        assert_eq!(at(795), Some(0));
        assert_eq!(at(808), Some(1));
        assert_eq!(at(2000), Some(1));
    }
}
