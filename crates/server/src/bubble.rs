//! # Bubble Module
//!
//! The interactive bubbles the agent leaves under an answer, as it writes
//! them with its tool: words, rows and cards, and controls that each make a
//! change and take it back, or that only change what the bubble shows. How
//! they are put together is the agent's to design. It says what is to be;
//! what is now, and so what taking it back is, the server fills in from what
//! the tablet and the library last said, never the agent. A change of
//! nothing is refused, and so is one of what is not there. What a control
//! changes the tablet tells by itself, where the agent has a part for it, or
//! else under the control.

use std::collections::BTreeMap;
use std::iter;
use std::slice;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use serde_json::Value as Json;
use stepanova_core::applet::Applet;
use stepanova_core::applet::Control;
use stepanova_core::applet::DEPTH;
use stepanova_core::applet::Look;
use stepanova_core::applet::Now;
use stepanova_core::applet::Part;
use stepanova_core::applet::State;
use stepanova_core::applet::Told;
use stepanova_core::applet::UNDO;
use stepanova_core::applet::Value;
use stepanova_core::applet::Voice;
use stepanova_core::codec::bytes;
use stepanova_core::codec::whole;
use stepanova_core::config::Piece;
use stepanova_core::entry::Fact;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Card;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Profile;
use stepanova_core::version::Line;

use crate::Service;
use crate::jobs::Job;
use crate::locked;
use crate::settings;
use crate::shelf::clipped;
use crate::tools::Kind;
use crate::tools::fits;
use crate::tools::identified;
use crate::tools::said;
use crate::tools::word;
use crate::work::TAKES;
use crate::work::facts;
use crate::work::flat;

/* CONSTANTS */

/// What sets something of a document names it by, and what may go with that.
const NAMES: [Kind; 2] = [("doc", &TAKES), ("docs", &TAKES)];
/// The most parts one has, the most states a control has, the most things a
/// control changes, the most characters of a label, and the most of what is
/// quoted back to the agent.
const PARTS: usize = 80;
const STATES: usize = 50;
const THINGS: usize = 1_000;
const LABEL: usize = 80;
const QUOTE: usize = 120;
/// The controls, by what the agent calls each.
const LOOKS: [(&str, Look); 6] = [
    ("button", Look::Button),
    ("switch", Look::Switch),
    ("choice", Look::Choice),
    ("slider", Look::Slider),
    ("check", Look::Check),
    ("radio", Look::Radio),
];
/// Words in the type of the interface, by what the agent calls each.
const VOICES: [(&str, Voice); 2] = [
    ("title", Voice::Title),
    ("caption", Voice::Caption),
];
/// What each kind of part says.
const SAYS: [Kind; 14] = [
    ("text", &[]),
    ("title", &[]),
    ("caption", &[]),
    ("row", &[]),
    ("card", &[]),
    ("rule", &[]),
    ("tells", &[]),
    ("when", &["parts"]),
    ("button", &["set", "name", "undo", "filled"]),
    ("switch", &["set", "name", "start"]),
    ("check", &["set", "name", "start"]),
    ("choice", &["options", "name", "start"]),
    ("radio", &["options", "name", "start"]),
    ("slider", &["options", "name", "start"]),
];
/// What an option says.
const OPTION: [Kind; 1] = [("label", &["set"])];

/* STRUCTURES */

/// How things are, or are to be: how the tablet is set, if it has told, with
/// the sessions its jobs answer in that are gone, and what the library says
/// of the documents looked at so far.
#[derive(Clone, Default)]
struct World {
    cards: BTreeMap<DocID, Card>,
    profile: Option<Profile>,
    gone: Vec<DocID>,
}

/// Makes an applet of what the agent wrote.
struct Composer<'a> {
    /// The controls made so far that have a name, each with its number.
    named: BTreeMap<String, (u16, Control)>,
    asker: (DeviceID, DocID),
    service: &'a Service,
    /// The controls that parts tell of, by name, each to be found once all
    /// are made.
    tells: Vec<String>,
    own: Vec<u16>,
    parts: usize,
    count: u16,
    job: &'a Job,
    now: World,
}

/* Utilities for Service */

impl Service {
    /// The interactive bubble `args` describe, for the tablet and the session
    /// of `asker`, under the answer of `job`: one at a time, so that no two
    /// give what they would make the same id.
    pub(crate) fn composed(
        &self,
        args: &Json,
        asker: (DeviceID, DocID),
        job: &Job,
    ) -> Result<Applet> {
        let _one = locked(&self.composing);
        let mut profile = self.profile(asker.0)?;
        if let Some(profile) = &mut profile {
            let spent = self.tables().spent(asker.0)?;
            profile.spent = profile.spent.max(spent);
        }
        let gone = profile
            .as_ref()
            .map(|profile| self.gone(profile))
            .transpose()?;
        let now = World {
            gone: gone.unwrap_or_default(),
            cards: BTreeMap::new(),
            profile,
        };
        let mut composer = Composer {
            named: BTreeMap::new(),
            tells: Vec::new(),
            own: Vec::new(),
            service: self,
            parts: 0,
            count: 0,
            asker,
            job,
            now,
        };
        let parts = composer.all(&args["parts"], 1)?;
        let numbers = composer.told()?;
        let applet = Applet {
            parts: found(parts, &numbers),
            own: composer.own,
        };
        let held: Applet = whole(&bytes(&applet))
            .context("Its parts nest deeper than a bubble holds.")?;
        if held != applet {
            bail!("It holds something a bubble cannot.");
        }
        self.tables()
            .spend(asker.0, given(&applet))?;
        Ok(applet)
    }

    /// How tablet `device` was last set, if it has told.
    pub(crate) fn profile(&self, device: DeviceID) -> Result<Option<Profile>> {
        let at = self
            .tables()
            .at(Line::Config(device))?;
        at.map(|(head, _)| self.says(head))
            .transpose()
    }

    /// How the thing `value` is of is now, on tablet `device` and in the
    /// library, as far as the server has heard.
    pub(crate) fn now(
        &self,
        value: &Value,
        device: Option<DeviceID>,
    ) -> Option<Value> {
        let card = |doc| Some(self.tables().card(doc).ok()??.0);
        let piece = |part| {
            Some(
                self.profile(device?)
                    .ok()??
                    .piece(part),
            )
        };
        value.now(card, piece)
    }
}

impl World {
    /// How the thing `value` is of is in it.
    fn says(&self, value: &Value) -> Option<Value> {
        let piece = |part| Some(self.profile.as_ref()?.piece(part));
        value.now(|doc| self.cards.get(&doc).cloned(), piece)
    }

    /// How the tablet tells hours.
    fn clock(&self) -> Clock {
        self.profile
            .as_ref()
            .map_or_else(Clock::default, |profile| profile.settings.clock)
    }
}

impl Composer<'_> {
    /// The parts `given` lists, `deep` levels down.
    fn all(&mut self, given: &Json, deep: u8) -> Result<Vec<Part>> {
        let parts = given
            .as_array()
            .filter(|parts| !parts.is_empty())
            .context("Give parts, a list of at least one.")?;
        if deep >= DEPTH {
            bail!("Its parts nest deeper than a bubble holds.");
        }
        parts
            .iter()
            .map(|part| self.part(part, deep))
            .collect()
    }

    /// The number of the control each part that tells of one means.
    fn told(&self) -> Result<Vec<u16>> {
        self.tells
            .iter()
            .map(|name| {
                let (number, control) =
                    self.named
                        .get(name)
                        .with_context(|| {
                            format!(
                                "Tells of {name:?}: no control has that name."
                            )
                        })?;
                let nothing = control
                    .told(&|value| self.now.says(value))
                    .is_empty();
                if nothing {
                    bail!("Tells of {name:?}, which changes nothing.");
                }
                Ok(*number)
            })
            .collect()
    }

    fn part(&mut self, given: &Json, deep: u8) -> Result<Part> {
        self.parts += 1;
        if self.parts > PARTS {
            bail!("A bubble has at most {PARTS} parts.");
        }
        if given.is_array() {
            let parts = self.all(given, deep + 1)?;
            return Ok(Part::While(Vec::new(), parts));
        }
        let given = &fits(given, &SAYS)?;
        if let Some(text) = said(given, "text") {
            let text = self.job.placed(text);
            return Ok(Part::Text(
                self.service
                    .set(&text, Some(self.job))?,
            ));
        }
        let voiced = VOICES
            .iter()
            .find_map(|(kind, voice)| Some((*voice, said(given, kind)?)));
        if let Some((voice, words)) = voiced {
            return Ok(Part::Words(voice, flat(words)));
        }
        if given.get("row").is_some() {
            let parts = self.all(&given["row"], deep + 1)?;
            return Ok(Part::Row(parts));
        }
        if given.get("card").is_some() {
            let parts = self.all(&given["card"], deep + 1)?;
            return Ok(Part::Card(parts));
        }
        if given.get("rule").is_some() {
            return Ok(Part::Rule);
        }
        if let Some(name) = said(given, "tells") {
            let at = u16::try_from(self.tells.len())?;
            self.tells.push(name.to_owned());
            return Ok(Part::Tells(at));
        }
        if given.get("when").is_some() {
            let values = self.when(&given["when"])?;
            let parts = self.all(&given["parts"], deep + 1)?;
            return Ok(Part::While(values, parts));
        }
        let look = LOOKS
            .iter()
            .find(|(name, _)| given.get(name).is_some());
        let Some((kind, look)) = look else {
            bail!(
                "A part is a text, title, caption, row, card, rule, tells, a \
                 when with its parts, or a button, switch, check, choice, \
                 radio or slider: {}",
                clipped(&given.to_string(), QUOTE)
            );
        };
        let label = given[kind]
            .as_str()
            .map(labelled)
            .transpose()?
            .unwrap_or_default();
        let control = self
            .control(given, (*look, label.clone()))
            .with_context(|| format!("The {kind} \"{label}\""))?;
        if let Some(name) = said(given, "name") {
            let one = (self.count, control.clone());
            if self
                .named
                .insert(name.to_owned(), one)
                .is_some()
            {
                bail!("Two controls have the name {name:?}.");
            }
        }
        self.count += 1;
        Ok(Part::Control(control))
    }

    /// The values that hold while each control `given` names is at the state
    /// it says.
    fn when(&self, given: &Json) -> Result<Vec<Value>> {
        let asked = given
            .as_object()
            .filter(|asked| !asked.is_empty())
            .context("A when names controls, each with one of its options.")?;
        let says = asked
            .iter()
            .map(|(name, at)| {
                let (_, control) = self
                    .named
                    .get(name)
                    .with_context(|| {
                        format!("No control before it has the name {name:?}.")
                    })?;
                let states = &control.states;
                let n = place(states, at).with_context(|| {
                    format!("{name} has no option {at}: {}", options(states))
                })?;
                Ok(states[n].says.clone())
            })
            .collect::<Result<Vec<Vec<Value>>>>()?;
        Ok(says.concat())
    }

    /// The control `given` describes, which looks and is called so.
    fn control(
        &mut self,
        given: &Json,
        (look, label): (Look, String),
    ) -> Result<Control> {
        let offered = given["options"]
            .as_array()
            .filter(|_| !matches!(look, Look::Switch | Look::Check))
            .map(|options| {
                options
                    .iter()
                    .map(|option| {
                        let option = fits(option, &OPTION)?;
                        let name = option
                            .get("label")
                            .unwrap_or(&option);
                        let name = plainly(name)
                            .context("Each option needs a label.")?;
                        Ok((labelled(&name)?, option["set"].clone()))
                    })
                    .collect::<Result<Vec<(String, Json)>>>()
            })
            .transpose()?;
        let picks = offered.is_some();
        let states = match (offered, look) {
            (Some(options), _) => options,
            (None, Look::Choice | Look::Slider | Look::Radio) => {
                bail!("needs options, each with a label.")
            },
            (None, Look::Button | Look::Filled) => {
                if label.is_empty() {
                    bail!("needs words.");
                }
                let back = match (said(given, "undo"), given.get("set")) {
                    (Some(undo), _) => labelled(undo)?,
                    (None, Some(_)) => UNDO.to_owned(),
                    (None, None) => "Hide".to_owned(),
                };
                vec![
                    (back, Json::Null),
                    (label.clone(), given["set"].clone()),
                ]
            },
            (None, Look::Switch | Look::Check) => {
                vec![
                    ("Off".into(), Json::Null),
                    ("On".into(), given["set"].clone()),
                ]
            },
        };
        if !(2..=STATES).contains(&states.len()) {
            bail!("has 2 to {STATES} options.");
        }
        let (look, label) = match (look, given["filled"].as_bool()) {
            (Look::Button, Some(true)) => (Look::Filled, String::new()),
            (Look::Button, _) => (look, String::new()),
            _ => (look, label),
        };
        let changes = states
            .iter()
            .any(|(_, set)| !set.is_null());
        let states = match changes {
            true => self.changing(&states, picks)?,
            false => self.showing(states, &given["start"])?,
        };
        let several = matches!(look, Look::Choice | Look::Slider | Look::Radio);
        if (several || states.len() > 2)
            && states
                .iter()
                .any(|state| state.says.iter().any(asks))
        {
            bail!("sets a job, which only a button, a switch or a check can.");
        }
        Ok(Control {
            states,
            label,
            look,
        })
    }

    /// The states of a control that only changes what the bubble shows, each
    /// a value of its own, at first as `start` says.
    fn showing(
        &mut self,
        states: Vec<(String, Json)>,
        start: &Json,
    ) -> Result<Vec<State>> {
        let at = u16::try_from(self.own.len())?;
        let states: Vec<State> = (0..)
            .zip(states)
            .map(|(n, (label, _))| State {
                says: vec![Value::Own(at, n)],
                label,
            })
            .collect();
        let first = match start {
            Json::Null => 0,
            start => place(&states, start).with_context(|| {
                format!("starts at none of {}.", options(&states))
            })?,
        };
        self.own
            .push(u16::try_from(first)?);
        Ok(states)
    }

    /// The states of a control that changes how things are: for each, all
    /// that any of them changes, as it is to be in that one. If things are
    /// now as none says, which only a control that `picks` one of several
    /// can be, the way they are is the first.
    fn changing(
        &mut self,
        states: &[(String, Json)],
        picks: bool,
    ) -> Result<Vec<State>> {
        states
            .iter()
            .flat_map(|(_, set)| items(set))
            .try_for_each(|item| self.look_up(item))?;
        let drafts = states
            .iter()
            .map(|(_, set)| {
                self.now
                    .drafted(items(set), self.asker)
            })
            .collect::<Result<Vec<(World, Vec<Value>)>>>()?;
        let things = drafts
            .iter()
            .flat_map(|(_, things)| things)
            .fold(Vec::new(), |mut all: Vec<&Value>, thing| {
                if !all
                    .iter()
                    .any(|known| known.of(thing))
                {
                    all.push(thing);
                }
                all
            });
        let now = |thing: &Value| self.now.says(thing);
        let things: Vec<&Value> = things
            .into_iter()
            .filter(|thing| {
                let is = now(thing);
                drafts.iter().any(|(draft, _)| {
                    let to = draft.says(thing);
                    !is.iter()
                        .zip(&to)
                        .all(|(is, to)| is.same(to))
                })
            })
            .collect();
        if things.is_empty() {
            bail!("changes nothing: all of it is so already.");
        }
        if things.len() > THINGS {
            bail!("changes more than {THINGS} things at once.");
        }
        let as_in = |world: &World| -> Vec<Value> {
            things
                .iter()
                .filter_map(|thing| world.says(thing))
                .collect()
        };
        let alike = |one: &State, two: &State| {
            one.says
                .iter()
                .zip(&two.says)
                .all(|(one, two)| one.same(two))
        };
        let is = State {
            label: match &as_in(&self.now)[..] {
                [
                    Value::Config(
                        Piece::Layout(_, Some(_))
                        | Piece::Preset(_, Some(_))
                        | Piece::Pages(_),
                    ),
                ] => "As it was".into(),
                [value] => value.told(self.now.clock()),
                _ => "As it was".into(),
            },
            says: as_in(&self.now),
        };
        let spent = drafts
            .iter()
            .filter_map(|(draft, _)| draft.profile.as_ref())
            .map(|profile| profile.spent)
            .max();
        let states: Vec<State> = states
            .iter()
            .zip(&drafts)
            .map(|((label, _), (draft, _))| State {
                label: label.clone(),
                says: as_in(draft),
            })
            .collect();
        let twice = states
            .iter()
            .enumerate()
            .find_map(|(n, state)| {
                let other = states[..n]
                    .iter()
                    .find(|other| alike(other, state))?;
                Some((&other.label, &state.label))
            });
        if let Some((one, two)) = twice {
            bail!("makes the same of \"{one}\" and \"{two}\".");
        }
        let known = states
            .iter()
            .any(|state| alike(state, &is));
        if let (Some(profile), Some(spent)) = (&mut self.now.profile, spent) {
            profile.spent = spent;
        }
        Ok(iter::once(is)
            .filter(|_| picks && !known)
            .chain(states)
            .collect())
    }

    /// Finds what the library says of the documents `item` names.
    fn look_up(&mut self, item: &Json) -> Result<()> {
        documents(&fits(item, &NAMES)?)?
            .into_iter()
            .try_for_each(|doc| {
                if self.now.cards.contains_key(&doc) {
                    return Ok(());
                }
                let db = self.service.tables();
                let card = match db.head(doc)? {
                    Some(_) => db.card(doc)?,
                    None => None,
                };
                let (card, _) = card
                    .filter(|(card, _)| card.told())
                    .with_context(|| {
                        format!("names {doc}, which the library lacks.")
                    })?;
                self.now.cards.insert(doc, card);
                Ok(())
            })
    }
}

impl World {
    /// It once all that `items` say is so, and what they are of.
    fn drafted(
        &self,
        items: &[Json],
        asker: (DeviceID, DocID),
    ) -> Result<(World, Vec<Value>)> {
        let mut draft = self.clone();
        let things = items
            .iter()
            .map(|item| draft.make(item, asker))
            .collect::<Result<Vec<Vec<Value>>>>()?;
        Ok((draft, things.concat()))
    }

    /// Has it be as `item` says: what that is of.
    fn make(
        &mut self,
        item: &Json,
        asker: (DeviceID, DocID),
    ) -> Result<Vec<Value>> {
        let item = &fits(item, &NAMES)?;
        let docs = documents(item)?;
        if docs.is_empty()
            && let Some(value) = self.arrange(item, asker)?
        {
            return Ok(vec![value]);
        }
        let facts = facts(item);
        if facts.contains(&Fact::Title(String::new())) {
            bail!("leaves a document without a title.");
        }
        if docs.is_empty() || facts.is_empty() {
            bail!(
                "sets nothing of a document, nor how the tablet is set: {}",
                clipped(&item.to_string(), LABEL)
            );
        }
        docs.iter()
            .flat_map(|doc| {
                facts
                    .iter()
                    .map(move |fact| (*doc, fact))
            })
            .map(|(doc, fact)| {
                let card = self
                    .cards
                    .get_mut(&doc)
                    .with_context(|| format!("names {doc}, unknown."))?;
                card.put(fact.clone());
                Ok(Value::Entry(doc, fact.clone()))
            })
            .collect()
    }
}

/* Utilities for World */

impl World {
    /// Has the tablet be set as `item` says, if it says anything of that:
    /// the piece of it that is of.
    fn arrange(
        &mut self,
        item: &Json,
        asker: (DeviceID, DocID),
    ) -> Result<Option<Value>> {
        let Some(profile) = &mut self.profile else {
            bail!("cannot be: the tablet has not told how it is set.");
        };
        let part = settings::set(profile, item, asker, &self.gone)?;
        Ok(part.map(|part| Value::Config(profile.piece(part))))
    }
}

/// Whether `value` is of a scheduled job.
fn asks(value: &Value) -> bool {
    matches!(value, Value::Config(Piece::Routine(..)))
}

/// The highest id that anything `applet` would make has, so that no other
/// is given it: 0 if it makes nothing.
fn given(applet: &Applet) -> u16 {
    applet
        .controls()
        .into_iter()
        .flat_map(|control| &control.states)
        .flat_map(|state| &state.says)
        .filter_map(|value| match value {
            Value::Config(Piece::Preset(id, _) | Piece::Routine(id, _)) => {
                Some(*id)
            },
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

/// `label` as a control shows it: refused if it is too long for one.
fn labelled(label: &str) -> Result<String> {
    let label = flat(label);
    let long = label.chars().count();
    if long > LABEL {
        bail!(
            "\"{}\" has {long} characters, and the words on a control have \
             {LABEL} at most.",
            clipped(&label, QUOTE)
        );
    }
    Ok(label)
}

/// `parts` with the number of a control in each that tells of one, which
/// `numbers` has in their order.
fn found(parts: Vec<Part>, numbers: &[u16]) -> Vec<Part> {
    parts
        .into_iter()
        .map(|part| match part {
            Part::While(values, parts) => {
                Part::While(values, found(parts, numbers))
            },
            Part::Tells(at) => Part::Tells(numbers[usize::from(at)]),
            Part::Card(parts) => Part::Card(found(parts, numbers)),
            Part::Row(parts) => Part::Row(found(parts, numbers)),
            part => part,
        })
        .collect()
}

/// What `set` lists: nothing if there is none, or itself if it is no list.
fn items(set: &Json) -> &[Json] {
    match set {
        Json::Array(items) => items,
        Json::Null => &[],
        one => slice::from_ref(one),
    }
}

/// The documents `item` names, by their ids or links to them.
fn documents(item: &Json) -> Result<Vec<DocID>> {
    let many = item["docs"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    item.get("doc")
        .into_iter()
        .chain(many)
        .map(|doc| identified(doc.as_str().unwrap_or_default()))
        .collect()
}

/// Which of `states` `at` names: by its label, or, of two, by whether it is
/// the second.
fn place(states: &[State], at: &Json) -> Option<usize> {
    match at {
        Json::Bool(on) if states.len() == 2 => Some(usize::from(*on)),
        at => {
            let label = plainly(at)?;
            let label = labelled(&label).ok()?;
            states
                .iter()
                .position(|state| state.label == label)
        },
    }
}

/// The words of `given`, which may be a number.
fn plainly(given: &Json) -> Option<String> {
    match given {
        Json::Number(n) => Some(n.to_string()),
        Json::String(words) => Some(words.clone()),
        _ => None,
    }
}

/// The labels of `states`, for the agent.
fn options(states: &[State]) -> String {
    let labels: Vec<String> = states
        .iter()
        .map(|state| format!("\"{}\"", state.label))
        .collect();
    labels.join(", ")
}

/// What `applet` has to choose, and how each stands, `now` saying how things
/// are: a line for each control, for the agent.
pub(crate) fn told(applet: &Applet, now: Now) -> String {
    let now = |value: &Value| applet.now(value, now);
    applet
        .controls()
        .into_iter()
        .map(|control| {
            let kind = match control.look {
                Look::Filled => word(&LOOKS, &Look::Button),
                look => word(&LOOKS, &look),
            };
            let changes: String = control
                .told(&now)
                .iter()
                .map(|told| format!("\n  - {}", worded(told)))
                .collect();
            let (name, stands) = (called(control), stands(control, &now));
            format!("- {kind} {name}: {stands}{changes}")
        })
        .collect::<Vec<String>>()
        .join("\n")
}

/// What `control` is called, for the agent.
fn called(control: &Control) -> String {
    match (control.look, &control.states[..]) {
        (Look::Button | Look::Filled, [_, there]) => {
            format!("\"{}\"", there.label)
        },
        (Look::Switch | Look::Check, _) => format!("\"{}\"", control.label),
        (_, states) => {
            format!("\"{}\" of {}", control.label, options(states))
        },
    }
}

/// How `control` stands, for the agent.
fn stands(control: &Control, now: Now) -> String {
    let two = control.states.len() == 2;
    match (control.look, control.chosen(now)) {
        (_, None) if !control.open(now) => {
            "no longer does anything, as what it is of was changed since".into()
        },
        (_, None) => "at none of them, as some was changed since".into(),
        (Look::Button | Look::Filled, Some(at)) if two => match at {
            0 => "not pressed".into(),
            _ => "pressed".into(),
        },
        (_, Some(at)) => format!("at \"{}\"", control.states[at].label),
    }
}

/// What `told` says, for the agent.
fn worded(told: &Told) -> String {
    let of = match told.docs.len() {
        0 => String::new(),
        1 => " of one document".into(),
        n => format!(" of {n} documents"),
    };
    let says: Vec<&str> = told
        .says
        .iter()
        .map(|says| match says.as_deref() {
            None => "not there",
            Some("") => "there",
            Some(says) => says,
        })
        .collect();
    let now = match told.now {
        Some(now) => says
            .get(now)
            .map_or(String::new(), |now| format!("; now {now}")),
        None => " (changed since)".into(),
    };
    format!("{}{of}: {}{now}", told.name, says.join(" / "))
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::thread;

    use serde_json::json;
    use stepanova_core::codec::seal;
    use stepanova_core::config::Piece;
    use stepanova_core::meta::Work;
    use stepanova_core::profile::Clock;
    use stepanova_core::profile::Size;
    use stepanova_core::session::Tier;
    use stepanova_core::version::Head;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Request;
    use stepanova_core::wire::Response;
    use tempfile::TempDir;
    use tempfile::tempdir;

    use crate::tools::test::spells;
    use crate::tools::test::tells;

    #[test]
    fn the_agent_is_told_every_control_there_is() {
        assert!(tells("bubble", &LOOKS) && tells("bubble", &VOICES));
        assert!(spells("bubble", &SAYS) && spells("bubble", &OPTION));
        assert!(!tells("bubble", &[("lever", Look::Button)]));
    }

    pub(crate) const DEVICE: DeviceID = DeviceID::new([4; 16]);
    const SESSION: DocID = DocID::new([6; 16]);

    /// A server that knows how [`DEVICE`] is set, and holds two documents,
    /// the first tagged "Rivers".
    fn served() -> (TempDir, Arc<Service>, [DocID; 2]) {
        let dir = tempdir().unwrap();
        let service = Service::open(dir.path()).unwrap();
        let docs = [("On Rivers", "Rivers"), ("On Lakes", "Lakes")].map(
            |(title, tag)| {
                let bytes = format!("%PDF-1.4 {title}");
                let work = Work {
                    authors: vec!["Ann Writer".into()],
                    tags: vec![tag.into()],
                    ..Work::default()
                };
                service
                    .file(bytes.as_bytes(), (title, work))
                    .unwrap()
            },
        );
        let service = Arc::new(service);
        set_so(&service, &Profile::default());
        (dir, service, docs)
    }

    /// Has the server told that [`DEVICE`] is set as `profile` says.
    pub(crate) fn set_so(service: &Arc<Service>, profile: &Profile) {
        set_at(service, profile, Stamp(1));
    }

    /// As [`set_so`], from `time` on.
    pub(crate) fn set_at(
        service: &Arc<Service>,
        profile: &Profile,
        time: Stamp,
    ) {
        let line = Line::Config(DEVICE);
        let from = service.tables().at(line).unwrap();
        let from = from.map(|(head, _)| head);
        let tree = service
            .objects
            .put(&seal(profile))
            .unwrap();
        let head = Head {
            device: DEVICE,
            time,
            parent: from,
            next: 1,
            tree,
        };
        let to = service
            .objects
            .put(&seal(&head))
            .unwrap();
        let to = Some(to);
        let taken = service.handle(Request::Move { line, from, to });
        assert!(matches!(taken, Response::Ack { .. }), "{taken:?}");
    }

    /// The bubble of `parts`, or why there is none.
    fn made(service: &Service, parts: Json) -> Result<Applet, String> {
        service
            .composed(
                &json!({ "parts": parts }),
                (DEVICE, SESSION),
                &Job::begun(None),
            )
            .map_err(|error| format!("{error:#}"))
    }

    fn labels(control: &Control) -> Vec<&str> {
        control
            .states
            .iter()
            .map(|state| &*state.label)
            .collect()
    }

    #[test]
    fn a_label_has_a_length_and_may_say_anything() {
        let (_dir, service, [rivers, _]) = served();
        let id = rivers.to_string();
        let set = json!({ "doc": id, "tag": "Water" });
        let button = |label: &str| {
            let parts = json!([{ "button": label, "set": set }]);
            made(&service, parts)
        };
        let applet = button("Add").unwrap();
        assert_eq!(labels(applet.controls()[0]), [UNDO, "Add"]);
        assert!(button(&"a".repeat(LABEL)).is_ok());
        let long = button(&"a".repeat(LABEL + 1)).unwrap_err();
        assert!(long.contains("81 characters"), "{long}");
    }

    #[test]
    fn a_bubble_is_put_together_as_the_agent_likes() {
        let (_dir, service, [rivers, lakes]) = served();
        let tag =
            |doc: DocID| json!({ "doc": doc.to_string(), "tag": "Water" });
        let parts = json!([
            { "tells": "second" },
            { "card": [
                { "row": [
                    [{ "title": "On\nRivers" }, { "caption": "A paper" }],
                    { "button": "Add", "filled": true, "undo": "Take off",
                        "name": "first", "set": tag(rivers) },
                ] },
                { "rule": true },
                { "tells": "first" },
            ] },
            { "check": "", "name": "second", "set": tag(lakes) },
            { "radio": "", "options": ["One", "Two"] },
        ]);
        let applet = made(&service, parts).unwrap();
        let looks: Vec<Look> = applet
            .controls()
            .iter()
            .map(|control| control.look)
            .collect();
        assert_eq!(looks, [Look::Filled, Look::Check, Look::Radio]);
        assert_eq!(labels(applet.controls()[0]), ["Take off", "Add"]);
        let stack = Part::While(
            Vec::new(),
            vec![
                Part::Words(Voice::Title, "On Rivers".into()),
                Part::Words(Voice::Caption, "A paper".into()),
            ],
        );
        let [Part::Tells(1), Part::Card(card), ..] = &applet.parts[..] else {
            panic!("the second, though it comes later: {applet:?}");
        };
        let [Part::Row(row), Part::Rule, Part::Tells(0)] = &card[..] else {
            panic!("the first: {card:?}");
        };
        assert_eq!(row[0], stack);
        let told = told(&applet, &|value| service.now(value, Some(DEVICE)));
        assert!(
            told.starts_with("- button \"Add\": not pressed"),
            "{told}"
        );
    }

    #[test]
    fn a_button_says_what_was_and_what_is_to_be() {
        let (_dir, service, [rivers, lakes]) = served();
        let parts = json!([
            { "text": "Set in $x$ **bold**." },
            { "button": "Large text, tagged", "set": [
                { "setting": "text of answers", "to": "large" },
                { "setting": "clock", "to": "24 h" },
                { "docs": [rivers.to_string(), lakes.to_string()],
                  "tag": "rivers" },
                { "doc": format!("stepanova:{lakes}"),
                  "title": "On Still Water" },
            ] },
        ]);
        let applet = made(&service, parts).unwrap();
        let [Part::Text(_), Part::Control(button)] = &applet.parts[..] else {
            panic!("words and a button: {applet:?}");
        };
        assert_eq!(labels(button), ["Undo", "Large text, tagged"]);
        let says = |n: usize| button.states[n].says.clone();
        let tag = |has| Value::Entry(lakes, Fact::Tag("rivers".into(), has));
        let titled = |to: &str| Value::Entry(lakes, Fact::Title(to.into()));
        let sized = |size| Value::Config(Piece::Answers(size));
        assert_eq!(
            says(0),
            [
                sized(Size::Medium),
                tag(false),
                titled("On Lakes")
            ],
            "neither the clock nor the tag it has already"
        );
        assert_eq!(
            says(1),
            [
                sized(Size::Large),
                tag(true),
                titled("On Still Water")
            ]
        );
        let now = |value: &Value| service.now(value, Some(DEVICE));
        assert_eq!(button.chosen(&now), Some(0));
        let told = told(&applet, &now);
        assert_eq!(
            told,
            "- button \"Large text, tagged\": not pressed\n  \
             - Text of answers: Medium / Large; now Medium\n  \
             - Tag \u{201c}rivers\u{201d} of one document: not there / \
             there; now not there\n  \
             - Title of one document: On Lakes / On Still Water; now On \
             Lakes"
        );
    }

    #[test]
    fn a_choice_has_the_way_it_is_now_among_its_options() {
        let (_dir, service, _) = served();
        let sized = |label: &str, to: &str| {
            let set = json!({ "setting": "text of answers", "to": to });
            json!({ "label": label, "set": [set] })
        };
        let choice = |options: &[Json]| {
            let parts = json!([{ "choice": "Text", "options": options }]);
            let applet = made(&service, parts)?;
            let control = applet.controls()[0].clone();
            Ok::<Control, String>(control)
        };
        let two = [
            sized("Smaller", "small"),
            sized("Larger", "large"),
        ];
        let added = choice(&two).unwrap();
        assert_eq!(labels(&added), ["Medium", "Smaller", "Larger"]);
        let all = [&two[..], &[sized("As now", "medium")]].concat();
        let held = choice(&all).unwrap();
        assert_eq!(labels(&held), ["Smaller", "Larger", "As now"]);
        let now = |value: &Value| service.now(value, Some(DEVICE));
        assert_eq!(held.chosen(&now), Some(2));
        let twice = [sized("One", "large"), sized("Two", "large")];
        let why = choice(&twice).unwrap_err();
        assert!(
            why.contains("the same of \"One\" and \"Two\""),
            "{why}"
        );
    }

    #[test]
    fn what_a_bubble_only_shows_follows_its_own_controls() {
        let (_dir, service, _) = served();
        let parts = json!([
            { "switch": "Hint", "name": "hint" },
            { "when": { "hint": true }, "parts": [{ "text": "Try 2." }] },
            { "row": [
                { "choice": "Case", "name": "case", "start": "Odd",
                  "options": ["Even", "Odd"] },
            ] },
            { "when": { "case": "Odd", "hint": false },
              "parts": [{ "text": "Then it is odd." }] },
        ]);
        let applet = made(&service, parts).unwrap();
        assert_eq!(applet.own, [0, 1], "off, and at the second");
        let shown = |applet: &Applet| {
            let none = |_: &Value| None;
            applet
                .parts
                .iter()
                .filter_map(|part| match part {
                    Part::While(values, _) => Some(applet.is(values, &none)),
                    _ => None,
                })
                .collect::<Vec<bool>>()
        };
        assert_eq!(shown(&applet), [false, true]);
        let on = applet.controls()[0].states[1]
            .says
            .clone();
        let after = applet.put(&on);
        assert_eq!(shown(&after), [true, false]);
        assert!(told(&after, &|_| None).starts_with("- switch \"Hint\": at"));
        let parts = json!([{ "button": "Show a hint", "name": "hint" }]);
        let hint = made(&service, parts).unwrap();
        let said: Vec<&str> = hint.controls()[0]
            .states
            .iter()
            .map(|state| state.label.as_str())
            .collect();
        assert_eq!(said, ["Hide", "Show a hint"]);
    }

    #[test]
    fn what_cannot_be_is_refused_and_told_why() {
        let (_dir, service, [rivers, _]) = served();
        let id = rivers.to_string();
        let set = |set: Json| json!([{ "button": "Do", "set": set }]);
        let nested = (0..10).fold(
            json!({ "text": "Deep." }),
            |part, _| json!({ "row": [part] }),
        );
        let many: Vec<Json> = (0..100)
            .map(|n| json!({ "text": n.to_string() }))
            .collect();
        let steps: Vec<String> = (0..60)
            .map(|n| n.to_string())
            .collect();
        let none = DocID::new([9; 16]).to_string();
        [
            (json!([]), "at least one"),
            (json!([{ "form": "Name" }]), "A part is"),
            (json!([{ "button": "" }]), "needs words"),
            (
                json!([{ "tells": "it" }]),
                "no control has that name",
            ),
            (
                json!([{ "button": "More", "name": "it" }, { "tells": "it" }]),
                "changes nothing",
            ),
            (
                json!([{ "button": "More", "name": "it" },
                       { "button": "Less", "name": "it" }]),
                "Two controls have the name",
            ),
            (json!([{ "choice": "Size" }]), "needs options"),
            (json!([nested]), "nest deeper"),
            (json!(many), "at most"),
            (
                json!([{ "slider": "At", "options": steps }]),
                "2 to 50",
            ),
            (
                json!([{ "when": { "x": true },
                         "parts": [{ "text": "Y" }] }]),
                "No control before it",
            ),
            (
                set(json!([{ "doc": id, "tag": "rivers" }])),
                "changes nothing",
            ),
            (
                set(json!([{ "doc": id, "title": " " }])),
                "without a title",
            ),
            (
                set(json!([{ "doc": id, "owner": "me" }])),
                "does not go with \"doc\"",
            ),
            (
                set(json!([{ "owner": "me" }])),
                "nothing of a document",
            ),
            (
                json!([{ "switch": "Large", "sets": [] }]),
                "\"sets\" does not go with \"switch\", only set, name, start",
            ),
            (
                json!([{ "text": "Words.", "name": "it" }]),
                "\"name\" does not go with \"text\", nor does anything",
            ),
            (
                set(json!([{ "doc": none, "tag": "New" }])),
                "the library lacks",
            ),
            (
                set(json!([{ "setting": "passcode", "to": "0" }])),
                "no setting",
            ),
        ]
        .into_iter()
        .for_each(|(parts, why)| {
            let told = made(&service, parts.clone()).unwrap_err();
            assert!(told.contains(why), "{parts}: {told}");
        });
        let other = DeviceID::new([5; 16]);
        let clock = json!({
            "parts": set(json!([{ "setting": "clock", "to": "12 h" }])),
        });
        let told = service
            .composed(&clock, (other, SESSION), &Job::begun(None))
            .unwrap_err();
        assert!(format!("{told:#}").contains("has not told"));
    }

    /// What each state of the first control of `applet` has as its first
    /// value.
    fn pieces(applet: &Applet, control: usize) -> Vec<Piece> {
        applet.controls()[control]
            .states
            .iter()
            .filter_map(|state| match &state.says[0] {
                Value::Config(piece) => Some(piece.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_job_is_offered_changed_and_taken_away() {
        let (_dir, service, _) = served();
        let job = json!({
            "days": ["Monday", "thu"],
            "times": ["18:30", "07:00"],
            "words": "What is new in rivers?",
            "model": "fast",
            "job": "Rivers",
        });
        let parts = json!([{ "switch": "Rivers", "set": [job] }]);
        let applet = made(&service, parts).unwrap();
        let [
            Piece::Routine(1, None),
            Piece::Routine(1, Some(routine)),
        ] = &pieces(&applet, 0)[..]
        else {
            panic!("none, then one: {applet:?}");
        };
        assert_eq!(
            routine.when(Clock::Full),
            "Mondays and Thursdays, 07:00 and 18:30"
        );
        assert_eq!(
            (routine.on, routine.session),
            (Some(DEVICE), SESSION)
        );
        assert_eq!(routine.params.tier, Tier::Fast);
        assert_eq!(routine.words, "What is new in rivers?");
        let mut profile = Profile::default();
        profile.put(Piece::Routine(1, Some(routine.clone())));
        set_so(&service, &profile);
        let told = settings::told(&profile, DEVICE, &[]);
        let line = format!(
            "- \"Rivers\", on: Mondays and Thursdays, 07:00 and 18:30, fast · \
             medium, answered in the session {SESSION}, asked: \"What is new \
             in rivers?\""
        );
        assert!(told.contains(&line), "{told}");
        let parts = json!([
            { "button": "Daily", "set": { "job": "rivers",
                "days": "every day", "title": "The rivers" } },
            { "button": "Stop", "set": { "job": "Rivers", "on": false } },
            { "button": "Remove", "set": { "job": "Rivers",
                "remove": true } },
        ]);
        let applet = made(&service, parts).unwrap();
        let after = |control| pieces(&applet, control)[1].clone();
        let Piece::Routine(1, Some(daily)) = after(0) else {
            panic!("the same one, changed");
        };
        assert_eq!(daily.title, "The rivers");
        assert_eq!(daily.words, routine.words, "as it was");
        assert_eq!(after(1).told(), "Off");
        assert_eq!(after(2), Piece::Routine(1, None));
        let other = json!({ "job": "Rivers", "words": "And <!-- lakes -->?" });
        let button = json!({ "button": "Lakes too", "set": other });
        let applet = made(&service, json!([button])).unwrap();
        let Piece::Routine(1, Some(lakes)) = &pieces(&applet, 0)[1] else {
            panic!("it with other words: {applet:?}");
        };
        assert_eq!(lakes.words, "And <!-- lakes -->?", "all of them");
        assert_eq!(lakes.params, routine.params);
        let choice = json!([{ "choice": "News", "options": [
            { "label": "Short", "set": { "job": "Rivers", "words": "?" } },
            { "label": "Long", "set": other },
        ] }]);
        let why = made(&service, choice).unwrap_err();
        assert!(why.contains("only a button"), "{why}");
    }

    #[test]
    fn a_word_in_another_shape_is_read_in_its_own_or_refused() {
        let (_dir, service, [rivers, _]) = served();
        let set = |set: Json| {
            let parts = json!([{ "switch": "Do", "set": [set] }]);
            made(&service, parts)
        };
        let known = |date: Json| {
            let doc = rivers.to_string();
            json!({ "doc": doc, "date": date, "hidden": "true" })
        };
        let year = set(known(json!(1895))).unwrap();
        let says = &year.controls()[0].states[1].says;
        let date = Fact::Date("1895".into());
        assert!(
            says.contains(&Value::Entry(rivers, date)),
            "{says:?}"
        );
        let hidden = Value::Entry(rivers, Fact::Hidden(true));
        assert!(says.contains(&hidden), "{says:?}");
        let mut doubtful = known(json!("1895"));
        doubtful["hidden"] = json!("perhaps");
        let why = set(doubtful).unwrap_err();
        assert!(
            why.contains("hidden is to be of type boolean"),
            "{why}"
        );
    }

    #[test]
    fn two_jobs_offered_one_after_the_other_can_both_be_had() {
        let (_dir, service, _) = served();
        let offered = |title: &str| {
            let parts = json!([{ "switch": title, "set": { "job": title,
                "times": ["07:00"], "words": "What is new?" } }]);
            made(&service, parts).unwrap()
        };
        let (rivers, lakes) = (offered("Rivers"), offered("Lakes"));
        let mut profile = Profile::default();
        let tap = |applet: &Applet, profile: &mut Profile| {
            let control = applet.controls()[0].clone();
            let was = profile.clone();
            let now = |value: &Value| {
                value.now(|_| None, |part| Some(was.piece(part)))
            };
            control
                .moves(1, &now)
                .into_iter()
                .for_each(|value| {
                    if let Value::Config(piece) = value {
                        profile.put(piece);
                    }
                });
        };
        tap(&rivers, &mut profile);
        tap(&lakes, &mut profile);
        let titles: Vec<&str> = profile
            .routines
            .iter()
            .map(|r| &*r.title)
            .collect();
        assert_eq!(titles, ["Rivers", "Lakes"]);
    }

    #[test]
    fn jobs_offered_at_once_each_have_an_id_of_their_own() {
        let (_dir, service, _) = served();
        let offered = |title: String| {
            let parts = json!([{ "switch": title, "set": { "job": title,
                "times": ["07:00"], "words": "What is new?" } }]);
            given(&made(&service, parts).unwrap())
        };
        let ids: BTreeSet<u16> = thread::scope(|scope| {
            let asked: Vec<_> = (0..12)
                .map(|n| scope.spawn(move || offered(format!("Job {n}"))))
                .collect();
            asked
                .into_iter()
                .map(|asked| asked.join().unwrap())
                .collect()
        });
        assert_eq!(ids.len(), 12);
    }

    #[test]
    fn a_job_that_could_not_run_is_refused() {
        let (_dir, service, _) = served();
        [
            (json!({ "times": ["07:00"] }), "needs words"),
            (json!({ "words": "Hm?" }), "needs times"),
            (
                json!({ "words": "Hm?", "times": ["24:00"] }),
                "1 to 24",
            ),
            (json!({ "words": "Hm?", "times": [] }), "1 to 24"),
            (json!({ "days": ["Noneday"] }), "every day"),
            (json!({ "days": [] }), "every day"),
            (json!({ "model": "best" }), "no model"),
            (json!({ "effort": "most" }), "no effort"),
            (json!({ "remove": true }), "no job"),
        ]
        .into_iter()
        .for_each(|(mut job, why)| {
            job["job"] = "News".into();
            let parts = json!([{ "button": "Do", "set": job }]);
            let told = made(&service, parts).unwrap_err();
            assert!(told.contains(why), "{told}, not {why}");
        });
    }

    #[test]
    fn what_several_controls_would_make_never_shares_an_id() {
        let (_dir, service, _) = served();
        let offer = |title: &str| {
            json!({ "button": title, "set": {
                "job": title, "times": ["07:00"], "words": "What is new?",
            } })
        };
        let panels = json!([{ "edge": "left", "items": ["Pen"] }]);
        let parts = json!([
            { "button": "Reading", "set": {
                "preset": "Reading", "panels": panels } },
            offer("Rivers"),
            offer("Lakes"),
        ]);
        let first = made(&service, parts).unwrap();
        let ids = |applet: &Applet| -> Vec<u16> {
            (0..applet.controls().len())
                .filter_map(|control| match pieces(applet, control)[1] {
                    Piece::Preset(id, _) | Piece::Routine(id, _) => Some(id),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(ids(&first), [1, 2, 3]);
        let args = json!({ "parts": [offer("Seas")] });
        let job = Job::begun(None);
        job.leave(first);
        let second = service
            .composed(&args, (DEVICE, SESSION), &job)
            .unwrap();
        assert_eq!(ids(&second), [4], "nor under one answer");
    }

    #[test]
    fn how_a_control_stands_is_told_as_things_change() {
        let (_dir, service, _) = served();
        let set = json!([{ "setting": "clock", "to": "12 h" }]);
        let parts = json!([{ "button": "12 hours", "set": set }]);
        let applet = made(&service, parts).unwrap();
        let stood = |profile: Profile| {
            set_so(&service, &profile);
            told(&applet, &|value| service.now(value, Some(DEVICE)))
        };
        let mut profile = Profile::default();
        profile.settings.clock = Clock::Half;
        let told_of = stood(profile);
        assert!(
            told_of.contains("\"12 hours\": pressed"),
            "{told_of}"
        );
        let told_of = stood(Profile::default());
        assert!(told_of.contains(": not pressed"), "{told_of}");
        let gone = told(&applet, &|_| None);
        assert!(gone.contains("no longer does"), "{gone}");
    }

    #[test]
    fn a_document_or_an_option_may_be_written_in_other_ways() {
        let (_dir, service, [rivers, lakes]) = served();
        let tags = |docs: Json| {
            let set = json!([{ "docs": docs, "tag": "Water" }]);
            let parts = json!([{ "switch": "Tag water", "set": set }]);
            let applet = made(&service, parts).unwrap();
            applet.controls()[0].states[1]
                .says
                .len()
        };
        let both = json!([rivers.to_string(), lakes.to_string()]);
        assert_eq!(tags(json!(rivers.to_string())), 1);
        assert_eq!(tags(json!(both.to_string())), 2);
        let quiz = |options: Json, at: Json| {
            let parts = json!([
                { "choice": "Order", "name": "n", "options": options,
                  "start": at },
                { "when": { "n": at }, "parts": [{ "text": "Yes." }] },
            ]);
            made(&service, parts).is_ok()
        };
        let words = json!(["It grows.", "It shrinks."]);
        assert!(quiz(words, json!("It shrinks.")));
        assert!(quiz(json!([1, 2, 3]), json!("2")));
        assert!(quiz(json!(["1", "2", "3"]), json!(2)));
        assert!(!quiz(json!(["1", "2", "3"]), json!(4)));
    }
}
