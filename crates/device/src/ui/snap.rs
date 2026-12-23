//! # Snap Module
//!
//! Shapes drawn by hand, made exact. A stroke the pen rests at the end of is
//! taken as the shape it was meant as, which the pen then holds by that end
//! until it lifts, if it is plainly one: a line; a line broken by one or two
//! sharp corners; a closed figure of three to eight straight sides; or an
//! ellipse. A line or a side near level or upright is made so, four near right
//! angles make a rectangle, and near equal sides or radii a square or a circle.
//! Anything else, a curve, a scribble or a word, is no shape, and stays as it
//! was drawn. A highlighter writes no letters and mostly follows lines of text,
//! so a line of its may be as short as a word, and slope more and be made
//! level.
//!
//! The stroke is read as points evenly spaced along it, so neither its
//! speed nor the rest at its end weighs on what it is. A corner is where it
//! turns nearly as much within a short way as within a long one, which no
//! curve does; where a hand rounded it, the exact corner is where the
//! lines that best fit its two sides cross. The shape is written with the
//! stroke's brush and paint at its mean pressure, so it is stored as any
//! stroke is.

use std::f64::consts::FRAC_PI_2;
use std::f64::consts::PI;
use std::f64::consts::TAU;
use std::iter;

use stepanova_core::geom::Point;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Brush;
use stepanova_core::glyph::Paint;
use stepanova_core::glyph::Spot;
use stepanova_core::glyph::Stroke;

/* CONSTANTS */

/// How many points a stroke is read as.
const POINTS: usize = 256;
/// How many points to either side a turn is measured over.
const REACH: usize = 16;
/// How many points to either side a sharp turn is made within.
const NEAR: usize = 5;
/// The least turn that makes a corner, in radians: 35 degrees.
const TURN: f64 = 0.61;
/// The least share of a corner's turn made within `NEAR` points of it: a
/// curve makes no more than about a third there.
const SHARP: f64 = 0.6;
/// How far from where a stroke turned an exact corner may be before the
/// corner counts as rounded, as a share of the size.
const BEND: f64 = 0.04;
/// The farthest a point may lie from its side, as a share of the size.
const STRAY: f64 = 0.055;
/// How near its ends must come for a stroke to close, as a share of its
/// size.
const CLOSE: f64 = 0.2;
/// The farthest, on average, a point may lie from an ellipse, as a share
/// of its radii.
const ROUND: f64 = 0.08;
/// How near two sides or radii must be to be made equal, as a share.
const EQUAL: f64 = 0.1;
/// The most a line may slope and be made level or upright: 3 degrees.
const LEVEL: f64 = 0.052;
/// The same for a highlighter: 8 degrees.
const SLANT: f64 = 0.14;
/// The least a highlighter's line may be, as a share of the least size.
const WORD: f64 = 1.0 / 3.0;
/// The farthest a point of a line that short may lie from it, as a share
/// of its length.
const SHORT: f64 = 0.15;
/// The most a rectangle or an ellipse may lean and be set straight, in
/// radians: 6 degrees.
const LEAN: f64 = 0.105;
/// How near a right angle each corner of a rectangle must be, as the
/// cosine of the angle between its sides: 15 degrees.
const RIGHT: f64 = 0.26;
/// How far apart the places a pen rests at the end of a stroke may lie, as
/// a share of the least size: twice as far as it may wander and rest.
const TREMBLE: f64 = 1.0 / 7.0;
/// How far apart the spots of a shape are written, as a share of the least
/// size: near enough that what holds part of it is told as for any stroke.
const SPACING: f64 = 1.0 / 16.0;
/// The least a figure held by the pen may shrink to, of what it was.
const SMALLEST: f64 = 0.1;
/// How many points an ellipse is drawn through.
const ROUNDS: usize = 72;
/// The most corners a line may break at.
const BREAKS: usize = 2;
/// The most sides a figure has.
const SIDES: usize = 8;

/* TYPE ALIASES */

/// A point or a direction in document space.
type Xy = (f64, f64);

/// A line: a point on it, and its direction.
type Line = (Xy, Xy);

/* API STRUCTURES */

/// The exact shape a stroke was meant as, while the pen that drew it is
/// still down: what it runs through, in order, a `closed` one ending where
/// it starts; where the pen holds it; how much a side of an open one may
/// slope and be made `level`; and how it is written, at the mean pressure
/// of the stroke, spots no farther apart than `step`.
#[derive(Clone, Debug)]
pub(crate) struct Exact {
    path: Vec<Xy>,
    pressure: u16,
    closed: bool,
    brush: Brush,
    paint: Paint,
    level: f64,
    step: f64,
    hold: Xy,
}

/* IMPLEMENTATIONS */

impl Exact {
    /// The shape as a stroke, once the pen has taken where it holds it to
    /// `to`, if it has. A line's end goes with the pen. What closes grows,
    /// shrinks and turns about its middle, but for a slight turn, which a
    /// hand makes without meaning to.
    pub(crate) fn stroke(&self, to: Option<Point>) -> Option<Stroke> {
        let path = match (to, self.closed) {
            (None, _) => self.path.clone(),
            (Some(to), false) => {
                let mut path = self.path.clone();
                *path.last_mut()? = xy(to);
                leveled(path, self.level)
            },
            (Some(to), true) => self.about(xy(to)),
        };
        let spots: Vec<Spot> = walked(&path, self.step)
            .into_iter()
            .map(|(x, y)| Spot {
                at: Point::new(Sp(x.round() as i64), Sp(y.round() as i64)),
                pressure: self.pressure,
            })
            .collect();
        Stroke::new(self.brush, self.paint, &spots)
    }

    /// The path once the pen holding it is at `to`, its middle staying.
    fn about(&self, to: Xy) -> Vec<Xy> {
        let (min, max) = bounds(&self.path);
        let middle = ((min.0 + max.0) / 2.0, (min.1 + max.1) / 2.0);
        let (before, after) = (sub(self.hold, middle), sub(to, middle));
        let reach = before.0.hypot(before.1).max(1.0);
        let grown = (after.0.hypot(after.1) / reach).max(SMALLEST);
        let turn = after.1.atan2(after.0) - before.1.atan2(before.0);
        let turn = (turn + PI).rem_euclid(TAU) - PI;
        let turn = if turn.abs() <= LEAN { 0.0 } else { turn };
        self.path
            .iter()
            .map(|p| spun(sub(*p, middle), turn))
            .map(|(x, y)| (middle.0 + x * grown, middle.1 + y * grown))
            .collect()
    }
}

/// The shape `stroke` was meant as, if it is one, and its longer side is
/// no shorter than `least`; a highlighter's line may be shorter.
pub(crate) fn exact(stroke: &Stroke, least: Sp) -> Option<Exact> {
    let spots: Vec<Spot> = stroke.spots().collect();
    let points: Vec<Xy> = spots
        .iter()
        .map(|spot| xy(spot.at))
        .collect();
    let (min, max) = bounds(&points);
    let (wide, tall) = sub(max, min);
    let least = least.0 as f64;
    let (floor, level) = match stroke.paint.under() {
        true => (least * WORD, SLANT),
        false => (least, LEVEL),
    };
    let long = wide.max(tall);
    if long < floor {
        return None;
    }
    let path = rested(&points, least * TREMBLE)?;
    let (path, closed) = match long < least {
        true => (dash(&path)?, false),
        false => outline(&even(&path, POINTS)?)?,
    };
    let path = if closed { path } else { leveled(path, level) };
    Some(Exact {
        pressure: pressure(&spots, &points),
        step: least * SPACING,
        hold: *points.last()?,
        brush: stroke.brush,
        paint: stroke.paint,
        closed,
        level,
        path,
    })
}

/// The ends of the short line `points` make, if they make one.
fn dash(points: &[Xy]) -> Option<Vec<Xy>> {
    let ends = (points[0], points[points.len() - 1]);
    let most = SHORT * gap(ends.0, ends.1);
    points
        .iter()
        .all(|p| away(*p, ends) <= most)
        .then(|| vec![ends.0, ends.1])
}

/// What the exact shape of the evenly spaced `points` runs through, in
/// order, and whether it closes, ending where it starts.
fn outline(points: &[Xy]) -> Option<(Vec<Xy>, bool)> {
    let size = diagonal(points);
    if let Some(ring) = ring(points, size) {
        let path = figure(&ring, size).or_else(|| ellipse(&ring))?;
        return Some((path, true));
    }
    let corners = corners(points, false);
    if corners.len() > BREAKS {
        return None;
    }
    let stops: Vec<usize> = iter::once(0)
        .chain(corners)
        .chain([points.len() - 1])
        .collect();
    let sides: Vec<&[Xy]> = stops
        .windows(2)
        .map(|stop| &points[stop[0]..=stop[1]])
        .collect();
    let inner = sides
        .windows(2)
        .map(|pair| corner(pair[0], pair[1], size));
    let path: Vec<Xy> = iter::once(points[0])
        .chain(inner)
        .chain([points[points.len() - 1]])
        .collect();
    keeps(&sides, &path, size).then_some((path, false))
}

/// The figure with straight sides that `ring` goes round, if it is one.
fn figure(ring: &[Xy], size: f64) -> Option<Vec<Xy>> {
    let corners = corners(ring, true);
    let n = corners.len();
    if !(3..=SIDES).contains(&n) {
        return None;
    }
    let sides: Vec<Vec<Xy>> = (0..n)
        .map(|i| {
            let (from, to) = (corners[i], corners[(i + 1) % n]);
            let long = (to + ring.len() - from) % ring.len();
            (0..=long)
                .map(|step| ring[(from + step) % ring.len()])
                .collect()
        })
        .collect();
    let sides: Vec<&[Xy]> = sides
        .iter()
        .map(Vec::as_slice)
        .collect();
    let path: Vec<Xy> = (0..=n)
        .map(|i| corner(sides[(i + n - 1) % n], sides[i % n], size))
        .collect();
    keeps(&sides, &path, size).then(|| squared(path))
}

/// The ellipse `ring` goes round, if it is one.
fn ellipse(ring: &[Xy]) -> Option<Vec<Xy>> {
    let (_, along) = axis(ring);
    let lean = folded(along.1.atan2(along.0));
    let lean = if lean.abs() <= LEAN { 0.0 } else { lean };
    let laid: Vec<Xy> = ring
        .iter()
        .map(|p| spun(*p, -lean))
        .collect();
    let (min, max) = bounds(&laid);
    let centre = ((min.0 + max.0) / 2.0, (min.1 + max.1) / 2.0);
    let (a, b) = ((max.0 - min.0) / 2.0, (max.1 - min.1) / 2.0);
    let stray = laid
        .iter()
        .map(|p| ((p.0 - centre.0) / a).hypot((p.1 - centre.1) / b))
        .map(|out| (out - 1.0).abs())
        .sum::<f64>()
        / laid.len() as f64;
    let cornered = corners(ring, true).len() > 1;
    if cornered || !stray.is_finite() || stray > ROUND {
        return None;
    }
    let (a, b) = evened(a, b);
    let round = (0..=ROUNDS).map(|n| {
        let turn = TAU * (n % ROUNDS) as f64 / ROUNDS as f64;
        let at = (
            centre.0 + a * turn.cos(),
            centre.1 + b * turn.sin(),
        );
        spun(at, lean)
    });
    Some(round.collect())
}

/* Utilities for exact */

fn xy(at: Point) -> Xy {
    (at.x.0 as f64, at.y.0 as f64)
}

/// `count` points evenly spaced along the path through `points`; none if
/// it goes nowhere.
fn even(points: &[Xy], count: usize) -> Option<Vec<Xy>> {
    let along: Vec<f64> = iter::once(0.0)
        .chain(
            points
                .windows(2)
                .map(|pair| gap(pair[0], pair[1])),
        )
        .scan(0.0, |sum, step| {
            *sum += step;
            Some(*sum)
        })
        .collect();
    let length = *along
        .last()
        .filter(|length| **length > 0.0)?;
    let spaced = (0..count).map(|n| {
        let at = length * n as f64 / (count - 1) as f64;
        let next = along
            .partition_point(|to| *to < at)
            .clamp(1, points.len() - 1);
        let (from, to) = (points[next - 1], points[next]);
        let step = along[next] - along[next - 1];
        let part = if step > 0.0 { (at - along[next - 1]) / step } else { 0.0 };
        let whole = sub(to, from);
        (from.0 + part * whole.0, from.1 + part * whole.1)
    });
    Some(spaced.collect())
}

/// `path` with more points along its sides, none farther than `step` from
/// the last.
fn walked(path: &[Xy], step: f64) -> Vec<Xy> {
    path.windows(2)
        .flat_map(|ends| {
            let (from, whole) = (ends[0], sub(ends[1], ends[0]));
            let count = (whole.0.hypot(whole.1) / step)
                .ceil()
                .max(1.0) as u32;
            (0..count).map(move |n| {
                let part = f64::from(n) / f64::from(count);
                (from.0 + part * whole.0, from.1 + part * whole.1)
            })
        })
        .chain(path.last().copied())
        .collect()
}

/// `points` without the rest at their end, where a hand trembles within
/// `near` of one place, a long way in all; none if they never leave it.
fn rested(points: &[Xy], near: f64) -> Option<Vec<Xy>> {
    let last = *points.last()?;
    let left = points
        .iter()
        .rposition(|p| gap(*p, last) > near)?;
    let path = points[..=left].iter().copied();
    Some(path.chain([last]).collect())
}

/// The mean pressure along the stroke through `spots`, which are at
/// `points`: a rest, however long, counts for nothing.
fn pressure(spots: &[Spot], points: &[Xy]) -> u16 {
    let (sum, length) = spots
        .windows(2)
        .zip(points.windows(2))
        .map(|(pair, ends)| {
            (f64::from(pair[1].pressure), gap(ends[0], ends[1]))
        })
        .fold((0.0, 0.0), |(sum, length), (pressure, step)| {
            (sum + pressure * step, length + step)
        });
    (sum / length.max(1.0)) as u16
}

/// The points of a stroke that closes, evenly spaced round it, without
/// what it overshot where its ends meet or cross; none if it does not
/// close.
fn ring(points: &[Xy], size: f64) -> Option<Vec<Xy>> {
    let (near, far) = (points.len() / 8, points.len() * 7 / 8);
    let (from, to, apart) = (0..near)
        .flat_map(|from| (far..points.len()).map(move |to| (from, to)))
        .map(|(from, to)| (from, to, gap(points[from], points[to])))
        .min_by(|a, b| a.2.total_cmp(&b.2))?;
    if apart > CLOSE * size {
        return None;
    }
    let closed: Vec<Xy> = points[from..=to]
        .iter()
        .copied()
        .chain([points[from]])
        .collect();
    let mut ring = even(&closed, POINTS + 1)?;
    ring.pop();
    Some(ring)
}

/// How much the path turns at each of `points`, in radians, over `reach`
/// points to either side: round a closed one, and not at all near the ends
/// of an open one.
fn turns(points: &[Xy], round: bool, reach: usize) -> Vec<f64> {
    let n = points.len();
    (0..n)
        .map(|i| {
            if !round && (i < REACH || i + REACH >= n) {
                return 0.0;
            }
            let before = points[(i + n - reach) % n];
            let after = points[(i + reach) % n];
            let turn = cosine(sub(points[i], before), sub(after, points[i]));
            turn.clamp(-1.0, 1.0).acos()
        })
        .collect()
}

/// Where the path through `points` has corners: where, within reach, it
/// turns the most in a short way, if it turns enough, and most of it
/// there.
fn corners(points: &[Xy], round: bool) -> Vec<usize> {
    let (long, short) = (
        turns(points, round, REACH),
        turns(points, round, NEAR),
    );
    let n = points.len();
    let peak = |i: usize| {
        (1..=REACH).all(|step| {
            let before = short[(i + n - step) % n];
            let after = short[(i + step) % n];
            before < short[i] && after <= short[i]
        })
    };
    (0..n)
        .filter(|i| long[*i] >= TURN && short[*i] >= SHARP * long[*i])
        .filter(|i| peak(*i))
        .collect()
}

/// The exact corner between `side` and the `next`: where the stroke
/// turned, or, if a hand rounded it there, where the two sides cross.
fn corner(side: &[Xy], next: &[Xy], size: f64) -> Xy {
    let turned = next[0];
    crossing(fitted(side), fitted(next))
        .filter(|at| gap(*at, turned) > BEND * size)
        .filter(|at| gap(*at, turned) < CLOSE * size)
        .unwrap_or(turned)
}

/// Whether each of `sides` keeps near the segment of `path` it became.
fn keeps(sides: &[&[Xy]], path: &[Xy], size: f64) -> bool {
    sides
        .iter()
        .zip(path.windows(2))
        .all(|(side, ends)| {
            side.iter()
                .all(|p| away(*p, (ends[0], ends[1])) <= STRAY * size)
        })
}

/// The line that best fits `points`, but for the few nearest each end,
/// where a hand rounds its corners.
fn fitted(points: &[Xy]) -> Line {
    let skip = points.len() / 6;
    axis(&points[skip..points.len() - skip])
}

/// The line `points` lie the longest way along, through their middle.
fn axis(points: &[Xy]) -> Line {
    let n = points.len() as f64;
    let sum = points
        .iter()
        .fold((0.0, 0.0), |sum, p| (sum.0 + p.0, sum.1 + p.1));
    let mean = (sum.0 / n, sum.1 / n);
    let (xx, xy, yy) = points
        .iter()
        .map(|p| sub(*p, mean))
        .fold((0.0, 0.0, 0.0), |(xx, xy, yy), (x, y)| {
            (xx + x * x, xy + x * y, yy + y * y)
        });
    let angle = (2.0 * xy).atan2(xx - yy) / 2.0;
    (mean, (angle.cos(), angle.sin()))
}

/// Where `a` and `b` cross, unless they run nearly alongside.
fn crossing(a: Line, b: Line) -> Option<Xy> {
    let ((p, u), (q, v)) = (a, b);
    let lean = cross(u, v);
    if lean.abs() < 0.2 {
        return None;
    }
    let far = cross(sub(q, p), v) / lean;
    Some((p.0 + far * u.0, p.1 + far * u.1))
}

/// `path` with each side that slopes no more than `most` made level or
/// upright.
fn leveled(mut path: Vec<Xy>, most: f64) -> Vec<Xy> {
    (1..path.len()).for_each(|i| {
        let from = path[i - 1];
        let (x, y) = sub(path[i], from);
        if y.abs() <= most * x.abs() {
            path[i].1 = from.1;
        } else if x.abs() <= most * y.abs() {
            path[i].0 = from.0;
        }
    });
    path
}

/// `path`, a closed figure, as a rectangle if it has four corners near
/// right angles: straight if it hardly leans, and a square if near one.
fn squared(path: Vec<Xy>) -> Vec<Xy> {
    let side = |i: usize| sub(path[i % 4 + 1], path[i % 4]);
    let right = path.len() == 5
        && (0..4).all(|i| cosine(side(i), side(i + 1)).abs() <= RIGHT);
    if !right {
        return path;
    }
    let leans = (0..4).map(|i| folded(side(i).1.atan2(side(i).0)));
    let first = folded(side(0).1.atan2(side(0).0));
    let off: f64 = leans
        .map(|lean| folded(lean - first))
        .sum();
    let lean = folded(first + off / 4.0);
    let lean = if lean.abs() <= LEAN { 0.0 } else { lean };
    let laid: Vec<Xy> = path[..4]
        .iter()
        .map(|p| spun(*p, -lean))
        .collect();
    let (min, max) = bounds(&laid);
    let centre = ((min.0 + max.0) / 2.0, (min.1 + max.1) / 2.0);
    let mean = |axis: fn(&Xy) -> f64, mid: f64| {
        laid.iter()
            .map(|p| (axis(p) - mid).abs())
            .sum::<f64>()
            / 4.0
    };
    let (a, b) = evened(mean(|p| p.0, centre.0), mean(|p| p.1, centre.1));
    [(-a, -b), (a, -b), (a, b), (-a, b), (-a, -b)]
        .into_iter()
        .map(|(x, y)| spun((centre.0 + x, centre.1 + y), lean))
        .collect()
}

/// `a` and `b`, made equal if near enough.
fn evened(a: f64, b: f64) -> (f64, f64) {
    let mean = (a + b) / 2.0;
    match (a - b).abs() <= EQUAL * mean {
        true => (mean, mean),
        false => (a, b),
    }
}

/// The least turn from an axis of the page to a line at `angle`, in
/// radians, either way.
fn folded(angle: f64) -> f64 {
    let turn = angle.rem_euclid(FRAC_PI_2);
    if turn > PI / 4.0 { turn - FRAC_PI_2 } else { turn }
}

/// `p` turned by `angle` about the origin.
fn spun(p: Xy, angle: f64) -> Xy {
    let (sin, cos) = angle.sin_cos();
    (p.0 * cos - p.1 * sin, p.0 * sin + p.1 * cos)
}

/// How far `p` lies from the segment from `a` to `b`.
fn away(p: Xy, (a, b): (Xy, Xy)) -> f64 {
    let whole = sub(b, a);
    let length = whole.0 * whole.0 + whole.1 * whole.1;
    if length == 0.0 {
        return gap(p, a);
    }
    let off = sub(p, a);
    let part = (off.0 * whole.0 + off.1 * whole.1) / length;
    let part = part.clamp(0.0, 1.0);
    gap(p, (a.0 + part * whole.0, a.1 + part * whole.1))
}

/// The cosine of the angle between `u` and `v`; 1 if either is none.
fn cosine(u: Xy, v: Xy) -> f64 {
    let lengths = u.0.hypot(u.1) * v.0.hypot(v.1);
    match lengths > 0.0 {
        true => (u.0 * v.0 + u.1 * v.1) / lengths,
        false => 1.0,
    }
}

fn cross(u: Xy, v: Xy) -> f64 {
    u.0 * v.1 - u.1 * v.0
}

fn sub(a: Xy, b: Xy) -> Xy {
    (a.0 - b.0, a.1 - b.1)
}

fn gap(a: Xy, b: Xy) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The corners of the box around `points`.
fn bounds(points: &[Xy]) -> (Xy, Xy) {
    let none = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    points
        .iter()
        .fold(none, |(min, max), p| {
            (
                (min.0.min(p.0), min.1.min(p.1)),
                (max.0.max(p.0), max.1.max(p.1)),
            )
        })
}

/// The length of the diagonal of the box around `points`.
fn diagonal(points: &[Xy]) -> f64 {
    let (min, max) = bounds(points);
    gap(min, max)
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::color::Color;

    use crate::ui::ink::Mark;
    use crate::ui::ink::Width;

    /// The least size the tests snap at.
    const LEAST: Sp = Sp(10_000);

    /// The points the exact shape of a stroke through `points` turns at,
    /// and its ends, the pen left trembling at its end.
    fn snapped(points: &[Xy]) -> Option<Vec<Xy>> {
        let (x, y) = points[points.len() - 1];
        let rest = (0..300).map(|n| {
            let shake = if n % 2 == 0 { 250.0 } else { -250.0 };
            (x + shake, y - shake)
        });
        let spots: Vec<Spot> = points
            .iter()
            .copied()
            .chain(rest)
            .map(|(x, y)| Spot {
                at: Point::new(Sp(x as i64), Sp(y as i64)),
                pressure: 30_000,
            })
            .collect();
        let brush = Brush {
            version: 1,
            min: Sp(1_000),
            max: Sp(3_000),
        };
        let paint = Paint { color: 0, tone: 0 };
        let stroke = Stroke::new(brush, paint, &spots).unwrap();
        let path: Vec<Xy> = exact(&stroke, LEAST)?
            .stroke(None)?
            .spots()
            .map(|spot| xy(spot.at))
            .collect();
        let near = |ends: &[Xy]| gap(ends[0], ends[1]) <= LEAST.0 as f64;
        assert!(path.windows(2).all(near), "no side without spots");
        let turns = path
            .windows(3)
            .filter(|p| away(p[1], (p[0], p[2])) > 2.0)
            .map(|p| p[1]);
        let ends = [path[0], path[path.len() - 1]];
        Some(
            iter::once(ends[0])
                .chain(turns)
                .chain([ends[1]])
                .collect(),
        )
    }

    /// The path through `corners` as a hand draws it: slowly wandering off
    /// each side and back by up to `off`, a different way on each.
    fn traced(corners: &[Xy], off: f64) -> Vec<Xy> {
        corners
            .windows(2)
            .zip(1..)
            .flat_map(|(side, n)| {
                let along = sub(side[1], side[0]);
                let long = along.0.hypot(along.1);
                (0..40).map(move |step| {
                    let part = f64::from(step) / 40.0;
                    let sway = (part * PI * (1.0 + f64::from(n % 3))).sin();
                    let out = off * sway / long;
                    (
                        side[0].0 + part * along.0 - out * along.1,
                        side[0].1 + part * along.1 + out * along.0,
                    )
                })
            })
            .chain(corners.last().copied())
            .collect()
    }

    /// The corners of a figure of `n` equal sides, `r` from its middle,
    /// closed.
    fn regular(n: u32, r: f64) -> Vec<Xy> {
        (0..=n)
            .map(|i| 0.3 + TAU * f64::from(i) / f64::from(n))
            .map(|turn| (r * turn.cos(), r * turn.sin()))
            .collect()
    }

    /// An arc from `from` to `to`, in radians, `a` wide and `b` high.
    fn arc(from: f64, to: f64, a: f64, b: f64) -> Vec<Xy> {
        (0..=90)
            .map(|n| from + (to - from) * f64::from(n) / 90.0)
            .map(|turn| (a * turn.cos(), b * turn.sin()))
            .collect()
    }

    #[test]
    fn a_highlighters_line_may_be_as_short_as_a_word_and_is_made_level() {
        let paint = Paint {
            tone: Mark::highlight(Width::Medium, Color::Yellow)
                .paint
                .tone,
            color: 1,
        };
        let line = |paint: Paint| {
            let brush = Brush {
                version: 1,
                min: Sp(1_000),
                max: Sp(1_000),
            };
            let spots = [(0, 0), (1_500, 400), (3_000, 100), (4_500, 500)].map(
                |(x, y)| Spot {
                    at: Point::new(Sp(x), Sp(y)),
                    pressure: 30_000,
                },
            );
            let stroke = Stroke::new(brush, paint, &spots).unwrap();
            let exact = exact(&stroke, LEAST)?.stroke(None)?;
            exact
                .spots()
                .last()
                .map(|spot| spot.at)
        };
        assert_eq!(line(paint), Some(Point::new(Sp(4_500), Sp(0))));
        assert_eq!(
            line(Paint { color: 0, tone: 0 }),
            None,
            "a pen writes letters that size"
        );
    }

    #[test]
    fn the_pen_moves_the_end_of_a_line_and_grows_or_turns_what_closes() {
        let held = |points: &[Xy], to: Xy| -> Vec<Xy> {
            let spots: Vec<Spot> = points
                .iter()
                .map(|&(x, y)| Spot {
                    at: Point::new(Sp(x as i64), Sp(y as i64)),
                    pressure: 30_000,
                })
                .collect();
            let (min, max) = (Sp(1_000), Sp(3_000));
            let version = 1;
            let brush = Brush { version, min, max };
            let paint = Paint { color: 2, tone: 0 };
            let stroke = Stroke::new(brush, paint, &spots).unwrap();
            let exact = exact(&stroke, LEAST).expect("a shape");
            let to = Point::new(Sp(to.0 as i64), Sp(to.1 as i64));
            let held = exact.stroke(Some(to)).unwrap();
            assert_eq!((held.brush, held.paint), (brush, paint));
            held.spots()
                .map(|spot| xy(spot.at))
                .collect()
        };
        let line = traced(&[(0.0, 0.0), (100_000.0, 60_000.0)], 1_500.0);
        let path = held(&line, (40_000.0, 90_000.0));
        assert_eq!(path[0], (0.0, 0.0), "the other end stays");
        assert_eq!(path[path.len() - 1], (40_000.0, 90_000.0));
        let level = held(&line, (150_000.0, 3_000.0));
        assert_eq!(
            level[level.len() - 1].1,
            0.0,
            "level still, if near"
        );
        let ring = arc(0.0, TAU, 60_000.0, 60_000.0);
        let wide = bounds(&held(&ring, (90_000.0, 0.0)));
        assert!((wide.1.0 - 90_000.0).abs() < 1_500.0, "{wide:?}");
        assert!(
            (wide.0.0 + 90_000.0).abs() < 1_500.0,
            "about its middle"
        );
        let corners = [
            (100_000.0, 50_000.0),
            (-100_000.0, 50_000.0),
            (-100_000.0, -50_000.0),
            (100_000.0, -50_000.0),
            (100_000.0, 50_000.0),
        ];
        let quarter = held(&traced(&corners, 500.0), (-50_000.0, 100_000.0));
        let (min, max) = bounds(&quarter);
        assert!(
            (max.1 - min.1) > 1.8 * (max.0 - min.0),
            "turned upright"
        );
        let twitch = held(&traced(&corners, 500.0), (101_000.0, 53_000.0));
        let straight = twitch.windows(2).all(|p| {
            (p[0].0 - p[1].0).abs() < 2.0 || (p[0].1 - p[1].1).abs() < 2.0
        });
        assert!(straight, "a slight turn is none");
    }

    #[test]
    fn lines_snap_straight_and_level_when_near() {
        let line = traced(&[(0.0, 0.0), (100_000.0, 2_000.0)], 2_000.0);
        let path = snapped(&line).expect("a line");
        assert_eq!(path.len(), 2, "{path:?}");
        assert_eq!(path[0].1, path[1].1, "level");
        let slope = traced(&[(0.0, 0.0), (90_000.0, 50_000.0)], 2_000.0);
        let path = snapped(&slope).expect("a line");
        let (x, y) = sub(path[1], path[0]);
        assert!(
            (y / x - 5.0 / 9.0).abs() < 0.03,
            "as it sloped: {path:?}"
        );
    }

    #[test]
    fn boxes_snap_to_rectangles_straight_or_as_they_lean() {
        let corners = [
            (0.0, 0.0),
            (100_000.0, 1_500.0),
            (101_000.0, 60_000.0),
            (-1_000.0, 61_000.0),
            (0.0, 500.0),
        ];
        let path = snapped(&traced(&corners, 1_500.0)).expect("a box");
        assert_eq!(path.len(), 5, "{path:?}");
        let straight = path
            .windows(2)
            .all(|side| side[0].0 == side[1].0 || side[0].1 == side[1].1);
        assert!(straight, "{path:?}");
        let leaning: Vec<Xy> = corners
            .iter()
            .map(|p| spun(*p, 0.4))
            .collect();
        let path = snapped(&traced(&leaning, 1_500.0)).expect("a box");
        let side = |i: usize| sub(path[i + 1], path[i]);
        assert!(
            cosine(side(0), side(1)).abs() < 0.001,
            "right angles"
        );
        let lean = folded(side(0).1.atan2(side(0).0));
        assert!((lean - 0.4).abs() < 0.03, "leaning still: {lean}");
        let near = [
            (0.0, 0.0),
            (100_000.0, 0.0),
            (100_000.0, 94_000.0),
            (0.0, 94_000.0),
            (0.0, 0.0),
        ];
        let path = snapped(&traced(&near, 1_000.0)).expect("a square");
        let (long, tall) = sub(path[2], path[0]);
        assert!(
            (long - tall).abs() <= 1.0,
            "equal sides: {path:?}"
        );
    }

    #[test]
    fn figures_keep_their_number_of_sides() {
        (3..=8).for_each(|n| {
            let drawn = traced(&regular(n, 60_000.0), 1_000.0);
            let path = snapped(&drawn).unwrap_or_default();
            assert_eq!(path.len(), n as usize + 1, "{n} sides: {path:?}");
        });
    }

    #[test]
    fn rounds_snap_to_circles_and_ellipses_overshot_or_not() {
        let wide = |path: &[Xy]| {
            let (min, max) = bounds(path);
            sub(max, min)
        };
        let over = arc(0.0, TAU * 1.06, 50_000.0, 47_000.0);
        let path = snapped(&over).expect("a circle");
        let (x, y) = wide(&path);
        assert_eq!(path.len(), ROUNDS + 1);
        assert!((x - y).abs() <= 2.0, "a circle: {x} by {y}");
        assert_eq!(path[0], path[ROUNDS], "closed");
        let short = arc(0.2, TAU * 0.97, 80_000.0, 40_000.0);
        let (x, y) = wide(&snapped(&short).expect("an ellipse"));
        assert!((x / y - 2.0).abs() < 0.1, "{x} by {y}");
        let leaning: Vec<Xy> = short
            .iter()
            .map(|p| spun(*p, 0.5))
            .collect();
        assert!(snapped(&leaning).is_some(), "leaning");
    }

    #[test]
    fn curves_letters_and_scribbles_are_no_shapes() {
        let arcs = [0.8, 1.6, 2.4, 3.1, 4.0]
            .map(|far| arc(0.0, far, 60_000.0, 60_000.0));
        assert!(
            arcs.iter()
                .all(|arc| snapped(arc).is_none()),
            "arcs"
        );
        let bow = arc(-FRAC_PI_2, FRAC_PI_2, 45_000.0, 50_000.0);
        let d: Vec<Xy> = traced(&[(0.0, 50_000.0), (0.0, -50_000.0)], 800.0)
            .into_iter()
            .chain(bow)
            .collect();
        assert_eq!(snapped(&d), None, "a D");
        let s: Vec<Xy> = (0..=80)
            .map(|n| f64::from(n) / 80.0)
            .map(|t| ((t * TAU).sin() * 25_000.0, t * 100_000.0))
            .collect();
        assert_eq!(snapped(&s), None, "an S");
        let eight: Vec<Xy> = (0..=80)
            .map(|n| TAU * f64::from(n) / 80.0)
            .map(|t| ((2.0 * t).sin() * 25_000.0, t.sin() * 50_000.0))
            .collect();
        assert_eq!(snapped(&eight), None, "an 8");
        let scribble: Vec<Xy> = (0..80)
            .map(f64::from)
            .map(|n| (n * 1_000.0, (n * 0.9).sin() * 30_000.0))
            .collect();
        assert_eq!(snapped(&scribble), None, "a scribble");
    }

    #[test]
    fn a_line_may_break_once_or_twice() {
        let axes = [
            (0.0, 0.0),
            (1_000.0, 80_000.0),
            (90_000.0, 81_000.0),
        ];
        let path = snapped(&traced(&axes, 1_000.0)).expect("axes");
        assert_eq!(path.len(), 3, "{path:?}");
        assert_eq!(path[0].0, path[1].0, "upright");
        assert_eq!(path[1].1, path[2].1, "level");
    }

    #[test]
    fn what_goes_nowhere_or_runs_very_long_is_taken_in_stride() {
        assert_eq!(snapped(&[(5.0, 5.0)]), None, "a dot");
        let small = traced(&[(0.0, 0.0), (900.0, 0.0)], 0.0);
        assert_eq!(snapped(&small), None, "smaller than the least");
        let jagged: Vec<Xy> = (0..40_000)
            .map(f64::from)
            .map(|n| {
                (
                    n * 3.0,
                    n * if n % 2.0 == 0.0 { 5.0 } else { -5.0 },
                )
            })
            .collect();
        assert_eq!(
            snapped(&jagged),
            None,
            "no deeper for being longer"
        );
    }
}
