//! # Reading Module
//!
//! An open book as it is read: its rendered pages, its outline, and where
//! the person is in it, which decides how the view moves over the pages
//! ([`Focus`]).

use std::sync::Arc;

use stepanova_core::geom::Rect;
use stepanova_core::meta::Last;
use stepanova_core::path::Heading;
use stepanova_ui::geom::Area;
use stepanova_ui::viewport::Viewport;

use crate::canvas::focus::Focus;
use crate::canvas::layout::Layout;
use crate::canvas::pages::Pages;
use crate::canvas::place::Place;
use crate::ports::Goal;
use crate::ports::Ports;
use crate::reader::volume::Volume;

/* API STRUCTURES */

/// The book being read, and, in an EPUB, the person's `place`.
pub(crate) struct Reading {
    pub(super) contents: Vec<Heading>,
    pub(super) place: Place,
    pub(super) pages: Pages,
    pub(super) focus: Focus,
}

/* IMPLEMENTATIONS */

impl Reading {
    /// The book `book`, its pages laid out in a column.
    pub(crate) fn new(book: impl Into<Volume>) -> Self {
        let book = book.into();
        Self {
            contents: book.outline(),
            place: Place::default(),
            focus: Focus::default(),
            pages: Pages::of(book),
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

    /// The words at `view` that lead elsewhere in the book: where each line
    /// of them is, in document space, and the place it leads to.
    pub(crate) fn leads(&self, view: &Viewport) -> Vec<(Rect, Goal)> {
        let (page, layout) = (self.current(view), self.layout());
        (page.saturating_sub(1)..=page + 1)
            .filter(|n| *n < layout.len())
            .flat_map(|n| {
                let leads = self.pages.book().leads(n);
                leads
                    .iter()
                    .map(move |(area, to)| {
                        (area.moved(layout.corner(n)), Goal::Place(*to))
                    })
            })
            .collect()
    }

    /// Where the person is in it, and where its pages sit.
    pub(crate) fn focus(&self) -> (&Focus, &Layout) {
        (&self.focus, self.pages.layout())
    }

    /// The same, to change where they are.
    pub(crate) fn focus_mut(&mut self) -> (&mut Focus, &Layout) {
        (&mut self.focus, self.pages.layout())
    }

    /// The view of the first page on a screen `wide` across.
    pub(crate) fn fit(&mut self, wide: i32) -> Viewport {
        self.blank(wide);
        let (focus, layout) = self.focus_mut();
        focus.fit(layout, wide)
    }

    /// The view at `last`, a screen left before, on a screen `wide` across.
    pub(crate) fn resume(&mut self, last: Last, wide: i32) -> Viewport {
        if self.unset() {
            return self.later(last, wide);
        }
        let (focus, layout) = self.focus_mut();
        focus.resume(layout, last, wide)
    }

    /// The view on a screen now `wide` across of what `view` showed.
    pub(crate) fn widen(&mut self, view: Viewport, wide: i32) -> Viewport {
        if self.unset() {
            return self.fit(wide);
        }
        let (focus, layout) = self.focus_mut();
        focus.widen(layout, view, wide)
    }

    /// The page in focus at `view`, from 0.
    pub(crate) fn current(&self, view: &Viewport) -> usize {
        self.focus
            .current(self.layout(), view)
    }

    /// The view from `view` of page `n`.
    pub(crate) fn reach(&self, view: &Viewport, n: usize) -> Viewport {
        self.focus
            .reach(self.layout(), view, n)
    }

    /// Asks for the pages `view` shows in `frame`, then for what paging
    /// would show of the pages before and after the one in focus: at deep
    /// zoom that is beyond what is near the screen.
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
                .map(|n| (n, self.reach(view, n)))
                .collect();
        self.pages
            .prepare(view, frame, &ahead, ports);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::geom::Sp;
    use stepanova_core::hash::Hash;
    use stepanova_pdf::book::Book;
    use stepanova_pdf::book::Bytes;
    use stepanova_pdf::pack::document;
    use stepanova_ui::geom::Point;

    use std::sync::mpsc::channel;

    use crate::reader::worker::Job;

    #[test]
    fn at_deep_zoom_the_next_page_is_rendered_before_paging_to_it() {
        let bytes = Bytes::new(document(6, (960, 540), "", &[]));
        let book = Book::open(bytes, Hash::of(b"slides")).unwrap();
        let mut reading = Reading::new(book);
        let (jobs, queue) = channel();
        let ports = Ports::new(channel().0, channel().0, jobs);
        let frame = Area::sized(0, 0, 1620, 2160);
        let width = Sp(reading.layout().usual().0 / 8);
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
            let done = job
                .done(&reading.pages().book().press())
                .unwrap();
            reading.pages_mut().accept(done);
        });
        let next = reading.reach(&deep, 1);
        reading.prepare(&next, frame, &ports);
        let again: Vec<Job> = queue.try_iter().collect();
        assert!(
            again
                .iter()
                .all(|job| job.page != 1),
            "page 1 is already there"
        );
    }
}
