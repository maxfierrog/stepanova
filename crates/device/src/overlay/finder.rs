//! # Finder Module
//!
//! What is looked for in the book on view: words typed in the box of the
//! outline overlay, and the places the book says them. Once one of those is
//! gone to, all of them are marked on the pages, and a bar at the foot of
//! the screen says which one it is, of how many. Its arrows go to the one
//! before and the one after, round from the last to the first; what it says
//! opens the overlay again, where all of them are listed; and its cross ends
//! the search, as emptying the box does.

use std::hash::Hash;

use crate::reader::volume::MOST;
use crate::reader::volume::Said;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::keyboard::Key;
use stepanova_ui::keyboard::Typed;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::LINE_SUBTLE;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::widget;
use stepanova_ui::widget::BAR;

/* CONSTANTS */

/// How much of the foot of the screen the bar takes.
pub(crate) const ROOM: i32 = BAR.0 + BAR.1;
/// The side of an icon.
const ICON: i32 = 40;
/// The width of a button.
const WIDE: i32 = 88;

/* ENUMERATIONS */

/// The widgets of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The way to the place before.
    Previous,
    /// The way to the place after.
    Next,
    /// Which place it is, of how many: the way to the list of them.
    List,
    /// The cross that ends the search.
    End,
    /// The bar itself.
    Bar,
}

/* API STRUCTURES */

/// What is looked for in a book: the words in the box, those it was last
/// searched for, those the places found say, in order, and which of them was
/// gone to.
#[derive(Default)]
pub(crate) struct Finder {
    at: Option<usize>,
    places: Vec<Said>,
    typing: Typing,
    sought: String,
    heard: String,
    line: String,
}

/* IMPLEMENTATIONS */

impl Finder {
    /// Raises the keyboard.
    pub(crate) fn focus(&mut self) {
        self.typing.focus();
    }

    /// Puts the keyboard away.
    pub(crate) fn rest(&mut self) {
        self.typing.rest();
    }

    /// The keyboard, if it is up.
    pub(crate) fn typing(&self) -> &Typing {
        &self.typing
    }

    /// The words in the box.
    pub(crate) fn line(&self) -> &str {
        &self.line
    }

    /// Applies `key` to the words in the box, which without any ends the
    /// search. Returns the words to search the book for, if it now is to be.
    pub(crate) fn press(&mut self, key: Key) -> Option<String> {
        let typed = self
            .typing
            .press(key, &mut self.line);
        let words = self.line.trim();
        if words.is_empty() {
            self.end();
            return None;
        }
        if typed != Typed::Done || words == self.sought {
            return None;
        }
        self.sought = words.to_owned();
        Some(self.sought.clone())
    }

    /// Ends the search, the keyboard staying as it is.
    pub(crate) fn end(&mut self) {
        *self = Self {
            typing: self.typing,
            ..Self::default()
        };
    }

    /// Takes the `places` that say `words`, unless something else is looked
    /// for by now. Returns whether it took them.
    pub(crate) fn hear(&mut self, words: &str, places: Vec<Said>) -> bool {
        let ours = !words.is_empty() && words == self.sought;
        if ours {
            self.heard = words.to_owned();
            self.places = places;
            self.at = None;
        }
        ours
    }

    /// The places found, once a search has ended, in order.
    pub(crate) fn places(&self) -> Option<&[Said]> {
        (!self.heard.is_empty()).then_some(&self.places)
    }

    /// Which place was gone to, if one was.
    pub(crate) fn at(&self) -> Option<usize> {
        self.at
    }

    /// Takes place `n` as gone to: it, if there is one.
    pub(crate) fn visit(&mut self, n: usize) -> Option<&Said> {
        let place = self.places.get(n)?;
        self.at = Some(n);
        Some(place)
    }

    /// The place before the one gone to, or, if `on`, the one after.
    pub(crate) fn beside(&self, on: bool) -> Option<usize> {
        let many = self.places.len();
        let step = if on { 1 } else { many.checked_sub(1)? };
        Some((self.at? + step) % many)
    }

    /// What came of the search for the words in the box, or that it goes
    /// on; nothing while they are others.
    pub(crate) fn told(&self) -> Option<String> {
        if self.sought.is_empty() || self.line.trim() != self.sought {
            return None;
        }
        if self.heard != self.sought {
            return Some("Searching…".into());
        }
        Some(match self.places.len() {
            0 => "No matches".into(),
            1 => "1 match".into(),
            MOST.. => format!("{MOST}+ matches"),
            n => format!("{n} matches"),
        })
    }

    /// Adds the bar, on a `size` screen, once a place was gone to.
    pub(crate) fn view(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        let Some(at) = self.at else {
            return;
        };
        let many = self.places.len();
        let more = if many >= MOST { "+" } else { "" };
        let said = |n: usize| format!("{n} of {many}{more}");
        let wide = widget::measure(&said(many), BODY_STRONG) + 24;
        let full = 3 * WIDE + wide + 2;
        let (x, y) = ((size.0 - full) / 2, size.1 - ROOM);
        widget::raft(scene, Id::Bar, Area::sized(x, y, full, BAR.0));
        let words = Area::sized(x + WIDE, y, wide, BAR.0);
        let look = Look::label(
            &said(at + 1),
            BODY_STRONG,
            TEXT_PRIMARY,
            Align::Center,
        );
        scene.push(Id::List, words, look);
        scene.target(Id::List, words);
        let rule = Area::sized(x + 2 * WIDE + wide, y + 22, 2, BAR.0 - 44);
        scene.push(Id::Bar, rule, Look::fill(LINE_SUBTLE, 0.0));
        [
            (Id::Previous, Icon::Left, x),
            (Id::Next, Icon::Right, x + WIDE + wide),
            (Id::End, Icon::Close, x + full - WIDE),
        ]
        .into_iter()
        .for_each(|(id, icon, x)| {
            let button = Area::sized(x, y, WIDE, BAR.0);
            let (left, top) = ((WIDE - ICON) / 2, (BAR.0 - ICON) / 2);
            let inside = Area::sized(x + left, y + top, ICON, ICON);
            let look = Look::Icon {
                color: ICON_DEFAULT,
                icon,
            };
            scene.push(id, inside, look);
            scene.target(id, button);
        });
        [Id::Previous, Id::Next]
            .into_iter()
            .for_each(|id| scene.run(id));
    }
}
