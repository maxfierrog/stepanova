//! # Paper Module
//!
//! What kind of document is on the desk, chosen once, from its root, when
//! it opens: a note, an endless canvas; a book, a PDF read page by page,
//! with its pages' layout; or an AI session, its turns arranged. A note is
//! paired with its paper here alone, and each kind answers the questions
//! whose answers differ between them, every answer one exhaustive match.

use std::sync::Arc;

use stepanova_core::geom;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Highlight;
use stepanova_core::glyph::Stroke;
use stepanova_core::meta::Last;

use crate::canvas::layout::Layout;
use crate::canvas::note::Note;
use crate::canvas::preview;
use crate::canvas::preview::cover;
use crate::canvas::preview::preview;
use crate::canvas::reading::Reading;
use crate::canvas::session::Heard;
use crate::canvas::session::Turns;
use crate::ports::Ports;
use crate::ui::geom::Area;
use crate::ui::paint::Strip;
use crate::ui::scene::Picture;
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
    /// `doc` as the kind of paper its root says it is: a book, opened
    /// through `ports`, if it is a PDF; a session, its turns arranged; or a
    /// note. Nothing if its book cannot be opened, or its root is not a
    /// document's.
    pub(crate) fn of(doc: &Doc, ports: &Ports) -> Option<Paper> {
        match doc.body(GlyphID::ROOT)? {
            Body::Pdf(pdf) => {
                let book = ports.book(pdf.media)?;
                Some(Paper::Book(Box::new(Reading::new(book))))
            },
            Body::Session(_) => Some(Paper::Session(Turns::new(
                doc,
                None,
                &Heard::new(),
            )?)),
            Body::Canvas => Some(Paper::Note),
            Body::Highlight(_)
            | Body::Portal(_)
            | Body::Raster(_)
            | Body::Stroke(_)
            | Body::Reply(_)
            | Body::Turn(_)
            | Body::Page
            | Body::Opaque(_)
            | Body::Snap => None,
        }
    }

    /// The paper of `doc`, another version of the same document, if it
    /// needs one of its own: a session's turns are arranged anew, those
    /// closed in both kept as this paper laid them out, while a book's
    /// pages and a note's nothing stay as they are.
    pub(crate) fn again(&self, doc: &Doc) -> Option<Paper> {
        match self {
            Paper::Session(turns) => {
                let again = Turns::new(doc, Some(turns), &Heard::new())?;
                Some(Paper::Session(again))
            },
            Paper::Book(_) | Paper::Note => None,
        }
    }

    /// The note holding `doc` on this paper, laid out by it, seen from
    /// `view`.
    pub(crate) fn note(&self, doc: Doc, view: Viewport) -> Note {
        let mut note = Note::open(doc, self.layout());
        note.look(view);
        note
    }

    /// Fetches the figures it shows and lacks: a session's answers'.
    pub(crate) fn develop(&mut self, ports: &Ports) {
        match self {
            Paper::Session(turns) => turns.develop(ports),
            Paper::Book(_) | Paper::Note => {},
        }
    }

    /// Fetches what it shows from `view` in `frame` and lacks: a book's
    /// pages, a session's figures.
    pub(crate) fn prepare(
        &mut self,
        view: &Viewport,
        frame: Area,
        ports: &Ports,
    ) {
        match self {
            Paper::Book(reading) => reading.prepare(view, frame, ports),
            Paper::Session(turns) => turns.develop(ports),
            Paper::Note => {},
        }
    }

    /// Paints what it shows from `view` under the strokes over `strip`: a
    /// book's pages, or a session's ground and boxes; a note, nothing.
    pub(crate) fn paint(&self, view: &Viewport, strip: &mut Strip) {
        match self {
            Paper::Book(reading) => reading
                .pages()
                .paint(view, &mut strip.pixels()),
            Paper::Session(turns) => turns.paint(view, strip),
            Paper::Note => {},
        }
    }

    /// The highlights a highlighter `stroke` makes across the text it
    /// shows of `doc`: a book's pages' text, or a session's answers'; a
    /// note has none.
    pub(crate) fn highlight(
        &mut self,
        stroke: &Stroke,
        doc: &Doc,
    ) -> Vec<(GlyphID, Highlight)> {
        match self {
            Paper::Book(reading) => reading
                .pages_mut()
                .highlight(stroke)
                .into_iter()
                .map(|(page, mark)| (GlyphID::page(page as u32), mark))
                .collect(),
            Paper::Session(turns) => turns.highlight(stroke, doc),
            Paper::Note => Vec::new(),
        }
    }

    /// Whether the agent works on it: in a session.
    pub(crate) fn agent(&self) -> bool {
        match self {
            Paper::Session(_) => true,
            Paper::Book(_) | Paper::Note => false,
        }
    }

    /// Whether what is chosen on it may be a page whole, enclosing nothing
    /// else, and nothing pastes on it: on a book.
    pub(crate) fn whole(&self) -> bool {
        match self {
            Paper::Book(_) => true,
            Paper::Session(_) | Paper::Note => false,
        }
    }

    /// The preview of `note`, on this paper, as its view shows it on a
    /// `size` screen: a book's page as its cover, a session painted as the
    /// desk paints it, or a note's strokes.
    pub(crate) fn cover(
        &self,
        note: &Note,
        size: (i32, i32),
    ) -> Option<Picture> {
        let view = note.view();
        match self {
            Paper::Book(reading) => {
                let page = reading
                    .last(&view)
                    .page
                    .unwrap_or(0) as usize;
                cover(reading.pages().book(), note.doc(), page)
            },
            Paper::Session(turns) => preview::session(turns, note, size),
            Paper::Note => preview(note, view, size.0),
        }
    }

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

#[cfg(test)]
mod test {
    use super::*;

    use std::sync::mpsc::channel;

    use crate::canvas::session::blank;

    #[test]
    fn the_root_chooses_the_paper_and_the_paper_answers_for_its_kind() {
        let ports = Ports::new(channel().0, channel().0, channel().0);
        let session = blank();
        let note = Doc::new(Body::Canvas);
        let stray = Doc::new(Body::Snap);
        let of = |doc: &Doc| Paper::of(doc, &ports);
        assert!(matches!(of(&session), Some(Paper::Session(_))));
        assert!(matches!(of(&note), Some(Paper::Note)));
        assert!(of(&stray).is_none(), "a root no document has");
        let (sessions, notes) = (of(&session).unwrap(), Paper::Note);
        assert!(
            sessions.again(&session).is_some(),
            "a version's own turns"
        );
        assert!(notes.again(&note).is_none());
        assert!(
            !sessions.whole() && !notes.whole(),
            "only a book's pages"
        );
        let size = (1620, 2160);
        let view = sessions.start(None, size.0);
        let shown = sessions.note(session, view);
        assert!(
            sessions
                .cover(&shown, size)
                .is_some()
        );
        let written = notes.note(note, Viewport::default());
        assert!(
            notes
                .cover(&written, size)
                .is_some()
        );
    }
}
