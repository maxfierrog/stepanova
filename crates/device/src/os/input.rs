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
use libc::clock_gettime;
use libc::clockid_t;
use libc::ioctl;
use libc::timespec;

use std::fs;
use std::fs::File;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::fd::RawFd;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use crate::os::log::say;
use crate::os::takeover;
use crate::ui::geom::Point;

/* CONSTANTS */

const ABS_MT_TRACKING_ID: u16 = 57;
const ABS_MT_POSITION_X: u16 = 53;
const ABS_MT_POSITION_Y: u16 = 54;
const BTN_TOOL_RUBBER: u16 = 321;
const ABS_PRESSURE: u16 = 24;
const ABS_MT_SLOT: u16 = 47;
const BTN_TOUCH: u16 = 330;
const KEY_POWER: u16 = 116;
const SYN_DROPPED: u16 = 3;
const SYN_REPORT: u16 = 0;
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
const TRAVEL: i32 = 160;
const SLOP: f64 = 24.0;
const EDGE: i32 = 48;
const ESCAPE: Duration = Duration::from_secs(5);

/* ENUMERATIONS */

/// A decoded event from the touchscreen or the power button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// How many fingers touch the screen, whenever that changes.
    Fingers(usize),
    /// Two fingers moved together, from where they were when the second
    /// landed to where they lifted.
    Pinch { from: [Point; 2], to: [Point; 2] },
    /// One finger came in from a side edge of the screen.
    Swipe(Side),
    /// One finger travelled from one point to another, not as an edge
    /// swipe.
    Drag { from: Point, to: Point },
    /// One finger rested without travelling, then lifted.
    Press(Point),
    /// One finger touched and lifted quickly, without travelling.
    Tap(Point),
    /// The power button was pressed.
    Power,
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
    x: i64,
    y: i64,
}

/// The pen as the device reports it on demand, after events were dropped.
struct State {
    pressure: i32,
    touching: bool,
    eraser: bool,
    x: i64,
    y: i64,
}

#[derive(Default)]
struct Touch {
    pair: Option<([usize; 2], [Point; 2])>,
    start: Option<(Point, Duration)>,
    at: [(i32, i32); SLOTS],
    end: Option<[Point; 2]>,
    active: [bool; SLOTS],
    range: (i64, i64),
    size: (i32, i32),
    dropped: bool,
    slot: usize,
    peak: usize,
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
    let file = open(Source::Pen)?;
    thread::spawn(move || read_pen(file, pen, size));
    [Source::Touch, Source::Power]
        .into_iter()
        .try_for_each(|source| {
            let file = open(source)?;
            let keys = keys.clone();
            thread::spawn(move || read_keys(source, file, keys, size));
            Ok(())
        })
}

impl Source {
    fn marker(self) -> &'static str {
        match self {
            Source::Power => "powerkey",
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
        self.x = state.x;
        self.y = state.y;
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

impl Source {
    fn event(self, touch: &mut Touch, raw: Raw) -> Option<Event> {
        match self {
            Source::Touch => touch.apply(raw),
            _ => power_event(raw),
        }
    }
}

impl Touch {
    fn new(file: &File, size: (i32, i32)) -> Self {
        let x = maximum(file, ABS_MT_POSITION_X);
        let y = maximum(file, ABS_MT_POSITION_Y);
        let fallback = (i64::from(size.0 - 1), i64::from(size.1 - 1));
        Self {
            range: (x.unwrap_or(fallback.0), y.unwrap_or(fallback.1)),
            size,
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
            (EV_ABS, ABS_MT_TRACKING_ID) => Some(self.track(raw)),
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

    fn lose(&mut self) -> Event {
        self.active = [false; SLOTS];
        self.start = None;
        self.pair = None;
        self.end = None;
        self.dropped = true;
        self.peak = 0;
        Event::Fingers(0)
    }

    fn begin(&mut self, time: Duration) -> Option<Event> {
        let live: Vec<usize> = (0..SLOTS)
            .filter(|s| self.active[*s])
            .collect();
        if let (None, [slot]) = (self.start, live.as_slice()) {
            self.start = Some((self.point(*slot), time));
        }
        if let (None, [a, b]) = (self.pair, live.as_slice()) {
            let from = [self.point(*a), self.point(*b)];
            self.pair = Some(([*a, *b], from));
        }
        None
    }

    fn track(&mut self, raw: Raw) -> Event {
        self.active[self.slot] = raw.value != -1;
        let count = self.count();
        self.peak = self.peak.max(count);
        if let (1, Some((slots, _)), None) = (count, self.pair, self.end) {
            self.end = Some(slots.map(|s| self.point(s)));
        }
        if count > 0 {
            return Event::Fingers(count);
        }
        let gesture = self.gesture(raw.time);
        self.start = None;
        self.pair = None;
        self.end = None;
        self.peak = 0;
        gesture.unwrap_or(Event::Fingers(0))
    }

    fn gesture(&self, time: Duration) -> Option<Event> {
        if let (2, Some((slots, from))) = (self.peak, self.pair) {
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
        let travel = here.x - from.x;
        let far = self.size.0 - 1 - EDGE;
        match (self.peak, from.x) {
            (1, x) if x > far && -travel >= TRAVEL => {
                Some(Event::Swipe(Side::Right))
            },
            (1, x) if x < EDGE && travel >= TRAVEL => {
                Some(Event::Swipe(Side::Left))
            },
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

fn read_pen<P>(file: File, tx: Sender<P>, size: (i32, i32))
where
    P: From<Sample>,
{
    let mut pen = Pen::new(&file);
    let fd = file.as_raw_fd();
    if let Some(now) = state(fd) {
        pen.settle(now);
    }
    stream(file, |raw| {
        pen_event(&mut pen, raw, size, || state(fd))
            .is_none_or(|sample| tx.send(sample.into()).is_ok())
    });
}

fn read_keys<T>(source: Source, file: File, tx: Sender<T>, size: (i32, i32))
where
    T: From<Event>,
{
    let mut touch = Touch::new(&file, size);
    let fd = file.as_raw_fd();
    stream(file, |raw| {
        let dropped = touch.dropped;
        let event = source.event(&mut touch, raw);
        if dropped && !touch.dropped {
            touch.resync(fd);
        }
        event.is_none_or(|event| tx.send(event.into()).is_ok())
    });
}

fn stream(mut file: File, mut feed: impl FnMut(Raw) -> bool) {
    let mut bytes = [0u8; SIZE * 64];
    while let Ok(n) = file.read(&mut bytes) {
        let (chunks, _) = bytes[..n].as_chunks::<SIZE>();
        if !chunks
            .iter()
            .map(decode)
            .all(&mut feed)
        {
            return;
        }
    }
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

/// A press of the power key, which asks to exit. It also bounds the exit,
/// so the key works even when the app thread is stalled.
fn power_event(raw: Raw) -> Option<Event> {
    let press = raw.kind == EV_KEY && raw.code == KEY_POWER && raw.value == 1;
    if press {
        takeover::bound(ESCAPE);
    }
    press.then_some(Event::Power)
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
        let last = frames
            .iter()
            .filter_map(|f| touch.apply(decode(f)))
            .last();
        let from = [Point::new(400, 1000), Point::new(600, 1000)];
        let to = [Point::new(300, 1000), Point::new(700, 1000)];
        assert_eq!(last, Some(Event::Pinch { from, to }));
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

    #[test]
    fn edge_drags_inward_are_swipes() {
        let left = contact(10, 900, (400, 920));
        assert_eq!(left.last(), Some(&Some(Event::Swipe(Side::Left))));
        let right = contact(1610, 900, (1200, 900));
        assert_eq!(
            right.last(),
            Some(&Some(Event::Swipe(Side::Right)))
        );
        let outward = contact(1610, 900, (1619, 900));
        assert_ne!(
            outward.last(),
            Some(&Some(Event::Swipe(Side::Right)))
        );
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
