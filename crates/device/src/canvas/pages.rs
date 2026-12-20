//! # Pages Module
//!
//! A PDF's pages as the reader shows them: each page in view, and one more on
//! each side, asked of the worker at the view's zoom and kept while near,
//! painted on the ground between and around the pages. A page not rendered
//! yet shows as blank paper until the worker hands it over.

use stepanova_core::hash::Hash;

use std::collections::HashMap;
use std::collections::HashSet;

use crate::canvas::layout::Layout;
use crate::canvas::viewport::Viewport;
use crate::ports::Ports;
use crate::reader::pdf::Book;
use crate::reader::pdf::Raster;
use crate::reader::worker::Done;
use crate::reader::worker::Job;
use crate::ui::geom::Area;
use crate::ui::pixels::Pixels;
use crate::ui::pixels::WHITE;
use crate::ui::token::GROUND;

/* CONSTANTS */

const BP: f32 = 65_536.0;
const NEAR: usize = 1;

/* API STRUCTURES */

/// The rendered pages of the open PDF.
pub(crate) struct Pages {
    rasters: HashMap<usize, Raster>,
    asked: HashSet<usize>,
    layout: Layout,
    media: Hash,
    zoom: u32,
    book: Book,
}

/* IMPLEMENTATIONS */

impl Pages {
    /// The pages of `book`, placed by `layout`, none rendered yet.
    pub(crate) fn new(book: Book, layout: Layout) -> Self {
        Self {
            rasters: HashMap::new(),
            asked: HashSet::new(),
            media: book.media(),
            zoom: 0,
            layout,
            book,
        }
    }

    /// Asks the worker for the pages near what `view` shows in `frame` that
    /// are missing at its zoom, shown pages first, and forgets those no
    /// longer near.
    pub(crate) fn prepare(
        &mut self,
        view: &Viewport,
        frame: Area,
        ports: &Ports,
    ) {
        if view.zoom() != self.zoom {
            self.rasters.clear();
            self.asked.clear();
            self.zoom = view.zoom();
        }
        let shown = self.shown(view, frame);
        let (Some(&first), Some(&last)) = (shown.first(), shown.last()) else {
            return;
        };
        let end = (last + NEAR).min(self.layout.len().saturating_sub(1));
        let near = first.saturating_sub(NEAR)..=end;
        self.rasters
            .retain(|n, _| near.contains(n));
        self.asked
            .retain(|n| near.contains(n));
        let wanted: Vec<usize> = shown
            .into_iter()
            .chain(
                near.clone()
                    .filter(|n| *n < first || *n > last),
            )
            .filter(|n| !self.rasters.contains_key(n))
            .collect();
        wanted
            .into_iter()
            .for_each(|page| {
                if !self.asked.insert(page) {
                    return;
                }
                let (w, _) = self.layout.size(page);
                let scale = view.length(w) as f32 / (w.0 as f32 / BP);
                ports.render(Job {
                    bytes: self.book.bytes(),
                    media: self.media,
                    zoom: self.zoom,
                    scale,
                    page,
                });
            });
    }

    /// Takes a page from the worker, unless it is for another file or zoom.
    /// Returns whether it was taken.
    pub(crate) fn accept(&mut self, done: Done) -> bool {
        if done.media != self.media || done.zoom != self.zoom {
            return false;
        }
        self.asked.remove(&done.page);
        self.rasters
            .insert(done.page, done.raster);
        true
    }

    /// Where the pages sit.
    pub(crate) fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The PDF.
    pub(crate) fn book(&self) -> &Book {
        &self.book
    }

    /// Paints the ground and the pages over the pixels' frame.
    pub(crate) fn paint(&self, view: &Viewport, px: &mut Pixels) {
        let frame = px.frame();
        let ground = 0xff00_0000 | (u32::from(GROUND) * 0x0001_0101);
        px.fill(frame, ground);
        self.shown(view, frame)
            .into_iter()
            .for_each(|n| {
                let area = self.area(view, n);
                match self.rasters.get(&n) {
                    Some(raster) => {
                        let (x, y, _, _) = area.bounds().unwrap_or_default();
                        let (w, h) = raster.size;
                        let area = Area::sized(x, y, w, h);
                        px.blit(area, &raster.pixels);
                    },
                    None => px.fill(area, WHITE),
                }
            });
    }
}

/* Utilities for Pages */

impl Pages {
    /// The pages that meet `frame` at `view`, in order.
    fn shown(&self, view: &Viewport, frame: Area) -> Vec<usize> {
        (0..self.layout.len())
            .filter(|n| self.area(view, *n).meets(frame))
            .collect()
    }

    /// Where page `n` lands on the panel at `view`.
    pub(crate) fn area(&self, view: &Viewport, n: usize) -> Area {
        let at = view.px(self.layout.offset(n));
        let (w, h) = self.layout.size(n);
        Area::sized(at.x, at.y, view.length(w), view.length(h))
    }
}
