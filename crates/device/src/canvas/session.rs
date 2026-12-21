//! # Session Module
//!
//! An AI session on the desk, as in the session design: its turns in a
//! column of boxes on the ground. A question's box is outlined; while it
//! takes writing it reaches well below the writing, growing a screen at a
//! time, and once sent it closes just under its cut, or under its writing
//! if any is lower. An answer's box, and
//! the sheet a sent question waits on, have no outline; the sheet shows
//! the grey line naming the model tier and effort asked, over a progress
//! mark. A question's cut is drawn where it was drawn, as a black line.
//! Everything scales with the view. Each turn is a
//! frame whose writing is in its own space. Sizes follow the session's
//! width, so a session looks the same whatever width it was made at.

use std::sync::Arc;

use stepanova_core::edit::Edit;
use stepanova_core::geom;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Scale;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::session;
use stepanova_core::session::Session;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_core::wire::JobState;

use crate::canvas::layout::Layout;
use crate::store::backup::Asked;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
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

/* API STRUCTURES */

/// A session's turns, arranged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Turns {
    bubbles: Vec<Bubble>,
    layout: Arc<Layout>,
    width: Sp,
}

/* STRUCTURES */

/// A box on the ground, in document space: outlined if it is a
/// question's, with its cut, if any, and its grey line, over a progress
/// mark if it waits.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Bubble {
    line: Option<String>,
    cut: Vec<geom::Point>,
    waits: bool,
    rect: Rect,
    ring: bool,
}

/* IMPLEMENTATIONS */

impl Turns {
    /// The turns of `doc`, arranged, if it is a session.
    pub(crate) fn new(doc: &Doc) -> Option<Self> {
        let Some(Body::Session(Session { width })) = doc.body(GlyphID::ROOT)
        else {
            return None;
        };
        let width = *width;
        let px = |n: i64| n * width.0 / DESIGN;
        let placed: Vec<(Option<GlyphID>, Bubble)> = doc
            .kids(GlyphID::ROOT)
            .iter()
            .flat_map(|id| boxes(doc, *id, width, &px))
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
            layout: Arc::new(Layout::new(frames)),
            width,
        })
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
    /// strip as `view` shows them.
    pub(crate) fn paint(&self, view: &Viewport, strip: &mut Strip) {
        let mut scene = Scene::new();
        scene.push((), strip.area, Look::fill(GROUND, 0.0));
        self.bubbles
            .iter()
            .for_each(|bubble| {
                let area = area(view, bubble.rect);
                scene.push((), area, Look::fill(PAPER, RADIUS_L));
                if bubble.ring {
                    let ring =
                        Look::ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_L);
                    scene.push((), area, ring);
                }
            });
        self.bubbles
            .iter()
            .for_each(|bubble| self.mark(bubble, view, &mut scene));
        strip.draw(&scene);
        let px = &mut strip.pixels();
        self.bubbles
            .iter()
            .flat_map(|bubble| bubble.cut.windows(2))
            .for_each(|pair| {
                let (a, b) = (view.px(pair[0]), view.px(pair[1]));
                px.segment((a, CUT), (b, CUT), Op::Set(BLACK), &[]);
            });
    }
}

impl Turns {
    /// Adds the grey line of `bubble`, and its progress mark if it waits,
    /// as `view` shows them, as in the design: set in from its corner.
    fn mark(&self, bubble: &Bubble, view: &Viewport, scene: &mut Scene<()>) {
        let scale = |n: i64| view.length(Sp(n * self.width.0 / DESIGN));
        let (x, y) = {
            let corner = view.px(bubble.rect.min);
            (corner.x + scale(INSET), corner.y)
        };
        if let Some(line) = &bubble.line {
            let kind =
                Type::new(CAPTION.size * scale(1000) as f32 / 1000.0, 400.0);
            let w = view.length(Sp(bubble.rect.max.x.0 - bubble.rect.min.x.0));
            let area =
                Area::sized(x, y + scale(40), w - 2 * scale(INSET), scale(27));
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
/// cutoff, sent from version `head` of document `id` by journal record
/// `seq`: the question, and the edit marking its turn waiting for it.
pub(crate) fn sent(
    doc: &Doc,
    id: DocID,
    head: &Hash,
    seq: u64,
) -> Option<(Asked, Edit)> {
    let turn = *doc.kids(GlyphID::ROOT).last()?;
    let ticket = session::ticket(id, head, turn, seq);
    let edit = session::pend(doc, turn, ticket)?;
    Some((
        Asked {
            ticket,
            turn,
            doc: id,
        },
        edit,
    ))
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
    width: Sp,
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
            vec![(Some(id), bubble(sent(&cut.line), &cut.line, true))]
        },
        Some(Turn::Ask(Stage::Cut(cut))) => {
            vec![(Some(id), bubble(open(&cut.line), &cut.line, true))]
        },
        Some(Turn::Ask(Stage::Open)) => {
            vec![(Some(id), bubble(open(&[]), &[], true))]
        },
        Some(Turn::Reply { label }) => {
            let reply = Bubble {
                line: Some(label.clone()),
                ..bubble(px(WAITING), &[], false)
            };
            vec![(Some(id), reply)]
        },
        None => Vec::new(),
    }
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

    use stepanova_core::session::Cut;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Params;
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
        let turns = Turns::new(&blank()).unwrap();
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
        let turns = Turns::new(&doc).unwrap();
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
        let turns = Turns::new(&pending).unwrap();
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
    fn an_open_turn_takes_writing_in_its_own_space() {
        let doc = blank();
        let turns = Turns::new(&doc).unwrap();
        let mut note = Note::open(doc, Some(turns.shared()));
        assert!(note.add(stroke(200)).is_some());
        assert_eq!(note.doc().kids(GlyphID(1)).len(), 1);
        assert_eq!(note.edits(), 1);
    }
}
