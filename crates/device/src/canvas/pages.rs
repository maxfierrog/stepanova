//! # Pages Module
//!
//! A book's pages as the reader shows them: the part of each page within half
//! a screen of the view, asked of the worker at the view's zoom and kept
//! while near, painted on the ground between and around the pages. A page
//! up to two screens' worth of pixels is rendered whole, so turning to a
//! prefetched page shows all of it at once; a larger one, deep in a zoom,
//! only near the screen, so memory stays bounded at any zoom. What is not
//! rendered yet shows as blank paper.

use stepanova_core::geom;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Highlight;
use stepanova_core::glyph::Stroke;
use stepanova_core::hash::Hash;
use stepanova_pdf::book::Bitmap;
use stepanova_pdf::text::Layer;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::PANEL;
use stepanova_ui::pixels::Pixels;
use stepanova_ui::pixels::WHITE;
use stepanova_ui::token::GROUND;
use stepanova_ui::viewport::Viewport;

use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;

use crate::canvas::layout::Layout;
use crate::ports::Ports;
use crate::reader::volume::Volume;
use crate::reader::worker::Done;
use crate::reader::worker::Job;

/* CONSTANTS */

const WHOLE: i64 = 2 * PANEL.0 as i64 * PANEL.1 as i64;
const SLACK: f32 = 0.125;

/* API STRUCTURES */

/// The rendered pages of the open book.
pub(crate) struct Pages {
    rasters: HashMap<usize, Bitmap>,
    texts: HashMap<usize, Layer>,
    asked: HashMap<usize, Request>,
    layout: Arc<Layout>,
    book: Volume,
    zoom: u32,
    key: Hash,
}

/* STRUCTURES */

/// A render asked of the worker and not yet back: the window of the page,
/// the sub-pixel shift, and whether the page was on screen when asked.
#[derive(Clone, Copy)]
struct Request {
    shift: (f32, f32),
    window: Area,
    shown: bool,
}

/* IMPLEMENTATIONS */

impl Pages {
    /// The pages of `book`, placed by `layout`, none rendered yet.
    pub(crate) fn new(book: Volume, layout: Layout) -> Self {
        Self {
            rasters: HashMap::new(),
            texts: HashMap::new(),
            asked: HashMap::new(),
            key: book.source().key(),
            zoom: 0,
            layout: Arc::new(layout),
            book,
        }
    }

    /// Asks the worker for what is missing near what `view` shows in
    /// `frame`, at its zoom: each page's part within half a frame of it,
    /// pages in view first, then the pages of `ahead` as their views would
    /// show them, such as the screens paging would go to. Forgets the
    /// pages no longer near nor ahead, rendered and read alike.
    pub(crate) fn prepare(
        &mut self,
        view: &Viewport,
        frame: Area,
        ahead: &[(usize, Viewport)],
        ports: &Ports,
    ) {
        if view.zoom() != self.zoom {
            self.rasters.clear();
            self.asked.clear();
            self.zoom = view.zoom();
        }
        let (x0, y0, x1, y1) = frame.bounds().unwrap_or_default();
        let reach = (y1 - y0 + 1) / 2;
        let around = Area::new(x0, y0 - reach, x1, y1 + reach);
        let mut near = self.shown(view, around);
        let ahead: Vec<(usize, Viewport)> = ahead
            .iter()
            .filter(|(n, _)| !near.contains(n))
            .copied()
            .collect();
        let kept: HashSet<usize> = near
            .iter()
            .copied()
            .chain(ahead.iter().map(|(n, _)| *n))
            .collect();
        self.rasters
            .retain(|n, _| kept.contains(n));
        self.texts
            .retain(|n, _| kept.contains(n));
        self.asked
            .retain(|n, _| kept.contains(n));
        near.sort_by_key(|n| !self.area(view, *n).meets(frame));
        near.into_iter().for_each(|page| {
            let shown = self.area(view, page).meets(frame);
            self.ask(view, page, (frame, around), shown, ports);
        });
        ahead
            .iter()
            .for_each(|(page, view)| {
                self.ask(view, *page, (frame, around), false, ports);
            });
    }

    /// Takes a page from the worker, unless it is for another file or zoom.
    /// A request stays open until the render it asked for arrives, so an
    /// older one arriving first does not make the page be asked again.
    /// Returns whether it was taken.
    pub(crate) fn accept(&mut self, done: Done) -> bool {
        if done.key != self.key || done.zoom != self.zoom {
            return false;
        }
        let r = &done.raster;
        let window = Area::sized(r.at.0, r.at.1, r.size.0, r.size.1);
        let answered = self
            .asked
            .get(&done.page)
            .is_some_and(|ask| ask.window == window && ask.shift == r.shift);
        if answered {
            self.asked.remove(&done.page);
        }
        self.rasters
            .insert(done.page, done.raster);
        true
    }

    /// The highlights a highlighter `stroke` in document space makes, each
    /// with its page. Along one line, however a hand sways, it is that line's
    /// text from one of its ends to the other. Otherwise it is, on every page
    /// it crosses, the text its band covers, within its radius along the line
    /// and half that across; one highlight for each run of lines it touches.
    /// Empty if it covers no text.
    pub(crate) fn highlight(
        &mut self,
        stroke: &Stroke,
    ) -> Vec<(usize, Highlight)> {
        let mut pages: Vec<usize> = stroke
            .spots()
            .map(|s| self.layout.page(s.at))
            .collect();
        pages.sort_unstable();
        pages.dedup();
        pages
            .into_iter()
            .flat_map(|page| self.marks(stroke, page))
            .collect()
    }

    /// The highlights `stroke` makes on page `page`.
    fn marks(
        &mut self,
        stroke: &Stroke,
        page: usize,
    ) -> Vec<(usize, Highlight)> {
        let offset = self.layout.corner(page);
        let spots: Vec<geom::Point> = stroke
            .spots()
            .map(|s| {
                let (x, y) = (s.at.x.0 - offset.x.0, s.at.y.0 - offset.y.0);
                geom::Point::new(Sp(x), Sp(y))
            })
            .collect();
        let book = &self.book;
        let layer = self
            .texts
            .entry(page)
            .or_insert_with(|| book.text(page));
        let (across, up) = (stroke.brush.max.0, stroke.brush.max.0 / 2);
        let band = |r: &Rect| Rect {
            min: geom::Point::new(Sp(r.min.x.0 - across), Sp(r.min.y.0 - up)),
            max: geom::Point::new(Sp(r.max.x.0 + across), Sp(r.max.y.0 + up)),
        };
        let gap = |r: &Rect, p: &geom::Point| {
            (r.min.y.0 - p.y.0)
                .max(p.y.0 - r.max.y.0)
                .max(0)
        };
        let lines: Vec<usize> = layer
            .text
            .iter()
            .scan(0, |line, c| {
                let here = *line;
                *line += usize::from(*c == '\n');
                Some(here)
            })
            .collect();
        let glyphs: Vec<(&Rect, usize)> = layer
            .boxes
            .iter()
            .zip(&lines)
            .zip(&layer.text)
            .filter(|(_, c)| **c != '\n')
            .map(|((r, line), _)| (r, *line))
            .collect();
        let near = |p: &geom::Point| {
            glyphs
                .iter()
                .filter(|(r, _)| band(r).holds(*p))
                .min_by_key(|(r, _)| gap(r, p))
                .map(|(_, line)| *line)
        };
        let spots = level(spots, &glyphs, near);
        let nearest: Vec<Option<usize>> = spots.iter().map(near).collect();
        let hit = |line: usize, r: &Rect| {
            spots
                .iter()
                .zip(&nearest)
                .any(|(p, near)| *near == Some(line) && band(r).holds(*p))
        };
        let paint = stroke.paint;
        let Ok(number) = u32::try_from(page) else {
            return Vec::new();
        };
        layer
            .spans(number, hit)
            .into_iter()
            .filter_map(|span| book.marked(page, span))
            .map(|span| (page, Highlight { span, paint }))
            .collect()
    }

    /// Where the pages sit.
    pub(crate) fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Where the pages sit, shared with whatever else draws them.
    pub(crate) fn shared(&self) -> Arc<Layout> {
        Arc::clone(&self.layout)
    }

    /// The book.
    pub(crate) fn book(&self) -> &Volume {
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
                px.fill(area, WHITE);
                let Some(raster) = self.rasters.get(&n) else {
                    return;
                };
                let (x, y, _, _) = area.bounds().unwrap_or_default();
                let (w, h) = raster.size;
                let at = Area::sized(x + raster.at.0, y + raster.at.1, w, h);
                px.blit(at, &raster.pixels);
            });
    }
}

/* Utilities for Pages: text */

/// `spots` of a stroke, moved to the middle of the line of text it goes along,
/// if it does: hands sway. The line is one of those of `glyphs`, each its box
/// and its line, and `near` tells which a place is on.
pub(super) fn level<L: Copy + PartialEq>(
    spots: Vec<geom::Point>,
    glyphs: &[(&Rect, L)],
    near: impl Fn(&geom::Point) -> Option<L>,
) -> Vec<geom::Point> {
    let row = middle(&spots).and_then(|y| {
        let level = spots
            .iter()
            .map(|p| near(&geom::Point::new(p.x, y)));
        along(&spots, glyphs, level.collect())
    });
    let Some(row) = row else {
        return spots;
    };
    spots
        .into_iter()
        .map(|p| geom::Point::new(p.x, row))
        .collect()
}

/// The height a stroke through `spots` keeps to, on the whole: each part
/// counts for how far across it goes. None if it goes nowhere across.
fn middle(spots: &[geom::Point]) -> Option<Sp> {
    let (sum, across) = spots
        .windows(2)
        .map(|pair| {
            let step = (pair[1].x.0 - pair[0].x.0).abs();
            (step * ((pair[0].y.0 + pair[1].y.0) / 2), step)
        })
        .fold((0, 0), |(sum, across), (y, step)| {
            (sum + y, across + step)
        });
    (across > 0).then(|| Sp(sum / across))
}

/// The middle of the line of text a stroke through `spots` goes along, if
/// it does: the one most of them are `near`, made of its `glyphs`. It goes
/// across, one way, and strays no further than to the next line.
fn along<L: Copy + PartialEq>(
    spots: &[geom::Point],
    glyphs: &[(&Rect, L)],
    near: Vec<Option<L>>,
) -> Option<Sp> {
    let most = near
        .iter()
        .flatten()
        .max_by_key(|line| {
            near.iter()
                .filter(|other| **other == Some(**line))
                .count()
        })?;
    let line = glyphs
        .iter()
        .filter(|(_, line)| line == most)
        .map(|(r, _)| **r)
        .reduce(Rect::join)?;
    let span = |of: fn(&geom::Point) -> i64| {
        let (least, most) = (
            spots.iter().map(of).min(),
            spots.iter().map(of).max(),
        );
        most.unwrap_or(0) - least.unwrap_or(0)
    };
    let travel: i64 = spots
        .windows(2)
        .map(|pair| (pair[1].x.0 - pair[0].x.0).abs())
        .sum();
    let (wide, tall) = (span(|p| p.x.0), span(|p| p.y.0));
    let level = 2 * tall <= 3 * (line.max.y.0 - line.min.y.0);
    let once = 2 * travel <= 3 * wide;
    (level && once && wide > tall)
        .then_some(Sp((line.min.y.0 + line.max.y.0) / 2))
}

/* Utilities for Pages */

impl Pages {
    /// Asks for page `page`'s part within the second of `frames`, unless a
    /// raster covers its part within the first, or a request does and the page
    /// is not `shown` on screen or was when asked: a page asked ahead and on
    /// screen now is asked again, once, which puts it before any newer request.
    /// Coverage is at the sub-pixel shift the view puts the page at: a page
    /// kept from before a turn or a pan is rendered again where the shift
    /// changed, so its pixels stay where the ink on it lands.
    fn ask(
        &mut self,
        view: &Viewport,
        page: usize,
        frames: (Area, Area),
        shown: bool,
        ports: &Ports,
    ) {
        let area = self.area(view, page);
        let (x, y, _, _) = area.bounds().unwrap_or_default();
        let need = area.clip(frames.0).shift(-x, -y);
        let (w, h) = area.size();
        let want = match area.pixels() <= WHOLE {
            true => Area::sized(0, 0, w, h),
            false => area.clip(frames.1).shift(-x, -y),
        };
        let (ex, ey) = view.exact(self.layout.corner(page));
        let shift = ((ex - ex.floor()) as f32, (ey - ey.floor()) as f32);
        let near = |s: (f32, f32)| {
            (s.0 - shift.0).abs() < SLACK && (s.1 - shift.1).abs() < SLACK
        };
        let covers = |w: &Area, s| w.clip(need) == need && near(s);
        let held = self
            .rasters
            .get(&page)
            .is_some_and(|r| {
                covers(
                    &Area::sized(r.at.0, r.at.1, r.size.0, r.size.1),
                    r.shift,
                )
            });
        let prior = self
            .asked
            .get(&page)
            .filter(|ask| covers(&ask.window, ask.shift));
        let request = match prior {
            _ if held => return,
            Some(ask) if ask.shown || !shown => return,
            Some(ask) => Request { shown, ..*ask },
            None => Request {
                window: want,
                shift,
                shown,
            },
        };
        self.asked.insert(page, request);
        let (window, shift) = (request.window, request.shift);
        let Some((wx, wy, wx1, wy1)) = window.bounds() else {
            return;
        };
        ports.render(Job {
            window: (wx, wy, wx1 - wx + 1, wy1 - wy + 1),
            scale: view.density(),
            shift,
            source: self.book.source(),
            zoom: self.zoom,
            page,
        });
    }

    /// The pages that meet `frame` at `view`, in order.
    fn shown(&self, view: &Viewport, frame: Area) -> Vec<usize> {
        (0..self.layout.len())
            .filter(|n| self.area(view, *n).meets(frame))
            .collect()
    }

    /// Where page `n` lands on the panel at `view`: every pixel it covers,
    /// even in part.
    pub(crate) fn area(&self, view: &Viewport, n: usize) -> Area {
        let at = self.layout.corner(n);
        let (w, h) = self.layout.extent(n);
        let end = geom::Point::new(Sp(at.x.0 + w.0), Sp(at.y.0 + h.0));
        let ((x0, y0), (x1, y1)) = (view.exact(at), view.exact(end));
        let (left, top) = (x0.floor() as i32, y0.floor() as i32);
        let (right, bottom) = (x1.ceil() as i32 - 1, y1.ceil() as i32 - 1);
        Area::new(left, top, right, bottom)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_pdf::book::Book;
    use stepanova_pdf::book::Bytes;
    use stepanova_pdf::pack::letter;

    use std::sync::mpsc::Receiver;
    use std::sync::mpsc::channel;

    use stepanova_core::geom::Sp;
    use stepanova_core::hash::Hash;
    use stepanova_ui::geom::Point;

    const FRAME: Area = Area::sized(0, 0, 1620, 2160);

    /// The pages of a book of `count`, and where the jobs asked for go.
    fn book(count: usize) -> (Pages, Ports, Receiver<Job>) {
        let bytes = Bytes::new(letter(count));
        let book = Book::open(bytes, Hash::of(b"book")).unwrap();
        let layout = Layout::column(&book.sizes());
        let (jobs, queue) = channel();
        let ports = Ports::new(channel().0, channel().0, jobs);
        (Pages::new(book.into(), layout), ports, queue)
    }

    /// A Letter page at fit width on a Paper Pro.
    fn fit() -> Viewport {
        Viewport::fit(Sp(612 * 65_536), 1380, Point::new(120, 40))
    }

    /// Hands `pages` the pages waiting in `queue`, rendered: their numbers.
    fn serve(pages: &mut Pages, queue: &Receiver<Job>) -> Vec<usize> {
        queue
            .try_iter()
            .map(|job| {
                let done = job
                    .done(&pages.book().press())
                    .unwrap();
                pages.accept(done);
                job.page
            })
            .collect()
    }

    #[test]
    fn pages_render_again_when_the_view_moves_by_part_of_a_pixel() {
        let (mut pages, ports, queue) = book(3);
        let view = fit();
        pages.prepare(&view, FRAME, &[], &ports);
        serve(&mut pages, &queue);
        pages.prepare(&view, FRAME, &[], &ports);
        assert!(
            queue.try_recv().is_err(),
            "held pages are not asked again"
        );
        let pixel =
            view.sp(Point::new(0, 1)).y.0 - view.sp(Point::new(0, 0)).y.0;
        let nudged = view.within(geom::Point::new(Sp(0), Sp(pixel / 2)));
        pages.prepare(&nudged, FRAME, &[], &ports);
        assert!(
            queue.try_recv().is_ok(),
            "a half-pixel move renders again"
        );
    }

    #[test]
    fn a_page_on_screen_still_waiting_is_asked_again_before_the_rest() {
        let (mut pages, ports, queue) = book(3);
        let view = fit();
        let down = view.top(pages.layout().corner(2).y, 40);
        pages.prepare(&view, FRAME, &[(2, down)], &ports);
        let first: Vec<usize> = queue
            .try_iter()
            .map(|job| job.page)
            .collect();
        assert!(first.contains(&2), "asked ahead: {first:?}");
        pages.prepare(&down, FRAME, &[], &ports);
        let again: Vec<usize> = queue
            .try_iter()
            .map(|job| job.page)
            .collect();
        assert!(again.contains(&2), "the page now read: {again:?}");
        pages.prepare(&down, FRAME, &[], &ports);
        let more: Vec<usize> = queue
            .try_iter()
            .map(|job| job.page)
            .collect();
        assert!(!more.contains(&2), "asked again once: {more:?}");
    }

    #[test]
    fn a_two_finger_pan_by_whole_pixels_renders_nothing_again() {
        let (mut pages, ports, queue) = book(3);
        let mut view = fit();
        let mut asked = |view: &Viewport| {
            pages.prepare(view, FRAME, &[], &ports);
            serve(&mut pages, &queue).len()
        };
        asked(&view);
        let again: Vec<(i32, usize)> = (1..=12)
            .map(|dx| {
                let from = [Point::new(700, 900), Point::new(700, 1300)];
                let to = [
                    Point::new(700 + dx, 900),
                    Point::new(700 + dx, 1300),
                ];
                view = view.pinch(from, to, &[]);
                (dx, asked(&view))
            })
            .filter(|(_, n)| *n > 0)
            .collect();
        assert!(
            again.is_empty(),
            "pans by whole pixels rendered pages again: {again:?}"
        );
    }

    #[test]
    fn an_older_render_leaves_the_newer_request_open() {
        let (mut pages, ports, queue) = book(1);
        let view = fit();
        pages.prepare(&view, FRAME, &[], &ports);
        let old: Job = queue.recv().unwrap();
        let pixel =
            view.sp(Point::new(0, 1)).y.0 - view.sp(Point::new(0, 0)).y.0;
        let nudged = view.within(geom::Point::new(Sp(0), Sp(pixel / 2)));
        pages.prepare(&nudged, FRAME, &[], &ports);
        assert!(
            queue.try_recv().is_ok(),
            "asked again at the new shift"
        );
        let done = old
            .done(&pages.book().press())
            .unwrap();
        pages.accept(done);
        pages.prepare(&nudged, FRAME, &[], &ports);
        assert!(
            queue.try_recv().is_err(),
            "not asked a third time"
        );
    }

    #[test]
    fn deep_zoom_asks_only_for_windows_near_the_screen() {
        let (mut pages, ports, queue) = book(3);
        let wide = Viewport::fit(Sp(612 * 65_536 / 8), 1380, Point::new(0, 0));
        pages.prepare(&wide, FRAME, &[], &ports);
        let asked: Vec<Job> = queue.try_iter().collect();
        assert!(!asked.is_empty());
        assert!(asked.iter().all(|job| {
            let (_, _, w, h) = job.window;
            w <= 1620 && h <= 2 * 2160
        }));
        pages.prepare(&wide, FRAME, &[], &ports);
        assert!(queue.try_recv().is_err(), "nothing asked twice");
    }

    #[test]
    fn at_fit_width_pages_are_asked_for_whole() {
        let (mut pages, ports, queue) = book(3);
        let fit = fit();
        pages.prepare(&fit, FRAME, &[], &ports);
        let asked: Vec<Job> = queue.try_iter().collect();
        assert_eq!(asked.len(), 2);
        assert!(asked.iter().all(|job| {
            let area = pages.area(&fit, job.page);
            job.window == (0, 0, area.size().0, area.size().1)
        }));
    }
}
