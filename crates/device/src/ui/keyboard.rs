//! # Keyboard Module
//!
//! The on-screen keyboard of the design system: four rows of keys on paper
//! under a rule, risen from the bottom of the screen while text is entered.
//! It draws itself as a view and answers taps as keys; [`Keyboard::press`]
//! applies a key to a line of text. Shift capitalises the next letter only,
//! and its key is filled while on, as every toggle is. "123" switches to a
//! layer of digits and symbols on the letters' grid, the period in Shift's
//! place, and "ABC" back. The board around the keys takes the taps that
//! miss them, so none falls through to what lies under it. [`Typing`] is
//! what every field
//! that types shares: the keyboard, whether it is up, and the room it
//! leaves.

use std::hash::Hash;
use std::mem;

use crate::ui::geom::Area;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_M;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_INVERSE;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::Type;

/* CONSTANTS */

/// How tall the keyboard is, rule included.
pub(crate) const HEIGHT: i32 = 514;

const SYMBOL: Type = Type::new(36.0, 400.0);
const LETTER: Type = Type::new(40.0, 400.0);
/// The letters' rows, and the digits' and symbols' in their places.
const ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
const DIGITS: [&str; 3] = ["1234567890", "-/:;()&@\"", ",?!'_[]"];
const ACTION: f32 = 304.8;
const SPACE: f32 = 859.2;
const WIDE: f32 = 225.6;
const KEY: f32 = 146.4;
const INDENT: f32 = 79.2;
const TALL: i32 = 104;
const SIDE: f32 = 24.0;
const RULE: i32 = 2;
const TOP: i32 = 28;
const GAP: f32 = 12.0;

/* ENUMERATIONS */

/// A key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    /// Types its character, a letter or a colon.
    Char(char),
    /// Capitalises the next letter.
    Shift,
    /// Deletes the last character.
    Back,
    /// Switches between letters, and digits and symbols.
    Digits,
    Space,
    /// The screen's action, such as Search.
    Action,
    /// The board around the keys: types nothing.
    Board,
}

/// What a press did to the line of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Typed {
    /// The line changed.
    Changed,
    /// The action was asked for.
    Done,
    /// Nothing changed.
    Nothing,
}

/* API STRUCTURES */

/// The keyboard's state: whether it shows digits and symbols rather than
/// letters, and whether the next letter is capitalised.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Keyboard {
    digits: bool,
    shift: bool,
}

/// Typing into a line of text: the keyboard, and whether it is up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Typing {
    keyboard: Keyboard,
    up: bool,
}

/* IMPLEMENTATIONS */

impl Keyboard {
    /// Applies `key` to `line`.
    pub(crate) fn press(&mut self, key: Key, line: &mut String) -> Typed {
        match key {
            Key::Char(c) => {
                let shifted = mem::take(&mut self.shift);
                match shifted {
                    true => line.extend(c.to_uppercase()),
                    false => line.push(c),
                }
                Typed::Changed
            },
            Key::Space => {
                line.push(' ');
                Typed::Changed
            },
            Key::Back => match line.pop() {
                Some(_) => Typed::Changed,
                None => Typed::Nothing,
            },
            Key::Shift => {
                self.shift = !self.shift;
                Typed::Nothing
            },
            Key::Digits => {
                (self.digits, self.shift) = (!self.digits, false);
                Typed::Nothing
            },
            Key::Action => Typed::Done,
            Key::Board => Typed::Nothing,
        }
    }

    /// Adds the keyboard, its action key labelled `action`, at the bottom
    /// of a `size` screen, each key a widget whose id `wrap` makes.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        size: (i32, i32),
        action: &str,
        wrap: fn(Key) -> I,
    ) where
        I: Copy + Eq + Hash,
    {
        let top = size.1 - HEIGHT;
        let board = Area::sized(0, top, size.0, HEIGHT);
        let paper = Look::fill(PAPER, 0.0);
        let id = wrap(Key::Board);
        scene.push(id, board, paper);
        scene.target(id, board);
        scene.hole(board);
        let rule = Look::fill(LINE_DEFAULT, 0.0);
        scene.push(id, Area::sized(0, top, size.0, RULE), rule);
        layout(self.digits)
            .into_iter()
            .for_each(|(key, x, row, width)| {
                let y = top + RULE + TOP + row * (TALL + GAP as i32);
                let area = Area::sized(x, y, width, TALL);
                self.key(scene, wrap(key), key, area, action);
            });
    }
}

impl Typing {
    /// Raises the keyboard.
    pub(crate) fn focus(&mut self) {
        self.up = true;
    }

    /// Raises the keyboard on its digits and symbols if `digits`, else on
    /// its letters: as the field typed into is likeliest to need.
    pub(crate) fn open(&mut self, digits: bool) {
        self.keyboard.digits = digits;
        self.keyboard.shift = false;
        self.up = true;
    }

    /// Puts the keyboard away.
    pub(crate) fn rest(&mut self) {
        self.up = false;
    }

    /// Whether the keyboard is up.
    pub(crate) fn up(&self) -> bool {
        self.up
    }

    /// Applies `key` to `line`; the action key puts the keyboard away.
    pub(crate) fn press(&mut self, key: Key, line: &mut String) -> Typed {
        let typed = self.keyboard.press(key, line);
        if typed == Typed::Done {
            self.up = false;
        }
        typed
    }

    /// How far down a `size` screen content may reach: to above the
    /// keyboard while it is up, else to `floor`.
    pub(crate) fn bottom(&self, size: (i32, i32), floor: i32) -> i32 {
        match self.up {
            true => size.1 - HEIGHT,
            false => floor,
        }
    }

    /// Adds the keyboard while it is up, as [`Keyboard::view`] does.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        size: (i32, i32),
        action: &str,
        wrap: fn(Key) -> I,
    ) where
        I: Copy + Eq + Hash,
    {
        if self.up {
            self.keyboard
                .view(scene, size, action, wrap);
        }
    }
}

/* Utilities for Keyboard */

impl Keyboard {
    fn key<I>(
        &self,
        scene: &mut Scene<I>,
        id: I,
        key: Key,
        area: Area,
        action: &str,
    ) where
        I: Copy + Eq + Hash,
    {
        let filled = key == Key::Action || (key == Key::Shift && self.shift);
        let (fill, ink) = match filled {
            true => (FILL_INVERSE, TEXT_INVERSE),
            false => (PAPER, TEXT_PRIMARY),
        };
        scene.push(id, area, Look::fill(fill, RADIUS_M));
        if !filled {
            scene.push(
                id,
                area,
                Look::ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_M),
            );
        }
        let (text, kind) = match key {
            Key::Char(c) if self.shift => (c.to_uppercase().collect(), LETTER),
            Key::Char(c) => (c.to_string(), LETTER),
            Key::Shift => ("⇧".to_owned(), SYMBOL),
            Key::Back => ("⌫".to_owned(), SYMBOL),
            Key::Digits if self.digits => ("ABC".to_owned(), BODY),
            Key::Digits => ("123".to_owned(), BODY),
            Key::Space => ("space".to_owned(), BODY),
            Key::Action => (action.to_owned(), BODY_STRONG),
            Key::Board => (String::new(), BODY),
        };
        scene.push(
            id,
            area,
            Look::label(&text, kind, ink, Align::Center),
        );
        scene.target(id, area);
    }
}

/// Every key, letters or `digits` and symbols, with its left edge, its row
/// from the top, and its width. Digits and symbols take the letters'
/// places; the period, which addresses need most, takes Shift's.
fn layout(digits: bool) -> Vec<(Key, i32, i32, i32)> {
    let chars = if digits { DIGITS } else { ROWS };
    let letters = |row: usize, start: f32| {
        chars[row]
            .chars()
            .enumerate()
            .map(move |(n, c)| {
                (Key::Char(c), start + n as f32 * (KEY + GAP), KEY)
            })
    };
    let third = SIDE + WIDE + GAP;
    let back = third + 7.0 * (KEY + GAP);
    let rows: [Vec<(Key, f32, f32)>; 4] = [
        letters(0, SIDE).collect(),
        letters(1, SIDE + INDENT).collect(),
        [(
            if digits { Key::Char('.') } else { Key::Shift },
            SIDE,
            WIDE,
        )]
        .into_iter()
        .chain(letters(2, third))
        .chain([(Key::Back, back, WIDE)])
        .collect(),
        vec![
            (Key::Digits, SIDE, WIDE),
            (
                Key::Char(if digits { '#' } else { ':' }),
                third,
                KEY,
            ),
            (Key::Space, third + KEY + GAP, SPACE),
            (
                Key::Action,
                third + KEY + SPACE + 2.0 * GAP,
                ACTION,
            ),
        ],
    ];
    rows.into_iter()
        .zip(0..)
        .flat_map(|(keys, row)| {
            keys.into_iter()
                .map(move |(key, x, w)| {
                    (key, x.round() as i32, row, w.round() as i32)
                })
        })
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::ui::geom::Point;

    #[test]
    fn keys_type_shift_once_and_delete() {
        let mut keyboard = Keyboard::default();
        let mut line = String::new();
        keyboard.press(Key::Shift, &mut line);
        [
            Key::Char('m'),
            Key::Char('e'),
            Key::Space,
            Key::Char('a'),
        ]
        .into_iter()
        .for_each(|key| {
            keyboard.press(key, &mut line);
        });
        assert_eq!(line, "Me a");
        assert_eq!(
            keyboard.press(Key::Back, &mut line),
            Typed::Changed
        );
        assert_eq!(line, "Me ");
        assert_eq!(
            keyboard.press(Key::Action, &mut line),
            Typed::Done
        );
        assert_eq!(
            keyboard.press(Key::Digits, &mut line),
            Typed::Nothing
        );
    }

    #[test]
    fn an_address_is_typed_on_the_digits() {
        let mut keyboard = Keyboard::default();
        let mut line = String::new();
        keyboard.press(Key::Shift, &mut line);
        keyboard.press(Key::Digits, &mut line);
        let mut scene: Scene<Key> = Scene::new();
        keyboard.view(&mut scene, (1620, 2160), "Done", |k| k);
        let top = 2160 - HEIGHT;
        let hit = |x, y| scene.hit(Point::new(x, top + y));
        assert_eq!(hit(24 + 73, 30 + 52), Some(Key::Char('1')));
        assert_eq!(hit(24 + 100, 262 + 52), Some(Key::Char('.')));
        assert_eq!(hit(1596 - 100, 262 + 52), Some(Key::Back));
        "10.11.99.2:7830"
            .chars()
            .for_each(|c| {
                keyboard.press(Key::Char(c), &mut line);
            });
        assert_eq!(line, "10.11.99.2:7830", "no shift carried over");
        keyboard.press(Key::Digits, &mut line);
        keyboard.press(Key::Char('a'), &mut line);
        assert!(line.ends_with('a'), "letters again");
    }

    #[test]
    fn taps_land_on_the_keys_of_the_design() {
        let mut scene: Scene<Key> = Scene::new();
        Keyboard::default().view(&mut scene, (1620, 2160), "Search", |k| k);
        let top = 2160 - HEIGHT;
        let hit = |x, y| scene.hit(Point::new(x, top + y));
        assert_eq!(hit(24 + 73, 30 + 52), Some(Key::Char('q')));
        assert_eq!(hit(1596 - 73, 30 + 52), Some(Key::Char('p')));
        assert_eq!(hit(103 + 73, 146 + 52), Some(Key::Char('a')));
        assert_eq!(hit(24 + 100, 262 + 52), Some(Key::Shift));
        assert_eq!(hit(1596 - 100, 262 + 52), Some(Key::Back));
        assert_eq!(hit(800, 378 + 52), Some(Key::Space));
        assert_eq!(hit(1596 - 100, 378 + 52), Some(Key::Action));
    }
}
