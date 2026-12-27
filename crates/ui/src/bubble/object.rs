//! # Object Module
//!
//! What an interactive bubble can change, drawn as the thing itself: pages of
//! the library as they are divided, a screen with its panels, a line of text
//! as large as it is set, the clock, a tablet as it is held, the hours of a
//! job over a day, and its days in a week, a month or a row. Each stands by
//! itself, with no outline but its own, and stands out if it is so. None may
//! look as a control does, since nothing in a picture can be tapped: what has
//! no picture is told in words. Sizes are in ems of the bubble's text.

use std::collections::BTreeMap;

use stepanova_core::applet::Told;
use stepanova_core::applet::Value;
use stepanova_core::config::Piece;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Root;
use stepanova_core::panels::Listed;
use stepanova_core::panels::PARTS;
use stepanova_core::panels::RIGHT;
use stepanova_core::panels::RULE;
use stepanova_core::panels::TOP;
use stepanova_core::panels::standard;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Docked;
use stepanova_core::profile::Hand as Side;
use stepanova_core::profile::Open;
use stepanova_core::profile::Size;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Inline;
use stepanova_core::routine::Days;
use stepanova_core::routine::LAST;
use stepanova_core::routine::Routine;
use stepanova_core::routine::begun;
use stepanova_core::routine::city;
use stepanova_core::routine::hour;
use stepanova_core::shelves::Filter;
use stepanova_core::shelves::Page;
use stepanova_core::shelves::SCREEN;
use stepanova_core::shelves::Section;
use stepanova_core::shelves::Shelves;

use crate::bubble::fold::Peek;
use crate::bubble::laid::CORNER;
use crate::bubble::laid::FINE;
use crate::bubble::laid::Frame;
use crate::bubble::laid::LINE;
use crate::bubble::laid::Laid;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::laid::Room;
use crate::bubble::laid::inner;
use crate::bubble::laid::span;
use crate::bubble::map::state;
use crate::flow::em;
use crate::icon::Icon;
use crate::scene::Align;
use crate::scene::Look;
use crate::token::GROUND;
use crate::token::LINE_SUBTLE;
use crate::token::PAPER;
use crate::token::STROKE_DEFAULT;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;
use crate::widget::even;

/* CONSTANTS */

/// How wide a page of the library is, how small it may become to fit, and
/// the gap to the next.
const LEAF: f32 = 9.0;
const LEAST: f32 = 0.6;
/// How wide the smallest page drawn is, with the gap to the next.
pub const SLIM: f32 = LEAST * (LEAF + APART);
/// How much wider than what it is made for a room is at most, in pixels.
const SPARE: f32 = 2.0;
const APART: f32 = 1.0;
/// How wide a page is where all of them stand in one row, if there is room,
/// and the gap from it to the next.
const WHOLE: f32 = 11.0;
const AMONG: f32 = 1.6;
/// The gap between the outline of a page, or a part of one, and what it
/// shows, and the size of its words.
const EDGE: f32 = 0.5;
const TINY: f32 = 0.62;
/// About how wide a document is as a thumbnail, the gaps around one, and how
/// far down the next row is.
const THUMB: f32 = 1.3;
const NEXT: f32 = 0.42;
const DOWN: f32 = 0.62;
/// How wide a screen with panels is, how thick a panel, how much of it each
/// item takes at most, and a separator, how large an icon is in that, and
/// how far a panel keeps from the edges.
const PANE: f32 = 15.0;
const STRIP: f32 = 1.9;
const CELL: f32 = 1.55;
const THIN: f32 = 0.6;
const ICON: f32 = 0.72;
const KEEP: f32 = 0.6;
const BESIDE: f32 = 0.3;
const SMALL: f32 = 0.8;
/// How wide the tab of a folder on a page is, next to it, and how high.
const TAB: (f32, f32) = (0.45, 0.14);
/// What a text says that shows how large text is.
const SAMPLE: &str = "Light bends as it enters water, and bends back as it \
                      leaves.";
/// The time a clock shows, and how large.
const TIME: u16 = 16 * 60 + 30;
const DIGITS: f32 = 1.9;
/// A tablet, as it stands upright.
const TABLET: (f32, f32) = (5.4, 7.2);
/// More room than anything needs, and more lines.
const WIDE: f32 = 1e6;
const PLENTY: usize = usize::MAX;
/// The pages of a document, how many, how large, and which it was left at.
const PAGES: usize = 5;
const SHEET: (f32, f32) = (2.7, 3.6);
const LEFT: usize = 3;
/// The mark of an hour or a day on the line they stand on, how wide next to
/// the step from each to the next, and how tall.
const MARK: (f32, f32) = (0.6, 1.2);
/// How far it is from an hour to the next, from a day of the week, from a
/// date, and from a day in a row of them.
const HOURLY: f32 = 0.9;
const DAILY: f32 = 2.0;
const DATED: f32 = 0.9;
const RUNNING: f32 = 1.3;
/// The gap from a mark to what it is called, and the least between two names.
const NAMED: f32 = 0.25;
const TIGHT: f32 = 0.5;
/// The days of a week, and what the last of a month is called.
const DAYS: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
const FINAL: &str = "last";
/// How many dates a month has, and every how many are named.
const DATES: usize = 31;
const WEEK: usize = 7;
/// How many days a row of them has, and up to how many lie between two for
/// that to show it.
const RUN: usize = 15;
const STRIDE: u16 = 7;
/// How many hours a day has, and every how many are named.
const HOURS: usize = 24;
const QUARTER: usize = 6;
/// The size of a value that stands for a thing, such as when a job runs, and
/// the gap to the rest.
const LARGE: f32 = 1.5;
const UNDER: f32 = 0.2;
/// What is said of a job that does not run, before when it would.
const PAUSED: &str = "Paused";
/* TYPE ALIASES */

/// What an hour or a day is called: which it is, and whether it is marked.
type Name = (usize, bool, String);

/// A line of drawings of pages: how wide it is, how tall, and each of them,
/// how far along it and how large.
type Line<'a> = (f32, f32, Vec<(f32, Leaf<'a>, (f32, f32))>);

/// How a page is divided one way, and what it is called.
type Leaf<'a> = (&'a Shelves, &'a str);

/// What something is of, and the pages each of its states shows, if it is of
/// those.
type Shown<'a> = (&'a Told, &'a Option<Vec<Vec<Page>>>);

/* API STRUCTURES */

/// How the tablet is set that shows a bubble: what its documents are called,
/// how its notes' panels are arranged, which hand its person writes with, how
/// it tells hours, and how many pixels an em has.
#[derive(Clone, Copy, Debug)]
pub struct Kit<'a> {
    /// What the documents known are called.
    pub titles: &'a BTreeMap<DocID, String>,
    /// The panels of its notes, or none if they are as the device has them.
    pub notes: Option<&'a [Docked]>,
    /// The library's own pages in each state of its spaces, if a tap changes
    /// those too.
    pub home: &'a [&'a [Page]],
    /// Which space is looked into.
    pub peek: Peek,
    /// How it tells hours.
    pub clock: Clock,
    /// Which hand its person writes with.
    pub hand: Side,
    /// How many pixels an em has.
    pub em: f32,
}

/// A thing drawn, from its left top corner.
#[derive(Debug, Default)]
pub struct Object {
    /// What it shows.
    pub laid: Laid,
    /// How wide it is.
    pub wide: f32,
}

/* IMPLEMENTATIONS */

impl Object {
    /// Nothing yet, `wide` and `tall`.
    pub fn sized(wide: f32, tall: f32) -> Object {
        let laid = Laid {
            height: tall,
            ..Laid::default()
        };
        Object { laid, wide }
    }

    /// The whole of it.
    fn frame(&self) -> Frame {
        (0.0, 0.0, self.wide, self.laid.height)
    }

    /// `pages` of the library as they are divided, one that is divided
    /// another way with the screen sideways both ways, in lines of as many as
    /// a room `room` wide has; each with its name below, if any has one.
    pub fn pages(pages: &[Page], lit: Lit, (room, em): (f32, f32)) -> Object {
        let below = match pages
            .iter()
            .any(|page| !page.name.is_empty())
        {
            true => (NAMED + LINE * FINE) * em,
            false => 0.0,
        };
        let leaves: Vec<(Leaf, (f32, f32))> = pages
            .iter()
            .flat_map(|page| {
                [false, true]
                    .into_iter()
                    .filter_map(move |aslant| {
                        let shelves = page.own(aslant)?;
                        Some(((shelves, page.name.as_str()), size(aslant)))
                    })
            })
            .collect();
        let gap = APART * em;
        let mut lines: Vec<Line> = Vec::new();
        leaves
            .into_iter()
            .map(|(shelves, (wide, tall))| (shelves, (wide * em, tall * em)))
            .for_each(|(shelves, size)| match lines.last_mut() {
                Some(line) if line.0 + gap + size.0 <= room + 1.0 => {
                    line.2
                        .push((line.0 + gap, shelves, size));
                    line.0 += gap + size.0;
                    line.1 = line.1.max(size.1);
                },
                _ => lines.push((size.0, size.1, vec![(0.0, shelves, size)])),
            });
        let wide = lines
            .iter()
            .map(|line| line.0)
            .fold(0.0, f32::max);
        let mut object = Object::sized(wide, 0.0);
        let foot = lines
            .into_iter()
            .fold(0.0, |top, (across, tall, line)| {
                let left = (wide - across) / 2.0;
                line.into_iter()
                    .for_each(|(x, (shelves, name), (w, h))| {
                        let frame = (left + x, top + (tall - h) / 2.0, w, h);
                        object.leaf(shelves, frame, (lit, em));
                        object.named(
                            name,
                            (left + x, top + tall, w),
                            (lit, em),
                        );
                    });
                top + tall + below + gap
            });
        object.laid.height = (foot - gap).max(0.0);
        object
    }

    /// It, in a room `tall` pixels high, and `below` under that, `gap` apart,
    /// both in the middle.
    pub fn over(self, below: Object, (tall, gap): (f32, f32)) -> Object {
        let wide = self.wide.max(below.wide);
        let top = tall + gap;
        let mut both = Object::sized(wide, top + below.laid.height);
        let place = (
            (wide - self.wide) / 2.0,
            (tall - self.laid.height) / 2.0,
        );
        both.laid.add(self.laid, place);
        both.laid
            .add(below.laid, ((wide - below.wide) / 2.0, top));
        both
    }

    /// Says what the page that ends at `y` is called, below it, `em` pixels to
    /// the em: in the middle, and hardly wider than it is.
    fn named(&mut self, name: &str, (x, y, wide): Room, (lit, em): (Lit, f32)) {
        let hand = lit.hand(FINE * em, Align::Center);
        let more = AMONG / 2.0 * em;
        let room = (x - more, y + NAMED * em, wide + 2.0 * more);
        self.laid
            .say(name, (hand, 1), room);
    }

    /// Draws a page of the library divided as `shelves` in `frame`.
    pub(super) fn leaf(
        &mut self,
        shelves: &Shelves,
        frame: Frame,
        how: (Lit, f32),
    ) {
        let (lit, em) = how;
        self.laid
            .put(lit.edge(CORNER * em), frame);
        shelve(&mut self.laid, shelves, frame, how);
    }

    /// A screen with `panels` where they are docked.
    fn screen(panels: &[Docked], lit: Lit, kit: Kit) -> Object {
        let em = kit.em;
        let tall = PANE * SCREEN.1 as f32 / SCREEN.0 as f32;
        let mut object = Object::sized(PANE * em, tall * em);
        let frame = object.frame();
        object
            .laid
            .put(lit.edge(CORNER * em), frame);
        panels
            .iter()
            .for_each(|panel| object.panel(panel, lit, kit));
        object
    }

    /// Draws `panel` on a screen, at its edge, as far along it as it is: its
    /// items by their icons, and the page, which has none, as a number. As on
    /// the tablet, one at the top keeps between those on the sides, whether
    /// they are there or not, and by the writing hand if it was never moved.
    fn panel(&mut self, panel: &Docked, lit: Lit, kit: Kit) {
        let (em, keep) = (kit.em, KEEP * kit.em);
        let thick = STRIP * em;
        let across = panel.edge == TOP;
        let (side, clear, home) = match (across, kit.hand) {
            (true, Side::Right) => (self.wide, keep + thick + BESIDE * em, 1.0),
            (true, Side::Left) => (self.wide, keep + thick + BESIDE * em, 0.0),
            (false, _) => (self.laid.height, keep, 0.5),
        };
        let room = side - 2.0 * clear;
        let long: f32 = panel
            .items
            .iter()
            .map(|code| cell(*code) * em)
            .sum();
        let pad = 0.25 * em;
        let scale = ((room - 2.0 * pad) / long.max(1.0)).min(1.0);
        let whole = long * scale + 2.0 * pad;
        let along = panel
            .place
            .map_or(home, |place| f32::from(place) / f32::from(PARTS));
        let from = clear + (room - whole).max(0.0) * along;
        let right = (panel.edge == RIGHT) != (kit.hand == Side::Left);
        let frame = match (across, right) {
            (true, _) => (from, keep, whole, thick),
            (_, true) => (self.wide - keep - thick, from, thick, whole),
            (_, false) => (keep, from, thick, whole),
        };
        let round = CORNER * em;
        self.laid
            .put(Look::fill(PAPER, round), frame);
        self.laid.put(
            Look::ring(lit.line(), STROKE_DEFAULT, round),
            frame,
        );
        let start = if across { frame.0 } else { frame.1 } + pad;
        panel
            .items
            .iter()
            .fold(start, |at, code| {
                let own = cell(*code) * em * scale;
                let place = match across {
                    true => (at, frame.1, own, thick),
                    false => (frame.0, at, thick, own),
                };
                self.item(*code, lit, place);
                at + own
            });
    }

    /// Draws the panel item `code` in the middle of `frame`.
    fn item(&mut self, code: u16, lit: Lit, frame: Frame) {
        let (x, y, wide, tall) = frame;
        if code == RULE {
            let line = match wide < tall {
                true => (x + wide / 2.0, y + tall * 0.25, 1.5, tall * 0.5),
                false => (x + wide * 0.25, y + tall / 2.0, wide * 0.5, 1.5),
            };
            return self
                .laid
                .put(Look::fill(LINE_SUBTLE, 0.0), line);
        }
        let side = wide.min(tall) * ICON;
        let square = (
            x + (wide - side) / 2.0,
            y + (tall - side) / 2.0,
            side,
            side,
        );
        match (Icon::item(code), Listed::of(code)) {
            (Some(icon), _) => {
                let color = lit.tone();
                self.laid
                    .put(Look::Icon { icon, color }, square);
            },
            (None, Some(_)) => {
                let hand = lit.hand(side * 0.95, Align::Center);
                self.laid.line("1", hand, frame);
            },
            (None, None) => {},
        }
    }

    /// A text as large as answers set to `size` are, on as many lines as it
    /// takes in a room `wide` pixels wide.
    fn sample(size: Size, lit: Lit, wide: f32) -> Object {
        let text = [Block::Para(vec![Inline::Text(SAMPLE.into())])];
        let mut object = Object::sized(wide, 0.0);
        let room = (0.0, 0.0, wide);
        let laid = &mut object.laid;
        laid.height = laid.text(&text, (lit, em(size)), room);
        object.wide = object.laid.reach().min(wide);
        object
    }

    /// The time as `clock` tells it.
    fn clock(clock: Clock, lit: Lit, em: f32) -> Object {
        Object::large(&hour(TIME, clock), lit, (WIDE, DIGITS * em))
    }

    /// `word` on a line, `size` pixels large, or as wide as `room` has it.
    pub fn large(word: &str, lit: Lit, (room, size): (f32, f32)) -> Object {
        let hand = lit.hand(size, Align::Start);
        let own = span(word, hand.0) + 1.0;
        let mut object = Object::sized(own.min(room), 1.3 * size);
        let frame = object.frame();
        object.laid.line(word, hand, frame);
        object
    }

    /// A tablet with a text on its screen, `turns` quarters to the left, or,
    /// if the text turns with it, both ways it may be held.
    fn tablet(turns: Option<u8>, lit: Lit, em: f32) -> Object {
        let (wide, tall) = (TABLET.0 * em, TABLET.1 * em);
        let mut object = match turns {
            Some(turns) if turns % 2 == 0 => Object::sized(wide, tall),
            Some(_) => Object::sized(tall, tall),
            None => Object::sized(tall + 0.6 * wide, tall),
        };
        let low = (0.0, tall - wide - 0.7 * em, tall, wide);
        let up = (object.wide - wide, 0.0, wide, tall);
        match turns {
            Some(turns) if turns % 2 == 0 => {
                object.device((0.0, 0.0, wide, tall), lit, (turns == 2, em));
            },
            Some(turns) => {
                let middle = (0.0, (tall - wide) / 2.0, tall, wide);
                object.device(middle, lit, (turns == 3, em));
            },
            None => {
                object.device(low, lit, (false, em));
                object
                    .laid
                    .put(Look::fill(PAPER, CORNER * em), up);
                object.device(up, lit, (false, em));
            },
        }
        object
    }

    /// Draws a tablet in `frame`, lines of text on it, the shorter one last,
    /// or, `over`, first.
    fn device(&mut self, frame: Frame, lit: Lit, (over, em): (bool, f32)) {
        self.laid
            .put(lit.edge(CORNER * em), frame);
        let (x, y, wide, tall) = inner(frame, 0.9 * em);
        let step = 0.85 * em;
        let count = (tall / step) as usize + 1;
        (0..count).for_each(|n| {
            let short = match over {
                true => n == 0,
                false => n + 1 == count,
            };
            let own = if short { wide * 0.55 } else { wide };
            let left = if over { x + wide - own } else { x };
            let line = (left, y + n as f32 * step, own, STROKE_DEFAULT);
            self.laid
                .put(Look::fill(lit.line(), 0.0), line);
        });
    }

    /// The pages of a document, the one that `open` means standing out.
    fn opened(open: Open, lit: Lit, em: f32) -> Object {
        let (wide, tall) = (SHEET.0 * em, SHEET.1 * em);
        let step = wide + 0.5 * em;
        let whole = PAGES as f32 * step - 0.5 * em;
        let mut object = Object::sized(whole, tall);
        let at = match open {
            Open::First => 0,
            Open::Last => LEFT,
        };
        (0..PAGES).for_each(|n| {
            let frame = (n as f32 * step, 0.0, wide, tall);
            let look = match n == at {
                true => Look::fill(lit.line(), 0.2 * em),
                false => Look::ring(LINE_SUBTLE, STROKE_DEFAULT, 0.2 * em),
            };
            object.laid.put(look, frame);
        });
        object
    }

    /// The days `days` are, as they repeat: in a week, in a month, or in a
    /// row of days, or, if too many lie between two for that, in words.
    pub fn days(days: Days, lit: Lit, (room, em): (f32, f32)) -> Object {
        let object = match days {
            Days::Week(set) => Object::week(set, lit, em),
            Days::Month(set) => Object::month(set, lit, em),
            Days::Every(step, _) if step <= STRIDE => {
                Object::row(step, lit, em)
            },
            Days::Every(..) => {
                Object::large(&begun(&days.told()), lit, (room, LARGE * em))
            },
        };
        match object.wide > room {
            true => {
                Object::days(days, lit, (room * 1.01, em * room / object.wide))
            },
            false => object,
        }
    }

    /// The days of a week, those marked that `set` has.
    fn week(set: u16, lit: Lit, em: f32) -> Object {
        let on = |n: usize| set >> n & 1 == 1;
        let names: Vec<Name> = DAYS
            .iter()
            .enumerate()
            .map(|(n, day)| (n, on(n), (*day).to_owned()))
            .collect();
        Object::line((DAYS.len(), on), &names, (lit, DAILY * em, em))
    }

    /// The dates of a month, those marked and named that `set` has, and after
    /// them its last day, if it has that.
    fn month(set: u32, lit: Lit, em: f32) -> Object {
        let last = set & LAST != 0;
        let end = DATES + 1;
        let on = |n: usize| match n < DATES {
            true => set >> n & 1 == 1,
            false => last && n == end,
        };
        let name = |n: usize| match n == end {
            true => FINAL.to_owned(),
            false => (n + 1).to_string(),
        };
        let some = (0..=end).filter(|n| on(*n));
        let rest = (0..DATES)
            .step_by(WEEK)
            .filter(|n| !on(*n));
        let names: Vec<Name> = some
            .chain(rest)
            .map(|n| (n, on(n), name(n)))
            .collect();
        let count = if last { end + 1 } else { DATES };
        Object::line((count, on), &names, (lit, DATED * em, em))
    }

    /// A row of days, every `step`th of them marked.
    fn row(step: u16, lit: Lit, em: f32) -> Object {
        let on = |n: usize| n.is_multiple_of(usize::from(step.max(1)));
        Object::line((RUN, on), &[], (lit, RUNNING * em, em))
    }

    /// The hours of a day, those marked in which one of `minutes` is, some of
    /// them named as `clock` tells them.
    fn day(minutes: &[u16], lit: Lit, (clock, em): (Clock, f32)) -> Object {
        let on = |n: usize| {
            minutes
                .iter()
                .any(|minute| usize::from(minute / 60) == n)
        };
        let names: Vec<Name> = (0..HOURS)
            .step_by(QUARTER)
            .map(|n| (n, false, hour(n as u16 * 60, clock)))
            .collect();
        Object::line((HOURS, on), &names, (lit, HOURLY * em, em))
    }

    /// `count` hours or days on one line, `step` pixels from each to the next:
    /// those that are `on` stand up from it, and none looks like something to
    /// tap. Of `names` each stands under its own, as long as it keeps clear of
    /// those before it in the list.
    fn line(
        (count, on): (usize, impl Fn(usize) -> bool),
        names: &[Name],
        (lit, step, em): (Lit, f32, f32),
    ) -> Object {
        let (wide, tall) = (MARK.0 * step, MARK.1 * em);
        let size = FINE * FINE * em;
        let (foot, high) = (tall + NAMED * em, LINE * size);
        let whole = count as f32 * step - (step - wide);
        let under = if names.is_empty() { tall } else { foot + high };
        let mut object = Object::sized(whole, under);
        (0..count).for_each(|n| {
            let x = n as f32 * step;
            let (look, frame) = match on(n) {
                true => (
                    Look::fill(lit.line(), 0.12 * em),
                    (x, 0.0, wide, tall),
                ),
                false => (
                    Look::fill(LINE_SUBTLE, 0.0),
                    (x, tall - STROKE_DEFAULT, wide, STROKE_DEFAULT),
                ),
            };
            object.laid.put(look, frame);
        });
        let mut taken: Vec<(f32, f32)> = Vec::new();
        names
            .iter()
            .for_each(|(n, on, name)| {
                let hand = match on {
                    true => lit.hand(size, Align::Center),
                    false => {
                        let kind = Type::new(size, REGULAR);
                        (kind, TEXT_SECONDARY, Align::Center)
                    },
                };
                let own = span(name, hand.0) + 1.0;
                let middle = *n as f32 * step + wide / 2.0;
                let most = (whole - own).max(0.0);
                let left = (middle - own / 2.0).clamp(0.0, most);
                let near = TIGHT * em;
                let clear = taken.iter().all(|(from, to)| {
                    left + own + near <= *from || left >= to + near
                });
                if clear {
                    taken.push((left, left + own));
                    object
                        .laid
                        .line(name, hand, (left, foot, own, high));
                }
            });
        object
    }

    /// When `routine` runs, kept to `align` in a room `room` wide: large what
    /// says most of it, and the rest small under that.
    pub fn time(
        routine: &Routine,
        (lit, align): (Lit, Align),
        (room, kit): (f32, Kit),
    ) -> Object {
        let em = kit.em;
        let (head, rest) = routine.pace(kit.clock);
        let paused = routine
            .on
            .is_none()
            .then_some(PAUSED);
        let rest = paused
            .into_iter()
            .chain((!rest.is_empty()).then_some(&*rest))
            .collect::<Vec<&str>>()
            .join(" \u{b7} ");
        let hand = lit.hand(LARGE * em, align);
        let kind = Type::new(FINE * em, REGULAR);
        let own = even(&head, hand.0, room as i32) as f32 + 1.0;
        let longest = own.max(span(&rest, kind) + 1.0);
        let mut object = Object::sized(longest.min(room), 0.0);
        let wide = object.wide;
        let left = match align {
            Align::Start => 0.0,
            Align::Center => (wide - own) / 2.0,
            Align::End => wide - own,
        };
        let laid = &mut object.laid;
        let foot = laid.write(&head, (hand, PLENTY, 1.3), (left, 0.0, own));
        let quiet = (kind, lit.tone(), align);
        laid.height = match rest.is_empty() {
            true => foot,
            false => {
                let under = (0.0, foot + UNDER * em, wide);
                laid.say(&rest, (quiet, PLENTY), under)
            },
        };
        object
    }

    /// The hours `routine` runs at in a day, in a room `room` wide.
    pub fn hours(
        routine: &Routine,
        lit: Lit,
        (room, kit): (f32, Kit),
    ) -> Object {
        let whole = HOURS as f32 * HOURLY * kit.em;
        let em = kit.em * (room / whole).min(1.0);
        Object::day(&routine.hours.minutes(), lit, (kit.clock, em))
    }
}

/// State `n` of what `told` is of, drawn in a room `room` wide, and as small
/// as its states need for the largest of them to have room, so that one can
/// be compared to another, unless the room is one made for it alone: nothing
/// if it is of something that is only told in words.
pub fn object(
    told: &Told,
    n: usize,
    (lit, room, kit): (Lit, f32, Kit),
) -> Option<Object> {
    let pages = told.pages();
    let own = whole((told, &pages), n, (lit, room, kit))?;
    let rooms = vec![room; told.states.len()];
    match (0.0..=SPARE).contains(&(room - own)) {
        true => drawn((told, &pages), n, (lit, room, kit)),
        false => fitted((told, &pages), n, (lit, &rooms, kit)),
    }
}

/// State `n` of what `told` is of as one of the options there are, each of
/// which has of `rooms` its own: drawn as [`object`] does, but so that every
/// one has something to show.
pub fn option(
    told: &Told,
    n: usize,
    (lit, rooms, kit): (Lit, &[f32], Kit),
) -> Option<Object> {
    fitted((told, &told.divided()), n, (lit, rooms, kit))
}

/// Something drawn as large as it can be so that each state has room, all at
/// one scale.
fn fitted(
    (told, pages): Shown,
    n: usize,
    (lit, rooms, kit): (Lit, &[f32], Kit),
) -> Option<Object> {
    let least = pages
        .as_ref()
        .map_or(0.0, |_| LEAST);
    let scale = rooms
        .iter()
        .enumerate()
        .filter_map(|(n, room)| {
            let wide = whole((told, pages), n, (lit, *room, kit))?;
            Some((room / wide).clamp(least, 1.0))
        })
        .fold(1.0, f32::min);
    let em = kit.em * scale;
    let room = *rooms.get(n)?;
    drawn((told, pages), n, (lit, room, Kit { em, ..kit }))
}

/// All pages of the library in one row in a room `room` wide, if `told` is of
/// some that a tap adds or takes away: those among the others where they
/// belong, dashed while they are not there. The others are pale, and are so
/// either way. If any has a name, each has below it what it is listed as.
pub fn shelf(told: &Told, (room, em): (f32, f32)) -> Option<Object> {
    let own = told.pages()?;
    let [was, is] = &own[..] else {
        return None;
    };
    let (full, new) = match (was.is_empty(), is.is_empty()) {
        (true, false) => (1, is),
        (false, true) => (0, was),
        _ => return None,
    };
    let Value::Config(Piece::Pages(all)) = &told.states[full] else {
        return None;
    };
    let lit = match told.now == Some(full) {
        true => Lit::Is,
        false => Lit::Ghost,
    };
    let count = all.len() as f32;
    let own = (room / em - (count - 1.0) * AMONG) / count;
    let scale = own.min(WHOLE) / LEAF;
    let (wide, tall) = size(false);
    let (wide, tall) = (wide * em * scale, tall * em * scale);
    let step = wide + AMONG * em;
    let mut object = Object::sized(count * step - AMONG * em, tall);
    let named = all
        .iter()
        .any(|page| !page.name.is_empty());
    (0..)
        .zip(all)
        .for_each(|(n, page): (usize, &Page)| {
            let lit = if new.contains(page) { lit } else { Lit::Not };
            let frame = (n as f32 * step, 0.0, wide, tall);
            object.leaf(page.base(false), frame, (lit, em * scale));
            let number = (n + 1).to_string();
            let name = match page.name.as_str() {
                "" => &number,
                name => name,
            };
            if named {
                object.named(name, (frame.0, tall, wide), (lit, em));
            }
        });
    if named {
        object.laid.height += (NAMED + LINE * FINE) * em;
    }
    Some(object)
}

/// How wide state `n` of what is shown is, as large as `kit` has it, in a
/// room `room` wide: pages all in one line.
fn whole(
    (told, pages): Shown,
    n: usize,
    (lit, room, kit): (Lit, f32, Kit),
) -> Option<f32> {
    let free = pages
        .as_ref()
        .map_or(room, |_| f32::INFINITY);
    Some(drawn((told, pages), n, (lit, free, kit))?.wide)
}

/// As [`object`], as large as `kit` has it.
fn drawn(
    (told, pages): Shown,
    n: usize,
    (lit, room, kit): (Lit, f32, Kit),
) -> Option<Object> {
    let em = kit.em;
    if let Some(pages) = pages {
        let own = pages.get(n)?;
        return (!own.is_empty()).then(|| Object::pages(own, lit, (room, em)));
    }
    if let Some(panels) = told.panels() {
        let own = panels.get(n)?;
        return (!own.is_empty()).then(|| Object::screen(own, lit, kit));
    }
    let Value::Config(piece) = told.states.get(n)? else {
        return None;
    };
    Some(match piece {
        Piece::Thumbs(open) | Piece::Open(open) => {
            Object::opened(*open, lit, em)
        },
        Piece::Answers(size) => Object::sample(*size, lit, room),
        Piece::Locked(turns) => Object::tablet(*turns, lit, em),
        Piece::Clock(clock) => Object::clock(*clock, lit, em),
        Piece::Spaces(_) => return state(told, n, (lit, room, kit)),
        Piece::Hand(hand) => {
            let (hand, em) = (*hand, SMALL * em);
            let own = kit
                .notes
                .map_or_else(|| standard(Root::Canvas), <[Docked]>::to_vec);
            Object::screen(&own, lit, Kit { hand, em, ..kit })
        },
        Piece::Routine(_, Some(routine)) => {
            Object::time(routine, (lit, Align::Center), (room, kit))
        },
        Piece::Zone(_) => {
            Object::large(&city(&piece.told()), lit, (room, LARGE * em))
        },
        _ => return None,
    })
}

/// Draws a part of a page in `frame`, `em` pixels to the em.
fn shelve(
    laid: &mut Laid,
    shelves: &Shelves,
    frame: Frame,
    (lit, em): (Lit, f32),
) {
    let (x, y, wide, tall) = frame;
    let split = match shelves {
        Shelves::Section(own) => {
            return section(laid, own, inner(frame, EDGE * em), (lit, em));
        },
        Shelves::Split(split) => split,
    };
    let share = f32::from(split.share) / 1_000.0;
    let (first, rule, second) = match split.below {
        true => {
            let own = tall * share;
            (
                (x, y, wide, own),
                (x, y + own, wide, STROKE_DEFAULT),
                (x, y + own, wide, tall - own),
            )
        },
        false => {
            let own = wide * share;
            (
                (x, y, own, tall),
                (x + own, y, STROKE_DEFAULT, tall),
                (x + own, y, wide - own, tall),
            )
        },
    };
    laid.put(Look::fill(lit.line(), 0.0), rule);
    shelve(laid, &split.first, first, (lit, em));
    shelve(laid, &split.second, second, (lit, em));
}

/// Draws a section: its title, and below that as many documents as it has
/// room for, as rows or as thumbnails, or folders if it shows spaces.
fn section(
    laid: &mut Laid,
    section: &Section,
    (x, y, wide, tall): Frame,
    (lit, em): (Lit, f32),
) {
    let head = LINE * TINY * em;
    let hand = lit.hand(TINY * em, Align::Start);
    laid.line(&section.title, hand, (x, y, wide, head));
    let gap = NEXT * em;
    let top = y + head + gap;
    let fit = |room: f32, own: f32| ((room + gap) / (own + gap)).max(0.0);
    let across = match section.rows {
        true => 1.0,
        false => fit(wide, THUMB * em)
            .round()
            .max(1.0),
    };
    let own = (wide + gap) / across - gap;
    let down = match section.rows {
        true => DOWN * em - gap,
        false => own * SCREEN.1 as f32 / SCREEN.0 as f32,
    };
    let rows = match section.rows {
        true => fit(y + tall - top, down).floor(),
        false => fit(y + tall - top, down)
            .round()
            .max(1.0),
    };
    let down = match section.rows {
        true => down,
        false => down.min((y + tall - top + gap) / rows - gap),
    };
    let rows = rows as usize;
    let (step, across) = (own + gap, across as usize);
    (0..rows)
        .map(|row| top + row as f32 * (down + gap))
        .flat_map(|y| (0..across).map(move |n| (x + n as f32 * step, y)))
        .for_each(|(left, top)| match section.rows {
            true => {
                let line = (left, top, own, STROKE_DEFAULT);
                laid.put(Look::fill(LINE_SUBTLE, 0.0), line);
            },
            false if section.filter == Filter::Spaces => {
                let lower = (TAB.1 * down).round();
                let tab = (left, top, TAB.0 * own, 2.0 * lower);
                let front = (left, top + lower, own, down - lower);
                laid.put(Look::ring(LINE_SUBTLE, 1.0, 0.0), tab);
                laid.put(Look::fill(GROUND, 0.0), front);
                laid.put(Look::ring(LINE_SUBTLE, 1.0, 0.0), front);
            },
            false => {
                let thumb = (left, top, own, down);
                laid.put(Look::ring(LINE_SUBTLE, 1.0, 0.0), thumb);
            },
        });
}

/// How wide and how tall a page is, with the screen sideways or not.
pub(super) fn size(aslant: bool) -> (f32, f32) {
    let tall = LEAF * SCREEN.1 as f32 / SCREEN.0 as f32;
    match aslant {
        false => (LEAF, tall),
        true => (tall, LEAF),
    }
}

/// How much of a panel item `code` takes.
fn cell(code: u16) -> f32 {
    match Listed::of(code) {
        Some(_) if code == RULE => THIN,
        Some(_) => CELL,
        None => 0.0,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::applet::Facet;
    use stepanova_core::applet::Look as Shown;
    use stepanova_core::applet::Part;
    use stepanova_core::applet::Sight;
    use stepanova_core::applet::View;
    use stepanova_core::profile::Hand;
    use stepanova_core::routine::Hours;
    use stepanova_core::routine::WORK;
    use stepanova_core::shelves::Division;
    use stepanova_core::shelves::Split;

    use crate::bubble::applet::lay;
    use crate::bubble::applet::test::EM;
    use crate::bubble::applet::test::WIDE;
    use crate::bubble::applet::test::asks;
    use crate::bubble::applet::test::being;
    use crate::bubble::applet::test::boxes;
    use crate::bubble::applet::test::button;
    use crate::bubble::applet::test::control;
    use crate::bubble::applet::test::holding;
    use crate::bubble::applet::test::inside;
    use crate::bubble::applet::test::joined;
    use crate::bubble::applet::test::place;
    use crate::bubble::applet::test::routine;
    use crate::bubble::applet::test::section;
    use crate::bubble::applet::test::view;
    use crate::bubble::laid::Item;
    use crate::bubble::things::Things;
    use crate::token::LINE_STRONG;

    #[test]
    fn a_job_is_drawn_as_it_repeats() {
        let shown = |facet: Facet, hours: Hours, days: Days| {
            let job = asks(Routine {
                hours,
                days,
                ..routine("News?")
            });
            let none = Value::Config(Piece::Routine(1, None));
            let states = [vec![none], vec![job]];
            let own = Part::Shows(View {
                facet: Some(facet),
                which: vec![0],
                ..View::default()
            });
            let parts = vec![button(states.clone()), own];
            let shown = being(parts, states[1].clone());
            inside(&shown);
            let dark = shown
                .items
                .iter()
                .filter(|item| match item {
                    Item::Look(Look::Fill { color, .. }, _)
                    | Item::Look(Look::Disc { color }, _) => {
                        *color == LINE_STRONG
                    },
                    _ => false,
                })
                .count();
            (dark, joined(&shown))
        };
        let seven = || Hours::At(vec![420]);
        let hours = |hours: Hours| shown(Facet::Hours, hours, Days::Week(WORK));
        let days = |days: Days| shown(Facet::Days, seven(), days);
        let (dark, told) = hours(Hours::Every(20, 540, 1020));
        assert_eq!(dark, 9, "from nine to five: {told}");
        assert!(!told.contains("Every"), "a picture only: {told}");
        let (dark, told) = hours(Hours::Every(360, 60, 1439));
        assert_eq!(dark, 4, "{told}");
        let (dark, told) = days(Days::Week(WORK));
        assert_eq!(dark, 5, "{told}");
        let (dark, told) = days(Days::Month(LAST | 0b100_0000_0000_0001));
        assert_eq!(dark, 3, "{told}");
        assert!(told.ends_with("1 15 last 8 22 29"), "{told}");
        let (dark, told) = days(Days::Every(3, 20_521));
        assert_eq!(dark, 5, "every third of fifteen: {told}");
        let (dark, told) = days(Days::Every(14, 20_521));
        assert_eq!(dark, 0, "{told}");
        assert!(told.ends_with("Every other Monday"), "{told}");
        let round = Hours::Every(45, 585, 1020);
        let (dark, told) = shown(Facet::Time, round, Days::Week(WORK));
        assert_eq!(dark, 0, "no picture");
        let says = "Every 45 minutes Weekdays, 09:45 to 17:00, Oslo time";
        assert!(told.ends_with(says), "{told}");
    }

    #[test]
    fn pages_of_the_library_are_drawn_as_they_are_divided() {
        let split = |below: bool| {
            Shelves::Split(Box::new(Split {
                second: section("Lakes", true),
                first: section("Rivers", false),
                share: 250,
                below,
            }))
        };
        let shown = |pages: [Vec<Page>; 2]| {
            let states =
                pages.map(|pages| vec![Value::Config(Piece::Pages(pages))]);
            let after = view(&[0], Sight::State(1), false);
            being(
                vec![button(states.clone()), after],
                states[0].clone(),
            )
        };
        let all = Page::upright(section("All", false));
        let both = Page::from(Division::Each(split(true), split(false)));
        let added = shown([vec![all.clone()], vec![all.clone(), both.clone()]]);
        let told = joined(&added);
        assert!(!told.contains("All"), "only what is new: {told}");
        let large: Vec<Frame> = boxes(&added, 5.0)
            .into_iter()
            .map(|(frame, _)| frame)
            .collect();
        let [upright, aslant] = large[..] else {
            panic!("a page each way: {large:?}");
        };
        assert!(upright.2 < upright.3 && aslant.2 > aslant.3);
        let (lakes, _) = place(&added, "Lakes");
        let part = (lakes.1 - upright.1) / upright.3;
        assert!(
            (0.25..0.32).contains(&part),
            "a quarter down: {part}"
        );
        let turned = shown([vec![both], vec![Page::upright(split(true))]]);
        assert_eq!(boxes(&turned, 5.0).len(), 1, "alike both ways");
        let many: Vec<Page> = (0..PAGES)
            .map(|n| Page::upright(section(&format!("Page {n}"), true)))
            .collect();
        let many = shown([vec![all], many]);
        inside(&many);
    }

    #[test]
    fn what_each_option_makes_is_drawn_at_one_scale() {
        let states = [1, 2, 3].map(|count| {
            let pages = (0..count)
                .map(|n| Page::upright(section(&format!("{count}.{n}"), true)))
                .collect();
            vec![Value::Config(Piece::Pages(pages))]
        });
        let choice = control(Shown::Choice, states.to_vec());
        let shown = being(vec![Part::Control(choice)], states[0].clone());
        let wide: Vec<f32> = boxes(&shown, 5.0)
            .iter()
            .map(|(frame, _)| frame.2)
            .collect();
        assert!(wide.len() > 3, "{wide:?}");
        assert!(
            wide.iter()
                .all(|one| (one - wide[0]).abs() < 0.1),
            "{wide:?}"
        );
        inside(&shown);
    }

    #[test]
    fn a_new_page_stands_in_its_place_among_the_others() {
        let page = |name: &str| Page::upright(section(name, true));
        let row = |names: &[&str]| {
            let pages = names.iter().map(|name| page(name));
            vec![Value::Config(Piece::Pages(pages.collect()))]
        };
        let states = [
            row(&["All", "Notes"]),
            row(&["All", "Rivers", "Notes"]),
        ];
        let shown = |now: usize| {
            let of = view(&[0], Sight::Now, false);
            let parts = vec![button(states.clone()), of];
            being(parts, states[now].clone())
        };
        let there = |laid: &Laid| -> Vec<bool> {
            boxes(laid, 5.0)
                .into_iter()
                .filter(|(frame, _)| frame.3 > 5.0 * EM)
                .map(|(_, there)| there)
                .collect()
        };
        let [before, after] = [0, 1].map(shown);
        assert!(joined(&before).contains("All Rivers Notes"));
        assert_eq!(
            joined(&before),
            joined(&after).replace("Undo", "Do")
        );
        assert_eq!(there(&before), [false; 3]);
        assert_eq!(there(&after), [false, true, false]);
        let picks = Part::Control(control(Shown::Choice, states.to_vec()));
        let picked = being(vec![picks], states[0].clone());
        assert_eq!(
            there(&picked),
            [true, true, false, false, false],
            "all of them, as the first has none of its own"
        );
        inside(&picked);
        inside(&after);
    }

    #[test]
    fn panels_are_drawn_on_a_screen_where_they_are() {
        let panel = |items: &[u16], edge: u8| Docked {
            items: items.into(),
            place: None,
            edge,
        };
        let shown = |panels: Vec<Docked>| {
            let states = [None, Some(panels)].map(|panels| {
                vec![Value::Config(Piece::Layout(Root::Pdf, panels))]
            });
            let own = view(&[0], Sight::State(1), false);
            let parts = vec![button(states.clone()), own];
            being(parts, states[0].clone())
        };
        let icons = |shown: &Laid| {
            let icons = shown
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Look(Look::Icon { .. }, frame) => Some(*frame),
                    _ => None,
                });
            icons.collect::<Vec<Frame>>()
        };
        let one = shown(vec![panel(&[1, 14, 2], 0)]);
        let two = shown(vec![panel(&[1, 14, 2], 0), panel(&[8, 9], 1)]);
        assert_eq!((icons(&one).len(), icons(&two).len()), (2, 4));
        let (screen, _) = boxes(&two, 10.0)[0];
        let middle = screen.0 + screen.2 / 2.0;
        let sides: Vec<bool> = icons(&two)
            .iter()
            .map(|frame| frame.0 < middle)
            .collect();
        assert_eq!(sides, [true, true, false, false]);
        inside(&two);
    }

    #[test]
    fn the_writing_hand_is_shown_with_the_panels_the_person_has() {
        let own = [Docked {
            items: vec![1, 3],
            edge: RIGHT,
            place: None,
        }];
        let icons = |notes: Option<&[Docked]>| {
            let layout = Piece::Layout(Root::Canvas, notes.map(<[_]>::to_vec));
            let hand = Value::Config(Piece::Hand(Hand::Right));
            let states = [Hand::Right, Hand::Left]
                .map(|hand| vec![Value::Config(Piece::Hand(hand))]);
            let shows = view(&[0], Sight::State(0), false);
            let shown = holding(vec![button(states), shows]);
            let things = Things {
                values: vec![Value::Config(layout), hand],
                ..Things::default()
            };
            let laid = lay(&shown, &things.of(&shown), (WIDE, EM));
            laid.items
                .iter()
                .filter_map(|item| match item {
                    Item::Look(Look::Icon { .. }, (x, ..)) => Some(*x),
                    _ => None,
                })
                .collect::<Vec<f32>>()
        };
        let (kept, usual) = (icons(Some(&own)), icons(None));
        assert_eq!(kept.len(), 2, "their own two tools");
        assert!(usual.len() > kept.len());
        assert!(kept[0] > usual[0], "and where they have them");
    }
}
