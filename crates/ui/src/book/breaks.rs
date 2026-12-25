//! # Breaks Module
//!
//! Where the lines of a paragraph end. All of its lines are weighed
//! together, after Knuth and Plass, so that the gaps between words come out
//! as even as they can throughout, rather than each line taking all it can
//! hold and leaving the next with what is left.

/* CONSTANTS */

/// How much wider a gap between words may be, and how much narrower, as a
/// part of it, before a line is as loose or as tight as it should get.
const STRETCH: f32 = 0.5;
const SHRINK: f32 = 0.33;
/// How far short of the margin a line that keeps its gaps may fall, as a
/// part of its room, likewise.
const RAGGED: f32 = 0.2;
/// The most a line's looseness counts for.
const WORST: f64 = 10_000.0;
/// What ending a line within a word counts for, with a hyphen, or after a
/// dash of the word's own; and doing so on two lines in a row.
const HYPHEN: f64 = 70.0;
const DASH: f64 = 10.0;
const AGAIN: f64 = 8_000.0;

/* ENUMERATIONS */

/// What a paragraph is made of, in order, as wide as it is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Bit {
    /// Something that shows.
    Solid(f32),
    /// A gap, where a line may end, and which then does not show.
    Space(f32),
    /// Where a line may end within a word, with a hyphen as wide as this,
    /// if any.
    Cut(f32),
    /// Where a line ends.
    End,
}

/* STRUCTURES */

/// A place a line may end: the first bit of the line after it, the place
/// the line before it best ends, what the lines up to it count for so, and
/// whether it is within a word.
struct Stop {
    from: usize,
    cost: f64,
    next: usize,
    cut: bool,
}

/// How wide what comes before a bit is, and the gaps in it.
#[derive(Clone, Copy, Default)]
struct Sum {
    wide: f32,
    gaps: f32,
}

/* IMPLEMENTATIONS */

/// The bits of `bits` that lines end at, the last past them all: in the
/// room there is for the `first` line, and for the others, the gaps in them
/// to be stretched to fill it, or, if they are `ragged`, left as they are.
pub(crate) fn breaks(
    bits: &[Bit],
    (first, room): (f32, f32),
    ragged: bool,
) -> Vec<usize> {
    let sums = sums(bits);
    let mut stops = vec![Stop {
        cut: false,
        cost: 0.0,
        from: 0,
        next: 0,
    }];
    let mut ends = vec![0];
    let mut floor = 0;
    let places = (0..=bits.len())
        .filter(|n| !matches!(bits.get(*n), Some(Bit::Solid(_))));
    places.for_each(|at| {
        let line = |stop: usize| {
            let room = if stop == 0 { first } else { room };
            let (from, to) = (sums[stops[stop].next], sums[at]);
            let line = Sum {
                wide: to.wide - from.wide,
                gaps: to.gaps - from.gaps,
            };
            weighed(&line, bits.get(at), room, ragged)
                .map(|cost| cost + pair(&stops[stop], bits.get(at)))
        };
        let nearest = stops.len() - 1;
        let best = (floor..stops.len())
            .rev()
            .map_while(|stop| match line(stop) {
                None if stop == nearest => Some((stop, WORST * WORST)),
                cost => cost.map(|cost| (stop, cost)),
            })
            .map(|(stop, cost)| (stop, stops[stop].cost + cost))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let (from, cost) = best.unwrap_or((nearest, WORST * WORST));
        stops.push(Stop {
            cut: matches!(bits.get(at), Some(Bit::Cut(_))),
            next: (at + 1).min(bits.len()),
            cost,
            from,
        });
        ends.push(at);
        if matches!(bits.get(at), Some(Bit::End)) {
            floor = stops.len() - 1;
        }
    });
    let mut lines = Vec::new();
    let mut last = stops.len() - 1;
    while last > 0 {
        lines.push(ends[last]);
        last = stops[last].from;
    }
    lines.reverse();
    lines
}

/* Utilities for breaks */

/// How wide what comes before each of `bits` is, and all of them.
fn sums(bits: &[Bit]) -> Vec<Sum> {
    let start = [Sum::default()];
    let rest = bits
        .iter()
        .scan(Sum::default(), |sum, bit| {
            match bit {
                Bit::Solid(wide) => sum.wide += wide,
                Bit::Space(wide) => {
                    sum.wide += wide;
                    sum.gaps += wide;
                },
                Bit::Cut(_) | Bit::End => {},
            }
            Some(*sum)
        });
    start
        .into_iter()
        .chain(rest)
        .collect()
}

/// What `line`, ending at `end`, counts for in `room`; nothing if it does
/// not fit.
fn weighed(
    line: &Sum,
    end: Option<&Bit>,
    room: f32,
    ragged: bool,
) -> Option<f64> {
    let (hyphen, extra) = match end {
        Some(Bit::Cut(wide)) if *wide > 0.0 => (*wide, HYPHEN),
        Some(Bit::Cut(_)) => (0.0, DASH),
        _ => (0.0, 0.0),
    };
    let slack = room - line.wide - hyphen;
    let (stretch, shrink) = match ragged {
        false => (line.gaps * STRETCH, line.gaps * SHRINK),
        true => (room * RAGGED, 0.0),
    };
    let last = matches!(end, None | Some(Bit::End));
    let ratio = match slack >= 0.0 {
        true if last => 0.0,
        true => slack / stretch.max(0.1),
        false if -slack <= shrink + 0.01 => -slack / shrink.max(0.1),
        false => return None,
    };
    let loose = (100.0 * f64::from(ratio).powi(3)).min(WORST);
    Some((1.0 + loose + extra).powi(2))
}

/// What ending a line at `end` after one ended at `stop` counts for more.
fn pair(stop: &Stop, end: Option<&Bit>) -> f64 {
    match (stop.cut, end) {
        (true, Some(Bit::Cut(_))) => AGAIN,
        _ => 0.0,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// Words as wide as these, a gap of 10 between them.
    fn words(wide: &[f32]) -> Vec<Bit> {
        wide.iter()
            .flat_map(|wide| [Bit::Space(10.0), Bit::Solid(*wide)])
            .skip(1)
            .collect()
    }

    #[test]
    fn lines_are_weighed_together_and_never_pass_the_margin() {
        let bits = words(&[20.0, 20.0, 20.0, 10.0, 70.0, 25.0]);
        let room = (100.0, 100.0);
        assert_eq!(breaks(&bits, room, false), [5, 9, 11]);
        assert_eq!(breaks(&words(&[30.0]), room, false), [1]);
        assert_eq!(breaks(&[], room, false), [0]);
    }

    #[test]
    fn a_word_too_wide_has_a_line_of_its_own() {
        let bits = words(&[30.0, 400.0, 30.0]);
        assert_eq!(breaks(&bits, (100.0, 100.0), false), [1, 3, 5]);
    }

    #[test]
    fn a_line_ends_where_it_must_and_in_a_word_only_to_fill_it() {
        let bits = [
            Bit::Solid(20.0),
            Bit::End,
            Bit::Solid(50.0),
            Bit::Space(10.0),
            Bit::Solid(30.0),
            Bit::Cut(5.0),
            Bit::Solid(60.0),
            Bit::Space(10.0),
            Bit::Solid(10.0),
        ];
        assert_eq!(breaks(&bits, (100.0, 100.0), false), [1, 5, 9]);
        let short = [
            bits[2],
            bits[3],
            bits[4],
            bits[5],
            Bit::Solid(8.0),
        ];
        assert_eq!(breaks(&short, (100.0, 100.0), false), [5]);
    }

    #[test]
    fn the_first_line_has_its_own_room() {
        let bits = words(&[40.0, 40.0, 40.0]);
        assert_eq!(breaks(&bits, (50.0, 100.0), true), [1, 5]);
        assert_eq!(breaks(&bits, (100.0, 100.0), true).len(), 2);
    }
}
