//! # Tells Module
//!
//! How a thing is that an interactive bubble changes, in a sentence: "The
//! tablet sleeps after 20 minutes." Beside it can stand how it would be, or
//! used to: "It would sleep after an hour." So what a bubble says is true
//! before a tap and after it, and names both.

use crate::applet::Told;
use crate::applet::Value;
use crate::config::Part;
use crate::config::Piece;
use crate::entry::Fact;
use crate::profile::Clock;
use crate::profile::Hand;
use crate::profile::Open;
use crate::routine::Routine;
use crate::routine::joined;
use crate::spaces::HOME;
use crate::spaces::Spaces;

/* CONSTANTS */

/// How many documents are named, before they are only counted.
const NAMED: usize = 2;
/// How many characters of what is said of a document are told at most.
const LONG: usize = 90;

/* TYPE ALIASES */

/// What a thing does, as it does it and as it would: "sleeps", "sleep".
type Verb = (String, String);

/* API STRUCTURES */

/// How a thing is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clause {
    /// What the thing is.
    who: String,
    /// Whether that is several.
    many: bool,
    /// How it is: "is tagged".
    is: String,
    /// How it would be: "be tagged".
    be: String,
    /// Whether there is something to be so.
    there: bool,
}

/* IMPLEMENTATIONS */

impl Clause {
    /// That it is so.
    pub fn now(&self) -> String {
        format!("{} {}.", self.who, self.is)
    }

    /// That it would be so, or, if that is over, that it was: nothing if it
    /// was not there. It has just been named.
    pub fn then(&self, over: bool) -> Option<String> {
        let it = if self.many { "They" } else { "It" };
        self.told(it, over)
    }

    /// The same by itself, or, if it was not there, that it is not.
    pub fn alone(&self, over: bool) -> String {
        self.told(&self.who, over)
            .unwrap_or_else(|| self.now())
    }

    fn told(&self, who: &str, over: bool) -> Option<String> {
        let would = if over { "used to" } else { "would" };
        let told = format!("{who} {would} {}.", self.be);
        (!over || self.there).then_some(told)
    }
}

impl Told {
    /// How it is in state `n`, or, without one, now: of documents, those
    /// known called `titles`, the hours as `clock` tells them.
    pub fn clause(
        &self,
        n: Option<usize>,
        titles: &[&str],
        clock: Clock,
    ) -> Clause {
        let value = n
            .and_then(|n| self.states.get(n))
            .unwrap_or(&self.is);
        match value {
            Value::Config(piece) => {
                let ((who, many), (is, be)) = self
                    .housed(piece)
                    .unwrap_or_else(|| {
                        (self.subject(piece), self.set(piece, clock))
                    });
                let there = !piece.gone();
                Clause {
                    there,
                    many,
                    who,
                    is,
                    be,
                }
            },
            Value::Entry(_, fact) => {
                let (who, many) = match fact {
                    Fact::Title(_) => ("The document".into(), false),
                    _ => called(titles, self.docs.len()),
                };
                let (is, be) = said(fact, many);
                let there = !matches!(fact, Fact::Tag(_, false));
                Clause {
                    there,
                    many,
                    who,
                    is,
                    be,
                }
            },
            Value::Own(_, is) => Clause {
                who: "It".into(),
                many: false,
                there: true,
                is: format!("is {is}"),
                be: format!("be {is}"),
            },
        }
    }

    /// How the tablet is set, of what `piece` is of; of a job of which the
    /// states differ by the model it asks, or with what effort, that too, and
    /// alone if they differ by nothing else.
    fn set(&self, piece: &Piece, clock: Clock) -> Verb {
        let whole = set(piece, clock);
        let Piece::Routine(_, Some(own)) = piece else {
            return whole;
        };
        let jobs: Vec<&Routine> = self
            .states
            .iter()
            .filter_map(|state| match state {
                Value::Config(Piece::Routine(_, job)) => job.as_ref(),
                _ => None,
            })
            .collect();
        let tiers = jobs
            .iter()
            .any(|job| job.params.tier != own.params.tier)
            .then(|| format!("the {} model", own.params.tier.name()));
        let efforts = jobs
            .iter()
            .any(|job| job.params.effort != own.params.effort)
            .then(|| format!("with {} effort", own.params.effort.name()));
        let told: Vec<String> = tiers
            .into_iter()
            .chain(efforts)
            .collect();
        let only = jobs.iter().all(|job| {
            let same = Routine {
                params: own.params,
                ..(*job).clone()
            };
            same == *own
        });
        let (asks, ask) = verb("ask", "s", &told.join(" "));
        match (told.is_empty(), only) {
            (false, false) => {
                let (is, be) = whole;
                (
                    format!("{is} and {asks}"),
                    format!("{be} and {ask}"),
                )
            },
            (false, true) => (asks, ask),
            (true, _) => whole,
        }
    }

    /// The one space of the library that the states differ by, if by something
    /// slight, as a sentence begins with it, and what of that `piece` says.
    fn housed(&self, piece: &Piece) -> Option<((String, bool), Verb)> {
        let ways = self.spaces()?;
        let ([was, is], Piece::Spaces(own)) = (&ways[..], piece) else {
            return None;
        };
        let id = Spaces::lone(&ways).filter(|_| self.slight())?;
        let quoted = |name: &str| format!("\u{201c}{name}\u{201d}");
        let be = |rest: &str| (format!("is {rest}"), format!("be {rest}"));
        let name = quoted(was.name(id));
        if id != HOME && is.get(id).is_none() {
            let there = own.get(id).is_some();
            let rest = if there { "a space of the library" } else { "gone" };
            return Some(((name, false), be(rest)));
        }
        let called = format!("called {}", quoted(own.name(id)));
        let around = own.around(id);
        let within = match around {
            HOME => format!("in {}", own.name(HOME)),
            around => format!("in {}", quoted(&own.trail(around))),
        };
        let who = if id == HOME { "The library" } else { "The space" };
        let moves = was.around(id) != is.around(id);
        Some(match (was.name(id) == is.name(id), moves) {
            (true, _) => ((name, false), be(&within)),
            (false, false) => ((who.into(), false), be(&called)),
            (false, true) => {
                let both = format!("{called}, {within}");
                ((who.into(), false), be(&both))
            },
        })
    }

    /// What `piece` is of, as a sentence begins with it, by the name it has
    /// now if it has one, and whether that is several.
    fn subject(&self, piece: &Piece) -> (String, bool) {
        let named = [&self.is]
            .into_iter()
            .chain(&self.states)
            .find_map(|value| match value {
                Value::Config(piece) => piece.called(),
                _ => None,
            })
            .unwrap_or_default();
        let part = piece.part();
        match (part, piece) {
            (Part::Preset(_), _) => (
                format!("The preset \u{201c}{named}\u{201d}"),
                false,
            ),
            (Part::Routine(_), _) => {
                (format!("\u{201c}{named}\u{201d}"), false)
            },
            (_, Piece::Uses(uses)) => (counted(uses.len()), uses.len() > 1),
            (Part::Layout(_), _) => (format!("The {}", part.name()), true),
            (Part::Effort | Part::Tier, _) => ("New questions".into(), true),
            (Part::Zone | Part::Clock, _) => ("The clock".into(), false),
            (Part::Thumbs, _) => ("Thumbnails".into(), true),
            (Part::Open, _) => ("Documents".into(), true),
            (Part::Answers, _) => ("Answers".into(), true),
            (Part::Hand, _) => ("The panels".into(), true),
            (Part::Locked, _) => ("The screen".into(), false),
            (Part::Pages | Part::Spaces, _) => ("The library".into(), false),
            (Part::Idle | Part::Uses, _) => ("The tablet".into(), false),
        }
    }
}

/// `n` documents.
fn counted(n: usize) -> String {
    match n {
        0 => "No document".into(),
        1 => "1 document".into(),
        n => format!("{n} documents"),
    }
}

/// `count` documents, those known called `titles`, as a sentence begins with
/// them, and whether they are several.
fn called(titles: &[&str], count: usize) -> (String, bool) {
    let quoted: Vec<String> = titles
        .iter()
        .map(|title| format!("\u{201c}{title}\u{201d}"))
        .collect();
    let named = quoted.len() == count && (1..=NAMED).contains(&count);
    let who = if named { joined(&quoted) } else { counted(count) };
    (who, count > 1)
}

/// A verb that is the same of one thing and of several, if `s` is what one
/// has it end in.
fn verb(does: &str, s: &str, rest: &str) -> Verb {
    (
        format!("{does}{s} {rest}"),
        format!("{does} {rest}"),
    )
}

/// How the tablet is set, of what `piece` is of, the hours as `clock` tells
/// them.
fn set(piece: &Piece, clock: Clock) -> Verb {
    let same = |does: &str| (does.to_owned(), does.to_owned());
    let are = |rest: &str| (format!("are {rest}"), format!("be {rest}"));
    let is = |rest: &str| (format!("is {rest}"), format!("be {rest}"));
    match piece {
        Piece::Layout(_, None) => are("the standard ones"),
        Piece::Layout(_, Some(_)) => same(&format!("hold {}", piece.told())),
        Piece::Preset(_, Some(_)) => verb("hold", "s", &piece.told()),
        Piece::Preset(_, None) => ("is not there".into(), "be gone".into()),
        Piece::Routine(_, None) => {
            ("is not scheduled".into(), "be gone".into())
        },
        Piece::Routine(_, Some(routine)) => match routine.on {
            Some(_) => verb("run", "s", &routine.runs(clock)),
            None => is("paused"),
        },
        Piece::Uses(uses) => match uses.len() {
            0 | 1 => ("has its own preset".into(), "have one".into()),
            _ => same("have their own presets"),
        },
        Piece::Pages(_) => verb("show", "s", &piece.told()),
        Piece::Spaces(spaces) => {
            let names: Vec<String> = spaces
                .within(HOME)
                .into_iter()
                .map(|space| format!("\u{201c}{}\u{201d}", space.name))
                .collect();
            match names.is_empty() {
                false => is(&format!("divided into {}", joined(&names))),
                true => is("undivided"),
            }
        },
        Piece::Locked(turns) => match turns {
            None => verb("turn", "s", "with the tablet"),
            Some(0) => verb("stay", "s", "upright"),
            Some(1) => verb("stay", "s", "sideways"),
            Some(2) => verb("stay", "s", "upside down"),
            Some(_) => verb("stay", "s", "sideways, turned over"),
        },
        Piece::Zone(None) => verb("follow", "s", "where you are"),
        Piece::Zone(Some(zone)) => {
            let place = zone
                .rsplit('/')
                .next()
                .unwrap_or(zone);
            let place = place.replace('_', " ");
            verb("keep", "s", &format!("the time of {place}"))
        },
        Piece::Answers(_) => are(&format!(
            "set in {} text",
            piece.told().to_lowercase()
        )),
        Piece::Thumbs(Open::First) => same("show the first page"),
        Piece::Thumbs(Open::Last) => same("show the page you left"),
        Piece::Open(Open::First) => same("open at their first page"),
        Piece::Open(Open::Last) => same("open where you left them"),
        Piece::Clock(Clock::Full) => verb("count", "s", "24 hours"),
        Piece::Clock(Clock::Half) => verb("count", "s", "12 hours"),
        Piece::Hand(Hand::Right) => are("set out for the right hand"),
        Piece::Hand(Hand::Left) => are("set out for the left hand"),
        Piece::Idle(0) => verb("stay", "s", "awake until you put it to sleep"),
        Piece::Idle(minutes) => {
            let after = match (minutes / 60, minutes % 60) {
                (0, minutes) => format!("{minutes} minutes"),
                (1, 0) => "an hour".into(),
                (hours, 0) => format!("{hours} hours"),
                _ => format!("{minutes} minutes"),
            };
            verb("sleep", "s", &format!("after {after}"))
        },
        Piece::Effort(effort) => same(&format!("get {} effort", effort.name())),
        Piece::Tier(tier) => same(&format!("go to the {} model", tier.name())),
    }
}

/// What the library says of a document, or of `many`: `fact`.
fn said(fact: &Fact, many: bool) -> Verb {
    let is = if many { "are" } else { "is" };
    let has = if many { "have" } else { "has" };
    let s = if many { "" } else { "s" };
    let be = |rest: &str| (format!("{is} {rest}"), format!("be {rest}"));
    match fact {
        Fact::Tag(tag, true) => be(&format!("tagged \u{201c}{tag}\u{201d}")),
        Fact::Tag(tag, false) => (
            format!("{is} not tagged \u{201c}{tag}\u{201d}"),
            format!("lose the tag \u{201c}{tag}\u{201d}"),
        ),
        Fact::Hidden(true) => be("kept out of the library"),
        Fact::Hidden(false) => verb("show", s, "in the library"),
        Fact::Locked(true) => be("locked"),
        Fact::Locked(false) => {
            (format!("{is} not locked"), "be unlocked".into())
        },
        Fact::Title(title) => be(&format!("called \u{201c}{title}\u{201d}")),
        Fact::Authors(authors) if !authors.is_empty() => {
            be(&format!("by {}", joined(authors)))
        },
        Fact::Date(date) if !date.is_empty() => {
            verb("date", s, &format!("from {date}"))
        },
        fact => {
            let name = match fact {
                Fact::About(_) => "description".into(),
                fact => fact.name().to_lowercase(),
            };
            let rest = match fact.says() {
                Some(says) => {
                    let says = clipped(&says);
                    format!("the {name} \u{201c}{says}\u{201d}")
                },
                None => format!("no {name}"),
            };
            (format!("{has} {rest}"), format!("have {rest}"))
        },
    }
}

/// `text`, or how it begins if it is long.
fn clipped(text: &str) -> String {
    match text.char_indices().nth(LONG) {
        Some((end, _)) => format!("{}\u{2026}", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::collections::BTreeMap;

    use crate::applet::Control;
    use crate::applet::Look;
    use crate::applet::State;
    use crate::hash::DeviceID;
    use crate::hash::DocID;
    use crate::meta::Root;
    use crate::profile::Profile;
    use crate::profile::Size;
    use crate::routine::Days;
    use crate::routine::Hours;
    use crate::session::Effort;
    use crate::session::Params;
    use crate::session::Tier;

    /// What a control of `states` is of, it being as the first of them.
    fn told(states: [Value; 2]) -> Told {
        let is = states[0].clone();
        let states = states.map(|value| State {
            says: vec![value],
            label: String::new(),
        });
        let control = Control {
            states: states.into(),
            label: String::new(),
            look: Look::Button,
        };
        control
            .told(&|_| Some(is.clone()))
            .remove(0)
    }

    /// What is said of that before a tap and after it.
    fn both(states: [Value; 2], titles: &[&str]) -> [String; 2] {
        let told = told(states);
        [(0, 1, false), (1, 0, true)].map(|(now, then, over)| {
            let clause = |n| told.clause(Some(n), titles, Clock::Full);
            let then = clause(then).then(over);
            [Some(clause(now).now()), then]
                .into_iter()
                .flatten()
                .collect::<Vec<String>>()
                .join(" ")
        })
    }

    #[test]
    fn a_change_is_told_in_sentences_true_before_and_after_it() {
        let sleeps =
            [20, 60].map(|minutes| Value::Config(Piece::Idle(minutes)));
        assert_eq!(
            both(sleeps, &[]),
            [
                "The tablet sleeps after 20 minutes. It would sleep after an \
                 hour.",
                "The tablet sleeps after an hour. It used to sleep after 20 \
                 minutes.",
            ]
        );
        let sizes = [Size::Large, Size::Small]
            .map(|size| Value::Config(Piece::Answers(size)));
        assert_eq!(
            both(sizes, &[])[0],
            "Answers are set in large text. They would be set in small text."
        );
        let berlin = Some("Europe/Berlin".to_owned());
        let zones = [None, berlin].map(|zone| Value::Config(Piece::Zone(zone)));
        assert_eq!(
            both(zones, &[])[1],
            "The clock keeps the time of Berlin. It used to follow where you \
             are."
        );
        let doc = DocID::new([1; 16]);
        let tags = [false, true]
            .map(|has| Value::Entry(doc, Fact::Tag("Water".into(), has)));
        assert_eq!(
            both(tags, &["On Rivers"]),
            [
                "“On Rivers” is not tagged “Water”. It would be tagged \
                 “Water”.",
                "“On Rivers” is tagged “Water”.",
            ]
        );
    }

    #[test]
    fn what_was_renamed_is_called_what_it_is_called_now() {
        let job = |title: Option<&str>| {
            let routine = title.map(|title| Routine {
                session: DocID::new([2; 16]),
                hours: Hours::At(vec![420]),
                params: Params::default(),
                title: title.into(),
                words: "Why?".into(),
                days: Days::Week(1),
                zone: "UTC".into(),
                on: None,
                id: 1,
            });
            Value::Config(Piece::Routine(1, routine))
        };
        let made = told([job(Some("Rivers")), job(Some("Lakes"))]);
        let now = |title: Option<&str>| {
            let told = Told {
                is: job(title),
                ..made.clone()
            };
            told.clause(None, &[], Clock::Full)
                .now()
        };
        let named = ["Rivers", "Lakes", "Seas"];
        named
            .into_iter()
            .for_each(|title| {
                let is = format!("\u{201c}{title}\u{201d} is paused.");
                assert_eq!(now(Some(title)), is);
            });
        assert!(now(None).starts_with("\u{201c}Rivers\u{201d} is not"));
    }

    #[test]
    fn a_space_renamed_moved_or_gone_is_told_as_that() {
        let mut was = Spaces::default();
        was.seat(1, "Water", HOME);
        was.seat(3, "Arts", HOME);
        let told = |changes: fn(&mut Spaces)| {
            let mut is = was.clone();
            changes(&mut is);
            let ways = [was.clone(), is];
            both(
                ways.map(|way| Value::Config(Piece::Spaces(way))),
                &[],
            )
        };
        assert_eq!(
            told(|is| is.seat(1, "Hydrology", HOME)),
            [
                "The space is called \u{201c}Water\u{201d}. It would be called \
                 \u{201c}Hydrology\u{201d}.",
                "The space is called \u{201c}Hydrology\u{201d}. It used to be \
                 called \u{201c}Water\u{201d}.",
            ]
        );
        assert_eq!(
            told(|is| is.seat(1, "Water", 3))[0],
            "\u{201c}Water\u{201d} is in Home. It would be in \
             \u{201c}Arts\u{201d}."
        );
        assert_eq!(
            told(|is| is.remove(1))[1],
            "\u{201c}Water\u{201d} is gone. It used to be a space of the \
             library."
        );
        assert_eq!(
            told(|is| is.seat(HOME, "Everything", HOME))[0],
            "The library is called \u{201c}Home\u{201d}. It would be called \
             \u{201c}Everything\u{201d}."
        );
    }

    #[test]
    fn a_job_that_asks_another_model_says_so() {
        let job = |tier: Tier, minute: u16| Routine {
            hours: Hours::At(vec![minute]),
            session: DocID::new([1; 16]),
            on: Some(DeviceID::new([4; 16])),
            params: Params {
                effort: Effort::Medium,
                tier,
            },
            days: Days::Week(0b1111),
            title: "Rivers".into(),
            words: "Any news?".into(),
            zone: String::new(),
            id: 1,
        };
        let then = |is: Routine| {
            let states = [job(Tier::Fast, 420), is]
                .map(|job| Value::Config(Piece::Routine(1, Some(job))));
            told(states)
                .clause(Some(1), &[], Clock::Full)
                .now()
        };
        [
            (
                job(Tier::Strongest, 420),
                "asks the strongest model.",
            ),
            (
                job(Tier::Fast, 480),
                "runs on Mondays to Thursdays at 08:00.",
            ),
            (
                job(Tier::Strongest, 480),
                "runs on Mondays to Thursdays at 08:00 and asks the \
                 strongest model.",
            ),
        ]
        .into_iter()
        .for_each(|(is, says)| {
            assert_eq!(then(is), format!("\u{201c}Rivers\u{201d} {says}"));
        });
    }

    #[test]
    fn everything_a_bubble_can_change_has_a_sentence() {
        let profile = Profile::default();
        let parts = [
            Part::Layout(Root::Pdf),
            Part::Preset(1),
            Part::Routine(1),
            Part::Uses,
            Part::Locked,
            Part::Zone,
            Part::Pages,
            Part::Effort,
            Part::Answers,
            Part::Thumbs,
            Part::Clock,
            Part::Open,
            Part::Tier,
            Part::Hand,
            Part::Idle,
        ];
        let set = parts.into_iter().flat_map(|part| {
            let mut all = part.choices();
            all.push(profile.piece(part));
            all.into_iter().map(Value::Config)
        });
        let doc = DocID::new([1; 16]);
        let facts = [
            Fact::Authors(vec!["Ann Writer".into()]),
            Fact::Publisher("A Press".into()),
            Fact::Authors(Vec::new()),
            Fact::Edition("Second".into()),
            Fact::About("w ".repeat(90)),
            Fact::Title("On Lakes".into()),
            Fact::Language(String::new()),
            Fact::Date("1962".into()),
            Fact::Hidden(true),
            Fact::Locked(false),
        ];
        let facts = facts.map(|fact| Value::Entry(doc, fact));
        set.chain(facts).for_each(|value| {
            let told = told([value.clone(), value]);
            let clause = told.clause(None, &["On Rivers"], Clock::Half);
            let now = clause.now();
            let words = now.split(' ').count();
            assert!((3..=60).contains(&words), "{now}");
            assert!(!now.contains("  ") && !now.contains("\u{201c}\u{201d}."));
            assert!(
                clause
                    .then(false)
                    .is_some_and(|then| then.contains("would"))
            );
        });
        let uses = BTreeMap::from([(doc, 1), (DocID::new([2; 16]), 1)]);
        let (who, many) = told([
            Value::Config(Piece::Uses(uses.clone())),
            Value::Config(Piece::Uses(uses.clone())),
        ])
        .subject(&Piece::Uses(uses));
        assert_eq!((&*who, many), ("2 documents", true));
        assert_eq!(called(&["A", "B"], 2).0, "“A” and “B”");
        assert_eq!(called(&["A", "B"], 5).0, "5 documents");
    }
}
