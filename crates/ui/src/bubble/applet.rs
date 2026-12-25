//! # Applet Module
//!
//! An interactive bubble laid out: its text as an answer's is, and all else
//! in the interface's own type and shapes, sized with the text. A button
//! stands at the end of the line that says what it is for, dark while it
//! offers something, and outlined once all it does is take that back.
//!
//! Where all else stands is the bubble's own to say, to the last gap: its parts
//! are in groups, across or down, within one another, each as large and as far
//! from the next as the bubble has it. Nothing here moves or adds any of that.
//! What the bubble changes is the tablet's to draw, and not the agent's, which
//! could mislead: a part may be a view of it. What no part of an older bubble
//! shows of that is told in words under its control. Options to choose from are
//! drawn too, where what they make can be, and are then all there is to see:
//! they are what they would be called, unless other bubbles stand by. While
//! its control does nothing, it is one grey line, and says why: it was composed
//! for the states it has, and is in none of them. Positions are in the pixels
//! of the answers' layout, from the bubble's text corner; the session scales
//! them with the view.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::mem;
use std::ptr;

use stepanova_core::applet::Applet;
use stepanova_core::applet::Control;
use stepanova_core::applet::EM;
use stepanova_core::applet::Facet;
use stepanova_core::applet::Group;
use stepanova_core::applet::Label;
use stepanova_core::applet::Look as Shown;
use stepanova_core::applet::Part;
use stepanova_core::applet::Place;
use stepanova_core::applet::Sight;
use stepanova_core::applet::Told;
use stepanova_core::applet::UNDO;
use stepanova_core::applet::Value;
use stepanova_core::applet::View;
use stepanova_core::config::Part as Of;
use stepanova_core::config::Piece;
use stepanova_core::entry::Fact;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Root;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Hand;
use stepanova_core::profile::Size;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Inline;
use stepanova_core::routine::Routine;
use stepanova_core::session::Effort;
use stepanova_core::session::Params;
use stepanova_core::session::Tier;

use crate::bubble::exhibit::Exhibit;
use crate::bubble::exhibit::listed;
use crate::bubble::exhibit::side;
use crate::bubble::fold::Peek;
use crate::bubble::laid::CORNER;
use crate::bubble::laid::Frame;
use crate::bubble::laid::LINE;
use crate::bubble::laid::Laid;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::laid::Room;
use crate::bubble::laid::STRONG;
use crate::bubble::laid::beside;
use crate::bubble::laid::inner;
use crate::bubble::laid::span;
use crate::bubble::object::Kit;
use crate::bubble::object::Object;
use crate::bubble::object::SLIM;
use crate::bubble::object::option;
use crate::icon::Icon;
use crate::scene::Align;
use crate::scene::Look;
use crate::token::ICON_INVERSE;
use crate::token::LINE_DEFAULT;
use crate::token::LINE_STRONG;
use crate::token::PAPER;
use crate::token::STROKE_CHOSEN;
use crate::token::STROKE_DEFAULT;
use crate::token::TEXT_DISABLED;
use crate::token::TEXT_PRIMARY;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;
use crate::widget::cut;
use crate::widget::wrap;

/* CONSTANTS */

/// The sizes below are in ems of the text, as an answer's are.
///
/// The gap between the parts of an older bubble, which says none, one above
/// the other and side by side.
const GAP: f32 = 1.3;
const ASIDE: f32 = 1.6;
/// How narrow a part may be beside others in an older bubble.
const COLUMN: f32 = 10.0;
/// The gap between options drawn side by side, and the least room a part
/// beside others has.
const APART: f32 = 2.4;
const LEAST: f32 = 4.0;
/// How tall a button is, and how much wider than its words.
const HIGH: f32 = 2.7;
const PAD: f32 = 2.4;
/// How tall an option is, the gap between two, and how much wider than its
/// words one is.
const CHIP: f32 = 2.4;
const BETWEEN: f32 = 0.5;
const ROUND: f32 = 1.8;
/// A switch, across and down.
const SWITCH: (f32, f32) = (3.0, 1.7);
/// A box to tick.
const BOX: f32 = 1.5;
/// The size of what is said of a bubble that does nothing, in hundredths.
const SMALL: u16 = 90;
/// The gap above what tells more of the part over it, and above options.
const UNDER: f32 = 0.7;
const CLEAR: f32 = 1.1;
/// How much more room pictures to choose from have under what they are of, so
/// that it stands off from them as they do not from what each is called.
const OVER: f32 = 0.9;
/// How tall a line of words in the type of the interface is, next to them.
const CLOSE: f32 = 1.3;
/// How large the words a bubble begins with are.
const HEAD: f32 = 1.12;
/// The dot before what an option drawn is called.
const DOT: f32 = 1.0;
/// How many lines the words of a control take at most.
const LINES: usize = 4;
/// How many options are drawn side by side at most.
const TILES: usize = 5;
/// More room than anything needs.
const PLENTY: f32 = 1e6;
/// How many letters of some words they are called by.
const NAMED: usize = 40;

/// What a button and its title are called among what is laid out.
pub const BUTTON: &str = "the button and what it is for";
/// What options and their title are called among it.
pub const PICKER: &str = "what there is to choose";
/// Parts of the configuration that tell how a bubble shows things: the hours,
/// the panels and the side they are on, how large its text is, and the model
/// asked where nothing else is said. What each is here says nothing.
const MANNERS: [Value; 6] = [
    Value::Config(Piece::Effort(Effort::Medium)),
    Value::Config(Piece::Tier(Tier::Balanced)),
    Value::Config(Piece::Layout(Root::Canvas, None)),
    Value::Config(Piece::Answers(Size::Medium)),
    Value::Config(Piece::Clock(Clock::Full)),
    Value::Config(Piece::Hand(Hand::Right)),
];

/* TYPE ALIASES */

/// A state of a control, both by their numbers.
pub type Choice = (u16, u16);

/// How the thing a value is of is, and what a document is called.
pub type Sayings<'a> = (
    &'a dyn Fn(&Value) -> Option<Value>,
    &'a dyn Fn(DocID) -> Option<String>,
);

/// What a button reads, the state a tap goes on to, if one does, and whether
/// that is something it offers.
type Face = (String, Option<usize>, bool);

/* API STRUCTURES */

/// How things are that the interactive bubbles of a session are of, and
/// what the documents among them are called.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Things {
    /// What the documents known are called.
    pub titles: BTreeMap<DocID, String>,
    /// How the things known are.
    pub values: Vec<Value>,
    /// What of which space the person looks at in the bubble they are for.
    pub peek: Peek,
    /// Whether no other bubble stands by the one they are for, so that what
    /// it is about is plain from the answer.
    pub alone: bool,
}

/* STRUCTURES */

/// Lays out an applet, of whose first control state `chosen` holds: `count`
/// of its controls are numbered so far. What it sets stands out as `lit` does,
/// keeps to `place`, and has parts `gap` ems apart; older bubbles say neither.
/// If it is to `fit`, all of it keeps to the left, to see how wide it is:
/// `wides` is how wide each part seen so far is, by where it is, what holds
/// and its type, had it the `whole` room of the bubble. What a control is
/// called has `under` it what says more of that, if anything does.
struct Setter<'a> {
    wides: HashMap<(usize, Option<usize>, u32), f32>,
    chosen: Option<usize>,
    place: Option<Place>,
    under: Option<Part>,
    gap: Option<f32>,
    applet: &'a Applet,
    things: &'a Things,
    count: u16,
    laid: Laid,
    whole: f32,
    fit: bool,
    lit: Lit,
    em: f32,
}

/* IMPLEMENTATIONS */

impl Things {
    /// How what `asked` are of is, and what any bubble is told by, as `now`
    /// says each is, and what `title` says each document is called. No setting
    /// or title is asked for twice: bubbles that sort documents into spaces
    /// each hold all that are in any.
    pub fn known(asked: &[&Value], (now, title): Sayings<'_>) -> Things {
        let mut parts = BTreeSet::new();
        let values: Vec<Value> = asked
            .iter()
            .copied()
            .chain(&MANNERS)
            .filter(|value| value.settable())
            .filter(|value| match value {
                Value::Config(piece) => parts.insert(piece.part()),
                _ => true,
            })
            .filter_map(now)
            .collect();
        let docs: BTreeSet<DocID> = asked
            .iter()
            .copied()
            .chain(&values)
            .flat_map(Value::docs)
            .collect();
        Things {
            titles: docs
                .into_iter()
                .filter_map(|doc| Some((doc, title(doc)?)))
                .collect(),
            values,
            ..Things::default()
        }
    }

    /// Those of what `applet` is of, and of what any is told by.
    pub fn of(&self, applet: &Applet) -> Things {
        let now = |value: &Value| self.now(value);
        let title = |doc| self.titles.get(&doc).cloned();
        Things {
            alone: self.alone,
            peek: self.peek,
            ..Things::known(&applet.values(), (&now, &title))
        }
    }

    /// How the thing `value` is of is, if it is known.
    pub fn now(&self, value: &Value) -> Option<Value> {
        self.values
            .iter()
            .find(|known| known.of(value))
            .cloned()
    }

    /// How `part` of the tablet is set, if that is known.
    pub fn piece(&self, part: Of) -> Option<&Piece> {
        self.values
            .iter()
            .find_map(|known| match known {
                Value::Config(piece) if piece.part() == part => Some(piece),
                _ => None,
            })
    }
}

/// `applet` laid out `wide` pixels wide, its text `em` pixels to the em,
/// things being as `things` say: grey as a whole while no control of it does
/// anything, and then no more than its title, why that is, and its control.
pub fn lay(applet: &Applet, things: &Things, (wide, em): (f32, f32)) -> Laid {
    let mut setter = Setter {
        whole: wide,
        ..Setter::new(applet, things, em)
    };
    let room = (0.0, 0.0, wide);
    let height = match setter.shut() {
        Some(control) => {
            setter.under = Some(setter.since(control));
            setter.control(control, 0, room)
        },
        None => setter.stack(&applet.parts, room),
    };
    if setter.closed() {
        setter.laid.pale(TEXT_DISABLED);
    }
    Laid {
        height,
        ..setter.laid
    }
}

/// What the first control of `applet` changes, things being as `things` say,
/// that no part shows before a tap; or of which none shows what that would
/// bring, neither before it, as what would be, nor after it, as what is; of
/// a job, when it runs and what it asks, in words, each if it changes.
/// Options drawn, or named as what they make, show that; and tags given
/// along with something else are left out, as there may be hundreds.
pub fn unshown(applet: &Applet, things: &Things) -> Vec<(Told, Option<Facet>)> {
    let setter = Setter::new(applet, things, 1.0);
    let controls = applet.controls();
    let Some(control) = controls.first() else {
        return Vec::new();
    };
    let told = control.told(&|value| setter.now(value));
    if setter.pictured(control).is_some() {
        return Vec::new();
    }
    let before = setter.chosen.unwrap_or(0);
    let all: Vec<Vec<&View>> = (0..control.states.len())
        .map(|state| {
            applet
                .parts
                .iter()
                .flat_map(|part| views(part, Some(state)))
                .collect()
        })
        .collect();
    let shows = |told: &Told, at: u16, facet: Option<Facet>, to: usize| {
        let of = |view: &&&View| {
            view.which.contains(&at)
                && (view.facet.is_none() || view.facet == facet)
                && !(view.words && unsaid(told, to, facet))
        };
        let would = |view: &View| {
            view.sight == Sight::Both || view.sight == Sight::State(to as u16)
        };
        let is = |view: &View| would(view) || view.sight == Sight::Now;
        let first = || all[before].iter().filter(of);
        let then = || all[to].iter().filter(of);
        let brings =
            first().any(|view| would(view)) || then().any(|view| is(view));
        brings && first().next().is_some()
    };
    let shown = |told: &Told, facet: Option<Facet>| {
        let states = 0..told.states.len();
        states
            .filter(|to| *to != before)
            .flat_map(|to| {
                told.at
                    .iter()
                    .map(move |at| (*at, to))
            })
            .all(|(at, to)| shows(told, at, facet, to))
    };
    let alone = told.iter().all(along);
    told.into_iter()
        .filter(|told| alone || !along(told))
        .filter(|told| !echoed(control, told))
        .flat_map(|told| {
            facets(&told)
                .into_iter()
                .filter(|facet| !shown(&told, *facet))
                .map(|facet| (told.clone(), facet))
                .collect::<Vec<(Told, Option<Facet>)>>()
        })
        .collect()
}

/// Whether the options of the first control of `applet` are drawn, each as
/// what it makes, things being as `things` say.
pub fn pictured(applet: &Applet, things: &Things) -> bool {
    let setter = Setter::new(applet, things, 1.0);
    applet
        .controls()
        .first()
        .is_some_and(|control| setter.pictured(control).is_some())
}

/// `applet` and `things` as a tap leaves them that has its first control go
/// to state `to`.
pub fn tapped(applet: &Applet, things: &Things, to: usize) -> (Applet, Things) {
    let now = |value: &Value| applet.now(value, &|value| things.now(value));
    let made = applet
        .controls()
        .first()
        .map(|control| control.moves(to, &now))
        .unwrap_or_default();
    let values = things
        .values
        .iter()
        .map(|is| {
            made.iter()
                .find(|made| made.of(is))
                .unwrap_or(is)
        })
        .cloned()
        .collect();
    let things = Things {
        titles: things.titles.clone(),
        alone: things.alone,
        peek: things.peek,
        values,
    };
    (applet.put(&made), things)
}

impl<'a> Setter<'a> {
    /// One that has set nothing of `applet` yet.
    fn new(applet: &'a Applet, things: &'a Things, em: f32) -> Self {
        let first = applet
            .controls()
            .into_iter()
            .next();
        let now = |value: &Value| applet.now(value, &|value| things.now(value));
        Setter {
            chosen: first.and_then(|control| control.chosen(&now)),
            wides: HashMap::new(),
            laid: Laid::default(),
            place: None,
            whole: 0.0,
            under: None,
            fit: false,
            lit: Lit::Is,
            gap: None,
            count: 0,
            applet,
            things,
            em,
        }
    }

    /// Its control, if it has one that does nothing, and that is called
    /// something.
    fn shut(&self) -> Option<&'a Control> {
        let controls = self.applet.controls();
        let [control] = controls[..] else {
            return None;
        };
        let line = !matches!(control.look, Shown::Switch | Shown::Check);
        (self.closed() && line && !control.label.is_empty()).then_some(control)
    }
}

impl Setter<'_> {
    /// How the thing `value` is of is now.
    fn now(&self, value: &Value) -> Option<Value> {
        self.applet
            .now(value, &|value| self.things.now(value))
    }

    /// Whether it has controls, and none that does anything.
    fn closed(&self) -> bool {
        let controls = self.applet.controls();
        let now = |value: &Value| self.now(value);
        let open = |control: &&Control| control.open(&now);
        !controls.is_empty() && !controls.iter().any(open)
    }

    /// Why `control` does nothing, in a line to stand under its title: what
    /// is otherwise since, if that is one thing and said in a few words.
    fn since(&self, control: &Control) -> Part {
        let now = |value: &Value| self.now(value);
        let told = control.told(&now);
        let mut other = told
            .iter()
            .filter(|told| told.now.is_none());
        let words = match (other.next(), other.next()) {
            (Some(told), None) if !told.says.is_empty() => {
                format!("Changed since: {}", self.exhibit(0.0).now(told))
            },
            (None, _) if control.chosen(&now).is_some() => {
                "The library has no room for another page.".into()
            },
            _ => "Changed since.".into(),
        };
        Part::Label(Label {
            strong: false,
            quiet: true,
            size: SMALL,
            words,
        })
    }

    /// How the tablet is set that shows it.
    fn kit(&self) -> Kit<'_> {
        let things = self.things;
        Kit {
            clock: match things.piece(Of::Clock) {
                Some(Piece::Clock(clock)) => *clock,
                _ => Clock::default(),
            },
            hand: match things.piece(Of::Hand) {
                Some(Piece::Hand(hand)) => *hand,
                _ => Hand::default(),
            },
            notes: match things.piece(Of::Layout(Root::Canvas)) {
                Some(Piece::Layout(_, panels)) => panels.as_deref(),
                _ => None,
            },
            titles: &things.titles,
            peek: Some(things.peek),
            em: self.em,
        }
    }

    /// The model the tablet asks anything by, and how hard that thinks, as
    /// far as is known.
    fn usual(&self) -> Option<Params> {
        let asks = [Of::Effort, Of::Tier].map(|part| self.things.piece(part));
        match asks {
            [
                Some(Piece::Effort(effort)),
                Some(Piece::Tier(tier)),
            ] => Some(Params {
                effort: *effort,
                tier: *tier,
            }),
            _ => None,
        }
    }

    /// What shows a change in a room `wide` pixels wide.
    fn exhibit(&self, wide: f32) -> Exhibit<'_> {
        Exhibit {
            usual: self.usual(),
            place: self.place.unwrap_or(Place::Start),
            kit: self.kit(),
            lit: self.lit,
            wide,
        }
    }

    /// Whether `part` shows.
    fn shows(&self, part: &Part) -> bool {
        let Part::While(values, _) = part else {
            return true;
        };
        self.applet
            .is(values, &|value| self.things.now(value))
    }

    /// Sets `parts` one below the other, those not shown taking no room: the
    /// foot of the last, and of what is left free under it.
    fn stack(&mut self, parts: &[Part], (x, y, wide): Room) -> f32 {
        let gap = self.gap.unwrap_or(GAP);
        let (_, free, foot) = parts.iter().enumerate().fold(
            (false, None, y),
            |(begun, free, foot): (bool, Option<f32>, f32), (n, part)| {
                if n >= 2 && subtitle(&parts[n - 2..]).is_some() {
                    return (begun, None, foot);
                }
                self.under = subtitle(&parts[n..]).cloned();
                if let Part::Space(more) = part {
                    let more = free.unwrap_or_default() + ems(*more);
                    return (begun, Some(more), foot);
                }
                let usual = if begun { gap } else { 0.0 };
                let top = foot + free.unwrap_or(usual) * self.em;
                let end = self.part(part, (x, top, wide));
                match end > top {
                    true => (true, None, end),
                    false => (begun, free, foot),
                }
            },
        );
        foot + free.unwrap_or_default() * self.em
    }

    /// Sets `part`: its foot, or the top of its room if it is not shown.
    fn part(&mut self, part: &Part, room: Room) -> f32 {
        let (x, y, wide) = room;
        match part {
            Part::While(..) if !self.shows(part) => {
                self.count += part.controls().len() as u16;
                y
            },
            Part::While(_, parts) => self.stack(parts, room),
            Part::Each(states) => self.state(states, room),
            Part::Control(control) => {
                let number = self.number();
                let laid = self.apart(|setter| {
                    setter.control(control, number, (0.0, 0.0, wide))
                });
                let foot = y + laid.height;
                let name = match control.look {
                    Shown::Button => BUTTON,
                    _ => PICKER,
                };
                self.laid
                    .piece(laid, name.into(), (x, y));
                self.under((number, control), (x, foot, wide))
            },
            Part::Label(label) => self.label(label, room),
            Part::Text(blocks) if self.asked(blocks) => y,
            Part::Text(blocks) => self.text(blocks, room),
            Part::Shows(view) => self.view(view, room),
            Part::Space(_) => y,
            Part::Line => {
                let line = (x, y, wide, STROKE_DEFAULT);
                self.rule(line);
                y + STROKE_DEFAULT
            },
            Part::Row(parts) => self.row(parts, room),
            Part::Group(group) => {
                let (laid, edge) = self.grouped(group, wide);
                let tall = laid.height;
                if tall > 0.0 {
                    self.framed((laid, edge), (x, y, wide, tall));
                }
                y + tall
            },
        }
    }

    /// Whether `blocks`, of an older bubble, are what a job in it asks, which
    /// is told by itself.
    fn asked(&self, blocks: &[Block]) -> bool {
        let said = blocks.first().and_then(quoted);
        self.gap.is_none()
            && self
                .applet
                .controls()
                .into_iter()
                .flat_map(jobs)
                .any(|(_, job)| said == Some(&*job.words))
    }

    /// Sets `parts`, of an older bubble, side by side: controls as wide as
    /// they are, and all else in the room they leave, at one another's
    /// middle; or one below the other, if they do not fit so.
    fn row(&mut self, parts: &[Part], room: Room) -> f32 {
        let small = |part: &Part| match part {
            Part::Control(control) => control.label.is_empty(),
            _ => false,
        };
        let widths = parts
            .iter()
            .map(|part| u16::from(!small(part)));
        let row = Group {
            gap: (ASIDE * f32::from(EM)) as u16,
            place: Some(Place::Middle),
            widths: widths.collect(),
            parts: parts.to_vec(),
            across: true,
            ..Group::default()
        };
        let all: f32 = parts
            .iter()
            .map(|part| match small(part) {
                true => self.natural(part, room.2),
                false => COLUMN * self.em,
            })
            .sum::<f32>()
            + parts.len() as f32 * ASIDE * self.em;
        match all > room.2 + ASIDE * self.em {
            true => self.stack(parts, room),
            false => {
                let gap = self.gap;
                let wides = mem::take(&mut self.wides);
                let foot = self.part(&Part::Group(row), room);
                (self.gap, self.wides) = (gap, wides);
                foot
            },
        }
    }

    /// Adds the fine line `frame` is, which is as wide as what it is with.
    fn rule(&mut self, frame: Frame) {
        let mut laid = Laid {
            height: frame.3,
            ..Laid::default()
        };
        let wide = if self.fit { 0.0 } else { frame.2 };
        let whole = (0.0, 0.0, wide, frame.3);
        laid.put(Look::fill(LINE_DEFAULT, 0.0), whole);
        self.laid
            .piece(laid, "the line".into(), (frame.0, frame.1));
    }

    /// Sets `label`: its foot.
    fn label(&mut self, label: &Label, (x, y, wide): Room) -> f32 {
        let weight = if label.strong { STRONG } else { REGULAR };
        let tone = match label.quiet {
            true => TEXT_SECONDARY,
            false => self.lit.tone(),
        };
        let kind = Type::new(ems(label.size) * self.em, weight);
        let align = side(self.place.unwrap_or(Place::Start));
        let mut laid = Laid::default();
        let hand = ((kind, tone, align), usize::MAX, CLOSE);
        laid.height = laid.write(&label.words, hand, (0.0, 0.0, wide));
        let foot = y + laid.height;
        self.laid
            .piece(laid, called(&label.words), (x, y));
        foot
    }

    /// Sets `blocks`, all of them where the parts are kept to, their lines
    /// beginning at one edge: their foot.
    fn text(&mut self, blocks: &[Block], (x, y, wide): Room) -> f32 {
        let mut laid = Laid::default();
        let foot = laid.text(blocks, (self.lit, self.em), (0.0, 0.0, wide));
        laid.height = foot;
        let drawn = blocks.iter().all(figure);
        let from = if drawn { laid.start() } else { 0.0 };
        let left = match self.place {
            None => 0.0,
            Some(Place::Start) => -from,
            Some(Place::End) => wide - laid.reach(),
            Some(Place::Middle) => (wide - laid.reach() - from) / 2.0,
        };
        let plain: String = blocks
            .iter()
            .map(Block::plain)
            .collect();
        let name = match drawn {
            true => "the drawing".into(),
            false => called(&plain),
        };
        self.laid
            .piece(laid, name, (x + left, y));
        y + foot
    }

    /// Sets that of `states` which holds, by the control they are of: its
    /// foot.
    fn state(&mut self, states: &[Vec<Part>], room: Room) -> f32 {
        let chosen = self.chosen;
        states
            .iter()
            .enumerate()
            .fold(room.1, |foot, (n, parts)| {
                if chosen == Some(n) {
                    return self.stack(parts, room);
                }
                let skipped = parts.iter().map(Part::controls);
                self.count += skipped
                    .map(|all| all.len() as u16)
                    .sum::<u16>();
                foot
            })
    }

    /// What `control` does to what `view` is of: while the room that takes is
    /// measured, as if the state it is measured for held.
    fn told(&self, control: &Control, view: &View) -> Vec<Told> {
        let measured = self.chosen.filter(|_| self.fit);
        let told = control.told(&|value| self.now(value));
        narrowed(told, view)
            .into_iter()
            .map(|told| Told {
                now: told
                    .now
                    .map(|now| measured.unwrap_or(now)),
                ..told
            })
            .collect()
    }

    /// Has `view` in `room`: its foot.
    fn view(&mut self, view: &View, (x, y, wide): Room) -> f32 {
        let applet = self.applet;
        let controls = applet.controls();
        let Some(control) = controls.first() else {
            return y;
        };
        let told = self.told(control, view);
        let laid = self
            .exhibit(wide)
            .seen(&told, view);
        let foot = y + laid.height;
        let state = match view.sight {
            Sight::State(n) => control
                .states
                .get(usize::from(n))
                .map(|state| format!(" in \u{201c}{}\u{201d}", state.label)),
            Sight::Both | Sight::Now => None,
        };
        let of = told
            .first()
            .map_or(String::new(), |told| told.name.clone());
        let side = match view.facet {
            Some(Facet::Hours) => ", its hours",
            Some(Facet::Words) => ", its prompt",
            Some(Facet::Days) => ", its days",
            Some(Facet::Time) => ", its time",
            None => "",
        };
        let state = state.unwrap_or_default();
        let kind = if view.words { "sentence on" } else { "view of" };
        let name = format!("the {kind} {of}{side}{state}");
        self.laid.piece(laid, name, (x, y));
        foot
    }

    /// Lays out by itself what `set` sets, from the corner on, and as tall as
    /// it says.
    fn apart(&mut self, set: impl FnOnce(&mut Self) -> f32) -> Laid {
        let before = mem::take(&mut self.laid);
        let height = set(self);
        let laid = mem::replace(&mut self.laid, before);
        Laid { height, ..laid }
    }

    /// `part` laid out by itself `wide` pixels wide, from the corner on, and
    /// the outline it is to have around it, if it is to have one.
    fn cell(&mut self, part: &Part, wide: f32) -> (Laid, Option<Lit>) {
        let room = (0.0, 0.0, wide);
        match part {
            Part::Group(group) => self.grouped(group, wide),
            part => (self.apart(|setter| setter.part(part, room)), None),
        }
    }

    /// How wide `part` is by itself in a room `wide` pixels wide, at its
    /// widest in any state, so that nothing moves by a tap.
    fn natural(&mut self, part: &Part, wide: f32) -> f32 {
        let before = (self.count, self.chosen, self.fit, self.place);
        let (count, chosen, fit, place) = before;
        let controls = self.applet.controls();
        let states = controls
            .first()
            .map_or(1, |control| control.states.len());
        let states: Vec<Option<usize>> = match fit {
            false => (0..states).map(Some).collect(),
            true => vec![chosen],
        };
        self.place = place.and(Some(Place::Start));
        self.fit = true;
        let own = states
            .into_iter()
            .map(|state| {
                self.chosen = state;
                self.count = count;
                self.extent(part)
            })
            .fold(0.0, f32::max);
        (self.count, self.chosen, self.fit, self.place) = before;
        (own.ceil() + 1.0).min(wide)
    }

    /// How wide `part` is in the state that holds, had it all the room of the
    /// bubble: seen once, however often it is asked, as parts of parts are.
    fn extent(&mut self, part: &Part) -> f32 {
        let at = ptr::from_ref(part).addr();
        let of = (at, self.chosen, self.em.to_bits());
        if let Some(known) = self.wides.get(&of) {
            return *known;
        }
        let own = self
            .cell(part, self.whole)
            .0
            .reach();
        self.wides.insert(of, own);
        own
    }

    /// `group` laid out by itself in the same way.
    fn grouped(&mut self, group: &Group, wide: f32) -> (Laid, Option<Lit>) {
        let of = group
            .of
            .map(|n| Lit::is(self.chosen == Some(usize::from(n))));
        let own = match (self.fit, group.across) {
            (true, _) => Some(Place::Start),
            (false, true) => self.place,
            (false, false) => group.place.or(self.place),
        };
        let before = (self.lit, self.place, self.gap, self.em);
        self.lit = of.unwrap_or(self.lit);
        self.place = own.or(Some(Place::Start));
        self.gap = Some(ems(group.gap));
        self.em *= ems(group.size);
        let inset = ems(group.pad) * self.em;
        let room = (inset, inset, (wide - 2.0 * inset).max(self.em));
        let mut laid = self.apart(|setter| {
            let foot = match group.across {
                true => setter.abreast(group, room),
                false => setter.stack(&group.parts, room),
            };
            if foot > inset { foot + inset } else { 0.0 }
        });
        (self.lit, self.place, self.gap, self.em) = before;
        if self.fit {
            let own = (0.0, 0.0, laid.reach() + inset, laid.height);
            laid.put(Look::fill(PAPER, 0.0), own);
            return (laid, None);
        }
        let edge = group
            .boxed
            .then_some(of.unwrap_or(Lit::Not));
        (laid, edge)
    }

    /// Adds a cell in `frame`, its outline around all of that.
    fn framed(&mut self, (laid, edge): (Laid, Option<Lit>), frame: Frame) {
        if let Some(edge) = edge {
            self.laid.put(edge.frame(), frame);
        }
        self.laid
            .add(laid, (frame.0, frame.1));
    }

    /// How wide each of the parts of `group`, side by side in a room `wide`
    /// pixels wide, is, and how far each keeps from the one before it.
    fn widths(&mut self, group: &Group, wide: f32) -> (Vec<f32>, Vec<f32>) {
        let em = self.em;
        let parts = &group.parts;
        let free = |part: &Part| matches!(part, Part::Space(_));
        let gaps: Vec<f32> = (0..parts.len())
            .map(|n| {
                let none = n == 0 || free(&parts[n]) || free(&parts[n - 1]);
                if none { 0.0 } else { ems(group.gap) * em }
            })
            .collect();
        let shares = match group.widths.len() == parts.len() {
            true => group.widths.clone(),
            false => vec![1; parts.len()],
        };
        let own: Vec<Option<f32>> = parts
            .iter()
            .zip(&shares)
            .map(|(part, share)| match part {
                Part::Space(own) => Some(ems(*own) * em),
                Part::Line => Some(STROKE_DEFAULT),
                part if *share == 0 => Some(self.natural(part, wide)),
                _ => None,
            })
            .collect();
        let fixed = |part: &Part| matches!(part, Part::Space(_) | Part::Line);
        let sum = |keep: bool| -> f32 {
            own.iter()
                .zip(parts)
                .filter(|(_, part)| fixed(part) == keep)
                .filter_map(|(own, _)| *own)
                .sum()
        };
        let whole: f32 = own
            .iter()
            .zip(&shares)
            .filter(|(own, _)| own.is_none())
            .map(|(_, share)| f32::from(*share))
            .sum();
        let sharing = own
            .iter()
            .filter(|own| own.is_none())
            .count();
        let rest = wide - gaps.iter().sum::<f32>() - sum(true);
        let most = (rest - LEAST * em * sharing as f32).max(0.0);
        let scale = (most / sum(false).max(1.0)).min(1.0);
        let rest = (rest - sum(false) * scale).max(0.0);
        let wides = own
            .iter()
            .zip(&shares)
            .zip(parts)
            .map(|((own, share), part)| match own {
                Some(own) if fixed(part) => *own,
                Some(own) => (own * scale).max(1.0),
                None => (rest * f32::from(*share) / whole).max(1.0),
            });
        (wides.collect(), gaps)
    }

    /// Sets the parts of `group` side by side, each as wide as that says:
    /// the foot of the tallest. One that shows nothing keeps its place, so
    /// that none moves by a tap.
    fn abreast(&mut self, group: &Group, (x, y, wide): Room) -> f32 {
        let (wides, gaps) = self.widths(group, wide);
        let rest = wide
            - wides
                .iter()
                .chain(&gaps)
                .sum::<f32>();
        let left = match group.along {
            _ if self.fit => 0.0,
            None | Some(Place::Start) => 0.0,
            Some(Place::Middle) => rest.max(0.0) / 2.0,
            Some(Place::End) => rest.max(0.0),
        };
        let cells: Vec<(Laid, Option<Lit>)> = group
            .parts
            .iter()
            .zip(&wides)
            .map(|(part, own)| match part {
                Part::Line => (Laid::default(), None),
                part => self.cell(part, *own),
            })
            .collect();
        let tall = cells
            .iter()
            .map(|(laid, _)| laid.height)
            .fold(0.0, f32::max);
        let lefts = wides
            .iter()
            .zip(&gaps)
            .scan(x + left, |at, (own, gap)| {
                let left = *at + gap;
                *at = left + own;
                Some(left)
            });
        cells
            .into_iter()
            .zip(&group.parts)
            .zip(lefts.zip(&wides))
            .for_each(|((cell, part), (left, own))| {
                if matches!(part, Part::Line) {
                    return self.rule((left, y, *own, tall));
                }
                let high = cell.0.height;
                let (down, high) = match group.place {
                    None => (0.0, tall),
                    Some(Place::Start) => (0.0, high),
                    Some(Place::End) => (tall - high, high),
                    Some(Place::Middle) => ((tall - high) / 2.0, high),
                };
                if cell.0.height > 0.0 {
                    self.framed(cell, (left, y + down, *own, high));
                }
            });
        y + tall
    }

    /// How wide `control`, a button, is, whatever it reads.
    fn width(&self, control: &Control) -> f32 {
        let em = self.em;
        control
            .states
            .iter()
            .map(|state| span(&state.label, Type::new(em, STRONG)))
            .fold(0.0, f32::max)
            + PAD * em
    }

    /// How wide each option of `control` is: as steps, all alike.
    fn options(&self, control: &Control) -> Vec<f32> {
        let chosen = control.chosen(&|value| self.now(value));
        let wides: Vec<f32> = control
            .states
            .iter()
            .enumerate()
            .map(|(n, state)| {
                let kind = Lit::is(chosen == Some(n)).kind(self.em);
                span(&state.label, kind) + ROUND * self.em
            })
            .collect();
        match control.look {
            Shown::Steps => {
                let most = wides
                    .iter()
                    .copied()
                    .fold(0.0, f32::max);
                vec![most; wides.len()]
            },
            _ => wides,
        }
    }

    /// How far the options of `control` keep from one another: steps not at
    /// all.
    fn between(&self, control: &Control) -> f32 {
        match control.look {
            Shown::Steps => 0.0,
            _ => BETWEEN * self.em,
        }
    }

    /// How wide the options of `control` are side by side.
    fn across(&self, control: &Control) -> f32 {
        let wides = self.options(control);
        let gaps = wides.len().saturating_sub(1) as f32;
        wides.iter().sum::<f32>() + gaps * self.between(control)
    }

    /// The number of the control being set.
    fn number(&mut self) -> u16 {
        self.count += 1;
        self.count - 1
    }

    /// Sets `control`, of this number: its foot.
    fn control(&mut self, control: &Control, number: u16, room: Room) -> f32 {
        match control.look {
            Shown::Switch | Shown::Check => self.toggle(control, number, room),
            Shown::Choice | Shown::Steps => self.choice(control, number, room),
            Shown::Button if control.label.is_empty() => {
                let (x, y, _) = room;
                let face = self.face(control);
                let foot = self.done(control, &face, room);
                let own = self.width(control).min(room.2);
                let tall = HIGH * self.em;
                self.button(&face, number, (x, y, own, tall));
                foot.max(y + tall)
            },
            Shown::Button => self.head(control, number, room),
        }
    }

    /// Sets `control`, a button, at the end of the line that says what it is
    /// for, both at one middle: its foot.
    fn head(
        &mut self,
        control: &Control,
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let own = self.width(control).min(wide / 2.0);
        let room = wide - own - ASIDE * em;
        let face = self.face(control);
        let open = face.1.is_some();
        let words =
            self.apart(|setter| setter.titled(control, open, (0.0, 0.0, room)));
        let tall = words.height.max(HIGH * em);
        let down = (tall - words.height) / 2.0;
        self.laid.add(words, (x, y + down));
        let top = y + (tall - HIGH * em) / 2.0;
        self.button(
            &face,
            number,
            (x + wide - own, top, own, HIGH * em),
        );
        y + tall
    }

    /// What `control`, of this number, changes that no part shows, nor it
    /// itself.
    fn untold(&self, (number, control): (u16, &Control)) -> Vec<Told> {
        if number == 0
            && self
                .applet
                .parts
                .iter()
                .flat_map(|part| views(part, None))
                .next()
                .is_some()
        {
            return Vec::new();
        }
        let mut told = control.told(&|value| self.now(value));
        if self.pictured(control).is_some() {
            return Vec::new();
        }
        told.retain(|told| !echoed(control, told));
        told
    }

    /// Tells what `control`, of this number, changes, if no other part shows
    /// that, in sentences under it, `y` being its foot: the new foot.
    fn under(
        &mut self,
        (number, control): (u16, &Control),
        (x, y, wide): Room,
    ) -> f32 {
        let told = self.untold((number, control));
        if told.is_empty() {
            return y;
        }
        let view = View {
            sight: Sight::Both,
            words: true,
            ..View::default()
        };
        let laid = self
            .exhibit(wide)
            .seen(&told, &view);
        let top = y + UNDER * self.em;
        let foot = top + laid.height;
        self.laid.add(laid, (x, top));
        foot
    }

    /// What the options of `control` are of, if each can be drawn as what it
    /// makes: one thing, or the library's spaces and its pages, or what it says
    /// of some documents, whatever tags go along with that, and of which there
    /// is no picture beside them.
    fn pictured(&self, control: &Control) -> Option<Vec<Told>> {
        let count = control.states.len();
        let few = (2..=TILES).contains(&count);
        if control.look != Shown::Choice || !few {
            return None;
        }
        let told: Vec<Told> = control
            .told(&|value| self.now(value))
            .into_iter()
            .filter(|told| !along(told))
            .collect();
        let shown = |view: &View| {
            let mut at = told
                .iter()
                .flat_map(|told| &told.at);
            !view.words && at.any(|at| view.which.contains(at))
        };
        let rooms = vec![PLENTY; count];
        let room = (Lit::Is, &rooms[..], self.kit());
        let one =
            |told: &Told| (0..count).all(|n| option(told, n, room).is_some());
        let beside = self
            .applet
            .parts
            .iter()
            .flat_map(|part| views(part, None))
            .any(shown);
        let held = told
            .iter()
            .all(|told| told.now.is_some());
        let drawn = || match &told[..] {
            [] => false,
            [told] if !listed(told) => one(told),
            [told, pages] if told.spaces().is_some() => {
                pages.divided().is_some() && one(told) && one(pages)
            },
            all => all.iter().all(listed),
        };
        (held && !beside && drawn()).then_some(told)
    }

    /// Where each of the `count` options of what `told` says stands in a room
    /// that begins at `x` and is `wide`, and how wide it is: of pages of the
    /// library by how many it has, so that all are as large, if there is room
    /// for all of them in one row, and else alike.
    fn shares(
        &self,
        told: &[Told],
        count: usize,
        (x, wide): (f32, f32),
    ) -> Vec<(f32, f32)> {
        let pages = match told {
            [told] => told.divided(),
            _ => None,
        };
        let counts: Vec<usize> = pages.map_or(vec![1; count], |all| {
            all.iter().map(Vec::len).collect()
        });
        let most = counts
            .iter()
            .copied()
            .fold(1, usize::max);
        let parts: Vec<f32> = counts
            .into_iter()
            .map(|own| own.max(most.div_ceil(TILES)) as f32)
            .collect();
        let gap = APART * self.em;
        let free = wide - count.saturating_sub(1) as f32 * gap;
        let whole: f32 = parts.iter().sum();
        let row = free / whole >= SLIM * self.em;
        parts
            .iter()
            .scan(x, |left, part| {
                let own = match row {
                    true => free * part / whole,
                    false => free / count.max(1) as f32,
                };
                let from = *left;
                *left += own + gap;
                Some((from, own))
            })
            .collect()
    }

    /// `told` as state `n` has it, drawn where each state has of `rooms` its
    /// own, so many pixels wide.
    fn drawing(&self, told: &[Told], n: usize, rooms: &[f32]) -> Object {
        let lit = Lit::is(
            told.iter()
                .all(|told| told.holds(n)),
        );
        let wide = rooms[n];
        let one = |told: &Told, n| option(told, n, (lit, rooms, self.kit()));
        let own = match told {
            [told] => one(told, n),
            [told, other] if told.spaces().is_some() => {
                let tall = (0..rooms.len())
                    .filter_map(|n| Some(one(told, n)?.laid.height))
                    .fold(0.0, f32::max);
                one(told, n)
                    .zip(one(other, n))
                    .map(|(all, own)| all.over(own, (tall, APART * self.em)))
            },
            _ => None,
        };
        own.unwrap_or_else(|| {
            let view = View {
                sight: Sight::State(n as u16),
                ..View::default()
            };
            let middle = Exhibit {
                place: Place::Middle,
                ..self.exhibit(wide)
            };
            let laid = middle.seen(told, &view);
            Object { laid, wide }
        })
    }

    /// What `control`, a button, reads, and the state a tap goes on to, if
    /// one does, and whether that is not the one it began with.
    fn face(&self, control: &Control) -> Face {
        let now = |value: &Value| self.now(value);
        let next = control.next(&now);
        let to = next.unwrap_or(
            control
                .states
                .len()
                .saturating_sub(1),
        );
        let label = control
            .states
            .get(to)
            .map(|state| state.label.clone())
            .unwrap_or_default();
        let goes = next.filter(|next| control.chosen(&now) != Some(*next));
        (label, goes, goes.is_some_and(|to| to > 0))
    }

    /// Sets, beside where `control`, a button, stands in its room, what it
    /// did, if its `face` is to undo that: its foot.
    fn done(
        &mut self,
        control: &Control,
        (label, goes, _): &Face,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let own = self.width(control) + 0.8 * em;
        let did = control
            .states
            .last()
            .filter(|_| label == UNDO && own < wide)
            .map(|state| self.lines(&state.label, wide - own))
            .unwrap_or_default();
        let tall = did.len() as f32 * LINE * em;
        let top = y + ((HIGH * em - tall) / 2.0).max(0.0);
        self.write(&did, (x + own, top, wide - own), goes.is_some());
        top + tall
    }

    /// Draws button `number`, which reads as its `face` says, in `frame`.
    fn button(
        &mut self,
        (label, goes, filled): &Face,
        number: u16,
        frame: Frame,
    ) {
        let (line, tone) = match (goes, filled) {
            (Some(_), true) => (LINE_STRONG, PAPER),
            (Some(_), false) => (LINE_STRONG, TEXT_PRIMARY),
            (None, _) => (LINE_DEFAULT, TEXT_DISABLED),
        };
        match filled {
            true => {
                let look = Look::fill(line, CORNER * self.em);
                self.laid.put(look, frame);
            },
            false => self.boxed(frame, line, STROKE_DEFAULT),
        }
        let kind = Type::new(self.em, if *filled { STRONG } else { REGULAR });
        self.laid.put(
            Look::label(label, kind, tone, Align::Center),
            frame,
        );
        self.spot(frame, number, *goes);
    }

    /// Sets `control`, a switch or a box to tick, with its words beside it.
    fn toggle(
        &mut self,
        control: &Control,
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let now = |value: &Value| self.now(value);
        let (chosen, next) = (control.chosen(&now), control.next(&now));
        let on = chosen == Some(1);
        let line = match next {
            Some(_) => LINE_STRONG,
            None => LINE_DEFAULT,
        };
        let size = match control.look {
            Shown::Check => (BOX * em, BOX * em),
            _ => (SWITCH.0 * em, SWITCH.1 * em),
        };
        let beside = size.0 + 0.8 * em;
        let (left, words) = match control.look {
            Shown::Check => (x, x + beside),
            _ => (x + wide - size.0, x),
        };
        let lines = self.lines(&control.label, wide - beside);
        let tall = (lines.len() as f32 * LINE * em).max(size.1);
        let first = SWITCH.1 * em;
        let frame = (left, y + (first - size.1) / 2.0, size.0, size.1);
        match control.look {
            Shown::Check => self.tick(frame, (on, line)),
            _ => self.flip(frame, (on, line)),
        }
        let above = (first - LINE * em) / 2.0;
        self.write(
            &lines,
            (words, y + above, wide - beside),
            next.is_some(),
        );
        let foot = y + above + tall;
        let whole = (x, y, wide, foot - y);
        self.spot(
            whole,
            number,
            next.filter(|to| Some(*to) != chosen),
        );
        foot
    }

    /// Draws a box in `frame`, ticked if `on`.
    fn tick(&mut self, frame: Frame, (on, line): (bool, u8)) {
        let round = CORNER * self.em;
        match on {
            true => self
                .laid
                .put(Look::fill(line, round), frame),
            false => self.boxed(frame, line, STROKE_DEFAULT),
        }
        if on {
            let icon = Look::Icon {
                color: ICON_INVERSE,
                icon: Icon::Check,
            };
            self.laid
                .put(icon, inner(frame, 0.2 * self.em));
        }
    }

    /// Draws a switch in `frame`, on or not.
    fn flip(&mut self, frame: Frame, (on, line): (bool, u8)) {
        let (x, y, wide, tall) = frame;
        let look = match on {
            true => Look::fill(line, tall / 2.0),
            false => Look::ring(line, STROKE_DEFAULT, tall / 2.0),
        };
        self.laid.put(look, frame);
        let knob = tall - 0.5 * self.em;
        let gap = (tall - knob) / 2.0;
        let (left, color) = match on {
            true => (x + wide - gap - knob, PAPER),
            false => (x + gap, line),
        };
        self.laid
            .put(Look::Disc { color }, (left, y + gap, knob, knob));
    }

    /// Sets `control` as its options: drawn, if they can be; or as chips,
    /// joined into one if they are steps, at the end of the line with its
    /// words if there is room for both, or else under them, alike and as wide
    /// as all; or, of many words, as a list.
    fn choice(
        &mut self,
        control: &Control,
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let now = |value: &Value| self.now(value);
        let (chosen, open) = (control.chosen(&now), control.open(&now));
        if let Some(told) = self.pictured(control) {
            return self.tiles((control, &told), number, (x, y, wide));
        }
        let wides = self.options(control);
        let across = self.across(control);
        let count = wides.len().max(1) as f32;
        let between = self.between(control);
        let each = (wide - (count - 1.0) * between) / count;
        let most = wides
            .iter()
            .copied()
            .fold(0.0, f32::max);
        let name = span(&control.label, self.title(open).0);
        let one =
            !control.label.is_empty() && name + ASIDE * em + across <= wide;
        if !one && most > each {
            return self.radio(control, number, (x, y, wide));
        }
        let mut foot = y;
        let (x, y, wides) = match one {
            true => {
                let room = (0.0, 0.0, wide - across - ASIDE * em + 1.0);
                let words =
                    self.apart(|setter| setter.titled(control, open, room));
                let tall = words.height.max(CHIP * em);
                let down = (tall - words.height) / 2.0;
                foot = y + tall;
                self.laid.add(words, (x, y + down));
                let top = y + (tall - CHIP * em) / 2.0;
                (x + wide - across, top, wides)
            },
            false => {
                let top = self.heading(control, open, (x, y, wide));
                (x, top, vec![each; control.states.len()])
            },
        };
        let gaps = (CHIP * em, between);
        let room = (x, y, wide + 1.0);
        let (frames, end) = beside(wides.into_iter(), gaps, room);
        let joined = control.look == Shown::Steps;
        if joined {
            self.joined(&frames, chosen);
        }
        let states = control.states.iter().enumerate();
        states
            .zip(frames)
            .for_each(|((n, state), frame)| {
                let is = chosen == Some(n);
                let (line, stroke) = match is {
                    true => (LINE_STRONG, STROKE_CHOSEN),
                    false => (LINE_DEFAULT, STROKE_DEFAULT),
                };
                let tone = if open { TEXT_PRIMARY } else { TEXT_DISABLED };
                if is || !joined {
                    self.boxed(frame, line, stroke);
                }
                let kind = Lit::is(is).kind(em);
                let look = Look::label(&state.label, kind, tone, Align::Center);
                self.laid.put(look, frame);
                self.spot(frame, number, (open && !is).then_some(n));
            });
        end.max(foot)
    }

    /// Adds the outline around `frames`, which stand side by side, and a line
    /// between each and the next, but for the `chosen` one, which has its own.
    fn joined(&mut self, frames: &[Frame], chosen: Option<usize>) {
        let (Some(first), Some(last)) = (frames.first(), frames.last()) else {
            return;
        };
        let (x, y, _, tall) = *first;
        let wide = last.0 + last.2 - x;
        self.boxed((x, y, wide, tall), LINE_DEFAULT, STROKE_DEFAULT);
        frames
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(n, _)| chosen != Some(*n) && chosen != Some(n - 1))
            .for_each(|(_, (x, ..))| {
                let line = (*x, y, STROKE_DEFAULT, tall);
                self.laid
                    .put(Look::fill(LINE_DEFAULT, 0.0), line);
            });
    }

    /// Sets `control`, which changes what `told` says, as what each of its
    /// options makes, side by side, and what that is called under it, after a
    /// circle that a tap fills. They show what it is about, so its title
    /// stands over their middle only where another bubble is by.
    fn tiles(
        &mut self,
        (control, told): (&Control, &[Told]),
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let y = match self.things.alone || control.label.is_empty() {
            false => {
                let place = self.place.replace(Place::Middle);
                let foot = self.heading(control, true, (x, y, wide));
                self.place = place;
                foot + OVER * em
            },
            true => y,
        };
        let count = control.states.len();
        let is = |n| {
            told.iter()
                .all(|told| told.holds(n))
        };
        let rooms = self.shares(told, count, (x, wide));
        let own: Vec<f32> = rooms
            .iter()
            .map(|(_, wide)| *wide)
            .collect();
        let things: Vec<Object> = (0..count)
            .map(|n| self.drawing(told, n, &own))
            .collect();
        let drawn = things
            .iter()
            .map(|object| object.laid.height)
            .fold(0.0, f32::max);
        let foot = y + drawn + UNDER * em;
        rooms
            .iter()
            .zip(things)
            .for_each(|((left, each), object)| {
                let to = (
                    left + (each - object.wide) / 2.0,
                    y + (drawn - object.laid.height) / 2.0,
                );
                self.laid.add(object.laid, to);
            });
        let beside = (DOT + 0.5) * em;
        let named: Vec<(Lit, Vec<String>)> = control
            .states
            .iter()
            .enumerate()
            .map(|(n, state)| {
                let lit = Lit::is(is(n));
                let room = (own[n] - beside) as i32;
                (lit, wrap(&state.label, lit.kind(em), room, LINES))
            })
            .collect();
        let most = named
            .iter()
            .map(|(_, lines)| lines.len())
            .fold(1, usize::max);
        let tall = most as f32 * LINE * em;
        named
            .iter()
            .enumerate()
            .for_each(|(n, (lit, lines))| {
                let is = *lit == Lit::Is;
                let (left, each) = rooms[n];
                let own = lines
                    .iter()
                    .map(|line| span(line, lit.kind(em)) + 2.0)
                    .fold(0.0, f32::max);
                let from = left + (each - beside - own) / 2.0;
                let top = foot + (LINE - DOT) * em / 2.0;
                self.dot((from, top), (is, true));
                let hand = lit.hand(em, Align::Start);
                (0..)
                    .zip(lines)
                    .for_each(|(n, line)| {
                        let y = foot + n as f32 * LINE * em;
                        let frame = (from + beside, y, own, LINE * em);
                        self.laid.line(line, hand, frame);
                    });
                let whole = (left, y, each, foot + tall - y);
                self.spot(whole, number, (!is).then_some(n));
            });
        foot + tall
    }

    /// Draws the circle before what can be picked, its corner at `x` and `y`,
    /// filled if it `is` so, and grey unless there is a way to pick.
    fn dot(&mut self, (x, y): (f32, f32), (is, open): (bool, bool)) {
        let em = self.em;
        let round = (x, y, DOT * em, DOT * em);
        let lit = Lit::is(is && open);
        self.laid
            .put(lit.edge(DOT * em / 2.0), round);
        if is {
            let look = Look::Disc { color: lit.line() };
            self.laid
                .put(look, inner(round, 0.24 * em));
        }
    }

    /// Sets `control` as its options one below the other, each with a circle
    /// before it, under its words.
    fn radio(
        &mut self,
        control: &Control,
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let now = |value: &Value| self.now(value);
        let (chosen, open) = (control.chosen(&now), control.open(&now));
        let y = self.heading(control, open, (x, y, wide));
        let (left, gap) = ((DOT + 0.8) * em, 0.9 * em);
        let states = control.states.iter().enumerate();
        let foot = states.fold(y, |top, (n, state)| {
            let is = chosen == Some(n);
            let lit = Lit::is(is);
            let tone = if open { TEXT_PRIMARY } else { TEXT_DISABLED };
            let hand = (lit.kind(em), tone, Align::Start);
            let words = (x + left, top, wide - left);
            let end = self
                .laid
                .say(&state.label, (hand, LINES), words);
            let first = (LINE - DOT) * em / 2.0;
            self.dot((x, top + first), (is, open));
            let whole = (x, top - gap / 2.0, wide, end - top + gap);
            self.spot(whole, number, (open && !is).then_some(n));
            end + gap
        });
        foot - gap
    }

    /// Sets the words of `control` over what is chosen from: where that
    /// begins.
    fn heading(
        &mut self,
        control: &Control,
        open: bool,
        (x, y, wide): Room,
    ) -> f32 {
        if control.label.is_empty() {
            return y;
        }
        let foot = self.titled(control, open, (x, y, wide));
        foot + CLEAR * self.em
    }

    /// Sets what `control` is called, and right under it, small and grey,
    /// what says more of that: how things are, as a rule. Both are one thing
    /// to look at: their foot.
    fn titled(
        &mut self,
        control: &Control,
        open: bool,
        (x, y, wide): Room,
    ) -> f32 {
        let title = (self.title(open), LINES);
        let foot = self
            .laid
            .say(&control.label, title, (x, y, wide));
        let Some(under) = self.under.take() else {
            return foot;
        };
        let before = (self.lit, self.gap);
        (self.lit, self.gap) = (Lit::Not, Some(0.0));
        let more =
            self.apart(|setter| setter.stack(&[under], (0.0, 0.0, wide)));
        (self.lit, self.gap) = before;
        let end = foot + more.height;
        self.laid.add(more, (x, foot));
        end
    }

    /// `words`, what a control is called, broken into lines `wide` pixels
    /// wide.
    fn lines(&self, words: &str, wide: f32) -> Vec<String> {
        let kind = Type::new(self.em, STRONG);
        wrap(words, kind, wide as i32, LINES)
    }

    /// Writes `lines`, what a control is called, greyed unless it is `open`.
    fn write(&mut self, lines: &[String], (x, y, wide): Room, open: bool) {
        let kind = Type::new(self.em, STRONG);
        let tone = if open { TEXT_PRIMARY } else { TEXT_DISABLED };
        let tall = LINE * self.em;
        (0..)
            .zip(lines)
            .for_each(|(n, line)| {
                let frame = (x, y + n as f32 * tall, wide, tall);
                self.laid
                    .line(line, (kind, tone, Align::Start), frame);
            });
    }

    /// How what a control is called stands over what it changes or offers.
    fn title(&self, open: bool) -> (Type, u8, Align) {
        let tone = if open { TEXT_PRIMARY } else { TEXT_DISABLED };
        let kind = Type::new(HEAD * self.em, STRONG);
        (
            kind,
            tone,
            side(self.place.unwrap_or(Place::Start)),
        )
    }

    /// Adds a box in `frame`, its outline in grey `color`, `stroke` thick.
    fn boxed(&mut self, frame: Frame, color: u8, stroke: f32) {
        let round = CORNER * self.em;
        self.laid
            .put(Look::ring(color, stroke, round), frame);
    }

    /// Has a tap in `frame` choose state `to` of control `number`, if there
    /// is one to choose.
    fn spot(&mut self, frame: Frame, number: u16, to: Option<usize>) {
        self.laid
            .spots
            .extend(to.map(|to| (frame, (number, to as u16))));
    }
}

/// What says more of the control that `parts` begin with, right under what
/// that is called, how things are as a rule: words, with no space before them.
pub fn subtitle(parts: &[Part]) -> Option<&Part> {
    match parts {
        [Part::Control(control), Part::Space(0), under, ..]
            if !control.label.is_empty()
                && !matches!(control.look, Shown::Switch | Shown::Check)
                && wordy(under) =>
        {
            Some(under)
        },
        _ => None,
    }
}

/// Whether `told` is a tag that a tap gives, which may go along with something
/// else, and to hundreds of documents.
fn along(told: &Told) -> bool {
    matches!(
        told.states.first(),
        Some(Value::Entry(_, Fact::Tag(_, false)))
    )
}

/// Whether `part` is only words of the interface, or a sentence of how things
/// are.
fn wordy(part: &Part) -> bool {
    match part {
        Part::Each(states) => states.iter().flatten().all(wordy),
        Part::Group(group) => !group.across && group.parts.iter().all(wordy),
        Part::Shows(view) => view.words,
        part => matches!(part, Part::Label(_)),
    }
}

/// Whether `control` shows all that `told` says already: its options are
/// called what each makes of it.
fn echoed(control: &Control, told: &Told) -> bool {
    let labels = control
        .states
        .iter()
        .map(|state| Some(&*state.label));
    matches!(control.look, Shown::Choice | Shown::Steps)
        && told.docs.is_empty()
        && told
            .says
            .iter()
            .map(Option::as_deref)
            .eq(labels)
}

/// Whether `block` is no words, but stands in the middle by itself.
fn figure(block: &Block) -> bool {
    matches!(block, Block::Image(_) | Block::Math(_))
}

/// `measure`, in hundredths of an em, in ems.
fn ems(measure: u16) -> f32 {
    f32::from(measure) / f32::from(EM)
}

/// `words` as they are called, by how they begin.
fn called(words: &str) -> String {
    format!("\u{201c}{}\u{201d}", cut(words.trim(), NAMED))
}

/// The views `part` is or holds, in state `state` of the control, or in any.
fn views(part: &Part, state: Option<usize>) -> Vec<&View> {
    match (part, state) {
        (Part::Shows(view), _) => vec![view],
        (Part::Each(states), Some(state)) => states
            .get(state)
            .into_iter()
            .flatten()
            .flat_map(|part| views(part, Some(state)))
            .collect(),
        _ => part
            .parts()
            .into_iter()
            .flat_map(|part| views(part, state))
            .collect(),
    }
}

/// Whether a sentence on `told` in state `to` leaves out what `facet` is: it
/// says when a job runs, or by which model it asks, and not what.
fn unsaid(told: &Told, to: usize, facet: Option<Facet>) -> bool {
    if told.spaces().is_some() {
        return !told.slight();
    }
    let asked: Vec<&str> = told
        .states
        .iter()
        .filter_map(|state| match state {
            Value::Config(Piece::Routine(_, Some(job))) => Some(&*job.words),
            _ => None,
        })
        .collect();
    let new = asked.len() < told.states.len() && !asked.is_empty();
    let differ = asked
        .windows(2)
        .any(|pair| pair[0] != pair[1]);
    let job = matches!(
        told.states[to],
        Value::Config(Piece::Routine(_, Some(_)))
    );
    facet == Some(Facet::Words) && job && (new || differ)
}

/// What of `told` a tap changes that a view has to be of: of a job, when it
/// runs, if it does, and what it asks, each if it differs, and all of it if it
/// is called something else; of all else nothing by itself.
fn facets(told: &Told) -> Vec<Option<Facet>> {
    let [
        Value::Config(Piece::Routine(_, was)),
        Value::Config(Piece::Routine(_, is)),
    ] = &told.states[..]
    else {
        return vec![None];
    };
    let (Some(was), Some(is)) = (was, is) else {
        return vec![Some(Facet::Time), Some(Facet::Words)];
    };
    let time = |job: &Routine| {
        let Routine {
            hours, days, zone, ..
        } = job.clone();
        (hours, days, zone, job.on)
    };
    let asks = |job: &Routine| (job.words.clone(), job.params);
    let sides = [
        (time(was) != time(is), Facet::Time),
        (asks(was) != asks(is), Facet::Words),
    ];
    let mut changed: Vec<Option<Facet>> = sides
        .into_iter()
        .filter(|(changed, _)| *changed)
        .map(|(_, facet)| Some(facet))
        .collect();
    if changed.is_empty() || was.title != is.title {
        changed.push(None);
    }
    changed
}

/// Those of `told` that `view` is of: of what is said alike of several
/// documents, only the places it names.
fn narrowed(told: Vec<Told>, view: &View) -> Vec<Told> {
    told.into_iter()
        .filter_map(|told| {
            let has = |at: &u16| view.which.contains(at);
            if told.docs.is_empty() {
                return told
                    .at
                    .iter()
                    .any(has)
                    .then_some(told);
            }
            let (docs, at): (Vec<DocID>, Vec<u16>) = told
                .docs
                .iter()
                .zip(&told.at)
                .filter(|(_, at)| has(at))
                .unzip();
            (!docs.is_empty()).then_some(Told { docs, at, ..told })
        })
        .collect()
}

/// The jobs `control` makes or changes, each with what it was.
fn jobs(control: &Control) -> Vec<(Option<&Routine>, &Routine)> {
    let [was, is] = &control.states[..] else {
        return Vec::new();
    };
    was.says
        .iter()
        .zip(&is.says)
        .filter_map(|pair| match pair {
            (
                Value::Config(Piece::Routine(_, was)),
                Value::Config(Piece::Routine(_, Some(is))),
            ) => Some((was.as_ref(), is)),
            _ => None,
        })
        .collect()
}

/// The words `block` quotes, if that is all it holds.
fn quoted(block: &Block) -> Option<&str> {
    let Block::Quote(within) = block else {
        return None;
    };
    let [Block::Para(runs)] = &within[..] else {
        return None;
    };
    let [Inline::Text(words)] = &runs[..] else {
        return None;
    };
    Some(words)
}

#[cfg(test)]
mod test {
    use super::*;

    use std::cell::Cell;
    use std::iter;
    use std::time::Duration;
    use std::time::Instant;

    use stepanova_core::applet::State;
    use stepanova_core::config::PARTS;
    use stepanova_core::geom::Sp;
    use stepanova_core::hash::DeviceID;
    use stepanova_core::hash::Hash;
    use stepanova_core::panels::LEFT;
    use stepanova_core::panels::LONGEST;
    use stepanova_core::panels::RIGHT;
    use stepanova_core::panels::TOP;
    use stepanova_core::panels::standard;
    use stepanova_core::profile::Docked;
    use stepanova_core::profile::Preset;
    use stepanova_core::richtext::Figure;
    use stepanova_core::routine::DAILY;
    use stepanova_core::routine::Days;
    use stepanova_core::routine::Hours;
    use stepanova_core::routine::LAST;
    use stepanova_core::routine::WORK;
    use stepanova_core::shelves::PAGES;
    use stepanova_core::shelves::Page;
    use stepanova_core::shelves::SCREEN;
    use stepanova_core::shelves::Section;
    use stepanova_core::shelves::Shelves;
    use stepanova_core::shelves::Split;
    use stepanova_core::spaces::Spaces;

    use crate::bubble::laid::Item;
    use crate::flow::Mark;

    const WIDE: f32 = 800.0;
    const EM: f32 = 30.0;

    fn doc(n: u8) -> DocID {
        DocID::new([n; 16])
    }

    fn tag(n: u8, has: bool) -> Value {
        Value::Entry(doc(n), Fact::Tag("Rivers".into(), has))
    }

    fn sized(size: Size) -> Value {
        Value::Config(Piece::Answers(size))
    }

    /// A control called "Control", its states called by their numbers.
    fn control(look: Shown, states: Vec<Vec<Value>>) -> Control {
        Control {
            label: "Control".into(),
            states: (0..)
                .zip(states)
                .map(|(n, says): (u32, _)| State {
                    label: n.to_string(),
                    says,
                })
                .collect(),
            look,
        }
    }

    fn words(text: &str) -> Part {
        Part::Text(vec![Block::Para(vec![Inline::Text(text.into())])])
    }

    fn holding(parts: Vec<Part>) -> Applet {
        Applet {
            own: vec![0, 0],
            parts,
        }
    }

    /// The things of two documents, On Rivers tagged so, and of the size of
    /// answers.
    fn things() -> Things {
        let titles = [(1, "On Rivers"), (2, "On Lakes")];
        Things {
            values: vec![tag(1, true), tag(2, false), sized(Size::Medium)],
            titles: titles
                .map(|(n, title)| (doc(n), title.to_owned()))
                .into(),
            ..Things::default()
        }
    }

    fn laid(parts: Vec<Part>, things: &Things) -> Laid {
        lay(&holding(parts), things, (WIDE, EM))
    }

    /// The words of the labels in `laid`, joined, with the grey of each.
    fn read(laid: &Laid) -> Vec<(String, u8)> {
        laid.items
            .iter()
            .filter_map(|item| match item {
                Item::Look(Look::Label { text, color, .. }, _) => {
                    Some((text.to_string(), *color))
                },
                _ => None,
            })
            .collect()
    }

    fn joined(laid: &Laid) -> String {
        let words: Vec<String> = read(laid)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        words.join(" ")
    }

    /// The words set in `laid` as text.
    fn said(laid: &Laid) -> String {
        let words: Vec<&str> = laid
            .texts()
            .map(|(_, said, _)| said)
            .collect();
        words.join(" ")
    }

    fn choices(laid: &Laid) -> Vec<Choice> {
        laid.spots
            .iter()
            .map(|(_, choice)| *choice)
            .collect()
    }

    #[test]
    fn what_many_bubbles_hold_is_asked_for_once() {
        let filed = [(doc(1), 1), (doc(2), 1)];
        let spaces = Value::Config(Piece::Spaces(Spaces {
            filed: filed.into(),
            ..Spaces::default()
        }));
        let counts = [Cell::new(0), Cell::new(0)];
        let count = |n: usize| counts[n].set(counts[n].get() + 1);
        let now = |value: &Value| {
            count(0);
            Some(value.clone())
        };
        let title = |_| {
            count(1);
            Some("A title".to_owned())
        };
        let all = Things::known(&[&spaces; 4], (&now, &title));
        let counted = counts.each_ref().map(Cell::get);
        assert_eq!(counted, [1 + MANNERS.len(), filed.len()]);
        let one = holding(vec![Part::While(vec![spaces], Vec::new())]);
        assert_eq!(all.of(&one), all, "all there is to know");
    }

    #[test]
    fn a_control_of_what_was_changed_since_is_greyed_and_let_be() {
        let states = [Clock::Full, Clock::Half]
            .map(|clock| vec![Value::Config(Piece::Clock(clock))]);
        let sizes = [Size::Small, Size::Large].map(|is| vec![sized(is)]);
        let gone = [
            control(Shown::Button, states.to_vec()),
            control(Shown::Switch, sizes.to_vec()),
            control(Shown::Choice, sizes.to_vec()),
            control(Shown::Steps, sizes.to_vec()),
            control(Shown::Check, sizes.to_vec()),
        ];
        gone.into_iter()
            .for_each(|control| {
                let look = control.look;
                let shown = laid(vec![Part::Control(control)], &things());
                assert!(shown.spots.is_empty(), "{look:?}: nothing to tap");
                let grey = read(&shown)
                    .iter()
                    .any(|(_, color)| *color == TEXT_DISABLED);
                assert!(grey, "{look:?}");
            });
    }

    #[test]
    fn a_choice_offers_every_state_but_the_one_that_is_so() {
        let sizes = [Size::Small, Size::Medium, Size::Large];
        let states = sizes.map(|is| vec![sized(is)]);
        [Shown::Choice, Shown::Steps]
            .into_iter()
            .for_each(|look| {
                let control = control(look, states.to_vec());
                let shown = laid(vec![Part::Control(control)], &things());
                assert_eq!(choices(&shown), [(0, 0), (0, 2)], "{look:?}");
                let apart = shown.spots[0].0.0 < shown.spots[1].0.0;
                assert!(apart, "{look:?}: in their order");
            });
    }

    #[test]
    fn parts_not_shown_take_no_room_and_keep_the_numbers_of_the_rest() {
        let own = |at, is| vec![Value::Own(at, is)];
        let first = || {
            let states = vec![own(0, 0), own(0, 1)];
            Part::Control(control(Shown::Switch, states))
        };
        let second = || {
            let states = vec![own(1, 0), own(1, 1)];
            Part::Control(control(Shown::Switch, states))
        };
        let hidden = Part::While(own(0, 1), vec![words("Hint."), first()]);
        let parts = vec![first(), hidden, second()];
        let shut = laid(parts.clone(), &Things::default());
        assert_eq!(
            choices(&shut),
            [(0, 1), (2, 1)],
            "as they are written"
        );
        let plain = laid(vec![first(), second()], &Things::default());
        assert_eq!(shut.height, plain.height, "no gap in its place");
        let open = Applet {
            own: vec![1, 0],
            parts,
        };
        let open = lay(&open, &Things::default(), (WIDE, EM));
        assert_eq!(choices(&open), [(0, 0), (1, 0), (2, 1)]);
        let said: Vec<&str> = open
            .texts()
            .map(|(_, text, _)| text)
            .collect();
        assert_eq!(said, ["Hint.\n"]);
        assert!(open.height > shut.height);
    }

    #[test]
    fn small_buttons_wrap_and_other_parts_share_the_width() {
        let button = |n: usize| {
            let states = vec![vec![Value::Own(0, 0)], vec![Value::Own(0, 1)]];
            let mut button = control(Shown::Button, states);
            button.states[1].label = format!("Go on with case {n}");
            Part::Control(button)
        };
        let row = Part::Row((0..5).map(button).collect());
        let shown = laid(vec![row], &Things::default());
        let frames: Vec<Frame> = shown
            .spots
            .iter()
            .map(|(frame, _)| *frame)
            .collect();
        assert_eq!(frames.len(), 5);
        assert!(frames[4].1 > frames[0].1, "on more than one line");
        frames
            .iter()
            .for_each(|(x, _, wide, _)| {
                assert!(*x >= 0.0 && x + wide <= WIDE, "within");
            });
        let columns = Part::Row(vec![words("One."), words("Two.")]);
        let shown = laid(vec![columns], &Things::default());
        let places: Vec<(f32, f32)> = shown
            .texts()
            .map(|(.., at)| at)
            .collect();
        assert_eq!(places[0], (0.0, 0.0));
        assert_eq!(places[1].1, 0.0, "beside the first");
        assert!(places[1].0 > WIDE / 2.0, "{places:?}");
    }

    fn routine(words: &str) -> Routine {
        Routine {
            hours: Hours::At(vec![420]),
            on: Some(DeviceID::new([4; 16])),
            zone: "Europe/Oslo".into(),
            days: Days::Week(DAILY),
            params: Params::default(),
            title: "Rivers".into(),
            words: words.into(),
            session: doc(1),
            id: 1,
        }
    }

    fn asks(routine: Routine) -> Value {
        Value::Config(Piece::Routine(1, Some(routine)))
    }

    fn job(words: &str) -> Value {
        asks(routine(words))
    }

    /// Where the label that begins with `words` is, and its grey.
    fn place(laid: &Laid, words: &str) -> (Frame, u8) {
        laid.items
            .iter()
            .find_map(|item| match item {
                Item::Look(Look::Label { text, color, .. }, frame) => text
                    .starts_with(words)
                    .then_some((*frame, *color)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {words}"))
    }

    /// The outlines in `laid` that are `least` ems wide or more, each with
    /// whether it stands out.
    fn boxes(laid: &Laid, least: f32) -> Vec<(Frame, bool)> {
        laid.items
            .iter()
            .filter_map(|item| match item {
                Item::Look(Look::Ring { color, .. }, frame) => {
                    Some((*frame, *color == LINE_STRONG))
                },
                Item::Look(Look::Dashes { .. }, frame) => Some((*frame, false)),
                _ => None,
            })
            .filter(|(frame, _)| frame.2 >= least * EM)
            .collect()
    }

    /// A button "Do" that takes the first of `states` to the second.
    fn button([was, is]: [Vec<Value>; 2]) -> Part {
        let mut button = control(Shown::Button, vec![was, is]);
        button.states[0].label = UNDO.into();
        button.states[1].label = "Do".into();
        Part::Control(button)
    }

    fn large() -> Part {
        button([Size::Medium, Size::Large].map(|is| vec![sized(is)]))
    }

    fn view(which: &[u16], sight: Sight, words: bool) -> Part {
        Part::Shows(View {
            lines: 3,
            which: which.into(),
            facet: None,
            words,
            sight,
        })
    }

    fn label(words: &str) -> Part {
        Part::Label(Label {
            words: words.into(),
            strong: false,
            quiet: true,
            size: 90,
        })
    }

    /// Where the part of `laid` whose name begins with `name` is.
    fn stands(laid: &Laid, name: &str) -> Frame {
        laid.pieces
            .iter()
            .find(|(_, own)| {
                own.trim_start_matches('\u{201c}')
                    .starts_with(name)
            })
            .map(|(frame, _)| *frame)
            .unwrap_or_else(|| panic!("no {name}: {:?}", laid.pieces))
    }

    fn row(parts: Vec<Part>) -> Group {
        Group {
            across: true,
            parts,
            ..Group::default()
        }
    }

    /// Parts of state `n`, in a box.
    fn side(n: u16, parts: Vec<Part>) -> Part {
        Part::Group(Group {
            boxed: true,
            of: Some(n),
            parts,
            ..Group::default()
        })
    }

    /// `parts` laid out, `values` being so.
    fn being(parts: Vec<Part>, values: Vec<Value>) -> Laid {
        let titles = things().titles;
        laid(
            parts,
            &Things {
                titles,
                values,
                ..Things::default()
            },
        )
    }

    #[test]
    fn a_button_is_filled_while_it_offers_and_outlined_once_it_takes_back() {
        let shown = |now: Size| being(vec![large()], vec![sized(now)]);
        let filled = |shown: &Laid| {
            shown
                .items
                .iter()
                .any(|item| matches!(item, Item::Look(Look::Fill { .. }, _)))
        };
        let (before, after) = (shown(Size::Medium), shown(Size::Large));
        assert!(filled(&before) && !filled(&after));
        assert_eq!(place(&before, "Do").1, PAPER);
        assert_eq!(place(&after, UNDO).1, TEXT_PRIMARY);
        assert_eq!(choices(&before), [(0, 1)]);
        assert_eq!(choices(&after), [(0, 0)]);
        assert_eq!(
            before.spots[0].0, after.spots[0].0,
            "in one place"
        );
        let since = shown(Size::Small);
        assert!(!filled(&since) && since.spots.is_empty());
        let (name, _) = place(&before, "Control");
        let (x, y, wide, tall) = before.spots[0].0;
        assert_eq!(name.0, 0.0);
        assert!((x + wide - WIDE).abs() < 0.1, "at the other end");
        let middle = name.1 + name.3 / 2.0;
        assert!(
            (middle - y - tall / 2.0).abs() < 0.1,
            "in one line"
        );
    }

    /// `under` right under what the control that `parts` begin with is called.
    fn titled(mut parts: Vec<Part>, under: Part) -> Vec<Part> {
        parts.splice(1..1, [Part::Space(0), under]);
        parts
    }

    #[test]
    fn a_title_and_what_is_under_it_are_one_beside_the_control() {
        let sides = ["Was", "Is"].map(|words| vec![label(words)]);
        let under = Part::Each(sides.into());
        let choice = Part::Control(control(
            Shown::Choice,
            [Size::Small, Size::Medium]
                .map(|size| vec![sized(size)])
                .into(),
        ));
        let told = Part::Shows(View {
            which: vec![0],
            words: true,
            ..View::default()
        });
        let small = Size::Small;
        let medium = Size::Medium;
        [
            (large(), Size::Medium, Size::Large),
            (choice.clone(), small, medium),
        ]
        .into_iter()
        .for_each(|(first, one, two)| {
            let drawn = view(&[0], Sight::Now, false);
            let shown = |now| {
                let parts = vec![first.clone(), drawn.clone()];
                being(titled(parts, under.clone()), vec![sized(now)])
            };
            let (before, after) = (shown(one), shown(two));
            assert!(joined(&before).contains("Control Was"));
            assert!(joined(&after).contains("Control Is"));
            let (title, _) = place(&before, "Control");
            let (line, tone) = place(&before, "Was");
            assert_eq!(tone, TEXT_SECONDARY);
            assert_eq!(line.0, title.0, "at one edge");
            assert!(line.1 - title.1 - title.3 < 1.0, "close under it");
            let middle = (title.1 + line.1 + line.3) / 2.0;
            let spot = before.spots[0].0;
            let across = (spot.1 + spot.3 / 2.0 - middle).abs();
            assert!(across < 1.0, "both at one middle: {across}");
            let gone = shown(Size::Large);
            let told = joined(&gone);
            if two != Size::Large {
                assert!(!told.contains("Was") && !told.contains("Is"));
            }
        });
        let own = titled(vec![large()], told);
        let since = joined(&being(own, vec![sized(small)]));
        assert!(
            since.contains("Control Changed since: answers are set in small"),
            "{since}"
        );
    }

    #[test]
    fn all_the_ways_of_a_setting_have_room_side_by_side() {
        let ways: Vec<State> = Of::Locked
            .choices()
            .into_iter()
            .map(|way| State {
                label: way.told(),
                says: vec![Value::Config(way)],
            })
            .collect();
        let now = ways[4].says.clone();
        let choice = Control {
            label: "Rotation".into(),
            look: Shown::Choice,
            states: ways,
        };
        let sentence = View {
            words: true,
            which: vec![0],
            ..View::default()
        };
        let parts = [Part::Control(choice), Part::Space(0)]
            .into_iter()
            .chain([Part::Shows(sentence)]);
        let shown = being(parts.collect(), now);
        assert_eq!(shown.spots.len(), 4, "all but the one that is so");
        let drawn = shown
            .spots
            .iter()
            .all(|spot| spot.0.3 > 4.0 * EM);
        assert!(
            drawn,
            "a sentence under the title takes no picture's place"
        );
        let words: Vec<(f32, f32)> = shown
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Look(Look::Label { text, kind, .. }, (x, y, wide, _)) => {
                    assert!(span(text, *kind) <= *wide, "{text} is cut");
                    (*y > 3.0 * EM).then_some((*x, x + wide))
                },
                _ => None,
            })
            .collect();
        let apart = (WIDE - 4.0 * APART * EM) / 5.0 + APART * EM;
        words
            .iter()
            .for_each(|(from, to)| {
                let cell = (from / apart).floor();
                assert!(*to <= (cell + 1.0) * apart, "in its own room");
            });
    }

    #[test]
    fn what_an_older_button_did_stands_clear_of_it() {
        let did = "Make nine templates";
        let states = [(UNDO, Size::Medium), (did, Size::Large)];
        let old = Part::Control(Control {
            states: states
                .map(|(label, size)| State {
                    says: vec![sized(size)],
                    label: label.into(),
                })
                .into(),
            label: String::new(),
            look: Shown::Button,
        });
        let shown = being(vec![old], vec![sized(Size::Large)]);
        let (words, _) = place(&shown, did);
        let (x, _, wide, _) = shown.spots[0].0;
        assert!(words.0 > x + wide, "{words:?}");
    }

    #[test]
    fn nothing_that_only_shows_looks_like_something_to_tap() {
        let tall = 3.0 * EM;
        let alike = |shown: &Laid| {
            let words: Vec<Frame> = shown
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Look(Look::Label { .. }, frame) => Some(*frame),
                    _ => None,
                })
                .collect();
            let round = shown
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Look(
                        Look::Fill { radius, .. }
                        | Look::Ring { radius, .. }
                        | Look::Dashes { radius, .. },
                        frame,
                    ) if *radius > 0.0 && frame.3 < tall => Some(*frame),
                    Item::Look(Look::Disc { .. }, frame) => Some(*frame),
                    _ => None,
                });
            round
                .filter(|(x, y, wide, high)| {
                    let within = |(left, top, own, line): &Frame| {
                        let (over, down) = (left + own / 2.0, top + line / 2.0);
                        (*x..x + wide).contains(&over)
                            && (*y..y + high).contains(&down)
                    };
                    words.iter().any(within)
                })
                .count()
        };
        let sights = [
            Sight::Now,
            Sight::Both,
            Sight::State(0),
            Sight::State(1),
        ];
        let seen = |[one, two]: [&Value; 2], facet: Option<Facet>| {
            let states = [one, two].map(|value| vec![value.clone()]);
            let parts: Vec<Part> = sights
                .iter()
                .map(|sight| {
                    let own = Part::Shows(View {
                        sight: *sight,
                        which: vec![0],
                        facet,
                        ..View::default()
                    });
                    side(1, vec![own, label("From then")])
                })
                .collect();
            let all = [vec![button(states)], parts].concat();
            [one, two]
                .into_iter()
                .for_each(|is| {
                    let shown = being(all.clone(), vec![is.clone()]);
                    assert_eq!(
                        alike(&shown),
                        1,
                        "only the button: {is:?} {facet:?}"
                    );
                });
        };
        PARTS
            .iter()
            .map(|part| part.choices())
            .filter(|ways| !ways.is_empty())
            .for_each(|ways| {
                let ways: Vec<Value> = ways
                    .into_iter()
                    .map(Value::Config)
                    .collect();
                seen([&ways[0], &ways[1]], None);
            });
        let none = Value::Config(Piece::Routine(1, None));
        let days = [
            Days::Week(WORK),
            Days::Month(LAST | 0b11),
            Days::Every(3, 20_521),
        ];
        days.into_iter().for_each(|days| {
            let job = asks(Routine {
                days,
                ..routine("News?")
            });
            [
                Facet::Days,
                Facet::Hours,
                Facet::Time,
                Facet::Words,
            ]
            .into_iter()
            .for_each(|facet| seen([&none, &job], Some(facet)));
        });
    }

    #[test]
    fn an_older_bubble_tells_its_change_in_a_sentence() {
        let shown = |now: Size| being(vec![large()], vec![sized(now)]);
        let [before, after, since] = [Size::Medium, Size::Large, Size::Small]
            .map(|now| {
                let shown = shown(now);
                assert!(boxes(&shown, 10.0).is_empty(), "nothing drawn");
                joined(&shown)
            });
        assert!(before.contains("Answers are set in medium text."));
        assert!(after.contains("Answers are set in large text."));
        assert!(
            since.contains("Changed since: answers are set in small text."),
            "{since}"
        );
    }

    #[test]
    fn a_new_thing_is_dashed_until_it_is_there() {
        let shown = |states: &[Vec<Value>; 2], n: usize| {
            let both = view(&[0], Sight::Both, false);
            let days = Part::Shows(View {
                facet: Some(Facet::Days),
                sight: Sight::Both,
                which: vec![0],
                ..View::default()
            });
            being(
                vec![button(states.clone()), both, days],
                states[n].clone(),
            )
        };
        let dashed = |shown: &Laid| {
            shown
                .items
                .iter()
                .filter(|item| {
                    matches!(item, Item::Look(Look::Dashes { .. }, _))
                })
                .count()
        };
        let none = Value::Config(Piece::Routine(1, None));
        let states = [&none, &job("News?")].map(|value| vec![value.clone()]);
        let [before, after] = [0, 1].map(|n| shown(&states, n));
        assert_eq!(
            (dashed(&before), dashed(&after)),
            (0, 0),
            "marks and words, pale before"
        );
        assert_eq!(before.height, after.height, "nothing moves");
        [&before, &after]
            .into_iter()
            .for_each(|shown| {
                let told = joined(shown);
                assert!(told.contains("07:00 Oslo time"), "{told}");
                assert_eq!(shown.texts().count(), 1, "what it asks");
            });
    }

    #[test]
    fn what_a_tap_brings_is_never_a_blank_before_it() {
        let page = |title: &str| Page::Upright(section(title, true));
        let pages = |all: Vec<Page>| Value::Config(Piece::Pages(all));
        let preset = Preset {
            panels: standard(Root::Pdf),
            name: "Reading".into(),
            id: 3,
        };
        let made = [
            [
                Value::Config(Piece::Routine(1, None)),
                job("News?"),
            ],
            [
                Value::Config(Piece::Preset(3, None)),
                Value::Config(Piece::Preset(3, Some(preset))),
            ],
            [
                pages(vec![page("All")]),
                pages(vec![page("All"), page("Rivers")]),
            ],
        ];
        let shown = |[none, there]: [&Value; 2], is: &Value| {
            let states = [none, there].map(|value| vec![value.clone()]);
            let now = view(&[0], Sight::Now, false);
            being(vec![button(states), now], vec![is.clone()])
        };
        let what = |laid: &Laid| {
            let texts: Vec<String> = laid
                .texts()
                .map(|(_, said, _)| said.to_owned())
                .collect();
            let icons = laid
                .items
                .iter()
                .filter(|item| matches!(item, Item::Look(Look::Icon { .. }, _)))
                .count();
            let named = read(laid)
                .into_iter()
                .map(|(text, _)| text)
                .filter(|text| ![UNDO, "Do"].contains(&&**text))
                .collect::<Vec<String>>();
            (texts, icons, named)
        };
        let dark = |laid: &Laid| {
            read(laid)
                .into_iter()
                .filter(|(_, color)| *color == TEXT_PRIMARY)
                .count()
        };
        made.iter()
            .for_each(|[none, there]| {
                let [gone, whole] =
                    [none, there].map(|is| shown([none, there], is));
                assert_eq!(what(&gone), what(&whole), "{there:?}");
                assert_eq!(gone.height, whole.height, "{there:?}");
                assert!(dark(&gone) <= dark(&whole), "{there:?}");
                let left = shown([there, none], none);
                assert_eq!(what(&left), what(&whole), "what went");
            });
    }

    #[test]
    fn where_things_stand_is_for_the_bubble_to_say() {
        let of = |n: u16| view(&[0], Sight::State(n), false);
        let parts = vec![
            large(),
            Part::Space(300),
            Part::Line,
            Part::Group(Group {
                parts: vec![of(0), Part::Space(50), label("Now"), of(1)],
                size: 200,
                gap: 150,
                pad: 75,
                ..Group::default()
            }),
        ];
        let shown = laid(parts, &things());
        let head = stands(&shown, "the button");
        let line = stands(&shown, "the line");
        assert_eq!(
            line.1,
            head.1 + head.3 + 3.0 * EM,
            "as free as it says"
        );
        assert_eq!((line.0, line.2), (0.0, WIDE));
        let all: Vec<Frame> = shown
            .pieces
            .iter()
            .map(|(frame, _)| *frame)
            .collect();
        let [_, _, one, name, two] = all[..] else {
            panic!("five parts: {all:?}");
        };
        let near = |one: f32, two: f32| (one - two).abs() < 0.1;
        let gap = |one: Frame, two: Frame| two.1 - one.1 - one.3;
        assert!(
            near(gap(line, one), (GAP + 1.5) * EM),
            "and its margin"
        );
        assert!(near(one.0, 1.5 * EM) && near(two.0, 1.5 * EM));
        assert!(near(gap(one, name), EM), "in place of the gap");
        assert!(near(gap(name, two), 3.0 * EM), "twice as large");
        assert_eq!(place(&shown, "Now").1, TEXT_SECONDARY);
        assert!(near(shown.height, two.1 + two.3 + 1.5 * EM));
    }

    #[test]
    fn a_row_has_each_part_as_wide_as_it_says_whatever_the_state() {
        let cells = |widths: Vec<u16>, along: Option<Place>| {
            let swap = Part::Each(vec![
                vec![label("Few")],
                vec![label("Many more words")],
            ]);
            Part::Group(Group {
                parts: vec![swap, Part::Line, label("Next"), label("End")],
                place: Some(Place::Middle),
                across: true,
                widths,
                along,
                ..Group::default()
            })
        };
        let shown = |cells: Part, now: Size| {
            being(vec![large(), cells], vec![sized(now)])
        };
        let next = |shown: &Laid| stands(shown, "Next").0;
        let fitted = [Size::Medium, Size::Large].map(|now| {
            let shown = shown(cells(vec![0, 0, 0, 1], None), now);
            (stands(&shown, "the line").0, next(&shown))
        });
        assert_eq!(fitted[0], fitted[1], "none moves by a tap");
        let many = {
            let kind = Type::new(0.9 * EM, REGULAR);
            span("Many more words", kind)
        };
        let gap = fitted[0].0 - many;
        assert!(
            (EM..EM + 4.0).contains(&gap),
            "as wide as it is: {gap}"
        );
        let shared = shown(cells(vec![1, 0, 2, 1], None), Size::Medium);
        let (line, next, end) = (
            stands(&shared, "the line").0,
            next(&shared),
            stands(&shared, "End").0,
        );
        let one = line - EM;
        let two = end - next - EM;
        assert!((two / one - 2.0).abs() < 0.01, "{one} {two}");
        let ends = shown(cells(vec![0; 4], Some(Place::End)), Size::Medium);
        let (x, _, wide, _) = stands(&ends, "End");
        assert!((WIDE - x - wide).abs() < 4.0, "at the right");
    }

    #[test]
    fn what_no_part_shows_of_a_change_is_known() {
        let left = |states: &[Vec<Value>; 2], parts: Vec<Part>| {
            let parts = iter::once(button(states.clone()))
                .chain(parts)
                .collect();
            let things = Things {
                values: states[0].clone(),
                ..Things::default()
            };
            unshown(&holding(parts), &things).len()
        };
        let sizes = [Size::Medium, Size::Large].map(|is| vec![sized(is)]);
        let of = |sight: Sight| view(&[0], sight, false);
        let swap = |sight: Sight, state: usize| {
            let mut states = vec![Vec::new(), Vec::new()];
            states[state].push(of(sight));
            Part::Each(states)
        };
        [
            (vec![], 1),
            (vec![words("Larger.")], 1),
            (vec![of(Sight::State(0))], 1),
            (vec![view(&[9], Sight::Now, false)], 1),
            (vec![of(Sight::State(1))], 0),
            (vec![of(Sight::Now)], 0),
            (vec![view(&[0], Sight::Both, true)], 0),
            (vec![Part::Group(row(vec![of(Sight::Both)]))], 0),
            (vec![swap(Sight::State(1), 1)], 1),
            (vec![swap(Sight::Now, 1)], 1),
            (vec![swap(Sight::Now, 0)], 1),
            (vec![swap(Sight::Now, 0), swap(Sight::Now, 1)], 0),
            (
                vec![swap(Sight::State(0), 0), swap(Sight::Now, 1)],
                0,
            ),
        ]
        .into_iter()
        .for_each(|(parts, count)| {
            assert_eq!(left(&sizes, parts.clone()), count, "{parts:?}");
        });
        let later = Routine {
            hours: Hours::At(vec![480]),
            days: Days::Week(WORK),
            ..routine("News?")
        };
        let jobs = [vec![job("News?")], vec![asks(later)]];
        let facet = |facet: Facet| {
            Part::Shows(View {
                facet: Some(facet),
                which: vec![0],
                ..View::default()
            })
        };
        let pictures = vec![facet(Facet::Hours), facet(Facet::Days)];
        assert_eq!(left(&jobs, pictures), 1, "a picture is not exact");
        let time = || vec![facet(Facet::Time)];
        assert_eq!(left(&jobs, time()), 0, "it asks what it did");
        let none = Value::Config(Piece::Routine(1, None));
        let made = [vec![none], vec![job("News?")]];
        assert_eq!(
            left(&made, vec![swap(Sight::Now, 1)]),
            2,
            "too late"
        );
        assert_eq!(left(&made, time()), 1, "what it asks");
        let two = vec![facet(Facet::Time), facet(Facet::Words)];
        assert_eq!(left(&made, two), 0);
        let tags = |has| [tag(2, has), tag(3, has)].to_vec();
        let given = [tags(false), tags(true)];
        assert_eq!(left(&given, vec![]), 1, "all there is to it");
        assert_eq!(
            left(&given, vec![of(Sight::Both)]),
            1,
            "of one only"
        );
        let both = view(&[0, 1], Sight::Both, false);
        assert_eq!(left(&given, vec![both]), 0);
        let with = |tags: Vec<Value>, size: Size| {
            iter::once(sized(size))
                .chain(tags)
                .collect::<Vec<Value>>()
        };
        let along = |was: bool| {
            [
                with(tags(was), Size::Medium),
                with(tags(!was), Size::Large),
            ]
        };
        let larger = || vec![of(Sight::Now)];
        assert_eq!(
            left(&along(false), larger()),
            0,
            "tags in passing"
        );
        assert_eq!(
            left(&along(true), larger()),
            1,
            "but not what goes"
        );
        let things = Things {
            values: sizes[0].clone(),
            ..Things::default()
        };
        let (_, after) = tapped(&holding(vec![large()]), &things, 1);
        assert_eq!(after.values, sizes[1]);
    }

    #[test]
    fn all_a_tap_does_to_a_job_has_to_be_shown() {
        let news = || routine("News?");
        let none = || Value::Config(Piece::Routine(1, None));
        let view = |facet: Option<Facet>, words: bool| {
            Part::Shows(View {
                sight: Sight::Both,
                which: vec![0],
                facet,
                words,
                ..View::default()
            })
        };
        let left = |[was, is]: [Value; 2], parts: &[Part]| {
            let things = Things {
                values: vec![was.clone()],
                ..Things::default()
            };
            let states = [vec![was], vec![is]];
            let parts = iter::once(button(states))
                .chain(parts.iter().cloned())
                .collect();
            unshown(&holding(parts), &things)
                .into_iter()
                .map(|(_, facet)| facet)
                .collect::<Vec<Option<Facet>>>()
        };
        let (time, asked) = (Some(Facet::Time), Some(Facet::Words));
        let whole = [view(None, false)];
        let told = [view(None, true)];
        let made = || [none(), asks(news())];
        assert_eq!(left(made(), &whole), []);
        assert_eq!(left(made(), &told), [asked], "not in a sentence");
        assert_eq!(left(made(), &[view(asked, true)]), [time, asked]);
        assert_eq!(
            left([asks(news()), none()], &told),
            [],
            "that it goes"
        );
        let paused = Routine { on: None, ..news() };
        let again = || [asks(paused.clone()), job("Any news?")];
        let sides = [view(time, false), view(asked, false)];
        assert_eq!(left(again(), &sides[1..]), [time], "that it runs");
        assert_eq!(left(again(), &sides), []);
        let called = Routine {
            title: "Lakes".into(),
            ..routine("Any news?")
        };
        let renamed = || [asks(news()), asks(called.clone())];
        assert_eq!(left(renamed(), &sides), [None], "its new name");
        assert_eq!(left(renamed(), &whole), []);
        let shown = being(
            vec![
                button([vec![asks(news())], vec![asks(paused.clone())]]),
                view(time, false),
            ],
            vec![asks(paused.clone())],
        );
        assert!(joined(&shown).contains("Paused \u{b7} Oslo time"));
    }

    #[test]
    fn every_option_but_the_one_that_is_so_has_to_be_shown() {
        let sizes = [Size::Large, Size::Medium].map(|is| vec![sized(is)]);
        let left = |n: u16| {
            let choice = control(Shown::Steps, sizes.to_vec());
            let of = view(&[0], Sight::State(n), true);
            let things = Things {
                values: sizes[1].clone(),
                ..Things::default()
            };
            let parts = vec![Part::Control(choice), of];
            unshown(&holding(parts), &things).len()
        };
        assert_eq!([left(0), left(1)], [0, 1]);
    }

    #[test]
    fn a_part_as_wide_as_it_is_is_measured_once_however_deep() {
        let fit = |part: Part| {
            Part::Group(Group {
                widths: vec![0, 0],
                gap: 0,
                ..row(vec![part, label("On")])
            })
        };
        let deep = (0..10).fold(label("Few words"), |part, _| fit(part));
        let sizes = [Size::Medium, Size::Large].map(|is| vec![sized(is)]);
        let many = sizes
            .iter()
            .cycle()
            .take(50)
            .cloned();
        let choice = Part::Control(control(Shown::Steps, many.collect()));
        let begun = Instant::now();
        let shown = being(vec![choice, deep], sizes[0].clone());
        let own = {
            let kind = Type::new(0.9 * EM, REGULAR);
            span("Few words", kind)
        };
        let (x, _, wide, _) = stands(&shown, "Few words");
        assert!(
            (wide - own).abs() < 1.0 && x < 1.0,
            "{x} {wide} {own}"
        );
        assert!(begun.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn a_line_and_a_box_are_as_wide_as_what_they_are_with() {
        let next = |parts: Vec<Part>, boxed: bool| {
            let column = Part::Group(Group {
                boxed,
                parts,
                ..Group::default()
            });
            let row = Part::Group(Group {
                widths: vec![0, 1],
                ..row(vec![column, label("Next")])
            });
            let shown = being(vec![large(), row], vec![sized(Size::Medium)]);
            stands(&shown, "Next").0
        };
        let plain = next(vec![label("One"), label("Two")], false);
        let lined = vec![label("One"), Part::Line, label("Two")];
        assert_eq!(next(lined, false), plain);
        let within = Part::Group(Group {
            parts: vec![label("One")],
            boxed: true,
            ..Group::default()
        });
        assert_eq!(next(vec![within, label("Two")], false), plain);
        assert_eq!(
            next(vec![label("One"), label("Two")], true),
            plain
        );
    }

    #[test]
    fn a_drawing_by_itself_stands_where_it_is_to() {
        let figure = Figure {
            object: Hash::of(b"a drawing"),
            height: Sp(60 << 16),
            width: Sp(120 << 16),
        };
        let at = |place: Option<Place>| {
            let group = Part::Group(Group {
                parts: vec![Part::Text(vec![Block::Image(figure)])],
                place,
                ..Group::default()
            });
            let shown = being(vec![large(), group], vec![sized(Size::Medium)]);
            let (x, _, wide, _) = stands(&shown, "the drawing");
            assert!(wide < WIDE / 2.0, "as wide as it is: {wide}");
            x / (WIDE - wide)
        };
        [
            (Place::Start, 0.0),
            (Place::Middle, 0.5),
            (Place::End, 1.0),
        ]
        .into_iter()
        .for_each(|(place, is)| {
            let at = at(Some(place));
            assert!((at - is).abs() < 0.01, "{place:?}: {at}");
        });
    }

    #[test]
    fn boxes_side_by_side_are_alike_and_pale_while_they_do_not_hold() {
        let hint = Part::Each(vec![Vec::new(), vec![words("Larger.")]]);
        let tall = side(0, vec![words(&"many words ".repeat(30))]);
        let cells = vec![tall, side(1, vec![words("Few.")]), hint];
        let shown = |now: Size| {
            let group = Part::Group(row(cells.clone()));
            being(vec![large(), group], vec![sized(now)])
        };
        let (before, after) = (shown(Size::Medium), shown(Size::Large));
        let frames = |shown: &Laid| {
            boxes(shown, 5.0)
                .into_iter()
                .filter(|(frame, _)| frame.1 > HIGH * EM)
                .map(|(frame, _)| frame)
                .collect::<Vec<Frame>>()
        };
        let [one, two] = frames(&before)[..] else {
            panic!("two boxes");
        };
        assert_eq!(
            (one.1, one.3),
            (two.1, two.3),
            "as tall as the other"
        );
        assert_eq!(frames(&after), [one, two], "none moves");
        let texts = |shown: &Laid| shown.texts().count();
        assert_eq!((texts(&before), texts(&after)), (2, 3));
        let (_, _, (x, _)) = after.texts().last().unwrap();
        assert!(x > two.0 + two.2, "in the third column");
        let tone = |shown: &Laid| {
            let flows: Vec<u8> = shown
                .texts()
                .filter_map(|(flow, ..)| match flow.marks.first()? {
                    Mark::Text { tone, .. } => Some(*tone),
                    _ => None,
                })
                .collect();
            [flows[0], flows[1]]
        };
        let [is, not] = [Lit::Is, Lit::Not].map(Lit::tone);
        assert_eq!(
            tone(&before),
            [is, not],
            "pale while it is not so"
        );
        assert_eq!(tone(&after), [not, is]);
    }

    #[test]
    fn all_of_a_group_keeps_to_the_side_it_says() {
        let turns = [None, Some(0)]
            .map(|turns| vec![Value::Config(Piece::Locked(turns))]);
        let shown = |place: Option<Place>| {
            let within = Part::Group(Group {
                parts: vec![view(&[0], Sight::Now, true), words("It turns.")],
                ..Group::default()
            });
            let group = Part::Group(Group {
                parts: vec![
                    view(&[0], Sight::Now, false),
                    label("Now"),
                    within,
                ],
                place,
                ..Group::default()
            });
            being(
                vec![button(turns.clone()), group],
                turns[0].clone(),
            )
        };
        [
            (None, 0.0),
            (Some(Place::Start), 0.0),
            (Some(Place::Middle), 0.5),
            (Some(Place::End), 1.0),
        ]
        .into_iter()
        .for_each(|(place, at)| {
            let shown = shown(place);
            shown.pieces[1..]
                .iter()
                .for_each(|((x, _, wide, _), name)| {
                    let to = (WIDE - wide) * at;
                    assert!((x - to).abs() < 1.5, "{name}: {x}, not {to}");
                });
            assert_eq!(shown.pieces.len(), 5);
        });
    }

    #[test]
    fn options_are_drawn_as_what_they_make_unless_a_part_shows_that() {
        let turns = [None, Some(0), Some(1)];
        let states = turns.map(|to| vec![Value::Config(Piece::Locked(to))]);
        let choice = || Part::Control(control(Shown::Choice, states.to_vec()));
        let now = || states[1].clone();
        let tiles = being(vec![choice()], now());
        let is: Vec<bool> = boxes(&tiles, 3.0)
            .iter()
            .map(|(_, is)| *is)
            .collect();
        assert_eq!(
            is,
            [false, false, true, false],
            "as they are listed"
        );
        let spots: Vec<Frame> = tiles
            .spots
            .iter()
            .map(|(frame, _)| *frame)
            .collect();
        assert!(
            spots
                .iter()
                .all(|spot| spot.3 > 7.0 * EM),
            "all of each"
        );
        let chips = being(
            vec![choice(), view(&[0], Sight::Now, false)],
            now(),
        );
        assert_eq!(boxes(&chips, 5.0).len(), 1, "that part");
        assert!(chips.spots[0].0.3 < 3.0 * EM, "a line of options");
    }

    #[test]
    fn a_document_shows_as_the_library_would_have_it() {
        let facts = |title: &str, authors: &[&str], has: bool| {
            let authors = authors
                .iter()
                .map(|name| (*name).into());
            vec![
                Value::Entry(doc(1), Fact::Title(title.into())),
                Value::Entry(doc(1), Fact::Authors(authors.collect())),
                tag(2, has),
            ]
        };
        let states = [
            facts("rivers_final", &[], false),
            facts("On Rivers", &["Ann Writer"], true),
        ];
        let sides = [0, 1].map(|n| {
            Part::Group(row(vec![view(
                &[0, 1, 2],
                Sight::State(n),
                false,
            )]))
        });
        let parts = vec![
            button(states.clone()),
            Part::Group(row(sides.to_vec())),
        ];
        let shown = being(parts, states[0].clone());
        let told = joined(&shown);
        let (one, old) = place(&shown, "rivers_final");
        let (two, new) = place(&shown, "Ann Writer");
        assert_eq!([old, new], [Lit::Is, Lit::Not].map(Lit::tone));
        assert!(two.0 > one.0 + one.2, "side by side");
        assert!(told.contains("No authors"), "{told}");
        let tagged = format!("{told} {}", said(&shown));
        assert!(
            tagged.contains("would be tagged \u{201c}Rivers\u{201d}"),
            "its tag: {tagged}"
        );
    }

    #[test]
    fn of_many_documents_some_show_and_the_rest_are_counted() {
        let states = [false, true].map(|has| {
            (1..=11)
                .map(|n| tag(n, has))
                .collect::<Vec<Value>>()
        });
        let things = Things {
            titles: (1..=11)
                .map(|n| (doc(n), format!("Part {n}")))
                .collect(),
            values: states[0].clone(),
            ..Things::default()
        };
        let both: Vec<u16> = (0..11).collect();
        let parts = vec![button(states), view(&both, Sight::Both, false)];
        let shown = laid(parts, &things);
        let told = format!("{} {}", joined(&shown), said(&shown));
        assert_eq!(told.matches("Part").count(), 0, "{told}");
        assert!(
            told.contains("11 documents are not tagged"),
            "{told}"
        );
        let states = ["Water", "Letters"].map(|name| {
            (1..=11)
                .map(|n| Value::Entry(doc(n), Fact::Publisher(name.into())))
                .collect::<Vec<Value>>()
        });
        let things = Things {
            values: states[0].clone(),
            ..things
        };
        let parts = vec![button(states), view(&both, Sight::Now, false)];
        let shown = laid(parts, &things);
        let told = format!("{} {}", joined(&shown), said(&shown));
        assert_eq!(told.matches("Part").count(), 4, "{told}");
        assert!(told.contains("and 7 more"), "{told}");
    }

    #[test]
    fn of_what_a_job_asks_a_bubble_shows_the_lines_it_says_and_what_is_new() {
        let lined = |[was, is]: [Option<&str>; 2], lines: u16| {
            let states = [was, is].map(|asks| {
                let none = Value::Config(Piece::Routine(1, None));
                vec![asks.map_or(none, job)]
            });
            let of = |n: u16| {
                Part::Shows(View {
                    sight: Sight::State(n),
                    which: vec![0],
                    lines,
                    ..View::default()
                })
            };
            let sides = [0, 1]
                .into_iter()
                .filter(|n| [was, is][*n].is_some())
                .map(|n| of(n as u16));
            let parts = iter::once(button(states.clone()))
                .chain(sides)
                .collect();
            being(parts, states[0].clone())
                .texts()
                .map(|(flow, plain, _)| {
                    (plain.trim_end().to_owned(), flow.height)
                })
                .collect::<Vec<(String, f32)>>()
        };
        let shown = |sides: [Option<&str>; 2]| lined(sides, 3);
        let long = "What is new in the study of rivers? ".repeat(3_000);
        let (_, line) = shown([None, Some("?")])[0];
        let (words, tall) = &shown([None, Some(&long)])[0];
        assert_eq!((tall / line).round(), 3.0, "{words}");
        let some = "What is new in the study of rivers? ".repeat(30);
        let whole = &lined([None, Some(&some)], 0)[0];
        assert_eq!(whole.0, some.trim_end(), "all of it");
        let (most, tall) = &lined([None, Some(&long)], 0)[0];
        assert_eq!((tall / line).round(), 60.0);
        assert!(most.ends_with('…'));
        let head = words.trim_end_matches('…');
        assert!(
            head.len() < words.len() && head.len() > 60,
            "{words}"
        );
        assert!(long.starts_with(head), "{words}");
        let (one, _) = &shown([None, Some(&"a".repeat(3_000))])[0];
        assert!(one.contains('…') && one.len() < 1_000, "{one}");
        assert_eq!(
            shown([None, Some("News?\n\nNow.")])[0].0,
            "News? Now."
        );
        let harder = Routine {
            params: Params {
                tier: Tier::Strongest,
                ..Params::default()
            },
            ..routine(&some)
        };
        let states = [vec![job(&some)], vec![asks(harder)]];
        let asked = Part::Shows(View {
            facet: Some(Facet::Words),
            sight: Sight::State(1),
            which: vec![0],
            lines: 3,
            ..View::default()
        });
        let same = being(
            vec![button(states.clone()), asked],
            states[0].clone(),
        );
        let (_, says, _) = same.texts().next().unwrap();
        let says = says
            .trim_end()
            .trim_end_matches('…');
        assert!(
            some.starts_with(says) && says.len() > 60,
            "from where it begins, as none of it is new: {says}"
        );
        let other = format!("{long}And of lakes? {long}");
        let twice = format!("{long}{long}");
        let both = shown([Some(&twice), Some(&other)]);
        assert_eq!(both.len(), 2, "as it is and as it would be");
        assert!(both[1].0.starts_with("… "), "{}", both[1].0);
        assert!(
            both[1].0.contains("And of lakes?"),
            "{}",
            both[1].0
        );
    }

    #[test]
    fn a_job_is_told_by_the_tablet_s_clock_and_its_usual_model() {
        let told = |clock: Clock, tier: Tier| {
            let none = Value::Config(Piece::Routine(1, None));
            let button = button([vec![none.clone()], vec![job("News?")]]);
            let both = view(&[0], Sight::Both, false);
            let applet = holding(vec![button, both]);
            let all = Things {
                values: vec![
                    Value::Config(Piece::Effort(Effort::Medium)),
                    Value::Config(Piece::Clock(clock)),
                    Value::Config(Piece::Tier(tier)),
                    none,
                ],
                ..Things::default()
            };
            joined(&lay(&applet, &all.of(&applet), (WIDE, EM)))
        };
        let usual = told(Clock::Half, Tier::Balanced);
        assert!(usual.contains("7:00 AM Oslo time"), "{usual}");
        assert!(!usual.contains("balanced"), "{usual}");
        let other = told(Clock::Full, Tier::Fast);
        assert!(
            other.ends_with("07:00 Oslo time balanced · medium"),
            "{other}"
        );
    }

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

    fn section(title: &str, rows: bool) -> Shelves {
        Shelves::Section(Section {
            title: title.into(),
            rows,
            ..Section::default()
        })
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
        let all = Page::Upright(section("All", false));
        let both = Page::Each(split(true), split(false));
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
        let turned = shown([vec![both], vec![Page::Upright(split(true))]]);
        assert_eq!(boxes(&turned, 5.0).len(), 1, "alike both ways");
        let many: Vec<Page> = (0..PAGES)
            .map(|n| Page::Upright(section(&format!("Page {n}"), true)))
            .collect();
        let many = shown([vec![all], many]);
        inside(&many);
    }

    #[test]
    fn what_each_option_makes_is_drawn_at_one_scale() {
        let states = [1, 2, 3].map(|count| {
            let pages = (0..count)
                .map(|n| Page::Upright(section(&format!("{count}.{n}"), true)))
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

    /// Holds that all of `laid` is within its room.
    fn inside(laid: &Laid) {
        laid.items
            .iter()
            .map(|item| match item {
                Item::Look(_, frame) => *frame,
                Item::Text(flow, _, (x, y)) => {
                    (*x, *y, flow.reach(), flow.height)
                },
            })
            .for_each(|frame| {
                let (x, y, wide, tall) = frame;
                assert!(x >= -1.0 && x + wide <= WIDE + 1.0, "{frame:?}");
                assert!(y >= -1.0 && y + tall <= laid.height + 1.0);
            });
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

    /// Where the middle of `frame` is, across.
    fn centre(frame: Frame) -> f32 {
        frame.0 + frame.2 / 2.0
    }

    #[test]
    fn a_bubble_that_does_nothing_is_one_line_that_says_why() {
        let job = |words: &str, on: Option<_>| {
            asks(Routine {
                on,
                ..routine(words)
            })
        };
        let paused = |values: [Vec<Value>; 2], now: Vec<Value>| {
            let under = Part::Each(vec![vec![label("Was")], vec![label("Is")]]);
            let more = vec![Part::Line, label("More of it"), words("Words.")];
            let parts = titled(vec![button(values)], under);
            being(
                parts
                    .into_iter()
                    .chain(more)
                    .collect(),
                now,
            )
        };
        let on = routine("One.").on;
        let one = paused(
            [
                vec![Value::Config(Piece::Routine(1, None))],
                vec![job("One.", on)],
            ],
            vec![job("One.", None)],
        );
        let told = joined(&one);
        assert!(told.contains("is paused."), "{told}");
        assert!(
            told.starts_with("Control Changed since: \u{201c}"),
            "{told}"
        );
        assert!(
            !told.contains("More") && said(&one).is_empty(),
            "{told}"
        );
        assert!(one.height < 4.0 * EM, "a line: {}", one.height);
        let two = paused(
            [Clock::Full, Clock::Half].map(|clock| {
                let size = match clock {
                    Clock::Full => Size::Medium,
                    Clock::Half => Size::Large,
                };
                vec![Value::Config(Piece::Clock(clock)), sized(size)]
            }),
            vec![
                Value::Config(Piece::Clock(Clock::Half)),
                sized(Size::Medium),
            ],
        );
        let told = joined(&two);
        assert!(told.contains("Control"), "{told}");
        assert!(told.contains("Changed since"), "{told}");
        assert!(two.spots.is_empty());
    }

    #[test]
    fn a_new_page_stands_in_its_place_among_the_others() {
        let page = |name: &str| Page::Upright(section(name, true));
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
    fn options_that_are_drawn_have_their_title_over_their_middle() {
        let states = [Size::Small, Size::Medium, Size::Large]
            .map(|size| vec![sized(size)]);
        let choice = Part::Control(control(Shown::Choice, states.into()));
        let told = view(&[0], Sight::Now, true);
        let parts = titled(vec![choice], told);
        let small = vec![sized(Size::Small)];
        let shown = being(parts.clone(), small.clone());
        let alone = Things {
            values: small,
            alone: true,
            ..things()
        };
        let alone = lay(&holding(parts), &alone, (WIDE, EM));
        assert!(
            !joined(&alone).contains("Control"),
            "plain by itself"
        );
        assert_eq!(alone.spots.len(), shown.spots.len());
        ["Control", "Answers are set"]
            .iter()
            .for_each(|words| {
                let own = shown
                    .items
                    .iter()
                    .find_map(|item| match item {
                        Item::Look(Look::Label { text, align, .. }, frame) => {
                            text.starts_with(words)
                                .then_some((*frame, *align))
                        },
                        _ => None,
                    });
                let (frame, align) = own.unwrap();
                assert_eq!(align, Align::Center, "{words}");
                assert!(
                    (centre(frame) - WIDE / 2.0).abs() < 1.0,
                    "{words}"
                );
            });
    }

    #[test]
    fn a_picture_before_the_title_leaves_it_where_it_is() {
        let page = |name: &str| Page::Upright(section(name, true));
        let states = [
            vec![page("All")],
            vec![page("Rivers"), page("Lakes")],
        ]
        .map(|pages| vec![Value::Config(Piece::Pages(pages))]);
        let line = |sight| {
            Part::Group(Group {
                parts: vec![view(&[0], sight, false), button(states.clone())],
                place: Some(Place::Middle),
                widths: vec![0, 1],
                gap: 200,
                ..row(Vec::new())
            })
        };
        let title = |sight, now: usize| {
            let shown = being(vec![line(sight)], states[now].clone());
            (place(&shown, "Control").0, shown)
        };
        let (before, _) = title(Sight::Now, 0);
        let (after, shown) = title(Sight::Now, 1);
        assert_eq!(before, after, "in one place");
        assert!(
            before.0 > 18.0 * EM,
            "beside both pages: {before:?}"
        );
        inside(&shown);
        let (_, one) = title(Sight::State(0), 0);
        let page = boxes(&one, 5.0)[0].0;
        assert!(
            page.2 > 8.9 * EM,
            "as large as any page: {page:?}"
        );
    }

    #[test]
    fn a_bubble_that_does_nothing_is_grey_as_a_whole() {
        let states = [Size::Medium, Size::Large].map(|size| vec![sized(size)]);
        let parts = vec![
            button(states),
            Part::Space(0),
            Part::Text(vec![Block::Para(vec![Inline::Text(
                "Why.".into(),
            )])]),
            view(&[0], Sight::State(0), false),
        ];
        let darkest = |size: Size| {
            let laid = being(parts.clone(), vec![sized(size)]);
            let tones = laid
                .items
                .iter()
                .map(|item| match item {
                    Item::Text(flow, ..) => flow
                        .marks
                        .iter()
                        .filter_map(|mark| match mark {
                            Mark::Text { tone, .. } => Some(*tone),
                            _ => None,
                        })
                        .min(),
                    Item::Look(look, _) => match look {
                        Look::Label { color, .. }
                        | Look::Icon { color, .. }
                        | Look::Ring { color, .. }
                        | Look::Fill { color, .. } => Some(*color),
                        _ => None,
                    },
                });
            let least = tones.flatten().min();
            (least, laid.spots.len())
        };
        assert_eq!(darkest(Size::Medium), (Some(TEXT_PRIMARY), 1));
        assert_eq!(darkest(Size::Large), (Some(TEXT_PRIMARY), 1));
        assert_eq!(darkest(Size::Small), (Some(TEXT_DISABLED), 0));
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

    #[test]
    fn panels_never_run_over_one_another_however_small_the_screen() {
        let hands = [Hand::Left, Hand::Right];
        let places = [None, Some(0), Some(1000)];
        let framed = |panels: &[Docked], hand: Hand, wide: f32| {
            let layout = Piece::Layout(Root::Pdf, Some(panels.to_vec()));
            let states = [Piece::Layout(Root::Pdf, None), layout]
                .map(|piece| vec![Value::Config(piece)]);
            let things = Things {
                values: vec![
                    states[1][0].clone(),
                    Value::Config(Piece::Hand(hand)),
                ],
                ..Things::default()
            };
            let parts = vec![button(states), view(&[0], Sight::Now, false)];
            let laid = lay(&holding(parts), &things, (wide, EM));
            let mut frames: Vec<Frame> = boxes(&laid, 0.5)
                .into_iter()
                .map(|(frame, _)| frame)
                .filter(|frame| frame.1 > HIGH * EM)
                .collect();
            let screen = frames.remove(0);
            let part = |frame: Frame| {
                let (x, y) = (frame.0 - screen.0, frame.1 - screen.1);
                [x, y, frame.2, frame.3].map(|side| side / screen.2)
            };
            frames
                .into_iter()
                .map(part)
                .collect::<Vec<[f32; 4]>>()
        };
        let apart = |one: &[f32; 4], two: &[f32; 4]| {
            one[0] + one[2] < two[0]
                || two[0] + two[2] < one[0]
                || one[1] + one[3] < two[1]
                || two[1] + two[3] < one[1]
        };
        let tall = SCREEN.1 as f32 / SCREEN.0 as f32;
        hands
            .into_iter()
            .flat_map(|hand| places.map(|place| (hand, place)))
            .flat_map(|(hand, place)| {
                [1, 4, LONGEST].map(|long| (hand, place, long))
            })
            .for_each(|(hand, place, long)| {
                let panels = [LEFT, TOP, RIGHT].map(|edge| Docked {
                    items: vec![8; long],
                    place,
                    edge,
                });
                let frames = framed(&panels, hand, WIDE);
                let [one, two, three] = &frames[..] else {
                    panic!("three panels: {frames:?}");
                };
                let clear =
                    apart(one, two) && apart(two, three) && apart(one, three);
                assert!(clear, "{hand:?} {place:?} {long}: {frames:?}");
                frames
                    .iter()
                    .for_each(|[x, y, w, h]| {
                        assert!(*x > 0.0 && x + w < 1.0, "{frames:?}");
                        assert!(*y > 0.0 && y + h < tall, "{frames:?}");
                    });
                let small = framed(&panels, hand, WIDE / 5.0);
                small
                    .iter()
                    .flatten()
                    .zip(frames.iter().flatten())
                    .for_each(|(small, large)| {
                        assert!((small - large).abs() < 0.01, "alike");
                    });
            });
        let top = |hand: Hand, place: Option<u16>| {
            let items = vec![8, 9];
            let panel = Docked {
                edge: TOP,
                items,
                place,
            };
            framed(&[panel], hand, WIDE)[0][0]
        };
        let [left, right] = hands.map(|hand| top(hand, None));
        let middle = top(Hand::Right, Some(500));
        assert!(
            left < middle && middle < right,
            "by the writing hand"
        );
    }

    #[test]
    fn whatever_is_put_in_whatever_all_of_it_has_room() {
        let sights = [
            Sight::State(0),
            Sight::State(1),
            Sight::State(7),
            Sight::Both,
            Sight::Now,
        ];
        let clocks = [Clock::Full, Clock::Half];
        let states = [0, 1].map(|n| {
            vec![
                Value::Config(Piece::Routine(1, None)),
                Value::Config(Piece::Clock(clocks[n])),
                Value::Config(Piece::Idle(20 * (n as u16 + 1))),
                Value::Entry(doc(1), Fact::Date(format!("190{n}"))),
                tag(2, n == 1),
                tag(1, n == 0),
            ]
        });
        let mut states = states;
        states[1][0] = job(&"What is new in rivers? ".repeat(40));
        let views = |sight: Sight| {
            [false, true]
                .into_iter()
                .flat_map(move |words| {
                    (0..6).map(move |at| view(&[at], sight, words))
                })
        };
        let leaves: Vec<Part> = sights
            .into_iter()
            .flat_map(views)
            .chain([
                words("Few words."),
                label("Small"),
                Part::Space(150),
                Part::Line,
            ])
            .collect();
        let nest = |parts: &[Part], n: usize| {
            Part::Group(Group {
                place: [None, Some(Place::End), Some(Place::Middle)][n % 3],
                of: [None, Some(0), Some(1), Some(9)][n % 4],
                along: [None, Some(Place::End), Some(Place::Middle)][n % 2],
                widths: vec![0, 20, 0, 1][..n % 5 % 4].into(),
                size: [100, 80, 110][n % 3],
                gap: [100, 0, 50][n % 3],
                pad: [0, 30][n % 2],
                parts: parts.into(),
                boxed: n % 5 < 2,
                across: n.is_multiple_of(2),
            })
        };
        let grown = (0..3).fold(leaves, |parts, deep| {
            parts
                .chunks(3 - deep.min(1))
                .enumerate()
                .map(|(n, parts)| nest(parts, n + deep))
                .collect()
        });
        states
            .clone()
            .into_iter()
            .for_each(|now| {
                let parts = iter::once(button(states.clone()))
                    .chain(grown.clone())
                    .collect();
                let titles = things().titles;
                let things = Things {
                    values: now,
                    titles,
                    ..Things::default()
                };
                inside(&lay(&holding(parts), &things, (WIDE, EM / 2.0)));
            });
    }
}
