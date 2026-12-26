//! # Branch Module
//!
//! How the spaces of a library are drawn one within another, wherever that
//! shows: each a folder, joined by a line to the one it is in; all of them in
//! the library itself, which has its own icon.

use stepanova_core::spaces::HOME;

use crate::bubble::laid::Frame;
use crate::bubble::laid::Laid;
use crate::bubble::laid::Lit;
use crate::icon::Icon;
use crate::scene::Look;
use crate::token::LINE_DEFAULT;
use crate::token::STROKE_DEFAULT;

/* CONSTANTS */

/// All sizes are in ems.
///
/// How tall the line of a space is.
pub const TALL: f32 = 1.55;
/// How large its folder is, with the room around it, and the icon of the
/// library, which has none.
pub const FOLDER: f32 = 1.45;
const LIBRARY: f32 = 1.1;
/// The gap between the folder of a space and its name.
pub const BESIDE: f32 = 0.6;
/// How far a space is to the right of the one it is in.
pub const STEP: f32 = 2.2;
/// How far below its middle a folder ends, as a part of its size.
const FOOT: f32 = 0.38;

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

    /// Adds to `laid` the folder of the space `id`, `depth` spaces deep, the
    /// top of its line at `y`, that stands out as `lit` does, and the line to
    /// it from the one it is in, if that was drawn: where its name goes.
    pub fn add(
        &mut self,
        laid: &mut Laid,
        (id, (depth, y)): (u16, (usize, f32)),
        lit: Lit,
    ) -> f32 {
        let x = depth as f32 * STEP * self.em;
        let wide = FOLDER * self.em;
        let middle = y + TALL * self.em / 2.0;
        let around = depth
            .checked_sub(1)
            .and_then(|around| *self.ends.get(around)?);
        if let Some(from) = around {
            join(laid, from, (x, middle));
        }
        self.ends.resize(depth, None);
        let (right, down) = foot(self.em);
        self.ends
            .push(Some((x + right, y + down)));
        let (icon, size) = match (id, lit) {
            (HOME, _) => (Icon::Library, LIBRARY * self.em),
            (_, Lit::Ghost) => (Icon::Unmade, wide),
            _ => (Icon::Folder, wide),
        };
        let aside = (wide - size) / 2.0;
        let frame: Frame = (x + aside, middle - size / 2.0, size, size);
        let color = lit.line();
        laid.put(Look::Icon { icon, color }, frame);
        name(depth, self.em)
    }
}

/// How far right the name of a space `depth` spaces deep goes, `em` pixels to
/// the em.
pub fn name(depth: usize, em: f32) -> f32 {
    (depth as f32 * STEP + FOLDER + BESIDE) * em
}

/// Where a line goes down from the folder of a space whose line starts at
/// (0, 0), `em` pixels to the em.
pub fn foot(em: f32) -> (f32, f32) {
    let wide = FOLDER * em;
    (wide / 2.0, TALL / 2.0 * em + FOOT * wide)
}

/* Utilities for Branches */

/// The line from a space whose folder ends at `from` down to one whose folder
/// begins at `to`.
fn join(laid: &mut Laid, from: (f32, f32), to: (f32, f32)) {
    let line = Look::fill(LINE_DEFAULT, 0.0);
    let down = (from.0, from.1, STROKE_DEFAULT, to.1 - from.1);
    let across = (from.0, to.1, to.0 - from.0, STROKE_DEFAULT);
    laid.put(line.clone(), down);
    laid.put(line, across);
}
