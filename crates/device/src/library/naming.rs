//! # Naming Module
//!
//! A name at the head of a card, with a pencil after it, that can be typed
//! over: once tapped it is chosen whole, so that the first key replaces it;
//! tapped again, it is added to. What is typed is kept however the typing
//! ends, unless nothing is left of it.

use std::hash::Hash;

use stepanova_ui::geom::Area;
use stepanova_ui::keyboard::Key;
use stepanova_ui::keyboard::Typed;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::FILL_INVERSE;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::PAPER;
use stepanova_ui::token::TEXT_INVERSE;
use stepanova_ui::token::TITLE;
use stepanova_ui::widget;

/* CONSTANTS */

/// The margin of the card on either side.
pub(crate) const SIDE: i32 = 40;
/// How far in from the edges of its field a name is.
const INSET: i32 = 20;

/* API STRUCTURES */

/// What is typed over a name, if anything is, what that was as typing began,
/// and whether the next key replaces it.
#[derive(Default)]
pub(crate) struct Naming {
    pub(crate) typing: Typing,
    typed: Option<String>,
    before: String,
    whole: bool,
}

/* IMPLEMENTATIONS */

/// Adds the field a line is typed into, which says `hint` while there is no
/// `text`, and the keyboard below it that `typing` has, on a `size` screen:
/// `blank` is the widget of the field, and `wrap` makes that of each key.
pub(crate) fn field<I>(
    scene: &mut Scene<I>,
    (typing, size): (&Typing, (i32, i32)),
    (text, hint): (&str, &str),
    (blank, wrap): (I, fn(Key) -> I),
) where
    I: Copy + Eq + Hash,
{
    let foot = typing.bottom(size, size.1);
    let field = Area::sized(60, foot - 131, size.0 - 120, 91);
    let around = Area::sized(0, foot - 171, size.0, 171);
    scene.push(blank, around, Look::fill(PAPER, 0.0));
    let rule = Area::sized(0, foot - 171, size.0, 2);
    scene.push(blank, rule, Look::fill(LINE_DEFAULT, 0.0));
    widget::boxed(scene, blank, field, LINE_STRONG);
    let at = Area::sized(84, foot - 104, size.0 - 168, 36);
    widget::line(scene, blank, at, (text, hint), BODY, true);
    typing.view(scene, size, "Done", wrap);
}

impl Naming {
    /// The naming of what is called something of `most` letters.
    pub(crate) fn within(most: usize) -> Self {
        Self {
            typing: Typing::within(most),
            ..Self::default()
        }
    }

    /// Starts typing over `name`, or adding to it if that has begun.
    pub(crate) fn begin(&mut self, name: &str) {
        self.whole = self.typed.is_none();
        if self.whole {
            self.typed = Some(name.to_owned());
            name.clone_into(&mut self.before);
            self.typing.open(false);
        }
    }

    /// Applies `key` to the name. Returns whether it is still being typed.
    pub(crate) fn press(&mut self, key: Key) -> bool {
        let Some(name) = &mut self.typed else {
            return false;
        };
        if self.whole && matches!(key, Key::Char(_) | Key::Space | Key::Back) {
            self.whole = false;
            name.clear();
        }
        self.typing.press(key, name) != Typed::Done
    }

    /// Ends the typing, if any: the name typed, unless it is blank, or as it
    /// was when typing began.
    pub(crate) fn named(&mut self) -> Option<String> {
        self.typing.rest();
        let name = self.typed.take()?;
        let name = name.trim();
        (!name.is_empty() && name != self.before).then(|| name.to_owned())
    }

    /// Adds the field of `name` as widget `id` of a card `width` wide at (`x`,
    /// `y`). As it is typed it stays where it is: white on black while the next
    /// key replaces it.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        id: I,
        (x, y, width): (i32, i32, i32),
        name: &str,
    ) where
        I: Copy + Eq + Hash,
    {
        let left = x + SIDE;
        let room = width - 2 * SIDE - widget::CLOSE - INSET;
        let area = Area::sized(left, y + 24, room, 84);
        let on = self.typed.is_some();
        let shown = match &self.typed {
            Some(typed) if !self.whole => typed,
            _ => name,
        };
        let words = (shown, "Title");
        let caret = (TITLE, on && !self.whole);
        widget::field(scene, id, area, words, caret);
        if on && self.whole {
            widget::boxed(scene, id, area, LINE_STRONG);
            let most = room - 2 * INSET;
            let wide = widget::measure(name, TITLE).min(most);
            let words = Area::sized(left + INSET, y + 40, wide, 53);
            let chosen = Look::fill(FILL_INVERSE, 0.0);
            scene.push(id, words.grow(4), chosen);
            let look = Look::label(name, TITLE, TEXT_INVERSE, Align::Start);
            scene.push(id, words, look);
        }
    }
}
