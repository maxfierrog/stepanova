//! # Tags Module
//!
//! The tags card: the library's tags as chips, a leaf of them at a time, on
//! a card above what it was opened from. Over a multiselect it says which
//! tags all the documents chosen have, and puts one on or takes it off as
//! its chip is tapped; there a new one can be typed, too. Over a section
//! being arranged it says which one the section shows, and a tap chooses
//! another. The tags that are on when it opens come first, then those most
//! documents have, and they stay where they are while it is open.

use std::hash::Hash;

use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::keyboard::Key;
use crate::ui::keyboard::Typed;
use crate::ui::keyboard::Typing;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::ICON_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::widget;

/* CONSTANTS */

const WIDTH: i32 = 1060;
/// How far inside the card its chips keep.
const SIDE: i32 = 40;
/// How far down the card its chips start, and how far apart their rows are.
const TOP: (i32, i32) = (150, 84);
/// How tall what is under the chips is.
const FOOT: i32 = 116;
/// How far above the foot of the screen, or the keyboard, the card ends.
const CLEAR: (i32, i32) = (140, 24);
/// The most rows of chips a leaf has.
const ROWS: usize = 8;
/// The widest a chip is.
const WIDEST: i32 = 480;

/* ENUMERATIONS */

/// The widgets of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The tag of this number.
    Tag(usize),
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
    /// This tag is to be on, or off.
    Tag(String, bool),
    Closed,
    /// Only the card changed.
    Drawn,
}

/* API STRUCTURES */

/// The card while it is open: every tag, with whether it is on, the leaf on
/// view, and what is typed, if anything is.
pub(crate) struct Tags {
    tags: Vec<(String, bool)>,
    typed: Option<String>,
    typing: Typing,
    leaf: usize,
    adds: bool,
}

/* IMPLEMENTATIONS */

impl Tags {
    /// The card of `tags`, each on or off, where a new one can be typed if
    /// `adds`.
    pub(crate) fn new(mut tags: Vec<(String, bool)>, adds: bool) -> Self {
        tags.sort_by_key(|(_, on)| !on);
        let mut card = Self {
            typing: Typing::default(),
            typed: None,
            leaf: 0,
            adds,
            tags,
        };
        if adds && card.tags.is_empty() {
            card.begin();
        }
        card
    }

    /// Applies a tap on widget `id` on a `size` screen.
    pub(crate) fn tap(&mut self, id: Id, size: (i32, i32)) -> Upshot {
        match id {
            Id::Key(key) => return self.press(key),
            Id::Tag(n) => {
                let Some((tag, on)) = self.tags.get_mut(n) else {
                    return Upshot::Drawn;
                };
                *on ^= true;
                return Upshot::Tag(tag.clone(), *on);
            },
            Id::Turn(next) => self.turn(next, size),
            Id::New => self.begin(),
            Id::Close | Id::Outside => return Upshot::Closed,
            Id::Card => {},
        }
        Upshot::Drawn
    }

    /// Shows the next leaf on a `size` screen, or the one before, if there
    /// is one.
    pub(crate) fn turn(&mut self, next: bool, size: (i32, i32)) {
        let last = self
            .leaves(size)
            .len()
            .saturating_sub(1);
        self.leaf = match next {
            true => (self.leaf + 1).min(last),
            false => self
                .leaf
                .min(last)
                .saturating_sub(1),
        };
    }

    /// Adds the card on a `size` screen, and the keyboard while a tag is
    /// typed.
    pub(crate) fn view<I>(&self, scene: &mut Scene<I>, size: (i32, i32))
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        let id = I::from(Id::Card);
        let leaves = self.leaves(size);
        let leaf = self
            .leaf
            .min(leaves.len().saturating_sub(1));
        let rows = leaves
            .iter()
            .map(Vec::len)
            .max()
            .unwrap_or_default();
        let low = self.typing.up() || self.adds || leaves.len() > 1;
        let foot = if low { FOOT } else { SIDE - 20 };
        let height = TOP.0 + rows as i32 * TOP.1 + foot;
        let (x, y) = ((size.0 - WIDTH) / 2, self.floor(size) - height);
        let card = Area::sized(x, y, WIDTH, height);
        widget::modal(scene, size, (Id::Outside.into(), id), card);
        let title = Area::sized(x + SIDE, y + 30, WIDTH - 200, 53);
        widget::text(scene, id, title, "Tags", TITLE, TEXT_PRIMARY);
        let close = (x + WIDTH - 24 - widget::CLOSE, y + 28);
        widget::close(scene, Id::Close.into(), close);
        let rule = Area::sized(x + SIDE, y + 116, WIDTH - 2 * SIDE, 2);
        widget::divider(scene, id, rule);
        leaves
            .get(leaf)
            .into_iter()
            .flatten()
            .zip((0..).map(|n| y + TOP.0 + n * TOP.1))
            .for_each(|(row, y)| self.row(scene, (x + SIDE, y), row));
        self.foot(
            scene,
            (x + SIDE, y + height - FOOT + 16),
            (leaf, leaves.len()),
        );
        let key = |key| I::from(Id::Key(key));
        self.typing
            .view(scene, size, "Add", key);
    }
}

/* Utilities for Tags */

impl Tags {
    fn begin(&mut self) {
        self.typed = Some(String::new());
        self.typing.open(false);
    }

    /// Applies `key` to the tag being typed: once it is done, unless it is
    /// blank, it is on, and is among the others, if it was not one of them.
    fn press(&mut self, key: Key) -> Upshot {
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
        let tag = typed.trim().to_owned();
        if tag.is_empty() {
            return Upshot::Drawn;
        }
        let known = self
            .tags
            .iter_mut()
            .find(|(known, _)| known.to_lowercase() == tag.to_lowercase());
        let tag = match known {
            Some((known, on)) => {
                *on = true;
                known.clone()
            },
            None => {
                self.tags
                    .insert(0, (tag.clone(), true));
                self.leaf = 0;
                tag
            },
        };
        Upshot::Tag(tag, true)
    }

    /// How far down a `size` screen the card may reach.
    fn floor(&self, size: (i32, i32)) -> i32 {
        match self.typing.up() {
            true => self.typing.bottom(size, size.1) - CLEAR.1,
            false => size.1 - CLEAR.0,
        }
    }

    /// The tags of each row of each leaf, by their numbers, with as many
    /// rows to a leaf as there is room for on a `size` screen.
    fn leaves(&self, size: (i32, i32)) -> Vec<Vec<Vec<usize>>> {
        let widths: Vec<i32> = self
            .tags
            .iter()
            .map(|(tag, _)| wide(tag))
            .collect();
        let room = (self.floor(size) - CLEAR.1 - TOP.0 - FOOT) / TOP.1;
        let most = usize::try_from(room)
            .unwrap_or_default()
            .clamp(1, ROWS);
        let rows: Vec<Vec<usize>> = widget::flow(&widths, WIDTH - 2 * SIDE)
            .into_iter()
            .map(Iterator::collect)
            .collect();
        rows.chunks(most)
            .map(<[Vec<usize>]>::to_vec)
            .collect()
    }

    /// The chips of the tags numbered `row`, from the left at `x` and `y`.
    fn row<I>(&self, scene: &mut Scene<I>, (x, y): (i32, i32), row: &[usize])
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        row.iter().fold(x, |x, n| {
            let (tag, on) = &self.tags[*n];
            let chip = Area::sized(x, y, wide(tag), widget::CHIP);
            widget::chip(scene, Id::Tag(*n).into(), chip, (tag, *on));
            x + wide(tag) + widget::APART
        });
    }

    /// What is under the chips, from the left at `x` and `y`: what is typed,
    /// or the button to type a new tag, and leaf `at` of `count`, with the
    /// ways to the others.
    fn foot<I>(
        &self,
        scene: &mut Scene<I>,
        (x, y): (i32, i32),
        (at, count): (usize, usize),
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let id = I::from(Id::Card);
        let end = x + WIDTH - 2 * SIDE;
        if let Some(typed) = self
            .typed
            .as_ref()
            .filter(|_| self.typing.up())
        {
            let field = Area::sized(x, y, end - x, widget::BUTTON);
            widget::boxed(scene, id, field, LINE_STRONG);
            let line = Area::sized(x + 24, y + 17, end - x - 48, 36);
            widget::line(scene, id, line, (typed, "New tag"), BODY, true);
            return;
        }
        if self.adds {
            widget::button(scene, Id::New.into(), (x, y), "New tag");
        }
        if count < 2 {
            return;
        }
        let button = widget::BUTTON;
        let turns = [
            (false, end - 2 * button - 120),
            (true, end - button),
        ];
        turns
            .into_iter()
            .for_each(|(next, x)| {
                let area = Area::sized(x, y, button, button);
                let id = I::from(Id::Turn(next));
                let icon = if next { Icon::Next } else { Icon::Previous };
                let color = ICON_DEFAULT;
                widget::boxed(scene, id, area, LINE_STRONG);
                scene.push(id, area.grow(-15), Look::Icon { icon, color });
                scene.target(id, area);
            });
        let says = format!("{} / {count}", at + 1);
        let look = Look::label(&says, BODY, TEXT_SECONDARY, Align::Center);
        let words = Area::sized(end - button - 120, y + 17, 120, 36);
        scene.push(id, words, look);
    }
}

/// How wide the chip of `tag` is, on or off.
fn wide(tag: &str) -> i32 {
    (widget::measure(tag, BODY_STRONG) + 52).min(WIDEST)
}

#[cfg(test)]
mod test {
    use super::*;

    const SIZE: (i32, i32) = (1620, 2160);

    fn named(names: &[&str]) -> Vec<(String, bool)> {
        names
            .iter()
            .map(|name| ((*name).to_owned(), false))
            .collect()
    }

    fn typed(card: &mut Tags, text: &str) -> Upshot {
        card.tap(Id::New, SIZE);
        text.chars().for_each(|c| {
            card.tap(Id::Key(Key::Char(c)), SIZE);
        });
        card.tap(Id::Key(Key::Action), SIZE)
    }

    #[test]
    fn a_tag_is_put_on_and_taken_off_and_a_new_one_typed() {
        let mut tags = named(&["Rivers", "Lakes"]);
        tags[1].1 = true;
        let mut card = Tags::new(tags, true);
        assert_eq!(card.tags[0].0, "Lakes", "on, so first");
        let off = card.tap(Id::Tag(0), SIZE);
        assert_eq!(off, Upshot::Tag("Lakes".into(), false));
        assert_eq!(card.tags[0].0, "Lakes", "and stays there");
        let new = typed(&mut card, "seas ");
        assert_eq!(new, Upshot::Tag("seas".into(), true));
        assert_eq!(card.tags[0], ("seas".into(), true));
        let known = typed(&mut card, "RIVERS");
        assert_eq!(known, Upshot::Tag("Rivers".into(), true));
        assert_eq!(card.tags.len(), 3, "the same one");
        assert_eq!(typed(&mut card, "  "), Upshot::Drawn);
        assert_eq!(card.tap(Id::Outside, SIZE), Upshot::Closed);
    }

    #[test]
    fn a_library_without_tags_starts_with_typing_one() {
        assert!(
            Tags::new(Vec::new(), true)
                .typing
                .up()
        );
        assert!(
            !Tags::new(Vec::new(), false)
                .typing
                .up()
        );
    }

    #[test]
    fn many_tags_go_on_leaves_that_stay_on_the_screen() {
        let names: Vec<String> = (0..200)
            .map(|n| format!("Subject {n}"))
            .collect();
        let names: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .collect();
        let mut card = Tags::new(named(&names), true);
        let sizes = [SIZE, (SIZE.1, SIZE.0)];
        [false, true]
            .into_iter()
            .for_each(|typing| {
                if typing {
                    card.tap(Id::New, SIZE);
                }
                sizes.into_iter().for_each(|size| {
                    let all: usize = card
                        .leaves(size)
                        .iter()
                        .flatten()
                        .map(Vec::len)
                        .sum();
                    assert_eq!(all, 200, "none is lost");
                    let mut scene: Scene<Id> = Scene::new();
                    card.view(&mut scene, size);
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
        card.tap(Id::Key(Key::Action), SIZE);
        let count = card.leaves(SIZE).len();
        (0..2 * count).for_each(|_| card.turn(true, SIZE));
        assert_eq!(card.leaf, count - 1, "no further than the last");
        card.tap(Id::Turn(false), SIZE);
        assert_eq!(card.leaf, count - 2);
    }
}
