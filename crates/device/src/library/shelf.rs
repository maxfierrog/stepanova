//! # Shelf Module
//!
//! The library's state: every document's catalog entry, the previews drawn so
//! far, the multiselect in progress, and what Undo would restore after Done.
//! Hidden documents stay in the catalog but off the grid, which shows the
//! newest opened first, in the sections the person divided it into. Deleting
//! and unloading wait until Undo is gone. With one document selected, the About
//! card can open over the grid, and the bar hides while it is open. The library
//! has screens: search, then its pages, and, unless there are as many as may
//! be, an empty one, which becomes a page once a section is added to it.
//! Holding blank space or a section's title on a page arranges its sections
//! (see the arrange module). A floating indicator at the bottom centre shows
//! the screens, the current one marked, unless a multiselect, its Undo, the
//! About card or the keyboard is up; holding a page's number there, then
//! tapping another, has the two trade places.

use derive_more::From;
use stepanova_core::config::Piece;
use stepanova_core::entry::Fact;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Change;
use stepanova_core::meta::Home;
use stepanova_core::meta::Last;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::profile::Open;
use stepanova_core::profile::Profile;
use stepanova_core::profile::Settings;
use stepanova_core::profile::Size;
use stepanova_core::shelves::Filter;
use stepanova_core::shelves::NAME;
use stepanova_core::shelves::Order;
use stepanova_core::shelves::Page;
use stepanova_core::shelves::Section;
use stepanova_core::spaces::HOME;
use stepanova_core::spaces::Spaces;
use stepanova_core::version::Stamp;
use stepanova_ui::folder;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::Point;
use stepanova_ui::keyboard::Key;
use stepanova_ui::keyboard::Typed;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::paint::Class;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Picture;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::RADIUS_M;
use stepanova_ui::token::RADIUS_S;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::widget;
use stepanova_ui::widget::COVER;

use std::cell::OnceCell;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::collections::HashSet;
use std::hash::Hash;
use std::mem;

use crate::canvas::paper::Paper;
use crate::library::about;
use crate::library::about::About;
use crate::library::about::Line;
use crate::library::about::Opened;
use crate::library::arrange;
use crate::library::arrange::Arranging;
use crate::library::arrange::Stand;
use crate::library::arrange::Upshot;
use crate::library::bar::Bar;
use crate::library::catalog::Catalog;
use crate::library::content::Hits;
use crate::library::content::Sought;
use crate::library::grid;
use crate::library::grid::Card;
use crate::library::grid::Grid;
use crate::library::grid::Nest;
use crate::library::grid::Tile;
use crate::library::here;
use crate::library::here::Here;
use crate::library::here::Within;
use crate::library::map;
use crate::library::map::Map;
use crate::library::naming::field;
use crate::library::pages::Pages;
use crate::library::pages::sideways;
use crate::library::picker::Templates;
use crate::library::plots::Plot;
use crate::library::plots::plots;
use crate::library::query::Stock;
use crate::library::search;
use crate::library::search::Chosen;
use crate::library::search::Search;
use crate::library::select;
use crate::library::select::Batch;
use crate::library::select::Selection;
use crate::library::select::Thing;
use crate::library::tags;
use crate::library::tags::Tags;
use crate::os::device::volume;
use crate::os::input::SLIP;
use crate::ports::Arrival;
use crate::ports::Outcome;
use crate::ports::Ports;
use crate::ports::Query;
use crate::ports::Visit;
use crate::settings::panes::Idle;

/* CONSTANTS */

/// A day, in milliseconds.
const DAY: i64 = 86_400_000;
/// The fewest bytes a document is suggested to be unloaded for.
const LEAST: u64 = 100_000;

/* ENUMERATIONS */

/// The widgets of the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, From)]
pub(crate) enum Id {
    Search(search::Id),
    Select(select::Id),
    About(about::Id),
    Tags(tags::Id),
    /// The map of the spaces.
    Map(map::Id),
    Grid(grid::Id),
    /// The way to the space on view.
    Here(here::Id),
    Arrange(arrange::Id),
    /// The indicator's mark for the screen with this number: search is 0,
    /// a page its number, and the empty one after the last.
    #[from(skip)]
    Screen(usize),
    /// Adds a section to the empty screen, which makes it a page.
    Add,
    /// The indicator itself.
    Indicator,
    /// A key of the keyboard while the name of the page is typed, and all
    /// else on the screen then.
    #[from(skip)]
    Key(Key),
    Rest,
}

/// A card over the library, of which one shows at a time.
enum Over {
    /// What is known of a document or a space.
    About(Opened),
    /// The tags of the documents selected.
    Tags(Tags),
    /// The map of the spaces: over the library, or over anything else.
    Map(Map),
}

/// What ends a multiselect.
#[derive(Clone, Copy)]
enum Deed {
    /// All its toggles say.
    Toggles,
    Delete,
    /// The same as they say, and going to the space with this id.
    Move(u16),
}

/// What a section can show.
enum Item<'a> {
    Doc(DocID, &'a Meta),
    Space(Within<'a>),
}

/* API STRUCTURES */

/// The documents in the library.
pub(crate) struct Shelf {
    previews: HashMap<DocID, Preview>,
    catalog: Catalog,
    select: Option<Selection>,
    failed: HashSet<DocID>,
    /// Whether a document is waited for, which the foot of the screen says.
    pub(crate) awaits: bool,
    /// The card over it, while one is open.
    over: Option<Over>,
    undo: Option<Undo>,
    search: Search,
    screen: usize,
    arranging: Option<Arranging>,
    moving: Option<usize>,
    /// The typing of what the page on view is called, while it is.
    naming: Option<Typing>,
    /// How the space on view is divided.
    pages: Pages,
    here: Here,
}

/* STRUCTURES */

/// A document's preview, at the grid's size and at a search result's, and
/// what shows of it in a folder, by how many are before it there.
struct Preview {
    tops: [OnceCell<Option<Picture>>; folder::MOST],
    mini: Option<Picture>,
    full: Picture,
}

/// What Undo restores once a multiselect ended: the selection with its
/// toggles, the entries as they were before the batch, the spaces, if they or
/// what is in them changed, and the documents deleted or unloaded only once
/// Undo is gone.
struct Undo {
    before: Vec<(DocID, Meta)>,
    /// Before, and after.
    spaces: Option<[Spaces; 2]>,
    selection: Selection,
    unloaded: Vec<DocID>,
    deleted: Vec<DocID>,
    summary: String,
    batch: Batch,
}

/* IMPLEMENTATIONS */

impl Item<'_> {
    fn thing(&self) -> Thing {
        match self {
            Item::Space(within) => Thing::Space(within.space.id),
            Item::Doc(doc, _) => Thing::Doc(*doc),
        }
    }

    fn title(&self) -> &str {
        match self {
            Item::Space(within) => &within.space.name,
            Item::Doc(_, meta) => &meta.title,
        }
    }

    /// When it was created, or of a space the last of what is in it.
    fn created(&self) -> Option<Stamp> {
        match self {
            Item::Space(within) => within.created,
            Item::Doc(_, meta) => Some(meta.created),
        }
    }
}

impl Preview {
    /// The preview `full`, with its copy for search results, each with the
    /// corners of its frame.
    fn of(full: Picture) -> Self {
        let (w, h) = search::MINI;
        let mini = full
            .shrunk(w as u32, h as u32)
            .and_then(|mini| mini.rounded(RADIUS_S));
        let full = full
            .rounded(RADIUS_M)
            .unwrap_or(full);
        let tops = Default::default();
        Self { tops, mini, full }
    }

    /// What shows of it in a folder, with `n` before it.
    fn sheet(&self, n: usize) -> Option<Picture> {
        let cut = || {
            self.full
                .top(folder::sheet(n), RADIUS_M)
        };
        self.tops
            .get(n)?
            .get_or_init(cut)
            .clone()
    }
}

impl Shelf {
    /// Takes the server as in reach, or not.
    pub(crate) fn link(&mut self, online: bool) {
        self.search.link(online);
    }

    /// Takes what a search of content for what is `sought` found; whether it
    /// is the one shown.
    pub(crate) fn found(&mut self, sought: &Sought, hits: Hits) -> bool {
        self.search.found(sought, hits) && self.screen == 0
    }

    /// Every document in the catalog, hidden or not.
    pub(crate) fn docs(&self) -> Vec<DocID> {
        self.catalog
            .recent()
            .iter()
            .chain(self.catalog.hidden())
            .map(|(doc, _)| *doc)
            .collect()
    }

    /// The library of `catalog`, with no previews drawn yet.
    pub(crate) fn new(catalog: Vec<(DocID, Meta)>) -> Self {
        Self {
            previews: HashMap::new(),
            select: None,
            failed: HashSet::new(),
            awaits: false,
            search: Search::default(),
            over: None,
            undo: None,
            screen: 1,
            catalog: Catalog::new(catalog),
            pages: Pages::default(),
            here: Here::default(),
            arranging: None,
            moving: None,
            naming: None,
        }
    }

    /// Has the library have the spaces `profile` does, each divided as it says
    /// from now on. If the space on view is one no longer, the one around it
    /// is; one that is gone is selected no more, and has no card.
    pub(crate) fn learn(&mut self, profile: &Profile) {
        let shown = (self.screen, &self.pages);
        if let Some(left) = self.here.learn(profile, shown) {
            self.screen = left.screen.min(left.pages.count());
            self.pages = left.pages;
        }
        self.check();
    }

    /// Has `profile` have the spaces there are, and say how the one on view
    /// is divided.
    pub(crate) fn keep(&mut self, profile: &mut Profile) {
        profile.put(Piece::Spaces(self.here.spaces.clone()));
        profile.divide(self.here.id, self.pages.kept());
        self.learn(profile);
    }

    /// Files `doc` in the space `id`, or the one around it, if that is there
    /// no more.
    pub(crate) fn lodge(&mut self, doc: DocID, id: u16) {
        let near = self.here.spaces.near(id);
        self.here.spaces.file(doc, near);
    }

    /// The pages of the space on view.
    #[cfg(test)]
    pub(crate) fn pages(&self) -> Vec<Page> {
        self.pages.kept()
    }

    /// The space on view.
    pub(crate) fn here(&self) -> u16 {
        self.here.id
    }

    /// Goes to the space around the one on view, unless that is home or a
    /// multiselect holds the screen; whether it did.
    pub(crate) fn up(&mut self, size: (i32, i32)) -> bool {
        let around = self
            .here
            .around()
            .filter(|_| !self.selecting() && self.over.is_none());
        around
            .inspect(|id| self.climb(*id, size))
            .is_some()
    }

    /// Opens the map of the spaces on a `size` screen, or closes it. From
    /// `elsewhere`, a space that is not the library's but of what is on view
    /// in its place, it is for the person to go to another. Over the library
    /// it is that too, or for what is selected there to be moved, but not
    /// over another card.
    pub(crate) fn chart(&mut self, elsewhere: Option<u16>, size: (i32, i32)) {
        let own = elsewhere.is_none();
        match &self.over {
            Some(Over::Map(_)) => return self.over = None,
            Some(Over::About(_)) if own => return,
            _ => {},
        }
        self.rest();
        let at = elsewhere.unwrap_or(self.here.id);
        let select = self.select.as_ref();
        let map = match select.filter(|_| own) {
            None => Map::new(Some(at)),
            Some(select) => {
                let moving = select.spaces().collect();
                Map::new(self.together(select)).moving(moving)
            },
        };
        let map = map.sought(&self.stock_of(), size);
        self.over = Some(Over::Map(map));
    }

    /// Goes to the space `id`, wherever it is: to its first page, or, if it
    /// is around the one on view, to where it was left. A card left open is
    /// closed.
    pub(crate) fn enter(&mut self, id: u16) {
        self.over = None;
        self.rest();
        let pages = mem::take(&mut self.pages);
        let screen = self
            .screen
            .clamp(1, pages.count().max(1));
        let left = self
            .here
            .enter(id, (screen, pages));
        self.screen = left.screen;
        self.pages = left.pages;
    }

    /// Makes a space in the one on view, and shows it there, on a `size`
    /// screen; Undo takes it back. Returns whether there can be one more.
    pub(crate) fn make(&mut self, size: (i32, i32)) -> bool {
        self.rest();
        let before = self.here.spaces.clone();
        let Some(new) = self.fresh() else {
            return false;
        };
        let name = self.here.spaces.name(new);
        self.undo = Some(Undo {
            summary: format!("\u{201c}{name}\u{201d} made"),
            selection: Selection::default(),
            spaces: Some([before, self.here.spaces.clone()]),
            unloaded: Vec::new(),
            deleted: Vec::new(),
            before: Vec::new(),
            batch: Batch::default(),
        });
        self.reveal(new, size);
        true
    }

    /// Shows documents again, if the library was being arranged, closes the
    /// map, lets go of a page in hand, and ends the naming of one.
    pub(crate) fn settle(&mut self) {
        self.named();
        self.arranging = None;
        self.over
            .take_if(|over| matches!(over, Over::Map(_)));
        self.moving = None;
    }

    /// The links other documents hold to `doc`, each with the document
    /// holding it.
    pub(crate) fn arrivals(&self, doc: DocID) -> Vec<Arrival> {
        self.catalog.arrivals(doc)
    }

    /// The catalog entry of `doc`, hidden or not.
    pub(crate) fn filed(&self, doc: DocID) -> Option<Meta> {
        self.catalog.get(doc).cloned()
    }

    /// The documents opened last, latest first, `most` of them at most: of
    /// those that are not hidden and are on the tablet, without `here`.
    pub(crate) fn recent(
        &self,
        here: Option<DocID>,
        most: usize,
    ) -> Vec<Visit> {
        let (width, height) = (COVER.0 as u32, COVER.1 as u32);
        self.catalog
            .recent()
            .iter()
            .filter(|(doc, meta)| {
                Some(*doc) != here && meta.home == Home::Device
            })
            .take(most)
            .map(|(doc, _)| Visit {
                mini: self
                    .previews
                    .get(doc)
                    .and_then(|preview| preview.full.shrunk(width, height)),
                doc: *doc,
            })
            .collect()
    }

    /// Files `doc` under `meta`, replacing its old entry, with `picture` as
    /// its preview if there is one. If the person has just deleted it, that
    /// is how it comes back, if they undo that.
    pub(crate) fn file(
        &mut self,
        doc: DocID,
        meta: Meta,
        picture: Option<Picture>,
    ) {
        if let Some(undo) = &mut self.undo
            && undo.deleted.contains(&doc)
        {
            undo.before
                .iter_mut()
                .filter(|(of, _)| *of == doc)
                .for_each(|(_, was)| *was = meta.clone());
            return;
        }
        self.catalog.put(doc, meta);
        if let Some(picture) = picture {
            self.previews
                .insert(doc, Preview::of(picture));
        }
    }

    /// The preview of `doc` the grid shows, if it is drawn.
    #[cfg(test)]
    pub(crate) fn preview(&self, doc: DocID) -> Option<Picture> {
        self.previews
            .get(&doc)
            .map(|preview| preview.full.clone())
    }

    /// Forgets the preview of `doc`, whose content changed away from the
    /// desk, and that it could not be drawn, for the next fill to draw it
    /// again.
    pub(crate) fn stale(&mut self, doc: DocID) {
        self.previews.remove(&doc);
        self.failed.remove(&doc);
    }

    /// Draws the previews missing of what is on view on a `size` screen,
    /// showing what `chosen` says: the first page or screen, or the last one
    /// left.
    pub(crate) fn fill(
        &mut self,
        ports: &Ports,
        size: (i32, i32),
        chosen: &Settings,
    ) {
        let shelves = self
            .pages
            .layout(self.screen, size);
        let (plots, _) = plots(&shelves, size);
        let docs: Vec<DocID> = plots
            .iter()
            .flat_map(|plot| self.tiles(plot))
            .filter_map(|(tile, _)| match tile {
                Tile::Space(nest) => nest
                    .sheets
                    .first()
                    .map(|top| top.0),
                Tile::Doc(card) => Some(card.doc),
            })
            .collect();
        docs.into_iter()
            .for_each(|doc| self.develop(doc, ports, size.0, chosen));
    }

    /// The templates there are, by title: those of sessions apart from all
    /// others.
    pub(crate) fn templates(&self) -> Templates<'_> {
        let (sessions, notes) = self
            .catalog
            .templates()
            .into_iter()
            .map(|(doc, meta)| self.card(doc, meta))
            .partition(|card| card.meta.root == Root::Session);
        Templates { sessions, notes }
    }

    /// The template whose preview to draw next while the picker shows; none
    /// if none is missing.
    pub(crate) fn wanting(&self) -> Option<DocID> {
        self.catalog
            .templates()
            .into_iter()
            .map(|(doc, _)| doc)
            .find(|doc| self.lacks(*doc))
    }

    /// The document whose preview to draw next while there is nothing else
    /// to do, ready for when it comes on view; none if none is missing.
    pub(crate) fn owed(&self) -> Option<DocID> {
        let hidden = self.pages.unhides();
        let all = self.catalog.recent().iter().chain(
            self.catalog
                .hidden()
                .iter()
                .filter(|_| hidden),
        );
        all.map(|(doc, _)| *doc)
            .find(|doc| self.lacks(*doc))
    }

    /// Whether the preview of `doc` is drawn.
    pub(crate) fn drew(&self, doc: DocID) -> bool {
        self.previews.contains_key(&doc)
    }

    /// Whether `doc` has no preview though one could be drawn.
    pub(crate) fn lacks(&self, doc: DocID) -> bool {
        !self.drew(doc) && !self.failed.contains(&doc)
    }

    /// Draws the preview of `doc`, unless there is one or it cannot be, on
    /// a screen `width` wide, as `chosen` in Settings: from its content, or
    /// as kept, if that is on the server alone.
    pub(crate) fn develop(
        &mut self,
        doc: DocID,
        ports: &Ports,
        width: i32,
        chosen: &Settings,
    ) {
        let Some(meta) = self
            .catalog
            .get(doc)
            .filter(|_| self.lacks(doc))
        else {
            return;
        };
        let last = match chosen.thumbs {
            Open::Last => meta.last,
            Open::First => None,
        };
        let picture = match meta.home {
            Home::Server | Home::Wanted => ports.cover(doc),
            Home::Device => ports
                .covering(doc)
                .then(|| sketch(doc, last, ports, (width, chosen.answers)))
                .inspect(|_| ports.covered(doc))
                .flatten(),
        };
        match picture {
            Some(picture) => {
                self.previews
                    .insert(doc, Preview::of(picture));
            },
            None => drop(self.failed.insert(doc)),
        }
    }

    /// Applies a tap on the library's widgets on a `size` screen.
    pub(crate) fn tap(
        &mut self,
        id: Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Outcome {
        if let Some(from) = self.moving.take() {
            return self.trade(from, id);
        }
        if self.naming.is_some() {
            return self.spell(id);
        }
        match id {
            Id::Grid(id) if self.selecting() => {
                match id.thing() {
                    None => return self.chosen(select::Id::Done, ports, size),
                    Some(thing) => self.pick(thing),
                }
                Outcome::Drawn(None)
            },
            Id::Grid(grid::Id::Doc(doc)) => Outcome::Open(doc.into(), None),
            Id::Grid(grid::Id::Space(id)) => {
                self.enter(id);
                Outcome::Drawn(Some(page(size)))
            },
            Id::Here(here::Id::Space(id)) if id != self.here.id => {
                self.climb(id, size);
                Outcome::Drawn(Some(page(size)))
            },
            Id::Here(here::Id::Space(id)) => self.unfold(id),
            Id::Map(id) => self.roam(id, ports, size),
            Id::Select(id) => self.chosen(id, ports, size),
            Id::About(id) => match self.retitle(id, ports) {
                true => Outcome::Shelve(None),
                false => Outcome::Drawn(None),
            },
            Id::Tags(id) if self.arranging.is_some() => {
                self.arrange(arrange::Id::Tag(id), size)
            },
            Id::Tags(id) => {
                self.label(id, size);
                Outcome::Drawn(None)
            },
            Id::Search(id) => match self.search.tap(
                id,
                Stock {
                    spaces: &self.here.spaces,
                    docs: self.catalog.recent(),
                },
            ) {
                Some(Chosen::Doc(doc)) => Outcome::Open(doc.into(), None),
                Some(Chosen::Place(path)) => Outcome::Open(path.into(), None),
                Some(Chosen::Content(sought)) => {
                    ports.query(Query::Search(sought));
                    Outcome::Drawn(None)
                },
                None => Outcome::Drawn(None),
            },
            Id::Screen(n) if n == self.screen && self.arrangeable() => {
                self.call();
                Outcome::Drawn(None)
            },
            Id::Screen(n) => {
                let moved = self.show(n);
                Outcome::Drawn(moved.then_some(page(size)))
            },
            Id::Arrange(arrange::Id::Name) => {
                self.arrange(arrange::Id::Blank, size);
                self.call();
                Outcome::Drawn(None)
            },
            Id::Arrange(id) => self.arrange(id, size),
            Id::Add => {
                self.pages.add();
                self.arranging = Some(Arranging::new(self.catalog.tags()));
                Outcome::Shelve(Some(page(size)))
            },
            Id::Grid(grid::Id::Blank)
            | Id::Here(_)
            | Id::Indicator
            | Id::Key(_)
            | Id::Rest => Outcome::Drawn(None),
        }
    }

    /// Applies a touch held on the library's widgets: on a document or a space,
    /// it starts a multiselect; on the name of a space in the way to the one on
    /// view, it opens its About card; on blank space or a title, arranging the
    /// sections; on a page's number, moving the page, if there are others;
    /// anywhere else it is a tap.
    pub(crate) fn hold(
        &mut self,
        id: Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Outcome {
        self.moving = None;
        if self.naming.is_some() {
            return self.spell(id);
        }
        match id {
            Id::Grid(grid::Id::Blank) if self.arrangeable() => {
                self.forget(ports);
                self.arranging = Some(Arranging::new(self.catalog.tags()));
                Outcome::Drawn(Some(page(size)))
            },
            Id::Grid(id) if !self.selecting() => {
                if let Some(thing) = id.thing() {
                    self.press(thing);
                }
                Outcome::Drawn(None)
            },
            Id::Here(here::Id::Space(id)) => self.unfold(id),
            Id::Screen(n) if self.movable(n) => {
                self.moving = Some(n);
                Outcome::Drawn(None)
            },
            id => self.tap(id, ports, size),
        }
    }

    /// Where the sections a finger going from `from`, now at `to`, resizes
    /// while they are arranged would be, were it let go of there, on a
    /// `size` screen; none if it resizes none.
    pub(crate) fn landing(
        &self,
        (from, to): (Point, Point),
        size: (i32, i32),
    ) -> Vec<Area> {
        let arranging = self
            .arranging
            .as_ref()
            .filter(|_| self.over.is_none() && self.naming.is_none());
        let layout = self
            .pages
            .layout(self.screen, size);
        arranging.map_or(Vec::new(), |arranging| {
            arranging.landing((from, to), &layout, size)
        })
    }

    /// Applies a drag from `from` to `to` on a `size` screen: across, it
    /// turns screens; along, it scrolls what it started on, a section
    /// repainted whole and the search results as their rows change. While
    /// the sections are arranged, it moves the separator it started on.
    pub(crate) fn drag(
        &mut self,
        (from, to): (Point, Point),
        size: (i32, i32),
    ) -> Outcome {
        let next = to.x < from.x || to.y < from.y;
        if self.named() {
            return Outcome::Shelve(None);
        }
        if let Some(mut over) = self.over.take() {
            match &mut over {
                Over::Map(map) => {
                    map.tap(map::Id::Turn(next), &self.stock_of(), size);
                },
                Over::Tags(tags) => tags.turn(next, size),
                Over::About(_) => {},
            }
            self.over = Some(over);
            return Outcome::Drawn(None);
        }
        if let Some(arranging) = &mut self.arranging {
            let layout = self
                .pages
                .layout(self.screen, size);
            let mut shelves = layout.into_owned();
            if !arranging.drag((from, to), &mut shelves, size) {
                return Outcome::Drawn(None);
            }
            self.pages
                .divide(self.screen, size, shelves);
            return Outcome::Shelve(Some(page(size)));
        }
        self.moving = None;
        if from.gap(to) < SLIP {
            return Outcome::Drawn(None);
        }
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        if dy.abs() <= dx.abs() {
            let moved = self.turn(dx < 0);
            return Outcome::Drawn(moved.then_some(page(size)));
        }
        if self.screen == 0 {
            let stock = Stock {
                spaces: &self.here.spaces,
                docs: self.catalog.recent(),
            };
            self.search.scroll(dy, stock, size);
            return Outcome::Drawn(None);
        }
        let area = self.scroll(from, dy, size);
        Outcome::Drawn(area.map(|area| (area, Class::Page)))
    }

    /// Shows screen `n`, if there is one and no multiselect holds the
    /// screen; coming to search raises the keyboard. Returns whether it
    /// changed.
    fn show(&mut self, n: usize) -> bool {
        let there = n < self.screens();
        let moved = there && n != self.screen && self.select.is_none();
        if moved {
            self.screen = n;
            match n {
                0 => self.search.begin(self.here.id),
                _ => self.search.rest(),
            }
        }
        moved
    }

    /// Shows the next screen, or the one before. Returns whether it
    /// changed.
    fn turn(&mut self, next: bool) -> bool {
        let n = match next {
            true => self.screen + 1,
            false => self.screen.wrapping_sub(1),
        };
        self.show(n)
    }

    /// Scrolls the section under `from` on a `size` screen by a drag `dy`
    /// pixels down, by whole rows, at least one, as far as the last: where
    /// it is, if it moved.
    pub(crate) fn scroll(
        &mut self,
        from: Point,
        dy: i32,
        size: (i32, i32),
    ) -> Option<Area> {
        let shelves = self
            .pages
            .layout(self.screen, size);
        let (plots, _) = plots(&shelves, size);
        let plot = plots
            .iter()
            .find(|plot| plot.area.contains(from))?;
        let (grid, count) = self.laid(plot);
        let before = self.first(plot, (&grid, count));
        let row = grid.dragged(before, dy, count);
        let (spot, area) = (plot.spot, plot.area);
        self.pages
            .scroll(self.screen, spot, grid.start(row));
        (row != before).then_some(area)
    }

    /// Forgets every preview, to draw them afresh.
    pub(crate) fn redraw(&mut self) {
        self.previews.clear();
        self.failed.clear();
    }

    /// Whether a multiselect is in progress.
    pub(crate) fn selecting(&self) -> bool {
        self.select.is_some()
    }

    /// Whether the map of the spaces is open.
    pub(crate) fn charted(&self) -> bool {
        matches!(self.over, Some(Over::Map(_)))
    }

    /// Whether Done can still be undone.
    pub(crate) fn undoable(&self) -> bool {
        self.undo.is_some()
    }

    /// Starts a multiselect with `thing`, unless one is in progress.
    pub(crate) fn press(&mut self, thing: Thing) {
        if self.there(thing) && self.select.is_none() {
            self.select = Some(Selection::new(thing, &self.catalog));
        }
    }

    /// Selects or deselects `thing`, ending the multiselect once nothing is
    /// selected.
    pub(crate) fn pick(&mut self, thing: Thing) {
        if !self.there(thing) {
            return;
        }
        if let Some(select) = &mut self.select {
            select.flip(thing, &self.catalog);
        }
        self.select
            .take_if(|select| select.empty());
    }

    /// Applies a tap on the multiselect bar or on Undo. Returns whether there
    /// are other spaces for it, or something else in them.
    pub(crate) fn choose(&mut self, id: select::Id, ports: &Ports) -> bool {
        match id {
            select::Id::Toggle(action) => {
                if let Some(selection) = self.select.as_mut() {
                    selection.tap(action);
                }
            },
            select::Id::About => {
                let select = self.select.as_ref();
                let open = select.and_then(Selection::single);
                self.over = open.map(|of| Over::About(Opened::new(of)));
            },
            select::Id::Tags => {
                let select = self.select.as_ref();
                let tags = select.map(|select| select.tags(&self.catalog));
                self.over = tags.map(|tags| Over::Tags(Tags::new(tags, true)));
            },
            select::Id::Done => {
                let spaces = self.here.spaces.clone();
                return self.apply(ports, (Deed::Toggles, spaces));
            },
            select::Id::Delete => {
                let spaces = self.here.spaces.clone();
                return self.apply(ports, (Deed::Delete, spaces));
            },
            select::Id::Undo => return self.revert(ports),
            select::Id::Count
            | select::Id::Space
            | select::Id::Move
            | select::Id::Bar => {},
        }
        false
    }

    /// Gives what the About card is of the title typed over its own, if one
    /// is. Returns whether it is a space.
    pub(crate) fn name(&mut self, ports: &Ports) -> bool {
        let Some(Over::About(open)) = &mut self.over else {
            return false;
        };
        let (of, Some(title)) = (open.of, open.naming.named()) else {
            return false;
        };
        let doc = match of {
            Thing::Doc(doc) => doc,
            Thing::Space(id) => {
                let spaces = &mut self.here.spaces;
                let within = spaces
                    .get(id)
                    .map_or(HOME, |space| space.within);
                let name = spaces.called(id, &title, within);
                spaces.seat(id, &name, within);
                return true;
            },
        };
        let meta = self.catalog.get(doc);
        if meta.is_some_and(|meta| meta.title != title) {
            self.catalog
                .change(&[doc], |meta| meta.title = title.clone());
            let title = Change::Fact(Fact::Title(title));
            ports.change(doc, vec![title]);
        }
        false
    }

    /// Makes `changes` to the entry of `doc` as the library shows it, if it
    /// is one of its documents.
    pub(crate) fn amend(&mut self, doc: DocID, changes: &[Change]) {
        self.catalog
            .change(&[doc], |meta| {
                changes
                    .iter()
                    .for_each(|change| meta.apply(change));
            });
    }

    /// How many documents the grid shows.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> usize {
        self.catalog.recent().len()
    }

    /// Whether the content of `doc` is on the server alone.
    pub(crate) fn away(&self, doc: DocID) -> bool {
        self.catalog
            .get(doc)
            .is_some_and(|meta| meta.home != Home::Device)
    }

    /// Whether the keyboard of the search screen is up.
    pub(crate) fn typing(&self) -> bool {
        self.screen == 0 && self.search.typing()
    }

    /// How many documents have their content on the server alone.
    pub(crate) fn unloaded(&self) -> usize {
        self.docs()
            .into_iter()
            .filter(|doc| self.away(*doc))
            .count()
    }

    /// Takes the content of `docs` as being at `home`.
    pub(crate) fn house(&mut self, docs: &[DocID], home: Home) {
        self.catalog
            .change(docs, |meta| meta.home = home);
        docs.iter().for_each(|doc| {
            self.failed.remove(doc);
        });
        if let Some(selection) = &mut self.select {
            selection.refresh(&self.catalog);
        }
    }

    /// Has `docs`, whose content is on the server alone, come back once that
    /// is in reach, if `wanted`, or stay there.
    pub(crate) fn want(&mut self, docs: &[DocID], wanted: bool, ports: &Ports) {
        docs.iter()
            .for_each(|doc| ports.want(*doc, wanted));
        let home = if wanted { Home::Wanted } else { Home::Server };
        self.house(docs, home);
    }

    /// Unloads `docs`, keeping their previews. Returns those it could: the
    /// server may have yet to take some of the others.
    pub(crate) fn unload(
        &mut self,
        docs: &[DocID],
        ports: &Ports,
    ) -> Vec<DocID> {
        let cover = |doc| {
            let preview = self.previews.get(doc)?;
            preview
                .full
                .pixmap()
                .encode_png()
                .ok()
        };
        let covers = docs
            .iter()
            .map(|doc| (*doc, cover(doc)))
            .collect();
        let gone = ports.unload(covers);
        self.house(docs, Home::Device);
        self.house(&gone, Home::Server);
        gone
    }

    /// The documents unloading would free most of the room taken for
    /// nothing, with the bytes each would free, as `spare` says: first the
    /// one that frees most times the days it was left unopened before `now`.
    /// The one open, `but`, and those that would free next to nothing are
    /// left out.
    pub(crate) fn idle(
        &self,
        spare: &HashMap<DocID, Option<u64>>,
        but: Option<DocID>,
        now: Stamp,
    ) -> Vec<(DocID, u64)> {
        let mut idle: Vec<(i128, DocID, u64)> = spare
            .iter()
            .filter_map(|(doc, freed)| Some((doc, freed.as_ref()?)))
            .filter(|(doc, freed)| **freed >= LEAST && Some(**doc) != but)
            .filter_map(|(doc, freed)| {
                let meta = self.catalog.get(*doc)?;
                let left = (now.0 - meta.opened.0).max(0) / DAY + 1;
                let rank = i128::from(*freed) * i128::from(left);
                Some((rank, *doc, *freed))
            })
            .collect();
        idle.sort_by_key(|(rank, doc, _)| (Reverse(*rank), *doc));
        idle.into_iter()
            .map(|(_, doc, freed)| (doc, freed))
            .collect()
    }

    /// What there is to say of each of `spare`, the bytes of which unloading
    /// would free, or has.
    pub(crate) fn freeing(&self, spare: &[(DocID, u64)]) -> Vec<Idle> {
        let told = |(doc, freed): &(DocID, u64)| {
            let meta = self.catalog.get(*doc)?;
            Some(Idle {
                title: meta.title.clone(),
                facts: about::idle(meta),
                home: meta.home,
                freed: *freed,
                doc: *doc,
            })
        };
        spare
            .iter()
            .filter_map(told)
            .collect()
    }

    /// Lets go of Undo, deleting and unloading for good what Done did.
    /// Returns the documents deleted, and those unloaded.
    pub(crate) fn forget(&mut self, ports: &Ports) -> (Vec<DocID>, Vec<DocID>) {
        let Some(undo) = self.undo.take() else {
            return Default::default();
        };
        let unloaded = match &undo.unloaded[..] {
            [] => Vec::new(),
            docs => self.unload(docs, ports),
        };
        undo.deleted
            .iter()
            .for_each(|doc| {
                self.previews.remove(doc);
                ports.delete(*doc);
            });
        (undo.deleted, unloaded)
    }

    /// Takes `doc`, deleted elsewhere, out of the library: out of what is
    /// chosen and of what Undo would bring back, too.
    pub(crate) fn lose(&mut self, doc: DocID) {
        self.catalog.remove(doc);
        self.stale(doc);
        self.check();
        if let Some(undo) = &mut self.undo {
            undo.selection
                .keep(|thing| thing != Thing::Doc(doc), &self.catalog);
            undo.before
                .retain(|(of, _)| *of != doc);
            undo.unloaded
                .retain(|of| *of != doc);
            undo.deleted
                .retain(|of| *of != doc);
        }
        self.undo
            .take_if(|undo| undo.selection.empty() && undo.spaces.is_none());
    }

    /// Adds the current screen, then the multiselect bar, Undo, or the
    /// screen indicator, on a `size` screen.
    pub(crate) fn view(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        match self.screen {
            0 => {
                let minis = |doc| {
                    self.previews
                        .get(&doc)?
                        .mini
                        .clone()
                };
                scene.nest(|scene| {
                    let stock = Stock {
                        spaces: &self.here.spaces,
                        docs: self.catalog.recent(),
                    };
                    self.search
                        .view(scene, size, stock, minis)
                });
            },
            n if n > self.pages.count() => blank(scene, size),
            n => match &self.arranging {
                Some(arranging) => {
                    let shelves = self.pages.layout(n, size);
                    let number = number(n);
                    let stand = Stand {
                        name: (self.pages.name(n), &number),
                        ..Stand::of(
                            self.pages.owns(n, size),
                            size.0 > size.1,
                            self.pages.count() > 1,
                        )
                    };
                    scene.nest(|scene| {
                        arranging.view(scene, (&shelves, stand), size)
                    });
                    self.typed(scene, size);
                    return;
                },
                None => self.grid(scene, size),
            },
        }
        let live = !self.selecting();
        scene.nest(|scene| self.here.view(scene, size.0, live));
        let busy = self.typing()
            || self.awaits
            || self.select.is_some()
            || self.over.is_some();
        if let Some(Over::About(open)) = &self.over
            && let Some(about) = self.card_of(open.of)
        {
            scene.nest(|scene| about::view(scene, size, (&about, open)));
        } else if let Some(selection) = &self.select
            && !self.charted()
        {
            scene.nest(|scene| select::bar(scene, size, selection));
        }
        if let Some(Over::Tags(tags)) = &self.over {
            scene.nest(|scene| tags.view(scene, size));
        }
        if let Some(undo) = &self.undo {
            scene.nest(|scene| select::undo(scene, size, &undo.summary));
        } else if !busy {
            let bar = Bar {
                moving: self.moving,
                screen: self.screen,
                pages: &self.pages,
            };
            bar.view(scene, size);
        }
        self.typed(scene, size);
    }

    /// Adds the map of the spaces on a `size` screen, if it is open.
    pub(crate) fn overlay(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        if let Some(Over::Map(map)) = &self.over {
            let stock = self.stock_of();
            scene.nest(|scene| map.view(scene, &stock, size));
        }
    }
}

/* Utilities for Shelf */

impl Shelf {
    /// How many screens there are.
    fn screens(&self) -> usize {
        1 + self.pages.count() + usize::from(self.pages.grows())
    }

    /// Whether what shows is a page whose sections may be arranged.
    fn arrangeable(&self) -> bool {
        self.screen <= self.pages.count() && !self.selecting()
    }

    /// Whether screen `n` is a page that may trade places with another.
    fn movable(&self, n: usize) -> bool {
        let count = self.pages.count();
        count > 1 && (1..=count).contains(&n)
    }

    /// Has page `from` trade places with the one whose number was tapped,
    /// if `id` is that; the page that shows stays the one that shows.
    fn trade(&mut self, from: usize, id: Id) -> Outcome {
        let to = match id {
            Id::Screen(n) if n != from && self.movable(n) => n,
            _ => return Outcome::Drawn(None),
        };
        self.pages.swap(from, to);
        self.screen = match self.screen {
            shown if shown == from => to,
            shown if shown == to => from,
            shown => shown,
        };
        Outcome::Shelve(None)
    }

    /// Has the name of the page on view typed.
    fn call(&mut self) {
        let mut typing = Typing::within(NAME);
        typing.open(false);
        self.naming = Some(typing);
    }

    /// Applies a tap on widget `id` while the page on view is being named: a
    /// key to the name, which is the page's from then on, and one on all else
    /// ends the naming.
    fn spell(&mut self, id: Id) -> Outcome {
        let (Some(typing), Id::Key(key)) = (&mut self.naming, id) else {
            self.named();
            return Outcome::Shelve(None);
        };
        let mut name = self
            .pages
            .name(self.screen)
            .to_owned();
        let typed = typing.press(key, &mut name);
        self.pages
            .rename(self.screen, name);
        match typed {
            Typed::Nothing => return Outcome::Drawn(None),
            Typed::Done => drop(self.named()),
            Typed::Changed => {},
        }
        Outcome::Shelve(None)
    }

    /// Ends the naming of the page on view, if it is being named, without
    /// what is blank around the name. Returns whether it was.
    fn named(&mut self) -> bool {
        let naming = self.naming.take().is_some();
        if naming {
            let name = self
                .pages
                .name(self.screen)
                .trim()
                .to_owned();
            self.pages
                .rename(self.screen, name);
        }
        naming
    }

    /// Adds the name of the page on view as it is typed, with the keyboard, on
    /// a `size` screen, all of which is then for that alone.
    fn typed(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        let Some(typing) = &self.naming else {
            return;
        };
        scene.target(Id::Rest, Area::sized(0, 0, size.0, size.1));
        let number = number(self.screen);
        let words = (self.pages.name(self.screen), &*number);
        field(scene, (typing, size), words, (Id::Rest, Id::Key));
    }

    /// Which screen of the library shows.
    pub(crate) fn screen(&self) -> usize {
        self.screen
    }

    /// Goes to the space `id`, around the one on view, on a `size` screen: as
    /// it was left, or, if the person did not come through it, where it shows
    /// the space that leads to the one they were in.
    fn climb(&mut self, id: u16, size: (i32, i32)) {
        self.rest();
        let (pages, next) = match self.here.climb(id) {
            Ok(left) => {
                self.screen = left.screen;
                self.pages = left.pages;
                return;
            },
            Err(back) => back,
        };
        self.pages = pages;
        self.reveal(next, size);
    }

    /// Shows the space `id`, right within the one on view, if a section of that
    /// has it, on a `size` screen: one of the page on view before any other.
    fn reveal(&mut self, id: u16, size: (i32, i32)) {
        let sideways = sideways(size);
        let Some((n, spot)) = self
            .pages
            .housing(self.screen, sideways)
        else {
            return;
        };
        self.screen = n;
        let shelves = self.pages.layout(n, size);
        let (plots, _) = plots(&shelves, size);
        let first = plots
            .iter()
            .find(|plot| plot.spot == spot)
            .and_then(|plot| {
                let at = self
                    .stock(plot.section)
                    .iter()
                    .position(|item| item.thing() == Thing::Space(id))?;
                let grid = Grid::of(plot);
                Some(grid.start(grid.row(at)))
            });
        self.pages
            .scroll(n, spot, first.unwrap_or_default());
    }

    /// Lets go of what is under way in the space on view, for another to be.
    fn rest(&mut self) {
        self.settle();
        self.search.rest();
    }

    /// The spaces right within the one on view, and what is in each.
    fn nested(&self) -> Vec<Within<'_>> {
        let recent = self.catalog.recent().iter();
        self.here
            .within(recent.map(|(doc, meta)| (*doc, meta.created)))
    }

    fn grid(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        let screen = Area::sized(0, 0, size.0, size.1);
        scene.target(grid::Id::Blank.into(), screen);
        let shelves = self
            .pages
            .layout(self.screen, size);
        let (plots, bars) = plots(&shelves, size);
        plots.iter().for_each(|plot| {
            let tiles = self.tiles(plot);
            let whole = plots.len() == 1;
            scene.nest(|scene| grid::view(scene, plot, &tiles, whole));
        });
        bars.iter().for_each(|bar| {
            let line = Look::fill(LINE_DEFAULT, 0.0);
            scene.push(grid::Id::Blank.into(), bar.area, line);
        });
    }

    /// Applies a tap on the About card: typing goes on until a tap that is
    /// neither a key nor the title. Returns whether a space is called
    /// something else for it.
    fn retitle(&mut self, id: about::Id, ports: &Ports) -> bool {
        let title = match &self.over {
            Some(Over::About(open)) => self.card_of(open.of),
            _ => None,
        }
        .map(|about| about.title);
        let (Some(Over::About(open)), Some(title)) = (&mut self.over, title)
        else {
            self.over = None;
            return false;
        };
        let renamed = match id {
            about::Id::Title => {
                open.naming.begin(&title);
                false
            },
            about::Id::Key(key) if open.naming.press(key) => false,
            _ => self.name(ports),
        };
        if matches!(id, about::Id::Close | about::Id::Outside) {
            self.over = None;
        }
        renamed
    }

    /// Applies a tap on the card of tags, on a `size` screen: what it says
    /// the documents selected are to have waits for Done with the toggles.
    fn label(&mut self, id: tags::Id, size: (i32, i32)) {
        let (Some(Over::Tags(card)), Some(select)) =
            (&mut self.over, &mut self.select)
        else {
            return;
        };
        match card.tap(id, size) {
            tags::Upshot::Tag(tag, on) => {
                select.tag(tag, on, &self.catalog);
            },
            tags::Upshot::Closed => self.over = None,
            tags::Upshot::Drawn => {},
        }
    }

    /// Applies a tap on the multiselect bar or on Undo, on a `size` screen, as
    /// the app is to know of it.
    fn chosen(
        &mut self,
        id: select::Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Outcome {
        let sorted = match id {
            select::Id::Space => {
                let before = self.here.spaces.clone();
                let new = self.fresh();
                let deed = new.map_or(Deed::Toggles, Deed::Move);
                let sorted = self.apply(ports, (deed, before));
                if let Some(new) = new {
                    self.reveal(new, size);
                }
                sorted
            },
            select::Id::Move => {
                self.chart(None, size);
                false
            },
            id => self.choose(id, ports),
        };
        match sorted {
            false => Outcome::Drawn(None),
            true => Outcome::Shelve(None),
        }
    }

    /// Whether `thing` is in the library.
    fn there(&self, thing: Thing) -> bool {
        match thing {
            Thing::Space(id) => {
                id == HOME || self.here.spaces.get(id).is_some()
            },
            Thing::Doc(doc) => self.catalog.get(doc).is_some(),
        }
    }

    /// Lets go of what is not in the library any more: it is selected no
    /// longer, and its card closes.
    fn check(&mut self) {
        let over = self.over.take();
        self.over = over.filter(|over| match over {
            Over::Tags(_) | Over::Map(_) => true,
            Over::About(open) => self.there(open.of),
        });
        let Some(mut select) = self.select.take() else {
            return;
        };
        select.keep(|thing| self.there(thing), &self.catalog);
        self.select = Some(select).filter(|select| !select.empty());
        if self.select.is_none() {
            self.over = None;
        }
    }

    /// The space all of `select` is right in, if there is one.
    fn together(&self, select: &Selection) -> Option<u16> {
        let spaces = &self.here.spaces;
        let docs = select
            .docs()
            .map(|doc| spaces.at(&doc));
        let within = select
            .spaces()
            .map(|id| spaces.around(id));
        let mut at = docs.chain(within);
        let first = at.next();
        first.filter(|_| at.all(|at| Some(at) == first))
    }

    /// The spaces, and how many documents are in each, or deeper.
    fn stock_of(&self) -> map::Stock<'_> {
        let recent = self.catalog.recent().iter();
        let spaces = &self.here.spaces;
        map::Stock {
            counts: spaces.counts(recent.map(|(doc, _)| *doc)),
            spaces,
        }
    }

    /// How much is in the space `id`: how many documents, and spaces if any.
    fn held(&self, id: u16) -> Vec<Line> {
        let docs = self
            .stock_of()
            .counts
            .get(&id)
            .copied()
            .unwrap_or_default();
        let spaces = self.here.spaces.below(id).len() - 1;
        [("Documents", docs), ("Spaces", spaces)]
            .into_iter()
            .filter(|(name, count)| *name == "Documents" || *count > 0)
            .map(|(name, count)| (name, count.to_string()))
            .collect()
    }

    /// Opens the About card of the space `id`.
    fn unfold(&mut self, id: u16) -> Outcome {
        self.over = Some(Over::About(Opened::new(Thing::Space(id))));
        Outcome::Drawn(None)
    }

    /// Applies a tap on the map, on a `size` screen: the space tapped is where
    /// what is selected goes, if anything is, or the person.
    fn roam(
        &mut self,
        id: map::Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Outcome {
        let map = |over: &mut Over| matches!(over, Over::Map(_));
        let Some(Over::Map(mut map)) = self.over.take_if(map) else {
            return Outcome::Drawn(None);
        };
        let moves = map.moves();
        let all = self
            .select
            .as_ref()
            .filter(|_| moves);
        let there = all.and_then(|select| self.together(select));
        match map.tap(id, &self.stock_of(), size) {
            map::Upshot::Chosen(to) if there == Some(to) => {
                Outcome::Drawn(None)
            },
            map::Upshot::Chosen(to) if moves => {
                let spaces = self.here.spaces.clone();
                match self.apply(ports, (Deed::Move(to), spaces)) {
                    true => Outcome::Shelve(None),
                    false => Outcome::Drawn(None),
                }
            },
            map::Upshot::Chosen(to) => Outcome::Enter(to),
            map::Upshot::Closed => Outcome::Drawn(None),
            map::Upshot::Drawn => {
                self.over = Some(Over::Map(map));
                Outcome::Drawn(None)
            },
        }
    }

    /// Makes a space in the one on view, if there can be one more: its id.
    fn fresh(&mut self) -> Option<u16> {
        let new = self.here.vacant?;
        let within = self.here.id;
        let spaces = &mut self.here.spaces;
        let name = spaces.called(new, "New space", within);
        spaces.seat(new, &name, within);
        Some(new)
    }

    /// Puts all of `selection` in the space `to`.
    fn sort(&mut self, selection: &Selection, to: u16) {
        selection
            .docs()
            .for_each(|doc| self.lodge(doc, to));
        let spaces = &mut self.here.spaces;
        selection.spaces().for_each(|id| {
            if spaces.around(id) != to {
                let name = spaces.name(id).to_owned();
                let name = spaces.called(id, &name, to);
                spaces.seat(id, &name, to);
            }
        });
    }

    /// Does away with the spaces of `selection`: what is to be said of what
    /// was in them, which is in the one around.
    fn dissolve(&mut self, selection: &Selection) -> Option<String> {
        let counts = self.stock_of().counts;
        let held: usize = selection
            .spaces()
            .filter_map(|id| counts.get(&id))
            .sum();
        let around = self
            .together(selection)
            .unwrap_or(HOME);
        selection
            .spaces()
            .for_each(|id| self.here.spaces.remove(id));
        let name = self.here.spaces.name(around);
        (held > 0).then(|| {
            let held = select::counted(held);
            format!("{held} now in \u{201c}{name}\u{201d}")
        })
    }

    /// What is in `selection`, in words: by its name, if it is one space.
    fn called(&self, selection: &Selection) -> String {
        if let Some(Thing::Space(id)) = selection.single() {
            let name = self.here.spaces.name(id);
            return format!("\u{201c}{name}\u{201d}");
        }
        let (docs, spaces) = (
            selection.docs().count(),
            selection.spaces().count(),
        );
        let spaces = match spaces {
            0 => return select::counted(docs),
            1 => "1 space".to_owned(),
            n => format!("{n} spaces"),
        };
        match docs {
            0 => spaces,
            docs => format!("{} and {spaces}", select::counted(docs)),
        }
    }

    /// Ends the multiselect, doing `deed`; what was done can be undone, if
    /// anything was. The spaces were as `spaces` says. Returns whether they,
    /// or what is in them, are otherwise now.
    fn apply(&mut self, ports: &Ports, (deed, spaces): (Deed, Spaces)) -> bool {
        let Some(selection) = self.select.take() else {
            return false;
        };
        self.over = None;
        let what = self.called(&selection);
        let folders = selection.spaces().next().is_some();
        let batch = match deed {
            Deed::Toggles => selection.batch(),
            Deed::Delete => Batch {
                delete: true,
                ..Batch::default()
            },
            Deed::Move(to) => Batch {
                space: Some(
                    self.here
                        .spaces
                        .name(to)
                        .to_owned(),
                ),
                ..selection.batch()
            },
        };
        if batch == Batch::default() {
            return false;
        }
        let chosen: Vec<DocID> = selection.docs().collect();
        let before = self
            .catalog
            .change(&chosen, |meta| {
                meta.hidden = batch.hide.unwrap_or(meta.hidden);
                meta.locked = batch.lock.unwrap_or(meta.locked);
                batch
                    .tags
                    .iter()
                    .for_each(|(tag, on)| {
                        let has = meta.work.tagged(tag).is_some();
                        if has != *on {
                            let tag = Fact::Tag(tag.clone(), *on);
                            meta.apply(&Change::Fact(tag));
                        }
                    });
            });
        let deleted = match batch.delete {
            true => chosen.clone(),
            false => Vec::new(),
        };
        deleted
            .iter()
            .for_each(|doc| self.catalog.remove(*doc));
        chosen
            .iter()
            .filter_map(|doc| Some((*doc, self.catalog.get(*doc)?)))
            .map(|(doc, meta)| (doc, flags(meta, &batch)))
            .filter(|(_, changes)| !changes.is_empty())
            .for_each(|(doc, changes)| ports.change(doc, changes));
        let (unloaded, says) = self.place(&chosen, batch.unload, ports);
        if let Deed::Move(to) = deed {
            self.sort(&selection, to);
        }
        let left = (batch.delete && folders)
            .then(|| self.dissolve(&selection))
            .flatten();
        let sorted = spaces != self.here.spaces;
        let spaces = sorted.then(|| [spaces, self.here.spaces.clone()]);
        let summary: Vec<String> = batch
            .summary(&what, folders)
            .into_iter()
            .chain(says)
            .chain(left)
            .collect();
        self.undo = Some(Undo {
            summary: summary.join(", "),
            selection,
            unloaded,
            deleted,
            before,
            spaces,
            batch,
        });
        sorted
    }

    /// Marks as unloaded those of `chosen` that can be, if `unload`, or has
    /// those that were come back, if not. Returns those to unload once Undo
    /// is gone, and what is to be said of it all.
    fn place(
        &mut self,
        chosen: &[DocID],
        unload: Option<bool>,
        ports: &Ports,
    ) -> (Vec<DocID>, Vec<String>) {
        let Some(unload) = unload else {
            return Default::default();
        };
        let (away, here): (Vec<DocID>, Vec<DocID>) = chosen
            .iter()
            .partition(|doc| self.away(**doc));
        if !unload {
            self.want(&away, true, ports);
            let says = format!("{} coming back", select::counted(away.len()));
            return (Vec::new(), vec![says]);
        }
        let coming = away
            .iter()
            .filter_map(|doc| self.catalog.get(*doc))
            .filter(|meta| meta.home == Home::Wanted)
            .count();
        self.want(&away, false, ports);
        let told = ports.spare(Some(here.clone()));
        let lacks = match told {
            Some(_) if ports.alone() => "kept, as no server is paired",
            Some(_) => "not on the server yet",
            None => "not unloaded",
        };
        let spare = told.unwrap_or_default();
        let (ready, late): (Vec<DocID>, Vec<DocID>) = here
            .into_iter()
            .partition(|doc| spare.contains_key(doc));
        self.house(&ready, Home::Server);
        let freed: Option<u64> = ready
            .iter()
            .filter_map(|doc| spare.get(doc))
            .copied()
            .sum();
        let done = (!ready.is_empty()).then(|| {
            let count = select::counted(ready.len());
            match freed {
                Some(freed) => {
                    format!("{count} unloaded, {} freed", volume(freed))
                },
                None => format!("{count} unloaded"),
            }
        });
        let left = (coming > 0)
            .then(|| format!("{} left on the server", select::counted(coming)));
        let not = (!late.is_empty())
            .then(|| format!("{} {lacks}", select::counted(late.len())));
        (
            ready,
            done.into_iter()
                .chain(left)
                .chain(not)
                .collect(),
        )
    }

    /// Takes back what ended the multiselect, and nothing else: an entry stays as it has
    /// come to be since in all that was left alone. Returns whether the
    /// spaces, or what is in them, are otherwise for it.
    fn revert(&mut self, ports: &Ports) -> bool {
        let Some(undo) = self.undo.take() else {
            return false;
        };
        let batch = undo.batch;
        undo.before
            .into_iter()
            .for_each(|(doc, was)| {
                let now = self.catalog.get(doc).cloned();
                let home = match (was.home, now.as_ref().map(|now| now.home)) {
                    (Home::Device, _) | (_, None) => was.home,
                    (_, Some(Home::Device)) => Home::Device,
                    (home, _) => {
                        ports.want(doc, home == Home::Wanted);
                        home
                    },
                };
                let back = flags(&was, &batch);
                let mut meta = Meta {
                    home,
                    ..now.unwrap_or(was)
                };
                back.iter()
                    .for_each(|change| meta.apply(change));
                if !undo.deleted.contains(&doc) {
                    ports.change(doc, back);
                }
                self.file(doc, meta, None);
            });
        self.select =
            Some(undo.selection).filter(|selection| !selection.empty());
        let Some([was, is]) = undo.spaces else {
            return false;
        };
        let now = Spaces::moved(&[&was, &is], 0, &self.here.spaces);
        self.here.spaces = now;
        true
    }

    /// What the About card of `of` says, if that is in the library.
    fn card_of(&self, of: Thing) -> Option<About> {
        let spaces = &self.here.spaces;
        let within = |id| spaces.trail(id);
        match of {
            Thing::Doc(doc) => {
                let at = Some(spaces.at(&doc)).filter(|at| *at != HOME);
                let meta = self.catalog.get(doc)?;
                Some(About {
                    facts: about::facts(meta, at.map(within)),
                    title: meta.title.clone(),
                })
            },
            Thing::Space(id) => {
                let around = (id != HOME).then(|| spaces.around(id));
                let within = around.map(|id| ("In", within(id)));
                let held = self.held(id).into_iter();
                Some(About {
                    facts: vec![held.chain(within).collect()],
                    title: spaces.name(id).to_owned(),
                })
            },
        }
    }

    /// How the section of `plot` is laid out, and how much it has to show.
    fn laid(&self, plot: &Plot<'_>) -> (Grid, usize) {
        (Grid::of(plot), self.stock(plot.section).len())
    }

    /// The first row the section of `plot` shows of `count` tiles laid out as
    /// `grid` says: its scroll, held within the last screenful as documents
    /// come and go.
    fn first(&self, plot: &Plot<'_>, (grid, count): (&Grid, usize)) -> usize {
        let skip = self
            .pages
            .skip(self.screen, plot.spot);
        grid.row(skip)
            .min(grid.last(count))
    }

    /// What `section` shows, in its order: a space goes where the first of what
    /// is in it does, right before that, or first of all while it is empty.
    fn stock(&self, section: &Section) -> Vec<Item<'_>> {
        let all = match section.filter {
            Filter::Hidden => self.catalog.hidden(),
            _ => self.catalog.recent(),
        };
        let docs = all
            .iter()
            .enumerate()
            .filter(|(_, (doc, meta))| {
                section
                    .filter
                    .shows(meta.root, meta.hidden, &meta.work)
                    && self.here.holds(*doc)
            })
            .map(|(n, (doc, meta))| (Some(n), Item::Doc(*doc, meta)));
        let spaces = match section.filter.houses() {
            true => self.nested(),
            false => Vec::new(),
        };
        let mut stock: Vec<(Option<usize>, Item<'_>)> = spaces
            .into_iter()
            .map(|within| (within.first, Item::Space(within)))
            .chain(docs)
            .collect();
        match section.order {
            Order::Created => {
                stock.sort_by_key(|(_, item)| {
                    item.created()
                        .map_or(Reverse(Stamp(i64::MAX)), Reverse)
                });
            },
            Order::Title => {
                stock.sort_by_cached_key(|(_, item)| {
                    item.title().to_lowercase()
                });
            },
            Order::Opened => stock.sort_by_key(|(first, _)| *first),
        }
        stock
            .into_iter()
            .map(|(_, item)| item)
            .collect()
    }

    /// Applies a tap on widget `id` while the sections are arranged.
    fn arrange(&mut self, id: arrange::Id, size: (i32, i32)) -> Outcome {
        let Some(arranging) = &mut self.arranging else {
            return Outcome::Drawn(None);
        };
        let n = self.screen;
        let mut shelves = self
            .pages
            .layout(n, size)
            .into_owned();
        match arranging.tap(id, &mut shelves, size) {
            Upshot::Changed => {
                self.pages.divide(n, size, shelves);
                Outcome::Shelve(None)
            },
            Upshot::Followed => {
                self.pages.follow(n, size);
                Outcome::Shelve(Some(page(size)))
            },
            Upshot::Discarded => {
                self.arranging = None;
                self.pages.remove(n);
                self.screen = n.min(self.pages.count());
                Outcome::Shelve(Some(page(size)))
            },
            Upshot::Drawn => Outcome::Drawn(None),
            Upshot::Done => {
                self.arranging = None;
                Outcome::Drawn(Some(page(size)))
            },
        }
    }

    /// What the section of `plot` shows, each where it goes.
    fn tiles(&self, plot: &Plot<'_>) -> Vec<(Tile<'_>, Area)> {
        let grid = Grid::of(plot);
        let stock = self.stock(plot.section);
        let count = stock.len();
        let first = self.first(plot, (&grid, count));
        grid.shown(first, count)
            .into_iter()
            .filter_map(|(n, area)| {
                let tile = match stock.get(n)? {
                    Item::Space(within) => Tile::Space(self.nest(within)),
                    Item::Doc(doc, meta) => Tile::Doc(Card {
                        chosen: self.picked(Thing::Doc(*doc)),
                        ..self.card(*doc, meta)
                    }),
                };
                Some((tile, area))
            })
            .collect()
    }

    /// In multiselect, whether `thing` is selected.
    fn picked(&self, thing: Thing) -> Option<bool> {
        self.select
            .as_ref()
            .map(|select| select.has(thing))
    }

    /// The space of `within`, as it is shown.
    fn nest<'a>(&self, within: &Within<'a>) -> Nest<'a> {
        let sheet = |(n, doc): (usize, &DocID)| {
            let picture = self
                .previews
                .get(doc)
                .and_then(|preview| preview.sheet(n));
            (*doc, picture)
        };
        Nest {
            sheets: within
                .top
                .iter()
                .enumerate()
                .map(sheet)
                .collect(),
            chosen: self.picked(Thing::Space(within.space.id)),
            name: &within.space.name,
            count: within.count,
            id: within.space.id,
        }
    }

    /// Document `doc`, with entry `meta`, as it is shown.
    fn card<'a>(&self, doc: DocID, meta: &'a Meta) -> Card<'a> {
        let preview = self.previews.get(&doc);
        Card {
            mini: preview.and_then(|p| p.mini.clone()),
            preview: preview.map(|p| p.full.clone()),
            chosen: None,
            meta,
            doc,
        }
    }
}

/// All of a `size` screen, redrawn as a page.
fn page(size: (i32, i32)) -> (Area, Class) {
    (Area::sized(0, 0, size.0, size.1), Class::Page)
}

/// The empty screen after the last page of a `size` screen: its name, and
/// the button that adds a section.
fn blank(scene: &mut Scene<Id>, size: (i32, i32)) {
    let id = Id::Indicator;
    let screen = Area::sized(0, 0, size.0, size.1);
    scene.target(id, screen);
    let middle = size.1 / 2;
    let at = Area::sized(0, middle - 84, size.0, 48);
    let look = Look::label("A new page", HEADING, TEXT_PRIMARY, Align::Center);
    scene.push(id, at, look);
    let name = "Add a section";
    let x = (size.0 - widget::breadth(name)) / 2;
    widget::button(scene, Id::Add, (x, middle), name);
}

/// What page `n` goes by while it has no name.
fn number(n: usize) -> String {
    Page::default().title(n)
}

/// The changes that give an entry the flags `meta` has, of those `batch`
/// sets: the only fields a multiselect changes, and an untouched toggle
/// changes nothing.
fn flags(meta: &Meta, batch: &Batch) -> Vec<Change> {
    let hidden = batch
        .hide
        .map(|_| Change::Fact(Fact::Hidden(meta.hidden)));
    let locked = batch
        .lock
        .map(|_| Change::Fact(Fact::Locked(meta.locked)));
    let tags = batch.tags.iter().map(|(tag, _)| {
        let has = meta.work.tagged(tag);
        let spelled = has.unwrap_or(tag).clone();
        Change::Fact(Fact::Tag(spelled, has.is_some()))
    });
    hidden
        .into_iter()
        .chain(locked)
        .chain(tags)
        .collect()
}

/// The preview of `doc` drawn from its content, on a screen `width` wide,
/// its answers' text of `size`: where it was left, if `last` says, or its
/// first page or screen.
fn sketch(
    doc: DocID,
    last: Option<Last>,
    ports: &Ports,
    (width, size): (i32, Size),
) -> Option<Picture> {
    let loaded = ports.look(doc)?;
    let mut paper = Paper::of(&loaded.doc, size, ports)?;
    let view = paper.start(last, width);
    let mut note = paper.note(loaded.doc, view);
    note.develop(ports);
    paper.develop(ports);
    paper.cover(&note, width)
}

#[cfg(test)]
mod test {
    use super::*;

    use std::fs;
    use std::sync::mpsc::Receiver;
    use std::sync::mpsc::channel;
    use std::thread;

    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::Pdf;
    use stepanova_core::hash::Hash as Digest;
    use stepanova_core::shelves::Shelves;
    use stepanova_pdf::pack::letter;
    use stepanova_ui::keyboard::Key;
    use tempfile::tempdir;

    use crate::library::select::Action;
    use crate::store::docs::Loaded;
    use crate::store::docs::Store;
    use crate::store::docs::Task;

    const DOC: DocID = DocID::new([7; 16]);

    #[test]
    fn hiding_what_a_scrolled_grid_shows_keeps_the_rest_in_view() {
        let size = (1620, 2160);
        let meta = |n: u8| {
            let opened = Stamp(100 - i64::from(n));
            Meta::new(format!("Note {n}"), opened)
        };
        let catalog: Vec<(DocID, Meta)> = (0..16u8)
            .map(|n| (DocID::new([n; 16]), meta(n)))
            .collect();
        let mut shelf = Shelf::new(catalog);
        assert!(
            shelf
                .scroll(Point::new(800, 1000), -6900, size)
                .is_some(),
            "ten rows down"
        );
        (8..16u8).for_each(|n| {
            let hidden = Meta {
                hidden: true,
                ..meta(n)
            };
            shelf.file(DocID::new([n; 16]), hidden, None);
        });
        let mut scene: Scene<Id> = Scene::new();
        shelf.view(&mut scene, size);
        let first = DocID::new([0; 16]);
        let shown = scene
            .nodes()
            .iter()
            .any(|node| node.id == Id::Grid(grid::Id::Doc(first)));
        assert!(shown, "the first document is back in view");
    }

    fn shelf() -> (Shelf, Ports, Receiver<Task>) {
        let (screen, _cmds) = channel();
        let (store, tasks) = channel();
        let meta = Meta::new("Note".into(), Stamp(1));
        let shelf = Shelf::new(vec![(DOC, meta)]);
        (
            shelf,
            Ports::new(screen, store, channel().0),
            tasks,
        )
    }

    #[test]
    fn a_tile_that_could_not_be_drawn_is_tried_again_once_it_changes() {
        let (mut shelf, ports, tasks) = shelf();
        drop(tasks);
        shelf.fill(&ports, (1620, 2160), &Settings::default());
        assert!(shelf.failed.contains(&DOC), "the store is gone");
        shelf.stale(DOC);
        assert!(!shelf.failed.contains(&DOC), "tried again");
    }

    #[test]
    fn hiding_leaves_the_lock_alone_and_so_does_its_undo() {
        let (mut shelf, ports, tasks) = shelf();
        shelf.press(Thing::Doc(DOC));
        shelf.choose(select::Id::Toggle(Action::Hide), &ports);
        shelf.choose(select::Id::Done, &ports);
        assert_eq!(shelf.shown(), 0);
        shelf.choose(select::Id::Undo, &ports);
        assert!(shelf.shown() == 1 && shelf.selecting());
        let changes: Vec<Vec<Change>> = tasks
            .try_iter()
            .filter_map(|task| match task {
                Task::Entry { changes, .. } => Some(changes),
                _ => None,
            })
            .collect();
        assert_eq!(
            changes,
            vec![
                vec![Change::Fact(Fact::Hidden(true))],
                vec![Change::Fact(Fact::Hidden(false))]
            ],
            "an untouched Lock toggle changes nothing"
        );
    }

    #[test]
    fn a_tap_on_blank_space_ends_choosing_as_done_does() {
        let (mut shelf, ports, _tasks) = shelf();
        let blank = Id::Grid(grid::Id::Blank);
        shelf.press(Thing::Doc(DOC));
        shelf.choose(select::Id::Toggle(Action::Hide), &ports);
        shelf.tap(blank, &ports, (1620, 2160));
        assert!(!shelf.selecting() && shelf.undoable());
        assert_eq!(shelf.shown(), 0, "what was chosen is done");
        shelf.tap(blank, &ports, (1620, 2160));
        assert_eq!(shelf.shown(), 0, "and nothing more by the next");
    }

    #[test]
    fn choosing_that_did_nothing_leaves_nothing_to_undo() {
        let (mut shelf, ports, tasks) = shelf();
        shelf.press(Thing::Doc(DOC));
        shelf.choose(select::Id::Done, &ports);
        assert!(!shelf.selecting() && !shelf.undoable());
        assert!(tasks.try_recv().is_err());
    }

    #[test]
    fn a_hidden_document_is_backed_up_and_a_section_of_them_unhides_it() {
        let size = (1620, 2160);
        let (mut shelf, ports, _tasks) = shelf();
        let toggle = |shelf: &mut Shelf| {
            shelf.press(Thing::Doc(DOC));
            shelf.choose(select::Id::Toggle(Action::Hide), &ports);
            shelf.choose(select::Id::Done, &ports);
        };
        let shown = |shelf: &Shelf| {
            let mut scene: Scene<Id> = Scene::new();
            shelf.view(&mut scene, size);
            scene
                .find(Id::Grid(grid::Id::Doc(DOC)))
                .is_some()
        };
        toggle(&mut shelf);
        assert!(!shown(&shelf), "off the grid");
        assert_eq!(shelf.docs(), [DOC], "but still backed up");
        let hidden = Shelves::Section(Section {
            filter: Filter::Hidden,
            ..Section::default()
        });
        shelf.pages.divide(1, size, hidden);
        assert!(shown(&shelf), "in a section of the hidden");
        toggle(&mut shelf);
        assert!(!shown(&shelf), "hidden no more");
        assert_eq!(shelf.shown(), 1);
    }

    const UPRIGHT: (i32, i32) = (1620, 2160);
    const SIDEWAYS: (i32, i32) = (2160, 1620);

    fn drawn(shelf: &Shelf, size: (i32, i32)) -> Scene<Id> {
        let mut scene = Scene::new();
        shelf.view(&mut scene, size);
        scene
    }

    #[test]
    fn past_the_last_page_is_an_empty_one_kept_once_it_has_a_section() {
        let (mut shelf, ports, _tasks) = shelf();
        let next = (Point::new(1200, 900), Point::new(500, 900));
        shelf.drag(next, UPRIGHT);
        assert_eq!(shelf.screen, 2);
        let scene = drawn(&shelf, UPRIGHT);
        assert!(scene.find(Id::Add).is_some());
        assert!(
            scene.find(Id::Screen(3)).is_none(),
            "one empty at most"
        );
        shelf.drag(next, UPRIGHT);
        assert_eq!(shelf.screen, 2, "nor is it swiped past");
        assert_eq!(shelf.pages().len(), 1, "it is not kept yet");
        let added = shelf.tap(Id::Add, &ports, UPRIGHT);
        assert!(matches!(added, Outcome::Shelve(Some(_))));
        assert_eq!(shelf.pages().len(), 2);
        let remove = Id::Arrange(arrange::Id::Discard);
        assert!(
            drawn(&shelf, UPRIGHT)
                .find(remove)
                .is_some(),
            "its one section goes with it"
        );
        shelf.tap(Id::Arrange(arrange::Id::Done), &ports, UPRIGHT);
        let scene = drawn(&shelf, UPRIGHT);
        assert!(
            scene.find(Id::Screen(3)).is_some(),
            "and another is there"
        );
        shelf.hold(Id::Grid(grid::Id::Blank), &ports, UPRIGHT);
        shelf.tap(remove, &ports, UPRIGHT);
        assert_eq!((shelf.pages().len(), shelf.screen), (1, 1));
        shelf.hold(Id::Grid(grid::Id::Blank), &ports, UPRIGHT);
        let scene = drawn(&shelf, UPRIGHT);
        assert!(
            scene.find(remove).is_none(),
            "the last page stays"
        );
    }

    #[test]
    fn a_page_held_by_its_number_trades_places_with_the_one_tapped() {
        let (mut shelf, ports, _tasks) = shelf();
        shelf.hold(Id::Screen(1), &ports, UPRIGHT);
        assert_eq!(
            shelf.moving, None,
            "a lone page has nowhere to go"
        );
        assert!(shelf.named(), "so it is named, as by a tap");
        shelf.pages.add();
        shelf.pages.add();
        let mut split = Shelves::default();
        split.divide(1, true);
        shelf
            .pages
            .divide(1, UPRIGHT, split.clone());
        shelf.hold(Id::Screen(1), &ports, UPRIGHT);
        assert_eq!(shelf.moving, Some(1));
        shelf.tap(Id::Grid(grid::Id::Blank), &ports, UPRIGHT);
        assert_eq!(shelf.moving, None, "let go of anywhere else");
        shelf.hold(Id::Screen(1), &ports, UPRIGHT);
        shelf.hold(Id::Grid(grid::Id::Blank), &ports, UPRIGHT);
        assert_eq!(shelf.moving, None, "or by holding something else");
        shelf.tap(Id::Arrange(arrange::Id::Done), &ports, UPRIGHT);
        shelf.hold(Id::Screen(1), &ports, UPRIGHT);
        let traded = shelf.tap(Id::Screen(3), &ports, UPRIGHT);
        assert!(matches!(traded, Outcome::Shelve(None)));
        assert_eq!(shelf.pages()[2], Page::upright(split));
        assert_eq!(shelf.screen, 3, "what shows still does");
    }

    #[test]
    fn the_page_on_view_is_named_by_a_tap_on_the_bar_or_as_it_is_arranged() {
        let (mut shelf, ports, _tasks) = shelf();
        shelf.pages.add();
        let spell = |shelf: &mut Shelf, name: &str| {
            name.chars().for_each(|c| {
                let kept = shelf.tap(Id::Key(Key::Char(c)), &ports, UPRIGHT);
                assert!(matches!(kept, Outcome::Shelve(None)));
            });
        };
        shelf.tap(Id::Screen(2), &ports, UPRIGHT);
        assert!(shelf.naming.is_none(), "it is only gone to");
        shelf.tap(Id::Screen(2), &ports, UPRIGHT);
        let scene = drawn(&shelf, UPRIGHT);
        let on = |x, y| scene.hit(Point::new(x, y));
        assert_eq!(on(800, 300), Some(Id::Rest), "all else waits");
        spell(&mut shelf, "to read ");
        shelf.tap(Id::Rest, &ports, UPRIGHT);
        let names = |shelf: &Shelf| -> Vec<String> {
            let pages = shelf.pages().into_iter();
            pages
                .map(|page| page.name)
                .collect()
        };
        assert_eq!(names(&shelf), ["", "to read"]);
        assert_eq!(shelf.screen, 2, "what was tapped is not gone to");
        shelf.hold(Id::Grid(grid::Id::Blank), &ports, UPRIGHT);
        let field = Id::Arrange(arrange::Id::Name);
        assert!(
            drawn(&shelf, UPRIGHT)
                .find(field)
                .is_some()
        );
        shelf.tap(field, &ports, UPRIGHT);
        spell(&mut shelf, "!");
        shelf.tap(Id::Key(Key::Action), &ports, UPRIGHT);
        assert_eq!(names(&shelf), ["", "to read!"]);
        assert!(shelf.arranging.is_some(), "it is still arranged");
        shelf.tap(Id::Arrange(arrange::Id::Done), &ports, UPRIGHT);
        shelf.tap(Id::Screen(2), &ports, UPRIGHT);
        (0..9).for_each(|_| {
            shelf.tap(Id::Key(Key::Back), &ports, UPRIGHT);
        });
        shelf.settle();
        assert_eq!(names(&shelf), ["", ""], "by its number again");
    }

    #[test]
    fn arranging_a_page_sideways_leaves_it_as_it_was_upright() {
        let (mut shelf, ports, _tasks) = shelf();
        let arrange = |id| Id::Arrange(id);
        let follow = arrange(arrange::Id::Follow);
        shelf.hold(Id::Grid(grid::Id::Blank), &ports, UPRIGHT);
        shelf.tap(
            arrange(arrange::Id::Divide(1, true)),
            &ports,
            UPRIGHT,
        );
        let before = shelf.pages();
        assert!(
            drawn(&shelf, SIDEWAYS)
                .find(follow)
                .is_none()
        );
        shelf.tap(arrange(arrange::Id::Title(2)), &ports, SIDEWAYS);
        assert_eq!(shelf.pages(), before, "nothing is divided yet");
        shelf.tap(
            arrange(arrange::Id::Divide(2, false)),
            &ports,
            SIDEWAYS,
        );
        let page = &shelf.pages()[0];
        let [Some(upright), Some(sideways)] =
            [false, true].map(|side| page.own(side))
        else {
            panic!("divided each way");
        };
        assert_eq!(Page::upright(upright.clone()), before[0]);
        assert_ne!(upright, sideways);
        assert!(
            drawn(&shelf, SIDEWAYS)
                .find(follow)
                .is_some()
        );
        shelf.tap(follow, &ports, SIDEWAYS);
        assert_eq!(shelf.pages(), before);
    }

    /// Answers `tasks` as a store that may unload `spare`, and keeps their
    /// names: what is unloaded, and what is wanted or not.
    fn stocked(
        tasks: Receiver<Task>,
        spare: Vec<(DocID, Option<u64>)>,
    ) -> Receiver<(DocID, Option<bool>)> {
        let (told, heard) = channel();
        thread::spawn(move || {
            tasks
                .iter()
                .for_each(|task| match task {
                    Task::Spare { reply, .. } => {
                        drop(reply.send(Ok(spare.clone())));
                    },
                    Task::Want { doc, wanted } => {
                        let _ = told.send((doc, Some(wanted)));
                    },
                    Task::Unload { reply, docs } => {
                        let docs: Vec<DocID> = docs
                            .into_iter()
                            .map(|(doc, _)| doc)
                            .collect();
                        docs.iter().for_each(|doc| {
                            let _ = told.send((*doc, None));
                        });
                        drop(reply.send(Ok(docs)));
                    },
                    _ => {},
                });
        });
        heard
    }

    /// Chooses `DOC`, taps `action`, and is done.
    fn chose(shelf: &mut Shelf, action: Action, ports: &Ports) {
        shelf.press(Thing::Doc(DOC));
        shelf.choose(select::Id::Toggle(action), ports);
        shelf.choose(select::Id::Done, ports);
    }

    #[test]
    fn documents_are_tagged_from_the_card_once_done_and_undo_takes_it_back() {
        let (mut shelf, ports, tasks) = shelf();
        let tags = |shelf: &Shelf| shelf.filed(DOC).unwrap().work.tags;
        let tap = |shelf: &mut Shelf, id| {
            shelf.tap(Id::Tags(id), &ports, UPRIGHT);
        };
        shelf.amend(
            DOC,
            &[Change::Fact(Fact::Tag("Lakes".into(), true))],
        );
        shelf.press(Thing::Doc(DOC));
        shelf.choose(select::Id::Tags, &ports);
        tap(&mut shelf, tags::Id::Tag(0));
        tap(&mut shelf, tags::Id::New);
        "seas".chars().for_each(|c| {
            tap(&mut shelf, tags::Id::Key(Key::Char(c)));
        });
        tap(&mut shelf, tags::Id::Key(Key::Action));
        tap(&mut shelf, tags::Id::Close);
        assert!(shelf.over.is_none());
        assert_eq!(
            tags(&shelf),
            ["Lakes"],
            "Done is yet to be tapped"
        );
        shelf.choose(select::Id::Done, &ports);
        assert_eq!(tags(&shelf), ["seas"]);
        let says = &shelf
            .undo
            .as_ref()
            .unwrap()
            .summary;
        assert_eq!(says, "1 document tagged “seas”, untagged “Lakes”");
        shelf.choose(select::Id::Undo, &ports);
        assert_eq!(tags(&shelf), ["Lakes"]);
        let sent: Vec<Vec<Change>> = tasks
            .try_iter()
            .filter_map(|task| match task {
                Task::Entry { changes, .. } => Some(changes),
                _ => None,
            })
            .collect();
        let tag = |tag: &str, has| Change::Fact(Fact::Tag(tag.into(), has));
        assert_eq!(
            sent,
            [
                vec![tag("Lakes", false), tag("seas", true)],
                vec![tag("Lakes", true), tag("seas", false)],
            ],
            "and the store is told of each"
        );
    }

    #[test]
    fn unloading_waits_until_undo_is_gone_and_is_taken_back_by_it() {
        let (mut shelf, ports, tasks) = shelf();
        let heard = stocked(tasks, vec![(DOC, Some(14_000_000))]);
        chose(&mut shelf, Action::Unload, &ports);
        assert!(shelf.away(DOC), "shown as unloaded at once");
        assert_eq!(shelf.shown(), 1, "and still in the library");
        let says = &shelf
            .undo
            .as_ref()
            .unwrap()
            .summary;
        assert_eq!(says, "1 document unloaded, 14 MB freed");
        shelf.choose(select::Id::Undo, &ports);
        assert!(!shelf.away(DOC) && heard.try_recv().is_err());
        shelf.choose(select::Id::Done, &ports);
        let (gone, unloaded) = shelf.forget(&ports);
        assert_eq!((gone, unloaded), (Vec::new(), vec![DOC]));
        assert_eq!(heard.try_recv(), Ok((DOC, None)));
    }

    #[test]
    fn what_the_server_lacks_is_not_unloaded_and_the_bar_says_so() {
        let (mut shelf, ports, tasks) = shelf();
        let _heard = stocked(tasks, Vec::new());
        chose(&mut shelf, Action::Unload, &ports);
        assert!(!shelf.away(DOC));
        let says = &shelf
            .undo
            .as_ref()
            .unwrap()
            .summary;
        assert_eq!(says, "1 document not on the server yet");
        assert_eq!(shelf.forget(&ports), (Vec::new(), Vec::new()));
    }

    #[test]
    fn unload_turned_off_has_a_document_come_back() {
        let (mut shelf, ports, tasks) = shelf();
        let heard = stocked(tasks, Vec::new());
        shelf.house(&[DOC], Home::Server);
        chose(&mut shelf, Action::Unload, &ports);
        let home = |shelf: &Shelf| {
            shelf
                .catalog
                .get(DOC)
                .unwrap()
                .home
        };
        assert_eq!(home(&shelf), Home::Wanted);
        assert_eq!(heard.recv(), Ok((DOC, Some(true))));
        shelf.house(&[DOC], Home::Device);
        shelf.choose(select::Id::Undo, &ports);
        assert_eq!(home(&shelf), Home::Device, "it came meanwhile");
    }

    #[test]
    fn a_document_coming_back_can_be_left_on_the_server_after_all() {
        let (mut shelf, ports, tasks) = shelf();
        let heard = stocked(tasks, Vec::new());
        shelf.house(&[DOC], Home::Wanted);
        chose(&mut shelf, Action::Unload, &ports);
        assert_eq!(heard.recv(), Ok((DOC, Some(false))));
        let undo = shelf.undo.as_ref().unwrap();
        assert_eq!(undo.summary, "1 document left on the server");
        shelf.press(Thing::Doc(DOC));
        let on = |shelf: &Shelf| {
            let select = shelf.select.as_ref().unwrap();
            select.on(Action::Unload)
        };
        assert!(on(&shelf));
        shelf.house(&[DOC], Home::Device);
        assert!(!on(&shelf), "it came back while it was chosen");
    }

    #[test]
    fn storage_suggests_the_biggest_left_the_longest_first() {
        let day = 86_400_000;
        let entry = |n: u8, days: i64| {
            let opened = Stamp(day * (100 - days));
            (
                DocID::new([n; 16]),
                Meta::new(format!("Book {n}"), opened),
            )
        };
        let shelf = Shelf::new(vec![
            entry(1, 1),
            entry(2, 40),
            entry(3, 2),
            entry(4, 90),
            entry(5, 90),
        ]);
        let spare = [
            (1, 3_000_000),
            (2, 2_000_000),
            (3, 90_000_000),
            (4, 50_000),
            (5, 80_000_000),
        ]
        .map(|(n, freed)| (DocID::new([n; 16]), freed));
        let open = Some(DocID::new([5; 16]));
        let now = Stamp(day * 100);
        let idle = shelf.idle(
            &HashMap::from(spare.map(|(doc, freed)| (doc, Some(freed)))),
            open,
            now,
        );
        let idle = shelf.freeing(&idle);
        let titles: Vec<&str> = idle
            .iter()
            .map(|idle| idle.title.as_str())
            .collect();
        assert_eq!(titles, ["Book 3", "Book 2", "Book 1"]);
        assert_eq!(idle[0].freed, 90_000_000);
    }

    /// A library of ten notes, the first three in the space "Physics", 1, and
    /// the third in "Papers", 2, in that; and what is kept of it.
    fn housed() -> (Shelf, Profile, Ports, Receiver<Task>) {
        let (_, ports, tasks) = shelf();
        let catalog = (0..10u8)
            .map(|n| {
                let at = Stamp(100 - i64::from(n));
                (note(n), Meta::new(format!("Note {n}"), at))
            })
            .collect();
        let mut profile = Profile::default();
        profile
            .spaces
            .seat(1, "Physics", HOME);
        profile.spaces.seat(2, "Papers", 1);
        [(0, 1), (1, 1), (2, 2)]
            .into_iter()
            .for_each(|(n, id)| profile.spaces.file(note(n), id));
        let mut shelf = Shelf::new(catalog);
        shelf.learn(&profile);
        (shelf, profile, ports, tasks)
    }

    const fn note(n: u8) -> DocID {
        DocID::new([n; 16])
    }

    /// Taps `id` in `shelf`, and keeps in `profile` what is to be kept.
    fn tapped(
        (shelf, profile): (&mut Shelf, &mut Profile),
        id: impl Into<Id>,
        ports: &Ports,
    ) {
        if let Outcome::Shelve(_) = shelf.tap(id.into(), ports, UPRIGHT) {
            shelf.keep(profile);
        }
    }

    /// The documents `shelf` shows, by the numbers of their notes, and the
    /// spaces.
    fn seen(shelf: &Shelf) -> (Vec<u8>, Vec<u16>) {
        let scene = drawn(shelf, UPRIGHT);
        let docs = (0..10).filter(|n| {
            scene
                .find(grid::Id::Doc(note(*n)).into())
                .is_some()
        });
        let spaces = (1..10).filter(|id| {
            scene
                .find(grid::Id::Space(*id).into())
                .is_some()
        });
        (docs.collect(), spaces.collect())
    }

    #[test]
    fn a_space_is_a_library_of_what_is_in_it_and_in_those_within_it() {
        let (mut shelf, mut profile, ports, _tasks) = housed();
        let all = (&mut shelf, &mut profile);
        assert_eq!(
            seen(all.0),
            ((0..10).collect(), vec![1]),
            "home has all"
        );
        tapped((all.0, all.1), grid::Id::Space(1), &ports);
        assert_eq!(seen(all.0), (vec![0, 1, 2], vec![2]));
        tapped((all.0, all.1), Id::Add, &ports);
        assert!(
            all.1.pages.is_empty(),
            "home is divided as it was"
        );
        all.0.pages.add();
        all.0.keep(all.1);
        assert_eq!(all.1.spaces.pages(1).len(), 3);
        tapped((all.0, all.1), grid::Id::Space(2), &ports);
        assert_eq!(seen(all.0), (vec![2], Vec::new()));
        assert_eq!(all.0.pages().len(), 1, "with pages of its own");
    }

    #[test]
    fn a_folder_tells_what_was_opened_last_in_it_and_how_much_it_holds() {
        let (mut shelf, _, _, _tasks) = housed();
        let new = shelf.fresh().unwrap();
        let within = shelf.nested();
        let nest = |id: u16| {
            let of = within
                .iter()
                .find(|within| within.space.id == id);
            shelf.nest(of.unwrap())
        };
        let held: Vec<DocID> = shelf
            .catalog
            .recent()
            .iter()
            .map(|(doc, _)| *doc)
            .filter(|doc| [0, 1, 2].map(note).contains(doc))
            .collect();
        let shown = nest(1).sheets.into_iter();
        let shown: Vec<DocID> = shown.map(|(doc, _)| doc).collect();
        assert_eq!(shown, held, "in the order they were opened in");
        assert_eq!((nest(1).count, nest(new).count), (3, 0));
        assert!(nest(new).sheets.is_empty());
        let scene = drawn(&shelf, UPRIGHT);
        let says = |says: &str| {
            scene
                .nodes()
                .iter()
                .any(|node| match &node.look {
                    Look::Label { text, .. } => text == says,
                    _ => false,
                })
        };
        assert!(says("3 documents") && says("Empty"));
    }

    #[test]
    fn a_section_has_spaces_among_documents_or_alone_or_not_at_all() {
        let (mut shelf, mut profile, ..) = housed();
        profile
            .spaces
            .seat(3, "Empty", HOME);
        profile
            .spaces
            .seat(4, "Note 5a", HOME);
        profile.spaces.file(note(6), 4);
        shelf.learn(&profile);
        let told = |filter, order| {
            let section = Section {
                filter,
                order,
                ..Section::default()
            };
            shelf
                .stock(&section)
                .iter()
                .map(|item| item.title().to_owned())
                .collect::<Vec<String>>()
                .join(", ")
        };
        let recent = "Empty, Physics, Note 0, Note 1, Note 2, Note 3, Note 4, \
                      Note 5, Note 5a, Note 6, Note 7, Note 8, Note 9";
        assert_eq!(told(Filter::All, Order::Opened), recent);
        assert_eq!(told(Filter::All, Order::Created), recent);
        assert_eq!(
            told(Filter::All, Order::Title),
            "Empty, Note 0, Note 1, Note 2, Note 3, Note 4, Note 5, Note 5a, \
             Note 6, Note 7, Note 8, Note 9, Physics"
        );
        let alone = told(Filter::Spaces, Order::Title);
        assert_eq!(alone, "Empty, Note 5a, Physics");
        let notes = told(Filter::Kind(Root::Canvas), Order::Opened);
        assert_eq!(notes.split(", ").count(), 10, "no space: {notes}");
    }

    #[test]
    fn the_way_goes_back_to_where_the_next_space_was_opened_from() {
        let (mut shelf, mut profile, ports, _tasks) = housed();
        let way = |id| Id::Here(here::Id::Space(id));
        let split = Shelves::Section(Section {
            filter: Filter::Hidden,
            ..Section::default()
        });
        profile.pages = vec![Page::upright(split), Page::default()];
        shelf.learn(&profile);
        shelf.show(2);
        assert_eq!(
            seen(&shelf).1,
            [1],
            "with the first of all documents"
        );
        shelf.enter(1);
        shelf.enter(2);
        assert!(shelf.up(UPRIGHT) && shelf.here() == 1);
        shelf.enter(2);
        shelf.tap(way(HOME), &ports, UPRIGHT);
        assert_eq!((shelf.here(), shelf.screen), (HOME, 2));
        assert!(!shelf.up(UPRIGHT), "home is around all");
        shelf.enter(1);
        shelf.here = Here::default();
        shelf.learn(&profile);
        shelf
            .here
            .enter(2, (1, Pages::default()));
        shelf.here.climb(HOME).ok();
        shelf
            .here
            .enter(2, (1, Pages::default()));
        let (_, next) = shelf.here.climb(1).err().unwrap();
        assert_eq!(
            next, 2,
            "not come through, but known to lead there"
        );
    }

    #[test]
    fn a_space_done_away_with_leaves_what_is_in_it_in_the_one_around() {
        let (mut shelf, mut profile, ports, _tasks) = housed();
        let before = profile.spaces.clone();
        shelf.hold(grid::Id::Space(1).into(), &ports, UPRIGHT);
        let mut tap = |id: Id| {
            tapped((&mut shelf, &mut profile), id, &ports);
            profile.spaces.clone()
        };
        tap(select::Id::Toggle(Action::Hide).into());
        let after = tap(select::Id::Delete.into());
        assert_eq!(after.at(&note(0)), HOME);
        assert_eq!(after.at(&note(2)), 2, "the one within it stays");
        assert_eq!(after.around(2), HOME);
        assert_eq!(tap(select::Id::Undo.into()), before);
        tap(select::Id::Delete.into());
        let says = &shelf
            .undo
            .as_ref()
            .unwrap()
            .summary;
        let told = "\u{201c}Physics\u{201d} deleted, 3 documents now in \
                    \u{201c}Home\u{201d}";
        assert_eq!(says, told);
        assert_eq!(shelf.docs().len(), 10, "no document goes with it");
    }

    #[test]
    fn a_space_is_renamed_in_its_about_card_as_a_document_is() {
        let (mut shelf, mut profile, ports, _tasks) = housed();
        shelf.enter(1);
        shelf.hold(Id::Here(here::Id::Space(HOME)), &ports, UPRIGHT);
        let mut tap = |id: Id| {
            tapped((&mut shelf, &mut profile), id, &ports);
        };
        tap(about::Id::Close.into());
        tap(Id::Here(here::Id::Space(1)));
        tap(about::Id::Title.into());
        "math"
            .chars()
            .for_each(|c| tap(about::Id::Key(Key::Char(c)).into()));
        tap(about::Id::Outside.into());
        assert_eq!(profile.spaces.trail(2), "math / Papers");
        let about = shelf
            .card_of(Thing::Space(2))
            .unwrap();
        let one = [("Documents", "1".into()), ("In", "math".into())];
        assert_eq!(about.facts, [one]);
        let about = shelf
            .card_of(Thing::Space(HOME))
            .unwrap();
        let all = [("Documents", "10".into()), ("Spaces", "2".into())];
        assert_eq!(about.facts, [all]);
        assert!(shelf.over.is_none() && !shelf.selecting());
    }

    #[test]
    fn what_is_selected_goes_where_the_map_is_tapped_until_undo() {
        let (mut shelf, mut profile, ports, _tasks) = housed();
        profile
            .spaces
            .seat(3, "Rivers", HOME);
        shelf.learn(&profile);
        let before = profile.spaces.clone();
        shelf.press(Thing::Doc(note(5)));
        let mut tap = |id: Id| {
            tapped((&mut shelf, &mut profile), id, &ports);
            profile.spaces.clone()
        };
        tap(grid::Id::Space(1).into());
        tap(select::Id::Move.into());
        let after = tap(map::Id::Space(3).into());
        assert_eq!(after.at(&note(5)), 3);
        assert_eq!(after.trail(2), "Rivers / Physics / Papers");
        assert_eq!(tap(select::Id::Undo.into()), before);
        tap(select::Id::Move.into());
        tap(map::Id::Space(3).into());
        let says = shelf.undo.as_ref().unwrap();
        assert_eq!(
            says.summary,
            "1 document and 1 space moved to “Rivers”"
        );
    }

    #[test]
    fn a_new_space_is_made_at_once_with_what_is_selected_in_it() {
        let (mut shelf, mut profile, ports, _tasks) = housed();
        let before = profile.spaces.clone();
        shelf.press(Thing::Doc(note(5)));
        shelf.pick(Thing::Doc(note(6)));
        let mut tap = |id: Id| {
            tapped((&mut shelf, &mut profile), id, &ports);
            profile.spaces.clone()
        };
        let after = tap(select::Id::Space.into());
        assert_eq!(after.trail(3), "New space");
        assert_eq!([5, 6].map(|n| after.at(&note(n))), [3, 3]);
        assert_eq!(tap(select::Id::Undo.into()), before);
        assert!(shelf.selecting(), "to go on with");
        shelf.enter(1);
        assert!(shelf.make(UPRIGHT));
        shelf.keep(&mut profile);
        let made = profile.spaces.highest();
        assert_eq!(profile.spaces.trail(made), "Physics / New space");
        shelf
            .here
            .spaces
            .seat(1, "Rivers", HOME);
        assert!(shelf.choose(select::Id::Undo, &ports));
        shelf.keep(&mut profile);
        assert!(profile.spaces.get(made).is_none());
        assert_eq!(profile.spaces.name(1), "Rivers", "named since");
    }

    #[test]
    fn the_map_takes_the_person_anywhere_and_the_way_back_is_kept() {
        let (mut shelf, mut profile, ports, _tasks) = housed();
        profile
            .spaces
            .seat(3, "Rivers", HOME);
        shelf.learn(&profile);
        shelf.pages.add();
        shelf.show(2);
        shelf.enter(2);
        assert_eq!((shelf.here(), shelf.screen), (2, 1));
        shelf.chart(None, UPRIGHT);
        let mut scene = Scene::new();
        shelf.overlay(&mut scene, UPRIGHT);
        assert!(
            scene
                .find(map::Id::Space(3).into())
                .is_some()
        );
        let to = shelf.tap(map::Id::Space(3).into(), &ports, UPRIGHT);
        assert!(matches!(to, Outcome::Enter(3)) && !shelf.charted());
        shelf.enter(3);
        assert!(shelf.up(UPRIGHT));
        assert_eq!(
            (shelf.here(), shelf.screen),
            (HOME, 2),
            "as it was"
        );
    }

    #[test]
    fn what_is_in_a_space_deleted_deep_within_others_is_in_the_one_around() {
        let (mut shelf, mut profile, ports, _tasks) = housed();
        let spaces = &mut profile.spaces;
        spaces.seat(3, "Drafts", 2);
        spaces.seat(4, "Old", 3);
        [(3, 3), (4, 4)]
            .into_iter()
            .for_each(|(n, id)| spaces.file(note(n), id));
        shelf.learn(&profile);
        let before = profile.spaces.clone();
        shelf.enter(2);
        shelf.press(Thing::Space(3));
        tapped(
            (&mut shelf, &mut profile),
            select::Id::Delete,
            &ports,
        );
        let at = |profile: &Profile, n| profile.spaces.at(&note(n));
        assert_eq!([3, 4].map(|n| at(&profile, n)), [2, 4]);
        assert_eq!(
            profile.spaces.trail(4),
            "Physics / Papers / Old",
            "a space within it too, with all in that"
        );
        assert_eq!(seen(&shelf), (vec![2, 3, 4], vec![4]));
        tapped(
            (&mut shelf, &mut profile),
            select::Id::Undo,
            &ports,
        );
        assert_eq!(profile.spaces, before);
    }

    #[test]
    fn deleting_waits_until_undo_is_gone() {
        let (mut shelf, ports, tasks) = shelf();
        shelf.press(Thing::Doc(DOC));
        shelf.choose(select::Id::Toggle(Action::Hide), &ports);
        shelf.choose(select::Id::Delete, &ports);
        assert!(shelf.shown() == 0);
        shelf.choose(select::Id::Undo, &ports);
        let batch = shelf
            .select
            .as_ref()
            .unwrap()
            .batch();
        assert_eq!(batch.hide, Some(true), "as it was, to go on with");
        shelf.choose(select::Id::Delete, &ports);
        assert!(tasks.try_recv().is_err());
        shelf.forget(&ports);
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Delete { .. })
        ));
        assert!(!shelf.undoable());
    }

    #[test]
    fn one_selected_document_opens_its_about_card() {
        let (mut shelf, ports, _tasks) = shelf();
        shelf.press(Thing::Doc(DOC));
        shelf.choose(select::Id::About, &ports);
        let Some(Over::About(open)) = &shelf.over else {
            panic!("no card");
        };
        let about = shelf.card_of(open.of).unwrap();
        assert_eq!(about.title, "Note");
        shelf.tap(about::Id::Close.into(), &ports, UPRIGHT);
        assert!(shelf.over.is_none() && shelf.selecting());
    }

    #[test]
    fn a_title_typed_over_is_kept_however_the_typing_ends() {
        let size = (1620, 2160);
        let ends = [
            about::Id::Key(Key::Action),
            about::Id::Outside,
            about::Id::Close,
            about::Id::Card,
        ];
        ends.into_iter().for_each(|end| {
            let (mut shelf, ports, tasks) = shelf();
            shelf.press(Thing::Doc(DOC));
            shelf.choose(select::Id::About, &ports);
            let mut tap = |id: about::Id| {
                shelf.tap(id.into(), &ports, size);
            };
            tap(about::Id::Title);
            "on rivers "
                .chars()
                .for_each(|c| tap(about::Id::Key(Key::Char(c))));
            assert!(
                tasks.try_recv().is_err(),
                "nothing kept meanwhile"
            );
            tap(end);
            let title = shelf
                .catalog
                .get(DOC)
                .map(|meta| meta.title.clone());
            assert_eq!(title.as_deref(), Some("on rivers"), "{end:?}");
            let kept = vec![Change::Fact(Fact::Title("on rivers".into()))];
            assert!(matches!(
                tasks.try_recv(),
                Ok(Task::Entry { changes, .. }) if changes == kept
            ));
            assert!(shelf.selecting(), "still selected");
            let closes = matches!(end, about::Id::Outside | about::Id::Close);
            assert_eq!(shelf.over.is_none(), closes, "{end:?}");
        });
    }

    #[test]
    fn a_title_tapped_twice_is_added_to() {
        let size = (1620, 2160);
        let (mut shelf, ports, _tasks) = shelf();
        shelf.press(Thing::Doc(DOC));
        shelf.choose(select::Id::About, &ports);
        [
            about::Id::Title,
            about::Id::Title,
            about::Id::Key(Key::Back),
            about::Id::Key(Key::Char('h')),
            about::Id::Card,
        ]
        .into_iter()
        .for_each(|id| drop(shelf.tap(id.into(), &ports, size)));
        assert_eq!(
            shelf
                .catalog
                .get(DOC)
                .unwrap()
                .title,
            "Noth"
        );
    }

    #[test]
    fn about_shows_its_card_though_the_document_is_scrolled_away() {
        let (_, ports, _tasks) = shelf();
        let doc = |n| DocID::new([n; 16]);
        let catalog = (0..40u8)
            .map(|n| {
                let at = Stamp(100 - i64::from(n));
                (doc(n), Meta::new(format!("Note {n}"), at))
            })
            .collect();
        let mut shelf = Shelf::new(catalog);
        shelf.press(Thing::Doc(doc(0)));
        let up = (Point::new(800, 1500), Point::new(800, 500));
        shelf.drag(up, UPRIGHT);
        let shows = |shelf: &Shelf, id: Id| {
            let mut scene = Scene::new();
            shelf.view(&mut scene, UPRIGHT);
            scene.find(id).is_some()
        };
        assert!(!shows(&shelf, grid::Id::Doc(doc(0)).into()));
        shelf.tap(select::Id::About.into(), &ports, UPRIGHT);
        assert!(shows(&shelf, about::Id::Close.into()));
    }

    #[test]
    fn a_title_rubbed_out_or_left_alone_changes_nothing() {
        let size = (1620, 2160);
        [0, 1]
            .into_iter()
            .for_each(|rubbed| {
                let (mut shelf, ports, tasks) = shelf();
                shelf.press(Thing::Doc(DOC));
                shelf.choose(select::Id::About, &ports);
                shelf.tap(about::Id::Title.into(), &ports, size);
                (0..rubbed).for_each(|_| {
                    let back = about::Id::Key(Key::Back);
                    shelf.tap(back.into(), &ports, size);
                });
                shelf.name(&ports);
                assert!(tasks.try_recv().is_err());
                assert_eq!(
                    shelf
                        .catalog
                        .get(DOC)
                        .unwrap()
                        .title,
                    "Note"
                );
            });
    }

    #[test]
    fn deselecting_the_last_card_ends_the_multiselect() {
        let (mut shelf, _ports, _tasks) = shelf();
        shelf.press(Thing::Doc(DOC));
        shelf.pick(Thing::Doc(DOC));
        assert!(!shelf.selecting());
    }

    #[test]
    fn the_mark_is_up_while_a_file_is_read_and_parsed() {
        let dir = tempdir().unwrap();
        let media = Digest::of(&letter(1));
        let doc = DocID::new([9; 16]);
        let meta = Meta {
            count: Some(1),
            ..Meta::new("Bad".into(), Stamp(1))
        };
        let (store, tasks) = channel();
        let (seen, marks) = channel();
        let mut held = Store::open(dir.path()).unwrap();
        let covering = held.covering();
        let mark = dir.path().join("covering");
        let up = move || fs::read(&mark).is_ok_and(|mark| !mark.is_empty());
        let marked = up.clone();
        held.import(&letter(1), &meta, Body::Canvas)
            .unwrap();
        thread::spawn(move || {
            tasks
                .iter()
                .for_each(|task| match task {
                    Task::Load { reply, .. } => {
                        let arrange = Arrange::Column;
                        let body = Body::Pdf(Pdf { media, arrange });
                        let doc = Doc::new(body);
                        let _ = reply.send(Ok(Loaded {
                            doc,
                            kept: 0,
                            seq: 0,
                        }));
                    },
                    Task::Tell(act) => {
                        let _ = seen.send(marked());
                        act(&mut held).unwrap();
                    },
                    _ => {},
                })
        });
        let ports =
            Ports::new(channel().0, store, channel().0).marking(covering);
        let mut shelf = Shelf::new(vec![(doc, meta)]);
        shelf.fill(&ports, (1620, 2160), &Settings::default());
        let drawn = shelf.previews.contains_key(&doc);
        let marked = marks.recv().unwrap();
        assert!(drawn, "the preview is drawn");
        assert!(
            marked,
            "a fault opening the file spares it next start"
        );
        assert!(!up(), "and the mark is down after");
    }
}
