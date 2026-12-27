//! # Pages Module
//!
//! The library's pages: how the person divided each, and how far its
//! sections are scrolled. A page they divided only with the screen upright
//! follows that sideways, and the other way round: what is beside stays
//! beside and what is below stays below as long as every section has room
//! there, and otherwise as little as can be changes place. It is divided
//! anew each time it is shown, so it follows whatever becomes of the other,
//! until the person divides it that way too.

use stepanova_core::shelves::Filter;
use stepanova_core::shelves::PAGES;
use stepanova_core::shelves::Page;
use stepanova_core::shelves::Shelves;

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::HashMap;

use crate::library::grid::Grid;
use crate::library::plots::plots;

/* CONSTANTS */

/// How many documents are enough for a section to show, when what matters
/// is that none shows too few.
const ENOUGH: usize = 4;
/// The most separators tried both ways to make room.
const FLIPS: usize = 6;

/* API STRUCTURES */

/// The library's pages, one at least. They go by their numbers, from 1.
pub(crate) struct Pages {
    leaves: Vec<Leaf>,
}

/* STRUCTURES */

/// A page, and the first document each of its sections shows, by spot.
#[derive(Default)]
struct Leaf {
    skips: HashMap<u32, usize>,
    page: Page,
}

/* IMPLEMENTATIONS */

impl Default for Pages {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Pages {
    /// `pages`, or one page of all documents if there are none.
    pub(crate) fn new(pages: Vec<Page>) -> Self {
        let mut leaves: Vec<Leaf> = pages
            .into_iter()
            .map(|page| Leaf {
                page,
                ..Leaf::default()
            })
            .collect();
        if leaves.is_empty() {
            leaves.push(Leaf::default());
        }
        Self { leaves }
    }

    /// The pages, to keep.
    pub(crate) fn kept(&self) -> Vec<Page> {
        self.leaves
            .iter()
            .map(|leaf| leaf.page.clone())
            .collect()
    }

    /// How many there are.
    pub(crate) fn count(&self) -> usize {
        self.leaves.len()
    }

    /// Whether there may be another.
    pub(crate) fn grows(&self) -> bool {
        self.leaves.len() < PAGES
    }

    /// Whether a section of any shows the hidden documents.
    pub(crate) fn unhides(&self) -> bool {
        self.leaves
            .iter()
            .flat_map(|leaf| [false, true].map(|side| leaf.page.own(side)))
            .flatten()
            .any(|shelves| {
                let (plots, _) = plots(shelves, (0, 0));
                plots
                    .iter()
                    .any(|plot| plot.section.filter == Filter::Hidden)
            })
    }

    /// A section that shows spaces, with the screen `sideways` or upright, by
    /// its page and its spot there: one of page `n`, if that has one, or else
    /// the first of all.
    pub(crate) fn housing(
        &self,
        n: usize,
        sideways: bool,
    ) -> Option<(usize, u32)> {
        let on = |n: usize| {
            let page = &self.leaf(n)?.page;
            let (plots, _) = plots(page.base(sideways), (0, 0));
            let plot = plots
                .iter()
                .find(|plot| plot.section.filter.houses())?;
            Some((n, plot.spot))
        };
        on(n).or_else(|| (1..=self.count()).find_map(on))
    }

    /// Whether the person divided page `n` for a `size` screen, and for one
    /// the other way round.
    pub(crate) fn owns(&self, n: usize, size: (i32, i32)) -> (bool, bool) {
        self.leaf(n)
            .map_or((false, false), |leaf| {
                let own = |side| leaf.page.own(side).is_some();
                (own(sideways(size)), own(!sideways(size)))
            })
    }

    /// How page `n` is divided on a `size` screen.
    pub(crate) fn layout(
        &self,
        n: usize,
        size: (i32, i32),
    ) -> Cow<'_, Shelves> {
        let Some(leaf) = self.leaf(n) else {
            return Cow::Owned(Shelves::default());
        };
        match leaf.page.own(sideways(size)) {
            Some(shelves) => Cow::Borrowed(shelves),
            None => {
                let other = leaf.page.base(sideways(size));
                Cow::Owned(turned(other, size))
            },
        }
    }

    /// Divides page `n` as `shelves` on a `size` screen; the other way
    /// round it stays as it was.
    pub(crate) fn divide(
        &mut self,
        n: usize,
        size: (i32, i32),
        shelves: Shelves,
    ) {
        self.revise(n, |page| page.with(sideways(size), shelves));
    }

    /// Has page `n` follow, on a `size` screen, how it is divided the other
    /// way round.
    pub(crate) fn follow(&mut self, n: usize, size: (i32, i32)) {
        self.revise(n, |page| page.follow(sideways(size)));
    }

    /// What page `n` is called, blank if nothing.
    pub(crate) fn name(&self, n: usize) -> &str {
        self.leaf(n)
            .map_or("", |leaf| &leaf.page.name)
    }

    /// Calls page `n` `name`, where it was scrolled to staying so.
    pub(crate) fn rename(&mut self, n: usize, name: String) {
        if let Some(leaf) = self.leaf_mut(n) {
            leaf.page.name = name;
        }
    }

    /// Adds a page of all documents after the others.
    pub(crate) fn add(&mut self) {
        self.leaves.push(Leaf::default());
    }

    /// Removes page `n`, unless it is the only one.
    pub(crate) fn remove(&mut self, n: usize) {
        if self.leaf(n).is_some() && self.leaves.len() > 1 {
            self.leaves.remove(n - 1);
        }
    }

    /// Has pages `a` and `b` trade places.
    pub(crate) fn swap(&mut self, a: usize, b: usize) {
        if self.leaf(a).is_some() && self.leaf(b).is_some() {
            self.leaves.swap(a - 1, b - 1);
        }
    }

    /// The first document the section at `spot` of page `n` shows.
    pub(crate) fn skip(&self, n: usize, spot: u32) -> usize {
        self.leaf(n)
            .and_then(|leaf| leaf.skips.get(&spot))
            .copied()
            .unwrap_or_default()
    }

    /// Has the section at `spot` of page `n` show documents from `first`.
    pub(crate) fn scroll(&mut self, n: usize, spot: u32, first: usize) {
        if let Some(leaf) = self.leaf_mut(n) {
            leaf.skips.insert(spot, first);
        }
    }
}

/* Utilities for Pages */

impl Pages {
    fn leaf(&self, n: usize) -> Option<&Leaf> {
        self.leaves.get(n.checked_sub(1)?)
    }

    fn leaf_mut(&mut self, n: usize) -> Option<&mut Leaf> {
        self.leaves
            .get_mut(n.checked_sub(1)?)
    }

    /// Puts what `change` makes of page `n` in its place, seen from its
    /// first documents.
    fn revise(&mut self, n: usize, change: impl FnOnce(Page) -> Page) {
        if let Some(leaf) = self.leaf_mut(n) {
            *leaf = Leaf {
                page: change(leaf.page.clone()),
                ..Leaf::default()
            };
        }
    }
}

/// Whether a `size` screen is held sideways.
pub(crate) fn sideways(size: (i32, i32)) -> bool {
    size.0 > size.1
}

/// `shelves`, divided for a screen the other way round, for a `size` one:
/// as it is, if every section has room, but for separators that must move;
/// or else with some of what is beside put below, or the other way, so that
/// each section has room, the one that shows the fewest documents shows the
/// most, and the fewest separators turn, the inner before the outer.
fn turned(shelves: &Shelves, size: (i32, i32)) -> Shelves {
    let (_, bars) = plots(shelves, size);
    let mut spots: Vec<u32> = bars
        .iter()
        .map(|bar| bar.spot)
        .collect();
    spots.sort_unstable_by_key(|spot| Reverse(*spot));
    spots.truncate(FLIPS);
    let flipped = |flips: u32| {
        let mut page = shelves.clone();
        spots
            .iter()
            .enumerate()
            .filter(|(n, _)| flips >> n & 1 == 1)
            .for_each(|(_, spot)| page.flip(*spot));
        let roomy = page.fit(size);
        (page, roomy)
    };
    let (kept, roomy) = flipped(0);
    if roomy {
        return kept;
    }
    (1..1u32 << spots.len())
        .map(|flips| (flipped(flips), flips.count_ones()))
        .min_by_key(|((page, roomy), flips)| {
            let few = fewest(page, size).min(ENOUGH);
            (Reverse(*roomy), Reverse(few), *flips)
        })
        .map_or(kept, |((page, _), _)| page)
}

/// How many documents the section of `shelves` that shows the fewest has
/// room for on a `size` screen.
fn fewest(shelves: &Shelves, size: (i32, i32)) -> usize {
    let (plots, _) = plots(shelves, size);
    plots
        .iter()
        .map(|plot| {
            let (across, down) = Grid::of(plot).fits;
            across * down
        })
        .min()
        .unwrap_or_default()
}

#[cfg(test)]
mod test {
    use stepanova_core::shelves::WHOLE;
    use stepanova_ui::geom::Area;

    use super::*;

    const UPRIGHT: (i32, i32) = (1620, 2160);
    const SIDEWAYS: (i32, i32) = (2160, 1620);

    /// Which of the splits at `spots` have their second part below.
    fn below<const N: usize>(shelves: &Shelves, spots: [u32; N]) -> [bool; N] {
        let mut shelves = shelves.clone();
        spots.map(|spot| match shelves.at(spot) {
            Some(Shelves::Split(split)) => split.below,
            _ => panic!("no split at {spot}"),
        })
    }

    fn areas(shelves: &Shelves, size: (i32, i32)) -> Vec<Area> {
        let (plots, _) = plots(shelves, size);
        plots
            .iter()
            .map(|plot| plot.area)
            .collect()
    }

    #[test]
    fn a_page_keeps_its_arrangement_sideways_while_all_has_room() {
        let mut shelves = Shelves::default();
        shelves.divide(WHOLE, true);
        shelves.divide(3, false);
        shelves.share(WHOLE, 340);
        let sideways = turned(&shelves, SIDEWAYS);
        assert_eq!(below(&sideways, [1, 3]), [true, false]);
        let areas = areas(&sideways, SIDEWAYS);
        assert!(
            areas[0].size().1 >= 700,
            "a separator gives way: {areas:?}"
        );
        assert!(areas[1].size().1 >= 700, "{areas:?}");
    }

    #[test]
    fn what_has_no_room_beside_goes_below_for_the_most_documents() {
        let mut columns = Shelves::default();
        columns.divide(WHOLE, false);
        columns.divide(3, false);
        columns.share(WHOLE, 333);
        let upright = turned(&columns, UPRIGHT);
        assert_eq!(
            below(&upright, [1, 3]),
            [true, false],
            "one across the top, and two beside each other under it"
        );
        assert_eq!(fewest(&upright, UPRIGHT), ENOUGH);
        let mut quarters = Shelves::default();
        quarters.divide(WHOLE, true);
        quarters.divide(2, false);
        quarters.divide(3, false);
        let same = turned(&quarters, SIDEWAYS);
        assert_eq!(same, quarters);
    }

    #[test]
    fn more_sections_than_have_room_still_all_show_something() {
        let mut six = Shelves::default();
        six.divide(WHOLE, true);
        [2, 3]
            .into_iter()
            .for_each(|spot| {
                six.divide(spot, false);
                six.share(spot, 333);
                six.divide(2 * spot + 1, false);
            });
        let upright = turned(&six, UPRIGHT);
        let (plots, _) = plots(&upright, UPRIGHT);
        assert_eq!(plots.len(), 6);
        assert!(
            fewest(&upright, UPRIGHT) > 0,
            "{:?}",
            areas(&upright, UPRIGHT)
        );
    }

    #[test]
    fn a_page_follows_the_other_way_until_divided_this_way() {
        let mut pages = Pages::default();
        let mut shelves = Shelves::default();
        shelves.divide(WHOLE, true);
        pages.divide(1, UPRIGHT, shelves.clone());
        assert_eq!(*pages.layout(1, SIDEWAYS), shelves);
        assert_eq!(pages.owns(1, SIDEWAYS), (false, true));
        pages.scroll(1, 2, 4);
        assert_eq!(pages.skip(1, 2), 4, "and is scrolled as far");
        let mut wide = pages
            .layout(1, SIDEWAYS)
            .into_owned();
        wide.divide(2, false);
        pages.divide(1, SIDEWAYS, wide.clone());
        assert_eq!(
            *pages.layout(1, UPRIGHT),
            shelves,
            "upright stays"
        );
        assert_eq!(*pages.layout(1, SIDEWAYS), wide);
        pages.follow(1, SIDEWAYS);
        assert_eq!(*pages.layout(1, SIDEWAYS), shelves);
    }

    #[test]
    fn pages_are_added_traded_and_removed_but_for_the_last() {
        let mut pages = Pages::default();
        let mut shelves = Shelves::default();
        shelves.divide(WHOLE, true);
        pages.add();
        pages.divide(2, UPRIGHT, shelves.clone());
        pages.swap(1, 2);
        assert_eq!(*pages.layout(1, UPRIGHT), shelves);
        pages.swap(1, 3);
        assert_eq!(
            *pages.layout(1, UPRIGHT),
            shelves,
            "there is no third"
        );
        pages.remove(1);
        pages.remove(1);
        assert_eq!(pages.kept(), [Page::default()]);
        (1..PAGES).for_each(|_| pages.add());
        assert!(!pages.grows());
    }
}
