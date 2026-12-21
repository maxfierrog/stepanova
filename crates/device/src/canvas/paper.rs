//! # Paper Module
//!
//! What kind of document is on the desk, chosen once when it opens: a note,
//! an endless canvas; or a book, a PDF read page by page, with its pages'
//! layout. Each kind answers the questions whose answers differ between
//! them.

use std::sync::Arc;

use crate::canvas::layout::Layout;
use crate::canvas::reading::Reading;

/* ENUMERATIONS */

/// The kind of document on the desk.
#[derive(Default)]
pub(crate) enum Paper {
    /// A PDF, read page by page.
    Book(Box<Reading>),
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
            Paper::Note => None,
        }
    }

    /// The book, to change, if it is one.
    pub(crate) fn book_mut(&mut self) -> Option<&mut Reading> {
        match self {
            Paper::Book(reading) => Some(reading),
            Paper::Note => None,
        }
    }

    /// Where its frames sit, if it has any.
    pub(crate) fn layout(&self) -> Option<Arc<Layout>> {
        self.book().map(Reading::shared)
    }
}
