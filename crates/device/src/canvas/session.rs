//! # Session Module
//!
//! An AI session on the desk, as in the session design: its turns in a
//! column of boxes on the ground. A question's box is outlined; while it
//! takes writing it reaches well below the writing, growing a screen at a
//! time, and once sent it closes just under its cut, or under its writing
//! if any is lower. An answer's box, and
//! the sheet a sent question waits on, have no outline; the sheet shows
//! the grey line naming the model tier and effort asked, over a progress
//! mark. An answer is set on its sheet as rich text, in the reply
//! typography, its grey line under it; its formulas are drawn from their
//! stored figures once they are read. A question's cut is drawn where it
//! was drawn, as a black line. Everything scales with the view. Each turn
//! is a
//! frame whose writing is in its own space. Sizes follow the session's
//! width, so a session looks the same whatever width it was made at.

use std::collections::HashMap;
use std::str;
use std::sync::Arc;

use stepanova_core::edit::Edit;
use stepanova_core::geom;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Scale;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Highlight;
use stepanova_core::glyph::Stroke;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::path::Quote;
use stepanova_core::path::Span;
use stepanova_core::session;
use stepanova_core::session::PLAIN;
use stepanova_core::session::Params;
use stepanova_core::session::Reply;
use stepanova_core::session::Session;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_core::wire::JobState;
use tiny_skia::Path;

use crate::canvas::layout::Layout;
use crate::ports::Ports;
use crate::store::backup::Asked;
use crate::ui::flow::Flow;
use crate::ui::flow::Mark;
use crate::ui::flow::flow;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
use crate::ui::icon;
use crate::ui::ink::Shape;
use crate::ui::paint::Strip;
use crate::ui::pixels::BLACK;
use crate::ui::pixels::Op;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::CAPTION;
use crate::ui::token::GROUND;
use crate::ui::token::ICON_DEFAULT;
use crate::ui::token::ICON_MUTED;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::Type;
use crate::ui::viewport::Viewport;

/* CONSTANTS */

/// Where the first turn's corner sits on the screen at fit width.
const CORNER: (i32, i32) = (110, 60);
/// The width of a turn, in pixels at fit width, at which the sizes below
/// are given; a new session's turns are as wide at 100 % zoom.
const DESIGN: i64 = 1340;
/// The least height of a question's box while it takes writing.
const OPEN: i64 = 2120;
/// The screen's width not covered by turns at fit width.
const BESIDE: i32 = 280;
/// The room kept under the lowest writing in a question's box while it
/// takes writing, and how much the box grows by at a time.
const ROOM: i64 = 1080;
/// The height of the sheet an answer waits on.
const WAITING: i64 = 160;
/// The gap before a question's box.
const BEFORE: i64 = 40;
/// The room under a sent question's cut.
const BELOW: i64 = 55;
/// The gap before an answer's box, or the sheet waiting for it.
const AFTER: i64 = 16;
/// The radius, in pixels, of a cut's line.
const CUT: i32 = 1;
/// How far a sheet's grey line and progress mark are set in.
const INSET: i64 = 60;
/// The progress mark's dots, darkest first; the last is no token's grey.
const DOTS: [u8; 3] = [ICON_DEFAULT, ICON_MUTED, 199];
/// The size of an answer's text, in pixels to the em.
const TEXT: f32 = 30.0;
/// The room above an answer's text.
const ABOVE: i64 = 48;
/// The gap between an answer's text and its grey line.
const SPACE: i64 = 24;
/// The height of a grey line.
const LINE: i64 = 27;
/// The room under an answer's grey line.
const FOOT: i64 = 68;
/// Where a waiting sheet's grey line sits below its top.
const LABEL: i64 = 40;
/// How many characters a highlight quotes on either side of its text.
const CONTEXT: usize = 32;

/* TYPE ALIASES */

/// A figure's outline, from its view box's corner, and the view box's
/// width.
type Drawing = (Arc<Path>, f32);

/* API STRUCTURES */

/// A session's turns, arranged, with their answers' text laid out, the
/// heights of their answered questions, which never change, and the
/// figures read so far.
#[derive(Clone, Debug)]
pub(crate) struct Turns {
    figures: HashMap<Hash, Option<Drawing>>,
    answered: HashMap<GlyphID, i64>,
    flows: HashMap<GlyphID, Arc<Flow>>,
    bubbles: Vec<Bubble>,
    layout: Arc<Layout>,
    width: Sp,
}

/* STRUCTURES */

/// A box on the ground, in document space: outlined if it is a
/// question's, with its cut, if any, and its grey line, over a progress
/// mark if it waits, or under the text of the answer it holds, with the
/// highlights on that text.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Bubble {
    marks: Vec<Highlight>,
    answer: Option<GlyphID>,
    line: Option<String>,
    cut: Vec<geom::Point>,
    waits: bool,
    rect: Rect,
    ring: bool,
}

/* IMPLEMENTATIONS */

impl PartialEq for Turns {
    /// Whether the turns are arranged alike: what they have read and laid
    /// out follows from the document.
    fn eq(&self, other: &Self) -> bool {
        self.bubbles == other.bubbles
            && self.layout == other.layout
            && self.width == other.width
    }
}

impl Turns {
    /// The turns of `doc`, arranged, if it is a session, reusing what
    /// `before`, the turns as arranged before, laid out and read.
    pub(crate) fn new(doc: &Doc, before: Option<&Turns>) -> Option<Self> {
        let Some(Body::Session(Session { width })) = doc.body(GlyphID::ROOT)
        else {
            return None;
        };
        let width = *width;
        let px = |n: i64| n * width.0 / DESIGN;
        let flows: HashMap<GlyphID, Arc<Flow>> = doc
            .kids(GlyphID::ROOT)
            .iter()
            .filter_map(|id| {
                let kept = before.and_then(|before| before.flows.get(id));
                let flow = match kept {
                    Some(flow) => Arc::clone(flow),
                    None => Arc::new(set(answer(doc, *id)?)),
                };
                Some((*id, flow))
            })
            .collect();
        let answered: HashMap<GlyphID, i64> = doc
            .kids(GlyphID::ROOT)
            .iter()
            .filter_map(|id| {
                let Some(Turn::Ask(Stage::Answered { cut, .. })) =
                    doc.turn(*id)
                else {
                    return None;
                };
                let kept = before.and_then(|before| before.answered.get(id));
                let height = match kept {
                    Some(height) => *height,
                    None => lowest(doc, *id, &cut.line) + px(BELOW),
                };
                Some((*id, height))
            })
            .collect();
        let placed: Vec<(Option<GlyphID>, Bubble)> = doc
            .kids(GlyphID::ROOT)
            .iter()
            .flat_map(|id| boxes(doc, *id, (width, &flows, &answered), &px))
            .scan(None, |end: &mut Option<i64>, (frame, bubble)| {
                let gap = px(if bubble.ring { BEFORE } else { AFTER });
                let top = end.map_or(0, |end| end + gap);
                let bubble = bubble.down(top);
                *end = Some(bubble.rect.max.y.0);
                Some((frame, bubble))
            })
            .collect();
        let frames = placed
            .iter()
            .filter_map(|(frame, bubble)| {
                let (min, max) = (bubble.rect.min, bubble.rect.max);
                Some(((*frame)?, min, (width, Sp(max.y.0 - min.y.0))))
            })
            .collect();
        Some(Self {
            bubbles: placed
                .into_iter()
                .map(|(_, bubble)| bubble)
                .collect(),
            figures: before
                .map(|before| before.figures.clone())
                .unwrap_or_default(),
            layout: Arc::new(Layout::new(frames)),
            answered,
            flows,
            width,
        })
    }

    /// Reads the figures of the answers' formulas not read yet.
    pub(crate) fn develop(&mut self, ports: &Ports) {
        let missing: Vec<Hash> = self
            .flows
            .values()
            .flat_map(|flow| &flow.marks)
            .filter_map(|mark| match mark {
                Mark::Figure { object, .. } => Some(*object),
                Mark::Text { .. } | Mark::Bar { .. } => None,
            })
            .filter(|object| !self.figures.contains_key(object))
            .collect();
        missing.iter().for_each(|object| {
            let read = ports.media(*object);
            let drawing = read.and_then(|map| drawing(map.as_ref()));
            self.figures
                .insert(*object, drawing);
        });
    }

    /// Where the turns' frames sit, shared with the note.
    pub(crate) fn shared(&self) -> Arc<Layout> {
        Arc::clone(&self.layout)
    }

    /// The view that fits the turns to a `width` pixel screen, the first
    /// at the top.
    pub(crate) fn fit(&self, width: i32) -> Viewport {
        let corner = Point::new(CORNER.0, CORNER.1);
        Viewport::fit(self.width, width - BESIDE, corner)
    }

    /// Where `view` shows these turns and `other` differently.
    pub(crate) fn change(&self, other: &Turns, view: &Viewport) -> Area {
        let apart = |a: &Turns, b: &Turns| {
            a.bubbles
                .iter()
                .filter(|bubble| !b.bubbles.contains(bubble))
                .map(|bubble| bubble.shown(view))
                .collect::<Vec<Area>>()
        };
        apart(self, other)
            .into_iter()
            .chain(apart(other, self))
            .fold(Area::default(), Area::join)
    }

    /// Paints the ground, and the boxes on it with their cuts, over the
    /// strip as `view` shows them: only the boxes the strip meets.
    pub(crate) fn paint(&self, view: &Viewport, strip: &mut Strip) {
        let mut scene = Scene::new();
        scene.push((), strip.area, Look::fill(GROUND, 0.0));
        let seen = self.seen(view, strip.area);
        seen.iter().for_each(|bubble| {
            let area = area(view, bubble.rect);
            scene.push((), area, Look::fill(PAPER, RADIUS_L));
            if bubble.ring {
                let ring = Look::ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_L);
                scene.push((), area, ring);
            }
        });
        seen.iter()
            .for_each(|bubble| self.mark(bubble, view, &mut scene));
        seen.iter()
            .for_each(|bubble| self.text(bubble, view, &mut scene));
        strip.draw(&scene);
        let px = &mut strip.pixels();
        seen.iter()
            .flat_map(|bubble| self.bands(bubble))
            .for_each(|band| Shape::bands(&band, view).paint(px));
        seen.iter()
            .flat_map(|bubble| bubble.cut.windows(2))
            .for_each(|pair| {
                let (a, b) = (view.px(pair[0]), view.px(pair[1]));
                px.segment((a, CUT), (b, CUT), Op::Set(BLACK), &[]);
            });
    }
}

impl Turns {
    /// The boxes `view` shows meeting `area`, with their cuts.
    fn seen(&self, view: &Viewport, area: Area) -> Vec<&Bubble> {
        self.bubbles
            .iter()
            .filter(|bubble| bubble.shown(view).meets(area))
            .collect()
    }

    /// Adds the grey line of `bubble`, and its progress mark if it waits,
    /// as `view` shows them, as in the design: set in from its corner.
    fn mark(&self, bubble: &Bubble, view: &Viewport, scene: &mut Scene<()>) {
        let scale = |n: i64| view.length(Sp(n * self.width.0 / DESIGN));
        let (x, y) = {
            let corner = view.px(bubble.rect.min);
            (corner.x + scale(INSET), corner.y)
        };
        let below = match bubble
            .answer
            .and_then(|id| self.flows.get(&id))
        {
            Some(flow) => ABOVE + flow.height.ceil() as i64 + SPACE,
            None => LABEL,
        };
        if let Some(line) = &bubble.line {
            let kind =
                Type::new(CAPTION.size * scale(1000) as f32 / 1000.0, 400.0);
            let w = view.length(Sp(bubble.rect.max.x.0 - bubble.rect.min.x.0));
            let area = Area::sized(
                x,
                y + scale(below),
                w - 2 * scale(INSET),
                scale(LINE),
            );
            let look = Look::label(line, kind, TEXT_SECONDARY, Align::Start);
            scene.push((), area, look);
        }
        DOTS.iter()
            .zip(0..)
            .filter(|_| bubble.waits)
            .for_each(|(color, n)| {
                let (r, gap) = (scale(6), scale(35));
                let at = (x + scale(4) + n * gap, y + scale(104));
                let area = Area::sized(at.0, at.1, 2 * r, 2 * r);
                scene.push((), area, Look::Disc { color: *color });
            });
    }
}

impl Turns {
    /// The highlights a highlighter `stroke` makes across the answers'
    /// text: on each answer it crosses, the run of its plain text from the
    /// first word under the stroke to the last, quoted from `doc`.
    pub(crate) fn highlight(
        &self,
        stroke: &Stroke,
        doc: &Doc,
    ) -> Vec<(GlyphID, Highlight)> {
        let spots: Vec<geom::Point> = stroke
            .spots()
            .map(|spot| spot.at)
            .collect();
        self.bubbles
            .iter()
            .filter_map(|bubble| {
                let id = bubble.answer?;
                let flow = self.flows.get(&id)?;
                let hit = |rect: &Rect| {
                    spots
                        .iter()
                        .any(|at| rect.holds(*at))
                };
                let hits: Vec<(u32, u32)> = self
                    .words(bubble, flow)
                    .filter(|(rect, _)| hit(rect))
                    .map(|(_, chars)| chars)
                    .collect();
                let from = hits
                    .iter()
                    .map(|chars| chars.0)
                    .min()?;
                let to = hits
                    .iter()
                    .map(|chars| chars.1)
                    .max()?;
                let plain: Vec<char> = answer(doc, id)?
                    .plain()
                    .chars()
                    .collect();
                let span = span(&plain, (from, to));
                let paint = stroke.paint;
                Some((id, Highlight { span, paint }))
            })
            .collect()
    }

    /// The highlights on the answer `bubble` holds, as bands along its
    /// lines, each line's box in document space.
    fn bands(&self, bubble: &Bubble) -> Vec<Highlight> {
        let Some(flow) = bubble
            .answer
            .and_then(|id| self.flows.get(&id))
        else {
            return Vec::new();
        };
        bubble
            .marks
            .iter()
            .map(|mark| {
                let (from, to) = (mark.span.from, mark.span.to);
                let mut lines: Vec<Rect> = Vec::new();
                self.words(bubble, flow)
                    .filter(|(_, chars)| chars.0 < to && chars.1 > from)
                    .for_each(|(rect, _)| match lines.last_mut() {
                        Some(line) if line.min.y == rect.min.y => {
                            *line = line.join(rect);
                        },
                        _ => lines.push(rect),
                    });
                let quads = lines
                    .into_iter()
                    .map(|line| (0, line))
                    .collect();
                Highlight {
                    span: Span {
                        quads,
                        ..mark.span.clone()
                    },
                    paint: mark.paint,
                }
            })
            .collect()
    }

    /// The words of `flow`, set on the answer `bubble` holds: each one's
    /// box in document space, as tall as its line, and its characters in
    /// the answer's plain text.
    fn words<'a>(
        &self,
        bubble: &Bubble,
        flow: &'a Flow,
    ) -> impl Iterator<Item = (Rect, (u32, u32))> + 'a {
        let k = self.width.0 as f64 / DESIGN as f64;
        let origin = bubble.rect.min;
        let sp = move |base: Sp, px: f32, inset: i64| {
            Sp(base.0 + ((inset as f64 + f64::from(px)) * k) as i64)
        };
        flow.marks
            .iter()
            .filter_map(move |mark| {
                let Mark::Text {
                    chars,
                    path,
                    line,
                    at,
                    ..
                } = mark
                else {
                    return None;
                };
                let wide = path.bounds().width();
                let rect = Rect {
                    min: geom::Point::new(
                        sp(origin.x, at.0, INSET),
                        sp(origin.y, line.0, ABOVE),
                    ),
                    max: geom::Point::new(
                        sp(origin.x, at.0 + wide, INSET),
                        sp(origin.y, line.1, ABOVE),
                    ),
                };
                Some((rect, (*chars)?))
            })
    }

    /// Adds the text of the answer `bubble` holds, if any, as `view` shows
    /// it: set in from the sheet's corner, scaled with the view.
    fn text(&self, bubble: &Bubble, view: &Viewport, scene: &mut Scene<()>) {
        let Some(flow) = bubble
            .answer
            .and_then(|id| self.flows.get(&id))
        else {
            return;
        };
        let length = |n: i64| view.length(Sp(n * self.width.0 / DESIGN));
        let scale = length(10_000) as f32 / 10_000.0;
        let corner = view.px(bubble.rect.min);
        let origin = (
            (corner.x + length(INSET)) as f32,
            (corner.y + length(ABOVE)) as f32,
        );
        let area = |at: (f32, f32), size: (f32, f32)| {
            let x = origin.0 + at.0 * scale;
            let y = origin.1 + at.1 * scale;
            let (w, h) = (size.0 * scale, size.1 * scale);
            Area::sized(
                x as i32,
                y as i32,
                w.ceil() as i32 + 1,
                h.ceil() as i32 + 1,
            )
        };
        flow.marks
            .iter()
            .for_each(|mark| match mark {
                Mark::Text { path, at, tone, .. } => {
                    let bounds = path.bounds();
                    let size = (bounds.width(), bounds.height());
                    let path = Arc::clone(path);
                    let look = Look::Path {
                        path,
                        scale,
                        color: *tone,
                    };
                    scene.push((), area(*at, size), look);
                },
                Mark::Figure { area: rect, object } => {
                    let Some(Some((path, wide))) = self.figures.get(object)
                    else {
                        return;
                    };
                    let scale = scale * rect.width() / wide.max(1.0);
                    let path = Arc::clone(path);
                    let look = Look::Path {
                        path,
                        scale,
                        color: 0,
                    };
                    let size = (rect.width(), rect.height());
                    scene.push((), area((rect.x(), rect.y()), size), look);
                },
                Mark::Bar { area: rect, tone } => {
                    let size = (rect.width(), rect.height());
                    let look = Look::fill(*tone, 0.0);
                    scene.push((), area((rect.x(), rect.y()), size), look);
                },
            });
    }
}

impl Bubble {
    /// The bubble moved `by` down.
    fn down(self, by: i64) -> Self {
        let at = |p: geom::Point| geom::Point::new(p.x, Sp(p.y.0 + by));
        Bubble {
            cut: self
                .cut
                .into_iter()
                .map(at)
                .collect(),
            rect: Rect {
                min: at(self.rect.min),
                max: at(self.rect.max),
            },
            ..self
        }
    }

    /// Where `view` shows the bubble and its cut on the screen.
    fn shown(&self, view: &Viewport) -> Area {
        self.cut
            .iter()
            .map(|point| {
                let at = view.px(*point);
                Area::around(at.x, at.y, CUT)
            })
            .fold(area(view, self.rect), Area::join)
    }
}

/// The question the last turn of session `doc` asks above its fresh
/// cutoff, with `params`, sent from version `head` of document `id` by
/// journal record `seq`: the question, and the edit marking its turn
/// waiting for it.
pub(crate) fn sent(
    doc: &Doc,
    (id, head): (DocID, &Hash),
    (seq, params): (u64, Params),
) -> Option<(Asked, Edit)> {
    let turn = *doc.kids(GlyphID::ROOT).last()?;
    let ticket = session::ticket(id, head, turn, seq);
    let edit = session::pend(doc, turn, (ticket, params))?;
    Some((
        Asked {
            ticket,
            turn,
            doc: id,
        },
        edit,
    ))
}

/// The model parameters the last turn of session `doc` was cut or sent
/// with, if it is cut or sent and not yet answered.
pub(crate) fn asking(doc: &Doc) -> Option<Params> {
    let turn = *doc.kids(GlyphID::ROOT).last()?;
    match doc.turn(turn)? {
        Turn::Ask(Stage::Cut(cut) | Stage::Pending { cut, .. }) => {
            Some(cut.params)
        },
        Turn::Ask(Stage::Open | Stage::Answered { .. }) => None,
        Turn::Reply { .. } => None,
    }
}

/// The question the last turn of session `doc` waits on, taken back: its
/// ticket, and the edit returning the turn to its cutoff.
pub(crate) fn withdrawn(doc: &Doc) -> Option<(Hash, Edit)> {
    let turn = *doc.kids(GlyphID::ROOT).last()?;
    let Some(Turn::Ask(Stage::Pending { ticket, .. })) = doc.turn(turn) else {
        return None;
    };
    Some((*ticket, session::cancel(doc, turn)?))
}

/// What ends the question turn `turn` of `doc` asked under `ticket`, as
/// `state` says its job ended: its answer placed under it; or, if it failed
/// or was taken back, the turn returned to its fresh cutoff, unless it
/// waits on another ticket by then.
pub(crate) fn settle(
    doc: &Doc,
    turn: GlyphID,
    ticket: &Hash,
    state: JobState,
) -> Option<Edit> {
    let waits = matches!(
        doc.turn(turn),
        Some(Turn::Ask(Stage::Pending { ticket: t, .. })) if t == ticket
    );
    match state {
        JobState::Done(answer) => session::answer(doc, ticket, answer),
        JobState::Failed(_) | JobState::Cancelled if waits => {
            session::cancel(doc, turn)
        },
        JobState::Failed(_) | JobState::Cancelled | JobState::Running => None,
    }
}

/// A new session: one turn, open to writing.
pub(crate) fn blank() -> Doc {
    let width = Scale::PANEL.sp(DESIGN);
    let mut doc = Doc::new(Body::Session(Session { width }));
    let turn = Body::Turn(Box::new(Turn::open()));
    let first = Edit::Insert {
        tree: Tree::leaf(GlyphID(1), turn),
        parent: GlyphID::ROOT,
        at: 0,
    };
    doc.apply(&first)
        .expect("a new session takes its first turn");
    doc
}

/// The boxes turn `id` of `doc` shows as, `width` wide and at the top,
/// each with the frame it is, if any, sized by `px`.
fn boxes(
    doc: &Doc,
    id: GlyphID,
    (width, flows, answered): (
        Sp,
        &HashMap<GlyphID, Arc<Flow>>,
        &HashMap<GlyphID, i64>,
    ),
    px: &impl Fn(i64) -> i64,
) -> Vec<(Option<GlyphID>, Bubble)> {
    let open = |line: &[geom::Point]| {
        let need = lowest(doc, id, line) + px(ROOM);
        let step = px(ROOM).max(1);
        let steps = ((need - px(OPEN)).max(0) + step - 1) / step;
        px(OPEN) + steps * px(ROOM)
    };
    let sent = |line: &[geom::Point]| lowest(doc, id, line) + px(BELOW);
    let bubble = |height: i64, cut: &[geom::Point], ring: bool| Bubble {
        rect: Rect {
            max: geom::Point::new(width, Sp(height)),
            min: geom::Point::default(),
        },
        cut: cut.to_vec(),
        marks: Vec::new(),
        answer: None,
        waits: false,
        line: None,
        ring,
    };
    match doc.turn(id) {
        Some(Turn::Ask(Stage::Pending { cut, .. })) => {
            let waiting = Bubble {
                line: Some(cut.params.label()),
                waits: true,
                ..bubble(px(WAITING), &[], false)
            };
            vec![
                (Some(id), bubble(sent(&cut.line), &cut.line, true)),
                (None, waiting),
            ]
        },
        Some(Turn::Ask(Stage::Answered { cut, .. })) => {
            let height = answered
                .get(&id)
                .copied()
                .unwrap_or_else(|| sent(&cut.line));
            vec![(Some(id), bubble(height, &cut.line, true))]
        },
        Some(Turn::Ask(Stage::Cut(cut))) => {
            vec![(Some(id), bubble(open(&cut.line), &cut.line, true))]
        },
        Some(Turn::Ask(Stage::Open)) => {
            vec![(Some(id), bubble(open(&[]), &[], true))]
        },
        Some(Turn::Reply { label }) => {
            let text = flows
                .get(&id)
                .map_or(0, |flow| flow.height.ceil() as i64);
            let height = px(ABOVE + text + SPACE + LINE + FOOT);
            let marks = doc
                .kids(id)
                .iter()
                .filter_map(|kid| match doc.body(*kid) {
                    Some(Body::Highlight(mark)) => Some(mark.clone()),
                    _ => None,
                })
                .collect();
            let reply = Bubble {
                line: Some(label.clone()),
                answer: Some(id),
                marks,
                ..bubble(height, &[], false)
            };
            vec![(Some(id), reply)]
        },
        None => Vec::new(),
    }
}

/// The answer reply turn `id` of `doc` holds, if it is one.
fn answer(doc: &Doc, id: GlyphID) -> Option<&Reply> {
    doc.turn(id)
        .filter(|turn| matches!(turn, Turn::Reply { .. }))?;
    doc.kids(id)
        .iter()
        .find_map(|kid| match doc.body(*kid) {
            Some(Body::Reply(reply)) => Some(&**reply),
            _ => None,
        })
}

/// `reply` laid out as the session design sets an answer, in pixels at
/// fit width.
fn set(reply: &Reply) -> Flow {
    flow(&reply.blocks, (DESIGN - 2 * INSET) as f32, TEXT)
}

/// The span of characters `from` up to `to` of `plain`, an answer's plain
/// text, quoted with a little of the text around it, lines run together.
fn span(plain: &[char], (from, to): (u32, u32)) -> Span {
    let quote = |a: usize, b: usize| -> String {
        plain[a.min(plain.len())..b.min(plain.len())]
            .iter()
            .map(|c| if *c == '\n' { ' ' } else { *c })
            .collect()
    };
    let (a, b) = (from as usize, to as usize);
    let quote = Quote {
        before: quote(a.saturating_sub(CONTEXT), a),
        after: quote(b, b + CONTEXT),
        exact: quote(a, b),
    };
    Span {
        quads: Vec::new(),
        extractor: PLAIN,
        quote,
        from,
        to,
    }
}

/// The outline and view box width of a figure's SVG, as the server writes
/// one: a single path in a plain view box.
fn drawing(bytes: &[u8]) -> Option<Drawing> {
    let svg = str::from_utf8(bytes).ok()?;
    let attribute = |name: &str| {
        let key = format!("{name}=\"");
        let start = svg.find(&key)? + key.len();
        let end = start + svg[start..].find('"')?;
        Some(&svg[start..end])
    };
    let wide = attribute("viewBox")?
        .split(' ')
        .nth(2)?
        .parse()
        .ok()?;
    Some((Arc::new(icon::path(attribute("d")?)?), wide))
}

/// The lowest point of `line` and of the writing in turn `id` of `doc`, in
/// the turn's space; the top if there is neither.
fn lowest(doc: &Doc, id: GlyphID, line: &[geom::Point]) -> i64 {
    doc.kids(id)
        .iter()
        .flat_map(|kid| session::points(doc, *kid))
        .chain(line.iter().copied())
        .map(|point| point.y.0)
        .max()
        .unwrap_or(0)
}

/// Where `view` shows `rect`, in document space, on the screen.
fn area(view: &Viewport, rect: Rect) -> Area {
    let corner = view.px(rect.min);
    let w = view.length(Sp(rect.max.x.0 - rect.min.x.0));
    let h = view.length(Sp(rect.max.y.0 - rect.min.y.0));
    Area::sized(corner.x, corner.y, w, h)
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Spot;

    use stepanova_core::richtext::Block;
    use stepanova_core::richtext::Inline;
    use stepanova_core::session::Answer;

    use stepanova_core::session::Cut;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Tier;

    use crate::canvas::note::Note;
    use crate::ui::ink::Color;
    use crate::ui::ink::Ink;
    use crate::ui::ink::Mark;
    use crate::ui::ink::Width;

    /// `n` pixels at 100 % zoom, in sp.
    fn px(n: i64) -> Sp {
        Scale::PANEL.sp(n)
    }

    /// A blank session with its first turn moved through `stages`.
    fn staged(stages: Vec<Stage>) -> Doc {
        let mut doc = blank();
        stages
            .into_iter()
            .for_each(|stage| {
                let body = Body::Turn(Box::new(Turn::Ask(stage)));
                doc.apply(&Edit::Set {
                    id: GlyphID(1),
                    body,
                })
                .unwrap();
            });
        doc
    }

    /// Where `turns`' boxes sit on a Paper Pro's screen at fit width: the
    /// top and foot of each, and whether it is outlined.
    fn shown(turns: &Turns) -> Vec<(i32, i32, bool)> {
        let view = turns.fit(1620);
        turns
            .bubbles
            .iter()
            .map(|b| {
                (
                    view.px(b.rect.min).y,
                    view.px(b.rect.max).y,
                    b.ring,
                )
            })
            .collect()
    }

    /// A cut level at `y` pixels across a turn.
    fn cut(y: i64) -> Cut {
        Cut {
            line: vec![
                geom::Point::new(Sp(0), px(y)),
                geom::Point::new(px(DESIGN), px(y)),
            ],
            params: Params {
                effort: Effort::Medium,
                tier: Tier::Balanced,
            },
        }
    }

    /// A stroke across a turn's space at `y` pixels.
    fn stroke(y: i32) -> stepanova_core::glyph::Stroke {
        let mark = Mark::ink(Width::Medium, Color::Black);
        let mut ink = Ink::new(mark, Viewport::default());
        ink.push(Point::new(100, y), 100);
        ink.push(Point::new(300, y + 10), 100);
        ink.glyph().unwrap()
    }

    #[test]
    fn a_new_session_is_one_open_turn_reaching_past_the_screen() {
        let turns = Turns::new(&blank(), None).unwrap();
        assert_eq!(
            shown(&turns),
            [(60, 2180, true)],
            "as in the design"
        );
        let corner = geom::Point::default();
        assert_eq!(turns.layout.offset(GlyphID(1)), Some(corner));
        let view = turns.fit(1620);
        assert_eq!(view.px(corner), Point::new(110, 60));
        let right = view
            .px(turns.bubbles[0].rect.max)
            .x;
        assert_eq!(right, 1450, "as in the design");
    }

    #[test]
    fn a_turn_grows_a_screen_at_a_time_as_writing_nears_its_foot() {
        let mut doc = blank();
        let low = Tree::leaf(GlyphID(2), Body::Stroke(stroke(1100)));
        doc.apply(&Edit::Insert {
            parent: GlyphID(1),
            tree: low,
            at: 0,
        })
        .unwrap();
        let turns = Turns::new(&doc, None).unwrap();
        assert_eq!(
            shown(&turns),
            [(60, 60 + OPEN as i32 + ROOM as i32, true)]
        );
    }

    #[test]
    fn a_sent_turn_closes_under_its_cut_over_the_sheet_awaiting_its_answer() {
        let ticket = Hash::of(b"ticket");
        let pending = staged(vec![
            Stage::Cut(cut(556)),
            Stage::Pending {
                cut: cut(556),
                ticket,
            },
        ]);
        let turns = Turns::new(&pending, None).unwrap();
        assert_eq!(
            shown(&turns),
            [(60, 671, true), (687, 847, false)],
            "as in the design"
        );
        assert_eq!(
            turns.layout.len(),
            1,
            "the sheet holds no writing"
        );
        let mut note = Note::open(pending, Some(turns.shared()));
        assert_eq!(
            note.add(stroke(200)),
            None,
            "a sent turn takes none"
        );
    }

    #[test]
    fn an_answer_is_set_on_a_sheet_as_tall_as_its_text() {
        let ticket = Hash::of(b"ticket");
        let pending = staged(vec![
            Stage::Cut(cut(556)),
            Stage::Pending {
                cut: cut(556),
                ticket,
            },
        ]);
        let words = "Cover the set with countably many intervals and add up \
                     their lengths, again and again and again and again.";
        let blocks = vec![Block::Para(vec![Inline::Text(words.into())])];
        let answer = Answer {
            reply: Reply {
                source: words.into(),
                blocks,
            },
            label: "balanced · medium".into(),
            context: Hash::of(b"context"),
        };
        let mut doc = pending;
        let edit = session::answer(&doc, &ticket, answer).unwrap();
        doc.apply(&edit).unwrap();
        let turns = Turns::new(&doc, None).unwrap();
        let sheet = &turns.bubbles[1];
        assert!(sheet.answer.is_some() && !sheet.ring);
        let tall = turns
            .flows
            .values()
            .next()
            .unwrap()
            .height;
        assert!(
            tall > 2.0 * 45.0 - 1.0,
            "two lines at least: {tall}"
        );
        let height = sheet.rect.max.y.0 - sheet.rect.min.y.0;
        let margins = ABOVE + SPACE + LINE + FOOT + tall.ceil() as i64;
        assert_eq!(height, margins * px(DESIGN).0 / DESIGN);
        let again = Turns::new(&doc, Some(&turns)).unwrap();
        let (a, b) = (&turns.flows, &again.flows);
        let id = sheet.answer.unwrap();
        assert!(Arc::ptr_eq(&a[&id], &b[&id]), "laid out once");
    }

    #[test]
    fn a_highlighter_across_an_answer_marks_its_words() {
        let ticket = Hash::of(b"ticket");
        let mut doc = staged(vec![
            Stage::Cut(cut(556)),
            Stage::Pending {
                cut: cut(556),
                ticket,
            },
        ]);
        let words = "Cover the set with intervals.";
        let blocks = vec![Block::Para(vec![Inline::Text(words.into())])];
        let answer = Answer {
            reply: Reply {
                source: words.into(),
                blocks,
            },
            label: "balanced · medium".into(),
            context: Hash::of(b"context"),
        };
        doc.apply(&session::answer(&doc, &ticket, answer).unwrap())
            .unwrap();
        let turns = Turns::new(&doc, None).unwrap();
        let sheet = &turns.bubbles[1];
        let id = sheet.answer.unwrap();
        let flow = &turns.flows[&id];
        let (first, _) = turns
            .words(sheet, flow)
            .next()
            .unwrap();
        let middle = Sp((first.min.y.0 + first.max.y.0) / 2);
        let across = [first.min.x, first.max.x].map(|x| Spot {
            at: geom::Point::new(x, middle),
            pressure: 30_000,
        });
        let brush = Brush {
            version: 1,
            min: Sp(1 << 16),
            max: Sp(2 << 16),
        };
        let paint = Paint { tone: 1, color: 0 };
        let stroke = Stroke::new(brush, paint, &across).unwrap();
        let marks = turns.highlight(&stroke, &doc);
        let [(parent, mark)] = &marks[..] else {
            panic!("one highlight: {marks:?}");
        };
        assert_eq!(
            (*parent, mark.span.quote.exact.as_str()),
            (id, "Cover")
        );
        let at = doc.kids(id).len() as u32;
        let tree =
            Tree::leaf(GlyphID(doc.next()), Body::Highlight(mark.clone()));
        doc.apply(&Edit::Insert {
            parent: id,
            tree,
            at,
        })
        .expect("a reply takes it");
        let marked = Turns::new(&doc, None).unwrap();
        let bands = marked.bands(&marked.bubbles[1]);
        assert_eq!(bands[0].span.quads.len(), 1, "one line's band");
        let view = marked.fit(1620);
        let (sheet, open) = (&marked.bubbles[1], &marked.bubbles[2]);
        let foot = view.px(open.rect.max).y;
        let below = Area::sized(0, foot + 200, 1620, 100);
        assert!(
            marked
                .seen(&view, below)
                .is_empty(),
            "nothing below"
        );
        let middle =
            (view.px(sheet.rect.min).y + view.px(sheet.rect.max).y) / 2;
        let across = Area::sized(0, middle, 1620, 4);
        let seen = marked.seen(&view, across);
        assert!(
            seen.len() == 1 && seen[0].answer == Some(id),
            "only the answer's sheet"
        );
    }

    #[test]
    fn a_figure_is_read_from_the_svg_the_server_writes() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 \
                   1200 500\"><path d=\"M0 0L1200 0L1200 500Z\"/></svg>";
        let (path, wide) = drawing(svg.as_bytes()).unwrap();
        assert_eq!(wide, 1200.0);
        assert_eq!(path.bounds().height(), 500.0);
        assert!(drawing(b"<svg/>").is_none());
    }

    #[test]
    fn an_open_turn_takes_writing_in_its_own_space() {
        let doc = blank();
        let turns = Turns::new(&doc, None).unwrap();
        let mut note = Note::open(doc, Some(turns.shared()));
        assert!(note.add(stroke(200)).is_some());
        assert_eq!(note.doc().kids(GlyphID(1)).len(), 1);
        assert_eq!(note.edits(), 1);
    }
}
