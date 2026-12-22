//! # Lock Module
//!
//! The screen that asks for the passcode, over everything: when the tablet
//! wakes, to let the person in; and from Settings, to set one, typed twice,
//! or to change or remove the one there is, once it is typed. The digits
//! are a pad under four dots, the fourth tapped being the last.

use std::hash::Hash;
use std::mem;

use crate::store::passcode::Guard;
use crate::store::passcode::LENGTH;
use crate::store::passcode::Passcode;
use crate::ui::geom::Area;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::DISPLAY;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::widget;

/* CONSTANTS */

/// A key's width and height, and the gap between two.
const KEY: (i32, i32, i32) = (200, 140, 24);
/// A dot's width, and the gap between two.
const DOT: (i32, i32) = (28, 32);
/// How far the title is above the screen's middle.
const RISE: i32 = 500;

/* ENUMERATIONS */

/// The widgets of the lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// Everything that answers nothing.
    Screen,
    Cancel,
    Digit(u8),
    Back,
}

/// What the passcode is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Aim {
    /// To let the person in: it cannot be left.
    Unlock,
    /// To set another in its place, or the first.
    Change,
    /// To remove it.
    Remove,
}

/// What came of a tap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Upshot {
    /// The passcode is this from now on, or there is none.
    Set(Option<Passcode>),
    /// The lock goes, nothing changed.
    Leave,
}

/* API STRUCTURES */

/// The lock: what it is for, what was typed so far, the new passcode as
/// typed the first time, whether the old one was typed, and what it says.
pub(crate) struct Lock {
    first: Option<String>,
    typed: String,
    known: bool,
    said: String,
    aim: Aim,
}

/* IMPLEMENTATIONS */

impl Lock {
    /// A lock for `aim`; the passcode need not be typed first if there is
    /// `none`.
    pub(crate) fn new(aim: Aim, none: bool) -> Self {
        Self {
            typed: String::new(),
            said: String::new(),
            first: None,
            known: none,
            aim,
        }
    }

    /// Applies a tap on widget `id`: what comes of it, once something does.
    pub(crate) fn tap(&mut self, id: Id, guard: &mut Guard) -> Option<Upshot> {
        match id {
            Id::Cancel => return Some(Upshot::Leave),
            Id::Digit(digit) => self
                .typed
                .push(char::from(b'0' + digit)),
            Id::Back => drop(self.typed.pop()),
            Id::Screen => return None,
        }
        if self.typed.len() < LENGTH {
            return None;
        }
        let typed = mem::take(&mut self.typed);
        match self.known {
            false => self.enter(&typed, guard),
            true => self.choose(typed),
        }
    }

    /// Adds the lock on a `size` screen.
    pub(crate) fn view<I>(&self, scene: &mut Scene<I>, (w, h): (i32, i32))
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        let screen = I::from(Id::Screen);
        let top = h / 2 - RISE;
        let title = match (self.known, &self.first) {
            (true, Some(_)) => "Type it again",
            (true, None) => "New passcode",
            (false, _) => "Passcode",
        };
        let look = Look::label(title, TITLE, TEXT_PRIMARY, Align::Center);
        scene.push(screen, Area::sized(0, top, w, 53), look);
        let look = Look::label(&self.said, BODY, TEXT_SECONDARY, Align::Center);
        scene.push(screen, Area::sized(0, top + 65, w, 36), look);
        let wide = LENGTH as i32 * (DOT.0 + DOT.1) - DOT.1;
        (0..LENGTH).for_each(|n| {
            let x = (w - wide) / 2 + n as i32 * (DOT.0 + DOT.1);
            let round = DOT.0 as f32 / 2.0;
            let look = match n < self.typed.len() {
                false => Look::ring(LINE_STRONG, STROKE_DEFAULT, round),
                true => Look::fill(FILL_INVERSE, round),
            };
            scene.push(
                screen,
                Area::sized(x, top + 133, DOT.0, DOT.0),
                look,
            );
        });
        let digits = (1..=9)
            .map(|digit| (Id::Digit(digit), digit.to_string()))
            .zip(0..);
        let last = [(Id::Digit(0), "0"), (Id::Back, "⌫")]
            .map(|(id, face)| (id, face.to_owned()));
        let (wide, tall, gap) = KEY;
        let left = (w - 3 * wide - 2 * gap) / 2;
        digits
            .chain(last.into_iter().zip(10..))
            .for_each(|((id, face), n)| {
                let x = left + n % 3 * (wide + gap);
                let y = top + 225 + n / 3 * (tall + gap);
                let area = Area::sized(x, y, wide, tall);
                let id = I::from(id);
                widget::boxed(scene, id, area, LINE_DEFAULT);
                let look =
                    Look::label(&face, DISPLAY, TEXT_PRIMARY, Align::Center);
                scene.push(id, area, look);
                scene.target(id, area);
            });
        if self.aim != Aim::Unlock {
            let x = (w - widget::breadth("Cancel")) / 2;
            let at = (x, top + 225 + 4 * (tall + gap) + 24);
            widget::button(scene, I::from(Id::Cancel), at, "Cancel");
        }
        scene.hole(Area::sized(0, 0, w, h));
    }
}

/* Utilities for tap */

impl Lock {
    /// Takes `typed` as the passcode there is.
    fn enter(&mut self, typed: &str, guard: &mut Guard) -> Option<Upshot> {
        match (guard.check(typed), self.aim) {
            (Ok(true), Aim::Remove) => return Some(Upshot::Set(None)),
            (Ok(true), Aim::Unlock) => return Some(Upshot::Leave),
            (Ok(true), Aim::Change) => {
                self.said.clear();
                self.known = true;
            },
            (Ok(false), _) => self.said = "That is not it.".into(),
            (Err(left), _) => {
                let minutes = left.as_secs().div_ceil(60).max(1);
                self.said = match minutes {
                    1 => "Not yet. Try again in a minute.".into(),
                    _ => format!("Not yet. Try again in {minutes} minutes."),
                };
            },
        }
        None
    }

    /// Takes `typed` as the new passcode, typed once, or once more.
    fn choose(&mut self, typed: String) -> Option<Upshot> {
        self.said.clear();
        match self.first.take() {
            Some(first) if first == typed => {
                return Some(Upshot::Set(Some(Passcode::new(&typed))));
            },
            Some(_) => self.said = "They were not the same.".into(),
            None => self.first = Some(typed),
        }
        None
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// Taps the digits of `code`: what came of the last.
    fn typed(lock: &mut Lock, guard: &mut Guard, code: &str) -> Option<Upshot> {
        code.bytes()
            .map(|byte| lock.tap(Id::Digit(byte - b'0'), guard))
            .last()
            .flatten()
    }

    #[test]
    fn a_passcode_is_set_once_typed_twice_alike() {
        let guard = &mut Guard::default();
        let mut lock = Lock::new(Aim::Change, true);
        assert_eq!(typed(&mut lock, guard, "0417"), None);
        assert_eq!(
            typed(&mut lock, guard, "0418"),
            None,
            "not the same"
        );
        assert_eq!(
            typed(&mut lock, guard, "0417"),
            None,
            "from the start"
        );
        let Some(Upshot::Set(Some(code))) = typed(&mut lock, guard, "0417")
        else {
            panic!("set");
        };
        assert!(code.is("0417"));
    }

    #[test]
    fn it_lets_in_only_with_the_passcode_and_cannot_be_left() {
        let guard = &mut Guard::default();
        guard.code = Some(Passcode::new("0417"));
        let mut lock = Lock::new(Aim::Unlock, false);
        assert_eq!(typed(&mut lock, guard, "1111"), None);
        lock.tap(Id::Digit(9), guard);
        lock.tap(Id::Back, guard);
        assert_eq!(
            typed(&mut lock, guard, "0417"),
            Some(Upshot::Leave)
        );
        let shown = |aim, size: (i32, i32)| {
            let mut scene: Scene<Id> = Scene::new();
            Lock::new(aim, false).view(&mut scene, size);
            assert!(scene.find(Id::Back).is_some());
            scene
                .find(Id::Cancel)
                .map(|at| at.y < size.1)
        };
        assert_eq!(shown(Aim::Unlock, (1620, 2160)), None);
        assert_eq!(shown(Aim::Remove, (1620, 2160)), Some(true));
        assert_eq!(shown(Aim::Remove, (2160, 1620)), Some(true));
        let mut remove = Lock::new(Aim::Remove, false);
        assert_eq!(remove.tap(Id::Cancel, guard), Some(Upshot::Leave));
        let removed = typed(&mut remove, guard, "0417");
        assert_eq!(removed, Some(Upshot::Set(None)));
        let mut change = Lock::new(Aim::Change, false);
        assert_eq!(typed(&mut change, guard, "0417"), None);
        assert!(change.known, "then the new one");
    }
}
