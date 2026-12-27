//! # Asleep Module
//!
//! What the panel holds while the tablet sleeps, which it keeps showing
//! without power: nothing of what was open, but which library it is in, if the
//! tablet holds several.

use stepanova_ui::geom::Area;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::DISPLAY;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;

use std::hash::Hash;

/* CONSTANTS */

const NAME: &str = "Stepanova";
const HOW: &str = "Asleep";

/* IMPLEMENTATIONS */

/// Adds the sleep screen, all of it widget `id`, on a `size` screen, in the
/// library of that name if it says which.
pub(crate) fn view<I>(
    scene: &mut Scene<I>,
    id: I,
    (w, h): (i32, i32),
    library: Option<&str>,
) where
    I: Copy + Eq + Hash,
{
    let name = Look::label(NAME, DISPLAY, TEXT_PRIMARY, Align::Center);
    let how = Look::label(HOW, BODY, TEXT_SECONDARY, Align::Center);
    scene.push(id, Area::sized(0, h / 2 - 80, w, 80), name);
    let top = h / 2 + 10;
    let below = match library {
        Some(library) => {
            let look = Look::label(library, BODY, TEXT_PRIMARY, Align::Center);
            scene.push(id, Area::sized(0, top, w, 40), look);
            top + 48
        },
        None => top,
    };
    scene.push(id, Area::sized(0, below, w, 40), how);
    scene.hole(Area::sized(0, 0, w, h));
}
