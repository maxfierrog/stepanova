//! # Reading Module
//!
//! An open PDF as it is read: its rendered pages, its outline and whether
//! its card is open, and navigation over them as functions of the view. The
//! page being read is the one at the reading margin. Every move to a page at
//! the same zoom goes through [`Reading::reach`], which moves the view by
//! whole pixels, so the pages already rendered keep their pixels.

use stepanova_core::geom;
use stepanova_core::meta::Last;

use crate::canvas::layout::Layout;
use crate::canvas::pages::Pages;
use crate::canvas::panels::Paging;
use crate::canvas::viewport::Viewport;
use crate::reader::outline::Heading;
use crate::reader::pdf::Book;
use crate::ui::geom::Point;

/* CONSTANTS */

/// The reading margins: left and right of the column at fit width, and
/// above a page reached by paging.
pub(crate) const MARGIN: (i32, i32) = (120, 40);

/* API STRUCTURES */

/// The PDF being read.
pub(crate) struct Reading {
    contents: Vec<Heading>,
    pub(crate) outline: bool,
    pages: Pages,
}

/* IMPLEMENTATIONS */

impl Reading {
    /// The PDF in `book`, its pages laid out in a column.
    pub(crate) fn new(book: Book) -> Self {
        let layout = Layout::column(&book.sizes());
        Self {
            contents: book.outline(),
            pages: Pages::new(book, layout),
            outline: false,
        }
    }

    /// Where the pages sit.
    pub(crate) fn layout(&self) -> &Layout {
        self.pages.layout()
    }

    /// The rendered pages.
    pub(crate) fn pages(&self) -> &Pages {
        &self.pages
    }

    /// The rendered pages, to change.
    pub(crate) fn pages_mut(&mut self) -> &mut Pages {
        &mut self.pages
    }

    /// The outline, in reading order.
    pub(crate) fn contents(&self) -> &[Heading] {
        &self.contents
    }

    /// The view at the first page, the column fitted to the width of a
    /// `width` pixel screen between the reading margins.
    pub(crate) fn fit(&self, width: i32) -> Viewport {
        let span = width - 2 * MARGIN.0;
        let corner = Point::new(MARGIN.0, MARGIN.1);
        Viewport::fit(self.layout().width(), span, corner)
    }

    /// The view at `last`, a screen left before.
    pub(crate) fn resume(&self, last: Last) -> Viewport {
        let frame = match last.page {
            Some(n) => self.layout().offset(n as usize),
            None => geom::Point::default(),
        };
        Viewport::from(last, frame)
    }

    /// The screen `view` shows, kept relative to the page being read.
    pub(crate) fn last(&self, view: &Viewport) -> Last {
        let page = self.current(view);
        view.last(Some(page as u32), self.layout().offset(page))
    }

    /// The page being read at `view`, from 0: the one at the margin.
    pub(crate) fn current(&self, view: &Viewport) -> usize {
        let row = Point::new(0, MARGIN.1);
        self.layout().page(view.sp(row))
    }

    /// The page a paging item goes to from `view`, if going there moves
    /// the view the item's way: Next on the last page, read halfway down,
    /// stays put rather than going back. Previous goes back to the top of
    /// the page being read first.
    pub(crate) fn turn(&self, view: &Viewport, turn: Paging) -> Option<usize> {
        let current = self.current(view);
        let last = self
            .layout()
            .len()
            .saturating_sub(1);
        let n = match turn {
            Paging::Previous if self.rows(view, current) < 0 => current,
            Paging::Previous => current.saturating_sub(1),
            Paging::Next => (current + 1).min(last),
            Paging::Last => last,
            Paging::First => 0,
        };
        let rows = self.rows(view, n);
        let forward = matches!(turn, Paging::Next | Paging::Last);
        let along = if forward { rows > 0 } else { rows < 0 };
        along.then_some(n)
    }

    /// The view from `view` with page `n`'s top at the reading margin, to
    /// within a pixel: it moves by whole pixels, so pages rendered before
    /// the move still sit where their pixels were drawn. None if it would
    /// not move.
    pub(crate) fn reach(&self, view: &Viewport, n: usize) -> Option<Viewport> {
        let rows = self.rows(view, n);
        (rows != 0).then(|| view.scroll(rows))
    }

    /// How many whole pixel rows `view` moves down to put page `n`'s top at
    /// the reading margin; negative to move up.
    fn rows(&self, view: &Viewport, n: usize) -> i32 {
        let top = self.layout().offset(n).y;
        view.px(view
            .top(top, MARGIN.1)
            .sp(Point::new(0, 0)))
            .y
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::sync::Arc;

    use stepanova_core::hash::Hash;

    use crate::reader::pdf::Bytes;
    use crate::reader::pdf::test::document;

    fn slides() -> Reading {
        let bytes = Arc::new(Bytes::Held(document(6, (960, 540), "", &[])));
        Reading::new(Book::open(bytes, Hash::of(b"slides")).unwrap())
    }

    #[test]
    fn paging_moves_only_its_way_from_the_page_at_the_margin() {
        let reading = slides();
        let view = reading.fit(1620);
        assert_eq!(reading.current(&view), 0);
        assert_eq!(reading.turn(&view, Paging::Previous), None);
        assert_eq!(reading.turn(&view, Paging::Next), Some(1));
        let next = reading.reach(&view, 1).unwrap();
        assert_eq!(reading.current(&next), 1);
        assert_eq!(reading.turn(&next, Paging::Previous), Some(0));
        let end = reading.reach(&view, 5).unwrap();
        assert_eq!(reading.turn(&end, Paging::Next), None);
    }

    #[test]
    fn the_last_screen_resumes_where_it_was() {
        let reading = slides();
        let view = reading.fit(1620);
        let away = reading.reach(&view, 3).unwrap();
        let resumed = reading.resume(reading.last(&away));
        assert_eq!(reading.current(&resumed), 3);
        let at = |v: &Viewport| v.sp(Point::new(0, 0));
        assert_eq!(at(&resumed), at(&away));
    }
}
