//! # Viewport Module
//!
//! Where a note is seen from: the document point at the screen's top left
//! pixel, and the zoom. A view maps document sp to panel pixels and back,
//! exactly: a pixel written at a view maps back to the same pixel. Two
//! fingers move a view; pinching zooms it about the point between them.

use stepanova_core::geom;
use stepanova_core::geom::Scale;
use stepanova_core::geom::Sp;
use stepanova_core::meta::Last;
use tiny_skia::Transform;

use crate::ui::geom::Point;

/* CONSTANTS */

const ZOOM: (u32, u32) = (25, 800);
/// How much two fingers spread or close to zoom, as a share of how far
/// apart they began: less is only a hand that moves the page.
const STEADY: f64 = 0.15;
/// And as a share of how far they go together, which a hand that moves the
/// page a long way spreads them by too.
const DRIFT: f64 = 0.5;
/// How far past that they go, as a natural logarithm, before the page is
/// drawn as much closer as they spread: until then it is less, from nothing
/// at all, so that no zoom is out of reach.
const EASE: f64 = 0.28;
/// How near a zoom comes to the one to stop at, as a natural logarithm, and
/// stops there: as near from either side.
const CATCH: f64 = 0.08;
/// How many times further one way than the other the page goes to go
/// straight.
const STRAIGHT: i32 = 3;
/// The zoom at which a note is as large as it is written, in percent.
pub(crate) const FULL: u32 = 100;

/* API STRUCTURES */

/// A note's view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Viewport {
    origin: geom::Point,
    zoom: u32,
}

/* IMPLEMENTATIONS */

impl Default for Viewport {
    fn default() -> Self {
        Self {
            origin: geom::Point::default(),
            zoom: FULL,
        }
    }
}

impl Viewport {
    /// The pixel showing document point `at`.
    pub(crate) fn px(&self, at: geom::Point) -> Point {
        let scale = self.scale();
        let x = scale.px(at.x - self.origin.x);
        let y = scale.px(at.y - self.origin.y);
        Point::new(x as i32, y as i32)
    }

    /// The document point a pixel shows.
    pub(crate) fn sp(&self, at: Point) -> geom::Point {
        let scale = self.scale();
        let x = self.origin.x.0 + scale.sp(at.x.into()).0;
        let y = self.origin.y.0 + scale.sp(at.y.into()).0;
        geom::Point::new(Sp(x), Sp(y))
    }

    /// A document length in pixels.
    pub(crate) fn length(&self, sp: Sp) -> i32 {
        self.scale().px(sp) as i32
    }

    /// The least whole zoom at which `width` covers `span` pixels.
    pub(crate) fn filling(width: Sp, span: i32) -> u32 {
        let covers = |zoom: &u32| {
            let wide = Scale::zoom(*zoom).px(width);
            wide >= i64::from(span)
        };
        let full = Scale::zoom(FULL).px(width).max(1);
        let near = (i64::from(span) * i64::from(FULL) / full) as u32;
        let near = near.clamp(ZOOM.0, ZOOM.1);
        (near..near + 3)
            .find(covers)
            .unwrap_or(near)
            .min(ZOOM.1)
    }

    /// The view that fits `width` into `span` pixels at the largest whole
    /// zoom, with the document's origin at pixel `at`.
    pub(crate) fn fit(width: Sp, span: i32, at: Point) -> Self {
        let full = Scale::zoom(FULL).px(width).max(1);
        let zoom = (i64::from(span) * i64::from(FULL) / full) as u32;
        let zoom = zoom.clamp(ZOOM.0, ZOOM.1);
        let scale = Scale::zoom(zoom);
        let half = scale.sp(1).0 / 2;
        let x = -scale.sp(at.x.into()).0 - half;
        let y = -scale.sp(at.y.into()).0 - half;
        Self {
            origin: geom::Point::new(Sp(x), Sp(y)),
            zoom,
        }
    }

    /// The same view seen from a frame whose origin is `offset` in document
    /// space and whose content is scaled by `num / den`, as a placed
    /// portal's: points in that frame land where it shows them, to a whole
    /// percent of zoom.
    pub(crate) fn placed(
        self,
        offset: geom::Point,
        (num, den): (u32, u32),
    ) -> Self {
        let local = self.within(offset);
        let (num, den) = (i64::from(num.max(1)), i64::from(den.max(1)));
        let back = |v: Sp| Sp(v.0 * den / num);
        Self {
            origin: geom::Point::new(
                back(local.origin.x),
                back(local.origin.y),
            ),
            zoom: ((i64::from(self.zoom) * num / den).max(1)) as u32,
        }
    }

    /// The same view seen from a frame whose origin is `offset` in document
    /// space, such as a page: points in that frame land on the same pixels.
    pub(crate) fn within(self, offset: geom::Point) -> Self {
        let x = self.origin.x.0 - offset.x.0;
        let y = self.origin.y.0 - offset.y.0;
        Self {
            origin: geom::Point::new(Sp(x), Sp(y)),
            zoom: self.zoom,
        }
    }

    /// The view moved up or down so that document height `y` lands on
    /// pixel row `row`.
    pub(crate) fn top(self, y: Sp, row: i32) -> Self {
        let origin = y.0 - self.scale().sp(row.into()).0;
        Self {
            origin: geom::Point::new(self.origin.x, Sp(origin)),
            zoom: self.zoom,
        }
    }

    /// The view moved left or right so that document width `x` lands on
    /// pixel column `column`.
    pub(crate) fn left(self, x: Sp, column: i32) -> Self {
        let origin = x.0 - self.scale().sp(column.into()).0;
        Self {
            origin: geom::Point::new(Sp(origin), self.origin.y),
            zoom: self.zoom,
        }
    }

    /// Where document point `at` falls on the panel, to a fraction of a
    /// pixel: [`Self::px`] is its floor.
    pub(crate) fn exact(&self, at: geom::Point) -> (f64, f64) {
        let (num, den) = self.scale().ratio();
        let f = |v: i64| (i128::from(v) * i128::from(num)) as f64 / den as f64;
        (
            f(at.x.0 - self.origin.x.0),
            f(at.y.0 - self.origin.y.0),
        )
    }

    /// Pixels per point at this view, exactly as strokes are placed.
    pub(crate) fn density(&self) -> f32 {
        let (num, den) = self.scale().ratio();
        (num as f64 * 65_536.0 / den as f64) as f32
    }

    /// What takes the points of a note to where they are at this view, where
    /// `at` takes the panel's pixels to.
    pub(crate) fn points(&self, at: Transform) -> Transform {
        let (x, y) = self.exact(geom::Point::default());
        let scale = self.density();
        at.pre_translate(x as f32, y as f32)
            .pre_scale(scale, scale)
    }

    /// The zoom, in percent.
    pub(crate) fn zoom(&self) -> u32 {
        self.zoom
    }

    /// The view as a document's last screen, its top left point in the
    /// space of page `page`, whose frame starts at `frame`, or of the
    /// document if there is no page.
    pub(crate) fn last(&self, page: Option<u32>, frame: geom::Point) -> Last {
        let x = self.origin.x.0 - frame.x.0;
        let y = self.origin.y.0 - frame.y.0;
        Last {
            origin: geom::Point::new(Sp(x), Sp(y)),
            zoom: self.zoom,
            page,
        }
    }

    /// The view a document's last screen was seen from, its page's frame
    /// starting at `frame`.
    pub(crate) fn from(last: Last, frame: geom::Point) -> Self {
        let x = last.origin.x.0 + frame.x.0;
        let y = last.origin.y.0 + frame.y.0;
        Self {
            zoom: last.zoom.clamp(ZOOM.0, ZOOM.1),
            origin: geom::Point::new(Sp(x), Sp(y)),
        }
    }

    /// The view moved by `dx` whole pixel columns and `dy` rows, right and
    /// down, so everything keeps its place within its pixel.
    pub(crate) fn shift(self, dx: i32, dy: i32) -> Self {
        let by = |pixels: i32| self.scale().sp((-pixels).into()).0;
        let (x, y) = (self.origin.x.0 - by(dx), self.origin.y.0 - by(dy));
        Self {
            origin: geom::Point::new(Sp(x), Sp(y)),
            zoom: self.zoom,
        }
    }

    /// The view after two fingers moved from `from` to `to`, or one, from
    /// and to where both are. It zooms only if they plainly spread or
    /// closed, and settles on the nearest of the zooms `stops`, if one is
    /// near; otherwise the page goes along with them. Drawing no closer, it
    /// goes where they do. Drawing closer, what will fill the screen does,
    /// as the marks round it show: the document point they end at goes where
    /// they began.
    pub(crate) fn pinch(
        self,
        from: [Point; 2],
        to: [Point; 2],
        stops: &[u32],
    ) -> Self {
        let (a, b) = (middle(from), middle(to));
        let Some(ratio) = drawn(from, to) else {
            let (dx, dy) = straight(a.x - b.x, a.y - b.y);
            return self.shift(dx, dy);
        };
        let zoom = self.scaled(ratio, stops);
        match zoom > self.zoom {
            true => self.held(b, a, zoom),
            false => self.held(a, b, zoom),
        }
    }

    /// The view on a screen `to` wide of what a screen `from` wide showed
    /// across.
    pub(crate) fn across(self, from: i32, to: i32) -> Self {
        let ratio = f64::from(to) / f64::from(from.max(1));
        let middle = |wide| Point::new(wide / 2, 0);
        self.held(middle(from), middle(to), self.scaled(ratio, &[]))
    }

    /// The view at `zoom` with the same point at the middle of the top of a
    /// screen `wide` across.
    pub(crate) fn zoomed(self, zoom: u32, wide: i32) -> Self {
        let at = Point::new(wide / 2, 0);
        self.held(at, at, zoom)
    }
}

/* Utilities for Viewport */

impl Viewport {
    /// The zoom `ratio` times this one, or the nearest of `stops` if it is
    /// near.
    fn scaled(&self, ratio: f64, stops: &[u32]) -> u32 {
        let zoom = f64::from(self.zoom) * ratio;
        let off = |stop: u32| {
            (zoom / f64::from(stop.max(1)))
                .ln()
                .abs()
        };
        stops
            .iter()
            .copied()
            .filter(|stop| off(*stop) < CATCH)
            .min_by(|a, b| off(*a).total_cmp(&off(*b)))
            .unwrap_or(zoom.round() as u32)
            .clamp(ZOOM.0, ZOOM.1)
    }

    /// The view at `zoom` that has at `at` the document point this one has
    /// at `from`.
    fn held(self, from: Point, at: Point, zoom: u32) -> Self {
        let anchor = self.sp(from);
        let scale = Scale::zoom(zoom);
        let x = anchor.x.0 - scale.sp(at.x.into()).0;
        let y = anchor.y.0 - scale.sp(at.y.into()).0;
        Self {
            origin: geom::Point::new(Sp(x), Sp(y)),
            zoom,
        }
    }

    fn scale(&self) -> Scale {
        Scale::zoom(self.zoom)
    }
}

/// `dx` and `dy`, or only the longer if it is by far.
fn straight(dx: i32, dy: i32) -> (i32, i32) {
    match (dx.abs(), dy.abs()) {
        (x, y) if y > STRAIGHT * x => (0, dy),
        (x, y) if x > STRAIGHT * y => (dx, 0),
        _ => (dx, dy),
    }
}

/// How many times closer fingers that went from `from` to `to` draw the
/// page: nothing if they spread or closed no more than a hand that only
/// moves it does, and past that little by little, up to as much as they
/// spread.
fn drawn(from: [Point; 2], to: [Point; 2]) -> Option<f64> {
    let (was, is) = (spread(from).max(1.0), spread(to).max(1.0));
    let along = middle(from).gap(middle(to));
    let still = (1.0 + STEADY.max(DRIFT * along / was)).ln();
    let ratio = (is / was).ln();
    let past = ratio.abs() - still;
    let eased = match past < EASE {
        true => past * (still + EASE) / EASE,
        false => ratio.abs(),
    };
    (past > 0.0).then(|| (eased * ratio.signum()).exp())
}

fn spread(pair: [Point; 2]) -> f64 {
    pair[0].gap(pair[1])
}

pub(crate) fn middle(pair: [Point; 2]) -> Point {
    let x = (pair[0].x + pair[1].x) / 2;
    let y = (pair[0].y + pair[1].y) / 2;
    Point::new(x, y)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_fitted_view_puts_the_width_in_its_span() {
        let letter = Sp(612 * 65_536);
        let view = Viewport::fit(letter, 1380, Point::new(120, 40));
        assert_eq!(view.zoom(), 70);
        let left = view.px(geom::Point::default());
        assert_eq!(left, Point::new(120, 40));
        assert!(view.length(letter) <= 1380);
    }

    #[test]
    fn exact_positions_floor_to_the_pixels_strokes_use() {
        let view = Viewport::default().pinch(
            [Point::new(0, 0), Point::new(100, 0)],
            [Point::new(37, 41), Point::new(183, 41)],
            &[FULL],
        );
        (-20..20).for_each(|n| {
            let at = geom::Point::new(Sp(n * 123_457), Sp(n * -98_765));
            let (x, y) = view.exact(at);
            let px = view.px(at);
            assert_eq!((x.floor() as i32, y.floor() as i32), (px.x, px.y));
        });
        let per = view.density() * 72.0 / 229.0 * 100.0;
        assert!((per - view.zoom() as f32).abs() < 0.01);
    }

    #[test]
    fn a_frame_within_a_view_shifts_its_points() {
        let view = Viewport::default();
        let offset = geom::Point::new(Sp(65_536 * 72), Sp(0));
        let inner = view.within(offset);
        assert_eq!(inner.px(geom::Point::default()), view.px(offset));
    }

    #[test]
    fn pixels_round_trip_at_any_view() {
        let views = [
            Viewport::default(),
            Viewport::default().pinch(
                [Point::new(0, 0), Point::new(100, 0)],
                [Point::new(50, 300), Point::new(350, 300)],
                &[FULL],
            ),
        ];
        views.iter().for_each(|view| {
            (-50..50).for_each(|n| {
                let p = Point::new(n * 37, n * -53);
                assert_eq!(view.px(view.sp(p)), p);
            });
        });
    }

    #[test]
    fn a_two_finger_drag_pans_without_zooming() {
        let view = Viewport::default();
        let from = [Point::new(100, 100), Point::new(300, 100)];
        let to = [Point::new(150, 400), Point::new(352, 400)];
        let moved = view.pinch(from, to, &[FULL]);
        assert_eq!(moved.zoom, FULL);
        let anchor = view.sp(Point::new(200, 100));
        assert_eq!(moved.px(anchor), Point::new(200, 400), "straight");
        let aslant = to.map(|p| Point::new(p.x + 200, p.y));
        let moved = view.pinch(from, aslant, &[FULL]);
        assert_eq!(moved.px(anchor), Point::new(451, 400));
    }

    #[test]
    fn fingers_that_spread_a_little_as_they_go_far_only_pan() {
        let view = Viewport::default();
        let from = [Point::new(500, 400), Point::new(700, 400)];
        let spread = |by: i32, down: i32| {
            let to = [
                Point::new(500 - by, 400 + down),
                Point::new(700 + by, 400 + down),
            ];
            view.pinch(from, to, &[FULL]).zoom
        };
        assert_eq!(
            spread(40, 900),
            FULL,
            "a hand that opens as it goes"
        );
        assert_eq!(spread(10, 0), FULL, "hardly at all");
        assert_eq!(
            spread(40, 60),
            134,
            "a little less than they spread"
        );
        assert_eq!(spread(200, 300), 300, "and may go along");
    }

    #[test]
    fn a_zoom_stops_where_it_is_to_and_leaves_from_there() {
        let from = [Point::new(400, 0), Point::new(600, 0)];
        let to = |apart| [Point::new(400, 0), Point::new(400 + apart, 0)];
        let view = Viewport::default();
        let near = view.pinch(from, to(320), &[150]);
        assert_eq!(near.zoom, 150);
        assert_eq!(
            view.pinch(from, to(360), &[150])
                .zoom,
            180,
            "past it"
        );
        assert_eq!(
            near.pinch(from, to(260), &[150])
                .zoom,
            180,
            "from it"
        );
        let letter = Sp(612 * 65_536);
        let zoom = Viewport::filling(letter, 1620);
        let wide = |zoom| {
            view.zoomed(zoom, 1620)
                .length(letter)
        };
        assert!(wide(zoom) >= 1620 && wide(zoom - 1) < 1620);
    }

    #[test]
    fn spreading_fingers_zooms_about_their_middle() {
        let view = Viewport::default();
        let from = [Point::new(400, 1000), Point::new(600, 1000)];
        let to = [Point::new(300, 1000), Point::new(700, 1000)];
        let zoomed = view.pinch(from, to, &[FULL]);
        assert_eq!(zoomed.zoom, 200);
        let anchor = view.sp(Point::new(500, 1000));
        assert_eq!(zoomed.px(anchor), Point::new(500, 1000));
        let lower = to.map(|p| Point::new(p.x + 60, p.y + 100));
        let below = view.pinch(from, lower, &[FULL]);
        assert_eq!(below.zoom, 200);
        let corner = |then: Viewport| view.px(then.sp(Point::new(0, 0)));
        let (was, is) = (corner(zoomed), corner(below));
        let went = Point::new(is.x - was.x, is.y - was.y);
        let same = went.gap(Point::new(60, 100)) < 2.0;
        assert!(
            same,
            "what fills the screen goes with them: {went:?}"
        );
        let far = [Point::new(0, 0), Point::new(1600, 0)];
        let near = [Point::new(799, 0), Point::new(801, 0)];
        assert_eq!(view.pinch(far, near, &[FULL]).zoom, ZOOM.0);
    }

    #[test]
    fn a_wider_screen_shows_as_much_across() {
        let view = Viewport::default();
        let wide = view.across(1620, 2160);
        let at = |x| {
            wide.px(view.sp(Point::new(x, 0)))
                .x
        };
        assert!(at(0).abs() < 4 && (at(1620) - 2160).abs() < 8);
        assert_eq!(wide.across(2160, 1620).zoom, view.zoom);
    }
}
