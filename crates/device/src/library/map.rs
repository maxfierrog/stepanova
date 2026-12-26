//! # Map Module
//!
//! The map of the library's spaces, in the middle of the screen: each a small
//! card joined to the one it is in, with how many documents are in it. It
//! shows where the person is, and takes them, or what they selected, to the
//! one they tap. If there is no room for all of them, those out of the way are
//! folded away, for a tap to unfold; what is still too much goes on leaves.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::hash::Hash;

use stepanova_core::spaces::HOME;
use stepanova_core::spaces::Spaces;
use stepanova_ui::bubble::branch::Branches;
use stepanova_ui::bubble::branch::CARD;
use stepanova_ui::bubble::laid::Laid;
use stepanova_ui::bubble::laid::Lit;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::TITLE;
use stepanova_ui::widget;

use crate::library::foot::Foot;
use crate::library::foot::middle;
use crate::library::foot::turned;

/* CONSTANTS */

const WIDTH: i32 = 1060;
/// How far inside the card its rows keep.
const SIDE: i32 = 40;
/// How far down the card its rows start, and how far apart they are.
const TOP: (i32, i32) = (140, 72);
/// How tall what is under the rows is: with the ways to other leaves, and
/// without.
const FOOT: (i32, i32) = (116, 28);
/// How far from the top and the bottom of the screen the card keeps.
const CLEAR: i32 = 80;
/// How many pixels the em is that the spaces are drawn in, and how far right
/// the first of them is.
const EM: f32 = 30.0;
const LEFT: i32 = 20;
/// How many spaces deep they go on moving right.
const DEEP: usize = 8;
/// How wide what unfolds a space is, at the end of its row.
const FOLD: i32 = 96;

/* ENUMERATIONS */

/// The widgets of the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The space with this id.
    Space(u16),
    /// Folds away what is within it, or unfolds that.
    Fold(u16),
    /// Shows the next leaf, or the one before.
    Turn(bool),
    /// Everything outside the map.
    Outside,
    Close,
    /// The map itself.
    Card,
}

/// What came of a tap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Upshot {
    /// This space is chosen.
    Chosen(u16),
    Closed,
    /// Only the map changed.
    Drawn,
}

/* API STRUCTURES */

/// The spaces of the library, and how many documents are in each, or deeper.
pub(crate) struct Stock<'a> {
    pub(crate) counts: BTreeMap<u16, usize>,
    pub(crate) spaces: &'a Spaces,
}

/// The map while it is open.
pub(crate) struct Map {
    /// The spaces that are to be moved, which so cannot be chosen; or none, if
    /// it is the person who goes somewhere.
    moving: Option<BTreeSet<u16>>,
    /// Those unfolded, if there is no room for them all.
    open: BTreeSet<u16>,
    /// Where the person is, or what is to be moved, if that is in one place.
    at: Option<u16>,
    leaf: usize,
}

/* IMPLEMENTATIONS */

impl Map {
    /// The map of `spaces`, for the person to go from `at` to another.
    pub(crate) fn new(spaces: &Spaces, at: Option<u16>) -> Self {
        let open = spaces.path(at.unwrap_or(HOME));
        Self {
            open: open.into_iter().collect(),
            moving: None,
            leaf: 0,
            at,
        }
    }

    /// The same, to move documents with, and the spaces `moving`.
    pub(crate) fn moving(self, moving: BTreeSet<u16>) -> Self {
        Self {
            moving: Some(moving),
            ..self
        }
    }

    /// Whether it is to move things with.
    pub(crate) fn moves(&self) -> bool {
        self.moving.is_some()
    }

    /// The same, open where the person is on a `size` screen.
    pub(crate) fn sought(self, stock: &Stock<'_>, size: (i32, i32)) -> Self {
        let leaves = self.leaves(stock, size);
        let at = leaves.iter().position(|leaf| {
            self.at
                .is_some_and(|at| leaf.contains(&at))
        });
        Self {
            leaf: at.unwrap_or_default(),
            ..self
        }
    }

    /// Applies a tap on widget `id` on a `size` screen.
    pub(crate) fn tap(
        &mut self,
        id: Id,
        stock: &Stock<'_>,
        size: (i32, i32),
    ) -> Upshot {
        match id {
            Id::Space(id) => return Upshot::Chosen(id),
            Id::Fold(id) => {
                if !self.open.remove(&id) {
                    self.open.insert(id);
                }
            },
            Id::Turn(next) => {
                let count = self.leaves(stock, size).len();
                self.leaf = turned(self.leaf, count, next);
            },
            Id::Close | Id::Outside => return Upshot::Closed,
            Id::Card => {},
        }
        Upshot::Drawn
    }

    /// Adds the map of `stock` in the middle of a `size` screen.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        stock: &Stock<'_>,
        size: (i32, i32),
    ) {
        let id = Id::Card;
        let leaves = self.leaves(stock, size);
        let leaf = self
            .leaf
            .min(leaves.len().saturating_sub(1));
        let rows = leaves.first().map_or(0, Vec::len) as i32;
        let foot = if leaves.len() > 1 { FOOT.0 } else { FOOT.1 };
        let height = TOP.0 + rows * TOP.1 + foot;
        let (x, y) = ((size.0 - WIDTH) / 2, middle(height, size.1));
        let card = Area::sized(x, y, WIDTH, height);
        widget::modal(scene, size, (Id::Outside, id), card);
        let title = Area::sized(x + SIDE, y + 30, WIDTH - 200, 53);
        let says = match self.moving {
            Some(_) => "Move to",
            None => "Go to",
        };
        widget::text(scene, id, title, says, TITLE, TEXT_PRIMARY);
        let close = (x + WIDTH - 24 - widget::CLOSE, y + 28);
        widget::close(scene, Id::Close, close);
        let rule = Area::sized(x + SIDE, y + 116, WIDTH - 2 * SIDE, 2);
        widget::divider(scene, id, rule);
        if let Some(shown) = leaves.get(leaf) {
            self.rows(scene, (x + SIDE, y + TOP.0), (stock, shown, size));
        }
        let foot = Foot {
            leaf: (leaf, leaves.len()),
            turn: Id::Turn,
            typed: None,
            new: None,
            card: id,
        };
        let at = (x + SIDE, y + height - FOOT.0 + 16);
        foot.view(scene, at, x + WIDTH - SIDE);
    }
}

/* Utilities for Map */

impl Map {
    /// How many rows there is room for on a `size` screen.
    fn most(size: (i32, i32)) -> usize {
        let deep = size.1 - 2 * CLEAR - TOP.0 - FOOT.0;
        usize::try_from(deep / TOP.1)
            .unwrap_or_default()
            .max(1)
    }

    /// The spaces there are to choose from, each after the one it is in.
    fn all(&self, stock: &Stock<'_>) -> Vec<u16> {
        let moving = self.moving.iter().flatten();
        let out: BTreeSet<u16> = moving
            .flat_map(|id| stock.spaces.below(*id))
            .collect();
        stock
            .spaces
            .below(HOME)
            .into_iter()
            .filter(|id| !out.contains(id))
            .collect()
    }

    /// Whether some of them are folded away on a `size` screen.
    fn folds(&self, stock: &Stock<'_>, size: (i32, i32)) -> bool {
        self.all(stock).len() > Self::most(size)
    }

    /// The spaces of each leaf on a `size` screen.
    fn leaves(&self, stock: &Stock<'_>, size: (i32, i32)) -> Vec<Vec<u16>> {
        let folds = self.folds(stock, size);
        let shown: Vec<u16> = self
            .all(stock)
            .into_iter()
            .filter(|id| {
                let mut path = stock.spaces.path(*id);
                path.pop();
                !folds
                    || path
                        .iter()
                        .all(|id| self.open.contains(id))
            })
            .collect();
        shown
            .chunks(Self::most(size))
            .map(<[u16]>::to_vec)
            .collect()
    }

    /// Adds the rows of the spaces `shown`, from the left at `x` and `y`.
    fn rows(
        &self,
        scene: &mut Scene<Id>,
        (x, y): (i32, i32),
        (stock, shown, size): (&Stock<'_>, &[u16], (i32, i32)),
    ) {
        let folds = self.folds(stock, size);
        let mut branches = Branches::new(EM);
        let mut laid = Laid::default();
        let drop = (TOP.1 as f32 - CARD.1 * EM) / 2.0;
        let names: Vec<(u16, i32)> = shown
            .iter()
            .zip(0..)
            .map(|(id, n)| {
                let depth = stock.spaces.path(*id).len() - 1;
                let count = stock.counts.get(id).copied();
                let own = (count.unwrap_or_default(), Lit::Is);
                let y = (n * TOP.1) as f32 + drop;
                let at = (depth.min(DEEP), y);
                (*id, branches.add(&mut laid, at, own) as i32)
            })
            .collect();
        names
            .iter()
            .zip(0..)
            .for_each(|((id, left), n)| {
                let y = y + n * TOP.1;
                let row = (*id, x + LEFT + left, y);
                self.row(scene, (x, row), (stock, folds));
            });
        laid.show(scene, Id::Card, (x + LEFT, y));
    }

    /// Adds the row of the space `id` at `x`, its top at `y`, its name from
    /// `left` on, with what folds it if it `folds` and has any within it.
    fn row(
        &self,
        scene: &mut Scene<Id>,
        (x, (space, left, y)): (i32, (u16, i32, i32)),
        (stock, folds): (&Stock<'_>, bool),
    ) {
        let id = Id::Space(space);
        let wide = WIDTH - 2 * SIDE;
        let field = Area::sized(x, y + 2, wide, TOP.1 - 4);
        let here = self.at == Some(space);
        if here {
            widget::boxed(scene, id, field, LINE_STRONG);
        }
        let kind = if here { BODY_STRONG } else { BODY };
        let count = stock.counts.get(&space);
        let count = count.map_or(String::new(), usize::to_string);
        let side = widget::measure(&count, SMALL);
        let name = stock.spaces.name(space);
        let room = x + wide - FOLD - side - 24 - left;
        let own = widget::measure(name, kind).min(room);
        let words = Area::sized(left, y + 18, own, 36);
        widget::text(scene, id, words, name, kind, TEXT_PRIMARY);
        if side > 0 {
            let at = Area::sized(left + own + 20, y + 20, side, 32);
            widget::text(scene, id, at, &count, SMALL, TEXT_SECONDARY);
        }
        scene.target(id, field);
        if folds
            && !stock
                .spaces
                .within(space)
                .is_empty()
        {
            self.fold(scene, space, (x + wide - FOLD, y));
        }
    }

    /// Adds, at `x` and `y`, what folds the space `id`, or unfolds it.
    fn fold(&self, scene: &mut Scene<Id>, space: u16, (x, y): (i32, i32)) {
        let id = Id::Fold(space);
        let icon = match self.open.contains(&space) {
            true => Icon::Next,
            false => Icon::Right,
        };
        let look = Look::Icon {
            color: ICON_DEFAULT,
            icon,
        };
        let at = Area::sized(x + (FOLD - 40) / 2, y + 16, 40, 40);
        scene.push(id, at, look);
        scene.target(id, Area::sized(x, y, FOLD, TOP.1));
        scene.run(id);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const SIZE: (i32, i32) = (1620, 2160);

    fn stock(spaces: &Spaces) -> Stock<'_> {
        Stock {
            counts: BTreeMap::from([(HOME, 12)]),
            spaces,
        }
    }

    #[test]
    fn a_space_is_not_moved_into_itself() {
        let mut spaces = Spaces::default();
        spaces.seat(1, "Physics", HOME);
        spaces.seat(2, "Papers", 1);
        spaces.seat(3, "Math", HOME);
        let map = Map::new(&spaces, Some(HOME));
        assert_eq!(
            map.leaves(&stock(&spaces), SIZE),
            [[HOME, 3, 1, 2]]
        );
        let map = map.moving(BTreeSet::from([1]));
        assert_eq!(map.leaves(&stock(&spaces), SIZE), [[HOME, 3]]);
    }

    #[test]
    fn many_spaces_are_folded_but_for_those_on_the_way() {
        let mut spaces = Spaces::default();
        (1..60).for_each(|n| spaces.seat(n, &format!("Space {n}"), n / 5));
        let stock = stock(&spaces);
        let mut map = Map::new(&spaces, Some(27)).sought(&stock, SIZE);
        let shown = |map: &Map| map.leaves(&stock, SIZE).concat();
        [HOME, 1, 5, 25, 27]
            .iter()
            .for_each(|id| assert!(shown(&map).contains(id), "{id}"));
        assert!(!shown(&map).contains(&10), "out of the way");
        assert_eq!(map.tap(Id::Fold(2), &stock, SIZE), Upshot::Drawn);
        assert!(shown(&map).contains(&10), "unfolded");
        map.tap(Id::Fold(HOME), &stock, SIZE);
        assert_eq!(shown(&map), [HOME]);
    }

    #[test]
    fn it_stays_on_the_screen_and_every_space_can_be_come_to() {
        let mut spaces = Spaces::default();
        (1..60).for_each(|n| spaces.seat(n, &format!("Space {n}"), HOME));
        let stock = stock(&spaces);
        [SIZE, (SIZE.1, SIZE.0)]
            .into_iter()
            .for_each(|size| {
                let mut map = Map::new(&spaces, Some(HOME));
                assert_eq!(
                    map.leaves(&stock, size)
                        .concat()
                        .len(),
                    60
                );
                let mut scene: Scene<Id> = Scene::new();
                map.tap(Id::Turn(true), &stock, size);
                assert_eq!(map.leaf, 1);
                map.view(&mut scene, &stock, size);
                let screen = Area::sized(0, 0, size.0, size.1);
                scene
                    .nodes()
                    .iter()
                    .for_each(|node| {
                        let kept = node.area.clip(screen);
                        assert_eq!(kept, node.area, "{:?}", node.id);
                    });
            });
    }
}
