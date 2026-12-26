//! # Place Module
//!
//! An EPUB as it is read. It has one blank page until it is set, off the
//! app's thread, for the setting it has and the screen it is on, and is set
//! anew when either changes, its pages staying as they were until then. The
//! place in it is a character, whichever page that falls on, so it opens,
//! and stays, at what was being read.

use std::sync::Arc;

use stepanova_core::epub::Setting;
use stepanova_core::geom;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Last;
use stepanova_core::meta::Root;
use stepanova_core::path::Path;
use stepanova_core::path::Selector;
use stepanova_core::path::Span;
use stepanova_ui::book::edition::Edition;
use stepanova_ui::book::edition::Spec;
use stepanova_ui::book::tome::Tome;
use stepanova_ui::geom::PANEL;
use stepanova_ui::geom::tall;
use stepanova_ui::viewport::FULL;
use stepanova_ui::viewport::Viewport;

use crate::canvas::layout::Layout;
use crate::canvas::pages::Pages;
use crate::canvas::reading::Reading;
use crate::ports::Ports;
use crate::reader::volume::Volume;

/* API STRUCTURES */

/// The place in an EPUB, however it is set: the character the person is
/// at, or, until it is set, the passage to go to, if any, or the screen they
/// left; and what it was last asked to be set for.
#[derive(Default)]
pub(crate) struct Place {
    sought: Option<Span>,
    asked: Option<Spec>,
    left: Option<Last>,
    at: u32,
}

/* IMPLEMENTATIONS */

impl Reading {
    /// The EPUB `tome`, to be set.
    pub(crate) fn bound(tome: Arc<Tome>) -> Self {
        Self::new(Arc::new(Edition::blank(tome, PANEL)))
    }

    /// The kind of document it is.
    pub(crate) fn root(&self) -> Root {
        match self.pages.book() {
            Volume::Epub(_) => Root::Epub,
            Volume::Pdf(_) => Root::Pdf,
        }
    }

    /// The EPUB, as it is set, if it is one, and is.
    pub(crate) fn edition(&self) -> Option<&Arc<Edition>> {
        self.pages
            .book()
            .edition()
            .filter(|edition| edition.spec().is_some())
    }

    /// The page in focus at `view`, from 1, and how many there are: none
    /// while they are being set.
    pub(crate) fn paging(&self, view: &Viewport) -> (usize, usize) {
        match self.unset() {
            false => (self.current(view) + 1, self.layout().len()),
            true => (0, 0),
        }
    }

    /// Asks for the book, if it is an EPUB, to be set as `setting` says for
    /// a `size` screen, unless it is, or was last asked to be.
    pub(crate) fn order(
        &mut self,
        setting: &Setting,
        size: (i32, i32),
        ports: &Ports,
    ) {
        let spec = Spec {
            setting: *setting,
            size,
        };
        let Some(edition) = self.pages.book().edition() else {
            return;
        };
        if self.place.asked == Some(spec) {
            return;
        }
        self.place.asked = Some(spec);
        edition.tome().want(spec);
        if edition.spec() != Some(spec) {
            ports.set(edition.tome(), spec);
        }
    }

    /// Takes `edition`, if it is the book as it was last asked to be set.
    /// Returns the view of the page the person's place, at `view`, is now
    /// on: as wide as the screen, from its top, or, the first time, as they
    /// left it.
    pub(crate) fn bind(
        &mut self,
        edition: Arc<Edition>,
        view: &Viewport,
    ) -> Option<Viewport> {
        let ours = self.pages.book().edition()?;
        let same = Arc::ptr_eq(ours.tome(), edition.tome());
        if !same || edition.spec() != self.place.asked {
            return None;
        }
        let at = match (self.place.sought.take(), self.unset()) {
            (Some(span), _) => edition.find(&span).start,
            (None, false) => self.at(view),
            (None, true) => self.place.at,
        };
        let (page, wide) = (edition.leaf(at), self.focus.wide());
        let book = Volume::from(edition);
        self.contents = book.outline();
        self.pages = Pages::of(book);
        if let Some(last) = self.place.left.take() {
            let last = Last {
                page: Some(page as u32),
                ..last
            };
            return Some(self.resume(last, wide));
        }
        let view = self.fit(wide);
        Some(self.visit(at, &view))
    }

    /// A word or so of the EPUB at the person's place, at `view`, to come
    /// back to, if it is one, and is set.
    pub(crate) fn read(&self, view: &Viewport) -> Option<Span> {
        let at = self.at(view);
        Some(self.edition()?.span(at..at + 1))
    }

    /// Place `at` of the book, which is `doc`, as it stays, however that is
    /// set: in an EPUB, a word or so of it, and in a PDF, the page.
    pub(crate) fn path(&self, doc: DocID, at: u32) -> Path {
        let (kid, sel) = match self.edition() {
            Some(edition) => {
                let span = edition.span(at..at + 1);
                (GlyphID::ROOT, Selector::Passage(span))
            },
            None => (GlyphID::page(at), Selector::Whole),
        };
        Path::new((doc, kid), sel)
    }

    /// Takes the start of `span`, which the person marked, as their place in
    /// the EPUB.
    pub(crate) fn touch(&mut self, span: &Span) {
        if let Some(edition) = self.edition() {
            self.place.at = edition.find(span).start;
        }
    }

    /// The view from `view` of the page the EPUB's passage `span` starts
    /// on, which is then the person's place; nothing while it is not set,
    /// when it goes there once it is.
    pub(crate) fn seek(
        &mut self,
        span: &Span,
        view: &Viewport,
    ) -> Option<Viewport> {
        let Some(edition) = self.edition() else {
            self.place.sought = Some(span.clone());
            self.place.left = None;
            return None;
        };
        let at = edition.find(span).start;
        Some(self.visit(at, view))
    }

    /// The view from `view` of the page place `at` is on, which is then the
    /// person's place.
    pub(crate) fn visit(&mut self, at: u32, view: &Viewport) -> Viewport {
        self.place.at = at;
        self.reach(view, self.pages.book().leaf(at))
    }

    /// The person's place at `view`: in an EPUB, the character they were at,
    /// while it is on the page in focus, or else that page's first; in a PDF,
    /// that page.
    pub(crate) fn at(&self, view: &Viewport) -> u32 {
        let page = self.current(view);
        let Some(edition) = self.edition() else {
            return page as u32;
        };
        let chars = edition.range(page);
        match chars.contains(&self.place.at) {
            true => self.place.at,
            false => chars.start,
        }
    }
}

/* Utilities for Reading */

impl Reading {
    /// Whether it is an EPUB that is not set yet.
    pub(super) fn unset(&self) -> bool {
        self.pages
            .book()
            .edition()
            .is_some_and(|edition| edition.spec().is_none())
    }

    /// Takes `last` as the screen to go to once the book is set. Returns
    /// the view of its blank page until then, on a screen `wide` across.
    pub(super) fn later(&mut self, last: Last, wide: i32) -> Viewport {
        self.place.at = last.page.unwrap_or_default();
        self.place.left = Some(last);
        self.fit(wide)
    }

    /// `last`, the screen `view` shows, by the person's place, if the book
    /// is an EPUB: that they left before, while it is not set.
    pub(super) fn placed(&self, last: Last, view: &Viewport) -> Last {
        match self.edition() {
            Some(_) => Last {
                page: Some(self.at(view)),
                ..last
            },
            None if self.unset() => self.place.left.unwrap_or(Last {
                origin: geom::Point::default(),
                page: Some(self.place.at),
                zoom: FULL,
            }),
            None => last,
        }
    }

    /// Makes the blank page of an EPUB that is not set yet as large as a
    /// screen `wide` across.
    pub(super) fn blank(&mut self, wide: i32) {
        let size = (wide, tall(wide));
        if let (true, Some(edition)) =
            (self.unset(), self.pages.book().edition())
        {
            let blank = Edition::blank(Arc::clone(edition.tome()), size);
            self.pages = Pages::of(Arc::new(blank).into());
        }
    }
}

impl Pages {
    /// The pages of `book`, in a column.
    pub(super) fn of(book: Volume) -> Self {
        let layout = Layout::column(&book.sizes());
        let layout = match book.edition() {
            Some(edition) => layout.telling(Arc::clone(edition)),
            None => layout,
        };
        Self::new(book, layout)
    }
}
