//! # Desk Module
//!
//! The open note: its document, where it stands in the store, and the
//! instruments in hand, which stay when another note is opened. Strokes,
//! erasing, undo and redo, and pinches change it. Every edit goes to the
//! journal as it is made, and the note is checkpointed after a quiet minute
//! and whenever it is left. A new note reaches the store only with its first
//! edit. Nothing is written on a locked note, on a past version on view,
//! nor on the desk once its note is left, until another is put on it: the
//! pen rests, and late ink is wiped. The Versions overlay mints versions of
//! the note as it stands, shows past ones read-only in its place, and forks
//! them into new documents.

use stepanova_core::capture;
use stepanova_core::capture::Source;
use stepanova_core::digest::Print;
use stepanova_core::digest::digest;
use stepanova_core::edit::Edit;
use stepanova_core::geom;
use stepanova_core::geom::Place;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Named;
use stepanova_core::glyph::Raster;
use stepanova_core::glyph::Stroke;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash as Digest;
use stepanova_core::link;
use stepanova_core::link::Key;
use stepanova_core::link::Link;
use stepanova_core::meta::Change;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::path::Selector;
use stepanova_core::portal;
use stepanova_core::portal::Origin;
use stepanova_core::portal::Stamped;
use stepanova_core::profile::Open;
use stepanova_core::session;
use stepanova_core::session::Answer;
use stepanova_core::session::Asked;
use stepanova_core::session::Params;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_core::version;
use stepanova_core::version::Bump;
use stepanova_core::version::Mint;
use stepanova_core::wire::JobState;
use tiny_skia::Pixmap;

use std::hash::Hash;
use std::mem;
use std::time::Duration;
use std::time::Instant;

use crate::canvas::buffer::Buffer;
use crate::canvas::note::Note;
use crate::canvas::panels;
use crate::canvas::panels::Access;
use crate::canvas::panels::Agent;
use crate::canvas::panels::Kit;
use crate::canvas::panels::Paging;
use crate::canvas::panels::Prompt;
use crate::canvas::panels::Tool;
use crate::canvas::paper::Paper;
use crate::canvas::selection::Act;
use crate::canvas::selection::Selection;
use crate::canvas::session::Turns;
use crate::canvas::session::blank;
use crate::os::clock::ago;
use crate::os::clock::day;
use crate::os::clock::stamp;
use crate::os::random::fresh;
use crate::overlay::destinations;
use crate::overlay::destinations::Ask as Lead;
use crate::overlay::destinations::Destinations;
use crate::overlay::destinations::Row;
use crate::overlay::outline;
use crate::overlay::versions;
use crate::overlay::versions::Ask;
use crate::overlay::versions::Timeline;
use crate::overlay::versions::Versions;
use crate::ports::Arrival;
use crate::ports::Cmd;
use crate::ports::Loaded;
use crate::ports::Location;
use crate::ports::Minting;
use crate::ports::Outcome;
use crate::ports::Ports;
use crate::reader::worker::Done;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
use crate::ui::icon::Icon;
use crate::ui::ink;
use crate::ui::ink::Nib;
use crate::ui::ink::Shape;
use crate::ui::paint::Class;
use crate::ui::paint::Strip;
use crate::ui::scene::Picture;
use crate::ui::scene::Scene;
use crate::ui::viewport::Viewport;
use crate::ui::widget;
use crate::ui::widget::LINK;

/* CONSTANTS */

const QUIET: Duration = Duration::from_secs(60);
const TAB: (i32, i32) = (10, 23);
const DPI: f32 = 229.0 / 72.0;
const STEPS: u32 = 1024;
const BOX: i32 = 24;

/* API STRUCTURES */

/// The open note and the instruments.
pub(crate) struct Desk {
    buffer: Buffer,
    asks: Params,
    online: bool,
    sheet: Sheet,
    kit: Kit,
}

/* ENUMERATIONS */

/// The widgets of a note: its panels, and the cards over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    Versions(versions::Id),
    Outline(outline::Id),
    Panel(panels::Id),
    /// The selection menu.
    Menu(Act),
    /// The tab leading a link back to its source.
    Back(GlyphID),
    /// The tab leading a region on to the links that lead to it.
    Forward(Key),
    /// The card listing a region's destinations.
    Destinations(destinations::Id),
}

/* STRUCTURES */

/// What the desk holds of the note on it, all of it put down together when
/// the note is left: the note and its entry, the past version on view, the
/// kind of paper it is, the card over it, what is chosen on it, the links
/// that lead to it, how many of its edits a session's turns were last
/// arranged after, and whether it is open at all, or gone with no working
/// copy.
#[derive(Default)]
struct Sheet {
    arrivals: Vec<Arrival>,
    chosen: Option<Selection>,
    paper: Paper,
    regions: Vec<Region>,
    card: Option<Card>,
    past: Option<Past>,
    arranged: u64,
    entry: Entry,
    note: Note,
    open: bool,
    gone: bool,
}

/// A region of the note that links lead to: their shared key, where the
/// region lies in document space, and the links, newest first.
struct Region {
    arrivals: Vec<Arrival>,
    rect: geom::Rect,
    key: Key,
}

/// What a capture is taken over: the shape in the space of what it was
/// chosen from, and what lies under it, if anything: a page's raster, with
/// its image.
struct Ground {
    image: Option<Pixmap>,
    under: Option<Body>,
    shape: geom::Shape,
}

/// The card open over the note, if any: one at a time, each closed by its
/// close button, a tap outside it, or leaving the note.
enum Card {
    Destinations(Destinations),
    Versions(Versions),
    /// The outline, from its first entry shown, once scrolled.
    Outline(Option<usize>),
}

/// A past version on view, read-only, in place of the working copy: what
/// checkpoint `head` holds.
struct Past {
    paper: Option<Paper>,
    head: Digest,
    note: Note,
}

/// Where the open note stands in the store.
struct Entry {
    print: Option<(u64, Print)>,
    edited: Option<Instant>,
    doc: Option<DocID>,
    blank: Doc,
    meta: Meta,
    saved: u64,
    seq: u64,
}

/* IMPLEMENTATIONS */

impl Desk {
    /// An empty desk with the pen in hand.
    pub(crate) fn new(asks: Params) -> Self {
        Self {
            buffer: Buffer::default(),
            sheet: Sheet::default(),
            kit: Kit::default(),
            online: false,
            asks,
        }
    }

    /// Starts new questions with `asks`, as Settings now say.
    pub(crate) fn ask(&mut self, asks: Params) {
        self.asks = asks;
    }

    /// Takes the server as reachable, or not: the agent needs it, so the
    /// cutoff is put down while it is out of reach.
    pub(crate) fn link(&mut self, online: bool, ports: &Ports) {
        self.online = online;
        self.arm(ports);
    }

    /// Whether `doc` is the note on the desk.
    pub(crate) fn holds(&self, doc: DocID) -> bool {
        self.sheet.open && self.sheet.entry.doc == Some(doc)
    }

    /// Ends question `asked` of the session on the desk as `state` says
    /// its job ended, journaled: its answer placed, or its turn returned
    /// to its cutoff. Returns the area to repaint, if anything changed.
    pub(crate) fn answered(
        &mut self,
        asked: &Asked,
        state: JobState,
        ports: &Ports,
    ) -> Option<(Area, Class)> {
        let doc = self.sheet.note.doc();
        let edit = session::settle(doc, asked, state.ended()?)?;
        let area = self.sheet.note.apply(&edit)?;
        self.save(ports);
        Some((area, Class::Ui))
    }

    /// Puts a new, empty note on the desk. Leave the old one first.
    pub(crate) fn blank(&mut self) {
        self.sheet = Sheet {
            open: true,
            ..Sheet::default()
        };
    }

    /// Puts a new AI session on the desk, its first turn open to writing
    /// and fitted to a `width` pixel screen. Leave the old note first.
    pub(crate) fn session(&mut self, width: i32, ports: &Ports) {
        let blank = blank();
        let Some(paper) = Paper::of(&blank, ports) else {
            return;
        };
        let note = paper.note(blank.clone(), paper.start(None, width));
        let entry = Entry {
            blank,
            ..Entry::blank(Root::Session)
        };
        self.sheet = Sheet {
            open: true,
            paper,
            entry,
            note,
            ..Sheet::default()
        };
        self.kit.cut = self.params();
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
        paper: Paper,
        width: i32,
        open: Open,
    ) -> Meta {
        let meta = Meta {
            links: Link::all(&loaded.doc),
            opened: stamp(),
            ..meta
        };
        let entry = Entry::of(doc, meta.clone(), &loaded);
        let last = meta
            .last
            .filter(|_| matches!(open, Open::Last));
        let note = paper.note(loaded.doc, paper.start(last, width));
        self.sheet = Sheet {
            open: true,
            paper,
            entry,
            note,
            ..Sheet::default()
        };
        self.kit.cut = self.params();
        meta
    }

    /// Fetches the images the note on view's rasters show and it lacks, and
    /// asks for the pages the open PDF shows in `frame` and is missing.
    pub(crate) fn prepare(&mut self, frame: Area, ports: &Ports) {
        match &mut self.sheet.past {
            Some(past) => past.note.develop(ports),
            None => self.sheet.note.develop(ports),
        }
        let view = self.sheet.note.view();
        self.sheet
            .paper
            .prepare(&view, frame, ports);
        let past = self.sheet.past.as_mut();
        if let Some(paper) = past.and_then(|past| past.paper.as_mut()) {
            paper.prepare(&view, frame, ports);
        }
    }

    /// Takes back the buffer the store kept, newest first, fetching the
    /// images its entries' rasters show for their miniatures.
    pub(crate) fn restore(&mut self, kept: portal::Buffer, ports: &Ports) {
        kept.entries
            .into_iter()
            .rev()
            .for_each(|tree| {
                let png =
                    tree.named()
                        .into_iter()
                        .find_map(|named| match named {
                            Named::File(png) => Some(png),
                            Named::Head(_) => None,
                        });
                let image = png
                    .and_then(|png| ports.media(png))
                    .and_then(|map| Pixmap::decode_png(map.as_ref()).ok());
                self.buffer
                    .take(tree, image.as_ref());
            });
    }

    /// Lets go of the buffer entries taken from `docs`, which are gone.
    pub(crate) fn forget(&mut self, docs: &[DocID], ports: &Ports) {
        if self.buffer.forget(docs) {
            ports.buffer(self.buffer.kept());
        }
    }

    /// Takes `arrivals` as the links other documents hold to this one,
    /// each with the document holding it.
    pub(crate) fn arrive(&mut self, arrivals: Vec<Arrival>) {
        self.sheet.arrivals = arrivals;
        self.regroup();
    }

    /// Gathers the links that lead to the note, from other documents and
    /// from this one, by the region they lead to, newest first, each
    /// region placed in document space.
    fn regroup(&mut self) {
        let Some(doc) = self.sheet.entry.doc else {
            self.sheet.regions = Vec::new();
            return;
        };
        let meta = &self.sheet.entry.meta;
        let (title, root) = (&meta.title, meta.root);
        let own = self
            .sheet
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
            .sheet
            .arrivals
            .iter()
            .cloned()
            .chain(own)
            .collect();
        self.sheet.regions = link::groups(all, |arrival| &arrival.link)
            .into_iter()
            .filter_map(|(key, arrivals)| {
                let path = &arrivals.first()?.link.path;
                let Selector::Shape(shape) = &path.sel else {
                    return None;
                };
                let rect = shape
                    .bounds()
                    .moved(self.corner(key.leaf)?);
                Some(Region {
                    arrivals,
                    rect,
                    key,
                })
            })
            .collect();
    }

    /// The region links lead to under `key`, if the note has one.
    fn region(&self, key: Key) -> Option<&Region> {
        self.sheet
            .regions
            .iter()
            .find(|region| region.key == key)
    }

    /// Goes to `arrival`: the frame its link sits in, on the working copy
    /// of the document holding it.
    fn reach(arrival: &Arrival) -> Outcome {
        let to = Location {
            region: Some((GlyphID::ROOT, arrival.link.frame)),
            version: None,
            doc: arrival.from,
        };
        Outcome::Open(to, None)
    }

    /// Applies a tap on the card of a region's destinations.
    fn lead(&mut self, id: destinations::Id) -> Outcome {
        let Some(Card::Destinations(card)) = &mut self.sheet.card else {
            return Outcome::Drawn(None);
        };
        let key = card.key;
        let arrivals = self
            .sheet
            .regions
            .iter()
            .find(|region| region.key == key)
            .map_or(&[][..], |region| &region.arrivals);
        match card.tap(id, arrivals.len()) {
            Lead::Go(n) => {
                let to = arrivals.get(n).map(Desk::reach);
                self.sheet.card = None;
                to.unwrap_or(Outcome::Drawn(None))
            },
            Lead::Close => {
                self.sheet.card = None;
                Outcome::Drawn(None)
            },
            Lead::Nothing => Outcome::Drawn(None),
        }
    }

    /// Applies a tap on the note's widgets, on a `size` screen.
    pub(crate) fn tap(
        &mut self,
        id: Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Outcome {
        match id {
            Id::Panel(panels::Id::Version) => {
                self.versions(ports);
                Outcome::Drawn(None)
            },
            Id::Panel(id) => Outcome::Drawn(self.panel(id, ports, size)),
            Id::Outline(id) => Outcome::Drawn(self.choose(id, ports, size)),
            Id::Versions(id) => self.revise(id, ports, size),
            Id::Menu(act) => Outcome::Drawn(self.act(act, ports)),
            Id::Back(id) => match self.origin(id) {
                Some(origin) => Outcome::Back(Box::new(origin)),
                None => Outcome::Drawn(None),
            },
            Id::Forward(key) => match self.region(key) {
                Some(region) if region.arrivals.len() == 1 => {
                    Desk::reach(&region.arrivals[0])
                },
                Some(_) => {
                    let card = Destinations::new(key);
                    self.sheet.card = Some(Card::Destinations(card));
                    Outcome::Drawn(None)
                },
                None => Outcome::Drawn(None),
            },
            Id::Destinations(id) => self.lead(id),
        }
    }

    /// Where link `id` on view came from.
    fn origin(&self, id: GlyphID) -> Option<Origin> {
        match self.shown().doc().body(id) {
            Some(Body::Portal(portal)) => Some(portal.origin.clone()),
            _ => None,
        }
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
        (paper, width): (Paper, i32),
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
            ..Entry::default()
        };
        let view = paper.start(None, width);
        let note = paper.note(version, view);
        let head = origin.version.head;
        self.sheet = Sheet {
            past: Some(Past {
                paper: None,
                note,
                head,
            }),
            open: true,
            gone: true,
            paper,
            entry,
            ..Sheet::default()
        };
        self.look(view);
    }

    /// Where the space of glyph `owner` starts in the note's: the origin
    /// for the root, a page's corner for a page.
    fn corner(&self, owner: GlyphID) -> Option<geom::Point> {
        if owner == GlyphID::ROOT {
            return Some(geom::Point::default());
        }
        self.shown()
            .layout()?
            .offset(owner)
    }

    /// Scrolls the note so that `region`, in the space of the glyph it lies
    /// in, sits in the middle of a `size` screen, or at its top if it is
    /// taller; sideways too, if it is not already across the screen.
    pub(crate) fn bring(
        &mut self,
        (owner, region): (GlyphID, geom::Rect),
        ports: &Ports,
        size: (i32, i32),
    ) {
        let Some(corner) = self.corner(owner) else {
            return;
        };
        let region = region.moved(corner);
        let view = self.sheet.note.view();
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
        self.go(view, ports, size);
    }

    /// Chooses what `stroke`, drawn with the selecting instrument in hand,
    /// encloses, which on a PDF's page is never nothing, as the page itself
    /// is there to take; the stroke itself is wiped. Returns the area to
    /// repaint.
    fn select(&mut self, stroke: &Stroke) -> (Area, Class) {
        let view = self.sheet.note.view();
        let wet = Shape::of(stroke, &view).bounds;
        let before = self.outlined();
        self.sheet.chosen =
            Selection::drawn(stroke, self.kit.held).and_then(|shape| {
                let (owner, glyphs) = self.shown().chosen(&shape);
                let page = self.sheet.paper.whole();
                let some = page || !glyphs.is_empty();
                some.then_some(Selection {
                    glyphs,
                    shape,
                    owner,
                })
            });
        (
            wet.join(before)
                .join(self.outlined()),
            Class::Mark,
        )
    }

    /// Pastes the buffer entry chosen where `stroke` touched the canvas: at
    /// its natural size where it was tapped, or fitted into the box it was
    /// drawn as, keeping its proportions. Returns the area to repaint.
    fn paste(&mut self, stroke: &Stroke) -> Option<Area> {
        let spots: Vec<geom::Point> = stroke
            .spots()
            .map(|spot| spot.at)
            .collect();
        let writable = self.access().writable() && !self.sheet.paper.whole();
        let entry = self
            .buffer
            .chosen()
            .map(|(_, entry)| entry.tree.clone());
        let (Some(entry), Some(first), Some(last), true) =
            (entry, spots.first(), spots.last(), writable)
        else {
            return None;
        };
        let view = self.sheet.note.view();
        let (a, b) = (view.px(*first), view.px(*last));
        let drawn = (a.x - b.x).abs() > BOX && (a.y - b.y).abs() > BOX;
        let frame = entry
            .body
            .portal()
            .and_then(|portal| portal.frame());
        let place = match (drawn, frame) {
            (true, Some(frame)) => fitted(frame, (*first, *last)),
            _ => Place::new(1, 1, *first),
        };
        self.sheet
            .note
            .paste(&entry, place?)
    }

    /// A portal of what is chosen, linked if `linked`, stamped with the
    /// version it comes from: the past version on view; for a link, the
    /// latest version, minted first if the note changed since; for a copy,
    /// a checkpoint taken now under the latest version's number. With it,
    /// the image of the page it holds, if it was taken from one.
    fn capture(
        &mut self,
        chosen: &Selection,
        linked: bool,
        ports: &Ports,
    ) -> Option<(Tree, Option<Pixmap>)> {
        let doc = self.sheet.entry.doc?;
        let ground = self.ground(chosen, ports)?;
        let mints = &self.sheet.entry.meta.mints;
        let version = match &self.sheet.past {
            Some(past) => {
                let mint = mints
                    .iter()
                    .find(|mint| mint.head == past.head)?;
                Stamped {
                    number: mint.number,
                    head: past.head,
                }
            },
            None if linked => self.latest(ports)?,
            None => {
                self.save(ports);
                let content = self.sheet.note.doc();
                let head = self
                    .sheet
                    .entry
                    .stamp(content, ports)?;
                let last = self.sheet.entry.meta.mints.last();
                let number = last
                    .map(|mint| mint.number)
                    .unwrap_or_default();
                Stamped { number, head }
            },
        };
        let source = Source {
            cite: self.sheet.entry.meta.title.clone(),
            when: stamp(),
            version,
            doc,
        };
        let content = self.shown().doc();
        let owner = (chosen.owner, ground.under);
        let taken = (&ground.shape, chosen.glyphs.as_slice());
        let entry = capture::capture(content, owner, taken, &source, linked)?;
        Some((entry, ground.image))
    }

    /// Whether what is chosen may change: the note may, and nothing chosen
    /// is frozen, as a sent question is.
    fn changes(&self, chosen: &Selection) -> bool {
        let doc = self.sheet.note.doc();
        let thawed = chosen
            .glyphs
            .iter()
            .all(|id| !doc.frozen(*id));
        self.access().writable() && thawed
    }

    /// What a capture of `chosen` is taken over: its shape in the space of
    /// what it was chosen from, and on a page, an image of what the page
    /// shows within it, put in the store.
    fn ground(&self, chosen: &Selection, ports: &Ports) -> Option<Ground> {
        let corner = self.corner(chosen.owner)?;
        let back = -corner;
        let shape = chosen.shape.moved(back);
        let (Some(reading), Some(page)) =
            (self.sheet.paper.book(), chosen.owner.number())
        else {
            return Some(Ground {
                image: None,
                under: None,
                shape,
            });
        };
        let region = shape.bounds();
        let scale = DPI.max(self.sheet.note.view().density());
        let book = reading.pages().book();
        let (png, image) = book.png(page as usize, region, scale)?;
        let raster = Raster {
            height: region.max.y - region.min.y,
            width: region.max.x - region.min.x,
            px: (image.width(), image.height()),
            png: ports.put(png)?,
        };
        Some(Ground {
            under: Some(Body::Raster(raster)),
            image: Some(image),
            shape,
        })
    }

    /// The latest version of the working copy, minted first as a patch if
    /// the copy changed since.
    fn latest(&mut self, ports: &Ports) -> Option<Stamped> {
        self.save(ports);
        let print = self
            .sheet
            .entry
            .print(self.sheet.note.doc())?;
        if !version::fresh(&print, &self.sheet.entry.meta.mints) {
            self.mint(Bump::Patch, "Linked".into(), ports);
        }
        let mint = self
            .sheet
            .entry
            .meta
            .mints
            .last()?;
        let current = version::fresh(&print, &self.sheet.entry.meta.mints);
        current.then_some(Stamped {
            number: mint.number,
            head: mint.head,
        })
    }

    /// Does `act` to what is chosen. Returns the area to repaint.
    fn act(&mut self, act: Act, ports: &Ports) -> Option<(Area, Class)> {
        let chosen = self.sheet.chosen.take()?;
        let outline = chosen
            .outline(&self.sheet.note.view())
            .map_or(Area::default(), |shape| shape.bounds);
        match act {
            Act::Delete if self.access().writable() => {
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
                let entry = self.capture(&chosen, act == Act::Link, ports);
                if let Some((entry, image)) = entry {
                    self.buffer
                        .take(entry, image.as_ref());
                    ports.buffer(self.buffer.kept());
                }
                Some((outline, Class::Mark))
            },
            Act::Delete => Some((outline, Class::Mark)),
            Act::Raise | Act::Lower | Act::Top | Act::Bottom => {
                let writable = self.changes(&chosen);
                let moved = match (writable, chosen.glyphs.as_slice()) {
                    (true, [id]) => self.sheet.note.restack(*id, act),
                    _ => Area::default(),
                };
                self.sheet.chosen = Some(chosen);
                Some((moved.join(outline), Class::Mark))
            },
        }
    }

    /// Lets go of what is chosen, as an edit, another instrument, or
    /// another note on view does. Returns where its outline showed.
    fn unchoose(&mut self) -> Area {
        let outline = self.outlined();
        self.sheet.chosen = None;
        outline
    }

    /// Where the selection's outline shows, if anything is chosen.
    fn outlined(&self) -> Area {
        self.sheet
            .chosen
            .as_ref()
            .and_then(|chosen| chosen.outline(&self.sheet.note.view()))
            .map_or(Area::default(), |shape| shape.bounds)
    }

    /// Applies a tap on the outline overlay: an entry goes to its page and
    /// closes it, as do Close and a tap outside; the card itself keeps it.
    fn choose(
        &mut self,
        id: outline::Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        if id == outline::Id::Card {
            return None;
        }
        self.sheet.card = None;
        let reading = self.sheet.paper.book()?;
        let outline::Id::Entry(n) = id else {
            return None;
        };
        let page = reading.contents().get(n)?.page?;
        let view = reading.reach(&self.sheet.note.view(), page)?;
        Some(self.go(view, ports, size))
    }

    /// Takes a rendered page; returns where it shows, to repaint, as
    /// interface while a card is over the note so the card does not flash.
    pub(crate) fn accept(&mut self, done: Done) -> Option<(Area, Class)> {
        let (page, view) = (done.page, self.sheet.note.view());
        let class = match self.sheet.card {
            Some(_) => Class::Ui,
            None => Class::Page,
        };
        let pages = self
            .sheet
            .paper
            .book_mut()?
            .pages_mut();
        pages
            .accept(done)
            .then(|| (pages.area(&view, page), class))
    }

    /// Tells the screen how to show the note and what the pen does.
    pub(crate) fn show(&mut self, ports: &Ports) {
        ports.show(Cmd::Viewport(self.sheet.note.view()));
        self.arm(ports);
    }

    /// Tells the screen what the pen does: nothing unless the note can be
    /// written on. The cutoff is put down while it cannot cut.
    pub(crate) fn arm(&mut self, ports: &Ports) {
        let cuts = self
            .agent()
            .is_some_and(|agent| agent.cuts);
        self.kit.suit(cuts);
        let live = self.access().writable() || self.kit.held.selects();
        let nib = match live && self.sheet.open {
            true => self.kit.nib(),
            false => Nib::Rest,
        };
        ports.show(Cmd::Nib(nib));
    }

    /// Takes a finished stroke from the screen, which stops painting it wet.
    /// Returns the area to repaint: where a highlight settles, or where a
    /// refused stroke must be wiped.
    pub(crate) fn retire(
        &mut self,
        seq: u32,
        stroke: Stroke,
        ports: &Ports,
    ) -> (Area, Class) {
        let retired = |ports: &Ports| ports.show(Cmd::Retire(seq));
        match self.kit.held {
            Tool::Highlighter | Tool::Eraser | Tool::Pen => {
                let damage = self.ink(stroke);
                retired(ports);
                damage
            },
            Tool::Lasso | Tool::Rect => {
                retired(ports);
                self.select(&stroke)
            },
            Tool::Cutoff => {
                let damage = self.cut(&stroke);
                retired(ports);
                damage
            },
            Tool::Paste => {
                retired(ports);
                let wet = Shape::of(&stroke, &self.sheet.note.view()).bounds;
                let Some(placed) = self.paste(&stroke) else {
                    return (wet, Class::Mark);
                };
                self.kit.held = self.kit.before;
                self.arm(ports);
                (wet.join(placed), Class::Mark)
            },
        }
    }

    /// Takes `stroke` as ink, unless the note, or the part of it under the
    /// stroke, cannot change: then only its wet look is cleared.
    fn ink(&mut self, stroke: Stroke) -> (Area, Class) {
        let wet = Shape::of(&stroke, &self.sheet.note.view()).bounds;
        let added = match self.access().writable() {
            true => self.add(stroke),
            false => None,
        };
        match added {
            Some(area) => (area, Class::Ui),
            None => (wet, Class::Mark),
        }
    }

    /// Takes `stroke` as the cutoff of the session turn it is drawn
    /// across, asking with the parameters in hand, unless that turn takes
    /// none: the stroke's wet look gives way to the cut, or is cleared.
    fn cut(&mut self, stroke: &Stroke) -> (Area, Class) {
        let wet = Shape::of(stroke, &self.sheet.note.view()).bounds;
        let cuts = self
            .agent()
            .is_some_and(|agent| agent.cuts);
        let cut = match cuts {
            true => self
                .sheet
                .note
                .cut(stroke, self.kit.cut),
            false => None,
        };
        match cut {
            Some(area) => (area.join(wet), Class::Ui),
            None => (wet, Class::Mark),
        }
    }

    /// What the agent panel offers, if the paper on the desk is one the
    /// agent works on: while the session may change and the server is in
    /// reach, the cutoff cuts, and the prompt sends the last turn's
    /// question, if it asks anything (above its cutoff, or all of it if no
    /// cutoff was drawn), or takes back the one waiting for its answer;
    /// otherwise nothing does.
    fn agent(&self) -> Option<Agent> {
        if !self.sheet.paper.agent() {
            return None;
        }
        let cuts = self.access().writable() && self.online;
        let doc = self.sheet.note.doc();
        let prompt = match (session::last(doc), cuts) {
            (Some((_, Turn::Ask(Stage::Pending { .. }))), true) => {
                Prompt::Cancel
            },
            (Some((id, Turn::Ask(Stage::Cut(_) | Stage::Open))), true)
                if !doc.kids(id).is_empty() =>
            {
                Prompt::Send
            },
            _ => Prompt::Idle,
        };
        Some(Agent { prompt, cuts })
    }

    /// The model parameters in hand: those the session's last turn was cut
    /// or sent with, if it is waiting to be sent or answered, or else those
    /// Settings start new questions with.
    fn params(&self) -> Params {
        session::asking(self.sheet.note.doc()).unwrap_or(self.asks)
    }

    /// Sends the last turn's question: above its cutoff, or all of it if no
    /// cutoff was drawn, cut under its writing first. Checkpoints the
    /// session, marks the turn waiting under a ticket of that version and
    /// the record marking it, and poses the question.
    fn send(&mut self, ports: &Ports) -> Option<(Area, Class)> {
        let doc = self.sheet.note.doc();
        let closed = session::close(doc, self.kit.cut);
        let retuned = session::retune(doc, self.kit.cut);
        if let Some(edit) = closed.or(retuned) {
            self.sheet.note.apply(&edit)?;
        }
        self.save(ports);
        let id = self.sheet.entry.doc?;
        let head = self
            .sheet
            .entry
            .stamp(self.sheet.note.doc(), ports)?;
        let seq = self.sheet.entry.seq;
        let doc = self.sheet.note.doc();
        let (asked, edit) = session::send(doc, id, head, seq + 1)?;
        let area = self.sheet.note.apply(&edit)?;
        self.save(ports);
        ports.pose(asked.doc);
        Some((area, Class::Ui))
    }

    /// Takes back the session's question waiting for its answer, its turn
    /// returned to its cutoff.
    fn retract(&mut self, ports: &Ports) -> Option<(Area, Class)> {
        let (_, edit) = session::withdraw(self.sheet.note.doc())?;
        let area = self.sheet.note.apply(&edit)?;
        self.save(ports);
        ports.retract();
        Some((area, Class::Ui))
    }

    /// Arranges a session's turns anew if its note changed since they were
    /// last arranged: the area to repaint, if any box moved or grew.
    pub(crate) fn arrange(&mut self) -> Option<(Area, Class)> {
        let edits = self.sheet.note.edits();
        let Paper::Session(turns) = &mut self.sheet.paper else {
            return None;
        };
        if self.sheet.arranged == edits {
            return None;
        }
        self.sheet.arranged = edits;
        let fresh = Turns::new(self.sheet.note.doc(), Some(&*turns))?;
        if fresh == *turns {
            return None;
        }
        let area = turns.change(&fresh, &self.sheet.note.view());
        self.sheet
            .note
            .arrange(fresh.shared());
        *turns = fresh;
        Some((area, Class::Ui))
    }

    /// Adds a finished stroke. A highlighter stroke across a PDF's text
    /// becomes a highlight of that text, repainted over where the wet
    /// stroke was; elsewhere it stays a stroke.
    fn add(&mut self, stroke: Stroke) -> Option<Area> {
        let doc = self.sheet.note.doc();
        let marks = match ink::under(stroke.paint) {
            true => self
                .sheet
                .paper
                .highlight(&stroke, doc),
            false => Vec::new(),
        };
        if marks.is_empty() {
            return self.sheet.note.add(stroke);
        }
        let wet = Shape::of(&stroke, &self.sheet.note.view()).bounds;
        Some(
            self.sheet
                .note
                .mark(marks)
                .join(wet),
        )
    }

    /// Erases the strokes near `at`, letting go of what is chosen.
    pub(crate) fn erase(&mut self, at: Point) -> (Area, Class) {
        if !self.access().writable() {
            return (Area::default(), Class::Mark);
        }
        let erased = self.sheet.note.erase(at);
        (erased.join(self.unchoose()), Class::Mark)
    }

    /// Ends an eraser contact, closing its undo step.
    pub(crate) fn lift(&mut self) {
        self.sheet.note.lift();
    }

    /// Applies a tap on the note's panels on a `size` screen.
    fn panel(
        &mut self,
        id: panels::Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        match id {
            panels::Id::Paging(turn) => self.turn(turn, ports, size),
            panels::Id::Entry(n) => {
                self.buffer.choose(n);
                None
            },
            panels::Id::Contents => {
                let reading = self.sheet.paper.book()?;
                if !reading.contents().is_empty() {
                    self.sheet.card = Some(Card::Outline(None));
                }
                None
            },
            panels::Id::Undo | panels::Id::Redo
                if !self.access().writable() =>
            {
                None
            },
            panels::Id::Prompt => match self.agent()?.prompt {
                Prompt::Cancel => self.retract(ports),
                Prompt::Send => self.send(ports),
                Prompt::Idle => None,
            },
            panels::Id::Undo => {
                let undone = self.sheet.note.undo();
                Some((undone.join(self.unchoose()), Class::Mark))
            },
            panels::Id::Redo => {
                let redone = self.sheet.note.redo();
                Some((redone.join(self.unchoose()), Class::Mark))
            },
            _ => {
                self.kit.tap(id)?;
                self.arm(ports);
                Some((self.unchoose(), Class::Mark))
            },
        }
    }

    /// Scrolls the card over the note, if it scrolls, after a drag of `dy`
    /// pixels down on a `size` screen; the note itself moves with two
    /// fingers.
    pub(crate) fn drag(&mut self, dy: i32, size: (i32, i32)) {
        let card = match self.sheet.card.take() {
            Some(Card::Versions(mut versions)) => {
                versions.drag(dy, size, &self.timeline());
                Some(Card::Versions(versions))
            },
            Some(Card::Outline(first)) => {
                Some(Card::Outline(self.scrolled(first, dy, size)))
            },
            other => other,
        };
        self.sheet.card = card;
    }

    /// The outline's first entry shown after a drag of `dy` pixels down on
    /// a `size` screen, from `first`.
    fn scrolled(
        &self,
        first: Option<usize>,
        dy: i32,
        size: (i32, i32),
    ) -> Option<usize> {
        let Some(reading) = self.sheet.paper.book() else {
            return first;
        };
        let page = reading.current(&self.sheet.note.view());
        let read = (reading.contents(), page);
        Some(outline::scrolled(read, size, (first, dy)))
    }

    /// Moves the view after a pinch, unless a card is over the note.
    /// Returns whether it changed.
    pub(crate) fn pinch(
        &mut self,
        from: [Point; 2],
        to: [Point; 2],
        ports: &Ports,
    ) -> bool {
        if self.sheet.card.is_some() {
            return false;
        }
        let view = self
            .sheet
            .note
            .view()
            .pinch(from, to);
        if view == self.sheet.note.view() {
            return false;
        }
        self.look(view);
        ports.show(Cmd::Viewport(view));
        true
    }

    /// Sends the edits made since the last call to the journal, creating the
    /// note in the store with its first edit.
    pub(crate) fn save(&mut self, ports: &Ports) {
        let edits = self.sheet.note.drain();
        if edits.is_empty() {
            return;
        }
        let held = !self
            .sheet
            .entry
            .meta
            .links
            .is_empty();
        let relinked = edits
            .iter()
            .any(|edit| relinks(edit, held));
        if relinked {
            self.sheet.entry.meta.links = Link::all(self.sheet.note.doc());
            self.regroup();
        }
        self.sheet
            .entry
            .journal(edits, ports);
        if let (true, Some(doc)) = (relinked, self.sheet.entry.doc) {
            let links = self.sheet.entry.meta.links.clone();
            ports.change(doc, vec![Change::Links(links)]);
        }
    }

    /// When the note will have been quiet long enough to checkpoint.
    pub(crate) fn due(&self) -> Option<Instant> {
        self.sheet.entry.due()
    }

    /// Checkpoints the note if it has been quiet for a minute.
    pub(crate) fn idle(&mut self, ports: &Ports) {
        if self.sheet.entry.quiet() {
            self.checkpoint(ports);
        }
    }

    /// Checkpoints the note and takes it off the books: returns its catalog
    /// entry, with the screen it was left at, and its preview on a `size`
    /// screen, showing what `thumbs` says if any, once, and nothing after until
    /// another note is put on the desk, so an entry the library has changed
    /// since is never filed again. A note never created returns nothing.
    pub(crate) fn leave(
        &mut self,
        ports: &Ports,
        size: (i32, i32),
        thumbs: Option<Open>,
    ) -> Option<(DocID, Meta, Option<Picture>)> {
        self.checkpoint(ports);
        let mut sheet = mem::take(&mut self.sheet);
        self.arm(ports);
        let doc = sheet.entry.doc?;
        let view = sheet.note.view();
        let last = match sheet.paper.book() {
            Some(reading) => reading.last(&view),
            None => view.last(None, geom::Point::default()),
        };
        let shown = thumbs.map(|thumbs| match thumbs {
            Open::First => sheet.paper.start(None, size.0),
            Open::Last => view,
        });
        let picture = shown.and_then(|shown| {
            sheet.note.look(shown);
            sheet
                .paper
                .cover(&sheet.note, size)
        });
        let meta = Meta {
            last: Some(last),
            ..sheet.entry.meta
        };
        Some((doc, meta, picture))
    }

    /// The open document, once it is in the store.
    pub(crate) fn doc(&self) -> Option<DocID> {
        self.sheet.entry.doc
    }

    /// Opens the Versions overlay, journaling first, and digests the
    /// working copy so it shows whether that changed since the latest
    /// version.
    fn versions(&mut self, ports: &Ports) {
        self.save(ports);
        self.sheet
            .entry
            .print(self.sheet.note.doc());
        self.sheet.card = Some(Card::Versions(Versions::default()));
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
        let ask = overlay.tap(id, size, &self.timeline());
        self.sheet.card = Some(Card::Versions(overlay));
        let drawn = match ask {
            Ask::Mint(bump, message) => {
                self.mint(bump, message, ports);
                None
            },
            Ask::Fork => match self.fork(ports) {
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
    pub(crate) fn view<I>(&self, scene: &mut Scene<I>, size: (i32, i32))
    where
        I: Copy
            + Eq
            + Hash
            + From<panels::Id>
            + From<outline::Id>
            + From<versions::Id>
            + From<destinations::Id>
            + From<Act>
            + From<Id>,
    {
        let access = self.access();
        self.shown()
            .links()
            .into_iter()
            .filter_map(|(id, area)| Some((id, area.bounds()?)))
            .for_each(|(id, (_, y0, x1, _))| {
                let at = (x1 + TAB.0, y0 - TAB.1);
                let id = Id::Back(id).into();
                widget::link(scene, id, at, Icon::Backlink, None);
            });
        let view = self.sheet.note.view();
        self.sheet
            .regions
            .iter()
            .for_each(|region| {
                let links = &region.arrivals;
                let (min, max) =
                    (view.px(region.rect.min), view.px(region.rect.max));
                let id = Id::Forward(region.key).into();
                widget::brackets(
                    scene,
                    id,
                    Area::new(min.x, min.y, max.x, max.y),
                );
                let at = (max.x + TAB.0, min.y - TAB.1);
                widget::link(scene, id, at, Icon::Forward, Some(links.len()));
            });
        panels::view(
            scene,
            size,
            &self.kit,
            (self.paging(), &self.buffer),
            (access, self.agent()),
        );
        let title = &self.sheet.entry.meta.title;
        match (&self.sheet.card, self.sheet.paper.book()) {
            (Some(Card::Versions(overlay)), _) => {
                overlay.view(scene, size, &self.timeline());
            },
            (Some(Card::Outline(first)), Some(reading)) => {
                let page = reading.current(&self.sheet.note.view());
                let entries = reading.contents();
                outline::view(scene, size, title, (entries, page, *first));
            },
            (Some(Card::Destinations(card)), _) => {
                if let Some(region) = self.region(card.key) {
                    let (region, arrivals) = (region.rect, &region.arrivals);
                    let view = self.sheet.note.view();
                    let corner = geom::Point::new(region.max.x, region.min.y);
                    let at = view.px(corner);
                    let tab = (at.x + TAB.0, at.y - TAB.1 + LINK.1);
                    let rows: Vec<Row> = arrivals.iter().map(row).collect();
                    card.view(scene, size, tab, &rows);
                }
            },
            _ => {},
        }
        if let (Some(chosen), None) = (&self.sheet.chosen, &self.sheet.card) {
            let deletable = self.changes(chosen) && !chosen.glyphs.is_empty();
            chosen.menu(scene, size, &self.sheet.note.view(), deletable);
        }
    }

    /// Paints over the strip a book's pages, or a session's ground and
    /// boxes, then stamps the strokes.
    pub(crate) fn paint(&self, strip: &mut Strip) {
        let view = self.sheet.note.view();
        let past = self.sheet.past.as_ref();
        past.and_then(|past| past.paper.as_ref())
            .unwrap_or(&self.sheet.paper)
            .paint(&view, strip);
        let px = &mut strip.pixels();
        self.shown().paint(px);
        if let Some(outline) = self
            .sheet
            .chosen
            .as_ref()
            .and_then(|chosen| chosen.outline(&view))
        {
            outline.paint(px);
        }
    }

    /// The note's versions, oldest first.
    #[cfg(test)]
    pub(crate) fn mints(&self) -> &[Mint] {
        &self.sheet.entry.meta.mints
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
}

/* Utilities for Desk */

impl Desk {
    /// For a PDF, the page being read, from 1, and how many there are.
    fn paging(&self) -> Option<(usize, usize)> {
        let reading = self.sheet.paper.book()?;
        let current = reading.current(&self.sheet.note.view());
        Some((current + 1, reading.layout().len()))
    }

    /// Shows the page a paging item goes to, if that moves the view the
    /// item's way.
    fn turn(
        &mut self,
        turn: Paging,
        ports: &Ports,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        let view = self.sheet.note.view();
        let reading = self.sheet.paper.book()?;
        let n = reading.turn(&view, turn)?;
        let view = reading.reach(&view, n)?;
        Some(self.go(view, ports, size))
    }

    /// Moves to `view` at once, repainting the whole `size` screen.
    fn go(
        &mut self,
        view: Viewport,
        ports: &Ports,
        size: (i32, i32),
    ) -> (Area, Class) {
        self.look(view);
        ports.show(Cmd::Viewport(view));
        (Area::sized(0, 0, size.0, size.1), Class::Page)
    }

    /// What may be done to the note on view.
    fn access(&self) -> Access {
        match (
            &self.sheet.past,
            self.sheet.open,
            self.sheet.entry.meta.locked,
        ) {
            (Some(past), ..) => Access::Past(past.head),
            (None, false, _) => Access::Closed,
            (None, true, true) => Access::Locked,
            (None, true, false) => Access::Write,
        }
    }

    /// Moves the view of the working copy, and of the past version on
    /// view, if any.
    fn look(&mut self, view: Viewport) {
        self.sheet.note.look(view);
        if let Some(past) = &mut self.sheet.past {
            past.note.look(view);
        }
    }

    /// The note on view: the past version, or else the working copy.
    fn shown(&self) -> &Note {
        self.sheet
            .past
            .as_ref()
            .map_or(&self.sheet.note, |past| &past.note)
    }

    /// The document's history, as the Versions overlay shows it.
    fn timeline(&self) -> Timeline<'_> {
        let mints = &self.sheet.entry.meta.mints;
        let changed = self
            .sheet
            .entry
            .print
            .is_some_and(|(_, print)| !version::fresh(&print, mints));
        Timeline {
            past: self
                .sheet
                .past
                .as_ref()
                .and_then(|past| {
                    mints
                        .iter()
                        .position(|mint| mint.head == past.head)
                }),
            title: &self.sheet.entry.meta.title,
            gone: self.sheet.gone,
            changed,
            mints,
        }
    }

    /// Mints the working copy as it stands, unless that is the latest
    /// version already.
    fn mint(&mut self, bump: Bump, message: String, ports: &Ports) {
        self.save(ports);
        let content = self.sheet.note.doc();
        let print = self.sheet.entry.print(content);
        let (Some(doc), Some(print)) = (self.sheet.entry.doc, print) else {
            return;
        };
        if version::fresh(&print, &self.sheet.entry.meta.mints) {
            return;
        }
        let minting = Minting {
            tree: content.tree(),
            next: content.next(),
            seq: self.sheet.entry.seq,
            message,
            print,
            bump,
        };
        let Some(mints) = ports.mint(doc, minting) else {
            return;
        };
        self.sheet.entry.meta.mints = mints;
        self.sheet.entry.kept();
    }

    /// Fetches version `head` and puts it on view, read-only, or the working
    /// copy if none. Returns the area to repaint, if the view changed.
    pub(crate) fn visit(
        &mut self,
        head: Option<Digest>,
        ports: &Ports,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        let version = match head {
            Some(head) if self.shows(Some(head)) => return None,
            Some(head) => Some((head, ports.version(head)?)),
            None => None,
        };
        self.recall(version, ports, size)
    }

    /// Puts `version`, a version of the note and its checkpoint, on view,
    /// read-only, or the working copy if none. Returns the area to
    /// repaint, if the view changed.
    pub(crate) fn recall(
        &mut self,
        version: Option<(Digest, Doc)>,
        ports: &Ports,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        let head = version
            .as_ref()
            .map(|(head, _)| *head);
        if self.shows(head) || (head.is_none() && self.sheet.gone) {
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
        self.sheet.past = past;
        self.sheet.chosen = None;
        self.arm(ports);
        Some((Area::sized(0, 0, size.0, size.1), Class::Page))
    }

    /// Whether `head` is the version on view, or the working copy is if
    /// none.
    fn shows(&self, head: Option<Digest>) -> bool {
        self.sheet
            .past
            .as_ref()
            .map(|past| past.head)
            == head
    }

    /// Forks the note on view, the version or the working copy as it
    /// stands, into a new document with no history; a question waiting in
    /// it returns to its cut in the copy, which asks nothing of its own.
    /// Returns it and its entry, or nothing if the store could not write it.
    fn fork(&self, ports: &Ports) -> Option<(DocID, Meta)> {
        let mut copy = self.shown().doc().clone();
        if let Some((_, waiting)) = session::withdraw(&copy) {
            copy.apply(&waiting).ok()?;
        }
        let content = &copy;
        let (source, now) = (&self.sheet.entry.meta, stamp());
        let meta = Meta {
            links: Link::all(content),
            ..source.copy(format!("{}, {}", source.title, day(now)), now)
        };
        let doc = fresh();
        ports.fork(doc, meta.clone(), content.tree(), content.next())?;
        Some((doc, meta))
    }

    fn checkpoint(&mut self, ports: &Ports) {
        self.save(ports);
        let sheet = &mut self.sheet;
        sheet
            .entry
            .checkpoint(sheet.note.doc(), ports);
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
    fn journal(&mut self, edits: Vec<Edit>, ports: &Ports) {
        let doc = self.created(ports);
        edits.into_iter().for_each(|edit| {
            self.seq += 1;
            ports.journal(doc, self.seq, edit);
        });
        self.edited = Some(Instant::now());
    }

    /// The note in the store, created now with this entry if it is not.
    fn created(&mut self, ports: &Ports) -> DocID {
        if let Some(doc) = self.doc {
            return doc;
        }
        let doc = fresh();
        let blank = (self.blank.tree(), self.blank.next());
        ports.create(doc, self.meta.clone(), blank);
        self.doc = Some(doc);
        doc
    }

    /// Checkpoints `content`, the note as journaled, unless nothing was
    /// journaled since the last checkpoint.
    fn checkpoint(&mut self, content: &Doc, ports: &Ports) {
        if let (Some(doc), true) = (self.doc, self.seq != self.saved) {
            ports.checkpoint(doc, content, self.seq);
        }
        self.kept();
    }

    /// When the note will have been quiet long enough to checkpoint.
    fn due(&self) -> Option<Instant> {
        self.edited.map(|t| t + QUIET)
    }

    /// Whether the note has been quiet long enough to checkpoint.
    fn quiet(&self) -> bool {
        self.edited
            .is_some_and(|t| t.elapsed() >= QUIET)
    }

    /// Counts everything journaled as checkpointed, nothing left to wait
    /// for.
    fn kept(&mut self) {
        self.saved = self.seq;
        self.edited = None;
    }

    /// Checkpoints `content`, the note as journaled, as a version to name,
    /// everything journaled then counted as kept: the checkpoint; nothing
    /// if the note is not in the store, or the store could not.
    fn stamp(&mut self, content: &Doc, ports: &Ports) -> Option<Digest> {
        let head = ports.stamp(self.doc?, content, self.seq)?;
        self.kept();
        Some(head)
    }

    /// The print of `content`, the note as journaled, worked out again only
    /// if something was journaled since it last was.
    fn print(&mut self, content: &Doc) -> Option<Print> {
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
    fn of(doc: DocID, meta: Meta, loaded: &Loaded) -> Self {
        Self {
            saved: loaded.kept,
            seq: loaded.seq,
            doc: Some(doc),
            meta,
            ..Self::default()
        }
    }

    /// A new document of kind `root`, not yet in the store, titled by its
    /// kind and the day.
    fn blank(root: Root) -> Self {
        let now = stamp();
        let title = format!("{}, {}", root.name(), day(now));
        let meta = Meta {
            root,
            ..Meta::new(title, now)
        };
        Self {
            blank: Doc::new(Body::Canvas),
            edited: None,
            print: None,
            doc: None,
            saved: 0,
            seq: 0,
            meta,
        }
    }
}

/// Ends question `asked` of a session not on the desk, filed as `meta`, as
/// its job ended, with `answer` or without one: the session loaded through
/// `ports`, changed, journaled and checkpointed, as an entry of its own.
pub(crate) fn closed(
    asked: &Asked,
    answer: Option<Answer>,
    meta: Meta,
    ports: &Ports,
) -> Option<()> {
    let loaded = ports.load(asked.doc)?;
    let mut entry = Entry::of(asked.doc, meta, &loaded);
    let mut content = loaded.doc;
    let edit = session::settle(&content, asked, answer)?;
    content.apply(&edit).ok()?;
    entry.journal(vec![edit], ports);
    entry.checkpoint(&content, ports);
    Some(())
}

/// `arrival` as a row of the card listing destinations: the title of the
/// document holding it, over where in it and when it was taken.
fn row(arrival: &Arrival) -> Row {
    Row {
        title: arrival.title.clone(),
        line: format!(
            "{} · {}",
            arrival.root.name(),
            ago(arrival.link.when)
        ),
    }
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

/// Whether `tree` holds a link.
fn linked(tree: &Tree) -> bool {
    let own = matches!(&tree.body, Body::Portal(portal) if portal.linked);
    own || tree.kids.iter().any(linked)
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use crate::ui::pixels::BLACK;

    use crate::ui::token::GROUND;

    use stepanova_core::session::Tier;

    use crate::canvas::reading::Reading;
    use crate::reader::pdf::Book;

    use stepanova_core::path::Path;

    use crate::store::docs::Task;
    use crate::sync::Command;

    use crate::ports::Input;

    use std::sync::mpsc::Receiver;
    use std::sync::mpsc::channel;

    use std::sync::Arc;
    use std::sync::Mutex;
    use std::thread;

    use stepanova_core::codec::open;
    use stepanova_core::codec::seal;
    use stepanova_core::edit::Edit;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::Pdf;
    use stepanova_core::glyph::Tree;
    use stepanova_core::hash::DocID;
    use stepanova_core::hash::Hash;
    use stepanova_core::version::Stamp;

    use crate::reader::pdf::Bytes;
    use crate::reader::pdf::test::document;
    use crate::reader::pdf::test::letter;
    use crate::reader::pdf::test::page;
    use crate::reader::pdf::test::pages;
    use crate::reader::worker::Done;
    use crate::reader::worker::Job;
    use crate::store::docs::Loaded;
    use crate::ui::ink::Color;
    use crate::ui::ink::Ink;
    use crate::ui::ink::Mark;
    use crate::ui::ink::Width;
    use crate::ui::viewport::Viewport;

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

    /// A desk with a one-page PDF open, reading "Outer measure" in 20 pt
    /// Helvetica from (72, 92) pt, at fit width on a Paper Pro.
    fn reading() -> Desk {
        let content = "BT /F1 20 Tf 72 700 Td (Outer measure) Tj ET";
        opened(page(content))
    }

    /// A desk with the PDF in `file` open at fit width on a Paper Pro.
    fn opened(file: Vec<u8>) -> Desk {
        let bytes = Bytes::new(file);
        let book = Book::open(bytes, Hash::of(b"outer")).unwrap();
        let media = book.media();
        let arrange = Arrange::Column;
        let doc = Doc::new(Body::Pdf(Pdf { media, arrange }));
        let meta = Meta {
            pages: Some(1),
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
        let mut ink = Ink::new(Mark::highlight(), desk.sheet.note.view());
        ink.push(from, 100);
        ink.push(to, 100);
        ink.glyph().unwrap()
    }

    #[test]
    fn paging_follows_the_page_at_the_margin_on_short_pages() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = opened(document(6, (960, 540), "", &[]));
        let size = (1620, 2160);
        assert_eq!(
            desk.paging(),
            Some((1, 6)),
            "slides fit two to a screen"
        );
        assert!(
            desk.turn(Paging::Next, &ports, size)
                .is_some()
        );
        assert_eq!(desk.paging(), Some((2, 6)));
        assert!(
            desk.turn(Paging::Previous, &ports, size)
                .is_some()
        );
        assert_eq!(desk.paging(), Some((1, 6)));
        let down = desk
            .sheet
            .note
            .view()
            .top(Sp(700 * 65_536), 40);
        desk.sheet.note.look(down);
        let reading = desk.paging();
        assert!(
            desk.turn(Paging::Previous, &ports, size)
                .is_some()
        );
        assert_eq!(
            desk.paging(),
            reading,
            "back to the top of the same page"
        );
    }

    #[test]
    fn a_turn_keeps_the_pages_already_rendered() {
        let (jobs, queue) = channel();
        let ports = Ports::new(channel().0, channel().0, jobs);
        let mut desk = opened(letter(4));
        let size = (1620, 2160);
        let frame = Area::sized(0, 0, size.0, size.1);
        let serve = |desk: &mut Desk| -> Vec<usize> {
            desk.prepare(frame, &ports);
            let asked: Vec<Job> = queue.try_iter().collect();
            asked.iter().for_each(|job| {
                let bytes = Arc::clone(&job.bytes);
                let book = Book::open(bytes, job.media).unwrap();
                let raster = book
                    .render(job.page, job.scale, job.window, job.shift)
                    .unwrap();
                let (media, page, zoom) = (job.media, job.page, job.zoom);
                desk.accept(Done {
                    raster,
                    media,
                    page,
                    zoom,
                });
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
            desk.turn(Paging::Next, &ports, size)
                .is_some()
        );
        let again = serve(&mut desk);
        assert!(
            !again.contains(&1),
            "page 1 is not rendered again: {again:?}"
        );
        assert_eq!(desk.paging(), Some((2, 4)));
    }

    #[test]
    fn a_page_arriving_under_a_card_repaints_as_interface() {
        let (jobs, queue) = channel();
        let ports = Ports::new(channel().0, channel().0, jobs);
        let mut desk = opened(letter(2));
        let frame = Area::sized(0, 0, 1620, 2160);
        desk.prepare(frame, &ports);
        let jobs: Vec<Job> = queue.try_iter().collect();
        let done = |job: &Job| {
            let book = Book::open(Arc::clone(&job.bytes), job.media).unwrap();
            let raster = book
                .render(job.page, job.scale, job.window, job.shift)
                .unwrap();
            let (media, page, zoom) = (job.media, job.page, job.zoom);
            Done {
                raster,
                media,
                page,
                zoom,
            }
        };
        let class = |desk: &mut Desk, job| {
            desk.accept(done(job))
                .map(|(_, c)| c)
        };
        assert_eq!(class(&mut desk, &jobs[0]), Some(Class::Page));
        desk.sheet.card = Some(Card::Outline(None));
        assert_eq!(
            class(&mut desk, &jobs[1]),
            Some(Class::Ui),
            "no flash"
        );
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
            frame: rect,
            when: Stamp(0),
        };
        desk.arrive(vec![Arrival {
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
        assert_eq!(
            desk.sheet.regions[0].rect.min,
            layout.corner(1),
            "on page 2"
        );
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
        let size = (1620, 2160);
        desk.sheet.card = Some(Card::Outline(None));
        desk.tap(Id::Outline(outline::Id::Card), &ports, size);
        let open =
            |desk: &Desk| matches!(desk.sheet.card, Some(Card::Outline(_)));
        assert!(open(&desk), "a tap on the card keeps it");
        desk.tap(Id::Outline(outline::Id::Outside), &ports, size);
        assert!(!open(&desk), "a tap outside closes it");
    }

    #[test]
    fn next_on_the_last_page_never_goes_back() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = reading();
        let size = (1620, 2160);
        let down = desk
            .sheet
            .note
            .view()
            .top(Sp(300 * 65_536), 40);
        desk.sheet.note.look(down);
        assert!(
            desk.turn(Paging::Next, &ports, size)
                .is_none()
        );
        assert!(
            desk.turn(Paging::Last, &ports, size)
                .is_none()
        );
        assert!(
            desk.turn(Paging::First, &ports, size)
                .is_some()
        );
        assert!(
            desk.turn(Paging::Next, &ports, size)
                .is_none()
        );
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
        desk.retire(1, stroke, &ports);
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
    fn a_highlighter_on_one_line_never_reaches_the_next() {
        let (ports, _cmds, _tasks) = ports();
        let content = "BT /F1 10 Tf 72 700 Td (first line of text) Tj ET \
                       BT /F1 10 Tf 72 688 Td (second line of text) Tj ET";
        let mut desk = opened(page(content));
        let baseline = row(&desk, 92.0);
        let stroke = highlighter(
            &desk,
            Point::new(300, baseline),
            Point::new(400, baseline),
        );
        desk.retire(1, stroke, &ports);
        let quads = inserted(desk.sheet.note.drain())
            .into_iter()
            .find_map(|body| match body {
                Body::Highlight(mark) => Some(mark.span.quads.len()),
                _ => None,
            });
        assert_eq!(quads, Some(1), "one line, not two");
    }

    #[test]
    fn a_highlighter_just_under_a_line_of_body_text_stays_on_it() {
        let (ports, _cmds, _tasks) = ports();
        let content = "BT /F1 10 Tf 72 700 Td (first line of text) Tj ET \
                       BT /F1 10 Tf 72 688 Td (second line of text) Tj ET";
        let mut desk = opened(page(content));
        let under = row(&desk, 94.5);
        let stroke = highlighter(
            &desk,
            Point::new(300, under),
            Point::new(400, under),
        );
        desk.retire(1, stroke, &ports);
        let quads = inserted(desk.sheet.note.drain())
            .into_iter()
            .find_map(|body| match body {
                Body::Highlight(mark) => {
                    Some((mark.span.quads.len(), mark.span.quote.exact))
                },
                _ => None,
            });
        assert_eq!(
            quads.as_ref().map(|q| q.0),
            Some(1),
            "a stroke half a point under the first line: {quads:?}"
        );
    }

    #[test]
    fn a_highlight_of_a_huge_glyph_still_loads() {
        let (ports, _cmds, _tasks) = ports();
        let content = "BT /F1 20 Tf 72 700 Td (Outer measure) Tj ET \
                       BT /F1 100000000000000 Tf 72 600 Td (X) Tj ET";
        let mut desk = opened(page(content));
        let stroke = highlighter(
            &desk,
            Point::new(300, 1500),
            Point::new(450, 1500),
        );
        desk.retire(1, stroke, &ports);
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
    fn a_highlighter_just_below_the_text_still_covers_it() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = reading();
        let below = row(&desk, 97.5);
        let stroke = highlighter(
            &desk,
            Point::new(300, below),
            Point::new(450, below),
        );
        desk.retire(1, stroke, &ports);
        let marked = inserted(desk.sheet.note.drain())
            .iter()
            .any(|body| matches!(body, Body::Highlight(_)));
        assert!(
            marked,
            "the band covers the line, so it highlights it"
        );
    }

    #[test]
    fn a_highlighter_across_text_highlights_it_and_elsewhere_marks() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = reading();
        let line = 40 + 86 * 1380 / 612;
        let across = highlighter(
            &desk,
            Point::new(300, line),
            Point::new(450, line),
        );
        let wet = Shape::of(&across, &desk.sheet.note.view()).bounds;
        let (repaint, _) = desk.retire(1, across, &ports);
        assert_eq!(
            repaint.join(wet),
            repaint,
            "the wet stroke is repainted"
        );
        let blank =
            highlighter(&desk, Point::new(300, 900), Point::new(450, 900));
        desk.retire(2, blank, &ports);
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
        let line = 40 + 86 * 1380 / 612;
        let across = highlighter(
            &desk,
            Point::new(300, line),
            Point::new(450, line),
        );
        desk.retire(1, across, &ports);
        desk.sheet.note.undo();
        let _ = desk.sheet.note.drain();
        let at = |v: i64| Sp(v * 65_536);
        let shape = geom::Shape::Rect(geom::Rect {
            min: geom::Point::new(at(100), at(500)),
            max: geom::Point::new(at(200), at(600)),
        });
        desk.sheet.chosen = Some(Selection {
            owner: GlyphID::page(0),
            glyphs: Vec::new(),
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
        let line = 40 + 86 * 1380 / 612;
        let across = highlighter(
            &desk,
            Point::new(300, line),
            Point::new(450, line),
        );
        desk.retire(1, across, &ports);
        assert_eq!(desk.len(), 1, "the highlight");
        let (erased, _) = desk.erase(Point::new(375, line));
        desk.lift();
        assert!(!erased.empty(), "its band repaints");
        assert_eq!(desk.len(), 0, "the eraser takes it");
        desk.sheet.note.undo();
        assert_eq!(desk.len(), 1, "undo brings it back");
    }

    #[test]
    fn a_region_brought_into_view_is_on_the_screen() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = Desk::new(Params::default());
        desk.blank();
        let view = desk.sheet.note.view();
        let region = geom::Rect {
            min: view.sp(Point::new(3000, 900)),
            max: view.sp(Point::new(3200, 1000)),
        };
        desk.bring((GlyphID::ROOT, region), &ports, (1620, 2160));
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
        desk.bring((GlyphID::ROOT, region), &ports, (1620, 2160));
        let at = desk.sheet.note.view().px(near);
        assert_eq!(
            at.x, 400,
            "a region across the screen stays put across"
        );
    }

    fn stroke() -> Stroke {
        let mark = Mark::ink(Width::Medium, Color::Black);
        let mut ink = Ink::new(mark, Viewport::default());
        ink.push(Point::new(500, 500), 100);
        ink.push(Point::new(700, 520), 100);
        ink.glyph().unwrap()
    }

    #[test]
    fn a_note_reaches_the_store_with_its_first_edit() {
        let (ports, _cmds, tasks) = ports();
        let mut desk = Desk::new(Params::default());
        desk.blank();
        desk.save(&ports);
        assert!(tasks.try_recv().is_err());
        desk.retire(1, stroke(), &ports);
        desk.save(&ports);
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Create { .. })
        ));
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Journal { seq: 1, .. })
        ));
        let left = desk.leave(&ports, (1620, 2160), Some(Open::First));
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Checkpoint { seq: 1, .. })
        ));
        assert!(left.is_some_and(|(_, _, picture)| picture.is_some()));
        desk.leave(&ports, (1620, 2160), Some(Open::First));
        assert!(tasks.try_recv().is_err());
    }

    #[test]
    fn a_session_reaches_the_store_as_one_and_grows_under_low_writing() {
        let (ports, _cmds, tasks) = ports();
        let mut desk = Desk::new(Params::default());
        desk.session(1620, &ports);
        assert_eq!(desk.arrange(), None, "nothing written yet");
        let mark = Mark::ink(Width::Medium, Color::Black);
        let mut ink = Ink::new(mark, desk.sheet.note.view());
        ink.push(Point::new(500, 1900), 100);
        ink.push(Point::new(700, 1920), 100);
        desk.retire(1, ink.glyph().unwrap(), &ports);
        let grown = desk.arrange();
        assert!(
            grown.is_some_and(|(area, _)| !area.empty()),
            "it grew"
        );
        assert_eq!(desk.arrange(), None, "once");
        desk.save(&ports);
        let Ok(Task::Create {
            tree, meta, next, ..
        }) = tasks.try_recv()
        else {
            panic!("a session created");
        };
        assert_eq!(meta.root, Root::Session);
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
        let (ports, _cmds, _tasks) = ports();
        let mut desk = Desk::new(Params::default());
        desk.session(1620, &ports);
        desk.retire(1, stroke(), &ports);
        let left = desk.leave(&ports, (1620, 2160), Some(Open::First));
        let (_, _, picture) = left.unwrap();
        let picture = picture.expect("a preview");
        let pixmap = picture.pixmap();
        let corner = pixmap.pixel(1, 1).unwrap();
        assert_eq!(corner.red(), GROUND, "the grey ground");
        let x = pixmap.width() / 2;
        let middle = pixmap
            .pixel(x, pixmap.height() / 2)
            .unwrap();
        assert_eq!(middle.red(), 255, "inside the white turn");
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

    #[test]
    fn a_past_version_of_a_session_is_drawn_as_it_was() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = Desk::new(Params::default());
        desk.session(1620, &ports);
        desk.link(true, &ports);
        desk.retire(1, drawn(&desk, (300, 400), (900, 420)), &ports);
        let before = desk.sheet.note.doc().clone();
        desk.kit
            .tap(panels::Id::Tool(Tool::Cutoff));
        desk.retire(2, drawn(&desk, (150, 700), (1400, 700)), &ports);
        let black = |desk: &Desk| {
            let area = Area::sized(0, 690, 1620, 20);
            let mut strip = Strip::new(area, Class::Page);
            desk.paint(&mut strip);
            strip
                .pixels
                .iter()
                .filter(|px| **px == BLACK)
                .count()
        };
        desk.arrange();
        assert!(black(&desk) > 1000, "the working copy's cut");
        let head = Hash::of(b"before the cut");
        desk.recall(Some((head, before)), &ports, (1620, 2160));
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
        desk.link(true, &ports);
        assert_eq!(
            offered(&desk),
            Some((true, Prompt::Idle)),
            "uncut"
        );
        desk.retire(1, drawn(&desk, (300, 500), (900, 520)), &ports);
        desk.kit
            .tap(panels::Id::Tool(Tool::Cutoff));
        desk.retire(2, drawn(&desk, (150, 700), (1400, 710)), &ports);
        assert_eq!(offered(&desk), Some((true, Prompt::Send)), "cut");
        let doc = desk.sheet.note.doc();
        let (id, version) = (DocID::new([1; 16]), Hash::of(b"v"));
        let sent = session::send(doc, id, version, 3).unwrap();
        desk.sheet
            .note
            .apply(&sent.1)
            .unwrap();
        assert_eq!(
            offered(&desk),
            Some((true, Prompt::Cancel)),
            "sent"
        );
        desk.link(false, &ports);
        assert_eq!(
            offered(&desk),
            Some((false, Prompt::Idle)),
            "sent, out of reach"
        );
    }

    #[test]
    fn the_cutoff_is_put_down_where_it_cannot_cut() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = Desk::new(Params::default());
        desk.session(1620, &ports);
        desk.link(true, &ports);
        desk.kit
            .tap(panels::Id::Tool(Tool::Cutoff));
        desk.link(false, &ports);
        assert_eq!(desk.kit.held, Tool::Pen, "out of reach");
        desk.link(true, &ports);
        desk.kit
            .tap(panels::Id::Tool(Tool::Cutoff));
        desk.blank();
        desk.show(&ports);
        assert_eq!(desk.kit.held, Tool::Pen, "on a note, once shown");
        desk.retire(1, drawn(&desk, (300, 500), (900, 520)), &ports);
        assert_eq!(desk.len(), 1, "which takes the ink");
    }

    #[test]
    fn a_dot_cuts_nothing_and_an_empty_turn_offers_no_send() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = Desk::new(Params::default());
        desk.session(1620, &ports);
        desk.link(true, &ports);
        desk.kit
            .tap(panels::Id::Tool(Tool::Cutoff));
        desk.retire(1, drawn(&desk, (300, 600), (301, 600)), &ports);
        let doc = desk.sheet.note.doc();
        assert_eq!(doc.turn(GlyphID(1)), Some(&Turn::open()), "a dot");
        desk.retire(2, drawn(&desk, (150, 600), (1400, 610)), &ports);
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
        let ports = Ports::new(screen, store, channel().0).syncing(Some(sync));
        thread::spawn(move || {
            tasks.iter().for_each(|task| {
                if let Task::Stamp { reply, .. } = task {
                    let _ = reply.send(Ok(Digest::of(b"s")));
                }
            });
        });
        let doc = DocID::new([3; 16]);
        ports
            .stamp(doc, &Doc::new(Body::Canvas), 1)
            .unwrap();
        let sent: Vec<Command> = commands.try_iter().collect();
        assert_eq!(sent, [Command::Push(doc)], "as a checkpoint is");
    }

    #[test]
    fn a_question_sent_uncut_asks_all_its_writing() {
        let (ports, _cmds, tasks) = ports();
        let stamped = Arc::new(Mutex::new(None));
        let kept = Arc::clone(&stamped);
        thread::spawn(move || {
            tasks.iter().for_each(|task| {
                if let Task::Stamp { reply, tree, .. } = task {
                    *kept.lock().unwrap() = Some(tree);
                    let _ = reply.send(Ok(Digest::of(b"v")));
                }
            });
        });
        let mut desk = Desk::new(Params::default());
        desk.session(1620, &ports);
        desk.link(true, &ports);
        desk.retire(1, drawn(&desk, (300, 400), (900, 420)), &ports);
        desk.retire(2, drawn(&desk, (300, 700), (900, 720)), &ports);
        desk.panel(panels::Id::Prompt, &ports, (1620, 2160));
        let tree = stamped
            .lock()
            .unwrap()
            .take()
            .expect("a version");
        let Body::Turn(turn) = &tree.kids[0].body else {
            panic!("a turn");
        };
        let Turn::Ask(Stage::Cut(_)) = &**turn else {
            panic!("cut under the writing: {turn:?}");
        };
        assert_eq!(tree.kids[0].kids.len(), 2, "both lines asked");
        let doc = desk.sheet.note.doc();
        assert!(matches!(
            doc.turn(GlyphID(1)),
            Some(Turn::Ask(Stage::Pending { .. }))
        ));
    }

    #[test]
    fn a_fork_of_a_waiting_session_waits_on_nothing() {
        let (ports, _cmds, tasks) = ports();
        let forked = Arc::new(Mutex::new(None));
        let kept = Arc::clone(&forked);
        thread::spawn(move || {
            tasks.iter().for_each(|task| {
                if let Task::Fork { reply, tree, .. } = task {
                    *kept.lock().unwrap() = Some(tree);
                    let _ = reply.send(Ok(()));
                }
            });
        });
        let mut desk = Desk::new(Params::default());
        desk.session(1620, &ports);
        desk.link(true, &ports);
        desk.retire(1, drawn(&desk, (300, 500), (900, 520)), &ports);
        desk.kit
            .tap(panels::Id::Tool(Tool::Cutoff));
        desk.retire(2, drawn(&desk, (150, 700), (1400, 710)), &ports);
        let doc = desk.sheet.note.doc();
        let (id, version) = (DocID::new([1; 16]), Digest::of(b"v"));
        let (_, sending) = session::send(doc, id, version, 3).unwrap();
        desk.sheet
            .note
            .apply(&sending)
            .unwrap();
        desk.fork(&ports).expect("forked");
        let tree = forked
            .lock()
            .unwrap()
            .take()
            .expect("a tree");
        let Body::Turn(turn) = &tree.kids[0].body else {
            panic!("a turn");
        };
        assert!(
            matches!(&**turn, Turn::Ask(Stage::Cut(_))),
            "the copy asks nothing: {turn:?}"
        );
    }

    #[test]
    fn the_version_a_question_is_sent_from_holds_the_tier_shown() {
        let (ports, _cmds, tasks) = ports();
        let stamped = Arc::new(Mutex::new(None));
        let kept = Arc::clone(&stamped);
        thread::spawn(move || {
            tasks.iter().for_each(|task| {
                if let Task::Stamp { reply, tree, .. } = task {
                    *kept.lock().unwrap() = Some(tree);
                    let _ = reply.send(Ok(Digest::of(b"v")));
                }
            });
        });
        let mut desk = Desk::new(Params::default());
        desk.session(1620, &ports);
        desk.link(true, &ports);
        desk.retire(1, drawn(&desk, (300, 400), (900, 420)), &ports);
        desk.kit
            .tap(panels::Id::Tool(Tool::Cutoff));
        desk.retire(2, drawn(&desk, (150, 600), (1400, 610)), &ports);
        desk.kit
            .tap(panels::Id::Tier(Tier::Strongest));
        desk.panel(panels::Id::Prompt, &ports, (1620, 2160));
        let tree = stamped
            .lock()
            .unwrap()
            .take()
            .expect("a version");
        let Body::Turn(turn) = &tree.kids[0].body else {
            panic!("a turn");
        };
        let Turn::Ask(Stage::Cut(cut)) = &**turn else {
            panic!("cut, in the version: {turn:?}");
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
    fn a_cutoff_takes_the_writing_below_it_and_readies_the_prompt() {
        let (ports, _cmds, _tasks) = ports();
        let mut desk = Desk::new(Params::default());
        desk.session(1620, &ports);
        desk.link(true, &ports);
        let line = |desk: &Desk, y: i32| {
            let mark = Mark::ink(Width::Medium, Color::Black);
            let mut ink = Ink::new(mark, desk.sheet.note.view());
            ink.push(Point::new(300, y), 100);
            ink.push(Point::new(1300, y + 10), 100);
            ink.glyph().unwrap()
        };
        desk.retire(1, line(&desk, 900), &ports);
        desk.retire(2, line(&desk, 1500), &ports);
        assert_eq!(
            desk.agent()
                .map(|agent| agent.prompt),
            Some(Prompt::Send),
            "uncut, it asks all of it"
        );
        desk.kit
            .tap(panels::Id::Tool(Tool::Cutoff));
        desk.kit
            .tap(panels::Id::Tier(Tier::Strongest));
        desk.retire(3, line(&desk, 1200), &ports);
        let doc = desk.sheet.note.doc();
        let Some(Turn::Ask(Stage::Cut(cut))) = doc.turn(GlyphID(1)) else {
            panic!("a fresh cutoff");
        };
        assert_eq!(cut.params.tier, Tier::Strongest);
        assert_eq!(
            doc.kids(GlyphID(1)).len(),
            1,
            "the lower line went"
        );
        assert_eq!(
            desk.agent()
                .map(|agent| agent.prompt),
            Some(Prompt::Send)
        );
        desk.sheet.note.undo();
        let doc = desk.sheet.note.doc();
        assert_eq!(doc.kids(GlyphID(1)).len(), 2, "one step back");
        assert_eq!(doc.turn(GlyphID(1)), Some(&Turn::open()));
    }

    #[test]
    fn leaving_journals_pending_edits_before_the_checkpoint() {
        let (ports, _cmds, tasks) = ports();
        let mut desk = Desk::new(Params::default());
        desk.blank();
        desk.retire(1, stroke(), &ports);
        desk.leave(&ports, (1620, 2160), Some(Open::First));
        let sent: Vec<Task> = tasks.try_iter().collect();
        assert!(matches!(sent[0], Task::Create { .. }));
        assert!(matches!(sent[1], Task::Journal { seq: 1, .. }));
        assert!(matches!(sent[2], Task::Checkpoint { seq: 1, .. }));
        assert_eq!(sent.len(), 3);
    }

    #[test]
    fn an_untouched_note_is_never_created() {
        let (ports, _cmds, tasks) = ports();
        let mut desk = Desk::new(Params::default());
        desk.blank();
        assert!(
            desk.leave(&ports, (1620, 2160), Some(Open::First))
                .is_none()
        );
        assert!(tasks.try_recv().is_err());
    }

    #[test]
    fn a_locked_note_rests_the_pen_and_refuses_ink() {
        let (ports, cmds, _tasks) = ports();
        let mut desk = Desk::new(Params::default());
        desk.blank();
        desk.sheet.entry.meta.locked = true;
        desk.show(&ports);
        let sent: Vec<Cmd> = commands(&cmds);
        assert!(
            sent.iter()
                .any(|c| matches!(c, Cmd::Nib(Nib::Rest)))
        );
        let (area, _) = desk.retire(7, stroke(), &ports);
        assert!(!area.empty());
        assert_eq!(desk.len(), 0);
        assert!(matches!(commands(&cmds)[..], [Cmd::Retire(7)]));
    }
}
