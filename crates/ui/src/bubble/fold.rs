//! # Fold Module
//!
//! What a tap brings to one space of a library, or takes from it: more than a
//! map of all spaces has room for is folded into them, and of the one that is
//! looked into it branches off, in the lines of the map and on its rows. The
//! others are looked into with a tap on them, which changes nothing else.

use stepanova_core::shelves::Page;

use crate::bubble::branch;
use crate::bubble::laid::FINE;
use crate::bubble::laid::Frame;
use crate::bubble::laid::LINE;
use crate::bubble::laid::Laid;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::laid::STRONG;
use crate::bubble::laid::inner;
use crate::bubble::laid::span;
use crate::bubble::object::Object;
use crate::icon::Icon;
use crate::scene::Align;
use crate::scene::Look;
use crate::token::ICON_DEFAULT;
use crate::token::ICON_MUTED;
use crate::token::LINE_DEFAULT;
use crate::token::STROKE_DEFAULT;
use crate::token::TEXT_INVERSE;
use crate::token::TEXT_PRIMARY;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;

/* CONSTANTS */

/// All sizes are in ems.
///
/// How tall the mark on a space is, and how much wider than its words.
const HIGH: f32 = 1.4;
const PAD: f32 = 1.1;
/// The gap between a title and the way it goes.
const GAP: f32 = 0.6;
/// How far apart the rows are, those of the map too.
pub const ROW: f32 = branch::TALL + 0.7;
/// How far a title is from the line it branches off, as the name of a space is
/// from what goes down from it, and how much of that the line to it takes.
const BRANCH: (f32, f32) = (branch::FOLDER / 2.0 + branch::BESIDE, 0.9);
/// How many rows what branches off has at least, however few the map has, and
/// how many titles always show at once.
const ROWS: usize = 8;
const FEW: usize = 4;
/// How large pages are drawn, next to those of the library itself.
const SMALL: f32 = 0.72;
/// How large what turns to other titles is, its icon, and the gap between the
/// two.
const TURN: f32 = 2.2;
const ICON: f32 = 1.3;
const BETWEEN: f32 = 1.2;
/// How wide the room is that they are in the middle of.
const TURNS: f32 = 14.0;

/* API STRUCTURES */

/// What of a map is looked into: a space, and part `leaf` of what goes to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Peek {
    /// The space.
    pub space: u16,
    /// The part.
    pub leaf: u16,
}

/// What a tap brings to the space `id`, called `name`, and takes from it: the
/// titles of documents, each with the way it goes, if there is something to
/// say of that, and how it is divided, if it is otherwise.
#[derive(Debug)]
pub struct Load<'a> {
    /// The documents, those that leave it last.
    pub titles: Vec<(&'a str, Option<String>)>,
    /// How it is divided.
    pub pages: Option<Vec<Page>>,
    /// What it is called.
    pub name: &'a str,
    /// How many of them leave it.
    pub gone: usize,
    /// Whether that is so.
    pub lit: Lit,
    /// The space.
    pub id: u16,
}

/// The room for what goes into any one of `loads`: as many rows for each of
/// them, so that nothing moves as another is looked into.
pub struct Side<'a> {
    loads: &'a [Load<'a>],
    rows: usize,
    wide: f32,
    em: f32,
}

/* IMPLEMENTATIONS */

impl Load<'_> {
    /// What looks into part `leaf` of it.
    pub fn peek(&self, leaf: usize) -> Peek {
        Peek {
            leaf: leaf as u16,
            space: self.id,
        }
    }

    /// How much it is, in short.
    fn told(&self) -> String {
        let pages = self
            .pages
            .as_ref()
            .map_or(0, Vec::len);
        let gone = self.gone;
        match (self.titles.len() - gone, gone, pages) {
            (0, 0, 1) => "1 page".into(),
            (0, 0, pages) => format!("{pages} pages"),
            (come, 0, _) => format!("+{come}"),
            (0, gone, _) => format!("\u{2212}{gone}"),
            (come, gone, _) => format!("+{come}  \u{2212}{gone}"),
        }
    }

    /// How wide its mark is.
    pub fn wide(&self, em: f32) -> f32 {
        let kind = Type::new(FINE * em, STRONG);
        span(&self.told(), kind) + PAD * em
    }

    /// Adds its mark to `laid`, from (`x`, `y`) on in a line `tall` pixels
    /// high: full if it is what is `seen`.
    pub fn mark(
        &self,
        laid: &mut Laid,
        (x, y, tall): (f32, f32, f32),
        (seen, em): (bool, f32),
    ) {
        let high = HIGH * em;
        let frame = (x, y + (tall - high) / 2.0, self.wide(em), high);
        let look = match seen {
            true => Look::fill(self.lit.tone(), high / 2.0),
            false => Look::ring(self.lit.tone(), STROKE_DEFAULT, high / 2.0),
        };
        laid.put(look, frame);
        let tone = if seen { TEXT_INVERSE } else { self.lit.tone() };
        let hand = (Type::new(FINE * em, STRONG), tone, Align::Center);
        laid.line(&self.told(), hand, frame);
    }
}

impl<'a> Side<'a> {
    /// The room for `loads` beside a map of `rows` rows, `wide` pixels wide
    /// and `em` to the em.
    pub fn new(
        loads: &'a [Load<'a>],
        rows: usize,
        (wide, em): (f32, f32),
    ) -> Self {
        let mut side = Self {
            rows: rows.max(ROWS),
            loads,
            wide,
            em,
        };
        let needs = loads
            .iter()
            .map(|load| side.deep(load) + load.titles.len().min(FEW));
        side.rows = needs.fold(side.rows, usize::max);
        side
    }

    /// How tall it is.
    pub fn tall(&self) -> f32 {
        (self.rows as f32 * ROW - (ROW - branch::TALL)) * self.em
    }

    /// How many parts load `at` shows in.
    pub fn leaves(&self, at: usize) -> usize {
        let load = &self.loads[at];
        load.titles
            .len()
            .div_ceil(self.each(load))
            .max(1)
    }

    /// Adds part `leaf` of load `at` to `laid`, the first of its rows at `y`:
    /// it branches off a line at `x`, which comes from the point `from` in row
    /// `row`.
    pub fn show(
        &self,
        laid: &mut Laid,
        (at, leaf): (usize, usize),
        ((x, y), (from, row)): ((f32, f32), ((f32, f32), usize)),
    ) {
        let em = self.em;
        let load = &self.loads[at];
        let (deep, each) = (self.deep(load), self.each(load));
        let titles = load
            .titles
            .iter()
            .skip(leaf * each);
        let titles: Vec<_> = titles.take(each).collect();
        let used = deep + titles.len();
        let turns = self.leaves(at) > 1;
        let free = self.rows.saturating_sub(used);
        let first = match turns {
            true => 0,
            false => row
                .saturating_sub((used - 1) / 2)
                .min(free),
        };
        let top = |n: usize| y + n as f32 * ROW * em;
        let left = x + BRANCH.0 * em;
        let room = self.wide - BRANCH.0 * em;
        let mut ends = Vec::new();
        if let Some(pages) = self.pages(load) {
            let taken = top(deep) - top(0) - (ROW - branch::TALL) * em;
            let down = (taken - pages.laid.height) / 2.0;
            ends.push(top(first) + taken / 2.0);
            laid.add(pages.laid, (left, top(first) + down));
        }
        titles
            .into_iter()
            .zip(first + deep..)
            .for_each(|(title, n)| {
                load.title(laid, title, ((left, top(n), room), em));
                ends.push(top(n) + branch::TALL / 2.0 * em);
            });
        branches(laid, from, (x, BRANCH.1 * em), &ends);
        if turns {
            let place = (left, top(self.rows - 1), room);
            self.turns(laid, (at, leaf), place);
        }
    }
}

/* Utilities for Load */

impl Load<'_> {
    /// Adds a title and the way what it names goes.
    fn title(
        &self,
        laid: &mut Laid,
        (title, way): &(&str, Option<String>),
        ((x, y, room), em): ((f32, f32, f32), f32),
    ) {
        let way = way.as_deref().unwrap_or_default();
        let small = Type::new(FINE * em, REGULAR);
        let gap = GAP * em;
        let side = match way {
            "" => 0.0,
            way => (span(way, small) + gap + 2.0).min(room / 2.0),
        };
        let hand = (small, self.lit.tone(), Align::Start);
        let own = (span(title, small) + 2.0).min(room - side);
        let top = y + (branch::TALL * em - LINE * small.size) / 2.0;
        laid.say(title, (hand, 1), (x, top, own));
        let hand = (small, TEXT_SECONDARY, Align::Start);
        laid.say(way, (hand, 1), (x + own + gap, top, side - gap));
    }
}

/* Utilities for Side */

impl Side<'_> {
    /// How `load` divides its space, if it does.
    fn pages(&self, load: &Load) -> Option<Object> {
        let room = self.wide - BRANCH.0 * self.em;
        let pages = load.pages.as_ref()?;
        Some(Object::pages(
            pages,
            load.lit,
            (room, SMALL * self.em),
        ))
    }

    /// How many rows that takes.
    fn deep(&self, load: &Load) -> usize {
        self.pages(load)
            .map_or(0, |pages| {
                let tall = pages.laid.height / self.em + ROW - branch::TALL;
                (tall / ROW).ceil() as usize
            })
    }

    /// How many titles of `load` show at once.
    fn each(&self, load: &Load) -> usize {
        let room = self.rows - self.deep(load);
        match load.titles.len() <= room {
            false => room.saturating_sub(1).max(1),
            true => room.max(1),
        }
    }

    /// Adds what turns from part `leaf` of load `at` to the ones around it, as
    /// lists have it.
    fn turns(
        &self,
        laid: &mut Laid,
        (at, leaf): (usize, usize),
        (x, y, room): (f32, f32, f32),
    ) {
        let em = self.em;
        let (count, tall) = (self.leaves(at), branch::TALL * em);
        let words = format!("{} / {count}", leaf + 1);
        let small = Type::new(FINE * em, REGULAR);
        let wide = span(&words, small) + 2.0;
        let left = x + (room.min(TURNS * em) - wide) / 2.0;
        let hand = (small, TEXT_PRIMARY, Align::Center);
        laid.line(&words, hand, (left, y, wide, tall));
        let away = (BETWEEN + ICON / 2.0) * em;
        let before = leaf.checked_sub(1);
        let after = Some(leaf + 1).filter(|next| *next < count);
        [
            (Icon::Left, before, left - away),
            (Icon::Right, after, left + wide + away),
        ]
        .into_iter()
        .for_each(|(icon, to, middle)| {
            let size = TURN * em;
            let y = y + (tall - size) / 2.0;
            let frame: Frame = (middle - size / 2.0, y, size, size);
            let color = to.map_or(ICON_MUTED, |_| ICON_DEFAULT);
            let by = (size - ICON * em) / 2.0;
            laid.put(Look::Icon { icon, color }, inner(frame, by));
            let peek = to.map(|to| (frame, self.loads[at].peek(to)));
            laid.peeks.extend(peek);
        });
    }
}

/// The lines from `from` across to `x`, along it, and from there to each of
/// `ends`, `long` pixels to the right.
fn branches(
    laid: &mut Laid,
    from: (f32, f32),
    (x, long): (f32, f32),
    ends: &[f32],
) {
    let mut line = |frame| laid.put(Look::fill(LINE_DEFAULT, 0.0), frame);
    let (top, foot) = ends
        .iter()
        .fold((from.1, from.1), |(top, foot), end| {
            (top.min(*end), foot.max(*end))
        });
    let thick = STROKE_DEFAULT;
    line((from.0, from.1, x - from.0, thick));
    line((x, top, thick, foot - top + thick));
    ends.iter()
        .for_each(|end| line((x, *end, long, thick)));
}
