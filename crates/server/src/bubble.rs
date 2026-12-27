//! # Bubble Module
//!
//! The interactive bubbles the agent leaves under an answer, as it writes them
//! with its tool: each says what it is for, makes one change by one button and
//! takes it back, or offers a few ways one thing can be, or only holds back a
//! part of what it says. What else it shows is the agent's to compose, of a
//! few general pieces: words, views of what is changed, in any of its ways,
//! space and lines, and rows, columns and swaps to arrange them in. What a view
//! shows is the tablet's to draw; where it stands, and how large, is not. The
//! agent says what is to be; what is now, and so what taking it back is, the
//! server fills in from what the tablet and the library last said, never the
//! agent. A change of nothing is refused, and so is one of what is not there,
//! and a bubble that does not show what a tap would bring.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::iter;
use std::slice;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use serde_json::Value as Json;
use serde_json::json;
use stepanova_core::applet::Applet;
use stepanova_core::applet::Control;
use stepanova_core::applet::DEPTH;
use stepanova_core::applet::EM;
use stepanova_core::applet::Facet;
use stepanova_core::applet::Group;
use stepanova_core::applet::Label;
use stepanova_core::applet::Look;
use stepanova_core::applet::Now;
use stepanova_core::applet::Part;
use stepanova_core::applet::Place;
use stepanova_core::applet::Sight;
use stepanova_core::applet::State;
use stepanova_core::applet::Told;
use stepanova_core::applet::UNDO;
use stepanova_core::applet::Value;
use stepanova_core::applet::View;
use stepanova_core::codec::bytes;
use stepanova_core::codec::whole;
use stepanova_core::config::Piece;
use stepanova_core::entry::Fact;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Card;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Profile;
use stepanova_core::shelves::Page;
use stepanova_core::version::Line;
use stepanova_ui::bubble::shown::unshown;

use crate::Service;
use crate::form::BEFORE;
use crate::form::SMALL;
use crate::form::formed;
use crate::form::headed;
use crate::form::ruled;
use crate::form::small;
use crate::jobs::Job;
use crate::locked;
use crate::settings;
use crate::shelf::clipped;
use crate::spaces;
use crate::spaces::Founded;
use crate::tools::Kind;
use crate::tools::fits;
use crate::tools::identified;
use crate::tools::meant;
use crate::tools::said;
use crate::tools::word;
use crate::work::TAKES;
use crate::work::facts;
use crate::work::flat;

/* CONSTANTS */

/// What sets something of a document names it by, and what may go with that.
const NAMES: [Kind; 3] = [
    (
        "space",
        &["doc", "docs", "pages", "name", "in", "remove"],
    ),
    ("doc", &TAKES),
    ("docs", &TAKES),
];
/// The most parts one has, the most states a control has, the most things a
/// control changes, the most characters of a label or a title, and the most
/// of what is quoted back to the agent.
const PARTS: usize = 80;
const STATES: usize = 50;
const THINGS: usize = 1_000;
const LABEL: usize = 80;
const QUOTE: usize = 120;
/// The controls, by what each is called to the agent.
const LOOKS: [(&str, Look); 5] = [
    ("button", Look::Button),
    ("switch", Look::Switch),
    ("choice", Look::Choice),
    ("steps", Look::Steps),
    ("check", Look::Check),
];
/// Which way of what a bubble changes a view shows, beside its states, by
/// what the agent calls each.
const SIGHTS: [(&str, Sight); 2] = [("both", Sight::Both), ("now", Sight::Now)];
/// What parts keep to, by what the agent calls each.
const PLACES: [(&str, Place); 3] = [
    ("middle", Place::Middle),
    ("start", Place::Start),
    ("end", Place::End),
];
/// What a view is of, of a job, by what the agent calls each.
const FACETS: [(&str, Facet); 4] = [
    ("prompt", Facet::Words),
    ("time", Facet::Time),
    ("hours", Facet::Hours),
    ("days", Facet::Days),
];
/// What each kind of part says.
const SAYS: [Kind; 8] = [
    ("text", &["align", "size", "pad", "box", "of"]),
    ("when", &["align", "size", "pad", "box", "of"]),
    (
        "column",
        &["align", "size", "gap", "pad", "box", "of"],
    ),
    (
        "view",
        &[
            "lines", "only", "as", "in", "align", "size", "pad", "box", "of",
        ],
    ),
    (
        "label",
        &[
            "weight", "tone", "align", "size", "pad", "box", "of",
        ],
    ),
    (
        "row",
        &[
            "widths", "justify", "align", "size", "gap", "pad", "box", "of",
        ],
    ),
    ("space", &[]),
    ("line", &[]),
];
/// The ways to say what parts keep to, by the plainer word for each.
const ALIKE: [(&str, &str); 6] = [
    ("center", "middle"),
    ("centre", "middle"),
    ("left", "start"),
    ("right", "end"),
    ("top", "start"),
    ("bottom", "end"),
];
/// How large words or parts may be next to those around them, how far apart
/// parts may be, and how wide next to one another, all in ems.
const SIZES: (f64, f64) = (0.6, 3.0);
const GAPS: (f64, f64) = (0.0, 12.0);
const WIDTHS: (f64, f64) = (0.1, 20.0);
/// What an option says: what it is called and sets, or the setting whose ways
/// there are to pick from, or which of them.
const OPTION: [Kind; 2] = [("label", &["set"]), ("setting", &["to"])];
/// What the states of a button are called, where a bubble has parts for
/// each.
const SIDES: [&str; 2] = ["before", "after"];
/// What a view names to be of all that is changed.
const ALL: &str = "all";

/* STRUCTURES */

/// How things are, or are to be: how the tablet is set, if it has told, with
/// the sessions its jobs answer in that are gone, what the library says of
/// the documents looked at so far, and the ids given to new spaces, if the
/// tablet shows any.
#[derive(Clone, Default)]
struct World {
    cards: BTreeMap<DocID, Card>,
    founded: Option<Founded>,
    profile: Option<Profile>,
    gone: Vec<DocID>,
}

/// Makes an applet of what the agent wrote: `sides` is what the states of
/// its control are called, once that is made.
struct Composer<'a> {
    control: Option<Control>,
    asker: (DeviceID, DocID),
    service: &'a Service,
    sides: Vec<String>,
    own: Vec<u16>,
    parts: usize,
    job: &'a Job,
    now: World,
}

/* Utilities for Service */

impl Service {
    /// The interactive bubble `args` describe, for the tablet and the session
    /// of `asker`, under the answer of `job`: one at a time, and again if a
    /// file was taken in meanwhile, so that no two things offered have the
    /// same id.
    pub(crate) fn composed(
        &self,
        args: &Json,
        asker: (DeviceID, DocID),
        job: &Job,
    ) -> Result<Applet> {
        let _one = locked(&self.composing);
        loop {
            let spent = self.tables().spent(asker.0)?;
            let applet = self.draft(args, (asker, spent), job)?;
            let to = given(&applet);
            if self
                .tables()
                .spend(asker.0, (spent, to))?
            {
                return Ok(applet);
            }
        }
    }

    /// The same, all ids up to `spent` being given.
    fn draft(
        &self,
        args: &Json,
        (asker, spent): ((DeviceID, DocID), u16),
        job: &Job,
    ) -> Result<Applet> {
        let mut profile = self.profile(asker.0)?;
        if let Some(profile) = &mut profile {
            profile.spent = profile.spent.max(spent);
        }
        let gone = profile
            .as_ref()
            .map(|profile| self.gone(profile))
            .transpose()?;
        let now = World {
            gone: gone.unwrap_or_default(),
            cards: BTreeMap::new(),
            founded: self
                .spaces(asker.0)
                .map(|_| Founded::new()),
            profile,
        };
        let args = &asked(args);
        let mut composer = Composer {
            sides: Vec::new(),
            own: Vec::new(),
            service: self,
            control: None,
            parts: 0,
            asker,
            job,
            now,
        };
        let control = composer.control(args)?;
        composer.control = Some(control.clone());
        let under = composer.subtitle(&args["subtitle"])?;
        let parts = match &args["parts"] {
            Json::Null => {
                let whole = Applet {
                    parts: vec![Part::Control(control.clone())],
                    own: composer.own.clone(),
                };
                formed(control, under, &self.things(&whole, asker.0))
            },
            parts => {
                let more = composer.all(parts, 1)?;
                ruled(headed(control, under), more)
            },
        };
        let own = composer.own;
        let applet = Applet { parts, own };
        self.shown(&applet, asker.0)?;
        let held: Applet = whole(&bytes(&applet))
            .context("Its parts nest deeper than a bubble holds.")?;
        if held != applet {
            bail!("It holds something a bubble cannot.");
        }
        Ok(applet)
    }

    /// Fails if `applet` does not show all that a tap on it would bring on
    /// tablet `device`, or has it too small to read: the person is to see what
    /// they agree to.
    fn shown(&self, applet: &Applet, device: DeviceID) -> Result<()> {
        let least = applet
            .parts
            .iter()
            .map(|part| smallest(part, 1.0))
            .fold(1.0, f64::min);
        if least < SIZES.0 - 0.001 {
            bail!(
                "Sizes within sizes multiply, and some of it comes to \
                 {least:.2} of the size of an answer: too small to read. Keep \
                 all of it at {} or more.",
                SIZES.0
            );
        }
        let missing = unshown(applet, &self.things(applet, device));
        let missing: Vec<String> = missing
            .iter()
            .map(|(told, facet)| match facet {
                Some(facet) => {
                    format!("{}, its {}", told.name, word(&FACETS, facet))
                },
                None => told.name.clone(),
            })
            .collect();
        if !missing.is_empty() {
            bail!(
                "A tap would change what the bubble does not show before it, \
                 and the user is to see what they agree to. Have a view of \
                 each there from the start, or leave the change out: {}. \
                 Options show it themselves if they are the ways of one \
                 setting, called what Settings calls them.",
                missing.join("; ")
            );
        }
        Ok(())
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

    fn part(&mut self, given: &Json, deep: u8) -> Result<Part> {
        self.parts += 1;
        if self.parts > PARTS {
            bail!("A bubble has at most {PARTS} parts.");
        }
        if given.is_array() {
            return Ok(Part::Group(Group {
                parts: self.all(given, deep + 1)?,
                ..Group::default()
            }));
        }
        if let Some(text) = given.as_str() {
            return self.text(text);
        }
        let given = &fits(given, &SAYS)?;
        let has = |word: &str| given.get(word).is_some();
        if has("row") || has("column") {
            return self
                .group(given, deep)
                .map(Part::Group);
        }
        if let Some(space) = measure(given, "space", GAPS)? {
            return Ok(Part::Space(space));
        }
        if given["line"] == true {
            return Ok(Part::Line);
        }
        if let Some(words) = said(given, "label") {
            return self.label(words, given);
        }
        let own = if let Some(text) = said(given, "text") {
            self.text(text)?
        } else if let Some(states) = given.get("when") {
            self.each(states, deep + 1)?
        } else if has("view") {
            self.view(given).map(Part::Shows)?
        } else {
            bail!(
                "A part is Markdown, a list of parts, or a text, label, view, \
                 row, column, when, space or line: {}",
                clipped(&given.to_string(), QUOTE)
            );
        };
        self.set(own, given)
    }

    /// `part` as `given` has it set, if that says more than what it is.
    fn set(&self, part: Part, given: &Json) -> Result<Part> {
        let group = self.styled(given, vec![part])?;
        let plain = Group {
            parts: group.parts.clone(),
            ..Group::default()
        };
        Ok(match group == plain {
            true => group
                .parts
                .into_iter()
                .next()
                .context("One part.")?,
            false => Part::Group(group),
        })
    }

    /// `parts` one below the other, as `given` has them set.
    fn styled(&self, given: &Json, parts: Vec<Part>) -> Result<Group> {
        let usual = Group::default();
        Ok(Group {
            size: measure(given, "size", SIZES)?.unwrap_or(usual.size),
            gap: measure(given, "gap", GAPS)?.unwrap_or(usual.gap),
            pad: measure(given, "pad", GAPS)?.unwrap_or(usual.pad),
            boxed: given["box"].as_bool() == Some(true),
            place: aligned(given, "align")?,
            of: given
                .get("of")
                .map(|name| self.side(name))
                .transpose()?,
            parts,
            ..usual
        })
    }

    /// `words` in the type of the interface, as `given` has them set: small
    /// and grey if it does not say.
    fn label(&self, words: &str, given: &Json) -> Result<Part> {
        let strong = match said(given, "weight") {
            None | Some("regular") => false,
            Some("strong" | "bold") => true,
            Some(other) => {
                bail!("weight is \"regular\" or \"strong\": {other:?}")
            },
        };
        let quiet = match said(given, "tone") {
            None => !strong,
            Some("quiet" | "grey" | "gray") => true,
            Some("dark" | "black") => false,
            Some(other) => {
                bail!("tone is \"quiet\" or \"dark\": {other:?}")
            },
        };
        let label = Label {
            size: measure(given, "size", SIZES)?.unwrap_or(SMALL),
            words: labelled(words)?,
            strong,
            quiet,
        };
        let mut rest = given.clone();
        if let Some(rest) = rest.as_object_mut() {
            rest.remove("size");
        }
        self.set(Part::Label(label), &rest)
    }

    /// Parts side by side, or one below the other, as `given` arranges them.
    fn group(&mut self, given: &Json, deep: u8) -> Result<Group> {
        let across = given.get("row").is_some();
        let listed = if across { &given["row"] } else { &given["column"] };
        let parts = self.all(listed, deep + 1)?;
        let widths = given["widths"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|wide| match wide.as_str().map(str::trim) {
                Some("fit") => Ok(0),
                _ => counted(wide, WIDTHS)
                    .context("widths are numbers from 0.1 to 20, or \"fit\"."),
            })
            .collect::<Result<Vec<u16>>>()?;
        if !widths.is_empty() && widths.len() != parts.len() {
            bail!(
                "widths needs one for each of the {} parts of the row.",
                parts.len()
            );
        }
        Ok(Group {
            along: aligned(given, "justify")?,
            across,
            widths,
            ..self.styled(given, parts)?
        })
    }

    /// The state of the control that `name` is what it is called.
    fn side(&self, name: &Json) -> Result<u16> {
        let name = plainly(name).unwrap_or_default();
        let at = self
            .sides
            .iter()
            .position(|side| *side == name)
            .with_context(|| {
                format!("{name:?} is none of {}.", self.known())
            })?;
        Ok(u16::try_from(at)?)
    }

    /// What the states of the control are called, for the agent.
    fn known(&self) -> String {
        format!("\"{}\"", self.sides.join("\", \""))
    }

    /// `markdown` as a part, with the drawings made where it says so.
    fn text(&self, markdown: &str) -> Result<Part> {
        let text = self.job.placed(markdown);
        let blocks = self
            .service
            .set(&text, Some(self.job))?;
        Ok(Part::Text(blocks))
    }

    /// The line right under the title, as `given` has it, if it has one: how
    /// things are, in a sentence of the tablet's own or in words for each
    /// state of the control. Words that never change would only explain.
    fn subtitle(&mut self, given: &Json) -> Result<Option<Part>> {
        let states = given.get("when").unwrap_or(given);
        let mut sides = self.sides.iter().map(|name| {
            states
                .get(name)
                .and_then(Json::as_str)
        });
        let first = sides.next().flatten();
        let same = first.is_some() && sides.all(|words| words == first);
        if same || given.is_string() {
            bail!(
                "subtitle tells how things are, so it turns with the \
                 control: give other words for each side of the change, \
                 {{\"before\": \"…\", \"after\": \"…\"}}, or for each \
                 option by its label, or a view, or leave it out."
            );
        }
        match given {
            Json::Null => Ok(None),
            given if given.get("view").is_some() => {
                self.sentence(given).map(Some)
            },
            _ => self
                .sided(states, |composer, own| {
                    let own = match own.as_str() {
                        Some(words) => composer.label(words, &Json::Null)?,
                        None => composer.sentence(own)?,
                    };
                    Ok(vec![own])
                })
                .context("subtitle is a view, or words for each side")
                .map(Some),
        }
    }

    /// How the thing the view `given` is of is, in a sentence of the tablet's
    /// own, small and grey.
    fn sentence(&mut self, given: &Json) -> Result<Part> {
        let view = self.view(&fits(given, &SAYS)?)?;
        let words = View {
            words: true,
            ..view
        };
        Ok(small(Part::Shows(words)))
    }

    /// What `given` has for each state of the control, of which only that of
    /// the one that holds is to show.
    fn each(&mut self, given: &Json, deep: u8) -> Result<Part> {
        self.sided(given, |composer, own| match own {
            Json::Array(_) => composer.all(own, deep + 1),
            own => Ok(vec![composer.part(own, deep + 1)?]),
        })
    }

    /// For each state of the control what `set` makes of what `given` has for
    /// that, by what it is called: nothing where it has nothing.
    fn sided(
        &mut self,
        given: &Json,
        mut set: impl FnMut(&mut Self, &Json) -> Result<Vec<Part>>,
    ) -> Result<Part> {
        let given = given
            .as_object()
            .filter(|given| !given.is_empty())
            .with_context(|| {
                format!("when has parts for each of {}.", self.known())
            })?;
        let names = self.sides.clone();
        if let Some(other) = given
            .keys()
            .find(|name| !names.contains(name))
        {
            bail!("when has {other:?}, and is of {}.", self.known());
        }
        let states = names
            .iter()
            .map(|name| match given.get(name) {
                Some(own) => set(self, own),
                None => Ok(Vec::new()),
            })
            .collect::<Result<Vec<Vec<Part>>>>();
        Ok(Part::Each(states?))
    }

    /// A view of what the control changes, of that which `given` names.
    fn view(&self, given: &Json) -> Result<View> {
        let sight = match &given["as"] {
            Json::Null => Sight::Now,
            name => match self.side(name) {
                Ok(state) => Sight::State(state),
                Err(_) => {
                    let name = plainly(name).unwrap_or_default();
                    meant(&SIGHTS, &name).with_context(|| {
                        format!("Nor is it one of {}.", self.known())
                    })?
                },
            },
        };
        let words = match said(given, "in") {
            None | Some("picture") => false,
            Some("words") => true,
            Some(other) => bail!("in is \"words\" or \"picture\": {other:?}"),
        };
        let named: Vec<&str> = given["view"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
            .collect();
        let things = self.things();
        let of: Vec<&(u16, Vec<&Value>)> = things
            .iter()
            .filter(|(_, ways)| {
                named.iter().any(|name| {
                    *name == ALL
                        || ways
                            .iter()
                            .any(|way| means(name, way))
                })
            })
            .collect();
        let names = |of: &[&(u16, Vec<&Value>)]| -> Vec<String> {
            let names: BTreeSet<String> = of
                .iter()
                .filter_map(|(_, ways)| {
                    ways.iter()
                        .map(|way| way.name())
                        .max_by_key(String::len)
                })
                .collect();
            names.into_iter().collect()
        };
        if of.is_empty() {
            bail!(
                "view names nothing that is changed here: {}",
                names(&things.iter().collect::<Vec<_>>()).join(", ")
            );
        }
        let docs = of
            .iter()
            .all(|(_, ways)| ways[0].doc().is_some());
        if of.len() > 1 && !docs {
            bail!(
                "A view shows one thing, or documents. Give each its own, \
                 where it stands best: {}",
                names(&of).join(", ")
            );
        }
        let facet = said(given, "only")
            .map(|only| meant(&FACETS, only))
            .transpose()?;
        if facet.is_some()
            && !of
                .iter()
                .any(|(_, ways)| asks(ways[0]))
        {
            bail!("only is of a view of a scheduled job.");
        }
        let lines = match &given["lines"] {
            Json::Null => 0,
            lines => lines
                .as_u64()
                .and_then(|lines| u16::try_from(lines).ok())
                .filter(|lines| *lines > 0)
                .context("lines is how many of the prompt show, from 1 on.")?,
        };
        Ok(View {
            which: of
                .iter()
                .map(|(at, _)| *at)
                .collect(),
            facet,
            lines,
            sight,
            words,
        })
    }

    /// What the control changes that is not the bubble's own, each by its
    /// place, in each of its ways.
    fn things(&self) -> Vec<(u16, Vec<&Value>)> {
        let Some(control) = &self.control else {
            return Vec::new();
        };
        let ways = |at: usize| -> Vec<&Value> {
            control
                .states
                .iter()
                .filter_map(|state| state.says.get(at))
                .collect()
        };
        (0..control.states[0].says.len())
            .filter_map(|at| Some((u16::try_from(at).ok()?, ways(at))))
            .filter(|(_, ways)| !matches!(ways[0], Value::Own(..)))
            .collect()
    }

    /// The control `given` describes: a button, or, if it has options, a
    /// choice of those.
    fn control(&mut self, given: &Json) -> Result<Control> {
        let options = given["options"].as_array();
        let setting = options
            .into_iter()
            .flatten()
            .find_map(|option| said(option, "setting"));
        let title = said(given, "title")
            .or(setting)
            .context("Give it a title: what it is for, in a few words.")?;
        let title = labelled(title)?;
        let offered = options
            .map(|options| {
                options
                    .iter()
                    .map(offers)
                    .collect::<Result<Vec<Vec<(String, Json)>>>>()
            })
            .transpose()?
            .map(|options| options.concat());
        let picks = offered.is_some();
        let words = said(given, "button");
        let (look, states) = match (offered, words) {
            (Some(_), Some(_)) => {
                bail!("Give a button or options, and not both.")
            },
            (Some(options), None) => {
                let steps = given["steps"].as_bool() == Some(true);
                let look = if steps { Look::Steps } else { Look::Choice };
                (look, options)
            },
            (None, None) => bail!(
                "Give the word on its button, or options, each with a label."
            ),
            (None, Some(words)) => {
                let back = match (said(given, "undo"), given.get("set")) {
                    (Some(undo), _) => labelled(undo)?,
                    (None, Some(_)) => UNDO.to_owned(),
                    (None, None) => "Hide".to_owned(),
                };
                let there = (labelled(words)?, given["set"].clone());
                (Look::Button, vec![(back, Json::Null), there])
            },
        };
        if !(2..=STATES).contains(&states.len()) {
            bail!("It has 2 to {STATES} options.");
        }
        let changes = states
            .iter()
            .any(|(_, set)| !set.is_null());
        let states = match changes {
            true => self
                .changing(&states, picks)
                .with_context(|| format!("\"{title}\""))?,
            false => self.showing(states, &given["start"])?,
        };
        let new = |value: &Value| {
            matches!(value, Value::Config(Piece::Routine(_, None)))
        };
        if picks
            && states
                .iter()
                .any(|state| state.says.iter().any(new))
        {
            bail!("makes a job or removes one, which only a button can.");
        }
        self.sides = match picks {
            true => states
                .iter()
                .map(|state| state.label.clone())
                .collect(),
            false => SIDES.map(str::to_owned).into(),
        };
        Ok(Control {
            label: title,
            states,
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
                let made = self
                    .now
                    .drafted(items(set), self.asker)?;
                self.now
                    .founded
                    .clone_from(&made.0.founded);
                Ok(made)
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
                        | Piece::Spaces(_)
                        | Piece::Pages(_),
                    ),
                ] => BEFORE.into(),
                [value] => value.told(self.now.clock()),
                _ => BEFORE.into(),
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
        let space = plainly(&item["space"]);
        let item = &fits(item, &NAMES)?;
        let docs = documents(item)?;
        if let Some(way) = space {
            return self.house((&way, item), &docs);
        }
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
        if self.founded.is_none()
            && profile
                .pages
                .iter()
                .any(Page::late)
        {
            bail!(
                "cannot be: the tablet is too old a build to have spaces, or \
                 pages with names."
            );
        }
        Ok(part.map(|part| Value::Config(profile.piece(part))))
    }

    /// Has the space at the end of `way` be as `item` says, and hold `docs`:
    /// what that is of.
    fn house(
        &mut self,
        (way, item): (&str, &Json),
        docs: &[DocID],
    ) -> Result<Vec<Value>> {
        let (Some(profile), Some(founded)) =
            (&mut self.profile, &mut self.founded)
        else {
            bail!("cannot be: the tablet is too old a build to have spaces.");
        };
        let parts = spaces::set(profile, founded, (way, item), docs)?;
        Ok(parts
            .into_iter()
            .map(|part| Value::Config(profile.piece(part)))
            .collect())
    }
}

/// `given`, or, if all it asks is yes or no to one way of a setting that has a
/// few, the ways there are, for the user to pick one: the setting says what
/// they are and which holds, so what else is given has nothing to add.
fn asked(given: &Json) -> Json {
    let [set] = items(&given["set"]) else {
        return given.clone();
    };
    let way = json!({ "setting": set["setting"] });
    let alone = given["options"].is_null() && given["parts"].is_null();
    match alone && set["to"].is_string() && settings::ways(&way).is_ok() {
        true => json!({ "options": [way] }),
        false => given.clone(),
    }
}

/// The options `option` stands for, each by its label and what it sets: more
/// than one if it only names a setting, whose ways they are.
fn offers(option: &Json) -> Result<Vec<(String, Json)>> {
    let option = fits(option, &OPTION)?;
    if option["setting"].is_string() {
        return settings::ways(&option);
    }
    let name = option
        .get("label")
        .unwrap_or(&option);
    let name = plainly(name).context("Each option needs a label.")?;
    Ok(vec![(labelled(&name)?, option["set"].clone())])
}

/// Whether `value` is of a scheduled job.
fn asks(value: &Value) -> bool {
    matches!(value, Value::Config(Piece::Routine(..)))
}

/// The highest id that anything `applet` would make has, so that no other
/// is given it: 0 if it makes nothing.
pub(crate) fn given(applet: &Applet) -> u16 {
    applet
        .controls()
        .into_iter()
        .flat_map(|control| &control.states)
        .flat_map(|state| &state.says)
        .filter_map(|value| match value {
            Value::Config(Piece::Preset(id, _) | Piece::Routine(id, _)) => {
                Some(*id)
            },
            Value::Config(Piece::Spaces(spaces)) => Some(spaces.highest()),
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

/// Whether `name`, as the agent wrote it, means what `value` is of: what
/// Settings or the library calls that, or some of it, or the document.
fn means(name: &str, value: &Value) -> bool {
    let name = name.trim().to_lowercase();
    name.chars().count() >= 3
        && value
            .name()
            .to_lowercase()
            .contains(&name)
        || value.doc().is_some() && identified(&name).ok() == value.doc()
}

/// What `set` lists: nothing if there is none, or itself if it is no list.
fn items(set: &Json) -> &[Json] {
    match set {
        Json::Array(items) => items,
        Json::Null => &[],
        one => slice::from_ref(one),
    }
}

/// What `given` says under `word` its parts keep to, if it does.
fn aligned(given: &Json, word: &str) -> Result<Option<Place>> {
    said(given, word)
        .map(|place| {
            let plain = ALIKE
                .iter()
                .find(|(other, _)| *other == place);
            meant(&PLACES, plain.map_or(place, |(_, plain)| *plain))
        })
        .transpose()
}

/// How small the smallest of `part` is, what is around it being `size`.
fn smallest(part: &Part, size: f64) -> f64 {
    let own = match part {
        Part::Group(group) => size * f64::from(group.size) / f64::from(EM),
        _ => size,
    };
    part.parts()
        .into_iter()
        .map(|part| smallest(part, own))
        .fold(own, f64::min)
}

/// What `given` says under `word`, a number of ems from `least` to `most`, in
/// hundredths of one, if it does.
fn measure(
    given: &Json,
    word: &str,
    (least, most): (f64, f64),
) -> Result<Option<u16>> {
    given
        .get(word)
        .map(|number| {
            counted(number, (least, most)).with_context(|| {
                format!("{word} is a number from {least} to {most}.")
            })
        })
        .transpose()
}

/// `number`, from `least` to `most`, in hundredths.
fn counted(number: &Json, (least, most): (f64, f64)) -> Option<u16> {
    number
        .as_f64()
        .filter(|number| (least..=most).contains(number))
        .map(|number| (number * f64::from(EM)).round() as u16)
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
            let kind = word(&LOOKS, &control.look);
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
        (Look::Button, [_, there]) if control.label.is_empty() => {
            format!("\"{}\"", there.label)
        },
        (Look::Button, [_, there]) => {
            format!("\"{}\", \"{}\"", control.label, there.label)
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
    let at = match (control.look, control.chosen(now)) {
        (_, None) if control.open(now) => "at none of them".into(),
        (_, None) => {
            return "greyed out, as something it changes was changed since"
                .into();
        },
        (Look::Button, Some(0)) if two => "not pressed".into(),
        (Look::Button, Some(_)) if two => "pressed".into(),
        (_, Some(at)) => format!("at \"{}\"", control.states[at].label),
    };
    match control.open(now) {
        true => at,
        false => format!("{at}, and greyed out, as the library is full"),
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
    use stepanova_core::config::PARTS;
    use stepanova_core::config::Piece;
    use stepanova_core::meta::Work;
    use stepanova_core::profile::Clock;
    use stepanova_core::profile::Size;
    use stepanova_core::session::Tier;
    use stepanova_core::spaces::HOME;
    use stepanova_core::spaces::Spaces;
    use stepanova_core::version::Head;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Hello;
    use stepanova_core::wire::Request;
    use stepanova_core::wire::Response;
    use stepanova_ui::bubble::shown::subtitle;
    use tempfile::TempDir;
    use tempfile::tempdir;

    use crate::db::Db;
    use crate::layout;
    use crate::tools::test::names;
    use crate::tools::test::spells;
    use crate::tools::test::tells;

    #[test]
    fn the_agent_is_told_every_part_there_is() {
        assert!(spells("bubble", &SAYS) && spells("bubble", &OPTION));
        assert!(tells("bubble", &SIGHTS) && names("bubble", &PLACES));
        assert!(names("bubble", &FACETS));
        assert!(tells("bubble", &SIDES.map(|side| (side, ()))));
        assert!(!tells("bubble", &[("lever", Look::Button)]));
    }

    pub(crate) const DEVICE: DeviceID = DeviceID::new([4; 16]);
    const SESSION: DocID = DocID::new([6; 16]);

    /// A server that knows how [`DEVICE`] is set, and holds two documents,
    /// the first tagged "Rivers".
    pub(crate) fn served() -> (TempDir, Arc<Service>, [DocID; 2]) {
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

    /// Has the server greeted by [`DEVICE`], of this build.
    pub(crate) fn greeted(service: &Arc<Service>) {
        let hello = Request::Hello(Hello::ours(DEVICE));
        let greeted = service.serve(hello, true);
        assert!(
            matches!(greeted, Response::Hello(_)),
            "{greeted:?}"
        );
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

    /// A view of each thing that `sets` set.
    fn viewed(sets: &[&Json]) -> Json {
        let of = |item: &Json| match item {
            item if item["space"].is_string() => "Spaces".into(),
            item if item["doc"].is_string() => item["doc"].clone(),
            item if !item["docs"].is_null() => item["docs"].clone(),
            item if item["setting"].is_string() => item["setting"].clone(),
            item if item["job"].is_string() => item["job"].clone(),
            item => ["preset", "pages", "panels"]
                .into_iter()
                .find(|word| !item[word].is_null())
                .unwrap_or_default()
                .into(),
        };
        sets.iter()
            .flat_map(|set| items(set))
            .map(|item| json!({ "view": of(item), "as": "both" }))
            .collect()
    }

    /// The bubble `args` describe, called "Trial", and with a view of each
    /// thing it sets, if they do not say, or why there is none.
    fn made(service: &Service, mut args: Json) -> Result<Applet, String> {
        if args["title"].is_null() {
            args["title"] = "Trial".into();
        }
        if args["parts"].is_null() && !args["set"].is_null() {
            args["parts"] = viewed(&[&args["set"]]);
        }
        service
            .composed(&args, (DEVICE, SESSION), &Job::begun(None))
            .map_err(|error| format!("{error:#}"))
    }

    /// One whose button makes the change `set`.
    fn setting(service: &Service, set: Json) -> Result<Applet, String> {
        made(service, json!({ "button": "Do", "set": set }))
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
        let set = json!({ "doc": rivers.to_string(), "tag": "Water" });
        let button = |label: &str| {
            made(&service, json!({ "button": label, "set": set }))
        };
        let applet = button("Add").unwrap();
        assert_eq!(labels(applet.controls()[0]), [UNDO, "Add"]);
        assert_eq!(applet.controls()[0].label, "Trial");
        assert!(button(&"a".repeat(LABEL)).is_ok());
        let long = button(&"a".repeat(LABEL + 1)).unwrap_err();
        assert!(long.contains("81 characters"), "{long}");
        let args = json!({ "title": "b".repeat(LABEL + 1), "button": "Add" });
        let long = made(&service, args).unwrap_err();
        assert!(long.contains("81 characters"), "{long}");
    }

    #[test]
    fn a_bubble_is_put_together_as_the_agent_likes() {
        let (_dir, service, [rivers, lakes]) = served();
        let args = json!({
            "title": "Water\non one shelf", "button": "Tag", "undo": "Untag",
            "set": [
                { "docs": [rivers.to_string(), lakes.to_string()],
                  "tag": "Water" },
                { "setting": "clock", "to": "12 h" },
            ],
            "parts": [
                { "view": ["Clock"], "in": "words" },
                "Two of them.",
                { "row": [{ "label": "One" }, [{ "text": "Two" }]],
                  "widths": ["fit", 3], "align": "bottom", "gap": 2.5,
                  "justify": "center" },
                { "space": "2" }, { "line": true },
                { "when": { "after": "They stand together." },
                  "align": "middle" },
                { "column": [{ "view": "tag", "as": "after" }],
                  "of": "after", "box": true, "align": "middle" },
                { "view": "water", "as": "both", "size": 1.2 },
            ],
        });
        let applet = made(&service, args).unwrap();
        let [
            Part::Control(control),
            Part::Space(_),
            Part::Line,
            Part::Space(_),
            Part::Shows(clock),
            Part::Text(_),
            Part::Group(row),
            Part::Space(200),
            Part::Line,
            Part::Group(swap),
            Part::Group(then),
            Part::Group(large),
        ] = &applet.parts[..]
        else {
            panic!("the button first, then as written: {applet:?}");
        };
        assert_eq!(control.look, Look::Button);
        assert_eq!(control.label, "Water on one shelf");
        assert_eq!(labels(control), ["Untag", "Tag"]);
        assert_eq!(clock.which[..], [2], "of three things the last");
        assert!(clock.words && clock.sight == Sight::Now);
        let one = Label {
            words: "One".into(),
            strong: false,
            quiet: true,
            size: 90,
        };
        assert_eq!(row.parts[0], Part::Label(one));
        assert!(row.across && row.place == Some(Place::End));
        assert_eq!((row.gap, row.along), (250, Some(Place::Middle)));
        assert_eq!(row.widths, [0, 300]);
        assert!(
            matches!(&row.parts[1], Part::Group(down) if !down.across),
            "a list in a row is a column"
        );
        let [Part::Each(held)] = &swap.parts[..] else {
            panic!("kept to the middle: {swap:?}");
        };
        let [before, after] = &held[..] else {
            panic!("a part for each state: {held:?}");
        };
        assert_eq!(swap.place, Some(Place::Middle));
        assert!(before.is_empty() && after.len() == 1);
        assert!(then.boxed && then.of == Some(1));
        let view = View {
            sight: Sight::State(1),
            which: vec![0, 1],
            words: false,
            facet: None,
            lines: 0,
        };
        assert_eq!(
            then.parts,
            [Part::Shows(view)],
            "both documents, by a word for what is set of them"
        );
        let [Part::Shows(all)] = &large.parts[..] else {
            panic!("a view, larger: {large:?}");
        };
        assert_eq!((all.sight, large.size), (Sight::Both, 120));
        let told = told(&applet, &|value| service.now(value, Some(DEVICE)));
        assert!(
            told.starts_with(
                "- button \"Water on one shelf\", \"Tag\": not pressed"
            ),
            "{told}"
        );
    }

    #[test]
    fn a_button_says_what_was_and_what_is_to_be() {
        let (_dir, service, [rivers, lakes]) = served();
        let args = json!({
            "parts": ["Set in $x$ **bold**.", { "view": "text" },
                      { "view": ["tag", "title"] }],
            "button": "Large text, tagged", "set": [
                { "setting": "text of answers", "to": "large" },
                { "setting": "clock", "to": "24 h" },
                { "docs": [rivers.to_string(), lakes.to_string()],
                  "tag": "rivers" },
                { "doc": format!("stepanova:{lakes}"),
                  "title": "On Still Water" },
            ],
        });
        let applet = made(&service, args).unwrap();
        let [
            Part::Control(button),
            Part::Space(_),
            Part::Line,
            ..,
        ] = &applet.parts[..]
        else {
            panic!("a line, and what is under it: {applet:?}");
        };
        assert!(matches!(applet.parts[4], Part::Text(_)));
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
            "- button \"Trial\", \"Large text, tagged\": not pressed\n  \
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
            let applet = made(&service, json!({ "options": options }))?;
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
    fn a_setting_is_picked_from_all_it_can_be() {
        let (_dir, service, _) = served();
        let picks = |args: Json| {
            service
                .composed(&args, (DEVICE, SESSION), &Job::begun(None))
                .map_err(|error| format!("{error:#}"))
        };
        PARTS
            .iter()
            .filter(|part| !part.choices().is_empty())
            .for_each(|part| {
                let options = json!([{ "setting": part.name() }]);
                let applet = picks(json!({ "options": options })).unwrap();
                let control = applet.controls()[0];
                assert_eq!(control.label, part.name());
                let ways: Vec<Vec<Value>> = part
                    .choices()
                    .into_iter()
                    .map(|way| vec![Value::Config(way)])
                    .collect();
                let says = control
                    .states
                    .iter()
                    .map(|state| state.says.clone());
                assert_eq!(says.collect::<Vec<_>>(), ways);
            });
        let some = json!({
            "title": "How it turns",
            "options": [{ "setting": "Rotation", "to": "Automatic" },
                        { "setting": "Rotation", "to": "Locked upright" }],
        });
        let some = picks(some).unwrap();
        assert_eq!(some.controls()[0].label, "How it turns");
        assert_eq!(
            labels(some.controls()[0]),
            ["Automatic", "Locked upright"]
        );
        let why = |setting: &str| {
            let options = json!([{ "setting": setting }]);
            picks(json!({ "options": options })).unwrap_err()
        };
        assert!(why("Time zone").contains("too many things"));
        assert!(why("Passcode").contains("no setting"));
    }

    #[test]
    fn a_bubble_comes_made_for_what_it_changes() {
        let (_dir, service, [rivers, _]) = served();
        let formed = |title: &str, set: Json| {
            let args = json!({ "title": title, "button": "Do", "set": [set] });
            let asker = (DEVICE, SESSION);
            service
                .composed(&args, asker, &Job::begun(None))
                .unwrap()
        };
        let picked = |applet: &Applet, labels: &[&str]| {
            let [Part::Control(control)] = &applet.parts[..] else {
                panic!("only the control: {applet:?}");
            };
            assert_eq!(control.look, Look::Choice);
            assert_eq!(self::labels(control), labels);
        };
        let panels = json!([{ "edge": "right", "items": ["Pen", "Eraser"] }]);
        let pens = json!({ "panels_of": "pdfs", "panels": panels });
        picked(
            &formed("Two tools", pens),
            &[BEFORE, "From now on"],
        );
        let right = json!({ "doc": rivers.to_string(), "title": "Rivers" });
        picked(
            &formed("As printed", right),
            &[BEFORE, "From now on"],
        );
        let upright = json!({ "setting": "rotation", "to": "locked upright" });
        let turned = formed("Upright", upright);
        assert_eq!(
            turned.controls()[0].states.len(),
            5,
            "all there are"
        );
        let tagged = json!({ "doc": rivers.to_string(), "tag": "Water" });
        let line = formed("Water", tagged).parts;
        assert!(
            matches!(line[..], [Part::Control(_), Part::Space(0), _]),
            "a sentence under its name: {line:?}"
        );
        let job = json!({ "job": "Rivers", "days": "every day",
                          "times": ["07:00"], "words": "What is new?" });
        let under = |applet: &Applet| match &applet.parts[..] {
            [
                Part::Control(_),
                Part::Space(_),
                Part::Line,
                Part::Space(_),
                one,
            ] => one.clone(),
            other => panic!("a line, and what is under it: {other:?}"),
        };
        let made = formed("Rivers", job.clone());
        assert!(
            matches!(under(&made), Part::Group(row) if row.across),
            "when, and what"
        );
        let mut profile = Profile::default();
        profile.put(pieces(&made)[1].clone());
        set_so(&service, &profile);
        let otherwise = |key: &str, to: Json| {
            formed("Other", json!({ "job": "Rivers", key: to }))
        };
        let later = otherwise("times", json!(["08:00"]));
        picked(&later, &[BEFORE, "From now on"]);
        let words = under(&otherwise("words", json!("What was?")));
        assert!(
            matches!(words, Part::Shows(_)),
            "what alone: {words:?}"
        );
        let all = json!({ "show": "all", "title": "All" });
        let water = json!({ "tag": "Water", "title": "Water" });
        let one = formed("All", json!({ "pages": [all] }));
        profile.put(pieces(&one)[1].clone());
        set_at(&service, &profile, Stamp(3));
        let added = formed("Water", json!({ "pages": [all, water] }));
        assert!(
            matches!(under(&added), Part::Group(_)),
            "all in one row"
        );
        let off = otherwise("on", json!(false)).parts;
        assert_eq!(off.len(), 3, "a sentence: {off:?}");
    }

    #[test]
    fn what_stands_under_a_line_is_past_a_rule_while_it_is_there() {
        let (_dir, service, _) = served();
        let under = |parts: Json| {
            let args = json!({ "title": "Solution", "button": "Show",
                               "parts": parts });
            made(&service, args)
                .unwrap()
                .parts
                .split_off(1)
        };
        let words = "They meet.";
        let shown = under(json!([{ "when": { "before": "One.",
                                             "after": words } }, "Two."]));
        let own = under(json!([{ "line": true }, { "space": 1 }, "One."]));
        let hidden = under(json!([{ "when": { "after": words } }]));
        let rule = |parts: &[Part]| {
            matches!(
                parts,
                [Part::Space(_), Part::Line, Part::Space(_), _, ..]
            )
        };
        assert!(rule(&shown) && rule(&own));
        assert_eq!(own.len(), 4, "one line, whoever drew it");
        let [Part::Each(states)] = &hidden[..] else {
            panic!("only what turns: {hidden:?}");
        };
        assert!(states[0].is_empty() && rule(&states[1]));
    }

    #[test]
    fn a_title_has_under_it_what_tells_more() {
        let (_dir, service, [rivers, _]) = served();
        let set = json!([{ "setting": "Sleep after", "to": "5 min" }]);
        let under = |subtitle: Json| {
            let args = json!({
                "title": "Sleep sooner", "button": "Change", "set": set,
                "subtitle": subtitle, "parts": [{ "view": "all" }],
            });
            made(&service, args).map(|applet| {
                assert_eq!(applet.parts[1], Part::Space(0));
                subtitle_of(&applet)
            })
        };
        let sides = json!({ "before": "It waits", "after": "It hurries" });
        let whole = under(sides.clone()).unwrap();
        assert_eq!(whole, under(json!({ "when": sides })).unwrap());
        let Part::Each(states) = &whole else {
            panic!("one for each side: {whole:?}");
        };
        let Part::Label(first) = &states[0][0] else {
            panic!("words: {states:?}");
        };
        assert_eq!(first.words, "It waits");
        assert!(first.quiet && first.size == SMALL);
        let half = under(json!({ "after": { "view": "all" } })).unwrap();
        assert!(matches!(&half, Part::Each(states) if states[0].is_empty()));
        [
            (
                json!({ "later": "Soon" }),
                "is of \"before\", \"after\"",
            ),
            (
                json!("How long it waits"),
                "turns with the control",
            ),
            (
                json!({ "before": "How long", "after": "How long" }),
                "turns with the control",
            ),
            (
                json!({ "after": "a".repeat(LABEL + 1) }),
                "81 characters",
            ),
            (
                json!({ "view": "Clock" }),
                "nothing that is changed",
            ),
        ]
        .into_iter()
        .for_each(|(subtitle, why)| {
            let told = under(subtitle).unwrap_err();
            assert!(told.contains(why), "{told}");
        });
        let set = json!([{ "doc": rivers.to_string(), "tag": "Water" }]);
        let bare = json!({ "button": "Change", "set": set, "title": "Sleep",
                           "subtitle": { "view": "all" } });
        let applet = service
            .composed(&bare, (DEVICE, SESSION), &Job::begun(None))
            .expect("the sentence shows all of the change");
        assert_eq!(applet.parts.len(), 3);
        let told = |parts: Json| {
            let of = json!({ "button": "Change", "set": set, "title": "Sleep",
                             "subtitle": { "after": "In a while" },
                             "parts": parts });
            service.composed(&of, (DEVICE, SESSION), &Job::begun(None))
        };
        let whole = told(Json::Null).expect("what is not said is shown");
        assert!(whole.parts.contains(&Part::Line));
        let hidden = format!("{:#}", told(json!(["Soon."])).unwrap_err());
        assert!(hidden.contains("does not show"), "{hidden}");
    }

    /// What `applet` has right under its title.
    fn subtitle_of(applet: &Applet) -> Part {
        subtitle(&applet.parts)
            .expect("a subtitle")
            .clone()
    }

    #[test]
    fn a_bubble_may_only_show_and_hide_what_it_says() {
        let (_dir, service, _) = served();
        let hint = json!({
            "button": "Show",
            "parts": [{ "when": { "after": "Try 2." } }],
        });
        let applet = made(&service, hint).unwrap();
        assert_eq!(applet.own, [0], "hidden at first");
        assert_eq!(labels(applet.controls()[0]), ["Hide", "Show"]);
        let on = applet.controls()[0].states[1]
            .says
            .clone();
        let shown = told(&applet.put(&on), &|_| None);
        assert!(shown.ends_with(": pressed"), "{shown}");
        let cases = json!({
            "options": ["Even", "Odd"], "start": "Odd", "steps": true,
            "parts": [{ "when": { "Even": "n = 2k", "Odd": "n = 2k + 1" } }],
        });
        let applet = made(&service, cases).unwrap();
        assert_eq!(applet.own, [1], "at the second");
        assert_eq!(applet.controls()[0].look, Look::Steps);
    }

    #[test]
    fn what_cannot_be_is_refused_and_told_why() {
        let (_dir, service, [rivers, _]) = served();
        let id = rivers.to_string();
        let set = |set: Json| json!({ "button": "Do", "set": set });
        let with = |parts: Json| json!({ "button": "More", "parts": parts });
        let nested = (0..DEPTH).fold(
            json!({ "text": "Deep." }),
            |part, _| json!({ "row": [part] }),
        );
        let many: Vec<String> = (0..100)
            .map(|n| n.to_string())
            .collect();
        let steps: Vec<String> = (0..60)
            .map(|n| n.to_string())
            .collect();
        let none = DocID::new([9; 16]).to_string();
        let tagged = json!([{ "doc": id, "tag": "New" }]);
        [
            (json!({ "title": " " }), "Give it a title"),
            (json!({}), "Give the word on its button"),
            (
                json!({ "button": "Do", "options": ["1", "2"] }),
                "not both",
            ),
            (json!({ "options": steps }), "2 to 50"),
            (json!({ "options": ["One"] }), "2 to 50"),
            (with(json!([])), "at least one"),
            (with(json!([{ "form": "Name" }])), "A part is"),
            (with(json!([nested])), "nest deeper"),
            (
                with(json!([{
                    "row": [{ "text": "Tiny.", "size": 0.7 }], "size": 0.7
                }])),
                "too small to read",
            ),
            (with(json!(many)), "at most"),
            (
                with(json!([{ "view": "all" }])),
                "nothing that is changed",
            ),
            (
                json!({ "button": "Do", "set": tagged,
                        "parts": [{ "view": ["Clock"] }] }),
                "changed here: Tag",
            ),
            (
                json!({ "button": "Do", "set": tagged,
                        "parts": [{ "view": "all", "as": "arrows" }] }),
                "none of both, now",
            ),
            (
                json!({ "button": "Do", "set": tagged,
                        "parts": [{ "view": "all", "in": "song" }] }),
                "\"words\" or \"picture\"",
            ),
            (
                with(json!([{ "when": { "later": "Y" } }])),
                "is of \"before\", \"after\"",
            ),
            (
                with(json!([{ "column": ["Y"], "of": "later" }])),
                "none of \"before\", \"after\"",
            ),
            (
                with(json!([{ "row": ["Y", "Z"], "widths": [1] }])),
                "each of the 2 parts",
            ),
            (
                with(json!([{ "row": ["Y"], "widths": [0] }])),
                "from 0.1 to 20",
            ),
            (
                with(json!([{ "text": "Y", "size": 9 }])),
                "size is a number from 0.6 to 3",
            ),
            (
                with(json!([{ "label": "Y", "tone": "loud" }])),
                "\"quiet\" or \"dark\"",
            ),
            (
                json!({ "button": "Do", "set": tagged,
                        "parts": [{ "view": "all", "only": "days" }] }),
                "of a scheduled job",
            ),
            (
                json!({ "button": "Do", "set": tagged, "parts": ["Y"] }),
                "does not show",
            ),
            (
                json!({ "button": "Do", "set": tagged,
                        "parts": [{ "view": "all", "as": "before" }] }),
                "does not show",
            ),
            (
                json!({
                    "button": "Do", "parts": [{ "view": "all" }],
                    "set": [{ "setting": "clock", "to": "12 h" },
                            { "setting": "text of answers", "to": "small" }],
                }),
                "Give each its own",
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
                with(json!([{ "space": 1, "name": "it" }])),
                "\"name\" does not go with \"space\", nor does anything",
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
        .for_each(|(args, why)| {
            let told = made(&service, args.clone()).unwrap_err();
            assert!(told.contains(why), "{args}: {told}");
        });
        let other = DeviceID::new([5; 16]);
        let mut clock = set(json!([{ "setting": "clock", "to": "12 h" }]));
        clock["title"] = "Clock".into();
        let told = service
            .composed(&clock, (other, SESSION), &Job::begun(None))
            .unwrap_err();
        assert!(format!("{told:#}").contains("has not told"));
    }

    /// What each state of the control of `applet` has as its first value.
    fn pieces(applet: &Applet) -> Vec<Piece> {
        applet.controls()[0]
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
        let applet = setting(&service, json!([job])).unwrap();
        let [
            Piece::Routine(2, None),
            Piece::Routine(2, Some(routine)),
        ] = &pieces(&applet)[..]
        else {
            panic!("none, then one: {applet:?}");
        };
        assert_eq!(
            routine.when(Clock::Full),
            "Mondays and Thursdays at 07:00 and 18:30"
        );
        assert_eq!(
            (routine.on, routine.session),
            (Some(DEVICE), SESSION)
        );
        assert_eq!(routine.params.tier, Tier::Fast);
        let named = json!({ "job": "Rivers", "model": "Strongest" });
        let named = setting(&service, json!([job, named])).unwrap();
        let Piece::Routine(_, Some(best)) = &pieces(&named)[1] else {
            panic!("the job: {named:?}");
        };
        assert_eq!(
            best.params.tier,
            Tier::Strongest,
            "as settings names it"
        );
        assert_eq!(routine.words, "What is new in rivers?");
        let mut profile = Profile::default();
        profile.put(Piece::Routine(1, Some(routine.clone())));
        set_so(&service, &profile);
        let told =
            settings::told(&profile, (DEVICE, &[]), &layout::pages(&profile));
        let line = format!(
            "- \"Rivers\", on: Mondays and Thursdays at 07:00 and 18:30, fast · \
             medium, answered in the session {SESSION}, asked: \"What is new \
             in rivers?\""
        );
        assert!(told.contains(&line), "{told}");
        let after =
            |set: Json| pieces(&setting(&service, set).unwrap())[1].clone();
        let every = json!({ "job": "rivers", "days": "every day",
            "title": "The rivers" });
        let off = json!({ "job": "Rivers", "on": false });
        let gone = json!({ "job": "Rivers", "remove": true });
        let Piece::Routine(1, Some(daily)) = after(every) else {
            panic!("the same one, changed");
        };
        assert_eq!(daily.title, "The rivers");
        assert_eq!(daily.words, routine.words, "as it was");
        assert_eq!(after(off).told(), "Off");
        assert_eq!(after(gone), Piece::Routine(1, None));
        let other = json!({ "job": "Rivers", "words": "And <!-- lakes -->?" });
        let Piece::Routine(1, Some(lakes)) = after(other.clone()) else {
            panic!("it with other words");
        };
        assert_eq!(lakes.words, "And <!-- lakes -->?", "all of them");
        assert_eq!(lakes.params, routine.params);
        let choice = |second: Json| {
            let first = json!({ "job": "Rivers", "words": "?" });
            let options = json!([{ "label": "Short", "set": first },
                                 { "label": "Other", "set": second }]);
            made(&service, json!({ "options": options }))
        };
        assert_eq!(
            choice(other).unwrap().controls()[0]
                .states
                .len(),
            3
        );
        let gone = json!({ "job": "Rivers", "remove": true });
        let why = choice(gone).unwrap_err();
        assert!(why.contains("only a button"), "{why}");
    }

    #[test]
    fn a_word_in_another_shape_is_read_in_its_own_or_refused() {
        let (_dir, service, [rivers, _]) = served();
        let set = |set: Json| setting(&service, json!([set]));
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
            let set = json!({ "job": title, "times": ["07:00"],
                "words": "What is new?" });
            setting(&service, set).unwrap()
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
            let set = json!({ "job": title, "times": ["07:00"],
                "words": "What is new?" });
            given(&setting(&service, set).unwrap())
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
    fn two_programs_never_give_the_same_id() {
        let (dir, service, _) = served();
        let beside = Db::held(dir.path()).unwrap();
        let spent = service
            .tables()
            .spent(DEVICE)
            .unwrap();
        let spends = |db: &Db| {
            db.spend(DEVICE, (spent, spent + 2))
                .unwrap()
        };
        assert!(spends(&beside), "the one that is first");
        assert!(!spends(&service.tables()), "and not another");
        let set = json!({ "job": "Rivers", "times": ["07:00"],
            "words": "What is new?" });
        let id = given(&setting(&service, set).unwrap());
        assert!(id > spent + 2, "{id}");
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
            (json!({ "model": "best" }), "\"Strongest\""),
            (json!({ "effort": "most" }), "\"High\""),
            (json!({ "remove": true }), "no job"),
        ]
        .into_iter()
        .for_each(|(mut job, why)| {
            job["job"] = "News".into();
            let told = setting(&service, job).unwrap_err();
            assert!(told.contains(why), "{told}, not {why}");
        });
    }

    #[test]
    fn a_space_two_options_make_is_one_and_all_others_are_not() {
        let (_dir, service, [rivers, lakes]) = served();
        let into = |space: &str, doc: DocID| json!({ "space": space, "docs": [doc.to_string()] });
        let args = json!({ "options": [
            { "label": "By water", "set": [
                into("Water / Rivers", rivers), into("Water / Lakes", lakes)] },
            { "label": "By place", "set": [
                into("Water", lakes), into("Alps", rivers)] },
        ] });
        let old = made(&service, args.clone()).unwrap_err();
        assert!(old.contains("too old a build"), "{old}");
        greeted(&service);
        let applet = made(&service, args).unwrap();
        let [none, water, place] = &applet.controls()[0].states[..] else {
            panic!("{applet:?}");
        };
        let ways = [none, water, place].map(|state| match &state.says[..] {
            [Value::Config(Piece::Spaces(spaces))] => spaces.clone(),
            says => panic!("{says:?}"),
        });
        let ids = ways
            .each_ref()
            .map(|way| way.below(HOME)[1..].to_vec());
        assert_eq!(ids, [vec![], vec![2, 6, 4], vec![8, 2]]);
        assert_eq!(labels(applet.controls()[0])[0], BEFORE);
        assert_eq!(given(&applet), 8, "for no other bubble to use");
    }

    #[test]
    fn a_space_called_by_its_year_is_found_and_made_by_it() {
        let (_dir, service, [rivers, _]) = served();
        greeted(&service);
        let mut spaces = Spaces::default();
        spaces.seat(1, "2026", HOME);
        let mut profile = Profile::default();
        profile.put(Piece::Spaces(spaces));
        set_so(&service, &profile);
        let names = |space: Json| -> Vec<String> {
            let docs = [rivers.to_string()];
            let made = plain(
                &service,
                json!([{ "space": space, "docs": docs }]),
            );
            match &made.controls()[0].states[1].says[..] {
                [Value::Config(Piece::Spaces(spaces))] => spaces
                    .all
                    .iter()
                    .map(|space| space.name.clone())
                    .collect(),
                says => panic!("{says:?}"),
            }
        };
        assert_eq!(names(json!("2026")), ["2026"], "the one there is");
        assert_eq!(names(json!(2026)), ["2026"]);
        assert_eq!(
            names(json!("8.10")),
            ["2026", "8.10"],
            "as it is told"
        );
    }

    /// Whether each view within `part` is in words.
    fn worded(part: &Part) -> Vec<bool> {
        match part {
            Part::Shows(view) => vec![view.words],
            part => part
                .parts()
                .into_iter()
                .flat_map(worded)
                .collect(),
        }
    }

    /// The bubble `set` makes with no parts of its own.
    fn plain(service: &Service, set: Json) -> Applet {
        let args = json!({ "title": "Trial", "button": "Do", "set": set });
        service
            .composed(&args, (DEVICE, SESSION), &Job::begun(None))
            .unwrap()
    }

    #[test]
    fn spaces_are_seen_as_a_map_and_what_is_slight_is_told() {
        let (_dir, service, [rivers, _]) = served();
        greeted(&service);
        let filed = json!({ "space": "Water / Rivers",
                            "docs": [rivers.to_string()] });
        let made = plain(&service, filed);
        let words = |applet: &Applet| -> Vec<bool> {
            applet
                .parts
                .iter()
                .flat_map(worded)
                .collect()
        };
        assert_eq!(
            words(&made),
            [false],
            "on one map, a button over it"
        );
        assert_eq!(made.controls()[0].look, Look::Button);
        let mut profile = Profile::default();
        pieces(&made)
            .into_iter()
            .for_each(|piece| profile.put(piece));
        set_so(&service, &profile);
        let name = json!({ "space": "Water", "name": "Hydrology" });
        let renamed = plain(&service, name);
        assert_eq!(renamed.controls()[0].look, Look::Button);
        assert_eq!(words(&renamed), [true]);
        let gone = json!({ "space": "Water / Rivers", "remove": true });
        let removed = plain(&service, gone);
        assert_eq!(
            removed.controls()[0].look,
            Look::Button,
            "on one map, too"
        );
        let pages = json!([{ "show": "pdfs", "title": "Papers" }]);
        let divided = plain(
            &service,
            json!([{ "space": "Water", "pages": pages }]),
        );
        assert_eq!(divided.controls()[0].look, Look::Button);
        assert_eq!(words(&divided), [false]);
    }

    #[test]
    fn the_pages_of_the_library_are_on_the_map_of_its_spaces() {
        let (_dir, service, [rivers, _]) = served();
        greeted(&service);
        let pages = json!([{ "rows": [
            { "show": "spaces", "title": "Spaces" },
            { "show": "all", "title": "Recently opened", "list": true },
        ] }]);
        let set = json!([
            { "space": "Rivers", "docs": [rivers.to_string()] },
            { "pages": pages },
        ]);
        let args = json!({ "title": "By subject", "button": "Arrange",
            "set": set });
        let made = service
            .composed(&args, (DEVICE, SESSION), &Job::begun(None))
            .unwrap();
        let shown = made
            .parts
            .iter()
            .flat_map(Part::parts)
            .filter_map(|part| match part {
                Part::Shows(view) => Some(&view.which[..]),
                _ => None,
            });
        assert_eq!(
            shown.collect::<Vec<&[u16]>>(),
            [[0, 1]],
            "one map"
        );
        assert!(
            made.parts
                .iter()
                .flat_map(Part::parts)
                .all(|part| !matches!(part, Part::Label(_))),
            "and nothing to say what is what"
        );
    }

    #[test]
    fn what_several_bubbles_would_make_never_shares_an_id() {
        let (_dir, service, _) = served();
        let offer = |title: &str| {
            json!({ "job": title, "times": ["07:00"],
                "words": "What is new?" })
        };
        let panels = json!([{ "edge": "left", "items": ["Pen"] }]);
        let set = json!([
            { "preset": "Reading", "panels": panels },
            offer("Rivers"),
            offer("Lakes"),
        ]);
        let first = setting(&service, set).unwrap();
        let ids = |applet: &Applet| -> Vec<u16> {
            applet.controls()[0].states[1]
                .says
                .iter()
                .filter_map(|value| match value {
                    Value::Config(
                        Piece::Preset(id, _) | Piece::Routine(id, _),
                    ) => Some(*id),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(ids(&first), [2, 4, 6]);
        let args = json!({ "title": "News", "button": "Add",
            "set": offer("Seas"), "parts": [{ "view": "Seas" }] });
        let job = Job::begun(None);
        job.leave(first, None).unwrap();
        let second = service
            .composed(&args, (DEVICE, SESSION), &job)
            .unwrap();
        assert_eq!(ids(&second), [8], "nor under one answer");
    }

    #[test]
    fn how_a_control_stands_is_told_as_things_change() {
        let (_dir, service, _) = served();
        let set = json!([{ "setting": "clock", "to": "12 h" }]);
        let args = json!({ "button": "12 hours", "set": set });
        let applet = made(&service, args).unwrap();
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
        assert!(gone.contains("greyed out"), "{gone}");
    }

    #[test]
    fn a_document_or_an_option_may_be_written_in_other_ways() {
        let (_dir, service, [rivers, lakes]) = served();
        let tags = |docs: Json| {
            let set = json!([{ "docs": docs, "tag": "Water" }]);
            let applet = setting(&service, set).unwrap();
            applet.controls()[0].states[1]
                .says
                .len()
        };
        let both = json!([rivers.to_string(), lakes.to_string()]);
        assert_eq!(tags(json!(rivers.to_string())), 1);
        assert_eq!(tags(json!(both.to_string())), 2);
        let quiz = |options: Json, at: Json| {
            let args = json!({ "options": options, "start": at });
            made(&service, args).is_ok()
        };
        let words = json!(["It grows.", "It shrinks."]);
        assert!(quiz(words, json!("It shrinks.")));
        assert!(quiz(json!([1, 2, 3]), json!("2")));
        assert!(quiz(json!(["1", "2", "3"]), json!(2)));
        assert!(!quiz(json!(["1", "2", "3"]), json!(4)));
    }
}
