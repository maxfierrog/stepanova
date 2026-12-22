//! # Snap Module
//!
//! Shapes drawn by hand, made exact. A stroke held still at its end is
//! taken as the shape it was meant as: a line, a line broken once or
//! twice, a triangle, a rectangle or other four-sided figure, an ellipse
//! or circle, or a polygon of up to eight sides. The shape is written as
//! a stroke with the same brush and paint at the stroke's mean pressure,
//! so it is stored as any stroke is. A stroke that is none of these, such
//! as a scribble or a word, is left as it is.

use std::f64::consts::TAU;

use stepanova_core::geom::Point;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::PRESSURE;
use stepanova_core::glyph::Spot;
use stepanova_core::glyph::Stroke;

/* CONSTANTS */

/// How far a hand-drawn side may stray from straight and still count as
/// straight, as a share of the shape's size.
const STRAY: f64 = 0.07;
/// How near its ends must come for a stroke to count as closed, as a
/// share of its size.
const CLOSE: f64 = 0.2;
/// How far, on average, a closed stroke may stray from the ellipse that
/// fits its bounds and still count as one, as a share of its radii.
const ROUND: f64 = 0.12;
/// How near its radii must be for an ellipse to be a circle, as a share.
const CIRCLE: f64 = 0.1;
/// How near a right angle each corner of a four-sided figure must be for
/// it to be a rectangle, as the cosine of the angle between its sides.
const SQUARE: f64 = 0.26;
/// How straight a corner may be and still count as one, as the cosine of
/// the angle its sides turn by.
const STRAIGHT: f64 = 0.94;
/// How many points an ellipse is drawn through.
const ROUNDS: usize = 72;
/// The most sides a snapped polygon has.
const SIDES: usize = 8;

/* TYPE ALIASES */

/// A point in document space, as floating point.
type Xy = (f64, f64);

/* IMPLEMENTATIONS */

/// The shape `stroke` was meant as, if it is one and no smaller across
/// than `least`.
pub(crate) fn shape(stroke: &Stroke, least: Sp) -> Option<Stroke> {
    let spots: Vec<Spot> = stroke.spots().collect();
    let points: Vec<Xy> = spots
        .iter()
        .map(|spot| (spot.at.x.0 as f64, spot.at.y.0 as f64))
        .collect();
    let size = diagonal(&points);
    if points.len() < 3 || size < least.0 as f64 {
        return None;
    }
    let total: u64 = spots
        .iter()
        .map(|spot| u64::from(spot.pressure))
        .sum();
    let pressure = (total / spots.len() as u64).min(u64::from(PRESSURE));
    let outline = outline(&points, size)?;
    let spots: Vec<Spot> = outline
        .iter()
        .map(|&(x, y)| Spot {
            at: Point::new(Sp(x.round() as i64), Sp(y.round() as i64)),
            pressure: pressure as u16,
        })
        .collect();
    Stroke::new(stroke.brush, stroke.paint, &spots)
}

/// The points the exact shape of `points`, `size` across, runs through,
/// in order, closed shapes ending where they start.
fn outline(points: &[Xy], size: f64) -> Option<Vec<Xy>> {
    let (first, last) = (points[0], points[points.len() - 1]);
    let straight = points
        .iter()
        .all(|p| away(*p, (first, last)) <= STRAY * size);
    if straight && gap(first, last) >= size / 2.0 {
        return Some(vec![first, last]);
    }
    if gap(first, last) > CLOSE * size {
        let corners = corners(simplified(points, STRAY * size), false);
        return (corners.len() <= 4).then_some(corners);
    }
    if let Some(ellipse) = ellipse(points) {
        return Some(ellipse);
    }
    let corners = corners(simplified(points, STRAY * size), true);
    let polygon = (3..=SIDES).contains(&corners.len());
    polygon.then(|| closed(squared(corners)))
}

/// The ellipse that fits the bounds of `points`, if they run round it,
/// as a circle if its radii are near enough.
fn ellipse(points: &[Xy]) -> Option<Vec<Xy>> {
    let (min, max) = bounds(points);
    let centre = ((min.0 + max.0) / 2.0, (min.1 + max.1) / 2.0);
    let radii = ((max.0 - min.0) / 2.0, (max.1 - min.1) / 2.0);
    if radii.0 <= 0.0 || radii.1 <= 0.0 {
        return None;
    }
    let stray = points
        .iter()
        .map(|p| {
            let (dx, dy) = (
                (p.0 - centre.0) / radii.0,
                (p.1 - centre.1) / radii.1,
            );
            ((dx * dx + dy * dy).sqrt() - 1.0).abs()
        })
        .sum::<f64>()
        / points.len() as f64;
    if stray > ROUND {
        return None;
    }
    let mean = (radii.0 + radii.1) / 2.0;
    let circle = (radii.0 - radii.1).abs() <= CIRCLE * mean;
    let radii = if circle { (mean, mean) } else { radii };
    let start = (points[0].1 - centre.1).atan2(points[0].0 - centre.0);
    let round = (0..=ROUNDS).map(|n| {
        let turn = start + n as f64 * TAU / ROUNDS as f64;
        (
            centre.0 + radii.0 * turn.cos(),
            centre.1 + radii.1 * turn.sin(),
        )
    });
    Some(round.collect())
}

/// `corners` made a rectangle on the page's axes, if they are four corners
/// near right angles and its sides lie near those axes; else as they are.
fn squared(corners: Vec<Xy>) -> Vec<Xy> {
    let n = corners.len();
    let right = n == 4
        && (0..n).all(|i| {
            let (a, b, c) = (
                corners[(i + n - 1) % n],
                corners[i],
                corners[(i + 1) % n],
            );
            cosine(sub(a, b), sub(c, b)).abs() <= SQUARE
        });
    let level = corners.windows(2).all(|pair| {
        let side = sub(pair[1], pair[0]);
        side.0.abs().min(side.1.abs()) <= STRAY * side.0.hypot(side.1) * 3.0
    });
    if !(right && level) {
        return corners;
    }
    let (min, max) = bounds(&corners);
    vec![
        (min.0, min.1),
        (max.0, min.1),
        (max.0, max.1),
        (min.0, max.1),
    ]
}

/// `corners` as a closed path: the first again at the end.
fn closed(mut corners: Vec<Xy>) -> Vec<Xy> {
    corners.push(corners[0]);
    corners
}

/// The corners of the simplified path `path`: its points where it turns,
/// dropping those it passes straight through; for a closed path, its last
/// point, the first again, too, and the first if it is no corner.
fn corners(path: Vec<Xy>, round: bool) -> Vec<Xy> {
    let mut path = path;
    if round && path.len() > 1 {
        path.pop();
    }
    let n = path.len();
    let turns = |i: usize| {
        let ends = !round && (i == 0 || i == n - 1);
        let (a, b, c) = (path[(i + n - 1) % n], path[i], path[(i + 1) % n]);
        ends || cosine(sub(b, a), sub(c, b)) < STRAIGHT
    };
    (0..n)
        .filter(|&i| n < 3 || turns(i))
        .map(|i| path[i])
        .collect()
}

/// `points` with every point dropped that strays from the line between
/// the points kept around it by no more than `stray`.
fn simplified(points: &[Xy], stray: f64) -> Vec<Xy> {
    let (first, last) = (points[0], points[points.len() - 1]);
    let far = points
        .iter()
        .enumerate()
        .map(|(i, p)| (i, away(*p, (first, last))))
        .fold(
            (0, 0.0),
            |most, (i, d)| if d > most.1 { (i, d) } else { most },
        );
    if points.len() < 3 || far.1 <= stray {
        return vec![first, last];
    }
    let mut head = simplified(&points[..=far.0], stray);
    head.pop();
    head.extend(simplified(&points[far.0..], stray));
    head
}

/// How far `p` lies from the segment `line`.
fn away(p: Xy, (a, b): (Xy, Xy)) -> f64 {
    let ab = sub(b, a);
    let length = ab.0 * ab.0 + ab.1 * ab.1;
    if length == 0.0 {
        return gap(p, a);
    }
    let ap = sub(p, a);
    let t = ((ap.0 * ab.0 + ap.1 * ab.1) / length).clamp(0.0, 1.0);
    gap(p, (a.0 + t * ab.0, a.1 + t * ab.1))
}

/// The cosine of the angle between `u` and `v`; 1 if either is none.
fn cosine(u: Xy, v: Xy) -> f64 {
    let lengths = u.0.hypot(u.1) * v.0.hypot(v.1);
    if lengths == 0.0 {
        return 1.0;
    }
    (u.0 * v.0 + u.1 * v.1) / lengths
}

fn sub(a: Xy, b: Xy) -> Xy {
    (a.0 - b.0, a.1 - b.1)
}

fn gap(a: Xy, b: Xy) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The corners of the box around `points`.
fn bounds(points: &[Xy]) -> (Xy, Xy) {
    let start = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    points
        .iter()
        .fold(start, |(min, max), p| {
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

    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Paint;

    /// A stroke through `points`, at half pressure.
    fn stroke(points: &[Xy]) -> Stroke {
        let spots: Vec<Spot> = points
            .iter()
            .map(|&(x, y)| Spot {
                at: Point::new(Sp(x as i64), Sp(y as i64)),
                pressure: 30_000,
            })
            .collect();
        let paint = Paint { color: 0, tone: 0 };
        let brush = Brush {
            version: 1,
            min: Sp(1_000),
            max: Sp(3_000),
        };
        Stroke::new(brush, paint, &spots).unwrap()
    }

    /// `corners` traced by hand: each side walked in `steps`, wobbling.
    fn traced(corners: &[Xy], steps: usize) -> Vec<Xy> {
        corners
            .windows(2)
            .flat_map(|side| {
                (0..steps).map(move |n| {
                    let t = n as f64 / steps as f64;
                    let wobble = if n % 2 == 0 { 300.0 } else { -300.0 };
                    let (a, b) = (side[0], side[1]);
                    (
                        a.0 + t * (b.0 - a.0) + wobble,
                        a.1 + t * (b.1 - a.1),
                    )
                })
            })
            .chain(corners.last().copied())
            .collect()
    }

    fn snapped(points: &[Xy]) -> Option<Vec<Xy>> {
        let shaped = shape(&stroke(points), Sp(1000))?;
        Some(
            shaped
                .spots()
                .map(|s| (s.at.x.0 as f64, s.at.y.0 as f64))
                .collect(),
        )
    }

    #[test]
    fn a_wobbly_line_snaps_straight() {
        let line = traced(&[(0.0, 0.0), (100_000.0, 2_000.0)], 40);
        let shaped = snapped(&line).expect("a line");
        assert_eq!(shaped.len(), 2, "{shaped:?}");
        assert_eq!(
            shaped[0],
            (0.0 + 300.0, 0.0),
            "from where it began"
        );
    }

    #[test]
    fn a_wobbly_box_snaps_to_a_rectangle_on_the_axes() {
        let corners = [
            (0.0, 0.0),
            (100_000.0, 1_500.0),
            (101_000.0, 60_000.0),
            (-1_000.0, 61_000.0),
            (0.0, 500.0),
        ];
        let shaped = snapped(&traced(&corners, 30)).expect("a rectangle");
        assert_eq!(
            shaped.len(),
            5,
            "four corners, closed: {shaped:?}"
        );
        let level = shaped
            .windows(2)
            .all(|side| side[0].0 == side[1].0 || side[0].1 == side[1].1);
        assert!(level, "on the axes: {shaped:?}");
    }

    #[test]
    fn a_wobbly_triangle_snaps_to_three_corners() {
        let corners = [
            (0.0, 0.0),
            (100_000.0, 0.0),
            (50_000.0, 80_000.0),
            (500.0, 800.0),
        ];
        let shaped = snapped(&traced(&corners, 30)).expect("a triangle");
        assert_eq!(
            shaped.len(),
            4,
            "three corners, closed: {shaped:?}"
        );
    }

    #[test]
    fn a_round_stroke_snaps_to_a_circle() {
        let round: Vec<Xy> = (0..=60)
            .map(|n| {
                let turn = n as f64 * TAU / 60.0;
                let r = 50_000.0 + if n % 2 == 0 { 1_500.0 } else { -1_500.0 };
                (r * turn.cos(), r * turn.sin())
            })
            .collect();
        let shaped = snapped(&round).expect("a circle");
        assert_eq!(shaped.len(), ROUNDS + 1);
        let radii: Vec<f64> = shaped
            .iter()
            .map(|p| p.0.hypot(p.1))
            .collect();
        assert!(
            radii
                .iter()
                .all(|r| (r - radii[0]).abs() < 50.0)
        );
    }

    #[test]
    fn scribbles_and_small_strokes_are_left_as_they_are() {
        let scribble: Vec<Xy> = (0..80)
            .map(|n| {
                let n = n as f64;
                (n * 1_000.0, (n * 0.9).sin() * 30_000.0)
            })
            .collect();
        assert_eq!(snapped(&scribble), None, "a scribble");
        let small = traced(&[(0.0, 0.0), (500.0, 10.0)], 4);
        assert_eq!(snapped(&small), None, "smaller than the least");
    }
}
