//! # Applet Module
//!
//! An interactive bubble laid out: its text as an answer's is, and all else in
//! the interface's own type and shapes, sized with the text. In a row, words
//! take the room that the controls beside them leave.
//!
//! What a control would change outside the bubble always shows, in the
//! tablet's words and not the agent's, which could mislead: where the bubble
//! has a part for it, or else under the control. Of a new thing it tells what
//! it is, of any other from what to what, and, darker, how it is; of many
//! states that take many words, only how it is; of a scheduled job also how
//! what it asks begins, for Settings has the whole. A thing changed since is
//! told as such, and a control whose things all were does nothing. A button
//! that made its change offers to undo it, and says beside that what it was.
//! Positions are in the pixels of the answers' layout, from the bubble's text
//! corner; the session scales them with the view.

use std::collections::BTreeMap;
use std::iter;
use std::mem;

use stepanova_core::applet::Applet;
use stepanova_core::applet::Control;
use stepanova_core::applet::Look as Shown;
use stepanova_core::applet::Part;
use stepanova_core::applet::Told;
use stepanova_core::applet::UNDO;
use stepanova_core::applet::Value;
use stepanova_core::applet::Voice;
use stepanova_core::config::Piece;
use stepanova_core::hash::DocID;
use stepanova_core::profile::Clock;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Inline;
use stepanova_core::routine::Routine;
use stepanova_core::session::Effort;
use stepanova_core::session::Params;
use stepanova_core::session::Tier;

use crate::canvas::small::small;
use crate::ui::flow::Flow;
use crate::ui::flow::flow;
use crate::ui::icon::Icon;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::token::ICON_INVERSE;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::PAPER;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_DISABLED;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::Type;
use crate::ui::widget::measure;
use crate::ui::widget::wrap;

/* CONSTANTS */

/// The sizes below are in ems of the text, as an answer's are.
///
/// The gap between parts, one above the other and side by side, and between
/// what a card holds and its outline.
const GAP: f32 = 1.1;
const ASIDE: f32 = 1.6;
const INSET: f32 = 1.1;
/// The least room words have beside controls, or all go one below the other;
/// how much of a row words that are not its first take at most, to be as wide
/// as they are; and up to how tall a row has its parts at one another's
/// middle.
const ROOM: f32 = 7.0;
const PART: f32 = 0.45;
const TALL: f32 = 6.0;
/// How tall a button is, and how much wider than its words.
const BUTTON: f32 = 2.7;
const PAD: f32 = 2.4;
/// How tall an option is, the gap between two, and how much wider than its
/// words one is.
const CHIP: f32 = 2.4;
pub(super) const BETWEEN: f32 = 0.5;
const ROUND: f32 = 1.8;
/// How tall a line of a control's words is.
pub(super) const LINE: f32 = 1.45;
/// A switch, across and down.
const SWITCH: (f32, f32) = (3.0, 1.7);
/// A box to tick.
const BOX: f32 = 1.5;
/// The knob of a slider, how tall its row is, and how thick its track.
const KNOB: f32 = 1.3;
const TRACK: f32 = 2.4;
const THICK: f32 = 0.14;
/// How round corners are.
pub(super) const CORNER: f32 = 0.4;
/// How many pixels too wide a line may be, for how numbers are rounded.
const SLACK: f32 = 1.0;
/// The gap above what tells more of the part over it, and the size of small
/// words.
const UNDER: f32 = 0.55;
pub(super) const FINE: f32 = 0.9;
/// The weights of words, and of those that stand out.
pub(super) const REGULAR: f32 = 400.0;
const STRONG: f32 = 500.0;
/// How many lines the words of a control take at most.
const LINES: usize = 4;
/// How many characters what more than two states say takes at most, for all
/// of it to be told.
const SHORT: usize = 60;
/// How many of the documents a control changes alike are named.
const NAMED: usize = 6;
/// How many lines of what a job asks show, and more characters than they hold.
const ASKED: usize = 3;
const PLENTY: usize = 800;
/// What stands between what a thing is and what it is to be.
pub(super) const TO: &str = "→";

/// Parts of the configuration that tell how a bubble says things: the hours,
/// and the model asked where nothing else is said. What each is here says
/// nothing.
pub(crate) const MANNERS: [Value; 3] = [
    Value::Config(Piece::Effort(Effort::Medium)),
    Value::Config(Piece::Tier(Tier::Balanced)),
    Value::Config(Piece::Clock(Clock::Full)),
];

/* TYPE ALIASES */

/// A part of the layout: its left and top, and its size.
pub(super) type Frame = (f32, f32, f32, f32);

/// A state of a control, both by their numbers.
pub(crate) type Choice = (u16, u16);

/// What a button reads, the state a tap goes on to, if one does, and whether
/// it is filled.
type Face = (String, Option<usize>, bool);

/// Words, and whether they stand out.
type Words = (String, bool);

/// Room to set something in: its left and top, and how wide it is.
pub(super) type Room = (f32, f32, f32);

/* ENUMERATIONS */

/// Something a bubble shows.
#[derive(Debug)]
pub(super) enum Item {
    /// Text laid out, what it says, and where its top left corner is.
    Text(Flow, String, (f32, f32)),
    /// A part of a control.
    Look(Look, Frame),
}

/* API STRUCTURES */

/// How things are that the interactive bubbles of a session are of, and
/// what the documents among them are called.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Things {
    pub(crate) titles: BTreeMap<DocID, String>,
    pub(crate) values: Vec<Value>,
}

/// An interactive bubble laid out: what it shows, where a tap chooses which
/// state, and how tall it is.
#[derive(Debug, Default)]
pub(super) struct Laid {
    pub(super) spots: Vec<(Frame, Choice)>,
    pub(super) items: Vec<Item>,
    pub(super) height: f32,
}

/* STRUCTURES */

/// Lays out an applet: `count` controls of it are numbered so far. Those in
/// `told` have a part that tells what they change, and `titles` show.
struct Setter<'a> {
    titles: Vec<&'a str>,
    applet: &'a Applet,
    things: &'a Things,
    told: Vec<u16>,
    count: u16,
    laid: Laid,
    em: f32,
}

/* IMPLEMENTATIONS */

impl Things {
    /// How the thing `value` is of is, if it is known.
    pub(crate) fn now(&self, value: &Value) -> Option<Value> {
        self.values
            .iter()
            .find(|known| known.of(value))
            .cloned()
    }

    /// Those of what `applet` is of, and of what any is told by.
    pub(super) fn of(&self, applet: &Applet) -> Things {
        let values: Vec<&Value> = applet
            .values()
            .into_iter()
            .chain(&MANNERS)
            .collect();
        Things {
            titles: values
                .iter()
                .filter_map(|value| {
                    let doc = value.doc()?;
                    Some((doc, self.titles.get(&doc)?.clone()))
                })
                .collect(),
            values: values
                .iter()
                .filter_map(|value| self.now(value))
                .collect(),
        }
    }
}

impl Laid {
    /// Its texts: each laid out, what it says, and where it begins.
    pub(super) fn texts(
        &self,
    ) -> impl Iterator<Item = (&Flow, &str, (f32, f32))> {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Text(flow, plain, at) => Some((flow, &**plain, *at)),
                Item::Look(..) => None,
            })
    }

    /// Whether a drawn edge, and not words, lies along `y`.
    pub(super) fn boxed(&self, y: f32) -> bool {
        self.items
            .iter()
            .any(|item| match item {
                Item::Look(Look::Ring { .. } | Look::Fill { .. }, frame) => {
                    (frame.1 - y).abs() < 1.0
                        || (frame.1 + frame.3 - y).abs() < 1.0
                },
                Item::Look(..) | Item::Text(..) => false,
            })
    }
}

/// `applet` laid out `wide` pixels wide, its text `em` pixels to the em,
/// things being as `things` say.
pub(super) fn lay(
    applet: &Applet,
    things: &Things,
    (wide, em): (f32, f32),
) -> Laid {
    let mut setter = Setter {
        laid: Laid::default(),
        titles: Vec::new(),
        told: Vec::new(),
        count: 0,
        applet,
        things,
        em,
    };
    let seen = setter.seen(&applet.parts);
    setter.told = seen
        .iter()
        .filter_map(|part| match part {
            Part::Tells(control) => Some(*control),
            _ => None,
        })
        .collect();
    setter.titles = seen
        .iter()
        .filter_map(|part| match part {
            Part::Words(Voice::Title, words) => Some(&**words),
            _ => None,
        })
        .collect();
    let height = setter.stack(&applet.parts, (0.0, 0.0, wide));
    Laid {
        height,
        ..setter.laid
    }
}

impl Setter<'_> {
    /// How the thing `value` is of is now.
    fn now(&self, value: &Value) -> Option<Value> {
        self.applet
            .now(value, &|value| self.things.now(value))
    }

    /// Whether `part` shows.
    fn shows(&self, part: &Part) -> bool {
        let Part::While(values, _) = part else {
            return true;
        };
        self.applet
            .is(values, &|value| self.things.now(value))
    }

    /// Those of `parts` that show, each followed by what it holds.
    fn seen<'p>(&self, parts: &'p [Part]) -> Vec<&'p Part> {
        parts
            .iter()
            .filter(|part| self.shows(part))
            .flat_map(|part| {
                let within = self.seen(part.parts());
                iter::once(part).chain(within)
            })
            .collect()
    }

    /// Sets `parts` one below the other, those not shown taking no room: the
    /// foot of the last.
    fn stack(&mut self, parts: &[Part], (x, y, wide): Room) -> f32 {
        let em = self.em;
        let (_, foot) = parts.iter().fold(
            (None, y),
            |(above, foot): (Option<&Part>, f32), part| {
                let gap = above.map_or(0.0, |above| apart(above, part));
                let top = foot + gap * em;
                let end = self.part(part, (x, top, wide));
                match end > top {
                    true => (Some(part), end),
                    false => (above, foot),
                }
            },
        );
        foot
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
            Part::Control(control) => {
                let number = self.count;
                let foot = self.control(control, room);
                self.under((number, control), (x, foot, wide))
            },
            Part::Words(voice, words) => self.words((*voice, words), room),
            Part::Text(blocks) if self.asked(blocks) => y,
            Part::Text(blocks) => self.text(blocks, room),
            Part::Card(parts) => {
                let inset = INSET * self.em;
                let within = (x + inset, y + inset, wide - 2.0 * inset);
                let foot = self.stack(parts, within) + inset;
                let frame = (x, y, wide, foot - y);
                self.boxed(frame, LINE_DEFAULT, STROKE_DEFAULT);
                foot
            },
            Part::Row(parts) => self.row(parts, room),
            Part::Tells(number) => {
                let applet = self.applet;
                let controls = applet.controls();
                let of = controls.get(usize::from(*number));
                of.map_or(y, |control| self.tell(control, room))
            },
            Part::Rule => {
                let line = (x, y, wide, STROKE_DEFAULT);
                self.put(Look::fill(LINE_DEFAULT, 0.0), line);
                y + STROKE_DEFAULT
            },
        }
    }

    /// Whether `blocks` are what a job in the bubble asks: servers once set
    /// that under its control, which tells it by itself.
    fn asked(&self, blocks: &[Block]) -> bool {
        let said = blocks.first().and_then(quoted);
        self.applet
            .controls()
            .into_iter()
            .flat_map(jobs)
            .any(|(_, job)| said == Some(&*job.words))
    }

    /// Sets `blocks` as the text of an answer.
    fn text(&mut self, blocks: &[Block], (x, y, wide): Room) -> f32 {
        let flow = flow(blocks, wide, self.em);
        let foot = y + flow.height;
        let plain = blocks
            .iter()
            .map(Block::plain)
            .collect();
        self.laid
            .items
            .push(Item::Text(flow, plain, (x, y)));
        foot
    }

    /// Sets words in the voice they are said in.
    fn words(
        &mut self,
        (voice, words): (Voice, &str),
        (x, y, wide): Room,
    ) -> f32 {
        let (kind, tone) = self.voice(voice);
        let tall = LINE * kind.size;
        let lines = wrap(words, kind, wide as i32, usize::MAX);
        (0..)
            .zip(&lines)
            .for_each(|(n, line)| {
                let look = Look::label(line, kind, tone, Align::Start);
                let own = span(line, kind) + 1.0;
                self.put(look, (x, y + n as f32 * tall, own, tall));
            });
        y + lines.len() as f32 * tall
    }

    /// The type of `voice`, and its grey.
    fn voice(&self, voice: Voice) -> (Type, u8) {
        let em = self.em;
        match voice {
            Voice::Caption => (Type::new(FINE * em, REGULAR), TEXT_SECONDARY),
            Voice::Title => (Type::new(em, STRONG), TEXT_PRIMARY),
        }
    }

    /// Sets `parts` side by side: controls as wide as they are, and words
    /// and all else in the room they leave, in columns alike. Controls alone
    /// go on as many lines as they take, unless several tell what they
    /// change, each in a column of its own.
    fn row(&mut self, parts: &[Part], (x, y, wide): Room) -> f32 {
        let em = self.em;
        let gap = ASIDE * em;
        let owns: Vec<Option<f32>> = parts
            .iter()
            .enumerate()
            .map(|(n, part)| match self.shows(part) {
                true => self.own(part, n == 0, wide),
                false => Some(-gap),
            })
            .collect();
        let fills = owns
            .iter()
            .filter(|own| own.is_none())
            .count();
        let first = self.count;
        let small: Vec<(u16, &Control)> = parts
            .iter()
            .scan(first, |next, part| {
                let number = *next;
                *next += part.controls().len() as u16;
                Some((number, part))
            })
            .zip(&owns)
            .filter_map(|((number, part), own)| match (part, own) {
                (Part::Control(control), Some(_)) => Some((number, control)),
                _ => None,
            })
            .collect();
        let telling = small
            .iter()
            .filter(|control| self.telling(**control))
            .count();
        let foot = if fills == 0 && telling < 2 {
            let between = -BETWEEN * em;
            let wides = owns
                .iter()
                .flatten()
                .map(|own| if *own < 0.0 { between } else { *own });
            let sizes = (BUTTON * em, BETWEEN * em);
            let (frames, end) = beside(wides, sizes, (x, y, wide));
            parts.iter().zip(frames).for_each(
                |(part, (left, top, own, tall))| {
                    let (laid, foot) = self.set(part, (left, top, own));
                    self.add(laid, (tall - (foot - top)) / 2.0);
                },
            );
            end
        } else {
            let count = parts.len().max(1) as f32;
            let rest = wide - gap * (count - 1.0);
            let taken: f32 = owns.iter().flatten().sum();
            let each = match fills {
                0 => rest / count,
                fills => (rest - taken) / fills as f32,
            };
            if fills > 0 && each < ROOM * em {
                return self.stack(parts, (x, y, wide));
            }
            if fills == 0 {
                return self.columns(parts, (x, y, wide), each);
            }
            let wides: Vec<f32> = owns
                .iter()
                .map(|own| own.unwrap_or(each))
                .collect();
            self.line(parts, &wides, (x, y))
        };
        small
            .into_iter()
            .fold(foot, |foot, control| {
                self.under(control, (x, foot, wide))
            })
    }

    /// Sets `parts` in columns `each` wide: the foot of the tallest.
    fn columns(&mut self, parts: &[Part], (x, y, _): Room, each: f32) -> f32 {
        let step = each + ASIDE * self.em;
        (0..)
            .zip(parts)
            .map(|(n, part)| self.part(part, (x + n as f32 * step, y, each)))
            .fold(y, f32::max)
    }

    /// Sets `parts` as wide as `wides` says from `x` on, at one another's
    /// middle if they are not tall: the foot of the tallest.
    fn line(
        &mut self,
        parts: &[Part],
        wides: &[f32],
        (x, y): (f32, f32),
    ) -> f32 {
        let gap = ASIDE * self.em;
        let lefts = wides.iter().scan(x, |left, own| {
            let at = *left;
            *left += own + gap;
            Some(at)
        });
        let set: Vec<(Laid, f32)> = parts
            .iter()
            .zip(wides)
            .zip(lefts)
            .map(|((part, own), left)| self.set(part, (left, y, *own)))
            .collect();
        let foot = set
            .iter()
            .map(|(_, foot)| *foot)
            .fold(y, f32::max);
        let middle = foot - y <= TALL * self.em;
        set.into_iter()
            .for_each(|(laid, own)| {
                let down = if middle { (foot - own) / 2.0 } else { 0.0 };
                self.add(laid, down);
            });
        foot
    }

    /// How wide `part` is by itself, in a row `wide` pixels wide, if it is
    /// not one to fill what room there is: a control that needs no more, and
    /// words that are few and not the `first` of the row.
    fn own(&self, part: &Part, first: bool, wide: f32) -> Option<f32> {
        let em = self.em;
        let control = match part {
            Part::Control(control) => control,
            Part::Words(voice, words) if !first => {
                let own = span(words, self.voice(*voice).0) + 2.0;
                return Some(own).filter(|own| *own <= PART * wide);
            },
            _ => return None,
        };
        let bare = control.label.is_empty();
        match control.look {
            Shown::Button | Shown::Filled => {
                let labels = control
                    .states
                    .iter()
                    .map(|state| span(&state.label, Type::new(em, REGULAR)));
                Some(labels.fold(0.0, f32::max) + PAD * em)
            },
            Shown::Switch if bare => Some(SWITCH.0 * em),
            Shown::Check if bare => Some(BOX * em),
            Shown::Choice if bare => Some(self.across(control)),
            _ => None,
        }
        .filter(|own| *own <= wide)
    }

    /// How wide each option of `control` is.
    fn options(&self, control: &Control) -> Vec<f32> {
        let chosen = control.chosen(&|value| self.now(value));
        control
            .states
            .iter()
            .enumerate()
            .map(|(n, state)| {
                let kind = Type::new(self.em, weight(chosen == Some(n)));
                span(&state.label, kind) + ROUND * self.em
            })
            .collect()
    }

    /// How wide the options of `control` are side by side.
    fn across(&self, control: &Control) -> f32 {
        let wides = self.options(control);
        let gaps = wides.len().saturating_sub(1) as f32;
        wides.iter().sum::<f32>() + gaps * BETWEEN * self.em
    }

    /// Sets `part` in `room`, by itself: what that lays out, and its foot. A
    /// button fills the room, and what a control changes is left untold.
    fn set(&mut self, part: &Part, room: Room) -> (Laid, f32) {
        let before = mem::take(&mut self.laid);
        let (x, y, wide) = room;
        let foot = match part {
            Part::Control(control)
                if matches!(control.look, Shown::Button | Shown::Filled) =>
            {
                let (number, face) = (self.number(), self.face(control));
                let tall = BUTTON * self.em;
                self.button(&face, number, (x, y, wide, tall));
                y + tall
            },
            Part::Control(control)
                if self
                    .own(part, true, wide)
                    .is_some() =>
            {
                self.control(control, room)
            },
            _ => self.part(part, room),
        };
        (mem::replace(&mut self.laid, before), foot)
    }

    /// Adds `laid`, `down` pixels lower.
    fn add(&mut self, laid: Laid, down: f32) {
        let lower = |(x, y, wide, tall): Frame| (x, y + down, wide, tall);
        let items = laid
            .items
            .into_iter()
            .map(|item| match item {
                Item::Text(flow, plain, (x, y)) => {
                    Item::Text(flow, plain, (x, y + down))
                },
                Item::Look(look, frame) => Item::Look(look, lower(frame)),
            });
        self.laid.items.extend(items);
        let spots = laid
            .spots
            .into_iter()
            .map(|(frame, choice)| (lower(frame), choice));
        self.laid.spots.extend(spots);
    }

    /// The number of the control being set.
    fn number(&mut self) -> u16 {
        self.count += 1;
        self.count - 1
    }

    /// Sets `control`: its foot.
    fn control(&mut self, control: &Control, room: Room) -> f32 {
        let number = self.number();
        match control.look {
            Shown::Switch | Shown::Check => self.toggle(control, number, room),
            Shown::Choice => self.choice(control, number, room),
            Shown::Slider => self.slider(control, number, room),
            Shown::Radio => self.radio(control, number, room),
            Shown::Button | Shown::Filled => {
                let (x, y, wide) = room;
                let face = self.face(control);
                let foot = self.done(control, &face, room);
                let own = span(&face.0, Type::new(self.em, REGULAR));
                let own = (own + PAD * self.em).min(wide);
                let tall = BUTTON * self.em;
                self.button(&face, number, (x, y, own, tall));
                foot.max(y + tall)
            },
        }
    }

    /// What `control` changes that it does not show already.
    fn changes(&self, control: &Control) -> Vec<Told> {
        let mut told = control.told(&|value| self.now(value));
        told.retain(|told| !echoed(control, &self.titles, told));
        told
    }

    /// Whether `control`, of this number, tells under it what it changes.
    fn telling(&self, (number, control): (u16, &Control)) -> bool {
        !self.told.contains(&number) && !self.changes(control).is_empty()
    }

    /// Tells what `control`, of this number, changes, if no other part does,
    /// under it, `y` being its foot: the new foot.
    fn under(
        &mut self,
        (number, control): (u16, &Control),
        (x, y, wide): Room,
    ) -> f32 {
        match self.telling((number, control)) {
            true => self.tell(control, (x, y + UNDER * self.em, wide)),
            false => y,
        }
    }

    /// Tells what `control` changes: the foot of that. Of a job also by which
    /// model it asks, where that is not the usual one or changes, and how
    /// what it asks begins, if that is new.
    fn tell(&mut self, control: &Control, (x, y, wide): Room) -> f32 {
        let gap = UNDER * self.em;
        let usual = self.usual();
        let asks = jobs(control)
            .into_iter()
            .filter_map(|(was, job)| {
                let (was, is) = (was.map(|was| was.params), job.params);
                (was.or(usual) != Some(is)).then(|| {
                    let was = was.map(|was| format!("{} {TO} ", was.label()));
                    let was = was.unwrap_or_default();
                    vec![(format!("{was}{}", is.label()), false)]
                })
            });
        let asks: Vec<Vec<Words>> = asks.collect();
        let foot = self
            .changes(control)
            .iter()
            .fold(y - gap, |foot, told| {
                let room = (x, foot + gap, wide);
                self.drawn(control, told, room)
                    .unwrap_or_else(|| {
                        let words = self.worded(control, told);
                        self.say(&words, room)
                    })
            });
        let foot = asks
            .into_iter()
            .fold(foot, |foot, words| {
                self.say(&words, (x, foot + gap, wide))
            });
        jobs(control)
            .into_iter()
            .filter(|(was, job)| was.is_none_or(|was| was.words != job.words))
            .fold(foot, |foot, (_, job)| {
                let begins = self.begins(&job.words, wide);
                self.text(&[begins], (x, foot + gap, wide))
            })
            .max(y)
    }

    /// Draws what `told`, of `control`, is of, if that is something to look
    /// at, and there is room: its foot.
    fn drawn(
        &mut self,
        control: &Control,
        told: &Told,
        (x, y, wide): Room,
    ) -> Option<f32> {
        let em = self.em;
        let small = small(told, (wide, em))?;
        let library = !told.pages.is_empty() && self.named(control, "library");
        let named = library || self.named(control, &told.name);
        let y = match (named, told.name.split(" \u{201c}").next()) {
            (false, Some(name)) => {
                let name = match told.pages.is_empty() {
                    true => told.name.clone(),
                    false => name.to_owned(),
                };
                self.say(&[(name, false)], (x, y, wide)) + UNDER * em
            },
            _ => y + (GAP - UNDER) * em,
        };
        small
            .looks
            .into_iter()
            .for_each(|(look, (left, top, wide, tall))| {
                self.put(look, (x + left, y + top, wide, tall));
            });
        Some(y + small.height)
    }

    /// The model the tablet asks anything by, and how hard that thinks, as
    /// far as is known.
    fn usual(&self) -> Option<Params> {
        let [effort, tier, _] = MANNERS.map(|of| self.now(&of));
        match (effort?, tier?) {
            (
                Value::Config(Piece::Effort(effort)),
                Value::Config(Piece::Tier(tier)),
            ) => Some(Params { effort, tier }),
            _ => None,
        }
    }

    /// What `control`, a button, reads, and the state a tap goes on to, if
    /// one does; it is filled if it is such a one, and has yet to be tapped.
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
        let last = goes.is_some_and(|to| to + 1 == control.states.len());
        (label, goes, last && control.look == Shown::Filled)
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
        let own = span(label, Type::new(em, REGULAR)) + (PAD + 0.8) * em;
        let did = control
            .states
            .last()
            .filter(|_| label == UNDO && own < wide)
            .map(|state| self.lines(&state.label, wide - own))
            .unwrap_or_default();
        let tall = did.len() as f32 * LINE * em;
        let top = y + ((BUTTON * em - tall) / 2.0).max(0.0);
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
                self.put(look, frame);
            },
            false => self.boxed(frame, line, STROKE_DEFAULT),
        }
        let kind = Type::new(self.em, if *filled { STRONG } else { REGULAR });
        self.put(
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
            true => self.put(Look::fill(line, round), frame),
            false => self.boxed(frame, line, STROKE_DEFAULT),
        }
        if on {
            let icon = Look::Icon {
                color: ICON_INVERSE,
                icon: Icon::Check,
            };
            self.put(icon, inner(frame, 0.2 * self.em));
        }
    }

    /// Draws a switch in `frame`, on or not.
    fn flip(&mut self, frame: Frame, (on, line): (bool, u8)) {
        let (x, y, wide, tall) = frame;
        let look = match on {
            true => Look::fill(line, tall / 2.0),
            false => Look::ring(line, STROKE_DEFAULT, tall / 2.0),
        };
        self.put(look, frame);
        let knob = tall - 0.5 * self.em;
        let gap = (tall - knob) / 2.0;
        let (left, color) = match on {
            true => (x + wide - gap - knob, PAPER),
            false => (x + gap, line),
        };
        self.put(Look::Disc { color }, (left, y + gap, knob, knob));
    }

    /// Sets `control` as its options side by side: at the right of its words
    /// if one line has room for both, or else under them, on as many lines
    /// as they take.
    fn choice(
        &mut self,
        control: &Control,
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let now = |value: &Value| self.now(value);
        let (chosen, open) = (control.chosen(&now), control.open(&now));
        let across = self.across(control);
        let name = span(&control.label, Type::new(em, REGULAR));
        let one =
            !control.label.is_empty() && name + ASIDE * em + across <= wide;
        let (x, y, wide) = match one {
            true => {
                let top = y + (CHIP - LINE) / 2.0 * em;
                let label = [control.label.clone()];
                self.write(&label, (x, top, wide - across), open);
                (x + wide - across, y, across + 1.0)
            },
            false => {
                let top = self.heading(control, open, (x, y, wide));
                (x, top, wide)
            },
        };
        let gaps = (CHIP * em, BETWEEN * em);
        let wides = self.options(control).into_iter();
        let (frames, end) = beside(wides, gaps, (x, y, wide));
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
                self.boxed(frame, line, stroke);
                let kind = Type::new(em, weight(is));
                let look = Look::label(&state.label, kind, tone, Align::Center);
                self.put(look, frame);
                self.spot(frame, number, (open && !is).then_some(n));
            });
        end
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
        let line = if open { LINE_STRONG } else { LINE_DEFAULT };
        let (left, gap) = ((BOX + 0.8) * em, 0.6 * em);
        let states = control.states.iter().enumerate();
        let foot = states.fold(y, |top, (n, state)| {
            let is = chosen == Some(n);
            let lines = self.lines(&state.label, wide - left);
            let tall = (lines.len() as f32 * LINE * em).max(BOX * em);
            let first = (BOX - LINE).max(0.0) / 2.0 * em;
            let words = (x + left, top + first, wide - left);
            self.write(&lines, words, open);
            let round = (x, top, BOX * em, BOX * em);
            self.put(
                Look::ring(line, STROKE_DEFAULT, BOX * em / 2.0),
                round,
            );
            if is {
                let dot = inner(round, 0.38 * em);
                self.put(Look::Disc { color: line }, dot);
            }
            let whole = (x, top - gap / 2.0, wide, tall + gap);
            self.spot(whole, number, (open && !is).then_some(n));
            top + tall + gap
        });
        foot - gap
    }

    /// Sets `control` as the stops of a track, the chosen one's words over
    /// its right end.
    fn slider(
        &mut self,
        control: &Control,
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let now = |value: &Value| self.now(value);
        let (chosen, open) = (control.chosen(&now), control.open(&now));
        let label = chosen
            .and_then(|chosen| control.states.get(chosen))
            .map(|state| state.label.clone())
            .unwrap_or_default();
        let strong = Type::new(em, STRONG);
        let tone = if open { TEXT_PRIMARY } else { TEXT_DISABLED };
        let head = (x, y, wide, LINE * em);
        self.put(
            Look::label(&label, strong, tone, Align::End),
            head,
        );
        let kind = Type::new(em, REGULAR);
        let name = Look::label(&control.label, kind, tone, Align::Start);
        let least = (wide - span(&label, strong) - em).max(0.0);
        self.put(name, (x, y, least, LINE * em));
        let y = y + LINE * em;
        let (knob, tall, thick) = (KNOB * em, TRACK * em, THICK * em);
        let mid = y + tall / 2.0;
        let gaps = control
            .states
            .len()
            .saturating_sub(1)
            .max(1) as f32;
        let step = (wide - knob) / gaps;
        let at = |n: usize| x + knob / 2.0 + n as f32 * step;
        let line = if open { LINE_STRONG } else { LINE_DEFAULT };
        let track = (at(0), mid - thick / 2.0, wide - knob, thick);
        self.put(Look::fill(line, 0.0), track);
        (0..control.states.len()).for_each(|n| {
            let is = chosen == Some(n);
            let size = if is { knob } else { knob * 0.42 };
            let dot = (at(n) - size / 2.0, mid - size / 2.0, size, size);
            self.put(Look::Disc { color: line }, dot);
            let reach = step.min(wide);
            let spot = (at(n) - reach / 2.0, y, reach, tall);
            self.spot(spot, number, (open && !is).then_some(n));
        });
        y + tall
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
        let lines = self.lines(&control.label, wide);
        self.write(&lines, (x, y, wide), open);
        y + (lines.len() as f32 * LINE + 0.45) * self.em
    }

    /// `words`, a control's, broken into lines `wide` pixels wide.
    fn lines(&self, words: &str, wide: f32) -> Vec<String> {
        wrap(
            words,
            Type::new(self.em, REGULAR),
            wide as i32,
            LINES,
        )
    }

    /// Writes `lines`, a control's words, greyed unless it is `open`.
    fn write(&mut self, lines: &[String], (x, y, wide): Room, open: bool) {
        let kind = Type::new(self.em, REGULAR);
        let tone = if open { TEXT_PRIMARY } else { TEXT_DISABLED };
        let tall = LINE * self.em;
        (0..)
            .zip(lines)
            .for_each(|(n, line)| {
                let look = Look::label(line, kind, tone, Align::Start);
                self.put(look, (x, y + n as f32 * tall, wide, tall));
            });
    }

    /// How `words`, which a scheduled job asks, begin: as much of them as a
    /// few lines `wide` pixels wide hold.
    fn begins(&self, words: &str, wide: f32) -> Block {
        let some: String = words
            .chars()
            .take(PLENTY)
            .collect();
        let some: Vec<&str> = some.split_whitespace().collect();
        let some = some.join(" ");
        let tall = |words: &str| flow(&[quote(words)], wide, self.em).height;
        let most = tall("\u{2026}") * (ASKED as f32 + 0.5);
        if words.len() <= PLENTY && tall(&some) <= most {
            return quote(&some);
        }
        let cut = |end: usize| {
            let head = &some[..end];
            let whole = head
                .rsplit_once(' ')
                .map_or(head, |(whole, _)| whole);
            format!("{whole}\u{2026}")
        };
        let ends: Vec<usize> = some
            .char_indices()
            .map(|(at, _)| at)
            .collect();
        let fit = ends.partition_point(|end| tall(&cut(*end)) <= most);
        quote(&cut(ends[fit.saturating_sub(1)]))
    }

    /// Whether a title, or the words of `control`, say `name` already.
    fn named(&self, control: &Control, name: &str) -> bool {
        let label = match &control.states[..] {
            [_, state] => &*state.label,
            _ => "",
        };
        [&*control.label, label]
            .iter()
            .chain(&self.titles)
            .any(|label| heard(label, name))
    }

    /// What `told`, of `control`, says, in words: the thing, unless that or a
    /// title names it and there is more to say; what is said of it; whether
    /// it was changed since; and the documents it is of.
    fn worded(&self, control: &Control, told: &Told) -> Vec<Words> {
        let says = stated(told);
        let bare = told
            .now
            .and_then(|now| told.says.get(now)?.as_deref())
            == Some("");
        let colon = match says.first() {
            Some((first, _)) if first != TO => ":",
            _ => "",
        };
        let name = (says.is_empty() || !self.named(control, &told.name))
            .then(|| (format!("{}{colon}", told.name), bare));
        let since = told
            .now
            .is_none()
            .then(|| ("· changed since".to_owned(), false));
        let titles: Vec<&str> = told
            .docs
            .iter()
            .filter_map(|doc| self.things.titles.get(doc))
            .map(String::as_str)
            .take(NAMED)
            .collect();
        let more = match told
            .docs
            .len()
            .saturating_sub(titles.len())
        {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let of = (!titles.is_empty() || !more.is_empty())
            .then(|| (format!("· {}{more}", titles.join("; ")), false));
        name.into_iter()
            .chain(says)
            .chain(since)
            .chain(of)
            .collect()
    }

    /// Writes `words` as a small grey text, those that stand out darker: its
    /// foot.
    fn say(&mut self, words: &[Words], (x, y, wide): Room) -> f32 {
        let size = FINE * self.em;
        let kind =
            |out: bool| Type::new(size, if out { STRONG } else { REGULAR });
        let (tall, space) = (LINE * size, 0.28 * size);
        let each: Vec<(&str, bool)> = words
            .iter()
            .flat_map(|(text, out)| {
                text.split_whitespace()
                    .map(|word| (word, *out))
            })
            .collect();
        let (_, top) =
            each.into_iter()
                .fold((x, y), |(left, top), (word, out)| {
                    let own = span(word, kind(out)).min(wide);
                    let fits = left == x || left + own <= x + wide;
                    let (left, top) = match fits {
                        true => (left, top),
                        false => (x, top + tall),
                    };
                    let tone = if out { TEXT_PRIMARY } else { TEXT_SECONDARY };
                    let look = Look::label(word, kind(out), tone, Align::Start);
                    self.put(look, (left, top, own + 1.0, tall));
                    (left + own + space, top)
                });
        top + tall
    }

    /// Adds a box in `frame`, its outline in grey `color`, `stroke` thick.
    fn boxed(&mut self, frame: Frame, color: u8, stroke: f32) {
        let round = CORNER * self.em;
        self.put(Look::ring(color, stroke, round), frame);
    }

    /// Has a tap in `frame` choose state `to` of control `number`, if there
    /// is one to choose.
    fn spot(&mut self, frame: Frame, number: u16, to: Option<usize>) {
        self.laid
            .spots
            .extend(to.map(|to| (frame, (number, to as u16))));
    }

    fn put(&mut self, look: Look, frame: Frame) {
        self.laid
            .items
            .push(Item::Look(look, frame));
    }
}

/// What `told` says of its thing, in words, how it is standing out: only what
/// it is of a new one, or from what to what; of more than two states each, or
/// only how it is if they are long.
fn stated(told: &Told) -> Vec<Words> {
    let is = |n: usize| told.now.is_none_or(|now| now == n);
    let says: Vec<Option<&str>> = told
        .says
        .iter()
        .map(Option::as_deref)
        .collect();
    let long: usize = says
        .iter()
        .flatten()
        .map(|says| says.len())
        .sum();
    let words = match says[..] {
        [says] => vec![(says.unwrap_or(told.lost), true)],
        [None, Some(new)] => vec![(new, is(1))],
        [Some(old), new] => {
            let new = new.unwrap_or(told.lost);
            vec![(old, is(0)), (TO, false), (new, is(1))]
        },
        _ if long == 0 => Vec::new(),
        _ => says
            .iter()
            .enumerate()
            .filter(|(n, _)| long <= SHORT || is(*n))
            .flat_map(|(n, says)| {
                let apart = long <= SHORT && n > 0;
                let says = (says.unwrap_or("None"), is(n));
                apart
                    .then_some(("/", false))
                    .into_iter()
                    .chain([says])
            })
            .collect(),
    };
    words
        .into_iter()
        .filter(|(word, _)| !word.is_empty())
        .map(|(word, out)| (word.to_owned(), out))
        .collect()
}

/// Whether `label`, a control's, says already what `name` does: what the
/// person calls the thing, if they do.
fn heard(label: &str, name: &str) -> bool {
    let own = name
        .split(['\u{201c}', '\u{201d}'])
        .nth(1)
        .unwrap_or(name);
    label
        .to_lowercase()
        .contains(&own.to_lowercase())
}

/// Whether `control` shows all that `told` says already: its words, or one of
/// `titles`, are what that is of, and its options are what each makes of it.
fn echoed(control: &Control, titles: &[&str], told: &Told) -> bool {
    let options = matches!(control.look, Shown::Choice | Shown::Radio);
    let labels = control
        .states
        .iter()
        .map(|state| Some(&*state.label));
    options
        && told.docs.is_empty()
        && (told.name == control.label || titles.contains(&&*told.name))
        && told
            .says
            .iter()
            .map(Option::as_deref)
            .eq(labels)
}

/// How far apart in ems a part is from the one `above` it: close if either
/// says more of the other.
fn apart(above: &Part, below: &Part) -> f32 {
    match (above, below) {
        (Part::Rule, _) => GAP,
        (_, Part::Words(Voice::Caption, _) | Part::Tells(_))
        | (Part::Words(..), _) => UNDER,
        _ => GAP,
    }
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

/// `words` as a quote.
fn quote(words: &str) -> Block {
    let words = Inline::Text(words.to_owned());
    Block::Quote(vec![Block::Para(vec![words])])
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

/// The weight of words that stand out, or not.
pub(super) fn weight(out: bool) -> f32 {
    if out { STRONG } else { REGULAR }
}

/// Where boxes as wide as `wides` say stand beside one another in the room
/// there is, `tall` and `gap` apart, on as many lines as they take, and where
/// the last line ends. None is wider than the room.
pub(super) fn beside(
    wides: impl Iterator<Item = f32>,
    (tall, gap): (f32, f32),
    (x, y, wide): Room,
) -> (Vec<Frame>, f32) {
    let next = |at: &mut (f32, f32), own: f32| {
        let own = own.min(wide);
        if at.0 > x && at.0 + own > x + wide + SLACK {
            *at = (x, at.1 + tall + gap);
        }
        let frame = (at.0, at.1, own, tall);
        at.0 += own + gap;
        Some(frame)
    };
    let frames: Vec<Frame> = wides.scan((x, y), next).collect();
    let top = frames
        .last()
        .map_or(y, |frame| frame.1);
    (frames, top + tall)
}

/// How wide `text` is in `kind`.
fn span(text: &str, kind: Type) -> f32 {
    measure(text, kind) as f32
}

/// `frame`, `by` smaller on every side.
pub(super) fn inner((x, y, wide, tall): Frame, by: f32) -> Frame {
    (x + by, y + by, wide - 2.0 * by, tall - 2.0 * by)
}

#[cfg(test)]
pub(super) mod test {
    use super::*;

    use stepanova_core::applet::State;
    use stepanova_core::entry::Fact;
    use stepanova_core::hash::DeviceID;
    use stepanova_core::meta::Root;
    use stepanova_core::panels::standard;
    use stepanova_core::profile::Docked;
    use stepanova_core::profile::Size;
    use stepanova_core::routine::DAILY;
    use stepanova_core::shelves::PAGES;
    use stepanova_core::shelves::Page;
    use stepanova_core::shelves::Section;
    use stepanova_core::shelves::Shelves;
    use stepanova_core::shelves::Split;

    const WIDE: f32 = 800.0;
    const EM: f32 = 30.0;

    pub(in crate::canvas) fn doc(n: u8) -> DocID {
        DocID::new([n; 16])
    }

    pub(in crate::canvas) fn tag(n: u8, has: bool) -> Value {
        Value::Entry(doc(n), Fact::Tag("Rivers".into(), has))
    }

    pub(in crate::canvas) fn sized(size: Size) -> Value {
        Value::Config(Piece::Answers(size))
    }

    /// A control called "Control", its states called by their numbers.
    pub(in crate::canvas) fn control(
        look: Shown,
        states: Vec<Vec<Value>>,
    ) -> Control {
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

    pub(in crate::canvas) fn words(text: &str) -> Part {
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

    fn choices(laid: &Laid) -> Vec<Choice> {
        laid.spots
            .iter()
            .map(|(_, choice)| *choice)
            .collect()
    }

    #[test]
    fn a_control_tells_all_it_changes_and_how_that_is() {
        let states = [false, true].map(|has| {
            let size = if has { Size::Large } else { Size::Medium };
            vec![tag(2, has), sized(size)]
        });
        let button = control(Shown::Button, states.into());
        let shown = laid(vec![Part::Control(button)], &things());
        assert_eq!(choices(&shown), [(0, 1)], "makes the change");
        let told = joined(&shown);
        assert!(
            told.contains(
                "Tag “Rivers” · On Lakes Text of answers: Medium → Large"
            ),
            "{told}"
        );
        let dark: Vec<String> = read(&shown)
            .into_iter()
            .skip(1)
            .filter(|(_, color)| *color == TEXT_PRIMARY)
            .map(|(text, _)| text)
            .collect();
        assert_eq!(dark, ["Medium"], "what is so now");
        let foot = shown
            .items
            .iter()
            .map(|item| match item {
                Item::Look(_, (_, y, _, tall)) => y + tall,
                Item::Text(flow, _, (_, y)) => y + flow.height,
            })
            .fold(0.0, f32::max);
        assert_eq!(foot, shown.height, "all of it has room");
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
            control(Shown::Slider, sizes.to_vec()),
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
    fn a_button_says_what_it_would_undo_and_what_was_changed_since() {
        let button = |sizes: [Size; 2]| {
            let mut button = control(
                Shown::Button,
                sizes
                    .map(|is| vec![sized(is)])
                    .into(),
            );
            button.states[0].label = UNDO.into();
            button.states[1].label = "Easier to read".into();
            let shown = laid(vec![Part::Control(button)], &things());
            let foot = shown
                .items
                .iter()
                .map(|item| match item {
                    Item::Look(_, (_, y, _, tall)) => y + tall,
                    Item::Text(flow, _, (_, y)) => y + flow.height,
                })
                .fold(0.0, f32::max);
            assert_eq!(foot, shown.height);
            joined(&shown)
        };
        let told = "Text of answers: Medium → Large";
        assert_eq!(
            button([Size::Medium, Size::Large]),
            format!("Easier to read {told}")
        );
        let told = "Text of answers: Small → Medium";
        assert_eq!(
            button([Size::Small, Size::Medium]),
            format!("Easier to read Undo {told}")
        );
        assert_eq!(
            button([Size::Small, Size::Large]),
            "Easier to read Text of answers: Medium · changed since"
        );
    }

    #[test]
    fn a_choice_of_many_words_tells_only_how_it_is() {
        let says = ["The first", "The second", "The third"].map(|which| {
            let title = format!("{which} of the many titles it could have");
            vec![Value::Entry(doc(1), Fact::Title(title))]
        });
        let things = Things {
            values: says[1].clone(),
            ..Things::default()
        };
        let choice = control(Shown::Choice, says.into());
        let shown = joined(&laid(vec![Part::Control(choice)], &things));
        assert!(
            shown.contains("The second of the many")
                && !shown.contains("The first"),
            "{shown}"
        );
    }

    #[test]
    fn a_choice_offers_every_state_but_the_one_that_is_so() {
        let sizes = [Size::Small, Size::Medium, Size::Large];
        let states = sizes.map(|is| vec![sized(is)]);
        [Shown::Choice, Shown::Slider]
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
    fn a_choice_that_says_what_it_changes_does_not_say_it_twice() {
        let named = |labels: [&str; 3]| {
            let sizes = [Size::Small, Size::Medium, Size::Large];
            let states = sizes.map(|is| vec![sized(is)]);
            let mut choice = control(Shown::Choice, states.into());
            choice.label = "Text of answers".into();
            choice
                .states
                .iter_mut()
                .zip(labels)
                .for_each(|(state, label)| state.label = label.into());
            let shown = laid(vec![Part::Control(choice)], &things());
            joined(&shown)
        };
        let plain = named(["Small", "Medium", "Large"]);
        assert_eq!(plain, "Text of answers Small Medium Large");
        let other = named(["Large", "Medium", "Small"]);
        assert!(
            other.ends_with("Large Medium Small Small / Medium / Large"),
            "words that say something else: {other}"
        );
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

    #[test]
    fn many_documents_changed_alike_are_told_once() {
        let titles: BTreeMap<DocID, String> = (1..=9)
            .map(|n| (doc(n), format!("Part {n}")))
            .collect();
        let things = Things {
            values: (1..=9)
                .map(|n| tag(n, false))
                .collect(),
            titles,
        };
        let states = [false, true].map(|has| {
            (1..=9)
                .map(|n| tag(n, has))
                .collect()
        });
        let control = control(Shown::Check, states.into());
        let shown = laid(vec![Part::Control(control)], &things);
        let told = joined(&shown);
        assert_eq!(told.matches("Tag").count(), 1, "{told}");
        assert!(
            told.ends_with("Part 5; Part 6 and 3 more"),
            "{told}"
        );
    }

    fn job(words: &str) -> Value {
        let job = Routine {
            on: Some(DeviceID::new([4; 16])),
            params: Params::default(),
            title: "Rivers".into(),
            words: words.into(),
            times: vec![420],
            session: doc(1),
            days: DAILY,
            id: 1,
        };
        Value::Config(Piece::Routine(1, Some(job)))
    }

    #[test]
    fn a_new_thing_is_told_by_what_it_is_and_one_that_goes_as_removed() {
        let none = Value::Config(Piece::Routine(1, None));
        let told = |label: &str, [was, is]: [&Value; 2]| {
            let states = [was, is].map(|value| vec![value.clone()]);
            let mut button = control(Shown::Switch, states.into());
            button.label = label.into();
            let things = Things {
                values: vec![was.clone()],
                ..Things::default()
            };
            let shown = laid(vec![Part::Control(button)], &things);
            let told = joined(&shown);
            told.trim_start_matches(label)
                .trim()
                .to_owned()
        };
        let job = job("News?");
        [
            ("Daily rivers", [&none, &job], "Every day, 07:00"),
            (
                "News",
                [&none, &job],
                "Job “Rivers”: Every day, 07:00",
            ),
            (
                "Rivers",
                [&job, &none],
                "Every day, 07:00 → Removed",
            ),
            (
                "Tag it",
                [&tag(1, true), &tag(1, false)],
                "→ Removed",
            ),
        ]
        .into_iter()
        .for_each(|(label, states, says)| {
            let told = told(label, states);
            assert!(
                told.starts_with(says) || told.contains(says),
                "{told}"
            );
            assert!(!told.contains("None"), "{told}");
        });
    }

    #[test]
    fn of_what_a_job_asks_a_bubble_shows_three_lines() {
        let none = Value::Config(Piece::Routine(1, None));
        let shown = |asks: &str, more: Option<&str>| {
            let states = [none.clone(), job(asks)].map(|value| vec![value]);
            let switch = Part::Control(control(Shown::Switch, states.into()));
            let things = Things {
                values: vec![none.clone()],
                ..Things::default()
            };
            let more = more.map(|more| Part::Text(vec![quote(more)]));
            let parts = iter::once(switch)
                .chain(more)
                .collect();
            let shown = laid(parts, &things);
            shown
                .texts()
                .map(|(flow, plain, _)| (plain.to_owned(), flow.height))
                .collect::<Vec<(String, f32)>>()
        };
        let long = "What is new in the study of rivers? ".repeat(3_000);
        let (_, line) = shown("?", None)[0];
        let (words, tall) = &shown(&long, None)[0];
        assert_eq!((tall / line).round(), 3.0, "{words}");
        let head = words
            .trim_end()
            .trim_end_matches('…');
        assert!(head.len() < words.trim_end().len(), "{words}");
        assert!(
            long.starts_with(head) && head.len() > 60,
            "{words}"
        );
        assert!(
            long[head.len()..].starts_with(' '),
            "a whole word"
        );
        assert_eq!(
            shown("News?\n\nNow.", None)[0]
                .0
                .trim_end(),
            "News? Now."
        );
        let (one, _) = &shown(&"a".repeat(3_000), None)[0];
        assert!(one.contains('…') && one.len() < 1_000, "{one}");
        let old = shown("News?", Some("News?"));
        assert_eq!(
            old.len(),
            1,
            "a server that wrote them too: {old:?}"
        );
        let other = shown("News?", Some("What?"));
        assert_eq!(
            other.len(),
            2,
            "what the agent quotes stays: {other:?}"
        );
    }

    fn title(words: &str) -> Part {
        Part::Words(Voice::Title, words.into())
    }

    /// A button that has the text of answers be large, or `other`.
    fn large(look: Shown) -> Control {
        let mut button = control(
            look,
            [Size::Medium, Size::Large]
                .map(|is| vec![sized(is)])
                .into(),
        );
        button.label = String::new();
        button.states[0].label = UNDO.into();
        button.states[1].label = "Use".into();
        button
    }

    /// Where the label that begins with `words` is.
    fn place(laid: &Laid, words: &str) -> Frame {
        laid.items
            .iter()
            .find_map(|item| match item {
                Item::Look(Look::Label { text, .. }, frame) => text
                    .starts_with(words)
                    .then_some(*frame),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {words}"))
    }

    #[test]
    fn a_title_and_a_button_stand_in_line_at_both_ends() {
        let row = |words: &str| {
            let button = Part::Control(large(Shown::Button));
            let row = Part::Row(vec![title(words), button]);
            laid(vec![row], &things())
        };
        let middle = |(_, y, _, tall): Frame| y + tall / 2.0;
        let shown = row("Easier to read");
        let (name, (button, _)) = (place(&shown, "Easier"), shown.spots[0]);
        assert_eq!(name.0, 0.0);
        assert!(
            (button.0 + button.2 - WIDE).abs() < 0.1,
            "{button:?}"
        );
        assert!((middle(name) - middle(button)).abs() < 0.1);
        let told = place(&shown, "Text");
        assert!(
            told.0 == 0.0 && told.1 > button.1,
            "under both: {told:?}"
        );
        let many = row(&"many words ".repeat(60));
        assert_eq!(
            many.spots[0].0.1, 0.0,
            "at the top of what is tall"
        );
        let narrow = Part::Row(vec![title("Large"), title(&"a ".repeat(9))]);
        let hidden = Part::While(vec![Value::Own(0, 1)], vec![narrow]);
        let row = Part::Row(vec![
            title("Large"),
            hidden,
            Part::Control(large(Shown::Button)),
        ]);
        let shown = laid(vec![row], &things());
        let (x, _, wide, _) = shown.spots[0].0;
        assert!(
            (x + wide - WIDE).abs() < 0.1,
            "what is hidden takes none"
        );
    }

    #[test]
    fn what_a_control_changes_is_told_once_and_where_the_bubble_has_it() {
        let button = || Part::Control(large(Shown::Button));
        let count = |parts: Vec<Part>| {
            let shown = laid(parts, &things());
            let told = joined(&shown);
            assert!(told.contains("Medium → Large"), "{told}");
            (
                told.matches('→').count(),
                place(&shown, "Medium").1,
            )
        };
        let (under, below) = count(vec![button()]);
        let (own, above) = count(vec![Part::Tells(0), button()]);
        assert_eq!((under, own), (1, 1));
        assert!(above < below, "over it");
        let hidden = Part::While(vec![Value::Own(0, 1)], vec![Part::Tells(0)]);
        assert_eq!(
            count(vec![button(), hidden]).0,
            1,
            "under it still"
        );
        let titled = laid(
            vec![title("Text of answers"), button()],
            &things(),
        );
        let told = joined(&titled);
        assert_eq!(
            told.matches("Text of answers")
                .count(),
            1,
            "{told}"
        );
        let nothing = laid(vec![Part::Tells(9)], &things());
        assert_eq!((nothing.height, nothing.items.len()), (0.0, 0));
    }

    #[test]
    fn a_card_holds_its_parts_and_a_line_goes_across() {
        let parts = vec![
            title("Text of answers"),
            Part::Rule,
            Part::Control(large(Shown::Filled)),
        ];
        let shown = laid(vec![Part::Card(parts)], &things());
        let within = |(x, y, wide, tall): Frame, by: f32| {
            x >= by
                && y >= by
                && x + wide <= WIDE - by + 1.0
                && y + tall <= shown.height - by + 1.0
        };
        let (card, rest): (Vec<Frame>, Vec<Frame>) = shown
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Look(_, frame) => Some(*frame),
                Item::Text(..) => None,
            })
            .partition(|frame| frame.2 == WIDE);
        assert_eq!(card, [(0.0, 0.0, WIDE, shown.height)]);
        assert!(
            rest.iter()
                .all(|frame| within(*frame, INSET * EM))
        );
        assert!(rest.len() > 4, "{rest:?}");
    }

    #[test]
    fn a_filled_button_is_plain_once_it_did_what_it_does() {
        let full = |now: Size| {
            let things = Things {
                values: vec![sized(now)],
                ..Things::default()
            };
            let filled = Part::Control(large(Shown::Filled));
            let shown = laid(vec![filled], &things);
            shown
                .items
                .iter()
                .any(|item| matches!(item, Item::Look(Look::Fill { .. }, _)))
        };
        assert!(full(Size::Medium) && !full(Size::Large));
        assert!(!full(Size::Small), "nor once it does nothing");
    }

    #[test]
    fn options_stand_beside_their_name_or_one_below_the_other() {
        let sizes = [Size::Small, Size::Medium, Size::Large];
        let shown = |look: Shown, label: &str| {
            let mut choice = control(
                look,
                sizes
                    .map(|is| vec![sized(is)])
                    .into(),
            );
            choice.label = label.into();
            laid(vec![Part::Control(choice)], &things())
        };
        let short = shown(Shown::Choice, "Size");
        let (x, y, wide, _) = short.spots[1].0;
        assert!((x + wide - WIDE).abs() < 1.5, "{x} {wide}");
        assert_eq!(y, 0.0, "in one line");
        let mut clock = control(
            Shown::Choice,
            sizes
                .map(|is| vec![sized(is)])
                .into(),
        );
        clock.label = String::new();
        let row = Part::Row(vec![title("Clock"), Part::Control(clock)]);
        let tops: Vec<f32> = laid(vec![row], &things())
            .spots
            .iter()
            .map(|(frame, _)| frame.1)
            .collect();
        assert!(
            tops.iter()
                .all(|top| *top == tops[0]),
            "{tops:?}"
        );
        let long = shown(Shown::Choice, &"many words ".repeat(12));
        assert!(long.spots[0].0.1 > 0.0, "under them");
        let below = shown(Shown::Radio, "");
        assert_eq!(choices(&below), [(0, 0), (0, 2)]);
        let [(small, _), (large, _)] = below.spots[..] else {
            panic!("two to choose");
        };
        assert!(small.0 == large.0 && small.1 + small.3 < large.1 + 1.0);
    }

    /// How a control that has the library divided as each of `states` shows
    /// it, `now` being so.
    fn divided(look: Shown, states: &[Vec<Page>], now: usize) -> Laid {
        let value = |n: usize| Value::Config(Piece::Pages(states[n].clone()));
        let says = (0..states.len()).map(|n| vec![value(n)]);
        let things = Things {
            values: vec![value(now)],
            ..Things::default()
        };
        let control = Part::Control(control(look, says.collect()));
        laid(vec![control], &things)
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
        let all = Page::Upright(section("All", false));
        let both = Page::Each(split(true), split(false));
        let states = [vec![all.clone()], vec![all.clone(), both]];
        let shown = divided(Shown::Button, &states, 0);
        let told = joined(&shown);
        assert!(
            !told.contains("All") && !told.contains(TO),
            "{told}"
        );
        assert_eq!(
            told.matches("Rivers").count(),
            2,
            "both ways: {told}"
        );
        let large: Vec<Frame> = shown
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Look(Look::Ring { .. }, frame) => Some(*frame),
                _ => None,
            })
            .filter(|frame| frame.3 > 5.0 * EM)
            .collect();
        let [upright, aslant] = large[..] else {
            panic!("a page each way: {large:?}");
        };
        assert!(upright.2 < upright.3 && aslant.2 > aslant.3);
        let lakes = place(&shown, "Lakes");
        let part = (lakes.1 - upright.1) / upright.3;
        assert!(
            (0.25..0.32).contains(&part),
            "a quarter down: {part}"
        );
        assert!(shown.height >= upright.1 + upright.3);
        let turned = [
            states[1].clone(),
            vec![Page::Upright(split(true))],
        ];
        let told = joined(&divided(Shown::Button, &turned, 0));
        assert!(told.contains(TO), "from which to which: {told}");
        let many: Vec<Page> = (0..PAGES)
            .map(|n| Page::Upright(section(&format!("Page {n}"), true)))
            .collect();
        let told = joined(&divided(Shown::Button, &[many, vec![all]], 0));
        assert!(
            told.contains("·"),
            "in words, for want of room: {told}"
        );
    }

    #[test]
    fn of_many_ways_to_divide_the_library_the_chosen_one_is_drawn() {
        let ways = ["Rivers", "Lakes", "Seas"]
            .map(|title| vec![Page::Upright(section(title, false))]);
        let told = joined(&divided(Shown::Radio, &ways, 1));
        assert!(
            told.contains("Lakes") && !told.contains("Seas"),
            "{told}"
        );
    }

    #[test]
    fn panels_are_drawn_as_the_icons_on_them() {
        let preset = |items: Option<Vec<Vec<u16>>>| {
            let panels = items.map(|items| {
                (0..)
                    .zip(items)
                    .map(|(edge, items)| Docked {
                        place: None,
                        items,
                        edge,
                    })
                    .collect()
            });
            Value::Config(Piece::Layout(Root::Pdf, panels))
        };
        let shown = |is: Vec<Vec<u16>>| {
            let was = preset(None);
            let states = vec![vec![was.clone()], vec![preset(Some(is))]];
            let things = Things {
                values: vec![was],
                ..Things::default()
            };
            let control = Part::Control(control(Shown::Button, states));
            laid(vec![control], &things)
        };
        let icons = |shown: &Laid| {
            shown
                .items
                .iter()
                .filter(|item| matches!(item, Item::Look(Look::Icon { .. }, _)))
                .count()
        };
        let one = shown(vec![vec![1, 14, 13], vec![8]]);
        let two = shown(vec![vec![1, 14, 13], vec![8, 9]]);
        assert_eq!(icons(&two), icons(&one) + 1);
        let told = joined(&one);
        assert!(
            told.contains("PDF panels") && told.contains(TO),
            "{told}"
        );
        assert!(!told.contains("Undo"), "by its icon: {told}");
        let within = |item: &Item| match item {
            Item::Look(_, (x, _, wide, _)) => x + wide <= WIDE + 1.0,
            Item::Text(..) => true,
        };
        assert!(one.items.iter().all(within));
        let same: Vec<Vec<u16>> = standard(Root::Pdf)
            .into_iter()
            .rev()
            .map(|panel| panel.items)
            .rev()
            .collect();
        let moved = shown(same);
        assert_eq!(icons(&moved), 0, "in words, that they moved");
    }

    #[test]
    fn a_job_is_told_by_the_tablet_s_clock_and_its_usual_model() {
        let told = |clock: Clock, tier: Tier| {
            let states = [
                Value::Config(Piece::Routine(1, None)),
                job("News?"),
            ];
            let states = states.map(|value| vec![value]);
            let button = control(Shown::Button, states.into());
            let applet = holding(vec![Part::Control(button)]);
            let all = Things {
                values: vec![
                    Value::Config(Piece::Effort(Effort::Medium)),
                    Value::Config(Piece::Clock(clock)),
                    Value::Config(Piece::Tier(tier)),
                    Value::Config(Piece::Routine(1, None)),
                ],
                ..Things::default()
            };
            joined(&lay(&applet, &all.of(&applet), (WIDE, EM)))
        };
        let usual = told(Clock::Half, Tier::Balanced);
        assert!(usual.ends_with("7:00 AM"), "{usual}");
        let other = told(Clock::Full, Tier::Fast);
        assert!(
            other.ends_with("07:00 balanced · medium"),
            "{other}"
        );
    }
}
