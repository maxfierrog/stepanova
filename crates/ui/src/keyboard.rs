//! # Keyboard Module
//!
//! The on-screen keyboard of the design system: four rows of keys on paper
//! under a rule, risen from the bottom of the screen while text is entered.
//! It draws itself as a view and answers taps as keys; [`Keyboard::press`]
//! applies a key to a line of text. Shift capitalises the next letter only,
//! and its key is filled while on, as every toggle is. "123" switches to a
//! layer of digits and symbols on the letters' grid, the period in Shift's
//! place, "#+=" from there to the symbols left, and "ABC" back. The keys
//! are centred on a screen wider than they are, and the board around them
//! takes the taps that miss them, so none falls through to what lies under
//! it. [`Typing`] is what every field that types shares: the keyboard,
//! whether it is up, and the room it leaves.

use std::hash::Hash;
use std::mem;

use crate::geom::Area;
use crate::scene::Align;
use crate::scene::Look;
use crate::scene::Scene;
use crate::token::BODY;
use crate::token::BODY_STRONG;
use crate::token::FILL_INVERSE;
use crate::token::LINE_DEFAULT;
use crate::token::PAPER;
use crate::token::RADIUS_M;
use crate::token::STROKE_DEFAULT;
use crate::token::TEXT_INVERSE;
use crate::token::TEXT_PRIMARY;
use crate::token::Type;

/* CONSTANTS */

/// How tall the keyboard is, rule included.
pub const HEIGHT: i32 = 514;

const SYMBOL: Type = Type::new(36.0, 400.0);
const LETTER: Type = Type::new(40.0, 400.0);
/// The rows of each layer, those of the digits and the symbols in the
/// letters' places: between them, every character of a password.
const LETTERS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
const DIGITS: [&str; 3] = ["1234567890", "-/:;()&@\"", ",?!'_[]"];
const SYMBOLS: [&str; 3] = ["1234567890", "#$%^*+=~`", "\\|{}<>_"];
const ACTION: f32 = 304.8;
const SPACE: f32 = 859.2;
const WIDE: f32 = 225.6;
const KEY: f32 = 146.4;
const INDENT: f32 = 79.2;
const TALL: i32 = 104;
const SIDE: f32 = 24.0;
const RULE: i32 = 2;
/// How wide the keys are together, their margins with them.
const BOARD: i32 = 1620;
const TOP: i32 = 28;
const GAP: f32 = 12.0;

/* ENUMERATIONS */

/// A key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// Types its character, a letter or a colon.
    Char(char),
    /// Capitalises the next letter.
    Shift,
    /// Deletes the last character.
    Back,
    /// Switches between letters, and digits and symbols.
    Digits,
    /// Switches between the digits, and the symbols fewer lines need.
    Symbols,
    /// A space.
    Space,
    /// The screen's action, such as Search.
    Action,
    /// The board around the keys: types nothing.
    Board,
}

/// The characters the keys type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Layer {
    #[default]
    Letters,
    Symbols,
    Digits,
}

/// What a press did to the line of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    /// The line changed.
    Changed,
    /// The action was asked for.
    Done,
    /// Nothing changed.
    Nothing,
}

/* API STRUCTURES */

/// The keyboard's state: what its keys type, and whether the next letter is
/// capitalised.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keyboard {
    layer: Layer,
    shift: bool,
}

/// Typing into a line of text: the keyboard, whether it is up, and how many
/// letters the line takes, if there is an end to that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Typing {
    keyboard: Keyboard,
    most: Option<usize>,
    up: bool,
}

/* IMPLEMENTATIONS */

impl Keyboard {
    /// Applies `key` to `line`.
    pub fn press(&mut self, key: Key, line: &mut String) -> Typed {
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
            Key::Symbols | Key::Digits => {
                self.layer = self.layer.after(key);
                self.shift = false;
                Typed::Nothing
            },
            Key::Action => Typed::Done,
            Key::Board => Typed::Nothing,
        }
    }

    /// Adds the keyboard, its action key labelled `action`, at the bottom
    /// of a `size` screen, each key a widget whose id `wrap` makes.
    pub fn view<I>(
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
        let left = (size.0 - BOARD) / 2;
        self.layer
            .layout()
            .into_iter()
            .for_each(|(key, x, row, width)| {
                let (x, y) = (left + x, row * (TALL + GAP as i32));
                let y = top + RULE + TOP + y;
                let area = Area::sized(x, y, width, TALL);
                self.key(scene, wrap(key), key, area, action);
            });
    }
}

impl Typing {
    /// Typing into a line of `most` letters.
    pub fn within(most: usize) -> Self {
        Self {
            most: Some(most),
            ..Self::default()
        }
    }

    /// Raises the keyboard.
    pub fn focus(&mut self) {
        self.up = true;
    }

    /// Raises the keyboard on its digits and symbols if `digits`, else on
    /// its letters: as the field typed into is likeliest to need.
    pub fn open(&mut self, digits: bool) {
        let layer = match digits {
            false => Layer::Letters,
            true => Layer::Digits,
        };
        self.keyboard = Keyboard {
            layer,
            shift: false,
        };
        self.up = true;
    }

    /// Puts the keyboard away.
    pub fn rest(&mut self) {
        self.up = false;
    }

    /// Whether the keyboard is up.
    pub fn up(&self) -> bool {
        self.up
    }

    /// Applies `key` to `line`; the action key puts the keyboard away, and
    /// one that adds to a line that takes no more does nothing.
    pub fn press(&mut self, key: Key, line: &mut String) -> Typed {
        let adds = matches!(key, Key::Char(_) | Key::Space);
        let full = |most| line.chars().count() >= most;
        if adds && self.most.is_some_and(full) {
            return Typed::Nothing;
        }
        let typed = self.keyboard.press(key, line);
        if typed == Typed::Done {
            self.up = false;
        }
        typed
    }

    /// How far down a `size` screen content may reach: to above the
    /// keyboard while it is up, else to `floor`.
    pub fn bottom(&self, size: (i32, i32), floor: i32) -> i32 {
        match self.up {
            true => size.1 - HEIGHT,
            false => floor,
        }
    }

    /// Adds the keyboard while it is up, as [`Keyboard::view`] does.
    pub fn view<I>(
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
            Key::Digits if self.layer == Layer::Letters => {
                ("123".to_owned(), BODY)
            },
            Key::Symbols if self.layer == Layer::Symbols => {
                ("123".to_owned(), BODY)
            },
            Key::Symbols => ("#+=".to_owned(), BODY),
            Key::Digits => ("ABC".to_owned(), BODY),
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
        scene.run(id);
    }
}

impl Layer {
    /// The layer after a press on `key`, one that switches between them.
    fn after(self, key: Key) -> Self {
        match (self, key) {
            (Layer::Digits, Key::Symbols) => Layer::Symbols,
            (_, Key::Symbols) | (Layer::Letters, _) => Layer::Digits,
            _ => Layer::Letters,
        }
    }

    /// Every key, with its left edge, its row from the top, and its width.
    /// Digits and symbols take the letters' places; the period, which
    /// addresses need most, takes Shift's.
    fn layout(self) -> Vec<(Key, i32, i32, i32)> {
        let (chars, corner, beside) = match self {
            Layer::Letters => (LETTERS, Key::Shift, Key::Char(':')),
            Layer::Symbols => (SYMBOLS, Key::Char('.'), Key::Symbols),
            Layer::Digits => (DIGITS, Key::Char('.'), Key::Symbols),
        };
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
        let space = third + KEY + GAP;
        let rows: [Vec<(Key, f32, f32)>; 4] = [
            letters(0, SIDE).collect(),
            letters(1, SIDE + INDENT).collect(),
            [(corner, SIDE, WIDE)]
                .into_iter()
                .chain(letters(2, third))
                .chain([(Key::Back, back, WIDE)])
                .collect(),
            vec![
                (Key::Digits, SIDE, WIDE),
                (beside, third, KEY),
                (Key::Space, space, SPACE),
                (Key::Action, space + SPACE + GAP, ACTION),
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
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::geom::Point;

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
    fn a_line_takes_no_more_letters_than_it_can_hold() {
        let mut typing = Typing::within(3);
        let mut line = String::from("hé");
        let mut press = |key| typing.press(key, &mut line);
        let keys = [
            Key::Char('l'),
            Key::Char('l'),
            Key::Space,
            Key::Back,
        ];
        let done = keys.map(&mut press);
        assert_eq!(done[..2], [Typed::Changed, Typed::Nothing]);
        assert_eq!(done[2..], [Typed::Nothing, Typed::Changed]);
        assert_eq!(press(Key::Action), Typed::Done);
        assert_eq!(line, "hé");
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
    fn every_character_of_a_password_can_be_typed() {
        let keys: Vec<Key> = [Layer::Letters, Layer::Digits, Layer::Symbols]
            .into_iter()
            .flat_map(Layer::layout)
            .map(|(key, ..)| key)
            .collect();
        (' '..='~')
            .map(|c| c.to_ascii_lowercase())
            .for_each(|c| {
                let key = if c == ' ' { Key::Space } else { Key::Char(c) };
                assert!(keys.contains(&key), "{c}");
            });
    }

    #[test]
    fn the_symbols_are_one_key_past_the_digits() {
        let mut keyboard = Keyboard::default();
        let mut line = String::new();
        let mut layer = |key| {
            keyboard.press(key, &mut line);
            keyboard.layer
        };
        assert_eq!(layer(Key::Digits), Layer::Digits);
        assert_eq!(layer(Key::Symbols), Layer::Symbols);
        assert_eq!(layer(Key::Symbols), Layer::Digits, "and back");
        layer(Key::Symbols);
        assert_eq!(layer(Key::Digits), Layer::Letters);
    }

    #[test]
    fn the_keys_are_centred_on_a_wide_screen() {
        let mut scene: Scene<Key> = Scene::new();
        Keyboard::default().view(&mut scene, (2160, 1620), "Search", |k| k);
        let hit = |x| scene.hit(Point::new(x, 1620 - HEIGHT + 82));
        assert_eq!(hit(270 + 24 + 73), Some(Key::Char('q')));
        assert_eq!(hit(270 + 1596 - 73), Some(Key::Char('p')));
        assert_eq!(hit(100), Some(Key::Board));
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
