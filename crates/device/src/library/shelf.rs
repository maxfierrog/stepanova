//! # Shelf Module
//!
//! The library's state: every document's catalog entry, the previews drawn
//! so far, the multiselect in progress, and what Undo would restore after
//! Done. Hidden documents stay in the catalog but off the grid, which shows
//! the newest opened first. Deleting waits until Undo is gone. With one
//! document selected, the About card can open over the grid, and the bar
//! hides while it is open.

use stepanova_core::geom::Point;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Meta;
use stepanova_core::profile::Open;

use std::cmp::Reverse;
use std::collections::HashMap;
use std::collections::HashSet;
use std::hash::Hash;
use std::sync::Arc;

use crate::canvas::note::Note;
use crate::canvas::preview::cover;
use crate::canvas::preview::preview;
use crate::canvas::viewport::Viewport;
use crate::library::about;
use crate::library::about::About;
use crate::library::grid;
use crate::library::grid::Card;
use crate::library::select;
use crate::library::select::Selection;
use crate::os::clock::day;
use crate::ports::Ports;
use crate::reader::pdf;
use crate::reader::pdf::Book;
use crate::reader::pdf::Bytes;
use crate::store::docs::Task;
use crate::ui::geom::Area;
use crate::ui::scene::Picture;
use crate::ui::scene::Scene;

/* API STRUCTURES */

/// The documents in the library.
pub(crate) struct Shelf {
    previews: HashMap<DocID, Picture>,
    catalog: Vec<(DocID, Meta)>,
    select: Option<Selection>,
    failed: HashSet<DocID>,
    about: Option<DocID>,
    undo: Option<Undo>,
    skip: usize,
}

/* STRUCTURES */

/// What Undo restores after Done: the selection with its toggles, the
/// entries as they were, and the documents deleted only once Undo is gone.
struct Undo {
    before: Vec<(DocID, Meta)>,
    selection: Selection,
    deleted: Vec<DocID>,
    summary: String,
}

/* IMPLEMENTATIONS */

impl Shelf {
    /// The library of `catalog`, with no previews drawn yet.
    pub(crate) fn new(catalog: Vec<(DocID, Meta)>) -> Self {
        Self {
            previews: HashMap::new(),
            select: None,
            failed: HashSet::new(),
            about: None,
            undo: None,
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
            self.previews.insert(doc, picture);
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
                !meta.hidden && !drawn && !self.failed.contains(doc)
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
                    let bytes = Arc::new(Bytes::Mapped(ports.media(media)?));
                    let book = Book::open(bytes, media)?;
                    let page = last
                        .and_then(|v| v.page)
                        .unwrap_or(0);
                    cover(&book, &l.doc, page as usize)
                });
                match picture {
                    Some(picture) => drop(self.previews.insert(doc, picture)),
                    None => drop(self.failed.insert(doc)),
                }
            });
    }

    /// Scrolls the grid by `rows` rows of a `size` screen, down if
    /// positive, as far as the last row. Returns whether it moved.
    pub(crate) fn scroll(&mut self, rows: i32, size: (i32, i32)) -> bool {
        let (columns, shown) = grid::fits(size);
        let total = self
            .sorted()
            .len()
            .div_ceil(columns.max(1));
        let last = total.saturating_sub(shown);
        let top = self.skip / columns.max(1);
        let top = top
            .saturating_add_signed(rows as isize)
            .min(last);
        let skip = top * columns;
        let moved = skip != self.skip;
        self.skip = skip;
        moved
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

    /// Adds the grid, the multiselect bar, and Undo on a `size` screen.
    pub(crate) fn view<I>(&self, scene: &mut Scene<I>, size: (i32, i32))
    where
        I: Copy
            + Eq
            + Hash
            + From<grid::Id>
            + From<select::Id>
            + From<about::Id>,
    {
        let cards = self.cards();
        let skip = self.skip.min(cards.len());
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
        if let Some(undo) = &self.undo {
            select::undo(scene, size, &undo.summary);
        }
    }
}

/* Utilities for Shelf */

impl Shelf {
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
        let dates = format!(
            "{} {} · Opened {}",
            made(meta),
            day(meta.created),
            day(meta.opened)
        );
        let kind = match meta.pages {
            Some(1) => "PDF · 1 page · On device".to_owned(),
            Some(n) => format!("PDF · {n} pages · On device"),
            None => "Note · On device".to_owned(),
        };
        let about = About {
            facts: vec![kind, dates],
            title: meta.title.clone(),
        };
        Some((
            grid::place(n.checked_sub(self.skip)?, size)?,
            about,
        ))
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
                date: format!("{} {}", made(&meta), day(meta.created)),
                chosen: self
                    .select
                    .as_ref()
                    .map(|s| s.has(doc)),
                preview: self.previews.get(&doc).cloned(),
                locked: meta.locked,
                title: meta.title,
                doc,
            })
            .collect()
    }
}

/// How a document came to the library: a note is created, a PDF added.
fn made(meta: &Meta) -> &'static str {
    match meta.pages {
        Some(_) => "Added",
        None => "Created",
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::codec::Ext;

    use std::sync::mpsc::Receiver;
    use std::sync::mpsc::channel;

    use stepanova_core::version::Stamp;

    use crate::library::select::Action;

    const DOC: DocID = DocID::new([7; 16]);

    fn shelf() -> (Shelf, Ports, Receiver<Task>) {
        let (screen, _cmds) = channel();
        let (store, tasks) = channel();
        let meta = Meta {
            title: "Note".to_owned(),
            ext: Ext::default(),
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
}
