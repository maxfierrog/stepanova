//! # Card Module
//!
//! The card an interactive bubble stands on in a session: how wide that is,
//! the margins around what the bubble shows, and the whole of it as a
//! picture. A session is drawn to its own scale and moved about; this is one
//! card by itself, for whoever is to judge how it looks before it is left
//! there.

use std::sync::Arc;

use stepanova_core::hash::Hash;
use stepanova_draw::drawing::Drawing;
use tiny_skia::Pixmap;

use crate::bubble::laid::Item;
use crate::bubble::laid::Laid;
use crate::geom::Area;
use crate::paint::Class;
use crate::paint::Strip;
use crate::scene::Look;
use crate::scene::Scene;
use crate::token::GROUND;
use crate::token::LINE_DEFAULT;
use crate::token::PAPER;
use crate::token::RADIUS_L;
use crate::token::STROKE_DEFAULT;

/* CONSTANTS */

/// How wide a card is, in the pixels its text is sized in, and the margin
/// around what it shows.
pub const WIDE: i64 = 1340;
/// The margin around what a card shows.
pub const INSET: i64 = 90;
/// The room above words, and below them: the margin, less what their lines
/// have above and under their letters.
pub const ABOVE: i64 = INSET - 8;
/// The room below words.
pub const FOOT: i64 = INSET - 6;
/// How wide what a card shows is at most.
pub const ROOM: f32 = (WIDE - 2 * INSET) as f32;
/// How much of the ground a picture of one has around it.
const AROUND: i32 = 40;

/* IMPLEMENTATIONS */

/// The room above `laid` on its card, and below it: less where words come
/// first, or last.
pub fn margins(laid: &Laid) -> (i64, i64) {
    let above = if laid.boxed(0.0) { INSET } else { ABOVE };
    let foot = if laid.boxed(laid.height) { INSET } else { FOOT };
    (above, foot)
}

/// The card of `laid`, with some of the ground around it, its drawings as
/// `figure` has them, unless it is too large for a picture.
pub fn picture(
    laid: &Laid,
    figure: impl Fn(Hash) -> Option<Arc<Drawing>>,
) -> Option<Pixmap> {
    let (above, foot) = margins(laid);
    let tall = above + laid.height.ceil() as i64 + foot;
    let card = Area::sized(AROUND, AROUND, WIDE as i32, tall as i32);
    let (w, h) = (WIDE as i32 + 2 * AROUND, tall as i32 + 2 * AROUND);
    let mut scene = Scene::new();
    let whole = Area::sized(0, 0, w, h);
    scene.push((), whole, Look::fill(GROUND, 0.0));
    scene.push((), card, Look::fill(PAPER, RADIUS_L));
    let ring = Look::ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_L);
    scene.push((), card, ring);
    let corner = (
        (AROUND + INSET as i32) as f32,
        (AROUND + above as i32) as f32,
    );
    let area = |(x, y): (f32, f32), (wide, tall): (f32, f32)| {
        let left = (corner.0 + x).round() as i32;
        let top = (corner.1 + y).round() as i32;
        Area::sized(left, top, wide.ceil() as i32, tall.ceil() as i32)
    };
    laid.items
        .iter()
        .for_each(|item| match item {
            Item::Text(flow, _, (x, y)) => flow
                .marks
                .iter()
                .filter_map(|mark| mark.look(1.0, &figure))
                .for_each(|(look, (left, top, wide, tall))| {
                    let size = (wide + 1.0, tall + 1.0);
                    scene.push((), area((x + left, y + top), size), look);
                }),
            Item::Look(look, (x, y, wide, tall)) => {
                scene.push(
                    (),
                    area((*x, *y), (*wide, *tall)),
                    look.scaled(1.0),
                );
            },
        });
    let mut strip = Strip::new(whole, Class::Page);
    strip.draw(&scene);
    strip.picture()
}
