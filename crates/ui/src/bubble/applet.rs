//! # Applet Module
//!
//! An interactive bubble laid out: its text as an answer's is, and all else
//! in the interface's own type and shapes, sized with the text.
//!
//! Where all of it stands is the bubble's own to say, to the last gap: its
//! parts are in groups, across or down, within one another, each as large and
//! as far from the next as the bubble has it. Nothing here moves or adds any
//! of that. What the bubble changes is the tablet's to draw, and not the
//! agent's, which could mislead: a part may be a view of it. While its control
//! does nothing, it is one grey line, and says why: it was composed for the
//! states it has, and is in none of them. Positions are in the pixels of the
//! answers' layout, from the bubble's text corner; the session scales them
//! with the view.

mod control;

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
use stepanova_core::applet::Value;
use stepanova_core::applet::View;
use stepanova_core::hash::DocID;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Inline;

use crate::bubble::exhibit::Exhibit;
use crate::bubble::exhibit::side;
use crate::bubble::laid::Frame;
use crate::bubble::laid::Laid;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::laid::Room;
use crate::bubble::laid::STRONG;
use crate::bubble::shown::subtitle;
use crate::bubble::things::Things;
use crate::scene::Look;
use crate::token::LINE_DEFAULT;
use crate::token::PAPER;
use crate::token::STROKE_DEFAULT;
use crate::token::TEXT_DISABLED;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;
use crate::widget::cut;

/* CONSTANTS */

/// The sizes below are in ems of the text, as an answer's are.
///
/// The gap between the parts of an older bubble, which says none, one above
/// the other and side by side.
const GAP: f32 = 1.3;
const ASIDE: f32 = 1.6;
/// How narrow a part may be beside others in an older bubble.
const COLUMN: f32 = 10.0;
/// The least room a part beside others has.
const LEAST: f32 = 4.0;
/// The size of what is said of a bubble that does nothing, in hundredths.
const SMALL: u16 = 90;
/// How tall a line of words in the type of the interface is, next to them.
const CLOSE: f32 = 1.3;
/// How many letters of some words they are called by.
const NAMED: usize = 40;
/// What a button and its title are called among what is laid out.
const BUTTON: &str = "the button and what it is for";
/// What options and their title are called among it.
const PICKER: &str = "what there is to choose";
/// What the name of a view among it begins with, one in words and one drawn.
pub const VIEWS: [&str; 2] = ["the sentence on", "the view of"];

/* TYPE ALIASES */

/// A state of a control, both by their numbers.
pub type Choice = (u16, u16);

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

impl<'a> Setter<'a> {
    /// One that has set nothing of `applet` yet.
    fn new(applet: &'a Applet, things: &'a Things, em: f32) -> Self {
        let first = applet
            .controls()
            .into_iter()
            .next();
        let now = |value: &Value| things.on(applet, value);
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
        self.things.on(self.applet, value)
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

    /// What shows a change in a room `wide` pixels wide.
    fn exhibit(&self, wide: f32) -> Exhibit<'_> {
        Exhibit {
            usual: self.things.usual(),
            place: self.place.unwrap_or(Place::Start),
            kit: self.things.kit(self.em),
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
                .filter_map(|control| match &control.states[..] {
                    [_, is] => Some(&is.says),
                    _ => None,
                })
                .flatten()
                .filter_map(Value::job)
                .any(|job| said == Some(&*job.words))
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
        let [says, shows] = VIEWS;
        let kind = if view.words { says } else { shows };
        let name = format!("{kind} {of}{side}{state}");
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

    /// The number of the control being set.
    fn number(&mut self) -> u16 {
        self.count += 1;
        self.count - 1
    }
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
pub(crate) mod test {
    use super::*;

    use std::iter;
    use std::time::Duration;
    use std::time::Instant;

    use stepanova_core::applet::State;
    use stepanova_core::applet::UNDO;
    use stepanova_core::config::PARTS;
    use stepanova_core::config::Piece;
    use stepanova_core::entry::Fact;
    use stepanova_core::geom::Sp;
    use stepanova_core::hash::DeviceID;
    use stepanova_core::hash::Hash;
    use stepanova_core::meta::Root;
    use stepanova_core::pack::daily;
    use stepanova_core::panels::LEFT;
    use stepanova_core::panels::LONGEST;
    use stepanova_core::panels::RIGHT;
    use stepanova_core::panels::TOP;
    use stepanova_core::profile::Clock;
    use stepanova_core::profile::Docked;
    use stepanova_core::profile::Hand;
    use stepanova_core::profile::Size;
    use stepanova_core::richtext::Figure;
    use stepanova_core::routine::Days;
    use stepanova_core::routine::LAST;
    use stepanova_core::routine::Routine;
    use stepanova_core::routine::WORK;
    use stepanova_core::shelves::Page;
    use stepanova_core::shelves::SCREEN;
    use stepanova_core::shelves::Section;
    use stepanova_core::shelves::Shelves;

    use crate::bubble::applet::control::HIGH;
    use crate::bubble::laid::Item;
    use crate::bubble::laid::span;
    use crate::flow::Mark;
    use crate::token::LINE_STRONG;
    use crate::token::TEXT_PRIMARY;

    pub(crate) const WIDE: f32 = 800.0;
    pub(crate) const EM: f32 = 30.0;

    pub(crate) fn doc(n: u8) -> DocID {
        DocID::new([n; 16])
    }

    pub(crate) fn tag(n: u8, has: bool) -> Value {
        Value::Entry(doc(n), Fact::Tag("Rivers".into(), has))
    }

    pub(crate) fn sized(size: Size) -> Value {
        Value::Config(Piece::Answers(size))
    }

    /// A control called "Control", its states called by their numbers.
    pub(crate) fn control(look: Shown, states: Vec<Vec<Value>>) -> Control {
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

    pub(crate) fn words(text: &str) -> Part {
        Part::Text(vec![Block::Para(vec![Inline::Text(text.into())])])
    }

    pub(crate) fn holding(parts: Vec<Part>) -> Applet {
        Applet {
            own: vec![0, 0],
            parts,
        }
    }

    /// The things of two documents, On Rivers tagged so, and of the size of
    /// answers.
    pub(crate) fn things() -> Things {
        let titles = [(1, "On Rivers"), (2, "On Lakes")];
        Things {
            values: vec![tag(1, true), tag(2, false), sized(Size::Medium)],
            titles: titles
                .map(|(n, title)| (doc(n), title.to_owned()))
                .into(),
            ..Things::default()
        }
    }

    pub(crate) fn laid(parts: Vec<Part>, things: &Things) -> Laid {
        lay(&holding(parts), things, (WIDE, EM))
    }

    /// The words of the labels in `laid`, joined, with the grey of each.
    pub(crate) fn read(laid: &Laid) -> Vec<(String, u8)> {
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

    pub(crate) fn joined(laid: &Laid) -> String {
        let words: Vec<String> = read(laid)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        words.join(" ")
    }

    /// The words set in `laid` as text.
    pub(crate) fn said(laid: &Laid) -> String {
        let words: Vec<&str> = laid
            .texts()
            .map(|(_, said, _)| said)
            .collect();
        words.join(" ")
    }

    pub(crate) fn choices(laid: &Laid) -> Vec<Choice> {
        laid.spots
            .iter()
            .map(|(_, choice)| *choice)
            .collect()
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

    pub(crate) fn routine(words: &str) -> Routine {
        Routine {
            on: Some(DeviceID::new([4; 16])),
            zone: "Europe/Oslo".into(),
            title: "Rivers".into(),
            words: words.into(),
            ..daily()
        }
    }

    pub(crate) fn asks(routine: Routine) -> Value {
        Value::Config(Piece::Routine(1, Some(routine)))
    }

    pub(crate) fn job(words: &str) -> Value {
        asks(routine(words))
    }

    /// Where the label that begins with `words` is, and its grey.
    pub(crate) fn place(laid: &Laid, words: &str) -> (Frame, u8) {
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
    pub(crate) fn boxes(laid: &Laid, least: f32) -> Vec<(Frame, bool)> {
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
    pub(crate) fn button([was, is]: [Vec<Value>; 2]) -> Part {
        let mut button = control(Shown::Button, vec![was, is]);
        button.states[0].label = UNDO.into();
        button.states[1].label = "Do".into();
        Part::Control(button)
    }

    pub(crate) fn large() -> Part {
        button([Size::Medium, Size::Large].map(|is| vec![sized(is)]))
    }

    pub(crate) fn view(which: &[u16], sight: Sight, words: bool) -> Part {
        Part::Shows(View {
            lines: 3,
            which: which.into(),
            facet: None,
            words,
            sight,
        })
    }

    pub(crate) fn label(words: &str) -> Part {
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

    pub(crate) fn row(parts: Vec<Part>) -> Group {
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
    pub(crate) fn being(parts: Vec<Part>, values: Vec<Value>) -> Laid {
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

    /// `under` right under what the control that `parts` begin with is called.
    pub(crate) fn titled(mut parts: Vec<Part>, under: Part) -> Vec<Part> {
        parts.splice(1..1, [Part::Space(0), under]);
        parts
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

    pub(crate) fn section(title: &str, rows: bool) -> Shelves {
        Shelves::Section(Section {
            title: title.into(),
            rows,
            ..Section::default()
        })
    }

    /// Holds that all of `laid` is within its room.
    pub(crate) fn inside(laid: &Laid) {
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

    /// Where the middle of `frame` is, across.
    pub(crate) fn centre(frame: Frame) -> f32 {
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
    fn a_picture_before_the_title_leaves_it_where_it_is() {
        let page = |name: &str| Page::upright(section(name, true));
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
