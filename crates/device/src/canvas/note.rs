//! # Note Module
//!
//! A document being written on, and the undo history of the session as
//! inverse edits: a handwritten note, whose canvas root holds strokes, or a
//! PDF, whose pages hold them in page space. Strokes arrive and are shown in
//! document space, where a PDF's layout places its pages; one written on a
//! PDF goes to the page nearest its first point. Every change returns the
//! area of the panel it touched, for repainting, and logs the edit it
//! applied, for the journal.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::f64::consts::FRAC_PI_2;
use std::iter;
use std::mem;
use std::sync::Arc;

use stepanova_core::capture;
use stepanova_core::edit::Edit;
use stepanova_core::geom;
use stepanova_core::geom::Place;
use stepanova_core::geom::Scale;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Highlight;
use stepanova_core::glyph::Raster;
use stepanova_core::glyph::Spot;
use stepanova_core::glyph::Stroke;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::Hash;
use stepanova_core::portal::Form;
use stepanova_core::session;
use stepanova_core::session::Params;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::PANEL;
use stepanova_ui::geom::Point;
use stepanova_ui::ink;
use stepanova_ui::ink::Shape;
use stepanova_ui::leaf::held;
use stepanova_ui::leaf::stacked;
use stepanova_ui::pixels::Pixels;
use stepanova_ui::viewport::Viewport;
use tiny_skia::Pixmap;

use crate::canvas::layout::Layout;
use crate::canvas::preview;
use crate::canvas::rub::Way;
use crate::canvas::selection::Act;
use crate::canvas::session::line;
use crate::ports::Ports;

/* CONSTANTS */
const ROUND: i64 = 10;
const ARC: usize = 4;
/// How far apart strokes of one drawing may be, in panel pixels.
const BESIDE: i64 = 40;
/// How far past the panel an image's scaling reaches, and the grid its
/// window snaps out to, in pixels: a pan within it scales nothing again.
const MARGIN: i32 = 256;

/* ENUMERATIONS */

/// What a glyph draws: ink, or an image.
pub(crate) enum Layer {
    Image(Sunk),
    Ink(Shape),
}

/* API STRUCTURES */

/// The open note.
#[derive(Debug)]
pub(crate) struct Note {
    scaled: HashMap<Scaled, Vec<u32>>,
    images: HashMap<Hash, Option<Pixmap>>,
    sunk: Vec<Sunk>,
    shapes: BTreeMap<GlyphID, Shape>,
    cuts: BTreeMap<GlyphID, Vec<Vec<Spot>>>,
    layout: Option<Arc<Layout>>,
    undone: Vec<Edit>,
    done: Vec<Edit>,
    view: Viewport,
    log: Vec<Edit>,
    rubbing: bool,
    edits: u64,
    doc: Doc,
}

/// A raster on the note: its glyph, what it shows, where it lands on the
/// panel, and the shape its portal's mask cuts it to, in its own space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sunk {
    pub(crate) mask: Option<geom::Shape>,
    pub(crate) raster: Raster,
    pub(crate) id: GlyphID,
    pub(crate) area: Area,
}

/* TYPE ALIASES */

/// A scaling of a raster's image: the raster, the size of its area on the
/// panel, and the window of that area on the panel, in the area's pixels.
type Scaled = (GlyphID, (i32, i32), Area);

/* IMPLEMENTATIONS */

impl Layer {
    /// Where it lands on the panel.
    pub(crate) fn area(&self) -> Area {
        match self {
            Layer::Ink(shape) => shape.bounds,
            Layer::Image(sunk) => sunk.area,
        }
    }
}

impl Sunk {
    /// The part of its area on the panel, whichever way that is turned.
    fn seen(&self) -> Area {
        self.area
            .clip(Area::sized(0, 0, PANEL.1, PANEL.1))
    }

    /// Where the part of its image that is scaled lands on the panel.
    fn window(&self) -> Area {
        let (x, y, _, _) = self
            .area
            .bounds()
            .unwrap_or_default();
        let (.., window) = self.scaled();
        window.shift(x, y)
    }

    /// Whether it lies within a screen of the panel: its image is then kept
    /// decoded, and further away, let go.
    fn near(&self) -> bool {
        let side = PANEL.1;
        self.area
            .meets(Area::sized(-side, -side, 3 * side, 3 * side))
    }

    /// Its scaling at its area: of the part on the panel and [`MARGIN`]
    /// around it, snapped out to that grid, in the area's own pixels.
    fn scaled(&self) -> Scaled {
        let (x, y, _, _) = self
            .area
            .bounds()
            .unwrap_or_default();
        let (w, h) = self.area.size();
        let down = |v: i32| (v - MARGIN).div_euclid(MARGIN) * MARGIN;
        let up = |v: i32| (v + MARGIN + MARGIN - 1).div_euclid(MARGIN) * MARGIN;
        let window = match self.seen().bounds() {
            Some((x0, y0, x1, y1)) => Area::new(
                down(x0 - x).max(0),
                down(y0 - y).max(0),
                up(x1 - x).min(w) - 1,
                up(y1 - y).min(h) - 1,
            ),
            None => Area::default(),
        };
        (self.id, self.area.size(), window)
    }
}

impl Default for Note {
    fn default() -> Self {
        Self::open(Doc::new(Body::Canvas), None)
    }
}

impl Note {
    /// The document `doc`, its pages placed by `layout` if it is a PDF, seen
    /// from its origin, with an empty history.
    pub(crate) fn open(doc: Doc, layout: Option<Arc<Layout>>) -> Self {
        let view = Viewport::default();
        let mut note = Self {
            scaled: HashMap::new(),
            images: HashMap::new(),
            sunk: Vec::new(),
            shapes: BTreeMap::new(),
            cuts: BTreeMap::new(),
            undone: Vec::new(),
            done: Vec::new(),
            log: Vec::new(),
            rubbing: false,
            edits: 0,
            layout,
            view,
            doc,
        };
        note.look(view);
        note
    }

    /// How many edits the note has taken since it opened, undoing and
    /// redoing included.
    pub(crate) fn edits(&self) -> u64 {
        self.edits
    }

    /// Takes `layout` as where its frames sit, as when a session's turns
    /// are arranged anew.
    pub(crate) fn arrange(&mut self, layout: Arc<Layout>) {
        self.layout = Some(layout);
        self.look(self.view);
    }

    /// Looks at the note from `view`, once an eraser contact has ended.
    pub(crate) fn look(&mut self, view: Viewport) {
        self.lift();
        self.view = view;
        let (inks, images) = split(
            self.order()
                .into_iter()
                .flat_map(|(id, frame)| self.drawn(id, frame, &view, None))
                .collect(),
        );
        self.shapes = inks.into_iter().collect();
        self.fit(images);
    }

    /// The images the note's rasters within a screen of the panel show that
    /// it has not been given yet; images further away are let go.
    pub(crate) fn missing(&self) -> HashSet<Hash> {
        self.sunk
            .iter()
            .filter(|sunk| sunk.near())
            .map(|sunk| sunk.raster.png)
            .filter(|png| !self.images.contains_key(png))
            .collect()
    }

    /// Fetches from the store the images its rasters show and it lacks.
    pub(crate) fn develop(&mut self, ports: &Ports) {
        self.missing()
            .into_iter()
            .for_each(|png| {
                let image = ports
                    .media(png)
                    .and_then(|map| Pixmap::decode_png(map.as_ref()).ok());
                self.adopt(png, image);
            });
    }

    /// Takes `image` as the decoded PNG `png`, or nothing if it could not
    /// be read, so it is not asked for again.
    pub(crate) fn adopt(&mut self, png: Hash, image: Option<Pixmap>) {
        self.images.insert(png, image);
        self.fit(self.sunk.clone());
    }

    /// Where its frames sit, if it has any.
    pub(crate) fn layout(&self) -> Option<&Layout> {
        self.layout.as_deref()
    }

    /// Whether glyph `id` may show in `area`: a stroke only if its bounds
    /// meet it.
    pub(crate) fn near(&self, id: GlyphID, area: Area) -> bool {
        self.shapes
            .get(&id)
            .is_none_or(|shape| shape.bounds.meets(area))
    }

    /// Where the note is seen from.
    pub(crate) fn view(&self) -> Viewport {
        self.view
    }

    /// Appends a finished stroke, unless the frame under it takes no
    /// writing. Returns the area to repaint, which is empty unless the
    /// stroke must settle from its wet look; nothing if it was refused.
    pub(crate) fn add(&mut self, stroke: Stroke) -> Option<Area> {
        let lifted = self.lift();
        let settles = ink::settles(stroke.paint);
        let first = stroke.spots().next().map(|s| s.at);
        let framed = self
            .layout
            .as_ref()
            .and_then(|layout| layout.under(first.unwrap_or_default()));
        let (parent, stroke) = match framed {
            Some((frame, offset)) => (frame, stroke.moved(-offset)),
            None => (GlyphID::ROOT, stroke),
        };
        let area = self.record(|note| {
            let id = GlyphID(note.doc.next());
            let at = note.doc.kids(parent).len() as u32;
            let tree = Tree::leaf(id, Body::Stroke(stroke));
            Some(Edit::insert(parent, at, tree))
        })?;
        Some(if settles { area.join(lifted) } else { lifted })
    }

    /// Makes stroke `id` `shape`, drawn in document space, in the frame the
    /// stroke is in and as a step of the history of its own, so that undoing
    /// it gives the stroke back as drawn. Returns the area to repaint;
    /// nothing if there is no such stroke.
    pub(crate) fn reshape(
        &mut self,
        id: GlyphID,
        shape: &Stroke,
    ) -> Option<Area> {
        let Some(Body::Stroke(_)) = self.doc.body(id) else {
            return None;
        };
        let (_, offset) = self.top(id);
        let body = Body::Stroke(shape.moved(-offset));
        self.record(|_| Some(Edit::Set { id, body }))
    }

    /// Draws `stroke` as the cutoff of the session turn under its start,
    /// asking with `params`, if it is a line across that turn as
    /// [`line`] has it: what lies wholly below it goes, in one step of the
    /// history. Returns the area to repaint; nothing if that turn takes no
    /// cutoff, or the stroke is no line across it.
    pub(crate) fn cut(
        &mut self,
        stroke: &Stroke,
        params: Params,
    ) -> Option<Area> {
        let layout = self.layout.as_ref()?;
        let (turn, offset) = layout.under(stroke.spots().next()?.at)?;
        let points = stroke
            .spots()
            .map(|spot| spot.at - offset)
            .collect();
        let (width, _) = layout.size(turn)?;
        let line = line(points, width)?;
        self.record(|note| session::cutoff(&note.doc, turn, &line, params))
    }

    /// Cuts the last turn of the session under all it holds, to ask it with
    /// `params`, in one step of the history. Returns the area to repaint;
    /// nothing if it asks nothing.
    pub(crate) fn close(&mut self, params: Params) -> Option<Area> {
        self.record(|note| session::close(&note.doc, params))
    }

    /// Adds highlights, each on its glyph (a PDF's page, or an answer
    /// whose text it marks), as one step of the history. Returns the area
    /// to repaint, where they settle from the wet stroke that made them.
    pub(crate) fn mark(&mut self, marks: Vec<(GlyphID, Highlight)>) -> Area {
        self.record(|note| {
            let first = note.doc.next();
            let mut added: BTreeMap<GlyphID, u32> = BTreeMap::new();
            let insert = |((parent, mark), n)| {
                let before = added.entry(parent).or_insert(0);
                let at = note.doc.kids(parent).len() as u32 + *before;
                *before += 1;
                let tree =
                    Tree::leaf(GlyphID(first + n), Body::Highlight(mark));
                Edit::insert(parent, at, tree)
            };
            let inserts = marks
                .into_iter()
                .zip(0..)
                .map(insert);
            Some(Edit::Batch(inserts.collect()))
        })
        .unwrap_or_default()
    }

    /// What a selection drawn as `shape`, in document space, takes from:
    /// the canvas, or the page under its middle; and where that one's space
    /// starts in document space.
    pub(crate) fn owner(&self, shape: &geom::Shape) -> (GlyphID, geom::Point) {
        let Some(layout) = &self.layout else {
            return (GlyphID::ROOT, geom::Point::default());
        };
        let bounds = shape.bounds();
        let middle = geom::Point::new(
            Sp((bounds.min.x.0 + bounds.max.x.0) / 2),
            Sp((bounds.min.y.0 + bounds.max.y.0) / 2),
        );
        layout
            .under(middle)
            .unwrap_or((GlyphID::ROOT, geom::Point::default()))
    }

    /// The glyph on the canvas, a page, or a turn that `at` on the panel
    /// is on, the topmost first: ink within `reach` of it, or something
    /// pasted; a highlight only if there is nothing else.
    pub(crate) fn hit(&self, at: Point, reach: i32) -> Option<GlyphID> {
        let order = self.order();
        let near = |id: &GlyphID, reach| {
            self.shapes
                .get(id)
                .is_some_and(|shape| shape.near(at, reach))
        };
        let topmost = |on: &dyn Fn(&GlyphID) -> bool| {
            order
                .iter()
                .rev()
                .map(|(id, _)| *id)
                .find(|id| on(id))
        };
        let over = |id: &GlyphID| match self.doc.body(*id) {
            Some(Body::Stroke(_)) => near(id, reach),
            Some(Body::Portal(_)) => self
                .spot(*id)
                .is_some_and(|rect| self.area(rect).contains(at)),
            _ => false,
        };
        let marked = |id: &GlyphID| {
            let highlight = self.doc.body(*id);
            matches!(highlight, Some(Body::Highlight(_))) && near(id, 0)
        };
        topmost(&over).or_else(|| topmost(&marked))
    }

    /// The strokes beside stroke `id`, and beside those in turn: the word,
    /// the line, or the drawing it is part of, in layer order.
    pub(crate) fn cluster(&self, id: GlyphID) -> Vec<GlyphID> {
        let kids = self
            .doc
            .up(id)
            .map_or(&[][..], |parent| self.doc.kids(parent));
        let mut left: Vec<(GlyphID, Area)> = kids
            .iter()
            .filter(|kid| matches!(self.doc.body(**kid), Some(Body::Stroke(_))))
            .filter_map(|kid| Some((*kid, self.shapes.get(kid)?.bounds)))
            .collect();
        let by = self
            .view
            .length(Scale::PANEL.sp(BESIDE));
        let mut found = BTreeSet::from([id]);
        let mut edge: Vec<Area> = self
            .shapes
            .get(&id)
            .map(|shape| shape.bounds)
            .into_iter()
            .collect();
        while let Some(from) = edge.pop() {
            let round = from.grow(by);
            let (near, rest): (Vec<_>, Vec<_>) = left
                .into_iter()
                .partition(|(_, bounds)| bounds.meets(round));
            left = rest;
            near.into_iter()
                .for_each(|(id, bounds)| {
                    found.insert(id);
                    edge.push(bounds);
                });
        }
        kids.iter()
            .filter(|kid| found.contains(kid))
            .copied()
            .collect()
    }

    /// The room all that is on the note takes, in document space, to the
    /// pixel, if there is anything.
    pub(crate) fn room(&self) -> Option<geom::Rect> {
        let written = self
            .shapes
            .values()
            .map(|shape| shape.bounds);
        let (x0, y0, x1, y1) = self
            .sunk
            .iter()
            .map(|sunk| sunk.area)
            .chain(written)
            .fold(Area::default(), Area::join)
            .bounds()?;
        Some(geom::Rect {
            max: self
                .view
                .sp(Point::new(x1 + 1, y1 + 1)),
            min: self.view.sp(Point::new(x0, y0)),
        })
    }

    /// The bounds of glyph `id` in document space, out of all that holds
    /// it; nothing for a glyph without any, or one that is not there.
    pub(crate) fn spot(&self, id: GlyphID) -> Option<geom::Rect> {
        if let (true, Some(Body::Highlight(mark))) =
            (self.flows(id), self.doc.body(id))
        {
            return self
                .lines(&mark.span)
                .into_iter()
                .reduce(geom::Rect::join);
        }
        let extent = self.doc.extent(id)?;
        let spot =
            self.doc
                .above(id)
                .skip(1)
                .fold(extent, |rect, at| match self.frame(at) {
                    Some(corner) => rect.moved(corner),
                    None => {
                        let place = self
                            .doc
                            .place(at)
                            .unwrap_or(Place::IDENTITY);
                        geom::Rect {
                            min: place.apply(rect.min),
                            max: place.apply(rect.max),
                        }
                    },
                });
        Some(spot)
    }

    /// Where `rect`, in document space, is on the panel.
    pub(crate) fn area(&self, rect: geom::Rect) -> Area {
        let (a, b) = (self.view.px(rect.min), self.view.px(rect.max));
        Area::new(a.x, a.y, b.x, b.y)
    }

    /// Makes portal `id` a link, if `linked`, or a copy, as one undo step.
    /// Returns the area to repaint; nothing if it may not become that.
    pub(crate) fn relink(&mut self, id: GlyphID, linked: bool) -> Option<Area> {
        self.record(|note| capture::relink(&note.doc, id, linked))
    }

    /// The glyphs `shape`, drawn in document space, covers on what it takes
    /// from, with that.
    pub(crate) fn chosen(
        &self,
        shape: &geom::Shape,
    ) -> (GlyphID, Vec<GlyphID>) {
        let (owner, corner) = self.owner(shape);
        let local = shape.moved(-corner);
        (owner, capture::covers(&self.doc, owner, &local))
    }

    /// Pastes `entry` at `place`, in document space: on the canvas, or in
    /// the frame under it, such as a session's turn, in that frame's space.
    /// Returns the area to repaint; nothing if it could not be placed
    /// there, as in a sent question.
    pub(crate) fn paste(&mut self, entry: &Tree, place: Place) -> Option<Area> {
        let at = place.apply(geom::Point::default());
        let (frame, place) = match &self.layout {
            Some(layout) => {
                let (frame, offset) = layout.under(at)?;
                (frame, place.moved(-offset))
            },
            None => (GlyphID::ROOT, place),
        };
        self.record(|note| {
            let end = note.doc.kids(frame).len() as u32;
            Some(capture::paste(
                &note.doc, frame, end, entry, place,
            ))
        })
    }

    /// Removes the glyphs `ids` in one undo step, if there are any. Returns
    /// the area to repaint.
    pub(crate) fn remove(&mut self, ids: &[GlyphID]) -> Area {
        if ids.is_empty() {
            return Area::default();
        }
        let gone = ids
            .iter()
            .map(|id| Edit::Remove { id: *id })
            .collect();
        self.record(|_| Some(Edit::Batch(gone)))
            .unwrap_or_default()
    }

    /// Moves glyph `id` among its siblings by `act`: one layer forward or
    /// backward, or to the front or the back, as one undo step. Returns the
    /// area to repaint.
    pub(crate) fn restack(&mut self, id: GlyphID, act: Act) -> Area {
        self.record(|note| note.restacked(id, act))
            .unwrap_or_default()
    }

    /// Erases every stroke and highlight within `reach` of `at`, and the
    /// highlights `marked`, which the paper found there. Everything one
    /// eraser contact erases is undone in one step, until [`Note::lift`] or
    /// any other change to the history. Returns the area to repaint.
    pub(crate) fn erase(
        &mut self,
        at: Point,
        reach: i32,
        marked: &[GlyphID],
    ) -> Area {
        let near = self
            .shapes
            .iter()
            .filter(|(_, shape)| shape.near(at, reach))
            .map(|(id, _)| *id);
        self.take(
            near.chain(marked.iter().copied())
                .collect(),
        )
    }

    /// Erases what lies within `reach` of the way from `from` to `at`: of a
    /// stroke, only that part; highlights of text, and strokes within what
    /// was placed as one, whole. What is left of a stroke is shown as it
    /// is, and takes its place in the note with [`Note::lift`]. Returns the
    /// area to repaint.
    pub(crate) fn rub(
        &mut self,
        (from, at): (Point, Point),
        reach: i32,
        marked: &[GlyphID],
    ) -> Area {
        let round = [from, at]
            .map(|p| Area::around(p.x, p.y, reach))
            .into_iter()
            .fold(Area::default(), Area::join);
        let near: Vec<GlyphID> = self
            .shapes
            .iter()
            .filter(|(_, shape)| shape.bounds.meets(round))
            .map(|(id, _)| *id)
            .filter(|id| !self.doc.frozen(*id))
            .collect();
        let (loose, fast): (Vec<GlyphID>, Vec<GlyphID>) =
            near.into_iter().partition(|id| {
                let stroke =
                    matches!(self.doc.body(*id), Some(Body::Stroke(_)));
                stroke && self.top(*id).0 == *id
            });
        let whole = fast.into_iter().filter(|id| {
            self.shapes
                .get(id)
                .is_some_and(|shape| shape.near(at, reach))
        });
        let whole = whole
            .chain(marked.iter().copied())
            .collect();
        let gone = self.take(whole);
        loose
            .into_iter()
            .map(|id| self.carve(id, (from, at), reach))
            .fold(gone, Area::join)
    }

    /// Ends an eraser contact: what is left of the strokes it cut takes
    /// their place, and what it erases next is a new undo step. Returns the
    /// area to repaint: a part of a highlight may lie on less than the whole
    /// did, and then under more ink.
    pub(crate) fn lift(&mut self) -> Area {
        let cuts = mem::take(&mut self.cuts);
        let area = cuts
            .into_iter()
            .map(|(id, left)| self.part(id, left))
            .fold(Area::default(), Area::join);
        self.rubbing = false;
        area
    }

    /// Reverts the latest edit. Returns the area to repaint.
    pub(crate) fn undo(&mut self) -> Area {
        self.lift();
        let Some(inverse) = self.done.pop() else {
            return Area::default();
        };
        let Some((area, again)) = self.run(&inverse) else {
            self.wall();
            return Area::default();
        };
        self.undone.push(again);
        area
    }

    /// Reapplies the latest undone edit. Returns the area to repaint.
    pub(crate) fn redo(&mut self) -> Area {
        self.lift();
        let Some(edit) = self.undone.pop() else {
            return Area::default();
        };
        let Some((area, inverse)) = self.run(&edit) else {
            self.wall();
            return Area::default();
        };
        self.done.push(inverse);
        area
    }

    /// Applies the edit `make` makes of the document outside the writing, as
    /// an answer placed or a question sent: journaled, but no step of the
    /// history, which it walls. Returns the area to repaint; nothing if it
    /// makes none, or that was refused.
    pub(crate) fn apply(
        &mut self,
        make: impl FnOnce(&Doc) -> Option<Edit>,
    ) -> Option<Area> {
        self.lift();
        let (area, _) = self.run(&make(&self.doc)?)?;
        self.wall();
        Some(area)
    }

    /// Applies `edit`, which sets something no step of the history is of, as
    /// a choice in an interactive bubble: journaled, and no step itself.
    pub(crate) fn turn(&mut self, edit: &Edit) {
        self.lift();
        self.run(edit);
    }

    /// As [`Note::apply`], of an edit that puts something above the turn
    /// being written in: what was done can still be undone.
    pub(crate) fn deliver(
        &mut self,
        make: impl FnOnce(&Doc) -> Option<Edit>,
    ) -> Option<Area> {
        self.lift();
        let (area, _) = self.run(&make(&self.doc)?)?;
        self.undone.clear();
        Some(area)
    }

    /// Forgets the history, as when a step of it can no longer be undone
    /// or redone: the document changed under it in a way its record does
    /// not allow.
    fn wall(&mut self) {
        self.done.clear();
        self.undone.clear();
    }

    /// Paints what is on the note in the pixels' frame, as
    /// [`stacked`] orders it.
    pub(crate) fn paint(&self, px: &mut Pixels) {
        let frame = px.frame();
        let sunk: HashMap<GlyphID, &Sunk> = self
            .sunk
            .iter()
            .map(|sunk| (sunk.id, sunk))
            .collect();
        let area = |id: GlyphID| {
            let shape = self
                .shapes
                .get(&id)
                .map(|shape| shape.bounds);
            shape.or_else(|| sunk.get(&id).map(|sunk| sunk.area))
        };
        stacked(&self.doc, &self.tops(), &area)
            .into_iter()
            .filter(|id| area(*id).is_some_and(|area| area.meets(frame)))
            .for_each(|id| {
                let sunk = sunk.get(&id);
                let pixels =
                    sunk.and_then(|sunk| self.scaled.get(&sunk.scaled()));
                if let (Some(sunk), Some(pixels)) = (sunk, pixels) {
                    px.lay(sunk.window(), pixels);
                }
                if let Some(shape) = self.shapes.get(&id) {
                    shape.paint(px);
                }
            });
    }

    /// Whether `at`, a point on the panel, is on something pasted.
    pub(crate) fn pasted(&self, at: Point) -> bool {
        self.tops()
            .into_iter()
            .filter(|id| matches!(self.doc.body(*id), Some(Body::Portal(_))))
            .filter_map(|id| self.spot(id))
            .any(|spot| self.area(spot).contains(at))
    }

    /// The strokes, decoded, in layer order.
    #[cfg(test)]
    pub(crate) fn shapes(&self) -> impl Iterator<Item = &Shape> + Clone + '_ {
        let ids: Vec<GlyphID> = self
            .order()
            .into_iter()
            .flat_map(|(id, _)| self.layers(id))
            .collect();
        ids.into_iter()
            .filter_map(|id| self.shapes.get(&id))
    }

    /// What is on the note as seen from `view`, as [`stacked`] orders
    /// it.
    pub(crate) fn seen(&self, view: &Viewport) -> Vec<Layer> {
        self.shaped(self.order(), view)
    }

    /// The same, of what is on page `page` only.
    pub(crate) fn upon(&self, page: GlyphID, view: &Viewport) -> Vec<Layer> {
        let on = self
            .order()
            .into_iter()
            .filter(|(id, _)| self.doc.up(*id) == Some(page))
            .collect();
        self.shaped(on, view)
    }

    fn shaped(
        &self,
        order: Vec<(GlyphID, geom::Point)>,
        view: &Viewport,
    ) -> Vec<Layer> {
        let mut drawn: HashMap<GlyphID, Layer> = order
            .into_iter()
            .flat_map(|(id, frame)| self.drawn(id, frame, view, None))
            .collect();
        let area = |id: GlyphID| drawn.get(&id).map(Layer::area);
        stacked(&self.doc, &self.tops(), &area)
            .into_iter()
            .filter_map(|id| drawn.remove(&id))
            .collect()
    }

    /// Takes the edits applied since the last call, in order.
    pub(crate) fn drain(&mut self) -> Vec<Edit> {
        mem::take(&mut self.log)
    }

    /// The document.
    pub(crate) fn doc(&self) -> &Doc {
        &self.doc
    }

    /// How many strokes the note holds.
    pub(crate) fn len(&self) -> usize {
        self.shapes.len()
    }
}

/* Utilities for Note */

impl Note {
    /// Applies the edit `make` makes of the note, once an eraser contact has
    /// ended, as one step of the history: the area to repaint; nothing if it
    /// makes none, or the note refuses it.
    pub(super) fn record(
        &mut self,
        make: impl FnOnce(&Self) -> Option<Edit>,
    ) -> Option<Area> {
        let lifted = self.lift();
        let edit = make(self)?;
        let (area, inverse) = self.run(&edit)?;
        self.done.push(inverse);
        self.undone.clear();
        Some(lifted.join(area))
    }

    /// The edit that moves glyph `id` as [`Note::restack`] says, if that
    /// moves it.
    fn restacked(&self, id: GlyphID, act: Act) -> Option<Edit> {
        let parent = self.doc.up(id)?;
        let kids = self.doc.kids(parent);
        let at = kids
            .iter()
            .position(|kid| *kid == id)?;
        let last = kids.len() - 1;
        let to = match act {
            Act::Raise => (at + 1).min(last),
            Act::Lower => at.saturating_sub(1),
            Act::Top => last,
            Act::Bottom => 0,
            Act::Unlink
            | Act::Relink
            | Act::Delete
            | Act::Copy
            | Act::Link
            | Act::Menu => at,
        };
        let tree = self.doc.tree_of(id)?;
        (to != at).then(|| {
            Edit::Batch(vec![
                Edit::Remove { id },
                Edit::insert(parent, to as u32, tree),
            ])
        })
    }

    /// Erases the ink among `ids` that may be, as part of this contact's
    /// undo step. Returns the area to repaint.
    fn take(&mut self, ids: BTreeSet<GlyphID>) -> Area {
        let gone: Vec<Edit> = ids
            .into_iter()
            .filter(|id| {
                let ink = matches!(
                    self.doc.body(*id),
                    Some(Body::Stroke(_) | Body::Highlight(_))
                );
                ink && !self.doc.frozen(*id)
            })
            .map(|id| Edit::Remove { id })
            .collect();
        if gone.is_empty() {
            return Area::default();
        }
        self.rubbed(&Edit::Batch(gone))
    }

    /// Applies `edit` as part of this eraser contact's undo step. Returns
    /// the area to repaint; none if the note refuses it.
    fn rubbed(&mut self, edit: &Edit) -> Area {
        let Some((area, inverse)) = self.run(edit) else {
            return Area::default();
        };
        self.undone.clear();
        let step = match (self.rubbing, self.done.pop()) {
            (true, Some(Edit::Batch(earlier))) => Edit::Batch(
                flat(inverse)
                    .chain(earlier)
                    .collect(),
            ),
            (_, Some(top)) => {
                self.done.push(top);
                inverse
            },
            (_, None) => inverse,
        };
        self.done.push(step);
        self.rubbing = true;
        area
    }

    /// Cuts stroke `id` where an eraser went over it, on the panel only.
    /// Returns the area to repaint.
    fn carve(
        &mut self,
        id: GlyphID,
        (from, at): (Point, Point),
        reach: i32,
    ) -> Area {
        let Some(Body::Stroke(stroke)) = self.doc.body(id) else {
            return Area::default();
        };
        let view = self.view.within(self.top(id).1);
        let zero = view.sp(Point::new(0, 0));
        let way = Way {
            reach: view.sp(Point::new(reach, 0)).x - zero.x,
            from: view.sp(from),
            to: view.sp(at),
        };
        let before = self
            .cuts
            .get(&id)
            .cloned()
            .unwrap_or_else(|| vec![stroke.spots().collect()]);
        let cut: Vec<Option<Vec<Vec<Spot>>>> = before
            .iter()
            .map(|piece| way.cut(piece))
            .collect();
        if cut.iter().all(Option::is_none) {
            return Area::default();
        }
        let left: Vec<Vec<Spot>> = before
            .into_iter()
            .zip(cut)
            .flat_map(|(piece, cut)| cut.unwrap_or_else(|| vec![piece]))
            .collect();
        let shapes: Vec<Shape> = left
            .iter()
            .filter_map(|p| Stroke::new(stroke.brush, stroke.paint, p))
            .map(|piece| Shape::of(&piece, &view))
            .collect();
        let shown = Shape::joined(&shapes, stroke.paint);
        self.cuts.insert(id, left);
        let area = shown.bounds;
        self.shapes
            .insert(id, shown)
            .map_or(area, |shape| shape.bounds.join(area))
    }

    /// Puts what is `left` of stroke `id` in its place, in its layer, as
    /// part of this eraser contact's undo step. The longest piece stays the
    /// stroke it was, for what links to it. Returns the area to repaint.
    fn part(&mut self, id: GlyphID, left: Vec<Vec<Spot>>) -> Area {
        let Some(Body::Stroke(stroke)) = self.doc.body(id) else {
            return Area::default();
        };
        let moves = stroke.paint.under();
        let parent = self
            .doc
            .up(id)
            .unwrap_or(GlyphID::ROOT);
        let kids = self.doc.kids(parent);
        let at = kids
            .iter()
            .position(|kid| *kid == id)
            .unwrap_or(kids.len());
        let place = self
            .doc
            .place(id)
            .unwrap_or(Place::IDENTITY);
        let pieces: Vec<Stroke> = left
            .iter()
            .filter_map(|p| Stroke::new(stroke.brush, stroke.paint, p))
            .collect();
        let longest = pieces
            .iter()
            .enumerate()
            .max_by_key(|(_, piece)| piece.spots().count())
            .map(|(n, _)| n);
        let edits = match longest {
            Some(longest) => pieces
                .into_iter()
                .map(Body::Stroke)
                .enumerate()
                .map(|(n, body)| match n == longest {
                    true => Edit::Set { body, id },
                    false => {
                        let fresh = GlyphID(self.doc.next() + n as u64);
                        Edit::insert(
                            parent,
                            (at + n) as u32,
                            Tree {
                                place,
                                ..Tree::leaf(fresh, body)
                            },
                        )
                    },
                })
                .collect(),
            None => vec![Edit::Remove { id }],
        };
        let area = self.rubbed(&Edit::Batch(edits));
        if moves { area } else { Area::default() }
    }

    /// Applies `edit`. Returns the area to repaint, with that of every
    /// highlight which lies on something else now, and what takes the edit
    /// back; nothing if the note refuses it.
    fn run(&mut self, edit: &Edit) -> Option<(Area, Edit)> {
        let before = self
            .pastes(edit)
            .then(|| self.beds());
        let inverse = self.doc.apply(edit).ok()?;
        self.edits += 1;
        self.log.push(edit.clone());
        let area = self.sync(edit);
        let Some(before) = before else {
            return Some((area, inverse));
        };
        let moved = self
            .beds()
            .into_iter()
            .filter(|(id, bed)| {
                before
                    .get(id)
                    .is_some_and(|was| was != bed)
            })
            .filter_map(|(id, _)| self.cover(id))
            .fold(area, Area::join);
        Some((moved, inverse))
    }

    /// Whether `edit` changes what is pasted, or what that holds: no other
    /// edit moves a highlight from one thing to another.
    fn pastes(&self, edit: &Edit) -> bool {
        let pasted =
            |body: &Body| matches!(body, Body::Portal(_) | Body::Raster(_));
        let within = |id| {
            self.doc
                .body(self.top(id).0)
                .is_some_and(pasted)
        };
        match edit {
            Edit::Insert { parent, tree, .. } => {
                pasted(&tree.body) || within(*parent)
            },
            Edit::Remove { id } | Edit::Set { id, .. } => within(*id),
            Edit::Batch(edits) => edits
                .iter()
                .any(|edit| self.pastes(edit)),
        }
    }

    /// Which of what is pasted each loose highlight lies on, if on any.
    fn beds(&self) -> HashMap<GlyphID, Option<GlyphID>> {
        let tops: HashSet<GlyphID> = self.tops().into_iter().collect();
        let mut bed = None;
        stacked(&self.doc, &self.tops(), &|id| self.cover(id))
            .into_iter()
            .filter(|id| tops.contains(id))
            .filter_map(|id| match self.doc.body(id)? {
                Body::Portal(_) | Body::Raster(_) => {
                    bed = Some(id);
                    None
                },
                _ => Some((id, bed)),
            })
            .collect()
    }

    /// The area of the panel glyph `id` itself covers, if it shows.
    fn cover(&self, id: GlyphID) -> Option<Area> {
        let shape = self
            .shapes
            .get(&id)
            .map(|shape| shape.bounds);
        let sunk = || {
            self.sunk
                .iter()
                .find(|sunk| sunk.id == id)
        };
        shape.or_else(|| sunk().map(|sunk| sunk.area))
    }

    /// Every glyph that may be a stroke, in layer order, with the origin of
    /// its frame in document space: a page's for a PDF's, else the root's.
    fn order(&self) -> Vec<(GlyphID, geom::Point)> {
        self.doc
            .kids(GlyphID::ROOT)
            .iter()
            .flat_map(|id| match self.frame(*id) {
                Some(frame) => self
                    .doc
                    .kids(*id)
                    .iter()
                    .map(|kid| (*kid, frame))
                    .collect(),
                None => vec![(*id, geom::Point::default())],
            })
            .collect()
    }

    /// The glyphs of [`Note::order`].
    fn tops(&self) -> Vec<GlyphID> {
        self.order()
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    /// Where frame `id`'s space starts in document space, if it is one of
    /// the layout's frames.
    fn frame(&self, id: GlyphID) -> Option<geom::Point> {
        self.layout.as_ref()?.offset(id)
    }

    /// Has what shows follow `edit`, which was just applied. Returns the area
    /// to repaint.
    fn sync(&mut self, edit: &Edit) -> Area {
        let changed = self.follow(edit);
        match removes(edit) {
            true => changed.join(self.clear()),
            false => changed,
        }
    }

    /// Lets go of the shapes of what is in the note no more, as what was
    /// within a glyph that was removed. Returns the area to repaint.
    fn clear(&mut self) -> Area {
        let doc = &self.doc;
        self.shapes
            .extract_if(.., |id, _| doc.body(*id).is_none())
            .map(|(_, shape)| shape.bounds)
            .fold(Area::default(), Area::join)
    }

    /// As [`Self::sync`], but for what was within what `edit` removed.
    fn follow(&mut self, edit: &Edit) -> Area {
        match edit {
            Edit::Insert { tree, .. } => {
                let (top, frame) = self.top(tree.id);
                self.show(top, frame)
            },
            Edit::Set { id, .. } => {
                let before = self
                    .shapes
                    .remove(id)
                    .map_or(Area::default(), |shape| shape.bounds);
                let (top, frame) = self.top(*id);
                before.join(self.show(top, frame))
            },
            Edit::Remove { id } => {
                let gone = self
                    .shapes
                    .remove(id)
                    .map_or(Area::default(), |s| s.bounds);
                let (put, sunk): (Vec<Sunk>, Vec<Sunk>) = self
                    .sunk
                    .iter()
                    .filter(|placed| self.doc.body(placed.id).is_some())
                    .cloned()
                    .partition(|placed| self.top(placed.id).0 == *id);
                let area = put
                    .iter()
                    .map(|placed| placed.area)
                    .fold(gone, Area::join);
                let sunk = put
                    .into_iter()
                    .chain(sunk)
                    .collect();
                area.join(self.fit(sunk))
            },
            Edit::Batch(edits) => edits
                .iter()
                .map(|e| self.follow(e))
                .fold(Area::default(), Area::join),
        }
    }

    /// The glyph among the canvas's or a page's kids that is glyph `id` or
    /// holds it, with the origin of its parent's frame in document space.
    fn top(&self, id: GlyphID) -> (GlyphID, geom::Point) {
        let holder = |at: &GlyphID| {
            self.doc
                .up(*at)
                .filter(|up| *up != GlyphID::ROOT && self.frame(*up).is_none())
        };
        let top = iter::successors(Some(id), holder)
            .last()
            .unwrap_or(id);
        let frame = self
            .doc
            .up(top)
            .and_then(|up| self.frame(up))
            .unwrap_or_default();
        (top, frame)
    }

    /// Draws glyph `id`, which holds what was just inserted or is it, its
    /// parent's frame at `frame`. Returns the area to repaint.
    fn show(&mut self, id: GlyphID, frame: geom::Point) -> Area {
        let view = self.view;
        let (inks, images) = split(self.drawn(id, frame, &view, None));
        let bounds = inks
            .iter()
            .map(|(_, shape)| shape.bounds)
            .fold(Area::default(), Area::join);
        self.shapes.extend(inks);
        if images.is_empty() {
            return bounds;
        }
        let fresh: HashSet<GlyphID> = images
            .iter()
            .map(|placed| placed.id)
            .collect();
        let kept = self
            .sunk
            .iter()
            .filter(|placed| !fresh.contains(&placed.id))
            .cloned();
        let sunk = kept.chain(images).collect();
        bounds.join(self.fit(sunk))
    }

    /// What glyph `id` draws, its parent's frame at `frame` in document
    /// space, seen at `view`, in paint order: a stroke's or a highlight's
    /// ink; a raster's image, cut to `mask`, the mask of the portal holding
    /// it, in that portal's space; or a link's frame, unless it is a
    /// quotation, which has none, and then what a portal holds, moved to
    /// where it sits.
    fn drawn(
        &self,
        id: GlyphID,
        frame: geom::Point,
        view: &Viewport,
        mask: Option<&geom::Shape>,
    ) -> Vec<(GlyphID, Layer)> {
        let Some(body) = self.doc.body(id) else {
            return Vec::new();
        };
        let at = self.inside(id, frame);
        match body {
            Body::Raster(raster) => {
                let end = geom::Point::new(
                    Sp(at.x.0 + raster.width.0),
                    Sp(at.y.0 + raster.height.0),
                );
                let (a, b) = (view.px(at), view.px(end));
                let back = frame - at;
                let sunk = Sunk {
                    area: Area::new(a.x, a.y, b.x - 1, b.y - 1),
                    mask: mask.map(|mask| mask.moved(back)),
                    raster: *raster,
                    id,
                };
                vec![(id, Layer::Image(sunk))]
            },
            Body::Portal(portal) => {
                let place = self
                    .doc
                    .place(id)
                    .unwrap_or(Place::IDENTITY);
                let scaled = view.placed(at, place.scale());
                let framed = portal.linked && portal.form == Form::Region;
                let outline = portal
                    .frame()
                    .filter(|_| framed)
                    .and_then(|bounds| ink::outline(&rounded(bounds), &scaled));
                let mask = portal.mask.first();
                let origin = geom::Point::default();
                let inner = held(&self.doc, id)
                    .into_iter()
                    .flat_map(|kid| self.drawn(kid, origin, &scaled, mask));
                outline
                    .map(|shape| (id, Layer::Ink(shape)))
                    .into_iter()
                    .chain(inner)
                    .collect()
            },
            Body::Highlight(mark) if self.flows(id) => {
                let lines = self.lines(&mark.span);
                let shape = Shape::along(&lines, mark.paint, view);
                vec![(id, Layer::Ink(shape))]
            },
            body => Shape::glyph(body, &view.within(frame))
                .map(|shape| (id, Layer::Ink(shape)))
                .into_iter()
                .collect(),
        }
    }

    /// The links on the note that no other link holds, each with where its
    /// frame lands on the panel.
    pub(crate) fn links(&self) -> Vec<(GlyphID, Area)> {
        self.order()
            .into_iter()
            .flat_map(|(id, _)| self.outermost(id))
            .filter_map(|id| Some((id, self.area(self.spot(id)?))))
            .collect()
    }

    /// The links that glyph `id` is, or, of a copy, holds, but for those a
    /// link of these holds.
    fn outermost(&self, id: GlyphID) -> Vec<GlyphID> {
        match self.doc.body(id) {
            Some(Body::Portal(portal)) if portal.linked => vec![id],
            Some(Body::Portal(_)) => held(&self.doc, id)
                .into_iter()
                .flat_map(|kid| self.outermost(kid))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Where glyph `id`, its parent's frame at `frame` in document space,
    /// puts what it holds: its frame moved by its place.
    fn inside(&self, id: GlyphID, frame: geom::Point) -> geom::Point {
        let place = self
            .doc
            .place(id)
            .unwrap_or(Place::IDENTITY);
        let corner = place.apply(geom::Point::default());
        frame + corner
    }

    /// The decoded image `png`, if the note was given it.
    pub(crate) fn image(&self, png: &Hash) -> Option<&Pixmap> {
        self.images.get(png)?.as_ref()
    }

    /// Takes `sunk` as the rasters on the note at the view and scales the
    /// part of their images on the panel to where they land, cut to their
    /// masks, keeping only the scalings in use: whatever the zoom, no more
    /// than the panel is ever scaled per raster. Returns where a raster
    /// appeared or went.
    fn fit(&mut self, sunk: Vec<Sunk>) -> Area {
        let kept = |placed: &&Sunk| {
            sunk.contains(placed) && self.sunk.contains(placed)
        };
        let changed = sunk
            .iter()
            .chain(&self.sunk)
            .filter(|placed| !kept(placed))
            .map(|placed| placed.area)
            .fold(Area::default(), Area::join);
        let wanted: Vec<Scaled> = sunk
            .iter()
            .map(Sunk::scaled)
            .collect();
        self.scaled
            .retain(|key, _| wanted.contains(key));
        let near: HashSet<Hash> = sunk
            .iter()
            .filter(|placed| placed.near())
            .map(|placed| placed.raster.png)
            .collect();
        self.images
            .retain(|png, image| image.is_none() || near.contains(png));
        sunk.iter().for_each(|placed| {
            let key = placed.scaled();
            if self.scaled.contains_key(&key) {
                return;
            }
            let Some(Some(image)) = self.images.get(&placed.raster.png) else {
                return;
            };
            let cut = (&placed.raster, placed.mask.as_ref());
            if let Some(pixels) = preview::fitted(image, (key.1, key.2), cut) {
                self.scaled.insert(key, pixels);
            }
        });
        self.sunk = sunk;
        changed
    }

    /// Glyph `id` and what it holds, in layer order.
    #[cfg(test)]
    fn layers(&self, id: GlyphID) -> Vec<GlyphID> {
        let inner = match self.doc.body(id) {
            Some(Body::Portal(_)) => held(&self.doc, id),
            _ => Vec::new(),
        };
        iter::once(id)
            .chain(
                inner
                    .into_iter()
                    .flat_map(|kid| self.layers(kid)),
            )
            .collect()
    }
}

/// `drawn`, a walk's layers in paint order, as its ink, by glyph, and its
/// images.
fn split(drawn: Vec<(GlyphID, Layer)>) -> (Vec<(GlyphID, Shape)>, Vec<Sunk>) {
    let (mut inks, mut images) = (Vec::new(), Vec::new());
    drawn
        .into_iter()
        .for_each(|(id, layer)| match layer {
            Layer::Ink(shape) => inks.push((id, shape)),
            Layer::Image(sunk) => images.push(sunk),
        });
    (inks, images)
}

/// Whether `edit` removes anything.
fn removes(edit: &Edit) -> bool {
    match edit {
        Edit::Batch(edits) => edits.iter().any(removes),
        Edit::Insert { .. } | Edit::Set { .. } => false,
        Edit::Remove { .. } => true,
    }
}

/// The edits of `edit`, a batch's in order.
fn flat(edit: Edit) -> impl Iterator<Item = Edit> {
    match edit {
        Edit::Batch(edits) => edits,
        edit => vec![edit],
    }
    .into_iter()
}

/// The outline of `rect` with rounded corners, around from its top left.
fn rounded(rect: geom::Rect) -> Vec<geom::Point> {
    let r = Scale::PANEL.sp(ROUND).0 as f64;
    let (x0, y0) = (rect.min.x.0 as f64 + r, rect.min.y.0 as f64 + r);
    let (x1, y1) = (rect.max.x.0 as f64 - r, rect.max.y.0 as f64 - r);
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
        .into_iter()
        .enumerate()
        .flat_map(|(corner, (x, y))| {
            (0..=ARC).map(move |step| {
                let turn = (corner + 2) as f64 + step as f64 / ARC as f64;
                let angle = turn * FRAC_PI_2;
                let at = |v: f64| Sp(v.round() as i64);
                geom::Point::new(
                    at(x + r * angle.cos()),
                    at(y + r * angle.sin()),
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod test {
    mod hand;

    use super::*;

    use std::time::Duration;
    use std::time::Instant;

    use tiny_skia::Transform;

    /// How near the eraser what it takes lies.
    const REACH: i32 = 22;

    use stepanova_core::codec::seal;
    use stepanova_core::glyph::Raster;
    use stepanova_core::hash::DocID;
    use stepanova_core::hash::Hash;
    use stepanova_core::portal::Stamped;
    use stepanova_core::session::Cut;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Params;
    use stepanova_core::session::Stage;
    use stepanova_core::session::Tier;
    use stepanova_core::session::Turn;
    use stepanova_core::version::Semver;
    use stepanova_core::version::Stamp;

    use stepanova_core::color::Color;
    use stepanova_ui::ink::Ink;
    use stepanova_ui::ink::Mark;
    use stepanova_ui::ink::Width;
    use stepanova_ui::leaf;
    use stepanova_ui::pixels::BLACK;
    use stepanova_ui::pixels::WHITE;
    use stepanova_ui::print::Mark as Drawn;
    use stepanova_ui::print::Space;
    use stepanova_ui::viewport::Viewport;

    fn black() -> Mark {
        Mark::ink(Width::Medium, Color::Black)
    }

    fn line(mark: Mark, from: (i32, i32), to: (i32, i32)) -> Stroke {
        let mut ink = Ink::new(mark, Viewport::default());
        ink.push(Point::new(from.0, from.1), 0);
        ink.push(Point::new(to.0, to.1), 0);
        ink.glyph().unwrap()
    }

    #[test]
    fn a_step_that_can_no_longer_be_undone_walls_the_history() {
        let doc = session::new(Sp(1 << 24));
        let mut note = Note::open(doc, None);
        let ink = Body::Stroke(line(black(), (10, 10), (90, 40)));
        let ink = Tree::leaf(GlyphID(2), ink);
        note.record(|_| Some(Edit::insert(GlyphID(1), 0, ink)));
        assert_eq!(note.done.len(), 1);
        let cut = Cut {
            line: vec![
                geom::Point::new(Sp(0), Sp(1 << 22)),
                geom::Point::new(Sp(1 << 24), Sp(1 << 22)),
            ],
            params: Params {
                effort: Effort::Low,
                tier: Tier::Fast,
            },
        };
        let ticket = Hash::of(b"ticket");
        [
            Stage::Cut(cut.clone()),
            Stage::Pending {
                version: ticket,
                ticket,
                cut,
            },
        ]
        .into_iter()
        .for_each(|stage| {
            let body = Body::Turn(Box::new(Turn::Ask(stage)));
            note.doc
                .apply(&Edit::Set {
                    id: GlyphID(1),
                    body,
                })
                .unwrap();
        });
        note.undo();
        assert!(
            note.doc.body(GlyphID(2)).is_some(),
            "the sent ink stays"
        );
        assert!(
            note.done.is_empty() && note.undone.is_empty(),
            "walled"
        );
    }

    #[test]
    fn a_small_pan_keeps_an_image_s_scaling_and_far_images_are_let_go() {
        let raster = Raster {
            png: Hash::of(b"png"),
            height: Sp(1 << 20),
            width: Sp(1 << 20),
            px: (100, 100),
        };
        let at = |x: i32, y: i32| Sunk {
            area: Area::sized(x, y, 3000, 3000),
            raster,
            id: GlyphID(1),
            mask: None,
        };
        assert_eq!(
            at(100, 100).scaled(),
            at(110, 90).scaled(),
            "same scaling"
        );
        assert_ne!(
            at(100, 100).scaled(),
            at(-400, 100).scaled(),
            "a long way"
        );
        assert!(at(100, 100).near());
        assert!(!at(100, 10_000).near(), "screens away: let go");
    }

    #[test]
    fn a_raster_paints_its_image_where_it_sits_cut_to_its_lasso() {
        let mut note = Note::default();
        let corners = ((100, 100), (200, 180));
        let png = Hash::of(b"png");
        image(&mut note, corners, (png, 0), (1, 1));
        let within = &[(100, 100), (100, 180), (200, 180)];
        let mut cut = Note::default();
        let shown = pictured(&mut cut, corners, within, (png, 0), (1, 1));
        assert!(
            shown.contains(Point::new(150, 140)),
            "its area repaints"
        );
        let at = |note: &Note, x: usize, y: usize| painted(note)[y * 400 + x];
        assert_eq!(at(&note, 150, 140), BLACK, "inside");
        assert_eq!(at(&note, 300, 300), WHITE, "outside");
        assert_eq!(at(&note, 190, 110), BLACK, "the whole box");
        assert_eq!(at(&cut, 110, 170), BLACK, "inside the lasso");
        assert_eq!(at(&cut, 190, 110), WHITE, "outside it");
    }

    #[test]
    fn what_is_laid_on_a_piece_covers_it_and_what_is_under_it_does_not() {
        let mut note = Note::default();
        let blue = Mark::ink(Width::Thick, Color::Blue);
        let yellow = Mark::highlight(Width::Medium, Color::Yellow);
        let tint = Color::Yellow.tint();
        note.add(line(blue, (50, 120), (350, 120)));
        let png = Hash::of(b"png");
        image(
            &mut note,
            ((100, 100), (200, 180)),
            (png, 255),
            (1, 1),
        );
        let at = |note: &Note, x: usize, y: usize| {
            let whole = (Transform::identity(), 1.0);
            let mut pixmap = Pixmap::new(400, 400).unwrap();
            pixmap.fill(tiny_skia::Color::WHITE);
            preview::show(&mut pixmap, note, &note.view(), whole);
            let small = pixmap
                .pixel(x as u32, y as u32)
                .unwrap();
            let color = small.demultiply();
            let small = [color.blue(), color.green(), color.red()];
            let small = [&small[..], &[(WHITE >> 24) as u8]].concat();
            let small = u32::from_le_bytes(small.try_into().unwrap());
            let whole = painted(note)[y * 400 + x];
            assert_eq!(small, whole, "in both");
            whole
        };
        assert_eq!(at(&note, 60, 120), Color::Blue.rgb());
        assert_eq!(at(&note, 150, 120), WHITE, "the piece is over it");
        note.add(line(yellow, (50, 120), (350, 120)));
        assert_eq!(at(&note, 150, 120), tint, "highlighted");
        note.add(line(blue, (150, 90), (150, 190)));
        assert_eq!(at(&note, 150, 150), Color::Blue.rgb());
        assert_eq!(
            at(&note, 150, 120),
            Color::Blue.rgb(),
            "ink over it"
        );
        assert!(note.pasted(Point::new(150, 150)));
        assert!(!note.pasted(Point::new(60, 120)));
    }

    #[test]
    fn a_file_of_a_note_shows_what_the_panel_does_where_it_does() {
        let mut note = Note::default();
        let (view, yellow) = (Viewport::default(), Color::Yellow);
        let mark = Mark::highlight(Width::Medium, yellow);
        note.add(line(black(), (50, 100), (350, 130)));
        let shape = geom::Shape::Rect(geom::Rect {
            min: view.sp(Point::new(40, 50)),
            max: view.sp(Point::new(360, 150)),
        });
        let chosen = note.chosen(&shape).1;
        let entry = capture::capture(
            note.doc(),
            (GlyphID::ROOT, None),
            (&shape, &chosen),
            &source("Note"),
            true,
        );
        let below = Place::new(3, 2, view.sp(Point::new(40, 250)));
        note.paste(&entry.unwrap(), below.unwrap());
        let png = (Hash::of(b"png"), 255);
        image(&mut note, ((100, 90), (200, 180)), png, (1, 1));
        [120, 330]
            .into_iter()
            .for_each(|y| {
                note.add(line(black(), (60, y), (350, y)));
                note.add(line(mark, (50, y), (360, y)));
            });
        let panel: Vec<Area> = note
            .seen(&view)
            .iter()
            .map(Layer::area)
            .collect();
        let space = Space::of(geom::Point::default());
        let tops: Vec<(GlyphID, Space)> = note
            .tops()
            .into_iter()
            .map(|id| (id, space))
            .collect();
        let file: Vec<Area> = leaf::shown(note.doc(), &tops)
            .into_iter()
            .filter(|(_, printed)| !matches!(printed.mark, Drawn::Lead(_)))
            .map(|(_, printed)| geom::Rect::from(printed.area))
            .map(|rect| (view.px(rect.min), view.px(rect.max)))
            .map(|(a, b)| Area::new(a.x, a.y, b.x, b.y))
            .collect();
        assert_eq!([panel.len(), file.len()], [8, 8]);
        let near = |a: &Area, b: &Area| {
            let (inner, outer) = (b.grow(-2), b.grow(2));
            a.join(inner) == *a && a.join(outer) == outer
        };
        let same = panel
            .iter()
            .zip(&file)
            .all(|(a, b)| near(a, b));
        assert!(same, "{panel:?} {file:?}");
    }

    #[test]
    fn a_highlight_on_a_copy_of_ink_is_over_that_ink() {
        let mut note = Note::default();
        let red = Mark::ink(Width::Thick, Color::Red);
        note.add(line(red, (50, 100), (350, 100)));
        let view = note.view();
        let shape = geom::Shape::Rect(geom::Rect {
            min: view.sp(Point::new(40, 50)),
            max: view.sp(Point::new(360, 150)),
        });
        let chosen = note.chosen(&shape).1;
        let entry = capture::capture(
            note.doc(),
            (GlyphID::ROOT, None),
            (&shape, &chosen),
            &source("Note"),
            false,
        )
        .unwrap();
        let below = Place::new(1, 1, view.sp(Point::new(40, 250)));
        note.paste(&entry, below.unwrap());
        let mark = Mark::highlight(Width::Medium, Color::Green);
        [100, 300]
            .into_iter()
            .for_each(|y| {
                note.add(line(mark, (50, y), (350, y)));
            });
        let at = |y: usize| painted(&note)[y * 400 + 200];
        assert_eq!(at(100), Color::Red.rgb(), "under loose ink");
        assert_ne!(at(300), Color::Red.rgb(), "over what was pasted");
    }

    #[test]
    fn the_eraser_leaves_a_link_alone_and_takes_the_ink_under_it() {
        let mut note = Note::default();
        note.look(Viewport::default());
        note.add(line(black(), (100, 100), (400, 100)));
        let view = note.view();
        let (from, to) = (
            view.sp(Point::new(50, 50)),
            view.sp(Point::new(450, 150)),
        );
        let shape = geom::Shape::Rect(geom::Rect { min: from, max: to });
        let entry = capture::capture(
            note.doc(),
            (GlyphID::ROOT, None),
            (&shape, &note.chosen(&shape).1),
            &source("Note"),
            true,
        )
        .unwrap();
        note.paste(&entry, Place::new(1, 1, from).unwrap());
        assert_eq!(
            note.len(),
            3,
            "the stroke, the frame and its copy"
        );
        note.erase(Point::new(250, 100), REACH, &[]);
        assert_eq!(note.len(), 2, "the stroke goes, the link stays");
    }

    #[test]
    fn a_glyph_moves_among_its_siblings_and_undo_moves_it_back() {
        let mut note = Note::default();
        note.look(Viewport::default());
        (0..3).for_each(|n| {
            note.add(line(
                black(),
                (100, 100 + n * 50),
                (300, 100 + n * 50),
            ));
        });
        let kids = |note: &Note| {
            note.doc()
                .kids(GlyphID::ROOT)
                .to_vec()
        };
        let [a, b, c] = kids(&note)[..] else {
            panic!("three strokes");
        };
        assert!(
            note.restack(a, Act::Top)
                .bounds()
                .is_some(),
            "repaints"
        );
        assert_eq!(kids(&note), [b, c, a]);
        note.restack(a, Act::Lower);
        assert_eq!(kids(&note), [b, a, c]);
        note.restack(a, Act::Bottom);
        assert_eq!(kids(&note), [a, b, c]);
        assert!(
            note.restack(a, Act::Lower)
                .bounds()
                .is_none(),
            "already at the back"
        );
        note.undo();
        assert_eq!(kids(&note), [b, a, c], "one step back");
    }

    #[test]
    fn erasing_removes_hit_strokes_and_reports_their_area() {
        let mut note = Note::default();
        note.add(line(black(), (0, 0), (100, 0)));
        note.add(line(black(), (0, 50), (100, 50)));
        note.add(line(black(), (0, 500), (100, 500)));
        let area = note.erase(Point::new(50, 2), REACH, &[]);
        assert_eq!(note.len(), 2);
        assert!(area.contains(Point::new(50, 0)));
        assert!(
            note.erase(Point::new(50, 400), REACH, &[])
                .empty()
        );
    }

    #[test]
    fn a_free_eraser_takes_what_it_goes_over_in_one_step() {
        let mut note = Note::default();
        note.add(line(black(), (0, 0), (600, 0)));
        note.add(line(black(), (0, 300), (600, 300)));
        note.drain();
        let before = seal(&note.doc().tree());
        let start = Doc::from(note.doc().tree(), note.doc().next()).unwrap();
        let rub = |note: &mut Note, from: (i32, i32), to: (i32, i32)| {
            let [from, to] = [from, to].map(|(x, y)| Point::new(x, y));
            note.rub((from, to), REACH, &[])
        };
        let area = rub(&mut note, (200, -100), (200, 100));
        assert!(area.contains(Point::new(200, 0)));
        rub(&mut note, (400, 100), (400, -100));
        let inked = |note: &Note, x: i32, y: i32| {
            let at = Point::new(x, y);
            note.shapes()
                .any(|shape| shape.near(at, 0))
        };
        assert!(!inked(&note, 200, 0) && !inked(&note, 400, 0));
        assert!(inked(&note, 300, 0) && inked(&note, 200, 300));
        assert!(
            note.drain().is_empty(),
            "nothing is written meanwhile"
        );
        note.lift();
        assert!(
            !inked(&note, 200, 0) && inked(&note, 300, 0),
            "the same"
        );
        let kids = note
            .doc()
            .kids(GlyphID::ROOT)
            .to_vec();
        assert_eq!(kids.len(), 4, "three pieces and the other stroke");
        let Some(Body::Stroke(last)) = note.doc().body(kids[3]) else {
            panic!("a stroke");
        };
        let under = last
            .spots()
            .all(|spot| spot.at.y > Sp(0));
        assert!(under, "in the layer it was");
        let mut again = start;
        note.drain()
            .iter()
            .for_each(|edit| drop(again.apply(edit).unwrap()));
        assert_eq!(
            again.tree(),
            note.doc().tree(),
            "as it was written"
        );
        note.undo();
        assert_eq!(seal(&note.doc().tree()), before, "one step back");
        note.redo();
        assert_eq!(
            note.doc()
                .kids(GlyphID::ROOT)
                .len(),
            4
        );
        rub(&mut note, (-100, 300), (700, 300));
        note.undo();
        assert_eq!(
            note.doc()
                .kids(GlyphID::ROOT)
                .len(),
            4,
            "whole again"
        );
    }

    #[test]
    fn the_longest_piece_of_a_cut_stroke_stays_that_stroke() {
        let mut note = Note::default();
        note.add(line(black(), (0, 0), (600, 0)));
        let id = note.doc().kids(GlyphID::ROOT)[0];
        note.rub(
            (Point::new(150, -100), Point::new(150, 100)),
            REACH,
            &[],
        );
        note.lift();
        let kids = note.doc().kids(GlyphID::ROOT);
        assert_eq!(kids.len(), 2);
        assert_eq!(kids[1], id, "in its order along the stroke");
        assert_ne!(kids[0], id);
        let whole = note.undo();
        assert!(
            whole.contains(Point::new(150, 0)),
            "drawn again whole"
        );
        assert_eq!(note.doc().kids(GlyphID::ROOT), [id]);
        let cut = note.redo();
        assert!(cut.contains(Point::new(150, 0)), "and cut again");
    }

    #[test]
    fn one_eraser_contact_is_one_undo_step() {
        let mut note = Note::default();
        [0, 50, 100]
            .into_iter()
            .for_each(|y| {
                note.add(line(black(), (0, y), (100, y)));
            });
        note.erase(Point::new(50, 0), REACH, &[]);
        note.erase(Point::new(50, 50), REACH, &[]);
        note.erase(Point::new(50, 100), REACH, &[]);
        note.lift();
        assert_eq!(note.len(), 0);
        note.undo();
        assert_eq!(note.len(), 3);
        note.redo();
        assert_eq!(note.len(), 0);
        note.undo();
        note.erase(Point::new(50, 0), REACH, &[]);
        note.lift();
        note.erase(Point::new(50, 50), REACH, &[]);
        note.undo();
        assert_eq!(note.len(), 2, "a new contact is a new step");
    }

    #[test]
    fn an_undo_mid_contact_closes_its_step() {
        let mut note = Note::default();
        [0, 50, 100]
            .into_iter()
            .for_each(|y| {
                note.add(line(black(), (0, y), (100, y)));
            });
        note.erase(Point::new(50, 0), REACH, &[]);
        note.lift();
        note.erase(Point::new(50, 50), REACH, &[]);
        note.undo();
        assert_eq!(note.len(), 2);
        note.erase(Point::new(50, 100), REACH, &[]);
        note.lift();
        note.undo();
        assert_eq!(
            note.len(),
            2,
            "the rest of the contact is its own step"
        );
    }

    #[test]
    fn a_highlight_on_a_piece_is_painted_anew_once_that_shrinks() {
        let mut note = Note::default();
        note.add(line(black(), (10, 10), (40, 10)));
        note.add(line(black(), (210, 110), (240, 110)));
        let shape = geom::Shape::Rect(geom::Rect {
            min: note.view().sp(Point::new(0, 0)),
            max: note
                .view()
                .sp(Point::new(260, 130)),
        });
        let (owner, kids) = note.chosen(&shape);
        let entry = capture::capture(
            note.doc(),
            (owner, None),
            (&shape, &kids),
            &source("Note"),
            false,
        );
        note.add(line(black(), (200, 230), (200, 270)));
        let to = note.view().sp(Point::new(60, 190));
        note.paste(&entry.unwrap(), Place::new(1, 1, to).unwrap())
            .unwrap();
        let yellow = Mark::highlight(Width::Medium, Color::Yellow);
        note.add(line(yellow, (180, 250), (220, 250)));
        let area = note.erase(Point::new(285, 300), REACH, &[]);
        assert!(!area.empty(), "a stroke of the piece is gone");
        assert!(area.contains(Point::new(200, 250)));
    }

    #[test]
    fn only_highlights_settle() {
        let mut note = Note::default();
        let mark = line(
            Mark::highlight(Width::Medium, Color::Grey),
            (10, 10),
            (20, 10),
        );
        assert!(!note.add(mark).unwrap().empty());
        assert!(
            note.add(line(black(), (0, 0), (1, 1)))
                .unwrap()
                .empty()
        );
    }

    fn source(cite: &str) -> capture::Source {
        capture::Source {
            version: Stamped {
                number: Semver::default(),
                head: Hash::of(b"head"),
            },
            doc: DocID::new([1; 16]),
            cite: cite.into(),
            when: Stamp(0),
        }
    }

    /// The panel pixels, 400 a row, `note` paints from the origin.
    fn painted(note: &Note) -> Vec<u32> {
        let frame = Area::sized(0, 0, 400, 400);
        let mut data = vec![WHITE; 400 * 400];
        note.paint(&mut Pixels::new(&mut data, 400, frame));
        data
    }

    /// Pastes a capture of a page image, `png`, spanning panel pixels
    /// `from` to `to` at the default view, scaled by `num / den`, and gives
    /// the note that image in grey `level`. Returns the portal's id.
    fn image(
        note: &mut Note,
        (from, to): ((i32, i32), (i32, i32)),
        image: (Hash, u8),
        scale: (u32, u32),
    ) -> GlyphID {
        let around = &[from, (to.0, from.1), to, (from.0, to.1)];
        pictured(note, (from, to), around, image, scale);
        *note
            .doc()
            .kids(GlyphID::ROOT)
            .last()
            .unwrap()
    }

    /// As [`image`], what is captured being what `lasso` holds: what
    /// repaints.
    fn pictured(
        note: &mut Note,
        (from, to): ((i32, i32), (i32, i32)),
        lasso: &[(i32, i32)],
        (png, level): (Hash, u8),
        (num, den): (u32, u32),
    ) -> Area {
        let at = |(x, y): (i32, i32)| Viewport::default().sp(Point::new(x, y));
        let raster = Raster {
            height: at(to).y - at(from).y,
            width: at(to).x - at(from).x,
            px: (4, 4),
            png,
        };
        let shape = geom::Shape::Lasso(
            lasso
                .iter()
                .copied()
                .map(at)
                .collect(),
        );
        let under = (GlyphID::ROOT, Some(Body::Raster(raster)));
        let taken = (&shape, &[][..]);
        let entry =
            capture::capture(note.doc(), under, taken, &source("Book"), false)
                .unwrap();
        let place = Place::new(num, den, at(from)).unwrap();
        let shown = note.paste(&entry, place).unwrap();
        assert_eq!(note.missing(), HashSet::from([png]));
        let mut pixmap = Pixmap::new(4, 4).unwrap();
        pixmap.fill(tiny_skia::Color::from_rgba8(
            level, level, level, 255,
        ));
        note.adopt(png, Some(pixmap));
        assert!(note.missing().is_empty());
        shown
    }

    #[test]
    fn an_image_partly_off_the_screen_is_painted_upright() {
        let mut note = Note::default();
        let png = Hash::of(b"png");
        let across = ((-300, 50), (500, 350));
        image(&mut note, across, (png, 0), (1, 1));
        let mut halves = Pixmap::new(4, 4).unwrap();
        halves
            .pixels_mut()
            .iter_mut()
            .enumerate()
            .for_each(|(n, pixel)| {
                let level = if n % 4 < 2 { 0 } else { 255 };
                let grey =
                    tiny_skia::Color::from_rgba8(level, level, level, 255);
                *pixel = grey.premultiply().to_color_u8();
            });
        note.scaled.clear();
        note.adopt(png, Some(halves));
        let data = painted(&note);
        let row = |y: usize| &data[y * 400..(y + 1) * 400];
        assert_eq!(row(60), row(340), "every row the same");
        assert!(row(60)[0] < 0xff40_4040, "dark on the left");
        assert_eq!(row(60)[399], WHITE);
    }

    #[test]
    fn an_image_sent_to_the_back_is_painted_behind() {
        let mut note = Note::default();
        let (a, b) = (Hash::of(b"a"), Hash::of(b"b"));
        image(
            &mut note,
            ((100, 100), (200, 180)),
            (a, 0),
            (1, 1),
        );
        let b = image(
            &mut note,
            ((150, 140), (250, 220)),
            (b, 128),
            (1, 1),
        );
        let overlap = |note: &Note| painted(note)[160 * 400 + 175] & 0xff;
        assert_eq!(overlap(&note), 128, "b, pasted last, is on top");
        let both = Point::new(175, 160);
        assert!(
            note.restack(b, Act::Bottom)
                .contains(both)
        );
        assert_eq!(overlap(&note), 0, "a now covers b");
        assert!(note.undo().contains(both), "and is painted anew");
        assert_eq!(overlap(&note), 128, "undo puts b back on top");
    }

    #[test]
    fn undoing_an_erase_inside_a_copy_shows_the_stroke_where_it_sits() {
        let mut note = Note::default();
        note.add(line(black(), (100, 100), (400, 100)));
        let view = note.view();
        let (from, to) = (
            view.sp(Point::new(50, 50)),
            view.sp(Point::new(450, 150)),
        );
        let shape = geom::Shape::Rect(geom::Rect { min: from, max: to });
        let kids = note.chosen(&shape).1;
        let owner = (GlyphID::ROOT, None);
        let taken = (&shape, kids.as_slice());
        let entry =
            capture::capture(note.doc(), owner, taken, &source("Note"), false)
                .unwrap();
        let below = view.sp(Point::new(50, 650));
        note.paste(&entry, Place::new(1, 1, below).unwrap());
        let shown = |note: &Note| -> Vec<Area> {
            note.shapes()
                .map(|shape| shape.bounds)
                .collect()
        };
        let walked = |note: &Note| -> Vec<Area> {
            note.seen(&note.view())
                .iter()
                .map(Layer::area)
                .collect()
        };
        note.erase(Point::new(250, 700), REACH, &[]);
        note.lift();
        assert_eq!(note.len(), 1, "the copy's stroke is erased");
        note.undo();
        assert_eq!(note.len(), 2, "and back");
        assert_eq!(
            shown(&note),
            walked(&note),
            "where a fresh walk puts it"
        );
    }

    /// The view from the origin at `zoom` %.
    fn zoomed(zoom: u32) -> Viewport {
        let last = stepanova_core::meta::Last {
            origin: geom::Point::default(),
            page: None,
            zoom,
        };
        Viewport::from(last, geom::Point::default())
    }

    #[test]
    fn images_are_scaled_no_larger_than_the_screen() {
        let mut note = Note::default();
        let page = (Hash::of(b"page"), 0);
        image(&mut note, ((100, 100), (737, 737)), page, (1, 1));
        note.look(zoomed(800));
        let held: usize = note
            .scaled
            .values()
            .map(Vec::len)
            .sum();
        assert!(
            held <= 2160 * 2160,
            "{held} pixels held for one image, the screen has {}",
            2160 * 2160
        );
    }

    #[test]
    #[ignore = "R-8: a placed view floors its zoom to a whole percent"]
    fn a_scaled_paste_keeps_its_size_at_every_zoom() {
        let mut note = Note::default();
        let shrunk = (Hash::of(b"shrunk"), 0);
        image(
            &mut note,
            ((0, 0), (1000, 1000)),
            shrunk,
            (102, 1024),
        );
        let sizes: Vec<(u32, f64, f64)> = [25, 100, 200, 400]
            .into_iter()
            .map(|zoom| {
                note.look(zoomed(zoom));
                let got = f64::from(note.sunk[0].area.size().0);
                let want = 1000.0 * 102.0 / 1024.0 * f64::from(zoom) / 100.0;
                (zoom, got, want)
            })
            .collect();
        assert!(
            sizes
                .iter()
                .all(|(_, got, want)| (got - want).abs() <= 1.0),
            "widths drawn (zoom, got, want): {sizes:?}"
        );
    }

    #[test]
    fn deleting_much_of_a_long_note_and_undoing_it_takes_no_time() {
        let stroke = |n: i32| {
            let at = (n % 1_500, n / 1_500 * 40);
            let stroke = line(black(), at, (at.0 + 9, at.1));
            Tree::leaf(GlyphID(n as u64 + 1), Body::Stroke(stroke))
        };
        let count = 20_000;
        let page = Tree {
            kids: (0..count).map(stroke).collect(),
            ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
        };
        let doc = Doc::from(page, count as u64 + 1).unwrap();
        let mut note = Note::open(doc, None);
        let ids: Vec<GlyphID> = (1..=1_000).map(GlyphID).collect();
        let since = Instant::now();
        note.remove(&ids);
        let took = since.elapsed();
        assert_eq!(note.len(), 19_000);
        assert!(took < Duration::from_secs(1), "{took:?}");
        let since = Instant::now();
        note.undo();
        let took = since.elapsed();
        assert_eq!(note.len(), 20_000);
        assert!(took < Duration::from_secs(1), "{took:?}");
    }
}
