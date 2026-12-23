//! # Typography Module
//!
//! The card an EPUB is set with, at the foot of the screen, so that the page
//! above it is seen as each step sets it anew. It has a row for each dial of
//! the book's setting, the size of its type, its margins, the distance
//! between its lines, and its typeface, with a chip for each step, the one it
//! is at ringed. Tapping a chip turns the dial there; a tap outside closes
//! the card. The steps of a book that may not be changed answer no taps.

use std::hash::Hash;

use stepanova_core::epub::Setting;

use crate::reader::setting::Dial;
use crate::reader::setting::Measure;
use crate::ui::geom::Area;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::LINE_SUBTLE;
use crate::ui::token::RADIUS_M;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_DISABLED;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::Type;
use crate::ui::widget;

/* CONSTANTS */

/// The dials, each with what it is called and what its steps are; those of
/// the size show it.
const DIALS: [(Dial, &str, &[&str]); 4] = [
    (Dial::Size, "Size", &["A"; 8]),
    (
        Dial::Margin,
        "Margins",
        &["Narrow", "Medium", "Wide"],
    ),
    (
        Dial::Leading,
        "Lines",
        &["Close", "Medium", "Open"],
    ),
    (Dial::Face, "Typeface", &["Literata", "Inter"]),
];
/// The room the chips of a dial share, from one edge to the other.
const CHIPS: i32 = 712;
/// The width of the labels before them.
const LABEL: i32 = 176;
/// The room between chips, and around the rows.
const GAP: i32 = 12;
const PAD: i32 = 32;
/// How far one row is from the next.
const ROW: i32 = 88;
/// How far the card is from the foot of the screen.
const FOOT: i32 = 40;

/* ENUMERATIONS */

/// The widgets of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A dial, and the step it is turned to.
    Turn(Dial, u8),
    /// Everything outside the card.
    Outside,
    /// The card itself.
    Card,
}

/* IMPLEMENTATIONS */

/// Adds the card for a book set as `setting` on a `size` screen, its steps
/// to be tapped only if it is `live`.
pub(crate) fn view<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    (setting, live): (&Setting, bool),
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let card = Id::Card.into();
    let (width, height) = (
        2 * PAD + LABEL + CHIPS,
        2 * PAD + ROW * DIALS.len() as i32 - (ROW - widget::CHIP),
    );
    let (x, y) = ((size.0 - width) / 2, size.1 - FOOT - height);
    let area = Area::sized(x, y, width, height);
    widget::modal(scene, size, (Id::Outside.into(), card), area);
    let tops = (0..).map(|n| y + PAD + ROW * n);
    DIALS
        .iter()
        .zip(tops)
        .for_each(|((dial, name, steps), top)| {
            let label = Area::sized(x + PAD, top + 14, LABEL, 36);
            widget::text(scene, card, label, name, BODY, TEXT_PRIMARY);
            let count = steps.len() as i32;
            let wide = (CHIPS - GAP * (count - 1)) / count;
            steps
                .iter()
                .zip(0..)
                .for_each(|(said, step)| {
                    let left = x + PAD + LABEL + i32::from(step) * (wide + GAP);
                    let chip = Area::sized(left, top, wide, widget::CHIP);
                    let turned = dial.turned(setting, step);
                    let kind = kind(*dial, &turned);
                    let on = dial.at(setting) == step;
                    let id = Id::Turn(*dial, step).into();
                    option(scene, (id, live), chip, (said, kind, on));
                });
        });
}

/* Utilities for view */

/// The type the step of `dial` that sets a book as `setting` is named in:
/// that size, or that typeface.
fn kind(dial: Dial, setting: &Setting) -> Type {
    let measure = Measure::of(setting);
    match dial {
        Dial::Size => Type::new(measure.size, BODY.weight),
        Dial::Face => Type {
            face: measure.faces.0,
            ..BODY
        },
        Dial::Leading | Dial::Margin => BODY,
    }
}

/// Adds the chip `id` in `area`, reading `said` in `kind`, ringed while it
/// is `on`, and answering taps while it is `live`.
fn option<I>(
    scene: &mut Scene<I>,
    (id, live): (I, bool),
    area: Area,
    (said, kind, on): (&str, Type, bool),
) where
    I: Copy + Eq + Hash,
{
    let (color, width) = match (on, live) {
        (true, _) => (LINE_STRONG, STROKE_CHOSEN),
        (false, true) => (LINE_DEFAULT, STROKE_DEFAULT),
        (false, false) => (LINE_SUBTLE, STROKE_DEFAULT),
    };
    let ring = Look::Ring {
        radius: RADIUS_M,
        width,
        color,
    };
    scene.push(id, area, ring);
    let ink = if on || live { TEXT_PRIMARY } else { TEXT_DISABLED };
    scene.push(
        id,
        area,
        Look::label(said, kind, ink, Align::Center),
    );
    if live {
        scene.target(id, area);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const SIZES: [(i32, i32); 2] = [(1620, 2160), (2160, 1620)];

    fn scene(size: (i32, i32), live: bool) -> Scene<Id> {
        let mut scene = Scene::new();
        view(&mut scene, size, (&Setting::default(), live));
        scene
    }

    #[test]
    fn every_step_of_every_dial_has_a_chip_to_tap_on_either_screen() {
        SIZES.into_iter().for_each(|size| {
            let scene = scene(size, true);
            DIALS
                .iter()
                .for_each(|(dial, _, steps)| {
                    assert_eq!(steps.len(), usize::from(dial.steps()));
                    (0..dial.steps()).for_each(|step| {
                        let id = Id::Turn(*dial, step);
                        let at = scene.find(id).expect("a chip");
                        assert_eq!(scene.hit(at), Some(id));
                        assert!(at.y < size.1 && at.x < size.0);
                    });
                });
        });
    }

    #[test]
    fn a_book_that_may_not_change_shows_its_steps_and_answers_no_taps() {
        let scene = scene(SIZES[0], false);
        assert!(
            scene
                .find(Id::Turn(Dial::Size, 0))
                .is_none()
        );
        assert!(scene.find(Id::Card).is_some());
    }
}
