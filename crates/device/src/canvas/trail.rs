//! # Trail Module
//!
//! The way back along links: where each link was followed from, latest
//! last, and the floater at the bottom of the screen that leads back to the
//! latest, named after it. It shows until something is written, as the
//! reader has settled then, or until the note is left for the library.

use std::hash::Hash;

use stepanova_core::hash::DocID;
use stepanova_ui::geom::Area;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::viewport::Viewport;
use stepanova_ui::widget;
use stepanova_ui::widget::Mode;
use stepanova_ui::widget::Slot;

use crate::ports::Location;

/* CONSTANTS */

/// The height of the floater, and its distance from the foot of the
/// screen.
const TALL: (i32, i32) = (88, 32);
/// How many characters of a title it shows.
const LONG: usize = 28;
/// How many links back the trail goes.
const MOST: usize = 32;

/* API STRUCTURES */

/// Where links were followed from, latest last.
#[derive(Default)]
pub(crate) struct Trail {
    traces: Vec<Trace>,
}

/// Where a link was followed from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Trace {
    /// What it is called there.
    pub(crate) name: String,
    /// The view of it.
    pub(crate) view: Viewport,
    /// The width of the screen it was seen on.
    pub(crate) wide: i32,
    /// The document, and its version on view.
    pub(crate) to: Location,
}

/* IMPLEMENTATIONS */

impl Trail {
    /// Takes `trace` as where a link was followed from last.
    pub(crate) fn push(&mut self, trace: Trace) {
        self.traces.push(trace);
        let extra = self
            .traces
            .len()
            .saturating_sub(MOST);
        self.traces.drain(..extra);
    }

    /// Where the last link was followed from, which is let go of.
    pub(crate) fn pop(&mut self) -> Option<Trace> {
        self.traces.pop()
    }

    /// Lets go of what was followed from `docs`, which are gone.
    pub(crate) fn forget(&mut self, docs: &[DocID]) {
        self.traces
            .retain(|trace| !docs.contains(&trace.to.path.doc));
    }

    /// Whether there is nowhere to go back to.
    pub(crate) fn is_empty(&self) -> bool {
        self.traces.is_empty()
    }

    /// Lets go of it all. Returns the area of a `size` screen to repaint.
    pub(crate) fn clear(&mut self, size: (i32, i32)) -> Area {
        let area = self
            .traces
            .last()
            .map(|trace| area(&slots(trace, ()), size))
            .unwrap_or_default();
        self.traces.clear();
        area
    }

    /// Adds the way back to the last trace, if any, as widget `id`, on a
    /// `size` screen.
    pub(crate) fn view<I>(&self, scene: &mut Scene<I>, id: I, size: (i32, i32))
    where
        I: Copy + Eq + Hash,
    {
        let Some(trace) = self.traces.last() else {
            return;
        };
        let slots = slots(trace, id);
        let Some((x, y, ..)) = area(&slots, size).bounds() else {
            return;
        };
        widget::bar(scene, id, (x, y), TALL.0, &slots);
    }
}

/// What the floater leading back to `trace` says, as widget `id`.
fn slots<I>(trace: &Trace, id: I) -> [Slot<I>; 1] {
    let name = widget::cut(&trace.name, LONG);
    [Slot::Word {
        text: format!("Back to {name}"),
        mode: Mode::Button,
        kind: BODY_STRONG,
        id,
    }]
}

/// Where the floater of `slots` is on a `size` screen.
fn area<I>(slots: &[Slot<I>], size: (i32, i32)) -> Area {
    let wide = widget::wide(slots);
    let at = ((size.0 - wide) / 2, size.1 - TALL.0 - TALL.1);
    Area::sized(at.0, at.1, wide, TALL.0)
}
