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

use crate::app::Report;
use crate::canvas::ink::Color;
use crate::canvas::ink::Ink;
use crate::canvas::ink::Mark;
use crate::canvas::ink::Nib;
use crate::canvas::ink::Width;
use crate::canvas::viewport::Viewport;
use crate::os::display::Content;
use crate::os::display::Display;
use crate::os::display::Mode;
use crate::os::input::Sample;
use crate::os::log::say;
use crate::os::takeover::Takeover;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
use crate::ui::paint::Class;
use crate::ui::paint::Strip;
use crate::ui::pixels::Palette;
use crate::ui::pixels::WHITE;

/* CONSTANTS */

const FLUSH: Duration = Duration::from_millis(8);
const IDLE: Duration = Duration::from_millis(50);
const LATENCIES: usize = 100_000;
const THRESHOLD: i32 = 40;

/* ENUMERATIONS */

/// What reaches the screen: a pen sample or a command from the app.
pub(crate) enum Input {
    Pen(Sample),
    Cmd(Cmd),
}

/// What the app asks of the screen.
pub(crate) enum Cmd {
    /// Strips to present, and the chrome holes the panel shows after them.
    Frame {
        strips: Vec<Strip>,
        holes: Vec<Area>,
    },
    /// The app holds stroke `seq`: every later strip includes it.
    Retire(u32),
    /// What the pen does from its next contact on.
    Nib(Nib),
    /// Where the page is seen from, for strokes written from now on.
    Viewport(Viewport),
    /// Refreshes the whole panel with a flash, clearing ghosts.
    Clean,
    /// Ends the loop.
    Quit,
}

/// What the pen's current contact with the panel is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Contact {
    Erase,
    Mark,
    Tap,
    Up,
}

/* API STRUCTURES */

/// The panel, the stroke being written, and the strokes in flight.
pub(crate) struct Screen {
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

/* IMPLEMENTATIONS */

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
            holes: Vec::new(),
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

impl From<Sample> for Input {
    fn from(sample: Sample) -> Self {
        Input::Pen(sample)
    }
}

impl From<Cmd> for Input {
    fn from(cmd: Cmd) -> Self {
        Input::Cmd(cmd)
    }
}

/* Utilities for Screen: inputs */

impl Screen {
    /// Handles what arrives within the screen's patience, in order. Returns
    /// whether to go on.
    fn next(&mut self, inputs: &Receiver<Input>) -> bool {
        let first = match inputs.recv_timeout(self.patience()) {
            Err(RecvTimeoutError::Disconnected) => return false,
            Err(RecvTimeoutError::Timeout) => return true,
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

    fn show(&mut self, strip: &Strip) {
        let mut pixels = self.display.pixels();
        let palette = pixels.blit(strip.area, &strip.pixels);
        let mut clip = pixels.within(strip.area);
        self.pending
            .iter()
            .map(|(_, stroke)| stroke)
            .chain(self.stroke.as_ref())
            .for_each(|stroke| stroke.paint(&mut clip, &self.holes));
        let (mode, content) = wave(strip.class, palette);
        self.display
            .refresh(strip.area, mode, content, false);
    }
}

/* Utilities for Screen: the pen */

impl Screen {
    fn pen(&mut self, sample: Sample) {
        let down = sample.touching && sample.pressure > THRESHOLD;
        let here = Point::new(sample.x, sample.y);
        match (down, self.contact) {
            (true, Contact::Tap) | (false, Contact::Up) => {},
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
        let Nib::Mark(mark) = self.nib else {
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
    }

    fn erase(&mut self, at: Point) {
        self.tell(Report::Erase(at));
    }

    fn lift(&mut self) {
        if self.contact == Contact::Erase {
            self.tell(Report::Erased);
        }
        self.contact = Contact::Up;
        let Some(ink) = self.stroke.take() else {
            return;
        };
        let Some(glyph) = ink.glyph() else {
            return;
        };
        self.seq += 1;
        self.pending.push((self.seq, ink));
        self.tell(Report::Stroke(self.seq, glyph));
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
    fn marks_are_fast_only_when_pure_black_and_white() {
        assert_eq!(wave(Class::Mark, Palette::Mono).0, Mode::Pen);
        assert_eq!(wave(Class::Mark, Palette::Gray).0, Mode::Ui);
        assert_eq!(wave(Class::Ui, Palette::Mono).0, Mode::Mono);
        assert_eq!(wave(Class::Page, Palette::Mono).0, Mode::Content);
        let color = wave(Class::Ui, Palette::Color);
        assert_eq!(color, (Mode::Content, Content::Color));
    }
}
