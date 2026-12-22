//! # Input Module
//!
//! Reads the Paper Pro's pen, touchscreen, and power button straight from
//! their Linux event devices, one reader thread per device. Pen samples go to
//! their own channel (the screen's), everything else as [`Event`]s to another.
//! Event times come from the monotonic clock, so they never jump.

use anyhow::Context;
use anyhow::Result;
use libc::CLOCK_MONOTONIC;
use libc::CLOCK_REALTIME;
use libc::POLLIN;
use libc::clock_gettime;
use libc::clockid_t;
use libc::ioctl;
use libc::poll;
use libc::pollfd;
use libc::timespec;

use std::fs;
use std::fs::File;
use std::io::Read;
use std::mem;
use std::os::fd::AsRawFd;
use std::os::fd::RawFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;
use std::time::Instant;

use crate::os::log::say;
use crate::os::takeover;
use crate::ui::geom::Facing;
use crate::ui::geom::Point;

/* CONSTANTS */

const ABS_MT_TRACKING_ID: u16 = 57;
const ABS_MT_TOOL_TYPE: u16 = 55;
const ABS_MT_POSITION_X: u16 = 53;
const ABS_MT_POSITION_Y: u16 = 54;
const BTN_TOOL_RUBBER: u16 = 321;
const BTN_TOOL_PEN: u16 = 320;
const ABS_PRESSURE: u16 = 24;
const ABS_MT_SLOT: u16 = 47;
const BTN_TOUCH: u16 = 330;
const KEY_POWER: u16 = 116;
const SYN_DROPPED: u16 = 3;
const SYN_REPORT: u16 = 0;
const SW_LID: u16 = 0;
const EV_SW: u16 = 5;
const MT_TOOL_PALM: i32 = 2;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;

const EVIOCGNAME: u64 = (2 << 30) | ((NAME as u64) << 16) | (0x45 << 8) | 0x06;
const EVIOCGKEY: u64 = (2 << 30) | ((KEYS as u64) << 16) | (0x45 << 8) | 0x18;
const EVIOCSCLOCKID: u64 = (1 << 30) | (4 << 16) | (0x45 << 8) | 0xa0;
const PEN_MAX_X: i64 = 11180;
const PEN_MAX_Y: i64 = 15340;
const ABSINFO: u64 = 24;
const KEYS: usize = 96;
const SLOTS: usize = 16;
const NAME: usize = 256;
const SIZE: usize = 24;

const PRESS: Duration = Duration::from_millis(500);
/// How long after the pen left the screen a touch is still taken for the
/// palm of the hand that holds it.
const GRACE: Duration = Duration::from_millis(800);
/// How long a pen in range that reports nothing still counts as near: a
/// pen held over the page never keeps so still, but one laid down does.
const HOVER: Duration = Duration::from_secs(3);
/// The longest a touch may last to count as a finger's while the pen is
/// near: palms rest.
const DAB: Duration = Duration::from_millis(250);
/// How long after the pen touched the screen its hand still counts as
/// writing: no touch is a finger's then, however quick.
const WRITES: Duration = Duration::from_millis(500);
/// A wait with no end.
const FOREVER: Duration = Duration::MAX;
/// How often a gesture is told while the fingers still move.
const STEP: Duration = Duration::from_millis(120);
const TRAVEL: i32 = 160;
const SLOP: f64 = 24.0;
const EDGE: i32 = 48;
const ESCAPE: Duration = Duration::from_secs(5);
/// How long the power button is held to leave.
const HOLD: Duration = Duration::from_secs(5);

/* ENUMERATIONS */

/// A decoded event from the touchscreen or the power button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// How many fingers touch the screen, whenever that changes.
    Fingers(usize),
    /// Two fingers moved together, from where they were when the second
    /// landed to where they lifted.
    Pinch { from: [Point; 2], to: [Point; 2] },
    /// Two fingers are moving together, from where they were when the
    /// second landed to where they are now.
    Pinching { from: [Point; 2], to: [Point; 2] },
    /// One finger came in from a side edge of the screen, from one point
    /// to another.
    Swipe(Side, [Point; 2]),
    /// One finger travelled from one point to another, not as an edge
    /// swipe.
    Drag { from: Point, to: Point },
    /// One finger is travelling, from where it landed to where it is now.
    Dragging { from: Point, to: Point },
    /// One finger rested without travelling for a while; it may still be
    /// down, and travel yet.
    Press(Point),
    /// One finger touched and lifted quickly, without travelling.
    Tap(Point),
    /// As a tap, but quicker still, while the pen was near: a finger of
    /// the other hand's, on a button; on the page, more likely a palm.
    Dab(Point),
    /// What the fingers were told to be making is a palm's after all:
    /// nothing comes of it.
    Palm,
    /// The power button was pressed, and let go of before long.
    Power,
    /// The power button is held down: the way out if nothing else works.
    Leave,
    /// The cover was closed, or opened.
    Cover(bool),
    /// The tablet was asleep, and woke.
    Wake,
    /// The tablet is held another way: which.
    Turn(Facing),
}

/// A side edge of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Right,
    Left,
}

/// Which physical device a reader serves.
#[derive(Clone, Copy, Debug)]
enum Source {
    Cover,
    Power,
    Touch,
    Pen,
}

/* API STRUCTURES */

/// One complete pen report, in screen pixels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sample {
    pub(crate) time: Duration,
    pub(crate) pressure: i32,
    pub(crate) touching: bool,
    pub(crate) eraser: bool,
    pub(crate) x: i32,
    pub(crate) y: i32,
}

/* STRUCTURES */

#[derive(Clone, Copy)]
struct Raw {
    time: Duration,
    value: i32,
    kind: u16,
    code: u16,
}

#[derive(Default)]
struct Pen {
    range: (i64, i64),
    pressure: i32,
    touching: bool,
    dropped: bool,
    eraser: bool,
    hover: bool,
    x: i64,
    y: i64,
}

/// The pen as the device reports it on demand, after events were dropped.
struct State {
    pressure: i32,
    touching: bool,
    eraser: bool,
    hover: bool,
    x: i64,
    y: i64,
}

/// Touches as they come, and the gesture they make. A gesture with a
/// contact the screen calls a palm makes no event, and one made `by` the
/// pen, while it is near, none but a dab. The screen says a finger slot's
/// type only when it changes, so each slot keeps its own.
#[derive(Default)]
struct Touch {
    pair: Option<([usize; 2], [Point; 2])>,
    shown: Option<([Point; 2], Instant)>,
    late: bool,
    start: Option<(Point, Duration)>,
    at: [(i32, i32); SLOTS],
    end: Option<[Point; 2]>,
    since: Option<Instant>,
    active: [bool; SLOTS],
    palms: [bool; SLOTS],
    range: (i64, i64),
    size: (i32, i32),
    near: Arc<Near>,
    wandered: bool,
    pressed: bool,
    dropped: bool,
    slot: usize,
    peak: usize,
    palm: bool,
    by: bool,
}

/// Whether the pen is near the screen, as its reader last saw it, for the
/// touchscreen's reader: the time of its last event, in milliseconds of
/// the monotonic clock, whether it was then in range, and when it last
/// touched the screen.
#[derive(Default)]
struct Near {
    range: AtomicBool,
    wrote: AtomicU64,
    seen: AtomicU64,
}

/* IMPLEMENTATIONS */

/// Starts one reader per input device. Pen samples, scaled to a `width` by
/// `height` screen, go to `pen`; touch and button events go to `keys`.
pub(crate) fn listen<P, T>(
    width: i32,
    height: i32,
    pen: Sender<P>,
    keys: Sender<T>,
) -> Result<()>
where
    P: From<Sample> + Send + 'static,
    T: From<Event> + Send + 'static,
{
    let size = (width, height);
    let near = Arc::new(Near::default());
    let file = open(Source::Pen)?;
    let seen = Arc::clone(&near);
    thread::spawn(move || read_pen(file, pen, size, &seen));
    let file = open(Source::Touch)?;
    let touch = Touch::new(&file, size, near);
    let fingers = keys.clone();
    thread::spawn(move || read_touch(file, fingers, touch));
    if let Ok(file) = open(Source::Cover) {
        let covers = keys.clone();
        thread::spawn(move || read_cover(file, covers));
    }
    let file = open(Source::Power)?;
    thread::spawn(move || read_power(file, keys));
    Ok(())
}

impl Event {
    /// The event as it is on a screen turned by `turn` on a panel `panel`
    /// wide and high, where it happened: its points are the screen's, and a
    /// drag that comes in far enough from the side of the screen is a swipe.
    pub(crate) fn seen(self, turn: Facing, panel: (i32, i32)) -> Self {
        let on = |at: Point| turn.screen(at, panel);
        let far = turn.size(panel).0 - 1 - EDGE;
        match self {
            Event::Pinching { from, to } => Event::Pinching {
                from: from.map(on),
                to: to.map(on),
            },
            Event::Pinch { from, to } => Event::Pinch {
                from: from.map(on),
                to: to.map(on),
            },
            Event::Dragging { from, to } => Event::Dragging {
                from: on(from),
                to: on(to),
            },
            Event::Drag { from, to } => {
                let (from, to) = (on(from), on(to));
                match (from.x, to.x - from.x) {
                    (x, travel) if x > far && -travel >= TRAVEL => {
                        Event::Swipe(Side::Right, [from, to])
                    },
                    (x, travel) if x < EDGE && travel >= TRAVEL => {
                        Event::Swipe(Side::Left, [from, to])
                    },
                    _ => Event::Drag { from, to },
                }
            },
            Event::Press(at) => Event::Press(on(at)),
            Event::Tap(at) => Event::Tap(on(at)),
            Event::Dab(at) => Event::Dab(on(at)),
            other => other,
        }
    }
}

impl Source {
    fn marker(self) -> &'static str {
        match self {
            Source::Power => "powerkey",
            Source::Cover => "hall",
            Source::Touch => "touch",
            Source::Pen => "marker",
        }
    }
}

impl Sample {
    /// How long ago the pen reported this sample. A time ahead of the
    /// monotonic clock means the device ignored the switch to it, so the
    /// sample is measured against the realtime clock instead.
    pub(crate) fn age(&self) -> Duration {
        [CLOCK_MONOTONIC, CLOCK_REALTIME]
            .into_iter()
            .map(now)
            .find(|t| *t >= self.time)
            .map_or(Duration::ZERO, |t| t - self.time)
    }
}

impl Pen {
    fn apply(&mut self, raw: Raw) {
        match (raw.kind, raw.code) {
            (EV_KEY, BTN_TOOL_RUBBER) => self.eraser = raw.value != 0,
            (EV_KEY, BTN_TOOL_PEN) => self.hover = raw.value != 0,
            (EV_KEY, BTN_TOUCH) => self.touching = raw.value != 0,
            (EV_ABS, ABS_PRESSURE) => self.pressure = raw.value,
            (EV_ABS, ABS_X) => self.x = raw.value.into(),
            (EV_ABS, ABS_Y) => self.y = raw.value.into(),
            _ => {},
        }
    }

    fn settle(&mut self, state: State) {
        self.pressure = state.pressure;
        self.touching = state.touching;
        self.eraser = state.eraser;
        self.hover = state.hover;
        self.x = state.x;
        self.y = state.y;
    }

    /// Whether the pen is in range of the screen.
    fn near(&self) -> bool {
        self.hover || self.eraser || self.touching
    }

    fn sample(&self, time: Duration, width: i32, height: i32) -> Sample {
        let x = self.x * i64::from(width - 1) / self.range.0.max(1);
        let y = self.y * i64::from(height - 1) / self.range.1.max(1);
        Sample {
            pressure: self.pressure,
            touching: self.touching,
            eraser: self.eraser,
            x: x as i32,
            y: y as i32,
            time,
        }
    }
}

impl Pen {
    fn new(file: &File) -> Self {
        let x = maximum(file, ABS_X).unwrap_or(PEN_MAX_X);
        let y = maximum(file, ABS_Y).unwrap_or(PEN_MAX_Y);
        Self {
            range: (x, y),
            ..Self::default()
        }
    }
}

impl Source {}

impl Near {
    /// Notes an event of the pen's, whether it is in range, and whether it
    /// touches the screen.
    fn mark(&self, range: bool, touches: bool) {
        let now = millis();
        self.seen
            .store(now, Ordering::Relaxed);
        self.range
            .store(range, Ordering::Relaxed);
        if touches {
            self.wrote
                .store(now, Ordering::Relaxed);
        }
    }

    /// Whether the pen touches the screen, or did a moment ago, as between
    /// the strokes of a word.
    fn writes(&self) -> bool {
        let wrote = self.wrote.load(Ordering::Relaxed);
        let ago = Duration::from_millis(millis().saturating_sub(wrote));
        wrote > 0 && ago < WRITES
    }

    /// Whether the pen is in range, or was a moment ago. One that stays in
    /// range but reports nothing more, laid on the screen or lost, is no
    /// longer near after a while, so touch never stays off.
    fn near(&self) -> bool {
        let seen = self.seen.load(Ordering::Relaxed);
        let ago = Duration::from_millis(millis().saturating_sub(seen));
        let patience = match self.range.load(Ordering::Relaxed) {
            false => GRACE,
            true => HOVER,
        };
        seen > 0 && ago < patience
    }
}

impl Touch {
    fn new(file: &File, size: (i32, i32), near: Arc<Near>) -> Self {
        let x = maximum(file, ABS_MT_POSITION_X);
        let y = maximum(file, ABS_MT_POSITION_Y);
        let fallback = (i64::from(size.0 - 1), i64::from(size.1 - 1));
        Self {
            range: (x.unwrap_or(fallback.0), y.unwrap_or(fallback.1)),
            size,
            near,
            ..Self::default()
        }
    }

    /// Applies one event. After the kernel reports dropped events, the
    /// events up to the next report are ignored and every finger counts as
    /// lifted, so touch never stays stuck on a release it missed.
    fn apply(&mut self, raw: Raw) -> Option<Event> {
        match (raw.kind, raw.code) {
            (EV_SYN, SYN_DROPPED) => Some(self.lose()),
            (EV_SYN, _) if self.dropped => {
                self.dropped = false;
                None
            },
            _ if self.dropped => None,
            (EV_ABS, ABS_MT_TRACKING_ID) => self.track(raw),
            (EV_ABS, ABS_MT_TOOL_TYPE) => self.tool(raw),
            (EV_ABS, ABS_MT_POSITION_X) => self.moved(raw, 0),
            (EV_ABS, ABS_MT_POSITION_Y) => self.moved(raw, 1),
            (EV_ABS, ABS_MT_SLOT) => self.select(raw),
            (EV_SYN, _) => self.begin(raw.time),
            _ => None,
        }
    }
}

impl Touch {
    fn select(&mut self, raw: Raw) -> Option<Event> {
        let slot = usize::try_from(raw.value).unwrap_or(0);
        self.slot = slot.min(SLOTS - 1);
        None
    }

    fn moved(&mut self, raw: Raw, axis: usize) -> Option<Event> {
        let at = &mut self.at[self.slot];
        match axis {
            0 => at.0 = scale(raw.value, self.range.0, self.size.0),
            _ => at.1 = scale(raw.value, self.range.1, self.size.1),
        }
        None
    }

    /// Reads back the slot the device is on, which a drop may have hidden.
    fn resync(&mut self, fd: RawFd) {
        if let Some(info) = absinfo(fd, ABS_MT_SLOT) {
            let slot = usize::try_from(info[0]).unwrap_or(0);
            self.slot = slot.min(SLOTS - 1);
        }
    }

    fn tool(&mut self, raw: Raw) -> Option<Event> {
        self.palms[self.slot] = raw.value == MT_TOOL_PALM;
        None
    }

    /// Whether the gesture is not a finger's to make freely.
    fn hushed(&self) -> bool {
        self.palm || self.by
    }

    fn lose(&mut self) -> Event {
        self.active = [false; SLOTS];
        self.dropped = true;
        self.reset();
        Event::Fingers(0)
    }

    /// Forgets the gesture made so far.
    fn reset(&mut self) {
        self.wandered = false;
        self.pressed = false;
        self.late = false;
        self.start = None;
        self.since = None;
        self.shown = None;
        self.palm = false;
        self.pair = None;
        self.end = None;
        self.by = false;
        self.peak = 0;
    }

    /// What comes of the fingers staying as they are: the move held back
    /// since it was last told, or the press a lone finger makes by resting
    /// still for long enough, made once, while it is still down.
    fn tick(&mut self) -> Option<Event> {
        self.by |= self.near.near();
        if self.wait() > Duration::ZERO {
            return None;
        }
        if mem::take(&mut self.late) {
            return self.moving();
        }
        self.pressed = true;
        Some(Event::Press(self.point(self.slot)))
    }

    /// How long until something comes of the fingers staying as they are.
    fn wait(&self) -> Duration {
        if let (true, Some((_, at))) = (self.late, self.shown) {
            return STEP.saturating_sub(at.elapsed());
        }
        let lone = self.peak == 1 && !self.pressed;
        let still = !self.wandered && !self.hushed();
        match (lone && still, self.since) {
            (true, Some(since)) => PRESS.saturating_sub(since.elapsed()),
            _ => FOREVER,
        }
    }

    fn begin(&mut self, time: Duration) -> Option<Event> {
        let live: Vec<usize> = (0..SLOTS)
            .filter(|s| self.active[*s])
            .collect();
        if let (None, [slot]) = (self.start, live.as_slice()) {
            self.start = Some((self.point(*slot), time));
            self.since = Some(Instant::now());
        }
        if let (None, [a, b]) = (self.pair, live.as_slice()) {
            let from = [self.point(*a), self.point(*b)];
            self.pair = Some(([*a, *b], from));
            self.shown = None;
        }
        if let Some((from, _)) = self.start {
            self.wandered |= self.point(self.slot).gap(from) > SLOP;
        }
        self.palm |= live
            .iter()
            .any(|slot| self.palms[*slot]);
        self.by |= !live.is_empty() && self.near.near();
        let told = self.shown.is_some() || self.pressed;
        if self.hushed() && told {
            (self.shown, self.pressed) = (None, false);
            return Some(Event::Palm);
        }
        self.moving()
    }

    /// The drag or the pinch being made, if it is to be told now.
    fn moving(&mut self) -> Option<Event> {
        match (self.count(), self.peak) {
            (1, 1) => self.dragging(),
            (2, _) => self.pinching(),
            _ => None,
        }
    }

    /// The drag a lone finger is making.
    fn dragging(&mut self) -> Option<Event> {
        let (from, _) = self.start?;
        let to = self.point(self.slot);
        self.tell([from; 2], [to; 2])
            .then_some(Event::Dragging { from, to })
    }

    /// The pinch two fingers are making.
    fn pinching(&mut self) -> Option<Event> {
        let (slots, from) = self.pair?;
        let to = slots.map(|s| self.point(s));
        self.tell(from, to)
            .then_some(Event::Pinching { from, to })
    }

    /// Whether a gesture from `from` that has come to `to` is to be told
    /// now: once it moved since it last was, and no more often than every
    /// `STEP`, or, held back for that, once the step is over.
    fn tell(&mut self, from: [Point; 2], to: [Point; 2]) -> bool {
        let (last, due) = match self.shown {
            Some((last, at)) => (last, at.elapsed() >= STEP),
            None => (from, true),
        };
        let moved = last
            .iter()
            .zip(&to)
            .any(|(a, b)| a.gap(*b) > SLOP);
        let told = moved && due && !self.hushed();
        self.late = moved && !due && !self.hushed();
        if told {
            self.shown = Some((to, Instant::now()));
        }
        told
    }

    fn track(&mut self, raw: Raw) -> Option<Event> {
        self.active[self.slot] = raw.value != -1;
        let count = self.count();
        self.peak = self.peak.max(count);
        if let (1, Some((slots, _)), None) = (count, self.pair, self.end) {
            self.end = Some(slots.map(|s| self.point(s)));
        }
        self.by |= count > 0 && self.near.near();
        if count > 0 {
            return (!self.hushed()).then_some(Event::Fingers(count));
        }
        let gesture = self.gesture(raw.time);
        self.reset();
        Some(gesture.unwrap_or(Event::Fingers(0)))
    }

    fn gesture(&self, time: Duration) -> Option<Event> {
        if self.palm {
            return None;
        }
        if let (2, false, Some((slots, from))) = (self.peak, self.by, self.pair)
        {
            let to = self
                .end
                .unwrap_or(slots.map(|s| self.point(s)));
            let moved = from
                .iter()
                .zip(&to)
                .any(|(a, b)| a.gap(*b) > SLOP);
            return moved.then_some(Event::Pinch { from, to });
        }
        let (from, began) = self.start?;
        let here = self.point(self.slot);
        let held = time.saturating_sub(began);
        let near = here.gap(from) <= SLOP;
        if self.by {
            let quick = self.peak == 1 && near && held < DAB;
            let dabs = quick && !self.near.writes();
            return dabs.then_some(Event::Dab(here));
        }
        match (self.peak, from.x) {
            (1, _) if near && self.pressed => None,
            (1, _) if near && held < PRESS => Some(Event::Tap(here)),
            (1, _) if near && held >= PRESS => Some(Event::Press(here)),
            (1, _) if !near => Some(Event::Drag { from, to: here }),
            _ => None,
        }
    }

    fn count(&self) -> usize {
        self.active
            .iter()
            .filter(|a| **a)
            .count()
    }

    fn point(&self, slot: usize) -> Point {
        Point::new(self.at[slot].0, self.at[slot].1)
    }
}

/* Utilities for listen */

fn open(source: Source) -> Result<File> {
    let file = locate(source.marker()).with_context(|| {
        format!("No input device named *{}*.", source.marker())
    })?;
    monotonic(&file);
    Ok(file)
}

/// Reads the pen, sending its samples to `tx`, and telling `near` how
/// near it is at each report.
fn read_pen<P>(file: File, tx: Sender<P>, size: (i32, i32), near: &Near)
where
    P: From<Sample>,
{
    let mut pen = Pen::new(&file);
    let fd = file.as_raw_fd();
    if let Some(now) = state(fd) {
        pen.settle(now);
    }
    stream(file, |raw| {
        let Some(raw) = raw else {
            return Some(FOREVER);
        };
        let sample = pen_event(&mut pen, raw, size, || state(fd));
        if raw.kind == EV_SYN {
            near.mark(pen.near(), pen.touching);
        }
        let sent = sample.is_none_or(|s| tx.send(s.into()).is_ok());
        sent.then_some(FOREVER)
    });
}

/// Reads the touchscreen, sending its events to `tx`; a lone finger
/// resting still makes a press while it is still down.
fn read_touch<T>(file: File, tx: Sender<T>, mut touch: Touch)
where
    T: From<Event>,
{
    let fd = file.as_raw_fd();
    stream(file, |raw| {
        let dropped = touch.dropped;
        let event = match raw {
            Some(raw) => touch.apply(raw),
            None => touch.tick(),
        };
        if dropped && !touch.dropped {
            touch.resync(fd);
        }
        let sent = event.is_none_or(|e| tx.send(e.into()).is_ok());
        sent.then(|| touch.wait())
    });
}

/// Reads the power button, sending its events to `tx`. Held, it bounds the
/// exit it asks for, so that it works even when the app thread is stalled.
fn read_power<T>(file: File, tx: Sender<T>)
where
    T: From<Event>,
{
    let mut since = None;
    stream(file, |raw| {
        let event = pressed(&mut since, raw.map(|raw| (raw, Instant::now())));
        if event == Some(Event::Leave) {
            takeover::bound(ESCAPE);
        }
        let sent = event.is_none_or(|e| tx.send(e.into()).is_ok());
        let left = |since: Instant| HOLD.saturating_sub(since.elapsed());
        sent.then(|| since.map_or(FOREVER, left))
    });
}

/// What the power button makes of `raw`, an event of its own at a time, or
/// of nothing for as long as it may be held; `since` is when it went down,
/// while it is.
fn pressed(
    since: &mut Option<Instant>,
    raw: Option<(Raw, Instant)>,
) -> Option<Event> {
    let Some((raw, now)) = raw else {
        return since.take().map(|_| Event::Leave);
    };
    match (raw.kind, raw.code, raw.value) {
        (EV_KEY, KEY_POWER, 0) => since.take().map(|_| Event::Power),
        (EV_KEY, KEY_POWER, 1) => {
            *since = Some(now);
            None
        },
        _ => None,
    }
}

/// Reads the sensor that tells the cover, sending its events to `tx`.
fn read_cover<T>(file: File, tx: Sender<T>)
where
    T: From<Event>,
{
    stream(file, |raw| {
        let event = raw
            .filter(|raw| (raw.kind, raw.code) == (EV_SW, SW_LID))
            .map(|raw| Event::Cover(raw.value == 1));
        let sent = event.is_none_or(|e| tx.send(e.into()).is_ok());
        sent.then_some(FOREVER)
    });
}

/// Feeds `feed` each event `file` reports, and `None` each time the wait
/// `feed` last asked for passes with none, until `feed` answers `None`.
fn stream<F>(mut file: File, mut feed: F)
where
    F: FnMut(Option<Raw>) -> Option<Duration>,
{
    let mut bytes = [0u8; SIZE * 64];
    let mut wait = Some(FOREVER);
    while let Some(patience) = wait {
        wait = match ready(&file, patience) {
            true => drain(&mut file, &mut bytes, &mut feed),
            false => feed(None),
        };
    }
}

/// Feeds `feed` what one read of `file` gives; the wait it last asked for.
fn drain<F>(file: &mut File, bytes: &mut [u8], feed: &mut F) -> Option<Duration>
where
    F: FnMut(Option<Raw>) -> Option<Duration>,
{
    let n = file
        .read(bytes)
        .ok()
        .filter(|n| *n > 0)?;
    let (chunks, _) = bytes[..n].as_chunks::<SIZE>();
    chunks
        .iter()
        .map(decode)
        .try_fold(FOREVER, |_, raw| feed(Some(raw)))
}

/// Whether `file` has events to read before `wait` passes.
fn ready(file: &File, wait: Duration) -> bool {
    let timeout = match wait == FOREVER {
        false => wait
            .as_micros()
            .div_ceil(1000)
            .min(i32::MAX as u128) as i32,
        true => -1,
    };
    let mut asked = pollfd {
        fd: file.as_raw_fd(),
        events: POLLIN,
        revents: 0,
    };
    unsafe { poll(&mut asked, 1, timeout) != 0 }
}

/// The sample a pen event completes. Samples come only at reports. After
/// the kernel reports dropped events, the pen counts as lifted, which ends
/// any stroke where it was last seen, and the events up to the next report
/// are ignored, so a half-updated point never becomes a sample; the pen is
/// then as `query` reads it from the device, landing again if still down.
fn pen_event(
    pen: &mut Pen,
    raw: Raw,
    size: (i32, i32),
    query: impl Fn() -> Option<State>,
) -> Option<Sample> {
    let (w, h) = size;
    match (raw.kind, raw.code) {
        (EV_SYN, SYN_DROPPED) => {
            say(format_args!(
                "stepanova: input: pen events dropped"
            ));
            pen.touching = false;
            pen.dropped = true;
            Some(pen.sample(raw.time, w, h))
        },
        (EV_SYN, SYN_REPORT) if pen.dropped => {
            pen.dropped = false;
            pen.settle(query()?);
            Some(pen.sample(raw.time, w, h))
        },
        (EV_SYN, SYN_REPORT) => Some(pen.sample(raw.time, w, h)),
        (EV_SYN, _) => None,
        _ if pen.dropped => None,
        _ => {
            pen.apply(raw);
            None
        },
    }
}

fn scale(value: i32, range: i64, size: i32) -> i32 {
    (i64::from(value) * i64::from(size - 1) / range.max(1)) as i32
}

fn decode(chunk: &[u8; SIZE]) -> Raw {
    let word =
        |i: usize| i64::from_le_bytes(chunk[i..i + 8].try_into().unwrap());
    let half = |i: usize| u16::from_le_bytes([chunk[i], chunk[i + 1]]);
    let secs = Duration::from_secs(word(0).max(0) as u64);
    let micros = Duration::from_micros(word(8).max(0) as u64);
    Raw {
        value: i32::from_le_bytes(chunk[20..24].try_into().unwrap()),
        time: secs + micros,
        kind: half(16),
        code: half(18),
    }
}

fn locate(marker: &str) -> Option<File> {
    let mut nodes: Vec<PathBuf> = fs::read_dir("/dev/input")
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("event"))
        })
        .collect();
    nodes.sort();
    nodes
        .iter()
        .filter_map(|path| File::open(path).ok())
        .find(|file| {
            name(file).is_some_and(|n| n.to_lowercase().contains(marker))
        })
}

/// Milliseconds of the monotonic clock.
fn millis() -> u64 {
    now(CLOCK_MONOTONIC).as_millis() as u64
}

fn now(clock: clockid_t) -> Duration {
    let mut spec = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { clock_gettime(clock, &mut spec) };
    let secs = Duration::from_secs(spec.tv_sec.max(0) as u64);
    secs + Duration::from_nanos(spec.tv_nsec.max(0) as u64)
}

fn monotonic(file: &File) {
    let clock = CLOCK_MONOTONIC;
    let fd = file.as_raw_fd();
    let _ = unsafe { ioctl(fd, EVIOCSCLOCKID as _, &clock) };
}

fn maximum(file: &File, axis: u16) -> Option<i64> {
    let info = absinfo(file.as_raw_fd(), axis)?;
    (info[2] > 0).then_some(i64::from(info[2]))
}

/// An axis's value, minimum, maximum, fuzz, flat, and resolution.
fn absinfo(fd: RawFd, axis: u16) -> Option<[i32; 6]> {
    let request =
        (2 << 30) | (ABSINFO << 16) | (0x45 << 8) | (0x40 + u64::from(axis));
    let mut info = [0i32; 6];
    let status = unsafe { ioctl(fd, request as _, info.as_mut_ptr()) };
    (status >= 0).then_some(info)
}

/// The pen as the device at `fd` has it now.
fn state(fd: RawFd) -> Option<State> {
    let mut keys = [0u8; KEYS];
    let status = unsafe { ioctl(fd, EVIOCGKEY as _, keys.as_mut_ptr()) };
    if status < 0 {
        return None;
    }
    let held = |code: u16| keys[usize::from(code / 8)] & (1 << (code % 8)) != 0;
    let value = |axis| absinfo(fd, axis).map(|info| info[0]);
    Some(State {
        pressure: value(ABS_PRESSURE)?,
        touching: held(BTN_TOUCH),
        eraser: held(BTN_TOOL_RUBBER),
        hover: held(BTN_TOOL_PEN),
        x: value(ABS_X)?.into(),
        y: value(ABS_Y)?.into(),
    })
}

fn name(file: &File) -> Option<String> {
    let mut buffer = [0u8; NAME];
    let fd = file.as_raw_fd();
    let len = unsafe { ioctl(fd, EVIOCGNAME as _, buffer.as_mut_ptr()) };
    let len = usize::try_from(len)
        .ok()?
        .min(NAME);
    let text = buffer[..len]
        .split(|b| *b == 0)
        .next()?;
    Some(String::from_utf8_lossy(text).into_owned())
}

#[cfg(test)]
mod test {
    use super::*;

    fn event(kind: u16, code: u16, value: i32) -> [u8; SIZE] {
        let mut bytes = [0u8; SIZE];
        bytes[0..8].copy_from_slice(&5i64.to_le_bytes());
        bytes[16..18].copy_from_slice(&kind.to_le_bytes());
        bytes[18..20].copy_from_slice(&code.to_le_bytes());
        bytes[20..24].copy_from_slice(&value.to_le_bytes());
        bytes
    }

    #[test]
    fn the_power_button_is_pressed_once_let_go_of_and_held_leaves() {
        let key = |value| {
            let raw = decode(&event(EV_KEY, KEY_POWER, value));
            Some((raw, Instant::now()))
        };
        let mut since = None;
        assert_eq!(pressed(&mut since, key(1)), None);
        assert!(since.is_some(), "it may be held yet");
        assert_eq!(pressed(&mut since, key(0)), Some(Event::Power));
        assert_eq!(
            pressed(&mut since, key(0)),
            None,
            "let go of once"
        );
        pressed(&mut since, key(1));
        assert_eq!(pressed(&mut since, None), Some(Event::Leave));
        assert_eq!(
            pressed(&mut since, key(0)),
            None,
            "and no press after"
        );
    }

    #[test]
    fn a_swipe_comes_in_from_the_sides_of_the_screen_as_it_is_turned() {
        let panel = (1620, 2160);
        let drag = |from: (i32, i32), to: (i32, i32)| Event::Drag {
            from: Point::new(from.0, from.1),
            to: Point::new(to.0, to.1),
        };
        let side = |event: Event, turn| match event.seen(turn, panel) {
            Event::Swipe(side, _) => Some(side),
            _ => None,
        };
        let across = drag((5, 1000), (400, 1000));
        assert_eq!(side(across, Facing::Up), Some(Side::Left));
        assert_eq!(side(across, Facing::Down), Some(Side::Right));
        assert_eq!(side(across, Facing::Left), None, "from the top");
        let down = drag((800, 5), (800, 400));
        assert_eq!(side(down, Facing::Up), None);
        assert_eq!(side(down, Facing::Right), Some(Side::Left));
        assert_eq!(side(down, Facing::Left), Some(Side::Right));
        let short = drag((5, 1000), (100, 1000));
        assert_eq!(side(short, Facing::Up), None);
    }

    #[test]
    fn a_pinch_ends_where_both_fingers_were_when_one_lifted() {
        let mut touch = Touch {
            range: (1619, 2159),
            size: (1620, 2160),
            ..Touch::default()
        };
        let frames = [
            event(EV_ABS, ABS_MT_SLOT, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, 1),
            event(EV_ABS, ABS_MT_POSITION_X, 400),
            event(EV_ABS, ABS_MT_POSITION_Y, 1000),
            event(EV_ABS, ABS_MT_SLOT, 1),
            event(EV_ABS, ABS_MT_TRACKING_ID, 2),
            event(EV_ABS, ABS_MT_POSITION_X, 800),
            event(EV_ABS, ABS_MT_POSITION_Y, 1000),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_SLOT, 0),
            event(EV_ABS, ABS_MT_POSITION_X, 300),
            event(EV_ABS, ABS_MT_SLOT, 1),
            event(EV_ABS, ABS_MT_POSITION_X, 900),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_SLOT, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, -1),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_SLOT, 1),
            event(EV_ABS, ABS_MT_POSITION_X, 960),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, -1),
        ];
        let last = frames
            .iter()
            .map(|f| touch.apply(decode(f)))
            .last()
            .flatten();
        let to = [Point::new(300, 1000), Point::new(900, 1000)];
        let Some(Event::Pinch { to: end, .. }) = last else {
            panic!("expected a pinch, got {last:?}");
        };
        assert_eq!(
            end, to,
            "the drift of the last finger does not count"
        );
    }

    #[test]
    fn a_touch_held_under_half_a_second_is_a_tap() {
        let mut touch = Touch {
            range: (1619, 2159),
            size: (1620, 2160),
            ..Touch::default()
        };
        let timed = |kind, code, value, micros: i64| {
            let mut frame = event(kind, code, value);
            frame[8..16].copy_from_slice(&micros.to_le_bytes());
            frame
        };
        let frames = [
            timed(EV_ABS, ABS_MT_SLOT, 0, 0),
            timed(EV_ABS, ABS_MT_TRACKING_ID, 7, 0),
            timed(EV_ABS, ABS_MT_POSITION_X, 300, 0),
            timed(EV_ABS, ABS_MT_POSITION_Y, 400, 0),
            timed(EV_SYN, 0, 0, 0),
            timed(EV_ABS, ABS_MT_TRACKING_ID, -1, 450_000),
        ];
        let last = frames
            .iter()
            .map(|f| touch.apply(decode(f)))
            .last();
        assert_eq!(last, Some(Some(Event::Tap(Point::new(300, 400)))));
    }

    #[test]
    fn dropped_pen_events_lift_and_never_make_a_sample() {
        let mut pen = Pen {
            range: (PEN_MAX_X, PEN_MAX_Y),
            ..Pen::default()
        };
        let frames = [
            event(EV_KEY, BTN_TOUCH, 1),
            event(EV_ABS, ABS_X, 100),
            event(EV_ABS, ABS_Y, 100),
            event(EV_SYN, SYN_REPORT, 0),
            event(EV_ABS, ABS_X, 11180),
            event(EV_SYN, SYN_DROPPED, 0),
            event(EV_ABS, ABS_Y, 15340),
            event(EV_SYN, SYN_REPORT, 0),
        ];
        let out: Vec<Sample> = frames
            .iter()
            .map(decode)
            .filter_map(|raw| pen_event(&mut pen, raw, (1620, 2160), || None))
            .collect();
        let touching: Vec<bool> = out
            .iter()
            .map(|s| s.touching)
            .collect();
        assert_eq!(touching, [true, false]);
        assert!(out.iter().all(|s| s.y < 100));
    }

    #[test]
    fn a_pen_still_down_after_a_drop_lands_again() {
        let mut pen = Pen {
            range: (PEN_MAX_X, PEN_MAX_Y),
            ..Pen::default()
        };
        let down = || {
            Some(State {
                pressure: 900,
                touching: true,
                eraser: false,
                hover: true,
                x: PEN_MAX_X / 2,
                y: PEN_MAX_Y / 2,
            })
        };
        let frames = [
            event(EV_KEY, BTN_TOUCH, 1),
            event(EV_SYN, SYN_REPORT, 0),
            event(EV_SYN, SYN_DROPPED, 0),
            event(EV_ABS, ABS_X, 5),
            event(EV_SYN, SYN_REPORT, 0),
        ];
        let out: Vec<Sample> = frames
            .iter()
            .map(decode)
            .filter_map(|raw| pen_event(&mut pen, raw, (1620, 2160), down))
            .collect();
        let touching: Vec<bool> = out
            .iter()
            .map(|s| s.touching)
            .collect();
        assert_eq!(
            touching,
            [true, false, true],
            "lifted, then down again"
        );
        let last = out.last().unwrap();
        assert_eq!((last.x, last.y, last.pressure), (809, 1079, 900));
    }

    #[test]
    fn decodes_and_scales_pen_report() {
        let mut pen = Pen {
            range: (PEN_MAX_X, PEN_MAX_Y),
            ..Pen::default()
        };
        let frames = [
            event(EV_ABS, ABS_X, 11180),
            event(EV_ABS, ABS_Y, 0),
            event(EV_ABS, ABS_PRESSURE, 2048),
            event(EV_KEY, BTN_TOUCH, 1),
            event(EV_SYN, 0, 0),
        ];
        let out: Vec<Sample> = frames
            .iter()
            .map(decode)
            .filter_map(|raw| pen_event(&mut pen, raw, (1620, 2160), || None))
            .collect();
        let [sample] = out.as_slice() else {
            panic!("expected one pen sample, got {out:?}");
        };
        assert_eq!((sample.x, sample.y), (1619, 0));
        assert!(sample.touching && !sample.eraser);
        assert_eq!(sample.pressure, 2048);
        assert_eq!(sample.time, Duration::from_secs(5));
    }

    #[test]
    fn counts_fingers() {
        let mut touch = Touch::default();
        let count = (0..5)
            .flat_map(|s| {
                [
                    event(EV_ABS, ABS_MT_SLOT, s),
                    event(EV_ABS, ABS_MT_TRACKING_ID, s + 100),
                ]
            })
            .filter_map(|f| touch.apply(decode(&f)))
            .last();
        assert_eq!(count, Some(Event::Fingers(5)));
    }

    fn contact(x: i32, y: i32, lift: (i32, i32)) -> Vec<Option<Event>> {
        let mut touch = Touch {
            range: (1619, 2159),
            size: (1620, 2160),
            ..Touch::default()
        };
        [
            event(EV_ABS, ABS_MT_SLOT, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, 7),
            event(EV_ABS, ABS_MT_POSITION_X, x),
            event(EV_ABS, ABS_MT_POSITION_Y, y),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_POSITION_X, lift.0),
            event(EV_ABS, ABS_MT_POSITION_Y, lift.1),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, -1),
        ]
        .iter()
        .map(|f| touch.apply(decode(f)))
        .collect()
    }

    #[test]
    fn touch_recovers_from_dropped_events() {
        let mut touch = Touch {
            range: (1619, 2159),
            size: (1620, 2160),
            ..Touch::default()
        };
        let lost = [
            event(EV_ABS, ABS_MT_SLOT, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, 7),
            event(EV_ABS, ABS_MT_POSITION_X, 100),
            event(EV_SYN, 0, 0),
            event(EV_SYN, SYN_DROPPED, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, -1),
            event(EV_SYN, 0, 0),
        ];
        lost.iter().for_each(|f| {
            let _ = touch.apply(decode(f));
        });
        let tap = [
            event(EV_ABS, ABS_MT_TRACKING_ID, 8),
            event(EV_ABS, ABS_MT_POSITION_X, 300),
            event(EV_ABS, ABS_MT_POSITION_Y, 400),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, -1),
        ];
        let events: Vec<Option<Event>> = tap
            .iter()
            .map(|f| touch.apply(decode(f)))
            .collect();
        let at = Point::new(300, 400);
        assert_eq!(events.last(), Some(&Some(Event::Tap(at))));
    }

    #[test]
    fn two_fingers_moving_together_pinch() {
        let mut touch = Touch {
            range: (1619, 2159),
            size: (1620, 2160),
            ..Touch::default()
        };
        let finger = |slot, id, x, y| {
            [
                event(EV_ABS, ABS_MT_SLOT, slot),
                event(EV_ABS, ABS_MT_TRACKING_ID, id),
                event(EV_ABS, ABS_MT_POSITION_X, x),
                event(EV_ABS, ABS_MT_POSITION_Y, y),
            ]
        };
        let lift = |slot| {
            [
                event(EV_ABS, ABS_MT_SLOT, slot),
                event(EV_ABS, ABS_MT_TRACKING_ID, -1),
            ]
        };
        let frames: Vec<[u8; SIZE]> = finger(0, 1, 400, 1000)
            .into_iter()
            .chain(finger(1, 2, 600, 1000))
            .chain([event(EV_SYN, 0, 0)])
            .chain([event(EV_ABS, ABS_MT_SLOT, 0)])
            .chain([event(EV_ABS, ABS_MT_POSITION_X, 300)])
            .chain([event(EV_ABS, ABS_MT_SLOT, 1)])
            .chain([event(EV_ABS, ABS_MT_POSITION_X, 700)])
            .chain([event(EV_SYN, 0, 0)])
            .chain(lift(0))
            .chain(lift(1))
            .collect();
        let made: Vec<Event> = frames
            .iter()
            .filter_map(|f| touch.apply(decode(f)))
            .collect();
        let from = [Point::new(400, 1000), Point::new(600, 1000)];
        let to = [Point::new(300, 1000), Point::new(700, 1000)];
        assert!(
            made.contains(&Event::Pinching { from, to }),
            "told while the fingers move: {made:?}"
        );
        assert_eq!(made.last(), Some(&Event::Pinch { from, to }));
    }

    #[test]
    fn resting_then_lifting_is_a_press() {
        let mut touch = Touch {
            range: (1619, 2159),
            size: (1620, 2160),
            ..Touch::default()
        };
        let at = |secs: i64, kind, code, value| {
            let mut bytes = event(kind, code, value);
            bytes[0..8].copy_from_slice(&secs.to_le_bytes());
            bytes
        };
        let last = [
            at(5, EV_ABS, ABS_MT_SLOT, 0),
            at(5, EV_ABS, ABS_MT_TRACKING_ID, 9),
            at(5, EV_ABS, ABS_MT_POSITION_X, 300),
            at(5, EV_ABS, ABS_MT_POSITION_Y, 400),
            at(5, EV_SYN, 0, 0),
            at(6, EV_ABS, ABS_MT_TRACKING_ID, -1),
        ]
        .iter()
        .filter_map(|f| touch.apply(decode(f)))
        .last();
        assert_eq!(last, Some(Event::Press(Point::new(300, 400))));
    }

    /// A finger landing at (300, 400) on a screen of Paper Pro size, the pen
    /// as `near` says, and what each event made.
    fn landed(near: &Arc<Near>) -> (Touch, Vec<Option<Event>>) {
        let mut touch = Touch {
            range: (1619, 2159),
            size: (1620, 2160),
            near: Arc::clone(near),
            ..Touch::default()
        };
        let made = [
            event(EV_ABS, ABS_MT_SLOT, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, 9),
            event(EV_ABS, ABS_MT_POSITION_X, 300),
            event(EV_ABS, ABS_MT_POSITION_Y, 400),
            event(EV_SYN, 0, 0),
        ]
        .iter()
        .map(|f| touch.apply(decode(f)))
        .collect();
        (touch, made)
    }

    #[test]
    fn a_finger_resting_still_presses_before_it_lifts() {
        let near = Arc::new(Near::default());
        let (mut touch, _) = landed(&near);
        assert!(touch.wait() > Duration::ZERO, "not yet");
        assert_eq!(touch.tick(), None);
        touch.since = Instant::now().checked_sub(PRESS);
        assert_eq!(touch.wait(), Duration::ZERO);
        let press = Some(Event::Press(Point::new(300, 400)));
        assert_eq!(touch.tick(), press, "pressed while still down");
        assert_eq!(touch.wait(), FOREVER, "once");
        let lift = event(EV_ABS, ABS_MT_TRACKING_ID, -1);
        let lifted = touch.apply(decode(&lift));
        assert_eq!(
            lifted,
            Some(Event::Fingers(0)),
            "the lift makes no tap"
        );
    }

    #[test]
    fn touches_while_the_pen_is_near_are_a_palms() {
        let near = Arc::new(Near::default());
        near.mark(true, false);
        let (mut touch, made) = landed(&near);
        assert!(made.iter().all(Option::is_none), "{made:?}");
        touch.since = Instant::now().checked_sub(PRESS);
        assert_eq!(
            touch.tick(),
            None,
            "a palm resting makes no press"
        );
        let moved = [
            event(EV_ABS, ABS_MT_POSITION_X, 900),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, -1),
        ]
        .iter()
        .map(|f| touch.apply(decode(f)))
        .last();
        assert_eq!(moved, Some(Some(Event::Fingers(0))), "no drag");
    }

    #[test]
    fn the_pen_is_near_in_range_and_a_moment_after_but_not_once_laid_down() {
        let near = Near::default();
        let ago = |ms| {
            near.seen
                .store(millis() - ms, Ordering::Relaxed);
        };
        assert!(!near.near(), "never seen");
        near.mark(true, false);
        ago(2_000);
        assert!(near.near(), "in range, holding still");
        ago(4_000);
        assert!(!near.near(), "in range, and silent: laid down");
        near.mark(false, false);
        assert!(near.near(), "a moment after it leaves");
        ago(1_000);
        assert!(!near.near(), "later");
    }

    /// What the last of `frames` makes of `touch`.
    fn fed(touch: &mut Touch, frames: &[[u8; SIZE]]) -> Option<Event> {
        frames
            .iter()
            .map(|f| touch.apply(decode(f)))
            .last()
            .flatten()
    }

    #[test]
    fn a_quick_touch_while_the_pen_is_near_is_a_dab() {
        let near = Arc::new(Near::default());
        near.mark(true, false);
        let (mut touch, _) = landed(&near);
        let lift = event(EV_ABS, ABS_MT_TRACKING_ID, -1);
        let dab = Some(Event::Dab(Point::new(300, 400)));
        assert_eq!(fed(&mut touch, &[lift]), dab);
        let (mut touch, _) = landed(&near);
        let mut late = lift;
        late[8..16].copy_from_slice(&400_000i64.to_le_bytes());
        let rested = fed(&mut touch, &[late]);
        assert_eq!(rested, Some(Event::Fingers(0)), "a palm rests");
        near.mark(true, true);
        let (mut touch, _) = landed(&near);
        let wrote = fed(&mut touch, &[lift]);
        assert_eq!(wrote, Some(Event::Fingers(0)), "a palm, writing");
    }

    #[test]
    fn a_move_is_told_where_it_stops_and_taken_back_if_a_palms() {
        let near = Arc::new(Near::default());
        let (mut touch, _) = landed(&near);
        let to = |x| {
            [
                event(EV_ABS, ABS_MT_POSITION_X, x),
                event(EV_SYN, SYN_REPORT, 0),
            ]
        };
        let from = Point::new(300, 400);
        let drag = |x| {
            let to = Point::new(x, 400);
            Some(Event::Dragging { from, to })
        };
        assert_eq!(fed(&mut touch, &to(500)), drag(500));
        assert_eq!(fed(&mut touch, &to(700)), None, "too soon");
        assert!(touch.wait() <= STEP, "but it is not forgotten");
        thread::sleep(touch.wait());
        assert_eq!(touch.tick(), drag(700), "told once it stops");
        assert_eq!(touch.wait(), FOREVER);
        near.mark(true, false);
        assert_eq!(fed(&mut touch, &to(710)), Some(Event::Palm));
        assert_eq!(fed(&mut touch, &to(900)), None, "once");
    }

    #[test]
    fn a_finger_that_pressed_can_still_drag_or_be_joined_to_pinch() {
        let near = Arc::new(Near::default());
        let pressed = || {
            let (mut touch, _) = landed(&near);
            touch.since = Instant::now().checked_sub(PRESS);
            assert!(matches!(touch.tick(), Some(Event::Press(_))));
            touch
        };
        let (from, to) = (Point::new(300, 400), Point::new(900, 400));
        let mut touch = pressed();
        let moving = [
            event(EV_ABS, ABS_MT_POSITION_X, 900),
            event(EV_SYN, 0, 0),
        ];
        let told = fed(&mut touch, &moving);
        assert_eq!(
            told,
            Some(Event::Dragging { from, to }),
            "under way"
        );
        let lift = event(EV_ABS, ABS_MT_TRACKING_ID, -1);
        let made = fed(&mut touch, &[lift]);
        assert_eq!(made, Some(Event::Drag { from, to }));
        let mut touch = pressed();
        let joined = [
            event(EV_ABS, ABS_MT_SLOT, 1),
            event(EV_ABS, ABS_MT_TRACKING_ID, 10),
            event(EV_ABS, ABS_MT_POSITION_X, 600),
            event(EV_ABS, ABS_MT_POSITION_Y, 400),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_POSITION_X, 900),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, -1),
            event(EV_ABS, ABS_MT_SLOT, 0),
            lift,
        ];
        let made = fed(&mut touch, &joined);
        assert!(
            matches!(made, Some(Event::Pinch { .. })),
            "{made:?}"
        );
    }

    #[test]
    fn a_slot_stays_a_palms_until_the_screen_says_otherwise() {
        let near = Arc::new(Near::default());
        let (mut touch, _) = landed(&near);
        let palm = [
            event(EV_ABS, ABS_MT_TOOL_TYPE, MT_TOOL_PALM),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, -1),
        ];
        fed(&mut touch, &palm);
        let again = [
            event(EV_ABS, ABS_MT_TRACKING_ID, 11),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, -1),
        ];
        let made = fed(&mut touch, &again);
        assert_eq!(
            made,
            Some(Event::Fingers(0)),
            "no word: a palm still"
        );
        let finger = [
            event(EV_ABS, ABS_MT_TRACKING_ID, 12),
            event(EV_ABS, ABS_MT_TOOL_TYPE, 0),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, -1),
        ];
        let made = fed(&mut touch, &finger);
        assert!(matches!(made, Some(Event::Tap(_))), "{made:?}");
    }

    #[test]
    fn the_pen_coming_near_during_a_touch_makes_it_a_palms() {
        let near = Arc::new(Near::default());
        let (mut touch, made) = landed(&near);
        assert_eq!(
            made[1],
            Some(Event::Fingers(1)),
            "a finger, at first"
        );
        near.mark(true, false);
        let lifted = [
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, -1),
        ]
        .iter()
        .map(|f| touch.apply(decode(f)))
        .last();
        let dab = Event::Dab(Point::new(300, 400));
        assert_eq!(lifted, Some(Some(dab)), "no tap");
    }

    #[test]
    fn a_contact_the_screen_calls_a_palm_makes_no_gesture() {
        let near = Arc::new(Near::default());
        let (mut touch, _) = landed(&near);
        let lifted = [
            event(EV_ABS, ABS_MT_TOOL_TYPE, MT_TOOL_PALM),
            event(EV_SYN, 0, 0),
            event(EV_ABS, ABS_MT_TRACKING_ID, -1),
        ]
        .iter()
        .map(|f| touch.apply(decode(f)))
        .last();
        assert_eq!(lifted, Some(Some(Event::Fingers(0))), "no tap");
    }

    #[test]
    fn edge_drags_inward_are_swipes() {
        let swiped = |events: &[Option<Event>], side| {
            let last = events.last().copied().flatten();
            let seen = last.map(|event| event.seen(Facing::Up, (1620, 2160)));
            matches!(seen, Some(Event::Swipe(s, _)) if s == side)
        };
        let left = contact(10, 900, (400, 920));
        assert!(swiped(&left, Side::Left));
        let (from, to) = (Point::new(10, 900), Point::new(400, 920));
        assert_eq!(left.last(), Some(&Some(Event::Drag { from, to })));
        let right = contact(1610, 900, (1200, 900));
        assert!(swiped(&right, Side::Right));
        let outward = contact(1610, 900, (1619, 900));
        assert!(!swiped(&outward, Side::Right));
    }

    #[test]
    fn a_short_touch_is_a_tap_and_a_long_one_a_drag() {
        let tap = contact(100, 200, (105, 198));
        assert_eq!(
            tap.last(),
            Some(&Some(Event::Tap(Point::new(105, 198))))
        );
        let drag = contact(100, 200, (300, 200));
        let from = Point::new(100, 200);
        let to = Point::new(300, 200);
        assert_eq!(drag.last(), Some(&Some(Event::Drag { from, to })));
    }
}
