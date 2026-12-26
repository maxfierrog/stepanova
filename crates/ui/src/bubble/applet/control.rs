//! # Control Module
//!
//! What there is to tap in an interactive bubble. A button stands at the end
//! of the line that says what it is for, dark while it offers something, and
//! outlined once all it does is take that back. Options to choose from are
//! drawn too, where what they make can be, and are then all there is to see:
//! they are what they would be called, unless other bubbles stand by. Else
//! they are chips, steps joined into one, or a list. Older bubbles have
//! switches and boxes to tick as well.

use stepanova_core::applet::Control;
use stepanova_core::applet::Look as Shown;
use stepanova_core::applet::Place;
use stepanova_core::applet::Sight;
use stepanova_core::applet::Told;
use stepanova_core::applet::UNDO;
use stepanova_core::applet::Value;
use stepanova_core::applet::View;

use crate::bubble::applet::ASIDE;
use crate::bubble::applet::Setter;
use crate::bubble::exhibit::Exhibit;
use crate::bubble::exhibit::side;
use crate::bubble::laid::CORNER;
use crate::bubble::laid::Frame;
use crate::bubble::laid::LINE;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::laid::Room;
use crate::bubble::laid::STRONG;
use crate::bubble::laid::beside;
use crate::bubble::laid::inner;
use crate::bubble::laid::span;
use crate::bubble::object::Object;
use crate::bubble::object::SLIM;
use crate::bubble::object::option;
use crate::bubble::shown::TILES;
use crate::bubble::shown::tiled;
use crate::bubble::shown::untold;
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
use crate::token::Type;
use crate::widget::wrap;

/* CONSTANTS */

/// The sizes below are in ems of the text, as an answer's are.
///
/// The gap between options drawn side by side.
const APART: f32 = 2.4;
/// How tall a button is, and how much wider than its words.
pub(super) const HIGH: f32 = 2.7;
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
/// The gap above what tells more of the part over it, and above options.
const UNDER: f32 = 0.7;
const CLEAR: f32 = 1.1;
/// How much more room pictures to choose from have under what they are of, so
/// that it stands off from them as they do not from what each is called.
const OVER: f32 = 0.9;
/// How large the words a bubble begins with are.
const HEAD: f32 = 1.12;
/// The dot before what an option drawn is called.
const DOT: f32 = 1.0;
/// How many lines the words of a control take at most.
const LINES: usize = 4;

/* TYPE ALIASES */

/// What a button reads, the state a tap goes on to, if one does, and whether
/// that is something it offers.
type Face = (String, Option<usize>, bool);

/* IMPLEMENTATIONS */

impl Setter<'_> {
    /// Sets `control`, of this number: its foot.
    pub(super) fn control(
        &mut self,
        control: &Control,
        number: u16,
        room: Room,
    ) -> f32 {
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

    /// Tells what `control`, of this number, changes, if no other part shows
    /// that, in sentences under it, `y` being its foot: the new foot.
    pub(super) fn under(
        &mut self,
        (number, control): (u16, &Control),
        (x, y, wide): Room,
    ) -> f32 {
        let told = untold(self.applet, self.things, (number, control));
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
        if let Some(told) = tiled(self.applet, self.things, control) {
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
        let one = |told: &Told, n| {
            option(told, n, (lit, rooms, self.things.kit(self.em)))
        };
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

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::applet::Part;
    use stepanova_core::applet::State;
    use stepanova_core::config::Part as Of;
    use stepanova_core::config::Piece;
    use stepanova_core::profile::Clock;
    use stepanova_core::profile::Size;

    use crate::bubble::applet::lay;
    use crate::bubble::applet::test::EM;
    use crate::bubble::applet::test::WIDE;
    use crate::bubble::applet::test::being;
    use crate::bubble::applet::test::centre;
    use crate::bubble::applet::test::choices;
    use crate::bubble::applet::test::control;
    use crate::bubble::applet::test::holding;
    use crate::bubble::applet::test::joined;
    use crate::bubble::applet::test::label;
    use crate::bubble::applet::test::laid;
    use crate::bubble::applet::test::large;
    use crate::bubble::applet::test::place;
    use crate::bubble::applet::test::read;
    use crate::bubble::applet::test::sized;
    use crate::bubble::applet::test::things;
    use crate::bubble::applet::test::titled;
    use crate::bubble::applet::test::view;
    use crate::bubble::laid::Item;
    use crate::bubble::laid::Laid;
    use crate::bubble::things::Things;
    use crate::token::TEXT_SECONDARY;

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
}
