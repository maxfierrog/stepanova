//! # Space Module
//!
//! The card of a space, over the library: what it is called, which can be
//! typed over, how much is in it, and what can be done with it: a new space in
//! it, moving it into another, and doing away with it, which takes a second
//! tap. What is in a space done away with is in the one around it. Home stays
//! where it is.

use std::hash::Hash;

use stepanova_core::spaces::HOME;
use stepanova_core::spaces::LONG;
use stepanova_ui::geom::Area;
use stepanova_ui::keyboard::Key;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;

use crate::library::about::WIDTH;
use crate::library::about::place;
use crate::library::naming::Naming;

/* CONSTANTS */

/// What its buttons say.
const NEW: &str = "New space";
const MOVE: &str = "Move";
const REMOVE: &str = "Remove";
/// How tall what is under the facts is, with the room the About card has for
/// them left out.
const BUTTONS: i32 = 88;
/// How far apart its buttons are.
const GAP: i32 = 24;

/* ENUMERATIONS */

/// The widgets of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A key of the keyboard.
    Key(Key),
    /// Everything outside the card.
    Outside,
    /// Does away with it, once tapped twice.
    Remove,
    /// The name and its pencil.
    Title,
    Close,
    /// Opens the card of spaces, for one to be chosen that it goes into.
    Move,
    /// Makes a space in it.
    New,
    /// The card itself.
    Card,
}

/* API STRUCTURES */

/// The card while it is open: of which space, and where that shows.
#[derive(Default)]
pub(crate) struct Opened {
    pub(crate) naming: Naming,
    /// Whether the next tap on Remove does away with it.
    pub(crate) sure: bool,
    /// What it hangs from.
    pub(crate) from: Area,
    pub(crate) id: u16,
}

/* IMPLEMENTATIONS */

impl Opened {
    /// The card of the space `id`, hanging from `from`.
    pub(crate) fn new(id: u16, from: Area) -> Self {
        Self {
            naming: Naming::within(LONG),
            from,
            id,
            ..Self::default()
        }
    }

    /// Adds the card, of a space called `name` with `held` in it, on a `size`
    /// screen, and the keyboard while the name is typed.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        size: (i32, i32),
        (name, held): (&str, &str),
    ) {
        let id = Id::Card;
        let typing = &self.naming.typing;
        let room = (size.0, typing.bottom(size, size.1));
        let card = place(room, self.from, 31 + BUTTONS);
        let (x, y, _, _) = card.bounds().unwrap_or_default();
        widget::modal(scene, size, (Id::Outside, id), card);
        self.naming
            .view(scene, Id::Title, (x, y, WIDTH), name);
        let close = (x + WIDTH - 24 - widget::CLOSE, y + 28);
        widget::close(scene, Id::Close, close);
        let rule = Area::sized(x + 40, y + 116, WIDTH - 64, 2);
        widget::divider(scene, id, rule);
        let facts = Area::sized(x + 40, y + 150, WIDTH - 80, 31);
        widget::text(scene, id, facts, held, SMALL, TEXT_SECONDARY);
        self.buttons(scene, (x, y + 206));
        typing.view(scene, size, "Done", Id::Key);
    }

    /// Adds its buttons, at `y`, of a card at `x`.
    fn buttons(&self, scene: &mut Scene<Id>, (x, y): (i32, i32)) {
        let left = x + 40;
        let next = left + widget::breadth(NEW) + GAP;
        widget::button(scene, Id::New, (left, y), NEW);
        if self.id == HOME {
            return;
        }
        widget::button(scene, Id::Move, (next, y), MOVE);
        let wide = widget::breadth(REMOVE);
        let at = Area::sized(x + WIDTH - 40 - wide, y, wide, widget::BUTTON);
        let (left, _, _, _) = at.bounds().unwrap_or_default();
        match self.sure {
            true => widget::firm(scene, Id::Remove, at, REMOVE),
            false => {
                widget::button(scene, Id::Remove, (left, y), REMOVE);
            },
        }
    }
}
