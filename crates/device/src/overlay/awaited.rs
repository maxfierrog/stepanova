//! # Awaited Module
//!
//! The document the person asked for whose content is on the server alone:
//! where to go once it is here, and a floater at the foot of the screen that
//! says it is on its way, or that it comes once the server is in reach, or
//! why it did not come. It stops waiting for it at a tap, or once the person
//! goes on to something else.

use std::hash::Hash;

use crate::canvas::trail::Trace;
use crate::ports::Location;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::widget;
use crate::ui::widget::Mode;
use crate::ui::widget::Slot;

/* CONSTANTS */

/// How far up the floater goes to clear another at the foot of the screen.
pub(crate) const LIFT: i32 = 108;
/// The height of the floater.
const TALL: i32 = 88;
/// How many characters of a title it shows.
const LONG: usize = 28;
/// How many characters of a reason it shows.
const REASON: usize = 48;

/* ENUMERATIONS */

/// The widgets of the floater.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// Stops waiting.
    Stop,
    /// Everything else.
    Card,
}

/* API STRUCTURES */

/// A document waited for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Awaited {
    /// Where the person was, if they followed a link.
    pub(crate) trace: Option<Trace>,
    /// Why it did not come, if it did not.
    pub(crate) why: Option<String>,
    /// Where to go once it is here.
    pub(crate) to: Location,
    title: String,
}

/* IMPLEMENTATIONS */

impl Awaited {
    /// The document of `to`, titled `title`, waited for to go to `to`.
    pub(crate) fn new(to: Location, title: &str) -> Self {
        Self {
            title: widget::cut(title, LONG),
            trace: None,
            why: None,
            to,
        }
    }

    /// Adds the floater to a `size` screen, saying the document is on its
    /// way if the server is in reach, as `online` says.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        size: (i32, i32),
        online: bool,
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let title = &self.title;
        let (text, stop) = match (&self.why, online) {
            (Some(why), _) => {
                let why = widget::cut(why, REASON);
                (format!("“{title}” did not come: {why}"), "Close")
            },
            (None, true) => (format!("Getting “{title}”"), "Cancel"),
            (None, false) => (
                format!("“{title}” opens once the server is in reach"),
                "Cancel",
            ),
        };
        let slots = [
            Slot::Word {
                text,
                mode: Mode::Label,
                id: Id::Card.into(),
                kind: BODY,
            },
            Slot::Rule,
            Slot::Word {
                text: stop.to_owned(),
                mode: Mode::Button,
                id: Id::Stop.into(),
                kind: BODY_STRONG,
            },
        ];
        widget::floater(scene, Id::Card.into(), size, TALL, &slots);
    }
}
