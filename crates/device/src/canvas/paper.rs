//! # Paper Module
//!
//! What kind of document is on the desk, chosen once when it opens: a note,
//! an endless canvas; a book, a PDF read page by page, with its pages'
//! layout; or an AI session, its turns arranged. Each kind answers the
//! questions whose answers differ between them.

use std::sync::Arc;

use stepanova_core::geom;
use stepanova_core::meta::Last;

use crate::canvas::layout::Layout;
use crate::canvas::reading::Reading;
use crate::canvas::session::Turns;
use crate::ui::viewport::Viewport;

/* ENUMERATIONS */

/// The kind of document on the desk.
#[derive(Default)]
pub(crate) enum Paper {
    /// A PDF, read page by page.
    Book(Box<Reading>),
    /// An AI session.
    Session(Turns),
    /// A handwritten note.
    #[default]
    Note,
}

/* IMPLEMENTATIONS */

impl Paper {
    /// The book, if it is one.
    pub(crate) fn book(&self) -> Option<&Reading> {
        match self {
            Paper::Book(reading) => Some(reading),
            Paper::Session(_) | Paper::Note => None,
        }
    }

    /// The book, to change, if it is one.
    pub(crate) fn book_mut(&mut self) -> Option<&mut Reading> {
        match self {
            Paper::Book(reading) => Some(reading),
            Paper::Session(_) | Paper::Note => None,
        }
    }

    /// Where its frames sit, if it has any.
    pub(crate) fn layout(&self) -> Option<Arc<Layout>> {
        match self {
            Paper::Book(reading) => Some(reading.shared()),
            Paper::Session(turns) => Some(turns.shared()),
            Paper::Note => None,
        }
    }

    /// Where it opens on a `width` pixel screen: at `last`, a screen left
    /// before, if given; otherwise a book with its pages fitted to the
    /// screen's width, as in the reading design, a session with its turns
    /// fitted the same way, as in the session design, and a note at its
    /// origin.
    pub(crate) fn start(&self, last: Option<Last>, width: i32) -> Viewport {
        let origin = geom::Point::default();
        match (self, last) {
            (Paper::Session(_) | Paper::Note, Some(last)) => {
                Viewport::from(last, origin)
            },
            (Paper::Book(reading), Some(last)) => reading.resume(last),
            (Paper::Session(turns), None) => turns.fit(width),
            (Paper::Book(reading), None) => reading.fit(width),
            (Paper::Note, None) => Viewport::default(),
        }
    }
}
