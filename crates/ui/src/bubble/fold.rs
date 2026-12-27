//! # Fold Module
//!
//! What a tap brings to one space of a library, or takes from it: more than a
//! map of all spaces has room for is folded into them, and of the one that is
//! looked into some of it branches off, in the lines of the map and on its
//! rows. The others are looked into with a tap on them, which changes nothing
//! else.

use crate::bubble::branch;
use crate::bubble::exhibit::others;
use crate::bubble::laid::FINE;
use crate::bubble::laid::LINE;
use crate::bubble::laid::Laid;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::laid::STRONG;
use crate::bubble::laid::span;
use crate::scene::Align;
use crate::scene::Look;
use crate::token::LINE_DEFAULT;
use crate::token::STROKE_DEFAULT;
use crate::token::STROKE_THIN;
use crate::token::TEXT_INVERSE;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;
use crate::widget::wrap;

/* CONSTANTS */

/// All sizes are in ems.
///
/// How tall the mark on a space is, and how much wider than its words.
const HIGH: f32 = 1.4;
const PAD: f32 = 1.1;
/// The page that marks a space divided otherwise, how far down it is divided,
/// and the gap from the words before it.
const PAGE: (f32, f32) = (0.66, 0.88);
const PART: f32 = 0.42;
const NEAR: f32 = 0.5;
/// How many pixels more a word is given, for none of it to be cut.
const SLACK: f32 = 2.0;
/// The gap between a title and the way it goes.
const GAP: f32 = 0.6;
/// How far apart the rows are, those of the map too.
pub const ROW: f32 = branch::TALL + 0.7;
/// How far a title is from the line it branches off, as the name of a space is
/// from what goes down from it, and how much of that the line to it takes.
const BRANCH: (f32, f32) = (branch::FOLDER / 2.0 + branch::BESIDE, 0.9);

/* TYPE ALIASES */

/// A title, and where what it names comes from or goes to, if that is said.
pub type Passage<'a> = (&'a str, Option<String>);

/* ENUMERATIONS */

/// What of a map is looked into.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Peek {
    /// The first space that changes.
    #[default]
    First,
    /// This one.
    Space(u16),
    /// Whichever there is room for beside all of the map.
    All,
}

/* API STRUCTURES */

/// What a tap brings to the space `id`, and takes from it: the titles of
/// documents, each with the way it goes, if there is something to say of that.
#[derive(Debug)]
pub struct Load<'a> {
    /// The documents that come to it.
    pub come: Vec<Passage<'a>>,
    /// Those that leave it.
    pub gone: Vec<Passage<'a>>,
    /// Those in it, or deeper, if none come or leave.
    pub held: Vec<Passage<'a>>,
    /// Whether it is divided otherwise.
    pub divided: bool,
    /// Whether that is so.
    pub lit: Lit,
    /// The space.
    pub id: u16,
}

/// The room for what goes into a space: so many rows, `wide` pixels wide.
#[derive(Clone, Copy, Debug)]
pub struct Side {
    /// How many rows there are.
    pub rows: usize,
    /// How wide they are.
    pub wide: f32,
    /// How many pixels an em has.
    pub em: f32,
}

/* IMPLEMENTATIONS */

impl<'a> Load<'a> {
    /// What looks into it.
    pub fn peek(&self) -> Peek {
        Peek::Space(self.id)
    }

    /// How many documents there are to look into.
    pub fn count(&self) -> usize {
        self.come.len() + self.gone.len() + self.held.len()
    }

    /// Whether any document comes or leaves.
    pub fn moves(&self) -> bool {
        !self.come.is_empty() || !self.gone.is_empty()
    }

    /// Whether what comes to it is all of the `count` documents it then has,
    /// so that its mark says how many there are.
    pub fn fills(&self, count: usize) -> bool {
        self.gone.is_empty() && self.come.len() == count
    }

    /// How many documents it is, in short.
    fn told(&self) -> String {
        match (self.come.len(), self.gone.len()) {
            (0, 0) => String::new(),
            (come, 0) => format!("+{come}"),
            (0, gone) => format!("\u{2212}{gone}"),
            (come, gone) => format!("+{come}  \u{2212}{gone}"),
        }
    }

    /// How wide its words are, and its page with the gap before that.
    fn parts(&self, em: f32) -> (f32, f32) {
        let words = match self.told() {
            told if told.is_empty() => 0.0,
            told => span(&told, Type::new(FINE * em, STRONG)) + SLACK,
        };
        let near = if words > 0.0 { NEAR } else { 0.0 };
        let page = if self.divided { near + PAGE.0 } else { 0.0 };
        (words, page * em)
    }

    /// How wide its mark is.
    pub fn wide(&self, em: f32) -> f32 {
        let (words, page) = self.parts(em);
        words + page + PAD * em
    }

    /// How wide what shows of it in `rows` is, from the line that branches off
    /// on.
    pub fn across(&self, (rows, em): (usize, f32)) -> f32 {
        let small = Type::new(FINE * em, REGULAR);
        let (titles, left) = self.sample(rows);
        let more = match left {
            0 => 0.0,
            left => span(&others(left), small),
        };
        let wide = titles
            .into_iter()
            .map(|(title, way)| {
                let way = way
                    .as_deref()
                    .map_or(0.0, |way| span(way, small) + GAP * em + SLACK);
                span(title, small) + way
            })
            .fold(more, f32::max);
        wide + SLACK + BRANCH.0 * em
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
        let wide = self.wide(em);
        let frame = (x, y + (tall - high) / 2.0, wide, high);
        let look = match seen {
            true => Look::fill(self.lit.tone(), high / 2.0),
            false => Look::ring(self.lit.tone(), STROKE_DEFAULT, high / 2.0),
        };
        laid.put(look, frame);
        let tone = if seen { TEXT_INVERSE } else { self.lit.tone() };
        let hand = (Type::new(FINE * em, STRONG), tone, Align::Center);
        let (words, page) = self.parts(em);
        let left = x + PAD / 2.0 * em;
        laid.line(&self.told(), hand, (left, frame.1, words, high));
        if self.divided {
            let right = left + words + page;
            self::page(laid, (right - PAGE.0 * em, y, tall), (tone, em));
        }
    }

    /// Up to `most` of its titles, of those that come and of those that leave
    /// as many as there are of each, but one at least, or of those it holds if
    /// that is none; and how many are left.
    fn sample(&self, most: usize) -> (Vec<&Passage<'a>>, usize) {
        let (come, gone) = (self.come.len(), self.gone.len());
        let all = self.count();
        let most = if all > most { most.max(3) - 1 } else { all };
        let leave = match (come, gone) {
            (_, 0) => 0,
            (0, _) => most,
            _ => (most * gone / all).clamp(1, most - 1),
        };
        let arrive = come.min(most - leave);
        let shown = self.come[..arrive]
            .iter()
            .chain(&self.gone)
            .chain(&self.held)
            .take(most);
        (shown.collect(), all - most)
    }
}

impl Side {
    /// Adds what goes into a space, `load`, to `laid`, the first of its rows
    /// at `y`: as much of it as there are rows, and then how much more there
    /// is. It branches off a line at `x`, which comes from the point `from` in
    /// row `row`, and goes on down to `foot`, if that is given.
    pub fn show(
        self,
        laid: &mut Laid,
        load: &Load,
        ((x, y), (from, row)): ((f32, f32), ((f32, f32), usize)),
        foot: Option<f32>,
    ) {
        let em = self.em;
        let (titles, left) = load.sample(self.rows);
        let used = titles.len();
        let first = match left {
            0 => row
                .saturating_sub(used.saturating_sub(1) / 2)
                .min(self.rows.saturating_sub(used)),
            _ => 0,
        };
        let top = |n: usize| y + n as f32 * ROW * em;
        let place = |n| {
            (
                x + BRANCH.0 * em,
                top(n),
                self.wide - BRANCH.0 * em,
            )
        };
        let ends: Vec<f32> = (first..first + used)
            .map(|n| top(n) + branch::TALL / 2.0 * em)
            .collect();
        titles
            .into_iter()
            .zip(first..)
            .for_each(|(title, n)| {
                title_in(laid, title, (load.lit, place(n), em))
            });
        if foot.is_some() || !ends.is_empty() {
            branches(laid, from, (x, BRANCH.1 * em), (&ends, foot));
        }
        if left > 0 {
            more(laid, left, (place(first + used), em));
        }
    }
}

/// Says in the row at `x` and `y`, `room` wide, that there are `left` more.
pub fn more(
    laid: &mut Laid,
    left: usize,
    ((x, y, room), em): ((f32, f32, f32), f32),
) {
    let small = Type::new(FINE * em, REGULAR);
    let hand = (small, TEXT_SECONDARY, Align::Start);
    let top = y + (branch::TALL * em - LINE * small.size) / 2.0;
    laid.say(&others(left), (hand, 1), (x, top, room));
}

/// Adds a page divided in three, which stands for pages divided otherwise, at
/// `x` in the middle of a line `tall` pixels high at `y`, in `tone`.
fn page(laid: &mut Laid, (x, y, tall): (f32, f32, f32), (tone, em): (u8, f32)) {
    let (wide, high) = (PAGE.0 * em, PAGE.1 * em);
    let y = y + (tall - high) / 2.0;
    let rule = Look::fill(tone, 0.0);
    let down = PART * high;
    laid.put(
        Look::ring(tone, STROKE_THIN, 0.12 * em),
        (x, y, wide, high),
    );
    laid.put(rule.clone(), (x, y + down, wide, STROKE_THIN));
    let middle = x + (wide - STROKE_THIN) / 2.0;
    laid.put(rule, (middle, y + down, STROKE_THIN, high - down));
}

/// Adds a title and the way what it names goes, in a row at `x` and `y`,
/// `room` wide.
fn title_in(
    laid: &mut Laid,
    (title, way): &Passage,
    (lit, (x, y, room), em): (Lit, (f32, f32, f32), f32),
) {
    let way = way.as_deref().unwrap_or_default();
    let small = Type::new(FINE * em, REGULAR);
    let gap = GAP * em;
    let side = match way {
        "" => 0.0,
        way => (span(way, small) + gap + SLACK).min(room / 2.0),
    };
    let hand = (small, lit.tone(), Align::Start);
    let title = wrap(title, small, (room - side) as i32, 1).concat();
    let own = span(&title, small) + SLACK;
    let top = y + (branch::TALL * em - LINE * small.size) / 2.0;
    laid.say(&title, (hand, 1), (x, top, own));
    let hand = (small, TEXT_SECONDARY, Align::Start);
    laid.say(way, (hand, 1), (x + own + gap, top, side - gap));
}

/// The lines from `from` across to `x`, along it, down to `foot` if that is
/// given, and from there to each of `ends`, `long` pixels to the right.
fn branches(
    laid: &mut Laid,
    from: (f32, f32),
    (x, long): (f32, f32),
    (ends, foot): (&[f32], Option<f32>),
) {
    let mut line = |frame| laid.put(Look::fill(LINE_DEFAULT, 0.0), frame);
    let (top, foot) = ends
        .iter()
        .chain(&foot)
        .fold((from.1, from.1), |(top, foot), end| {
            (top.min(*end), foot.max(*end))
        });
    let thick = STROKE_DEFAULT;
    line((from.0, from.1, x - from.0, thick));
    line((x, top, thick, foot - top + thick));
    ends.iter()
        .for_each(|end| line((x, *end, long, thick)));
}
