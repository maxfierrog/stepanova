//! # Desk Module
//!
//! The desk: the note on it, as a sheet (see the sheet module), and the
//! instruments in hand, which stay when another note is opened: the kit of
//! tools and panels, the selection buffer, the link to the server, and the
//! parameters new questions start with. The desk puts notes on and takes
//! them off, and routes what the pen and taps do through the instrument in
//! hand: strokes, cuts and selections, the panels and cards, and the
//! agent's prompt. Nothing is written on a locked note, on a past version
//! on view, nor on the desk once its note is left, until another is put on
//! it: the pen rests, and late ink is wiped.

use derive_more::From;
use stepanova_core::applet::Applet;
use stepanova_core::applet::Value;
use stepanova_core::geom;
use stepanova_core::geom::Place;
use stepanova_core::geom::Scale;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Stroke;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash as Digest;
use stepanova_core::link::Key;
use stepanova_core::link::Link;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::path::Path;
use stepanova_core::path::Selector;
use stepanova_core::portal;
use stepanova_core::portal::Form;
use stepanova_core::portal::Origin;
use stepanova_core::profile::Open;
use stepanova_core::profile::Settings;
use stepanova_core::profile::Size;
use stepanova_core::session;
use stepanova_core::session::Asked;
use stepanova_core::session::Params;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_core::version::Mint;
use stepanova_core::wire::JobState;
use stepanova_ui::bubble::applet::Choice;
use stepanova_ui::bubble::fold::Peek;
use stepanova_ui::bubble::things::Things;
use stepanova_ui::column::blank;
use stepanova_ui::column::left;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::Point;
use stepanova_ui::icon::Icon;
use stepanova_ui::ink::Nib;
use stepanova_ui::ink::Shape;
use stepanova_ui::paint::Class;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Picture;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::PAPER;
use stepanova_ui::viewport::Viewport;
use stepanova_ui::widget;
use stepanova_ui::widget::Edge;
use stepanova_ui::widget::LINK;
use stepanova_ui::widget::Mode;
use stepanova_ui::widget::Slot;

use std::collections::BTreeMap;
use std::hash::Hash;
use std::iter;
use std::mem;
use std::time::Instant;

use crate::canvas::buffer::Buffer;
use crate::canvas::panels;
use crate::canvas::panels::Access;
use crate::canvas::panels::Agent;
use crate::canvas::panels::Kit;
use crate::canvas::panels::Panel;
use crate::canvas::panels::Prompt;
use crate::canvas::panels::State;
use crate::canvas::panels::Tool;
use crate::canvas::paper::Paper;
use crate::canvas::pick;
use crate::canvas::preview;
use crate::canvas::selection::Act;
use crate::canvas::selection::Selection;
use crate::canvas::session::Heard;
use crate::canvas::session::Told;
use crate::canvas::sheet::Card;
use crate::canvas::sheet::Entry;
use crate::canvas::sheet::Past;
use crate::canvas::sheet::Sheet;
use crate::canvas::sheet::Viewing;
use crate::canvas::sheet::copied;
use crate::canvas::sheet::reach;
use crate::canvas::tabs;
use crate::canvas::trail::Trace;
use crate::canvas::trail::Trail;
use crate::os::clock::ago;
use crate::os::clock::stamp;
use crate::overlay::destinations;
use crate::overlay::destinations::Destinations;
use crate::overlay::destinations::Row;
use crate::overlay::editor;
use crate::overlay::editor::Editor;
use crate::overlay::editor::Upshot;
use crate::overlay::editor::Wardrobe;
use crate::overlay::finder;
use crate::overlay::outline;
use crate::overlay::typography;
use crate::overlay::versions;
use crate::overlay::versions::Ask;
use crate::ports::Arrival;
use crate::ports::Cmd;
use crate::ports::Goal;
use crate::ports::Loaded;
use crate::ports::Location;
use crate::ports::Outcome;
use crate::ports::Ports;
use crate::ports::Visit;

/* CONSTANTS */

const TAB: (i32, i32) = (10, 23);
const STEPS: u32 = 1024;
/// How far around words that lead to a document a tap follows them.
const NEAR: i32 = 6;
/// How far a stroke with a selecting instrument may stray and be a tap, in
/// pixels.
const STILL: f64 = 14.0;
const BOX: i32 = 24;

/// The height of the line saying a note cannot be saved, and how far down
/// the screen it sits.
const UNSAVED: (i32, i32) = (88, 32);

/* API STRUCTURES */

/// The open note and the instruments, and what the device has heard of
/// the questions of each session.
pub(crate) struct Desk {
    unsaved: BTreeMap<DocID, String>,
    editor: Option<Editor>,
    things: Things,
    rubbed: Option<Point>,
    panels: Vec<Panel>,
    heard: BTreeMap<DocID, Heard>,
    placing: Option<Placing>,
    recent: Vec<Visit>,
    buffer: Buffer,
    trail: Trail,
    asks: Params,
    size: Size,
    online: bool,
    /// The panel in hand: while one is, panels show only their places, that
    /// one where it would dock.
    pub(crate) held: Option<Held>,
    pub(crate) sheet: Sheet,
    kit: Kit,
}

/// The panel in hand: the edge it is docked to, the points of the screen the
/// finger took hold of it at and is at, and whether it moved.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    pub(crate) edge: Edge,
    pub(crate) moved: bool,
    pub(crate) from: Point,
    pub(crate) at: Point,
}

/* ENUMERATIONS */

/// The widgets of a note: its panels, and the cards over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, From)]
pub(crate) enum Id {
    Versions(versions::Id),
    Outline(outline::Id),
    /// The bar that steps through what was found in a book.
    Finder(finder::Id),
    Panel(panels::Id),
    /// The selection menu.
    Menu(Act),
    /// The tab leading a link back to its source.
    Back(GlyphID),
    /// The tab leading a region on to the links that lead to it.
    Forward(Key),
    /// Words that lead somewhere.
    Lead(Goal),
    /// The card listing a region's destinations.
    Destinations(destinations::Id),
    /// The card an EPUB is set with.
    Type(typography::Id),
    /// The line saying the note cannot be saved.
    Unsaved,
    /// The way back to where the last link was followed from.
    Return,
    /// The preset editor.
    Editor(editor::Id),
    /// The button under a question that failed, sending it again.
    Again,
    /// A state of a control of an interactive bubble.
    State(GlyphID, Choice),
    /// What of a space such a bubble can show.
    Peek(GlyphID, Peek),
}

/* STRUCTURES */

/// What the pen is putting on the page: where it came down and is now, and
/// all the outline of it has passed over.
#[derive(Clone, Copy, Debug)]
struct Placing {
    passed: Area,
    from: geom::Point,
    at: geom::Point,
}

/// The tab of a link, or of what links lead to: where it shows, and around
/// what brackets go, if anything.
struct Tab {
    framed: Option<Area>,
    count: Option<usize>,
    area: Area,
    id: Id,
}

/* IMPLEMENTATIONS */

impl Id {
    /// Whether it leads elsewhere, to come back from.
    pub(crate) fn leads(self) -> bool {
        matches!(
            self,
            Id::Destinations(_) | Id::Forward(_) | Id::Back(_) | Id::Lead(_)
        )
    }
}

impl Desk {
    /// An empty desk with the pen in hand.
    pub(crate) fn new(asks: Params) -> Self {
        Self {
            unsaved: BTreeMap::new(),
            things: Things::default(),
            heard: BTreeMap::new(),
            panels: panels::arranged(Root::Canvas),
            editor: None,
            held: None,
            rubbed: None,
            buffer: Buffer::default(),
            recent: Vec::new(),
            placing: None,
            size: Size::Medium,
            trail: Trail::default(),
            sheet: Sheet::default(),
            kit: Kit::default(),
            online: false,
            asks,
        }
    }

    /// Follows `settings`: the hand the person writes with, which the panels
    /// keep off, the size of answers, and how new questions are asked, and so
    /// the one being written, or to be written next, and those that failed,
    /// unless something else was chosen for that.
    pub(crate) fn suit(&mut self, settings: &Settings) {
        let failed = self
            .heard
            .values_mut()
            .flat_map(|heard| heard.values_mut())
            .filter_map(|told| match told {
                Told::Failed { params, .. } => Some(params),
                Told::Doing(_) | Told::Unbacked(_) => None,
            });
        iter::once(&mut self.kit.cut)
            .chain(failed)
            .filter(|asks| **asks == self.asks)
            .for_each(|asks| *asks = settings.asks);
        self.kit.hand = settings.hand;
        self.size = settings.answers;
        self.asks = settings.asks;
    }

    /// Takes the server as reachable, or not: the agent needs it, so the
    /// cutoff is put down while it is out of reach.
    pub(crate) fn link(&mut self, online: bool) {
        self.online = online;
    }

    /// Puts a new, empty note on the desk. Leave the old one first.
    pub(crate) fn blank(&mut self) {
        self.sheet = Sheet {
            viewing: Viewing::Working,
            ..Sheet::default()
        };
    }

    /// Puts a new AI session on the desk, its first turn open to writing
    /// and fitted to a `width` pixel screen. Leave the old note first.
    pub(crate) fn session(&mut self, width: i32, ports: &Ports) {
        let meta = Entry::blank(Root::Session).meta;
        let _ = self.begin((meta, blank()), (self.size, width), ports);
    }

    /// Puts a copy of `template` on the desk, which the catalog calls
    /// `source`, as a new document on a `width` pixel screen, its answers'
    /// text as large as `size` says; nothing if it cannot be. Leave the old
    /// note first.
    pub(crate) fn copy(
        &mut self,
        (source, template): (&Meta, &Doc),
        look: (Size, i32),
        ports: &Ports,
    ) -> Option<()> {
        let (meta, content) = copied((source, template))?;
        let work = meta.work.clone().copied();
        self.begin((Meta { work, ..meta }, content), look, ports)
    }

    /// Puts a new document that holds `blank` on the desk, seen as its kind
    /// opens on a `width` pixel screen. It is in the store with its entry
    /// `meta` only once it is written in.
    fn begin(
        &mut self,
        (meta, blank): (Meta, Doc),
        (size, width): (Size, i32),
        ports: &Ports,
    ) -> Option<()> {
        let mut paper = Paper::of(&blank, size, ports)?;
        let view = paper.start(None, width);
        let note = paper.note(blank.clone(), view);
        let fresh = Entry::blank(meta.root);
        let entry = Entry {
            blank,
            meta,
            ..fresh
        };
        self.sheet = Sheet {
            viewing: Viewing::Working,
            paper,
            entry,
            note,
            ..Sheet::default()
        };
        self.kit.cut = self.asks;
        Some(())
    }

    /// Puts `doc`, as loaded, on the desk, and returns its catalog entry
    /// with the time it was opened and the links it holds, counted again in
    /// case a crash kept the count from the store. It opens at its last
    /// screen if `open` says so and it has one; otherwise a book, as
    /// `paper` says it is, opens with its pages fitted to the width of a
    /// `width` pixel screen, as in the reading design, and a note at its
    /// origin. Leave the old note first.
    pub(crate) fn open(
        &mut self,
        doc: DocID,
        meta: Meta,
        loaded: Loaded,
        mut paper: Paper,
        width: i32,
        open: Open,
    ) -> Meta {
        let meta = Meta {
            count: session::count(&loaded.doc).or(meta.count),
            links: Link::all(&loaded.doc),
            opened: stamp(),
            ..meta
        };
        let entry = Entry::of(doc, meta.clone(), &loaded);
        let last = meta
            .last
            .filter(|_| matches!(open, Open::Last));
        let view = paper.start(last, width);
        let note = paper.note(loaded.doc, view);
        self.sheet = Sheet {
            viewing: Viewing::Working,
            paper,
            entry,
            note,
            ..Sheet::default()
        };
        self.kit.cut = self.failed().unwrap_or(self.asks);
        meta
    }

    /// The parameters of the session's last question, if that failed and is
    /// still to be sent again.
    fn failed(&self) -> Option<Params> {
        let heard = self
            .heard
            .get(&self.sheet.entry.doc?)?;
        let doc = self.sheet.note.doc();
        heard
            .iter()
            .find_map(|(turn, told)| match told {
                Told::Failed { params, .. } if told.holds(doc, *turn) => {
                    Some(*params)
                },
                _ => None,
            })
    }

    /// Takes back the buffer the store kept, newest first, fetching the
    /// images its entries' rasters show for their miniatures.
    pub(crate) fn restore(&mut self, kept: portal::Buffer, ports: &Ports) {
        kept.entries
            .into_iter()
            .rev()
            .for_each(|tree| {
                let images = preview::images(&tree, ports);
                self.buffer.take(tree, &images);
            });
    }

    /// Lets go of the links to `docs` in the buffer, as those are gone.
    pub(crate) fn forget(&mut self, docs: &[DocID], ports: &Ports) {
        if self.buffer.forget(docs) {
            ports.buffer(self.buffer.kept());
        }
        self.trail.forget(docs);
    }

    /// Applies a tap on the note's widgets, on a `size` screen.
    pub(crate) fn tap(
        &mut self,
        id: Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Outcome {
        if let Some(outcome) = self.rearrange(id, size) {
            return outcome;
        }
        match id {
            Id::Editor(_) => Outcome::Drawn(None),
            Id::Panel(panels::Id::Version) => {
                self.sheet.versions(ports);
                Outcome::Drawn(None)
            },
            Id::Panel(panels::Id::Back) if self.trail.is_empty() => {
                self.go(0, size)
            },
            Id::Panel(panels::Id::Visit(n)) => self.go(n, size),
            Id::Panel(panels::Id::Back) => self.back(),
            Id::Panel(id) => Outcome::Drawn(self.panel(id, ports, size)),
            Id::Outline(id) => {
                Outcome::Drawn(self.sheet.choose(id, ports, size))
            },
            Id::Finder(id) => Outcome::Drawn(self.sheet.step(id, size)),
            Id::Versions(id) => self.revise(id, ports, size),
            Id::Menu(act) => Outcome::Drawn(self.act(act, ports)),
            Id::Back(id) => match self.sheet.origin(id) {
                Some(origin) => Outcome::Back(Box::new(origin)),
                None => Outcome::Drawn(None),
            },
            Id::Forward(key) => match self.sheet.region(key) {
                Some((region, _)) if region.arrivals.len() == 1 => {
                    reach(&region.arrivals[0])
                },
                Some(_) => {
                    let card = Destinations::new(key);
                    self.sheet.card = Some(Card::Destinations(card));
                    Outcome::Drawn(None)
                },
                None => Outcome::Drawn(None),
            },
            Id::Again => {
                let again = panels::Id::Prompt;
                Outcome::Drawn(self.panel(again, ports, size))
            },
            Id::Destinations(id) => self.sheet.lead(id),
            Id::Lead(goal) => self.sheet.follow(goal, size),
            Id::Type(id) => {
                self.sheet.dial(id);
                Outcome::Drawn(None)
            },
            Id::State(id, choice) => match self.sheet.pick(id, choice, ports) {
                values if values.is_empty() => Outcome::Drawn(None),
                values => Outcome::Change(values),
            },
            Id::Peek(id, peek) => {
                self.sheet.peek(id, peek);
                Outcome::Drawn(self.arrange())
            },
            Id::Unsaved => Outcome::Drawn(None),
            Id::Return => self.back(),
        }
    }

    /// Goes back to where the last link was followed from.
    fn back(&mut self) -> Outcome {
        match self.trail.pop() {
            Some(trace) => Outcome::Return(Box::new(trace)),
            None => Outcome::Drawn(None),
        }
    }

    /// Goes to the recent document `n`, off the trail of links, on a `size`
    /// screen.
    fn go(&mut self, n: usize, size: (i32, i32)) -> Outcome {
        self.kit.panels.recent = false;
        match self.recent.get(n) {
            Some(visit) => {
                self.trail.clear(self.above(size));
                Outcome::Open(visit.doc.into(), None)
            },
            None => Outcome::Drawn(None),
        }
    }

    /// Takes `recent` as the documents opened last before the one on view.
    pub(crate) fn met(&mut self, recent: Vec<Visit>) {
        self.kit.panels.recent = false;
        self.recent = recent;
    }

    /// Puts on the desk `version`, the version of a document that is gone
    /// that `origin` names: read-only, titled as `origin` cites it, with
    /// no working copy to return to, of the kind `paper` says. A book's
    /// pages are fitted to the width of a `width` pixel screen. Leave the
    /// old note first.
    pub(crate) fn ghost(
        &mut self,
        origin: &Origin,
        version: Doc,
        (mut paper, width): (Paper, i32),
    ) {
        let mint = Mint {
            number: origin.version.number,
            head: origin.version.head,
            message: String::new(),
            time: origin.when,
            print: None,
        };
        let meta = Meta::new(origin.cite.clone(), stamp());
        let entry = Entry {
            meta: Meta {
                mints: vec![mint],
                ..meta
            },
            gone: Some(origin.path.doc),
            ..Entry::default()
        };
        let view = paper.start(None, width);
        let note = paper.note(version, view);
        let head = origin.version.head;
        let past = Past {
            paper: None,
            note,
            head,
        };
        self.sheet = Sheet {
            viewing: Viewing::Ghost(past),
            paper,
            entry,
            ..Sheet::default()
        };
        self.sheet.entry.meta.root = self.root();
        self.sheet.look(view);
    }

    /// Chooses what `stroke`, drawn with the selecting instrument in hand,
    /// encloses, which on a PDF's page or an answer is never nothing, as
    /// that itself is there to take; or, for a tap, what [`pick::tapped`]
    /// says; the stroke itself is wiped. Returns the area to repaint.
    fn select(&mut self, stroke: &Stroke) -> (Area, Class) {
        let view = self.sheet.note.view();
        let wet = Shape::of(stroke, &view).bounds;
        let before = self.sheet.outlined();
        let spots: Vec<Point> = stroke
            .spots()
            .map(|spot| view.px(spot.at))
            .collect();
        let tap = spots.first().filter(|first| {
            spots
                .iter()
                .all(|spot| spot.gap(**first) <= STILL)
        });
        self.sheet.chosen = match tap {
            Some(at) => pick::tapped(&self.sheet, *at),
            None => self.enclosed(stroke),
        };
        (
            wet.join(before)
                .join(self.sheet.outlined()),
            Class::Mark,
        )
    }

    /// What `stroke`, drawn with the selecting instrument in hand, encloses.
    fn enclosed(&self, stroke: &Stroke) -> Option<Selection> {
        let shape = Selection::drawn(stroke, self.kit.held)?;
        if self.sheet.flows() {
            return self.sheet.within(&shape);
        }
        let note = self.sheet.shown();
        let (owner, glyphs) = note.chosen(&shape);
        let shows = self
            .sheet
            .beneath()
            .shows(note.doc(), (owner, shape.bounds()));
        let some = shows || !glyphs.is_empty();
        some.then_some(Selection {
            passage: None,
            whole: None,
            glyphs,
            shape,
            owner,
        })
    }

    /// Notes that the pen, down to put the buffer entry chosen on the page,
    /// is at `at` on the `size` screen. Returns where the entry would land
    /// now, if it may.
    pub(crate) fn place(
        &mut self,
        at: geom::Point,
        size: (i32, i32),
    ) -> Option<Area> {
        let from = self
            .placing
            .as_ref()
            .map_or(at, |placing| placing.from);
        let (entry, place) = self.laid((from, at), size)?;
        let frame = entry.body.portal()?.frame()?;
        let area = self.sheet.note.area(geom::Rect {
            min: place.apply(frame.min),
            max: place.apply(frame.max),
        });
        let passed = self
            .placing
            .take()
            .map_or(area, |placing| placing.passed.join(area));
        self.placing = Some(Placing { passed, from, at });
        Some(area)
    }

    /// Pastes the entry the pen carried where it lifted; the tool held
    /// before is in hand again. Returns the area to repaint: where the entry
    /// is and all it passed over.
    pub(crate) fn put(&mut self, size: (i32, i32)) -> Option<(Area, Class)> {
        let Placing { passed, from, at } = self.placing.take()?;
        let laid = self.laid((from, at), size);
        let pasted = laid.and_then(|(entry, place)| {
            self.sheet
                .note
                .paste(&entry, place)
        });
        if pasted.is_some() {
            self.kit.held = self.kit.before;
        }
        let area = passed
            .grow(1)
            .join(pasted.unwrap_or_default());
        Some((area, Class::Page))
    }

    /// The buffer entry chosen, and its place were the pen, down at `first`,
    /// to lift at `last`: at its natural size there, moved as little as keeps
    /// it on the page and on the `size` screen, a quotation with room for
    /// its tab beside it; or, if it is to take the size drawn for it, fitted
    /// into the box between the two, keeping its proportions.
    fn laid(
        &self,
        (first, last): (geom::Point, geom::Point),
        size: (i32, i32),
    ) -> Option<(Tree, Place)> {
        let (_, entry) = self.buffer.chosen()?;
        let entry = entry.tree.clone();
        if !self.sheet.access().writable() {
            return None;
        }
        let view = self.sheet.note.view();
        let (from, at) = (view.px(first), view.px(last));
        let drawn = (from.x - at.x).abs() > BOX && (from.y - at.y).abs() > BOX;
        let portal = entry.body.portal()?;
        let place = match (drawn && self.kit.sizes, portal.frame()) {
            (true, Some(frame)) => fitted(frame, (first, last)),
            (false, Some(mut frame)) => {
                if portal.form == Form::Passage {
                    let beside = i64::from(TAB.0 + LINK.0 + TAB.0);
                    let edge = frame.max.x.0 + Scale::PANEL.sp(beside).0;
                    frame.max.x = Sp(edge);
                }
                let screen = geom::Rect {
                    max: view.sp(Point::new(size.0, size.1)),
                    min: view.sp(Point::new(0, 0)),
                };
                let page = self.sheet.sheet(last, size.0);
                rested(frame, last, (page, screen))
            },
            (_, None) => Place::new(1, 1, last),
        };
        Some((entry, place?))
    }

    /// Does `act` to what is chosen. Returns the area to repaint.
    fn act(&mut self, act: Act, ports: &Ports) -> Option<(Area, Class)> {
        let chosen = self.sheet.chosen.take()?;
        let outline = chosen
            .outline(&self.sheet.note.view())
            .map_or(Area::default(), |shape| shape.bounds);
        match act {
            Act::Delete if self.sheet.access().writable() => {
                let gone = self
                    .sheet
                    .note
                    .remove(&chosen.glyphs);
                Some((gone.join(outline), Class::Mark))
            },
            Act::Menu => {
                self.sheet.chosen = Some(chosen);
                None
            },
            Act::Copy | Act::Link => {
                let entry =
                    self.sheet
                        .capture(&chosen, act == Act::Link, ports);
                if let Some(entry) = entry {
                    let images = preview::images(&entry, ports);
                    self.buffer.take(entry, &images);
                    ports.buffer(self.buffer.kept());
                }
                Some((outline, Class::Mark))
            },
            Act::Delete => Some((outline, Class::Mark)),
            Act::Unlink | Act::Relink => {
                let linked = act == Act::Relink;
                let turned = self
                    .sheet
                    .changes(&chosen)
                    .then(|| chosen.single())
                    .flatten()
                    .and_then(|id| self.sheet.note.relink(id, linked));
                self.sheet.chosen = Some(chosen);
                let area = turned.unwrap_or_default();
                Some((area.join(outline), Class::Mark))
            },
            Act::Raise | Act::Lower | Act::Top | Act::Bottom => {
                let writable = self.sheet.changes(&chosen);
                let moved = match (writable, chosen.single()) {
                    (true, Some(id)) => self.sheet.note.restack(id, act),
                    _ => Area::default(),
                };
                self.sheet.chosen = Some(chosen);
                Some((moved.join(outline), Class::Mark))
            },
        }
    }

    /// Where the note is seen from.
    pub(crate) fn seen(&self) -> Viewport {
        self.sheet.note.view()
    }

    /// What the pen does on the note: nothing unless it can be written on.
    /// The cutoff is put down while it cannot cut.
    pub(crate) fn nib(&mut self) -> Nib {
        let cuts = self
            .agent()
            .is_some_and(|agent| agent.cuts);
        self.kit.suit(cuts);
        self.kit.rest(self.root());
        let live = self.sheet.access().writable() || self.kit.held.selects();
        match live && self.sheet.viewing.open() {
            true => self.kit.nib(),
            false => Nib::Rest,
        }
    }

    /// Takes a finished stroke from the `size` screen, which stops painting it
    /// wet: as it was drawn, and the exact shape it was meant as, if the pen
    /// was held to one. Returns the area to repaint: where a highlight or a
    /// shape settles, or where a refused stroke must be wiped.
    pub(crate) fn retire(
        &mut self,
        seq: u32,
        (wet, shape): (Stroke, Option<Stroke>),
        ports: &Ports,
        size: (i32, i32),
    ) -> (Area, Class) {
        let damage = match self.kit.held {
            Tool::Highlighter | Tool::Eraser | Tool::Pen => {
                let marks = !self.kit.marker.free;
                let (damage, class) = self.sheet.ink((wet, shape), marks);
                (
                    damage.join(self.trail.clear(self.above(size))),
                    class,
                )
            },
            Tool::Lasso | Tool::Rect => self.select(&wet),
            Tool::Cutoff => self.cut(&wet, ports, size),
            Tool::Paste => {
                let shown = Shape::of(&wet, &self.sheet.note.view()).bounds;
                (shown, Class::Mark)
            },
        };
        ports.show(Cmd::Retire(seq));
        damage
    }

    /// Takes `stroke` as the cutoff of the session turn it is drawn
    /// across, unless that turn takes none: what is below it goes, and the
    /// rest is sent as the prompt sends it; the tool held before is in hand
    /// again. The stroke itself is never kept.
    fn cut(
        &mut self,
        stroke: &Stroke,
        ports: &Ports,
        size: (i32, i32),
    ) -> (Area, Class) {
        let wet = Shape::of(stroke, &self.sheet.note.view()).bounds;
        let cuts = self
            .agent()
            .is_some_and(|agent| agent.cuts);
        let sent = cuts
            .then(|| self.send(Some(stroke), ports))
            .flatten();
        let Some((area, class)) = sent else {
            return (wet, Class::Mark);
        };
        self.kit.held = self.kit.before;
        self.attend((area.join(wet), class), (size, i32::MAX))
    }

    /// What the agent panel offers, if the paper on the desk is one the
    /// agent works on: while the session may change and the server is in
    /// reach, the cutoff cuts, and the prompt sends the last turn's
    /// question, if it asks anything; while the session may change, in reach
    /// or not, the prompt takes back the question waiting for its answer.
    fn agent(&self) -> Option<Agent> {
        if !self.sheet.paper.agent() {
            return None;
        }
        let writable = self.sheet.access().writable();
        let cuts = writable && self.online;
        let doc = self.sheet.note.doc();
        let prompt = match session::last(doc) {
            Some((id, Turn::Ask(Stage::Cut(_) | Stage::Open)))
                if cuts && !doc.kids(id).is_empty() =>
            {
                Prompt::Send
            },
            Some((_, Turn::Ask(Stage::Pending { .. }))) if writable => {
                Prompt::Cancel
            },
            _ => Prompt::Idle,
        };
        Some(Agent { prompt, cuts })
    }

    /// The model parameters in hand: those the session's last turn was sent
    /// with, if it is waiting to be answered, or else those Settings start
    /// new questions with.
    fn params(&self) -> Params {
        session::asking(self.sheet.note.doc()).unwrap_or(self.asks)
    }

    /// Sends the last turn's question: what it holds above the cutoff
    /// `drawn`, the rest of it gone, or all of it if none was; put back as
    /// it was if the version cannot be stamped. Checkpoints the session,
    /// marks the turn waiting under a ticket of that version and the record
    /// marking it, forgets what was told of it, and poses the question. The
    /// next question starts at Settings' tier and effort again. Nothing if
    /// there is no question to send.
    fn send(
        &mut self,
        drawn: Option<&Stroke>,
        ports: &Ports,
    ) -> Option<(Area, Class)> {
        let (note, params) = (&mut self.sheet.note, self.kit.cut);
        let cut = match drawn {
            Some(stroke) => note.cut(stroke, params),
            None => note.close(params),
        }?;
        self.sheet.save(ports);
        let id = self.sheet.entry.doc?;
        let stamped = self
            .sheet
            .entry
            .stamp(self.sheet.note.doc(), ports);
        let Some(head) = stamped else {
            let back = self.sheet.note.undo();
            return Some((cut.join(back), Class::Ui));
        };
        let seq = self.sheet.entry.seq;
        let doc = self.sheet.note.doc();
        let (asked, edit) = session::send(doc, id, head, seq + 1)?;
        let area = self
            .sheet
            .note
            .apply(|_| Some(edit))?;
        self.sheet.save(ports);
        ports.snapshot();
        self.hear((asked.doc, asked.turn), None);
        self.kit.cut = self.asks;
        Some((cut.join(area), Class::Ui))
    }

    /// Applies a tap on the note's panels on a `size` screen.
    fn panel(
        &mut self,
        id: panels::Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        match id {
            panels::Id::Paging(turn) => self.sheet.turn(turn, size),
            panels::Id::Entry(n) => {
                self.buffer.choose(n);
                None
            },
            panels::Id::Contents => {
                self.sheet.contents(size);
                None
            },
            panels::Id::Type => {
                self.sheet.card = Some(Card::Type);
                None
            },
            panels::Id::Undo | panels::Id::Redo
                if !self.sheet.access().writable() =>
            {
                None
            },
            panels::Id::Prompt => match self.agent()?.prompt {
                Prompt::Cancel => {
                    self.kit.cut = self.params();
                    self.sheet.retract(ports)
                },
                Prompt::Send => {
                    let sent = self.send(None, ports)?;
                    Some(self.attend(sent, (size, i32::MAX)))
                },
                Prompt::Idle => None,
            },
            panels::Id::Undo => {
                let undone = self.sheet.note.undo();
                Some(self.sheet.reverted(undone, size))
            },
            panels::Id::Redo => {
                let redone = self.sheet.note.redo();
                Some(self.sheet.reverted(redone, size))
            },
            _ => {
                let held = self.kit.held;
                self.kit.tap(id);
                let other = self.kit.held != held;
                other.then(|| (self.sheet.unchoose(), Class::Mark))
            },
        }
    }

    /// Checkpoints the note and takes it off the books: returns its catalog
    /// entry, with the screen it was left at, and its preview on a `size`
    /// screen, showing what `thumbs` says if any, unless it is `drawn` and as
    /// it was; once, and nothing after until another note is put on the desk,
    /// so an entry the library has changed since is never filed again. A note
    /// never created returns nothing.
    pub(crate) fn leave(
        &mut self,
        ports: &Ports,
        size: (i32, i32),
        (thumbs, drawn): (Option<Open>, bool),
    ) -> Option<(DocID, Meta, Option<Picture>)> {
        self.sheet.checkpoint(ports);
        let mut sheet = mem::take(&mut self.sheet);
        let doc = sheet.entry.doc?;
        let view = sheet.note.view();
        let last = sheet.paper.last(&view);
        let thumbs = thumbs
            .filter(|thumbs| !drawn || sheet.entry.changed(*thumbs, last));
        let shown = thumbs.map(|thumbs| match thumbs {
            Open::First => sheet.paper.start(None, size.0),
            Open::Last => view,
        });
        let picture = shown.and_then(|shown| {
            sheet.note.look(shown);
            sheet.note.develop(ports);
            sheet.paper.develop(ports);
            sheet
                .paper
                .cover(&sheet.note, size.0)
        });
        let meta = Meta {
            last: Some(last),
            ..sheet.entry.meta
        };
        Some((doc, meta, picture))
    }

    /// Applies a tap on the Versions overlay, on a `size` screen.
    fn revise(
        &mut self,
        id: versions::Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Outcome {
        let Some(Card::Versions(mut overlay)) = self.sheet.card.take() else {
            return Outcome::Drawn(None);
        };
        let ask = overlay.tap(id, &self.sheet.timeline());
        self.sheet.card = Some(Card::Versions(overlay));
        let drawn = match ask {
            Ask::Mint(bump, message) => {
                self.sheet
                    .mint(bump, message, ports);
                None
            },
            Ask::Fork => match self.sheet.fork(ports) {
                Some((doc, meta)) => {
                    return Outcome::Open(doc.into(), Some(Box::new(meta)));
                },
                None => None,
            },
            Ask::View(n) => {
                let head = self
                    .sheet
                    .entry
                    .meta
                    .mints
                    .get(n)
                    .map(|m| m.head);
                head.and_then(|head| self.visit(Some(head), ports, size))
            },
            Ask::Working => self.visit(None, ports, size),
            Ask::Close => {
                self.sheet.card = None;
                None
            },
            Ask::Nothing => None,
        };
        Outcome::Drawn(drawn)
    }

    /// Adds the note's panels, and any overlay, on a `size` screen.
    pub(crate) fn view(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        let state = self.state();
        let kit = (&self.kit, self.panels.as_slice());
        if let Some(editor) = &self.editor {
            let outside = Id::Editor(editor::Id::Outside);
            let screen = Area::sized(0, 0, size.0, size.1);
            scene.push(outside, screen, Look::fill(PAPER, 0.0));
            scene.hole(screen);
            scene.target(outside, screen);
            if self.held.is_some() {
                self.places(scene, size);
                return;
            }
            scene.nest(|scene| panels::view(scene, size, kit, &state));
            scene.nest(|scene| editor.view(scene, size));
            return;
        }
        let view = self.sheet.note.view();
        self.sheet
            .leads()
            .into_iter()
            .for_each(|(area, goal)| {
                scene.target(Id::Lead(goal), area.grow(NEAR));
            });
        self.sheet
            .choices()
            .into_iter()
            .for_each(|(area, (id, choice))| {
                scene.target(Id::State(id, choice), area);
                scene.pad(area);
            });
        self.sheet
            .peeks()
            .into_iter()
            .for_each(|(area, (id, peek))| {
                scene.target(Id::Peek(id, peek), area);
                scene.pad(area);
            });
        let tabs = self.tabs(size);
        tabs.iter().for_each(|tab| {
            if let Some(area) = tab.framed {
                widget::brackets(scene, tab.id, area);
            }
        });
        tabs.iter().for_each(|tab| {
            let icon = match tab.id {
                Id::Back(_) => Icon::Backlink,
                _ => Icon::Forward,
            };
            widget::link(scene, tab.id, tab.area, icon, tab.count);
        });
        let sends = state
            .agent
            .is_some_and(|agent| agent.prompt == Prompt::Send);
        if let (true, Paper::Session(turns)) = (sends, &self.sheet.paper) {
            turns
                .failed(&view)
                .iter()
                .filter_map(Area::bounds)
                .for_each(|bounds| again(scene, bounds));
        }
        match self.held {
            Some(_) => self.places(scene, size),
            None => {
                scene.nest(|scene| panels::view(scene, size, kit, &state));
            },
        }
        match (&self.sheet.card, self.sheet.paper.book()) {
            (Some(Card::Versions(overlay)), _) => {
                let timeline = self.sheet.timeline();
                scene.nest(|scene| overlay.view(scene, size, &timeline));
            },
            (Some(Card::Outline(scroll)), Some(reading)) => {
                let leaf = |at| reading.pages().book().leaf(at);
                if let Some(listing) = self.sheet.listing() {
                    scene.nest(|scene| {
                        listing.view(scene, size, *scroll, leaf);
                    });
                }
            },
            (Some(Card::Destinations(card)), _) => {
                if let Some((region, _)) = self.sheet.region(card.key) {
                    let (_, _, right, foot) = tabs
                        .iter()
                        .find(|tab| tab.id == Id::Forward(card.key))
                        .and_then(|tab| tab.area.bounds())
                        .unwrap_or_default();
                    let rows: Vec<Row> = region
                        .arrivals
                        .iter()
                        .map(row)
                        .collect();
                    let tab = (right + 1, foot + 1);
                    scene.nest(|scene| card.view(scene, size, tab, &rows));
                }
            },
            (Some(Card::Type), _) => {
                if let Some(setting) = self.sheet.setting() {
                    let live = self.sheet.dials();
                    let shown = (&setting, live);
                    scene.nest(|scene| typography::view(scene, size, shown));
                }
            },
            _ => {},
        }
        if let (Some(chosen), None) = (&self.sheet.chosen, &self.sheet.card) {
            let offer = self.sheet.offer(chosen);
            scene.nest(|scene| chosen.menu(scene, size, &view, &offer));
        }
        if self.sheet.card.is_none() {
            scene.nest(|scene| self.sheet.finder.view(scene, size));
            self.trail
                .view(scene, Id::Return, self.above(size));
        }
        let unsaved = self
            .sheet
            .doc()
            .and_then(|doc| self.unsaved.get(&doc));
        if let Some(why) = unsaved {
            unsaved_line(scene, size.0, why);
        }
    }

    /// The note's versions, oldest first.
    #[cfg(test)]
    pub(crate) fn mints(&self) -> &[Mint] {
        &self.sheet.entry.meta.mints
    }

    /// The entry of `doc`, if that is the document open.
    pub(crate) fn entry(&self, doc: DocID) -> Option<Meta> {
        (self.doc() == Some(doc)).then(|| self.sheet.entry.meta.clone())
    }

    /// Takes on `meta`, the entry of `doc` as another device left it, if
    /// that is the document open: only what devices share, and not where
    /// the person is in it.
    pub(crate) fn filed(&mut self, doc: DocID, meta: &Meta) {
        if self.doc() != Some(doc) {
            return;
        }
        let ours = &mut self.sheet.entry.meta;
        let last = ours.last;
        *ours = ours.clone().carded(meta.card());
        ours.last = last;
    }

    /// What the document on view holds, unless it is a past version.
    #[cfg(test)]
    pub(crate) fn content(&self) -> Option<&Doc> {
        let works = matches!(self.sheet.viewing, Viewing::Working);
        works.then(|| self.sheet.note.doc())
    }

    /// What the next paste places.
    #[cfg(test)]
    pub(crate) fn taken(&self) -> Option<&Tree> {
        let (_, entry) = self.buffer.chosen()?;
        Some(&entry.tree)
    }

    /// Locks the note, as Lock in the library would.
    #[cfg(test)]
    pub(crate) fn lock(&mut self) {
        self.sheet.entry.meta.locked = true;
    }

    /// How many strokes the note holds.
    pub(crate) fn len(&self) -> usize {
        self.sheet.note.len()
    }

    /// Where on the screen the session's last turn starts.
    #[cfg(test)]
    pub(crate) fn foot(&self) -> Option<Point> {
        let turns = self
            .sheet
            .note
            .doc()
            .kids(GlyphID::ROOT);
        let corner = self.sheet.corner(*turns.last()?)?;
        Some(self.seen().px(corner))
    }

    /// As [`Sheet::answered`], going to the answer, on the `size` screen,
    /// from wherever the person is; or hearing why the question failed, if
    /// it did, and showing that, unless they have gone half a screen from
    /// it: asked again, it is asked of the same tier.
    pub(crate) fn answered(
        &mut self,
        asked: &Asked,
        state: JobState,
        ports: &Ports,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        let why = match &state {
            JobState::Failed(why) => Some(why.clone()),
            JobState::Done(_) | JobState::Cancelled | JobState::Running => None,
        };
        let context = match &state {
            JobState::Done(answer) => Some(answer.context),
            _ => None,
        };
        let params = self.params();
        let was = (self.sheet.last(), self.sheet.writing(size));
        let damage = self
            .sheet
            .answered(asked, state, ports);
        let failed = why.is_some();
        let doc = self.sheet.note.doc();
        let told =
            why.and_then(|why| Told::failed((why, params), doc, asked.turn));
        self.hear((asked.doc, asked.turn), told);
        let damage = self.arranged(damage?);
        if !failed {
            let there = context.and_then(|context| match asked.routine() {
                true => self
                    .sheet
                    .receive(&context, was, size),
                false => self.sheet.greet(asked.turn, size),
            });
            return there.or(Some(damage));
        }
        self.kit.cut = params;
        Some(self.attend(damage, (size, size.1 / 2)))
    }

    /// Arranges the session, `damage` done to it, and brings the sheet its
    /// last question waits on, or failed with, into sight, as
    /// [`Sheet::attend`] does. Returns the area to repaint for it all.
    fn attend(
        &mut self,
        damage: (Area, Class),
        within: ((i32, i32), i32),
    ) -> (Area, Class) {
        let damage = self.arranged(damage);
        self.sheet
            .attend(within)
            .unwrap_or(damage)
    }

    /// Arranges the session, `damage` done to it. Returns the area to repaint
    /// for both.
    fn arranged(&mut self, (area, class): (Area, Class)) -> (Area, Class) {
        let grown = self.arrange();
        (
            grown.map_or(area, |(grown, _)| area.join(grown)),
            class,
        )
    }

    /// As [`Sheet::arrange`], with what is heard of the session's
    /// questions, and known of what its interactive bubbles are of.
    pub(crate) fn arrange(&mut self) -> Option<(Area, Class)> {
        let doc = self.sheet.entry.doc;
        let mut heard = doc.and_then(|doc| self.heard.get_mut(&doc));
        heard
            .iter_mut()
            .flat_map(|heard| heard.values_mut())
            .for_each(Told::tick);
        let none = Heard::new();
        let heard = heard.map_or(&none, |heard| &*heard);
        self.sheet
            .arrange((heard, &self.things), self.size)
    }

    /// What the interactive bubbles of the open note are of, if it holds
    /// any.
    pub(crate) fn asks_of(&self) -> Vec<&Value> {
        left(self.sheet.note.doc())
            .flat_map(Applet::values)
            .collect()
    }

    /// Whether `things` is how what those are of is, as far as it knows.
    pub(crate) fn knows(&self, things: &Things) -> bool {
        self.things == *things
    }

    /// Takes `things` as how what those are of is.
    pub(crate) fn learn(&mut self, things: Things) {
        self.things = things;
    }

    /// When what shows on `screen` of the questions the open session waits
    /// on is next to change, if it waits on any.
    pub(crate) fn ticks(&self, screen: Area) -> Option<Instant> {
        let heard = self
            .doc()
            .and_then(|doc| self.heard.get(&doc));
        heard
            .into_iter()
            .flatten()
            .filter(|(turn, told)| told.holds(self.sheet.note.doc(), **turn))
            .filter_map(|(_, told)| told.ticks())
            .chain(self.sheet.beats(screen))
            .min()
    }

    /// Hears `told` of question turn `turn` of session `doc`, or that
    /// nothing is told of it any more. What is told shows only while it
    /// holds of its turn (see [`Told::holds`]).
    pub(crate) fn hear(
        &mut self,
        (doc, turn): (DocID, GlyphID),
        told: Option<Told>,
    ) {
        let heard = self.heard.entry(doc).or_default();
        let told = match (heard.remove(&turn), told) {
            (Some(Told::Doing(before)), Some(Told::Doing(progress))) => {
                Some(Told::Doing(before.then(progress)))
            },
            (_, told) => told,
        };
        heard.extend(told.map(|told| (turn, told)));
    }

    /// Takes that the server holds what question turn `turn` of session
    /// `doc` was sent from.
    pub(crate) fn backed(&mut self, (doc, turn): (DocID, GlyphID)) {
        if let Some(heard) = self.heard.get_mut(&doc) {
            heard.retain(|id, told| {
                *id != turn || !matches!(told, Told::Unbacked(_))
            });
        }
    }

    /// Takes that `doc` cannot be saved, and `why`, or can again (none):
    /// shown over it while it is open. If it is, the store gets all of it,
    /// to hold until it can save it.
    pub(crate) fn saving(
        &mut self,
        doc: DocID,
        why: Option<String>,
        ports: &Ports,
    ) {
        let Some(why) = why else {
            self.unsaved.remove(&doc);
            return;
        };
        self.unsaved.insert(doc, why);
        if self.sheet.holds(doc) {
            self.sheet.checkpoint(ports);
        }
    }

    /// The notes that cannot be saved.
    pub(crate) fn unkept(&self) -> impl Iterator<Item = DocID> {
        self.unsaved.keys().copied()
    }

    /// Whether the open note cannot be saved.
    fn unsaved(&self) -> bool {
        self.doc()
            .is_some_and(|doc| self.unsaved.contains_key(&doc))
    }

    /// Erases with the eraser as it is set, as [`Sheet::erase`] does, at `at`
    /// on the panel as the page was `seen`, going there from where on the
    /// panel it last was, if it is the same contact.
    pub(crate) fn erase(&mut self, at: Point, seen: Viewport) -> (Area, Class) {
        let from = self
            .rubbed
            .replace(at)
            .unwrap_or(at);
        let view = self.seen();
        let [from, to] = [from, at].map(|at| view.px(seen.sp(at)));
        self.sheet
            .erase((from, to), self.kit.rubber)
    }

    /// Ends an eraser contact, as [`Sheet::lift`] does.
    pub(crate) fn lift(&mut self) -> (Area, Class) {
        self.rubbed = None;
        (self.sheet.lift(), Class::Mark)
    }

    /// As [`Sheet::due`].
    pub(crate) fn due(&self) -> Option<Instant> {
        self.sheet.due(self.unsaved())
    }

    /// As [`Sheet::idle`].
    pub(crate) fn idle(&mut self, ports: &Ports) {
        self.sheet
            .idle(self.unsaved(), ports)
    }

    /// As [`Sheet::doc`].
    pub(crate) fn doc(&self) -> Option<DocID> {
        self.sheet.doc()
    }

    /// Arranges the panels as `panels`, and, if they are being edited,
    /// has the editor show them among `wardrobe`.
    pub(crate) fn wear(&mut self, wardrobe: Wardrobe, panels: Vec<Panel>) {
        if let Some(editor) = &mut self.editor {
            editor.kept(wardrobe, panels.clone());
        }
        self.panels = panels;
    }

    /// What kind of document is on view.
    pub(crate) fn root(&self) -> Root {
        match &self.sheet.paper {
            Paper::Session(_) => Root::Session,
            Paper::Book(reading) => reading.root(),
            Paper::Note(_) => Root::Canvas,
        }
    }

    /// Applies a tap on `id`, on a `size` screen, while the panels are
    /// edited: in the editor's card, or on a panel. Nothing if they are
    /// not.
    fn rearrange(&mut self, id: Id, size: (i32, i32)) -> Option<Outcome> {
        let editor = self.editor.as_mut()?;
        let upshot = match id {
            Id::Editor(id) => editor.tap(id),
            Id::Panel(id) => editor.touch(id),
            _ => Upshot::Drawn,
        };
        let screen = Area::sized(0, 0, size.0, size.1);
        Some(match upshot {
            Upshot::Change(change) => Outcome::Arrange(change),
            Upshot::Drawn => Outcome::Drawn(Some((screen, Class::Ui))),
            Upshot::Close => {
                self.editor = None;
                Outcome::Drawn(Some((screen, Class::Page)))
            },
        })
    }

    /// The panels with the one on `from`, that a finger took hold of at
    /// `start` on a `size` screen, let go of at `to`; none if that moves
    /// nothing.
    pub(crate) fn docked(
        &self,
        from: Edge,
        (start, to): (Point, Point),
        size: (i32, i32),
    ) -> Option<Vec<Panel>> {
        let kit = (&self.kit, self.panels.as_slice());
        panels::docked(size, kit, &self.state(), from, (start, to))
    }

    /// The tabs of the links on the note and of what links lead to on it,
    /// where they show on a `size` screen: those whose corner is on it, at
    /// that corner, a quotation's beside it, a highlight's or a passage's at
    /// the edge of its page, in line with it, and a page's or the whole
    /// document's just inside it; all kept off the open panels, the status
    /// indicator, and each other.
    fn tabs(&self, size: (i32, i32)) -> Vec<Tab> {
        let note = self.sheet.shown();
        let doc = note.doc();
        let screen = Area::sized(0, 0, size.0, size.1);
        let corner = |area: Area| {
            let (_, top, right, _) = area.bounds()?;
            let shows = area.meets(screen) && (0..size.1).contains(&top);
            shows.then_some((right, top))
        };
        let back = note
            .links()
            .into_iter()
            .filter_map(|(id, area)| {
                let (right, top) = corner(area)?;
                let form = doc.body(id)?.portal()?.form;
                let at = match form {
                    Form::Passage => (right + TAB.0 + LINK.0, top),
                    Form::Region => (right + TAB.0, top - TAB.1),
                };
                Some(Tab {
                    area: widget::linked(at, None),
                    id: Id::Back(id),
                    framed: None,
                    count: None,
                })
            });
        let forward = self
            .sheet
            .live()
            .filter_map(|(region, rect)| {
                let area = note.area(rect);
                let (right, top) = corner(area)?;
                let paper = region.paper(doc);
                let page = self
                    .sheet
                    .margin(region)
                    .and_then(|page| note.area(page).bounds());
                let at = match page {
                    Some((_, _, edge, _)) => {
                        let line = top + (area.size().1 - LINK.1) / 2;
                        (edge - TAB.0, line)
                    },
                    None if paper => (right - TAB.0, top + TAB.0),
                    None => (right + TAB.0, top - TAB.1),
                };
                let count = Some(region.arrivals.len());
                Some(Tab {
                    area: widget::linked(at, count),
                    framed: (!paper).then_some(area),
                    id: Id::Forward(region.key),
                    count,
                })
            });
        let tabs: Vec<Tab> = back.chain(forward).collect();
        let open = self
            .panels
            .iter()
            .filter(|panel| !self.kit.panels.shut(panel.edge))
            .filter_map(|panel| self.framed(panel.edge, size))
            .chain([widget::corner(size.0)])
            .collect();
        let wanted: Vec<Area> = tabs
            .iter()
            .map(|tab| tab.area)
            .collect();
        tabs.into_iter()
            .zip(tabs::placed(&wanted, size, open))
            .map(|(tab, area)| Tab { area, ..tab })
            .collect()
    }

    /// Where the panel on `edge` shows on a `size` screen, or would, open.
    pub(crate) fn framed(&self, edge: Edge, size: (i32, i32)) -> Option<Area> {
        let kit = (&self.kit, self.panels.as_slice());
        panels::frame(size, kit, &self.state(), edge)
    }

    /// The edge of the panel that shows at `at` on a `size` screen, open.
    pub(crate) fn paneled(&self, at: Point, size: (i32, i32)) -> Option<Edge> {
        self.panels
            .iter()
            .map(|panel| panel.edge)
            .find(|edge| {
                self.framed(*edge, size)
                    .is_some_and(|frame| frame.contains(at))
            })
    }

    /// Opens the panel on `from`, about to be docked where `to` is nearest
    /// on a `size` screen, and the one there, if either is shut and they are
    /// not the same.
    pub(crate) fn unshut(&mut self, from: Edge, to: Point, size: (i32, i32)) {
        let edge = panels::nearest(&self.kit, from, to, size);
        if edge != from {
            self.kit.panels.open([from, edge]);
        }
    }

    /// The places of the panels on a `size` screen, with the one in hand.
    fn places(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        let moved = self
            .held
            .filter(|held| held.moved)
            .and_then(|held| {
                self.docked(held.edge, (held.from, held.at), size)
            });
        let panels = moved
            .as_deref()
            .unwrap_or(&self.panels);
        let kit = (&self.kit, panels);
        panels.iter().for_each(|panel| {
            let edge = panel.edge;
            let frame = panels::frame(size, kit, &self.state(), edge);
            let id = panels::Id::Panel(edge).into();
            widget::place(scene, id, frame.unwrap_or_default(), edge);
        });
    }

    /// What the panels show of the note on view.
    fn state(&self) -> State<'_> {
        State {
            past: matches!(self.sheet.access(), Access::Past(_)),
            editing: self
                .editor
                .as_ref()
                .map(Editor::editing),
            pages: self.sheet.paging(),
            back: self.returns() || !self.recent.is_empty(),
            agent: self.agent(),
            recent: &self.recent,
            buffer: &self.buffer,
            root: self.root(),
        }
    }

    /// Lets the person arrange the panels, among `wardrobe`.
    pub(crate) fn edit(&mut self, wardrobe: Wardrobe) {
        self.sheet.card = None;
        self.editor = Some(Editor::new(wardrobe, self.panels.clone()));
    }

    /// Whether a card is over the note.
    pub(crate) fn carded(&self) -> bool {
        self.sheet.card.is_some()
    }

    /// Whether the panels are being edited.
    pub(crate) fn editing(&self) -> bool {
        self.editor.is_some()
    }

    /// Ends the editing of the panels: what changed is kept already.
    pub(crate) fn settle(&mut self) {
        self.editor = None;
    }
}

/* Utilities for Desk */

impl Desk {
    /// Fetches version `head` and puts it on view, read-only, or the working
    /// copy if none. Returns the area to repaint, if the view changed.
    pub(crate) fn visit(
        &mut self,
        head: Option<Digest>,
        ports: &Ports,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        let version = match head {
            Some(head) if self.sheet.shows(Some(head)) => return None,
            Some(head) => Some((head, ports.version(head)?)),
            None => None,
        };
        self.recall(version, size)
    }

    /// Where the reader is, on a screen `wide` across, to come back to; none
    /// on a version of a document that is gone.
    pub(crate) fn trace(&self, wide: i32) -> Option<Trace> {
        let view = self.sheet.note.view();
        let title = &self.sheet.entry.meta.title;
        let past = self.sheet.viewing.past();
        let read = self
            .sheet
            .paper
            .book()
            .and_then(|reading| reading.read(&view));
        let name = match (&read, self.sheet.paper.book()) {
            (Some(span), _) => format!("{title}{}", self.sheet.placed(span)),
            (None, Some(reading)) => {
                format!("{title}, page {}", reading.current(&view) + 1)
            },
            (None, None) => title.clone(),
        };
        let sel = read.map_or(Selector::Whole, Selector::Passage);
        let at = (self.sheet.doc()?, GlyphID::ROOT);
        let to = Location {
            version: past.map(|past| past.head),
            path: Path::new(at, sel),
        };
        Some(Trace {
            name,
            view,
            wide,
            to,
        })
    }

    /// Remembers `trace` as where a link was followed from.
    pub(crate) fn mark(&mut self, trace: Trace) {
        self.trail.push(trace);
    }

    /// Whether there is a link to go back along.
    pub(crate) fn returns(&self) -> bool {
        !self.trail.is_empty()
    }

    /// A `size` screen down to the bar that steps through what was found, if
    /// that shows.
    fn above(&self, size: (i32, i32)) -> (i32, i32) {
        match self.sheet.finder.at() {
            Some(_) => (size.0, size.1 - finder::ROOM),
            None => size,
        }
    }

    /// Lets go of where links were followed from.
    pub(crate) fn stray(&mut self, size: (i32, i32)) {
        self.trail.clear(self.above(size));
    }

    /// Sees the note as `trace` saw it, on a screen now `wide` across: a
    /// note at the scale it is written at, and a book or a session as much
    /// of it across; an EPUB is already at the passage it was at. The
    /// screen is told, as the pen writes by it.
    pub(crate) fn retrace(&mut self, trace: &Trace, wide: i32) {
        let view = match self.sheet.beneath() {
            Paper::Book(_) | Paper::Session(_) => {
                trace.view.across(trace.wide, wide)
            },
            Paper::Note(_) => trace.view,
        };
        if let Selector::Passage(_) = trace.to.path.sel {
            let (now, page) = (self.sheet.note.view(), self.sheet.paging());
            self.sheet.look(view);
            if self.sheet.paging() != page {
                self.sheet.look(now);
            }
            return;
        }
        self.sheet.look(view);
    }

    /// As [`Sheet::stands`].
    pub(crate) fn stands(
        &mut self,
        head: Digest,
        to: &Location,
        ports: &Ports,
    ) -> bool {
        self.sheet
            .stands(head, &to.path, ports)
    }

    /// Puts `version`, a version of the note and its checkpoint, on view,
    /// read-only, or the working copy if none. Returns the area to
    /// repaint, if the view changed.
    pub(crate) fn recall(
        &mut self,
        version: Option<(Digest, Doc)>,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        let head = version
            .as_ref()
            .map(|(head, _)| *head);
        let gone = self.sheet.viewing.gone();
        if self.sheet.shows(head) || (head.is_none() && gone) {
            return None;
        }
        let past = version.map(|(head, doc)| {
            let paper = self.sheet.paper.again(&doc);
            let view = self.sheet.note.view();
            let note = paper
                .as_ref()
                .unwrap_or(&self.sheet.paper)
                .note(doc, view);
            Past { paper, note, head }
        });
        self.sheet.viewing = match (past, gone) {
            (Some(past), true) => Viewing::Ghost(past),
            (Some(past), false) => Viewing::Past(past),
            (None, _) => Viewing::Working,
        };
        self.sheet.chosen = None;
        Some((Area::sized(0, 0, size.0, size.1), Class::Page))
    }
}

/// `arrival` as a row of the card listing destinations: the title of the
/// document holding it, over what that is, the page it is on, if it has
/// pages, and when it was taken.
fn row(arrival: &Arrival) -> Row {
    let page = arrival
        .link
        .owner
        .number()
        .map(|n| format!(", page {}", n + 1))
        .unwrap_or_default();
    Row {
        title: arrival.title.clone(),
        line: format!(
            "{}{page} · {}",
            arrival.root.name(),
            ago(arrival.link.when)
        ),
    }
}

/// The place of `frame`, a portal's in its own space, set down at `at` in
/// document space: at its natural size, or smaller to fit the page, whose
/// room is `page`, and moved as little as keeps it on that and, where it
/// fits, on the `screen`.
fn rested(
    frame: geom::Rect,
    at: geom::Point,
    (page, screen): (geom::Rect, geom::Rect),
) -> Option<Place> {
    let span = |rect: geom::Rect| {
        (
            rect.max.x.0 - rect.min.x.0,
            rect.max.y.0 - rect.min.y.0,
        )
    };
    let (wide, tall) = span(frame);
    let (room, high) = span(page);
    let fits = |long: i64, room: i64| room as f64 / long.max(1) as f64;
    let scale = fits(wide, room)
        .min(fits(tall, high))
        .min(1.0);
    let num = ((scale * f64::from(STEPS)).floor()).max(1.0) as u32;
    let long = |long: i64| long * i64::from(num) / i64::from(STEPS);
    let kept = |at: Sp, long: i64, room: [(Sp, Sp); 2]| {
        room.into_iter()
            .fold(at.0, |at, (from, to)| {
                match to.0 - long >= from.0 {
                    true => at.clamp(from.0, to.0 - long),
                    false => at,
                }
            })
    };
    let across = [
        (screen.min.x, screen.max.x),
        (page.min.x, page.max.x),
    ];
    let down = [
        (screen.min.y, screen.max.y),
        (page.min.y, page.max.y),
    ];
    let corner = geom::Point::new(
        Sp(kept(at.x, long(wide), across)),
        Sp(kept(at.y, long(tall), down)),
    );
    Place::new(num, STEPS, corner)
}

/// The place that fits `frame`, a portal's in its own space, into the box
/// with corners `ends`, in document space, keeping its proportions.
fn fitted(
    frame: geom::Rect,
    ends: (geom::Point, geom::Point),
) -> Option<Place> {
    let (a, b) = ends;
    let corner = geom::Point::new(a.x.min(b.x), a.y.min(b.y));
    let wide = (a.x.0 - b.x.0).abs() as f64
        / (frame.max.x.0 - frame.min.x.0).max(1) as f64;
    let tall = (a.y.0 - b.y.0).abs() as f64
        / (frame.max.y.0 - frame.min.y.0).max(1) as f64;
    let scale = wide.min(tall);
    let num = (scale * f64::from(STEPS))
        .round()
        .max(1.0) as u32;
    Place::new(num, STEPS, corner)
}

/// The button sending a failed question again, at the right of the text of
/// the sheet that says why, whose `bounds` are given, centred in its height.
fn again(scene: &mut Scene<Id>, (_, y0, x1, y1): (i32, i32, i32, i32)) {
    let label = "Try again";
    let x = x1 + 1 - widget::breadth(label);
    let y = (y0 + y1 - widget::BUTTON) / 2;
    let width = widget::button(scene, Id::Again, (x, y), label);
    scene.pad(Area::sized(x, y, width, widget::BUTTON));
}

/// The line saying the open note cannot be saved, and `why`, at the top
/// centre of a screen `width` wide: a card as floaters are, its words a
/// label that answers no taps.
fn unsaved_line(scene: &mut Scene<Id>, width: i32, why: &str) {
    let id = Id::Unsaved;
    let slots = [Slot::Word {
        text: format!("Not saved: {why}"),
        mode: Mode::Label,
        kind: BODY,
        id,
    }];
    let at = ((width - widget::wide(&slots)) / 2, UNSAVED.1);
    widget::bar(scene, id, at, UNSAVED.0, &slots);
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use std::collections::HashMap;
    use std::f64::consts::TAU;
    use std::sync::mpsc::Receiver;
    use std::sync::mpsc::channel;
    use std::thread;

    use stepanova_core::codec::bytes;
    use stepanova_core::codec::open;
    use stepanova_core::codec::seal;
    use stepanova_core::codec::whole;
    use stepanova_core::color::Color;
    use stepanova_core::edit::Edit;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::Pdf;
    use stepanova_core::glyph::Tree;
    use stepanova_core::hash::DocID;
    use stepanova_core::hash::Hash;
    use stepanova_core::pack::saying;
    use stepanova_core::path::Extractor;
    use stepanova_core::path::Span;
    use stepanova_core::portal::Portal;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Tier;
    use stepanova_core::version::Stamp;
    use stepanova_pdf::book::Book;
    use stepanova_pdf::book::Bytes;
    use stepanova_pdf::pack::document;
    use stepanova_pdf::pack::letter;
    use stepanova_pdf::pack::page;
    use stepanova_pdf::pack::pages;
    use stepanova_ui::ink::Ink;
    use stepanova_ui::ink::Mark;
    use stepanova_ui::ink::Width;
    use stepanova_ui::keyboard::Key as Press;
    use stepanova_ui::list::Scroll;
    use stepanova_ui::paint::Strip;
    use stepanova_ui::pixels::BLACK;
    use stepanova_ui::pixels::Pixels;
    use stepanova_ui::pixels::WHITE;
    use stepanova_ui::snap;
    use stepanova_ui::token::GROUND;
    use stepanova_ui::viewport::Viewport;
    use tiny_skia::Color as Shade;
    use tiny_skia::Pixmap;

    use crate::canvas::buffer::test::taken;
    use crate::canvas::panels::Paging;
    use crate::canvas::panels::Param;
    use crate::canvas::preview;
    use crate::canvas::reading::Reading;
    use crate::canvas::selection::Kind;
    use crate::canvas::session::test::answered;
    use crate::canvas::session::test::pending;
    use crate::ports::Input;
    use crate::reader::worker::Done;
    use crate::reader::worker::Job;
    use crate::store::docs::Loaded;
    use crate::store::docs::Task;
    use crate::store::docs::Written;
    use crate::store::docs::test::Stocked;
    use crate::sync::Command;

    /// The size of a Paper Pro's screen.
    const SIZE: (i32, i32) = (1620, 2160);

    /// The commands sent so far.
    pub(crate) fn commands(inputs: &Receiver<Input>) -> Vec<Cmd> {
        inputs
            .try_iter()
            .filter_map(|input| match input {
                Input::Cmd(cmd) => Some(cmd),
                Input::Pen(_) => None,
            })
            .collect()
    }

    fn ports() -> (Ports, Receiver<Input>, Receiver<Task>) {
        let (screen, cmds) = channel();
        let (store, tasks) = channel();
        (
            Ports::new(screen, store, channel().0),
            cmds,
            tasks,
        )
    }

    /// A desk with a blank note open.
    fn blank() -> Desk {
        let mut desk = Desk::new(Params::default());
        desk.blank();
        desk
    }

    /// A desk with a new session open, the server in reach.
    fn session(ports: &Ports) -> Desk {
        let mut desk = Desk::new(Params::default());
        desk.session(1620, ports);
        desk.link(true);
        desk
    }

    /// Writes a line in the session on `desk`.
    fn written(desk: &mut Desk, ports: &Ports) {
        desk.retire(
            1,
            (drawn(desk, (300, 400), (900, 420)), None),
            ports,
            SIZE,
        );
        desk.arrange();
    }

    /// Taps the prompt of the session on `desk`.
    fn prompt(desk: &mut Desk, ports: &Ports) {
        desk.panel(panels::Id::Prompt, ports, SIZE);
        desk.arrange();
    }

    /// A desk with a one-page PDF open, reading "Outer measure" in 20 pt
    /// Helvetica from (72, 92) pt, at fit width on a Paper Pro.
    fn reading() -> Desk {
        opened(page(OUTER))
    }

    const OUTER: &str = "BT /F1 20 Tf 72 700 Td (Outer measure) Tj ET";

    #[test]
    fn a_highlight_lies_under_ink_whichever_was_laid_first() {
        let mut desk = blank();
        let line = |mark| {
            let mut ink = Ink::new(mark, Viewport::default());
            [300, 900]
                .into_iter()
                .for_each(|x| {
                    ink.push(Point::new(x, 400), 4096);
                });
            ink.glyph().unwrap()
        };
        desk.sheet.ink(
            (line(Mark::ink(Width::Thick, Color::Blue)), None),
            true,
        );
        desk.sheet.ink(
            (
                line(Mark::highlight(Width::Medium, Color::Yellow)),
                None,
            ),
            true,
        );
        let mut strip = Strip::new(Area::sized(600, 400, 1, 1), Class::Page);
        desk.sheet.paint(&mut strip);
        assert_eq!(strip.pixels, [Color::Blue.rgb()]);
    }

    /// A desk with the PDF in `file` open at fit width on a Paper Pro.
    fn opened(file: Vec<u8>) -> Desk {
        let bytes = Bytes::new(file);
        let book = Book::open(bytes, Hash::of(b"outer")).unwrap();
        let media = book.media();
        let arrange = Arrange::Column;
        let doc = Doc::new(Body::Pdf(Pdf { media, arrange }));
        let meta = Meta {
            count: Some(1),
            ..Meta::new("Measure".into(), Stamp(0))
        };
        let loaded = Loaded {
            doc,
            kept: 0,
            seq: 0,
        };
        let mut desk = Desk::new(Params::default());
        let id = DocID::new([3; 16]);
        let paper = Paper::Book(Box::new(Reading::new(book)));
        desk.open(id, meta, loaded, paper, 1620, Open::First);
        desk
    }

    /// The bodies `edits` insert, batches opened up, in order.
    fn inserted(edits: Vec<Edit>) -> Vec<Body> {
        edits
            .into_iter()
            .flat_map(|edit| match edit {
                Edit::Insert { tree, .. } => vec![tree.body],
                Edit::Batch(edits) => inserted(edits),
                Edit::Remove { .. } | Edit::Set { .. } => Vec::new(),
            })
            .collect()
    }

    /// The panel row at height `points` down the first page.
    fn row(desk: &Desk, points: f64) -> i32 {
        let y = Sp((points * 65_536.0) as i64);
        desk.sheet
            .note
            .view()
            .px(geom::Point::new(Sp(0), y))
            .y
    }

    fn highlighter(desk: &Desk, from: Point, to: Point) -> Stroke {
        let mut ink = Ink::new(
            Mark::highlight(Width::Medium, Color::Grey),
            desk.sheet.note.view(),
        );
        ink.push(from, 100);
        ink.push(to, 100);
        ink.glyph().unwrap()
    }

    /// The panel row [`reading`]'s line lies on.
    const LINE: i32 = 86 * 1635 / 612;

    /// Highlights what lies along row `y` of the page on `desk`.
    fn marked(desk: &mut Desk, y: i32, ports: &Ports) {
        let stroke = highlighter(desk, Point::new(206, y), Point::new(384, y));
        desk.retire(1, (stroke, None), ports, SIZE);
    }

    #[test]
    fn paging_follows_the_page_in_focus_on_short_pages() {
        let mut desk = opened(document(6, (960, 540), "", &[]));
        assert_eq!(
            desk.sheet.paging(),
            Some((1, 6)),
            "slides fit two to a screen"
        );
        assert!(
            desk.sheet
                .turn(Paging::Next, SIZE)
                .is_some()
        );
        assert_eq!(desk.sheet.paging(), Some((2, 6)));
        assert!(
            desk.sheet
                .turn(Paging::Previous, SIZE)
                .is_some()
        );
        assert_eq!(desk.sheet.paging(), Some((1, 6)));
        let down = desk
            .sheet
            .note
            .view()
            .top(Sp(700 * 65_536), 40);
        desk.sheet.note.look(down);
        assert_eq!(desk.sheet.paging(), Some((2, 6)));
        assert!(
            desk.sheet
                .turn(Paging::Previous, SIZE)
                .is_some()
        );
        assert_eq!(
            desk.sheet.paging(),
            Some((1, 6)),
            "the page before, wherever the one in focus is"
        );
    }

    /// The page `job` asks for, rendered.
    fn done(job: &Job) -> Done {
        let book = job.source.open().unwrap();
        job.done(&book.press()).unwrap()
    }

    #[test]
    fn a_turn_keeps_the_pages_already_rendered() {
        let (jobs, queue) = channel();
        let ports = Ports::new(channel().0, channel().0, jobs);
        let mut desk = opened(letter(4));
        let frame = Area::sized(0, 0, SIZE.0, SIZE.1);
        let serve = |desk: &mut Desk| -> Vec<usize> {
            desk.sheet.prepare(frame, &ports);
            let asked: Vec<Job> = queue.try_iter().collect();
            asked.iter().for_each(|job| {
                desk.sheet.accept(done(job));
            });
            asked
                .iter()
                .map(|job| job.page)
                .collect()
        };
        assert!(
            serve(&mut desk).contains(&1),
            "the next page is prefetched"
        );
        assert!(
            desk.sheet
                .turn(Paging::Next, SIZE)
                .is_some()
        );
        let again = serve(&mut desk);
        assert!(
            !again.contains(&1),
            "page 1 is not rendered again: {again:?}"
        );
        assert_eq!(desk.sheet.paging(), Some((2, 4)));
    }

    #[test]
    fn a_page_arriving_under_a_card_repaints_as_interface() {
        let (jobs, queue) = channel();
        let ports = Ports::new(channel().0, channel().0, jobs);
        let mut desk = opened(letter(2));
        let frame = Area::sized(0, 0, 1620, 2160);
        desk.sheet.prepare(frame, &ports);
        let jobs: Vec<Job> = queue.try_iter().collect();
        let class = |desk: &mut Desk, job| {
            desk.sheet
                .accept(done(job))
                .map(|(_, c)| c)
        };
        assert_eq!(class(&mut desk, &jobs[0]), Some(Class::Page));
        desk.sheet.card = Some(Card::Outline(Scroll::default()));
        assert_eq!(
            class(&mut desk, &jobs[1]),
            Some(Class::Ui),
            "no flash"
        );
    }

    #[test]
    fn a_region_whose_ink_is_all_deleted_shows_no_more() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = blank();
        desk.retire(
            1,
            (drawn(&desk, (300, 400), (900, 420)), None),
            &ports,
            SIZE,
        );
        desk.sheet.save(&ports);
        let doc = desk
            .sheet
            .entry
            .doc
            .expect("a document once written");
        let view = desk.sheet.note.view();
        let corner = |x, y| view.sp(Point::new(x, y));
        let rect = geom::Rect {
            min: corner(250, 350),
            max: corner(950, 470),
        };
        let link = Link {
            path: Path {
                sel: Selector::Shape(geom::Shape::Rect(rect)),
                chain: Vec::new(),
                doc,
            },
            owner: GlyphID::ROOT,
            frame: rect,
            when: Stamp(0),
        };
        desk.sheet.arrive(vec![Arrival {
            title: "Elsewhere".into(),
            from: DocID::new([4; 16]),
            root: Root::Canvas,
            link,
        }]);
        assert_eq!(desk.sheet.live().count(), 1, "marked");
        let all: Vec<GlyphID> = desk
            .sheet
            .note
            .doc()
            .kids(GlyphID::ROOT)
            .to_vec();
        desk.sheet.note.remove(&all);
        assert_eq!(desk.sheet.live().count(), 0, "its ink deleted");
    }

    #[test]
    fn a_region_of_a_page_is_marked_where_the_page_sits() {
        let mut desk = opened(letter(2));
        let at = |x: i64, y: i64| geom::Point::new(Sp(x), Sp(y));
        let rect = geom::Rect {
            min: at(0, 0),
            max: at(65_536, 65_536),
        };
        let link = Link {
            path: Path {
                sel: Selector::Shape(geom::Shape::Rect(rect)),
                chain: vec![GlyphID::page(1)],
                doc: DocID::new([3; 16]),
            },
            owner: GlyphID::ROOT,
            frame: rect,
            when: Stamp(0),
        };
        desk.sheet.arrive(vec![Arrival {
            title: "Notes".into(),
            from: DocID::new([4; 16]),
            root: Root::Canvas,
            link,
        }]);
        let layout = desk
            .sheet
            .paper
            .book()
            .unwrap()
            .layout()
            .clone();
        assert_eq!(desk.sheet.regions.len(), 1);
        let (_, rect) = desk
            .sheet
            .live()
            .next()
            .expect("a region");
        assert_eq!(rect.min, layout.corner(1), "on page 2");
    }

    #[test]
    fn a_copy_pastes_on_the_page_of_a_book_it_is_put_on() {
        let mut desk = opened(letter(2));
        desk.buffer
            .take(taken(0, false), &HashMap::new());
        desk.kit.held = Tool::Paste;
        let place = desk
            .sheet
            .paper
            .book()
            .unwrap()
            .layout()
            .corner(1);
        desk.sheet.note.look(
            desk.sheet
                .note
                .view()
                .top(place.y, 40),
        );
        desk.place(aimed(&desk, 400, 600), SIZE);
        desk.put(SIZE);
        let doc = desk.sheet.note.doc();
        let kids = doc.kids(GlyphID::page(1));
        assert_eq!(kids.len(), 1, "on the second page");
        assert!(
            matches!(doc.body(kids[0]), Some(Body::Portal(_))),
            "a copy"
        );
    }

    #[test]
    fn a_highlight_over_a_pasted_piece_marks_it_not_the_text_under_it() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = reading();
        let row = row(&desk, 92.0);
        let (from, to) = (Point::new(206, row), Point::new(325, row));
        let laid = |desk: &mut Desk| {
            desk.retire(
                1,
                (highlighter(desk, from, to), None),
                &ports,
                SIZE,
            );
            inserted(desk.sheet.note.drain())
        };
        let text = laid(&mut desk);
        assert!(
            matches!(text[..], [Body::Highlight(_)]),
            "{text:?}"
        );
        let corner = desk
            .sheet
            .note
            .view()
            .sp(Point::new(190, row - 60));
        let entry = taken(0, false);
        let place = Place::new(2_000, 1, corner).unwrap();
        desk.sheet
            .note
            .paste(&entry, place);
        desk.sheet.note.drain();
        assert!(desk.sheet.note.pasted(from) && desk.sheet.note.pasted(to));
        let piece = laid(&mut desk);
        assert!(
            matches!(piece[..], [Body::Stroke(_)]),
            "{piece:?}"
        );
    }

    /// Ports to a real store, and the fresh directory it is in.
    fn stocked() -> (Stocked, Ports) {
        let (dir, tasks) = Stocked::new();
        (dir, Ports::new(channel().0, tasks, channel().0))
    }

    /// As [`filed`], its text highlighted.
    fn shelved(ports: &Ports) -> Desk {
        let mut desk = filed(ports);
        marked(&mut desk, LINE, ports);
        desk
    }

    /// As [`reading`], the PDF in the store behind `ports`.
    fn filed(ports: &Ports) -> Desk {
        let file = page(OUTER);
        let media = ports.put(file.clone()).unwrap();
        let book = Book::open(Bytes::new(file), media).unwrap();
        let arrange = Arrange::Column;
        let doc = Doc::new(Body::Pdf(Pdf { media, arrange }));
        let meta = Meta {
            count: Some(1),
            root: Root::Pdf,
            ..Meta::new("Measure".into(), Stamp(0))
        };
        let id = DocID::new([3; 16]);
        ports.create(id, meta.clone(), &doc);
        let loaded = ports.load(id).unwrap();
        let mut desk = Desk::new(Params::default());
        let paper = Paper::Book(Box::new(Reading::new(book)));
        desk.open(id, meta, loaded, paper, 1620, Open::First);
        desk
    }

    /// Taps `at` with the lasso, and says what is chosen then.
    fn tapped(
        desk: &mut Desk,
        at: (i32, i32),
        ports: &Ports,
    ) -> Option<(Kind, usize)> {
        desk.kit.held = Tool::Lasso;
        let near = (at.0 + 3, at.1 + 2);
        desk.retire(9, (drawn(desk, at, near), None), ports, SIZE);
        let chosen = desk.sheet.chosen.as_ref()?;
        Some((chosen.whole?.kind, chosen.glyphs.len()))
    }

    /// Links to what is chosen, and touches `at` with the paste tool. The
    /// portal it left.
    fn linked(desk: &mut Desk, at: (i32, i32), ports: &Ports) -> GlyphID {
        assert!(
            desk.act(Act::Link, ports)
                .is_some()
        );
        pasted(desk, at, ports)
    }

    /// Where on the note pixel (`x`, `y`) is.
    fn aimed(desk: &Desk, x: i32, y: i32) -> geom::Point {
        desk.seen().sp(Point::new(x, y))
    }

    /// Touches `at` with the paste tool. The portal it left.
    fn pasted(desk: &mut Desk, at: (i32, i32), ports: &Ports) -> GlyphID {
        desk.kit.held = Tool::Paste;
        let next = GlyphID(desk.sheet.note.doc().next());
        desk.place(aimed(desk, at.0, at.1), SIZE);
        desk.put(SIZE);
        let doc = desk.sheet.note.doc();
        let left = matches!(doc.body(next), Some(Body::Portal(_)));
        assert!(left, "something is pasted");
        desk.sheet.save(ports);
        next
    }

    /// The portal `id` of the note on `desk`.
    fn portal(desk: &Desk, id: GlyphID) -> &Portal {
        let doc = desk.sheet.note.doc();
        doc.body(id)
            .and_then(Body::portal)
            .expect("a portal")
    }

    #[test]
    fn a_tap_picks_what_is_under_it_and_taps_again_climb() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = blank();
        [(400, 420), (450, 470), (1500, 1520)]
            .into_iter()
            .for_each(|(from, to)| {
                let line = drawn(&desk, (300, from), (900, to));
                desk.retire(1, (line, None), &ports, SIZE);
            });
        let on = (600, 410);
        let climbed: Vec<_> = (0..4)
            .map(|_| tapped(&mut desk, on, &ports))
            .collect();
        let whole = [
            Some((Kind::Stroke, 1)),
            Some((Kind::Drawing, 2)),
            Some((Kind::Document, 3)),
            Some((Kind::Stroke, 1)),
        ];
        assert_eq!(climbed, whole, "and from the largest, the first");
        let paper = (600, 1000);
        assert_eq!(tapped(&mut desk, paper, &ports), None, "let go");
        let note = Some((Kind::Document, 3));
        assert_eq!(tapped(&mut desk, paper, &ports), note);
        assert_eq!(tapped(&mut blank(), paper, &ports), None, "empty");
    }

    #[test]
    fn the_preview_of_a_book_shows_what_is_pasted_on_its_page() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = opened(letter(1));
        let shot = |desk: &Desk| {
            let picture = desk
                .sheet
                .paper
                .cover(&desk.sheet.note, SIZE.0)
                .unwrap();
            picture.pixmap().data().to_vec()
        };
        let before = shot(&desk);
        desk.buffer
            .take(taken(0, false), &HashMap::new());
        pasted(&mut desk, (900, 600), &ports);
        assert!(before != shot(&desk));
    }

    #[test]
    fn a_page_with_nothing_on_it_is_there_to_link() {
        let (_dir, ports) = stocked();
        let mut desk = filed(&ports);
        let on = (300, 1500);
        let picked = tapped(&mut desk, on, &ports);
        assert_eq!(picked, Some((Kind::Page, 0)));
        let id = linked(&mut desk, (400, 800), &ports);
        let path = &portal(&desk, id).origin.path;
        assert_eq!(path.chain, [GlyphID::page(0)]);
    }

    #[test]
    fn a_highlight_a_page_and_a_book_are_linked_whole() {
        let (_dir, ports) = stocked();
        let mut desk = shelved(&ports);
        let on = (300, LINE);
        let quotes = [Kind::Highlight, Kind::Page, Kind::Document];
        let made: Vec<GlyphID> = quotes
            .into_iter()
            .enumerate()
            .map(|(n, kind)| {
                desk.sheet.chosen = None;
                let climbed = (0..=n)
                    .filter_map(|_| tapped(&mut desk, on, &ports))
                    .last();
                assert_eq!(climbed.map(|(kind, _)| kind), Some(kind));
                linked(&mut desk, (400, 800 + 300 * n as i32), &ports)
            })
            .collect();
        let doc = desk.sheet.note.doc();
        made.iter().for_each(|id| {
            let portal = portal(&desk, *id);
            assert_eq!(portal.form, Form::Passage);
            assert_eq!(portal.origin.path.sel, Selector::Whole);
            assert!(portal.linked);
        });
        let chain = |n: usize| {
            let path = &portal(&desk, made[n]).origin.path;
            path.chain.clone()
        };
        assert_eq!(chain(0)[0], GlyphID::page(0));
        assert_eq!(chain(0).len(), 2, "the highlight on its page");
        assert_eq!(chain(1), [GlyphID::page(0)]);
        assert_eq!(chain(2), [], "the book");
        let snap = doc.kids(made[0])[0];
        let words = doc
            .kids(snap)
            .iter()
            .find_map(|kid| match doc.body(*kid) {
                Some(Body::Highlight(mark)) => Some(&mark.span.quote.exact),
                _ => None,
            });
        assert_eq!(words.map(String::as_str), Some("Outer me"));
        let live: Vec<GlyphID> = desk
            .sheet
            .live()
            .map(|(region, _)| region.key.leaf)
            .collect();
        assert_eq!(live.len(), 3, "each source leads on to its link");
        let quoted = chain(0)[1];
        desk.sheet.note.remove(&[quoted]);
        assert_eq!(
            desk.sheet.live().count(),
            2,
            "the highlight is gone"
        );
        let tabs = desk.tabs(SIZE);
        assert_eq!(tabs.len(), 5);
        let apart = tabs
            .iter()
            .enumerate()
            .all(|(n, tab)| {
                tabs[n + 1..]
                    .iter()
                    .all(|other| !other.area.meets(tab.area))
            });
        assert!(apart, "no tab is over another");
    }

    #[test]
    fn links_link_to_links_and_copies_stay_as_deep_as_they_are() {
        let (_dir, ports) = stocked();
        let mut desk = blank();
        let line = drawn(&desk, (300, 400), (900, 420));
        desk.retire(1, (line, None), &ports, SIZE);
        assert!(tapped(&mut desk, (600, 410), &ports).is_some());
        let first = linked(&mut desk, (300, 600), &ports);
        let last = (1..4).fold(first, |on, n| {
            let area = desk
                .sheet
                .note
                .area(desk.sheet.note.spot(on).unwrap());
            let (x, y, ..) = area.bounds().unwrap();
            let picked = tapped(&mut desk, (x + 60, y + 14), &ports);
            assert_eq!(picked, Some((Kind::Pasted, 1)), "link {n}");
            linked(&mut desk, (300, 600 + 200 * n), &ports)
        });
        let path = |id| {
            portal(&desk, id)
                .origin
                .path
                .clone()
        };
        assert_eq!(path(first).chain.len(), 1, "to the stroke");
        let doc = desk.sheet.note.doc();
        assert_eq!(doc.height(last), doc.height(first) + 3 * 2);
        assert_eq!(
            desk.sheet.note.links().len(),
            4,
            "not those inside"
        );
        assert_eq!(desk.sheet.live().count(), 4, "each leads on");
        desk.kit.held = Tool::Lasso;
        let area = desk
            .sheet
            .note
            .area(desk.sheet.note.spot(last).unwrap());
        let (x, y, ..) = area.bounds().unwrap();
        tapped(&mut desk, (x + 60, y + 14), &ports);
        desk.act(Act::Copy, &ports);
        let copy = pasted(&mut desk, (300, 1700), &ports);
        let doc = desk.sheet.note.doc();
        assert_eq!(doc.height(copy), doc.height(last), "no deeper");
        let origin = |id| {
            portal(&desk, id)
                .origin
                .path
                .clone()
        };
        assert_eq!(origin(copy), origin(last), "to the same source");
    }

    #[test]
    fn an_answer_is_taken_by_the_part_the_highlight_and_whole() {
        let (_dir, ports) = stocked();
        let words = "Solve et coagula, over and over again. ".repeat(12);
        let doc = answered(&pending(), &words);
        let meta = Meta {
            root: Root::Session,
            ..Meta::new("Alchemy".into(), Stamp(0))
        };
        let id = DocID::new([5; 16]);
        ports.create(id, meta.clone(), &doc);
        let loaded = ports.load(id).unwrap();
        let mut desk = Desk::new(Params::default());
        let paper = Paper::of(&loaded.doc, Size::Medium, &ports).unwrap();
        desk.open(id, meta, loaded, paper, 1620, Open::First);
        desk.arrange();
        let turn = desk
            .sheet
            .note
            .doc()
            .kids(GlyphID::ROOT)[1];
        let turns = desk.sheet.entry.meta.count;
        assert_eq!(turns, Some(2), "a question and its answer");
        let sheet = desk.sheet.extent(turn).unwrap();
        let area = desk.sheet.note.area(sheet);
        let (x, y, ..) = area.bounds().unwrap();
        let (left, line) = (x + 200, y + 110);
        desk.kit.held = Tool::Rect;
        let (from, to) = ((left, y + 10), (left + 700, y + 160));
        desk.retire(1, (drawn(&desk, from, to), None), &ports, SIZE);
        let chosen = desk
            .sheet
            .chosen
            .clone()
            .expect("the answer");
        assert_eq!((chosen.owner, chosen.whole), (turn, None));
        desk.act(Act::Link, &ports);
        let entry = desk
            .buffer
            .chosen()
            .unwrap()
            .1
            .tree
            .clone();
        let png = entry.files()[0];
        let map = ports.media(png).unwrap();
        let image = Pixmap::decode_png(map.as_ref()).unwrap();
        let dark = image
            .pixels()
            .iter()
            .filter(|p| p.red() < 100)
            .count();
        assert!(dark > 500, "{dark} pixels of its text");
        desk.kit.held = Tool::Highlighter;
        let across =
            [(left, line), (left + 300, line)].map(|(x, y)| Point::new(x, y));
        let stroke = highlighter(&desk, across[0], across[1]);
        desk.retire(2, (stroke, None), &ports, SIZE);
        desk.arrange();
        let on = (left + 100, line);
        let climbed: Vec<_> = (0..3)
            .filter_map(|_| tapped(&mut desk, on, &ports))
            .map(|(kind, _)| kind)
            .collect();
        let whole = [Kind::Highlight, Kind::Page, Kind::Document];
        assert_eq!(climbed, whole);
        tapped(&mut desk, on, &ports);
        desk.act(Act::Link, &ports);
        let entry = desk
            .buffer
            .chosen()
            .unwrap()
            .1
            .tree
            .clone();
        let quoted = entry.kids[0]
            .kids
            .iter()
            .find_map(|kid| match &kid.body {
                Body::Highlight(mark) => Some(&mark.span.quote.exact),
                _ => None,
            })
            .expect("its words");
        assert!(words.contains(quoted.as_str()), "{quoted}");
    }

    #[test]
    fn a_link_is_unlinked_and_linked_again_where_it_is() {
        let (_dir, ports) = stocked();
        let mut desk = blank();
        let line = drawn(&desk, (300, 400), (900, 420));
        desk.retire(1, (line, None), &ports, SIZE);
        tapped(&mut desk, (600, 410), &ports);
        let link = linked(&mut desk, (300, 600), &ports);
        tapped(&mut desk, (360, 614), &ports);
        let turn = |desk: &Desk| {
            let chosen = desk.sheet.chosen.as_ref().unwrap();
            desk.sheet.offer(chosen).turn
        };
        assert_eq!(turn(&desk), Some(Act::Unlink));
        desk.act(Act::Unlink, &ports);
        desk.sheet.save(&ports);
        assert!(!portal(&desk, link).linked);
        assert_eq!(desk.tabs(SIZE).len(), 0, "it leads nowhere");
        assert_eq!(turn(&desk), Some(Act::Relink), "still chosen");
        desk.act(Act::Relink, &ports);
        desk.sheet.save(&ports);
        assert!(portal(&desk, link).linked);
        assert_eq!(desk.tabs(SIZE).len(), 2, "there and back");
    }

    #[test]
    fn a_paste_near_an_edge_stays_on_the_screen() {
        let (_dir, ports) = stocked();
        let mut desk = blank();
        let line = drawn(&desk, (300, 400), (900, 420));
        desk.retire(1, (line, None), &ports, SIZE);
        tapped(&mut desk, (600, 410), &ports);
        let link = linked(&mut desk, (1500, 2140), &ports);
        let note = &desk.sheet.note;
        let area = note.area(note.spot(link).unwrap());
        let screen = Area::sized(0, 0, SIZE.0 + 1, SIZE.1 + 1);
        assert_eq!(area.clip(screen), area);
        let (x0, _, x1, _) = area.bounds().unwrap();
        assert!(x1 - x0 > 600, "at its own size");
    }

    #[test]
    fn a_paste_lands_where_its_outline_was_when_the_pen_lifted() {
        let mut desk = blank();
        desk.kit.held = Tool::Paste;
        let count = |desk: &Desk| {
            desk.sheet
                .note
                .doc()
                .kids(GlyphID::ROOT)
                .len()
        };
        let entry = taken(0, false);
        desk.buffer
            .take(entry.clone(), &HashMap::new());
        let shown = [(300, 400), (500, 700), (600, 900)].map(|(x, y)| {
            let at = aimed(&desk, x, y);
            let area = desk.place(at, SIZE).unwrap();
            let (left, top, _, _) = area.bounds().unwrap();
            assert_eq!((left, top), (x, y), "with the pen");
            area
        });
        assert_eq!(count(&desk), 0, "not before it lifts");
        let (swept, _) = desk.put(SIZE).unwrap();
        assert!(
            shown
                .iter()
                .all(|area| area.clip(swept) == *area),
            "no trace is left of the outline"
        );
        assert_eq!(count(&desk), 1);
        let id = desk
            .sheet
            .note
            .doc()
            .kids(GlyphID::ROOT)[0];
        let spot = desk.sheet.note.spot(id).unwrap();
        assert_eq!(desk.sheet.note.area(spot), shown[2]);
        assert_eq!(desk.kit.held, desk.kit.before, "once");
        assert!(desk.put(SIZE).is_none(), "and no more");
        desk.kit.held = Tool::Paste;
        desk.kit.sizes = true;
        desk.place(aimed(&desk, 300, 1200), SIZE);
        let at = aimed(&desk, 900, 1300);
        let sized = desk.place(at, SIZE).unwrap();
        let drawn = Area::new(300, 1200, 900, 1300);
        let (w, h) = (sized.size(), drawn.size());
        assert!(
            (w.0 - h.0).abs() < 3 || (w.1 - h.1).abs() < 3,
            "{w:?}"
        );
        assert_eq!(sized.clip(drawn.grow(2)), sized, "in the box");
    }

    #[test]
    fn a_paste_far_right_on_a_note_lands_where_it_was_tapped() {
        let (_dir, ports) = stocked();
        let mut desk = blank();
        let view = desk
            .sheet
            .note
            .view()
            .shift(2000, 0);
        desk.sheet.look(view);
        desk.buffer
            .take(taken(0, false), &HashMap::new());
        let id = pasted(&mut desk, (800, 600), &ports);
        let note = &desk.sheet.note;
        let area = note.area(note.spot(id).unwrap());
        assert!(
            area.meets(Area::sized(700, 500, 200, 200)),
            "{area:?}"
        );
    }

    #[test]
    fn a_version_of_a_note_that_is_gone_can_be_copied_and_linked() {
        let (_dir, ports) = stocked();
        let mut desk = blank();
        let ink = drawn(&desk, (300, 400), (900, 420));
        desk.retire(1, (ink, None), &ports, SIZE);
        tapped(&mut desk, (600, 410), &ports);
        desk.act(Act::Link, &ports);
        let origin = desk.buffer.entries()[0]
            .portal()
            .unwrap()
            .origin
            .clone();
        let version = ports
            .version(origin.version.head)
            .unwrap();
        let mut desk = Desk::new(Params::default());
        desk.ghost(&origin, version, (Paper::default(), 1620));
        [Act::Copy, Act::Link]
            .into_iter()
            .for_each(|act| {
                tapped(&mut desk, (600, 410), &ports);
                desk.act(act, &ports);
            });
        let taken: Vec<DocID> = desk
            .buffer
            .entries()
            .iter()
            .filter_map(|entry| Some(entry.portal()?.origin.path.doc))
            .collect();
        assert_eq!(taken, [origin.path.doc; 2]);
    }

    #[test]
    fn a_version_of_a_book_that_is_gone_is_of_a_book() {
        let (_dir, ports) = stocked();
        let mut desk = filed(&ports);
        let version = desk.sheet.note.doc().clone();
        let paper = mem::take(&mut desk.sheet.paper);
        let Body::Portal(portal) = taken(0, true).body else {
            panic!("a link");
        };
        desk.ghost(&portal.origin, version, (paper, 1620));
        assert_eq!(desk.sheet.entry.meta.root, Root::Pdf);
    }

    #[test]
    fn a_question_keeps_its_links_once_it_is_sent() {
        let (_dir, ports) = stocked();
        let mut desk = session(&ports);
        written(&mut desk, &ports);
        desk.buffer
            .take(taken(0, true), &HashMap::new());
        pasted(&mut desk, (300, 600), &ports);
        let links = |desk: &Desk| desk.sheet.entry.meta.links.len();
        assert_eq!(links(&desk), 1);
        prompt(&mut desk, &ports);
        desk.sheet.save(&ports);
        let last = session::last(desk.sheet.note.doc());
        let sent = matches!(last, Some((_, Turn::Ask(Stage::Pending { .. }))));
        assert!(sent);
        assert_eq!(links(&desk), 1);
    }

    #[test]
    fn a_paste_fits_the_box_drawn_keeping_its_proportions() {
        let at = |x: i64, y: i64| geom::Point::new(Sp(x), Sp(y));
        let frame = geom::Rect {
            min: at(0, 0),
            max: at(100, 50),
        };
        let place = fitted(frame, (at(60, 60), at(10, 10))).unwrap();
        assert_eq!(place.scale(), (1, 2), "the narrower fit");
        assert_eq!(
            place.apply(at(0, 0)),
            at(10, 10),
            "from the box's corner"
        );
    }

    #[test]
    fn the_outline_stays_open_for_taps_on_its_card() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = reading();
        desk.sheet.card = Some(Card::Outline(Scroll::default()));
        desk.tap(Id::Outline(outline::Id::Card), &ports, SIZE);
        let open =
            |desk: &Desk| matches!(desk.sheet.card, Some(Card::Outline(_)));
        assert!(open(&desk), "a tap on the card keeps it");
        desk.tap(Id::Outline(outline::Id::Outside), &ports, SIZE);
        assert!(!open(&desk), "a tap outside closes it");
    }

    #[test]
    fn next_on_the_last_page_never_goes_back() {
        let mut desk = reading();
        let view = desk.sheet.note.view();
        desk.sheet
            .note
            .look(view.top(Sp(300 * 65_536), 40));
        let mut turned = |to| desk.sheet.turn(to, SIZE).is_some();
        assert!(!turned(Paging::Next) && !turned(Paging::Last));
        assert!(turned(Paging::First));
        assert!(!turned(Paging::Next));
    }

    #[test]
    fn a_highlighter_across_two_pages_highlights_both() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = opened(pages(&[
            "BT /F1 20 Tf 72 40 Td (bottom of one) Tj ET",
            "BT /F1 20 Tf 72 740 Td (top of two) Tj ET",
        ]));
        let bottom = row(&desk, 792.0 - 45.0);
        let gap = 18.0 * 65_536.0;
        let next = desk
            .sheet
            .note
            .view()
            .px(geom::Point::new(
                Sp(0),
                Sp((792.0 * 65_536.0 + gap + 47.0 * 65_536.0) as i64),
            ))
            .y;
        let stroke = highlighter(
            &desk,
            Point::new(300, bottom),
            Point::new(300, next),
        );
        desk.retire(1, (stroke, None), &ports, SIZE);
        let pages: Vec<u32> = inserted(desk.sheet.note.drain())
            .into_iter()
            .filter_map(|body| match body {
                Body::Highlight(mark) => Some(mark.span.quads[0].0),
                _ => None,
            })
            .collect();
        assert_eq!(
            pages,
            [0, 1],
            "a highlight on each page it crosses"
        );
    }

    #[test]
    fn a_highlighter_on_or_just_under_a_line_highlights_it_alone() {
        let (ports, _cmds, _tasks) = ports();
        let two = "BT /F1 10 Tf 72 700 Td (first line of text) Tj ET \
                   BT /F1 10 Tf 72 688 Td (second line of text) Tj ET";
        [(two, 92.0), (two, 94.5), (OUTER, 97.5)]
            .into_iter()
            .for_each(|(content, points)| {
                let mut desk = opened(page(content));
                let row = row(&desk, points);
                let (from, to) = (Point::new(206, row), Point::new(325, row));
                desk.retire(
                    1,
                    (highlighter(&desk, from, to), None),
                    &ports,
                    SIZE,
                );
                let bodies = inserted(desk.sheet.note.drain());
                let [Body::Highlight(mark)] = &bodies[..] else {
                    panic!("at {points}: {bodies:?}");
                };
                assert_eq!(mark.span.quads.len(), 1, "at {points}");
            });
    }

    #[test]
    fn a_highlight_of_a_huge_glyph_still_loads() {
        let (ports, _cmds, _tasks) = ports();
        let content = "BT /F1 20 Tf 72 700 Td (Outer measure) Tj ET \
                       BT /F1 100000000000000 Tf 72 600 Td (X) Tj ET";
        let mut desk = opened(page(content));
        marked(&mut desk, 1500, &ports);
        let edits = desk.sheet.note.drain();
        let record = open::<Edit>(&seal(&edits[0]));
        let tree = open::<Tree>(&seal(&desk.sheet.note.doc().tree()));
        assert!(
            record.is_ok(),
            "the record replays: {:?}",
            record.err()
        );
        assert!(
            tree.is_ok(),
            "the checkpoint opens: {:?}",
            tree.err()
        );
    }

    #[test]
    fn a_pages_picture_shows_the_text_highlighted_on_it() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = reading();
        marked(&mut desk, LINE, &ports);
        let point = |v: i64| Sp(v * 65_536);
        let region = geom::Rect {
            min: geom::Point::new(point(50), point(60)),
            max: geom::Point::new(point(350), point(120)),
        };
        let mut picture = Pixmap::new(600, 120).unwrap();
        picture.fill(Shade::WHITE);
        let doc = desk.sheet.note.doc();
        preview::highlight(&mut picture, doc, GlyphID::page(0), region);
        let [tint, ..] = Color::Grey.tint().to_le_bytes();
        let marked: Vec<(usize, usize)> = picture
            .pixels()
            .iter()
            .enumerate()
            .filter(|(_, p)| p.red() == tint)
            .map(|(n, _)| (n % 600, n / 600))
            .collect();
        assert!(marked.len() > 1000, "{} pixels", marked.len());
        let at = |(x, y): &(usize, usize)| {
            (40..400).contains(x) && (20..90).contains(y)
        };
        assert!(
            marked.iter().all(at),
            "over \"Outer m\", at 72, 92 pt"
        );
    }

    #[test]
    fn a_free_highlighter_stays_as_drawn_across_text() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = reading();
        let highlights = |desk: &Desk| {
            let doc = desk.sheet.note.doc();
            doc.kids(GlyphID::page(0))
                .iter()
                .filter(|id| matches!(doc.body(**id), Some(Body::Highlight(_))))
                .count()
        };
        desk.kit
            .tap(panels::Id::Tool(Tool::Highlighter));
        desk.kit
            .tap(panels::Id::Param(Param::Free(true)));
        marked(&mut desk, LINE, &ports);
        assert_eq!(
            (highlights(&desk), desk.len()),
            (0, 1),
            "a stroke"
        );
        desk.kit
            .tap(panels::Id::Param(Param::Free(false)));
        marked(&mut desk, LINE, &ports);
        assert_eq!(highlights(&desk), 1, "and of the text again");
    }

    #[test]
    fn a_highlighter_across_text_highlights_it_and_elsewhere_marks() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = reading();
        let across = highlighter(
            &desk,
            Point::new(206, LINE),
            Point::new(384, LINE),
        );
        let wet = Shape::of(&across, &desk.sheet.note.view()).bounds;
        let (repaint, _) = desk.retire(1, (across, None), &ports, SIZE);
        assert_eq!(
            repaint.join(wet),
            repaint,
            "the wet stroke is repainted"
        );
        let blank =
            highlighter(&desk, Point::new(300, 900), Point::new(450, 900));
        desk.retire(2, (blank, None), &ports, SIZE);
        let bodies = inserted(desk.sheet.note.drain());
        let [Body::Highlight(mark), Body::Stroke(_)] = bodies.as_slice() else {
            panic!("expected a highlight then a stroke, got {bodies:?}");
        };
        assert!(
            mark.span
                .quote
                .exact
                .starts_with("Outer m")
        );
        assert_eq!(mark.span.quads.len(), 1);
    }

    #[test]
    fn delete_with_nothing_chosen_on_a_page_keeps_redo() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = reading();
        marked(&mut desk, LINE, &ports);
        desk.sheet.note.undo();
        let _ = desk.sheet.note.drain();
        let at = |v: i64| Sp(v * 65_536);
        let shape = geom::Shape::Rect(geom::Rect {
            min: geom::Point::new(at(100), at(500)),
            max: geom::Point::new(at(200), at(600)),
        });
        desk.sheet.chosen = Some(Selection {
            passage: None,
            owner: GlyphID::page(0),
            glyphs: Vec::new(),
            whole: None,
            shape,
        });
        desk.act(Act::Delete, &ports);
        assert_eq!(
            desk.sheet.note.drain(),
            Vec::new(),
            "nothing journaled"
        );
        desk.sheet.note.redo();
        assert_eq!(
            desk.len(),
            1,
            "redo still brings the highlight back"
        );
    }

    #[test]
    fn the_eraser_takes_a_highlight_and_undo_brings_it_back() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = reading();
        marked(&mut desk, LINE, &ports);
        assert_eq!(desk.len(), 1, "the highlight");
        let (erased, _) = desk.erase(Point::new(375, LINE), desk.seen());
        desk.lift();
        assert!(!erased.empty(), "its band repaints");
        assert_eq!(desk.len(), 0, "the eraser takes it");
        desk.sheet.note.undo();
        assert_eq!(desk.len(), 1, "undo brings it back");
    }

    /// What `sel` takes of `kid` of some document.
    fn at(kid: GlyphID, sel: Selector) -> Path {
        Path::new((DocID::new([1; 16]), kid), sel)
    }

    fn framed(region: geom::Rect) -> Selector {
        Selector::Shape(geom::Shape::Rect(region))
    }

    #[test]
    fn a_region_brought_into_view_is_on_the_screen() {
        let mut desk = blank();
        let view = desk.sheet.note.view();
        let region = geom::Rect {
            min: view.sp(Point::new(3000, 900)),
            max: view.sp(Point::new(3200, 1000)),
        };
        desk.sheet
            .bring(&at(GlyphID::ROOT, framed(region)), SIZE);
        let view = desk.sheet.note.view();
        let (from, to) = (view.px(region.min), view.px(region.max));
        assert!(
            from.x >= 0 && to.x < 1620,
            "across the screen: {from:?} to {to:?}"
        );
        assert!(
            from.y >= 0 && to.y < 2160,
            "down the screen: {from:?} to {to:?}"
        );
        let near = view.sp(Point::new(400, 300));
        let region = geom::Rect {
            min: near,
            max: view.sp(Point::new(600, 400)),
        };
        desk.sheet
            .bring(&at(GlyphID::ROOT, framed(region)), SIZE);
        let at = desk.sheet.note.view().px(near);
        assert_eq!(
            at.x, 400,
            "a region across the screen stays put across"
        );
    }

    #[test]
    fn a_passage_of_a_pdf_brought_into_view_is_on_the_screen() {
        let text = "BT /F1 20 Tf 72 40 Td (the last line) Tj ET";
        let file = pages(&[text; 3]);
        let mut desk = opened(file.clone());
        let book = Book::open(Bytes::new(file), Hash::of(b"pdf")).unwrap();
        let said = book
            .text(2)
            .unwrap()
            .spans(2, |_, _| true);
        let line = said[0].quads[0].1;
        let bare = Span {
            quads: Vec::new(),
            ..said[0].clone()
        };
        let path = at(GlyphID::page(2), Selector::Passage(bare));
        let kept: Path = whole(&bytes(&path)).unwrap();
        desk.sheet.bring(&kept, SIZE);
        let corner = desk
            .sheet
            .corner(GlyphID::page(2))
            .unwrap();
        let at = desk
            .sheet
            .note
            .view()
            .px(line.moved(corner).min);
        assert!((0..SIZE.0).contains(&at.x), "across: {at:?}");
        assert!((0..SIZE.1).contains(&at.y), "down: {at:?}");
    }

    /// Whether widget `id` shows on the note's screen.
    fn shown(desk: &Desk, id: Id) -> bool {
        let mut scene = Scene::new();
        desk.view(&mut scene, SIZE);
        scene.find(id).is_some()
    }

    #[test]
    fn a_pdf_is_searched_and_stepped_through() {
        let text = "BT /F1 20 Tf 72 40 Td (the last line) Tj ET";
        let (ports, ..) = ports();
        let mut desk = opened(pages(&[text; 3]));
        let doc = desk.doc().unwrap();
        desk.tap(Id::Panel(panels::Id::Contents), &ports, SIZE);
        let outline = |id| Id::Outline(id);
        assert!(shown(
            &desk,
            outline(outline::Id::Key(Press::Space))
        ));
        ["last", " "]
            .iter()
            .flat_map(|part| part.chars())
            .map(|c| if c == ' ' { Press::Action } else { Press::Char(c) })
            .for_each(|key| {
                desk.tap(outline(outline::Id::Key(key)), &ports, SIZE);
            });
        let book = desk.sheet.paper.book().unwrap();
        let said = book.pages().book().says("last");
        assert_eq!(said.len(), 3, "one on each page");
        desk.sheet.hear(doc, "last", said);
        let next = Id::Finder(finder::Id::Next);
        assert!(!shown(&desk, next), "none gone to yet");
        desk.tap(outline(outline::Id::Place(2)), &ports, SIZE);
        assert_eq!(desk.sheet.paging(), Some((3, 3)));
        let inked = |desk: &Desk| {
            let mut data = vec![WHITE; 1620 * 2160];
            let screen = Area::sized(0, 0, SIZE.0, SIZE.1);
            let px = &mut Pixels::new(&mut data, 1620, screen);
            desk.sheet.show(px);
            data.iter()
                .filter(|px| **px != WHITE)
                .count()
        };
        assert!(inked(&desk) > 0, "marked");
        assert!(shown(&desk, next));
        desk.tap(next, &ports, SIZE);
        assert_eq!(desk.sheet.paging(), Some((1, 3)), "round");
        desk.tap(Id::Finder(finder::Id::End), &ports, SIZE);
        assert_eq!(inked(&desk), 0);
        assert!(!shown(&desk, next));
        assert_eq!(desk.sheet.paging(), Some((1, 3)));
    }

    #[test]
    fn a_passage_that_is_nowhere_leads_to_what_held_it() {
        let mut desk = blank();
        let ink = stroke(&desk);
        desk.sheet.note.add(ink);
        let kid = desk
            .sheet
            .note
            .doc()
            .kids(GlyphID::ROOT)[0];
        let held = desk.sheet.extent(kid).unwrap();
        let away = desk
            .sheet
            .note
            .view()
            .top(held.min.y, 9000);
        desk.sheet.look(away);
        let span = Span {
            extractor: Extractor {
                version: 1,
                engine: 9,
            },
            quote: Default::default(),
            quads: Vec::new(),
            from: 0,
            to: 4,
        };
        desk.sheet
            .bring(&at(kid, Selector::Passage(span)), SIZE);
        let at = desk.sheet.note.view().px(held.min);
        assert!((0..SIZE.1).contains(&at.y), "down: {at:?}");
    }

    #[test]
    fn a_note_reaches_the_store_with_its_first_edit() {
        let (ports, _cmds, tasks) = ports();
        let mut desk = blank();
        desk.sheet.save(&ports);
        assert!(tasks.try_recv().is_err());
        desk.retire(1, (stroke(&desk), None), &ports, SIZE);
        desk.sheet.save(&ports);
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Create { .. })
        ));
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Journal { seq: 1, .. })
        ));
        let left = desk.leave(&ports, SIZE, (Some(Open::First), false));
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Checkpoint {
                written: Written { seq: 1, .. },
                ..
            })
        ));
        assert!(left.is_some_and(|(_, _, picture)| picture.is_some()));
        desk.leave(&ports, SIZE, (Some(Open::First), false));
        assert!(tasks.try_recv().is_err());
    }

    #[test]
    fn a_session_reaches_the_store_as_one_and_grows_under_low_writing() {
        let (ports, _cmds, tasks) = ports();
        let mut desk = Desk::new(Params::default());
        desk.session(1620, &ports);
        assert_eq!(desk.arrange(), None, "nothing written yet");
        desk.retire(
            1,
            (drawn(&desk, (500, 1900), (700, 1920)), None),
            &ports,
            SIZE,
        );
        let grown = desk.arrange();
        assert!(
            grown.is_some_and(|(area, _)| !area.empty()),
            "it grew"
        );
        assert_eq!(desk.arrange(), None, "once");
        desk.sheet.save(&ports);
        let Ok(Task::Create { written, meta, .. }) = tasks.try_recv() else {
            panic!("a session created");
        };
        let Written { tree, next, .. } = written;
        assert_eq!(meta.root, Root::Session);
        let turns = desk.sheet.entry.meta.count;
        assert_eq!(turns, Some(1), "the question being written");
        assert!(matches!(tree.body, Body::Session(_)));
        assert_eq!((tree.kids.len(), next), (1, 2), "one open turn");
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Journal { seq: 1, .. })
        ));
        assert_eq!(
            desk.sheet
                .note
                .doc()
                .kids(GlyphID(1))
                .len(),
            1
        );
    }

    #[test]
    fn a_session_is_previewed_as_it_is_seen_ground_and_all() {
        let (ports, _cmds, tasks) = ports();
        let _trees = stamping(tasks);
        let mut desk = session(&ports);
        written(&mut desk, &ports);
        prompt(&mut desk, &ports);
        let left = desk.leave(&ports, SIZE, (Some(Open::First), false));
        let (_, _, picture) = left.unwrap();
        let picture = picture.expect("a preview");
        let pixmap = picture.pixmap();
        let red = |part: u32| {
            let y = pixmap.height() * part / 20;
            pixmap
                .pixel(pixmap.width() / 2, y)
                .unwrap()
                .red()
        };
        assert_eq!(red(1), 255, "the white turn across all of it");
        assert_eq!(red(16), GROUND, "the grey ground under it");
    }

    /// A stroke from `(x0, y0)` to `(x1, y1)`, as `desk` shows its note.
    fn drawn(
        desk: &Desk,
        (x0, y0): (i32, i32),
        (x1, y1): (i32, i32),
    ) -> Stroke {
        let mark = Mark::ink(Width::Medium, Color::Black);
        let mut ink = Ink::new(mark, desk.sheet.note.view());
        ink.push(Point::new(x0, y0), 100);
        ink.push(Point::new(x1, y1), 100);
        ink.glyph().unwrap()
    }

    fn stroke(desk: &Desk) -> Stroke {
        drawn(desk, (500, 500), (700, 520))
    }

    /// The points between the `corners` of a path, as a pen samples it.
    fn along(corners: &[(i32, i32)]) -> Vec<Point> {
        corners
            .windows(2)
            .flat_map(|side| {
                let ((x0, y0), (x1, y1)) = (side[0], side[1]);
                (0..=20).map(move |n| {
                    let part = |a, b| a + (b - a) * n / 20;
                    Point::new(part(x0, x1), part(y0, y1))
                })
            })
            .collect()
    }

    /// What `desk` repaints after a stroke of `mark` through `points`, held
    /// at its end until it is the shape it was meant as.
    fn held(desk: &mut Desk, mark: Mark, points: &[Point]) -> Area {
        let view = desk.sheet.note.view();
        let mut ink = Ink::new(mark, view);
        points.iter().for_each(|at| {
            ink.push(*at, 1500);
        });
        let wet = ink.glyph().unwrap();
        let least = view.sp(Point::new(120, 0)).x - view.sp(Point::new(0, 0)).x;
        let exact = snap::exact(&wet, least).expect("a shape");
        let shape = exact.stroke(None).unwrap();
        let (ports, _cmds, _tasks) = ports();
        desk.retire(1, (wet, Some(shape)), &ports, SIZE)
            .0
    }

    #[test]
    fn a_shape_takes_a_strokes_place_and_undo_gives_the_stroke_back() {
        let mut desk = blank();
        let round: Vec<Point> = (0..=90)
            .map(|n| f64::from(n) * TAU / 90.0)
            .map(|turn| (381.0 * turn.cos(), 419.0 * turn.sin()))
            .map(|(x, y)| Point::new(800 + x as i32, 1000 + y as i32))
            .collect();
        let pen = Mark::ink(Width::Medium, Color::Black);
        let area = held(&mut desk, pen, &round);
        let bounds = |desk: &Desk| {
            let mut shapes = desk.sheet.note.shapes();
            shapes
                .next()
                .map(|shape| shape.bounds)
        };
        let exact = bounds(&desk).unwrap();
        assert_eq!(
            area.join(exact),
            area,
            "all of the shape is painted"
        );
        desk.sheet.note.undo();
        let drawn = bounds(&desk).unwrap();
        assert_ne!(drawn, exact, "as it was drawn");
        assert_eq!(area.join(drawn), area);
        desk.sheet.note.undo();
        assert_eq!(bounds(&desk), None);
    }

    #[test]
    fn writing_ends_the_way_back_be_it_held_to_a_shape_or_not() {
        let line = along(&[(300, 700), (900, 703)]);
        let pen = Mark::ink(Width::Medium, Color::Black);
        let (ports, _cmds, _tasks) = ports();
        [true, false]
            .into_iter()
            .for_each(|shape| {
                let mut desk = opened(letter(1));
                desk.mark(desk.trace(SIZE.0).unwrap());
                match shape {
                    true => held(&mut desk, pen, &line),
                    false => {
                        let ink = stroke(&desk);
                        desk.retire(1, (ink, None), &ports, SIZE)
                            .0
                    },
                };
                assert_eq!(desk.len(), 1);
                assert!(!desk.returns(), "held to a shape: {shape}");
            });
    }

    #[test]
    fn a_shape_stays_on_the_page_its_stroke_began_on() {
        let mut desk = opened(letter(2));
        let view = desk.sheet.note.view();
        let layout = desk
            .sheet
            .paper
            .layout()
            .unwrap()
            .clone();
        let top = view
            .px(layout
                .offset(GlyphID::page(1))
                .unwrap())
            .y;
        let corners = [
            (300, top + 300),
            (900, top + 303),
            (903, top - 52),
            (298, top - 50),
            (300, top + 296),
        ];
        let pen = Mark::ink(Width::Medium, Color::Black);
        held(&mut desk, pen, &along(&corners));
        let kids = |n| {
            let doc = desk.sheet.note.doc();
            doc.kids(GlyphID::page(n)).len()
        };
        assert_eq!(
            (kids(0), kids(1)),
            (0, 1),
            "though it reaches above it"
        );
    }

    #[test]
    fn a_highlighter_held_at_the_end_of_text_still_highlights_it() {
        let mut desk = reading();
        desk.kit
            .tap(panels::Id::Tool(Tool::Highlighter));
        let marker = Mark::highlight(Width::Medium, Color::Yellow);
        held(
            &mut desk,
            marker,
            &along(&[(206, LINE), (384, LINE)]),
        );
        let bodies = inserted(desk.sheet.note.drain());
        assert!(
            matches!(bodies[..], [Body::Highlight(_)]),
            "{bodies:?}"
        );
    }

    /// Three lines of text close together, 12 pt apart, from (72, 92) pt.
    const LINES: &str = "BT /F1 10 Tf 72 700 Td (first line of text) Tj ET \
                         BT /F1 10 Tf 72 688 Td (second line of text) Tj ET \
                         BT /F1 10 Tf 72 676 Td (third line of text) Tj ET";

    /// What the highlights drawn on `desk` quote.
    fn quoted(desk: &mut Desk) -> Vec<String> {
        inserted(desk.sheet.note.drain())
            .into_iter()
            .filter_map(|body| match body {
                Body::Highlight(mark) => Some(mark.span.quote.exact),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_highlighter_that_sways_along_a_line_highlights_it_alone() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = opened(page(LINES));
        let mut ink = Ink::new(
            Mark::highlight(Width::Medium, Color::Yellow),
            desk.sheet.note.view(),
        );
        [103.0, 96.0, 107.0, 101.0, 104.0]
            .into_iter()
            .zip([183, 218, 254, 289, 325])
            .for_each(|(y, x)| {
                ink.push(Point::new(x, row(&desk, y)), 100);
            });
        desk.retire(1, (ink.glyph().unwrap(), None), &ports, SIZE);
        let quoted = quoted(&mut desk);
        assert_eq!(quoted.len(), 1, "{quoted:?}");
        assert!(
            "second line of text".contains(&quoted[0]),
            "{quoted:?}"
        );
    }

    #[test]
    fn a_highlighter_along_a_part_of_a_row_set_sideways_marks_that() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = opened(page(
            "BT /F1 11 Tf 0 1 -1 0 216 150 Tm \
             [(Barley, late) -2900 (Mean yield per field)] TJ ET",
        ));
        let view = desk.sheet.note.view();
        let at = |x: i64, y: i64| {
            view.px(geom::Point::new(Sp(x << 16), Sp((792 - y) << 16)))
        };
        let stroke = highlighter(&desk, at(212, 150), at(213, 205));
        desk.retire(1, (stroke, None), &ports, SIZE);
        assert_eq!(quoted(&mut desk), ["Barley, late"]);
    }

    #[test]
    fn a_held_highlight_marks_the_text_under_the_line_it_became() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = opened(page(LINES));
        desk.kit
            .tap(panels::Id::Tool(Tool::Highlighter));
        let y = row(&desk, 103.0);
        let mark = |to: i32| {
            let marker = Mark::highlight(Width::Medium, Color::Yellow);
            let mut ink = Ink::new(marker, desk.sheet.note.view());
            along(&[(183, y), (to, y)])
                .into_iter()
                .for_each(|at| {
                    ink.push(at, 100);
                });
            ink.glyph().unwrap()
        };
        let (wet, shape) = (mark(206), mark(419));
        desk.retire(1, (wet, Some(shape)), &ports, SIZE);
        let quoted = quoted(&mut desk);
        assert_eq!(
            quoted,
            ["second line of text"],
            "as far as the pen took it"
        );
    }

    #[test]
    fn a_ring_held_round_text_stays_a_ring() {
        let mut desk = opened(page(LINES));
        desk.kit
            .tap(panels::Id::Tool(Tool::Highlighter));
        let y = row(&desk, 103.0);
        let round: Vec<Point> = (0..=90)
            .map(|n| f64::from(n) * TAU / 90.0)
            .map(|turn| (130.0 * turn.cos(), 90.0 * turn.sin()))
            .map(|(dx, dy)| Point::new(380 + dx as i32, y + dy as i32))
            .collect();
        let marker = Mark::highlight(Width::Medium, Color::Yellow);
        held(&mut desk, marker, &round);
        assert_eq!(quoted(&mut desk), Vec::<String>::new());
        assert_eq!(desk.len(), 1, "a stroke");
    }

    #[test]
    fn a_past_version_of_a_session_is_drawn_as_it_was() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = session(&ports);
        let before = desk.sheet.note.doc().clone();
        desk.retire(
            1,
            (drawn(&desk, (150, 700), (1400, 700)), None),
            &ports,
            SIZE,
        );
        let black = |desk: &Desk| {
            let area = Area::sized(0, 690, 1620, 20);
            let mut strip = Strip::new(area, Class::Page);
            desk.sheet.paint(&mut strip);
            strip
                .pixels
                .iter()
                .filter(|px| **px == BLACK)
                .count()
        };
        desk.arrange();
        assert!(black(&desk) > 1000, "the working copy's line");
        let head = Hash::of(b"before the line");
        desk.recall(Some((head, before)), SIZE);
        assert_eq!(black(&desk), 0, "the version before it has none");
    }

    #[test]
    fn the_agent_offers_what_the_paper_the_link_and_the_last_turn_allow() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = Desk::new(Params::default());
        let offered = |desk: &Desk| {
            desk.agent()
                .map(|agent| (agent.cuts, agent.prompt))
        };
        desk.blank();
        assert_eq!(offered(&desk), None, "a note");
        desk.session(1620, &ports);
        assert_eq!(
            offered(&desk),
            Some((false, Prompt::Idle)),
            "offline"
        );
        desk.link(true);
        assert_eq!(
            offered(&desk),
            Some((true, Prompt::Idle)),
            "nothing written"
        );
        written(&mut desk, &ports);
        assert_eq!(
            offered(&desk),
            Some((true, Prompt::Send)),
            "written"
        );
        desk.sheet
            .note
            .close(Params::default());
        let doc = desk.sheet.note.doc();
        let (id, version) = (DocID::new([1; 16]), Hash::of(b"v"));
        let sent = session::send(doc, id, version, 3).unwrap();
        desk.sheet
            .note
            .apply(|_| Some(sent.1))
            .unwrap();
        assert_eq!(
            offered(&desk),
            Some((true, Prompt::Cancel)),
            "sent"
        );
        desk.link(false);
        assert_eq!(
            offered(&desk),
            Some((false, Prompt::Cancel)),
            "sent, out of reach, and taken back all the same"
        );
    }

    #[test]
    fn the_cutoff_is_put_down_where_it_cannot_cut() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = session(&ports);
        desk.kit
            .tap(panels::Id::Tool(Tool::Cutoff));
        desk.link(false);
        desk.nib();
        assert_eq!(desk.kit.held, Tool::Pen, "out of reach");
        desk.link(true);
        desk.kit
            .tap(panels::Id::Tool(Tool::Cutoff));
        desk.blank();
        desk.nib();
        assert_eq!(desk.kit.held, Tool::Pen, "on a note, once shown");
        desk.retire(
            1,
            (drawn(&desk, (300, 500), (900, 520)), None),
            &ports,
            SIZE,
        );
        assert_eq!(desk.len(), 1, "which takes the ink");
    }

    #[test]
    fn a_dot_cuts_nothing_and_an_empty_turn_offers_no_send() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = session(&ports);
        desk.kit
            .tap(panels::Id::Tool(Tool::Cutoff));
        desk.retire(
            1,
            (drawn(&desk, (300, 600), (301, 600)), None),
            &ports,
            SIZE,
        );
        let doc = desk.sheet.note.doc();
        assert_eq!(doc.turn(GlyphID(1)), Some(&Turn::open()), "a dot");
        desk.retire(
            2,
            (drawn(&desk, (150, 600), (1400, 610)), None),
            &ports,
            SIZE,
        );
        assert_eq!(
            desk.agent()
                .map(|agent| agent.prompt),
            Some(Prompt::Idle),
            "nothing above it"
        );
    }

    #[test]
    fn a_stamped_checkpoint_is_backed_up() {
        let (screen, _cmds) = channel();
        let (store, tasks) = channel();
        let (sync, commands) = channel();
        let ports = Ports::new(screen, store, channel().0).syncing(sync);
        let _trees = stamping(tasks);
        let doc = DocID::new([3; 16]);
        ports
            .stamp(doc, &Doc::new(Body::Canvas), 1)
            .unwrap();
        let sent: Vec<Command> = commands.try_iter().collect();
        assert_eq!(sent, [Command::Sync], "as a checkpoint is");
    }

    #[test]
    fn a_question_sent_uncut_asks_all_its_writing() {
        let (ports, _cmds, tasks) = ports();
        let trees = stamping(tasks);
        let mut desk = session(&ports);
        desk.retire(
            1,
            (drawn(&desk, (300, 400), (900, 420)), None),
            &ports,
            SIZE,
        );
        desk.retire(
            2,
            (drawn(&desk, (300, 700), (900, 720)), None),
            &ports,
            SIZE,
        );
        desk.kit
            .tap(panels::Id::Param(Param::Tier(Tier::Strongest)));
        desk.panel(panels::Id::Prompt, &ports, SIZE);
        assert_eq!(
            desk.kit.cut,
            Params::default(),
            "the next at Settings'"
        );
        let tree = trees.recv().unwrap();
        let Turn::Ask(Stage::Cut(_)) = turn(&tree) else {
            panic!("cut under the writing: {tree:?}");
        };
        assert_eq!(tree.kids[0].kids.len(), 2, "both lines asked");
        let doc = desk.sheet.note.doc();
        let Some(Turn::Ask(Stage::Pending { ticket, .. })) =
            doc.turn(GlyphID(1))
        else {
            panic!("waiting for its answer");
        };
        let asked = Asked {
            doc: desk.sheet.entry.doc.unwrap(),
            version: Digest::of(b"v"),
            turn: GlyphID(1),
            ticket: *ticket,
        };
        desk.arrange();
        let why = JobState::Failed("No model is set up.".into());
        assert!(
            desk.answered(&asked, why, &ports, SIZE)
                .is_some()
        );
        let told = &desk.heard[&asked.doc][&asked.turn];
        assert!(
            told.holds(desk.sheet.note.doc(), asked.turn),
            "told"
        );
        let Paper::Session(turns) = &desk.sheet.paper else {
            panic!("a session");
        };
        let shown = turns.failed(&desk.sheet.note.view());
        assert_eq!(shown.len(), 1, "and shown under it");
        let text = shown[0];
        desk.link(true);
        let mut scene = Scene::new();
        desk.view(&mut scene, SIZE);
        let ends = |area: Area| area.bounds().unwrap().2;
        let button = scene
            .nodes()
            .iter()
            .filter(|node| node.id == Id::Again)
            .map(|node| node.area)
            .fold(Area::default(), Area::join);
        assert_eq!(ends(button), ends(text), "in line with the text");
    }

    /// Answers every stamp and fork `tasks` asks for, with version "v":
    /// the trees they hold.
    fn stamping(tasks: Receiver<Task>) -> Receiver<Tree> {
        let (trees, kept) = channel();
        thread::spawn(move || {
            tasks.iter().for_each(|task| {
                let tree = match task {
                    Task::Stamp { reply, written, .. } => {
                        let _ = reply.send(Ok(Digest::of(b"v")));
                        written.tree
                    },
                    Task::Fork { reply, written, .. } => {
                        let _ = reply.send(Ok(()));
                        written.tree
                    },
                    _ => return,
                };
                let _ = trees.send(tree);
            });
        });
        kept
    }

    /// The first turn of `tree`, a session.
    fn turn(tree: &Tree) -> &Turn {
        match &tree.kids[0].body {
            Body::Turn(turn) => turn,
            other => panic!("a turn: {other:?}"),
        }
    }

    /// The question the session on `desk` waits on, in its first turn.
    fn waiting(desk: &Desk) -> Asked {
        let Some(Turn::Ask(Stage::Pending { ticket, .. })) = desk
            .sheet
            .note
            .doc()
            .turn(GlyphID(1))
        else {
            panic!("waiting");
        };
        Asked {
            doc: desk.sheet.entry.doc.unwrap(),
            version: Digest::of(b"v"),
            turn: GlyphID(1),
            ticket: *ticket,
        }
    }

    #[test]
    fn an_uncut_question_taken_back_or_failed_is_written_in_again() {
        let (ports, _cmds, tasks) = ports();
        let _trees = stamping(tasks);
        let written = |desk: &mut Desk, seq, y| {
            let kids = |desk: &Desk| {
                desk.sheet
                    .note
                    .doc()
                    .kids(GlyphID(1))
                    .len()
            };
            let before = kids(desk);
            desk.retire(
                seq,
                (drawn(desk, (300, y), (900, y + 20)), None),
                &ports,
                SIZE,
            );
            desk.arrange();
            kids(desk) == before + 1
        };
        let mut desk = session(&ports);
        desk.retire(
            1,
            (drawn(&desk, (300, 400), (900, 420)), None),
            &ports,
            SIZE,
        );
        desk.arrange();
        prompt(&mut desk, &ports);
        prompt(&mut desk, &ports);
        assert!(
            written(&mut desk, 2, 600),
            "taken back, written under"
        );
        prompt(&mut desk, &ports);
        let asked = waiting(&desk);
        let why = JobState::Failed("Overloaded.".into());
        desk.answered(&asked, why, &ports, SIZE);
        desk.arrange();
        let shown = match &desk.sheet.paper {
            Paper::Session(turns) => format!("{turns:?}"),
            Paper::Book(_) | Paper::Note(_) => String::new(),
        };
        assert!(shown.contains("Overloaded."), "why, under it");
        assert!(
            written(&mut desk, 3, 800),
            "failed, written under"
        );
    }

    /// The rows the sheet of `desk`'s last question, waiting or failed,
    /// shows on.
    fn rows(desk: &Desk) -> (i32, i32) {
        let Paper::Session(turns) = &desk.sheet.paper else {
            panic!("a session");
        };
        let view = desk.sheet.note.view();
        let (_, top, _, foot) = turns
            .told(&view)
            .and_then(|area| area.bounds())
            .expect("a sheet under the question");
        (top, foot)
    }

    #[test]
    fn a_question_sent_from_anywhere_shows_waiting_and_then_why_it_failed() {
        [(2040, 0), (300, 1400), (300, 0)]
            .into_iter()
            .for_each(|(y, scrolled)| {
                let (ports, _cmds, tasks) = ports();
                let _trees = stamping(tasks);
                let mut desk = session(&ports);
                let line = drawn(&desk, (300, y), (900, y + 20));
                desk.retire(1, (line, None), &ports, SIZE);
                let view = desk
                    .sheet
                    .note
                    .view()
                    .shift(0, scrolled);
                desk.sheet.look(view);
                prompt(&mut desk, &ports);
                let (top, foot) = rows(&desk);
                assert!(top > 0 && foot < SIZE.1, "waits: {top} to {foot}");
                let why = JobState::Failed("Overloaded.".into());
                let asked = waiting(&desk);
                desk.answered(&asked, why, &ports, SIZE);
                let (top, foot) = rows(&desk);
                assert!(
                    top > 0 && foot < SIZE.1,
                    "failed: {top} to {foot}"
                );
            });
    }

    #[test]
    fn an_answer_is_gone_to_from_wherever_the_person_is() {
        let answer = saying("Three.");
        [0, 300, 4000, -900]
            .into_iter()
            .for_each(|away| {
                let (ports, _cmds, tasks) = ports();
                let _trees = stamping(tasks);
                let mut desk = session(&ports);
                written(&mut desk, &ports);
                prompt(&mut desk, &ports);
                let view = desk
                    .sheet
                    .note
                    .view()
                    .shift(0, away);
                desk.sheet.look(view);
                let done = JobState::Done(answer.clone());
                let asked = waiting(&desk);
                let shown = desk.answered(&asked, done, &ports, SIZE);
                let (area, _) = shown.unwrap();
                assert_eq!(area, Area::sized(0, 0, SIZE.0, SIZE.1));
                let doc = desk.sheet.note.doc();
                let turn = doc.kids(GlyphID::ROOT)[1];
                assert!(matches!(doc.turn(turn), Some(Turn::Reply { .. })));
                let corner = desk.sheet.corner(turn).unwrap();
                let top = desk.seen().px(corner).y;
                assert_eq!(top, 0, "from {away} away");
            });
    }

    #[test]
    fn one_looking_elsewhere_is_left_there_when_a_question_fails() {
        let (ports, _cmds, tasks) = ports();
        let _trees = stamping(tasks);
        let mut desk = session(&ports);
        written(&mut desk, &ports);
        prompt(&mut desk, &ports);
        let away = desk
            .sheet
            .note
            .view()
            .shift(0, 4000);
        desk.sheet.look(away);
        let why = JobState::Failed("Overloaded.".into());
        let asked = waiting(&desk);
        desk.answered(&asked, why, &ports, SIZE);
        assert_eq!(desk.sheet.note.view(), away);
    }

    #[test]
    fn a_failure_is_not_told_again_once_sent_again_and_taken_back() {
        let (ports, _cmds, tasks) = ports();
        let _trees = stamping(tasks);
        let mut desk = session(&ports);
        written(&mut desk, &ports);
        desk.panel(panels::Id::Prompt, &ports, SIZE);
        let first = waiting(&desk);
        let why = JobState::Failed("Overloaded.".into());
        desk.answered(&first, why, &ports, SIZE);
        desk.arrange();
        prompt(&mut desk, &ports);
        assert_ne!(waiting(&desk).ticket, first.ticket, "sent again");
        prompt(&mut desk, &ports);
        let doc = desk.sheet.note.doc();
        let told = desk.heard[&first.doc]
            .get(&first.turn)
            .is_some_and(|told| told.holds(doc, first.turn));
        assert!(!told, "taken back, nothing failed");
    }

    #[test]
    fn a_failed_question_is_sent_again_from_its_sheet() {
        let (ports, _cmds, tasks) = ports();
        let _trees = stamping(tasks);
        let mut desk = session(&ports);
        written(&mut desk, &ports);
        desk.panel(panels::Id::Prompt, &ports, SIZE);
        let first = waiting(&desk);
        let why = JobState::Failed("No model is set up.".into());
        desk.answered(&first, why, &ports, SIZE);
        desk.arrange();
        let failed = |desk: &Desk| match &desk.sheet.paper {
            Paper::Session(turns) => turns
                .failed(&desk.sheet.note.view())
                .len(),
            Paper::Book(_) | Paper::Note(_) => 0,
        };
        assert_eq!(failed(&desk), 1, "one sheet says why");
        desk.tap(Id::Again, &ports, SIZE);
        desk.arrange();
        assert_ne!(waiting(&desk).ticket, first.ticket, "sent again");
        assert_eq!(failed(&desk), 0, "and waits");
    }

    #[test]
    fn a_failed_question_stays_in_sight_and_is_asked_as_it_was() {
        let (ports, _cmds, tasks) = ports();
        let _trees = stamping(tasks);
        let mut desk = session(&ports);
        desk.retire(
            1,
            (drawn(&desk, (300, 400), (900, 420)), None),
            &ports,
            SIZE,
        );
        desk.arrange();
        let strongest = Params {
            tier: Tier::Strongest,
            ..desk.asks
        };
        assert_ne!(strongest, desk.asks);
        desk.kit.cut = strongest;
        prompt(&mut desk, &ports);
        let why = JobState::Failed("Overloaded.".into());
        let asked = waiting(&desk);
        desk.answered(&asked, why, &ports, SIZE);
        desk.arrange();
        let sheet = |desk: &Desk| match &desk.sheet.paper {
            Paper::Session(turns) => {
                let failed = turns.failed(&desk.sheet.note.view());
                failed
                    .first()
                    .and_then(Area::bounds)
            },
            Paper::Book(_) | Paper::Note(_) => None,
        };
        let (_, _, _, bottom) = sheet(&desk).expect("a sheet saying why");
        assert!(bottom < 2160, "on the screen: {bottom}");
        desk.retire(
            2,
            (drawn(&desk, (300, 600), (900, 620)), None),
            &ports,
            SIZE,
        );
        desk.arrange();
        assert!(sheet(&desk).is_some(), "though written in");
        prompt(&mut desk, &ports);
        assert_eq!(desk.params(), strongest, "sent again");
        prompt(&mut desk, &ports);
        prompt(&mut desk, &ports);
        assert_eq!(
            desk.params(),
            strongest,
            "taken back, and sent again"
        );
    }

    #[test]
    fn a_fork_of_a_waiting_session_waits_on_nothing() {
        let (ports, _cmds, tasks) = ports();
        let trees = stamping(tasks);
        let mut desk = session(&ports);
        written(&mut desk, &ports);
        desk.sheet
            .note
            .close(Params::default());
        let doc = desk.sheet.note.doc();
        let (id, version) = (DocID::new([1; 16]), Digest::of(b"v"));
        let (_, sending) = session::send(doc, id, version, 3).unwrap();
        desk.sheet
            .note
            .apply(|_| Some(sending))
            .unwrap();
        desk.sheet
            .fork(&ports)
            .expect("forked");
        let tree = trees.recv().unwrap();
        assert!(
            matches!(
                turn(&tree),
                Turn::Ask(Stage::Cut(_) | Stage::Open)
            ),
            "the copy asks nothing: {tree:?}"
        );
    }

    #[test]
    fn a_question_being_written_follows_settings_until_it_has_its_own() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = session(&ports);
        let before = desk.asks;
        let harder = Params {
            effort: Effort::High,
            ..before
        };
        assert_ne!(harder, before);
        let suit = |desk: &mut Desk, asks| {
            let settings = Settings {
                asks,
                ..Settings::default()
            };
            desk.suit(&settings);
        };
        suit(&mut desk, harder);
        assert_eq!(
            desk.kit.cut, harder,
            "changed by a bubble above it"
        );
        desk.kit
            .tap(panels::Id::Param(Param::Tier(Tier::Strongest)));
        let own = desk.kit.cut;
        suit(&mut desk, before);
        assert_eq!(desk.kit.cut, own, "chosen for it");
        assert_eq!(desk.params(), before, "but not for the next");
    }

    #[test]
    fn the_version_a_question_is_sent_from_holds_the_tier_shown() {
        let (ports, _cmds, tasks) = ports();
        let trees = stamping(tasks);
        let mut desk = session(&ports);
        written(&mut desk, &ports);
        desk.kit
            .tap(panels::Id::Param(Param::Tier(Tier::Strongest)));
        desk.panel(panels::Id::Prompt, &ports, SIZE);
        let tree = trees.recv().unwrap();
        let Turn::Ask(Stage::Cut(cut)) = turn(&tree) else {
            panic!("cut, in the version: {tree:?}");
        };
        assert_eq!(
            cut.params.tier,
            Tier::Strongest,
            "as the panel shows"
        );
        let doc = desk.sheet.note.doc();
        let Some(Turn::Ask(Stage::Pending { cut, .. })) = doc.turn(GlyphID(1))
        else {
            panic!("sent");
        };
        assert_eq!(cut.params.tier, Tier::Strongest);
    }

    #[test]
    fn a_cutoff_takes_the_writing_below_it_and_sends_the_rest() {
        let (ports, _cmds, tasks) = ports();
        let trees = stamping(tasks);
        let mut desk = session(&ports);
        let line = |desk: &Desk, y| drawn(desk, (300, y), (1300, y + 10));
        desk.retire(1, (line(&desk, 900), None), &ports, SIZE);
        desk.retire(2, (line(&desk, 1500), None), &ports, SIZE);
        desk.kit
            .tap(panels::Id::Tool(Tool::Cutoff));
        desk.kit
            .tap(panels::Id::Param(Param::Tier(Tier::Strongest)));
        desk.retire(3, (line(&desk, 1200), None), &ports, SIZE);
        desk.arrange();
        assert_eq!(
            trees.recv().unwrap().kids[0]
                .kids
                .len(),
            1
        );
        let doc = desk.sheet.note.doc();
        assert_eq!(
            doc.kids(GlyphID(1)).len(),
            1,
            "the lower line went"
        );
        let Some(Turn::Ask(Stage::Pending { cut, .. })) = doc.turn(GlyphID(1))
        else {
            panic!("sent as it is cut");
        };
        assert_eq!(cut.params.tier, Tier::Strongest);
        let high = cut
            .line
            .iter()
            .all(|at| desk.sheet.note.view().px(*at).y < 1000);
        assert!(
            high,
            "under the writing left, not where it was drawn"
        );
        assert_eq!(desk.kit.held, Tool::Pen, "to write on with");
        let (top, foot) = rows(&desk);
        assert!(top > 0 && foot < SIZE.1, "the wait is in sight");
    }

    #[test]
    fn sending_or_cutting_a_question_draws_no_line() {
        let ruled = |tool: Option<Tool>| {
            let (ports, _cmds, tasks) = ports();
            let _trees = stamping(tasks);
            let mut desk = session(&ports);
            written(&mut desk, &ports);
            match tool {
                Some(tool) => {
                    desk.kit
                        .tap(panels::Id::Tool(tool));
                    let line = drawn(&desk, (150, 700), (1400, 710));
                    desk.retire(2, (line, None), &ports, SIZE);
                    desk.arrange();
                },
                None => prompt(&mut desk, &ports),
            }
            waiting(&desk);
            let area = Area::sized(120, 440, 1300, 400);
            let mut strip = Strip::new(area, Class::Page);
            desk.sheet.paint(&mut strip);
            strip
                .pixels
                .chunks(1300)
                .any(|row| row.iter().all(|px| *px == BLACK))
        };
        assert!(!ruled(None), "the play button");
        assert!(!ruled(Some(Tool::Cutoff)), "the cutoff");
    }

    #[test]
    fn leaving_journals_pending_edits_before_the_checkpoint() {
        let (ports, _cmds, tasks) = ports();
        let mut desk = blank();
        desk.retire(1, (stroke(&desk), None), &ports, SIZE);
        desk.leave(&ports, SIZE, (Some(Open::First), false));
        let sent: Vec<Task> = tasks.try_iter().collect();
        assert!(matches!(sent[0], Task::Create { .. }));
        assert!(matches!(sent[1], Task::Journal { seq: 1, .. }));
        assert!(matches!(
            sent[2],
            Task::Checkpoint {
                written: Written { seq: 1, .. },
                ..
            }
        ));
        assert_eq!(sent.len(), 3);
    }

    #[test]
    fn a_locked_note_rests_the_pen_and_refuses_ink() {
        let (ports, cmds, _tasks) = ports();
        let mut desk = blank();
        desk.sheet.entry.meta.locked = true;
        assert_eq!(desk.nib(), Nib::Rest);
        let (area, _) = desk.retire(7, (stroke(&desk), None), &ports, SIZE);
        assert!(!area.empty());
        assert_eq!(desk.len(), 0);
        assert!(matches!(commands(&cmds)[..], [Cmd::Retire(7)]));
    }
}
