//! # Ink Module
//!
//! Strokes on the panel. A stored stroke ([`Stroke`] in `core`) is drawn as
//! dots: pixel positions with radii, computed from its spots through the
//! viewport and its brush. A wet stroke ([`Ink`]) is built from pen samples on
//! the screen thread with the same arithmetic, so it covers exactly the
//! pixels its stored form will. Black ink looks the same wet and dry; grey
//! and coloured ink and highlights are dithered while wet and settle to
//! their tone afterwards.

use stepanova_core::geom;
use stepanova_core::geom::Scale;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Brush;
use stepanova_core::glyph::Highlight;
use stepanova_core::glyph::PRESSURE;
use stepanova_core::glyph::Paint;
use stepanova_core::glyph::Spot;
use stepanova_core::glyph::Stroke;

use crate::ui::geom::Area;
use crate::ui::geom::Dot;
use crate::ui::geom::Point;
use crate::ui::pixels::BLACK;
use crate::ui::pixels::Op;
use crate::ui::pixels::Pixels;
use crate::ui::viewport::Viewport;

/* CONSTANTS */

const SENSOR: i32 = 4096;
const MARKER: i64 = 14;
const VERSION: u8 = 1;
const SHADED: u8 = 8;
const BAND: u8 = 1;
const PALE: u8 = 4;

/* ENUMERATIONS */

/// How wide the pen writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Width {
    #[default]
    Medium,
    Thick,
    Thin,
}

/// The pen's colours, and the highlighter's, as tints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Color {
    Yellow,
    #[default]
    Black,
    Green,
    Grey,
    Pink,
    Blue,
    Red,
}

/// What the pen does on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Nib {
    /// Lays down strokes that stay on the page, as shapes if the pen
    /// rests on them long enough.
    Mark(Mark),
    /// Draws lines for an instrument that takes them for its own ends and
    /// clears them away, such as a lasso.
    Trace(Mark),
    /// Erases whole strokes.
    Erase,
    /// Does nothing to the page, which cannot change.
    Rest,
}

/* API STRUCTURES */

/// What a stroke lays down: its brush and its paint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) brush: Brush,
    pub(crate) paint: Paint,
}

/// A stroke being written: its dots on the panel and the spots it will be
/// stored with.
#[derive(Clone, Debug)]
pub(crate) struct Ink {
    spots: Vec<Spot>,
    dots: Vec<Dot>,
    view: Viewport,
    mark: Mark,
}

/// A stored stroke or highlight, decoded for drawing and hitting: a line
/// through its dots, or, `apart`, one band between each pair of them.
#[derive(Clone, Debug)]
pub(crate) struct Shape {
    pub(crate) dots: Vec<Dot>,
    pub(crate) bounds: Area,
    pub(crate) paint: Paint,
    pub(crate) apart: bool,
}

/* IMPLEMENTATIONS */

impl Width {
    fn radii(self) -> (i64, i64) {
        match self {
            Width::Medium => (2, 5),
            Width::Thick => (4, 9),
            Width::Thin => (1, 3),
        }
    }
}

impl Color {
    /// The colour's pixel value.
    pub(crate) fn rgb(self) -> u32 {
        match self {
            Color::Yellow => 0xffe0_a800,
            Color::Black => BLACK,
            Color::Green => 0xff2e_9e4f,
            Color::Grey => 0xff8c_8c8c,
            Color::Pink => 0xffd8_3a8c,
            Color::Blue => 0xff2f_5bea,
            Color::Red => 0xffd9_3a2b,
        }
    }

    /// The colour as a highlighter lays it under ink: light enough that
    /// what it covers stays legible. Black has none of its own, and is
    /// the grey every highlight had before highlights had colours.
    pub(crate) fn tint(self) -> u32 {
        match self {
            Color::Black | Color::Grey => 0xffcc_cccc,
            Color::Yellow => 0xffff_e14d,
            Color::Green => 0xffa6_e3a1,
            Color::Pink => 0xffff_a6d5,
            Color::Blue => 0xffa9_c8ff,
            Color::Red => 0xffff_a9a3,
        }
    }

    fn of(code: u8) -> Self {
        match code {
            5 => Color::Yellow,
            4 => Color::Green,
            1 => Color::Grey,
            6 => Color::Pink,
            2 => Color::Blue,
            3 => Color::Red,
            _ => Color::Black,
        }
    }

    fn code(self) -> u8 {
        match self {
            Color::Yellow => 5,
            Color::Black => 0,
            Color::Green => 4,
            Color::Grey => 1,
            Color::Pink => 6,
            Color::Blue => 2,
            Color::Red => 3,
        }
    }
}

impl Mark {
    /// Pen ink of `width` and `color`.
    pub(crate) fn ink(width: Width, color: Color) -> Self {
        let (min, max) = width.radii();
        let paint = Paint {
            color: color.code(),
            tone: 0,
        };
        Self {
            brush: brush(min, max),
            paint,
        }
    }

    /// A highlighter's band, of `color`.
    pub(crate) fn highlight(color: Color) -> Self {
        let paint = Paint {
            color: color.code(),
            tone: BAND,
        };
        Self {
            brush: brush(MARKER, MARKER),
            paint,
        }
    }
}

/// How a stroke of `paint` is stamped: `wet` while the pen is still down.
pub(crate) fn op(paint: Paint, wet: bool) -> Op {
    match (paint.tone, Color::of(paint.color), wet) {
        (BAND, color, false) => Op::Darken(color.tint()),
        (BAND, _, true) => Op::Dither(PALE),
        (_, Color::Black, _) => Op::Set(BLACK),
        (_, _, true) => Op::Dither(SHADED),
        (_, color, false) => Op::Set(color.rgb()),
    }
}

/// Whether a stroke of `paint` looks different once dry.
pub(crate) fn settles(paint: Paint) -> bool {
    op(paint, true) != op(paint, false)
}

/// The colour a stroke of `paint` settles to.
pub(crate) fn rgb(paint: Paint) -> u32 {
    match paint.tone {
        BAND => Color::of(paint.color).tint(),
        _ => Color::of(paint.color).rgb(),
    }
}

/// Whether `paint` is a highlight, drawn under ink.
pub(crate) fn under(paint: Paint) -> bool {
    paint.tone == BAND
}

impl Ink {
    /// An empty stroke of `mark`, written at `view`.
    pub(crate) fn new(mark: Mark, view: Viewport) -> Self {
        Self {
            spots: Vec::new(),
            dots: Vec::new(),
            view,
            mark,
        }
    }

    /// Adds the pen's position, with pressure on the sensor's scale, and
    /// returns the dot drawn there.
    pub(crate) fn push(&mut self, at: Point, sensor: i32) -> Dot {
        let clamped = i64::from(sensor.clamp(0, SENSOR));
        let scaled = clamped * i64::from(PRESSURE) / i64::from(SENSOR);
        let at = self.view.sp(at);
        let spot = Spot {
            pressure: scaled as u16,
            at,
        };
        let dot = dot(&self.mark.brush, spot, &self.view);
        self.spots.push(spot);
        self.dots.push(dot);
        dot
    }

    /// The dot before the latest one, or the latest if it is the first.
    pub(crate) fn previous(&self) -> Option<Dot> {
        let n = self.dots.len();
        self.dots
            .get(n.saturating_sub(2))
            .copied()
    }

    /// How the stroke is stamped while wet.
    pub(crate) fn op(&self) -> Op {
        op(self.mark.paint, true)
    }

    /// Stamps the stroke so far, wet, except inside `holes`.
    pub(crate) fn paint(&self, px: &mut Pixels, holes: &[Area]) {
        stamp(&self.dots, false, self.op(), px, holes);
    }

    /// The stroke as it is stored, unless it has no spots.
    pub(crate) fn glyph(&self) -> Option<Stroke> {
        Stroke::new(self.mark.brush, self.mark.paint, &self.spots)
    }
}

/// A line in `mark` along the closed outline through `corners`, in
/// document space, as the panel shows it at `view`; none without corners.
pub(crate) fn outline(
    corners: &[geom::Point],
    mark: Mark,
    view: &Viewport,
) -> Option<Shape> {
    let closed: Vec<geom::Point> = corners
        .iter()
        .chain(corners.first())
        .copied()
        .collect();
    line(&closed, mark, view)
}

/// A line in `mark` through `points`, in document space, as the panel
/// shows it at `view`; none without points.
pub(crate) fn line(
    points: &[geom::Point],
    mark: Mark,
    view: &Viewport,
) -> Option<Shape> {
    let spots: Vec<Spot> = points
        .iter()
        .map(|at| Spot {
            pressure: PRESSURE,
            at: *at,
        })
        .collect();
    let stroke = Stroke::new(mark.brush, mark.paint, &spots)?;
    Some(Shape::of(&stroke, view))
}

impl Shape {
    /// Decodes a stored stroke onto the panel, seen at `view`.
    pub(crate) fn of(stroke: &Stroke, view: &Viewport) -> Self {
        let dots: Vec<Dot> = stroke
            .spots()
            .map(|spot| dot(&stroke.brush, spot, view))
            .collect();
        let bounds = dots
            .iter()
            .map(|(p, r)| Area::around(p.x, p.y, *r))
            .fold(Area::default(), Area::join);
        Self {
            paint: stroke.paint,
            apart: false,
            bounds,
            dots,
        }
    }

    /// Decodes a stored stroke or highlight onto the panel, seen at `view`;
    /// other glyphs have no shape.
    pub(crate) fn glyph(body: &Body, view: &Viewport) -> Option<Self> {
        match body {
            Body::Highlight(highlight) => Some(Self::bands(highlight, view)),
            Body::Stroke(stroke) => Some(Self::of(stroke, view)),
            Body::Portal(_)
            | Body::Session(_)
            | Body::Raster(_)
            | Body::Reply(_)
            | Body::Turn(_)
            | Body::Canvas
            | Body::Pdf(_)
            | Body::Page
            | Body::Opaque(_)
            | Body::Snap => None,
        }
    }

    /// Decodes a stored highlight onto the panel, seen at `view`: a band
    /// with round ends along each line it covers, as tall as the line.
    pub(crate) fn bands(highlight: &Highlight, view: &Viewport) -> Self {
        let dots: Vec<Dot> = highlight
            .span
            .quads
            .iter()
            .flat_map(|(_, quad)| capsule(view.px(quad.min), view.px(quad.max)))
            .collect();
        let bounds = dots
            .iter()
            .map(|(p, r)| Area::around(p.x, p.y, *r))
            .fold(Area::default(), Area::join);
        Self {
            paint: highlight.paint,
            apart: true,
            bounds,
            dots,
        }
    }

    /// Stamps the stroke dry.
    pub(crate) fn paint(&self, px: &mut Pixels) {
        let op = op(self.paint, false);
        stamp(&self.dots, self.apart, op, px, &[]);
    }

    /// Whether any inked part lies within `reach` of `at`.
    pub(crate) fn near(&self, at: Point, reach: i32) -> bool {
        let hit = |(a, b): (Dot, Dot)| {
            gap(at, a.0, b.0) <= f64::from(reach + a.1.max(b.1))
        };
        self.bounds
            .grow(reach)
            .contains(at)
            && segments(&self.dots, self.apart).any(hit)
    }
}

/* Utilities for Ink and Shape */

fn brush(min: i64, max: i64) -> Brush {
    let px = |n: i64| Scale::PANEL.sp(n);
    Brush {
        version: VERSION,
        min: px(min),
        max: px(max),
    }
}

fn dot(brush: &Brush, spot: Spot, view: &Viewport) -> Dot {
    let radius = view.length(brush.radius(spot.pressure));
    (view.px(spot.at), radius)
}

fn stamp(dots: &[Dot], apart: bool, op: Op, px: &mut Pixels, holes: &[Area]) {
    segments(dots, apart).for_each(|(a, b)| {
        px.segment(a, b, op, holes);
    });
}

/// The segments between `dots`: each to the next, or, `apart`, each pair.
fn segments(
    dots: &[Dot],
    apart: bool,
) -> impl Iterator<Item = (Dot, Dot)> + '_ {
    let lone = match dots {
        [one] => Some((*one, *one)),
        _ => None,
    };
    dots.windows(2)
        .step_by(if apart { 2 } else { 1 })
        .map(|w| (w[0], w[1]))
        .chain(lone)
}

/// The two dots of a band with round ends filling the box from `a` to `b`:
/// lying along it, or standing up in it when it is narrower than tall, so
/// the band never reaches past the box.
fn capsule(a: Point, b: Point) -> [Dot; 2] {
    let (w, h) = (b.x - a.x, b.y - a.y);
    match w < h {
        false => {
            let (radius, y) = ((h / 2).max(1), (a.y + b.y) / 2);
            let left = a.x + radius;
            let right = (b.x - radius).max(left);
            [
                (Point::new(left, y), radius),
                (Point::new(right, y), radius),
            ]
        },
        true => {
            let (radius, x) = ((w / 2).max(1), (a.x + b.x) / 2);
            let top = a.y + radius;
            let bottom = (b.y - radius).max(top);
            [
                (Point::new(x, top), radius),
                (Point::new(x, bottom), radius),
            ]
        },
    }
}

fn gap(p: Point, a: Point, b: Point) -> f64 {
    let (px, py) = (f64::from(p.x - a.x), f64::from(p.y - a.y));
    let (dx, dy) = (f64::from(b.x - a.x), f64::from(b.y - a.y));
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 {
        ((px * dx + py * dy) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (px - t * dx).hypot(py - t * dy)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_band_never_reaches_past_its_box() {
        let boxes = [((100, 200), (110, 240)), ((100, 200), (400, 240))];
        boxes
            .into_iter()
            .for_each(|((x0, y0), (x1, y1))| {
                let dots = capsule(Point::new(x0, y0), Point::new(x1, y1));
                let bounds = dots
                    .iter()
                    .map(|(p, r)| Area::around(p.x, p.y, *r))
                    .fold(Area::default(), Area::join);
                let (bx0, by0, bx1, by1) = bounds.bounds().unwrap();
                assert!(bx0 >= x0 - 1 && bx1 <= x1 + 1, "{bounds:?}");
                assert!(by0 >= y0 - 1 && by1 <= y1 + 1, "{bounds:?}");
            });
    }

    use crate::ui::pixels::WHITE;

    fn ink(mark: Mark, points: &[(i32, i32, i32)]) -> Ink {
        let mut ink = Ink::new(mark, Viewport::default());
        points
            .iter()
            .for_each(|&(x, y, p)| {
                ink.push(Point::new(x, y), p);
            });
        ink
    }

    fn black() -> Mark {
        Mark::ink(Width::Medium, Color::Black)
    }

    fn pixels(paint: impl Fn(&mut Pixels)) -> Vec<u32> {
        let mut data = vec![WHITE; 1200];
        paint(&mut Pixels::new(
            &mut data,
            40,
            Area::sized(0, 0, 40, 30),
        ));
        data
    }

    #[test]
    fn wet_black_ink_equals_its_stored_form() {
        let wet = ink(
            black(),
            &[(3, 4, 0), (30, 17, 2000), (12, 25, 4096)],
        );
        let dry = Shape::of(&wet.glyph().unwrap(), &Viewport::default());
        assert_eq!(wet.dots, dry.dots);
        let a = pixels(|px| wet.paint(px, &[]));
        let b = pixels(|px| dry.paint(px));
        assert_eq!(a, b);
        assert!(a.contains(&BLACK));
        assert!(!settles(dry.paint));
    }

    #[test]
    fn coloured_ink_dithers_wet_and_settles_to_its_colour() {
        let mark = Mark::ink(Width::Thick, Color::Red);
        let wet = ink(mark, &[(3, 15, 4096), (35, 15, 4096)]);
        let dry = Shape::of(&wet.glyph().unwrap(), &Viewport::default());
        assert_eq!(wet.dots, dry.dots);
        let a = pixels(|px| wet.paint(px, &[]));
        let b = pixels(|px| dry.paint(px));
        assert!(
            a.iter()
                .all(|p| *p == WHITE || *p == BLACK)
        );
        assert!(b.contains(&Color::Red.rgb()));
        assert!(settles(dry.paint));
    }

    #[test]
    fn widths_set_the_range_of_radii() {
        let radius = |width, p| {
            ink(Mark::ink(width, Color::Black), &[(0, 0, p)]).dots[0].1
        };
        assert_eq!(
            (
                radius(Width::Medium, 0),
                radius(Width::Medium, 4096)
            ),
            (2, 5)
        );
        assert_eq!(
            (radius(Width::Thin, 0), radius(Width::Thick, 4096)),
            (1, 9)
        );
    }

    #[test]
    fn near_hits_segments_not_corners_of_bounds() {
        let glyph = ink(black(), &[(0, 0, 0), (100, 100, 0)])
            .glyph()
            .unwrap();
        let shape = Shape::of(&glyph, &Viewport::default());
        assert!(shape.near(Point::new(50, 52), 3));
        assert!(!shape.near(Point::new(100, 0), 10));
    }

    #[test]
    fn highlights_go_under_and_settle() {
        let mark = ink(Mark::highlight(Color::Grey), &[(10, 10, 0)]);
        let shape = Shape::of(&mark.glyph().unwrap(), &Viewport::default());
        assert!(under(shape.paint) && settles(shape.paint));
        assert_eq!(shape.dots[0].1, MARKER as i32);
    }
}
