//! # Finding Module
//!
//! The sheet's part in looking for something in a book: what the outline
//! overlay lists and what a tap on it does, where the places found are on
//! the pages, and the way to each. Going to one shows its page as a page
//! turn does, or, if that leaves it out of sight, as far down it as shows
//! it; nothing moves for one that is in sight already.

use stepanova_core::color::Color;
use stepanova_core::geom::Rect;
use stepanova_core::hash::DocID;

use crate::canvas::sheet::Card;
use crate::canvas::sheet::Sheet;
use crate::overlay::finder;
use crate::overlay::outline;
use crate::overlay::outline::Listing;
use crate::ports::Ports;
use crate::reader::volume::Said;
use stepanova_ui::geom::Area;
use stepanova_ui::list::Scroll;
use stepanova_ui::paint::Class;
use stepanova_ui::pixels::BLACK;
use stepanova_ui::pixels::Pixels;

/* CONSTANTS */

/// How far around a place its mark goes, in panel pixels, and how wide the
/// outline of the one gone to is.
const ROUND: i32 = 4;
const LINE: i32 = 2;

/* IMPLEMENTATIONS */

impl Sheet {
    /// What the outline overlay lists: nothing unless the note is a book.
    pub(super) fn listing(&self) -> Option<Listing<'_>> {
        let reading = self.paper.book()?;
        Some(Listing {
            at: reading.at(&self.note.view()),
            title: &self.entry.meta.title,
            entries: reading.contents(),
            finder: &self.finder,
        })
    }

    /// Opens the outline overlay on a `size` screen, once the book is set:
    /// ready to be typed into where there is nothing else to do in it.
    pub(super) fn contents(&mut self, size: (i32, i32)) {
        let bare = match self.paper.book() {
            Some(reading) if !reading.unset() => reading.contents().is_empty(),
            _ => return,
        };
        if bare && self.finder.places().is_none() {
            self.finder.focus();
        }
        self.card = self
            .listing()
            .map(|listing| Card::Outline(listing.opened(size)));
    }

    /// Applies a tap on the outline overlay on a `size` screen: an entry or
    /// a place found is gone to and closes it, as do Close and a tap
    /// outside; the card itself keeps it.
    pub(super) fn choose(
        &mut self,
        id: outline::Id,
        ports: &Ports,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        let marked = self.shaded();
        let listed = self.finder.places().is_some();
        match id {
            outline::Id::Key(key) => {
                if let Some(words) = self.finder.press(key) {
                    self.look_for(words, ports);
                }
            },
            outline::Id::Query => self.finder.focus(),
            outline::Id::Clear => self.finder.end(),
            _ => self.finder.rest(),
        }
        match id {
            outline::Id::Outside | outline::Id::Close => self.card = None,
            outline::Id::Place(n) => {
                self.card = None;
                return self.reveal(n, size);
            },
            outline::Id::Entry(n) => {
                self.card = None;
                return self.enter(n, size);
            },
            _ => {},
        }
        if listed && self.finder.places().is_none() {
            let opened = self
                .listing()
                .map(|listing| listing.opened(size));
            self.card = opened.map(Card::Outline);
            return Some((marked, Class::Ui));
        }
        None
    }

    /// Applies a tap on the bar that steps from one place found to another,
    /// on a `size` screen.
    pub(super) fn step(
        &mut self,
        id: finder::Id,
        size: (i32, i32),
    ) -> Option<(Area, Class)> {
        match id {
            finder::Id::Previous | finder::Id::Next => {
                let to = self
                    .finder
                    .beside(id == finder::Id::Next)?;
                self.reveal(to, size)
            },
            finder::Id::End => {
                let marked = self.shaded();
                self.finder.end();
                Some((marked, Class::Ui))
            },
            finder::Id::List => {
                self.contents(size);
                None
            },
            finder::Id::Bar => None,
        }
    }

    /// Takes the `places` where the book `doc` says `words`, if that is
    /// what is looked for. Returns the area to repaint, where those found
    /// before were marked.
    pub(crate) fn hear(
        &mut self,
        doc: DocID,
        words: &str,
        places: Vec<Said>,
    ) -> Option<(Area, Class)> {
        let marked = self.shaded();
        if self.doc() != Some(doc) || !self.finder.hear(words, places) {
            return None;
        }
        if let Some(Card::Outline(scroll)) = &mut self.card {
            *scroll = Scroll::default();
        }
        Some((marked, Class::Ui))
    }

    /// Paints the marks on the places found, once one was gone to, and the
    /// outline of that one.
    pub(super) fn show(&self, px: &mut Pixels) {
        let frame = px.frame();
        self.found()
            .flat_map(|(here, lines)| {
                lines
                    .into_iter()
                    .map(move |line| (here, line))
            })
            .map(|(here, line)| (here, self.around(line)))
            .filter(|(_, around)| around.meets(frame))
            .for_each(|(here, around)| {
                px.shade(around, Color::Grey.tint());
                around
                    .sides(LINE, frame)
                    .into_iter()
                    .filter(|_| here)
                    .for_each(|side| px.fill(side, BLACK));
            });
    }
}

/* Utilities for Sheet: finding */

impl Sheet {
    /// Has the book searched for `words`, off the app's thread.
    fn look_for(&self, words: String, ports: &Ports) {
        let source = self
            .paper
            .book()
            .map(|reading| reading.pages().book().source());
        if let (Some(doc), Some(source)) = (self.doc(), source) {
            ports.find(doc, source, words);
        }
    }

    /// Goes to entry `n` of the outline.
    fn enter(&mut self, n: usize, size: (i32, i32)) -> Option<(Area, Class)> {
        let now = self.note.view();
        let reading = self.paper.book_mut()?;
        let at = reading.contents().get(n)?.at?;
        let view = reading.visit(at, &now);
        Some(self.go(view, size))
    }

    /// Goes to place `n` of those found, above the bar.
    fn reveal(&mut self, n: usize, size: (i32, i32)) -> Option<(Area, Class)> {
        let marked = self.shaded();
        let Said { span, at, .. } = self.finder.visit(n)?.clone();
        let room = (size.0, size.1 - finder::ROOM);
        if self.sees(&span, room) {
            return Some((marked.join(self.shaded()), Class::Ui));
        }
        let now = self.note.view();
        let view = self
            .paper
            .book_mut()?
            .visit(at, &now);
        let gone = self.go(view, size);
        if !self.sees(&span, room) {
            self.center(&span, room);
        }
        Some(gone)
    }

    /// The lines of each place found, in document space, and whether it is
    /// the one gone to: none before one is.
    fn found(&self) -> impl Iterator<Item = (bool, Vec<Rect>)> + '_ {
        let at = self.finder.at();
        let places = at.and_then(|_| self.finder.places());
        places
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(move |(n, said)| {
                (at == Some(n), self.shown().lines(&said.span))
            })
    }

    /// Where the places found are marked on the panel.
    fn shaded(&self) -> Area {
        self.found()
            .flat_map(|(_, lines)| lines)
            .map(|line| self.around(line))
            .fold(Area::default(), Area::join)
    }

    /// The mark on `line`, in document space, on the panel.
    fn around(&self, line: Rect) -> Area {
        self.note.area(line).grow(ROUND)
    }
}
