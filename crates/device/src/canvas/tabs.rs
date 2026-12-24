//! # Tabs Module
//!
//! Where the tabs of links go: each at the top right of what it belongs to,
//! moved as little as keeps it on the screen, off the tool panels, and off
//! the tabs placed before it.

use stepanova_ui::geom::Area;
use stepanova_ui::geom::Point;

use std::iter;

/* CONSTANTS */

/// The least room beside a tab.
const ROOM: i32 = 8;
/// How far from a tab what it must keep clear of may be.
const NEAR: i32 = 400;

/* IMPLEMENTATIONS */

/// Where tabs that would go to `wanted` go on a `size` screen, `taken`
/// already being used.
pub(super) fn placed(
    wanted: &[Area],
    size: (i32, i32),
    mut taken: Vec<Area>,
) -> Vec<Area> {
    wanted
        .iter()
        .map(|tab| {
            let at = free(*tab, size, &taken);
            taken.push(at);
            at
        })
        .collect()
}

/// The place nearest `tab` on a `size` screen that is clear of `taken`: in
/// line with it, or beside, over, or under what is in its way.
fn free(tab: Area, size: (i32, i32), taken: &[Area]) -> Area {
    let (w, h) = tab.size();
    let (x, y, ..) = tab.bounds().unwrap_or_default();
    let most = |span: i32, long: i32| (span - ROOM - long).max(ROOM);
    let (right, foot) = (most(size.0, w), most(size.1, h));
    let start = Point::new(x.clamp(ROOM, right), y.clamp(ROOM, foot));
    let near = tab.grow(NEAR);
    let ways: Vec<(i32, i32, i32, i32)> = taken
        .iter()
        .filter(|other| other.meets(near))
        .filter_map(Area::bounds)
        .collect();
    let clear = |at: &Point| {
        let round = Area::sized(at.x, at.y, w, h).grow(ROOM - 1);
        let met = taken
            .iter()
            .any(|other| other.meets(round));
        !met
    };
    let rows = || {
        let beside = ways
            .iter()
            .flat_map(|way| [way.1 - ROOM - h, way.3 + 1 + ROOM]);
        iter::once(start.y)
            .chain(beside)
            .filter(|y| (ROOM..=foot).contains(y))
    };
    let at = iter::once(start.x)
        .chain(
            ways.iter()
                .flat_map(|way| [way.0 - ROOM - w, way.2 + 1 + ROOM]),
        )
        .filter(|x| (ROOM..=right).contains(x))
        .flat_map(|x| rows().map(move |y| Point::new(x, y)))
        .filter(clear)
        .min_by(|a, b| {
            a.gap(start)
                .total_cmp(&b.gap(start))
        })
        .unwrap_or(start);
    Area::sized(at.x, at.y, w, h)
}

#[cfg(test)]
mod test {
    use super::*;

    const SIZE: (i32, i32) = (1620, 2160);

    #[test]
    fn tabs_stay_on_the_screen_and_apart() {
        let tab = |x, y| Area::sized(x, y, 54, 46);
        let panel = Area::sized(1540, 300, 80, 900);
        let wanted = [
            tab(1600, 100),
            tab(1590, 110),
            tab(1500, 500),
            tab(700, 700),
            tab(0, 900),
            tab(4, 900),
            tab(700, -20),
        ];
        let at = placed(&wanted, SIZE, vec![panel]);
        let screen = Area::sized(0, 0, SIZE.0, SIZE.1);
        at.iter()
            .enumerate()
            .for_each(|(n, tab)| {
                assert_eq!(tab.clip(screen), *tab, "{n} is on the screen");
                assert!(!tab.meets(panel), "{n} is off the panel");
                let met = at[n + 1..]
                    .iter()
                    .any(|other| other.meets(*tab));
                assert!(!met, "{n} is off the others");
            });
        assert_eq!(at[3], wanted[3], "one with room stays");
    }

    #[test]
    fn a_tab_under_a_wide_panel_drops_below_it() {
        let panel = Area::sized(300, 0, 1000, 68);
        let tab = Area::sized(900, 10, 54, 46);
        let at = placed(&[tab], SIZE, vec![panel]);
        assert_eq!(at[0], Area::sized(900, 76, 54, 46));
    }
}
