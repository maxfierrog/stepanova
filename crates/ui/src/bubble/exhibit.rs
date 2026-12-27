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
use stepanova_core::shelves::Page;

use crate::bubble::laid::FINE;
use crate::bubble::laid::Laid;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::map::both;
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
/// `place` in it: a question asks the model by `usual` if it says nothing
/// else.
pub struct Exhibit<'a> {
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
        let mapped = match view.words {
            true => None,
            false => self.mapped(&set, view),
        };
        let own = mapped.is_some();
        let set = set
            .into_iter()
            .filter(|told| !own || (told.spaces().is_none() && !paged(told)))
            .map(|told| match view.words {
                true => self.words(told, view.sight),
                false => self.thing(told, view),
            });
        let entries = self.entries(&entries, view.sight);
        let all = mapped
            .into_iter()
            .chain(set)
            .chain(entries);
        stacked(all, APART * self.kit.em)
    }

    /// The library's spaces with its own pages on their map, if `all` are of
    /// both, and what is to be told of its spaces is seen on one.
    fn mapped(&self, all: &[&Told], view: &View) -> Option<Laid> {
        let spaces = all
            .iter()
            .find(|told| told.spaces().is_some() && !told.slight())?;
        let pages = all
            .iter()
            .find(|told| paged(told))?;
        let home: Vec<&[Page]> = pages
            .states
            .iter()
            .filter_map(|state| match state {
                Value::Config(Piece::Pages(pages)) => Some(&pages[..]),
                _ => None,
            })
            .collect();
        let kit = Kit {
            home: &home,
            ..self.kit
        };
        let whole = Exhibit { kit, ..*self };
        Some(whole.thing(spaces, view))
    }

    /// The job each of two states of `told` has, if it is of one.
    fn jobs<'t>(&self, told: &'t Told) -> [Option<&'t Routine>; 2] {
        [0, 1].map(|n| {
            told.states
                .get(n)
                .and_then(Value::job)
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
            .filter_map(|doc| self.kit.titles.get(doc))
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
        let among =
            || shelf(told, (room.0, room.1.em)).or_else(|| both(told, room));
        if let Some(all) = turns.then(among).flatten() {
            return self.placed(all);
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
                .all(|told| told.holds(n))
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
            .or(self.kit.titles.get(&doc));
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
pub fn others(count: usize) -> String {
    format!("\u{2026}and {count} more")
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

/// Whether `told` is of the library's own pages.
pub fn paged(told: &Told) -> bool {
    matches!(
        told.states[..],
        [Value::Config(Piece::Pages(_)), ..]
    )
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

#[cfg(test)]
mod test {
    use super::*;

    use std::iter;

    use stepanova_core::applet::Part;
    use stepanova_core::applet::UNDO;
    use stepanova_core::config::Piece;
    use stepanova_core::meta::Root;
    use stepanova_core::panels::standard;
    use stepanova_core::profile::Clock;
    use stepanova_core::profile::Preset;
    use stepanova_core::profile::Size;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Tier;
    use stepanova_core::shelves::Filter;
    use stepanova_core::shelves::Section;
    use stepanova_core::shelves::Shelves;
    use stepanova_core::shelves::Split;
    use stepanova_core::spaces::HOME;
    use stepanova_core::spaces::Spaces;

    use crate::bubble::applet::lay;
    use crate::bubble::applet::test::EM;
    use crate::bubble::applet::test::WIDE;
    use crate::bubble::applet::test::asks;
    use crate::bubble::applet::test::being;
    use crate::bubble::applet::test::button;
    use crate::bubble::applet::test::doc;
    use crate::bubble::applet::test::holding;
    use crate::bubble::applet::test::job;
    use crate::bubble::applet::test::joined;
    use crate::bubble::applet::test::laid;
    use crate::bubble::applet::test::place;
    use crate::bubble::applet::test::read;
    use crate::bubble::applet::test::routine;
    use crate::bubble::applet::test::row;
    use crate::bubble::applet::test::said;
    use crate::bubble::applet::test::section;
    use crate::bubble::applet::test::tag;
    use crate::bubble::applet::test::view;
    use crate::bubble::card::ROOM;
    use crate::bubble::laid::Item;
    use crate::bubble::things::Things;
    use crate::flow::em;
    use crate::scene::Look;
    use crate::token::TEXT_PRIMARY;

    /// What a tap files under three spaces, and how it divides the first page
    /// of the library: things as they are before it, or after it.
    fn filed(after: bool) -> Laid {
        let titles = [
            (
                3,
                "An optimal control perspective on diffusion-based modeling",
            ),
            (3, "Auto-Encoding Variational Bayes"),
            (3, "Layer Normalization"),
            (3, "Score-based generative modeling"),
            (3, "What are Langevin dynamics?"),
            (4, "Beyond Good and Evil"),
            (4, "The Antichrist"),
            (4, "Thus Spoke Zarathustra"),
            (5, "A show of what Claude can do"),
            (5, "Dot paper"),
            (5, "Organizing the library"),
            (5, "Paper notes"),
            (5, "Pen tests"),
            (5, "Trying out the tablet assistant"),
        ];
        let was = Spaces::default();
        let mut is = was.clone();
        [
            (3, "Machine learning"),
            (4, "Philosophy"),
            (5, "Tablet"),
        ]
        .into_iter()
        .for_each(|(id, name)| is.seat(id, name, HOME));
        (1..)
            .zip(&titles)
            .for_each(|(n, (space, _))| is.file(doc(n), *space));
        let split = |first, second, below| {
            Shelves::Split(Box::new(Split {
                share: 500,
                second,
                first,
                below,
            }))
        };
        let papers = section("Papers", false);
        let old = split(papers, section("Nietzsche", false), false);
        let spaces = Shelves::Section(Section {
            filter: Filter::Spaces,
            title: "Spaces".into(),
            ..Section::default()
        });
        let new = split(spaces, section("Recently opened", true), true);
        let state = |spaces: Spaces, page| {
            [
                Piece::Spaces(spaces),
                Piece::Pages(vec![Page::upright(page)]),
            ]
            .map(Value::Config)
            .to_vec()
        };
        let states = [state(was, old), state(is, new)];
        let things = Things {
            values: states[usize::from(after)].clone(),
            titles: (1..)
                .zip(titles)
                .map(|(n, (_, title))| (doc(n), title.to_owned()))
                .collect(),
            ..Things::default()
        };
        let parts = vec![
            button(states),
            Part::Space(250),
            Part::Line,
            Part::Space(400),
            view(&[0, 1], Sight::Now, false),
        ];
        lay(&holding(parts), &things, (ROOM, em(Size::Medium)))
    }

    #[test]
    fn the_first_page_of_the_library_is_on_the_line_of_its_spaces() {
        [false, true]
            .map(filed)
            .into_iter()
            .for_each(|laid| {
                let said = joined(&laid);
                assert!(!said.contains("Library pages"), "{said}");
                assert!(
                    said.contains("What are Langevin dynamics?"),
                    "open"
                );
                assert_eq!(said.matches("+5").count(), 1);
                assert!(!said.contains("5 +5"), "said once: {said}");
                let (home, _) = place(&laid, "Home");
                let (page, _) = place(&laid, "Recently opened");
                assert!(page.1 > home.1 + home.3);
                let line = laid
                    .items
                    .iter()
                    .any(|item| match item {
                        Item::Look(Look::Fill { .. }, (x, y, wide, tall)) => {
                            *wide <= 4.0
                                && *x < home.0
                                && y + tall > home.1 + 200.0
                        },
                        _ => false,
                    });
                assert!(line, "from the library down to its page");
            });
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
        let page = |title: &str| Page::upright(section(title, true));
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
}
