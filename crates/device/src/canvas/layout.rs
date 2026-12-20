//! # Layout Module
//!
//! Where a PDF's pages sit in document space when they are read in a
//! column: one under the other, centred on the widest, a small gap apart.
//! Pages keep their own space; the layout is only how the view arranges
//! them, so it is never stored.

use stepanova_core::geom::Point;
use stepanova_core::geom::Sp;

/* CONSTANTS */

const GAP: i64 = 18 * 65_536;

/* API STRUCTURES */

/// The pages' places in document space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pages: Vec<(Point, (Sp, Sp))>,
    width: Sp,
}

/* IMPLEMENTATIONS */

impl Layout {
    /// Pages of `sizes`, in order, in a column.
    pub(crate) fn column(sizes: &[(Sp, Sp)]) -> Self {
        let width = sizes
            .iter()
            .map(|(w, _)| w.0)
            .max()
            .unwrap_or(0);
        let pages = sizes
            .iter()
            .scan(0, |top, &(w, h)| {
                let at = Point::new(Sp((width - w.0) / 2), Sp(*top));
                *top += h.0 + GAP;
                Some((at, (w, h)))
            })
            .collect();
        Self {
            width: Sp(width),
            pages,
        }
    }

    /// How many pages there are.
    pub(crate) fn len(&self) -> usize {
        self.pages.len()
    }

    /// The width of the widest page.
    pub(crate) fn width(&self) -> Sp {
        self.width
    }

    /// The top left corner of page `n`, which page space starts from.
    pub(crate) fn offset(&self, n: usize) -> Point {
        self.pages
            .get(n)
            .map_or(Point::default(), |(at, _)| *at)
    }

    /// The size of page `n`.
    pub(crate) fn size(&self, n: usize) -> (Sp, Sp) {
        self.pages
            .get(n)
            .map_or((Sp(0), Sp(0)), |(_, size)| *size)
    }

    /// The page nearest to `at`, vertically.
    pub(crate) fn page(&self, at: Point) -> usize {
        let below = self
            .pages
            .partition_point(|(top, _)| top.y.0 <= at.y.0);
        let Some(above) = below.checked_sub(1) else {
            return 0;
        };
        let (top, (_, h)) = self.pages[above];
        let next = self.pages.get(below);
        match next {
            Some((after, _)) if after.y.0 - at.y.0 < at.y.0 - top.y.0 - h.0 => {
                below
            },
            _ => above,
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
        assert_eq!(layout.offset(0), Point::default());
        let second = layout.offset(1);
        assert_eq!(second.x.0, 106 * 65_536);
        assert_eq!(second.y.0, (792 + 18) * 65_536);
        assert_eq!(layout.width(), LETTER.0);
    }

    #[test]
    fn a_point_belongs_to_the_nearest_page() {
        let layout = Layout::column(&[LETTER, LETTER]);
        let at = |y: i64| Point::new(Sp(0), Sp(y * 65_536));
        assert_eq!(layout.page(at(-50)), 0);
        assert_eq!(layout.page(at(500)), 0);
        assert_eq!(layout.page(at(795)), 0);
        assert_eq!(layout.page(at(808)), 1);
        assert_eq!(layout.page(at(2000)), 1);
    }
}
