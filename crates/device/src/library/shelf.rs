//! # Shelf Module
//!
//! The library's state: every document's catalog entry, the previews drawn
//! so far, the multiselect in progress, and what Undo would restore after
//! Done. Hidden documents stay in the catalog but off the grid, which shows
//! the newest opened first, in the sections the person divided it into.
//! Deleting waits until Undo is gone. With one document selected, the About
//! card can open over the grid, and the bar hides while it is open. The
//! library has screens: search, then the grid. Holding blank space or a
//! section's title there arranges the sections (see the arrange module).
//! A floating indicator at the bottom centre shows them, the current one
//! marked, unless a multiselect, its Undo, the About card or the keyboard
//! is up.

use stepanova_core::hash::DocID;
use stepanova_core::meta::Change;
use stepanova_core::meta::Meta;
use stepanova_core::profile::Open;
use stepanova_core::shelves::Filter;
use stepanova_core::shelves::Order;
use stepanova_core::shelves::Section;
use stepanova_core::shelves::Shelves;

use std::cmp::Reverse;
use std::collections::HashMap;
use std::collections::HashSet;
use std::hash::Hash;

use crate::canvas::paper::Paper;
use crate::library::about;
use crate::library::about::About;
use crate::library::arrange;
use crate::library::arrange::Arranging;
use crate::library::arrange::Upshot;
use crate::library::catalog::Catalog;
use crate::library::content::Hits;
use crate::library::grid;
use crate::library::grid::Card;
use crate::library::grid::Grid;
use crate::library::plots::Plot;
use crate::library::plots::plots;
use crate::library::search;
use crate::library::search::Chosen;
use crate::library::search::Search;
use crate::library::select;
use crate::library::select::Batch;
use crate::library::select::Selection;
use crate::ports::Arrival;
use crate::ports::Location;
use crate::ports::Outcome;
use crate::ports::Ports;
use crate::ports::Query;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
use crate::ui::icon::Icon;
use crate::ui::paint::Class;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Picture;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::ICON_DEFAULT;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::widget;

/* CONSTANTS */

/// The library's screens: search, then the grid.
const SCREENS: usize = 2;
const INDICATOR: i32 = 88;
const FOOT: i32 = 28;
const PAD: i32 = 40;
const GAP: i32 = 48;
const MARK: i32 = 30;

/* ENUMERATIONS */

/// The widgets of the screen indicator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    Search(search::Id),
    Select(select::Id),
    About(about::Id),
    Grid(grid::Id),
    Arrange(arrange::Id),
    /// The indicator's mark for the screen with this number; search is 0.
    Screen(usize),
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
    spared: HashSet<DocID>,
    about: Option<DocID>,
    undo: Option<Undo>,
    search: Search,
    screen: usize,
    arranging: Option<Arranging>,
    skips: HashMap<u32, usize>,
    shelves: Shelves,
}

/* STRUCTURES */

/// A document's preview, at the grid's size and at a search result's.
struct Preview {
    full: Picture,
    mini: Option<Picture>,
}

/// What Undo restores after Done: the selection with its toggles, the
/// entries as they were, and the documents deleted only once Undo is gone.
struct Undo {
    before: Vec<(DocID, Meta)>,
    selection: Selection,
    deleted: Vec<DocID>,
    summary: String,
}

/* IMPLEMENTATIONS */

impl From<search::Id> for Id {
    fn from(id: search::Id) -> Self {
        Id::Search(id)
    }
}

impl From<select::Id> for Id {
    fn from(id: select::Id) -> Self {
        Id::Select(id)
    }
}

impl From<about::Id> for Id {
    fn from(id: about::Id) -> Self {
        Id::About(id)
    }
}

impl From<arrange::Id> for Id {
    fn from(id: arrange::Id) -> Self {
        Self::Arrange(id)
    }
}

impl From<grid::Id> for Id {
    fn from(id: grid::Id) -> Self {
        Id::Grid(id)
    }
}

impl Preview {
    /// The preview `full`, with its copy for search results.
    fn of(full: Picture) -> Self {
        let (w, h) = search::MINI;
        let mini = full.shrunk(w as u32, h as u32);
        Self { full, mini }
    }
}

impl Shelf {
    /// Takes the server as in reach, or not.
    pub(crate) fn link(&mut self, online: bool) {
        self.search.link(online);
    }

    /// Takes what a search of content for `query` found; whether it is the
    /// one shown.
    pub(crate) fn found(&mut self, query: &str, hits: Hits) -> bool {
        self.search.found(query, hits) && self.screen == 0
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
            search: Search::default(),
            about: None,
            undo: None,
            screen: 1,
            catalog: Catalog::new(catalog),
            shelves: Shelves::default(),
            skips: HashMap::new(),
            arranging: None,
        }
    }

    /// The same library, divided as `shelves` says.
    pub(crate) fn divided(self, shelves: Shelves) -> Self {
        Self { shelves, ..self }
    }

    /// How the library is divided.
    pub(crate) fn shelves(&self) -> &Shelves {
        &self.shelves
    }

    /// Shows documents again, if the library was being arranged.
    pub(crate) fn settle(&mut self) {
        self.arranging = None;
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

    /// Files `doc` under `meta`, replacing its old entry, with `picture` as
    /// its preview if there is one.
    pub(crate) fn file(
        &mut self,
        doc: DocID,
        meta: Meta,
        picture: Option<Picture>,
    ) {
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

    /// Draws the previews still missing, on a `size` screen, showing what
    /// `thumbs` says: the first page or screen, or the last one left.
    pub(crate) fn fill(
        &mut self,
        ports: &Ports,
        size: (i32, i32),
        thumbs: Open,
    ) {
        let (plots, _) = plots(&self.shelves, size);
        let hidden = plots
            .iter()
            .any(|plot| plot.section.filter == Filter::Hidden);
        let missing: Vec<(DocID, Meta)> = self
            .catalog
            .recent()
            .iter()
            .chain(
                self.catalog
                    .hidden()
                    .iter()
                    .filter(|_| hidden),
            )
            .filter(|(doc, _)| {
                let drawn = self.previews.contains_key(doc);
                let skip =
                    self.failed.contains(doc) || self.spared.contains(doc);
                !drawn && !skip
            })
            .cloned()
            .collect();
        missing
            .into_iter()
            .for_each(|(doc, meta)| {
                let last = match thumbs {
                    Open::Last => meta.last,
                    Open::First => None,
                };
                ports.covering(Some(doc));
                let picture = ports.load(doc).and_then(|loaded| {
                    let mut paper = Paper::of(&loaded.doc, ports)?;
                    let view = paper.start(last, size.0);
                    let mut note = paper.note(loaded.doc, view);
                    note.develop(ports);
                    paper.develop(ports);
                    paper.cover(&note, size)
                });
                ports.covering(None);
                match picture {
                    Some(picture) => {
                        self.previews
                            .insert(doc, Preview::of(picture));
                    },
                    None => drop(self.failed.insert(doc)),
                }
            });
    }

    /// Applies a tap on the library's widgets on a `size` screen.
    pub(crate) fn tap(
        &mut self,
        id: Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Outcome {
        match id {
            Id::Grid(grid::Id::Doc(doc)) if self.selecting() => {
                self.pick(doc);
                Outcome::Drawn(None)
            },
            Id::Grid(grid::Id::Doc(doc)) => Outcome::Open(doc.into(), None),
            Id::Select(id) => {
                self.choose(id, ports);
                Outcome::Drawn(None)
            },
            Id::About(about::Id::Close | about::Id::Outside) => {
                self.close();
                Outcome::Drawn(None)
            },
            Id::Search(id) => match self.search.tap(id) {
                Some(Chosen::Doc(doc)) => Outcome::Open(doc.into(), None),
                Some(Chosen::Place(path)) => {
                    let to = Location::from(&path);
                    Outcome::Open(to, None)
                },
                Some(Chosen::Content(query)) => {
                    ports.query(Query::Search(query));
                    Outcome::Drawn(None)
                },
                None => Outcome::Drawn(None),
            },
            Id::Screen(n) => {
                let moved = self.show(n);
                self.turned(moved, ports, size)
            },
            Id::Arrange(id) => self.arrange(id, size),
            Id::About(_) | Id::Grid(_) | Id::Indicator => Outcome::Drawn(None),
        }
    }

    /// Applies a touch held on the library's widgets: on a document, it
    /// starts a multiselect; on blank space or a title, arranging the
    /// sections; anywhere else it is a tap.
    pub(crate) fn hold(
        &mut self,
        id: Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Outcome {
        match id {
            Id::Grid(grid::Id::Doc(doc)) if !self.selecting() => {
                self.press(doc);
                Outcome::Drawn(None)
            },
            Id::Grid(grid::Id::Blank) if !self.selecting() => {
                self.forget(ports);
                self.arranging = Some(Arranging::default());
                Outcome::Drawn(Some(page(size)))
            },
            id => self.tap(id, ports, size),
        }
    }

    /// Applies a drag from `from` to `to` on a `size` screen: across, it
    /// turns screens; along, it scrolls what it started on, a section
    /// repainted whole and the search results as their rows change. While
    /// the sections are arranged, it moves the separator it started on.
    pub(crate) fn drag(
        &mut self,
        (from, to): (Point, Point),
        ports: &Ports,
        size: (i32, i32),
    ) -> Outcome {
        if self.about.is_some() {
            return Outcome::Drawn(None);
        }
        if let Some(arranging) = &mut self.arranging {
            return match arranging.drag((from, to), &mut self.shelves, size) {
                true => Outcome::Shelve(Some(page(size))),
                false => Outcome::Drawn(None),
            };
        }
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        if dy.abs() <= dx.abs() {
            let moved = self.turn(dx < 0);
            return self.turned(moved, ports, size);
        }
        if self.screen == 0 {
            let rows = widget::rows(dy, search::RESULT);
            self.search
                .scroll(rows, self.catalog.recent(), size);
            return Outcome::Drawn(None);
        }
        let area = self.scroll(from, dy, size);
        Outcome::Drawn(area.map(|area| (area, Class::Page)))
    }

    /// Shows screen `n`, if there is one and no multiselect holds the
    /// screen; coming to search raises the keyboard. Returns whether it
    /// changed.
    fn show(&mut self, n: usize) -> bool {
        let moved = n < SCREENS && n != self.screen && self.select.is_none();
        if moved {
            self.screen = n;
            match n {
                0 => self.search.focus(),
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
        let (plots, _) = plots(&self.shelves, size);
        let plot = plots
            .iter()
            .find(|plot| plot.area.contains(from))?;
        let grid = Grid::of(plot);
        let count = self.stock(plot.section).len();
        let (columns, _) = grid.fits;
        let before = self.first(plot, count);
        let rows = widget::rows(dy, grid.step);
        let top = before / columns;
        let skip = top.saturating_add_signed(rows as isize) * columns;
        let (spot, area) = (plot.spot, plot.area);
        let skip = skip.min(last(&grid, count));
        self.skips.insert(spot, skip);
        (skip != before).then_some(area)
    }

    /// Never draws the previews of `docs`.
    pub(crate) fn spare(&mut self, docs: HashSet<DocID>) {
        self.spared = docs;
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

    /// Applies a tap on the multiselect bar or on Undo.
    pub(crate) fn choose(&mut self, id: select::Id, ports: &Ports) {
        match id {
            select::Id::Toggle(action) => {
                if let Some(selection) = self.select.as_mut() {
                    selection.tap(action);
                }
            },
            select::Id::About => self.about = self.single(),
            select::Id::Done => self.apply(ports),
            select::Id::Undo => self.revert(ports),
            select::Id::Count | select::Id::Bar => {},
        }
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

    /// Lets go of Undo, deleting for good what Done deleted.
    /// Returns the documents deleted.
    pub(crate) fn forget(&mut self, ports: &Ports) -> Vec<DocID> {
        let Some(undo) = self.undo.take() else {
            return Vec::new();
        };
        undo.deleted
            .iter()
            .for_each(|doc| {
                self.previews.remove(doc);
                ports.delete(*doc);
            });
        undo.deleted
    }

    /// Adds the current screen, then the multiselect bar, Undo, or the
    /// screen indicator, on a `size` screen.
    pub(crate) fn view<I>(&self, scene: &mut Scene<I>, size: (i32, i32))
    where
        I: Copy
            + Eq
            + Hash
            + From<grid::Id>
            + From<select::Id>
            + From<about::Id>
            + From<search::Id>
            + From<arrange::Id>
            + From<Id>,
    {
        match self.screen {
            0 => {
                let minis = |doc| {
                    self.previews
                        .get(&doc)?
                        .mini
                        .clone()
                };
                self.search
                    .view(scene, size, self.catalog.recent(), minis);
            },
            _ => match &self.arranging {
                Some(arranging) => {
                    arranging.view(scene, &self.shelves, size);
                    return;
                },
                None => self.grid(scene, size),
            },
        }
        let typing = self.screen == 0 && self.search.typing();
        let busy = typing || self.select.is_some() || self.about.is_some();
        if let Some(undo) = &self.undo {
            select::undo(scene, size, &undo.summary);
        } else if !busy {
            indicator(scene, size, self.screen);
        }
    }
}

/* Utilities for Shelf */

impl Shelf {
    /// The whole `size` screen, redrawn as a page, if the library `moved`
    /// to another screen; Undo goes with the screen it was on.
    fn turned(
        &mut self,
        moved: bool,
        ports: &Ports,
        size: (i32, i32),
    ) -> Outcome {
        if moved {
            self.forget(ports);
        }
        Outcome::Drawn(moved.then_some(page(size)))
    }

    fn grid<I>(&self, scene: &mut Scene<I>, size: (i32, i32))
    where
        I: Copy
            + Eq
            + Hash
            + From<grid::Id>
            + From<select::Id>
            + From<about::Id>,
    {
        let screen = Area::sized(0, 0, size.0, size.1);
        scene.target(grid::Id::Blank.into(), screen);
        scene.hole(screen);
        let (plots, bars) = plots(&self.shelves, size);
        plots.iter().for_each(|plot| {
            let cards = self.cards(plot);
            grid::view(scene, plot, &cards, plots.len() == 1);
        });
        bars.iter().for_each(|bar| {
            let line = Look::fill(LINE_DEFAULT, 0.0);
            scene.push(grid::Id::Blank.into(), bar.area, line);
        });
        if let Some(card) = self
            .about
            .and_then(|doc| self.card_of(doc, size))
        {
            let (thumb, about) = card;
            about::view(scene, size, thumb, &about);
        } else if let Some(selection) = &self.select {
            select::bar(scene, size, selection);
        }
    }

    fn apply(&mut self, ports: &Ports) {
        let Some(selection) = self.select.take() else {
            return;
        };
        self.about = None;
        let batch = selection.batch();
        let chosen: Vec<DocID> = selection.docs().collect();
        let before = self
            .catalog
            .change(&chosen, |meta| {
                meta.hidden = batch.hide.unwrap_or(meta.hidden);
                meta.locked = batch.lock.unwrap_or(meta.locked);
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
            .map(|(doc, meta)| (doc, flags(meta, batch)))
            .filter(|(_, changes)| !changes.is_empty())
            .for_each(|(doc, changes)| ports.change(doc, changes));
        self.undo = Some(Undo {
            summary: batch.summary(chosen.len()),
            selection,
            deleted,
            before,
        });
    }

    fn revert(&mut self, ports: &Ports) {
        let Some(undo) = self.undo.take() else {
            return;
        };
        let batch = undo.selection.batch();
        undo.before
            .into_iter()
            .for_each(|(doc, meta)| {
                if !undo.deleted.contains(&doc) {
                    ports.change(doc, flags(&meta, batch));
                }
                self.file(doc, meta, None);
            });
        self.select = Some(undo.selection);
    }

    fn single(&self) -> Option<DocID> {
        let mut docs = self.select.as_ref()?.docs();
        let doc = docs.next()?;
        docs.next()
            .is_none()
            .then_some(doc)
    }

    /// Where `doc` shows on a `size` screen, in the first section showing
    /// it, and what its About card says.
    fn card_of(&self, doc: DocID, size: (i32, i32)) -> Option<(Area, About)> {
        let (plots, _) = plots(&self.shelves, size);
        plots.iter().find_map(|plot| {
            let stock = self.stock(plot.section);
            let n = stock
                .iter()
                .position(|(d, _)| *d == doc)?;
            let place = n.checked_sub(self.first(plot, stock.len()))?;
            let (_, meta) = stock[n];
            let about = About {
                facts: about::facts(meta).to_vec(),
                title: meta.title.clone(),
            };
            Some((Grid::of(plot).place(place)?, about))
        })
    }

    /// The first of `count` documents the section of `plot` shows: its
    /// scroll, held within the last screenful as documents come and go.
    fn first(&self, plot: &Plot<'_>, count: usize) -> usize {
        let skip = self.skips.get(&plot.spot);
        skip.map_or(0, |skip| *skip)
            .min(last(&Grid::of(plot), count))
    }

    /// The documents `section` shows, in its order.
    fn stock(&self, section: &Section) -> Vec<(DocID, &Meta)> {
        let all = match section.filter {
            Filter::Hidden => self.catalog.hidden(),
            _ => self.catalog.recent(),
        };
        let mut stock: Vec<(DocID, &Meta)> = all
            .iter()
            .filter(|(_, meta)| match section.filter {
                Filter::Kind(kind) => kind == meta.root,
                Filter::Hidden | Filter::All => true,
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
        match arranging.tap(id, &mut self.shelves) {
            Upshot::Changed => {
                self.skips.clear();
                Outcome::Shelve(None)
            },
            Upshot::Drawn => Outcome::Drawn(None),
            Upshot::Done => {
                self.arranging = None;
                Outcome::Drawn(Some(page(size)))
            },
        }
    }

    /// The documents the section of `plot` shows on the screen.
    fn cards(&self, plot: &Plot<'_>) -> Vec<Card<'_>> {
        let stock = self.stock(plot.section);
        let (across, down) = Grid::of(plot).fits;
        stock
            .iter()
            .skip(self.first(plot, stock.len()))
            .take(across * down)
            .map(|(doc, meta)| {
                let preview = self.previews.get(doc);
                Card {
                    chosen: self
                        .select
                        .as_ref()
                        .map(|s| s.has(*doc)),
                    mini: preview.and_then(|p| p.mini.clone()),
                    preview: preview.map(|p| p.full.clone()),
                    doc: *doc,
                    meta,
                }
            })
            .collect()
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

/// The screen indicator at the bottom centre of a `size` screen, the
/// `current` screen marked: search's icon, then the numbers.
fn indicator<I>(scene: &mut Scene<I>, size: (i32, i32), current: usize)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let kind = |n| if n == current { BODY_STRONG } else { BODY };
    let widths: Vec<i32> = (0..SCREENS)
        .map(|n| match n {
            0 => MARK,
            n => widget::measure(&n.to_string(), kind(n)),
        })
        .collect();
    let inner = widths.iter().sum::<i32>() + GAP * (SCREENS as i32 - 1);
    let width = inner + 2 * PAD;
    let (x, y) = ((size.0 - width) / 2, size.1 - FOOT - INDICATOR);
    let card = Area::sized(x, y, width, INDICATOR);
    let id = Id::Indicator.into();
    let fill = Look::fill(PAPER, RADIUS_L);
    let ring = Look::ring(LINE_STRONG, STROKE_DEFAULT, RADIUS_L);
    scene.push(id, card, fill);
    scene.push(id, card, ring);
    scene.target(id, card);
    scene.hole(card);
    let middle = y + INDICATOR / 2;
    let lefts = widths
        .iter()
        .scan(x + PAD, |left, w| {
            let at = *left;
            *left += w + GAP;
            Some(at)
        });
    let marks = lefts
        .zip(widths.iter())
        .enumerate();
    marks.for_each(|(n, (left, w))| {
        let id = Id::Screen(n).into();
        let (area, look) = match n {
            0 => (
                Area::sized(left, middle - MARK / 2, MARK, MARK),
                Look::Icon {
                    color: ICON_DEFAULT,
                    icon: Icon::Search,
                },
            ),
            n => (
                Area::sized(left, middle - 18, *w, 36),
                Look::label(
                    &n.to_string(),
                    kind(n),
                    TEXT_PRIMARY,
                    Align::Center,
                ),
            ),
        };
        scene.push(id, area, look);
        let reach = Area::sized(left - GAP / 2, y, w + GAP, INDICATOR);
        scene.target(id, reach);
    });
}

/// The changes that give an entry the flags `meta` has, of those `batch`
/// sets: the only fields a multiselect changes, and an untouched toggle
/// changes nothing.
fn flags(meta: &Meta, batch: Batch) -> Vec<Change> {
    let hidden = batch
        .hide
        .map(|_| Change::Hidden(meta.hidden));
    let locked = batch
        .lock
        .map(|_| Change::Locked(meta.locked));
    hidden
        .into_iter()
        .chain(locked)
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::meta::Root;

    use crate::store::docs::Task;

    use stepanova_core::codec::Ext;
    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::Pdf;
    use stepanova_core::hash::Hash as Digest;

    use std::env;
    use std::fs;
    use std::fs::File;
    use std::process;
    use std::sync::mpsc::Receiver;
    use std::sync::mpsc::channel;
    use std::thread;

    use stepanova_core::version::Stamp;

    use crate::library::select::Action;
    use crate::os::map::Map;
    use crate::reader::pdf::test::letter;
    use crate::store::docs::Loaded;

    const DOC: DocID = DocID::new([7; 16]);

    /// The library's widgets, as the app keys them.

    #[test]
    fn hiding_what_a_scrolled_grid_shows_keeps_the_rest_in_view() {
        let size = (1620, 2160);
        let meta = |n: u8| Meta {
            title: format!("Note {n}"),
            ext: Ext::default(),
            synced: None,
            root: Root::Canvas,
            links: Vec::new(),
            mints: Vec::new(),
            created: Stamp(1),
            opened: Stamp(100 - i64::from(n)),
            hidden: false,
            locked: false,
            pages: None,
            last: None,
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
        let meta = Meta {
            synced: None,
            root: Root::Canvas,
            links: Vec::new(),
            title: "Note".to_owned(),
            ext: Ext::default(),
            mints: Vec::new(),
            created: Stamp(1),
            opened: Stamp(1),
            hidden: false,
            locked: false,
            pages: None,
            last: None,
        };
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
        shelf.fill(&ports, (1620, 2160), Open::First);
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
        shelf.choose(select::Id::Undo, &ports);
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
                vec![Change::Hidden(true)],
                vec![Change::Hidden(false)]
            ],
            "an untouched Lock toggle changes nothing"
        );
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
        shelf.shelves = Shelves::Section(Section {
            filter: Filter::Hidden,
            ..Section::default()
        });
        assert!(shown(&shelf), "in a section of the hidden");
        toggle(&mut shelf);
        assert!(!shown(&shelf), "hidden no more");
        assert_eq!(shelf.shown(), 1);
    }

    #[test]
    fn hiding_from_multiselect_can_be_undone() {
        let (mut shelf, ports, tasks) = shelf();
        shelf.press(DOC);
        assert!(shelf.selecting());
        shelf.choose(select::Id::Toggle(Action::Hide), &ports);
        shelf.choose(select::Id::Done, &ports);
        assert!(shelf.shown() == 0);
        let meta = tasks.try_recv();
        let hidden = Change::Hidden(true);
        let hides = |changes: &Vec<Change>| changes.contains(&hidden);
        assert!(
            matches!(meta, Ok(Task::Entry { changes, .. }) if hides(&changes))
        );
        shelf.choose(select::Id::Undo, &ports);
        assert_eq!(shelf.shown(), 1);
        assert!(shelf.selecting());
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
            .card_of(shelf.about.unwrap(), (1620, 2160))
            .unwrap();
        assert_eq!(thumb.bounds().map(|b| b.0), Some(60));
        assert_eq!(about.title, "Note");
        shelf.close();
        assert!(shelf.about.is_none() && shelf.selecting());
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
        let dir = env::temp_dir().join(format!("mark-{}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (file, mark) = (dir.join("object"), dir.join("covering"));
        fs::write(&file, letter(1)).unwrap();
        let media = Digest::of(b"object");
        let doc = DocID::new([9; 16]);
        let meta = Meta {
            synced: None,
            root: Root::Canvas,
            links: Vec::new(),
            title: "Bad".to_owned(),
            ext: Ext::default(),
            mints: Vec::new(),
            created: Stamp(1),
            opened: Stamp(1),
            hidden: false,
            locked: false,
            pages: Some(1),
            last: None,
        };
        let (store, tasks) = channel();
        let (seen, marks) = channel();
        let (path, watch) = (file.clone(), mark.clone());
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
                    Task::Media { reply, .. } => {
                        let _ = seen.send(watch.exists());
                        let map =
                            Map::new(&File::open(&path).unwrap()).unwrap();
                        let _ = reply.send(Ok(map));
                    },
                    _ => {},
                })
        });
        let ports =
            Ports::new(channel().0, store, channel().0).marking(mark.clone());
        let mut shelf = Shelf::new(vec![(doc, meta)]);
        shelf.fill(&ports, (1620, 2160), Open::First);
        let drawn = shelf.previews.contains_key(&doc);
        let marked = marks.recv().unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(drawn, "the preview is drawn");
        assert!(
            marked,
            "a fault opening the file spares it next start"
        );
        assert!(!mark.exists(), "and the mark is down after");
    }
}
