//! # Column Module
//!
//! An AI session laid out, as in the session design: its turns in a column of
//! boxes on the ground, all outlined alike, as wide as the session. While a
//! question's box takes writing it reaches well below the writing, growing a
//! screen at a time, and once sent it closes just under its writing. An answer
//! is set on its sheet as rich text, in the reply typography, its grey line
//! under it. Sizes follow the session's width, so a session looks the same
//! whatever width it was made at. Each turn is a frame whose writing is in its
//! own space. The boxes of closed turns, a question answered and its answer,
//! never change but for the answer's highlights, so they are arranged once and
//! kept while their turns stay closed. The interactive bubbles an answer leaves
//! are boxes of their own under it, of its turn, laid out anew only when what
//! they are of changed. The device shows a column and has it written in; a file
//! made of a session is drawn from one that is done with.

use std::collections::HashMap;
use std::iter;
use std::sync::Arc;

use stepanova_core::applet::Applet;
use stepanova_core::geom;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Scale;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Highlight;
use stepanova_core::hash::DocID;
use stepanova_core::path::Span;
use stepanova_core::profile::Size;
use stepanova_core::session;
use stepanova_core::session::Reply;
use stepanova_core::session::Session;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;

use crate::bubble::applet;
use crate::bubble::card;
use crate::bubble::card::ABOVE;
use crate::bubble::card::FOOT;
use crate::bubble::card::INSET;
use crate::bubble::fold::Peek;
use crate::bubble::laid;
use crate::bubble::laid::Item;
use crate::bubble::things::Things;
use crate::flow::Flow;
use crate::flow::Lead;
use crate::flow::Mark;
use crate::flow::em;
use crate::flow::flow;
use crate::geom::PANEL;
use crate::scene::Align;
use crate::scene::Look;
use crate::token::CAPTION;
use crate::token::TEXT_PRIMARY;
use crate::token::TEXT_SECONDARY;
use crate::widget::wrap;

/* CONSTANTS */

/// What was between the words under an answer when servers still wrote dots.
const DOTTED: &str = " \u{b7} ";
/// The width of a turn, in pixels, at which the sizes below are given.
pub const DESIGN: i64 = card::WIDE;
/// The least height of a question's box while it takes writing.
pub const OPEN: i64 = 2120;
/// The room kept under the lowest writing in a question's box while it
/// takes writing, and how much the box grows by at a time.
pub const ROOM: i64 = 1080;
/// The same while the sheet under the box says why the question failed:
/// less, so that it stays about where the sheet awaiting the answer was.
pub const LITTLE: i64 = 120;
/// The height of the sheet an answer waits on.
pub const WAITING: i64 = DONE + 12 + INSET;
/// The gap between two boxes, whatever they are.
pub const APART: i64 = 40;
/// The room under a sent question's writing.
pub const BELOW: i64 = 55;
/// Where the progress mark sits below the top of a waiting sheet.
pub const DONE: i64 = LABEL + 64;
/// How far in from its left the step the question is on begins.
pub const BESIDE: i64 = 110;
/// The gap between an answer's text and its grey line.
pub const SPACE: i64 = 24;
/// The height of a grey line.
pub const LINE: i64 = 27;
/// Where a waiting sheet's grey line sits below its top.
const LABEL: i64 = INSET - 6;
/// How far apart the lines saying why a question failed are.
const STEP: i64 = 36;
/// The room beside them, for the button that sends it again.
const BUTTON: i64 = 260;
/// How many of them there are at most.
pub const LINES: usize = 5;

/* TYPE ALIASES */

/// A turn's frame: where its writing's space begins, and how wide and tall it
/// is.
pub type Frame = (GlyphID, geom::Point, (Sp, Sp));

/* ENUMERATIONS */

/// A sheet under a question, telling what its session does not say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sheet {
    /// It waits for its answer.
    Waiting {
        /// What follows the grey line naming the tier and effort asked.
        more: String,
        /// The step it is on.
        step: String,
    },
    /// It failed.
    Failed {
        /// Why.
        why: String,
    },
}

/// What a box on the ground is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inside {
    /// An answer's sheet.
    Answer {
        /// The highlights on its text.
        marks: Vec<(GlyphID, Highlight)>,
        /// Its grey line.
        label: String,
        /// Its reply turn.
        id: GlyphID,
        /// Its text laid out.
        flow: Laid,
    },
    /// A question's box.
    Question,
    /// An interactive bubble an answer left.
    Applet(Posed),
    /// The sheet a sent question waits on, a progress mark by its step.
    Waiting {
        /// The grey line naming the tier and effort asked, and how long ago.
        label: String,
        /// The step it is on.
        step: String,
    },
    /// The sheet under a question that failed.
    Failed {
        /// The grey lines saying why.
        why: Vec<String>,
    },
}

/* API STRUCTURES */

/// A session's turns, arranged: their boxes, from the top, those of the turns
/// that never change again kept for the next arrangement.
#[derive(Clone, Debug)]
pub struct Column {
    /// What of which space the person looks at, in which interactive bubble;
    /// any other shows the first there is.
    pub peek: Option<(GlyphID, Peek)>,
    /// Its boxes.
    pub bubbles: Vec<Bubble>,
    /// How things were as its interactive bubbles were laid out.
    pub things: Things,
    /// How large its answers' text is.
    pub size: Size,
    /// How wide it is.
    pub width: Sp,
    frozen: HashMap<GlyphID, Bubble>,
}

/// What a session is arranged with that it does not hold.
#[derive(Clone, Copy)]
pub struct Known<'a> {
    /// The sheet under a question, if there is something to tell.
    pub sheet: &'a dyn Fn(GlyphID) -> Option<Sheet>,
    /// How what its interactive bubbles are of is.
    pub things: &'a Things,
    /// Whether it is done with, as in a file: a question nobody answered
    /// closes under its writing too, one left blank is not shown, and none
    /// waits.
    pub done: bool,
}

/// A box on the ground, in document space, and what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bubble {
    /// The turn it is of; none for a sheet under one.
    pub turn: Option<GlyphID>,
    /// What it is.
    pub inside: Inside,
    /// Where it is.
    pub rect: Rect,
}

/// An answer's text as laid out once: the same as long as its reply is,
/// and equal only to itself.
#[derive(Clone, Debug)]
pub struct Laid(pub Arc<Flow>);

/// An interactive bubble, glyph `id`, laid out for how things are: the same
/// as long as it, those and the size of its text are, and equal only to
/// itself.
#[derive(Clone, Debug)]
pub struct Posed {
    /// It laid out.
    pub laid: Arc<laid::Laid>,
    /// Which glyph it is.
    pub id: GlyphID,
    /// The bubble.
    pub applet: Applet,
    things: Things,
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

impl PartialEq for Column {
    /// Whether the turns are arranged alike: what they have laid out follows
    /// from the document.
    fn eq(&self, other: &Self) -> bool {
        self.bubbles == other.bubbles
            && self.size == other.size
            && self.width == other.width
    }
}

impl Column {
    /// The turns of `doc`, arranged, if it is a session, its answers' text
    /// of `size`, reusing what `before`, the turns as arranged before, laid
    /// out.
    pub fn new(
        doc: &Doc,
        (size, before): (Size, Option<&Column>),
        known: Known,
    ) -> Option<Self> {
        let Some(Body::Session(Session { width })) = doc.body(GlyphID::ROOT)
        else {
            return None;
        };
        let width = *width;
        let px = |n: i64| n * width.0 / DESIGN;
        let peek = before.and_then(|before| before.peek);
        let before = before.filter(|before| before.size == size);
        let turns = doc.kids(GlyphID::ROOT);
        let boxed: Vec<Vec<Bubble>> = turns
            .iter()
            .map(|id| {
                let kept = before
                    .filter(|_| closed(doc, *id))
                    .and_then(|before| before.frozen.get(id));
                let mut boxes = match kept {
                    None => boxes(doc, (*id, known), (width, size), &px),
                    Some(bubble) => vec![bubble.remarked(doc)],
                };
                let alone = applets(doc, *id).nth(1).is_none();
                boxes.extend(applets(doc, *id).map(|(glyph, applet)| {
                    let own = Things {
                        peek: peek
                            .filter(|(id, _)| *id == glyph)
                            .map(|(_, peek)| peek)
                            .unwrap_or_default(),
                        alone,
                        ..known.things.of(applet)
                    };
                    let (posed, tall) =
                        pose((glyph, applet, own), (size, before));
                    let turn = (Inside::Applet(posed), Some(*id));
                    sized((width, px(tall)), turn)
                }));
                boxes
            })
            .collect();
        let frozen = turns
            .iter()
            .zip(&boxed)
            .filter(|(id, _)| closed(doc, **id))
            .filter_map(|(id, boxes)| Some((*id, boxes.first()?.clone())))
            .collect();
        let bubbles = boxed
            .into_iter()
            .flatten()
            .scan(None, |end: &mut Option<i64>, bubble| {
                let top = end.map_or(0, |end| end + px(APART));
                let bubble = bubble.down(top);
                *end = Some(bubble.rect.max.y.0);
                Some(bubble)
            })
            .collect();
        Some(Self {
            things: known.things.clone(),
            bubbles,
            frozen,
            width,
            peek,
            size,
        })
    }

    /// The frames of its turns, from the top, each around all the boxes that
    /// are of the turn.
    pub fn frames(&self) -> Vec<Frame> {
        let framed = self
            .bubbles
            .iter()
            .filter_map(|bubble| Some((bubble.turn?, bubble.rect)));
        framed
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
            .map(|(id, Rect { min, max })| {
                (id, min, (self.width, max.y - min.y))
            })
            .collect()
    }

    /// Where a part of an answer's laid out text, at `at` and `size` in
    /// its layout's pixels, lies in document space, set on `bubble`: in
    /// from its corner by the answer's margins, scaled with the session.
    /// Everything of an answer, and of an interactive bubble, is drawn,
    /// banded and touched through this.
    pub fn placed(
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

    /// The runs of the texts `bubble` holds that lead to documents: where each
    /// lies in document space, line by line, and where it leads.
    pub fn leads(&self, bubble: &Bubble) -> Vec<(Rect, DocID)> {
        bubble
            .flows()
            .into_iter()
            .flat_map(|(flow, at)| {
                flow.leads()
                    .into_iter()
                    .map(move |lead| (lead, at))
            })
            .map(|(lead, at)| (self.spanned(bubble, (&lead, at)), lead.doc))
            .collect()
    }

    /// Where `lead`, of a text that begins `from` the corner of what
    /// `bubble` holds, lies in document space, as tall as its line.
    pub fn spanned(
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

    /// The words of `flow`, set on the answer `bubble` holds: each one's
    /// box in document space, as tall as its line, and its characters in
    /// the answer's plain text.
    pub fn words<'a>(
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

    /// The highlights on the answer `bubble` holds, each as bands along
    /// its lines, each line's box in document space, with its glyph.
    pub fn bands(&self, bubble: &Bubble) -> Vec<(GlyphID, Highlight)> {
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
}

impl Bubble {
    /// The texts it holds: each laid out, and where it begins.
    pub fn flows(&self) -> Vec<(&Flow, (f32, f32))> {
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
    pub fn texts(&self, doc: &Doc) -> Vec<(&Flow, String)> {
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

    /// What it shows but its texts, each part where it would be among them:
    /// its grey lines, the step it is on, and the parts of its controls.
    pub fn looks(&self) -> Vec<(Look, laid::Frame)> {
        let line = |text: &str, color: u8, (x, y): (i64, i64)| {
            let wide = DESIGN - 2 * INSET - x;
            let frame = (x as f32, y as f32, wide as f32, LINE as f32);
            (
                Look::label(text, CAPTION, color, Align::Start),
                frame,
            )
        };
        let grey = |text: &str, y: i64| line(text, TEXT_SECONDARY, (0, y));
        let first = LABEL - ABOVE;
        match &self.inside {
            Inside::Answer { label, flow, .. } => {
                vec![grey(label, flow.0.height.ceil() as i64 + SPACE)]
            },
            Inside::Applet(posed) => posed
                .laid
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Look(look, frame) => Some((look.clone(), *frame)),
                    Item::Text(..) => None,
                })
                .collect(),
            Inside::Waiting { label, step } => {
                let at = (BESIDE, DONE + 6 - LINE / 2 - ABOVE);
                vec![grey(label, first), line(step, TEXT_PRIMARY, at)]
            },
            Inside::Failed { why } => why
                .iter()
                .zip(0..)
                .map(|(line, n)| grey(line, first + n * STEP))
                .collect(),
            Inside::Question => Vec::new(),
        }
    }

    /// The room above what it holds.
    pub(crate) fn above(&self) -> i64 {
        match &self.inside {
            Inside::Applet(posed) => card::margins(&posed.laid).0,
            _ => ABOVE,
        }
    }

    /// The bubble moved `by` down.
    fn down(self, by: i64) -> Self {
        let at = |p: geom::Point| geom::Point::new(p.x, Sp(p.y.0 + by));
        Bubble {
            rect: Rect {
                min: at(self.rect.min),
                max: at(self.rect.max),
            },
            ..self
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
}

/// The interactive bubbles `doc`, a session, holds.
pub fn left(doc: &Doc) -> impl Iterator<Item = &Applet> {
    doc.kids(GlyphID::ROOT)
        .iter()
        .flat_map(|turn| applets(doc, *turn))
        .map(|(_, applet)| applet)
}

/// The boxes turn `id` of `doc` shows as, `width` wide and at the top, sized
/// by `px`, with the sheet under it that `known` has, if any: a question sent
/// closes under its writing, whatever its cut; under one that failed, the
/// sheet saying why.
fn boxes(
    doc: &Doc,
    (id, known): (GlyphID, Known),
    (width, size): (Sp, Size),
    px: &impl Fn(i64) -> i64,
) -> Vec<Bubble> {
    let sized = |height, of| sized((width, height), of);
    let asked = |height| sized(height, (Inside::Question, Some(id)));
    let sent = || asked(lowest(doc, id) + px(BELOW));
    match (doc.turn(id), known.done) {
        (Some(Turn::Ask(Stage::Open | Stage::Cut(_))), false) => {
            let failed = (known.sheet)(id).and_then(|sheet| match sheet {
                Sheet::Failed { why } => Some(failed(&why)),
                Sheet::Waiting { .. } => None,
            });
            let (least, room) = match failed {
                Some(_) => (0, LITTLE),
                None => (OPEN, ROOM),
            };
            let need = lowest(doc, id) + px(room);
            let step = px(room).max(1);
            let steps = ((need - px(least)).max(0) + step - 1) / step;
            iter::once(asked(px(least) + steps * px(room)))
                .chain(failed.map(|(tall, why)| sized(px(tall), (why, None))))
                .collect()
        },
        (Some(Turn::Ask(Stage::Pending { cut, .. })), false) => {
            let waiting = waiting(cut.params.label(), (known.sheet)(id));
            vec![sent(), sized(px(WAITING), (waiting, None))]
        },
        (Some(Turn::Ask(Stage::Answered { .. })), _) => vec![sent()],
        (Some(Turn::Ask(_)), _) => match doc.kids(id) {
            [] => Vec::new(),
            _ => vec![sent()],
        },
        (Some(Turn::Reply { label, .. }), _) => {
            let flow = answer(doc, id)
                .map(|reply| set(reply, size))
                .unwrap_or_default();
            let text = flow.height.ceil() as i64;
            let height = px(ABOVE + text + SPACE + LINE + FOOT);
            let inside = Inside::Answer {
                marks: highlights(doc, id),
                flow: Laid(Arc::new(flow)),
                label: label.replace(DOTTED, ", "),
                id,
            };
            vec![sized(height, (inside, Some(id)))]
        },
        (None, _) => Vec::new(),
    }
}

/// A box `size` wide and tall, at the top, with what it is and the turn it is
/// of.
fn sized(
    (wide, tall): (Sp, i64),
    (inside, turn): (Inside, Option<GlyphID>),
) -> Bubble {
    Bubble {
        rect: Rect {
            max: geom::Point::new(wide, Sp(tall)),
            min: geom::Point::default(),
        },
        inside,
        turn,
    }
}

/// How tall the sheet saying `why` a question failed is, in the layout's
/// pixels, and what is on it.
fn failed(why: &str) -> (i64, Inside) {
    let room = DESIGN - 2 * INSET - BUTTON;
    let why = wrap(why, CAPTION, room as i32, LINES);
    let height = LABEL + why.len() as i64 * STEP + FOOT;
    (height.max(WAITING), Inside::Failed { why })
}

/// What is on the sheet a question waits on that `asked` a model tier and an
/// effort, with what `sheet` has to tell of it, if anything.
fn waiting(asked: String, sheet: Option<Sheet>) -> Inside {
    match sheet {
        Some(Sheet::Waiting { more, step }) => {
            let room = DESIGN - 2 * INSET - BESIDE;
            Inside::Waiting {
                step: wrap(&step, CAPTION, room as i32, 1).concat(),
                label: asked + &more,
            }
        },
        Some(Sheet::Failed { .. }) | None => Inside::Waiting {
            step: String::new(),
            label: asked,
        },
    }
}

/// Whether turn `id` of `doc` never changes again but for its highlights.
fn closed(doc: &Doc, id: GlyphID) -> bool {
    doc.turn(id)
        .is_some_and(Turn::closed)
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

/// Interactive bubble `id`, which is `applet`, those of it being as `things`
/// say, its text of `size`, with how tall its box is, in the layout's pixels:
/// as `before` laid it out, if nothing it follows from changed.
fn pose(
    (id, applet, things): (GlyphID, &Applet, Things),
    (size, before): (Size, Option<&Column>),
) -> (Posed, i64) {
    let kept = before
        .into_iter()
        .flat_map(|before| &before.bubbles)
        .find_map(|bubble| match &bubble.inside {
            Inside::Applet(posed) if posed.id == id => Some(posed),
            _ => None,
        })
        .filter(|posed| posed.applet == *applet && posed.things == things)
        .cloned();
    let posed = kept.unwrap_or_else(|| Posed {
        laid: Arc::new(applet::lay(
            applet,
            &things,
            (card::ROOM, em(size)),
        )),
        applet: applet.clone(),
        things,
        id,
    });
    let (above, foot) = card::margins(&posed.laid);
    let tall = above + posed.laid.height.ceil() as i64 + foot;
    (posed, tall)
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
pub fn answer(doc: &Doc, id: GlyphID) -> Option<&Reply> {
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

/// A new session, as wide as the panel: one turn, open to writing. Writing
/// is then as large in it as on a note.
pub fn blank() -> Doc {
    session::new(Scale::PANEL.sp(PANEL.0.into()))
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::edit::Edit;
    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Spot;
    use stepanova_core::glyph::Stroke;
    use stepanova_core::glyph::Tree;
    use stepanova_core::hash::Hash;
    use stepanova_core::session::Cut;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Params;
    use stepanova_core::session::Tier;

    /// `n` pixels of the layout, of a session as wide as that.
    fn px(n: i64) -> Sp {
        Scale::PANEL.sp(n)
    }

    /// A session as wide as the layout, written in 500 pixels down.
    fn written() -> Doc {
        let mut doc = session::new(px(DESIGN));
        let spot = Spot {
            at: geom::Point::new(px(100), px(500)),
            pressure: 0,
        };
        let brush = Brush {
            version: 1,
            min: Sp(1),
            max: Sp(1),
        };
        let paint = Paint { color: 0, tone: 0 };
        let stroke = Stroke::new(brush, paint, &[spot]).unwrap();
        let tree = Tree::leaf(GlyphID(2), Body::Stroke(stroke));
        doc.apply(&Edit::insert(GlyphID(1), 0, tree))
            .unwrap();
        doc
    }

    /// How tall the boxes of `doc` are, in the layout's pixels, and whether
    /// each is a question's.
    fn boxed(doc: &Doc, done: bool) -> Vec<(i64, bool)> {
        let known = Known {
            things: &Things::default(),
            sheet: &|_| None,
            done,
        };
        let column = Column::new(doc, (Size::Medium, None), known).unwrap();
        column
            .bubbles
            .iter()
            .map(|Bubble { rect, inside, .. }| {
                let tall = (rect.max.y - rect.min.y).0 * DESIGN;
                let wide = column.width.0;
                (
                    (tall + wide / 2) / wide,
                    *inside == Inside::Question,
                )
            })
            .collect()
    }

    #[test]
    fn a_session_done_with_shows_what_is_written_and_no_room_for_more() {
        let blank = session::new(px(DESIGN));
        assert_eq!(boxed(&blank, false), [(OPEN, true)]);
        assert_eq!(boxed(&blank, true), [], "nothing was asked");
        let mut doc = written();
        assert_eq!(boxed(&doc, false), [(OPEN, true)]);
        let closed = (500 + BELOW, true);
        assert_eq!(boxed(&doc, true), [closed], "under its writing");
        let cut = Cut {
            line: Vec::new(),
            params: Params {
                effort: Effort::Medium,
                tier: Tier::Balanced,
            },
        };
        [
            Stage::Cut(cut.clone()),
            Stage::Pending {
                version: Hash::of(b"version"),
                ticket: Hash::of(b"ticket"),
                cut,
            },
        ]
        .into_iter()
        .for_each(|stage| {
            let body = Body::Turn(Box::new(Turn::Ask(stage)));
            doc.apply(&Edit::Set {
                id: GlyphID(1),
                body,
            })
            .unwrap();
        });
        assert_eq!(boxed(&doc, false), [closed, (WAITING, false)]);
        assert_eq!(boxed(&doc, true), [closed], "nothing waits");
    }
}
