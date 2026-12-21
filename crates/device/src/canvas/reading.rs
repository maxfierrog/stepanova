//! # Reading Module
//!
//! An open PDF as it is read: its rendered pages, its outline, and
//! navigation over them as functions of the view. The page being read is
//! the one at the reading margin. Every move to a page at
//! the same zoom goes through [`Reading::reach`], which moves the view by
//! whole pixels, so the pages already rendered keep their pixels.

use std::sync::Arc;

use stepanova_core::geom;
use stepanova_core::meta::Last;

use crate::canvas::layout::Layout;
use crate::canvas::pages::Pages;
use crate::canvas::panels::Paging;
use crate::ports::Ports;
use crate::reader::outline::Heading;
use crate::reader::pdf::Book;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
use crate::ui::viewport::Viewport;

/* CONSTANTS */

/// The reading margins: left and right of the column at fit width, and
/// above a page reached by paging.
pub(crate) const MARGIN: (i32, i32) = (120, 40);

/* API STRUCTURES */

/// The PDF being read.
pub(crate) struct Reading {
    contents: Vec<Heading>,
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
        }
    }

    /// Where the pages sit.
    pub(crate) fn layout(&self) -> &Layout {
        self.pages.layout()
    }

    /// Where the pages sit, shared with the note drawn over them.
    pub(crate) fn shared(&self) -> Arc<Layout> {
        self.pages.shared()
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
            Some(n) => self.layout().corner(n as usize),
            None => geom::Point::default(),
        };
        Viewport::from(last, frame)
    }

    /// The screen `view` shows, kept relative to the page being read.
    pub(crate) fn last(&self, view: &Viewport) -> Last {
        let page = self.current(view);
        view.last(Some(page as u32), self.layout().corner(page))
    }

    /// Asks for the pages `view` shows in `frame`, then for the tops of the
    /// pages before and after the one being read, where paging would go:
    /// at deep zoom they are beyond what is near the screen.
    pub(crate) fn prepare(
        &mut self,
        view: &Viewport,
        frame: Area,
        ports: &Ports,
    ) {
        let current = self.current(view);
        let ahead: Vec<(usize, Viewport)> =
            [current.checked_sub(1), Some(current + 1)]
                .into_iter()
                .flatten()
                .filter(|n| *n < self.layout().len())
                .filter_map(|n| Some((n, self.reach(view, n)?)))
                .collect();
        self.pages
            .prepare(view, frame, &ahead, ports);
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
        let top = self.layout().corner(n).y;
        view.px(view
            .top(top, MARGIN.1)
            .sp(Point::new(0, 0)))
            .y
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::geom::Sp;
    use stepanova_core::hash::Hash;

    use std::sync::mpsc::channel;

    use crate::reader::pdf::Bytes;
    use crate::reader::pdf::test::document;
    use crate::reader::worker::Done;
    use crate::reader::worker::Job;

    fn slides() -> Reading {
        let bytes = Bytes::new(document(6, (960, 540), "", &[]));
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
    fn at_deep_zoom_the_next_page_is_rendered_before_paging_to_it() {
        let mut reading = slides();
        let (jobs, queue) = channel();
        let ports = Ports::new(channel().0, channel().0, jobs);
        let frame = Area::sized(0, 0, 1620, 2160);
        let width = Sp(reading.layout().width().0 / 8);
        let deep = Viewport::fit(width, 1380, Point::new(120, 40));
        reading.prepare(&deep, frame, &ports);
        let asked: Vec<Job> = queue.try_iter().collect();
        assert!(
            asked
                .iter()
                .any(|job| job.page == 1),
            "the next page"
        );
        asked.into_iter().for_each(|job| {
            let raster = reading
                .pages()
                .book()
                .render(job.page, job.scale, job.window, job.shift)
                .unwrap();
            let (media, page, zoom) = (job.media, job.page, job.zoom);
            reading.pages_mut().accept(Done {
                raster,
                media,
                page,
                zoom,
            });
        });
        let next = reading.reach(&deep, 1).unwrap();
        reading.prepare(&next, frame, &ports);
        let again: Vec<Job> = queue.try_iter().collect();
        assert!(
            again
                .iter()
                .all(|job| job.page != 1),
            "page 1 is already there"
        );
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
