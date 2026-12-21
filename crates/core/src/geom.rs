//! # Geometry Module
//!
//! Document coordinates. Positions and lengths are integers in sp, 1/65536 of
//! a PostScript point, fine enough that PDF, formula, and CSS lengths all
//! convert exactly. A [`Scale`] maps sp to panel pixels and back; a pixel
//! stored as sp always maps back to the same pixel. A [`Place`] is where a
//! glyph sits in its parent: an exact scale, then a move.

use std::ops::Add;
use std::ops::Neg;
use std::ops::Sub;

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;

/* CONSTANTS */

/// One PostScript point (1/72 in), in sp.
pub const BP: i64 = 65_536;

/// One inch, in sp.
pub const INCH: i64 = 72 * BP;

/// The magnitude no stored coordinate may reach.
pub const LIMIT: i64 = 1 << 62;

const DPI: i64 = 229;

/* ENUMERATIONS */

/// A region drawn to select: a lasso's closed outline, or a rectangle.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// The polygon through these points, closed back to the first.
    Lasso(Vec<Point>),
    /// A rectangle.
    Rect(Rect),
}

/* API STRUCTURES */

/// A length or coordinate in sp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sp(pub i64);

/// A position in sp, with y growing downward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Point {
    /// Horizontal position.
    pub x: Sp,
    /// Vertical position.
    pub y: Sp,
}

/// A rectangle from `min` up to, but not including, `max`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    /// Its top left corner.
    pub min: Point,
    /// Its bottom right corner, just outside it.
    pub max: Point,
}

/// Where a glyph sits in its parent: its points scale by `num / den`, then
/// move by `(dx, dy)`, as `floor(p × num / den) + d`. It is kept reduced,
/// so equal places have equal bytes, and never composed: each level of a
/// tree applies its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    num: u32,
    den: u32,
    dx: Sp,
    dy: Sp,
}

/// A mapping from sp to pixels: `px = floor(sp × num / den)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    num: i64,
    den: i64,
}

/* IMPLEMENTATIONS */

impl Point {
    /// The point at `(x, y)`.
    pub fn new(x: Sp, y: Sp) -> Self {
        Self { x, y }
    }
}

impl Scale {
    /// The Paper Pro's 229 dpi panel at 100 %.
    pub const PANEL: Scale = Scale {
        num: DPI,
        den: INCH,
    };

    /// The panel at `percent` % zoom.
    pub fn zoom(percent: u32) -> Scale {
        Scale {
            num: DPI * i64::from(percent.max(1)),
            den: INCH * 100,
        }
    }

    /// The pixel holding `sp`.
    pub fn px(&self, sp: Sp) -> i64 {
        let wide = i128::from(sp.0) * i128::from(self.num);
        wide.div_euclid(i128::from(self.den)) as i64
    }

    /// The smallest sp inside pixel `px`, so that `px(sp(p)) == p`.
    pub fn sp(&self, px: i64) -> Sp {
        let wide = -i128::from(px) * i128::from(self.den);
        Sp(-(wide.div_euclid(i128::from(self.num))) as i64)
    }

    /// Pixels per sp, as a numerator over a denominator.
    pub fn ratio(&self) -> (i64, i64) {
        (self.num, self.den)
    }
}

impl Place {
    /// Where a glyph sits unscaled and unmoved.
    pub const IDENTITY: Place = Place {
        num: 1,
        den: 1,
        dx: Sp(0),
        dy: Sp(0),
    };

    /// The place that scales by `num / den`, then moves by `by`; none if
    /// either is zero.
    pub fn new(num: u32, den: u32, by: Point) -> Option<Place> {
        if num == 0 || den == 0 {
            return None;
        }
        let common = gcd(num, den);
        Some(Place {
            num: num / common,
            den: den / common,
            dx: by.x,
            dy: by.y,
        })
    }

    /// The scale, as a numerator over a denominator.
    pub fn scale(&self) -> (u32, u32) {
        (self.num, self.den)
    }

    /// The same place, moved by `by`.
    pub fn moved(self, by: Point) -> Place {
        Place {
            dx: Sp(self.dx.0 + by.x.0),
            dy: Sp(self.dy.0 + by.y.0),
            ..self
        }
    }

    /// Point `p` of the glyph, in its parent.
    pub fn apply(&self, p: Point) -> Point {
        let along = |v: Sp, d: Sp| {
            let scaled = (i128::from(v.0) * i128::from(self.num))
                .div_euclid(i128::from(self.den));
            Sp(clamp(scaled + i128::from(d.0)))
        };
        Point::new(along(p.x, self.dx), along(p.y, self.dy))
    }

    /// The point of the glyph at point `p` of its parent: the inverse of
    /// [`Place::apply`], rounding up, so applying it lands within one step
    /// of the scale of `p`: an sp, or `num / den` rounded up if larger.
    pub fn local(&self, p: Point) -> Point {
        let back = |v: Sp, d: Sp| {
            let moved =
                (i128::from(v.0) - i128::from(d.0)) * i128::from(self.den);
            let up = -(-moved).div_euclid(i128::from(self.num));
            Sp(clamp(up))
        };
        Point::new(back(p.x, self.dx), back(p.y, self.dy))
    }
}

impl Encode for Place {
    fn encode(&self, w: &mut Writer) {
        w.uint(u64::from(self.num));
        w.uint(u64::from(self.den));
        w.put(&self.dx);
        w.put(&self.dy);
    }
}

impl Decode for Place {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let mut part = || u32::try_from(r.uint()?).map_err(|_| Error::Range);
        let (num, den) = (part()?, part()?);
        let (dx, dy): (Sp, Sp) = (r.get()?, r.get()?);
        let canonical = num > 0 && den > 0 && gcd(num, den) == 1;
        match canonical {
            true => Ok(Place { num, den, dx, dy }),
            false => Err(Error::Range),
        }
    }
}

impl Encode for Sp {
    fn encode(&self, w: &mut Writer) {
        w.int(self.0);
    }
}

impl Decode for Sp {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let value = r.int()?;
        match value.unsigned_abs() < LIMIT.unsigned_abs() {
            true => Ok(Sp(value)),
            false => Err(Error::Range),
        }
    }
}

impl Encode for Point {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.x);
        w.put(&self.y);
    }
}

impl Decode for Point {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Point::new(r.get()?, r.get()?))
    }
}

impl Add for Sp {
    type Output = Sp;

    fn add(self, other: Sp) -> Sp {
        Sp(self.0 + other.0)
    }
}

impl Sub for Sp {
    type Output = Sp;

    fn sub(self, other: Sp) -> Sp {
        Sp(self.0 - other.0)
    }
}

impl Neg for Sp {
    type Output = Sp;

    fn neg(self) -> Sp {
        Sp(-self.0)
    }
}

impl Add for Point {
    type Output = Point;

    fn add(self, other: Point) -> Point {
        Point::new(self.x + other.x, self.y + other.y)
    }
}

impl Sub for Point {
    type Output = Point;

    fn sub(self, other: Point) -> Point {
        Point::new(self.x - other.x, self.y - other.y)
    }
}

impl Neg for Point {
    type Output = Point;

    fn neg(self) -> Point {
        Point::new(-self.x, -self.y)
    }
}

impl Rect {
    /// Whether `p` lies inside.
    pub fn holds(&self, p: Point) -> bool {
        let across = self.min.x <= p.x && p.x < self.max.x;
        across && self.min.y <= p.y && p.y < self.max.y
    }

    /// The rectangle moved by `by`.
    pub fn moved(self, by: Point) -> Rect {
        Rect {
            min: self.min + by,
            max: self.max + by,
        }
    }

    /// Its width and height.
    pub fn size(&self) -> (Sp, Sp) {
        let size = self.max - self.min;
        (size.x, size.y)
    }

    /// The smallest rectangle holding both.
    pub fn join(self, other: Rect) -> Rect {
        Rect {
            min: Point::new(
                self.min.x.min(other.min.x),
                self.min.y.min(other.min.y),
            ),
            max: Point::new(
                self.max.x.max(other.max.x),
                self.max.y.max(other.max.y),
            ),
        }
    }
}

impl Shape {
    /// The shape moved by `by`.
    pub fn moved(&self, by: Point) -> Shape {
        let at = |p: &Point| *p + by;
        match self {
            Shape::Lasso(points) => {
                Shape::Lasso(points.iter().map(at).collect())
            },
            Shape::Rect(rect) => Shape::Rect(Rect {
                min: at(&rect.min),
                max: at(&rect.max),
            }),
        }
    }

    /// The points along its edge, in order: a rectangle's four corners
    /// from its least, or a lasso's points.
    pub fn corners(&self) -> Vec<Point> {
        match self {
            Shape::Rect(rect) => vec![
                rect.min,
                Point::new(rect.max.x, rect.min.y),
                rect.max,
                Point::new(rect.min.x, rect.max.y),
            ],
            Shape::Lasso(points) => points.clone(),
        }
    }

    /// The smallest rectangle holding the shape.
    pub fn bounds(&self) -> Rect {
        match self {
            Shape::Rect(rect) => *rect,
            Shape::Lasso(points) => {
                let xs = points.iter().map(|p| p.x);
                let ys = points.iter().map(|p| p.y);
                let (Some(x0), Some(x1)) = (xs.clone().min(), xs.max()) else {
                    return Rect::default();
                };
                let (y0, y1) = (
                    ys.clone().min().unwrap_or(Sp(0)),
                    ys.max().unwrap_or(Sp(0)),
                );
                Rect {
                    min: Point::new(x0, y0),
                    max: Point::new(Sp(x1.0 + 1), Sp(y1.0 + 1)),
                }
            },
        }
    }

    /// Whether `p` lies inside: in the rectangle, or within the lasso's
    /// outline by the even-odd rule.
    pub fn holds(&self, p: Point) -> bool {
        let Shape::Lasso(points) = self else {
            return self.bounds().holds(p);
        };
        let edges = points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .take(points.len());
        let crossings = edges
            .filter(|(a, b)| (a.y > p.y) != (b.y > p.y))
            .filter(|(a, b)| {
                let (px, py) = (i128::from(p.x.0), i128::from(p.y.0));
                let (ax, ay) = (i128::from(a.x.0), i128::from(a.y.0));
                let (bx, by) = (i128::from(b.x.0), i128::from(b.y.0));
                let cross = (bx - ax) * (py - ay) - (px - ax) * (by - ay);
                (cross > 0) == (by > ay)
            })
            .count();
        crossings % 2 == 1
    }
}

impl Encode for Shape {
    fn encode(&self, w: &mut Writer) {
        match self {
            Shape::Lasso(points) => {
                w.uint(0);
                w.uint(points.len() as u64);
                points
                    .iter()
                    .for_each(|p| w.put(p));
            },
            Shape::Rect(rect) => {
                w.uint(1);
                w.put(rect);
            },
        }
    }
}

impl Decode for Shape {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        match r.uint()? {
            0 => {
                let count = r.count()?;
                let points = (0..count)
                    .map(|_| r.get::<Point>())
                    .collect::<Result<Vec<Point>>>()?;
                match points.len() >= 3 {
                    true => Ok(Shape::Lasso(points)),
                    false => Err(Error::Range),
                }
            },
            1 => Ok(Shape::Rect(r.get()?)),
            _ => Err(Error::Range),
        }
    }
}

impl Encode for Rect {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.min);
        w.put(&self.max);
    }
}

impl Decode for Rect {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let (min, max): (Point, Point) = (r.get()?, r.get()?);
        match min.x <= max.x && min.y <= max.y {
            true => Ok(Rect { min, max }),
            false => Err(Error::Range),
        }
    }
}

/// The greatest common divisor of `a` and `b`.
fn gcd(a: u32, b: u32) -> u32 {
    match b {
        0 => a,
        b => gcd(b, a % b),
    }
}

/// `v` brought within the coordinate limit.
fn clamp(v: i128) -> i64 {
    let limit = i128::from(LIMIT) - 1;
    v.clamp(-limit, limit) as i64
}

/// `points`, a traced outline, with the points dropped that lie within
/// `tolerance` of the line its neighbours left standing draw (Ramer,
/// Douglas and Peucker), so a long trace tests as fast as its shape needs.
pub fn simplified(points: &[Point], tolerance: Sp) -> Vec<Point> {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return Vec::new();
    };
    if points.len() < 3 {
        return points.to_vec();
    }
    let far = |p: &Point| {
        let (dx, dy) = (
            (last.x.0 - first.x.0) as f64,
            (last.y.0 - first.y.0) as f64,
        );
        let (px, py) = (
            (p.x.0 - first.x.0) as f64,
            (p.y.0 - first.y.0) as f64,
        );
        let length = dx.hypot(dy);
        match length > 0.0 {
            true => (dx * py - dy * px).abs() / length,
            false => px.hypot(py),
        }
    };
    let (at, distance) = points[1..points.len() - 1]
        .iter()
        .enumerate()
        .map(|(n, p)| (n + 1, far(p)))
        .fold((0, 0.0), |best, next| {
            if next.1 > best.1 { next } else { best }
        });
    if distance <= tolerance.0 as f64 {
        return vec![*first, *last];
    }
    let mut kept = simplified(&points[..=at], tolerance);
    kept.pop();
    kept.extend(simplified(&points[at..], tolerance));
    kept
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::Reader;

    #[test]
    fn a_trace_keeps_its_corners_and_drops_what_lies_on_its_lines() {
        let at = |x: i64, y: i64| Point::new(Sp(x), Sp(y));
        let trace: Vec<Point> = (0..=100)
            .map(|n| at(n, 0))
            .chain((1..=100).map(|n| at(100, n)))
            .chain([at(100, 101), at(99, 100)])
            .collect();
        let kept = simplified(&trace, Sp(2));
        assert_eq!(kept.first(), Some(&at(0, 0)));
        assert!(kept.contains(&at(100, 0)), "the corner");
        assert!(kept.len() <= 6, "{} points", kept.len());
    }

    #[test]
    fn places_scale_by_floor_and_local_undoes_them_within_an_sp() {
        let p = |x, y| Point::new(Sp(x), Sp(y));
        assert_eq!(Place::IDENTITY.apply(p(-7, 9)), p(-7, 9));
        let half = Place::new(2, 4, p(100, -100)).unwrap();
        assert_eq!(
            half,
            Place::new(1, 2, p(100, -100)).unwrap(),
            "reduced"
        );
        assert_eq!(
            half.apply(p(-3, 3)),
            p(98, -99),
            "floor, not truncation"
        );
        [(7, 3, 3), (3, 7, 1), (1, 1, 1)]
            .into_iter()
            .for_each(|(num, den, step)| {
                let place = Place::new(num, den, p(-11, 5)).unwrap();
                (-40..40).for_each(|x| {
                    let back = place.apply(place.local(p(x, -x)));
                    assert!((back.x.0 - x).abs() <= step);
                    assert!((back.y.0 + x).abs() <= step);
                });
            });
        assert_eq!(Place::new(0, 3, p(0, 0)), None);
    }

    #[test]
    fn lassos_hold_what_they_enclose_by_the_even_odd_rule() {
        let p = |x, y| Point::new(Sp(x), Sp(y));
        let ell = Shape::Lasso(vec![
            p(0, 0),
            p(10, 0),
            p(10, 4),
            p(4, 4),
            p(4, 10),
            p(0, 10),
        ]);
        assert!(ell.holds(p(2, 2)) && ell.holds(p(8, 2)) && ell.holds(p(2, 8)));
        assert!(!ell.holds(p(8, 8)), "outside the notch");
        assert!(!ell.holds(p(-1, 5)) && !ell.holds(p(11, 2)));
        assert_eq!(ell.bounds().max, p(11, 11));
        let rect = Shape::Rect(Rect {
            min: p(0, 0),
            max: p(5, 5),
        });
        assert!(rect.holds(p(4, 4)) && !rect.holds(p(5, 5)));
        let mut w = Writer::new();
        w.put(&ell);
        let bytes = w.finish();
        assert_eq!(Reader::new(&bytes).get::<Shape>(), Ok(ell));
    }

    #[test]
    fn only_reduced_places_decode() {
        let encode = |num: u64, den: u64| {
            let mut w = Writer::new();
            w.uint(num);
            w.uint(den);
            w.put(&Sp(1));
            w.put(&Sp(2));
            w.finish()
        };
        let decode = |bytes: Vec<u8>| Reader::new(&bytes).get::<Place>();
        assert!(decode(encode(3, 2)).is_ok());
        assert_eq!(decode(encode(4, 2)), Err(Error::Range));
        assert_eq!(decode(encode(0, 1)), Err(Error::Range));
    }

    #[test]
    fn pixels_round_trip_through_sp() {
        let scale = Scale::PANEL;
        (-3000..3000).for_each(|px| assert_eq!(scale.px(scale.sp(px)), px));
        assert_eq!(scale.px(Sp(INCH)), DPI);
        assert_eq!(scale.px(Sp(-1)), -1);
        let double = Scale::zoom(200);
        (-3000..3000).for_each(|px| assert_eq!(double.px(double.sp(px)), px));
        assert_eq!(double.px(Sp(INCH)), 2 * DPI);
        assert_eq!(Scale::zoom(100).px(Sp(INCH)), DPI);
    }

    #[test]
    fn coordinates_beyond_the_limit_are_refused() {
        let mut w = Writer::new();
        w.int(LIMIT);
        let out = Sp::decode(&mut Reader::new(&w.finish()));
        assert_eq!(out, Err(Error::Range));
    }
}
