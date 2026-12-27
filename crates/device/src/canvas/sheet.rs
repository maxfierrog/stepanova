//! # Sheet Module
//!
//! What the desk holds of the note on it, put down together when the note is
//! left: the note and where it stands in the store, the kind of paper it is,
//! the past version on view, the card over it, what is chosen on it, and the
//! links that lead to it, gathered by region. Everything the note does that
//! needs none of the desk's instruments is done here: how it is seen and moved
//! through; its store bookkeeping, every edit journaled as it is made and the
//! note checkpointed after a quiet minute, after ten of writing, and whenever
//! it is left (a new note reaches the store only with its first edit), and its
//! versions, minted, shown read-only and forked; its links and their regions;
//! and choosing, capturing and editing ink.

use stepanova_core::applet::Value;
use stepanova_core::capture;
use stepanova_core::capture::Source;
use stepanova_core::digest::Print;
use stepanova_core::digest::digest;
use stepanova_core::edit::Edit;
use stepanova_core::entry::Fact;
use stepanova_core::geom;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Scale;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Highlight;
use stepanova_core::glyph::Raster;
use stepanova_core::glyph::Spot;
use stepanova_core::glyph::Stroke;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::hash::Hash as Digest;
use stepanova_core::link;
use stepanova_core::link::Key;
use stepanova_core::link::Link;
use stepanova_core::meta::Change;
use stepanova_core::meta::Last;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::path::Path;
use stepanova_core::path::Selector;
use stepanova_core::path::Span;
use stepanova_core::portal::Origin;
use stepanova_core::portal::Stamped;
use stepanova_core::profile::Open;
use stepanova_core::profile::Size;
use stepanova_core::session;
use stepanova_core::session::Answer;
use stepanova_core::session::Asked;
use stepanova_core::session::Turn;
use stepanova_core::version;
use stepanova_core::version::Bump;
use stepanova_core::wire::JobState;
use stepanova_ui::bubble::applet::Choice;
use stepanova_ui::bubble::fold::Peek;
use stepanova_ui::bubble::things::Things;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::Point;
use stepanova_ui::ink::Shape;
use stepanova_ui::list::Scroll;
use stepanova_ui::paint::Class;
use stepanova_ui::paint::Strip;
use stepanova_ui::viewport::Viewport;
use stepanova_ui::viewport::middle;

use std::iter;
use std::time::Duration;
use std::time::Instant;

use crate::canvas::note::Note;
use crate::canvas::panels::Access;
use crate::canvas::panels::Paging;
use crate::canvas::panels::Rubber;
use crate::canvas::paper::Paper;
use crate::canvas::quote;
use crate::canvas::selection::Act;
use crate::canvas::selection::Kind;
use crate::canvas::selection::Offer;
use crate::canvas::selection::Selection;
use crate::canvas::selection::Whole;
use crate::canvas::session::Heard;
use crate::canvas::session::Known;
use crate::canvas::session::Turns;
use crate::os::clock::day;
use crate::os::clock::instant;
use crate::os::clock::stamp;
use crate::os::random::fresh;
use crate::overlay::destinations;
use crate::overlay::destinations::Destinations;
use crate::overlay::finder::Finder;
use crate::overlay::versions::Timeline;
use crate::overlay::versions::Versions;
use crate::ports::Arrival;
use crate::ports::Cue;
use crate::ports::Goal;
use crate::ports::Loaded;
use crate::ports::Location;
use crate::ports::Minting;
use crate::ports::Outcome;
use crate::ports::Ports;
use crate::ports::Written;
use crate::reader::worker::Done;

/* CONSTANTS */

/// How long a note is left alone before it is checkpointed.
const QUIET: Duration = Duration::from_secs(60);
/// The longest it waits for that while it is written in without a rest, as
/// only what is checkpointed is backed up.
const LONG: Duration = Duration::from_secs(600);
/// The same while its edits cannot be journaled, so that nothing else has
/// what is written.
const SOON: Duration = Duration::from_secs(5);
/// How far around ink or something pasted its outline goes, and around a
/// highlight, whose lines are close, in panel pixels.
const ROUND: i64 = 12;
const CLOSE: i64 = 4;
/// How far past the screen an outline of it lies: what stays at its edge
/// is not drawn.
const BESIDE: i32 = 8;
/// The room kept under the sheet a question waits on, or failed with.
const UNDER: i32 = 40;

/* ENUMERATIONS */

/// The card open over the note, if any: one at a time, each closed by its
/// close button, a tap outside it, or leaving the note.
pub(super) enum Card {
    Destinations(Destinations),
    Versions(Versions),
    /// The outline, or what was found, and how far it is scrolled.
    Outline(Scroll),
    /// How an EPUB is set.
    Type,
}

/* API STRUCTURES */

/// What the desk holds of the note on it, all of it put down together when
/// the note is left: the note and its entry, the past version on view, the
/// kind of paper it is, the card over it, what is chosen on it, the links
/// that lead to it, what is looked for in it, how many of its edits, what
/// heard of its questions, and what known of what its interactive bubbles are
/// of, a session's turns were last arranged with, and what of it is on view.
#[derive(Default)]
pub(crate) struct Sheet {
    pub(super) arrivals: Vec<Arrival>,
    pub(super) chosen: Option<Selection>,
    pub(super) regions: Vec<Region>,
    pub(super) card: Option<Card>,
    pub(super) viewing: Viewing,
    pub(super) arranged: Option<u64>,
    pub(super) things: Things,
    pub(super) finder: Finder,
    pub(super) heard: Heard,
    pub(super) paper: Paper,
    pub(super) entry: Entry,
    pub(super) note: Note,
}

/// What of the note is on view: nothing, as no note is open; its working
/// copy; a past version, read-only, in its place; or a past version of a
/// note with no working copy, gone.
#[derive(Default)]
pub(super) enum Viewing {
    #[default]
    Closed,
    Working,
    Past(Past),
    Ghost(Past),
}

/// A past version on view, read-only, in place of the working copy: what
/// checkpoint `head` holds.
pub(super) struct Past {
    pub(super) paper: Option<Paper>,
    pub(super) head: Digest,
    pub(super) note: Note,
}

/// Where the open note stands in the store; or, of one that is gone, what
/// it was. `edited` is when it was first and last edited since its latest
/// checkpoint, if it was, and `begun` how far its journal went as it was
/// opened, and the screen it opens at.
pub(super) struct Entry {
    pub(super) print: Option<(u64, Print)>,
    pub(super) edited: Option<(Instant, Instant)>,
    pub(super) gone: Option<DocID>,
    pub(super) doc: Option<DocID>,
    pub(super) blank: Doc,
    pub(super) meta: Meta,
    pub(super) begun: (u64, Option<Last>),
    pub(super) saved: u64,
    pub(super) seq: u64,
}

/// What of the note links lead to, a region of it or a whole glyph: their
/// shared key, and the links, newest first.
pub(super) struct Region {
    pub(super) arrivals: Vec<Arrival>,
    pub(super) key: Key,
}

/* STRUCTURES */

/// What a capture is taken over: the shape in the space of what it was
/// chosen from, and what lies under it, if anything: the raster of a page,
/// an answer or printed paper.
struct Ground {
    under: Option<Body>,
    shape: geom::Shape,
}

/* IMPLEMENTATIONS */

impl Sheet {
    /// Fetches the images the note on view's rasters show and it lacks, and
    /// asks for the pages the open PDF shows in `frame` and is missing.
    pub(crate) fn prepare(&mut self, frame: Area, ports: &Ports) {
        match self.viewing.past_mut() {
            Some(past) => past.note.develop(ports),
            None => self.note.develop(ports),
        }
        self.order(frame, ports);
        let view = self.note.view();
        self.paper
            .prepare(&view, frame, ports);
        let past = self.viewing.past_mut();
        if let Some(paper) = past.and_then(|past| past.paper.as_mut()) {
            paper.prepare(&view, frame, ports);
        }
    }

    /// Arranges a session's turns anew, with what is `heard` of its
    /// questions, what its interactive bubbles are of as `things` say, and
    /// its answers' text of `size`, if its note or any of those changed
    /// since they were last arranged: the area to repaint, if any box
    /// changed. In another size of text, or as a bubble shows something
    /// else, the turn in focus stays where it is on the screen; and what is
    /// chosen stays on what it was chosen from.
    pub(super) fn arrange(
        &mut self,
        (heard, things): Known,
        size: Size,
    ) -> Option<(Area, Class)> {
        let edits = Some(self.note.edits());
        let Paper::Session(turns) = &mut self.paper else {
            return None;
        };
        let same = turns.size() == size && self.arranged == edits;
        if same && self.heard == *heard && self.things == *things {
            return None;
        }
        let kept = turns.size() != size || self.things != *things;
        (self.arranged, self.heard) = (edits, heard.clone());
        self.things = things.clone();
        let before = (size, Some(&**turns));
        let fresh = Turns::new(self.note.doc(), before, (heard, things))?;
        if fresh == **turns {
            return None;
        }
        let view = self.note.view();
        let area = turns.change(&fresh, &view);
        let kept = kept.then(|| turns.kept(&fresh, &view));
        if let Some(chosen) = &mut self.chosen {
            let starts = [turns.shared(), fresh.shared()]
                .map(|layout| layout.offset(chosen.owner));
            if let [Some(was), Some(is)] = starts {
                chosen.shape = chosen.shape.moved(is - was);
            }
        }
        self.note.arrange(fresh.shared());
        kept.into_iter()
            .for_each(|view| self.note.look(view));
        **turns = fresh;
        Some((area, Class::Ui))
    }

    /// As [`Turns::beats`], of a session.
    pub(super) fn beats(&self, screen: Area) -> Option<Instant> {
        match &self.paper {
            Paper::Session(turns) => turns.beats(&self.note.view(), screen),
            _ => None,
        }
    }

    /// Moves the progress mark of a session on, if it is time to: the area
    /// to repaint.
    pub(crate) fn beat(&mut self, screen: Area) -> Option<(Area, Class)> {
        let view = self.note.view();
        match &mut self.paper {
            Paper::Session(turns) => {
                Some((turns.step(&view, screen)?, Class::Ui))
            },
            _ => None,
        }
    }

    /// Ends an eraser contact, closing its undo step. Returns the area to
    /// repaint.
    pub(super) fn lift(&mut self) -> Area {
        self.note.lift()
    }

    /// Scrolls the card over the note, if it scrolls, after a drag of `dy`
    /// pixels down on a `size` screen.
    pub(crate) fn drag(&mut self, dy: i32, size: (i32, i32)) {
        let card = match self.card.take() {
            Some(Card::Versions(mut versions)) => {
                versions.drag(dy, size, &self.timeline());
                Some(Card::Versions(versions))
            },
            Some(Card::Outline(mut scroll)) => {
                if let Some(listing) = self.listing() {
                    listing.drag(&mut scroll, dy, size);
                }
                Some(Card::Outline(scroll))
            },
            other => other,
        };
        self.card = card;
    }

    /// What fingers moving from `from` to `to` would do, on a `size` screen,
    /// were they lifted, and what is outlined for it: drawing closer, what
    /// will fill the screen; drawing back, where the page under them would
    /// land, a book's page or a session's turn, or a note's screenful; and
    /// moving, where the edges of the screen would go. None while a card is
    /// over the note.
    pub(crate) fn landing(
        &self,
        from: [Point; 2],
        to: [Point; 2],
        size: (i32, i32),
    ) -> Option<(Area, Cue)> {
        if self.card.is_some() {
            return None;
        }
        let now = self.note.view();
        let (then, stops) = self.pinched(from, to, size.0);
        let screen = Area::sized(0, 0, size.0, size.1);
        let last = Point::new(size.0 - 1, size.1 - 1);
        let span = |view: &Viewport, min, max| {
            let (a, b) = (view.px(min), view.px(max));
            Area::new(a.x, a.y, b.x, b.y)
        };
        let corners =
            |view: &Viewport| (view.sp(Point::new(0, 0)), view.sp(last));
        if then.zoom() > now.zoom() {
            let (min, max) = corners(&then);
            let cue = if stops { Cue::Whole } else { Cue::Closer };
            return Some((span(&now, min, max), cue));
        }
        let (min, max) = corners(&now);
        if then.zoom() == now.zoom() {
            return Some((span(&then, min, max).grow(BESIDE), Cue::Sheet));
        }
        let frame = self
            .beneath()
            .layout()
            .and_then(|layout| layout.rect(layout.at(now.sp(middle(from)))?));
        Some(match (frame, stops) {
            (Some(rect), true) => (
                span(&then, rect.min, rect.max).clip(screen),
                Cue::Whole,
            ),
            (Some(rect), _) => (span(&then, rect.min, rect.max), Cue::Sheet),
            (None, true) => (screen, Cue::Whole),
            (None, _) => (span(&then, min, max), Cue::Sheet),
        })
    }

    /// Moves the view as fingers went from `from` to `to`, on a `size`
    /// screen, unless a card is over the note. Returns whether it changed.
    pub(crate) fn pinch(
        &mut self,
        from: [Point; 2],
        to: [Point; 2],
        size: (i32, i32),
    ) -> bool {
        if self.card.is_some() {
            return false;
        }
        let (view, _) = self.pinched(from, to, size.0);
        if view == self.note.view() {
            return false;
        }
        let view = self.begin(view);
        self.look(view);
        true
    }

    /// The view on a screen `wide` across after fingers went from `from` to
    /// `to`, and whether a zoom stopped there.
    fn pinched(
        &self,
        from: [Point; 2],
        to: [Point; 2],
        wide: i32,
    ) -> (Viewport, bool) {
        self.beneath()
            .pinch(self.shown(), (from, to), wide)
    }

    /// Takes that the person moved the view to `view`. Returns it as the
    /// note is seen from there.
    fn begin(&mut self, view: Viewport) -> Viewport {
        let past = self.viewing.past_mut();
        past.and_then(|past| past.paper.as_mut())
            .unwrap_or(&mut self.paper)
            .begin(view)
    }

    /// The paper of what is on view: a past version's own, if it has one.
    pub(super) fn beneath(&self) -> &Paper {
        self.viewing
            .past()
            .and_then(|past| past.paper.as_ref())
            .unwrap_or(&self.paper)
    }

    /// Sees the note, or the past version on view, on a screen now `wide`
    /// across, as [`Paper::widen`] has it.
    pub(crate) fn widen(&mut self, wide: i32) {
        let view = self.note.view();
        let working = self.paper.widen(view, wide);
        let past = self.viewing.past_mut();
        let past = past
            .and_then(|past| past.paper.as_mut())
            .map(|paper| paper.widen(view, wide));
        self.look(past.unwrap_or(working));
    }

    /// Paints over the strip a book's pages, with what was found on them, or
    /// a session's ground and boxes, then stamps the strokes.
    pub(crate) fn paint(&self, strip: &mut Strip) {
        let view = self.note.view();
        self.beneath().paint(&view, strip);
        let px = &mut strip.pixels();
        self.show(px);
        self.shown().paint(px);
        if let Some(outline) = self
            .chosen
            .as_ref()
            .and_then(|chosen| chosen.outline(&view))
        {
            outline.paint(px);
        }
    }

    /// The page or the turn being read, from 1, and how many there are;
    /// nothing on a note.
    pub(crate) fn paging(&self) -> Option<(usize, usize)> {
        self.beneath()
            .paging(&self.note.view())
    }

    /// Shows the page a paging item goes to, if that moves the view the
    /// item's way.
    pub(super) fn turn(
        &mut self,
        turn: Paging,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        let view = self
            .beneath()
            .turn(&self.note.view(), turn)?;
        Some(self.go(view, size))
    }

    /// Moves to `view` at once, repainting the whole `size` screen.
    pub(super) fn go(
        &mut self,
        view: Viewport,
        size: (i32, i32),
    ) -> (Area, Class) {
        self.look(view);
        (Area::sized(0, 0, size.0, size.1), Class::Page)
    }

    /// What may be done to the note on view.
    pub(super) fn access(&self) -> Access {
        match (&self.viewing, self.entry.meta.locked) {
            (Viewing::Past(past) | Viewing::Ghost(past), _) => {
                Access::Past(past.head)
            },
            (Viewing::Working, true) => Access::Locked,
            (Viewing::Working, false) => Access::Write,
            (Viewing::Closed, _) => Access::Closed,
        }
    }

    /// Moves the view of the working copy, and of the past version on
    /// view, if any.
    pub(super) fn look(&mut self, view: Viewport) {
        self.note.look(view);
        if let Some(past) = self.viewing.past_mut() {
            past.note.look(view);
        }
    }

    /// The note on view: the past version, or else the working copy.
    pub(super) fn shown(&self) -> &Note {
        self.viewing
            .past()
            .map_or(&self.note, |past| &past.note)
    }

    /// Whether `head` is the version on view, or the working copy is if
    /// none.
    pub(crate) fn shows(&self, head: Option<Digest>) -> bool {
        self.viewing
            .past()
            .map(|past| past.head)
            == head
    }
}

impl Viewing {
    /// The past version on view, if one is.
    pub(super) fn past(&self) -> Option<&Past> {
        match self {
            Viewing::Past(past) | Viewing::Ghost(past) => Some(past),
            Viewing::Working | Viewing::Closed => None,
        }
    }

    /// The past version on view, if one is, to change.
    pub(super) fn past_mut(&mut self) -> Option<&mut Past> {
        match self {
            Viewing::Past(past) | Viewing::Ghost(past) => Some(past),
            Viewing::Working | Viewing::Closed => None,
        }
    }

    /// Whether a note is open.
    pub(super) fn open(&self) -> bool {
        !matches!(self, Viewing::Closed)
    }

    /// Whether the note has no working copy.
    pub(super) fn gone(&self) -> bool {
        matches!(self, Viewing::Ghost(_))
    }
}

/* Utilities for Sheet: the store and versions */

impl Sheet {
    /// Whether `doc` is the note on the desk.
    pub(crate) fn holds(&self, doc: DocID) -> bool {
        self.viewing.open() && self.entry.doc == Some(doc)
    }

    /// Ends question `asked` of the session on the desk as `state` says
    /// its job ended, journaled: its answer placed, or its turn open to
    /// writing again. Returns the area to repaint, if anything changed.
    pub(super) fn answered(
        &mut self,
        asked: &Asked,
        state: JobState,
        ports: &Ports,
    ) -> Option<(Area, Class)> {
        let ended = state.ended()?;
        let settle = |doc: &Doc| session::settle(doc, asked, ended);
        let area = match asked.routine() {
            true => self.note.deliver(settle)?,
            false => self.note.apply(settle)?,
        };
        self.save(ports);
        Some((area, Class::Ui))
    }

    /// Goes to the answer to question turn `turn`, now that it is here, as
    /// the paging items would: its top at the top of a `size` screen. A past
    /// version on view stays. Returns the area to repaint, if it went.
    pub(super) fn greet(
        &mut self,
        turn: GlyphID,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        if self.viewing.past().is_some() {
            return None;
        }
        let n = reply(self.note.doc(), turn)?;
        let view = self
            .paper
            .reach(&self.note.view(), n)?;
        Some(self.go(view, size))
    }

    /// The screen on view, relative to the question being written, if there
    /// is ink in it and a `size` screen shows some of it.
    pub(super) fn writing(&self, size: (i32, i32)) -> Option<Last> {
        let doc = self.note.doc();
        let open = *doc.kids(GlyphID::ROOT).last()?;
        let corner = self.corner(open)?;
        let view = self.note.view();
        let there = !doc.kids(open).is_empty() && view.px(corner).y < size.1;
        there.then(|| view.last(None, corner))
    }

    /// Makes room for the answer that a routine asked for in `context`, now
    /// that it is here, above the question to write. One who was `writing`
    /// that, as [`Sheet::writing`] had it, keeps it where it was on the `size`
    /// screen; one at it, still blank, the view `last`, goes to the answer, as
    /// [`Sheet::greet`] has it; any other stays. Returns the area to repaint,
    /// if the view moved.
    pub(super) fn receive(
        &mut self,
        context: &Hash,
        (last, writing): (Last, Option<Last>),
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        if self.viewing.past().is_some() {
            return None;
        }
        let doc = self.note.doc();
        let n = delivered(doc, context)?;
        let below = *doc
            .kids(GlyphID::ROOT)
            .get(n + 1)?;
        let view = match writing {
            Some(writing) => Viewport::from(writing, self.corner(below)?),
            None if last.page == Some(n as u32) => self
                .paper
                .reach(&self.note.view(), n)?,
            None => return None,
        };
        Some(self.go(view, size))
    }

    /// The screen on view, to come back to, as [`Paper::last`] has it.
    pub(crate) fn last(&self) -> Last {
        self.paper.last(&self.note.view())
    }

    /// Brings the sheet the last question waits on, or the one saying why it
    /// failed, to the middle of a `size` screen, if some of it is out of
    /// sight, but by less than `most` pixels: one who has looked away since
    /// is left there. Returns the area to repaint, if the view moved.
    pub(super) fn attend(
        &mut self,
        (size, most): ((i32, i32), i32),
    ) -> Option<(Area, Class)> {
        let Paper::Session(turns) = &self.paper else {
            return None;
        };
        let view = self.note.view();
        let (_, top, _, foot) = turns.told(&view)?.bounds()?;
        let hidden = (foot + UNDER - size.1).max(-top);
        let down = foot - size.1 / 2;
        (1..most)
            .contains(&hidden)
            .then(|| self.go(view.shift(0, down), size))
    }

    /// Lets go of what is chosen, as what `area` shows was undone or redone,
    /// and goes there, if none of it is on the `size` screen. Returns the
    /// area to repaint.
    pub(super) fn reverted(
        &mut self,
        area: Area,
        size: (i32, i32),
    ) -> (Area, Class) {
        let screen = Area::sized(0, 0, size.0, size.1);
        let all = area.join(self.unchoose());
        match area.empty() || !area.clip(screen).empty() {
            true => (all, Class::Mark),
            false => self.go(self.onto(area, screen), size),
        }
    }

    /// The view that shows what `area` of `screen`'s surroundings does: that
    /// of its page, in a book, if that shows it, or else this one moved as
    /// far as brings it to the middle.
    fn onto(&self, area: Area, screen: Area) -> Viewport {
        let view = self.note.view();
        let ((left, top, right, foot), (w, h)) =
            (area.bounds().unwrap_or_default(), screen.size());
        let (min, max) = (Point::new(left, top), Point::new(right, foot));
        let middle = Point::new((left + right) / 2, (top + foot) / 2);
        let shows = |then: &Viewport| {
            let [min, max] = [min, max].map(|at| then.px(view.sp(at)));
            let there = Area::new(min.x, min.y, max.x, max.y);
            !there.clip(screen).empty()
        };
        let page = self.paper.book().map(|reading| {
            let page = reading
                .layout()
                .page(view.sp(middle));
            reading.reach(&view, page)
        });
        let far = |at: i32, room: i32| match (0..room).contains(&at) {
            true => 0,
            false => at - room / 2,
        };
        page.filter(shows)
            .unwrap_or_else(|| view.shift(far(middle.x, w), far(middle.y, h)))
    }

    /// The latest version of the working copy, minted first as a patch if
    /// the copy changed since.
    fn latest(&mut self, ports: &Ports) -> Option<Stamped> {
        self.save(ports);
        let print = self.entry.print(self.note.doc())?;
        if !version::fresh(&print, &self.entry.meta.mints) {
            self.mint(Bump::Patch, "Linked".into(), ports);
        }
        let mint = self.entry.meta.mints.last()?;
        let current = version::fresh(&print, &self.entry.meta.mints);
        current.then_some(Stamped {
            number: mint.number,
            head: mint.head,
        })
    }

    /// Whether the working copy still has what version `head` has at `path`,
    /// or of the whole note, to write on in its place: an EPUB's text is the
    /// same in all its versions.
    pub(super) fn stands(
        &mut self,
        head: Digest,
        path: &Path,
        ports: &Ports,
    ) -> bool {
        if let Selector::Passage(_) = path.sel {
            return true;
        }
        self.save(ports);
        let print = self.entry.print(self.note.doc());
        self.entry
            .meta
            .mints
            .iter()
            .any(|mint| mint.head == head && mint.print == print)
            && print.is_some()
    }

    /// Takes back the session's question waiting for its answer, its turn
    /// open to writing again.
    pub(super) fn retract(&mut self, ports: &Ports) -> Option<(Area, Class)> {
        let area = self
            .note
            .apply(|doc| session::withdraw(doc).map(|(_, edit)| edit))?;
        self.save(ports);
        ports.retract();
        Some((area, Class::Ui))
    }

    /// Sends the edits made since the last call to the journal, creating the
    /// note in the store with its first edit.
    pub(crate) fn save(&mut self, ports: &Ports) {
        let edits = self.note.drain();
        if edits.is_empty() {
            return;
        }
        let held = !self.entry.meta.links.is_empty();
        let relinked = edits
            .iter()
            .any(|edit| relinks(edit, held));
        if relinked {
            self.entry.meta.links = Link::all(self.note.doc());
            self.regroup();
        }
        self.entry.journal(edits, ports);
        let links = relinked.then(|| self.entry.meta.links.clone());
        let count = self.entry.counted(self.note.doc());
        let changes: Vec<Change> = links
            .map(Change::Links)
            .into_iter()
            .chain(count)
            .collect();
        if let (false, Some(doc)) = (changes.is_empty(), self.entry.doc) {
            ports.change(doc, changes);
        }
    }

    /// When the note is to be checkpointed: once it is quiet for long
    /// enough, sooner if it is `unsaved`, or has waited for too long.
    pub(super) fn due(&self, unsaved: bool) -> Option<Instant> {
        let wait = if unsaved { SOON } else { QUIET };
        self.entry
            .edited
            .map(|(first, last)| (last + wait).min(first + LONG))
    }

    /// Checkpoints the note if it is time to.
    pub(super) fn idle(&mut self, unsaved: bool, ports: &Ports) {
        let due = self.due(unsaved);
        if due.is_some_and(|due| due <= instant()) {
            self.checkpoint(ports);
        }
    }

    /// The open document, once it is in the store.
    pub(super) fn doc(&self) -> Option<DocID> {
        self.entry.doc
    }

    /// Opens the Versions overlay, journaling first, and digests the
    /// working copy so it shows whether that changed since the latest
    /// version.
    pub(super) fn versions(&mut self, ports: &Ports) {
        self.save(ports);
        self.entry.print(self.note.doc());
        self.card = Some(Card::Versions(Versions::default()));
    }

    /// The document's history, as the Versions overlay shows it.
    pub(super) fn timeline(&self) -> Timeline<'_> {
        let mints = &self.entry.meta.mints;
        let changed = self
            .entry
            .print
            .is_some_and(|(_, print)| !version::fresh(&print, mints));
        Timeline {
            past: self
                .viewing
                .past()
                .and_then(|past| {
                    mints
                        .iter()
                        .position(|mint| mint.head == past.head)
                }),
            title: &self.entry.meta.title,
            gone: self.viewing.gone(),
            changed,
            mints,
        }
    }

    /// Mints the working copy as it stands, unless that is the latest
    /// version already.
    pub(super) fn mint(&mut self, bump: Bump, message: String, ports: &Ports) {
        self.save(ports);
        let content = self.note.doc();
        let print = self.entry.print(content);
        let (Some(doc), Some(print)) = (self.entry.doc, print) else {
            return;
        };
        if version::fresh(&print, &self.entry.meta.mints) {
            return;
        }
        let minting = Minting {
            written: Written::of(content, self.entry.seq),
            message,
            print,
            bump,
        };
        let Some(mints) = ports.mint(doc, minting) else {
            return;
        };
        self.entry.meta.mints = mints;
        self.entry.kept();
    }

    /// Forks the note on view, the version or the working copy as it
    /// stands, into a new document with no history; a question waiting in
    /// it is open to writing in the copy, which asks nothing of its own.
    /// Returns it and its entry, or nothing if the store could not write it.
    pub(super) fn fork(&self, ports: &Ports) -> Option<(DocID, Meta)> {
        let source = (&self.entry.meta, self.shown().doc());
        let (meta, content) = copied(source)?;
        let doc = fresh();
        ports.fork(doc, meta.clone(), &content)?;
        Some((doc, meta))
    }

    pub(crate) fn checkpoint(&mut self, ports: &Ports) {
        self.note.lift();
        self.save(ports);
        self.entry
            .checkpoint(self.note.doc(), ports);
    }

    /// Keeps the note as it is, and where the person is in it, as the tablet
    /// is put down: its battery may be empty before it is taken up again.
    pub(crate) fn rest(&mut self, ports: &Ports) {
        self.checkpoint(ports);
        self.entry
            .place(self.last(), ports);
    }
}

/* Utilities for Sheet: links and their regions */

impl Sheet {
    /// Takes `arrivals` as the links other documents hold to this one,
    /// each with the document holding it.
    pub(crate) fn arrive(&mut self, arrivals: Vec<Arrival>) {
        self.arrivals = arrivals;
        self.regroup();
    }

    /// Gathers the links that lead to the note, from other documents and
    /// from this one, by the region or the glyph they lead to, newest
    /// first.
    fn regroup(&mut self) {
        let Some(doc) = self.entry.doc else {
            self.regions = Vec::new();
            return;
        };
        let meta = &self.entry.meta;
        let (title, root) = (&meta.title, meta.root);
        let own = self
            .entry
            .meta
            .links
            .iter()
            .filter(|link| link.path.doc == doc)
            .map(|link| Arrival {
                title: title.clone(),
                link: link.clone(),
                from: doc,
                root,
            });
        let all: Vec<Arrival> = self
            .arrivals
            .iter()
            .cloned()
            .chain(own)
            .collect();
        self.regions = link::groups(all, |arrival| &arrival.link)
            .into_iter()
            .map(|(key, arrivals)| Region { arrivals, key })
            .collect();
    }

    /// What links lead to under `key`, and where it lies, if the note still
    /// holds what they took.
    pub(super) fn region(&self, key: Key) -> Option<(&Region, geom::Rect)> {
        self.live()
            .find(|(region, _)| region.key == key)
    }

    /// What links lead to that, in the note on view, still holds what the
    /// links took, each with where it lies in document space: a glyph while
    /// it is there, a region of a page or of an answer always, and one
    /// elsewhere until every glyph it covered is deleted: its links then
    /// lead to nothing there, and it shows no more.
    pub(super) fn live(&self) -> impl Iterator<Item = (&Region, geom::Rect)> {
        let note = self.shown();
        let doc = note.doc();
        self.regions
            .iter()
            .filter_map(move |region| {
                let leaf = region.key.leaf;
                let shape = match region.sel()? {
                    Selector::Whole | Selector::Unknown { .. } => {
                        return Some((region, self.outline(leaf)?));
                    },
                    Selector::Passage(span) => {
                        let lines = note
                            .layout()?
                            .first(span)
                            .into_iter();
                        return Some((region, lines.reduce(Rect::join)?));
                    },
                    Selector::Shape(shape) => shape,
                };
                let rect = shape
                    .bounds()
                    .moved(self.corner(leaf)?);
                let area = note.area(rect);
                let held = || {
                    doc.kids(leaf)
                        .iter()
                        .filter(|kid| note.near(**kid, area))
                        .any(|kid| capture::covered(doc, *kid, shape))
                };
                let part = (leaf, rect);
                let there = self.beneath().shows(doc, part) || held();
                there.then_some((region, rect))
            })
    }

    /// The room there is to paste in at `at`, in document space: the page of
    /// a book that is there; elsewhere without end down, and as wide as the
    /// turn there, or as what a screen `width` pixels wide shows of a note,
    /// from its left edge: no less than it shows at the note's own size.
    pub(super) fn sheet(&self, at: geom::Point, width: i32) -> geom::Rect {
        let page = self
            .note
            .layout()
            .and_then(|layout| layout.rect(layout.under(at)?.0));
        let endless = Sp(i64::MAX / 4);
        match (page, self.paper.book()) {
            (Some(page), Some(_)) => page,
            (Some(turn), None) => geom::Rect {
                max: geom::Point::new(turn.max.x, endless),
                min: turn.min,
            },
            (None, _) => {
                let view = self.note.view();
                let min = view.sp(Point::new(0, 0));
                let shown = view.sp(Point::new(width, 0)).x.0 - min.x.0;
                let own = Scale::PANEL.sp(i64::from(width)).0;
                let right = Sp(min.x.0 + shown.max(own));
                geom::Rect {
                    max: geom::Point::new(right, endless),
                    min,
                }
            },
        }
    }

    /// Where glyph `id` of the note on view lies, in document space: a page
    /// or a turn in its room, the whole document in the room of all of it,
    /// anything else by its bounds; nothing if it is not there, or empty.
    pub(super) fn extent(&self, id: GlyphID) -> Option<geom::Rect> {
        let note = self.shown();
        match (id, note.layout()) {
            (GlyphID::ROOT, Some(layout)) => layout.bounds(),
            (GlyphID::ROOT, None) => note
                .doc()
                .kids(id)
                .iter()
                .filter_map(|kid| note.spot(*kid))
                .reduce(geom::Rect::join),
            (_, layout) => layout
                .and_then(|layout| layout.rect(id))
                .or_else(|| note.spot(id))
                .or_else(|| self.beneath().turns()?.band(id)),
        }
    }

    /// Where what is taken of glyph `id` of the note on view ends, chosen
    /// whole: where it lies, and a little around it if it is something on
    /// the paper, or a note. A page is there though nothing is on it yet.
    pub(super) fn outline(&self, id: GlyphID) -> Option<geom::Rect> {
        let extent = self.extent(id)?;
        let by = match self.shown().doc().body(id) {
            Some(Body::Stroke(_) | Body::Portal(_) | Body::Canvas) => ROUND,
            Some(Body::Highlight(_)) => CLOSE,
            _ => return Some(extent),
        };
        let by = Scale::PANEL.sp(by);
        let by = geom::Point::new(by, by);
        Some(geom::Rect {
            min: extent.min + -by,
            max: extent.max + by,
        })
    }

    /// The highlight on an answer that `at` on the panel is on, if any.
    pub(super) fn marked(&self, at: Point) -> Option<GlyphID> {
        self.beneath()
            .turns()?
            .marked(at, 0, &self.note.view())
            .pop()
    }

    /// Applies a tap on the card of a region's destinations.
    pub(super) fn lead(&mut self, id: destinations::Id) -> Outcome {
        let Some(Card::Destinations(card)) = &mut self.card else {
            return Outcome::Drawn(None);
        };
        let key = card.key;
        let arrivals = self
            .regions
            .iter()
            .find(|region| region.key == key)
            .map_or(&[][..], |region| &region.arrivals);
        let to = match id {
            destinations::Id::Row(n) => arrivals.get(n).map(reach),
            destinations::Id::Turn(page) => {
                card.page = page;
                return Outcome::Drawn(None);
            },
            destinations::Id::Card => return Outcome::Drawn(None),
            destinations::Id::Outside => None,
        };
        self.card = None;
        to.unwrap_or(Outcome::Drawn(None))
    }

    /// The words on view that lead somewhere: where each run shows, and where
    /// it leads.
    pub(super) fn leads(&self) -> Vec<(Area, Goal)> {
        let view = self.note.view();
        let leads = match self.beneath() {
            Paper::Session(turns) => turns.leads(),
            Paper::Book(reading) => reading.leads(&view),
            Paper::Note(_) => Vec::new(),
        };
        leads
            .into_iter()
            .map(|(rect, goal)| (self.note.area(rect), goal))
            .collect()
    }

    /// Goes to `goal`, where words on view lead: nowhere if that is on the
    /// page in focus already, as a note at its foot is.
    pub(super) fn follow(&self, goal: Goal, size: (i32, i32)) -> Outcome {
        let to = match goal {
            Goal::Doc(to) => self
                .cited(to)
                .map(|title| Outcome::Cited(to, title)),
            Goal::Place(at) => self
                .spot(at)
                .filter(|to| {
                    let seen = match &to.path.sel {
                        Selector::Passage(span) => self.sees(span, size),
                        _ => true,
                    };
                    !(self.focused(at) && seen)
                })
                .map(|to| Outcome::Open(to, None)),
        };
        to.unwrap_or(Outcome::Drawn(None))
    }

    /// Whether place `at` in the book on view is on the page in focus.
    fn focused(&self, at: u32) -> bool {
        self.beneath()
            .book()
            .is_some_and(|reading| {
                let page = reading.current(&self.note.view());
                reading.pages().book().leaf(at) == page
            })
    }

    /// Place `at` in the book on view, in the version on view.
    pub(crate) fn spot(&self, at: u32) -> Option<Location> {
        let reading = self.beneath().book()?;
        Some(Location {
            version: self
                .viewing
                .past()
                .map(|past| past.head),
            path: reading.path(self.doc()?, at),
        })
    }

    /// Where a tap chooses which state of a control of which interactive
    /// bubble: nowhere on a past version.
    pub(super) fn choices(&self) -> Vec<(Area, (GlyphID, Choice))> {
        let turns = match (&self.paper, self.viewing.past()) {
            (Paper::Session(turns), None) => turns,
            _ => return Vec::new(),
        };
        turns
            .choices()
            .into_iter()
            .map(|(rect, choice)| (self.note.area(rect), choice))
            .collect()
    }

    /// Where a tap shows what of which space, in which interactive bubble: on
    /// a past version nowhere either.
    pub(super) fn peeks(&self) -> Vec<(Area, (GlyphID, Peek))> {
        let turns = match (&self.paper, self.viewing.past()) {
            (Paper::Session(turns), None) => turns,
            _ => return Vec::new(),
        };
        turns
            .peeks()
            .into_iter()
            .map(|(rect, peek)| (self.note.area(rect), peek))
            .collect()
    }

    /// Has interactive bubble `id` show `peek`, once it is arranged anew.
    pub(super) fn peek(&mut self, id: GlyphID, peek: Peek) {
        if let Paper::Session(turns) = &mut self.paper {
            turns.peek(id, peek);
            self.arranged = None;
        }
    }

    /// Has control `at` of interactive bubble `id` go to state `to`: what of
    /// that is the bubble's own is changed and journaled, and the rest
    /// returned, for the app to change. A bubble that cannot be changed goes
    /// nowhere.
    pub(super) fn pick(
        &mut self,
        id: GlyphID,
        (at, to): Choice,
        ports: &Ports,
    ) -> Vec<Value> {
        let Some(Body::Applet(applet)) = self.note.doc().body(id) else {
            return Vec::new();
        };
        let now = |value: &Value| self.things.on(applet, value);
        let moves = applet
            .controls()
            .get(usize::from(at))
            .map(|control| control.moves(to.into(), &now))
            .unwrap_or_default();
        let (own, outer): (Vec<Value>, Vec<Value>) = moves
            .into_iter()
            .partition(|value| matches!(value, Value::Own(..)));
        if own.is_empty() {
            return outer;
        }
        if !self.access().writable() {
            return Vec::new();
        }
        let body = Body::Applet(Box::new(applet.put(&own)));
        self.note
            .turn(&Edit::Set { id, body });
        self.save(ports);
        outer
    }

    /// What the session on view calls the document `to` in an answer.
    fn cited(&self, to: DocID) -> Option<String> {
        match self.beneath() {
            Paper::Session(turns) => turns.named(to, self.shown().doc()),
            _ => None,
        }
    }

    /// Where link `id` on view came from.
    pub(super) fn origin(&self, id: GlyphID) -> Option<Origin> {
        match self.shown().doc().body(id) {
            Some(Body::Portal(portal)) => Some(portal.origin.clone()),
            _ => None,
        }
    }

    /// Where the space of glyph `owner` starts in the note's: the origin
    /// for the root, a page's corner for a page.
    pub(super) fn corner(&self, owner: GlyphID) -> Option<geom::Point> {
        if owner == GlyphID::ROOT {
            return Some(geom::Point::default());
        }
        self.shown()
            .layout()?
            .offset(owner)
    }

    /// Where the first line of `span` of the text of `page` is in the note's
    /// space, if the page says that.
    fn line(&self, page: GlyphID, span: &Span) -> Option<Rect> {
        let volume = self
            .beneath()
            .book()?
            .pages()
            .book();
        let text = volume.text(page.number()? as usize);
        self.moved(page, &text.first(span)?)
    }

    /// Where `region`, in the space of glyph `owner`, is in the note's.
    fn moved(&self, owner: GlyphID, region: &Rect) -> Option<Rect> {
        Some(region.moved(self.corner(owner)?))
    }

    /// Scrolls the note so that what `path` takes of it, or for a glyph with
    /// no place of its own, what holds it, sits in the middle of a `size`
    /// screen, or at its top if it is taller; sideways too, if it is not
    /// already across the screen. All of it stays as it is.
    pub(crate) fn bring(&mut self, path: &Path, size: (i32, i32)) {
        if self.seek(path, size) {
            return;
        }
        let leaf = path.leaf();
        let whole = || {
            self.shown()
                .doc()
                .above(leaf)
                .find_map(|id| self.extent(id))
        };
        let region = match &path.sel {
            Selector::Shape(shape) => self.moved(leaf, &shape.bounds()),
            _ if leaf == GlyphID::ROOT => None,
            Selector::Passage(span) => self
                .line(leaf, span)
                .or_else(whole),
            Selector::Whole | Selector::Unknown { .. } => whole(),
        };
        let Some(region) = region else {
            return;
        };
        let view = self.note.view();
        let (wide, tall) = (
            view.length(region.max.x - region.min.x),
            view.length(region.max.y - region.min.y),
        );
        let row = ((size.1 - tall) / 2).max(0);
        let view = view.top(region.min.y, row);
        let (from, to) = (view.px(region.min).x, view.px(region.max).x);
        let view = match from >= 0 && to < size.0 {
            true => view,
            false => view.left(region.min.x, ((size.0 - wide) / 2).max(0)),
        };
        let view = self.begin(view);
        self.go(view, size);
    }
}

/* Utilities for Sheet: choosing and capturing */

impl Sheet {
    /// A portal of what is chosen, linked if `linked`, stamped with the
    /// version it comes from (see [`Sheet::stamped`]): of a highlight, or,
    /// linked, of a page or the document, a citation; of a link or a copy,
    /// copied, the same once more; of the rest, what it looks like.
    pub(super) fn capture(
        &mut self,
        chosen: &Selection,
        linked: bool,
        ports: &Ports,
    ) -> Option<Tree> {
        self.save(ports);
        let doc = self
            .entry
            .doc
            .or(self.entry.gone)?;
        let whole = chosen.whole;
        if let (Some(whole), false) = (whole, linked)
            && whole.kind == Kind::Pasted
        {
            return capture::again(self.shown().doc(), whole.id);
        }
        let source = Source {
            version: self.stamped(linked, ports)?,
            cite: self.entry.meta.title.clone(),
            when: stamp(),
            doc,
        };
        if let Some(span) = &chosen.passage {
            let id = (GlyphID::ROOT, Some(span));
            return self.quote(id, &source, linked, ports);
        }
        let cited = whole.filter(|whole| match whole.kind {
            Kind::Document | Kind::Page => linked,
            Kind::Highlight | Kind::Passage => true,
            Kind::Drawing | Kind::Pasted | Kind::Stroke => false,
        });
        if let Some(whole) = cited {
            return self.quote((whole.id, None), &source, linked, ports);
        }
        let ground = self.ground(chosen, linked, ports)?;
        let content = self.shown().doc();
        let owner = (chosen.owner, ground.under);
        let taken = (&ground.shape, chosen.glyphs.as_slice());
        let entry = capture::capture(content, owner, taken, &source, linked)?;
        let one = whole.filter(|whole| whole.kind != Kind::Drawing);
        Some(match one {
            Some(whole) => capture::whole(entry, content, whole.id),
            None => entry,
        })
    }

    /// The version what is taken now comes from: the past version on view,
    /// under the latest version's number if it has none of its own; for a
    /// link, the latest version, minted first if the note changed
    /// since; for a copy, a checkpoint taken now under the latest version's
    /// number.
    fn stamped(&mut self, linked: bool, ports: &Ports) -> Option<Stamped> {
        let mints = &self.entry.meta.mints;
        match self.viewing.past() {
            Some(past) => {
                let own = mints
                    .iter()
                    .find(|mint| mint.head == past.head);
                let number = own
                    .or(mints.last())
                    .map(|mint| mint.number)
                    .unwrap_or_default();
                let head = past.head;
                Some(Stamped { number, head })
            },
            None if linked => self.latest(ports),
            None => {
                self.save(ports);
                let content = self.note.doc();
                let head = self.entry.stamp(content, ports)?;
                let last = self.entry.meta.mints.last();
                let number = last
                    .map(|mint| mint.number)
                    .unwrap_or_default();
                Some(Stamped { number, head })
            },
        }
    }

    /// A portal citing glyph `id`, or the passage `span` of it, taken from
    /// `source`, linked if `linked`: a highlight's words or the passage's,
    /// or a page, a turn or the document by name, set as an image, which is
    /// put in the store.
    fn quote(
        &self,
        (id, span): (GlyphID, Option<&Span>),
        source: &Source,
        linked: bool,
        ports: &Ports,
    ) -> Option<Tree> {
        let doc = self.shown().doc();
        let said = match (span, doc.body(id)) {
            (Some(span), _) => Some(span),
            (None, Some(Body::Highlight(mark))) => Some(&mark.span),
            (None, _) => None,
        };
        let page = match (span, said) {
            (None, Some(_)) => doc.up(id)?,
            _ => id,
        };
        let place = match (page.number(), said) {
            (Some(n), _) => format!(", page {}", n + 1),
            (None, Some(span)) if self.paper.book().is_some() => {
                self.placed(span)
            },
            (None, _) => turned(doc, page).unwrap_or_default(),
        };
        let words = said.map(|span| span.quote.exact.as_str());
        let (image, size) = quote::picture(words, (&source.cite, &place))?;
        let raster = Raster {
            px: (image.width(), image.height()),
            png: ports.put(image.encode_png().ok()?)?,
            height: size.y,
            width: size.x,
        };
        capture::quote(doc, (id, span), raster, source, linked)
    }

    /// What may be done to what is chosen.
    pub(super) fn offer(&self, chosen: &Selection) -> Offer {
        let doc = self.shown().doc();
        let kind = chosen
            .whole
            .map(|whole| whole.kind);
        let fits = capture::fits(doc, &chosen.glyphs);
        let note = self.shown().layout().is_none();
        let some = !chosen.glyphs.is_empty();
        let changes = some && self.changes(chosen);
        let turn = chosen
            .whole
            .filter(|whole| changes && whole.kind == Kind::Pasted)
            .and_then(|whole| {
                let linked = doc
                    .body(whole.id)?
                    .portal()?
                    .linked;
                match linked {
                    true => Some(Act::Unlink),
                    false => capture::relink(doc, whole.id, true)
                        .map(|_| Act::Relink),
                }
            });
        Offer {
            links: fits || kind.is_some_and(Kind::paper),
            copies: match kind {
                Some(Kind::Document) => fits && note,
                Some(Kind::Pasted) => true,
                _ => fits,
            },
            deletes: changes && !kind.is_some_and(Kind::paper),
            name: chosen
                .whole
                .map(|whole| self.named(whole, doc)),
            turn,
        }
    }

    /// What `whole`, picked from `doc`, is, in words.
    fn named(&self, whole: Whole, doc: &Doc) -> String {
        let linked = doc
            .body(whole.id)
            .and_then(Body::portal)
            .is_some_and(|portal| portal.linked);
        match whole.kind {
            Kind::Page => match (whole.id.number(), doc.turn(whole.id)) {
                (Some(n), _) => format!("Page {}", n + 1),
                (None, Some(Turn::Reply { .. })) => "Answer".into(),
                (None, _) => "Question".into(),
            },
            Kind::Document => match self.entry.meta.root {
                Root::Session => "Whole session".into(),
                Root::Canvas => "Whole note".into(),
                Root::Epub | Root::Pdf => "Whole book".into(),
            },
            Kind::Pasted if linked => "Pasted link".into(),
            Kind::Pasted => "Pasted copy".into(),
            Kind::Highlight => "Highlight".into(),
            Kind::Passage => "Paragraph".into(),
            Kind::Drawing => "Drawing".into(),
            Kind::Stroke => "Stroke".into(),
        }
    }

    /// Whether what is chosen may change: the note may, and nothing chosen
    /// is frozen, as a sent question is.
    pub(super) fn changes(&self, chosen: &Selection) -> bool {
        let doc = self.note.doc();
        let thawed = chosen
            .glyphs
            .iter()
            .all(|id| !doc.frozen(*id));
        self.access().writable() && thawed
    }

    /// What a capture of `chosen` is taken over: its shape in the space of
    /// what it was chosen from, and an image of what that shows of its own
    /// within it, put in the store. Of what is written on printed paper, the
    /// print goes only with a link, `linked`: a copy is to be put elsewhere.
    fn ground(
        &self,
        chosen: &Selection,
        linked: bool,
        ports: &Ports,
    ) -> Option<Ground> {
        let (doc, paper) = (self.shown().doc(), self.beneath());
        let shape = chosen
            .shape
            .moved(-self.corner(chosen.owner)?);
        let part = (chosen.owner, chosen.shape.bounds());
        let ink = !linked && !chosen.glyphs.is_empty();
        let bare = ink && matches!(paper, Paper::Note(_));
        if bare || !paper.shows(doc, part) {
            return Some(Ground { under: None, shape });
        }
        let image = paper.picture(doc, part, self.note.view())?;
        let region = part.1;
        let raster = Raster {
            height: region.max.y - region.min.y,
            width: region.max.x - region.min.x,
            px: (image.width(), image.height()),
            png: ports.put(image.encode_png().ok()?)?,
        };
        let under = Some(Body::Raster(raster));
        Some(Ground { under, shape })
    }

    /// Lets go of what is chosen, as an edit, another instrument, or
    /// another note on view does. Returns where its outline showed.
    pub(super) fn unchoose(&mut self) -> Area {
        let outline = self.outlined();
        self.chosen = None;
        outline
    }

    /// Where the selection's outline shows, if anything is chosen.
    pub(super) fn outlined(&self) -> Area {
        self.chosen
            .as_ref()
            .and_then(|chosen| chosen.outline(&self.note.view()))
            .map_or(Area::default(), |shape| shape.bounds)
    }

    /// Takes a rendered page; returns where it shows, to repaint, as
    /// interface while a card is over the note so the card does not flash.
    pub(crate) fn accept(&mut self, done: Done) -> Option<(Area, Class)> {
        let (page, view) = (done.page, self.note.view());
        let class = match self.card {
            Some(_) => Class::Ui,
            None => Class::Page,
        };
        let pages = self.paper.book_mut()?.pages_mut();
        pages
            .accept(done)
            .then(|| (pages.area(&view, page), class))
    }

    /// Takes a finished stroke, `wet` as it was drawn, and `shape` what it
    /// was meant as, if the pen was held to one: as highlights of text, where
    /// it `marks` that, or else as ink, unless on an EPUB, whose pages take
    /// none. Its shape then takes its place, so that undoing it gives the
    /// stroke back. Where the note cannot change, only its wet look is
    /// cleared.
    pub(super) fn ink(
        &mut self,
        (wet, shape): (Stroke, Option<Stroke>),
        marks: bool,
    ) -> (Area, Class) {
        let view = self.note.view();
        let shown = iter::once(&wet)
            .chain(&shape)
            .map(|stroke| Shape::of(stroke, &view).bounds)
            .fold(Area::default(), Area::join);
        if !self.access().writable() {
            return (shown, Class::Mark);
        }
        let marks = self.marks((&wet, shape.as_ref()), marks);
        if !marks.is_empty() {
            return (self.note.mark(marks).join(shown), Class::Ui);
        }
        let id = GlyphID(self.note.doc().next());
        let added = (!self.flows())
            .then(|| self.note.add(wet))
            .flatten();
        let Some(area) = added else {
            return (shown, Class::Mark);
        };
        let settles = match shape {
            None => self.bared(shown),
            Some(shape) => {
                self.note.reshape(id, &shape);
                shown
            },
        };
        (area.join(settles), Class::Ui)
    }

    /// What of `wet`, where a stroke was written, lies on the controls of
    /// bubbles: the screen leaves ink out there, so it shows only once the
    /// app draws it.
    fn bared(&self, wet: Area) -> Area {
        let choices = self.choices().into_iter();
        let peeks = self.peeks().into_iter();
        choices
            .map(|(area, _)| area)
            .chain(peeks.map(|(area, _)| area))
            .map(|area| area.clip(wet))
            .fold(Area::default(), Area::join)
    }

    /// The highlights a stroke makes that [`Sheet::ink`] takes: if it `marks`
    /// text, of what its shape, or else the stroke, is drawn across, but a
    /// shape round text marks none. On an EPUB it always does, and where the
    /// shape misses the text, the stroke as it was drawn marks it.
    fn marks(
        &mut self,
        (wet, shape): (&Stroke, Option<&Stroke>),
        marks: bool,
    ) -> Vec<(GlyphID, Highlight)> {
        let line = shape.unwrap_or(wet);
        let lines = match (self.flows(), marks && !shape.is_some_and(rings)) {
            (false, false) => Vec::new(),
            (false, true) => vec![line],
            (true, _) => vec![line, wet],
        };
        lines
            .into_iter()
            .map(|line| self.across(line))
            .find(|marks| !marks.is_empty())
            .unwrap_or_default()
    }

    /// The highlights `stroke` makes, if it is a highlighter's, of the text
    /// it is drawn across: none if most of it is on something pasted, which
    /// hides the text.
    fn across(&mut self, stroke: &Stroke) -> Vec<(GlyphID, Highlight)> {
        let view = self.note.view();
        let on = |spot: Spot| self.note.pasted(view.px(spot.at));
        let marks = stroke.paint.under()
            && 2 * stroke
                .spots()
                .filter(|spot| on(*spot))
                .count()
                <= stroke.spots().count();
        match marks {
            true => self
                .paper
                .highlight(stroke, self.note.doc()),
            false => Vec::new(),
        }
    }

    /// Erases the strokes and highlights the eraser `rubber` goes over from
    /// `from` to `at`, those on a session's answers among them, letting go
    /// of what is chosen.
    pub(super) fn erase(
        &mut self,
        (from, at): (Point, Point),
        rubber: Rubber,
    ) -> (Area, Class) {
        if !self.access().writable() {
            return (Area::default(), Class::Mark);
        }
        let view = self.note.view();
        let reach = rubber.reach();
        let marked = match &self.paper {
            Paper::Session(turns) => turns.marked(at, reach, &view),
            Paper::Book(_) | Paper::Note(_) => Vec::new(),
        };
        let erased = match rubber.free {
            true => self
                .note
                .rub((from, at), reach, &marked),
            false => self.note.erase(at, reach, &marked),
        };
        (erased.join(self.unchoose()), Class::Mark)
    }
}

impl Default for Entry {
    fn default() -> Self {
        Self::blank(Root::Canvas)
    }
}

impl Entry {
    /// Journals `edits`, the note's newest, creating the note in the store
    /// with the first it ever has.
    pub(super) fn journal(&mut self, edits: Vec<Edit>, ports: &Ports) {
        let doc = self.created(ports);
        edits.into_iter().for_each(|edit| {
            self.seq += 1;
            ports.journal(doc, self.seq, edit);
        });
        let now = instant();
        let first = self
            .edited
            .map_or(now, |(first, _)| first);
        self.edited = Some((first, now));
    }

    /// The note in the store, created now with this entry if it is not.
    pub(super) fn created(&mut self, ports: &Ports) -> DocID {
        if let Some(doc) = self.doc {
            return doc;
        }
        let doc = fresh();
        ports.create(doc, self.meta.clone(), &self.blank);
        self.doc = Some(doc);
        doc
    }

    /// Checkpoints `content`, the note as journaled, unless nothing was
    /// journaled since the last checkpoint.
    pub(super) fn checkpoint(&mut self, content: &Doc, ports: &Ports) {
        if let (Some(doc), true) = (self.doc, self.seq != self.saved) {
            ports.checkpoint(doc, content, self.seq);
        }
        self.kept();
    }

    /// Whether a preview showing what `thumbs` says is another now than as the
    /// note was opened, left at `last`.
    pub(super) fn changed(&self, thumbs: Open, last: Last) -> bool {
        let (seq, was) = self.begun;
        let moved = matches!(thumbs, Open::Last) && was != Some(last);
        moved || seq != self.seq
    }

    /// Keeps `last` as the screen to come back to, if it is another than the
    /// one kept and the note is in the store.
    fn place(&mut self, last: Last, ports: &Ports) {
        let last = Some(last);
        if let (Some(doc), true) = (self.doc, self.meta.last != last) {
            self.meta.last = last;
            ports.change(doc, vec![Change::Fact(Fact::Last(last))]);
        }
    }

    /// Takes the count of the turns `content`, its session, has, if that is
    /// what it is. Returns the change to the entry, if it changed.
    fn counted(&mut self, content: &Doc) -> Option<Change> {
        let count = session::count(content);
        if count.is_none() || count == self.meta.count {
            return None;
        }
        self.meta.count = count;
        Some(Change::Count(count))
    }

    /// Counts everything journaled as checkpointed, nothing left to wait
    /// for.
    pub(super) fn kept(&mut self) {
        self.saved = self.seq;
        self.edited = None;
    }

    /// Checkpoints `content`, the note as journaled, as a version to name,
    /// everything journaled then counted as kept: the checkpoint; nothing
    /// if the note is not in the store, or the store could not.
    pub(super) fn stamp(
        &mut self,
        content: &Doc,
        ports: &Ports,
    ) -> Option<Digest> {
        let head = ports.stamp(self.doc?, content, self.seq)?;
        self.kept();
        Some(head)
    }

    /// The print of `content`, the note as journaled, worked out again only
    /// if something was journaled since it last was.
    pub(super) fn print(&mut self, content: &Doc) -> Option<Print> {
        if let Some((_, print)) = self
            .print
            .filter(|(seq, _)| *seq == self.seq)
        {
            return Some(print);
        }
        let print = digest(content, GlyphID::ROOT)?;
        self.print = Some((self.seq, print));
        Some(print)
    }

    /// The entry of `doc`, filed as `meta`, as `loaded` stands in the store.
    pub(super) fn of(doc: DocID, meta: Meta, loaded: &Loaded) -> Self {
        Self {
            begun: (loaded.seq, meta.last),
            saved: loaded.kept,
            seq: loaded.seq,
            doc: Some(doc),
            meta,
            ..Self::default()
        }
    }

    /// A new document of kind `root`, not yet in the store, titled by its
    /// kind and the day.
    pub(super) fn blank(root: Root) -> Self {
        let now = stamp();
        let title = root.dated(&day(now));
        let meta = Meta {
            root,
            ..Meta::new(title, now)
        };
        Self {
            blank: Doc::new(Body::Canvas),
            begun: (0, None),
            edited: None,
            print: None,
            gone: None,
            doc: None,
            saved: 0,
            seq: 0,
            meta,
        }
    }
}

/// A copy of `content`, which the catalog calls `source`, with its entry,
/// titled so and by the day: a question waiting in it is open to writing.
pub(super) fn copied((source, content): (&Meta, &Doc)) -> Option<(Meta, Doc)> {
    let mut copy = content.clone();
    if let Some((_, waiting)) = session::withdraw(&copy) {
        copy.apply(&waiting).ok()?;
    }
    let now = stamp();
    let title = format!("{}, {}", source.title, day(now));
    let meta = Meta {
        count: session::count(&copy).or(source.count),
        links: Link::all(&copy),
        ..source.copy(title, now)
    };
    Some((meta, copy))
}

impl Region {
    /// What of the note its links took.
    pub(super) fn sel(&self) -> Option<&Selector> {
        let arrival = self.arrivals.first()?;
        Some(&arrival.link.path.sel)
    }

    /// Whether it is all of what is written on: a page, a turn, or the
    /// document, which `doc` is.
    pub(super) fn paper(&self, doc: &Doc) -> bool {
        let part = matches!(
            self.sel(),
            Some(Selector::Passage(_) | Selector::Shape(_))
        );
        let body = doc.body(self.key.leaf);
        let some = matches!(
            body,
            Some(
                Body::Session(_)
                    | Body::Turn(_)
                    | Body::Epub(_)
                    | Body::Canvas
                    | Body::Pdf(_)
                    | Body::Page
            )
        );
        !part && (some || self.key.leaf.number().is_some())
    }
}

/// Goes to `arrival`: the frame its link sits in, on the working copy
/// of the document holding it.
pub(super) fn reach(arrival: &Arrival) -> Outcome {
    let link = &arrival.link;
    let frame = Selector::Shape(geom::Shape::Rect(link.frame));
    let to = Path::new((arrival.from, link.owner), frame);
    Outcome::Open(to.into(), None)
}

/// Ends question `asked` of a session not on the desk, `loaded` and filed as
/// `meta`, as its job ended, with `answer` or without one: the session changed,
/// journaled and checkpointed through `ports`, as an entry of its own. It opens
/// at the answer from then on, and is news until it is opened. Returns the
/// session as it now stands, and its entry.
pub(crate) fn closed(
    asked: &Asked,
    answer: Option<Answer>,
    (loaded, meta): (Loaded, Meta),
    ports: &Ports,
) -> Option<(Doc, Meta)> {
    let mut entry = Entry::of(asked.doc, meta, &loaded);
    let mut content = loaded.doc;
    let context = answer
        .as_ref()
        .map(|answer| answer.context);
    let edit = session::settle(&content, asked, answer)?;
    content.apply(&edit).ok()?;
    entry.journal(vec![edit], ports);
    let there = match asked.routine() {
        true => context.and_then(|context| delivered(&content, &context)),
        false => reply(&content, asked.turn),
    };
    let told = there.map(|_| Change::News(true));
    entry.meta.news |= there.is_some();
    let there = there.zip(entry.meta.last);
    if let Some((n, last)) = there {
        entry.meta.last = Some(Last {
            origin: geom::Point::new(last.origin.x, Sp(0)),
            page: Some(n as u32),
            ..last
        });
    }
    let left = there
        .and(entry.meta.last)
        .map(|last| Change::Fact(Fact::Last(Some(last))));
    let changes: Vec<Change> = entry
        .counted(&content)
        .into_iter()
        .chain(left)
        .chain(told)
        .collect();
    if !changes.is_empty() {
        ports.change(asked.doc, changes);
    }
    entry.checkpoint(&content, ports);
    Some((content, entry.meta))
}

/// Which turn of session `doc`, from 0, is the answer to question turn
/// `turn`, if it has one: the next.
fn reply(doc: &Doc, turn: GlyphID) -> Option<usize> {
    let turns = doc.kids(GlyphID::ROOT);
    let next = turns
        .iter()
        .position(|id| *id == turn)?
        + 1;
    let answer = doc.turn(*turns.get(next)?)?;
    matches!(answer, Turn::Reply { .. }).then_some(next)
}

/// Which turn of session `doc`, from 0, is the answer that a routine asked
/// for in `context`, if it is there.
fn delivered(doc: &Doc, context: &Hash) -> Option<usize> {
    let answer = session::delivered(doc, context)?;
    doc.kids(GlyphID::ROOT)
        .iter()
        .position(|id| *id == answer)
}

/// Which question or answer of session `doc` turn `id` is, as follows the
/// session's title: ", answer 2".
fn turned(doc: &Doc, id: GlyphID) -> Option<String> {
    let replies =
        |id: GlyphID| matches!(doc.turn(id), Some(Turn::Reply { .. }));
    let kind = match (doc.turn(id)?, replies(id)) {
        (_, false) => "question",
        (_, true) => "answer",
    };
    let before = doc
        .kids(GlyphID::ROOT)
        .iter()
        .filter(|kid| replies(**kid) == replies(id))
        .position(|kid| *kid == id)?;
    Some(format!(", {kind} {}", before + 1))
}

/// Whether `edit` may change the links a note holds, `held` saying
/// whether it holds any.
fn relinks(edit: &Edit, held: bool) -> bool {
    match edit {
        Edit::Set { body, .. } => held || body.portal().is_some(),
        Edit::Insert { tree, .. } => linked(tree),
        Edit::Batch(edits) => edits
            .iter()
            .any(|edit| relinks(edit, held)),
        Edit::Remove { .. } => held,
    }
}

/// Whether `shape` ends where it starts, round something.
fn rings(shape: &Stroke) -> bool {
    let first = shape.spots().next();
    let last = shape.spots().last();
    first.map(|spot| spot.at) == last.map(|spot| spot.at)
}

/// Whether `tree` holds a link.
fn linked(tree: &Tree) -> bool {
    let own = matches!(&tree.body, Body::Portal(portal) if portal.linked);
    own || tree.kids.iter().any(linked)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_note_written_in_without_a_rest_is_backed_up_all_the_same() {
        let now = Instant::now();
        let due = |first: u64, last: u64| {
            let mut sheet = Sheet::default();
            let at = |secs| now + Duration::from_secs(secs);
            sheet.entry.edited = Some((at(first), at(last)));
            sheet.due(false).unwrap() - now
        };
        assert_eq!(due(0, 30), QUIET + Duration::from_secs(30));
        assert_eq!(due(0, 599), LONG, "though it was just written in");
        assert_eq!(Sheet::default().due(false), None);
    }

    #[test]
    fn what_may_be_done_follows_what_is_on_view() {
        let head = Digest::of(b"a version");
        let past = || Past {
            paper: None,
            note: Note::default(),
            head,
        };
        let access = |viewing: Viewing, locked: bool| {
            let mut sheet = Sheet {
                viewing,
                ..Sheet::default()
            };
            sheet.entry.meta.locked = locked;
            sheet.access()
        };
        assert_eq!(access(Viewing::Closed, false), Access::Closed);
        assert_eq!(access(Viewing::Working, false), Access::Write);
        assert_eq!(access(Viewing::Working, true), Access::Locked);
        assert_eq!(
            access(Viewing::Past(past()), true),
            Access::Past(head)
        );
        assert_eq!(
            access(Viewing::Ghost(past()), false),
            Access::Past(head)
        );
    }
}
