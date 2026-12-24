//! # Screen Module
//!
//! The panel's own loop, on the main thread, where the vendor engine lives.
//! Pen samples arrive here before anywhere else and are inked at once, so
//! writing never waits for the app. Samples and the app's commands share one
//! channel, so each is handled in the order it arrived and the loop sleeps
//! until something comes, waking early only to flush wet ink or, slowly, to
//! let the vendor engine run. A contact that lands on chrome is a tap
//! instead, and wet ink never enters chrome. A finished stroke stays painted
//! over every strip until the app confirms it holds it. Strips are copied in
//! and refreshed with the waveform their class and pixels call for. On exit
//! the screen reports the software part of ink latency: pen event to refresh
//! submission.

use std::iter;
use std::mem;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::time::Duration;
use std::time::Instant;

use stepanova_core::glyph::Stroke;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::Facing;
use stepanova_ui::geom::PANEL;
use stepanova_ui::geom::Point;
use stepanova_ui::ink::Ink;
use stepanova_ui::ink::Nib;
use stepanova_ui::paint::Class;
use stepanova_ui::paint::Strip;
use stepanova_ui::pixels::BLACK;
use stepanova_ui::pixels::Palette;
use stepanova_ui::pixels::Pixels;
use stepanova_ui::pixels::WHITE;
use stepanova_ui::snap;
use stepanova_ui::snap::Exact;

use crate::os::display::Content;
use crate::os::display::Display;
use crate::os::display::Mode;
use crate::os::input::Sample;
use crate::os::log::say;
use crate::os::takeover::Takeover;
use crate::ports::Cmd;
use crate::ports::Cue;
use crate::ports::Input;
use crate::ports::Leaf;
use crate::ports::Outline;
use crate::ports::Pen;
use crate::ports::Report;

/* CONSTANTS */

const FLUSH: Duration = Duration::from_millis(8);
/// How often the pen says where it is, while something goes with it.
const PLACE: Duration = Duration::from_millis(40);
const IDLE: Duration = Duration::from_millis(50);
const LATENCIES: usize = 100_000;
const THRESHOLD: i32 = 40;
/// How long the pen rests at the end of a stroke to snap it to a shape:
/// longer than a hand pauses while it writes.
const SNAP: Duration = Duration::from_millis(750);
/// How far the pen may wander, in pixels, and still count as resting.
const STILL: f64 = 8.0;
/// The least a shape's longer side may be, in pixels: some two
/// centimetres, more than letters are, however near the page is seen.
const LEAST: i32 = 170;
/// How thick a landing outline is, in pixels.
const EDGE: i32 = 2;
/// How thick the marks that say what will fill the screen are.
const BOLD: i32 = 4;
/// How long the marks at its corners are.
const ARM: i32 = 72;
/// How long its dashes are, and from one to the next: faint, so that little
/// of it is left where it was.
const DASH: (i32, i32) = (6, 18);

/* ENUMERATIONS */

/// What the pen's current contact with the panel is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Contact {
    /// Down, holding the shape its stroke was made, until it lifts.
    Held,
    /// Down, taking something where it is to go.
    Place,
    Erase,
    Mark,
    Tap,
    Up,
}

/* API STRUCTURES */

/// The panel, the stroke being written, and the strokes in flight.
pub(crate) struct Screen {
    guide: Guide,
    rest: Option<Rest>,
    pending: Vec<(u32, Ink)>,
    latencies: Vec<Duration>,
    oldest: Option<Sample>,
    place: Option<Point>,
    held: Option<Held>,
    clean: Vec<u32>,
    stroke: Option<Ink>,
    app: Sender<Report>,
    holes: Vec<Area>,
    walls: Vec<Area>,
    pads: Vec<Area>,
    display: Display,
    contact: Contact,
    flushed: Instant,
    dirty: Area,
    stained: bool,
    lost: bool,
    turn: Facing,
    leaf: Leaf,
    nib: Nib,
    seq: u32,
}

/* STRUCTURES */

/// Where the pen rests, and for how long, by the samples' own times: a
/// screen thread kept busy never takes a pen that moved for one at rest.
#[derive(Clone, Copy, Debug)]
struct Rest {
    since: Duration,
    last: Duration,
    seen: Instant,
    at: Point,
}

/// The shape the pen holds: as it was drawn, as it is now, where the pen
/// rested when it was made, where it has gone since, if it has and that is
/// not shown yet, and all the shape has passed over since it was made.
struct Held {
    exact: Exact,
    drawn: Stroke,
    ink: Ink,
    rest: Point,
    to: Option<Point>,
    swept: Area,
    moved: bool,
}

/// The outline over the panel while fingers move: what it is `round`, one
/// thing or more, and the pixels under its sides.
#[derive(Default)]
struct Guide {
    under: Vec<(Area, Vec<u32>)>,
    round: Option<(Vec<Area>, Cue)>,
}

/* IMPLEMENTATIONS */

impl Guide {
    /// Puts back the pixels under the outline; where, if there is one.
    fn lift(&mut self, pixels: &mut Pixels) -> Vec<Area> {
        self.round = None;
        mem::take(&mut self.under)
            .into_iter()
            .map(|(side, kept)| {
                pixels.blit(side, &kept);
                side
            })
            .collect()
    }

    /// Draws the outline round each of `areas` as `cue` is, as far as it
    /// falls on `screen`, keeping the pixels under it; where.
    fn draw(
        &mut self,
        pixels: &mut Pixels,
        (areas, cue): (&[Area], Cue),
        screen: Area,
    ) -> Vec<Area> {
        let sides: Vec<Area> = areas
            .iter()
            .flat_map(|area| match cue {
                Cue::Closer => corners(*area, screen),
                Cue::Sheet => sides(*area, EDGE, screen),
                Cue::Whole => sides(*area, BOLD, screen),
            })
            .collect();
        self.under = sides
            .iter()
            .map(|side| (*side, pixels.copy(*side)))
            .collect();
        sides
            .iter()
            .flat_map(|side| match cue {
                Cue::Closer | Cue::Whole => vec![*side],
                Cue::Sheet => dashes(*side).collect(),
            })
            .for_each(|dash| pixels.fill(dash, BLACK));
        sides
    }
}

impl Rest {
    /// A rest at `at`, begun with a sample made at `time`.
    fn new(at: Point, time: Duration) -> Self {
        Self {
            seen: Instant::now(),
            since: time,
            last: time,
            at,
        }
    }

    /// The same rest with one more sample, at `at`, made at `time`: a new
    /// one if the pen moved away.
    fn with(self, at: Point, time: Duration) -> Self {
        match self.at.gap(at) > STILL {
            true => Self::new(at, time),
            false => Self {
                since: self.since,
                at: self.at,
                ..Self::new(at, time)
            },
        }
    }

    /// How long the pen has rested: between its samples, and since the
    /// last was read, if none came after.
    fn long(&self) -> Duration {
        self.last
            .saturating_sub(self.since)
            + self.seen.elapsed()
    }
}

impl Screen {
    /// Clears the panel with a full refresh and prepares to ink.
    pub(crate) fn new(mut display: Display, app: Sender<Report>) -> Self {
        let screen = display.screen();
        display
            .pixels()
            .fill(screen, WHITE);
        display.refresh(screen, Mode::Content, Content::Mono, true);
        Self {
            flushed: Instant::now(),
            dirty: Area::default(),
            latencies: Vec::new(),
            contact: Contact::Up,
            pending: Vec::new(),
            guide: Guide::default(),
            holes: Vec::new(),
            pads: Vec::new(),
            walls: Vec::new(),
            turn: Facing::Up,
            clean: vec![WHITE; (PANEL.0 * PANEL.1) as usize],
            rest: None,
            held: None,
            stroke: None,
            oldest: None,
            place: None,
            stained: false,
            lost: false,
            leaf: Leaf::default(),
            nib: Nib::Rest,
            seq: 0,
            display,
            app,
        }
    }

    /// Inks and presents until the app quits or a signal arrives. A stroke
    /// still being written then is finished where it stands and handed to
    /// the app, so stopping never loses it.
    pub(crate) fn run(mut self, takeover: &Takeover, inputs: Receiver<Input>) {
        while !takeover.stopping() && !self.lost && self.next(&inputs) {
            self.flush();
            self.display.pump();
        }
        if !self.lost {
            self.lift();
        }
        self.report();
    }
}

/* Utilities for Screen: inputs */

impl Screen {
    /// Handles what arrives within the screen's patience, in order. Returns
    /// whether to go on.
    fn next(&mut self, inputs: &Receiver<Input>) -> bool {
        let first = match inputs.recv_timeout(self.patience()) {
            Err(RecvTimeoutError::Disconnected) => return false,
            Err(RecvTimeoutError::Timeout) => {
                self.hold();
                return true;
            },
            Ok(input) => input,
        };
        iter::once(first)
            .chain(inputs.try_iter())
            .all(|input| match input {
                Input::Pen(sample) => {
                    self.pen(sample);
                    true
                },
                Input::Cmd(cmd) => self.apply(cmd),
            })
    }

    fn apply(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Frame {
                strips,
                holes,
                pads,
                leaf,
            } => {
                self.leaf = leaf;
                self.pads = pads;
                self.present(strips, holes);
            },
            Cmd::Retire(seq) => self.retire(seq),
            Cmd::Turn(turn) => self.turned(turn),
            Cmd::Outline(outline) => self.outline(outline),
            Cmd::Nib(nib) => self.nib = nib,
            Cmd::Clean => {
                let screen = self.display.screen();
                let palette = self
                    .display
                    .pixels()
                    .palette(screen);
                let (mode, content) = wave(Class::Page, palette);
                self.display
                    .refresh(screen, mode, content, true);
            },
            Cmd::Quit => return false,
        }
        true
    }

    fn present(&mut self, strips: Vec<Strip>, holes: Vec<Area>) {
        self.holes = holes;
        self.wall();
        let round = self.guide.round.take();
        self.guide
            .lift(&mut self.display.pixels());
        strips
            .into_iter()
            .for_each(|strip| self.show(strip));
        if let Some((areas, cue)) = round {
            self.outline(Outline::Round(areas, cue));
        }
    }

    /// Lays `strip` on the panel and refreshes what changed: nothing when
    /// the strip holds what the panel already shows, as a stroke drawn wet
    /// does once dry, or lies under one still wet. A page is refreshed
    /// whole, with the waveform all of it needs, and flashed if an outline
    /// moved over the one before, which leaves no trace of it.
    fn show(&mut self, mut strip: Strip) {
        let turn = self.turn;
        let turned = |strip: &Strip| match turn {
            Facing::Up => None,
            turn => Some(turn.pixels(strip.area, &strip.pixels, PANEL)),
        };
        let area = strip.area;
        match turned(&strip) {
            Some((on, pixels)) => clean(&mut self.clean).blit(on, &pixels),
            None => clean(&mut self.clean).blit(area, &strip.pixels),
        };
        self.pending
            .iter()
            .map(|(_, stroke)| stroke)
            .chain(self.stroke.as_ref())
            .chain(
                self.held
                    .as_ref()
                    .map(|held| &held.ink),
            )
            .for_each(|stroke| {
                stroke.paint(&mut strip.pixels(), &self.holes);
            });
        let (on, turned) = turned(&strip).unwrap_or((strip.area, strip.pixels));
        let mut pixels = self.display.pixels();
        let (palette, changed) = pixels.blit(on, &turned);
        let (area, palette) = match strip.class {
            Class::Page => {
                let whole = pixels.palette(on);
                (on, whole.max(palette))
            },
            _ => (changed, palette),
        };
        if changed.empty() {
            return;
        }
        let (mode, content) = wave(strip.class, palette);
        let flash = strip.class == Class::Page && mem::take(&mut self.stained);
        self.display
            .refresh(area, mode, content, flash);
    }
}

/* Utilities for Screen: the landing outline */

impl Screen {
    /// Moves the outline over the panel, or takes it away, quickly, with a
    /// waveform that shows only black and white, and leaves traces: the
    /// panel is to be flashed once the outline is gone. A side that stays
    /// where it was is not refreshed.
    fn outline(&mut self, outline: Outline) {
        let screen = self.display.screen();
        let mut pixels = self.display.pixels();
        let gone = match outline {
            Outline::Drop => Vec::new(),
            _ => self.guide.lift(&mut pixels),
        };
        let drawn = match outline {
            Outline::Round(areas, cue) => {
                let turned: Vec<Area> = areas
                    .iter()
                    .map(|area| self.turn.area(*area, PANEL))
                    .collect();
                let drawn =
                    self.guide
                        .draw(&mut pixels, (&turned, cue), screen);
                self.guide.round = Some((areas, cue));
                drawn
            },
            Outline::Clear => Vec::new(),
            Outline::Drop => {
                self.stained = true;
                self.guide = Guide::default();
                Vec::new()
            },
        };
        let left = gone
            .iter()
            .filter(|side| !drawn.contains(side));
        let fresh = drawn
            .iter()
            .filter(|side| !gone.contains(side));
        left.chain(fresh).for_each(|side| {
            self.display
                .refresh(*side, Mode::Pen, Content::Mono, false);
        });
    }
}

/* Utilities for Screen: the pen */

impl Screen {
    /// Turns the screen on the panel. A stroke still being written ends
    /// where it is, and the pen does nothing more until it lifts.
    fn turned(&mut self, turn: Facing) {
        if self.contact != Contact::Up {
            self.lift();
            self.contact = Contact::Tap;
        }
        self.guide = Guide::default();
        self.turn = turn;
        self.wall();
    }

    /// Takes where on the panel the pen's ink does not show from where on
    /// the screen it does not.
    fn wall(&mut self) {
        self.walls = self
            .holes
            .iter()
            .map(|hole| self.turn.area(*hole, PANEL))
            .collect();
    }

    fn pen(&mut self, sample: Sample) {
        let at = Point::new(sample.x, sample.y);
        let Point { x, y } = self.turn.screen(at, PANEL);
        self.go(Sample { x, y, ..sample });
    }

    /// Does what the pen does at `sample`, which is where it is on the
    /// screen as turned.
    fn go(&mut self, sample: Sample) {
        let down = sample.touching && sample.pressure > THRESHOLD;
        let here = Point::new(sample.x, sample.y);
        match (down, self.contact) {
            (true, Contact::Tap) | (false, Contact::Up) => {},
            (true, Contact::Place) => self.place = Some(here),
            (true, Contact::Held) => self.haul(here),
            (true, Contact::Erase) => self.erase(here),
            (true, Contact::Mark) => self.ink(sample),
            (true, Contact::Up) => self.land(sample),
            (false, _) => self.lift(),
        }
    }

    fn land(&mut self, sample: Sample) {
        let here = Point::new(sample.x, sample.y);
        let hole = self
            .holes
            .iter()
            .rfind(|hole| hole.contains(here))
            .filter(|hole| !sample.eraser || !self.pads.contains(hole));
        let hole = hole.is_some() || self.nib == Nib::Rest;
        let erase = sample.eraser || self.nib == Nib::Erase;
        let place = self.nib == Nib::Place;
        self.contact = match (hole, erase) {
            (false, false) if place => Contact::Place,
            (false, true) => Contact::Erase,
            (false, false) => Contact::Mark,
            (true, _) => Contact::Tap,
        };
        if self.contact == Contact::Tap {
            self.tell(Pen::Tap(here));
            return;
        }
        self.tell(Pen::Down(self.leaf.number));
        self.go(sample);
    }

    fn ink(&mut self, sample: Sample) {
        let (Nib::Mark(mark) | Nib::Trace(mark)) = self.nib else {
            return;
        };
        let here = Point::new(sample.x, sample.y);
        let stroke = self
            .stroke
            .get_or_insert_with(|| Ink::new(mark, self.leaf.view));
        let dot = stroke.push(here, sample.pressure);
        let from = stroke.previous().unwrap_or(dot);
        let op = stroke.op();
        self.oldest = self.oldest.or(Some(sample));
        let area = self.display.pixels().segment(
            self.turn.dot(from, PANEL),
            self.turn.dot(dot, PANEL),
            op,
            &self.walls,
        );
        self.dirty = self.dirty.join(area);
        let rest = self.rest.take();
        self.rest = Some(match rest {
            Some(rest) => rest.with(here, sample.time),
            None => Rest::new(here, sample.time),
        });
        self.hold();
    }

    /// Once the pen has rested on the stroke being written long enough,
    /// puts the shape it was meant as in its place, if it is one, for the
    /// pen to hold until it lifts. If it is none, the stroke goes on as if
    /// the pen had never rested.
    fn hold(&mut self) {
        let marks = matches!(self.nib, Nib::Mark(_));
        let Some(rest) = self
            .rest
            .take_if(|rest| marks && rest.long() >= SNAP)
        else {
            return;
        };
        self.rest = Some(Rest::new(rest.at, rest.last));
        let least = self
            .leaf
            .view
            .sp(Point::new(LEAST, 0))
            .x
            - self
                .leaf
                .view
                .sp(Point::new(0, 0))
                .x;
        let made = self
            .stroke
            .as_ref()
            .and_then(Ink::glyph)
            .and_then(|drawn| Some((snap::exact(&drawn, least)?, drawn)))
            .and_then(|(exact, drawn)| {
                Some((exact.stroke(None)?, exact, drawn))
            });
        let Some((shape, exact, drawn)) = made else {
            return;
        };
        let wet = self
            .stroke
            .take()
            .map_or(Area::default(), |ink| ink.bounds());
        self.contact = Contact::Held;
        self.held = Some(Held {
            ink: Ink::of(&shape, self.leaf.view),
            swept: Area::default(),
            rest: rest.at,
            moved: false,
            to: None,
            exact,
            drawn,
        });
        self.redraw(wet);
    }

    /// Notes that the pen has taken the shape it holds to `here`, once that
    /// is more than a hand trembles; it shows with the next refresh.
    fn haul(&mut self, here: Point) {
        if let Some(held) = &mut self.held {
            held.moved |= held.rest.gap(here) > STILL;
            held.to = held.moved.then_some(here);
        }
    }

    /// Shows the shape the pen holds where it has taken it, if that is news.
    fn follow(&mut self) {
        let Some(held) = &mut self.held else {
            return;
        };
        let Some(to) = held.to.take() else {
            return;
        };
        let to = Some(self.leaf.view.sp(to));
        let Some(shape) = held.exact.stroke(to) else {
            return;
        };
        let before = held.ink.bounds();
        held.ink = Ink::of(&shape, self.leaf.view);
        self.redraw(before);
    }

    /// Shows the shape the pen holds, and the page as it is without ink
    /// where that was, all over `before`.
    fn redraw(&mut self, before: Area) {
        let Some(held) = &mut self.held else {
            return;
        };
        let round = before
            .join(held.ink.bounds())
            .grow(1);
        let on = self
            .turn
            .area(round, PANEL)
            .clip(self.display.screen());
        held.swept = held.swept.join(on);
        let page = clean(&mut self.clean).copy(on);
        let mut pixels = self.display.pixels();
        pixels.blit(on, &page);
        self.pending
            .iter()
            .map(|(_, ink)| ink)
            .chain([&held.ink])
            .for_each(|ink| lay(&mut pixels, ink, self.turn, &self.walls));
        self.dirty = self.dirty.join(on);
    }

    /// Takes stroke `seq` as dry: part of the page, which the app lays
    /// again only where the stroke is to look otherwise than it did wet.
    fn retire(&mut self, seq: u32) {
        let (dry, wet): (Vec<_>, Vec<_>) = mem::take(&mut self.pending)
            .into_iter()
            .partition(|(s, _)| *s == seq);
        self.pending = wet;
        let mut page = clean(&mut self.clean);
        dry.iter()
            .for_each(|(_, ink)| lay(&mut page, ink, self.turn, &self.walls));
    }

    /// Lets go of the shape the pen held: hands it over, with the stroke it
    /// was drawn as, and clears what it left where it passed.
    fn release(&mut self) {
        self.follow();
        let Some(held) = self.held.take() else {
            return;
        };
        let Some(shape) = held.ink.glyph() else {
            return;
        };
        self.seq += 1;
        self.pending
            .push((self.seq, held.ink));
        self.tell(Pen::Snap {
            wet: held.drawn,
            seq: self.seq,
            shape,
        });
        self.dirty = Area::default();
        let palette = self
            .display
            .pixels()
            .palette(held.swept);
        let (mode, content) = wave(Class::Page, palette);
        self.display
            .refresh(held.swept, mode, content, held.moved);
    }

    /// The stroke being written, finished: numbered, and painted wet
    /// until the app takes it.
    fn finish(&mut self) -> Option<(u32, Stroke)> {
        let ink = self.stroke.take()?;
        let glyph = ink.glyph()?;
        self.seq += 1;
        self.pending.push((self.seq, ink));
        Some((self.seq, glyph))
    }

    fn erase(&mut self, at: Point) {
        self.tell(Pen::Erase(self.leaf.view.sp(at)));
    }

    /// Says where the pen has taken what goes with it, if that is news.
    fn point(&mut self) {
        if let Some(at) = self.place.take() {
            self.flushed = Instant::now();
            self.tell(Pen::Place(self.leaf.view.sp(at)));
        }
    }

    fn lift(&mut self) {
        self.point();
        match self.contact {
            Contact::Place => self.tell(Pen::Placed),
            Contact::Erase => self.tell(Pen::Erased),
            _ => {},
        }
        self.contact = Contact::Up;
        self.rest = None;
        self.release();
        if let Some((seq, glyph)) = self.finish() {
            self.tell(Pen::Stroke(seq, glyph));
        }
    }

    fn tell(&mut self, pen: Pen) {
        if self.app.send(pen.into()).is_err() && !self.lost {
            say!("the app stopped; quitting");
            self.lost = true;
        }
    }

    fn patience(&self) -> Duration {
        let still = self
            .held
            .as_ref()
            .is_none_or(|held| held.to.is_none());
        let every = match self.place {
            Some(_) => PLACE,
            None => FLUSH,
        };
        match self.dirty.empty() && still && self.place.is_none() {
            true => IDLE,
            false => every.saturating_sub(self.flushed.elapsed()),
        }
    }

    fn flush(&mut self) {
        if self.flushed.elapsed() < FLUSH {
            return;
        }
        if self.flushed.elapsed() >= PLACE {
            self.point();
        }
        self.follow();
        if self.dirty.empty() {
            return;
        }
        let dirty = mem::take(&mut self.dirty);
        self.display
            .refresh(dirty, Mode::Pen, Content::Mono, false);
        self.flushed = Instant::now();
        let room = self.latencies.len() < LATENCIES;
        if let (true, Some(oldest)) = (room, self.oldest.take()) {
            self.latencies.push(oldest.age());
        }
    }

    fn report(&mut self) {
        if self.latencies.is_empty() {
            return;
        }
        self.latencies.sort();
        let at =
            |q: usize| self.latencies[(self.latencies.len() - 1) * q / 100];
        say!(
            "{} refreshes, event-to-submit \
             p50 {:?} p95 {:?} max {:?}",
            self.latencies.len(),
            at(50),
            at(95),
            at(100)
        );
    }
}

/// The marks at the corners of `area`, as far as they fall on `screen`: an
/// arm along each side from each, `ARM` long, or a third of a short side.
fn corners(area: Area, screen: Area) -> Vec<Area> {
    let Some((x0, y0, x1, y1)) = area.bounds() else {
        return Vec::new();
    };
    let (w, h) = (
        ARM.min((x1 - x0 + 1) / 3),
        ARM.min((y1 - y0 + 1) / 3),
    );
    let (right, low) = (x1 + 1 - BOLD, y1 + 1 - BOLD);
    [
        Area::sized(x1 + 1 - w, y0, w, BOLD),
        Area::sized(x1 + 1 - w, low, w, BOLD),
        Area::sized(right, y1 + 1 - h, BOLD, h),
        Area::sized(x0, y1 + 1 - h, BOLD, h),
        Area::sized(right, y0, BOLD, h),
        Area::sized(x0, low, w, BOLD),
        Area::sized(x0, y0, w, BOLD),
        Area::sized(x0, y0, BOLD, h),
    ]
    .into_iter()
    .map(|arm| arm.clip(screen))
    .filter(|arm| !arm.empty())
    .collect()
}

/// The four sides of an outline of `area`, `thick` pixels thick, as far as
/// they fall on `screen`.
fn sides(area: Area, thick: i32, screen: Area) -> Vec<Area> {
    let Some((x0, y0, x1, y1)) = area.bounds() else {
        return Vec::new();
    };
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    [
        Area::sized(x0, y0, w, thick),
        Area::sized(x0, y1 + 1 - thick, w, thick),
        Area::sized(x0, y0, thick, h),
        Area::sized(x1 + 1 - thick, y0, thick, h),
    ]
    .into_iter()
    .map(|side| side.clip(screen))
    .filter(|side| !side.empty())
    .collect()
}

/// The page as the app last laid it, without ink still wet, as pixels.
fn clean(page: &mut [u32]) -> Pixels<'_> {
    let panel = Area::sized(0, 0, PANEL.0, PANEL.1);
    Pixels::new(page, PANEL.0 as usize, panel)
}

/// Lays `ink` on `pixels`, the panel's or as many, which the screen shows
/// turned by `turn`, but not on `walls`.
fn lay(pixels: &mut Pixels, ink: &Ink, turn: Facing, walls: &[Area]) {
    ink.steps().for_each(|(a, b)| {
        let [a, b] = [a, b].map(|dot| turn.dot(dot, PANEL));
        pixels.segment(a, b, ink.op(), walls);
    });
}

/// The dashes of `side`, along it.
fn dashes(side: Area) -> impl Iterator<Item = Area> {
    let (x, y, _, _) = side.bounds().unwrap_or_default();
    let (w, h) = side.size();
    (0..)
        .map(move |n| match w >= h {
            true => Area::sized(x + n * DASH.1, y, DASH.0, h),
            false => Area::sized(x, y + n * DASH.1, w, DASH.0),
        })
        .map(move |dash| dash.clip(side))
        .take_while(|dash| !dash.empty())
}

fn wave(class: Class, palette: Palette) -> (Mode, Content) {
    match (class, palette) {
        (_, Palette::Color) => (Mode::Content, Content::Color),
        (Class::Mark, Palette::Mono) => (Mode::Pen, Content::Mono),
        (Class::Ui, Palette::Mono) => (Mode::Mono, Content::Mono),
        (Class::Page, _) => (Mode::Content, Content::Gray),
        (_, Palette::Gray) => (Mode::Ui, Content::Gray),
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use stepanova_core::color::Color;
    use stepanova_ui::ink::Mark;
    use stepanova_ui::ink::Width;
    use stepanova_ui::viewport::Viewport;

    use std::sync::mpsc::channel;

    /// A screen no engine shows, what it tells the app, and how long the pen
    /// has been at it.
    pub(crate) struct Slate {
        pub(crate) heard: Receiver<Report>,
        screen: Screen,
        time: Duration,
    }

    impl Slate {
        /// One with a pen in hand.
        pub(crate) fn new() -> Self {
            let (app, heard) = channel();
            let mut slate = Self {
                screen: Screen::new(Display::idle(PANEL), app),
                time: Duration::ZERO,
                heard,
            };
            let mark = Mark::ink(Width::Medium, Color::Black);
            slate.told(Cmd::Nib(Nib::Mark(mark)));
            slate
        }

        /// Does `cmd`, as the screen's loop does.
        pub(crate) fn told(&mut self, cmd: Cmd) {
            let _ = self.screen.apply(cmd);
            self.screen.dirty = Area::default();
        }

        /// Has the app paint `area` white, with `holes` ink keeps out of.
        fn frame(&mut self, area: Area, holes: Vec<Area>) {
            let strips = vec![Strip::new(area, Class::Page)];
            let leaf = self.screen.leaf;
            self.told(Cmd::Frame {
                pads: Vec::new(),
                strips,
                holes,
                leaf,
            });
        }

        /// The pen `down` or not at `x`, 300 down.
        fn pen(&mut self, x: i32, down: bool) {
            let time = Duration::from_millis(5);
            self.touch(Point::new(x, 300), (down, false), time);
        }

        /// The pen, or its `eraser`, `down` or not at `at`, a `while` later.
        pub(crate) fn touch(
            &mut self,
            at: Point,
            (down, eraser): (bool, bool),
            later: Duration,
        ) {
            self.time += later;
            self.screen.pen(Sample {
                pressure: if down { 2000 } else { 0 },
                time: self.time,
                touching: down,
                y: at.y,
                x: at.x,
                eraser,
            });
            self.screen.dirty = Area::default();
        }

        /// What the panel shows, unless something goes over the page.
        pub(crate) fn shown(&mut self) -> Option<Vec<u32>> {
            let area = self.screen.display.screen();
            let alone = self.screen.guide.round.is_none()
                && self.screen.pending.is_empty();
            alone.then(|| {
                self.screen
                    .display
                    .pixels()
                    .copy(area)
            })
        }

        /// How many pixels of the panel are inked.
        fn inked(&mut self) -> usize {
            let area = self.screen.display.screen();
            self.screen
                .display
                .pixels()
                .copy(area)
                .iter()
                .filter(|pixel| **pixel != WHITE)
                .count()
        }
    }

    #[test]
    fn an_outline_leaves_what_it_passed_over_as_it_was() {
        let screen = Area::sized(0, 0, 40, 40);
        let grey = 0xff80_8080;
        let mut data = vec![WHITE; 1600];
        data[..400].fill(grey);
        let before = data.clone();
        let mut pixels = Pixels::new(&mut data, 40, screen);
        let mut guide = Guide::default();
        let first = Area::sized(5, 5, 20, 20);
        assert_eq!(
            guide
                .draw(&mut pixels, (&[first], Cue::Sheet), screen)
                .len(),
            4
        );
        guide.lift(&mut pixels);
        let beyond = Area::sized(10, 30, 60, 60);
        guide.draw(&mut pixels, (&[beyond], Cue::Whole), screen);
        assert_eq!(guide.lift(&mut pixels).len(), 2, "on the screen");
        guide.draw(&mut pixels, (&[first], Cue::Closer), screen);
        assert_eq!(
            guide.lift(&mut pixels).len(),
            8,
            "two arms a corner"
        );
        let both = [first, Area::sized(0, 20, 40, 10)];
        guide.draw(&mut pixels, (&both, Cue::Sheet), screen);
        assert_eq!(guide.lift(&mut pixels).len(), 8, "round each");
        assert_eq!(data, before);
    }

    #[test]
    fn an_outline_is_dashed_and_leaves_most_of_a_side_as_it_is() {
        let inked = |side: Area| -> i32 {
            dashes(side)
                .map(|dash| dash.size().0 * dash.size().1)
                .sum()
        };
        let across = Area::sized(10, 5, 900, EDGE);
        let down = Area::sized(5, 10, EDGE, 900);
        assert_eq!(inked(across), 900 * EDGE / 3);
        assert_eq!(inked(down), 900 * EDGE / 3);
        assert!(dashes(across).all(|dash| dash.clip(across) == dash));
    }

    #[test]
    fn a_rest_is_as_long_as_its_samples_say_and_ends_when_the_pen_moves() {
        let at = |x| Point::new(x, 100);
        let ms = Duration::from_millis;
        let rest = Rest::new(at(100), ms(1_000)).with(at(103), ms(1_500));
        let long = rest.long();
        assert!((ms(500)..ms(600)).contains(&long), "{long:?}");
        let moved = rest.with(at(120), ms(1_900));
        assert!(moved.long() < ms(100), "begun again");
        let queued = Rest::new(at(100), ms(1_000)).with(at(101), ms(1_002));
        assert!(
            queued.long() < ms(100),
            "read late, and yet no rest"
        );
    }

    #[test]
    fn marks_are_fast_only_when_pure_black_and_white() {
        assert_eq!(wave(Class::Mark, Palette::Mono).0, Mode::Pen);
        assert_eq!(wave(Class::Mark, Palette::Gray).0, Mode::Ui);
        assert_eq!(wave(Class::Ui, Palette::Mono).0, Mode::Mono);
        assert_eq!(wave(Class::Page, Palette::Mono).0, Mode::Content);
        let color = wave(Class::Ui, Palette::Color);
        assert_eq!(color, (Mode::Content, Content::Color));
    }

    #[test]
    fn a_frame_keeps_wet_ink_until_it_is_retired() {
        let mut slate = Slate::new();
        let all = Area::sized(0, 0, PANEL.0, PANEL.1);
        slate.pen(300, true);
        slate.pen(400, true);
        slate.frame(all, Vec::new());
        assert!(slate.inked() > 0, "under the pen");
        slate.pen(400, false);
        slate.frame(all, Vec::new());
        assert!(slate.inked() > 0, "until the app has it");
        let seq = slate
            .heard
            .try_iter()
            .find_map(|report| match report {
                Report::Pen(Pen::Stroke(seq, _)) => Some(seq),
                _ => None,
            });
        slate.told(Cmd::Retire(seq.expect("the stroke")));
        assert!(slate.screen.pending.is_empty());
        slate.frame(all, Vec::new());
        assert_eq!(slate.inked(), 0);
    }

    #[test]
    fn a_stroke_is_told_where_the_view_and_the_leaf_say() {
        let mut slate = Slate::new();
        let view = Viewport::default().shift(0, 700);
        slate.told(Cmd::Frame {
            leaf: Leaf { number: 7, view },
            strips: Vec::new(),
            holes: Vec::new(),
            pads: Vec::new(),
        });
        slate.pen(300, true);
        slate.pen(400, true);
        slate.pen(400, false);
        let told: Vec<Report> = slate.heard.try_iter().collect();
        assert!(matches!(told[0], Report::Pen(Pen::Down(7))));
        let Report::Pen(Pen::Stroke(_, stroke)) = &told[1] else {
            panic!("a stroke");
        };
        let first = stroke.spots().next().unwrap().at;
        let gap = view
            .px(first)
            .gap(Point::new(300, 300));
        assert!(gap < 2.0, "{gap}");
    }

    #[test]
    fn the_eraser_is_told_where_on_the_page_that_shows() {
        let mut slate = Slate::new();
        let views = [0, 700].map(|y| Viewport::default().shift(0, y));
        slate.told(Cmd::Nib(Nib::Erase));
        views.iter().for_each(|view| {
            slate.told(Cmd::Frame {
                leaf: Leaf {
                    view: *view,
                    number: 7,
                },
                strips: Vec::new(),
                holes: Vec::new(),
                pads: Vec::new(),
            });
            slate.pen(300, true);
        });
        let erased: Vec<Point> = slate
            .heard
            .try_iter()
            .filter_map(|report| match report {
                Report::Pen(Pen::Erase(at)) => Some(at),
                _ => None,
            })
            .zip(&views)
            .map(|(at, view)| view.px(at))
            .collect();
        assert_eq!(erased, [Point::new(300, 300); 2]);
    }

    #[test]
    fn the_eraser_erases_on_a_control_of_the_page_and_taps_a_panel() {
        let mut slate = Slate::new();
        let pad = Area::sized(0, 0, 400, 400);
        let panel = Area::sized(300, 0, 400, 400);
        slate.told(Cmd::Frame {
            leaf: Leaf {
                view: Viewport::default(),
                number: 7,
            },
            holes: vec![pad, panel],
            strips: Vec::new(),
            pads: vec![pad],
        });
        let mut contact = |x, eraser| {
            let later = Duration::from_millis(5);
            slate.touch(Point::new(x, 100), (true, eraser), later);
            let contact = slate.screen.contact;
            slate.touch(Point::new(x, 100), (false, eraser), later);
            contact
        };
        assert_eq!(contact(100, false), Contact::Tap);
        assert_eq!(contact(100, true), Contact::Erase);
        assert_eq!(
            contact(350, true),
            Contact::Tap,
            "over the control"
        );
    }

    #[test]
    fn turning_ends_the_stroke_and_turns_what_ink_keeps_off() {
        let mut slate = Slate::new();
        let hole = Area::sized(0, 0, 200, 200);
        slate.frame(hole, vec![hole]);
        slate.pen(300, true);
        slate.pen(400, true);
        slate.told(Cmd::Turn(Facing::Right));
        let kept = slate
            .heard
            .try_iter()
            .any(|report| matches!(report, Report::Pen(Pen::Stroke(..))));
        assert!(kept, "what was written");
        assert_eq!(
            slate.screen.walls,
            [Facing::Right.area(hole, PANEL)]
        );
        slate.pen(500, true);
        assert_eq!(
            slate.screen.contact,
            Contact::Tap,
            "until it lifts"
        );
    }

    #[test]
    fn the_pen_begins_where_it_lands_however_the_tablet_is_held() {
        let ways = Facing::ALL
            .into_iter()
            .flat_map(|turn| [(turn, false), (turn, true)]);
        ways.for_each(|(turn, rubs)| {
            let mut slate = Slate::new();
            slate.told(Cmd::Turn(turn));
            let lands = Point::new(300, 400);
            let at = turn.panel(lands, PANEL);
            [true, false]
                .into_iter()
                .for_each(|down| {
                    slate.touch(at, (down, rubs), Duration::ZERO);
                });
            let first = slate
                .heard
                .try_iter()
                .find_map(|told| match told {
                    Report::Pen(Pen::Stroke(_, stroke)) => stroke
                        .spots()
                        .next()
                        .map(|spot| spot.at),
                    Report::Pen(Pen::Erase(at)) => Some(at),
                    _ => None,
                });
            let first = Viewport::default().px(first.unwrap());
            assert_eq!(first, lands, "{turn:?}, erasing: {rubs}");
        });
    }
}
