//! # Leaf Module
//!
//! A document as it shows, for a file of it: all there is to see, the lowest
//! first, and the leaves it is cut into. A page of a book is a leaf. A note
//! and a session have no pages, and are cut about where a screen ends, but
//! between their lines: never through a stroke, a line of text, a formula or
//! an interactive bubble, nor right under a heading, unless there is no end
//! to it.

use std::collections::HashMap;
use std::iter;
use std::sync::Arc;

use stepanova_core::backdrop::Again;
use stepanova_core::geom;
use stepanova_core::geom::BP;
use stepanova_core::geom::Scale;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Paint;
use stepanova_core::hash::Hash;
use stepanova_core::path::Path;
use stepanova_core::path::Selector;
use stepanova_core::portal::Form;
use stepanova_core::portal::Portal;
use stepanova_core::profile::Size;
use stepanova_draw::drawing::Drawing;
use stepanova_draw::sheet;
use stepanova_draw::sheet::SCREEN;
use tiny_skia::Rect;
use tiny_skia::Transform;

use crate::bubble::applet::Things;
use crate::bubble::card::INSET;
use crate::column;
use crate::column::Bubble;
use crate::column::Column;
use crate::column::DESIGN;
use crate::column::Inside;
use crate::column::LINE;
use crate::column::STEP;
use crate::flow::Flow;
use crate::flow::HEADED;
use crate::flow::HEADING;
use crate::flow::Mark as Set;
use crate::geom::Area;
use crate::print;
use crate::print::Bounds;
use crate::print::Ink;
use crate::print::Mark;
use crate::print::PIXEL;
use crate::print::Printed;
use crate::print::Space;
use crate::scene::Align;
use crate::scene::Look;
use crate::text::Line;
use crate::text::Run;
use crate::token::CAPTION;
use crate::token::LINE_DEFAULT;
use crate::token::RADIUS_L;
use crate::token::STROKE_DEFAULT;
use crate::token::TEXT_SECONDARY;

/* CONSTANTS */

/// How round the corners of a link's frame are, in pixels of the panel.
const ROUND: i64 = 10;
/// How thick the line under words that lead elsewhere is, in the same.
const UNDER: f32 = 2.0;
/// The blank around a session's boxes, and around what is written past the
/// edges of a note, in points.
const MARGIN: f32 = 18.0;
/// How far past the edge of a book's page ink may go before the page is given
/// more room for it, in points.
const SPILL: f32 = 4.0;
/// The part of its height after which a leaf may end, and how many times as
/// tall it is at most, to end between two lines.
const SOON: f32 = 1.0 / 4.0;
const MOST: f32 = 2.0;
/// How much room between two lines, in points, is as good as any more.
const ROOM: f32 = 24.0;

/* TYPE ALIASES */

/// From where to where something reaches down a document, in points.
type Reach = (f32, f32);

/* API STRUCTURES */

/// What a document shows, and the leaves it is cut into.
#[derive(Clone, Debug, Default)]
pub struct Leaves {
    /// What it shows, the lowest first, and the glyph each mark is of.
    pub marks: Vec<(GlyphID, Printed)>,
    /// The part of the document each leaf is.
    pub leaves: Vec<Bounds>,
    /// The boxes of a session, laid out as they show.
    pub bubbles: Vec<Bubble>,
}

/// What a document shows that it does not hold.
#[derive(Clone, Copy)]
pub struct Known<'a> {
    /// The stored files it names.
    pub file: &'a dyn Fn(Hash) -> Option<Vec<u8>>,
    /// Where its pages are, if it has any: each page's glyph and place.
    pub pages: &'a [(GlyphID, geom::Rect)],
    /// How what its interactive bubbles are of is.
    pub things: &'a Things,
    /// How large its answers' text is.
    pub size: Size,
}

/* STRUCTURES */

/// A piece, or none, in the order a note is painted, and the loose ink laid
/// over it: highlights, then the rest.
#[derive(Debug, Default)]
struct Tier {
    under: Vec<GlyphID>,
    piece: Vec<GlyphID>,
    over: Vec<GlyphID>,
    area: Area,
}

/// A document on the way to leaves: what was found to show so far, and the
/// parts a leaf should not end within.
struct Walk<'a> {
    marks: Vec<(GlyphID, Printed)>,
    known: &'a Known<'a>,
    keeps: Vec<Reach>,
    doc: &'a Doc,
}

/* IMPLEMENTATIONS */

impl Leaves {
    /// What `doc` shows, cut into leaves; nothing for one whose pages nobody
    /// laid out.
    pub fn of(doc: &Doc, known: &Known) -> Option<Self> {
        let walk = Walk {
            marks: Vec::new(),
            keeps: Vec::new(),
            known,
            doc,
        };
        match doc.body(GlyphID::ROOT)? {
            Body::Session(_) => walk.session(),
            Body::Canvas => Some(walk.canvas()),
            Body::Pdf(_) => walk.pages(),
            _ => None,
        }
    }

    /// Where each glyph that shows does.
    pub fn spots(&self) -> HashMap<GlyphID, Bounds> {
        spots(&self.marks)
    }

    /// Where glyph `id` shows, if it does.
    pub fn spot(&self, id: GlyphID) -> Option<Bounds> {
        self.marks
            .iter()
            .filter(|(of, _)| *of == id)
            .map(|(_, printed)| printed.area)
            .reduce(Bounds::join)
    }
}

impl Walk<'_> {
    /// A note's, on its paper.
    fn canvas(mut self) -> Leaves {
        self.written(&[]);
        let ink = extent(&self.marks);
        let mut paper = sheet::Printed::of(self.doc);
        paper.develop(self.known.file);
        let screen = Bounds::sized(SCREEN);
        let past = ink.map(|ink| past(ink, screen));
        let all = paper
            .read()
            .filter(|(_, again)| *again != Again::Everywhere)
            .map(|(drawing, _)| Bounds::sized(drawing.size))
            .chain(past)
            .fold(screen, Bounds::join);
        let page = paged(&paper);
        let tall = page.map_or_else(|| upright(all), |(tall, _)| tall);
        let ends = match page {
            Some((_, true)) => (1..)
                .map(|n| n as f32 * tall)
                .take_while(|end| *end < all.foot)
                .collect(),
            Some((_, false)) if tall < all.foot => iter::once(tall)
                .chain(self.cuts((tall, all.foot), tall))
                .collect(),
            Some(_) => Vec::new(),
            None => self.cuts((all.top, all.foot), tall),
        };
        let leaves = parted(all, &ends, tall);
        let papers = paper
            .read()
            .map(|(drawing, again)| {
                let mark = Mark::Plate(Arc::clone(drawing), again);
                let whole = leaves
                    .iter()
                    .copied()
                    .fold(all, Bounds::join);
                let one = Bounds::sized(drawing.size);
                let area = match again {
                    Again::Below => Bounds {
                        foot: whole.foot,
                        ..one
                    },
                    Again::Everywhere => whole,
                    Again::Never => one,
                };
                (GlyphID::ROOT, print::over(area, mark))
            });
        Leaves {
            marks: papers.chain(self.marks).collect(),
            bubbles: Vec::new(),
            leaves,
        }
    }

    /// A session's: its boxes one under another, and what is written in them.
    fn session(mut self) -> Option<Leaves> {
        let known = column::Known {
            things: self.known.things,
            sheet: &|_| None,
            done: true,
        };
        let column = Column::new(self.doc, (self.known.size, None), known)?;
        column
            .bubbles
            .iter()
            .for_each(|bubble| self.boxed(&column, bubble));
        let frames: Vec<(GlyphID, geom::Point)> = column
            .frames()
            .into_iter()
            .map(|(id, at, _)| (id, at))
            .collect();
        self.written(&frames);
        let root = Space::of(geom::Point::default());
        column
            .bubbles
            .iter()
            .map(|bubble| root.rect(bubble.rect))
            .for_each(|area| self.edged(area));
        let wide = (column.width.0 as f64 / BP as f64) as f32;
        let all = extent(&self.marks)
            .into_iter()
            .fold(Bounds::sized((wide, 0.0)), Bounds::join)
            .grown(MARGIN);
        let tall = upright(all);
        let ends = self.cuts((all.top, all.foot), tall);
        Some(Leaves {
            leaves: parted(all, &ends, tall),
            bubbles: column.bubbles,
            marks: self.marks,
        })
    }

    /// A book's, a leaf for each page, with more room where ink goes past an
    /// edge of it.
    fn pages(mut self) -> Option<Leaves> {
        let root = Space::of(geom::Point::default());
        let places = self.known.pages;
        let pages: Vec<(GlyphID, Bounds)> = places
            .iter()
            .map(|(id, place)| (*id, root.rect(*place)))
            .collect();
        let printed = pages
            .iter()
            .zip(0..)
            .map(|((id, area), n)| (*id, print::over(*area, Mark::Page(n))));
        self.marks.extend(printed);
        let frames: Vec<(GlyphID, geom::Point)> = places
            .iter()
            .map(|(id, place)| (*id, place.min))
            .collect();
        self.written(&frames);
        let ink = spots(&self.marks);
        let leaf = |(id, area): (GlyphID, Bounds)| {
            self.doc
                .kids(id)
                .iter()
                .filter_map(|kid| ink.get(kid))
                .map(|ink| past(ink.grown(-SPILL), area))
                .fold(area, Bounds::join)
        };
        (!pages.is_empty()).then(|| Leaves {
            leaves: pages
                .into_iter()
                .map(leaf)
                .collect(),
            bubbles: Vec::new(),
            marks: self.marks,
        })
    }

    /// Adds all that is written or pasted, as the panel stacks it: straight on
    /// the document, or in one of its `frames`, each a glyph whose space
    /// starts there.
    fn written(&mut self, frames: &[(GlyphID, geom::Point)]) {
        let starts: HashMap<GlyphID, geom::Point> =
            frames.iter().copied().collect();
        let root = Space::of(geom::Point::default());
        let tops: Vec<(GlyphID, Space)> = self
            .doc
            .kids(GlyphID::ROOT)
            .iter()
            .flat_map(|id| match starts.get(id) {
                Some(from) => self
                    .doc
                    .kids(*id)
                    .iter()
                    .map(|kid| (*kid, Space::of(*from)))
                    .collect(),
                None => vec![(*id, root)],
            })
            .collect();
        let marks = shown(self.doc, &tops);
        self.keeps.extend(
            marks
                .iter()
                .map(|(_, printed)| reach(printed.area)),
        );
        self.marks.extend(marks);
    }

    /// Adds the box `bubble` of `column`, with what is printed in it.
    fn boxed(&mut self, column: &Column, bubble: &Bubble) {
        let id = bubble
            .turn
            .unwrap_or(GlyphID::ROOT);
        let root = Space::of(geom::Point::default());
        let area = root.rect(bubble.rect);
        let corner = Transform::from_translate(area.left, area.top);
        let (wide, tall) = area.size();
        let on_panel = corner.pre_scale(PIXEL, PIXEL);
        let ring = Look::ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_L);
        let frame = (0.0, 0.0, wide / PIXEL, tall / PIXEL);
        let ring = print::look(&ring, frame, on_panel);
        let scale = wide / DESIGN as f32;
        let at = corner.pre_scale(scale, scale);
        let within = at.pre_translate(INSET as f32, bubble.above() as f32);
        let mut marks = ring;
        marks.extend(greys(bubble, at));
        bubble
            .flows()
            .into_iter()
            .for_each(|(flow, (x, y))| {
                let at = within.pre_translate(x, y);
                marks.extend(self.text(flow, at));
                self.keeps.extend(lines(flow, at));
            });
        let looks = bubble
            .looks()
            .flat_map(|(look, frame)| print::look(look, *frame, within));
        let from = marks.len();
        marks.extend(looks);
        let kept = marks[from..]
            .iter()
            .map(|printed| reach(printed.area));
        self.keeps.extend(kept);
        if matches!(bubble.inside, Inside::Applet(_)) {
            self.keeps.push(reach(area));
        }
        let ways = column
            .leads(bubble)
            .into_iter()
            .map(|(rect, doc)| {
                let sel = Selector::Whole;
                let chain = Vec::new();
                (root.rect(rect), Path { chain, sel, doc })
            });
        marks.extend(ways.flat_map(|(area, to)| {
            let line = Look::fill(TEXT_SECONDARY, 0.0);
            let under = (area.left, area.foot, area.size().0, UNDER * PIXEL);
            let line = print::look(&line, under, Transform::identity());
            iter::once(print::over(area, Mark::Lead(to))).chain(line)
        }));
        let bands = column
            .bands(bubble)
            .into_iter()
            .flat_map(|(_, band)| print::bands(&band, &root));
        marks.extend(bands);
        self.marks.extend(
            marks
                .into_iter()
                .map(|mark| (id, mark)),
        );
    }

    /// The marks of `flow`, laid out in a space that `at` takes to the
    /// document.
    fn text(&self, flow: &Flow, at: Transform) -> Vec<Printed> {
        let figure = |object| {
            let file = (self.known.file)(object)?;
            Drawing::read(&file).map(Arc::new)
        };
        let nexts = flow.marks.iter().skip(1).map(Some);
        flow.marks
            .iter()
            .zip(nexts.chain([None]))
            .flat_map(|(mark, next)| match mark {
                Set::Text {
                    word,
                    path,
                    at: from,
                    tone,
                    ..
                } => {
                    let off = word
                        .path
                        .as_ref()
                        .map_or((0.0, 0.0), |(_, off)| *off);
                    let at = at.pre_translate(from.0 - off.0, from.1 - off.1);
                    let bounds = path.bounds();
                    let bounds = Rect::from_xywh(
                        off.0,
                        off.1,
                        bounds.width(),
                        bounds.height(),
                    );
                    let ink = Ink::grey(*tone);
                    let mut runs = word.runs.clone();
                    if spaced(mark, next) {
                        runs.extend(blank(&word.runs));
                    }
                    bounds
                        .and_then(|bounds| {
                            print::words(&runs, ink, (bounds, at))
                        })
                        .into_iter()
                        .collect()
                },
                Set::Figure { .. } | Set::Bar { .. } => mark
                    .look(1.0, figure)
                    .map(|(look, frame)| print::look(&look, frame, at))
                    .unwrap_or_default(),
            })
            .collect()
    }

    /// Has no leaf end between an edge of the box at `area` and what is
    /// nearest to it inside, or anywhere in it if it is empty.
    fn edged(&mut self, area: Bounds) {
        let (top, foot) = reach(area);
        let inside: Vec<Reach> = self
            .keeps
            .iter()
            .copied()
            .filter(|(from, to)| *from < foot && *to > top)
            .collect();
        let first = inside
            .iter()
            .map(|(_, to)| *to)
            .fold(foot, f32::min);
        let last = inside
            .iter()
            .map(|(from, _)| *from)
            .fold(top, f32::max);
        self.keeps
            .extend([(top, first), (last, foot)]);
    }

    /// Where the leaves of what reaches from `top` to `foot`, about `tall`
    /// each, end, but for the last.
    fn cuts(&self, (top, foot): Reach, tall: f32) -> Vec<f32> {
        let free = gaps(&self.keeps, (top, foot), tall);
        iter::successors(ended(&free, (top, foot), tall), |end| {
            ended(&free, (*end, foot), tall)
        })
        .collect()
    }
}

/// Where each glyph is that any of `marks` is of.
fn spots(marks: &[(GlyphID, Printed)]) -> HashMap<GlyphID, Bounds> {
    marks
        .iter()
        .map(|(id, printed)| (*id, printed.area))
        .fold(HashMap::new(), |mut spots, (id, area)| {
            spots
                .entry(id)
                .and_modify(|all: &mut Bounds| *all = all.join(area))
                .or_insert(area);
            spots
        })
}

/// What is written or pasted in `doc` where `tops` are, each a glyph and the
/// space it is in, as the panel stacks it, the lowest first, and the glyph
/// each mark is of.
pub fn shown(doc: &Doc, tops: &[(GlyphID, Space)]) -> Vec<(GlyphID, Printed)> {
    let mut drawn: HashMap<GlyphID, Vec<Printed>> = tops
        .iter()
        .flat_map(|(id, space)| glyph(doc, *id, *space, None))
        .collect();
    let areas: HashMap<GlyphID, Area> = drawn
        .iter()
        .filter_map(|(id, marks)| {
            let all = marks
                .iter()
                .map(|printed| printed.area);
            Some((*id, pixels(all.reduce(Bounds::join)?)))
        })
        .collect();
    let ids: Vec<GlyphID> = tops
        .iter()
        .map(|(id, _)| *id)
        .collect();
    stacked(doc, &ids, &|id| areas.get(&id).copied())
        .into_iter()
        .filter_map(|id| Some((id, drawn.remove(&id)?)))
        .flat_map(|(id, marks)| {
            marks
                .into_iter()
                .map(move |mark| (id, mark))
        })
        .collect()
}

/// The marks of glyph `id` of `doc`, its parent's space being `space`, and of
/// what it holds, by glyph: a picture shows only inside `mask`, the shape its
/// portal was cut to, in that space.
fn glyph(
    doc: &Doc,
    id: GlyphID,
    space: Space,
    mask: Option<&geom::Shape>,
) -> Vec<(GlyphID, Vec<Printed>)> {
    let Some((body, place)) = doc.body(id).zip(doc.place(id)) else {
        return Vec::new();
    };
    let own = space.within(place);
    match body {
        Body::Highlight(highlight) => {
            vec![(id, print::bands(highlight, &space))]
        },
        Body::Stroke(stroke) => vec![(id, print::stroke(stroke, &space))],
        Body::Raster(raster) => {
            let back = -place.apply(geom::Point::default());
            let cut = mask.map(|mask| mask.moved(back));
            let whole = geom::Rect {
                max: geom::Point::new(raster.width, raster.height),
                min: geom::Point::default(),
            };
            let picture = Printed {
                mark: Mark::Raster(*raster, cut),
                area: own.rect(whole),
                at: own.points(),
            };
            vec![(id, vec![picture])]
        },
        Body::Portal(portal) => held(doc, id)
            .into_iter()
            .flat_map(|kid| glyph(doc, kid, own, portal.mask.first()))
            .chain([(
                id,
                [framed(portal, &own), quoted(doc, id, own)].concat(),
            )])
            .collect(),
        _ => Vec::new(),
    }
}

/// What portal `id` of `doc` holds, in layer order: its snap's glyphs, then
/// its annotations.
pub fn held(doc: &Doc, id: GlyphID) -> Vec<GlyphID> {
    doc.kids(id)
        .iter()
        .flat_map(|kid| match doc.body(*kid) {
            Some(Body::Snap) => doc.kids(*kid).to_vec(),
            _ => vec![*kid],
        })
        .collect()
}

/// Glyphs `ids` of `doc` and what they hold, in the order they are painted,
/// each covering `area` of the panel. What is pasted is whole: its images,
/// highlights and ink cover what was laid before it, and what is laid on it
/// covers them. A highlight lies under loose ink, whichever was laid first,
/// but over the pieces it was laid on.
pub fn stacked(
    doc: &Doc,
    ids: &[GlyphID],
    area: &dyn Fn(GlyphID) -> Option<Area>,
) -> Vec<GlyphID> {
    let cover = |piece: Vec<GlyphID>| Tier {
        area: piece
            .iter()
            .filter_map(|id| area(*id))
            .fold(Area::default(), Area::join),
        piece,
        ..Tier::default()
    };
    let ground = vec![Tier::default()];
    let tiers = ids
        .iter()
        .fold(ground, |mut tiers, id| {
            let paint = match doc.body(*id) {
                Some(Body::Highlight(highlight)) => Some(highlight.paint),
                Some(Body::Stroke(stroke)) => Some(stroke.paint),
                Some(Body::Portal(_)) => {
                    let mut piece = stacked(doc, &held(doc, *id), area);
                    piece.push(*id);
                    tiers.push(cover(piece));
                    None
                },
                Some(Body::Raster(_)) => {
                    tiers.push(cover(vec![*id]));
                    None
                },
                _ => None,
            };
            let last = tiers.len() - 1;
            match paint.map(Paint::under) {
                Some(true) => {
                    let laid = area(*id).unwrap_or_default();
                    let on = tiers
                        .iter()
                        .rposition(|tier| tier.area.meets(laid));
                    tiers[on.unwrap_or(0)]
                        .under
                        .push(*id);
                },
                Some(false) => tiers[last].over.push(*id),
                None => {},
            }
            tiers
        });
    tiers
        .into_iter()
        .flat_map(|tier| [tier.piece, tier.under, tier.over])
        .flatten()
        .collect()
}

/// What `portal` itself shows, its own space being `own`: the frame of a
/// link, unless it is a quotation, and the way to what it is of.
fn framed(portal: &Portal, own: &Space) -> Vec<Printed> {
    let Some(rect) = portal
        .frame()
        .filter(|_| portal.linked)
    else {
        return Vec::new();
    };
    let to = Mark::Lead(portal.origin.path.clone());
    let way = print::over(own.rect(rect), to);
    let round = Scale::PANEL.sp(ROUND);
    let line = match portal.form {
        Form::Region => print::frame(rect, round, own),
        Form::Passage => None,
    };
    iter::once(way)
        .chain(line)
        .collect()
}

/// The words that the picture portal `id` of `doc` holds is of, if it is of
/// some, `own` being its own space.
fn quoted(doc: &Doc, id: GlyphID, own: Space) -> Vec<Printed> {
    let Some(Body::Portal(portal)) = doc.body(id) else {
        return Vec::new();
    };
    let area = portal
        .frame()
        .map(|rect| own.rect(rect));
    held(doc, id)
        .into_iter()
        .filter_map(|kid| match doc.body(kid) {
            Some(Body::Highlight(of)) => Some(&of.span),
            _ => None,
        })
        .filter(|span| span.quads.is_empty())
        .zip(area)
        .flat_map(|(span, area)| print::said(&span.quote.exact, area))
        .collect()
}

/// The marks of the grey lines of `bubble`, whose layout `at` takes to the
/// document.
fn greys(bubble: &Bubble, at: Transform) -> Vec<Printed> {
    let (lines, below) = bubble.lines();
    let wide = DESIGN - 2 * INSET;
    lines
        .iter()
        .zip(0..)
        .flat_map(|(line, n)| {
            let y = below + n * STEP;
            let frame = (INSET as f32, y as f32, wide as f32, LINE as f32);
            let look = Look::label(line, CAPTION, TEXT_SECONDARY, Align::Start);
            print::look(&look, frame, at)
        })
        .collect()
}

/// The parts of `flow`, which `at` takes to the document, that a leaf should
/// not end within: its lines, a heading with the line under it, and its
/// figures.
fn lines(flow: &Flow, at: Transform) -> impl Iterator<Item = Reach> {
    flow.marks
        .iter()
        .filter_map(move |mark| {
            let (from, to) = match mark {
                Set::Figure { area, .. } => (area.top(), area.bottom()),
                Set::Text { word, line, .. } => {
                    let run = word.runs.first();
                    let on = run
                        .filter(|run| run.weight == HEADING)
                        .map_or(0.0, |run| run.size * (HEADED.1 + 0.5));
                    (line.0, line.1 + on)
                },
                Set::Bar { .. } => return None,
            };
            Some((at.ty + from * at.sy, at.ty + to * at.sy))
        })
}

/// Whether a space parts `mark` from `next`, a word on the same line.
fn spaced(mark: &Set, next: Option<&Set>) -> bool {
    let word = |mark: &Set| match mark {
        Set::Text { chars, line, .. } => Some(((*chars)?, *line)),
        Set::Figure { .. } | Set::Bar { .. } => None,
    };
    word(mark)
        .zip(next.and_then(word))
        .is_some_and(|(((_, to), line), ((from, _), on))| {
            from > to && line == on
        })
}

/// A space after `runs`, for whoever reads what is set and not how.
fn blank(runs: &[Run]) -> Option<Run> {
    let last = runs.last()?;
    Line::set(last.face, " ", last.size, last.weight)
        .runs
        .pop()
}

/// How tall the pages of a note on `paper` are, if it is made of pages: a
/// drawing about a screen tall is one, there again below itself or not.
fn paged(paper: &sheet::Printed) -> Option<(f32, bool)> {
    let tall = SCREEN.1 / 2.0..=SCREEN.1 * MOST;
    paper
        .read()
        .filter(|(drawing, _)| tall.contains(&drawing.size.1))
        .find_map(|(drawing, again)| match again {
            Again::Below => Some((drawing.size.1, true)),
            Again::Never => Some((drawing.size.1, false)),
            Again::Everywhere => None,
        })
}

/// Where a leaf that starts at `top` ends, if what is left down to `foot` is
/// more than `tall`: in one of the gaps `free` on it, the wider and the
/// further down the better, or else in the first after. If there is none, all
/// that is left stays on it, or it ends once it is that tall if that is too
/// much.
fn ended(free: &[Reach], (top, foot): Reach, tall: f32) -> Option<f32> {
    let (soon, late, most) = (top + SOON * tall, top + tall, top + MOST * tall);
    if foot <= late {
        return None;
    }
    let free = free
        .iter()
        .filter(|(_, to)| *to < foot);
    let worth = |(end, room): &(f32, f32)| room * (end - top).powi(2);
    free.clone()
        .filter(|(from, _)| *from < late)
        .map(|(from, to)| (from.max(soon), to.min(late + ROOM / 2.0)))
        .filter(|(from, to)| from < to)
        .map(|(from, to)| {
            let room = (to - from).min(ROOM);
            ((to - room / 2.0).min(late), room)
        })
        .max_by(|a, b| worth(a).total_cmp(&worth(b)))
        .map(|(end, _)| end)
        .or_else(|| {
            free.filter(|(from, _)| (late..most).contains(from))
                .map(|(from, to)| from + (to - from).min(ROOM) / 2.0)
                .next()
        })
        .or_else(|| (foot > most).then_some(late))
}

/// What `keeps` leave free from `top` to `foot`, from the top: all that are
/// not taller than a leaf, `tall`, as nothing keeps those whole.
fn gaps(keeps: &[Reach], (top, foot): Reach, tall: f32) -> Vec<Reach> {
    let mut kept: Vec<Reach> = keeps
        .iter()
        .copied()
        .filter(|(from, to)| to - from <= tall)
        .collect();
    kept.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut free = Vec::new();
    let last = kept
        .into_iter()
        .fold(top, |reached: f32, (from, to)| {
            if from > reached {
                free.push((reached, from));
            }
            reached.max(to)
        });
    if foot > last {
        free.push((last, foot));
    }
    free
}

/// `all` cut at `ends`, the last part at least `tall`.
fn parted(all: Bounds, ends: &[f32], tall: f32) -> Vec<Bounds> {
    let last = ends
        .last()
        .copied()
        .unwrap_or(all.top);
    let foot = all.foot.max(last + tall);
    iter::once(all.top)
        .chain(ends.iter().copied())
        .zip(ends.iter().copied().chain([foot]))
        .map(|(top, foot)| Bounds { top, foot, ..all })
        .collect()
}

/// `screen`, with more where `ink` goes past an edge of it.
fn past(ink: Bounds, screen: Bounds) -> Bounds {
    let room = ink.grown(MARGIN);
    let under =
        |ink: f32, edge: f32, room: f32| if ink < edge { room } else { edge };
    let over =
        |ink: f32, edge: f32, room: f32| if ink > edge { room } else { edge };
    Bounds {
        right: over(ink.right, screen.right, room.right),
        foot: over(ink.foot, screen.foot, room.foot),
        left: under(ink.left, screen.left, room.left),
        top: under(ink.top, screen.top, room.top),
    }
}

/// How tall a leaf as wide as `all` is that has the sides of a screen.
fn upright(all: Bounds) -> f32 {
    all.size().0 * SCREEN.1 / SCREEN.0
}

/// The area of all of `marks`.
fn extent(marks: &[(GlyphID, Printed)]) -> Option<Bounds> {
    marks
        .iter()
        .map(|(_, printed)| printed.area)
        .reduce(Bounds::join)
}

fn reach(area: Bounds) -> Reach {
    (area.top, area.foot)
}

/// The pixels of the panel that `area` meets at its full size.
fn pixels(area: Bounds) -> Area {
    let on = |v: f32| (v / PIXEL).floor() as i32;
    Area::new(
        on(area.left),
        on(area.top),
        on(area.right),
        on(area.foot),
    )
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::backdrop::Backdrop;
    use stepanova_core::edit::Edit;
    use stepanova_core::geom::Point;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Spot;
    use stepanova_core::glyph::Stroke;
    use stepanova_core::glyph::Tree;
    use stepanova_core::richtext::Block;
    use stepanova_core::richtext::Inline;
    use stepanova_core::session;
    use stepanova_core::session::Answer;
    use stepanova_core::session::Cut;
    use stepanova_core::session::Reply;
    use stepanova_core::session::Stage;
    use stepanova_core::session::Turn;

    const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" \
                       viewBox=\"0 0 509 679\"><path \
                       d=\"M0 600h509v2H0z\"/></svg>";

    fn point((x, y): (i64, i64)) -> Point {
        Point::new(Sp(x * BP), Sp(y * BP))
    }

    /// Writes a line from `from` to `to`, in points, on glyph `on` of `doc`.
    fn write(doc: &mut Doc, on: GlyphID, from: (i64, i64), to: (i64, i64)) {
        let spots = [from, to].map(|at| Spot {
            at: point(at),
            pressure: 0,
        });
        let brush = Brush {
            version: 1,
            min: Sp(BP),
            max: Sp(BP),
        };
        let paint = Paint { color: 0, tone: 0 };
        let stroke = Stroke::new(brush, paint, &spots).unwrap();
        let tree = Tree::leaf(GlyphID(doc.next()), Body::Stroke(stroke));
        let end = doc.kids(on).len() as u32;
        doc.apply(&Edit::insert(on, end, tree))
            .unwrap();
    }

    /// A note with a line written across it `y` points down, for each of
    /// `lines`.
    fn note(lines: impl IntoIterator<Item = i64>) -> Doc {
        let mut doc = Doc::new(Body::Canvas);
        lines.into_iter().for_each(|y| {
            write(&mut doc, GlyphID::ROOT, (40, y), (400, y));
        });
        doc
    }

    /// `doc` as leaves, its pages being `pages`.
    fn leaves(doc: &Doc, pages: &[(GlyphID, geom::Rect)]) -> Leaves {
        let known = Known {
            file: &|_| Some(SVG.into()),
            things: &Things::default(),
            size: Size::Medium,
            pages,
        };
        Leaves::of(doc, &known).unwrap()
    }

    /// Where the leaves of `doc` end, to the nearest point.
    fn ends(doc: &Doc) -> Vec<i32> {
        leaves(doc, &[])
            .leaves
            .iter()
            .map(|leaf| leaf.foot.round() as i32)
            .collect()
    }

    /// Whether a leaf ends within a line of what is printed.
    fn severed(of: &Leaves) -> bool {
        let last = of.leaves.len() - 1;
        of.leaves[..last]
            .iter()
            .any(|leaf| {
                of.marks
                    .iter()
                    .any(|(_, printed)| {
                        matches!(printed.mark, Mark::Words(..) | Mark::Line(..))
                            && printed.area.size().1 < 40.0
                            && printed.area.top < leaf.foot
                            && printed.area.foot > leaf.foot
                    })
            })
    }

    #[test]
    fn a_note_is_cut_between_its_lines_and_where_most_room_is() {
        assert_eq!(ends(&note([])), [679], "a blank page");
        assert_eq!(ends(&note([100, 660])), [679], "one page");
        let close = note((1..60).map(|n| n * 20));
        let of = leaves(&close, &[]);
        assert_eq!((of.leaves.len(), severed(&of)), (2, false));
        let parts = note(
            (1..25)
                .chain(30..50)
                .map(|n| n * 20),
        );
        assert_eq!(
            ends(&parts)[0],
            587,
            "above what comes after a gap"
        );
        let blank = note([300, 1_500]);
        assert_eq!(
            ends(&blank)[0],
            679,
            "all of a page, if it is blank"
        );
        let mut tall = note([10]);
        write(&mut tall, GlyphID::ROOT, (300, 20), (300, 900));
        assert_eq!(ends(&tall), [919], "one stroke stays whole");
        write(&mut tall, GlyphID::ROOT, (200, 890), (200, 2_100));
        assert_eq!(
            ends(&tall),
            [679, 1_358, 2_119],
            "but not for ever"
        );
    }

    #[test]
    fn a_note_is_as_wide_as_what_is_written_and_a_page_as_its_paper() {
        let mut wide = note([10]);
        write(&mut wide, GlyphID::ROOT, (-100, 50), (300, 50));
        let leaf = leaves(&wide, &[]).leaves[0];
        assert!(
            leaf.left < -100.0 && leaf.right == SCREEN.0,
            "{leaf:?}"
        );
        let (across, down) = leaf.size();
        let shape = SCREEN.1 / SCREEN.0;
        assert!(
            (down / across - shape).abs() < 0.01,
            "still upright"
        );
        let ruled = |again| {
            let mut doc = note([1_000]);
            let backdrop = Backdrop {
                drawing: Hash::of(SVG.as_bytes()),
                source: Hash::of(b"source"),
                again,
            };
            let body = Body::Backdrop(backdrop);
            let tree = Tree::leaf(GlyphID(doc.next()), body);
            doc.apply(&Edit::insert(GlyphID::ROOT, 0, tree))
                .unwrap();
            ends(&doc)
        };
        assert_eq!(
            ruled(Again::Below),
            [679, 1_358],
            "sheet by sheet"
        );
        assert_eq!(
            ruled(Again::Never)[0],
            679,
            "its sheet, then the rest"
        );
    }

    #[test]
    fn what_is_written_on_a_page_of_a_book_is_on_its_leaf() {
        let mut doc = Doc::new(Body::pdf(Hash::of(b"book")));
        let page = GlyphID::page(1);
        let tree = Tree {
            kids: note([20]).tree().kids,
            ..Tree::leaf(page, Body::Page)
        };
        doc.apply(&Edit::insert(GlyphID::ROOT, 0, tree))
            .unwrap();
        let place = |top| geom::Rect {
            min: point((0, top)),
            max: point((500, top + 400)),
        };
        let pages = [0, 1_000].map(place);
        let pages = [(GlyphID::page(0), pages[0]), (page, pages[1])];
        let of = leaves(&doc, &pages);
        let written: Vec<&Printed> = of
            .marks
            .iter()
            .map(|(_, printed)| printed)
            .filter(|printed| matches!(printed.mark, Mark::Line(..)))
            .collect();
        assert_eq!(of.leaves.len(), 2);
        assert_eq!(written.len(), 1);
        assert!(
            !written[0]
                .area
                .meets(&of.leaves[0])
        );
        assert!(
            written[0]
                .area
                .meets(&of.leaves[1])
        );
        assert!((written[0].area.top - 1_019.0).abs() < 0.5);
        assert_eq!(of.leaves[1].size(), (500.0, 400.0), "as it was");
        write(&mut doc, page, (490, 390), (540, 390));
        write(&mut doc, page, (490, 100), (503, 100));
        let of = leaves(&doc, &pages);
        assert_eq!(of.leaves[0].size(), (500.0, 400.0));
        let (across, down) = of.leaves[1].size();
        assert!(
            (across - 555.0).abs() < 1.0 && down == 400.0,
            "wider"
        );
    }

    #[test]
    fn a_session_is_cut_between_its_lines_and_never_under_a_heading() {
        let mut doc = session::new(point((509, 0)).x);
        write(&mut doc, GlyphID(1), (40, 80), (300, 80));
        let cut = Cut {
            params: session::Params::default(),
            line: Vec::new(),
        };
        let ticket = Hash::of(b"ticket");
        [
            Stage::Cut(cut.clone()),
            Stage::Pending {
                version: Hash::of(b"version"),
                ticket,
                cut,
            },
        ]
        .into_iter()
        .for_each(|stage| {
            let body = Body::Turn(Box::new(Turn::Ask(stage)));
            let id = GlyphID(1);
            doc.apply(&Edit::Set { id, body })
                .unwrap();
        });
        let text = |words: &str| vec![Inline::Text(words.into())];
        let part = |n: usize| {
            let long = "Rivers end where the lakes begin. ".repeat(n % 7 + 1);
            let heading = Block::Heading {
                text: text("On rivers"),
                level: 2,
            };
            [heading, Block::Para(text(long.trim_end()))]
        };
        let reply = Reply {
            blocks: (0..40).flat_map(part).collect(),
            source: String::new(),
        };
        let answer = Answer {
            context: Hash::of(b"context"),
            label: "balanced".into(),
            applets: Vec::new(),
            reply,
        };
        let edit = session::answer(&doc, &ticket, answer).unwrap();
        doc.apply(&edit).unwrap();
        let of = leaves(&doc, &[]);
        assert!(
            of.leaves.len() > 3 && !severed(&of),
            "{:?}",
            of.leaves
        );
        let headed = |leaf: &Bounds| {
            let words = of
                .marks
                .iter()
                .filter(|(_, printed)| printed.area.foot <= leaf.foot)
                .filter_map(|(_, printed)| match &printed.mark {
                    Mark::Words(runs, _) => Some((printed.area.foot, runs)),
                    _ => None,
                })
                .max_by(|a, b| a.0.total_cmp(&b.0));
            words.is_some_and(|(_, runs)| runs[0].weight == HEADING)
        };
        assert!(!of.leaves.iter().any(headed));
        let said: String = of
            .marks
            .iter()
            .filter_map(|(_, printed)| match &printed.mark {
                Mark::Words(runs, _) => Some(runs),
                _ => None,
            })
            .flatten()
            .map(|run| &*run.text)
            .collect();
        assert!(said.contains("the lakes begin. Rivers"), "{said}");
    }
}
