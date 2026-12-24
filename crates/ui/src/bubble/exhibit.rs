//! # Exhibit Module
//!
//! What an interactive bubble changes, seen: any of it, in any of its ways,
//! drawn as the thing itself or told in a sentence. What is so stands out, a
//! thing that would be is pale, and one that is not there yet is dashed. Of
//! documents it shows the titles, each with its tags, or as the library has
//! it; of a job its hours, its days, and how what it asks begins. All of this
//! is the tablet's own, so that a bubble can be trusted whatever else it
//! says. Where each stands is not for this module: it is asked for a view,
//! and draws that in the room it is given. For what a bubble leaves to the
//! tablet it also has an arrangement, written in the parts any bubble has.

use std::collections::BTreeMap;
use std::ops::Range;

use stepanova_core::applet::Group;
use stepanova_core::applet::Part as Bit;
use stepanova_core::applet::Place;
use stepanova_core::applet::Sight;
use stepanova_core::applet::Told;
use stepanova_core::applet::Value;
use stepanova_core::applet::View;
use stepanova_core::config::Piece;
use stepanova_core::entry::Fact;
use stepanova_core::hash::DocID;
use stepanova_core::richtext::Block;
use stepanova_core::richtext::Inline;
use stepanova_core::routine::Routine;
use stepanova_core::session::Params;

use crate::bubble::laid::FINE;
use crate::bubble::laid::LINE;
use crate::bubble::laid::Laid;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::laid::beside;
use crate::bubble::laid::span;
use crate::bubble::object::Kit;
use crate::bubble::object::Object;
use crate::bubble::object::across;
use crate::bubble::object::object;
use crate::flow::flow;
use crate::scene::Align;
use crate::scene::Look;
use crate::token::LINE_DEFAULT;
use crate::token::LINE_STRONG;
use crate::token::PAPER;
use crate::token::STROKE_CHOSEN;
use crate::token::STROKE_DEFAULT;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;

/* CONSTANTS */

/// The gap between two things shown, and between the parts of a job.
const APART: f32 = 1.4;
const GAP: f32 = 0.9;
/// How many documents are shown with their tags, and how many with all else
/// that is said of them.
const NAMED: usize = 8;
const PAIRS: usize = 4;
/// How tall a document's line is, and a tag on it, how much wider than its
/// words that is, the gap to the next, and how much of the line tags take.
const ROW: f32 = 2.4;
const CHIP: f32 = 1.75;
const ROUND: f32 = 1.4;
const BETWEEN: f32 = 0.5;
const SHARE: f32 = 0.6;
/// How many things stand side by side.
const ABREAST: usize = 3;
/// How many letters of one word of what a job asks show.
const LONG: usize = 60;
/// How many lines each of what the library says of a document takes at most.
const LINES: usize = 3;
/// How many lines a sentence takes at most.
const SAID: usize = 6;
/// How wide a stop of a scale is, and the dots of one that is, one that
/// would be, and the others.
const STOP: f32 = 7.5;
const DOTS: [f32; 3] = [1.15, 1.15, 0.45];
/// How many lines of what a job asks show, more words than they hold, how
/// many before the first that is new, and up to how many new ones stand out.
const ASKED: usize = 3;
const PLENTY: usize = 120;
const BEFORE: usize = 4;
const FRESH: usize = 20;

/* STRUCTURES */

/// Shows what a control changes, in a room `wide` pixels wide, kept to
/// `place` in it: the documents known are called `titles`, and a question
/// asks the model by `usual` if it says nothing else. Of what is left to the
/// tablet, a sentence goes with what is drawn if it is `spoken`.
pub struct Exhibit<'a> {
    /// What the documents known are called.
    pub titles: &'a BTreeMap<DocID, String>,
    /// The model asked where nothing else is said.
    pub usual: Option<Params>,
    /// What it keeps to in its room.
    pub place: Option<Place>,
    /// Whether a sentence goes with what is drawn.
    pub spoken: bool,
    /// How wide its room is.
    pub wide: f32,
    /// How the tablet is set.
    pub kit: Kit,
}

/* IMPLEMENTATIONS */

impl Exhibit<'_> {
    /// `told` the way `view` is of them, one below the other.
    pub fn seen(&self, told: &[Told], view: &View) -> Laid {
        let (entries, set): (Vec<&Told>, Vec<&Told>) = told
            .iter()
            .partition(|told| !told.docs.is_empty() && !view.words);
        let set = set
            .into_iter()
            .map(|told| match view.words {
                true => self.words(told, view.sight),
                false => self.thing(told, view.sight),
            });
        let entries = self.entries(&entries, view.sight);
        stacked(set.chain(entries), APART * self.kit.em)
    }

    /// Whether `told` can be shown as it is and as it would be in one
    /// drawing: a mark in its place, or a thing that only one state has.
    pub fn whole(&self, told: &Told) -> bool {
        if told.states.len() != 2 || told.now.is_none() {
            return false;
        }
        if !told.docs.is_empty() {
            return mark(told).is_some();
        }
        match self.jobs(told) {
            [Some(was), Some(is)] => {
                let paused = Routine {
                    on: is.on,
                    ..was.clone()
                };
                paused == *is
            },
            [None, None] => {
                let there = [0, 1].map(|n| self.draws(told, n));
                scaled(told) || there[0] != there[1]
            },
            _ => true,
        }
    }

    /// Whether state `n` of `told` can be drawn.
    fn draws(&self, told: &Told, n: usize) -> bool {
        object(told, n, (Lit::Is, self.wide, self.kit)).is_some()
    }

    /// `told` side by side as `sight` has them, each over its name, if each
    /// is drawn.
    pub fn abreast(&self, told: &[Told], sight: Sight) -> Vec<Bit> {
        let drawn = |told: &Told| {
            let state = self.state(told, sight);
            state.is_some_and(|(n, _)| self.draws(told, n))
        };
        if told.len() < 2 || !told.iter().all(drawn) {
            return Vec::new();
        }
        let each = |told: &Told| {
            Bit::Group(Group {
                parts: vec![
                    view(told.at.clone(), sight),
                    Bit::Caption(told.name.clone()),
                ],
                ..Group::default()
            })
        };
        told.chunks(if told.len() == 4 { 2 } else { ABREAST })
            .map(|told| {
                Bit::Group(Group {
                    parts: told.iter().map(each).collect(),
                    place: Some(Place::End),
                    across: true,
                    ..Group::default()
                })
            })
            .collect()
    }

    /// How the tablet arranges `told` by itself, of the parts any bubble has:
    /// what one drawing can show in one, and else as it is and as it would be
    /// side by side; and what nothing shows in sentences.
    pub fn arranged(&self, told: &[Told]) -> Vec<Bit> {
        let (entries, set): (Vec<&Told>, Vec<&Told>) = told
            .iter()
            .partition(|told| !told.docs.is_empty());
        let (marks, says): (Vec<&Told>, Vec<&Told>) = entries
            .into_iter()
            .partition(|told| mark(told).is_some());
        let marks = (!marks.is_empty()).then(|| {
            let which = marks
                .iter()
                .flat_map(|told| told.at.clone());
            view(which.collect(), Sight::Both)
        });
        let docs = documents(&says);
        let more = docs.len().saturating_sub(PAIRS);
        let more = (more > 0).then(|| Bit::Caption(others(more)));
        let pairs = docs
            .iter()
            .take(PAIRS)
            .map(|doc| pair(*doc, &says));
        let several = set.len() > 1;
        let own = |told: &Told| match several {
            false => self.alone(told, several),
            true => vec![Bit::Group(Group {
                parts: self.alone(told, several),
                ..Group::default()
            })],
        };
        set.into_iter()
            .flat_map(own)
            .chain(marks)
            .chain(pairs)
            .chain(more)
            .collect()
    }

    /// How the tablet arranges `told`, which is of no document, and is named
    /// if it is one of `several` and no sentence says what it is.
    fn alone(&self, told: &Told, several: bool) -> Vec<Bit> {
        let of = |sight| view(told.at.clone(), sight);
        let says = |sight| {
            Bit::Shows(View {
                which: told.at.clone(),
                words: true,
                sight,
            })
        };
        let two = told.states.len() == 2;
        let whole = self.whole(told);
        let drawn =
            whole || (0..told.states.len()).all(|n| self.draws(told, n));
        let shown = match (told.now, two) {
            (None, _) => return vec![says(Sight::Usual)],
            _ if !drawn => return vec![says(Sight::Usual)],
            (_, false) if scaled(told) => return vec![says(Sight::Now)],
            (_, false) => of(Sight::Now),
            (_, true) if whole => of(Sight::Both),
            (_, true) => self.halves(told),
        };
        let plain = match self.jobs(told) {
            [None, None] => told.pages().is_none() && told.panels().is_none(),
            [was, is] => whole && was.is_some() && is.is_some(),
        };
        let named = Bit::Caption(told.name.clone());
        let head = match plain {
            true => self
                .spoken
                .then(|| says(Sight::Now)),
            false => several.then_some(named),
        };
        head.into_iter()
            .chain([shown])
            .collect()
    }

    /// Both states of `told` side by side, each over what it is called if
    /// nothing says that.
    fn halves(&self, told: &Told) -> Bit {
        let sides = [0, 1].map(|n| {
            let name = (!self.spoken)
                .then(|| name(told, n))
                .flatten()
                .map(Bit::Caption);
            let state = n as u16;
            Bit::Group(Group {
                parts: [view(told.at.clone(), Sight::State(state))]
                    .into_iter()
                    .chain(name)
                    .collect(),
                of: Some(state),
                ..Group::default()
            })
        });
        Bit::Group(Group {
            place: (!self.spoken).then_some(Place::End),
            parts: sides.into(),
            across: true,
            ..Group::default()
        })
    }

    /// The job each of two states of `told` has, if it is of one.
    fn jobs<'t>(&self, told: &'t Told) -> [Option<&'t Routine>; 2] {
        [0, 1].map(|n| match told.states.get(n) {
            Some(Value::Config(Piece::Routine(_, routine))) => routine.as_ref(),
            _ => None,
        })
    }

    /// Whether `told` is of a job, which its times are set beside its days for.
    pub fn timed(&self, told: &Told) -> bool {
        self.jobs(told) != [None, None]
    }

    /// Says how what `told` is of is, or, if `sight` is of another state, how
    /// it would be, or used to; and both if it is of both.
    fn words(&self, told: &Told, sight: Sight) -> Laid {
        let titles: Vec<&str> = told
            .docs
            .iter()
            .filter_map(|doc| self.titles.get(doc))
            .map(String::as_str)
            .collect();
        let clause = |n| told.clause(n, &titles, self.kit.clock);
        let two = told.states.len() == 2;
        let other = match sight {
            Sight::State(n) => Some(usize::from(n)),
            _ => None,
        };
        let (is, more) = match (told.now, other) {
            (None, None) => (true, Some("Changed since.".to_owned())),
            (Some(now), None) if two && sight != Sight::Now => {
                (true, clause(Some(1 - now)).then(now == 1))
            },
            (now, Some(n)) => (now == Some(n), None),
            (Some(_), None) => (true, None),
        };
        let said = match other {
            Some(n) if !is => clause(Some(n)).alone(two && n == 0),
            _ => clause(told.now).now(),
        };
        let align = side(self.place.unwrap_or(Place::Start));
        let kind = Type::new(self.kit.em, REGULAR);
        let room = |y| (0.0, y, self.wide);
        let mut laid = Laid::default();
        let hand = (kind, Lit::is(is).tone(), align);
        let foot = laid.say(&said, (hand, SAID), room(0.0));
        let pale = (kind, TEXT_SECONDARY, align);
        laid.height = more
            .map(|more| laid.say(&more, (pale, SAID), room(foot)))
            .unwrap_or(foot);
        laid
    }

    /// Which state of `told` `sight` is of, if of one, and how that stands
    /// out.
    fn state(&self, told: &Told, sight: Sight) -> Option<(usize, Lit)> {
        match sight {
            Sight::State(n) => {
                let n = usize::from(n);
                Some((n, Lit::is(told.now == Some(n))))
            },
            _ => Some((told.now?, Lit::Is)),
        }
    }

    /// `told`, which is of no document, drawn as `sight` has it, or in words
    /// if there is no drawing of that.
    fn thing(&self, told: &Told, sight: Sight) -> Laid {
        let Some((n, lit)) = self.state(told, sight) else {
            return self.words(told, sight);
        };
        let both = sight == Sight::Both;
        if scaled(told) {
            return self.scale(told, (n, lit), both);
        }
        if self.timed(told) {
            return self.job(told, (n, lit), both);
        }
        let room = (self.wide, self.kit);
        let is = object(told, n, (lit, room.0, room.1));
        let would = || {
            let other = told
                .states
                .len()
                .checked_sub(n + 1)?;
            object(told, other, (Lit::Ghost, room.0, room.1))
        };
        match is.or_else(|| both.then(would).flatten()) {
            Some(object) => self.placed(object),
            None => self.words(told, sight),
        }
    }

    /// `object` where things are kept to: in the middle, if nothing says
    /// where.
    fn placed(&self, object: Object) -> Laid {
        let rest = (self.wide - object.wide).max(0.0);
        let left = match self.place {
            None | Some(Place::Middle) => rest / 2.0,
            Some(Place::Start) => 0.0,
            Some(Place::End) => rest,
        };
        let mut laid = Laid {
            height: object.laid.height,
            ..Laid::default()
        };
        laid.add(object.laid, (left, 0.0));
        laid
    }

    /// The steps there are of what `told` is of, which are in an order, the
    /// one that state `n` has marked, and, if `both`, that which would be.
    fn scale(&self, told: &Told, (n, lit): (usize, Lit), both: bool) -> Laid {
        let em = self.kit.em;
        let states: Vec<&Piece> = told
            .states
            .iter()
            .filter_map(|value| match value {
                Value::Config(piece) => Some(piece),
                _ => None,
            })
            .collect();
        let part = states[0].part();
        let mut stops = part.choices();
        let more = states
            .iter()
            .filter(|state| !stops.contains(state))
            .map(|state| (*state).clone())
            .collect::<Vec<Piece>>();
        stops.extend(more);
        stops.sort_by_key(|stop| match stop {
            Piece::Idle(0) => u16::MAX,
            Piece::Idle(minutes) => *minutes,
            _ => 0,
        });
        let step = (STOP * em).min(self.wide / stops.len() as f32);
        let middle = DOTS[0] * em / 2.0;
        let at = |n: usize| (n as f32 + 0.5) * step;
        let mut laid = Laid::default();
        let track = (
            at(0),
            middle - STROKE_DEFAULT / 2.0,
            step * (stops.len() - 1) as f32,
            STROKE_DEFAULT,
        );
        laid.put(Look::fill(LINE_DEFAULT, 0.0), track);
        let top = DOTS[0] * em + 0.35 * em;
        stops
            .iter()
            .enumerate()
            .for_each(|(place, stop)| {
                let is = states.get(n) == Some(&stop);
                let would = both && !is && states.contains(&stop);
                let size = DOTS[if is { 0 } else { 2 - usize::from(would) }];
                let side = size * em;
                let dot = (
                    at(place) - side / 2.0,
                    middle - side / 2.0,
                    side,
                    side,
                );
                let color = if is { lit.line() } else { LINE_DEFAULT };
                match would {
                    true => {
                        laid.put(Look::Disc { color: PAPER }, dot);
                        let edge =
                            Look::ring(LINE_STRONG, STROKE_CHOSEN, side / 2.0);
                        laid.put(edge, dot);
                    },
                    false => laid.put(Look::Disc { color }, dot),
                }
                let lit = if is { lit } else { Lit::Not };
                let hand = lit.hand(FINE * em, Align::Center);
                let left = at(place) - step / 2.0;
                let words = (left, top, step, LINE * FINE * em);
                laid.line(&stop.told(), hand, words);
            });
        laid.height = top + LINE * FINE * em;
        let wide = step * stops.len() as f32;
        self.placed(Object { laid, wide })
    }

    /// The job `told` is of, as state `n` has it: all of it, or, if both
    /// states have one, what they differ by. If `both`, it is dashed while it
    /// is not there, or does not run.
    fn job(&self, told: &Told, (n, lit): (usize, Lit), both: bool) -> Laid {
        let em = self.kit.em;
        let jobs = self.jobs(told);
        let other = jobs[1 - n.min(1)];
        let one = match jobs[n.min(1)] {
            None if both => other,
            one => one,
        };
        let Some(one) = one else {
            return self.words(told, Sight::State(n as u16));
        };
        let asks = |was: Option<&Routine>| {
            let was = was
                .map(|was| was.params)
                .or(self.usual);
            (was != Some(one.params)).then(|| one.params.label())
        };
        let new = jobs.contains(&None);
        let runs = one.on.is_some() && jobs[n.min(1)].is_some();
        let lit = if runs { lit } else { Lit::Ghost };
        let Some(other) = other.filter(|_| !both) else {
            let room = (self.wide, self.kit);
            let days = across(one, (lit, asks(other.filter(|_| !new))), room);
            let words = split(&one.words);
            let words = new.then(|| self.begins(&words, 0..0, lit));
            let all = [Some(days.laid), words];
            return stacked(all.into_iter().flatten(), GAP * em);
        };
        let title = (one.title != other.title).then(|| {
            let object = Object::word(&one.title, lit, (self.wide, self.kit));
            self.placed(object)
        });
        let timed = |job: &Routine| (job.days, job.times.clone(), job.params);
        let days =
            (timed(one) != timed(other) || one.on != other.on).then(|| {
                let how = (lit, asks(Some(other)));
                self.placed(Object::schedule(one, how, (self.wide, self.kit)))
            });
        let words = (one.words != other.words).then(|| {
            let [own, old] = [one, other].map(|job| split(&job.words));
            let head = own
                .iter()
                .zip(&old)
                .take_while(|(own, old)| own == old)
                .count();
            let tail = own[head..]
                .iter()
                .rev()
                .zip(
                    old[head.min(old.len())..]
                        .iter()
                        .rev(),
                )
                .take_while(|(own, old)| own == old)
                .count();
            self.begins(&own, head..own.len() - tail, lit)
        });
        let all = [title, days, words];
        stacked(all.into_iter().flatten(), GAP * em)
    }

    /// How `words`, which a job asks, begin, or, if those `fresh` of them are
    /// new, how they go on from shortly before that: as much as a few lines
    /// hold.
    fn begins(&self, words: &[&str], fresh: Range<usize>, lit: Lit) -> Laid {
        let (em, wide) = (self.kit.em, self.wide);
        let from = fresh.start.saturating_sub(BEFORE);
        let some = &words[from..];
        let few = fresh.len() <= FRESH;
        let runs = |count: usize| {
            let part = |from: usize, to: usize| {
                let [from, to] = [from, to].map(|at| at.min(count));
                let words: Vec<String> = some[from.min(to)..to]
                    .iter()
                    .map(|word| clipped(word))
                    .collect();
                words.join(" ")
            };
            let [start, end] =
                [fresh.start, fresh.end].map(|at| at.saturating_sub(from));
            let whole = count == some.len();
            let dots = |text: String| match whole {
                true => text,
                false => {
                    let end = |c: char| !c.is_alphanumeric();
                    format!("{}\u{2026}", text.trim_end_matches(end))
                },
            };
            let lead = if from > 0 { "\u{2026} " } else { "" };
            if !few || fresh.is_empty() || start >= count {
                return vec![Inline::Text(
                    lead.to_owned() + &dots(part(0, count)),
                )];
            }
            let before = format!("{lead}{} ", part(0, start));
            let new = part(start, end);
            if end >= count {
                let new = vec![Inline::Text(dots(new))];
                return vec![Inline::Text(before), Inline::Strong(new)];
            }
            vec![
                Inline::Text(before),
                Inline::Strong(vec![Inline::Text(new)]),
                Inline::Text(format!(" {}", dots(part(end, count)))),
            ]
        };
        let quoted = |count| [Block::Quote(vec![Block::Para(runs(count))])];
        let tall = |count| flow(&quoted(count), wide, em).height;
        let most = tall(1) * (ASKED as f32 + 0.5);
        let counts: Vec<usize> = (1..=some.len().min(PLENTY)).collect();
        let fits = counts.partition_point(|count| tall(*count) <= most);
        let mut laid = Laid::default();
        let room = (0.0, 0.0, wide);
        laid.height = laid.text(&quoted(fits.max(1)), (lit, em), room);
        laid
    }

    /// The documents that `told` are of, as `sight` has them: by their titles,
    /// with their tags, and with what else the library says of them.
    fn entries(&self, told: &[&Told], sight: Sight) -> Vec<Laid> {
        let (marks, says): (Vec<&Told>, Vec<&Told>) = told
            .iter()
            .partition(|told| mark(told).is_some());
        let lines = (!marks.is_empty()).then(|| self.lines(&marks, sight));
        let docs = documents(&says);
        let more = docs.len().saturating_sub(PAIRS);
        let entries = docs
            .iter()
            .take(PAIRS)
            .map(|doc| self.entry(*doc, &says, sight));
        let more = (more > 0).then(|| self.more(more));
        lines
            .into_iter()
            .chain(entries)
            .chain(more)
            .collect()
    }

    /// A line for each document `marks` are of: its title, and at the end
    /// what each marks it with, if it does as `sight` has it.
    fn lines(&self, marks: &[&Told], sight: Sight) -> Laid {
        let docs = documents(marks);
        let more = docs.len().saturating_sub(NAMED);
        let chip = |told: &&Told| {
            let is = flag(&told.is) == Some(true);
            let lit = match sight {
                Sight::Both | Sight::Usual => {
                    if is {
                        Lit::Is
                    } else {
                        Lit::Ghost
                    }
                },
                Sight::Now => is.then_some(Lit::Is)?,
                Sight::State(n) => {
                    let state = told.states.get(usize::from(n))?;
                    (flag(state) == Some(true)).then_some(Lit::is(is))?
                },
            };
            Some((mark(told)?, lit))
        };
        let lines = docs.iter().take(NAMED).map(|doc| {
            let chips: Vec<(String, Lit)> = marks
                .iter()
                .filter(|told| told.docs.contains(doc))
                .filter_map(chip)
                .collect();
            let is = marks
                .iter()
                .filter(|told| told.docs.contains(doc))
                .all(|told| match sight {
                    Sight::State(n) => told.now == Some(usize::from(n)),
                    _ => true,
                });
            self.marked((*doc, Lit::is(is)), &chips)
        });
        let more = (more > 0).then(|| self.more(more));
        stacked(lines.chain(more), 0.25 * self.kit.em)
    }

    /// Document `doc` on a line, with `chips` at its end, or under it if they
    /// take most of that.
    fn marked(
        &self,
        (doc, lit): (DocID, Lit),
        chips: &[(String, Lit)],
    ) -> Laid {
        let em = self.kit.em;
        let (tall, gap) = (CHIP * em, BETWEEN * em);
        let wides: Vec<f32> = chips
            .iter()
            .map(|(word, _)| {
                let kind = Lit::Is.kind(FINE * em);
                span(word, kind) + ROUND * em
            })
            .collect();
        let gaps = wides.len().saturating_sub(1) as f32 * gap;
        let whole = wides.iter().sum::<f32>() + gaps;
        let ends = whole <= SHARE * self.wide;
        let mut laid = Laid::default();
        let title = self.titles.get(&doc);
        let title = title.map_or("A document", String::as_str);
        let room = if ends { self.wide - whole - em } else { self.wide };
        let hand = (Type::new(em, REGULAR), lit.tone(), Align::Start);
        laid.line(title, hand, (0.0, 0.0, room, ROW * em));
        let from = match ends {
            true => (
                self.wide - whole,
                (ROW * em - tall) / 2.0,
                whole + 1.0,
            ),
            false => (0.0, ROW * em, self.wide),
        };
        let (frames, foot) = beside(wides.into_iter(), (tall, gap), from);
        chips
            .iter()
            .zip(frames)
            .for_each(|((word, lit), frame)| {
                laid.put(lit.edge(tall / 2.0), frame);
                laid.line(word, lit.hand(FINE * em, Align::Center), frame);
            });
        laid.height = foot.max(ROW * em);
        laid
    }

    /// That there are `count` documents more.
    fn more(&self, count: usize) -> Laid {
        let em = self.kit.em;
        let kind = Type::new(FINE * em, REGULAR);
        let mut laid = Laid::default();
        let hand = (kind, TEXT_SECONDARY, Align::Start);
        laid.height =
            laid.say(&others(count), (hand, 1), (0.0, 0.0, self.wide));
        laid
    }

    /// What the library says of document `doc` as `sight` has it, of what
    /// `told` are of.
    fn entry(&self, doc: DocID, told: &[&Told], sight: Sight) -> Laid {
        let em = self.kit.em;
        let own = told
            .iter()
            .filter(|told| told.docs.contains(&doc));
        let n = match sight {
            Sight::State(n) => Some(usize::from(n)),
            _ => None,
        };
        let lit = Lit::is(n.is_none_or(|n| {
            own.clone()
                .all(|told| told.now == Some(n))
        }));
        let facts: Vec<&Fact> = own
            .filter_map(|told| {
                let value = n
                    .and_then(|n| told.states.get(n))
                    .unwrap_or(&told.is);
                match value {
                    Value::Entry(_, fact) => Some(fact),
                    _ => None,
                }
            })
            .collect();
        let title = facts
            .iter()
            .find_map(|fact| match fact {
                Fact::Title(title) => Some(title),
                _ => None,
            })
            .or(self.titles.get(&doc));
        let title = title.map_or("A document", String::as_str);
        let align = side(self.place.unwrap_or(Place::Start));
        let room = |y| (0.0, y, self.wide);
        let mut laid = Laid::default();
        let strong = lit.hand(em, align);
        let foot = laid.say(title, (strong, LINES), room(0.0));
        let small = Type::new(FINE * em, REGULAR);
        let hand = (small, lit.tone(), align);
        laid.height = facts
            .iter()
            .filter(|fact| !matches!(fact, Fact::Title(_)))
            .fold(foot, |foot, fact| {
                let name = fact.name();
                let words = match (fact, fact.says()) {
                    (Fact::Authors(_) | Fact::Date(_), Some(says)) => says,
                    (_, Some(says)) => format!("{name}: {says}"),
                    (_, None) => format!("No {}", name.to_lowercase()),
                };
                laid.say(&words, (hand, LINES), room(foot + 0.2 * em))
            });
        laid
    }
}

/// The side words that keep to `place` do.
pub fn side(place: Place) -> Align {
    match place {
        Place::Middle => Align::Center,
        Place::Start => Align::Start,
        Place::End => Align::End,
    }
}

/// A view on the things that have the places `which`, as `sight` has them.
fn view(which: Vec<u16>, sight: Sight) -> Bit {
    Bit::Shows(View {
        words: false,
        which,
        sight,
    })
}

/// How the tablet arranges what `told` say of document `doc`: as it is and as
/// it would be, each in a box, side by side, or only as it is, if it was
/// changed since or has more ways to be.
fn pair(doc: DocID, told: &[&Told]) -> Bit {
    let own: Vec<&&Told> = told
        .iter()
        .filter(|told| told.docs.contains(&doc))
        .collect();
    let which: Vec<u16> = own
        .iter()
        .flat_map(|told| told.docs.iter().zip(&told.at))
        .filter(|(of, _)| **of == doc)
        .map(|(_, at)| *at)
        .collect();
    let two = own
        .iter()
        .all(|told| told.now.is_some() && told.states.len() == 2);
    let boxed = |sight, of| {
        Bit::Group(Group {
            parts: vec![view(which.clone(), sight)],
            boxed: true,
            of,
            ..Group::default()
        })
    };
    if !two {
        return boxed(Sight::Now, None);
    }
    Bit::Group(Group {
        parts: [0, 1]
            .map(|n| boxed(Sight::State(n), Some(n)))
            .into(),
        across: true,
        ..Group::default()
    })
}

/// What state `n` of `told` is called, if it is not plain from what is drawn.
fn name(told: &Told, n: usize) -> Option<String> {
    match told.states.get(n)? {
        Value::Config(
            piece @ (Piece::Thumbs(_)
            | Piece::Answers(_)
            | Piece::Locked(_)
            | Piece::Hand(_)
            | Piece::Open(_)),
        ) => Some(piece.told()),
        _ => None,
    }
}

/// Whether what `told` is of has its ways in an order.
fn scaled(told: &Told) -> bool {
    matches!(
        told.states.first(),
        Some(Value::Config(
            Piece::Idle(_) | Piece::Effort(_) | Piece::Tier(_)
        ))
    )
}

/// `word`, or how it begins if it is longer than words are.
fn clipped(word: &str) -> String {
    word.char_indices()
        .nth(LONG)
        .map(|(at, _)| format!("{}\u{2026}", &word[..at]))
        .unwrap_or_else(|| word.to_owned())
}

/// That there are `count` more.
fn others(count: usize) -> String {
    format!("and {count} more")
}

/// All of `laid` one below the other, `gap` apart.
pub fn stacked(all: impl IntoIterator<Item = Laid>, gap: f32) -> Laid {
    all.into_iter()
        .filter(|laid| laid.height > 0.0)
        .fold(Laid::default(), |mut all, laid| {
            let top = match all.height > 0.0 {
                true => all.height + gap,
                false => 0.0,
            };
            all.height = top + laid.height;
            all.add(laid, (0.0, top));
            all
        })
}

/// The documents `told` are of, each once.
fn documents(told: &[&Told]) -> Vec<DocID> {
    told.iter()
        .flat_map(|told| &told.docs)
        .fold(Vec::new(), |mut docs, doc| {
            if !docs.contains(doc) {
                docs.push(*doc);
            }
            docs
        })
}

/// Whether `value` says a document is marked so, if it is of a mark.
fn flag(value: &Value) -> Option<bool> {
    match value {
        Value::Entry(
            _,
            Fact::Tag(_, is) | Fact::Hidden(is) | Fact::Locked(is),
        ) => Some(*is),
        _ => None,
    }
}

/// The word a document is marked with by what `told` is of, if that is all
/// there is to it: a tag, that it is hidden, or locked.
fn mark(told: &Told) -> Option<String> {
    let value = told
        .states
        .iter()
        .find(|value| flag(value) == Some(true))
        .or(told.states.first())?;
    flag(value)?;
    Some(match value {
        Value::Entry(_, Fact::Tag(tag, _)) => tag.clone(),
        value => value.name(),
    })
}

/// The words of `text`, one by one: at least one, if it is blank.
fn split(text: &str) -> Vec<&str> {
    let words: Vec<&str> = text.split_whitespace().collect();
    match words.is_empty() {
        true => vec![""],
        false => words,
    }
}
