//! # Rub Module
//!
//! Erasing part of a stroke. An eraser that goes over a stroke leaves the
//! pieces of it outside its way, each cut exactly where the eraser's edge
//! crossed the middle of the ink. While the eraser is down the pieces are
//! only shown; what is left of each stroke takes its place in the note once
//! the eraser lifts, in one step of the history.

use stepanova_core::geom::Point;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Spot;

use std::mem;

/* CONSTANTS */

/// The most steps the ink between two spots is looked at in.
const STEPS: f64 = 64.0;
/// How often the place of a cut is halved: to a part in a thousand.
const HALVES: usize = 10;

/* API STRUCTURES */

/// The way an eraser went, from one point to the next, and how far round it
/// it reaches.
#[derive(Clone, Copy, Debug)]
pub(super) struct Way {
    pub(super) from: Point,
    pub(super) to: Point,
    pub(super) reach: Sp,
}

/* IMPLEMENTATIONS */

impl Way {
    /// What is left of the ink through `spots`, in order; none if the way
    /// does not touch it.
    pub(super) fn cut(&self, spots: &[Spot]) -> Option<Vec<Vec<Spot>>> {
        let (first, rest) = spots.split_first()?;
        let mut left = Vec::new();
        let mut piece: Vec<Spot> = Vec::new();
        let mut touched = self.over(first.at);
        piece.extend((!touched).then_some(*first));
        rest.iter()
            .fold(*first, |from, to| {
                let steps = self.steps(from, *to);
                (1..=steps).fold(from, |last, n| {
                    let part = f64::from(n) / f64::from(steps);
                    let next = between(from, *to, part);
                    match (self.over(last.at), self.over(next.at)) {
                        (false, true) => {
                            touched = true;
                            piece.push(self.edge(last, next));
                            left.push(mem::take(&mut piece));
                        },
                        (true, false) => piece.push(self.edge(next, last)),
                        _ => {},
                    }
                    next
                });
                piece.extend((!self.over(to.at)).then_some(*to));
                *to
            });
        left.push(piece);
        left.retain(|piece| piece.len() > 1);
        touched.then_some(left)
    }

    /// Whether the eraser goes over `at`.
    fn over(&self, at: Point) -> bool {
        let sub = |a: Point, b: Point| {
            ((a.x.0 - b.x.0) as f64, (a.y.0 - b.y.0) as f64)
        };
        let (way, off) = (sub(self.to, self.from), sub(at, self.from));
        let long = way.0 * way.0 + way.1 * way.1;
        let part = match long > 0.0 {
            true => ((off.0 * way.0 + off.1 * way.1) / long).clamp(0.0, 1.0),
            false => 0.0,
        };
        let away = (off.0 - part * way.0).hypot(off.1 - part * way.1);
        away < self.reach.0 as f64
    }

    /// How many steps to look at the ink from `a` to `b` in: none longer
    /// than a quarter of the eraser's reach, so that none passes it over.
    fn steps(&self, a: Spot, b: Spot) -> u32 {
        let (x, y) = (b.at.x.0 - a.at.x.0, b.at.y.0 - a.at.y.0);
        let long = (x as f64).hypot(y as f64);
        let step = (self.reach.0 as f64 / 4.0).max(1.0);
        (long / step)
            .ceil()
            .clamp(1.0, STEPS) as u32
    }

    /// Where the ink from `out` to `under` goes under the eraser: the last
    /// spot that does not.
    fn edge(&self, out: Spot, under: Spot) -> Spot {
        let ends = (0..HALVES).fold((out, under), |(out, under), _| {
            let half = between(out, under, 0.5);
            match self.over(half.at) {
                true => (out, half),
                false => (half, under),
            }
        });
        ends.0
    }
}

/* Utilities for Way */

/// The spot `part` of the way from `a` to `b`.
fn between(a: Spot, b: Spot, part: f64) -> Spot {
    let mix = |a: f64, b: f64| (a + (b - a) * part).round();
    let sp = |a: Sp, b: Sp| Sp(mix(a.0 as f64, b.0 as f64) as i64);
    Spot {
        at: Point::new(sp(a.at.x, b.at.x), sp(a.at.y, b.at.y)),
        pressure: mix(a.pressure.into(), b.pressure.into()) as u16,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn spot(x: i64, y: i64) -> Spot {
        Spot {
            at: Point::new(Sp(x), Sp(y)),
            pressure: 1_000,
        }
    }

    fn way(from: (i64, i64), to: (i64, i64), reach: i64) -> Way {
        Way {
            from: Point::new(Sp(from.0), Sp(from.1)),
            to: Point::new(Sp(to.0), Sp(to.1)),
            reach: Sp(reach),
        }
    }

    #[test]
    fn a_line_is_cut_where_the_erasers_edge_crossed_it() {
        let line = [spot(0, 0), spot(10_000, 0)];
        let across = way((5_000, -3_000), (5_000, 3_000), 500);
        let left = across.cut(&line).expect("touched");
        assert_eq!(left.len(), 2, "{left:?}");
        let ends =
            |piece: &[Spot]| (piece[0].at.x.0, piece[piece.len() - 1].at.x.0);
        let ((a, b), (c, d)) = (ends(&left[0]), ends(&left[1]));
        assert_eq!((a, d), (0, 10_000));
        assert!(
            (b - 4_500).abs() < 3 && (c - 5_500).abs() < 3,
            "{b} {c}"
        );
        let apart = way((5_000, 600), (9_000, 600), 500);
        assert!(apart.cut(&line).is_none(), "beside it");
    }

    #[test]
    fn a_long_gap_between_spots_is_never_jumped_over() {
        let line = [spot(0, 0), spot(1_000_000, 0)];
        let dab = way((500_000, 0), (500_000, 0), 40_000);
        assert_eq!(
            dab.cut(&line)
                .map(|left| left.len()),
            Some(2)
        );
    }

    #[test]
    fn an_end_is_shortened_and_what_is_covered_whole_goes() {
        let line = [spot(0, 0), spot(1_000, 0), spot(2_000, 0)];
        let end = way((2_000, 0), (2_000, 0), 700);
        let left = end.cut(&line).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].len(), 3, "both spots left, and the cut");
        let along = way((0, 0), (2_000, 0), 100);
        assert_eq!(along.cut(&line), Some(Vec::new()));
        let dot = [spot(0, 0)];
        assert_eq!(along.cut(&dot), Some(Vec::new()), "a dot too");
    }
}
