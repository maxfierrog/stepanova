//! # Plots Module
//!
//! Where the library's sections go on the screen, and the separators
//! between them, which run from edge to edge of what they divide.

use stepanova_core::shelves::SHARES;
use stepanova_core::shelves::Section;
use stepanova_core::shelves::Shelves;
use stepanova_core::shelves::WHOLE;

use crate::ui::geom::Area;
use crate::ui::geom::Point;

/* CONSTANTS */

/// How far a section's documents keep from the screen's sides, and from a
/// separator beside them.
const SIDE: i32 = 60;
/// How thick a separator is.
const THICK: i32 = 2;
/// How near a separator a finger takes hold of it.
const HOLD: i32 = 40;
/// The least a section may measure across and down once divided.
const LEAST: (i32, i32) = (700, 730);

/* API STRUCTURES */

/// The room of a section: its spot, all of it, and what is left between
/// its margins.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plot<'a> {
    pub(crate) section: &'a Section,
    pub(crate) inner: Area,
    pub(crate) area: Area,
    pub(crate) spot: u32,
}

/// A separator: the spot it divides, that spot's room, and whether it runs
/// across, between a part and the one below it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bar {
    pub(crate) area: Area,
    pub(crate) spot: u32,
    below: bool,
    room: Area,
}

/* IMPLEMENTATIONS */

/// The sections of `shelves` on a `size` screen, and their separators.
pub(crate) fn plots(
    shelves: &Shelves,
    size: (i32, i32),
) -> (Vec<Plot<'_>>, Vec<Bar>) {
    let (mut plots, mut bars) = (Vec::new(), Vec::new());
    let screen = Area::sized(0, 0, size.0, size.1);
    let mut left = vec![(shelves, WHOLE, screen)];
    while let Some((part, spot, room)) = left.pop() {
        match part {
            Shelves::Split(split) => {
                let bar = Bar::new((spot, room), split.below, split.share);
                let [first, second] = bar.sides();
                left.push((&split.second, 2 * spot + 1, second));
                left.push((&split.first, 2 * spot, first));
                bars.push(bar);
            },
            Shelves::Section(section) => {
                plots.push(Plot::new(section, (spot, room)));
            },
        }
    }
    (plots, bars)
}

/// Moves the separators of `shelves` that leave a section less than it may
/// measure on a `size` screen, as little as gives all of them that, or, if
/// there is not so much, a like part of it. Returns whether there was.
pub(crate) fn fit(shelves: &mut Shelves, size: (i32, i32)) -> bool {
    let (wide, tall) = least(shelves);
    let screen = Area::sized(0, 0, size.0, size.1);
    let mut left = vec![(shelves, screen)];
    while let Some((part, room)) = left.pop() {
        let Shelves::Split(split) = part else {
            continue;
        };
        let (first, second) = (least(&split.first), least(&split.second));
        let (whole, a, b) = match split.below {
            false => (room.size().0, first.0, second.0),
            true => (room.size().1, first.1, second.1),
        };
        let share = match a + b <= whole {
            true => i32::from(split.share)
                .min((whole - b) * 1000 / whole.max(1))
                .max((a * 1000 + whole - 1) / whole.max(1)),
            false => a * 1000 / (a + b),
        };
        let share = u16::try_from(share).unwrap_or(500);
        split.share = share.clamp(SHARES.0, SHARES.1);
        let bar = Bar::new((WHOLE, room), split.below, split.share);
        let [before, after] = bar.sides();
        left.push((&mut split.first, before));
        left.push((&mut split.second, after));
    }
    wide <= size.0 && tall <= size.1
}

/// The least `shelves` may measure for each of its sections to measure what
/// it may.
fn least(shelves: &Shelves) -> (i32, i32) {
    let Shelves::Split(split) = shelves else {
        return LEAST;
    };
    let (first, second) = (least(&split.first), least(&split.second));
    match split.below {
        false => (first.0 + second.0, first.1.max(second.1)),
        true => (first.0.max(second.0), first.1 + second.1),
    }
}

impl<'a> Plot<'a> {
    fn new(section: &'a Section, (spot, area): (u32, Area)) -> Self {
        let (x0, y0, x1, y1) = area.bounds().unwrap_or_default();
        Self {
            inner: Area::new(x0 + SIDE, y0, x1 - SIDE, y1),
            section,
            area,
            spot,
        }
    }

    /// Whether there is room to divide it, `below` or beside.
    pub(crate) fn divides(&self, below: bool) -> bool {
        let (wide, tall) = self.area.size();
        match below {
            false => wide >= 2 * LEAST.0,
            true => tall >= 2 * LEAST.1,
        }
    }
}

impl Bar {
    fn new((spot, room): (u32, Area), below: bool, share: u16) -> Self {
        let (x, y, _, _) = room.bounds().unwrap_or_default();
        let (wide, tall) = room.size();
        let part = |whole: i32| whole * i32::from(share) / 1000 - THICK / 2;
        let area = match below {
            false => Area::sized(x + part(wide), y, THICK, tall),
            true => Area::sized(x, y + part(tall), wide, THICK),
        };
        Self {
            below,
            room,
            area,
            spot,
        }
    }

    /// The room before the separator, and the room after it.
    fn sides(&self) -> [Area; 2] {
        let (x0, y0, x1, y1) = self
            .room
            .bounds()
            .unwrap_or_default();
        let (left, top, right, foot) = self
            .area
            .bounds()
            .unwrap_or_default();
        match self.below {
            false => [
                Area::new(x0, y0, left - 1, y1),
                Area::new(right + 1, y0, x1, y1),
            ],
            true => [
                Area::new(x0, y0, x1, top - 1),
                Area::new(x0, foot + 1, x1, y1),
            ],
        }
    }

    /// Whether a finger at `at` takes hold of it.
    pub(crate) fn held(&self, at: Point) -> bool {
        self.area.grow(HOLD).contains(at)
    }

    /// The share of its room before it, of 1,000, were it moved to `to`:
    /// no part is left less than it may measure, if there is room for both.
    pub(crate) fn share(&self, to: Point) -> u16 {
        let (x, y, _, _) = self
            .room
            .bounds()
            .unwrap_or_default();
        let (wide, tall) = self.room.size();
        let (at, whole, least) = match self.below {
            false => (to.x - x, wide, LEAST.0),
            true => (to.y - y, tall, LEAST.1),
        };
        let least = least.min(whole / 2);
        let at = at.clamp(least, whole - least);
        let share = (at * 1000 / whole.max(1)) as u16;
        share.clamp(SHARES.0, SHARES.1)
    }

    /// Its grip, at its middle.
    pub(crate) fn grip(&self) -> Area {
        let (x0, y0, x1, y1) = self
            .area
            .bounds()
            .unwrap_or_default();
        let (x, y) = ((x0 + x1) / 2, (y0 + y1) / 2);
        match self.below {
            false => Area::sized(x - 6, y - 60, 12, 120),
            true => Area::sized(x - 60, y - 6, 120, 12),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const SIZE: (i32, i32) = (1620, 2160);

    #[test]
    fn sections_and_separators_cover_the_screen_and_never_meet() {
        let mut shelves = Shelves::default();
        shelves.divide(1, true);
        shelves.divide(3, false);
        shelves.share(1, 300);
        [SIZE, (SIZE.1, SIZE.0)]
            .into_iter()
            .for_each(|size| {
                let (plots, bars) = plots(&shelves, size);
                let spots: Vec<u32> = plots
                    .iter()
                    .map(|plot| plot.spot)
                    .collect();
                assert_eq!(spots, [2, 6, 7]);
                let areas: Vec<Area> = plots
                    .iter()
                    .map(|plot| plot.area)
                    .chain(bars.iter().map(|bar| bar.area))
                    .collect();
                let all: i64 = areas
                    .iter()
                    .map(Area::pixels)
                    .sum();
                assert_eq!(all, i64::from(size.0) * i64::from(size.1));
                areas
                    .iter()
                    .enumerate()
                    .for_each(|(n, area)| {
                        let met = areas[n + 1..]
                            .iter()
                            .any(|other| area.meets(*other));
                        assert!(!met, "{area:?}");
                    });
            });
    }

    #[test]
    fn a_separator_goes_where_it_is_put_and_leaves_room_on_both_sides() {
        let mut shelves = Shelves::default();
        shelves.divide(1, true);
        let (_, bars) = plots(&shelves, SIZE);
        let bar = bars[0];
        assert!(bar.held(Point::new(10, 1100)), "near it");
        assert!(!bar.held(Point::new(10, 1300)));
        assert_eq!(bar.share(Point::new(0, 1080)), 500);
        let highest = bar.share(Point::new(0, 0));
        assert!(i32::from(highest) * SIZE.1 / 1000 >= LEAST.1 - 3);
        let (plots, _) = plots(&shelves, SIZE);
        assert!(plots[0].divides(false));
        assert!(
            !plots[0].divides(true),
            "no room below for another"
        );
    }
}
