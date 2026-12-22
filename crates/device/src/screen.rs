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

use crate::os::display::Content;
use crate::os::display::Display;
use crate::os::display::Mode;
use crate::os::input::Sample;
use crate::os::log::say;
use crate::os::takeover::Takeover;
use crate::ports::Cmd;
use crate::ports::Input;
use crate::ports::Report;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
use crate::ui::ink::Color;
use crate::ui::ink::Ink;
use crate::ui::ink::Mark;
use crate::ui::ink::Nib;
use crate::ui::ink::Width;
use crate::ui::paint::Class;
use crate::ui::paint::Strip;
use crate::ui::pixels::BLACK;
use crate::ui::pixels::Palette;
use crate::ui::pixels::WHITE;
use crate::ui::snap;
use crate::ui::viewport::Viewport;

/* CONSTANTS */

const FLUSH: Duration = Duration::from_millis(8);
const IDLE: Duration = Duration::from_millis(50);
const LATENCIES: usize = 100_000;
const THRESHOLD: i32 = 40;
/// How long the pen rests at the end of a stroke to snap it to a shape.
const SNAP: Duration = Duration::from_millis(600);
/// How far the pen may wander, in pixels, and still count as resting.
const STILL: f64 = 8.0;
/// The least a shape's longer side may be, in pixels: over a centimetre,
/// more than most letters.
const LEAST: i32 = 120;
/// How thick a landing outline is, in pixels.
const EDGE: i32 = 2;

/* ENUMERATIONS */

/// What the pen's current contact with the panel is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Contact {
    /// Down, its stroke handed over as a shape, until it lifts.
    Held,
    Erase,
    Mark,
    Tap,
    Up,
}

/* API STRUCTURES */

/// The panel, the stroke being written, and the strokes in flight.
pub(crate) struct Screen {
    under: Vec<(Area, Vec<u32>)>,
    rest: Option<Rest>,
    pending: Vec<(u32, Ink)>,
    latencies: Vec<Duration>,
    oldest: Option<Sample>,
    stroke: Option<Ink>,
    app: Sender<Report>,
    holes: Vec<Area>,
    display: Display,
    contact: Contact,
    flushed: Instant,
    view: Viewport,
    dirty: Area,
    lost: bool,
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

/* IMPLEMENTATIONS */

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
            nib: Nib::Mark(Mark::ink(Width::Medium, Color::Black)),
            view: Viewport::default(),
            flushed: Instant::now(),
            dirty: Area::default(),
            latencies: Vec::new(),
            contact: Contact::Up,
            pending: Vec::new(),
            under: Vec::new(),
            holes: Vec::new(),
            rest: None,
            stroke: None,
            oldest: None,
            lost: false,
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
            Cmd::Frame { strips, holes } => self.present(&strips, holes),
            Cmd::Retire(seq) => self
                .pending
                .retain(|(s, _)| *s != seq),
            Cmd::Viewport(view) => self.view = view,
            Cmd::Outline(area) => self.outline(area),
            Cmd::Clean => {
                let screen = self.display.screen();
                self.display.refresh(
                    screen,
                    Mode::Content,
                    Content::Gray,
                    true,
                );
            },
            Cmd::Nib(nib) => self.nib = nib,
            Cmd::Quit => return false,
        }
        true
    }

    fn present(&mut self, strips: &[Strip], holes: Vec<Area>) {
        self.holes = holes;
        strips
            .iter()
            .for_each(|strip| self.show(strip));
    }

    /// Lays `strip` on the panel and refreshes what changed: nothing when
    /// the strip holds what the panel already shows, as a stroke drawn wet
    /// does once dry. A page is refreshed whole, with the waveform all of
    /// it needs.
    fn show(&mut self, strip: &Strip) {
        let mut pixels = self.display.pixels();
        let (palette, changed) = pixels.blit(strip.area, &strip.pixels);
        let (area, palette) = match strip.class {
            Class::Page => {
                let whole = pixels.palette(strip.area);
                (strip.area, whole.max(palette))
            },
            _ => (changed, palette),
        };
        let mut clip = pixels.within(strip.area);
        self.pending
            .iter()
            .map(|(_, stroke)| stroke)
            .chain(self.stroke.as_ref())
            .for_each(|stroke| stroke.paint(&mut clip, &self.holes));
        if changed.empty() {
            return;
        }
        let (mode, content) = wave(strip.class, palette);
        self.display
            .refresh(area, mode, content, false);
    }
}

/* Utilities for Screen: the landing outline */

impl Screen {
    /// Puts back what the last outline covered, then draws the outline of
    /// `area`, if any, keeping what it covers. Both are refreshed with
    /// the quick waveform: the page is drawn anew once the pinch ends.
    fn outline(&mut self, area: Option<Area>) {
        let screen = self.display.screen();
        let mut pixels = self.display.pixels();
        let mut edges: Vec<Area> = mem::take(&mut self.under)
            .into_iter()
            .map(|(edge, kept)| {
                pixels.blit(edge, &kept);
                edge
            })
            .collect();
        let drawn = area.map_or_else(Vec::new, |area| sides(area, screen));
        self.under = drawn
            .iter()
            .map(|edge| (*edge, pixels.copy(*edge)))
            .collect();
        drawn
            .iter()
            .for_each(|edge| pixels.fill(*edge, BLACK));
        edges.extend(drawn);
        edges.iter().for_each(|edge| {
            self.display
                .refresh(*edge, Mode::Pen, Content::Mono, false);
        });
    }
}

/* Utilities for Screen: the pen */

impl Screen {
    fn pen(&mut self, sample: Sample) {
        let down = sample.touching && sample.pressure > THRESHOLD;
        let here = Point::new(sample.x, sample.y);
        match (down, self.contact) {
            (true, Contact::Tap | Contact::Held) | (false, Contact::Up) => {},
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
            .any(|h| h.contains(here));
        let hole = hole || self.nib == Nib::Rest;
        let erase = sample.eraser || self.nib == Nib::Erase;
        self.contact = match (hole, erase) {
            (false, true) => Contact::Erase,
            (false, false) => Contact::Mark,
            (true, _) => Contact::Tap,
        };
        if self.contact == Contact::Tap {
            self.tell(Report::Tap(here));
            return;
        }
        self.pen(sample);
    }

    fn ink(&mut self, sample: Sample) {
        let (Nib::Mark(mark) | Nib::Trace(mark)) = self.nib else {
            return;
        };
        let here = Point::new(sample.x, sample.y);
        let stroke = self
            .stroke
            .get_or_insert_with(|| Ink::new(mark, self.view));
        let dot = stroke.push(here, sample.pressure);
        let from = stroke.previous().unwrap_or(dot);
        let op = stroke.op();
        self.oldest = self.oldest.or(Some(sample));
        let area = self
            .display
            .pixels()
            .segment(from, dot, op, &self.holes);
        self.dirty = self.dirty.join(area);
        let rest = self.rest.take();
        self.rest = Some(match rest {
            Some(rest) => rest.with(here, sample.time),
            None => Rest::new(here, sample.time),
        });
        self.hold();
    }

    /// Once the pen has rested on the stroke being written long enough,
    /// hands it over as the shape it was meant as, if it is one, and the
    /// contact is spent until the pen lifts. If it is none, the stroke
    /// goes on as if the pen had never rested.
    fn hold(&mut self) {
        let marks = matches!(self.nib, Nib::Mark(_));
        let Some(rest) = self
            .rest
            .take_if(|rest| marks && rest.long() >= SNAP)
        else {
            return;
        };
        let least = self
            .view
            .sp(Point::new(LEAST, 0))
            .x
            - self.view.sp(Point::new(0, 0)).x;
        let shape = self
            .stroke
            .as_ref()
            .and_then(Ink::glyph)
            .and_then(|wet| snap::shape(&wet, least));
        let Some(shape) = shape else {
            self.rest = Some(Rest::new(rest.at, rest.last));
            return;
        };
        self.contact = Contact::Held;
        if let Some((seq, wet)) = self.finish() {
            self.tell(Report::Snap { shape, wet, seq });
        }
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
        self.tell(Report::Erase(at));
    }

    fn lift(&mut self) {
        if self.contact == Contact::Erase {
            self.tell(Report::Erased);
        }
        self.contact = Contact::Up;
        self.rest = None;
        if let Some((seq, glyph)) = self.finish() {
            self.tell(Report::Stroke(seq, glyph));
        }
    }

    fn tell(&mut self, report: Report) {
        if self.app.send(report).is_err() && !self.lost {
            say(format_args!(
                "stepanova: the app stopped; quitting"
            ));
            self.lost = true;
        }
    }

    fn patience(&self) -> Duration {
        match self.dirty.empty() {
            true => IDLE,
            false => FLUSH.saturating_sub(self.flushed.elapsed()),
        }
    }

    fn flush(&mut self) {
        if self.dirty.empty() || self.flushed.elapsed() < FLUSH {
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
        say(format_args!(
            "stepanova: {} refreshes, event-to-submit \
             p50 {:?} p95 {:?} max {:?}",
            self.latencies.len(),
            at(50),
            at(95),
            at(100),
        ));
    }
}

/// The four sides of an outline of `area`, `EDGE` pixels thick, as far as
/// they fall on `screen`.
fn sides(area: Area, screen: Area) -> Vec<Area> {
    let Some((x0, y0, x1, y1)) = area.bounds() else {
        return Vec::new();
    };
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    [
        Area::sized(x0, y0, w, EDGE),
        Area::sized(x0, y1 + 1 - EDGE, w, EDGE),
        Area::sized(x0, y0, EDGE, h),
        Area::sized(x1 + 1 - EDGE, y0, EDGE, h),
    ]
    .into_iter()
    .map(|side| side.clip(screen))
    .filter(|side| !side.empty())
    .collect()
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
mod test {
    use super::*;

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
}
