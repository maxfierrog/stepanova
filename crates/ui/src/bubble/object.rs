//! # Object Module
//!
//! What an interactive bubble can change, drawn as the thing itself: pages of
//! the library as they are divided, a screen with its panels, a line of text
//! as large as it is set, the clock, a tablet as it is held, the hours of a
//! job over a day, and its days in a week, a month or a row. Each stands by
//! itself, with no outline but its own, and stands out if it is so. Sizes are
//! in ems of the bubble's text.

use stepanova_core::applet::Told;
use stepanova_core::applet::Value;
use stepanova_core::config::Piece;
use stepanova_core::meta::Root;
use stepanova_core::panels::Listed;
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
use stepanova_core::routine::hour;
use stepanova_core::routine::named;
use stepanova_core::shelves::Page;
use stepanova_core::shelves::SCREEN;
use stepanova_core::shelves::Section;
use stepanova_core::shelves::Shelves;

use crate::bubble::laid::CORNER;
use crate::bubble::laid::FINE;
use crate::bubble::laid::Frame;
use crate::bubble::laid::LINE;
use crate::bubble::laid::Laid;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::laid::inner;
use crate::bubble::laid::span;
use crate::flow::em;
use crate::icon::Icon;
use crate::scene::Align;
use crate::scene::Look;
use crate::token::ICON_INVERSE;
use crate::token::LINE_SUBTLE;
use crate::token::PAPER;
use crate::token::STROKE_DEFAULT;
use crate::token::TEXT_DISABLED;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;

/* CONSTANTS */

/// How wide a page of the library is, how small it may become to fit, and
/// the gap to the next.
const LEAF: f32 = 9.0;
const LEAST: f32 = 0.6;
const APART: f32 = 1.0;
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
/// What a text says that shows how large text is.
const SAMPLE: &str = "Light bends as it enters water, and bends back as it \
                      leaves.";
/// The time a clock shows, and how large.
const TIME: u16 = 16 * 60 + 30;
const DIGITS: f32 = 1.9;
/// A tablet, as it stands upright.
const TABLET: (f32, f32) = (5.4, 7.2);
/// More room than anything needs.
const PLENTY: f32 = 1e6;
/// The pages of a document, how many, how large, and which it was left at.
const PAGES: usize = 5;
const SHEET: (f32, f32) = (2.7, 3.6);
const LEFT: usize = 3;
/// The disc of a day, and the gap to the next.
const DAY: f32 = 2.0;
const DAYS: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
const CLOSE: f32 = 0.45;
/// The disc of a date in a month, and the gap to the next, and what its last
/// day is called, how many dates wide.
const DATE: f32 = 1.75;
const TIGHT: f32 = 0.3;
const FINAL: (&str, usize) = ("last day", 3);
/// The dot of a day in a row of them, the gap to the next, how many there are,
/// and up to how many days lie between two for that to show it.
const SPECK: f32 = 0.8;
const SPREAD: f32 = 0.55;
const RUN: usize = 15;
const STRIDE: u16 = 7;
/// The size of the hours of a job, how many show so large, and the gap to
/// what is drawn below them.
const HOURS: f32 = 1.5;
const FEW: usize = 3;
const UNDER: f32 = 0.6;
/// The bar of an hour in a day, across and down, and the gap to the next.
const BAR: (f32, f32) = (0.55, 1.2);
const NARROW: f32 = 0.35;
/// How many hours of a day there are, and every how many are named.
const HOURLY: usize = 24;
const QUARTER: usize = 6;

/* TYPE ALIASES */

/// A line of drawings of pages: how wide it is, how tall, and each of them,
/// how far along it and how large.
type Line<'a> = (f32, f32, Vec<(f32, &'a Shelves, (f32, f32))>);

/* API STRUCTURES */

/// How the tablet is set that shows a bubble: which hand its person writes
/// with, how it tells hours, and how many pixels an em has.
#[derive(Clone, Copy, Debug)]
pub struct Kit {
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
    fn sized(wide: f32, tall: f32) -> Object {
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
    /// a room `room` wide has.
    fn pages(pages: &[Page], lit: Lit, (room, em): (f32, f32)) -> Object {
        let leaves: Vec<(&Shelves, (f32, f32))> = pages
            .iter()
            .flat_map(|page| {
                [false, true]
                    .into_iter()
                    .filter_map(move |aslant| {
                        Some((page.own(aslant)?, size(aslant)))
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
                    .for_each(|(x, shelves, (w, h))| {
                        let frame = (left + x, top + (tall - h) / 2.0, w, h);
                        let laid = &mut object.laid;
                        laid.put(lit.edge(CORNER * em), frame);
                        shelve(laid, shelves, frame, (lit, em));
                    });
                top + tall + gap
            });
        object.laid.height = (foot - gap).max(0.0);
        object
    }

    /// A screen with `panels` where they are docked, `wide` ems wide.
    fn screen(panels: &[Docked], lit: Lit, (kit, wide): (Kit, f32)) -> Object {
        let em = kit.em;
        let tall = wide * SCREEN.1 as f32 / SCREEN.0 as f32;
        let mut object = Object::sized(wide * em, tall * em);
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
    /// items by their icons, and the page, which has none, as a number.
    fn panel(&mut self, panel: &Docked, lit: Lit, kit: Kit) {
        let (em, keep) = (kit.em, KEEP * kit.em);
        let across = panel.edge == TOP;
        let side = if across { self.wide } else { self.laid.height };
        let room = side - 2.0 * keep;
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
            .map_or(0.5, |place| f32::from(place) / 1_000.0);
        let from = keep + (room - whole).max(0.0) * along;
        let thick = STRIP * em;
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

    /// A text as large as answers set to `size` are, `wide` pixels wide.
    fn sample(size: Size, lit: Lit, wide: f32) -> Object {
        let text = [Block::Para(vec![Inline::Text(SAMPLE.into())])];
        let mut object = Object::sized(wide, 0.0);
        let room = (0.0, 0.0, wide);
        let laid = &mut object.laid;
        laid.height = laid.text(&text, (lit, em(size)), room);
        object
    }

    /// The time as `clock` tells it.
    fn clock(clock: Clock, lit: Lit, em: f32) -> Object {
        Object::large(&hour(TIME, clock), lit, (PLENTY, DIGITS * em))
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
    /// row of days, under how many lie between two.
    pub fn days(days: Days, lit: Lit, (room, em): (f32, f32)) -> Object {
        let object = match days {
            Days::Week(set) => Object::week(set, lit, em),
            Days::Month(set) => Object::month(set, lit, em),
            Days::Every(step, from) => {
                let says = often(days);
                let words = Object::large(&says, lit, (room, HOURS * em));
                let below = match step <= STRIDE {
                    true => Object::row(step, lit, em),
                    false => {
                        let from = format!("from {}", named(from.into()));
                        let kind = Type::new(FINE * em, REGULAR);
                        let mut object = Object::sized(
                            span(&from, kind) + 1.0,
                            LINE * FINE * em,
                        );
                        let hand = (kind, lit.tone(), Align::Start);
                        let frame = object.frame();
                        object
                            .laid
                            .line(&from, hand, frame);
                        object
                    },
                };
                words.over(below, (Align::Start, UNDER * em))
            },
        };
        match object.wide > room {
            true => {
                Object::days(days, lit, (room * 1.01, em * room / object.wide))
            },
            false => object,
        }
    }

    /// The week, those of its days filled that `set` has.
    fn week(set: u16, lit: Lit, em: f32) -> Object {
        let (side, step) = (DAY * em, (DAY + CLOSE) * em);
        let whole = DAYS.len() as f32 * step - CLOSE * em;
        let mut object = Object::sized(whole, side);
        DAYS.iter()
            .enumerate()
            .for_each(|(n, day)| {
                let frame = (n as f32 * step, 0.0, side, side);
                let on = set >> n & 1 == 1;
                object.disc(day, (on, lit), (frame, FINE * em));
            });
        object
    }

    /// The dates of a month, those filled that `set` has, and after them its
    /// last day, if it has that.
    fn month(set: u32, lit: Lit, em: f32) -> Object {
        let (side, step) = (DATE * em, (DATE + TIGHT) * em);
        let row = DAYS.len();
        let size = FINE * FINE * em;
        let at = |n: usize| ((n % row) as f32 * step, (n / row) as f32 * step);
        let (wide, tall) = (at(row - 1).0 + side, at(30).1 + side);
        let mut object = Object::sized(wide, tall);
        (0..31).for_each(|n| {
            let (x, y) = at(n);
            let on = set >> n & 1 == 1;
            let date = (n + 1).to_string();
            object.disc(&date, (on, lit), ((x, y, side, side), size));
        });
        if set & LAST != 0 {
            let (words, count) = FINAL;
            let (x, y) = at(31);
            let own = at(count - 1).0 + side;
            object.disc(words, (true, lit), ((x, y, own, side), size));
        }
        object
    }

    /// A row of days, every `step`th of them filled.
    fn row(step: u16, lit: Lit, em: f32) -> Object {
        let (side, next) = (SPECK * em, (SPECK + SPREAD) * em);
        let mut object = Object::sized(RUN as f32 * next - SPREAD * em, side);
        (0..RUN).for_each(|n| {
            let frame = (n as f32 * next, 0.0, side, side);
            let on = n.is_multiple_of(usize::from(step.max(1)));
            let look = match on {
                true => Look::Disc { color: lit.line() },
                false => Look::ring(LINE_SUBTLE, STROKE_DEFAULT, side / 2.0),
            };
            object.laid.put(look, frame);
        });
        object
    }

    /// Draws a day called `words` in `frame`, its letters `size` pixels:
    /// filled if it is `on`.
    fn disc(
        &mut self,
        words: &str,
        (on, lit): (bool, Lit),
        (frame, size): (Frame, f32),
    ) {
        let round = frame.3 / 2.0;
        let hand = match (on, lit) {
            (true, Lit::Is) => {
                self.laid
                    .put(Look::fill(lit.line(), round), frame);
                (lit.kind(size), ICON_INVERSE, Align::Center)
            },
            (true, _) => {
                self.laid
                    .put(lit.edge(round), frame);
                lit.hand(size, Align::Center)
            },
            (false, _) => {
                let kind = Type::new(size, REGULAR);
                (kind, TEXT_DISABLED, Align::Center)
            },
        };
        self.laid.line(words, hand, frame);
    }

    /// The hours of a day, those filled in which one of `minutes` is, some of
    /// them named as `clock` tells them.
    fn day(minutes: &[u16], lit: Lit, (clock, em): (Clock, f32)) -> Object {
        let (wide, tall) = (BAR.0 * em, BAR.1 * em);
        let step = wide + NARROW * em;
        let size = FINE * FINE * em;
        let foot = tall + 0.25 * em;
        let mut object = Object::sized(
            HOURLY as f32 * step - NARROW * em,
            foot + LINE * size,
        );
        (0..HOURLY).for_each(|n| {
            let x = n as f32 * step;
            let on = minutes
                .iter()
                .any(|minute| usize::from(minute / 60) == n);
            match on {
                true => object.laid.put(
                    Look::fill(lit.line(), 0.12 * em),
                    (x, 0.0, wide, tall),
                ),
                false => object.laid.put(
                    Look::fill(LINE_SUBTLE, 0.0),
                    (x, tall - STROKE_DEFAULT, wide, STROKE_DEFAULT),
                ),
            }
            if n.is_multiple_of(QUARTER) {
                let kind = Type::new(size, REGULAR);
                let hand = (kind, TEXT_SECONDARY, Align::Start);
                let named = hour(n as u16 * 60, clock);
                let room = QUARTER as f32 * step;
                object
                    .laid
                    .line(&named, hand, (x, foot, room, LINE * size));
            }
        });
        object
    }

    /// It over `other`, `gap` apart, both kept to `align`.
    fn over(self, other: Object, (align, gap): (Align, f32)) -> Object {
        let wide = self.wide.max(other.wide);
        let top = self.laid.height + gap;
        let mut object = Object::sized(wide, top + other.laid.height);
        let left = |own: f32| match align {
            Align::Center => (wide - own) / 2.0,
            Align::End => wide - own,
            Align::Start => 0.0,
        };
        let (one, two) = (left(self.wide), left(other.wide));
        object
            .laid
            .add(self.laid, (one, 0.0));
        object
            .laid
            .add(other.laid, (two, top));
        object
    }

    /// The hours `routine` runs at, by whose clock, and by which model if
    /// `asks` says so, kept to `align` in a room `room` wide: a few of them
    /// large, and those that go round over the day they are in.
    pub fn hours(
        routine: &Routine,
        (lit, align, asks): (Lit, Align, Option<String>),
        (room, kit): (f32, Kit),
    ) -> Object {
        let em = kit.em;
        let minutes = routine.hours.minutes();
        let round = routine.hours.round(kit.clock);
        let size = match round.is_none() && minutes.len() > FEW {
            true => em,
            false => HOURS * em,
        };
        let (words, part) = round.clone().unwrap_or_else(|| {
            let hours: Vec<String> = minutes
                .iter()
                .map(|minute| hour(*minute, kit.clock))
                .collect();
            (hours.join(", "), None)
        });
        let by: Vec<String> = part
            .into_iter()
            .chain(routine.by())
            .chain(asks)
            .collect();
        let kind = Type::new(FINE * em, REGULAR);
        let small = by.join(", ");
        let hand = lit.hand(size, align);
        let longest = span(&words, hand.0).max(span(&small, kind));
        let wide = (longest + 1.0).min(room);
        let mut object = Object::sized(wide, 0.0);
        let laid = &mut object.laid;
        let foot =
            laid.write(&words, (hand, usize::MAX, 1.3), (0.0, 0.0, wide));
        let quiet = (kind, lit.tone(), align);
        laid.height = laid.say(&small, (quiet, 2), (0.0, foot, wide));
        let whole = HOURLY as f32 * (BAR.0 + NARROW) * em;
        let own = em * (room / whole).min(1.0);
        match round {
            Some(_) => object.over(
                Object::day(&minutes, lit, (kit.clock, own)),
                (align, UNDER * em),
            ),
            None => object,
        }
    }

    /// The hours of `routine` over its days, both kept to `align`.
    pub fn schedule(
        routine: &Routine,
        (lit, align, asks): (Lit, Align, Option<String>),
        (room, kit): (f32, Kit),
    ) -> Object {
        let hours = Object::hours(routine, (lit, align, asks), (room, kit));
        let days = Object::days(routine.days, lit, (room, kit.em));
        hours.over(days, (align, UNDER * kit.em))
    }

    /// The hours of `routine` at the left of a room `room` wide, and its days
    /// at the right, or below them if that is too narrow for both.
    pub fn across(
        routine: &Routine,
        (lit, align, asks): (Lit, Align, Option<String>),
        (room, kit): (f32, Kit),
    ) -> Object {
        let days = Object::days(routine.days, lit, (room, kit.em));
        let how = (lit, Align::Start, asks.clone());
        let hours = Object::hours(routine, how, (room, kit));
        if align != Align::Start || hours.wide + days.wide + kit.em > room {
            return Object::schedule(routine, (lit, align, asks), (room, kit));
        }
        let tall = hours
            .laid
            .height
            .max(days.laid.height);
        let mut object = Object::sized(room, tall);
        let from = room - days.wide;
        object
            .laid
            .add(hours.laid, (0.0, 0.0));
        object
            .laid
            .add(days.laid, (from, 0.0));
        object
    }
}

/// State `n` of what `told` is of, drawn in a room `room` wide, and as small
/// as its states need for the largest of them to have room, so that one can
/// be compared to another: nothing if it is of something that is only told in
/// words.
pub fn object(
    told: &Told,
    n: usize,
    (lit, room, kit): (Lit, f32, Kit),
) -> Option<Object> {
    let scale = (0..told.states.len())
        .filter_map(|n| scale(told, n, (lit, room, kit)))
        .fold(1.0, f32::min);
    let em = kit.em * scale;
    drawn(told, n, (lit, room, Kit { em, ..kit }))
}

/// How much smaller than `kit` has it state `n` of what `told` is of has to be
/// for a room `room` wide: pages stand in one line if they do not become too
/// small for that.
fn scale(
    told: &Told,
    n: usize,
    (lit, room, kit): (Lit, f32, Kit),
) -> Option<f32> {
    let (free, least) = match told.pages() {
        Some(_) => (f32::INFINITY, LEAST),
        None => (room, 0.0),
    };
    let whole = drawn(told, n, (lit, free, kit))?;
    Some((room / whole.wide).clamp(least, 1.0))
}

/// As [`object`], as large as `kit` has it.
fn drawn(
    told: &Told,
    n: usize,
    (lit, room, kit): (Lit, f32, Kit),
) -> Option<Object> {
    let em = kit.em;
    if let Some(pages) = told.pages() {
        let own = pages.get(n)?;
        return (!own.is_empty()).then(|| Object::pages(own, lit, (room, em)));
    }
    if let Some(panels) = told.panels() {
        let own = panels.get(n)?;
        let wide = PANE.min(room / em);
        return (!own.is_empty())
            .then(|| Object::screen(own, lit, (kit, wide)));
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
        Piece::Hand(hand) => {
            let kit = Kit { hand: *hand, ..kit };
            Object::screen(&standard(Root::Canvas), lit, (kit, PANE * 0.8))
        },
        Piece::Routine(_, Some(routine)) => {
            let how = (lit, Align::Center, None);
            Object::schedule(routine, how, (room, kit))
        },
        Piece::Zone(_) => {
            let place = piece.told();
            let place = place.rsplit('/').next()?;
            Object::large(place, lit, (room, HOURS * em))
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
/// room for, as rows or as thumbnails.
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
            false => {
                let thumb = (left, top, own, down);
                laid.put(Look::ring(LINE_SUBTLE, 1.0, 0.0), thumb);
            },
        });
}

/// How wide and how tall a page is, with the screen sideways or not.
fn size(aslant: bool) -> (f32, f32) {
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

/// How often one of `days` comes: "Every 3 days".
fn often(days: Days) -> String {
    let told = days.told();
    let bare = told
        .strip_prefix("on ")
        .unwrap_or(&told);
    bare[..1].to_uppercase() + &bare[1..]
}
