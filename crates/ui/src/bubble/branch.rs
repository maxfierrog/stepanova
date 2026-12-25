//! # Branch Module
//!
//! How the spaces of a library are drawn one within another, wherever that
//! shows: each a small card that holds some of what is in it, joined by a line
//! to the one it is in.

use crate::bubble::laid::Frame;
use crate::bubble::laid::Laid;
use crate::bubble::laid::Lit;
use crate::scene::Look;
use crate::token::LINE_DEFAULT;
use crate::token::STROKE_DEFAULT;

/* CONSTANTS */

/// All sizes are in ems.
///
/// The card of a space, across and down.
pub const CARD: (f32, f32) = (1.2, 1.55);
/// The gap between the card of a space and its name.
pub const BESIDE: f32 = 0.6;
/// How far a space is to the right of the one it is in.
pub const STEP: f32 = 2.2;
/// The gap between a card and the documents in it, and how many it shows.
const EDGE: f32 = 0.2;
const HELD: usize = 4;

/* API STRUCTURES */

/// Spaces drawn from the top down, `em` pixels to the em: where a line goes
/// down from, for each of those around the last one drawn, and for that.
pub struct Branches {
    ends: Vec<Option<(f32, f32)>>,
    em: f32,
}

/* IMPLEMENTATIONS */

impl Branches {
    /// None drawn yet, `em` pixels to the em.
    pub fn new(em: f32) -> Self {
        Self {
            ends: Vec::new(),
            em,
        }
    }

    /// Adds to `laid` the card of a space `depth` spaces deep, its top at `y`,
    /// that stands out as `lit` does and holds `count` documents, and the line
    /// to it from the one it is in, if that was drawn: where its name goes.
    pub fn add(
        &mut self,
        laid: &mut Laid,
        (depth, y): (usize, f32),
        (count, lit): (usize, Lit),
    ) -> f32 {
        let x = depth as f32 * STEP * self.em;
        let (wide, tall) = (CARD.0 * self.em, CARD.1 * self.em);
        let around = depth
            .checked_sub(1)
            .and_then(|around| *self.ends.get(around)?);
        if let Some(from) = around {
            join(laid, from, (x, y + tall / 2.0));
        }
        self.ends.resize(depth, None);
        self.ends
            .push(Some((x + wide / 2.0, y + tall)));
        card(laid, (x, y, wide, tall), (count, lit));
        x + wide + BESIDE * self.em
    }
}

/* Utilities for Branches */

/// The line from a space whose card ends at `from` down to one whose card
/// begins at `to`.
fn join(laid: &mut Laid, from: (f32, f32), to: (f32, f32)) {
    let line = Look::fill(LINE_DEFAULT, 0.0);
    let down = (from.0, from.1, STROKE_DEFAULT, to.1 - from.1);
    let across = (from.0, to.1, to.0 - from.0, STROKE_DEFAULT);
    laid.put(line.clone(), down);
    laid.put(line, across);
}

/// The card in `frame` of a space that stands out as `lit` does, with some of
/// the `count` documents in it.
fn card(laid: &mut Laid, frame: Frame, (count, lit): (usize, Lit)) {
    let (x, y, wide, tall) = frame;
    laid.put(lit.frame(), frame);
    let edge = EDGE / CARD.0 * wide;
    let own = (
        (wide - 3.0 * edge) / 2.0,
        (tall - 3.0 * edge) / 2.0,
    );
    (0..count.min(HELD))
        .map(|n| ((n % 2) as f32, (n / 2) as f32))
        .for_each(|(across, down)| {
            let left = x + edge + across * (own.0 + edge);
            let top = y + edge + down * (own.1 + edge);
            let look = Look::fill(LINE_DEFAULT, 0.0);
            laid.put(look, (left, top, own.0, own.1));
        });
}
