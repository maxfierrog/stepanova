//! # Focus Module
//!
//! How the view moves over what is read frame by frame, a book's pages or a
//! session's turns, and over a note, which has none. Everything is told from
//! the frame in focus, the first at least half in view. A document opens
//! with that as wide as the screen, from its top. Turning keeps the zoom,
//! and shows the next page from where the person began the last one: its
//! corner, or the part they zoomed to; a turn, from its top. A frame no
//! wider than the screen stays in its middle, so that a finger only moves it
//! up and down.
//!
//! A zoom stops where a frame is as wide as the screen, and, if that shows
//! too little of a page, where all of it shows. It stops with the frame
//! square on the screen, whatever part of it was on view: at its top, or at
//! its foot if that is nearer, unless both are far. A note's stops are the
//! size it is written at and all that is written on it.

use std::iter;

use stepanova_core::geom;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::meta::Last;
use stepanova_ui::geom::PANEL;
use stepanova_ui::geom::Point;
use stepanova_ui::geom::tall;
use stepanova_ui::viewport::FULL;
use stepanova_ui::viewport::Viewport;
use stepanova_ui::viewport::middle;

use crate::canvas::layout::Layout;
use crate::canvas::panels::Paging;

/* CONSTANTS */

/// How much taller than the screen a page may be and still show whole, as
/// one part in so many of it: a zoom is a whole percent.
const SLACK: i32 = 64;
/// How near an edge of the screen that of a frame must be to go there once
/// a zoom stops, as one part in so many of the screen's height.
const NEAR: i32 = 6;
/// How far right of where a page was begun the person may still be only
/// setting it right, as one part in so many of the screen's width.
const ASIDE: i32 = 4;
/// How many times larger, in percent, a page as wide as the screen must be
/// than one that shows whole for a zoom to stop at both.
const APART: u32 = 115;
/// How high the foot of a session's last turn may go, as one part in so
/// many of the screen's height, for the sheet under it to come into view.
const RISE: i32 = 3;
/// The room kept round all that is written on a note, in pixels, clear of
/// the tool panels.
const EDGE: i32 = 80;

/* TYPE ALIASES */

/// Two fingers, or one twice.
type Hands = [Point; 2];

/* API STRUCTURES */

/// How a document in frames is read, on a screen `wide` across: where on a
/// frame the person `began` it, at what zoom.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Focus {
    began: (geom::Point, u32),
    wide: i32,
}

/* IMPLEMENTATIONS */

impl Default for Focus {
    fn default() -> Self {
        Self {
            began: Default::default(),
            wide: PANEL.0,
        }
    }
}

impl Focus {
    /// How wide the screen it is read on is.
    pub(crate) fn wide(&self) -> i32 {
        self.wide
    }

    /// The view of the first frame on a screen `wide` across: as wide as
    /// that, from the top.
    pub(crate) fn fit(&mut self, layout: &Layout, wide: i32) -> Viewport {
        self.wide = wide;
        let zoom = Viewport::filling(layout.usual(), wide);
        let view = Viewport::default().zoomed(zoom, wide);
        self.anew(layout, view)
    }

    /// The view at `last`, a screen left before, on a screen `wide` across.
    /// A frame that filled the screen or showed whole, turned as it was
    /// then, does again; one that nearly filled it, fills it.
    pub(crate) fn resume(
        &mut self,
        layout: &Layout,
        last: Last,
        wide: i32,
    ) -> Viewport {
        self.wide = wide;
        let page = last.page.map(|page| page as usize);
        let corner = layout.corner(page.unwrap_or_default());
        let view = Viewport::from(last, corner);
        let n = page.unwrap_or_else(|| self.current(layout, &view));
        let (zoom, fill) = (view.zoom(), self.stops(layout, n)[0]);
        let before = Focus {
            wide: tall(wide),
            ..*self
        };
        let stays = self
            .stops(layout, n)
            .contains(&zoom);
        let turned = before
            .stops(layout, n)
            .contains(&zoom);
        let nearly = (4 * fill..5 * fill).contains(&(5 * zoom));
        let view = match (stays, turned, nearly) {
            (true, ..) => view,
            (_, true, _) => before.turned(layout, view, n, wide),
            (.., true) => self.squared(layout, view.zoomed(fill, wide), n),
            _ => view,
        };
        self.anew(layout, view)
    }

    /// The view on a screen now `wide` across of what `view` showed: a frame
    /// that filled the screen still does, and a page that showed whole.
    pub(crate) fn widen(
        &mut self,
        layout: &Layout,
        view: Viewport,
        wide: i32,
    ) -> Viewport {
        let n = self.current(layout, &view);
        let view = self.turned(layout, view, n, wide);
        self.wide = wide;
        self.anew(layout, view)
    }

    /// The view after fingers moved from `from` to `to` over `view`, as
    /// [`Viewport::pinch`] has it, and whether a zoom stopped there: the
    /// frame under them is then square on the screen.
    pub(crate) fn pinch(
        &self,
        layout: &Layout,
        view: &Viewport,
        (from, to): (Hands, Hands),
    ) -> (Viewport, bool) {
        let n = layout.page(view.sp(middle(from)));
        let stops = self.stops(layout, n);
        let then = view.pinch(from, to, &stops);
        let stopped =
            then.zoom() != view.zoom() && stops.contains(&then.zoom());
        let then = match stopped {
            true => self.squared(layout, then, n),
            false => then,
        };
        (self.settle(layout, then), stopped)
    }

    /// Takes that the person moved the view to `view`. Where they zoom to
    /// is where a page begins. Until they zoom again, so is wherever they
    /// go further up it, or left, or only a little right, to set it right;
    /// further down, or right, they read on. Returns the view as the
    /// document is seen from there.
    pub(crate) fn begin(
        &mut self,
        layout: &Layout,
        view: Viewport,
    ) -> Viewport {
        let view = self.settle(layout, view);
        let corner = view.sp(Point::new(0, 0));
        let top = layout
            .corner(self.current(layout, &view))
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

    /// The screen `view` shows, kept relative to the frame in focus.
    pub(crate) fn last(&self, layout: &Layout, view: &Viewport) -> Last {
        let page = self.current(layout, view);
        view.last(Some(page as u32), layout.corner(page))
    }

    /// The frame in focus at `view`, from 0: the first that is half in view,
    /// or takes half the screen, or else the one that takes the most of it.
    pub(crate) fn current(&self, layout: &Layout, view: &Viewport) -> usize {
        let tall = tall(self.wide);
        let first = layout.page(view.sp(Point::new(0, 0)));
        let seen: Vec<(usize, i32, bool)> = (first..layout.len())
            .map(|n| (n, shown(layout, view, n)))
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
    /// way: Next on the last frame, read halfway down, stays put rather than
    /// going back.
    pub(crate) fn turn(
        &self,
        layout: &Layout,
        view: &Viewport,
        turn: Paging,
    ) -> Option<Viewport> {
        let current = self.current(layout, view);
        let last = layout.len().saturating_sub(1);
        let n = match turn {
            Paging::Previous => current.saturating_sub(1),
            Paging::Next => (current + 1).min(last),
            Paging::Last => last,
            Paging::First => 0,
        };
        let then = self.reach(layout, view, n);
        let height = |view: &Viewport| view.sp(Point::new(0, 0)).y;
        let along = match turn {
            Paging::First | Paging::Previous => height(&then) < height(view),
            Paging::Next | Paging::Last => height(&then) > height(view),
        };
        along.then_some(then)
    }

    /// The view from `view` of frame `n`, from where the person began the
    /// last, or from its top if the screen shows all of it, or it is a turn.
    pub(crate) fn reach(
        &self,
        layout: &Layout,
        view: &Viewport,
        n: usize,
    ) -> Viewport {
        let (_, (_, h)) = shown(layout, view, n);
        let past = h - tall(self.wide);
        let (began, _) = self.began;
        let down = match layout.ends() && past > tall(self.wide) / SLACK {
            true => (-view.length(Sp(-began.y.0))).min(past),
            false => 0,
        };
        let top = view.top(layout.corner(n).y, -down);
        self.settle(layout, top.left(began.x, 0))
    }
}

/* Utilities for Focus */

impl Focus {
    /// The zooms to stop at over frame `n`: as wide as the screen, first,
    /// and, for a page of which that shows too little, whole.
    fn stops(&self, layout: &Layout, n: usize) -> Vec<u32> {
        let (w, h) = layout.extent(n);
        let fill = Viewport::filling(w, self.wide);
        let corner = Point::new(0, 0);
        let whole = Viewport::fit(h, tall(self.wide), corner).zoom();
        let apart = layout.ends() && APART * whole < 100 * fill;
        iter::once(fill)
            .chain(apart.then_some(whole))
            .collect()
    }

    /// The view on a screen `wide` across of what `view` shows of frame `n`
    /// on one as wide as this.
    fn turned(
        &self,
        layout: &Layout,
        view: Viewport,
        n: usize,
        wide: i32,
    ) -> Viewport {
        let then = Focus { wide, ..*self };
        let (was, is) = (self.stops(layout, n), then.stops(layout, n));
        let across = view.across(self.wide, wide);
        match was
            .iter()
            .position(|stop| *stop == view.zoom())
        {
            Some(0) => across.zoomed(is[0], wide),
            Some(_) => {
                let zoom = is.last().copied().unwrap_or(is[0]);
                across
                    .zoomed(zoom, wide)
                    .top(layout.corner(n).y, 0)
            },
            None => across,
        }
    }

    /// `view`, settled, and all that is read from it on begun there.
    fn anew(&mut self, layout: &Layout, view: Viewport) -> Viewport {
        let view = self.settle(layout, view);
        let corner = view.sp(Point::new(0, 0));
        self.began = (geom::Point::new(corner.x, Sp(0)), view.zoom());
        view
    }

    /// `view` with frame `n` square on the screen: its top at that of the
    /// screen if it is about as tall, and otherwise whichever of its top and
    /// its foot is nearer that of the screen, if it is near.
    fn squared(&self, layout: &Layout, view: Viewport, n: usize) -> Viewport {
        let (at, (_, h)) = shown(layout, &view, n);
        let past = h - tall(self.wide);
        let near = tall(self.wide) / NEAR;
        let nearest = match at.y.abs() <= (at.y + past).abs() {
            true => at.y,
            false => at.y + past,
        };
        match (past.abs() < near, nearest.abs() < near) {
            (true, _) => view.top(layout.corner(n).y, 0),
            (_, true) => view.shift(0, nearest),
            _ => view,
        }
    }

    /// `view` with nothing beside the frames that is not there to see: one
    /// that fills the screen or less in its middle, one wider up to its
    /// edges, nothing above the first, and the last no higher than it must
    /// be to be read to its end, or, in a session, to show what it waits
    /// for. What is settled stays as it is.
    fn settle(&self, layout: &Layout, view: Viewport) -> Viewport {
        let (wide, tall) = (self.wide, tall(self.wide));
        let last = layout.len().saturating_sub(1);
        let foot = match layout.ends() {
            false => tall / RISE,
            true => tall,
        };
        let (top, _) = shown(layout, &view, 0);
        let (end, (_, h)) = shown(layout, &view, last);
        let least = (foot - h).min(0);
        let view = match (top.y > 0, end.y < least) {
            (true, _) => view.top(layout.corner(0).y, 0),
            (_, true) => view.top(layout.corner(last).y, least),
            _ => view,
        };
        let n = self.current(layout, &view);
        let (at, (w, _)) = shown(layout, &view, n);
        let column = match view.zoom() <= self.stops(layout, n)[0] {
            false => at.x.clamp((wide - w).min(0), 0),
            true => (wide - w) / 2,
        };
        match column == at.x {
            false => view.left(layout.corner(n).x, column),
            true => view,
        }
    }
}

/// The view of a note after fingers moved from `from` to `to` over `view`,
/// on a screen `wide` across, and whether a zoom stopped there: at the size
/// it is written at, its own edges at those of the screen if they are near;
/// or with all its `writing` in the middle, if that takes more than a
/// screen.
pub(crate) fn roam(
    view: &Viewport,
    (from, to): (Hands, Hands),
    wide: i32,
    writing: Option<Rect>,
) -> (Viewport, bool) {
    let all = writing.and_then(|rect| Some((rect, whole(rect, wide)?)));
    let stops: Vec<u32> = iter::once(FULL)
        .chain(all.map(|(_, zoom)| zoom))
        .collect();
    let then = view.pinch(from, to, &stops);
    let stopped = then.zoom() != view.zoom() && stops.contains(&then.zoom());
    match (stopped, all) {
        (false, _) => (then, false),
        (_, Some((rect, zoom))) if zoom == then.zoom() => {
            let spare = |span: i32, a: Sp, b: Sp| {
                (span - then.length(Sp(b.0 - a.0))) / 2
            };
            let (min, max) = (rect.min, rect.max);
            let left = spare(wide, min.x, max.x);
            let top = spare(tall(wide), min.y, max.y);
            let then = then.left(min.x, left);
            (then.top(min.y, top), true)
        },
        _ => {
            let home = then.px(geom::Point::default());
            let near = |off: i32, span: i32| match off.abs() < span / NEAR {
                true => off,
                false => 0,
            };
            let (dx, dy) = (near(home.x, wide), near(home.y, tall(wide)));
            (then.shift(dx, dy), true)
        },
    }
}

/// The zoom at which `rect` of a note shows whole on a screen `wide` across,
/// if there is one, plainly less than the size the note is written at.
fn whole(rect: Rect, wide: i32) -> Option<u32> {
    let size = (
        Sp(rect.max.x.0 - rect.min.x.0),
        Sp(rect.max.y.0 - rect.min.y.0),
    );
    let room = (wide - 2 * EDGE, tall(wide) - 2 * EDGE);
    let fits = |length, span| Viewport::fit(length, span, Point::new(0, 0));
    let view = [fits(size.0, room.0), fits(size.1, room.1)]
        .into_iter()
        .min_by_key(Viewport::zoom)?;
    let shows =
        view.length(size.0) <= wide && view.length(size.1) <= tall(wide);
    (shows && APART * view.zoom() < 100 * FULL).then(|| view.zoom())
}

/// Where the top left corner of frame `n` is on the screen at `view`, and
/// the frame's size there.
fn shown(layout: &Layout, view: &Viewport, n: usize) -> (Point, (i32, i32)) {
    let (w, h) = layout.extent(n);
    let at = view.px(layout.corner(n));
    (at, (view.length(w), view.length(h)))
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::geom::Scale;
    use stepanova_core::glyph::GlyphID;

    /// A document read on a screen: its frames, and where the person is.
    struct Read {
        layout: Layout,
        focus: Focus,
    }

    impl Read {
        /// Six pages, each `width` by `height` points.
        fn pages(width: i64, height: i64) -> Self {
            let size = (Sp(width * 65_536), Sp(height * 65_536));
            Self {
                layout: Layout::column(&[size; 6]),
                focus: Focus::default(),
            }
        }

        fn slides() -> Self {
            Self::pages(960, 540)
        }

        fn letters() -> Self {
            Self::pages(612, 792)
        }

        /// A session's turns, 1620 pixels wide and each of `heights` tall,
        /// at 100 % zoom.
        fn turns(heights: &[i64]) -> Self {
            let px = |n: i64| Scale::PANEL.sp(n);
            let frames = heights
                .iter()
                .zip(1..)
                .scan(0, |top, (tall, id)| {
                    let at = geom::Point::new(Sp(0), px(*top));
                    *top += tall + 40;
                    Some((GlyphID(id), at, (px(1620), px(*tall))))
                })
                .collect();
            Self {
                layout: Layout::new(frames),
                focus: Focus::default(),
            }
        }

        fn fit(&mut self, wide: i32) -> Viewport {
            self.focus.fit(&self.layout, wide)
        }

        fn widen(&mut self, view: Viewport, wide: i32) -> Viewport {
            self.focus
                .widen(&self.layout, view, wide)
        }

        fn resume(&mut self, last: Last, wide: i32) -> Viewport {
            self.focus
                .resume(&self.layout, last, wide)
        }

        fn last(&self, view: &Viewport) -> Last {
            self.focus.last(&self.layout, view)
        }

        fn current(&self, view: &Viewport) -> usize {
            self.focus
                .current(&self.layout, view)
        }

        fn turn(&self, view: &Viewport, turn: Paging) -> Option<Viewport> {
            self.focus
                .turn(&self.layout, view, turn)
        }

        /// Where frame `n` is on the screen at `view`, and its size.
        fn shown(&self, view: &Viewport, n: usize) -> (Point, (i32, i32)) {
            shown(&self.layout, view, n)
        }

        /// The view after two fingers `apart` round `at` went `to` apart.
        fn pinched(
            &mut self,
            view: Viewport,
            at: (i32, i32),
            (apart, to): (i32, i32),
        ) -> (Viewport, bool) {
            let hands = |apart: i32| {
                [-1, 1].map(|side| Point::new(at.0 + side * apart / 2, at.1))
            };
            let hands = (hands(apart), hands(to));
            let (then, stopped) = self
                .focus
                .pinch(&self.layout, &view, hands);
            let begun = self
                .focus
                .begin(&self.layout, then);
            assert_eq!(begun, then, "what the marks show is what is had");
            (then, stopped)
        }

        /// The view after two fingers round the middle of the screen, 400
        /// apart, went `to` apart.
        fn drawn(&mut self, view: Viewport, to: i32) -> Viewport {
            let middle = (self.focus.wide / 2, tall(self.focus.wide) / 2);
            self.pinched(view, middle, (400, to))
                .0
        }

        /// The view after a finger moved by `dx` and `dy`.
        fn moved(&mut self, view: Viewport, (dx, dy): (i32, i32)) -> Viewport {
            let from = Point::new(800, 1000);
            let to = Point::new(800 + dx, 1000 + dy);
            let (then, _) =
                self.focus
                    .pinch(&self.layout, &view, ([from; 2], [to; 2]));
            self.focus
                .begin(&self.layout, then)
        }
    }

    /// Where the top left corner of frame `n` is on the screen.
    fn at(read: &Read, view: &Viewport, n: usize) -> (i32, i32) {
        let (at, _) = read.shown(view, n);
        (at.x, at.y)
    }

    #[test]
    fn a_document_opens_with_its_first_frame_across_the_screen_from_the_top() {
        [
            Read::letters(),
            Read::slides(),
            Read::turns(&[2560]),
        ]
        .into_iter()
        .flat_map(|read| [1620, 2160].map(|wide| (read.layout.clone(), wide)))
        .for_each(|(layout, wide)| {
            let focus = Focus::default();
            let mut read = Read { layout, focus };
            let view = read.fit(wide);
            let (at, (w, _)) = read.shown(&view, 0);
            assert_eq!(at.y, 0);
            let clear = at.x <= 0 && at.x + w >= wide;
            assert!(clear, "no grey beside it: {at:?} {w}");
            let less = view.zoomed(view.zoom() - 1, wide);
            let (_, (w, _)) = read.shown(&less, 0);
            assert!(w < wide, "and all of it in view");
        });
    }

    #[test]
    fn paging_moves_only_its_way_from_the_page_in_focus() {
        let mut read = Read::slides();
        let view = read.fit(1620);
        let to = |view: &Viewport, turn| {
            read.turn(view, turn)
                .map(|then| read.current(&then))
        };
        assert_eq!(read.current(&view), 0, "two slides are in view");
        assert_eq!(to(&view, Paging::Previous), None);
        assert_eq!(to(&view, Paging::Next), Some(1));
        let reach = |n| {
            read.focus
                .reach(&read.layout, &view, n)
        };
        assert_eq!(to(&reach(1), Paging::Previous), Some(0));
        let end = reach(5);
        assert_eq!(to(&end, Paging::Next), None);
        assert_eq!(to(&end, Paging::Last), None);
        assert_eq!(to(&end, Paging::First), Some(0));
    }

    #[test]
    fn the_page_that_is_half_in_view_is_in_focus() {
        let mut read = Read::letters();
        let view = read.fit(1620);
        let focus = |down| read.current(&view.shift(0, down));
        assert_eq!(focus(900), 0, "more than half of the first");
        assert_eq!(focus(1200), 1);
        let far = view.zoomed(25, 1620);
        assert_eq!(read.current(&far), 0, "the first of many");
        let deep = view.zoomed(400, 1620);
        assert_eq!(read.current(&deep.shift(0, 9000)), 0);
        assert_eq!(read.current(&deep.shift(0, 9600)), 1);
    }

    #[test]
    fn a_turn_keeps_the_zoom_and_starts_where_the_page_was_begun() {
        let mut read = Read::letters();
        let view = read.fit(1620);
        let close = read.drawn(view, 800);
        assert!(close.zoom() > 160);
        let (x, y) = at(&read, &close, 0);
        let down = read.moved(close, (0, -900));
        let next = read
            .turn(&down, Paging::Next)
            .unwrap();
        assert_eq!(next.zoom(), close.zoom());
        assert_eq!(
            at(&read, &next, 1),
            (x, y),
            "as the first was begun"
        );
        let aside = read.moved(down, (-600, 0));
        let next = read
            .turn(&aside, Paging::Next)
            .unwrap();
        assert_eq!(at(&read, &next, 1), (x, y), "a column read on");
        let right = read.moved(close, (-200, 0));
        let next = read
            .turn(&right, Paging::Next)
            .unwrap();
        let set = Point::new(x - 200, y);
        let gap = read.shown(&next, 1).0.gap(set);
        assert!(gap < 1.5, "set right, to a pixel: {gap}");
    }

    #[test]
    fn a_page_across_the_screen_only_moves_up_and_down() {
        let mut read = Read::letters();
        let view = read.fit(1620);
        let (x, _) = at(&read, &view, 0);
        let down = read.moved(view, (-200, -500));
        assert_eq!(at(&read, &down, 0), (x, -500));
        let above = read.moved(down, (0, 900));
        assert_eq!(at(&read, &above, 0), (x, 0), "nothing above it");
        let end = (0..8).fold(view, |view, _| read.moved(view, (0, -2000)));
        assert_eq!(at(&read, &end, 5), (x, 0), "nor under the last");
        let close = read.drawn(view, 800);
        let (_, (w, _)) = read.shown(&close, 0);
        let edge = read.moved(close, (-5000, 0));
        assert_eq!(at(&read, &edge, 0).0, 1620 - w, "nor beside it");
    }

    #[test]
    fn a_zoom_near_the_screens_width_fills_it() {
        let mut read = Read::letters();
        let view = read.fit(1620);
        let far = read.drawn(view, 200);
        assert!(far.zoom() < view.zoom() / 2 + 2);
        let back = read.drawn(far, 770);
        assert_eq!(back.zoom(), view.zoom());
        assert_eq!(
            at(&read, &back, 1).1,
            0,
            "the page under the fingers"
        );
    }

    #[test]
    fn a_page_too_tall_for_the_screen_also_stops_where_it_shows_whole() {
        let mut read = Read::letters();
        let view = read.fit(2160);
        assert_eq!(
            read.focus
                .stops(&read.layout, 0)
                .len(),
            2
        );
        let down = read.moved(view, (0, -700));
        let (whole, stopped) = read.pinched(down, (1080, 800), (700, 400));
        assert!(stopped);
        let (at, (w, h)) = read.shown(&whole, 0);
        assert!(at.y == 0 && h <= 1620 && h > 1580, "{at:?} {h}");
        assert!((2 * at.x + w - 2160).abs() < 3, "in the middle");
        let next = read
            .turn(&whole, Paging::Next)
            .unwrap();
        assert_eq!(
            read.shown(&next, 1).0,
            at,
            "and the next likewise"
        );
        let upright = read.widen(next, 1620);
        let (at, (w, _)) = read.shown(&upright, 1);
        assert_eq!(at.y, 0);
        assert!(
            w >= 1620,
            "whole on its side, it fills the screen upright"
        );
        let mut upright = Read::letters();
        upright.fit(1620);
        let one = upright
            .focus
            .stops(&upright.layout, 0);
        assert_eq!(one.len(), 1, "where both are about the same, one");
        let slides = Read::slides();
        assert_eq!(
            slides
                .focus
                .stops(&slides.layout, 0)
                .len(),
            1
        );
    }

    /// Whether an edge of the frame under the fingers is at its screen's,
    /// or both are far from theirs.
    fn square(read: &Read, view: &Viewport, n: usize) -> bool {
        let tall = tall(read.focus.wide);
        let (at, (_, h)) = read.shown(view, n);
        let (top, foot) = (at.y, at.y + h - tall);
        let near = |off: i32| off.abs() < tall / NEAR;
        top == 0 || foot == 0 || !(near(top) || near(foot))
    }

    #[test]
    fn wherever_a_zoom_stops_from_the_frame_is_square_on_the_screen() {
        let kinds = [
            Read::pages(306, 1200),
            Read::turns(&[700, 5200, 400, 2560]),
            Read::letters(),
            Read::slides(),
        ];
        let spreads = [(300, 700), (300, 520), (700, 300), (900, 200)];
        kinds
            .into_iter()
            .flat_map(|read| {
                [1620, 2160].map(|wide| (read.layout.clone(), wide))
            })
            .for_each(|(layout, wide)| {
                let focus = Focus::default();
                let mut read = Read { layout, focus };
                let first = read.fit(wide);
                (0..240).for_each(|n| {
                    let (dx, dy) = ((n % 7) * 190, n * 97 % 9000);
                    let (before, after) = (
                        spreads[n as usize % 4],
                        spreads[n as usize / 4 % 4],
                    );
                    let at = (200 + n * 131 % (wide - 400), 300 + n * 7 % 900);
                    let (apart, _) = read.pinched(first, at, before);
                    let away = read.moved(apart, (-dx, -dy));
                    let under = read
                        .layout
                        .page(away.sp(Point::new(at.0, at.1)));
                    let (then, stopped) = read.pinched(away, at, after);
                    let (corner, (w, _)) = read.shown(&then, under);
                    let fills = then.zoom()
                        == read
                            .focus
                            .stops(&read.layout, under)[0];
                    let last = under + 1 == read.layout.len();
                    assert!(
                        !stopped || last || square(&read, &then, under),
                        "{n}: {corner:?}"
                    );
                    assert!(
                        !(stopped && fills)
                            || (corner.x <= 0 && corner.x + w >= wide),
                        "{n}: grey beside it: {corner:?} {w}"
                    );
                });
            });
    }

    #[test]
    fn a_page_that_fills_the_screen_still_does_once_it_is_turned() {
        let mut read = Read::letters();
        let view = read.fit(1620);
        let down = read.moved(view, (0, -300));
        let left = read.last(&down);
        let wide = read.widen(down, 2160);
        let (at, (w, _)) = read.shown(&wide, 0);
        assert!(at.x <= 0 && at.x + w >= 2160, "{at:?} {w}");
        assert!(
            (at.y + 400).abs() < 12,
            "the same line at its top: {at:?}"
        );
        assert_eq!(read.resume(left, 2160).zoom(), wide.zoom());
        let left = read.last(&wide);
        let back = read.widen(wide, 1620);
        assert_eq!(back.zoom(), view.zoom());
        assert_eq!(read.resume(left, 1620).zoom(), view.zoom());
    }

    #[test]
    fn the_last_screen_resumes_where_it_was() {
        let mut read = Read::slides();
        let view = read.fit(1620);
        let away = read
            .focus
            .reach(&read.layout, &view, 3);
        let resumed = read.resume(read.last(&away), 1620);
        assert_eq!(read.current(&resumed), 3);
        let at = |v: &Viewport| v.sp(Point::new(0, 0));
        assert_eq!(at(&resumed), at(&away));
    }

    #[test]
    fn a_frame_left_a_little_narrower_than_the_screen_fills_it() {
        [Read::letters(), Read::turns(&[2560, 700])]
            .into_iter()
            .for_each(|mut read| {
                let view = read.fit(1620);
                let width = read.layout.usual();
                let old = Viewport::fit(width, 1380, Point::new(120, 40));
                let last = old.last(None, geom::Point::default());
                let then = read.resume(last, 1620);
                assert_eq!(then.zoom(), view.zoom());
                assert_eq!(at(&read, &then, 0), at(&read, &view, 0));
            });
    }

    #[test]
    fn a_session_pages_by_turns_from_their_tops_and_shows_what_it_awaits() {
        let mut read = Read::turns(&[700, 5200, 400]);
        let view = read.fit(1620);
        let down = read.moved(view, (0, -300));
        let answer = read
            .turn(&down, Paging::Next)
            .unwrap();
        assert_eq!(at(&read, &answer, 1), (0, 0), "from its top");
        let on = read.moved(answer, (0, -2600));
        assert_eq!(read.current(&on), 1, "read halfway down");
        let last = read
            .turn(&on, Paging::Next)
            .unwrap();
        assert_eq!(at(&read, &last, 2), (0, 0));
        assert_eq!(read.turn(&last, Paging::Next), None);
        let back = read
            .turn(&last, Paging::Previous)
            .unwrap();
        assert_eq!(at(&read, &back, 1), (0, 0));
        let mut long = Read::turns(&[3000]);
        let view = long.fit(1620);
        let end = long.moved(view, (0, -9000));
        let foot = at(&long, &end, 0).1 + 3000;
        assert_eq!(foot, 2160 / RISE, "room for the sheet under it");
    }

    #[test]
    fn a_note_stops_at_its_own_size_and_where_all_of_it_shows() {
        let px = |x: i64, y: i64| {
            geom::Point::new(Scale::PANEL.sp(x), Scale::PANEL.sp(y))
        };
        let hands = |apart: i32| {
            [-1, 1].map(|side| Point::new(810 + side * apart / 2, 1080))
        };
        let writing = Some(Rect {
            min: px(-400, 100),
            max: px(2400, 3000),
        });
        let view = Viewport::default();
        let far = |to| roam(&view, (hands(600), hands(to)), 1620, writing);
        let (all, stopped) = far(330);
        assert!(stopped, "{}", all.zoom());
        let (a, b) = (all.px(px(-400, 100)), all.px(px(2400, 3000)));
        assert!(a.x >= EDGE && b.x <= 1620 - EDGE, "{a:?} {b:?}");
        assert!((a.x + b.x - 1620).abs() < 4, "in the middle");
        assert!((a.y + b.y - 2160).abs() < 4, "{a:?} {b:?}");
        let back = |view: Viewport, to| {
            roam(&view, (hands(300), hands(to)), 1620, writing)
        };
        let near = Viewport::default()
            .shift(60, 90)
            .zoomed(50, 1620);
        let (home, stopped) = back(near.top(Sp(0), 500), 610);
        assert_eq!((home.zoom(), stopped), (FULL, true));
        assert_eq!(home.px(px(0, 0)).x, 0, "its edge at the screen's");
        let small = Some(Rect {
            min: px(100, 100),
            max: px(900, 900),
        });
        let one = roam(&view, (hands(600), hands(330)), 1620, small);
        assert!(!one.1, "all of it shows as it is");
    }
}
