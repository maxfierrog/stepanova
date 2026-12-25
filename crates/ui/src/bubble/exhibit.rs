//! # Exhibit Module
//!
//! What an interactive bubble changes, seen: any of it, in any of its ways,
//! drawn as the thing itself or told in a sentence. What is so stands out, a
//! thing that would be is pale, and one that is not there yet is dashed. Of
//! documents it shows the titles, each with its tags, or as the library has
//! it; of a job its hours, its days, and how what it asks begins. All of this
//! is the tablet's own, so that a bubble can be trusted whatever else it
//! says. Where each stands is not for this module, nor what is around it: it
//! is asked for a view, and draws that in the room it is given, kept to the
//! side it is told.

use std::collections::BTreeMap;
use std::ops::Range;

use stepanova_core::applet::Facet;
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
use crate::bubble::laid::Laid;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::object::Kit;
use crate::bubble::object::Object;
use crate::bubble::object::object;
use crate::bubble::object::shelf;
use crate::flow::INDENT;
use crate::flow::flow;
use crate::scene::Align;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;

/* CONSTANTS */

/// The gap between two things shown, and between the parts of a job.
const APART: f32 = 1.4;
const GAP: f32 = 0.9;
/// The gap from what a job asks to by which model.
const CLOSE: f32 = 0.4;
/// How many documents are shown with what the library says of them.
const PAIRS: usize = 4;
/// How large the title of a job is, and a value that has no picture.
const LARGE: f32 = 1.5;
/// How many letters of one word of what a job asks show.
const LONG: usize = 60;
/// How many lines each of what the library says of a document takes at most.
const LINES: usize = 3;
/// How many lines a sentence takes at most.
const SAID: usize = 6;
/// How many lines of what a job asks show at most, more words than a line
/// holds, how many before the first that is new, and up to how many new ones
/// stand out.
const MOST: u16 = 60;
const PLENTY: usize = 40;
const BEFORE: usize = 4;
const FRESH: usize = 20;

/* STRUCTURES */

/// Shows what a control changes, in a room `wide` pixels wide, kept to
/// `place` in it: the documents known are called `titles`, and a question
/// asks the model by `usual` if it says nothing else.
pub struct Exhibit<'a> {
    /// What the documents known are called.
    pub titles: &'a BTreeMap<DocID, String>,
    /// The model asked where nothing else is said.
    pub usual: Option<Params>,
    /// What it keeps to in its room.
    pub place: Place,
    /// How what it says stands out, where that is so.
    pub lit: Lit,
    /// How wide its room is.
    pub wide: f32,
    /// How the tablet is set.
    pub kit: Kit<'a>,
}

/* IMPLEMENTATIONS */

impl Exhibit<'_> {
    /// `told` the way `view` is of them, one below the other.
    pub fn seen(&self, told: &[Told], view: &View) -> Laid {
        let (entries, set): (Vec<&Told>, Vec<&Told>) = told
            .iter()
            .partition(|told| !view.words && listed(told));
        let set = set
            .into_iter()
            .map(|told| match view.words {
                true => self.words(told, view.sight),
                false => self.thing(told, view),
            });
        let entries = self.entries(&entries, view.sight);
        stacked(set.chain(entries), APART * self.kit.em)
    }

    /// The job each of two states of `told` has, if it is of one.
    fn jobs<'t>(&self, told: &'t Told) -> [Option<&'t Routine>; 2] {
        [0, 1].map(|n| match told.states.get(n) {
            Some(Value::Config(Piece::Routine(_, routine))) => routine.as_ref(),
            _ => None,
        })
    }

    /// How what `told` is of is, as a sentence goes on with it.
    pub fn now(&self, told: &Told) -> String {
        let titles = self.known(told);
        let clause = told.clause(None, &titles, self.kit.clock);
        let said = clause.now();
        let mut letters = said.chars();
        let first = letters
            .next()
            .into_iter()
            .flat_map(char::to_lowercase);
        first.chain(letters).collect()
    }

    /// What those documents `told` is of are called that are known.
    fn known(&self, told: &Told) -> Vec<&str> {
        told.docs
            .iter()
            .filter_map(|doc| self.titles.get(doc))
            .map(String::as_str)
            .collect()
    }

    /// Says how what `told` is of is, or, if `sight` is of another state, how
    /// it would be, or used to; and both if it is of both.
    fn words(&self, told: &Told, sight: Sight) -> Laid {
        let titles = self.known(told);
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
        let align = side(self.place);
        let kind = Type::new(self.kit.em, REGULAR);
        let room = |y| (0.0, y, self.wide);
        let mut laid = Laid::default();
        let lit = if is { self.lit } else { Lit::Not };
        let hand = (kind, lit.tone(), align);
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

    /// `told`, which is no list of documents, drawn as `view` has it, or in
    /// words if there is no drawing of that. What is not there is drawn
    /// dashed, as it would be, unless the view is of the state without it.
    fn thing(&self, told: &Told, view: &View) -> Laid {
        let sight = view.sight;
        let Some((n, lit)) = self.state(told, sight) else {
            return self.words(told, sight);
        };
        if self.jobs(told) != [None, None] {
            return self.job(told, (n, lit), view);
        }
        let turns = !matches!(sight, Sight::State(_));
        let room = (self.wide, self.kit);
        let among = || shelf(told, (room.0, room.1.em));
        if let Some(shelf) = turns.then(among).flatten() {
            return self.placed(shelf);
        }
        let is = object(told, n, (lit, room.0, room.1));
        let would = || {
            let other = told
                .states
                .len()
                .checked_sub(n + 1)?;
            object(told, other, (Lit::Ghost, room.0, room.1))
        };
        match is.or_else(|| turns.then(would).flatten()) {
            Some(object) => self.placed(object),
            None => match self
                .value(told, n)
                .filter(|_| sight != Sight::Both)
            {
                Some(value) => {
                    let size = LARGE * self.kit.em;
                    self.placed(Object::large(&value, lit, (self.wide, size)))
                },
                None => self.words(told, sight),
            },
        }
    }

    /// What state `n` has a setting be that is one of a few things and has no
    /// picture, in the words Settings has for it.
    fn value(&self, told: &Told, n: usize) -> Option<String> {
        match told.states.get(n)? {
            Value::Config(piece) if !piece.part().choices().is_empty() => {
                Some(piece.timed(self.kit.clock))
            },
            _ => None,
        }
    }

    /// `object` where things are kept to.
    fn placed(&self, object: Object) -> Laid {
        let rest = (self.wide - object.wide).max(0.0);
        let left = match self.place {
            Place::Middle => rest / 2.0,
            Place::Start => 0.0,
            Place::End => rest,
        };
        let mut laid = Laid {
            height: object.laid.height,
            ..Laid::default()
        };
        laid.add(object.laid, (left, 0.0));
        laid
    }

    /// The job `told` is of, as state `n` has it: the side of it that `view`
    /// is of; or else all of it, or, if both states have one, what they differ
    /// by. It is dashed while it does not run, or is not there, unless `view`
    /// is of the state without it.
    fn job(&self, told: &Told, (n, lit): (usize, Lit), view: &View) -> Laid {
        let both = view.sight == Sight::Both;
        let turns = !matches!(view.sight, Sight::State(_));
        let em = self.kit.em;
        let jobs = self.jobs(told);
        let other = jobs[1 - n.min(1)];
        let one = match jobs[n.min(1)] {
            None if turns => other,
            one => one,
        };
        let Some(one) = one else {
            return self.words(told, Sight::State(n as u16));
        };
        let new = jobs.contains(&None);
        let runs = one.on.is_some() && jobs[n.min(1)].is_some();
        let lit = if runs { lit } else { Lit::Ghost };
        let other = other.filter(|_| !both && !new);
        let how = (lit, side(self.place));
        let room = (self.wide, self.kit);
        let time = || self.placed(Object::time(one, how, room));
        let words = || {
            let fresh = other
                .map(|other| fresh([one, other].map(|job| split(&job.words))))
                .unwrap_or_default();
            self.begins(&split(&one.words), fresh, (lit, view.lines))
        };
        let by = || self.by(one, other, lit);
        let asked = || stacked([words(), by()], CLOSE * em);
        match (view.facet, other) {
            (Some(Facet::Hours), _) => {
                self.placed(Object::hours(one, lit, room))
            },
            (Some(Facet::Days), _) => {
                self.placed(Object::days(one.days, lit, (self.wide, em)))
            },
            (Some(Facet::Words), _) => asked(),
            (Some(Facet::Time), _) => time(),
            (None, None) => {
                let words = (new || both).then(asked);
                stacked(
                    [Some(time()), words]
                        .into_iter()
                        .flatten(),
                    GAP * em,
                )
            },
            (None, Some(other)) => {
                let title = (one.title != other.title).then(|| {
                    let size = LARGE * em;
                    self.placed(Object::large(
                        &one.title,
                        lit,
                        (self.wide, size),
                    ))
                });
                let paused = Routine {
                    words: other.words.clone(),
                    title: other.title.clone(),
                    params: other.params,
                    ..one.clone()
                };
                let time = (paused != *other).then(time);
                let words = (one.words != other.words).then(words);
                let all = [title, time, words, Some(by())];
                stacked(all.into_iter().flatten(), GAP * em)
            },
        }
    }

    /// By which model `one` asks, if `other`, which it takes the place of,
    /// asks by another, or, if there is none, the tablet does.
    fn by(&self, one: &Routine, other: Option<&Routine>, lit: Lit) -> Laid {
        let was = other
            .map(|other| other.params)
            .or(self.usual);
        let mut laid = Laid::default();
        if was == Some(one.params) {
            return laid;
        }
        let kind = Type::new(FINE * self.kit.em, REGULAR);
        let quiet = (
            kind,
            lit.tone().max(TEXT_SECONDARY),
            side(self.place),
        );
        let left = INDENT * self.kit.em;
        let room = (left, 0.0, self.wide - left);
        laid.height = laid.say(&one.params.label(), (quiet, 1), room);
        laid
    }

    /// How `words`, which a job asks, begin, or, if those `fresh` of them are
    /// new, how they go on from shortly before that: as much as `lines` lines
    /// hold, or all of them if that is 0.
    fn begins(
        &self,
        words: &[&str],
        fresh: Range<usize>,
        (lit, lines): (Lit, u16),
    ) -> Laid {
        let (em, wide) = (self.kit.em, self.wide);
        let (from, lines) = match lines {
            0 => (0, MOST),
            lines => (
                fresh.start.saturating_sub(BEFORE),
                lines.min(MOST),
            ),
        };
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
        let most = tall(1) * (f32::from(lines) + 0.5);
        let plenty = usize::from(lines) * PLENTY;
        let counts: Vec<usize> = (1..=some.len().min(plenty)).collect();
        let fits = counts.partition_point(|count| tall(*count) <= most);
        let mut laid = Laid::default();
        let room = (0.0, 0.0, wide);
        laid.height = laid.text(&quoted(fits.max(1)), (lit, em), room);
        laid
    }

    /// The documents that `told` are of, as `sight` has them: by their titles,
    /// with what else the library says of them.
    fn entries(&self, told: &[&Told], sight: Sight) -> Vec<Laid> {
        let docs = documents(told);
        let more = docs.len().saturating_sub(PAIRS);
        docs.iter()
            .take(PAIRS)
            .map(|doc| self.entry(*doc, told, sight))
            .chain((more > 0).then(|| self.more(more)))
            .collect()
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
        let mut facts: Vec<&Fact> = own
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
        facts.sort_by_key(|fact| !matches!(fact, Fact::Authors(_)));
        let title = facts
            .iter()
            .find_map(|fact| match fact {
                Fact::Title(title) => Some(title),
                _ => None,
            })
            .or(self.titles.get(&doc));
        let title = title.map_or("A document", String::as_str);
        let align = side(self.place);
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

/// Which of the words of the first differ from those of the second.
fn fresh([own, old]: [Vec<&str>; 2]) -> Range<usize> {
    if own == old {
        return 0..0;
    }
    let same = |(own, old): &(&&str, &&str)| own == old;
    let head = own
        .iter()
        .zip(&old)
        .take_while(same)
        .count();
    let tail = own[head..]
        .iter()
        .rev()
        .zip(old[head..].iter().rev())
        .take_while(same)
        .count();
    head..own.len() - tail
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

/// Whether what `told` is of is shown as the library lists documents, and not
/// only that they are marked, as with a tag, of which there may be hundreds.
pub fn listed(told: &Told) -> bool {
    match &told.is {
        Value::Entry(_, fact) => !matches!(
            fact,
            Fact::Tag(..) | Fact::Hidden(_) | Fact::Locked(_)
        ),
        _ => false,
    }
}

/// The words of `text`, one by one: at least one, if it is blank.
fn split(text: &str) -> Vec<&str> {
    let words: Vec<&str> = text.split_whitespace().collect();
    match words.is_empty() {
        true => vec![""],
        false => words,
    }
}
