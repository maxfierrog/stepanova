//! # Map Module
//!
//! The map of the library's spaces, in the middle of the screen: each a folder
//! joined to the one it is in, with how many documents are in it. The one the
//! person is in is bold, and a tap on another takes them there, or what they
//! selected. If there is no room for all of them, it is open down the way to
//! where they are, and further as far as it goes; what is left out is a tap on
//! a chevron away, which makes it the map of that space alone.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::hash::Hash;
use std::iter;

use stepanova_core::spaces::HOME;
use stepanova_core::spaces::Spaces;
use stepanova_ui::bubble::branch::Branches;
use stepanova_ui::bubble::branch::STEP;
use stepanova_ui::bubble::branch::TALL;
use stepanova_ui::bubble::branch::name;
use stepanova_ui::bubble::laid::Laid;
use stepanova_ui::bubble::laid::Lit;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::TITLE;
use stepanova_ui::widget;

use crate::library::foot::Foot;
use crate::library::foot::middle;
use crate::library::foot::turned;

/* CONSTANTS */

/// The least the card is wide.
const WIDTH: i32 = 720;
/// How far inside the card its rows keep.
const SIDE: i32 = 40;
/// How far down the card its rows start, and how far apart they are.
const TOP: (i32, i32) = (140, 72);
/// How tall what is under the rows is: with the ways to other leaves, and
/// without.
const FOOT: (i32, i32) = (116, 28);
/// How far from the sides of the screen the card keeps.
const CLEAR: i32 = 80;
/// How many pixels the em is that the spaces are drawn in, and how far right
/// the first of them is.
const EM: f32 = 30.0;
const LEFT: i32 = 20;
/// How much room the deepest space keeps for its name.
const NAME: i32 = 560;
/// The gaps from the name of a space to its count, and after that.
const GAP: (i32, i32) = (20, 24);
/// How wide the chevron of a space is, at the end of its row.
const INTO: i32 = 88;

/* ENUMERATIONS */

/// The widgets of the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The space with this id.
    Space(u16),
    /// Makes it the map of this space alone.
    Into(u16),
    /// Shows the next leaf, or the one before.
    Turn(bool),
    /// Everything outside the map.
    Outside,
    Close,
    /// Makes it the map of the space around the one it is of.
    Out,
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
    leaf: usize,
    /// The space it is of.
    top: u16,
    /// Where the person is, or what is to be moved, if that is in one place.
    at: Option<u16>,
}

/* STRUCTURES */

/// A space on the map: how deep it is, and whether there are more within it
/// than show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    depth: usize,
    more: bool,
    id: u16,
}

/* IMPLEMENTATIONS */

impl Map {
    /// The map of the library, for the person to go from `at` to another space.
    pub(crate) fn new(at: Option<u16>) -> Self {
        Self {
            moving: None,
            top: HOME,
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

    /// The same, of as much of the library as shows where the person is on a
    /// `size` screen.
    pub(crate) fn sought(self, stock: &Stock<'_>, size: (i32, i32)) -> Self {
        let Some(at) = self.at else {
            return self;
        };
        let way = stock.spaces.path(at);
        let found = way.into_iter().find_map(|top| {
            let map = Self {
                moving: self.moving.clone(),
                top,
                ..self
            };
            let leaf = map.leaf_of(at, stock, size)?;
            Some(Self { leaf, ..map })
        });
        found.unwrap_or(self)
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
            Id::Into(id) => (self.top, self.leaf) = (id, 0),
            Id::Turn(next) => {
                let count = self.leaves(stock, size).len();
                self.leaf = turned(self.leaf, count, next);
            },
            Id::Out => {
                let from = self.top;
                self.top = stock.spaces.around(from);
                let leaf = self.leaf_of(from, stock, size);
                self.leaf = leaf.unwrap_or_default();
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
        let rows = leaves.first().map_or(0, Vec::len);
        let rows = (rows + usize::from(self.top != HOME)) as i32;
        let foot = if leaves.len() > 1 { FOOT.0 } else { FOOT.1 };
        let height = TOP.0 + rows * TOP.1 + foot;
        let wide = Self::wide(stock, size);
        let (x, y) = ((size.0 - wide) / 2, middle(height, size.1));
        let card = Area::sized(x, y, wide, height);
        widget::modal(scene, size, (Id::Outside, id), card);
        let title = Area::sized(x + SIDE, y + 30, wide - 200, 53);
        let says = match self.moving {
            Some(_) => "Move to",
            None => "Go to",
        };
        widget::text(scene, id, title, says, TITLE, TEXT_PRIMARY);
        let close = (x + wide - 24 - widget::CLOSE, y + 28);
        widget::close(scene, Id::Close, close);
        let inner = wide - 2 * SIDE;
        let rule = Area::sized(x + SIDE, y + 116, inner, 2);
        widget::divider(scene, id, rule);
        let field = Area::sized(x + SIDE, y + TOP.0, inner, TOP.1);
        let field = match self.top {
            HOME => field,
            _ => self.out(scene, stock, field),
        };
        if let Some(shown) = leaves.get(leaf) {
            self.rows(scene, field, (stock, shown));
        }
        let foot = Foot {
            leaf: (leaf, leaves.len()),
            turn: Id::Turn,
            typed: None,
            new: None,
            card: id,
        };
        let at = (x + SIDE, y + height - FOOT.0 + 16);
        foot.view(scene, at, x + wide - SIDE);
    }
}

/* Utilities for Map */

impl Map {
    /// How many rows there is room for on a `size` screen, and how many spaces
    /// deep they go.
    fn most(&self, size: (i32, i32)) -> (usize, usize) {
        let tall = size.1 - 2 * CLEAR - TOP.0 - FOOT.0;
        let wide = size.0 - 2 * (CLEAR + SIDE) - LEFT - NAME;
        let up = usize::from(self.top != HOME);
        let rows = usize::try_from(tall / TOP.1).unwrap_or_default();
        let deep = (wide as f32 / (STEP * EM)) as usize;
        (rows.saturating_sub(up).max(2), deep.max(1))
    }

    /// How wide the card is on a `size` screen: as wide as all it ever shows
    /// needs, to stay so while it is open.
    fn wide(stock: &Stock<'_>, size: (i32, i32)) -> i32 {
        let spaces = stock.spaces;
        let (_, deep) = Self::new(None).most(size);
        let wide = spaces
            .below(HOME)
            .into_iter()
            .map(|id| {
                let depth = spaces.path(id).len() - 1;
                let left = name(depth.min(deep), EM) as i32;
                let name = widget::measure(spaces.name(id), BODY_STRONG);
                let count = widget::measure(&stock.count(id), SMALL);
                LEFT + left + name + GAP.0 + count + GAP.1 + INTO
            });
        let wide = wide.max().unwrap_or_default() + 2 * SIDE;
        wide.max(WIDTH)
            .min(size.0 - 2 * CLEAR)
    }

    /// The spaces right within `id` that there are to choose from.
    fn within(&self, id: u16, stock: &Stock<'_>) -> Vec<u16> {
        let within = stock.spaces.within(id).into_iter();
        let moving = |id: &u16| {
            self.moving
                .as_ref()
                .is_some_and(|moving| moving.contains(id))
        };
        within
            .map(|space| space.id)
            .filter(|id| !moving(id))
            .collect()
    }

    /// The rows of each leaf on a `size` screen: the space the map is of and
    /// those right within it, a part of them on each if there is no room for
    /// all; and if there is, what is within those too, nearest to the top
    /// first, but the way to where the person is before all.
    fn leaves(&self, stock: &Stock<'_>, size: (i32, i32)) -> Vec<Vec<Row>> {
        let (most, deep) = self.most(size);
        let first = self.within(self.top, stock);
        if first.len() < most {
            let open = self.opened(stock, (most, deep));
            return vec![self.tree((self.top, 0), &open, stock)];
        }
        let none = BTreeSet::new();
        let top = Row {
            more: false,
            id: self.top,
            depth: 0,
        };
        first
            .chunks(most - 1)
            .map(|some| {
                let some = some
                    .iter()
                    .flat_map(|id| self.tree((*id, 1), &none, stock));
                iter::once(top)
                    .chain(some)
                    .collect()
            })
            .collect()
    }

    /// The spaces open where there is room for `most` rows and for spaces
    /// `deep` deep.
    fn opened(
        &self,
        stock: &Stock<'_>,
        (most, deep): (usize, usize),
    ) -> BTreeSet<u16> {
        let spaces = stock.spaces;
        let depth = |id: &u16| spaces.path(*id).len();
        let top = depth(&self.top);
        let mut all = spaces.below(self.top);
        let way = self.at.map(|at| spaces.path(at));
        let way = way.unwrap_or_default();
        all.sort_by_key(|id| (!way.contains(id), depth(id)));
        let (open, _) = all.iter().fold(
            (BTreeSet::new(), 1),
            |(mut open, rows): (BTreeSet<u16>, usize), id| {
                let within = self.within(*id, stock).len();
                let reached =
                    *id == self.top || open.contains(&spaces.around(*id));
                let fits = depth(id) - top < deep && rows + within <= most;
                match reached && fits {
                    true => {
                        open.insert(*id);
                        (open, rows + within)
                    },
                    false => (open, rows),
                }
            },
        );
        open
    }

    /// The rows of the space `id`, `depth` deep, and of all within it that
    /// shows with the spaces `open`.
    fn tree(
        &self,
        (id, depth): (u16, usize),
        open: &BTreeSet<u16>,
        stock: &Stock<'_>,
    ) -> Vec<Row> {
        let within = self.within(id, stock);
        let shows = open.contains(&id);
        let more = !shows && !within.is_empty();
        let below = within
            .into_iter()
            .filter(|_| shows)
            .flat_map(|id| self.tree((id, depth + 1), open, stock));
        iter::once(Row { depth, more, id })
            .chain(below)
            .collect()
    }

    /// The leaf the space `id` shows on.
    fn leaf_of(
        &self,
        id: u16,
        stock: &Stock<'_>,
        size: (i32, i32),
    ) -> Option<usize> {
        self.leaves(stock, size)
            .iter()
            .position(|rows| rows.iter().any(|row| row.id == id))
    }

    /// Adds, in `field`, the way back to the space around the one it is of:
    /// the room of the row after it.
    fn out(
        &self,
        scene: &mut Scene<Id>,
        stock: &Stock<'_>,
        field: Area,
    ) -> Area {
        let id = Id::Out;
        let (x, y, right, _) = field.bounds().unwrap_or_default();
        let left = LEFT + name(0, EM) as i32;
        let look = Look::Icon {
            color: ICON_DEFAULT,
            icon: Icon::Left,
        };
        scene.push(id, Area::sized(x + LEFT, y + 14, 44, 44), look);
        let around = stock.spaces.around(self.top);
        let words = Area::new(x + left, y + 18, right, y + 54);
        let says = stock.spaces.name(around);
        widget::text(scene, id, words, says, BODY, TEXT_SECONDARY);
        scene.target(id, field);
        field.shift(0, TOP.1)
    }

    /// Adds the rows `shown`, the first in `field`.
    fn rows(
        &self,
        scene: &mut Scene<Id>,
        field: Area,
        (stock, shown): (&Stock<'_>, &[Row]),
    ) {
        let (x, y, _, _) = field.bounds().unwrap_or_default();
        let mut branches = Branches::new(EM);
        let mut laid = Laid::default();
        let drop = (TOP.1 as f32 - TALL * EM) / 2.0;
        shown
            .iter()
            .zip(0..)
            .for_each(|(row, n)| {
                let down = n * TOP.1;
                let at = (row.depth, down as f32 + drop);
                let left = branches.add(&mut laid, (row.id, at), Lit::Is);
                let left = LEFT + left as i32;
                self.row(scene, (field.shift(0, down), left), (stock, row));
            });
        laid.show(scene, Id::Card, (x + LEFT, y));
    }

    /// Adds `row` in `field`, its name as far in as `left`, with what makes
    /// it the map of that space if there is more within it.
    fn row(
        &self,
        scene: &mut Scene<Id>,
        (field, left): (Area, i32),
        (stock, row): (&Stock<'_>, &Row),
    ) {
        let id = Id::Space(row.id);
        let (x, y, right, _) = field.bounds().unwrap_or_default();
        let kind = match self.at == Some(row.id) {
            true => BODY_STRONG,
            false => BODY,
        };
        let count = stock.count(row.id);
        let side = widget::measure(&count, SMALL);
        let name = stock.spaces.name(row.id);
        let left = x + left;
        let room = right - INTO - GAP.1 - side - GAP.0 - left;
        let own = widget::measure(name, kind).min(room);
        let words = Area::sized(left, y + 18, own, 36);
        widget::text(scene, id, words, name, kind, TEXT_PRIMARY);
        if side > 0 {
            let at = Area::sized(left + own + GAP.0, y + 20, side, 32);
            widget::text(scene, id, at, &count, SMALL, TEXT_SECONDARY);
        }
        scene.target(id, field);
        if row.more {
            let id = Id::Into(row.id);
            let look = Look::Icon {
                color: ICON_DEFAULT,
                icon: Icon::Right,
            };
            scene.push(id, Area::sized(right - 48, y + 16, 40, 40), look);
            scene.target(id, Area::sized(right - INTO, y, INTO, TOP.1));
        }
    }
}

impl Stock<'_> {
    /// How many documents are in the space `id`, in words, if any are.
    fn count(&self, id: u16) -> String {
        let count = self.counts.get(&id);
        count.map_or(String::new(), usize::to_string)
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

    /// The spaces on each leaf of `map`.
    fn shown(map: &Map, spaces: &Spaces, size: (i32, i32)) -> Vec<Vec<u16>> {
        map.leaves(&stock(spaces), size)
            .into_iter()
            .map(|rows| {
                rows.iter()
                    .map(|row| row.id)
                    .collect()
            })
            .collect()
    }

    /// Fails if `map` has anything off a `size` screen.
    fn kept(map: &Map, spaces: &Spaces, size: (i32, i32)) {
        let mut scene: Scene<Id> = Scene::new();
        map.view(&mut scene, &stock(spaces), size);
        let screen = Area::sized(0, 0, size.0, size.1);
        scene
            .nodes()
            .iter()
            .for_each(|node| {
                assert_eq!(node.area.clip(screen), node.area, "{:?}", node.id);
            });
    }

    #[test]
    fn a_space_is_not_moved_into_itself() {
        let mut spaces = Spaces::default();
        spaces.seat(1, "Physics", HOME);
        spaces.seat(2, "Papers", 1);
        spaces.seat(3, "Math", HOME);
        let map = Map::new(Some(HOME));
        assert_eq!(shown(&map, &spaces, SIZE), [[HOME, 3, 1, 2]]);
        let map = map.moving(BTreeSet::from([1]));
        assert_eq!(shown(&map, &spaces, SIZE), [[HOME, 3]]);
    }

    #[test]
    fn a_map_too_tall_is_open_down_the_way_and_a_tap_away_elsewhere() {
        let mut spaces = Spaces::default();
        (1..60).for_each(|n| spaces.seat(n, &format!("Space {n}"), n / 5));
        let mut map = Map::new(Some(27)).sought(&stock(&spaces), SIZE);
        let seen = |map: &Map| shown(map, &spaces, SIZE).concat();
        [HOME, 1, 5, 25, 27]
            .iter()
            .for_each(|id| assert!(seen(&map).contains(id), "{id}"));
        assert!(seen(&map).len() <= map.most(SIZE).0);
        let leaves = map.leaves(&stock(&spaces), SIZE);
        let mut rows = leaves.iter().flatten();
        let shut = rows
            .find(|row| row.more)
            .unwrap()
            .id;
        map.tap(Id::Into(shut), &stock(&spaces), SIZE);
        assert_eq!(seen(&map), spaces.below(shut));
        kept(&map, &spaces, SIZE);
        map.tap(Id::Out, &stock(&spaces), SIZE);
        assert_eq!(map.top, spaces.around(shut));
        assert!(seen(&map).contains(&shut));
    }

    #[test]
    fn a_map_too_deep_starts_where_the_person_is_seen() {
        let mut spaces = Spaces::default();
        let name = "A space with quite a long name to it now";
        (1..40).for_each(|n| spaces.seat(n, name, n - 1));
        [SIZE, (SIZE.1, SIZE.0)]
            .into_iter()
            .for_each(|size| {
                let map = Map::new(Some(HOME)).sought(&stock(&spaces), size);
                assert_eq!(map.top, HOME);
                kept(&map, &spaces, size);
                let map = Map::new(Some(39)).sought(&stock(&spaces), size);
                assert!(shown(&map, &spaces, size)[0].contains(&39));
                assert_ne!(map.top, HOME);
                kept(&map, &spaces, size);
            });
    }

    #[test]
    fn many_right_within_one_go_on_leaves() {
        let mut spaces = Spaces::default();
        (1..60).for_each(|n| spaces.seat(n, &format!("Space {n:02}"), HOME));
        [SIZE, (SIZE.1, SIZE.0)]
            .into_iter()
            .for_each(|size| {
                let map = Map::new(Some(59)).sought(&stock(&spaces), size);
                let leaves = shown(&map, &spaces, size);
                assert!(leaves[map.leaf].contains(&59), "where they are");
                assert!(
                    leaves
                        .iter()
                        .all(|leaf| leaf[0] == HOME)
                );
                let all: BTreeSet<u16> = leaves
                    .concat()
                    .into_iter()
                    .collect();
                assert_eq!(all.len(), 60);
                kept(&map, &spaces, size);
            });
    }
}
