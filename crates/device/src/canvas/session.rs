//! # Session Module
//!
//! An AI session on the desk, as in the session design: its turns in the
//! column [`stepanova_ui::column`] lays out, painted, written in and tapped.
//! The sheet a sent question waits on shows the grey line naming the model
//! tier and effort asked, and how long ago, over a progress mark and the step
//! the agent is on. An answer's formulas and drawings are painted once they
//! are read. What makes a stroke a cutoff, rather than writing, is decided
//! here too; none is ever drawn. Everything scales with the view.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use stepanova_core::geom;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Highlight;
use stepanova_core::glyph::Stroke;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::path::Span;
use stepanova_core::profile::Size;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Inline;
use stepanova_core::session::PLAIN;
use stepanova_core::session::Params;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_draw::drawing::Drawing;
use stepanova_ui::bubble::applet::Choice;
use stepanova_ui::bubble::card::ABOVE;
use stepanova_ui::bubble::card::INSET;
use stepanova_ui::bubble::fold::Peek;
use stepanova_ui::bubble::laid;
use stepanova_ui::bubble::things::Things;
use stepanova_ui::column;
use stepanova_ui::column::BESIDE;
use stepanova_ui::column::Bubble;
use stepanova_ui::column::Column;
use stepanova_ui::column::DESIGN;
use stepanova_ui::column::DONE;
use stepanova_ui::column::Inside;
use stepanova_ui::column::Sheet;
use stepanova_ui::column::answer;
use stepanova_ui::flow::Flow;
use stepanova_ui::flow::Mark;
use stepanova_ui::flow::em;
use stepanova_ui::flow::flow;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::PANEL;
use stepanova_ui::geom::Point;
use stepanova_ui::ink::Shape;
use stepanova_ui::paint::Class;
use stepanova_ui::paint::Strip;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::GROUND;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::ICON_MUTED;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::PAPER;
use stepanova_ui::token::RADIUS_L;
use stepanova_ui::token::STROKE_DEFAULT;
use stepanova_ui::token::TEXT_DISABLED;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::viewport::Viewport;
use tiny_skia::Pixmap;

use crate::canvas::focus::Focus;
use crate::canvas::layout::Layout;
use crate::canvas::pages::level;
use crate::canvas::preview;
use crate::os::clock::instant;
use crate::ports::Goal;
use crate::ports::Ports;

/* CONSTANTS */

/// The progress mark's dots, darkest first: at each beat every dot takes the
/// shade of the one before it, so the darkest goes round.
const DOTS: [u8; 3] = [ICON_DEFAULT, ICON_MUTED, TEXT_DISABLED];
const BEAT: Duration = Duration::from_secs(1);
/// How many seconds what is said of a waiting question stays the same.
const TICK: u64 = 10;
/// How thick the line under words that lead to a document is, in pixels.
const UNDER: i32 = 2;

/* TYPE ALIASES */

/// What the device has heard of a session's questions that the session
/// does not say, by turn.
pub(crate) type Heard = BTreeMap<GlyphID, Told>;

/// What a session is arranged with that it does not hold: what is heard of
/// its questions, and how what its interactive bubbles are of is.
pub(crate) type Known<'a> = (&'a Heard, &'a Things);

/* API STRUCTURES */

/// A session's turns, arranged, with the figures read so far, where the
/// person is among them, and how often the progress mark moved, with when it
/// last did.
#[derive(Clone, Debug)]
pub(crate) struct Turns {
    figures: HashMap<Hash, Option<Arc<Drawing>>>,
    layout: Arc<Layout>,
    beat: (usize, Instant),
    column: Column,
    focus: Focus,
}

/* ENUMERATIONS */

/// What the device has heard of a question that its session does not say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Told {
    /// It failed, saying why, asked with these parameters: told while its
    /// turn is as it was when it failed, whatever is written in it since.
    Failed {
        params: Params,
        why: String,
        turn: Turn,
    },
    /// The server works on it: told while its turn waits under its ticket.
    Doing(Progress),
    /// The version it was sent from is not yet on the server: told while
    /// its turn waits under this ticket.
    Unbacked(Hash),
}

/* STRUCTURES */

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

/* IMPLEMENTATIONS */

impl PartialEq for Turns {
    /// Whether the turns are arranged alike: what they have read follows from
    /// the document.
    fn eq(&self, other: &Self) -> bool {
        self.column == other.column && self.layout == other.layout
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
        let sheet = |id| {
            heard
                .get(&id)
                .filter(|told| told.holds(doc, id))
                .map(Told::sheet)
        };
        let known = column::Known {
            sheet: &sheet,
            done: false,
            things,
        };
        let laid = (size, before.map(|before| &before.column));
        let column = Column::new(doc, laid, known)?;
        Some(Self {
            figures: before
                .map(|before| before.figures.clone())
                .unwrap_or_default(),
            beat: before.map_or((0, instant()), |before| before.beat),
            focus: before
                .map(|before| before.focus)
                .unwrap_or_default(),
            layout: Arc::new(Layout::new(column.frames())),
            column,
        })
    }

    /// How large its answers' text is.
    pub(crate) fn size(&self) -> Size {
        self.column.size
    }

    /// Has interactive bubble `id` show `peek` from when they are arranged
    /// next.
    pub(crate) fn peek(&mut self, id: GlyphID, peek: Peek) {
        self.column.peek = Some((id, peek));
    }

    /// The turns of `doc`, another version of the same session, arranged
    /// with nothing heard of its questions.
    pub(crate) fn again(&self, doc: &Doc) -> Option<Self> {
        let known = (&Heard::new(), &self.column.things);
        Turns::new(doc, (self.size(), Some(self)), known)
    }

    /// Reads the answers' figures not read yet.
    pub(crate) fn develop(&mut self, ports: &Ports) {
        let missing: Vec<Hash> = self
            .column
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
            a.column
                .bubbles
                .iter()
                .filter(|bubble| !b.column.bubbles.contains(bubble))
                .map(|bubble| area(view, bubble.rect))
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
            .for_each(|bubble| self.show(bubble, view, &mut scene));
        strip.draw(&scene);
        let px = &mut strip.pixels();
        seen.iter()
            .flat_map(|bubble| self.column.bands(bubble))
            .for_each(|(_, band)| Shape::bands(&band, view).paint(px));
    }
}

impl Turns {
    /// Where `view` shows the text of the sheets under questions that failed,
    /// as wide as that may be and as high as the sheet.
    pub(crate) fn failed(&self, view: &Viewport) -> Vec<Area> {
        let inset = Sp(INSET * self.column.width.0 / DESIGN);
        let text = |Rect { min, max }: Rect| Rect {
            min: geom::Point::new(Sp(min.x.0 + inset.0), min.y),
            max: geom::Point::new(Sp(max.x.0 - inset.0), max.y),
        };
        self.column
            .bubbles
            .iter()
            .filter(|bubble| matches!(bubble.inside, Inside::Failed { .. }))
            .map(|bubble| area(view, text(bubble.rect)))
            .collect()
    }

    /// Where `view` shows the sheet the last question waits on, or the one
    /// saying why it failed, if there is either.
    pub(crate) fn told(&self, view: &Viewport) -> Option<Area> {
        self.column
            .bubbles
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
        let now = instant();
        self.beats(view, screen)
            .filter(|due| *due <= now)?;
        self.beat = (self.beat.0 + 1, now);
        self.dots(view)
    }

    /// Where `view` shows the progress mark of the question waiting, if one
    /// is.
    fn dots(&self, view: &Viewport) -> Option<Area> {
        let sheet = self
            .column
            .bubbles
            .iter()
            .find(|bubble| matches!(bubble.inside, Inside::Waiting { .. }))?;
        let (at, size) = ((0, DONE - 4 - ABOVE), (BESIDE - 8, 20));
        Some(self.spot(sheet, view, at, size))
    }

    /// Where `view` shows what is at `at`, and of `size`, in `bubble`, in
    /// pixels of its layout.
    fn spot(
        &self,
        bubble: &Bubble,
        view: &Viewport,
        at: (i64, i64),
        size: (i64, i64),
    ) -> Area {
        let [at, size] = [at, size].map(|(x, y)| (x as f32, y as f32));
        area(
            view,
            self.column
                .placed(bubble, at, size),
        )
    }

    /// The boxes `view` shows meeting `part` of the screen.
    fn seen(&self, view: &Viewport, part: Area) -> Vec<&Bubble> {
        self.column
            .bubbles
            .iter()
            .filter(|bubble| area(view, bubble.rect).meets(part))
            .collect()
    }

    /// Adds the progress mark of `bubble`, if it waits, as `view` shows it.
    fn mark(&self, bubble: &Bubble, view: &Viewport, scene: &mut Scene<()>) {
        let waits = matches!(bubble.inside, Inside::Waiting { .. });
        DOTS.iter()
            .cycle()
            .skip(DOTS.len() - self.beat.0 % DOTS.len())
            .take(DOTS.len())
            .zip(0..)
            .filter(|_| waits)
            .for_each(|(color, n)| {
                let at = (4 + 35 * n, DONE - ABOVE);
                let area = self.spot(bubble, view, at, (12, 12));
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
        self.column
            .bubbles
            .iter()
            .filter_map(|bubble| {
                let Inside::Answer { id, flow, .. } = &bubble.inside else {
                    return None;
                };
                let (id, flow) = (*id, &flow.0);
                let words: Vec<(Rect, (u32, u32))> = self
                    .column
                    .words(bubble, flow)
                    .collect();
                let lines: Vec<(&Rect, Sp)> = words
                    .iter()
                    .map(|(rect, _)| (rect, rect.min.y))
                    .collect();
                let on = |at: &geom::Point| {
                    lines
                        .iter()
                        .find(|(rect, _)| rect.holds(*at))
                        .map(|(_, line)| *line)
                };
                let spots = level(spots.clone(), &lines, on);
                let hit = |rect: &Rect| {
                    spots
                        .iter()
                        .any(|at| rect.holds(*at))
                };
                let hits: Vec<(u32, u32)> = words
                    .iter()
                    .filter(|(rect, _)| hit(rect))
                    .map(|(_, chars)| *chars)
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
                let span = Span::of(&plain, from..to, PLAIN);
                let paint = stroke.paint;
                Some((id, Highlight { span, paint }))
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
        self.column
            .bubbles
            .iter()
            .flat_map(|bubble| self.column.bands(bubble))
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
        self.column
            .bubbles
            .iter()
            .flat_map(|bubble| self.column.bands(bubble))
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
            .column
            .bubbles
            .iter()
            .find(|bubble| match bubble.inside {
                Inside::Answer { id: turn, .. } => turn == id,
                _ => false,
            })?;
        let (view, (w, h)) = preview::around(region, view)?;
        let mut strip = Strip::new(Area::sized(0, 0, w, h), Class::Page);
        let mut scene = Scene::new();
        self.show(bubble, &view, &mut scene);
        strip.draw(&scene);
        let px = &mut strip.pixels();
        self.column
            .bands(bubble)
            .into_iter()
            .for_each(|(_, band)| Shape::bands(&band, &view).paint(px));
        strip.picture()
    }

    /// The runs of the answers' text that lead to documents: where each
    /// lies in document space, line by line, and where it leads.
    pub(crate) fn leads(&self) -> Vec<(Rect, Goal)> {
        self.column
            .bubbles
            .iter()
            .flat_map(|bubble| self.column.leads(bubble))
            .map(|(rect, doc)| (rect, Goal::Doc(doc)))
            .collect()
    }

    /// Where a tap chooses which state of a control of which interactive
    /// bubble, in document space.
    pub(crate) fn choices(&self) -> Vec<(Rect, (GlyphID, Choice))> {
        self.taps(|laid| &laid.spots)
    }

    /// Where a tap shows what of which space, in which interactive bubble, in
    /// document space.
    pub(crate) fn peeks(&self) -> Vec<(Rect, (GlyphID, Peek))> {
        self.taps(|laid| &laid.peeks)
    }

    /// Where a tap does what in which interactive bubble, of what `of` says
    /// one as laid out has of them, in document space.
    fn taps<T: Copy>(
        &self,
        of: fn(&laid::Laid) -> &Vec<(laid::Frame, T)>,
    ) -> Vec<(Rect, (GlyphID, T))> {
        self.column
            .bubbles
            .iter()
            .filter_map(|bubble| match &bubble.inside {
                Inside::Applet(posed) => Some((bubble, posed)),
                _ => None,
            })
            .flat_map(|(bubble, posed)| {
                of(&posed.laid)
                    .iter()
                    .map(|((x, y, wide, tall), does)| {
                        let size = (*wide, *tall);
                        let rect = self
                            .column
                            .placed(bubble, (*x, *y), size);
                        (rect, (posed.id, *does))
                    })
            })
            .collect()
    }

    /// What the answers, those of `doc`, call the document `to` where they
    /// first lead to it: its title.
    pub(crate) fn named(&self, to: DocID, doc: &Doc) -> Option<String> {
        self.column
            .bubbles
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

    /// Adds all `bubble` shows as `view` shows it: each part where
    /// [`Column::placed`] puts it, scaled with the view.
    fn show(&self, bubble: &Bubble, view: &Viewport, scene: &mut Scene<()>) {
        self.mark(bubble, view, scene);
        bubble
            .flows()
            .into_iter()
            .for_each(|text| self.write(bubble, text, view, scene));
        let scale = self.scale(view);
        bubble
            .looks()
            .into_iter()
            .for_each(|(look, (x, y, wide, tall))| {
                let rect = self
                    .column
                    .placed(bubble, (x, y), (wide, tall));
                let look = look.scaled(scale);
                scene.push((), area(view, rect), look);
            });
    }

    /// How many screen pixels `view` shows a pixel of the layout as.
    fn scale(&self, view: &Viewport) -> f32 {
        let many = 10_000;
        let shown = view.length(Sp(many * self.column.width.0 / DESIGN));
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
        let at = |(x, y): (f32, f32)| {
            let at = (from.0 + x, from.1 + y);
            let rect = self
                .column
                .placed(bubble, at, (0.0, 0.0));
            let Point { x, y } = view.px(rect.min);
            (x, y)
        };
        let figure = |object| self.figures.get(&object)?.clone();
        flow.looks(self.scale(view), at, figure)
            .for_each(|(area, look)| scene.push((), area, look));
        flow.leads()
            .iter()
            .map(|lead| {
                self.column
                    .spanned(bubble, (lead, from))
            })
            .filter_map(|rect| area(view, rect).bounds())
            .for_each(|(x, _, right, foot)| {
                let under = Area::sized(x, foot, right - x, UNDER);
                scene.push((), under, Look::fill(TEXT_SECONDARY, 0.0));
            });
    }
}

impl Told {
    /// That question turn `id` of `doc`, asked with `params`, failed, saying
    /// `why`, as the turn stands; nothing if `doc` has no such turn.
    pub(crate) fn failed(
        (why, params): (String, Params),
        doc: &Doc,
        id: GlyphID,
    ) -> Option<Self> {
        Some(Told::Failed {
            turn: doc.turn(id)?.clone(),
            params,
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
            progress.tick(instant());
        }
    }

    /// The sheet that says so, under its question.
    fn sheet(&self) -> Sheet {
        match self {
            Told::Failed { why, .. } => Sheet::Failed { why: why.clone() },
            Told::Doing(Progress { secs, step, .. }) => Sheet::Waiting {
                more: spell(*secs),
                step: step.clone(),
            },
            Told::Unbacked(_) => Sheet::Waiting {
                step: "Waiting to back up".into(),
                more: String::new(),
            },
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
        let now = instant();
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

/// `text` as an answer's of `size` shows it on the tablet held upright, set
/// `width` pixels wide.
pub(crate) fn sample(text: &str, size: Size, width: i32) -> Flow {
    let shown = PANEL.0 as f32 / DESIGN as f32;
    let blocks = [Block::Para(vec![Inline::Text(text.into())])];
    flow(&blocks, width as f32, em(size) * shown)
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

    use std::collections::BTreeSet;

    use stepanova_core::applet::Applet;
    use stepanova_core::applet::Control;
    use stepanova_core::applet::Look as Kind;
    use stepanova_core::applet::Part;
    use stepanova_core::applet::State;
    use stepanova_core::applet::Value;

    /// How near the eraser what it takes lies.
    const REACH: i32 = 22;

    use stepanova_core::edit::Edit;
    use stepanova_core::geom::Scale;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Spot;
    use stepanova_core::glyph::Tree;
    use stepanova_core::session;
    use stepanova_core::session::Params;

    use stepanova_core::richtext::Block;
    use stepanova_core::richtext::Figure;
    use stepanova_core::richtext::Inline;
    use stepanova_core::session::Answer;

    use stepanova_core::session::Cut;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Reply;
    use stepanova_core::session::Tier;

    use crate::canvas::note::Note;
    use stepanova_core::color::Color;
    use stepanova_core::pack::saying;
    use stepanova_draw::drawing::Shape;
    use stepanova_draw::drawing::path;
    use stepanova_ui::bubble::card::FOOT;
    use stepanova_ui::column::APART;
    use stepanova_ui::column::BELOW;
    use stepanova_ui::column::LINE;
    use stepanova_ui::column::LINES;
    use stepanova_ui::column::LITTLE;
    use stepanova_ui::column::OPEN;
    use stepanova_ui::column::ROOM;
    use stepanova_ui::column::SPACE;
    use stepanova_ui::column::WAITING;
    use stepanova_ui::column::blank;
    use stepanova_ui::flow;
    use stepanova_ui::ink::Ink;
    use stepanova_ui::ink::Mark;
    use stepanova_ui::ink::Width;
    use tiny_skia::FillRule;

    /// `n` pixels at 100 % zoom, in sp.
    fn px(n: i64) -> Sp {
        Scale::PANEL.sp(n)
    }

    /// A session with a stroke on its first turn, ending 500 pixels down,
    /// the turn then moved through `stages`.
    fn staged(stages: Vec<Stage>) -> Doc {
        let mut doc = blank();
        doc.apply(&Edit::insert(
            GlyphID(1),
            0,
            Tree::leaf(GlyphID(2), Body::Stroke(stroke(490))),
        ))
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
            ..saying("")
        };
        let mut doc = pending.clone();
        let edit = session::answer(&doc, &Hash::of(b"ticket"), answer);
        doc.apply(&edit.unwrap()).unwrap();
        doc
    }

    fn words(text: &str) -> Part {
        Part::Text(vec![Block::Para(vec![Inline::Text(text.into())])])
    }

    /// A control whose states are called by their numbers.
    fn control(look: Kind, states: Vec<Vec<Value>>) -> Control {
        Control {
            label: "Control".into(),
            states: (0..)
                .zip(states)
                .map(|(n, says): (u32, _)| State {
                    label: n.to_string(),
                    says,
                })
                .collect(),
            look,
        }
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
        doc.apply(&Edit::insert(
            reply,
            doc.kids(reply).len() as u32,
            Tree::leaf(id, Body::Applet(Box::new(applet))),
        ))
        .unwrap();
        (doc, id)
    }

    /// Where `turns`' boxes sit on a Paper Pro's screen as they open: the
    /// top and foot of each, and whether it is a question's.
    fn shown(turns: &Turns) -> Vec<(i32, i32, bool)> {
        let view = turns.clone().fit(1620);
        turns
            .column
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
            .px(turns.column.bubbles[0].rect.max)
            .x;
        assert_eq!(right, 1620, "no ground beside it");
        assert_eq!(view.zoom(), 100, "writing as large as on a note");
    }

    #[test]
    fn a_turn_grows_a_screen_at_a_time_as_writing_nears_its_foot() {
        let mut doc = blank();
        let low = Tree::leaf(GlyphID(2), Body::Stroke(stroke(1400)));
        doc.apply(&Edit::insert(GlyphID(1), 0, low))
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
        let sheet = area(&view, turns.column.bubbles[1].rect);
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
            let view =
                Viewport::fit(turns.column.width, PANEL.0, Point::new(0, 0));
            let mut strip = Strip::new(screen, Class::Page);
            turns.paint(&view, &mut strip);
            turns
                .column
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
        let view = Viewport::fit(turns.column.width, PANEL.0, Point::new(0, 0));
        let screen = Area::new(0, 0, PANEL.0, PANEL.1);
        let shades = |turns: &Turns| -> Vec<u8> {
            let mut scene = Scene::new();
            turns.mark(&turns.column.bubbles[1], &view, &mut scene);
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
            match &turns.column.bubbles[1].inside {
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
        let failed = Told::failed(
            (why.into(), Params::default()),
            &returned,
            GlyphID(1),
        );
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
                    scaled(foot + APART),
                    scaled(foot + APART + WAITING),
                    false
                )
            ],
            "a sheet under the question, as one waiting"
        );
        let said = &turns.column.bubbles[1].inside;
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
        assert_eq!(changed.column.bubbles.len(), 2, "still told");
    }

    #[test]
    fn a_long_reason_a_question_failed_is_told_on_several_lines() {
        let doc = staged(vec![Stage::Cut(cut(556))]);
        let sheet = |why: &str| {
            let failed =
                Told::failed((why.into(), Params::default()), &doc, GlyphID(1));
            let heard = Heard::from([(GlyphID(1), failed.unwrap())]);
            let turns = Turns::new(
                &doc,
                (Size::Medium, None),
                (&heard, &Things::default()),
            )
            .unwrap();
            let bubble = turns.column.bubbles[1].clone();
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
        let sheet = BELOW + APART;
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
        let sheet = &turns.column.bubbles[1];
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
        assert_eq!(&again.column.bubbles[1], sheet, "laid out once");
        let sized = |size| {
            let turns = Turns::new(
                &doc,
                (size, Some(&turns)),
                (&Heard::new(), &Things::default()),
            );
            held(&turns.unwrap().column.bubbles[1])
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
                let (_, flow) = held(&turns.column.bubbles[1]);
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
        let view = Viewport::fit(turns.column.width, 1620, Point::new(0, 0))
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
    fn a_highlighter_aslant_along_a_line_of_an_answer_marks_it_alone() {
        let words = "Cover the set with open intervals. ".repeat(12);
        let doc = answered(&pending(), words.trim());
        let turns = drawn(&doc);
        let sheet = &turns.column.bubbles[1];
        let (_, flow) = held(sheet);
        let words: Vec<(Rect, (u32, u32))> = turns
            .column
            .words(sheet, flow)
            .collect();
        let lines: Vec<&[(Rect, (u32, u32))]> = words
            .chunk_by(|(one, _), (next, _)| one.min.y == next.min.y)
            .collect();
        let (from, to) = (lines[1][0], *lines[1].last().unwrap());
        let tall = from.0.max.y.0 - from.0.min.y.0;
        let brush = Brush {
            version: 1,
            min: Sp(1 << 16),
            max: Sp(2 << 16),
        };
        let paint = Paint { tone: 1, color: 0 };
        [-14, -12, 0, 12, 14]
            .into_iter()
            .for_each(|lean| {
                let along: Vec<Spot> = (0..=40)
                    .map(|n| {
                        let x = (to.0.max.x.0 - from.0.min.x.0) * n / 40;
                        let y = tall / 2 + tall * lean * (n - 20) / 400;
                        let (x, y) = (from.0.min.x.0 + x, from.0.min.y.0 + y);
                        Spot {
                            at: geom::Point::new(Sp(x), Sp(y)),
                            pressure: 30_000,
                        }
                    })
                    .collect();
                let stroke = Stroke::new(brush, paint, &along).unwrap();
                let marks = turns.highlight(&stroke, &doc);
                let spans: Vec<(u32, u32)> = marks
                    .iter()
                    .map(|(_, mark)| (mark.span.from, mark.span.to))
                    .collect();
                assert_eq!(spans, [(from.1.0, to.1.1)], "leaning {lean}");
            });
    }

    #[test]
    fn a_highlighter_across_an_answer_marks_its_words() {
        let mut doc = answered(&pending(), "Cover the set with intervals.");
        let turns = drawn(&doc);
        let sheet = &turns.column.bubbles[1];
        let (id, flow) = held(sheet);
        let (first, _) = turns
            .column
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
        doc.apply(&Edit::insert(id, at, tree))
            .expect("a reply takes it");
        let marked = drawn(&doc);
        let bands = marked
            .column
            .bands(&marked.column.bubbles[1]);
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
        let (sheet, open) = (
            &marked.column.bubbles[1],
            &marked.column.bubbles[2],
        );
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
        assert_eq!(
            turns.column.bubbles.len(),
            without.column.bubbles.len() + 1
        );
        let at = turns
            .column
            .bubbles
            .iter()
            .position(|b| matches!(b.inside, Inside::Applet(_)))
            .unwrap();
        let (answer, bubble) = (
            &turns.column.bubbles[at - 1],
            &turns.column.bubbles[at],
        );
        assert!(matches!(answer.inside, Inside::Answer { .. }));
        assert_eq!(bubble.rect.min.x, answer.rect.min.x);
        assert_eq!(bubble.rect.max.x, answer.rect.max.x);
        let gaps: BTreeSet<i64> = turns
            .column
            .bubbles
            .windows(2)
            .map(|pair| pair[1].rect.min.y.0 - pair[0].rect.max.y.0)
            .collect();
        assert!(
            turns.column.bubbles.len() > 3,
            "a question after it too"
        );
        assert!(gaps.len() == 1 && gaps.iter().all(|gap| *gap > 0));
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
                .column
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
            .column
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
