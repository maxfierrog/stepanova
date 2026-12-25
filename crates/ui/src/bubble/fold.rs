//! # Fold Module
//!
//! What a tap brings to one space of a library, or takes from it: more than a
//! map of all spaces has room for is folded into them, and shown beside the
//! map of the one that is looked into. The others are looked into with a tap
//! on them, which changes nothing else.

use stepanova_core::shelves::Page;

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
use crate::token::STROKE_DEFAULT;
use crate::token::TEXT_DISABLED;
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
/// The gap between what is beside each other, and between what is below, and
/// that below the name of the space.
const GAP: f32 = 0.6;
const UNDER: f32 = 0.3;
/// The room around what is looked at.
const EDGE: f32 = 0.9;
/// How tall a title is, and how many show at once.
const TALL: f32 = 1.7;
const LEAF: usize = 8;
/// How large pages are drawn, next to those of the library itself.
const SMALL: f32 = 0.72;
/// How large what turns to the next titles is, and its icon.
const TURN: f32 = 2.2;
const ICON: f32 = 1.1;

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

    /// How many parts it shows in.
    pub fn leaves(&self) -> usize {
        self.titles
            .len()
            .div_ceil(LEAF)
            .max(1)
    }

    /// Part `leaf` of it, `wide` pixels wide.
    fn shown(&self, leaf: usize, (wide, em): (f32, f32)) -> Laid {
        let edge = EDGE * em;
        let room = wide - 2.0 * edge;
        let mut laid = Laid::default();
        let name = (
            Type::new(em, STRONG),
            self.lit.tone(),
            Align::Start,
        );
        let foot = laid.say(self.name, (name, 1), (edge, edge, room));
        laid.height = foot + UNDER * em;
        if let Some(pages) = &self.pages {
            let top = laid.height + UNDER * em;
            let pages = Object::pages(pages, self.lit, (room, SMALL * em));
            laid.height = top + pages.laid.height + GAP * em;
            laid.add(pages.laid, (edge, top));
        }
        let top = laid.height;
        self.titles
            .iter()
            .skip(leaf * LEAF)
            .take(LEAF)
            .zip(0..)
            .for_each(|(title, n)| {
                let y = top + n as f32 * TALL * em;
                self.title(&mut laid, title, ((edge, y, room), em));
            });
        let lines = self.titles.len().min(LEAF) as f32;
        laid.height = top + lines * TALL * em;
        laid
    }

    /// Adds a title and the way what it names goes.
    fn title(
        &self,
        laid: &mut Laid,
        (title, way): &(&str, Option<String>),
        ((x, y, room), em): ((f32, f32, f32), f32),
    ) {
        let way = way.as_deref().unwrap_or_default();
        let small = Type::new(FINE * em, REGULAR);
        let tall = TALL * em;
        let gap = GAP * em;
        let side = match way {
            "" => 0.0,
            way => (span(way, small) + gap + 2.0).min(room / 2.0),
        };
        let hand = (small, self.lit.tone(), Align::Start);
        let own = (span(title, small) + 2.0).min(room - side);
        let top = y + (tall - LINE * small.size) / 2.0;
        laid.say(title, (hand, 1), (x, top, own));
        let hand = (small, TEXT_SECONDARY, Align::Start);
        laid.say(way, (hand, 1), (x + own + gap, top, side - gap));
    }

    /// Adds what turns from part `leaf` to the ones around it.
    fn turns(
        &self,
        laid: &mut Laid,
        leaf: usize,
        ((x, y, room), em): ((f32, f32, f32), f32),
    ) {
        let count = self.leaves();
        let size = TURN * em;
        let words = format!("{} / {count}", leaf + 1);
        let small = Type::new(FINE * em, REGULAR);
        let wide = span(&words, small) + 2.0 * size;
        let left = x + (room - wide) / 2.0;
        let hand = (small, TEXT_SECONDARY, Align::Center);
        laid.line(&words, hand, (left, y, wide, size));
        let before = leaf.checked_sub(1);
        let after = Some(leaf + 1).filter(|next| *next < count);
        [
            (Icon::Previous, before, left),
            (Icon::Next, after, left + wide - size),
        ]
        .into_iter()
        .for_each(|(icon, to, x)| {
            let frame: Frame = (x, y, size, size);
            let color = to.map_or(TEXT_DISABLED, |_| TEXT_PRIMARY);
            let by = (size - ICON * em) / 2.0;
            laid.put(Look::Icon { icon, color }, inner(frame, by));
            laid.peeks
                .extend(to.map(|to| (frame, self.peek(to))));
        });
    }
}

/// All of `loads`, one of which, `at`, is looked into, in part `leaf`: that,
/// as tall as the tallest of them is, so that nothing moves as another is
/// looked into.
pub fn opened(
    loads: &[Load],
    (at, leaf): (usize, usize),
    (wide, em): (f32, f32),
) -> Object {
    let foot = loads
        .iter()
        .map(|load| load.shown(0, (wide, em)).height)
        .fold(0.0, f32::max);
    let turns = loads
        .iter()
        .any(|load| load.leaves() > 1);
    let below = if turns { TURN * em } else { EDGE * em };
    let load = &loads[at];
    let mut laid = load.shown(leaf, (wide, em));
    if load.leaves() > 1 {
        load.turns(&mut laid, leaf, ((0.0, foot, wide), em));
    }
    laid.height = foot + below;
    laid.put(Lit::Not.frame(), (0.0, 0.0, wide, laid.height));
    Object { laid, wide }
}
