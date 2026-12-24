//! # Ink Module
//!
//! Strokes on the panel. A stored stroke ([`Stroke`] in `core`) is drawn as
//! dots: pixel positions with radii, computed from its spots through the
//! viewport and its brush. A wet stroke ([`Ink`]) is built from pen samples on
//! the screen thread with the same arithmetic, so it covers exactly the
//! pixels its stored form will. Black ink looks the same wet and dry; grey
//! and coloured ink and highlights are dithered while wet and settle to
//! their tone afterwards.

use stepanova_core::color::Color;
use stepanova_core::color::HIGHLIGHT;
use stepanova_core::geom;
use stepanova_core::geom::Scale;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Brush;
use stepanova_core::glyph::Highlight;
use stepanova_core::glyph::PRESSURE;
use stepanova_core::glyph::Paint;
use stepanova_core::glyph::Spot;
use stepanova_core::glyph::Stroke;

use crate::geom::Area;
use crate::geom::Dot;
use crate::geom::Point;
use crate::icon::Icon;
use crate::pixels::BLACK;
use crate::pixels::Op;
use crate::pixels::Pixels;
use crate::viewport::Viewport;

/* CONSTANTS */

const SENSOR: i32 = 4096;
const MARKER: i64 = 14;
const VERSION: u8 = 1;
const SHADED: u8 = 8;
const PALE: u8 = 4;

/* ENUMERATIONS */

/// How wide the pen writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Width {
    #[default]
    /// The usual one.
    Medium,
    /// The widest.
    Thick,
    /// The narrowest.
    Thin,
}

/// What the pen does on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nib {
    /// Lays down strokes that stay on the page, as shapes if the pen
    /// rests on them long enough.
    Mark(Mark),
    /// Draws lines for an instrument that takes them for its own ends and
    /// clears them away, such as a lasso.
    Trace(Mark),
    /// Says where it is while it is down, for something to be put there.
    Place,
    /// Erases whole strokes.
    Erase,
    /// Does nothing to the page, which cannot change.
    Rest,
}

/* API STRUCTURES */

/// What a stroke lays down: its brush and its paint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    /// What draws it.
    pub brush: Brush,
    /// What it is drawn with.
    pub paint: Paint,
}

/// A stroke being written: its dots on the panel and the spots it will be
/// stored with.
#[derive(Clone, Debug)]
pub struct Ink {
    spots: Vec<Spot>,
    dots: Vec<Dot>,
    view: Viewport,
    mark: Mark,
}

/// A stored stroke or highlight, decoded for drawing and hitting: a line
/// through its dots, or, `apart`, one band between each pair of them.
#[derive(Clone, Debug)]
pub struct Shape {
    /// The points it goes through.
    pub dots: Vec<Dot>,
    /// What it covers.
    pub bounds: Area,
    /// What it is drawn with.
    pub paint: Paint,
    /// Whether each of its parts is laid by itself.
    pub apart: bool,
}

/* IMPLEMENTATIONS */

impl Width {
    /// The icon of a pen as wide.
    pub fn icon(self) -> Icon {
        match self {
            Width::Medium => Icon::Wave(4),
            Width::Thick => Icon::Wave(7),
            Width::Thin => Icon::Wave(2),
        }
    }

    /// The icon of an eraser as wide.
    pub fn rubber(self) -> Icon {
        match self {
            Width::Medium => Icon::Round(1),
            Width::Thick => Icon::Round(2),
            Width::Thin => Icon::Round(0),
        }
    }
}

impl Width {
    fn radii(self) -> (i64, i64) {
        match self {
            Width::Medium => (2, 5),
            Width::Thick => (4, 9),
            Width::Thin => (1, 3),
        }
    }
}

impl Mark {
    /// Pen ink of `width` and `color`.
    pub fn ink(width: Width, color: Color) -> Self {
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

    /// The line of an instrument that marks nothing: a hair, however hard
    /// the pen presses and near the page is seen.
    pub fn trace() -> Self {
        Self {
            brush: brush(0, 0),
            ..Self::ink(Width::Thin, Color::Black)
        }
    }

    /// A highlighter's band, of `width` and `color`.
    pub fn highlight(width: Width, color: Color) -> Self {
        let radius = match width {
            Width::Medium => MARKER,
            Width::Thick => 2 * MARKER,
            Width::Thin => MARKER / 2,
        };
        let paint = Paint {
            color: color.code(),
            tone: HIGHLIGHT,
        };
        Self {
            brush: brush(radius, radius),
            paint,
        }
    }
}

/// How a stroke of `paint` is stamped: `wet` while the pen is still down.
pub fn op(paint: Paint, wet: bool) -> Op {
    match (paint.under(), Color::of(paint.color), wet) {
        (true, color, false) => Op::Darken(color.tint()),
        (true, _, true) => Op::Dither(PALE),
        (false, Color::Black, _) => Op::Set(BLACK),
        (false, _, true) => Op::Dither(SHADED),
        (false, color, false) => Op::Set(color.rgb()),
    }
}

/// Whether a stroke of `paint` looks different once dry.
pub fn settles(paint: Paint) -> bool {
    op(paint, true) != op(paint, false)
}

impl Ink {
    /// An empty stroke of `mark`, written at `view`.
    pub fn new(mark: Mark, view: Viewport) -> Self {
        Self {
            spots: Vec::new(),
            dots: Vec::new(),
            view,
            mark,
        }
    }

    /// `stroke` as if it were being written, at `view`.
    pub fn of(stroke: &Stroke, view: Viewport) -> Self {
        let spots: Vec<Spot> = stroke.spots().collect();
        Self {
            dots: spots
                .iter()
                .map(|spot| dot(&stroke.brush, *spot, &view))
                .collect(),
            mark: Mark {
                brush: stroke.brush,
                paint: stroke.paint,
            },
            spots,
            view,
        }
    }

    /// The area it covers.
    pub fn bounds(&self) -> Area {
        self.dots
            .iter()
            .map(|(p, r)| Area::around(p.x, p.y, *r))
            .fold(Area::default(), Area::join)
    }

    /// Its dots, each with the next, or one alone with itself.
    pub fn steps(&self) -> impl Iterator<Item = (Dot, Dot)> {
        segments(&self.dots, false)
    }

    /// Adds the pen's position, with pressure on the sensor's scale, and
    /// returns the dot drawn there.
    pub fn push(&mut self, at: Point, sensor: i32) -> Dot {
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
    pub fn previous(&self) -> Option<Dot> {
        let n = self.dots.len();
        self.dots
            .get(n.saturating_sub(2))
            .copied()
    }

    /// How the stroke is stamped while wet.
    pub fn op(&self) -> Op {
        op(self.mark.paint, true)
    }

    /// Stamps the stroke so far, wet, except inside `holes`.
    pub fn paint(&self, px: &mut Pixels, holes: &[Area]) {
        stamp(&self.dots, false, self.op(), px, holes);
    }

    /// The stroke as it is stored, unless it has no spots.
    pub fn glyph(&self) -> Option<Stroke> {
        Stroke::new(self.mark.brush, self.mark.paint, &self.spots)
    }
}

/// A black hair along the closed outline through `corners`, in document
/// space, as the panel shows it at `view`, however near the page is seen;
/// none without corners.
pub fn outline(corners: &[geom::Point], view: &Viewport) -> Option<Shape> {
    let dots: Vec<Dot> = corners
        .iter()
        .chain(corners.first())
        .map(|at| (view.px(*at), 0))
        .collect();
    let bounds = dots
        .iter()
        .map(|(p, r)| Area::around(p.x, p.y, *r))
        .reduce(Area::join)?;
    Some(Shape {
        paint: Mark::trace().paint,
        apart: false,
        bounds,
        dots,
    })
}

impl Shape {
    /// Decodes a stored stroke onto the panel, seen at `view`.
    pub fn of(stroke: &Stroke, view: &Viewport) -> Self {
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
    pub fn glyph(body: &Body, view: &Viewport) -> Option<Self> {
        match body {
            Body::Highlight(highlight) => Some(Self::bands(highlight, view)),
            Body::Stroke(stroke) => Some(Self::of(stroke, view)),
            Body::Portal(_)
            | Body::Session(_)
            | Body::Raster(_)
            | Body::Applet(_)
            | Body::Backdrop(_)
            | Body::Reply(_)
            | Body::Turn(_)
            | Body::Epub(_)
            | Body::Canvas
            | Body::Pdf(_)
            | Body::Page
            | Body::Opaque(_)
            | Body::Snap => None,
        }
    }

    /// Decodes a stored highlight onto the panel, seen at `view`: a band
    /// with round ends along each line it covers, as tall as the line.
    pub fn bands(highlight: &Highlight, view: &Viewport) -> Self {
        let lines: Vec<geom::Rect> = highlight
            .span
            .quads
            .iter()
            .map(|(_, quad)| *quad)
            .collect();
        Self::along(&lines, highlight.paint, view)
    }

    /// A highlight of `paint` along `lines`, seen at `view`, as
    /// [`Shape::bands`] draws one.
    pub fn along(lines: &[geom::Rect], paint: Paint, view: &Viewport) -> Self {
        let dots: Vec<Dot> = lines
            .iter()
            .flat_map(|line| capsule(view.px(line.min), view.px(line.max)))
            .collect();
        let bounds = dots
            .iter()
            .map(|(p, r)| Area::around(p.x, p.y, *r))
            .fold(Area::default(), Area::join);
        Self {
            apart: true,
            bounds,
            paint,
            dots,
        }
    }

    /// `pieces` of a stroke of `paint` as one, whatever lies between them
    /// left out.
    pub fn joined(pieces: &[Shape], paint: Paint) -> Self {
        let bands = pieces
            .iter()
            .flat_map(|piece| segments(&piece.dots, false))
            .flat_map(|(a, b)| [a, b]);
        Self {
            dots: bands.collect(),
            bounds: pieces
                .iter()
                .map(|piece| piece.bounds)
                .fold(Area::default(), Area::join),
            apart: true,
            paint,
        }
    }

    /// Stamps the stroke dry.
    pub fn paint(&self, px: &mut Pixels) {
        let op = op(self.paint, false);
        stamp(&self.dots, self.apart, op, px, &[]);
    }

    /// Whether any inked part lies within `reach` of `at`.
    pub fn near(&self, at: Point, reach: i32) -> bool {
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

    use crate::pixels::WHITE;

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
        let mark = ink(
            Mark::highlight(Width::Medium, Color::Grey),
            &[(10, 10, 0)],
        );
        let shape = Shape::of(&mark.glyph().unwrap(), &Viewport::default());
        assert!(shape.paint.under() && settles(shape.paint));
        assert_eq!(shape.dots[0].1, MARKER as i32);
    }
}
