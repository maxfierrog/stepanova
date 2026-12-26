//! # Tree Module
//!
//! The card of spaces: all of the library's, each below the one it is in and
//! further right, a leaf of them at a time, on a card above what it was opened
//! from, for one to be chosen: where the documents of a multiselect go, or a
//! space that is moved. For documents a new one can be typed, too, which is in
//! the one chosen.

use std::collections::BTreeMap;
use std::hash::Hash;

use stepanova_core::config::own;
use stepanova_core::spaces::HOME;
use stepanova_core::spaces::LONG;
use stepanova_core::spaces::Spaces;
use stepanova_ui::geom::Area;
use stepanova_ui::keyboard::Key;
use stepanova_ui::keyboard::Typed;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::TITLE;
use stepanova_ui::widget;

use crate::library::foot::Foot;
use crate::library::foot::floor;
use crate::library::foot::turned;

/* CONSTANTS */

const WIDTH: i32 = 1060;
/// How far inside the card its rows keep.
const SIDE: i32 = 40;
/// How far down the card its rows start, and how far apart they are.
const TOP: (i32, i32) = (140, 76);
/// How tall what is under the rows is.
const FOOT: i32 = 116;
/// How far below the top of the screen the card keeps.
const CLEAR: i32 = 24;
/// The most rows a leaf has.
const ROWS: usize = 12;
/// How much further right a space is than the one it is in, and how many of
/// these it is at most.
const STEP: (i32, usize) = (48, 8);

/* ENUMERATIONS */

/// The widgets of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The space with this id.
    Space(u16),
    /// Shows the next leaf, or the one before.
    Turn(bool),
    /// A key of the keyboard.
    Key(Key),
    /// Everything outside the card.
    Outside,
    Close,
    /// Types a new one.
    New,
    /// The card itself.
    Card,
}

/// What came of a tap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Upshot {
    /// This space is chosen.
    Chosen(u16),
    Closed,
    /// Only the card changed.
    Drawn,
}

/* API STRUCTURES */

/// The card while it is open.
pub(crate) struct Tree {
    /// The spaces, with those typed here.
    pub(crate) spaces: Spaces,
    /// How many documents are in each, or deeper.
    counts: BTreeMap<u16, usize>,
    /// The one chosen, if one is.
    chosen: Option<u16>,
    typed: Option<String>,
    /// The id the next one typed has, if any can be.
    vacant: Option<u16>,
    typing: Typing,
    /// The space that is moved, if one is, which is not among those shown.
    moved: Option<u16>,
    leaf: usize,
}

/* IMPLEMENTATIONS */

impl Tree {
    /// The card of `spaces`, `chosen` chosen, `counts` documents in each, on
    /// a `size` screen, where new ones can be typed with ids from `vacant`.
    pub(crate) fn new(
        (spaces, counts): (Spaces, BTreeMap<u16, usize>),
        (chosen, vacant): (Option<u16>, Option<u16>),
        size: (i32, i32),
    ) -> Self {
        let mut tree = Self {
            typing: Typing::within(LONG),
            moved: None,
            typed: None,
            leaf: 0,
            chosen,
            spaces,
            vacant,
            counts,
        };
        tree.seek(size);
        tree
    }

    /// The card to move the space `id` with.
    pub(crate) fn moving(self, id: u16) -> Self {
        Self {
            moved: Some(id),
            vacant: None,
            ..self
        }
    }

    /// Applies a tap on widget `id` on a `size` screen.
    pub(crate) fn tap(&mut self, id: Id, size: (i32, i32)) -> Upshot {
        match id {
            Id::Key(key) => return self.press(key, size),
            Id::Space(id) => {
                self.chosen = Some(id);
                return Upshot::Chosen(id);
            },
            Id::Turn(next) => self.turn(next, size),
            Id::New => {
                self.typed = Some(String::new());
                self.typing.open(false);
            },
            Id::Close | Id::Outside => return Upshot::Closed,
            Id::Card => {},
        }
        Upshot::Drawn
    }

    /// Shows the next leaf on a `size` screen, or the one before, if there
    /// is one.
    pub(crate) fn turn(&mut self, next: bool, size: (i32, i32)) {
        let count = self.leaves(size).len();
        self.leaf = turned(self.leaf, count, next);
    }

    /// Adds the card on a `size` screen, and the keyboard while a name is
    /// typed.
    pub(crate) fn view(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        let id = Id::Card;
        let leaves = self.leaves(size);
        let leaf = self
            .leaf
            .min(leaves.len().saturating_sub(1));
        let rows = leaves.first().map_or(0, Vec::len);
        let low = self.vacant.is_some() || leaves.len() > 1;
        let foot = if low { FOOT } else { SIDE - 20 };
        let height = TOP.0 + rows as i32 * TOP.1 + foot;
        let bottom = floor(&self.typing, size);
        let (x, y) = ((size.0 - WIDTH) / 2, bottom - height);
        let card = Area::sized(x, y, WIDTH, height);
        widget::modal(scene, size, (Id::Outside, id), card);
        let title = Area::sized(x + SIDE, y + 30, WIDTH - 200, 53);
        widget::text(scene, id, title, "Spaces", TITLE, TEXT_PRIMARY);
        let close = (x + WIDTH - 24 - widget::CLOSE, y + 28);
        widget::close(scene, Id::Close, close);
        let rule = Area::sized(x + SIDE, y + 116, WIDTH - 2 * SIDE, 2);
        widget::divider(scene, id, rule);
        leaves
            .get(leaf)
            .into_iter()
            .flatten()
            .zip((0..).map(|n| y + TOP.0 + n * TOP.1))
            .for_each(|(id, y)| self.row(scene, (x + SIDE, y), *id));
        let typed = self.typed.as_deref();
        let foot = Foot {
            typed: typed.filter(|_| self.typing.up()),
            new: self
                .vacant
                .map(|_| (Id::New, "New space")),
            leaf: (leaf, leaves.len()),
            turn: Id::Turn,
            card: id,
        };
        let at = (x + SIDE, y + height - FOOT + 16);
        foot.view(scene, at, x + WIDTH - SIDE);
        self.typing
            .view(scene, size, "Add", Id::Key);
    }
}

/* Utilities for Tree */

impl Tree {
    /// Shows the leaf the space chosen is on, on a `size` screen.
    fn seek(&mut self, size: (i32, i32)) {
        let at = self
            .leaves(size)
            .iter()
            .position(|leaf| {
                self.chosen
                    .is_some_and(|id| leaf.contains(&id))
            });
        self.leaf = at.unwrap_or_default();
    }

    /// Applies `key` to the name being typed, on a `size` screen: once it is
    /// done, unless it is blank, there is a space called that within the one
    /// chosen, and it is chosen.
    fn press(&mut self, key: Key, size: (i32, i32)) -> Upshot {
        let Some(typed) = &mut self.typed else {
            return Upshot::Drawn;
        };
        if self.typing.press(key, typed) != Typed::Done {
            return Upshot::Drawn;
        }
        self.typing.rest();
        let typed = self
            .typed
            .take()
            .unwrap_or_default();
        let within = self.chosen.unwrap_or(HOME);
        let Some(id) = self
            .vacant
            .filter(|_| !typed.trim().is_empty())
        else {
            return Upshot::Drawn;
        };
        let name = self
            .spaces
            .called(id, &typed, within);
        self.spaces.seat(id, &name, within);
        self.vacant = id.checked_add(1).map(own);
        self.chosen = Some(id);
        self.seek(size);
        Upshot::Chosen(id)
    }

    /// The spaces of each leaf, with as many to a leaf as there is room for on
    /// a `size` screen.
    fn leaves(&self, size: (i32, i32)) -> Vec<Vec<u16>> {
        let deep = floor(&self.typing, size) - CLEAR - TOP.0 - FOOT;
        let most = usize::try_from(deep / TOP.1)
            .unwrap_or_default()
            .clamp(1, ROWS);
        let moved = self
            .moved
            .map(|id| self.spaces.below(id));
        let moved = moved.unwrap_or_default();
        let shown: Vec<u16> = self
            .spaces
            .below(HOME)
            .into_iter()
            .filter(|id| !moved.contains(id))
            .collect();
        shown
            .chunks(most)
            .map(<[u16]>::to_vec)
            .collect()
    }

    /// The row of the space `id`, from the left at `x` and `y`.
    fn row(&self, scene: &mut Scene<Id>, (x, y): (i32, i32), space: u16) {
        let id = Id::Space(space);
        let wide = WIDTH - 2 * SIDE;
        let field = Area::sized(x, y, wide, TOP.1 - 8);
        let chosen = self.chosen == Some(space);
        if chosen {
            widget::boxed(scene, id, field, LINE_STRONG);
        }
        let kind = if chosen { BODY_STRONG } else { BODY };
        let depth = self.spaces.path(space).len() - 1;
        let left = x + 24 + STEP.0 * depth.min(STEP.1) as i32;
        let count = self
            .counts
            .get(&space)
            .copied()
            .unwrap_or_default()
            .to_string();
        let side = widget::measure(&count, SMALL);
        let end = x + wide - 24;
        let name = Area::sized(left, y + 16, end - side - 24 - left, 36);
        let called = self.spaces.name(space);
        widget::text(scene, id, name, called, kind, TEXT_PRIMARY);
        let count_at = Area::sized(end - side, y + 18, side, 32);
        widget::text(scene, id, count_at, &count, SMALL, TEXT_SECONDARY);
        scene.target(id, field);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const SIZE: (i32, i32) = (1620, 2160);

    fn typed(tree: &mut Tree, text: &str) -> Upshot {
        tree.tap(Id::New, SIZE);
        text.chars().for_each(|c| {
            tree.tap(Id::Key(Key::Char(c)), SIZE);
        });
        tree.tap(Id::Key(Key::Action), SIZE)
    }

    fn tree(chosen: u16) -> Tree {
        let mut spaces = Spaces::default();
        spaces.seat(1, "Physics", HOME);
        spaces.seat(2, "Papers", 1);
        let all = (spaces, BTreeMap::from([(1, 12)]));
        Tree::new(all, (Some(chosen), Some(7)), SIZE)
    }

    #[test]
    fn a_new_space_is_in_the_one_chosen_and_is_chosen() {
        let mut tree = tree(1);
        assert_eq!(typed(&mut tree, "Rivers"), Upshot::Chosen(7));
        assert_eq!(tree.spaces.trail(7), "Physics / Rivers");
        assert_eq!(
            typed(&mut tree, "Lakes"),
            Upshot::Chosen(9),
            "odd"
        );
        assert_eq!(tree.spaces.trail(9), "Physics / Rivers / Lakes");
        assert_eq!(typed(&mut tree, " "), Upshot::Drawn);
        tree.tap(Id::Space(1), SIZE);
        typed(&mut tree, "papers");
        assert_eq!(tree.spaces.trail(11), "Physics / papers 2");
    }

    #[test]
    fn a_space_is_not_moved_into_itself() {
        let tree = tree(HOME).moving(1);
        assert_eq!(tree.leaves(SIZE), [[HOME]]);
    }

    #[test]
    fn many_spaces_go_on_leaves_that_stay_on_the_screen() {
        let mut spaces = Spaces::default();
        (1..40).for_each(|n| spaces.seat(n, &format!("Space {n}"), n / 3));
        let all = (spaces, BTreeMap::new());
        let mut tree = Tree::new(all, (Some(39), Some(40)), SIZE);
        assert!(tree.leaf > 0, "the one chosen is on view");
        [false, true]
            .into_iter()
            .for_each(|types| {
                if types {
                    tree.tap(Id::New, SIZE);
                }
                [SIZE, (SIZE.1, SIZE.0)]
                    .into_iter()
                    .for_each(|size| {
                        assert_eq!(tree.leaves(size).concat().len(), 40);
                        let mut scene: Scene<Id> = Scene::new();
                        tree.view(&mut scene, size);
                        let screen = Area::sized(0, 0, size.0, size.1);
                        scene
                            .nodes()
                            .iter()
                            .for_each(|node| {
                                let kept = node.area.clip(screen);
                                assert_eq!(kept, node.area, "{:?}", node.id);
                            });
                    });
            });
    }
}
