//! # Asleep Module
//!
//! What the panel holds while the tablet sleeps, which it keeps showing
//! without power: nothing of what was open, and how to wake it.

use std::hash::Hash;

use crate::ui::geom::Area;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::DISPLAY;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;

/* CONSTANTS */

const NAME: &str = "Stepanova";
const HOW: &str = "Asleep. Press the power button to wake.";

/* IMPLEMENTATIONS */

/// Adds the sleep screen, all of it widget `id`, on a `size` screen.
pub(crate) fn view<I>(scene: &mut Scene<I>, id: I, (w, h): (i32, i32))
where
    I: Copy + Eq + Hash,
{
    let name = Look::label(NAME, DISPLAY, TEXT_PRIMARY, Align::Center);
    let how = Look::label(HOW, BODY, TEXT_SECONDARY, Align::Center);
    scene.push(id, Area::sized(0, h / 2 - 80, w, 80), name);
    scene.push(id, Area::sized(0, h / 2 + 10, w, 40), how);
    scene.hole(Area::sized(0, 0, w, h));
}
