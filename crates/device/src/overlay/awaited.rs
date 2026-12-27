//! # Awaited Module
//!
//! The document the person asked for whose content is on the server alone:
//! where to go once it is here, and a floater at the foot of the screen that
//! says it is on its way, and how far, or that it comes once the server is in reach, or why
//! it did not come, or that it is gone or does not read. It stops waiting for
//! it at a tap, or once the person goes on to something else.

use std::hash::Hash;

use stepanova_core::hash::DocID;
use stepanova_ui::geom::Area;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::widget;
use stepanova_ui::widget::Mode;
use stepanova_ui::widget::Slot;

use crate::canvas::trail::Trace;
use crate::ports::Location;

/* CONSTANTS */

/// How far up the floater goes to clear another at the foot of the screen.
pub(crate) const LIFT: i32 = 108;
/// The height of the floater.
const TALL: i32 = 88;
/// How many characters of a title it shows.
const LONG: usize = 28;
/// How many characters of a reason it shows.
const REASON: usize = 48;
/// How far in its words start.
const INSET: i32 = 38;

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
    /// How many bytes of it are here, and of how many, once that is known.
    pub(crate) far: Option<(u64, u64)>,
    /// Why it did not come, if it did not.
    pub(crate) why: Option<String>,
    /// Whether it is a template, to begin a copy of.
    pub(crate) copied: bool,
    /// Where to go once it is here.
    pub(crate) to: Location,
    text: Option<String>,
    title: String,
}

/* IMPLEMENTATIONS */

impl Awaited {
    /// The document of `to`, titled `title`, waited for to go to `to`.
    pub(crate) fn new(to: Location, title: &str) -> Self {
        Self {
            title: widget::cut(title, LONG),
            copied: false,
            trace: None,
            text: None,
            why: None,
            far: None,
            to,
        }
    }

    /// The document of `to`, titled `title`, with nothing left of it to go
    /// to.
    pub(crate) fn lost(to: Location, title: &str) -> Self {
        Self::said(to, title, |title| {
            format!("“{title}” is gone, and so is this version of it")
        })
    }

    /// The document of `to`, titled `title`, gone to as it is, since the
    /// version `to` names is gone.
    pub(crate) fn late(to: Location, title: &str) -> Self {
        Self::said(to, title, |title| {
            format!("That version is gone: this is “{title}” as it is")
        })
    }

    /// The document of `to`, titled `title`, which is here but does not
    /// read.
    pub(crate) fn unread(to: Location, title: &str) -> Self {
        Self::said(to, title, |title| {
            format!("The tablet cannot read “{title}”")
        })
    }

    /// The document of `to`, no longer waited for: `says` makes what is
    /// said of it from `title`, as much of it as shows.
    fn said(
        to: Location,
        title: &str,
        says: impl FnOnce(&str) -> String,
    ) -> Self {
        let waits = Self::new(to, title);
        Self {
            text: Some(says(&waits.title)),
            ..waits
        }
    }

    /// Waits for it, whatever it said until now.
    pub(crate) fn again(&mut self) {
        self.text = None;
        self.why = None;
    }

    /// Whether it is `doc` that is waited for.
    pub(crate) fn waits(&self, doc: DocID) -> bool {
        self.text.is_none() && self.to.path.doc == doc
    }

    /// Adds the floater to a `size` screen, saying the document is on its
    /// way if the server is in reach, as `online` says.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        size: (i32, i32),
        online: bool,
    ) {
        let title = &self.title;
        let (text, stop) = match (&self.why, online) {
            _ if self.text.is_some() => (
                self.text
                    .clone()
                    .unwrap_or_default(),
                "Close",
            ),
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
                text: text.clone(),
                mode: Mode::Label,
                id: Id::Card,
                kind: BODY,
            },
            Slot::Rule,
            Slot::Word {
                text: stop.to_owned(),
                mode: Mode::Button,
                id: Id::Stop,
                kind: BODY_STRONG,
            },
        ];
        let card = widget::floater(scene, Id::Card, size, TALL, &slots);
        let going = online && self.why.is_none() && self.text.is_none();
        if let Some(far) = self.far.filter(|_| going) {
            let (x, _, _, foot) = card.bounds().unwrap_or_default();
            let wide = widget::measure(&text, BODY);
            let line = Area::sized(x + INSET, foot - 18, wide, 6);
            widget::gauge(scene, Id::Card, line, far);
        }
    }
}
