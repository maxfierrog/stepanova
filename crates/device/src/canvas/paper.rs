//! # Paper Module
//!
//! What kind of document is on the desk, chosen once, from its root, when
//! it opens: a note, an endless canvas; a book, read page by page,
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
use stepanova_core::meta::Root;
use stepanova_core::profile::Size;
use stepanova_core::session::Turn;
use stepanova_draw::sheet::Printed;
use stepanova_ui::bubble::applet::Things;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::Point;
use stepanova_ui::paint::Strip;
use stepanova_ui::scene::Picture;
use stepanova_ui::viewport::Viewport;
use tiny_skia::Color;
use tiny_skia::Pixmap;
use tiny_skia::Transform;

use crate::canvas::focus::Focus;
use crate::canvas::focus::roam;
use crate::canvas::layout::Layout;
use crate::canvas::note::Note;
use crate::canvas::panels::Paging;
use crate::canvas::preview;
use crate::canvas::preview::cover;
use crate::canvas::preview::jacket;
use crate::canvas::preview::preview;
use crate::canvas::reading::Reading;
use crate::canvas::session::Heard;
use crate::canvas::session::Turns;
use crate::ports::Ports;
use crate::reader::volume::Volume;

/* CONSTANTS */

/// The pixels per point an image of a page is taken at, at least.
const DPI: f32 = 229.0 / 72.0;

/* ENUMERATIONS */

/// The kind of document on the desk.
pub(crate) enum Paper {
    /// A PDF or an EPUB, read page by page.
    Book(Box<Reading>),
    /// An AI session.
    Session(Box<Turns>),
    /// A handwritten note, and what is printed on its paper.
    Note(Printed),
}

/* IMPLEMENTATIONS */

impl Default for Paper {
    /// A blank note's.
    fn default() -> Self {
        Paper::Note(Printed::default())
    }
}

impl Paper {
    /// `doc` as the kind of paper its root says it is: a book, opened
    /// through `ports`, if it is a PDF or an EPUB; a session, its turns
    /// arranged and its answers' text of `size`; or a note. Nothing if its
    /// book cannot be opened, or its root is not a document's.
    pub(crate) fn of(doc: &Doc, size: Size, ports: &Ports) -> Option<Paper> {
        match doc.body(GlyphID::ROOT)? {
            Body::Pdf(pdf) => {
                let book = ports.book(pdf.media)?;
                Some(Paper::Book(Box::new(Reading::new(book))))
            },
            Body::Epub(epub) => {
                let tome = ports.tome(epub.media)?;
                Some(Paper::Book(Box::new(Reading::bound(tome))))
            },
            Body::Session(_) => Turns::new(
                doc,
                (size, None),
                (&Heard::new(), &Things::default()),
            )
            .map(Box::new)
            .map(Paper::Session),
            Body::Canvas => Some(Paper::Note(Printed::of(doc))),
            Body::Highlight(_)
            | Body::Portal(_)
            | Body::Raster(_)
            | Body::Stroke(_)
            | Body::Applet(_)
            | Body::Backdrop(_)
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
                Some(Paper::Session(Box::new(turns.again(doc)?)))
            },
            Paper::Book(_) | Paper::Note(_) => None,
        }
    }

    /// The note holding `doc` on this paper, laid out by it, seen from
    /// `view`.
    pub(crate) fn note(&self, doc: Doc, view: Viewport) -> Note {
        let mut note = Note::open(doc, self.layout());
        note.look(view);
        note
    }

    /// Fetches the figures it shows and lacks: a session's answers', or what
    /// is printed on a note.
    pub(crate) fn develop(&mut self, ports: &Ports) {
        match self {
            Paper::Session(turns) => turns.develop(ports),
            Paper::Note(printed) => printed.develop(|hash| ports.media(hash)),
            Paper::Book(_) => {},
        }
    }

    /// Fetches what it shows from `view` in `frame` and lacks: a book's
    /// pages, a session's figures, what is printed on a note.
    pub(crate) fn prepare(
        &mut self,
        view: &Viewport,
        frame: Area,
        ports: &Ports,
    ) {
        match self {
            Paper::Book(reading) => reading.prepare(view, frame, ports),
            Paper::Session(turns) => turns.develop(ports),
            Paper::Note(printed) => printed.develop(|hash| ports.media(hash)),
        }
    }

    /// Paints what it shows from `view` under the strokes over `strip`: a
    /// book's pages, a session's ground and boxes, or what is printed on a
    /// note's paper.
    pub(crate) fn paint(&self, view: &Viewport, strip: &mut Strip) {
        match self {
            Paper::Book(reading) => reading
                .pages()
                .paint(view, &mut strip.pixels()),
            Paper::Session(turns) => turns.paint(view, strip),
            Paper::Note(printed) if printed.is_empty() => {},
            Paper::Note(printed) => strip.lay(|out, at| {
                printed.paint(out, view.points(at));
            }),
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
            Paper::Book(reading) => {
                let root = reading.root();
                let holder = |page: usize| match root {
                    Root::Epub => GlyphID::ROOT,
                    _ => GlyphID::page(page as u32),
                };
                let marks = reading
                    .pages_mut()
                    .highlight(stroke);
                if let Some((_, mark)) = marks.first() {
                    reading.touch(&mark.span);
                }
                marks
                    .into_iter()
                    .map(|(page, mark)| (holder(page), mark))
                    .collect()
            },
            Paper::Session(turns) => turns.highlight(stroke, doc),
            Paper::Note(_) => Vec::new(),
        }
    }

    /// Whether the agent works on it: in a session.
    pub(crate) fn agent(&self) -> bool {
        matches!(self, Paper::Session(_))
    }

    /// Whether glyph `owner` of `doc` shows something of its own within
    /// `region`, in document space, there to be taken whatever is written on
    /// it: a PDF's page, an answer, or what is printed on a note's paper.
    pub(crate) fn shows(
        &self,
        doc: &Doc,
        (owner, region): (GlyphID, geom::Rect),
    ) -> bool {
        match self {
            Paper::Session(_) => {
                matches!(doc.turn(owner), Some(Turn::Reply { .. }))
            },
            Paper::Book(reading) => {
                reading.root() == Root::Pdf && owner.number().is_some()
            },
            Paper::Note(printed) => {
                let area = printed.area(Some(region));
                let meets = area.and_then(|area| area.meet(region));
                owner == GlyphID::ROOT && meets.is_some()
            },
        }
    }

    /// What glyph `owner` of `doc` shows of its own within `region`, in
    /// document space, as an image, its highlighted text included, as close
    /// as `view` or closer; nothing if it shows nothing there.
    pub(crate) fn picture(
        &self,
        doc: &Doc,
        (owner, region): (GlyphID, geom::Rect),
        view: Viewport,
    ) -> Option<Pixmap> {
        match self {
            Paper::Book(reading) => {
                let page = owner.number()?;
                let layout = reading.layout();
                let region = region.moved(-layout.offset(owner)?);
                let scale = DPI.max(view.density());
                let book = reading.pages().book();
                let mut image = book.picture(page as usize, region, scale)?;
                preview::highlight(&mut image, doc, owner, region);
                Some(image)
            },
            Paper::Session(turns) => turns.picture(owner, region, view),
            Paper::Note(printed) => {
                let (view, (w, h)) = preview::around(region, view)?;
                let mut image = Pixmap::new(w as u32, h as u32)?;
                image.fill(Color::WHITE);
                let at = view.points(Transform::identity());
                printed.paint(&mut image.as_mut(), at);
                Some(image)
            },
        }
    }

    /// The session's turns, if it is one.
    pub(crate) fn turns(&self) -> Option<&Turns> {
        match self {
            Paper::Session(turns) => Some(turns),
            Paper::Book(_) | Paper::Note(_) => None,
        }
    }

    /// The preview of `note`, on this paper, as its view shows it on a
    /// screen `wide` pixels wide: a book's page as its cover, a session
    /// painted as the desk paints it, or a note's strokes.
    pub(crate) fn cover(&self, note: &Note, wide: i32) -> Option<Picture> {
        let view = note.view();
        match self {
            Paper::Book(reading) => match reading.pages().book() {
                Volume::Epub(edition) => jacket(edition.tome()),
                Volume::Pdf(book) => cover(book, note, reading.current(&view)),
            },
            Paper::Session(turns) => preview::session(turns, note, wide),
            Paper::Note(printed) => preview(note, (view, printed), wide),
        }
    }

    /// The book, if it is one.
    pub(crate) fn book(&self) -> Option<&Reading> {
        match self {
            Paper::Book(reading) => Some(reading),
            Paper::Session(_) | Paper::Note(_) => None,
        }
    }

    /// The book, to change, if it is one.
    pub(crate) fn book_mut(&mut self) -> Option<&mut Reading> {
        match self {
            Paper::Book(reading) => Some(reading),
            Paper::Session(_) | Paper::Note(_) => None,
        }
    }

    /// Where its frames sit, if it has any.
    pub(crate) fn layout(&self) -> Option<Arc<Layout>> {
        match self {
            Paper::Book(reading) => Some(reading.shared()),
            Paper::Session(turns) => Some(turns.shared()),
            Paper::Note(_) => None,
        }
    }

    /// The view of `note`, on this paper, after fingers moved from `from`
    /// to `to` over its view on a screen `wide` across, and whether a zoom
    /// stopped there.
    pub(crate) fn pinch(
        &self,
        note: &Note,
        (from, to): ([Point; 2], [Point; 2]),
        wide: i32,
    ) -> (Viewport, bool) {
        let view = note.view();
        match self.focus() {
            Some((focus, layout)) => focus.pinch(layout, &view, (from, to)),
            None => roam(&view, (from, to), wide, note.room()),
        }
    }

    /// Takes that the person moved the view to `view`. Returns it as the
    /// document is seen from there.
    pub(crate) fn begin(&mut self, view: Viewport) -> Viewport {
        match self.focus_mut() {
            Some((focus, layout)) => focus.begin(layout, view),
            None => view,
        }
    }

    /// The view on a screen now `wide` across of what `view` showed: a book
    /// or a session, whose frames have a width, as [`Focus::widen`] has it,
    /// and a note at the scale it is written at.
    pub(crate) fn widen(&mut self, view: Viewport, wide: i32) -> Viewport {
        match self {
            Paper::Book(reading) => reading.widen(view, wide),
            Paper::Session(turns) => {
                let (focus, layout) = turns.focus_mut();
                focus.widen(layout, view, wide)
            },
            Paper::Note(_) => view,
        }
    }

    /// The page or the turn in focus at `view`, from 1, and how many there
    /// are, unless it is a note.
    pub(crate) fn paging(&self, view: &Viewport) -> Option<(usize, usize)> {
        if let Paper::Book(reading) = self {
            return Some(reading.paging(view));
        }
        let (focus, layout) = self.focus()?;
        Some((focus.current(layout, view) + 1, layout.len()))
    }

    /// The view a paging item goes to from `view`, if that is its way.
    pub(crate) fn turn(
        &self,
        view: &Viewport,
        turn: Paging,
    ) -> Option<Viewport> {
        let (focus, layout) = self.focus()?;
        focus.turn(layout, view, turn)
    }

    /// The view from `view` of page or turn `n`, from 0, as a paging item
    /// has it, unless it is a note.
    pub(crate) fn reach(&self, view: &Viewport, n: usize) -> Option<Viewport> {
        let (focus, layout) = self.focus()?;
        Some(focus.reach(layout, view, n))
    }

    /// The screen `view` shows, to come back to: kept relative to the page
    /// or the turn in focus, or to a note's origin.
    pub(crate) fn last(&self, view: &Viewport) -> Last {
        let last = match self.focus() {
            Some((focus, layout)) => focus.last(layout, view),
            None => view.last(None, geom::Point::default()),
        };
        self.book()
            .map_or(last, |reading| reading.placed(last, view))
    }

    /// Where it opens on a `width` pixel screen: at `last`, a screen left
    /// before, if given; otherwise at the top, a book's first page or a
    /// session's first turn as wide as the screen, as a note is.
    pub(crate) fn start(&mut self, last: Option<Last>, width: i32) -> Viewport {
        let origin = geom::Point::default();
        match (self, last) {
            (Paper::Session(turns), Some(last)) => {
                let (focus, layout) = turns.focus_mut();
                focus.resume(layout, last, width)
            },
            (Paper::Session(turns), None) => turns.fit(width),
            (Paper::Book(reading), Some(last)) => reading.resume(last, width),
            (Paper::Book(reading), None) => reading.fit(width),
            (Paper::Note(_), Some(last)) => Viewport::from(last, origin),
            (Paper::Note(_), None) => Viewport::default(),
        }
    }

    /// Where the person is in it, and where its frames sit, if it has any.
    fn focus(&self) -> Option<(&Focus, &Layout)> {
        match self {
            Paper::Book(reading) => Some(reading.focus()),
            Paper::Session(turns) => Some(turns.focus()),
            Paper::Note(_) => None,
        }
    }

    /// The same, to change where they are.
    fn focus_mut(&mut self) -> Option<(&mut Focus, &Layout)> {
        match self {
            Paper::Book(reading) => Some(reading.focus_mut()),
            Paper::Session(turns) => Some(turns.focus_mut()),
            Paper::Note(_) => None,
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
        let of = |doc: &Doc| Paper::of(doc, Size::Medium, &ports);
        assert!(matches!(of(&session), Some(Paper::Session(_))));
        assert!(matches!(of(&note), Some(Paper::Note(_))));
        assert!(of(&stray).is_none(), "a root no document has");
        let (mut sessions, notes) = (of(&session).unwrap(), Paper::default());
        assert!(
            sessions.again(&session).is_some(),
            "a version's own turns"
        );
        assert!(notes.again(&note).is_none());
        let root = GlyphID::ROOT;
        let near = geom::Rect::default();
        assert!(
            !sessions.shows(&session, (root, near))
                && !notes.shows(&note, (root, near)),
            "only a book's pages and answers"
        );
        let wide = 1620;
        let view = sessions.start(None, wide);
        let shown = sessions.note(session, view);
        assert!(
            sessions
                .cover(&shown, wide)
                .is_some()
        );
        let written = notes.note(note, Viewport::default());
        assert!(
            notes
                .cover(&written, wide)
                .is_some()
        );
    }
}
