//! # Session Module
//!
//! An AI session on the desk, as in the session design: its turns in a
//! column of boxes on the ground, all outlined alike, as wide as the screen
//! where it opens. While a question's box takes writing it reaches well
//! below the writing, growing a screen at a time, and once sent it closes
//! just under its writing. The sheet a sent question waits on shows the
//! grey line naming the model tier and effort asked, and how long ago, over
//! a progress mark and the step the agent is on. An answer is set on its
//! sheet as rich text, in the reply typography, its grey line under it; its
//! formulas and drawings are painted once they are read. What
//! makes a stroke a cutoff, rather than writing, is decided here too; none
//! is ever drawn. Everything scales with the view. Each turn is a frame
//! whose writing is in its own space. Sizes follow the session's width, so
//! a session looks the same whatever width it was made at. The boxes of
//! closed turns, a question answered and its answer, never change but for
//! the answer's highlights, so they are arranged once and kept while their
//! turns stay closed. The interactive bubbles an answer leaves are boxes of
//! their own under it, of its turn, laid out anew only when what they are of
//! changed.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::iter;
use std::slice;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use stepanova_core::applet::Applet;
use stepanova_core::geom;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Scale;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Highlight;
use stepanova_core::glyph::Stroke;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::path::Quote;
use stepanova_core::path::Span;
use stepanova_core::profile::Size;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Inline;
use stepanova_core::session;
use stepanova_core::session::PLAIN;
use stepanova_core::session::Reply;
use stepanova_core::session::Session;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_draw::drawing::Drawing;
use tiny_skia::Pixmap;

use crate::canvas::applet;
use crate::canvas::applet::Choice;
use crate::canvas::applet::Item;
use crate::canvas::applet::Things;
use crate::canvas::focus::Focus;
use crate::canvas::layout::Layout;
use crate::canvas::preview::screen;
use crate::ports::Ports;
use crate::ui::flow::Flow;
use crate::ui::flow::Lead;
use crate::ui::flow::Mark;
use crate::ui::flow::flow;
use crate::ui::geom::Area;
use crate::ui::geom::PANEL;
use crate::ui::geom::Point;
use crate::ui::ink::Shape;
use crate::ui::paint::Class;
use crate::ui::paint::Strip;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Plate;
use crate::ui::scene::Scene;
use crate::ui::token::CAPTION;
use crate::ui::token::GROUND;
use crate::ui::token::ICON_DEFAULT;
use crate::ui::token::ICON_MUTED;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_DISABLED;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::Type;
use crate::ui::viewport::Viewport;
use crate::ui::widget::wrap;

/* CONSTANTS */

/// The width of a turn, in pixels, at which the sizes below are given.
const DESIGN: i64 = 1340;
/// The least height of a question's box while it takes writing.
const OPEN: i64 = 2120;
/// The room kept under the lowest writing in a question's box while it
/// takes writing, and how much the box grows by at a time.
const ROOM: i64 = 1080;
/// The same while the sheet under the box says why the question failed:
/// less, so that it stays about where the sheet awaiting the answer was.
const LITTLE: i64 = 120;
/// The height of the sheet an answer waits on.
const WAITING: i64 = DONE + 12 + INSET;
/// The gap before a question's box.
const BEFORE: i64 = 40;
/// The room under a sent question's writing.
const BELOW: i64 = 55;
/// The gap before an answer's box, or the sheet waiting for it.
const AFTER: i64 = 16;
/// The margin all round an answer's text, and what the sheet waiting for it
/// says.
const INSET: i64 = 90;
/// The progress mark's dots, darkest first: at each beat every dot takes the
/// shade of the one before it, so the darkest goes round.
const DOTS: [u8; 3] = [ICON_DEFAULT, ICON_MUTED, TEXT_DISABLED];
const BEAT: Duration = Duration::from_secs(1);
/// Where they sit below the top of a waiting sheet, and how far in from
/// their left the step the question is on begins.
const DONE: i64 = LABEL + 64;
const BESIDE: i64 = 110;
/// How many seconds what is said of a waiting question stays the same.
const TICK: u64 = 10;
/// The room above an answer's first line: the margin, less what the line has
/// above its letters.
const ABOVE: i64 = INSET - 8;
/// The gap between an answer's text and its grey line.
const SPACE: i64 = 24;
/// How thick the line under words that lead to a document is, in pixels.
const UNDER: i32 = 2;
/// The height of a grey line.
const LINE: i64 = 27;
/// The room under an answer's grey line: the margin, less what the line has
/// under its letters.
const FOOT: i64 = INSET - 6;
/// Where a waiting sheet's grey line sits below its top.
const LABEL: i64 = INSET - 6;
/// How far apart the lines saying why a question failed are.
const STEP: i64 = 36;
/// The room beside them, for the button that sends it again.
const BUTTON: i64 = 260;
/// How many of them there are at most.
const LINES: usize = 5;
/// The zooms an answer's image is taken at, if it may, and at the least.
const CLOSE: u32 = 200;
const FAR: u32 = 25;
/// How many pixels an answer's image may have.
const MOST: i64 = 12_000_000;
/// How many characters a highlight quotes on either side of its text.
const CONTEXT: usize = 32;

/* TYPE ALIASES */

/// A box on the ground, and the frame it is, if any.
type Framed = (Option<GlyphID>, Bubble);

/// What the device has heard of a session's questions that the session
/// does not say, by turn.
pub(crate) type Heard = BTreeMap<GlyphID, Told>;

/// What a session is arranged with that it does not hold: what is heard of
/// its questions, and how what its interactive bubbles are of is.
pub(crate) type Known<'a> = (&'a Heard, &'a Things);

/* API STRUCTURES */

/// A session's turns, arranged: their boxes, those of the turns that never
/// change again kept for the next arrangement, the figures read so far,
/// where the person is among them, and how often the progress mark moved,
/// with when it last did.
#[derive(Clone, Debug)]
pub(crate) struct Turns {
    figures: HashMap<Hash, Option<Arc<Drawing>>>,
    frozen: HashMap<GlyphID, Bubble>,
    bubbles: Vec<Bubble>,
    layout: Arc<Layout>,
    beat: (usize, Instant),
    things: Things,
    focus: Focus,
    size: Size,
    width: Sp,
}

/* ENUMERATIONS */

/// What the device has heard of a question that its session does not say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Told {
    /// It failed, saying why: told while its turn is as it was when it
    /// failed, whatever is written in it since.
    Failed { why: String, turn: Turn },
    /// The server works on it: told while its turn waits under its ticket.
    Doing(Progress),
    /// The version it was sent from is not yet on the server: told while
    /// its turn waits under this ticket.
    Unbacked(Hash),
}

/// What a box on the ground is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Inside {
    /// An answer's sheet: its text laid out, its grey line, and the
    /// highlights on its text; `id` is its reply turn.
    Answer {
        marks: Vec<(GlyphID, Highlight)>,
        label: String,
        id: GlyphID,
        flow: Laid,
    },
    /// A question's box.
    Question,
    /// An interactive bubble an answer left.
    Applet(Posed),
    /// The sheet a sent question waits on: the grey line naming the tier
    /// and effort asked, and how long ago, over a progress mark and the
    /// step it is on.
    Waiting { label: String, step: String },
    /// The sheet under a question that failed, holding only the grey lines
    /// saying why.
    Failed { why: Vec<String> },
}

/* STRUCTURES */

/// A box on the ground, in document space, and what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Bubble {
    inside: Inside,
    rect: Rect,
}

/// How far the server is with a question. What shows of it changes only
/// every [`TICK`] seconds, so that the paper rests in between: `next` is the
/// step it said last, `step` and `secs` what shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Progress {
    since: Instant,
    ticket: Hash,
    next: String,
    step: String,
    secs: u64,
}

/// An answer's text as laid out once: the same as long as its reply is,
/// and equal only to itself.
#[derive(Clone, Debug)]
struct Laid(Arc<Flow>);

/// An interactive bubble, glyph `id`, laid out for how things are: the same
/// as long as it, those and the size of its text are, and equal only to
/// itself.
#[derive(Clone, Debug)]
struct Posed {
    laid: Arc<applet::Laid>,
    applet: Applet,
    things: Things,
    id: GlyphID,
}

/* IMPLEMENTATIONS */

impl PartialEq for Laid {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Laid {}

impl PartialEq for Posed {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.laid, &other.laid)
    }
}

impl Eq for Posed {}

impl PartialEq for Turns {
    /// Whether the turns are arranged alike: what they have read and laid
    /// out follows from the document.
    fn eq(&self, other: &Self) -> bool {
        self.bubbles == other.bubbles
            && self.layout == other.layout
            && self.size == other.size
            && self.width == other.width
    }
}

impl Turns {
    /// The turns of `doc`, arranged, if it is a session, its answers' text
    /// of `size`, reusing what `before`, the turns as arranged before, laid
    /// out and read.
    pub(crate) fn new(
        doc: &Doc,
        (size, before): (Size, Option<&Turns>),
        (heard, things): Known,
    ) -> Option<Self> {
        let Some(Body::Session(Session { width })) = doc.body(GlyphID::ROOT)
        else {
            return None;
        };
        let width = *width;
        let px = |n: i64| n * width.0 / DESIGN;
        let boxed: Vec<(GlyphID, Vec<Framed>)> = doc
            .kids(GlyphID::ROOT)
            .iter()
            .map(|id| {
                let closed = doc
                    .turn(*id)
                    .is_some_and(Turn::closed);
                let kept = before
                    .filter(|before| closed && before.size == size)
                    .and_then(|before| before.frozen.get(id));
                let told = heard
                    .get(id)
                    .filter(|told| told.holds(doc, *id));
                let mut boxes = match kept {
                    Some(bubble) => vec![(Some(*id), bubble.remarked(doc))],
                    None => boxes(doc, (*id, told), (width, size), &px),
                };
                let left = applets(doc, *id).map(|(glyph, applet)| {
                    let of = (glyph, applet, things);
                    let bubble = pose(of, (size, before), width, &px);
                    (Some(*id), bubble)
                });
                boxes.extend(left);
                (*id, boxes)
            })
            .collect();
        let frozen = boxed
            .iter()
            .filter(|(id, _)| {
                doc.turn(*id)
                    .is_some_and(Turn::closed)
            })
            .filter_map(|(id, boxes)| Some((*id, boxes.first()?.1.clone())))
            .collect();
        let placed: Vec<Framed> = boxed
            .into_iter()
            .flat_map(|(_, boxes)| boxes)
            .scan(None, |end: &mut Option<i64>, (frame, bubble)| {
                let gap = match bubble.inside {
                    Inside::Waiting { .. }
                    | Inside::Answer { .. }
                    | Inside::Failed { .. }
                    | Inside::Applet(_) => px(AFTER),
                    Inside::Question => px(BEFORE),
                };
                let top = end.map_or(0, |end| end + gap);
                let bubble = bubble.down(top);
                *end = Some(bubble.rect.max.y.0);
                Some((frame, bubble))
            })
            .collect();
        let frames = placed
            .iter()
            .filter_map(|(frame, bubble)| Some(((*frame)?, bubble.rect)))
            .fold(
                Vec::new(),
                |mut all: Vec<(GlyphID, Rect)>, (id, rect)| {
                    match all
                        .last_mut()
                        .filter(|last| last.0 == id)
                    {
                        Some((_, turn)) => *turn = turn.join(rect),
                        None => all.push((id, rect)),
                    }
                    all
                },
            )
            .into_iter()
            .map(|(id, Rect { min, max })| (id, min, (width, max.y - min.y)))
            .collect();
        Some(Self {
            bubbles: placed
                .into_iter()
                .map(|(_, bubble)| bubble)
                .collect(),
            figures: before
                .map(|before| before.figures.clone())
                .unwrap_or_default(),
            beat: before.map_or((0, Instant::now()), |before| before.beat),
            focus: before
                .map(|before| before.focus)
                .unwrap_or_default(),
            layout: Arc::new(Layout::new(frames)),
            things: things.clone(),
            frozen,
            width,
            size,
        })
    }

    /// How large its answers' text is.
    pub(crate) fn size(&self) -> Size {
        self.size
    }

    /// The turns of `doc`, another version of the same session, arranged
    /// with nothing heard of its questions.
    pub(crate) fn again(&self, doc: &Doc) -> Option<Self> {
        let known = (&Heard::new(), &self.things);
        Turns::new(doc, (self.size, Some(self)), known)
    }

    /// Reads the answers' figures not read yet.
    pub(crate) fn develop(&mut self, ports: &Ports) {
        let missing: Vec<Hash> = self
            .bubbles
            .iter()
            .flat_map(Bubble::flows)
            .flat_map(|(flow, _)| &flow.marks)
            .filter_map(|mark| match mark {
                Mark::Figure { object, .. } => Some(*object),
                Mark::Text { .. } | Mark::Bar { .. } => None,
            })
            .filter(|object| !self.figures.contains_key(object))
            .collect();
        missing.iter().for_each(|object| {
            let read = ports.media(*object);
            let drawing = read.and_then(|map| Drawing::read(map.as_ref()));
            self.figures
                .insert(*object, drawing.map(Arc::new));
        });
    }

    /// Where the turns' frames sit, shared with the note.
    pub(crate) fn shared(&self) -> Arc<Layout> {
        Arc::clone(&self.layout)
    }

    /// Where the person is among them, and where their frames sit.
    pub(crate) fn focus(&self) -> (&Focus, &Layout) {
        (&self.focus, &self.layout)
    }

    /// The same, to change where they are.
    pub(crate) fn focus_mut(&mut self) -> (&mut Focus, &Layout) {
        (&mut self.focus, &self.layout)
    }

    /// The view of the first turn on a screen `wide` across: as wide as
    /// that, from the top.
    pub(crate) fn fit(&mut self, wide: i32) -> Viewport {
        let (focus, layout) = self.focus_mut();
        focus.fit(layout, wide)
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

    /// The view of `other`, the same turns arranged anew, that shows the
    /// turn in focus where `view` shows it now.
    pub(crate) fn kept(&self, other: &Turns, view: &Viewport) -> Viewport {
        let last = self.focus.last(&self.layout, view);
        let page = last.page.unwrap_or_default();
        Viewport::from(last, other.layout.corner(page as usize))
    }

    /// Paints the ground, and the boxes on it, over the strip as `view`
    /// shows them: only the boxes the strip meets.
    pub(crate) fn paint(&self, view: &Viewport, strip: &mut Strip) {
        let mut scene = Scene::new();
        scene.push((), strip.area, Look::fill(GROUND, 0.0));
        let seen = self.seen(view, strip.area);
        seen.iter().for_each(|bubble| {
            let area = area(view, bubble.rect);
            scene.push((), area, Look::fill(PAPER, RADIUS_L));
            let ring = Look::ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_L);
            scene.push((), area, ring);
        });
        seen.iter()
            .for_each(|bubble| self.mark(bubble, view, &mut scene));
        seen.iter()
            .for_each(|bubble| self.text(bubble, view, &mut scene));
        strip.draw(&scene);
        let px = &mut strip.pixels();
        seen.iter()
            .flat_map(|bubble| self.bands(bubble))
            .for_each(|(_, band)| Shape::bands(&band, view).paint(px));
    }
}

impl Turns {
    /// Where `view` shows the sheets under questions that failed.
    pub(crate) fn failed(&self, view: &Viewport) -> Vec<Area> {
        self.bubbles
            .iter()
            .filter(|bubble| matches!(bubble.inside, Inside::Failed { .. }))
            .map(|bubble| area(view, bubble.rect))
            .collect()
    }

    /// Where `view` shows the sheet the last question waits on, or the one
    /// saying why it failed, if there is either.
    pub(crate) fn told(&self, view: &Viewport) -> Option<Area> {
        self.bubbles
            .last()
            .filter(|bubble| {
                matches!(
                    bubble.inside,
                    Inside::Waiting { .. } | Inside::Failed { .. }
                )
            })
            .map(|bubble| area(view, bubble.rect))
    }

    /// When the progress mark of the question waiting is next to move, if
    /// `view` shows it on `screen`.
    pub(crate) fn beats(
        &self,
        view: &Viewport,
        screen: Area,
    ) -> Option<Instant> {
        self.dots(view)
            .filter(|dots| dots.meets(screen))
            .map(|_| self.beat.1 + BEAT)
    }

    /// Moves the progress mark on if it is time to: where `view` shows it.
    pub(crate) fn step(
        &mut self,
        view: &Viewport,
        screen: Area,
    ) -> Option<Area> {
        let now = Instant::now();
        self.beats(view, screen)
            .filter(|due| *due <= now)?;
        self.beat = (self.beat.0 + 1, now);
        self.dots(view)
    }

    /// Where `view` shows the progress mark of the question waiting, if one
    /// is.
    fn dots(&self, view: &Viewport) -> Option<Area> {
        let sheet = self
            .bubbles
            .iter()
            .find(|bubble| matches!(bubble.inside, Inside::Waiting { .. }))?;
        let scale = |n: i64| view.length(Sp(n * self.width.0 / DESIGN));
        let corner = view.px(sheet.rect.min);
        Some(Area::sized(
            corner.x + scale(INSET),
            corner.y + scale(DONE - 4),
            scale(BESIDE - 8),
            scale(20),
        ))
    }

    /// The boxes `view` shows meeting `area`.
    fn seen(&self, view: &Viewport, area: Area) -> Vec<&Bubble> {
        self.bubbles
            .iter()
            .filter(|bubble| bubble.shown(view).meets(area))
            .collect()
    }

    /// Adds the grey lines of `bubble`, and its progress mark and step if it
    /// waits, as `view` shows them, as in the design: set in from its
    /// corner.
    fn mark(&self, bubble: &Bubble, view: &Viewport, scene: &mut Scene<()>) {
        let scale = |n: i64| view.length(Sp(n * self.width.0 / DESIGN));
        let (x, y) = {
            let corner = view.px(bubble.rect.min);
            (corner.x + scale(INSET), corner.y)
        };
        let (lines, below, step) = match &bubble.inside {
            Inside::Answer { label, flow, .. } => {
                let text = flow.0.height.ceil() as i64;
                (slice::from_ref(label), ABOVE + text + SPACE, None)
            },
            Inside::Waiting { label, step } => {
                (slice::from_ref(label), LABEL, Some(step))
            },
            Inside::Failed { why } => (&why[..], LABEL, None),
            Inside::Question | Inside::Applet(_) => return,
        };
        let kind = Type::new(CAPTION.size * scale(1000) as f32 / 1000.0, 400.0);
        let w = view.length(bubble.rect.max.x - bubble.rect.min.x);
        lines
            .iter()
            .zip(0..)
            .for_each(|(line, n)| {
                let y = y + scale(below + n * STEP);
                let w = w - 2 * scale(INSET);
                let area = Area::sized(x, y, w, scale(LINE));
                let look =
                    Look::label(line, kind, TEXT_SECONDARY, Align::Start);
                scene.push((), area, look);
            });
        DOTS.iter()
            .cycle()
            .skip(DOTS.len() - self.beat.0 % DOTS.len())
            .take(DOTS.len())
            .zip(0..)
            .filter(|_| step.is_some())
            .for_each(|(color, n)| {
                let (r, gap) = (scale(6), scale(35));
                let at = (x + scale(4) + n * gap, y + scale(DONE));
                let area = Area::sized(at.0, at.1, 2 * r, 2 * r);
                scene.push((), area, Look::Disc { color: *color });
            });
        step.into_iter().for_each(|step| {
            let w = w - 2 * scale(INSET) - scale(BESIDE);
            let y = y + scale(DONE + 6 - LINE / 2);
            let area = Area::sized(x + scale(BESIDE), y, w, scale(LINE));
            let look = Look::label(step, kind, TEXT_PRIMARY, Align::Start);
            scene.push((), area, look);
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
                let Inside::Answer { id, flow, .. } = &bubble.inside else {
                    return None;
                };
                let (id, flow) = (*id, &flow.0);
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

    /// The highlights on the answer `bubble` holds, each as bands along
    /// its lines, each line's box in document space, with its glyph.
    fn bands(&self, bubble: &Bubble) -> Vec<(GlyphID, Highlight)> {
        let Inside::Answer { marks, flow, .. } = &bubble.inside else {
            return Vec::new();
        };
        marks
            .iter()
            .map(|(id, mark)| {
                let (from, to) = (mark.span.from, mark.span.to);
                let mut lines: Vec<Rect> = Vec::new();
                self.words(bubble, &flow.0)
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
                let band = Highlight {
                    span: Span {
                        quads,
                        ..mark.span.clone()
                    },
                    paint: mark.paint,
                };
                (*id, band)
            })
            .collect()
    }

    /// The highlights on the answers that lie within `reach` pixels of `at`
    /// on the screen, as `view` shows them: what an eraser there takes.
    pub(crate) fn marked(
        &self,
        at: Point,
        reach: i32,
        view: &Viewport,
    ) -> Vec<GlyphID> {
        let near = |rect: &Rect| {
            area(view, *rect)
                .grow(reach)
                .contains(at)
        };
        self.bubbles
            .iter()
            .flat_map(|bubble| self.bands(bubble))
            .filter(|(_, band)| {
                band.span
                    .quads
                    .iter()
                    .any(|(_, rect)| near(rect))
            })
            .map(|(id, _)| id)
            .collect()
    }

    /// Where highlight `id` on an answer lies, in document space.
    pub(crate) fn band(&self, id: GlyphID) -> Option<Rect> {
        self.bubbles
            .iter()
            .flat_map(|bubble| self.bands(bubble))
            .find(|(band, _)| *band == id)?
            .1
            .span
            .quads
            .into_iter()
            .map(|(_, rect)| rect)
            .reduce(Rect::join)
    }

    /// What answer turn `id` shows within `region`, in document space, as
    /// an image, seen from `view` or, if that is large, from further away;
    /// nothing if it is no answer.
    pub(crate) fn picture(
        &self,
        id: GlyphID,
        region: Rect,
        view: Viewport,
    ) -> Option<Pixmap> {
        let bubble = self
            .bubbles
            .iter()
            .find(|bubble| match bubble.inside {
                Inside::Answer { id: turn, .. } => turn == id,
                _ => false,
            })?;
        let size = |view: &Viewport| {
            let (from, to) = (region.min, region.max);
            (
                view.length(to.x - from.x).max(1),
                view.length(to.y - from.y).max(1),
            )
        };
        let zoom = view.zoom().max(CLOSE);
        let view = iter::successors(Some(zoom), |zoom| Some(zoom / 2))
            .take_while(|zoom| *zoom >= FAR)
            .map(|zoom| view.zoomed(zoom, 0))
            .find(|view| {
                let (w, h) = size(view);
                i64::from(w) * i64::from(h) <= MOST
            })?
            .top(region.min.y, 0)
            .left(region.min.x, 0);
        let (w, h) = size(&view);
        let mut strip = Strip::new(Area::sized(0, 0, w, h), Class::Page);
        let mut scene = Scene::new();
        self.mark(bubble, &view, &mut scene);
        self.text(bubble, &view, &mut scene);
        strip.draw(&scene);
        let px = &mut strip.pixels();
        self.bands(bubble)
            .into_iter()
            .for_each(|(_, band)| Shape::bands(&band, &view).paint(px));
        screen(&strip.pixels, (w, h))
    }

    /// The words of `flow`, set on the answer `bubble` holds: each one's
    /// box in document space, as tall as its line, and its characters in
    /// the answer's plain text.
    fn words<'a>(
        &'a self,
        bubble: &'a Bubble,
        flow: &'a Flow,
    ) -> impl Iterator<Item = (Rect, (u32, u32))> + 'a {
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
                let (x, wide) = (at.0, path.bounds().width());
                let size = (wide, line.1 - line.0);
                Some((self.placed(bubble, (x, line.0), size), (*chars)?))
            })
    }

    /// The runs of the answers' text that lead to documents: where each
    /// lies in document space, line by line, and where it leads.
    pub(crate) fn leads(&self) -> Vec<(Rect, DocID)> {
        self.bubbles
            .iter()
            .flat_map(|bubble| {
                bubble
                    .flows()
                    .into_iter()
                    .flat_map(|(flow, at)| {
                        flow.leads()
                            .into_iter()
                            .map(move |lead| (lead, at))
                    })
                    .map(|(lead, at)| {
                        (self.spanned(bubble, (&lead, at)), lead.doc)
                    })
            })
            .collect()
    }

    /// Where a tap chooses which state of a control of which interactive
    /// bubble, in document space.
    pub(crate) fn choices(&self) -> Vec<(Rect, (GlyphID, Choice))> {
        self.bubbles
            .iter()
            .filter_map(|bubble| match &bubble.inside {
                Inside::Applet(posed) => Some((bubble, posed)),
                _ => None,
            })
            .flat_map(|(bubble, posed)| {
                posed
                    .laid
                    .spots
                    .iter()
                    .map(|((x, y, wide, tall), choice)| {
                        let size = (*wide, *tall);
                        let rect = self.placed(bubble, (*x, *y), size);
                        (rect, (posed.id, *choice))
                    })
            })
            .collect()
    }

    /// What the answers, those of `doc`, call the document `to` where they
    /// first lead to it: its title.
    pub(crate) fn named(&self, to: DocID, doc: &Doc) -> Option<String> {
        self.bubbles
            .iter()
            .flat_map(|bubble| bubble.texts(doc))
            .find_map(|(flow, plain)| {
                let (from, to) = flow
                    .leads()
                    .into_iter()
                    .filter(|lead| lead.doc == to)
                    .map(|lead| lead.chars)
                    .reduce(|all, next| match next.0 <= all.1 + 1 {
                        true => (all.0, next.1),
                        false => all,
                    })?;
                let long = (to - from) as usize;
                Some(
                    plain
                        .chars()
                        .skip(from as usize)
                        .take(long)
                        .collect(),
                )
            })
    }

    /// Where `lead`, of a text that begins `from` the corner of what
    /// `bubble` holds, lies in document space, as tall as its line.
    fn spanned(
        &self,
        bubble: &Bubble,
        (lead, from): (&Lead, (f32, f32)),
    ) -> Rect {
        let size = (
            lead.span.1 - lead.span.0,
            lead.line.1 - lead.line.0,
        );
        let at = (from.0 + lead.span.0, from.1 + lead.line.0);
        self.placed(bubble, at, size)
    }

    /// Where a part of an answer's laid out text, at `at` and `size` in
    /// its layout's pixels, lies in document space, set on `bubble`: in
    /// from its corner by the answer's margins, scaled with the session.
    /// Everything of an answer, and of an interactive bubble, is drawn,
    /// banded and touched through this.
    fn placed(
        &self,
        bubble: &Bubble,
        at: (f32, f32),
        size: (f32, f32),
    ) -> Rect {
        let k = self.width.0 as f64 / DESIGN as f64;
        let origin = bubble.rect.min;
        let sp = |base: Sp, px: f32, inset: i64| {
            Sp(base.0 + ((inset as f64 + f64::from(px)) * k) as i64)
        };
        Rect {
            min: geom::Point::new(
                sp(origin.x, at.0, INSET),
                sp(origin.y, at.1, bubble.above()),
            ),
            max: geom::Point::new(
                sp(origin.x, at.0 + size.0, INSET),
                sp(origin.y, at.1 + size.1, bubble.above()),
            ),
        }
    }

    /// Adds the texts `bubble` holds, and the controls among them, as `view`
    /// shows them: each part where [`Turns::placed`] puts it, scaled with
    /// the view.
    fn text(&self, bubble: &Bubble, view: &Viewport, scene: &mut Scene<()>) {
        bubble
            .flows()
            .into_iter()
            .for_each(|text| self.write(bubble, text, view, scene));
        let scale = self.scale(view);
        bubble
            .looks()
            .for_each(|(look, (x, y, wide, tall))| {
                let rect = self.placed(bubble, (*x, *y), (*wide, *tall));
                let look = look.scaled(scale);
                scene.push((), area(view, rect), look);
            });
    }

    /// How many screen pixels `view` shows a pixel of the layout as.
    fn scale(&self, view: &Viewport) -> f32 {
        let many = 10_000;
        let shown = view.length(Sp(many * self.width.0 / DESIGN));
        shown as f32 / many as f32
    }

    /// Adds `flow`, of the texts `bubble` holds the one that begins `from`
    /// the corner of them all, as `view` shows it.
    fn write(
        &self,
        bubble: &Bubble,
        (flow, from): (&Flow, (f32, f32)),
        view: &Viewport,
        scene: &mut Scene<()>,
    ) {
        let scale = self.scale(view);
        let drawn = |at: (f32, f32), size: (f32, f32)| {
            let at = (from.0 + at.0, from.1 + at.1);
            let rect = self.placed(bubble, at, size);
            let corner = view.px(rect.min);
            let (w, h) = ((size.0 * scale).ceil(), (size.1 * scale).ceil());
            Area::sized(corner.x, corner.y, w as i32 + 1, h as i32 + 1)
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
                    scene.push((), drawn(*at, size), look);
                },
                Mark::Figure { area: rect, object } => {
                    let Some(Some(drawing)) = self.figures.get(object) else {
                        return;
                    };
                    let (wide, tall) = drawing.size;
                    let fits = (rect.width() / wide.max(1.0))
                        .min(rect.height() / tall.max(1.0));
                    let look = Look::Plate {
                        plate: Plate(Arc::clone(drawing)),
                        scale: scale * fits,
                    };
                    let size = (rect.width(), rect.height());
                    scene.push((), drawn((rect.x(), rect.y()), size), look);
                },
                Mark::Bar { area: rect, tone } => {
                    let size = (rect.width(), rect.height());
                    let look = Look::fill(*tone, 0.0);
                    scene.push((), drawn((rect.x(), rect.y()), size), look);
                },
            });
        flow.leads()
            .iter()
            .map(|lead| self.spanned(bubble, (lead, from)))
            .filter_map(|rect| area(view, rect).bounds())
            .for_each(|(x, _, right, foot)| {
                let under = Area::sized(x, foot, right - x, UNDER);
                scene.push((), under, Look::fill(TEXT_SECONDARY, 0.0));
            });
    }
}

impl Bubble {
    /// The bubble moved `by` down.
    fn down(self, by: i64) -> Self {
        let at = |p: geom::Point| geom::Point::new(p.x, Sp(p.y.0 + by));
        Bubble {
            rect: Rect {
                min: at(self.rect.min),
                max: at(self.rect.max),
            },
            inside: self.inside,
        }
    }

    /// The texts it holds: each laid out, and where it begins.
    fn flows(&self) -> Vec<(&Flow, (f32, f32))> {
        match &self.inside {
            Inside::Waiting { .. }
            | Inside::Failed { .. }
            | Inside::Question => Vec::new(),
            Inside::Answer { flow, .. } => vec![(&flow.0, (0.0, 0.0))],
            Inside::Applet(posed) => posed
                .laid
                .texts()
                .map(|(flow, _, at)| (flow, at))
                .collect(),
        }
    }

    /// The same texts, each laid out and as plain text, those of an answer
    /// as `doc` holds it.
    fn texts(&self, doc: &Doc) -> Vec<(&Flow, String)> {
        match &self.inside {
            Inside::Waiting { .. }
            | Inside::Failed { .. }
            | Inside::Question => Vec::new(),
            Inside::Answer { flow, id, .. } => answer(doc, *id)
                .map(|reply| (&*flow.0, reply.plain()))
                .into_iter()
                .collect(),
            Inside::Applet(posed) => posed
                .laid
                .texts()
                .map(|(flow, plain, _)| (flow, plain.to_owned()))
                .collect(),
        }
    }

    /// The parts of its controls, if it is an interactive bubble.
    fn looks(&self) -> impl Iterator<Item = (&Look, &applet::Frame)> {
        let items = match &self.inside {
            Inside::Applet(posed) => &posed.laid.items[..],
            _ => &[],
        };
        items
            .iter()
            .filter_map(|item| match item {
                Item::Look(look, frame) => Some((look, frame)),
                Item::Text(..) => None,
            })
    }

    /// The room above what it holds.
    fn above(&self) -> i64 {
        match &self.inside {
            Inside::Applet(posed) => above(&posed.laid),
            _ => ABOVE,
        }
    }

    /// The bubble, kept from an earlier arrangement, with the highlights
    /// `doc` now has on its answer, if it is one.
    fn remarked(&self, doc: &Doc) -> Self {
        match &self.inside {
            Inside::Answer { id, .. } => {
                let mut bubble = self.clone();
                if let Inside::Answer { marks, .. } = &mut bubble.inside {
                    *marks = highlights(doc, *id);
                }
                bubble
            },
            Inside::Waiting { .. }
            | Inside::Failed { .. }
            | Inside::Applet(_)
            | Inside::Question => self.clone(),
        }
    }

    /// Where `view` shows the bubble on the screen.
    fn shown(&self, view: &Viewport) -> Area {
        area(view, self.rect)
    }
}

impl Told {
    /// That question turn `id` of `doc` failed, saying `why`, as the turn
    /// stands; nothing if `doc` has no such turn.
    pub(crate) fn failed(why: String, doc: &Doc, id: GlyphID) -> Option<Self> {
        Some(Told::Failed {
            turn: doc.turn(id)?.clone(),
            why,
        })
    }

    /// Whether it is still so of turn `id` of `doc`.
    pub(crate) fn holds(&self, doc: &Doc, id: GlyphID) -> bool {
        match self {
            Told::Failed { turn, .. } => doc.turn(id) == Some(turn),
            Told::Doing(Progress { ticket, .. }) | Told::Unbacked(ticket) => {
                matches!(
                    doc.turn(id),
                    Some(Turn::Ask(Stage::Pending { ticket: now, .. }))
                        if now == ticket
                )
            },
        }
    }
}

impl Told {
    /// Shows how far it is by now, if it is time to.
    pub(crate) fn tick(&mut self) {
        if let Told::Doing(progress) = self {
            progress.tick(Instant::now());
        }
    }

    /// When what shows of it is next to change, if it does by itself.
    pub(crate) fn ticks(&self) -> Option<Instant> {
        match self {
            Told::Failed { .. } | Told::Unbacked(_) => None,
            Told::Doing(progress) => Some(progress.ticks()),
        }
    }
}

impl Progress {
    /// That the server took the question under `ticket` `secs` seconds ago,
    /// and is on `step` of it.
    pub(crate) fn new(ticket: Hash, (secs, step): (u64, String)) -> Self {
        let now = Instant::now();
        Progress {
            since: now
                .checked_sub(Duration::from_secs(secs))
                .unwrap_or(now),
            secs: secs / TICK * TICK,
            next: step.clone(),
            ticket,
            step,
        }
    }

    /// It once the server has said `later`, which shows from the next tick
    /// on. A server that started again takes the question again: the time
    /// still counts from the first.
    pub(crate) fn then(self, later: Progress) -> Self {
        match self.ticket == later.ticket {
            true => Progress {
                since: self.since.min(later.since),
                next: later.next,
                ..self
            },
            false => later,
        }
    }

    fn tick(&mut self, now: Instant) {
        if now >= self.ticks() {
            let secs = now
                .duration_since(self.since)
                .as_secs();
            self.secs = secs / TICK * TICK;
            self.step.clone_from(&self.next);
        }
    }

    fn ticks(&self) -> Instant {
        self.since + Duration::from_secs(self.secs + TICK)
    }
}

/// What the grey line of a question that waited `secs` seconds ends with,
/// such as " · 6m 10s"; nothing at first.
fn spell(secs: u64) -> String {
    match (secs / 60, secs % 60) {
        (0, 0) => String::new(),
        (0, secs) => format!(" · {secs}s"),
        (mins, secs) => format!(" · {mins}m {secs}s"),
    }
}

/// A new session, as wide as the panel: one turn, open to writing. Writing
/// is then as large in it as on a note.
pub(crate) fn blank() -> Doc {
    session::new(Scale::PANEL.sp(PANEL.0.into()))
}

/// The line a cutoff stroke through `points`, in its turn's space, draws
/// across a turn `width` wide, left to right; none if it is no line across:
/// one spanning less than a third of the width, or taller than it is wide,
/// such as a dot or a word written with the cutoff still in hand.
pub(crate) fn line(
    mut points: Vec<geom::Point>,
    width: Sp,
) -> Option<Vec<geom::Point>> {
    if points.first()?.x > points.last()?.x {
        points.reverse();
    }
    let span = |of: fn(&geom::Point) -> Sp| {
        let values = points.iter().map(of);
        values
            .clone()
            .max()?
            .0
            .checked_sub(values.min()?.0)
    };
    let (wide, tall) = (span(|p| p.x)?, span(|p| p.y)?);
    (wide >= width.0 / 3 && tall <= wide).then_some(points)
}

/// The boxes turn `id` of `doc` shows as, with what is `told` of it, if
/// anything, `width` wide and at the top, each with the frame it is, if
/// any, sized by `px`: a question sent closes under its writing, whatever
/// its cut; under one that failed, the sheet saying why; on the sheet a
/// question waits on, whether its version waits to back up.
fn boxes(
    doc: &Doc,
    (id, told): (GlyphID, Option<&Told>),
    (width, size): (Sp, Size),
    px: &impl Fn(i64) -> i64,
) -> Vec<Framed> {
    let open = |least: i64, room: i64| {
        let need = lowest(doc, id) + px(room);
        let step = px(room).max(1);
        let steps = ((need - px(least)).max(0) + step - 1) / step;
        px(least) + steps * px(room)
    };
    let sized = |height: i64, inside: Inside| Bubble {
        rect: Rect {
            max: geom::Point::new(width, Sp(height)),
            min: geom::Point::default(),
        },
        inside,
    };
    let sent = || sized(lowest(doc, id) + px(BELOW), Inside::Question);
    let failed = match told {
        Some(Told::Failed { why, .. }) => {
            let room = DESIGN - 2 * INSET - BUTTON;
            let why = wrap(why, CAPTION, room as i32, LINES);
            let height = LABEL + why.len() as i64 * STEP + FOOT;
            let height = px(height.max(WAITING));
            Some((None, sized(height, Inside::Failed { why })))
        },
        Some(Told::Doing(_) | Told::Unbacked(_)) | None => None,
    };
    match doc.turn(id) {
        Some(Turn::Ask(Stage::Pending { cut, .. })) => {
            let asked = cut.params.label();
            let (label, step) = match told {
                Some(Told::Unbacked(_)) => (asked, "Waiting to back up".into()),
                Some(Told::Doing(Progress { secs, step, .. })) => {
                    let room = DESIGN - 2 * INSET - BESIDE;
                    let step = wrap(step, CAPTION, room as i32, 1).concat();
                    (format!("{asked}{}", spell(*secs)), step)
                },
                Some(Told::Failed { .. }) | None => (asked, String::new()),
            };
            vec![
                (Some(id), sent()),
                (
                    None,
                    sized(px(WAITING), Inside::Waiting { label, step }),
                ),
            ]
        },
        Some(Turn::Ask(Stage::Answered { .. })) => vec![(Some(id), sent())],
        Some(Turn::Ask(Stage::Open | Stage::Cut(_))) => {
            let height = match failed {
                Some(_) => open(0, LITTLE),
                None => open(OPEN, ROOM),
            };
            iter::once((Some(id), sized(height, Inside::Question)))
                .chain(failed)
                .collect()
        },
        Some(Turn::Reply { label, .. }) => {
            let flow = answer(doc, id)
                .map(|reply| set(reply, size))
                .unwrap_or_default();
            let text = flow.height.ceil() as i64;
            let height = px(ABOVE + text + SPACE + LINE + FOOT);
            let inside = Inside::Answer {
                marks: highlights(doc, id),
                flow: Laid(Arc::new(flow)),
                label: label.clone(),
                id,
            };
            vec![(Some(id), sized(height, inside))]
        },
        None => Vec::new(),
    }
}

/// The interactive bubbles turn `id` of `doc` left, each with its glyph.
fn applets(doc: &Doc, id: GlyphID) -> impl Iterator<Item = (GlyphID, &Applet)> {
    let kids = match doc.turn(id) {
        Some(Turn::Reply { .. }) => doc.kids(id),
        _ => &[],
    };
    kids.iter()
        .filter_map(|kid| match doc.body(*kid) {
            Some(Body::Applet(applet)) => Some((*kid, &**applet)),
            _ => None,
        })
}

/// The interactive bubbles `doc`, a session, holds.
pub(crate) fn left(doc: &Doc) -> impl Iterator<Item = &Applet> {
    doc.kids(GlyphID::ROOT)
        .iter()
        .flat_map(|turn| applets(doc, *turn))
        .map(|(_, applet)| applet)
}

/// The box of interactive bubble `id`, which is `applet`, things being as
/// `things` say, `width` wide and at the top, sized by `px`, its text of
/// `size`: as `before` laid it out, if nothing it follows from changed.
fn pose(
    (id, applet, things): (GlyphID, &Applet, &Things),
    (size, before): (Size, Option<&Turns>),
    width: Sp,
    px: &impl Fn(i64) -> i64,
) -> Bubble {
    let things = things.of(applet);
    let kept = before
        .filter(|before| before.size == size)
        .and_then(|before| {
            before
                .bubbles
                .iter()
                .find_map(|bubble| match &bubble.inside {
                    Inside::Applet(posed) if posed.id == id => Some(posed),
                    _ => None,
                })
        })
        .filter(|posed| posed.applet == *applet && posed.things == things)
        .cloned();
    let posed = kept.unwrap_or_else(|| {
        let room = (DESIGN - 2 * INSET) as f32;
        Posed {
            laid: Arc::new(applet::lay(applet, &things, (room, em(size)))),
            applet: applet.clone(),
            things,
            id,
        }
    });
    let foot = match posed.laid.boxed(posed.laid.height) {
        true => INSET,
        false => FOOT,
    };
    let height = above(&posed.laid) + posed.laid.height.ceil() as i64 + foot;
    Bubble {
        rect: Rect {
            max: geom::Point::new(width, Sp(px(height))),
            min: geom::Point::default(),
        },
        inside: Inside::Applet(posed),
    }
}

/// The room above an interactive bubble `laid` out: less where words come
/// first, which have room above their letters.
fn above(laid: &applet::Laid) -> i64 {
    match laid.boxed(0.0) {
        true => INSET,
        false => ABOVE,
    }
}

/// The highlights on the text of reply turn `id` of `doc`, each with its
/// glyph.
fn highlights(doc: &Doc, id: GlyphID) -> Vec<(GlyphID, Highlight)> {
    doc.kids(id)
        .iter()
        .filter_map(|kid| match doc.body(*kid) {
            Some(Body::Highlight(mark)) => Some((*kid, mark.clone())),
            _ => None,
        })
        .collect()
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

/// `reply` laid out as the session design sets an answer, its text of
/// `size`, in pixels at fit width.
fn set(reply: &Reply, size: Size) -> Flow {
    let room = (DESIGN - 2 * INSET) as f32;
    flow(&reply.blocks, room, em(size))
}

/// The size of an answer's text, in pixels to the em: at medium, on the
/// tablet, about that of a printed page's.
fn em(size: Size) -> f32 {
    match size {
        Size::Medium => 21.5,
        Size::Small => 18.0,
        Size::Large => 26.0,
    }
}

/// `text` as an answer's of `size` shows it on the tablet held upright, set
/// `width` pixels wide.
pub(crate) fn sample(text: &str, size: Size, width: i32) -> Flow {
    let shown = PANEL.0 as f32 / DESIGN as f32;
    let blocks = [Block::Para(vec![Inline::Text(text.into())])];
    flow(&blocks, width as f32, em(size) * shown)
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

/// The lowest point of the writing in turn `id` of `doc`, in the turn's
/// space; the top if there is none.
fn lowest(doc: &Doc, id: GlyphID) -> i64 {
    doc.kids(id)
        .iter()
        .flat_map(|kid| session::points(doc, *kid))
        .map(|point| point.y.0)
        .max()
        .unwrap_or(0)
}

/// Where `view` shows `rect`, in document space, on the screen.
fn area(view: &Viewport, rect: Rect) -> Area {
    let corner = view.px(rect.min);
    let w = view.length(rect.max.x - rect.min.x);
    let h = view.length(rect.max.y - rect.min.y);
    Area::sized(corner.x, corner.y, w, h)
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use stepanova_core::applet::Look as Kind;
    use stepanova_core::applet::Part;
    use stepanova_core::applet::Value;

    use crate::canvas::applet::test::control;
    use crate::canvas::applet::test::words;

    /// How near the eraser what it takes lies.
    const REACH: i32 = 22;

    use stepanova_core::edit::Edit;
    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Spot;
    use stepanova_core::glyph::Tree;
    use stepanova_core::session::Params;

    use stepanova_core::richtext::Block;
    use stepanova_core::richtext::Figure;
    use stepanova_core::richtext::Inline;
    use stepanova_core::session::Answer;

    use stepanova_core::session::Cut;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Tier;

    use crate::canvas::note::Note;
    use crate::ui::flow;
    use crate::ui::ink::Ink;
    use crate::ui::ink::Mark;
    use crate::ui::ink::Width;
    use stepanova_core::color::Color;
    use stepanova_draw::drawing::Shape;
    use stepanova_draw::drawing::path;
    use tiny_skia::FillRule;

    /// `n` pixels at 100 % zoom, in sp.
    fn px(n: i64) -> Sp {
        Scale::PANEL.sp(n)
    }

    /// A session with a stroke on its first turn, ending 500 pixels down,
    /// the turn then moved through `stages`.
    fn staged(stages: Vec<Stage>) -> Doc {
        let mut doc = blank();
        doc.apply(&Edit::Insert {
            tree: Tree::leaf(GlyphID(2), Body::Stroke(stroke(490))),
            parent: GlyphID(1),
            at: 0,
        })
        .unwrap();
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

    /// A question cut and sent, its answer awaited.
    pub(crate) fn pending() -> Doc {
        staged(vec![
            Stage::Cut(cut(556)),
            Stage::Pending {
                version: Hash::of(b"version"),
                cut: cut(556),
                ticket: Hash::of(b"ticket"),
            },
        ])
    }

    /// `pending`, its question answered in one paragraph of `words`.
    pub(crate) fn answered(pending: &Doc, words: &str) -> Doc {
        let blocks = vec![Block::Para(vec![Inline::Text(words.into())])];
        said(pending, words, blocks)
    }

    /// `pending`, its question answered with `blocks`, written as `words`.
    fn said(pending: &Doc, words: &str, blocks: Vec<Block>) -> Doc {
        let answer = Answer {
            reply: Reply {
                blocks,
                source: words.into(),
            },
            label: "balanced · medium".into(),
            context: Hash::of(b"context"),
            applets: Vec::new(),
        };
        let mut doc = pending.clone();
        let edit = session::answer(&doc, &Hash::of(b"ticket"), answer);
        doc.apply(&edit.unwrap()).unwrap();
        doc
    }

    /// The turns of `doc`, laid out afresh, nothing told of them.
    fn drawn(doc: &Doc) -> Turns {
        Turns::new(
            doc,
            (Size::Medium, None),
            (&Heard::new(), &Things::default()),
        )
        .unwrap()
    }

    /// `doc`, its answer left a bubble of words and a switch, whose own value
    /// is 0: with the bubble's glyph.
    fn bubbled(doc: &Doc) -> (Doc, GlyphID) {
        let own = [0, 1].map(|is| vec![Value::Own(0, is)]);
        let applet = Applet {
            parts: vec![
                words("Try it."),
                Part::Control(control(Kind::Switch, own.to_vec())),
                Part::While(
                    own[1].clone(),
                    vec![words("A hint, which takes some room.")],
                ),
            ],
            own: vec![0],
        };
        let mut doc = doc.clone();
        let reply = *doc
            .kids(GlyphID::ROOT)
            .iter()
            .find(|turn| matches!(doc.turn(**turn), Some(Turn::Reply { .. })))
            .unwrap();
        let id = GlyphID(doc.next());
        doc.apply(&Edit::Insert {
            tree: Tree::leaf(id, Body::Applet(Box::new(applet))),
            at: doc.kids(reply).len() as u32,
            parent: reply,
        })
        .unwrap();
        (doc, id)
    }

    /// Where `turns`' boxes sit on a Paper Pro's screen as they open: the
    /// top and foot of each, and whether it is a question's.
    fn shown(turns: &Turns) -> Vec<(i32, i32, bool)> {
        let view = turns.clone().fit(1620);
        turns
            .bubbles
            .iter()
            .map(|b| {
                (
                    view.px(b.rect.min).y,
                    view.px(b.rect.max).y,
                    b.inside == Inside::Question,
                )
            })
            .collect()
    }

    /// The reply turn and laid out text of the answer `bubble` holds.
    fn held(bubble: &Bubble) -> (GlyphID, &Flow) {
        let Inside::Answer { id, flow, .. } = &bubble.inside else {
            panic!("not an answer's sheet: {bubble:?}");
        };
        (*id, &flow.0)
    }

    /// `n` pixels of the design, on the screen.
    fn scaled(n: i64) -> i32 {
        (n * 1620 / DESIGN) as i32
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
    pub(crate) fn stroke(y: i32) -> stepanova_core::glyph::Stroke {
        let mark = Mark::ink(Width::Medium, Color::Black);
        let mut ink = Ink::new(mark, Viewport::default());
        ink.push(Point::new(100, y), 100);
        ink.push(Point::new(300, y + 10), 100);
        ink.glyph().unwrap()
    }

    #[test]
    fn a_cutoff_is_a_line_across_a_third_of_the_turn_and_no_taller() {
        let at = |x: i64, y: i64| geom::Point::new(Sp(x), Sp(y));
        let width = Sp(900);
        assert_eq!(line(vec![at(5, 5)], width), None, "a dot");
        assert_eq!(
            line(vec![at(0, 0), at(200, 10)], width),
            None,
            "short"
        );
        assert_eq!(
            line(vec![at(0, 0), at(400, 500)], width),
            None,
            "tall"
        );
        assert_eq!(
            line(vec![at(600, 10), at(0, 0)], width),
            Some(vec![at(0, 0), at(600, 10)]),
            "drawn right to left, kept left to right"
        );
    }

    #[test]
    fn a_new_session_is_one_open_turn_filling_the_screen_and_past_it() {
        let mut turns = drawn(&blank());
        assert_eq!(shown(&turns), [(0, scaled(OPEN), true)]);
        let corner = geom::Point::default();
        assert_eq!(turns.layout.offset(GlyphID(1)), Some(corner));
        let view = turns.fit(1620);
        assert_eq!(view.px(corner), Point::new(0, 0));
        let right = view
            .px(turns.bubbles[0].rect.max)
            .x;
        assert_eq!(right, 1620, "no ground beside it");
        assert_eq!(view.zoom(), 100, "writing as large as on a note");
    }

    #[test]
    fn a_turn_grows_a_screen_at_a_time_as_writing_nears_its_foot() {
        let mut doc = blank();
        let low = Tree::leaf(GlyphID(2), Body::Stroke(stroke(1400)));
        doc.apply(&Edit::Insert {
            parent: GlyphID(1),
            tree: low,
            at: 0,
        })
        .unwrap();
        let turns = drawn(&doc);
        assert_eq!(shown(&turns), [(0, scaled(OPEN + ROOM), true)]);
    }

    #[test]
    fn a_drawing_is_painted_in_the_middle_in_its_colours() {
        let shape = |d: &str, rgb| Shape {
            rule: FillRule::Winding,
            path: path(d).unwrap(),
            rgb,
        };
        let drawing = Drawing {
            shapes: vec![
                shape("M0 0H60V120H0Z", 0xcc_0000),
                shape("M60 0H120V120H60Z", 0x00_00cc),
            ],
            size: (120.0, 120.0),
        };
        let object = Hash::of(b"drawing");
        let figure = Figure {
            height: Sp(120 << 16),
            width: Sp(120 << 16),
            object,
        };
        let doc = said(&pending(), "", vec![Block::Image(figure)]);
        let mut turns = drawn(&doc);
        turns
            .figures
            .insert(object, Some(Arc::new(drawing)));
        let view = turns.fit(1620);
        let screen = Area::new(0, 0, PANEL.0, PANEL.1);
        let mut strip = Strip::new(screen, Class::Page);
        turns.paint(&view, &mut strip);
        let sheet = area(&view, turns.bubbles[1].rect);
        let (x0, y0, x1, _) = sheet.bounds().unwrap();
        let mut at = |x: i32| {
            let y = y0 + (x1 - x0) / 10;
            strip
                .pixels()
                .copy(Area::sized(x, y, 1, 1))[0]
                & 0xff_ffff
        };
        let middle = (x0 + x1) / 2;
        assert_eq!(
            (at(middle - 40), at(middle + 40)),
            (0xcc_0000, 0xcc)
        );
        assert_eq!(at(x0 + 60), 0xff_ffff, "nothing at its side");
    }

    #[test]
    fn questions_answers_and_sheets_waiting_are_outlined_alike() {
        let screen = Area::new(0, 0, PANEL.0, PANEL.1);
        let edges = |doc: &Doc| -> Vec<Vec<u32>> {
            let turns = drawn(doc);
            let view = Viewport::fit(turns.width, PANEL.0, Point::new(0, 0));
            let mut strip = Strip::new(screen, Class::Page);
            turns.paint(&view, &mut strip);
            turns
                .bubbles
                .iter()
                .map(|bubble| area(&view, bubble.rect).clip(screen))
                .filter_map(|shown| shown.bounds())
                .map(|(x, top, _, foot)| {
                    let across = Area::sized(x, (top + foot) / 2, 6, 1);
                    strip.pixels().copy(across)
                })
                .collect()
        };
        let waiting = pending();
        let answered = answered(&waiting, "Three.");
        [&waiting, &answered]
            .map(edges)
            .iter()
            .for_each(|edges| {
                assert!(edges.len() > 1, "a question and what is under it");
                assert_ne!(edges[0][0], edges[0][5], "a line, then paper");
                assert!(
                    edges
                        .iter()
                        .all(|edge| *edge == edges[0]),
                    "{edges:x?}"
                );
            });
    }

    #[test]
    fn the_progress_mark_goes_round_each_second_and_loses_no_dot() {
        let mut turns = drawn(&pending());
        let view = Viewport::fit(turns.width, PANEL.0, Point::new(0, 0));
        let screen = Area::new(0, 0, PANEL.0, PANEL.1);
        let shades = |turns: &Turns| -> Vec<u8> {
            let mut scene = Scene::new();
            turns.mark(&turns.bubbles[1], &view, &mut scene);
            scene
                .nodes()
                .iter()
                .filter_map(|node| match node.look {
                    Look::Disc { color } => Some(color),
                    _ => None,
                })
                .collect()
        };
        let [dark, mid, light] = DOTS;
        assert_eq!(shades(&turns), [dark, mid, light]);
        assert_eq!(turns.step(&view, screen), None, "not yet");
        let mut later = || {
            turns.beat.1 -= BEAT;
            let area = turns.step(&view, screen).unwrap();
            assert!(
                area.pixels() < 10_000,
                "no more than the mark: {area:?}"
            );
            shades(&turns)
        };
        assert_eq!(later(), [light, dark, mid]);
        assert_eq!(later(), [mid, light, dark]);
        assert_eq!(later(), [dark, mid, light]);
        let away = Area::new(0, 9000, PANEL.0, 9100);
        assert_eq!(turns.beats(&view, away), None, "scrolled away");
    }

    #[test]
    fn what_shows_of_a_wait_changes_every_ten_seconds_and_no_sooner() {
        let ticket = Hash::of(b"ticket");
        let said =
            |secs, step: &str| Progress::new(ticket, (secs, step.into()));
        let after = |progress: &Progress, secs: u64| {
            let mut later = progress.clone();
            later.tick(progress.since + Duration::from_secs(secs));
            (later.secs, later.step)
        };
        let shown = said(11, "Thinking").then(said(14, "Reading"));
        assert_eq!(
            after(&shown, 19),
            (10, "Thinking".into()),
            "not yet"
        );
        assert_eq!(after(&shown, 20), (20, "Reading".into()));
        assert_eq!(
            after(&shown, 47),
            (40, "Reading".into()),
            "asleep"
        );
        let again = shown.then(said(0, "Thinking"));
        assert_eq!(
            after(&again, 60).0,
            60,
            "the server started again"
        );
        let another = Progress::new(Hash::of(b"new"), (0, "Thinking".into()));
        assert_eq!(again.then(another.clone()), another);
    }

    #[test]
    fn what_is_told_of_a_question_shows_under_it_while_it_holds() {
        let pending = pending();
        let label = |heard: &Heard| {
            let turns = Turns::new(
                &pending,
                (Size::Medium, None),
                (heard, &Things::default()),
            )
            .unwrap();
            match &turns.bubbles[1].inside {
                Inside::Waiting { label, step } => {
                    (label.clone(), step.clone())
                },
                inside => panic!("a waiting sheet: {inside:?}"),
            }
        };
        let quiet = |label: &str| (label.to_owned(), String::new());
        let asked = cut(556).params.label();
        let unbacked =
            Heard::from([(GlyphID(1), Told::Unbacked(Hash::of(b"ticket")))]);
        let waits = "Waiting to back up".to_owned();
        assert_eq!(label(&unbacked), (asked.clone(), waits));
        let other = Told::Unbacked(Hash::of(b"another ticket"));
        assert_eq!(
            label(&Heard::from([(GlyphID(1), other)])),
            quiet(&asked)
        );
        let doing = |secs: u64, step: String| {
            let progress = Progress::new(Hash::of(b"ticket"), (secs, step));
            label(&Heard::from([(
                GlyphID(1),
                Told::Doing(progress),
            )]))
        };
        let step = "Comparing the two papers".to_owned();
        assert_eq!(
            doing(378, step.clone()),
            (format!("{asked} · 6m 10s"), step.clone())
        );
        assert_eq!(doing(9, step.clone()).0, asked, "only just sent");
        assert_eq!(doing(59, step).0, format!("{asked} · 50s"));
        let (_, long) = doing(9, "reading a title that goes on ".repeat(9));
        assert!(long.ends_with('…'), "on one line: {long}");
        let returned = staged(vec![Stage::Cut(cut(556))]);
        let why = "No model is set up.";
        let failed = Told::failed(why.into(), &returned, GlyphID(1));
        let heard = Heard::from([(GlyphID(1), failed.unwrap())]);
        let turns = Turns::new(
            &returned,
            (Size::Medium, None),
            (&heard, &Things::default()),
        )
        .unwrap();
        let foot = 5 * LITTLE;
        assert_eq!(
            shown(&turns),
            [
                (0, scaled(foot), true),
                (
                    scaled(foot + AFTER),
                    scaled(foot + AFTER + WAITING),
                    false
                )
            ],
            "a sheet under the question, as one waiting"
        );
        let said = &turns.bubbles[1].inside;
        assert_eq!(
            *said,
            Inside::Failed {
                why: vec![why.into()]
            }
        );
        let mut note = Note::open(returned, Some(turns.shared()));
        assert!(note.add(stroke(200)).is_some(), "written in");
        let changed = Turns::new(
            note.doc(),
            (Size::Medium, None),
            (&heard, &Things::default()),
        )
        .unwrap();
        assert_eq!(changed.bubbles.len(), 2, "still told");
    }

    #[test]
    fn a_long_reason_a_question_failed_is_told_on_several_lines() {
        let doc = staged(vec![Stage::Cut(cut(556))]);
        let sheet = |why: &str| {
            let failed = Told::failed(why.into(), &doc, GlyphID(1));
            let heard = Heard::from([(GlyphID(1), failed.unwrap())]);
            let turns = Turns::new(
                &doc,
                (Size::Medium, None),
                (&heard, &Things::default()),
            )
            .unwrap();
            let bubble = turns.bubbles[1].clone();
            let Inside::Failed { why } = bubble.inside else {
                panic!("why it failed");
            };
            (why, bubble.rect.max.y.0 - bubble.rect.min.y.0)
        };
        let (_, short) = sheet("Overloaded.");
        let (lines, tall) = sheet(&"The model is out of reach. ".repeat(12));
        assert!(lines.len() > 2 && tall > short, "{lines:?}");
        let (lines, _) = sheet(&"The model is out of reach. ".repeat(90));
        assert_eq!(lines.len(), LINES);
        assert!(
            lines[LINES - 1].ends_with('…'),
            "cut, and seen to be"
        );
    }

    #[test]
    fn a_sent_turn_closes_under_its_writing_over_the_sheet_awaiting_its_answer()
    {
        let pending = pending();
        let turns = drawn(&pending);
        let at = |under: i64| 500 + scaled(under);
        let sheet = BELOW + AFTER;
        let sheet = (at(sheet), at(sheet + WAITING), false);
        assert_eq!(shown(&turns), [(0, at(BELOW), true), sheet]);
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
        let pending = pending();
        let words = "Cover the set with countably many intervals and add up \
                     their lengths, again and again and again and again, \
                     until no cover of the set has a lesser sum than \
                     the least of those found so far.";
        let doc = answered(&pending, words);
        let turns = drawn(&doc);
        let back = Turns::new(
            &pending,
            (Size::Medium, Some(&turns)),
            (&Heard::new(), &Things::default()),
        )
        .unwrap();
        let fresh = drawn(&pending);
        assert!(back == fresh, "kept only while still answered");
        let sheet = &turns.bubbles[1];
        let tall = held(sheet).1.height;
        assert!(
            tall > 2.0 * 1.5 * em(Size::Medium) - 1.0,
            "two lines at least: {tall}"
        );
        let height = sheet.rect.max.y.0 - sheet.rect.min.y.0;
        let margins = ABOVE + SPACE + LINE + FOOT + tall.ceil() as i64;
        assert_eq!(height, margins * px(1620).0 / DESIGN);
        let again = Turns::new(
            &doc,
            (Size::Medium, Some(&turns)),
            (&Heard::new(), &Things::default()),
        )
        .unwrap();
        assert_eq!(&again.bubbles[1], sheet, "laid out once");
        let sized = |size| {
            let turns = Turns::new(
                &doc,
                (size, Some(&turns)),
                (&Heard::new(), &Things::default()),
            );
            held(&turns.unwrap().bubbles[1])
                .1
                .height
        };
        let [small, large] = [Size::Small, Size::Large].map(sized);
        assert!(
            small < tall && tall < large,
            "{small} {tall} {large}"
        );
    }

    #[test]
    fn an_answer_keeps_the_same_margin_on_either_side_at_every_size() {
        let doc = answered(&pending(), &"Cover the set. ".repeat(80));
        [Size::Small, Size::Medium, Size::Large]
            .into_iter()
            .for_each(|size| {
                let turns = Turns::new(
                    &doc,
                    (size, None),
                    (&Heard::new(), &Things::default()),
                );
                let turns = turns.unwrap();
                let (_, flow) = held(&turns.bubbles[1]);
                let sides = flow
                    .marks
                    .iter()
                    .filter_map(|mark| match mark {
                        flow::Mark::Text { path, at, .. } => {
                            Some((at.0, at.0 + path.bounds().right()))
                        },
                        _ => None,
                    });
                let (left, right) = sides
                    .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
                    .unwrap();
                let room = (DESIGN - 2 * INSET) as f32;
                assert!(left.abs() < 3.0, "{size:?}: {left}");
                assert!(
                    right <= room && right > room - 4.0 * em(size),
                    "{size:?}: {right} of {room}"
                );
            });
    }

    #[test]
    fn the_turn_read_stays_put_as_the_text_above_it_grows() {
        let doc = answered(&pending(), &"Cover the set. ".repeat(80));
        let turns = drawn(&doc);
        let sized = (Size::Large, Some(&turns));
        let grown =
            Turns::new(&doc, sized, (&Heard::new(), &Things::default()))
                .unwrap();
        let last = turns.layout.len() - 1;
        let view = Viewport::fit(turns.width, 1620, Point::new(0, 0))
            .top(turns.layout.corner(last).y, 300);
        let row = |turns: &Turns, view: &Viewport| {
            view.px(turns.layout.corner(last))
                .y
        };
        let kept = turns.kept(&grown, &view);
        assert_ne!(kept, view, "the answer above it is longer");
        assert_eq!(row(&grown, &kept), row(&turns, &view));
    }

    #[test]
    fn a_highlighter_across_an_answer_marks_its_words() {
        let mut doc = answered(&pending(), "Cover the set with intervals.");
        let turns = drawn(&doc);
        let sheet = &turns.bubbles[1];
        let (id, flow) = held(sheet);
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
        let glyph = GlyphID(doc.next());
        let tree = Tree::leaf(glyph, Body::Highlight(mark.clone()));
        doc.apply(&Edit::Insert {
            parent: id,
            tree,
            at,
        })
        .expect("a reply takes it");
        let marked = drawn(&doc);
        let bands = marked.bands(&marked.bubbles[1]);
        let [(banded, band)] = &bands[..] else {
            panic!("one band: {bands:?}");
        };
        assert_eq!(*banded, glyph);
        let [(_, line)] = band.span.quads[..] else {
            panic!("one line's band");
        };
        let view = marked.clone().fit(1620);
        let on = view.px(geom::Point::new(
            Sp((line.min.x.0 + line.max.x.0) / 2),
            Sp((line.min.y.0 + line.max.y.0) / 2),
        ));
        let erased = marked.marked(on, REACH, &view);
        assert_eq!(erased, [glyph], "the eraser takes it");
        let off = Point::new(on.x, on.y + 200);
        assert!(
            marked
                .marked(off, REACH, &view)
                .is_empty()
        );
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
            seen.len() == 1 && held(seen[0]).0 == id,
            "only the answer's sheet"
        );
    }

    #[test]
    fn an_open_turn_takes_writing_in_its_own_space() {
        let doc = blank();
        let turns = drawn(&doc);
        let mut note = Note::open(doc, Some(turns.shared()));
        assert!(note.add(stroke(200)).is_some());
        assert_eq!(note.doc().kids(GlyphID(1)).len(), 1);
        assert_eq!(note.edits(), 1);
    }

    #[test]
    fn a_bubble_stands_under_its_answer_and_moves_what_follows() {
        let plain = answered(&pending(), "Yes.");
        let (doc, id) = bubbled(&plain);
        let (without, turns) = (drawn(&plain), drawn(&doc));
        assert_eq!(turns.bubbles.len(), without.bubbles.len() + 1);
        let at = turns
            .bubbles
            .iter()
            .position(|b| matches!(b.inside, Inside::Applet(_)))
            .unwrap();
        let (answer, bubble) = (&turns.bubbles[at - 1], &turns.bubbles[at]);
        assert!(matches!(answer.inside, Inside::Answer { .. }));
        assert_eq!(bubble.rect.min.x, answer.rect.min.x);
        assert_eq!(bubble.rect.max.x, answer.rect.max.x);
        assert!(bubble.rect.min.y > answer.rect.max.y, "apart");
        let (last, before) = (&turns.layout, &without.layout);
        assert_eq!(
            last.len(),
            before.len(),
            "in the answer's own turn"
        );
        let choices = turns.choices();
        let [(spot, (glyph, choice))] = &choices[..] else {
            panic!("one state to go to: {choices:?}");
        };
        assert_eq!((*glyph, *choice), (id, (0, 1)));
        assert!(bubble.rect.holds(spot.min) && bubble.rect.holds(spot.max));
    }

    #[test]
    fn a_bubble_is_laid_out_again_only_as_what_it_shows_changes() {
        let (doc, id) = bubbled(&answered(&pending(), "Yes."));
        let turns = drawn(&doc);
        let posed = |turns: &Turns| {
            turns
                .bubbles
                .iter()
                .find_map(|bubble| match &bubble.inside {
                    Inside::Applet(posed) => Some((posed.clone(), bubble.rect)),
                    _ => None,
                })
                .unwrap()
        };
        let (first, small) = posed(&turns);
        let again = |doc: &Doc| {
            let known = (&Heard::new(), &Things::default());
            Turns::new(doc, (Size::Medium, Some(&turns)), known).unwrap()
        };
        let (same, _) = posed(&again(&doc));
        assert!(Arc::ptr_eq(&first.laid, &same.laid), "kept");
        let mut on = doc.clone();
        let body = Body::Applet(Box::new(Applet {
            own: vec![1],
            ..first.applet.clone()
        }));
        on.apply(&Edit::Set { id, body })
            .unwrap();
        let (_, large) = posed(&again(&on));
        let tall = |rect: Rect| rect.max.y.0 - rect.min.y.0;
        assert!(tall(large) > tall(small), "the hint shows");
        let words: Vec<String> = again(&on)
            .bubbles
            .iter()
            .flat_map(|bubble| bubble.texts(&on))
            .map(|(_, plain)| plain)
            .collect();
        assert_eq!(
            words.len(),
            3,
            "the answer, and both texts: {words:?}"
        );
    }
}
