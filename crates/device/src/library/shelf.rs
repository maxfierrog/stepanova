//! # Shelf Module
//!
//! The library's state: every document's catalog entry, the previews drawn
//! so far, the multiselect in progress, and what Undo would restore after
//! Done. Hidden documents stay in the catalog but off the grid, which shows
//! the newest opened first. Deleting waits until Undo is gone. With one
//! document selected, the About card can open over the grid, and the bar
//! hides while it is open. The library has screens: search, then the grid.
//! A floating indicator at the bottom centre shows them, the current one
//! marked, unless a multiselect, its Undo, the About card or the keyboard
//! is up.

use stepanova_core::geom::Point;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Meta;
use stepanova_core::profile::Open;

use std::cmp::Reverse;
use std::collections::HashMap;
use std::collections::HashSet;
use std::hash::Hash;

use crate::canvas::note::Note;
use crate::canvas::preview::cover;
use crate::canvas::preview::preview;
use crate::canvas::viewport::Viewport;
use crate::library::about;
use crate::library::about::About;
use crate::library::grid;
use crate::library::grid::Card;
use crate::library::search;
use crate::library::search::Search;
use crate::library::select;
use crate::library::select::Selection;
use crate::os::clock::day;
use crate::ports::Ports;
use crate::reader::pdf;
use crate::store::docs::Task;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Picture;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::ICON_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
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
    /// The screen with this number; search is 0.
    Screen(usize),
    Indicator,
}

/* API STRUCTURES */

/// The documents in the library.
pub(crate) struct Shelf {
    previews: HashMap<DocID, Preview>,
    catalog: Vec<(DocID, Meta)>,
    select: Option<Selection>,
    failed: HashSet<DocID>,
    spared: HashSet<DocID>,
    about: Option<DocID>,
    undo: Option<Undo>,
    search: Search,
    screen: usize,
    skip: usize,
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

impl Preview {
    /// The preview `full`, with its copy for search results.
    fn of(full: Picture) -> Self {
        let (w, h) = search::MINI;
        let mini = full.shrunk(w as u32, h as u32);
        Self { full, mini }
    }
}

impl Shelf {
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
            skip: 0,
            catalog,
        }
    }

    /// The catalog entry of `doc`, if the grid shows it.
    pub(crate) fn entry(&self, doc: DocID) -> Option<Meta> {
        self.catalog
            .iter()
            .find(|(d, meta)| *d == doc && !meta.hidden)
            .map(|(_, meta)| meta.clone())
    }

    /// Files `doc` under `meta`, replacing its old entry, with `picture` as
    /// its preview if there is one.
    pub(crate) fn file(
        &mut self,
        doc: DocID,
        meta: Meta,
        picture: Option<Picture>,
    ) {
        self.catalog
            .retain(|(d, _)| *d != doc);
        self.catalog.push((doc, meta));
        if let Some(picture) = picture {
            self.previews
                .insert(doc, Preview::of(picture));
        }
    }

    /// Draws the previews still missing, on a `size` screen, showing what
    /// `thumbs` says: the first page or screen, or the last one left.
    pub(crate) fn fill(
        &mut self,
        ports: &Ports,
        size: (i32, i32),
        thumbs: Open,
    ) {
        let missing: Vec<(DocID, Meta)> = self
            .catalog
            .iter()
            .filter(|(doc, meta)| {
                let drawn = self.previews.contains_key(doc);
                let skip =
                    self.failed.contains(doc) || self.spared.contains(doc);
                !meta.hidden && !drawn && !skip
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
                let picture = ports.load(doc).and_then(|l| {
                    let Some(media) = pdf::media(&l.doc) else {
                        let origin = Point::default();
                        let view = last.map(|v| Viewport::from(v, origin));
                        let view = view.unwrap_or_default();
                        return preview(&Note::open(l.doc, None), view, size.0);
                    };
                    let page = last
                        .and_then(|v| v.page)
                        .unwrap_or(0) as usize;
                    ports.covering(Some(doc));
                    let picture = ports
                        .book(media)
                        .and_then(|book| cover(&book, &l.doc, page));
                    ports.covering(None);
                    picture
                });
                match picture {
                    Some(picture) => {
                        self.previews
                            .insert(doc, Preview::of(picture));
                    },
                    None => drop(self.failed.insert(doc)),
                }
            });
    }

    /// Shows screen `n`, if there is one and no multiselect holds the
    /// screen; coming to search raises the keyboard. Returns whether it
    /// changed.
    pub(crate) fn show(&mut self, n: usize) -> bool {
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
    pub(crate) fn turn(&mut self, next: bool) -> bool {
        let n = match next {
            true => self.screen + 1,
            false => self.screen.wrapping_sub(1),
        };
        self.show(n)
    }

    /// Applies a tap on search's `id`. Returns the document to open, if
    /// any.
    pub(crate) fn seek(&mut self, id: search::Id) -> Option<DocID> {
        self.search.tap(id)
    }

    /// Scrolls the current screen of a `size` screen by a drag `dy`
    /// pixels down, by whole rows, at least one, as far as the last.
    /// Returns whether it moved.
    pub(crate) fn scroll(&mut self, dy: i32, size: (i32, i32)) -> bool {
        if self.screen == 0 {
            let rows = rows(dy, search::RESULT);
            return self
                .search
                .scroll(rows, &self.sorted(), size);
        }
        let rows = rows(dy, grid::ROW);
        let (columns, _) = grid::fits(size);
        let before = self.first(size);
        let top = before / columns.max(1);
        self.skip = top.saturating_add_signed(rows as isize) * columns;
        self.skip = self.first(size);
        self.skip != before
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
        if self.entry(doc).is_none() {
            return;
        }
        if self.select.is_none() {
            self.select = Some(Selection::new(doc, &self.catalog));
        }
    }

    /// Selects or deselects `doc`, ending the multiselect once nothing is
    /// selected.
    pub(crate) fn pick(&mut self, doc: DocID) {
        if self.entry(doc).is_none() {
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
    pub(crate) fn choose(&mut self, id: select::Id, ports: &mut Ports) {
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
        self.sorted().len()
    }

    /// Lets go of Undo, deleting for good what Done deleted.
    pub(crate) fn forget(&mut self, ports: &mut Ports) {
        let Some(undo) = self.undo.take() else {
            return;
        };
        undo.deleted
            .into_iter()
            .for_each(|doc| {
                self.previews.remove(&doc);
                ports.keep(Task::Delete { doc });
            });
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
                    .view(scene, size, &self.sorted(), minis);
            },
            _ => self.grid(scene, size),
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
    fn grid<I>(&self, scene: &mut Scene<I>, size: (i32, i32))
    where
        I: Copy
            + Eq
            + Hash
            + From<grid::Id>
            + From<select::Id>
            + From<about::Id>,
    {
        let cards = self.cards();
        let skip = self.first(size).min(cards.len());
        grid::view(scene, size, &cards[skip..]);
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

    fn apply(&mut self, ports: &mut Ports) {
        let Some(selection) = self.select.take() else {
            return;
        };
        self.about = None;
        let batch = selection.batch();
        let chosen: Vec<DocID> = selection.docs().collect();
        let before: Vec<(DocID, Meta)> = self
            .catalog
            .iter()
            .filter(|(doc, _)| chosen.contains(doc))
            .cloned()
            .collect();
        let deleted = match batch.delete {
            true => chosen.clone(),
            false => Vec::new(),
        };
        self.catalog
            .retain(|(doc, _)| !deleted.contains(doc));
        self.catalog
            .iter_mut()
            .filter(|(doc, _)| chosen.contains(doc))
            .for_each(|(doc, meta)| {
                meta.hidden = batch.hide.unwrap_or(meta.hidden);
                meta.locked = batch.lock.unwrap_or(meta.locked);
                let meta = meta.clone();
                ports.keep(Task::Meta { meta, doc: *doc });
            });
        self.undo = Some(Undo {
            summary: batch.summary(chosen.len()),
            selection,
            deleted,
            before,
        });
    }

    fn revert(&mut self, ports: &mut Ports) {
        let Some(undo) = self.undo.take() else {
            return;
        };
        undo.before
            .into_iter()
            .for_each(|(doc, meta)| {
                if !undo.deleted.contains(&doc) {
                    let meta = meta.clone();
                    ports.keep(Task::Meta { meta, doc });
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

    /// The thumbnail `doc` hangs from on a `size` screen, and what its About
    /// card says.
    fn card_of(&self, doc: DocID, size: (i32, i32)) -> Option<(Area, About)> {
        let sorted = self.sorted();
        let n = sorted
            .iter()
            .position(|(d, _)| *d == doc)?;
        let (_, meta) = &sorted[n];
        let about = About {
            facts: about::facts(meta).to_vec(),
            title: meta.title.clone(),
        };
        Some((
            grid::place(n.checked_sub(self.first(size))?, size)?,
            about,
        ))
    }

    /// The first card shown on a `size` screen: the scroll, held within the
    /// last screenful as documents come and go.
    fn first(&self, size: (i32, i32)) -> usize {
        let (columns, shown) = grid::fits(size);
        let rows = self
            .sorted()
            .len()
            .div_ceil(columns.max(1));
        let last = rows.saturating_sub(shown) * columns;
        self.skip.min(last)
    }

    fn sorted(&self) -> Vec<(DocID, Meta)> {
        let mut sorted: Vec<(DocID, Meta)> = self
            .catalog
            .iter()
            .filter(|(_, meta)| !meta.hidden)
            .cloned()
            .collect();
        sorted.sort_by_key(|(_, meta)| Reverse(meta.opened));
        sorted
    }

    fn cards(&self) -> Vec<Card> {
        self.sorted()
            .into_iter()
            .map(|(doc, meta)| Card {
                date: format!("{} {}", about::made(&meta), day(meta.created)),
                chosen: self
                    .select
                    .as_ref()
                    .map(|s| s.has(doc)),
                preview: self
                    .previews
                    .get(&doc)
                    .map(|p| p.full.clone()),
                locked: meta.locked,
                title: meta.title,
                doc,
            })
            .collect()
    }
}

/// The rows of `height` pixels a drag of `dy` pixels down scrolls: as many
/// as it nearly covers, at least one, down the list if it went up.
fn rows(dy: i32, height: i32) -> i32 {
    let rows = ((dy.abs() + height / 2) / height).max(1);
    if dy < 0 { rows } else { -rows }
}

/// The screen indicator at the bottom centre of a `size` screen, the
/// `current` screen marked: search's icon, then the numbers.
fn indicator<I>(scene: &mut Scene<I>, size: (i32, i32), current: usize)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let kind = |n| if n == current { BODY_STRONG } else { BODY };
    let ink = |n| if n == current { TEXT_PRIMARY } else { TEXT_SECONDARY };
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
    let fill = Look::Fill {
        radius: RADIUS_L,
        color: PAPER,
    };
    let ring = Look::Ring {
        width: STROKE_DEFAULT,
        color: LINE_STRONG,
        radius: RADIUS_L,
    };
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
                    color: if n == current { ICON_DEFAULT } else { ink(n) },
                    icon: Icon::Search,
                },
            ),
            n => (
                Area::sized(left, middle - 18, *w, 36),
                Look::Label {
                    text: n.to_string(),
                    align: Align::Center,
                    color: ink(n),
                    kind: kind(n),
                },
            ),
        };
        scene.push(id, area, look);
        let reach = Area::sized(left - GAP / 2, y, w + GAP, INDICATOR);
        scene.target(id, reach);
    });
}

#[cfg(test)]
mod test {
    use super::*;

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
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    enum Hit {
        Select(select::Id),
        Search(search::Id),
        About(about::Id),
        Grid(grid::Id),
        Shelf(Id),
    }

    impl From<select::Id> for Hit {
        fn from(id: select::Id) -> Self {
            Hit::Select(id)
        }
    }

    impl From<about::Id> for Hit {
        fn from(id: about::Id) -> Self {
            Hit::About(id)
        }
    }

    impl From<search::Id> for Hit {
        fn from(id: search::Id) -> Self {
            Hit::Search(id)
        }
    }

    impl From<Id> for Hit {
        fn from(id: Id) -> Self {
            Hit::Shelf(id)
        }
    }

    impl From<grid::Id> for Hit {
        fn from(id: grid::Id) -> Self {
            Hit::Grid(id)
        }
    }

    #[test]
    fn hiding_what_a_scrolled_grid_shows_keeps_the_rest_in_view() {
        let size = (1620, 2160);
        let meta = |n: u8| Meta {
            title: format!("Note {n}"),
            ext: Ext::default(),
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
            shelf.scroll(-10 * grid::ROW, size),
            "ten rows down"
        );
        (8..16u8).for_each(|n| {
            let hidden = Meta {
                hidden: true,
                ..meta(n)
            };
            shelf.file(DocID::new([n; 16]), hidden, None);
        });
        let mut scene: Scene<Hit> = Scene::new();
        shelf.view(&mut scene, size);
        let first = DocID::new([0; 16]);
        let shown = scene
            .nodes()
            .iter()
            .any(|node| node.id == Hit::Grid(grid::Id::Doc(first)));
        assert!(shown, "the first document is back in view");
    }

    fn shelf() -> (Shelf, Ports, Receiver<Task>) {
        let (screen, _cmds) = channel();
        let (store, tasks) = channel();
        let meta = Meta {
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
    fn hiding_from_multiselect_can_be_undone() {
        let (mut shelf, mut ports, tasks) = shelf();
        shelf.press(DOC);
        assert!(shelf.selecting());
        shelf.choose(select::Id::Toggle(Action::Hide), &mut ports);
        shelf.choose(select::Id::Done, &mut ports);
        assert!(shelf.cards().is_empty());
        let meta = tasks.try_recv();
        assert!(matches!(meta, Ok(Task::Meta { meta, .. }) if meta.hidden));
        shelf.choose(select::Id::Undo, &mut ports);
        assert_eq!(shelf.cards().len(), 1);
        assert!(shelf.selecting());
    }

    #[test]
    fn deleting_waits_until_undo_is_gone() {
        let (mut shelf, mut ports, tasks) = shelf();
        shelf.press(DOC);
        shelf.choose(select::Id::Toggle(Action::Delete), &mut ports);
        shelf.choose(select::Id::Done, &mut ports);
        assert!(shelf.cards().is_empty());
        assert!(tasks.try_recv().is_err());
        shelf.forget(&mut ports);
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Delete { .. })
        ));
        assert!(!shelf.undoable());
    }

    #[test]
    fn one_selected_document_opens_its_about_card() {
        let (mut shelf, mut ports, _tasks) = shelf();
        shelf.press(DOC);
        shelf.choose(select::Id::About, &mut ports);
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
                        let _ = reply.send(Some(Loaded { doc, seq: 0 }));
                    },
                    Task::Media { reply, .. } => {
                        let _ = seen.send(watch.exists());
                        let map =
                            Map::new(&File::open(&path).unwrap()).unwrap();
                        let _ = reply.send(Some(map));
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
