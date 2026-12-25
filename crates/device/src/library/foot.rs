//! # Foot Module
//!
//! What is under the many things a card of the library shows, a leaf of them
//! at a time: the button that types a new one, what is typed while it is, and
//! the ways to the other leaves.

use std::hash::Hash;

use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;

/* API STRUCTURES */

/// The foot of a card.
pub(crate) struct Foot<'a, I> {
    /// The button that types a new one, and what it says, if there is one.
    pub(crate) new: Option<(I, &'a str)>,
    /// What is typed, if anything is.
    pub(crate) typed: Option<&'a str>,
    /// Shows the next leaf, or the one before.
    pub(crate) turn: fn(bool) -> I,
    /// The leaf on view, and how many there are.
    pub(crate) leaf: (usize, usize),
    /// The card itself.
    pub(crate) card: I,
}

/* IMPLEMENTATIONS */

impl<I> Foot<'_, I>
where
    I: Copy + Eq + Hash,
{
    /// Adds it from (`x`, `y`) to `end`.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<I>,
        (x, y): (i32, i32),
        end: i32,
    ) {
        let hint = self
            .new
            .map_or("", |(_, says)| says);
        if let Some(typed) = self.typed {
            let field = Area::sized(x, y, end - x, widget::BUTTON);
            widget::boxed(scene, self.card, field, LINE_STRONG);
            let line = Area::sized(x + 24, y + 17, end - x - 48, 36);
            widget::line(scene, self.card, line, (typed, hint), BODY, true);
            return;
        }
        if let Some((id, says)) = self.new {
            widget::button(scene, id, (x, y), says);
        }
        if self.leaf.1 > 1 {
            self.turns(scene, (y, end));
        }
    }

    /// Adds the ways to the leaves before and after, at `y`, up to `end`.
    fn turns(&self, scene: &mut Scene<I>, (y, end): (i32, i32)) {
        let button = widget::BUTTON;
        [
            (false, end - 2 * button - 120),
            (true, end - button),
        ]
        .into_iter()
        .for_each(|(next, x)| {
            let area = Area::sized(x, y, button, button);
            let id = (self.turn)(next);
            let icon = if next { Icon::Next } else { Icon::Previous };
            let color = ICON_DEFAULT;
            widget::boxed(scene, id, area, LINE_STRONG);
            scene.push(id, area.grow(-15), Look::Icon { icon, color });
            scene.target(id, area);
            scene.run(id);
        });
        let (at, count) = self.leaf;
        let says = format!("{} / {count}", at + 1);
        let look = Look::label(&says, BODY, TEXT_SECONDARY, Align::Center);
        let words = Area::sized(end - button - 120, y + 17, 120, 36);
        scene.push(self.card, words, look);
    }
}

/// Leaf `at` of `count` turned to the next, or to the one before, if there is
/// one.
pub(crate) fn turned(at: usize, count: usize, next: bool) -> usize {
    let last = count.saturating_sub(1);
    match next {
        true => (at + 1).min(last),
        false => at.min(last).saturating_sub(1),
    }
}

/// How far down a room `deep` pixels deep a card `tall` pixels tall starts,
/// in the middle of it.
pub(crate) fn middle(tall: i32, deep: i32) -> i32 {
    (deep - tall).max(0) / 2
}

/// How deep the room for a card over a `size` screen is: down to the keyboard,
/// if something is typed.
pub(crate) fn room(typing: &Typing, size: (i32, i32)) -> i32 {
    typing.bottom(size, size.1)
}
