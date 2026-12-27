//! # Plots Module
//!
//! Where the library's sections go on the screen, below the strip where the
//! way to the space on view and the status are, and the separators between
//! them, which run from edge to edge of what they divide.

use stepanova_core::shelves::LEAST;
use stepanova_core::shelves::SHARES;
use stepanova_core::shelves::Section;
use stepanova_core::shelves::Shelves;
use stepanova_core::shelves::Split;
use stepanova_core::shelves::THICK;
use stepanova_core::shelves::WHOLE;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::Point;

/* CONSTANTS */

/// How far a section's documents keep from the screen's sides, and from a
/// separator beside them.
const SIDE: i32 = 60;
/// How tall the strip above the sections is.
const STRIP: i32 = 48;
/// How near a separator a finger takes hold of it.
const HOLD: i32 = 40;

/* API STRUCTURES */

/// The room of a section: its spot, all of it, what is left between its
/// margins, and whether it goes down to the end of the screen.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plot<'a> {
    pub(crate) section: &'a Section,
    pub(crate) inner: Area,
    pub(crate) lowest: bool,
    pub(crate) area: Area,
    pub(crate) spot: u32,
}

/// A separator: the spot it divides, that spot's room, whether it runs
/// across, between a part and the one below it, and the least each of the
/// two may measure that way.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bar {
    pub(crate) area: Area,
    pub(crate) spot: u32,
    leasts: (i32, i32),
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
    let tall = (size.1 - STRIP).max(0);
    let screen = Area::sized(0, STRIP, size.0, tall);
    let mut left = vec![(shelves, WHOLE, screen)];
    while let Some((part, spot, room)) = left.pop() {
        match part {
            Shelves::Split(split) => {
                let bar = Bar::new((spot, room), split, size.1);
                let [first, second] = bar.sides();
                left.push((&split.second, 2 * spot + 1, second));
                left.push((&split.first, 2 * spot, first));
                bars.push(bar);
            },
            Shelves::Section(section) => {
                plots.push(Plot::new(section, (spot, room), size.1));
            },
        }
    }
    (plots, bars)
}

impl<'a> Plot<'a> {
    fn new(section: &'a Section, (spot, area): (u32, Area), tall: i32) -> Self {
        let (x0, y0, x1, y1) = area.bounds().unwrap_or_default();
        Self {
            inner: Area::new(x0 + SIDE, y0, x1 - SIDE, y1),
            lowest: y1 + 1 >= tall,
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
    /// The separator of `split`, at `spot`, in `room`, on a screen as `high` as
    /// given: what a part may measure down is of all of it, the strip too.
    fn new((spot, room): (u32, Area), split: &Split, high: i32) -> Self {
        let below = split.below;
        let (x, y, _, _) = room.bounds().unwrap_or_default();
        let (wide, tall) = room.size();
        let area = match below {
            false => Area::sized(x + split.part(wide), y, THICK, tall),
            true => Area::sized(x, y + split.part(tall), wide, THICK),
        };
        let (a, b) = split.leasts();
        let least = |least: i32| match below {
            true => least * (high - STRIP) / high.max(1),
            false => least,
        };
        Self {
            leasts: (least(a), least(b)),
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
        let (at, whole) = match self.below {
            false => (to.x - x, wide),
            true => (to.y - y, tall),
        };
        let (before, after) = match self.leasts {
            (a, b) if a + b <= whole => (a, b),
            (a, b) => {
                let part = whole * a / (a + b);
                (part, whole - part)
            },
        };
        let at = at.clamp(before, whole - after);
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
    fn a_separator_leaves_the_sections_nested_beside_it_their_room() {
        let size = (SIZE.1, SIZE.0);
        let mut shelves = Shelves::default();
        let drag = |shelves: &mut Shelves, x: i32| {
            let (_, bars) = plots(shelves, size);
            let share = bars[0].share(Point::new(x, 800));
            shelves.share(1, share);
        };
        shelves.divide(1, false);
        drag(&mut shelves, size.0);
        shelves.divide(2, false);
        drag(&mut shelves, 0);
        let (plots, _) = plots(&shelves, size);
        let narrow = plots
            .iter()
            .map(|plot| plot.area.size().0)
            .min();
        assert!(narrow >= Some(LEAST.0 - THICK), "{narrow:?}");
    }

    #[test]
    fn sections_and_separators_cover_all_below_the_strip_and_never_meet() {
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
                let tall = size.1 - STRIP;
                assert_eq!(all, i64::from(size.0) * i64::from(tall));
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
        let middle = (STRIP + SIZE.1) / 2;
        assert_eq!(bar.share(Point::new(0, middle)), 500);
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
