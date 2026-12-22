//! # Reading Module
//!
//! An open PDF as it is read: its rendered pages, its outline, and how
//! the view moves over them. Everything is told from the page in focus,
//! the first at least half in view. A page opens filling the screen from
//! side to side, from its top. Turning keeps the zoom, and shows the next
//! page from where the person began the last one: its corner, or the part
//! they zoomed to. A page no wider than the screen stays in its middle, so
//! that a finger only moves it up and down. A view moves by whole pixels,
//! so that the pages already rendered keep theirs.

use std::sync::Arc;

use stepanova_core::geom;
use stepanova_core::geom::Sp;
use stepanova_core::meta::Last;

use crate::canvas::layout::Layout;
use crate::canvas::pages::Pages;
use crate::canvas::panels::Paging;
use crate::ports::Ports;
use crate::reader::outline::Heading;
use crate::reader::pdf::Book;
use crate::ui::geom::Area;
use crate::ui::geom::PANEL;
use crate::ui::geom::Point;
use crate::ui::geom::tall;
use crate::ui::viewport::Viewport;
use crate::ui::viewport::middle;

/* CONSTANTS */

/// How much wider than the screen a page may be and still fill it, as one
/// part in so many of it: a zoom is a whole percent.
const SLACK: i32 = 64;
/// How near the top of the screen that of a page must be to go there once
/// it fills the screen, or how little of it may be cut off below, as one
/// part in so many of the screen's height.
const NEAR: i32 = 6;
/// How far right of where a page was begun the person may still be only
/// setting it right, as one part in so many of the screen's width.
const ASIDE: i32 = 4;

/* API STRUCTURES */

/// The PDF being read, on a screen `wide` across: where on a page the
/// person `began` it, at what zoom.
pub(crate) struct Reading {
    began: (geom::Point, u32),
    contents: Vec<Heading>,
    pages: Pages,
    wide: i32,
}

/* IMPLEMENTATIONS */

impl Reading {
    /// The PDF in `book`, its pages laid out in a column.
    pub(crate) fn new(book: Book) -> Self {
        let layout = Layout::column(&book.sizes());
        Self {
            began: Default::default(),
            contents: book.outline(),
            pages: Pages::new(book, layout),
            wide: PANEL.0,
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

    /// The view of the first page on a screen `wide` across: as wide as
    /// that, from the top.
    pub(crate) fn fit(&mut self, wide: i32) -> Viewport {
        self.wide = wide;
        let zoom = Viewport::filling(self.layout().usual(), wide);
        let view = Viewport::default().zoomed(zoom, wide);
        self.anew(view)
    }

    /// The view at `last`, a screen left before, on a screen `wide` across.
    /// A page that filled the screen, turned as it was then, or nearly did,
    /// fills it.
    pub(crate) fn resume(&mut self, last: Last, wide: i32) -> Viewport {
        self.wide = wide;
        let page = last.page.unwrap_or_default() as usize;
        let view = Viewport::from(last, self.layout().corner(page));
        let (width, _) = self.layout().extent(page);
        let (zoom, stop) = (view.zoom(), self.stop(page));
        let filled = Viewport::filling(width, tall(wide)) == zoom;
        let nearly = (4 * stop..5 * stop).contains(&(5 * zoom));
        let view = match (filled, nearly) {
            (true, _) => view
                .across(tall(wide), wide)
                .zoomed(stop, wide),
            (_, true) => self.squared(view.zoomed(stop, wide), page),
            _ => view,
        };
        self.anew(view)
    }

    /// The view on a screen now `wide` across of what `view` showed: a page
    /// that filled the screen still does.
    pub(crate) fn widen(&mut self, view: Viewport, wide: i32) -> Viewport {
        let page = self.current(&view);
        let filled = view.zoom() == self.stop(page);
        let across = view.across(self.wide, wide);
        self.wide = wide;
        let view = match filled {
            true => across.zoomed(self.stop(page), wide),
            false => across,
        };
        self.anew(view)
    }

    /// The view after fingers moved from `from` to `to` over `view`, as
    /// [`Viewport::pinch`] has it: the page under them that comes to fill
    /// the screen, at `stop`, does from its top.
    pub(crate) fn pinch(
        &self,
        view: &Viewport,
        (from, to): ([Point; 2], [Point; 2]),
        stop: u32,
    ) -> Viewport {
        let then = view.pinch(from, to, stop);
        match then.zoom() == stop && view.zoom() != stop {
            true => {
                let page = self
                    .layout()
                    .page(view.sp(middle(from)));
                self.settle(self.squared(then, page))
            },
            false => self.settle(then),
        }
    }

    /// The zoom at which page `n` fills the screen from side to side.
    pub(crate) fn stop(&self, n: usize) -> u32 {
        Viewport::filling(self.layout().extent(n).0, self.wide)
    }

    /// Takes that the person moved the view to `view`. Where they zoom to
    /// is where a page begins. Until they zoom again, so is wherever they
    /// go further up it, or left, or only a little right, to set it right;
    /// further down, or right, they read on. Returns the view as the book is
    /// seen from there.
    pub(crate) fn begin(&mut self, view: Viewport) -> Viewport {
        let view = self.settle(view);
        let corner = view.sp(Point::new(0, 0));
        let top = self
            .layout()
            .corner(self.current(&view))
            .y;
        let down = (corner.y - top).max(Sp(0));
        let (at, zoom) = self.began;
        let right = view.length(corner.x - at.x);
        let began = match zoom == view.zoom() {
            true if right > self.wide / ASIDE => (at.x, at.y.min(down)),
            true => (corner.x, at.y.min(down)),
            false => (corner.x, down),
        };
        self.began = (geom::Point::new(began.0, began.1), view.zoom());
        view
    }

    /// The screen `view` shows, kept relative to the page in focus.
    pub(crate) fn last(&self, view: &Viewport) -> Last {
        let page = self.current(view);
        view.last(Some(page as u32), self.layout().corner(page))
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

    /// The page in focus at `view`, from 0: the first that is half in view,
    /// or takes half the screen, or else the one that takes the most of it.
    pub(crate) fn current(&self, view: &Viewport) -> usize {
        let tall = tall(self.wide);
        let first = self
            .layout()
            .page(view.sp(Point::new(0, 0)));
        let seen: Vec<(usize, i32, bool)> = (first..self.layout().len())
            .map(|n| (n, self.shown(view, n)))
            .take_while(|(_, (at, _))| at.y < tall)
            .map(|(n, (at, (_, h)))| {
                let rows = (at.y + h).min(tall) - at.y.max(0);
                (n, rows, 2 * rows >= h.min(tall))
            })
            .collect();
        seen.iter()
            .find(|(.., half)| *half)
            .or_else(|| {
                seen.iter()
                    .rev()
                    .max_by_key(|(_, rows, _)| *rows)
            })
            .map_or(first, |(n, ..)| *n)
    }

    /// The view a paging item goes to from `view`, if that is the item's
    /// way: Next on the last page, read halfway down, stays put rather than
    /// going back.
    pub(crate) fn turn(
        &self,
        view: &Viewport,
        turn: Paging,
    ) -> Option<Viewport> {
        let current = self.current(view);
        let last = self
            .layout()
            .len()
            .saturating_sub(1);
        let n = match turn {
            Paging::Previous => current.saturating_sub(1),
            Paging::Next => (current + 1).min(last),
            Paging::Last => last,
            Paging::First => 0,
        };
        let then = self.reach(view, n);
        let height = |view: &Viewport| view.sp(Point::new(0, 0)).y;
        let along = match turn {
            Paging::First | Paging::Previous => height(&then) < height(view),
            Paging::Next | Paging::Last => height(&then) > height(view),
        };
        along.then_some(then)
    }

    /// The view from `view` of page `n`, from where the person began the
    /// last, or from its top if the screen shows all of it.
    pub(crate) fn reach(&self, view: &Viewport, n: usize) -> Viewport {
        let (_, (_, h)) = self.shown(view, n);
        let past = h - tall(self.wide);
        let (began, _) = self.began;
        let down = match past > tall(self.wide) / SLACK {
            true => (-view.length(Sp(-began.y.0))).min(past),
            false => 0,
        };
        let top = self.layout().corner(n).y;
        let at = view.px(geom::Point::new(began.x, top));
        self.settle(view.shift(at.x, at.y + down))
    }
}

/* Utilities for Reading */

impl Reading {
    /// `view`, settled, and all that is read from it on begun there.
    fn anew(&mut self, view: Viewport) -> Viewport {
        let view = self.settle(view);
        let corner = view.sp(Point::new(0, 0));
        self.began = (geom::Point::new(corner.x, Sp(0)), view.zoom());
        view
    }

    /// Where the top left corner of page `n` is on the screen at `view`,
    /// and the page's size there.
    fn shown(&self, view: &Viewport, n: usize) -> (Point, (i32, i32)) {
        let (w, h) = self.layout().extent(n);
        let at = view.px(self.layout().corner(n));
        (at, (view.length(w), view.length(h)))
    }

    /// `view` with the top of page `n` at that of the screen, if it is near
    /// or the screen shows nearly all of the page.
    fn squared(&self, view: Viewport, n: usize) -> Viewport {
        let (at, (_, h)) = self.shown(&view, n);
        let near = tall(self.wide) / NEAR;
        match at.y.abs() < near || h < tall(self.wide) + near {
            true => view.top(self.layout().corner(n).y, 0),
            false => view,
        }
    }

    /// `view` with nothing beside the pages that is not there to see: one
    /// no wider than the screen in its middle, one wider up to its edges,
    /// nothing above the first page, and the last no higher than it must be
    /// to be read to its end.
    fn settle(&self, view: Viewport) -> Viewport {
        let (wide, tall) = (self.wide, tall(self.wide));
        let (at, (w, _)) = self.shown(&view, self.current(&view));
        let across = match w <= wide + wide / SLACK {
            true => at.x - (wide - w) / 2,
            false => at.x.max(0) + (at.x + w - wide).min(0),
        };
        let last = self
            .layout()
            .len()
            .saturating_sub(1);
        let (top, _) = self.shown(&view, 0);
        let (end, (_, h)) = self.shown(&view, last);
        let down = match top.y > 0 {
            true => top.y,
            false => (end.y - (tall - h).min(0)).min(0),
        };
        view.shift(across, down)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::hash::Hash;

    use std::sync::mpsc::channel;

    use crate::reader::pdf::Bytes;
    use crate::reader::pdf::test::document;
    use crate::reader::worker::Job;

    fn slides() -> Reading {
        let bytes = Bytes::new(document(6, (960, 540), "", &[]));
        Reading::new(Book::open(bytes, Hash::of(b"slides")).unwrap())
    }

    fn letters() -> Reading {
        let bytes = Bytes::new(document(6, (612, 792), "", &[]));
        Reading::new(Book::open(bytes, Hash::of(b"letters")).unwrap())
    }

    /// Where page `n` is on the screen at `view`, across and down.
    fn at(reading: &Reading, view: &Viewport, n: usize) -> (i32, i32) {
        let (at, _) = reading.shown(view, n);
        (at.x, at.y)
    }

    /// Two fingers `apart` round the middle of the screen.
    fn fingers(apart: i32) -> [Point; 2] {
        [-1, 1].map(|side| Point::new(810 + side * apart / 2, 1080))
    }

    fn pinched(reading: &mut Reading, view: Viewport, to: i32) -> Viewport {
        let stop = reading.stop(reading.current(&view));
        let hands = (fingers(400), fingers(to));
        let then = reading.pinch(&view, hands, stop);
        reading.begin(then)
    }

    fn moved(
        reading: &mut Reading,
        view: Viewport,
        (dx, dy): (i32, i32),
    ) -> Viewport {
        let from = Point::new(800, 1000);
        let to = Point::new(800 + dx, 1000 + dy);
        let then = reading.pinch(&view, ([from; 2], [to; 2]), 100);
        reading.begin(then)
    }

    #[test]
    fn a_book_opens_with_its_first_page_across_the_screen_from_the_top() {
        let mut reading = letters();
        let view = reading.fit(1620);
        let ((x, y), (w, _)) = {
            let (at, size) = reading.shown(&view, 0);
            ((at.x, at.y), size)
        };
        assert_eq!(y, 0);
        assert!(
            x <= 0 && x + w >= 1620,
            "no grey beside it: {x} {w}"
        );
        assert!(w < 1620 + 1620 / SLACK, "and all of it in view");
    }

    #[test]
    fn paging_moves_only_its_way_from_the_page_in_focus() {
        let mut reading = slides();
        let view = reading.fit(1620);
        let to = |view: &Viewport, turn| {
            reading
                .turn(view, turn)
                .map(|then| reading.current(&then))
        };
        assert_eq!(
            reading.current(&view),
            0,
            "two slides are in view"
        );
        assert_eq!(to(&view, Paging::Previous), None);
        assert_eq!(to(&view, Paging::Next), Some(1));
        let next = reading.reach(&view, 1);
        assert_eq!(to(&next, Paging::Previous), Some(0));
        let end = reading.reach(&view, 5);
        assert_eq!(to(&end, Paging::Next), None);
        assert_eq!(to(&end, Paging::Last), None);
        assert_eq!(to(&end, Paging::First), Some(0));
    }

    #[test]
    fn the_page_that_is_half_in_view_is_in_focus() {
        let mut reading = letters();
        let view = reading.fit(1620);
        let focus = |down| reading.current(&view.shift(0, down));
        assert_eq!(focus(900), 0, "more than half of the first");
        assert_eq!(focus(1200), 1);
        let far = view.zoomed(25, 1620);
        assert_eq!(reading.current(&far), 0, "the first of many");
        let deep = view.zoomed(400, 1620);
        assert_eq!(reading.current(&deep.shift(0, 9000)), 0);
        assert_eq!(reading.current(&deep.shift(0, 9600)), 1);
    }

    #[test]
    fn a_turn_keeps_the_zoom_and_starts_where_the_page_was_begun() {
        let mut reading = letters();
        let view = reading.fit(1620);
        let close = pinched(&mut reading, view, 800);
        assert!(close.zoom() > 160);
        let (x, y) = at(&reading, &close, 0);
        let down = moved(&mut reading, close, (0, -900));
        let next = reading
            .turn(&down, Paging::Next)
            .unwrap();
        assert_eq!(next.zoom(), close.zoom());
        assert_eq!(
            at(&reading, &next, 1),
            (x, y),
            "as the first was begun"
        );
        let aside = moved(&mut reading, down, (-600, 0));
        let next = reading
            .turn(&aside, Paging::Next)
            .unwrap();
        assert_eq!(at(&reading, &next, 1), (x, y), "a column read on");
        let right = moved(&mut reading, close, (-200, 0));
        let next = reading
            .turn(&right, Paging::Next)
            .unwrap();
        assert_eq!(at(&reading, &next, 1), (x - 200, y), "set right");
    }

    #[test]
    fn a_page_across_the_screen_only_moves_up_and_down() {
        let mut reading = letters();
        let view = reading.fit(1620);
        let (x, _) = at(&reading, &view, 0);
        let down = moved(&mut reading, view, (-200, -500));
        assert_eq!(at(&reading, &down, 0), (x, -500));
        let above = moved(&mut reading, down, (0, 900));
        assert_eq!(
            at(&reading, &above, 0),
            (x, 0),
            "nothing above it"
        );
        let end = (0..8).fold(view, |view, _| {
            moved(&mut reading, view, (0, -2000))
        });
        assert_eq!(
            at(&reading, &end, 5),
            (x, 0),
            "nor under the last"
        );
        let close = pinched(&mut reading, view, 800);
        let (_, (w, _)) = reading.shown(&close, 0);
        let edge = moved(&mut reading, close, (-5000, 0));
        assert_eq!(
            at(&reading, &edge, 0).0,
            1620 - w,
            "nor beside it"
        );
    }

    #[test]
    fn a_zoom_near_the_screen_s_width_fills_it() {
        let mut reading = letters();
        let view = reading.fit(1620);
        let far = pinched(&mut reading, view, 200);
        assert!(far.zoom() < view.zoom() / 2 + 2);
        let back = pinched(&mut reading, far, 770);
        assert_eq!(back.zoom(), view.zoom());
        assert_eq!(
            at(&reading, &back, 1).1,
            0,
            "the page under the fingers"
        );
    }

    #[test]
    fn a_page_that_fills_the_screen_still_does_once_it_is_turned() {
        let mut reading = letters();
        let view = reading.fit(1620);
        let down = moved(&mut reading, view, (0, -300));
        let wide = reading.widen(down, 2160);
        let (at, (w, _)) = reading.shown(&wide, 0);
        assert!(at.x <= 0 && at.x + w >= 2160, "{at:?} {w}");
        assert!(
            (at.y + 400).abs() < 12,
            "the same line at its top: {at:?}"
        );
        let left = reading.last(&down);
        assert_eq!(reading.resume(left, 2160).zoom(), wide.zoom());
        let left = reading.last(&wide);
        assert_eq!(reading.resume(left, 1620).zoom(), view.zoom());
        reading.wide = 2160;
        let back = reading.widen(wide, 1620);
        assert_eq!(back.zoom(), view.zoom());
    }

    #[test]
    fn at_deep_zoom_the_next_page_is_rendered_before_paging_to_it() {
        let mut reading = slides();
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

    #[test]
    fn the_last_screen_resumes_where_it_was() {
        let mut reading = slides();
        let view = reading.fit(1620);
        let away = reading.reach(&view, 3);
        let resumed = reading.resume(reading.last(&away), 1620);
        assert_eq!(reading.current(&resumed), 3);
        let at = |v: &Viewport| v.sp(Point::new(0, 0));
        assert_eq!(at(&resumed), at(&away));
    }

    #[test]
    fn a_page_left_a_little_narrower_than_the_screen_fills_it() {
        let mut reading = letters();
        let view = reading.fit(1620);
        let old = Viewport::fit(
            reading.layout().usual(),
            1380,
            Point::new(120, 40),
        );
        let last = reading.last(&old);
        assert_eq!(reading.resume(last, 1620), view);
    }
}
