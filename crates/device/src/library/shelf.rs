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
use stepanova_core::config::own;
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
use stepanova_core::shelves::Order;
#[cfg(test)]
use stepanova_core::shelves::Page;
use stepanova_core::shelves::Section;
use stepanova_core::spaces::HOME;
use stepanova_core::spaces::Spaces;
use stepanova_core::version::Stamp;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::Point;
use stepanova_ui::icon::Icon;
use stepanova_ui::list;
use stepanova_ui::paint::Class;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Picture;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::FILL_INVERSE;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::PAPER;
use stepanova_ui::token::RADIUS_L;
use stepanova_ui::token::RADIUS_S;
use stepanova_ui::token::STROKE_DEFAULT;
use stepanova_ui::token::TEXT_INVERSE;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::widget;
use stepanova_ui::widget::COVER;

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::hash::Hash;
use std::mem;

use crate::canvas::paper::Paper;
use crate::library::about;
use crate::library::about::About;
use crate::library::about::Opened;
use crate::library::arrange;
use crate::library::arrange::Arranging;
use crate::library::arrange::Stand;
use crate::library::arrange::Upshot;
use crate::library::catalog::Catalog;
use crate::library::content::Hits;
use crate::library::content::Sought;
use crate::library::grid;
use crate::library::grid::Card;
use crate::library::grid::Grid;
use crate::library::grid::Nest;
use crate::library::grid::QUARTER;
use crate::library::grid::Tile;
use crate::library::here;
use crate::library::here::Here;
use crate::library::here::Within;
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
use crate::library::space;
use crate::library::tags;
use crate::library::tags::Tags;
use crate::library::tree;
use crate::library::tree::Tree;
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
const INDICATOR: i32 = 88;
const FOOT: i32 = 28;
const PAD: i32 = 40;
const GAP: i32 = 48;
const MARK: i32 = 30;

/* ENUMERATIONS */

/// The widgets of the screen indicator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, From)]
pub(crate) enum Id {
    Search(search::Id),
    Select(select::Id),
    About(about::Id),
    Tags(tags::Id),
    /// The card of a space.
    Space(space::Id),
    /// The card that chooses one.
    Tree(tree::Id),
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
}

/* API STRUCTURES */

/// The documents in the library.
pub(crate) struct Shelf {
    previews: HashMap<DocID, Preview>,
    catalog: Catalog,
    select: Option<Selection>,
    failed: HashSet<DocID>,
    pub(crate) spared: HashSet<DocID>,
    /// Whether a document is waited for, which the foot of the screen says.
    pub(crate) awaits: bool,
    about: Option<Opened>,
    /// The card of tags for the documents selected, while it is open.
    tags: Option<Tags>,
    /// The card of a space, while it is open.
    open: Option<space::Opened>,
    /// The card that chooses a space, while it is open: for the documents
    /// selected, or for the space of the other card to be moved to.
    tree: Option<Tree>,
    undo: Option<Undo>,
    search: Search,
    screen: usize,
    arranging: Option<Arranging>,
    moving: Option<usize>,
    /// How the space on view is divided.
    pages: Pages,
    here: Here,
}

/* STRUCTURES */

/// A document's preview, at the grid's size, at a search result's, and as it
/// is among others in the thumbnail of a space, once one shows it.
struct Preview {
    quarter: Option<Picture>,
    mini: Option<Picture>,
    full: Picture,
}

/// What Undo restores after Done: the selection with its toggles, the
/// entries as they were, the spaces, if documents went to another, and the
/// documents deleted or unloaded only once Undo is gone.
struct Undo {
    before: Vec<(DocID, Meta)>,
    spaces: Option<Spaces>,
    selection: Selection,
    unloaded: Vec<DocID>,
    deleted: Vec<DocID>,
    summary: String,
}

/* IMPLEMENTATIONS */

impl Preview {
    /// The preview `full`, with its copy for search results.
    fn of(full: Picture) -> Self {
        let (w, h) = search::MINI;
        let mini = full.shrunk(w as u32, h as u32);
        Self {
            quarter: None,
            mini,
            full,
        }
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
            spared: HashSet::new(),
            awaits: false,
            search: Search::default(),
            about: None,
            tags: None,
            open: None,
            tree: None,
            undo: None,
            screen: 1,
            catalog: Catalog::new(catalog),
            pages: Pages::default(),
            here: Here::default(),
            arranging: None,
            moving: None,
        }
    }

    /// Has the library have the spaces `profile` does, each divided as it says
    /// from now on. If the space on view is one no longer, the one around it
    /// is.
    pub(crate) fn learn(&mut self, profile: &Profile) {
        let shown = (self.screen, &self.pages);
        if let Some(left) = self.here.learn(profile, shown) {
            self.screen = left.screen.min(left.pages.count());
            self.pages = left.pages;
        }
    }

    /// Has `profile` have the spaces there are, and say how the one on view
    /// is divided.
    pub(crate) fn keep(&mut self, profile: &mut Profile) {
        let pages = self.pages.kept();
        let mut spaces = self.here.spaces.clone();
        match self.here.id {
            HOME => profile.pages = pages,
            id => spaces.divide(id, pages),
        }
        profile.put(Piece::Spaces(spaces));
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
            .filter(|_| !self.selecting() && self.open.is_none());
        around
            .inspect(|id| self.climb(*id, size))
            .is_some()
    }

    /// Shows documents again, if the library was being arranged, and lets
    /// go of a page in hand.
    pub(crate) fn settle(&mut self) {
        self.arranging = None;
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
        let tiles = plots
            .iter()
            .flat_map(|plot| self.tiles(plot, size));
        let (docs, nested): (Vec<Vec<DocID>>, Vec<Vec<DocID>>) = tiles
            .map(|tile| match tile {
                Tile::Space(nest) => (Vec::new(), nest.docs),
                Tile::Doc(card) => (vec![card.doc], Vec::new()),
            })
            .unzip();
        docs.concat()
            .into_iter()
            .for_each(|doc| self.develop(doc, ports, size.0, chosen));
        nested
            .concat()
            .into_iter()
            .for_each(|doc| self.quarter(doc));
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
    /// to do, ready for when it comes on view, those the spaces show first;
    /// none if none is missing.
    pub(crate) fn owed(&self) -> Option<DocID> {
        let hidden = self.pages.unhides();
        let nested = self
            .nested()
            .into_iter()
            .flat_map(|within| within.docs);
        let all = self.catalog.recent().iter().chain(
            self.catalog
                .hidden()
                .iter()
                .filter(|_| hidden),
        );
        nested
            .chain(all.map(|(doc, _)| *doc))
            .find(|doc| self.lacks(*doc))
    }

    /// Whether `doc` has no preview though one could be drawn.
    pub(crate) fn lacks(&self, doc: DocID) -> bool {
        !self.previews.contains_key(&doc)
            && !self.failed.contains(&doc)
            && !self.spared.contains(&doc)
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
            Home::Device => {
                ports.covering(Some(doc));
                let picture = sketch(doc, last, ports, (width, chosen.answers));
                ports.covering(None);
                picture
            },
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
        match id {
            Id::Grid(grid::Id::Doc(doc)) if self.selecting() => {
                self.pick(doc);
                Outcome::Drawn(None)
            },
            Id::Grid(grid::Id::Doc(doc)) => Outcome::Open(doc.into(), None),
            Id::Grid(grid::Id::Space(id)) if !self.selecting() => {
                self.enter(id);
                Outcome::Drawn(Some(page(size)))
            },
            Id::Here(here::Id::Space(id)) if id != self.here.id => {
                self.climb(id, size);
                Outcome::Drawn(Some(page(size)))
            },
            Id::Here(here::Id::Space(id)) => self.unfold(id, size),
            Id::Space(id) => self.manage(id, size),
            Id::Tree(id) => self.branch(id, size),
            Id::Select(select::Id::Space) => {
                self.tree = self.sorted(size);
                Outcome::Drawn(None)
            },
            Id::Select(id) => self.chosen(id, ports),
            Id::Grid(grid::Id::Blank) if self.selecting() => {
                self.chosen(select::Id::Done, ports)
            },
            Id::About(id) => {
                self.retitle(id, ports, size);
                Outcome::Drawn(None)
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
            Id::Screen(n) => {
                let moved = self.show(n);
                Outcome::Drawn(moved.then_some(page(size)))
            },
            Id::Arrange(id) => self.arrange(id, size),
            Id::Add => {
                self.pages.add();
                self.arranging = Some(Arranging::new(self.catalog.tags()));
                Outcome::Shelve(Some(page(size)))
            },
            Id::Grid(_) | Id::Here(_) | Id::Indicator => Outcome::Drawn(None),
        }
    }

    /// Applies a touch held on the library's widgets: on a document, it
    /// starts a multiselect; on blank space or a title, arranging the
    /// sections; on a page's number, moving the page, if there are others;
    /// anywhere else it is a tap.
    pub(crate) fn hold(
        &mut self,
        id: Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Outcome {
        self.moving = None;
        match id {
            Id::Grid(grid::Id::Doc(doc)) if !self.selecting() => {
                self.press(doc);
                Outcome::Drawn(None)
            },
            Id::Grid(grid::Id::Blank) if self.arrangeable() => {
                self.forget(ports);
                self.arranging = Some(Arranging::new(self.catalog.tags()));
                Outcome::Drawn(Some(page(size)))
            },
            Id::Grid(grid::Id::Space(id)) if !self.selecting() => {
                self.forget(ports);
                self.unfold(id, size)
            },
            Id::Here(here::Id::Space(id)) => self.unfold(id, size),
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
            .filter(|_| self.about.is_none());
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
        if let Some(tree) = &mut self.tree {
            tree.turn(to.x < from.x || to.y < from.y, size);
            return Outcome::Drawn(None);
        }
        if self.about.is_some() || self.open.is_some() {
            return Outcome::Drawn(None);
        }
        if let Some(tags) = &mut self.tags {
            tags.turn(to.x < from.x || to.y < from.y, size);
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
        let grid = Grid::of(plot);
        let count = self.count(plot, size);
        let (columns, _) = grid.fits;
        let before = self.first(plot, count);
        let rows = list::rows(dy, grid.step);
        let top = before / columns;
        let skip = top.saturating_add_signed(rows as isize) * columns;
        let (spot, area) = (plot.spot, plot.area);
        let skip = skip.min(last(&grid, count));
        self.pages
            .scroll(self.screen, spot, skip);
        (skip != before).then_some(area)
    }

    /// Whether `doc`'s previews are never drawn.
    pub(crate) fn spares(&self, doc: DocID) -> bool {
        self.spared.contains(&doc)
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

    /// Whether Done can still be undone.
    pub(crate) fn undoable(&self) -> bool {
        self.undo.is_some()
    }

    /// Starts a multiselect with `doc`, unless one is in progress.
    pub(crate) fn press(&mut self, doc: DocID) {
        if self.catalog.get(doc).is_none() {
            return;
        }
        if self.select.is_none() {
            self.select = Some(Selection::new(doc, &self.catalog));
        }
    }

    /// Selects or deselects `doc`, ending the multiselect once nothing is
    /// selected.
    pub(crate) fn pick(&mut self, doc: DocID) {
        if self.catalog.get(doc).is_none() {
            return;
        }
        let Some(selection) = self.select.as_mut() else {
            return;
        };
        selection.flip(doc, &self.catalog);
        if selection.empty() {
            self.select = None;
        }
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
            select::Id::About => self.about = self.single().map(Opened::new),
            select::Id::Tags => {
                self.tags = self
                    .select
                    .as_ref()
                    .map(|select| Tags::new(select.tags(&self.catalog), true));
            },
            select::Id::Done => return self.apply(ports),
            select::Id::Undo => return self.revert(ports),
            select::Id::Space | select::Id::Count | select::Id::Bar => {},
        }
        false
    }

    /// Gives the document of the About card the title typed over its own,
    /// if one is.
    pub(crate) fn name(&mut self, ports: &Ports) {
        let Some(open) = &mut self.about else {
            return;
        };
        let (doc, named) = (open.doc, open.naming.named());
        let meta = self.catalog.get(doc);
        let changed =
            |title: &String| meta.is_some_and(|meta| meta.title != *title);
        let Some(title) = named.filter(changed) else {
            return;
        };
        self.catalog
            .change(&[doc], |meta| meta.title = title.clone());
        ports.change(doc, vec![Change::Fact(Fact::Title(title))]);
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

    /// Closes the About card, back to multiselect.
    pub(crate) fn close(&mut self) {
        self.about = None;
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

    /// Unloads `doc`, keeping its preview. Returns whether it could be: the
    /// server may have yet to take some of it.
    pub(crate) fn unload(&mut self, doc: DocID, ports: &Ports) -> bool {
        let cover = self
            .previews
            .get(&doc)
            .and_then(|preview| {
                preview
                    .full
                    .pixmap()
                    .encode_png()
                    .ok()
            });
        let done = ports.unload(doc, cover).is_some();
        let home = match done {
            true => Home::Server,
            false => Home::Device,
        };
        self.house(&[doc], home);
        done
    }

    /// The documents unloading would free most of the room taken for
    /// nothing, with the bytes each would free, as `spare` says: first the
    /// one that frees most times the days it was left unopened before `now`.
    /// The one open, `but`, and those that would free next to nothing are
    /// left out.
    pub(crate) fn idle(
        &self,
        spare: &HashMap<DocID, u64>,
        but: Option<DocID>,
        now: Stamp,
    ) -> Vec<(DocID, u64)> {
        let mut idle: Vec<(i128, DocID, u64)> = spare
            .iter()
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
        let unloaded = undo
            .unloaded
            .into_iter()
            .filter(|doc| self.unload(*doc, ports))
            .collect();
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
        if let Some(select) = &mut self.select {
            select.lose(doc, &self.catalog);
        }
        if self
            .select
            .take_if(|select| select.empty())
            .is_some()
        {
            self.tags = None;
        }
        self.about
            .take_if(|open| open.doc == doc);
        if let Some(undo) = &mut self.undo {
            undo.selection
                .lose(doc, &self.catalog);
            undo.before
                .retain(|(of, _)| *of != doc);
            undo.unloaded
                .retain(|of| *of != doc);
            undo.deleted
                .retain(|of| *of != doc);
        }
        self.undo
            .take_if(|undo| undo.selection.empty());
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
                    let stand = Stand::of(
                        self.pages.owns(n, size),
                        size.0 > size.1,
                        self.pages.count() > 1,
                    );
                    scene.nest(|scene| {
                        arranging.view(scene, (&shelves, stand), size)
                    });
                    return;
                },
                None => self.grid(scene, size),
            },
        }
        let live = !self.selecting();
        scene.nest(|scene| self.here.view(scene, size.0, live));
        let typing = self.screen == 0 && self.search.typing();
        let busy = typing
            || self.awaits
            || self.select.is_some()
            || self.about.is_some()
            || self.open.is_some();
        if let Some(open) = &self.open {
            let named = (
                self.here.spaces.name(open.id),
                &*self.held(open.id),
            );
            scene.nest(|scene| open.view(scene, size, named));
        }
        if let Some(tree) = &self.tree {
            scene.nest(|scene| tree.view(scene, size));
        }
        if let Some(undo) = &self.undo {
            scene.nest(|scene| select::undo(scene, size, &undo.summary));
        } else if !busy {
            self.indicator(scene, size);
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

    /// The screen indicator at the bottom centre of a `size` screen: a mark
    /// for each screen, a line under the current one, and one page's number
    /// the other way about while that page is in hand.
    fn indicator(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        let count = self.screens();
        let widths: Vec<i32> = (0..count)
            .map(|n| match self.sign(n) {
                Some(_) => MARK,
                None => widget::measure(&n.to_string(), BODY_STRONG),
            })
            .collect();
        let inner = widths.iter().sum::<i32>() + GAP * (count as i32 - 1);
        let width = inner + 2 * PAD;
        let (x, y) = ((size.0 - width) / 2, size.1 - FOOT - INDICATOR);
        let card = Area::sized(x, y, width, INDICATOR);
        let id = Id::Indicator;
        let ring = Look::ring(LINE_STRONG, STROKE_DEFAULT, RADIUS_L);
        scene.push(id, card, Look::fill(PAPER, RADIUS_L));
        scene.push(id, card, ring);
        scene.target(id, card);
        widths
            .iter()
            .enumerate()
            .fold(x + PAD, |left, (n, wide)| {
                let reach =
                    Area::sized(left - GAP / 2, y, wide + GAP, INDICATOR);
                self.mark(scene, n, reach);
                scene.target(Id::Screen(n), reach);
                scene.run(Id::Screen(n));
                left + wide + GAP
            });
    }

    /// The icon of screen `n` in the indicator, if it is not a number.
    fn sign(&self, n: usize) -> Option<Icon> {
        match n {
            0 => Some(Icon::Search),
            n if n > self.pages.count() => Some(Icon::Plus),
            _ => None,
        }
    }

    /// The indicator's mark for screen `n`, in the middle of `area`.
    fn mark(&self, scene: &mut Scene<Id>, n: usize, area: Area) {
        let id = Id::Screen(n);
        let (x, y, _, _) = area.bounds().unwrap_or_default();
        let middle = y + INDICATOR / 2;
        let (wide, _) = area.size();
        let inner = Area::sized(x + GAP / 2, middle + 24, wide - GAP, 4);
        if n == self.screen {
            scene.push(id, inner, Look::fill(LINE_STRONG, 2.0));
        }
        let held = self.moving == Some(n);
        if held {
            let chip = Area::sized(x + 6, middle - 32, wide - 12, 64);
            scene.push(id, chip, Look::fill(FILL_INVERSE, RADIUS_S));
        }
        let color = if held { TEXT_INVERSE } else { TEXT_PRIMARY };
        let current = n == self.screen || held;
        let kind = if current { BODY_STRONG } else { BODY };
        let look = match self.sign(n) {
            Some(icon) => Look::Icon {
                color: ICON_DEFAULT,
                icon,
            },
            None => Look::label(&n.to_string(), kind, color, Align::Center),
        };
        let tall = if self.sign(n).is_some() { MARK } else { 36 };
        let at = Area::sized(x + GAP / 2, middle - tall / 2, wide - GAP, tall);
        scene.push(id, at, look);
    }

    /// Which screen of the library shows.
    pub(crate) fn screen(&self) -> usize {
        self.screen
    }

    /// Goes to the space `id`, within the one on view: its first page.
    fn enter(&mut self, id: u16) {
        self.rest();
        let pages = mem::take(&mut self.pages);
        self.pages = self
            .here
            .enter(id, (self.screen, pages));
        self.screen = 1;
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

    /// Shows the space `id`, right within the one on view, where that shows
    /// its spaces, on a `size` screen.
    fn reveal(&mut self, id: u16, size: (i32, i32)) {
        let (n, spot) = self.pages.lead(sideways(size));
        self.screen = n;
        let shelves = self.pages.layout(n, size);
        let (plots, _) = plots(&shelves, size);
        let at = self
            .nested()
            .iter()
            .position(|within| within.space.id == id);
        let first = plots
            .iter()
            .find(|plot| plot.spot == spot)
            .zip(at)
            .map(|(plot, at)| {
                let (columns, _) = Grid::of(plot).fits;
                at / columns * columns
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
            .within(recent.map(|(doc, _)| *doc))
    }

    fn grid(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        let screen = Area::sized(0, 0, size.0, size.1);
        scene.target(grid::Id::Blank.into(), screen);
        let shelves = self
            .pages
            .layout(self.screen, size);
        let (plots, bars) = plots(&shelves, size);
        plots.iter().for_each(|plot| {
            let tiles = self.tiles(plot, size);
            let whole = plots.len() == 1;
            scene.nest(|scene| grid::view(scene, plot, &tiles, whole));
        });
        bars.iter().for_each(|bar| {
            let line = Look::fill(LINE_DEFAULT, 0.0);
            scene.push(grid::Id::Blank.into(), bar.area, line);
        });
        if let Some(open) = &self.about
            && let Some((thumb, about)) = self.card_of(open.doc, size)
        {
            let shown = (&about, open);
            scene.nest(|scene| about::view(scene, size, thumb, shown));
        } else if let Some(selection) = &self.select {
            scene.nest(|scene| select::bar(scene, size, selection));
            if let Some(tags) = &self.tags {
                scene.nest(|scene| tags.view(scene, size));
            }
        }
    }

    /// Applies a tap on the About card, on a `size` screen: typing goes on
    /// until a tap that is neither a key nor the title. A document that is
    /// gone takes its card with it.
    fn retitle(&mut self, id: about::Id, ports: &Ports, size: (i32, i32)) {
        let Some(open) = &mut self.about else {
            return;
        };
        let doc = open.doc;
        match (id, self.catalog.get(doc)) {
            (about::Id::Title, Some(meta)) => open.naming.begin(&meta.title),
            (about::Id::Key(key), _) if open.naming.press(key) => {},
            _ => self.name(ports),
        }
        let closed = matches!(id, about::Id::Close | about::Id::Outside);
        if closed || self.card_of(doc, size).is_none() {
            self.close();
        }
    }

    /// Applies a tap on the card of tags, on a `size` screen: what it says
    /// the documents selected are to have waits for Done with the toggles.
    fn label(&mut self, id: tags::Id, size: (i32, i32)) {
        let (Some(card), Some(select)) = (&mut self.tags, &mut self.select)
        else {
            return;
        };
        match card.tap(id, size) {
            tags::Upshot::Tag(tag, on) => select.tag(tag, on),
            tags::Upshot::Closed => self.tags = None,
            tags::Upshot::Drawn => {},
        }
    }

    /// Applies a tap on the multiselect bar or on Undo, as the app is to know
    /// of it.
    fn chosen(&mut self, id: select::Id, ports: &Ports) -> Outcome {
        match self.choose(id, ports) {
            false => Outcome::Drawn(None),
            true => Outcome::Shelve(None),
        }
    }

    /// The card that chooses a space for the documents selected: the one they
    /// are all in is chosen, if there is one, or the one staged.
    fn sorted(&self, size: (i32, i32)) -> Option<Tree> {
        let select = self.select.as_ref()?;
        let staged = select.space.clone();
        let mut at = select
            .docs()
            .map(|doc| self.here.spaces.at(&doc));
        let first = at.next();
        let alone = at.all(|at| Some(at) == first);
        let (chosen, spaces) = match staged {
            None => (first.filter(|_| alone), self.here.spaces.clone()),
            Some((id, spaces)) => (Some(id), spaces),
        };
        let vacant = self.here.vacant.max(
            spaces
                .highest()
                .checked_add(1)
                .map(own),
        );
        let all = (spaces, self.counts());
        Some(Tree::new(all, (chosen, vacant), size))
    }

    /// How many documents are in each space, or deeper.
    fn counts(&self) -> BTreeMap<u16, usize> {
        let recent = self.catalog.recent().iter();
        self.here
            .spaces
            .counts(recent.map(|(doc, _)| *doc))
    }

    /// How much is in the space `id`, in words.
    fn held(&self, id: u16) -> String {
        let docs = self.counts().get(&id).copied();
        let docs = select::counted(docs.unwrap_or_default());
        match self.here.spaces.below(id).len() - 1 {
            0 => docs,
            1 => format!("{docs} · 1 space"),
            n => format!("{docs} · {n} spaces"),
        }
    }

    /// Opens the card of the space `id`, hanging from where it shows on a
    /// `size` screen.
    fn unfold(&mut self, id: u16, size: (i32, i32)) -> Outcome {
        let mut scene = Scene::new();
        self.view(&mut scene, size);
        let tile = Id::Grid(grid::Id::Space(id));
        let way = Id::Here(here::Id::Space(id));
        let from = scene
            .nodes()
            .iter()
            .find(|node| [tile, way].contains(&node.id))
            .map(|node| node.area);
        let from = from.unwrap_or(Area::sized(0, 0, 1, 1));
        self.open = Some(space::Opened::new(id, from));
        Outcome::Drawn(None)
    }

    /// Applies a tap on the card of a space, on a `size` screen: typing goes
    /// on until a tap that is neither a key nor the name.
    fn manage(&mut self, id: space::Id, size: (i32, i32)) -> Outcome {
        let Some(open) = &mut self.open else {
            return Outcome::Drawn(None);
        };
        let (at, sure) = (open.id, mem::take(&mut open.sure));
        match id {
            space::Id::Title => {
                let name = self.here.spaces.name(at);
                open.naming.begin(name);
                return Outcome::Drawn(None);
            },
            space::Id::Key(key) if open.naming.press(key) => {
                return Outcome::Drawn(None);
            },
            space::Id::Remove => open.sure = !sure,
            _ => {},
        }
        let named = self.rename();
        let changed = match id {
            space::Id::Remove if sure => {
                self.open = None;
                self.here.spaces.remove(at);
                return Outcome::Shelve(Some(page(size)));
            },
            space::Id::New => return self.make(at, size),
            space::Id::Move => {
                let around = Some(self.here.spaces.around(at));
                let all = (self.here.spaces.clone(), self.counts());
                let tree = Tree::new(all, (around, None), size);
                self.tree = Some(tree.moving(at));
                false
            },
            space::Id::Close | space::Id::Outside => {
                self.open = None;
                false
            },
            _ => false,
        };
        match named || changed {
            false => Outcome::Drawn(None),
            true => Outcome::Shelve(None),
        }
    }

    /// Has the space of the card be called what is typed over its name, if
    /// anything is. Returns whether it is.
    pub(crate) fn rename(&mut self) -> bool {
        let Some(open) = &mut self.open else {
            return false;
        };
        let Some(name) = open.naming.named() else {
            return false;
        };
        let spaces = &mut self.here.spaces;
        let within = spaces
            .get(open.id)
            .map_or(HOME, |space| space.within);
        let name = spaces.called(open.id, &name, within);
        spaces.seat(open.id, &name, within);
        true
    }

    /// Makes a space within the space `id`, shown behind the card if that is
    /// on view on a `size` screen, and has the card be of the new one, its
    /// name about to be typed over.
    fn make(&mut self, id: u16, size: (i32, i32)) -> Outcome {
        let (Some(open), Some(new)) = (&mut self.open, self.here.vacant) else {
            return Outcome::Drawn(None);
        };
        let name = self
            .here
            .spaces
            .called(new, "New space", id);
        self.here
            .spaces
            .seat(new, &name, id);
        *open = space::Opened::new(new, open.from);
        open.naming.begin(&name);
        if id == self.here.id {
            self.reveal(new, size);
        }
        Outcome::Shelve(Some(page(size)))
    }

    /// Applies a tap on the card that chooses a space, on a `size` screen:
    /// where the documents selected go waits for Done with the toggles.
    fn branch(&mut self, id: tree::Id, size: (i32, i32)) -> Outcome {
        let Some(tree) = &mut self.tree else {
            return Outcome::Drawn(None);
        };
        let to = match tree.tap(id, size) {
            tree::Upshot::Drawn => return Outcome::Drawn(None),
            tree::Upshot::Chosen(to) => Some(to),
            tree::Upshot::Closed => None,
        };
        match (to, &mut self.select, &self.open) {
            (Some(to), Some(select), _) => {
                select.space = Some((to, tree.spaces.clone()));
                Outcome::Drawn(None)
            },
            (Some(to), None, Some(open)) => {
                let spaces = &mut self.here.spaces;
                let name = spaces.name(open.id).to_owned();
                let name = spaces.called(open.id, &name, to);
                spaces.seat(open.id, &name, to);
                self.tree = None;
                Outcome::Shelve(Some(page(size)))
            },
            _ => {
                self.tree = None;
                Outcome::Drawn(None)
            },
        }
    }

    /// Has the documents of `selection` be in the space staged for them, and
    /// there be those typed for that: how the spaces were, if they are now
    /// otherwise. What has changed since it was staged stays as it is.
    fn sort(&mut self, selection: &Selection) -> Option<Spaces> {
        let (to, staged) = selection.space.as_ref()?;
        let before = self.here.spaces.clone();
        self.here.spaces.join(staged);
        selection
            .docs()
            .for_each(|doc| self.lodge(doc, *to));
        (before != self.here.spaces).then_some(before)
    }

    /// Ends the multiselect, doing what its toggles say; what was done can
    /// be undone, if anything was. Returns whether there are other spaces for
    /// it, or something else in them.
    fn apply(&mut self, ports: &Ports) -> bool {
        let Some(selection) = self.select.take() else {
            return false;
        };
        self.about = None;
        self.tags = None;
        self.tree = None;
        let batch = selection.batch();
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
        let spaces = match batch.delete {
            false => self.sort(&selection),
            true => None,
        };
        let sorted = spaces.is_some();
        let summary: Vec<String> = batch
            .summary(chosen.len())
            .into_iter()
            .chain(says)
            .collect();
        self.undo = Some(Undo {
            summary: summary.join(" · "),
            selection,
            unloaded,
            deleted,
            before,
            spaces,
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
        let spare = ports.spare();
        let (ready, late): (Vec<DocID>, Vec<DocID>) = here
            .into_iter()
            .partition(|doc| spare.contains_key(doc));
        self.house(&ready, Home::Server);
        let freed: u64 = ready
            .iter()
            .filter_map(|doc| spare.get(doc))
            .sum();
        let done = (!ready.is_empty()).then(|| {
            let count = select::counted(ready.len());
            format!("{count} unloaded, {} freed", volume(freed))
        });
        let left = (coming > 0)
            .then(|| format!("{} left on the server", select::counted(coming)));
        let not = (!late.is_empty()).then(|| {
            format!(
                "{} not on the server yet",
                select::counted(late.len())
            )
        });
        (
            ready,
            done.into_iter()
                .chain(left)
                .chain(not)
                .collect(),
        )
    }

    /// Takes back what Done did, and nothing else: an entry stays as it has
    /// come to be since in all that Done left alone. Returns whether the
    /// spaces, or what is in them, are otherwise for it.
    fn revert(&mut self, ports: &Ports) -> bool {
        let Some(undo) = self.undo.take() else {
            return false;
        };
        let batch = undo.selection.batch();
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
        self.select = Some(undo.selection);
        undo.spaces
            .map(|spaces| self.here.spaces = spaces)
            .is_some()
    }

    fn single(&self) -> Option<DocID> {
        let mut docs = self.select.as_ref()?.docs();
        let doc = docs.next()?;
        docs.next()
            .is_none()
            .then_some(doc)
    }

    /// Where `doc` shows on a `size` screen, in the first section showing
    /// it, or the middle if it is out of sight, and what its About card
    /// says.
    fn card_of(&self, doc: DocID, size: (i32, i32)) -> Option<(Area, About)> {
        let shelves = self
            .pages
            .layout(self.screen, size);
        let (plots, _) = plots(&shelves, size);
        let thumb = plots.iter().find_map(|plot| {
            let stock = self.stock(plot.section);
            let count = self.count(plot, size);
            let n = stock
                .iter()
                .position(|(d, _)| *d == doc)?;
            let n = count - stock.len() + n;
            let place = n.checked_sub(self.first(plot, count))?;
            Grid::of(plot).place(place)
        });
        let meta = self.catalog.get(doc)?;
        let about = About {
            facts: about::facts(meta),
            title: meta.title.clone(),
        };
        let middle = Area::sized(size.0 / 2, size.1 / 3, 1, 1);
        Some((thumb.unwrap_or(middle), about))
    }

    /// Whether the section of `plot` has the spaces of the library before its
    /// documents, on a `size` screen.
    fn leads(&self, plot: &Plot<'_>, size: (i32, i32)) -> bool {
        self.pages.lead(sideways(size)) == (self.screen, plot.spot)
    }

    /// How many spaces and documents the section of `plot` has, on a `size`
    /// screen.
    fn count(&self, plot: &Plot<'_>, size: (i32, i32)) -> usize {
        let nested = match self.leads(plot, size) {
            true => self.nested().len(),
            false => 0,
        };
        nested + self.stock(plot.section).len()
    }

    /// The first of `count` tiles the section of `plot` shows: its scroll,
    /// held within the last screenful as documents come and go.
    fn first(&self, plot: &Plot<'_>, count: usize) -> usize {
        self.pages
            .skip(self.screen, plot.spot)
            .min(last(&Grid::of(plot), count))
    }

    /// The documents `section` shows, in its order.
    fn stock(&self, section: &Section) -> Vec<(DocID, &Meta)> {
        let all = match section.filter {
            Filter::Hidden => self.catalog.hidden(),
            Filter::Tag(_) | Filter::Kind(_) | Filter::All => {
                self.catalog.recent()
            },
        };
        let mut stock: Vec<(DocID, &Meta)> = all
            .iter()
            .filter(|(doc, meta)| {
                section
                    .filter
                    .shows(meta.root, meta.hidden, &meta.work)
                    && self.here.holds(*doc)
            })
            .map(|(doc, meta)| (*doc, meta))
            .collect();
        match section.order {
            Order::Created => {
                stock.sort_by_key(|(_, meta)| Reverse(meta.created));
            },
            Order::Title => {
                stock.sort_by_cached_key(|(_, meta)| meta.title.to_lowercase());
            },
            Order::Opened => {},
        }
        stock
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

    /// The spaces and documents the section of `plot` shows on a `size`
    /// screen.
    fn tiles(&self, plot: &Plot<'_>, size: (i32, i32)) -> Vec<Tile<'_>> {
        let stock = self.stock(plot.section);
        let nested = match self.leads(plot, size) {
            true => self.nested(),
            false => Vec::new(),
        };
        let first = self.first(plot, nested.len() + stock.len());
        let (across, down) = Grid::of(plot).fits;
        let docs = stock
            .into_iter()
            .map(|(doc, meta)| {
                let chosen = self.select.as_ref();
                Tile::Doc(Card {
                    chosen: chosen.map(|select| select.has(doc)),
                    ..self.card(doc, meta)
                })
            });
        nested
            .into_iter()
            .map(|within| Tile::Space(self.nest(within)))
            .chain(docs)
            .skip(first)
            .take(across * down)
            .collect()
    }

    /// The space of `within`, as it is shown.
    fn nest<'a>(&self, within: Within<'a>) -> Nest<'a> {
        let mini = |doc: &DocID| {
            self.previews
                .get(doc)?
                .quarter
                .clone()
        };
        Nest {
            minis: within
                .docs
                .iter()
                .map(mini)
                .collect(),
            name: &within.space.name,
            count: within.count,
            id: within.space.id,
            docs: within.docs,
        }
    }

    /// Has there be a preview of `doc` for the thumbnail of a space, if it is
    /// drawn.
    fn quarter(&mut self, doc: DocID) {
        let (width, height) = (QUARTER.0 as u32, QUARTER.1 as u32);
        if let Some(preview) = self.previews.get_mut(&doc)
            && preview.quarter.is_none()
        {
            preview.quarter = preview.full.shrunk(width, height);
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

/// The first document of the last screenful of `count` in `grid`.
fn last(grid: &Grid, count: usize) -> usize {
    let (columns, shown) = grid.fits;
    let rows = count.div_ceil(columns);
    rows.saturating_sub(shown) * columns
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

    use std::sync::mpsc::Receiver;
    use std::sync::mpsc::channel;
    use std::thread;

    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::Pdf;
    use stepanova_core::hash::Hash as Digest;
    use stepanova_core::shelves::Shelves;
    use stepanova_core::version::Stamp;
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
        shelf.press(DOC);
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
        shelf.press(DOC);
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
        shelf.press(DOC);
        shelf.choose(select::Id::Done, &ports);
        assert!(!shelf.selecting() && !shelf.undoable());
        assert!(tasks.try_recv().is_err());
    }

    #[test]
    fn a_hidden_document_is_backed_up_and_a_section_of_them_unhides_it() {
        let size = (1620, 2160);
        let (mut shelf, ports, _tasks) = shelf();
        let toggle = |shelf: &mut Shelf| {
            shelf.press(DOC);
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
        assert_eq!(shelf.pages()[2], Page::Upright(split));
        assert_eq!(shelf.screen, 3, "what shows still does");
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
        let [Page::Each(upright, sideways)] = &shelf.pages()[..] else {
            panic!("divided each way");
        };
        assert_eq!(Page::Upright(upright.clone()), before[0]);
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
        spare: Vec<(DocID, u64)>,
    ) -> Receiver<(DocID, Option<bool>)> {
        let (told, heard) = channel();
        thread::spawn(move || {
            tasks
                .iter()
                .for_each(|task| match task {
                    Task::Spare(reply) => {
                        drop(reply.send(Ok(spare.clone())));
                    },
                    Task::Want { doc, wanted } => {
                        let _ = told.send((doc, Some(wanted)));
                    },
                    Task::Unload { reply, doc, .. } => {
                        let _ = told.send((doc, None));
                        drop(reply.send(Ok(())));
                    },
                    _ => {},
                });
        });
        heard
    }

    /// Chooses `DOC`, taps `action`, and is done.
    fn chose(shelf: &mut Shelf, action: Action, ports: &Ports) {
        shelf.press(DOC);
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
        shelf.press(DOC);
        shelf.choose(select::Id::Tags, &ports);
        tap(&mut shelf, tags::Id::Tag(0));
        tap(&mut shelf, tags::Id::New);
        "seas".chars().for_each(|c| {
            tap(&mut shelf, tags::Id::Key(Key::Char(c)));
        });
        tap(&mut shelf, tags::Id::Key(Key::Action));
        tap(&mut shelf, tags::Id::Close);
        assert!(shelf.tags.is_none());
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
        let heard = stocked(tasks, vec![(DOC, 14_000_000)]);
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
        shelf.press(DOC);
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
        let idle = shelf.idle(&HashMap::from(spare), open, now);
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
        tapped((all.0, all.1), Id::Screen(1), &ports);
        tapped((all.0, all.1), grid::Id::Space(2), &ports);
        assert_eq!(seen(all.0), (vec![2], Vec::new()));
        assert_eq!(all.0.pages().len(), 1, "with pages of its own");
    }

    #[test]
    fn the_way_goes_back_to_where_the_next_space_was_opened_from() {
        let (mut shelf, mut profile, ports, _tasks) = housed();
        let way = |id| Id::Here(here::Id::Space(id));
        let split = Shelves::Section(Section {
            filter: Filter::Hidden,
            ..Section::default()
        });
        profile.pages = vec![Page::Upright(split), Page::default()];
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
    fn a_space_done_away_with_leaves_the_person_in_the_one_around_it() {
        let (mut shelf, mut profile, ports, _tasks) = housed();
        shelf.enter(1);
        shelf.enter(2);
        let way = Id::Here(here::Id::Space(2));
        let mut all = (&mut shelf, &mut profile);
        let mut tap = |id: Id| tapped((all.0, all.1), id, &ports);
        tap(way);
        tap(space::Id::Remove.into());
        tap(space::Id::Card.into());
        tap(space::Id::Remove.into());
        tap(space::Id::Remove.into());
        all = (&mut shelf, &mut profile);
        assert_eq!(all.0.here(), 1, "after two taps in a row");
        assert_eq!(seen(all.0), (vec![0, 1, 2], Vec::new()));
        assert!(all.0.open.is_none());
        assert_eq!(all.1.spaces.at(&note(2)), 1);
    }

    #[test]
    fn a_new_space_is_named_at_once_and_moved() {
        let (mut shelf, mut profile, ports, _tasks) = housed();
        let mut tap = |id: Id| {
            tapped((&mut shelf, &mut profile), id, &ports);
        };
        tap(Id::Here(here::Id::Space(HOME)));
        tap(space::Id::New.into());
        "physics"
            .chars()
            .for_each(|c| tap(space::Id::Key(Key::Char(c)).into()));
        tap(space::Id::Key(Key::Action).into());
        tap(space::Id::Move.into());
        tap(tree::Id::Space(1).into());
        tap(space::Id::Close.into());
        assert_eq!(profile.spaces.trail(3), "Physics / physics 2");
        assert_eq!(profile.vacant(), Some(5));
        assert!(shelf.open.is_none() && shelf.tree.is_none());
    }

    #[test]
    fn documents_go_to_a_space_once_done_and_undo_takes_it_back() {
        let (mut shelf, mut profile, ports, _tasks) = housed();
        let before = profile.spaces.clone();
        let mut tap = |id: Id| {
            tapped((&mut shelf, &mut profile), id, &ports);
            profile.spaces.clone()
        };
        tap(Id::Grid(grid::Id::Blank));
        shelf.press(note(5));
        shelf.pick(note(2));
        let mut tap = |id: Id| {
            tapped((&mut shelf, &mut profile), id, &ports);
            profile.spaces.clone()
        };
        tap(select::Id::Space.into());
        tap(tree::Id::Space(1).into());
        tap(tree::Id::New.into());
        "Rivers"
            .chars()
            .for_each(|c| drop(tap(tree::Id::Key(Key::Char(c)).into())));
        tap(tree::Id::Key(Key::Action).into());
        let staged = tap(tree::Id::Close.into());
        assert_eq!(staged, before, "Done is yet to be tapped");
        let after = tap(select::Id::Done.into());
        assert_eq!(after.trail(3), "Physics / Rivers");
        assert_eq!([2, 5].map(|n| after.at(&note(n))), [3, 3]);
        assert_eq!(tap(select::Id::Undo.into()), before);
        tap(select::Id::Done.into());
        let says = shelf.undo.as_ref().unwrap();
        assert_eq!(says.summary, "2 documents moved to “Rivers”");
    }

    #[test]
    fn deleting_waits_until_undo_is_gone() {
        let (mut shelf, ports, tasks) = shelf();
        shelf.press(DOC);
        shelf.choose(select::Id::Toggle(Action::Delete), &ports);
        shelf.choose(select::Id::Done, &ports);
        assert!(shelf.shown() == 0);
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
        shelf.press(DOC);
        shelf.choose(select::Id::About, &ports);
        let (thumb, about) = shelf
            .card_of(shelf.about.as_ref().unwrap().doc, (1620, 2160))
            .unwrap();
        assert_eq!(thumb.bounds().map(|b| b.0), Some(60));
        assert_eq!(about.title, "Note");
        shelf.close();
        assert!(shelf.about.is_none() && shelf.selecting());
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
            shelf.press(DOC);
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
            assert_eq!(shelf.about.is_none(), closes, "{end:?}");
        });
    }

    #[test]
    fn a_title_tapped_twice_is_added_to() {
        let size = (1620, 2160);
        let (mut shelf, ports, _tasks) = shelf();
        shelf.press(DOC);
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
        shelf.press(doc(0));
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
                shelf.press(DOC);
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
        shelf.press(DOC);
        shelf.pick(DOC);
        assert!(!shelf.selecting());
    }

    #[test]
    fn the_mark_is_up_while_a_file_is_read_and_parsed() {
        let dir = tempdir().unwrap();
        let mark = dir.path().join("covering");
        let media = Digest::of(&letter(1));
        let doc = DocID::new([9; 16]);
        let meta = Meta {
            count: Some(1),
            ..Meta::new("Bad".into(), Stamp(1))
        };
        let (store, tasks) = channel();
        let (seen, marks) = channel();
        let watch = mark.clone();
        let mut held = Store::open(&dir.path().join("store")).unwrap();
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
                        let _ = seen.send(watch.exists());
                        act(&mut held).unwrap();
                    },
                    _ => {},
                })
        });
        let ports =
            Ports::new(channel().0, store, channel().0).marking(mark.clone());
        let mut shelf = Shelf::new(vec![(doc, meta)]);
        shelf.fill(&ports, (1620, 2160), &Settings::default());
        let drawn = shelf.previews.contains_key(&doc);
        let marked = marks.recv().unwrap();
        assert!(drawn, "the preview is drawn");
        assert!(
            marked,
            "a fault opening the file spares it next start"
        );
        assert!(!mark.exists(), "and the mark is down after");
    }
}
