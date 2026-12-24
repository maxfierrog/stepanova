//! # Applet Module
//!
//! An interactive bubble laid out: its text as an answer's is, and its controls
//! in the interface's own shapes, sized with the text. What a control would
//! change outside the bubble is told under it, in the tablet's words and not
//! the agent's, whose labels could mislead: every thing, from what to what,
//! and, darker, how it is; of many states that take many words, only how it is.
//! A thing changed since is told as such, and a control whose things all were
//! does nothing. A button that made its change offers to undo it, and says
//! beside that what it was. Positions are in the pixels of the answers' layout,
//! from the bubble's text corner; the session scales them with the view.

use std::collections::BTreeMap;

use stepanova_core::applet::Applet;
use stepanova_core::applet::Control;
use stepanova_core::applet::Look as Shown;
use stepanova_core::applet::Part;
use stepanova_core::applet::Told;
use stepanova_core::applet::UNDO;
use stepanova_core::applet::Value;
use stepanova_core::hash::DocID;
use stepanova_core::richtext::Block;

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
/// The gap between parts, one above the other and side by side.
const GAP: f32 = 1.1;
const ASIDE: f32 = 1.6;
/// How tall a button is, and how much wider than its words.
const BUTTON: f32 = 2.7;
const PAD: f32 = 2.4;
/// How tall an option is, the gap between two, and how much wider than its
/// words one is.
const CHIP: f32 = 2.4;
const BETWEEN: f32 = 0.5;
const ROUND: f32 = 1.8;
/// How tall a line of a control's words is.
const LINE: f32 = 1.45;
/// A switch, across and down.
const SWITCH: (f32, f32) = (3.0, 1.7);
/// A box to tick.
const BOX: f32 = 1.5;
/// The knob of a slider, how tall its row is, and how thick its track.
const KNOB: f32 = 1.3;
const TRACK: f32 = 2.4;
const THICK: f32 = 0.14;
/// How round corners are.
const CORNER: f32 = 0.4;
/// The gap above what a control changes, and the size of those words.
const UNDER: f32 = 0.55;
const FINE: f32 = 0.9;
/// The weights of words, and of those that stand out.
const REGULAR: f32 = 400.0;
const STRONG: f32 = 500.0;
/// How many lines the words of a control take at most.
const LINES: usize = 4;
/// How many characters what more than two states say takes at most, for all
/// of it to be told.
const SHORT: usize = 60;
/// How many of the documents a control changes alike are named.
const NAMED: usize = 6;

/* TYPE ALIASES */

/// A part of the layout: its left and top, and its size.
pub(super) type Frame = (f32, f32, f32, f32);

/// A state of a control, both by their numbers.
pub(crate) type Choice = (u16, u16);

/// What a button reads, and the state a tap goes on to, if one does.
type Face = (String, Option<usize>);

/// Words, and whether they stand out.
type Words = (String, bool);

/// Room to set something in: its left and top, and how wide it is.
type Room = (f32, f32, f32);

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

/// Lays out an applet: `count` controls of it are numbered so far.
struct Setter<'a> {
    applet: &'a Applet,
    things: &'a Things,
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

    /// Those of what `applet` is of.
    pub(super) fn of(&self, applet: &Applet) -> Things {
        let values = applet.values();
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
        count: 0,
        applet,
        things,
        em,
    };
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

    /// Sets `parts` one below the other, those not shown taking no room: the
    /// foot of the last.
    fn stack(&mut self, parts: &[Part], (x, y, wide): Room) -> f32 {
        let gap = GAP * self.em;
        parts
            .iter()
            .fold(None, |foot: Option<f32>, part| {
                let top = foot.map_or(y, |foot| foot + gap);
                let end = self.part(part, (x, top, wide));
                match end > top {
                    true => Some(end),
                    false => foot,
                }
            })
            .unwrap_or(y)
    }

    /// Sets `part`: its foot, or the top of its room if it is not shown.
    fn part(&mut self, part: &Part, room: Room) -> f32 {
        let (x, y, wide) = room;
        match part {
            Part::While(values, parts) => {
                let things = self.things;
                let is = self
                    .applet
                    .is(values, &|value| things.now(value));
                if is {
                    return self.stack(parts, room);
                }
                self.count += part.controls().len() as u16;
                y
            },
            Part::Control(control) => self.control(control, room),
            Part::Text(blocks) => {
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
            },
            Part::Row(parts) => self.row(parts, room),
        }
    }

    /// Sets `parts` side by side: buttons that change nothing outside the
    /// bubble as wide as their words, on as many lines as they take, and
    /// anything else in columns alike.
    fn row(&mut self, parts: &[Part], (x, y, wide): Room) -> f32 {
        let small: Option<Vec<&Control>> = parts
            .iter()
            .map(|part| match part {
                Part::Control(control)
                    if control.look == Shown::Button
                        && control
                            .told(&|value| self.now(value))
                            .is_empty() =>
                {
                    Some(control)
                },
                _ => None,
            })
            .collect();
        if let Some(buttons) = small {
            let faces = buttons
                .into_iter()
                .map(|control| (self.face(control), self.number()))
                .collect::<Vec<(Face, u16)>>();
            return self.buttons(&faces, (x, y, wide));
        }
        let gap = ASIDE * self.em;
        let count = parts.len().max(1) as f32;
        let each = (wide - gap * (count - 1.0)) / count;
        (0..)
            .zip(parts)
            .map(|(n, part)| {
                let left = x + n as f32 * (each + gap);
                self.part(part, (left, y, each))
            })
            .fold(y, f32::max)
    }

    /// The number of the control being set.
    fn number(&mut self) -> u16 {
        self.count += 1;
        self.count - 1
    }

    /// Sets `control`, and under it what it changes: its foot.
    fn control(&mut self, control: &Control, (x, y, wide): Room) -> f32 {
        let number = self.number();
        let room = (x, y, wide);
        let foot = match control.look {
            Shown::Switch | Shown::Check => self.toggle(control, number, room),
            Shown::Choice => self.choice(control, number, room),
            Shown::Slider => self.slider(control, number, room),
            Shown::Button => {
                let face = self.face(control);
                let foot = self.done(control, &face, room);
                foot.max(self.buttons(&[(face, number)], room))
            },
        };
        let told = control.told(&|value| self.now(value));
        told.iter()
            .filter(|told| !echoed(control, told))
            .fold(foot, |foot, told| {
                let top = foot + UNDER * self.em;
                let words = self.worded(told);
                self.say(&words, (x, top, wide))
            })
    }

    /// What `control`, a button, reads, and the state a tap goes on to, if
    /// one does.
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
        (label, goes)
    }

    /// Sets, beside where `control`, a button, stands in its room, what it
    /// did, if its `face` is to undo that: its foot.
    fn done(
        &mut self,
        control: &Control,
        (label, goes): &Face,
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

    /// Sets a button for each of `faces`, on as many lines as they take.
    fn buttons(&mut self, faces: &[(Face, u16)], room: Room) -> f32 {
        let em = self.em;
        let kind = Type::new(em, REGULAR);
        let wides = faces
            .iter()
            .map(|((label, _), _)| span(label, kind) + PAD * em);
        let (frames, end) = beside(wides, (BUTTON * em, BETWEEN * em), room);
        faces.iter().zip(frames).for_each(
            |(((label, goes), number), frame)| {
                let (line, tone) = match goes {
                    Some(_) => (LINE_STRONG, TEXT_PRIMARY),
                    None => (LINE_DEFAULT, TEXT_DISABLED),
                };
                self.boxed(frame, line, STROKE_DEFAULT);
                self.put(
                    Look::label(label, kind, tone, Align::Center),
                    frame,
                );
                self.spot(frame, *number, *goes);
            },
        );
        end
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

    /// Sets `control` as its options side by side, on as many lines as they
    /// take, under its words.
    fn choice(
        &mut self,
        control: &Control,
        number: u16,
        (x, y, wide): Room,
    ) -> f32 {
        let em = self.em;
        let now = |value: &Value| self.now(value);
        let (chosen, open) = (control.chosen(&now), control.open(&now));
        let y = self.heading(control, open, (x, y, wide));
        let kind = |n| match chosen == Some(n) {
            true => Type::new(em, STRONG),
            false => Type::new(em, REGULAR),
        };
        let states = control.states.iter().enumerate();
        let wides = states
            .clone()
            .map(|(n, state)| span(&state.label, kind(n)) + ROUND * em);
        let gaps = (CHIP * em, BETWEEN * em);
        let (frames, end) = beside(wides, gaps, (x, y, wide));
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
                let look =
                    Look::label(&state.label, kind(n), tone, Align::Center);
                self.put(look, frame);
                self.spot(frame, number, (open && !is).then_some(n));
            });
        end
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

    /// What `told` says, in words: the thing, from what to what it changes,
    /// how it is standing out, or only that if the rest is long; whether it
    /// was changed since; and the documents it is of.
    fn worded(&self, told: &Told) -> Vec<Words> {
        let two = told.says.len() == 2;
        let between = if two { "→" } else { "/" };
        let long: usize = told
            .says
            .iter()
            .map(String::len)
            .sum();
        let all = two || long <= SHORT;
        let is = |n: usize| told.now.is_none_or(|now| now == n);
        let says = told
            .says
            .iter()
            .enumerate()
            .filter(|(n, _)| all || is(*n))
            .flat_map(|(n, says)| {
                let apart = (all && n > 0).then(|| (between.to_owned(), false));
                apart
                    .into_iter()
                    .chain([(says.clone(), is(n))])
            });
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
        [(told.name.clone(), false)]
            .into_iter()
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

/// Whether `control` shows all that `told` says already: its words are what
/// that is of, and its options are what each makes of it.
fn echoed(control: &Control, told: &Told) -> bool {
    let options = matches!(control.look, Shown::Choice);
    let labels = control
        .states
        .iter()
        .map(|state| &state.label);
    options
        && told.docs.is_empty()
        && told.name == control.label
        && told.says.iter().eq(labels)
}

/// Where boxes as wide as `wides` say stand beside one another in the room
/// there is, `tall` and `gap` apart, on as many lines as they take, and where
/// the last line ends. None is wider than the room.
fn beside(
    wides: impl Iterator<Item = f32>,
    (tall, gap): (f32, f32),
    (x, y, wide): Room,
) -> (Vec<Frame>, f32) {
    let next = |at: &mut (f32, f32), own: f32| {
        let own = own.min(wide);
        if at.0 > x && at.0 + own > x + wide {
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
fn inner((x, y, wide, tall): Frame, by: f32) -> Frame {
    (x + by, y + by, wide - 2.0 * by, tall - 2.0 * by)
}

#[cfg(test)]
pub(super) mod test {
    use super::*;

    use stepanova_core::applet::State;
    use stepanova_core::config::Piece;
    use stepanova_core::entry::Fact;
    use stepanova_core::meta::Root;
    use stepanova_core::panels::standard;
    use stepanova_core::profile::Clock;
    use stepanova_core::profile::Preset;
    use stepanova_core::profile::Size;
    use stepanova_core::richtext::Inline;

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
            told.contains("No → Yes · On Lakes Text of answers Medium → Large"),
            "{told}"
        );
        let dark: Vec<String> = read(&shown)
            .into_iter()
            .skip(1)
            .filter(|(_, color)| *color == TEXT_PRIMARY)
            .map(|(text, _)| text)
            .collect();
        assert_eq!(dark, ["No", "Medium"], "what is so now");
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
        let told = "Text of answers Medium → Large";
        assert_eq!(
            button([Size::Medium, Size::Large]),
            format!("Easier to read {told}")
        );
        let told = "Text of answers Small → Medium";
        assert_eq!(
            button([Size::Small, Size::Medium]),
            format!("Easier to read Undo {told}")
        );
        assert_eq!(
            button([Size::Small, Size::Large]),
            "Easier to read Text of answers Medium · changed since"
        );
    }

    #[test]
    fn a_choice_of_many_words_tells_only_how_it_is() {
        let panels = [Root::Epub, Root::Pdf, Root::Session];
        let says = panels.map(|root| {
            vec![Value::Config(Piece::Preset(
                1,
                Some(Preset {
                    panels: standard(root),
                    name: "Mine".into(),
                    id: 1,
                }),
            ))]
        });
        let things = Things {
            values: says[1].clone(),
            ..Things::default()
        };
        let choice = control(Shown::Choice, says.into());
        let shown = joined(&laid(vec![Part::Control(choice)], &things));
        assert!(
            shown.ends_with(
                "2 Preset “Mine” Pen, Highlighter, Eraser, Paste and 12 more"
            ),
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
            other.ends_with("Text of answers Small / Medium / Large"),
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
        assert_eq!(told.matches('→').count(), 1, "{told}");
        assert!(
            told.ends_with("Part 5; Part 6 and 3 more"),
            "{told}"
        );
    }
}
