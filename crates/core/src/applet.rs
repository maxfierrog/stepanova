//! # Applet Module
//!
//! An interactive bubble of a session: a tiny app the agent composes of the
//! parts there are, and the device runs. It has text, words in the type of the
//! interface, rows, and controls, of which each is a set of states: a state is
//! what it says, of the applet's own values, of how the device is set, and of
//! what the library says of documents. To choose a state is to have all of
//! that be as it says, and nothing else ever happens: no choice causes
//! another, so every tap ends.
//!
//! What a control is of is read as it is, never remembered, so a state is
//! the one that holds because all of it is as that says. If any of it is
//! not, as someone else changed it since, no state holds, and the control
//! does nothing until one does again. So a control of two states makes a
//! change and takes it back, exactly and all of it, however often it is
//! used, and never undoes what the person did meanwhile. Of the library's
//! pages it is only of those its states differ by, whatever others come and
//! go.
//!
//! How a thing looks that a control changes, in any of its states, is the
//! device's to know: a view is a window on that, and draws what is so to stand
//! out from what is not. Where views stand, what beside them, how large each
//! is and how much is left free around it is the applet's: it has them in
//! groups, across or down, within one another, and says every measure. The
//! device adds nothing to that and moves nothing. Views, groups and swaps are
//! of the states of the first control; an applet is made with one. Those of
//! older servers have no groups, and what they change is told in words under
//! the control.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::codec::bytes;
use crate::codec::record;
use crate::codec::tagged;
use crate::codec::whole;
use crate::config::Part as Of;
use crate::config::Piece;
use crate::config::Says;
use crate::entry::Fact;
use crate::glyph::Named;
use crate::glyph::Opaque;
use crate::graft::Graft;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::meta::Card;
use crate::profile::Clock;
use crate::profile::Docked;
use crate::richtext::Block;
use crate::shelves::PAGES;
use crate::shelves::Page;
use crate::spaces::Spaces;

/* CONSTANTS */

/// What a button that made its change reads, to take that back.
pub const UNDO: &str = "Undo";
/// The kind an applet is written as.
pub(crate) const KIND: u64 = 13;
/// How deep parts nest at most.
pub const DEPTH: u8 = 12;
/// What measures of a group and of words are counted in: hundredths of the
/// size of the text around them.
pub const EM: u16 = 100;

const TEXT: u64 = 0;
const CONTROL: u64 = 1;
const ROW: u64 = 2;
const WHILE: u64 = 3;
const EACH: u64 = 4;
const LABEL: u64 = 5;
const SHOWS: u64 = 6;
const GROUP: u64 = 7;
const SPACE: u64 = 8;
const LINE: u64 = 9;

/* TYPE ALIASES */

/// Says how the thing a value is of is now, as a value of the same thing;
/// nothing if there is no such thing, as of a document that is gone.
pub type Now<'a> = &'a dyn Fn(&Value) -> Option<Value>;

/* ENUMERATIONS */

/// A part of an applet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Parts shown one below the other, only while all of the values are so.
    While(Vec<Value>, Vec<Part>),
    /// What there is to show in each state of the first control, in one
    /// place: only that of the one that holds shows.
    Each(Vec<Vec<Part>>),
    /// Something to choose a state with.
    Control(Control),
    /// Parts arranged.
    Group(Group),
    /// Things the first control changes, as the device shows them.
    Shows(View),
    /// Words in the type of the interface.
    Label(Label),
    /// Rich text.
    Text(Vec<Block>),
    /// Parts side by side, as older servers set them.
    Row(Vec<Part>),
    /// How much is left free here, in place of the gap there would be.
    Space(u16),
    /// A fine line across its room, or down it, between parts side by side.
    Line,
}

/// Which way of a thing a view is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sight {
    /// How this state has it.
    State(u16),
    /// How it is and how it would be, in one.
    Both,
    /// How it is, whatever that is.
    #[default]
    Now,
}

/// What of a scheduled job a view is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Facet {
    /// The hours it runs at, as a picture of a day.
    Hours,
    /// What it asks, and by which model.
    Words,
    /// When it runs, in words.
    Time,
    /// The days it runs on, as a picture.
    Days,
}

/// Where parts keep to in the room there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// Its middle.
    Middle,
    /// Its left, or its top.
    Start,
    /// Its right, or its foot.
    End,
}

/// How one thing is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// What the library says of a document, of one thing.
    Entry(DocID, Fact),
    /// What the configuration of the device says, of one part.
    Config(Piece),
    /// The applet's own value of this number.
    Own(u16, u16),
}

/// How a control shows its states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    /// A button named as the state a tap goes on to, round and round.
    Button,
    /// An option each.
    Choice,
    /// The steps of one thing, in their order.
    Steps,
    /// A switch, off in the first state and on in the second.
    Switch,
    /// A box, ticked in the second state.
    Check,
}

/* API STRUCTURES */

/// An interactive bubble: its parts, from the top, and its own values, each
/// by its number, which only its controls change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applet {
    /// Its parts.
    pub parts: Vec<Part>,
    /// Its own values.
    pub own: Vec<u16>,
}

/// A set of states to choose from. All of them say how the same things are,
/// in the same order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Control {
    /// The states.
    pub states: Vec<State>,
    /// What it is called; empty if its states say enough.
    pub label: String,
    /// How it shows them.
    pub look: Look,
}

/// Parts arranged: down, or across. Its measures are in hundredths of the
/// size of its text, [`EM`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The parts.
    pub parts: Vec<Part>,
    /// How much of the room each takes if they stand across, next to the
    /// others, or 0 for as much as what it holds; alike if this is not one
    /// for each.
    pub widths: Vec<u16>,
    /// The state of the first control they are of, if they are of one: they
    /// stand out while that holds, and are pale while not.
    pub of: Option<u16>,
    /// What they keep to, those down to a side, and those across to a height;
    /// if this does not say, those down to what the group around them does,
    /// and those across to the top, boxes being as tall as the tallest.
    pub place: Option<Place>,
    /// Where those across stand if they leave room beside them.
    pub along: Option<Place>,
    /// How large what it holds is, next to what is around it.
    pub size: u16,
    /// How far each is from the next.
    pub gap: u16,
    /// How far they keep from the edges of the group.
    pub pad: u16,
    /// Whether they stand side by side, and not one below the other.
    pub across: bool,
    /// Whether an outline is around them.
    pub boxed: bool,
}

/// Words in the type of the interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    /// What they say.
    pub words: String,
    /// How large they are, next to the text around them, in hundredths.
    pub size: u16,
    /// Whether they are heavier than text.
    pub strong: bool,
    /// Whether they are grey.
    pub quiet: bool,
}

/// A window on things the first control changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    /// Their places in what its states say.
    pub which: Vec<u16>,
    /// What of a job it is of; all of it, if this does not say.
    pub facet: Option<Facet>,
    /// Which way of them it shows.
    pub sight: Sight,
    /// How many lines of what a job asks it shows, or 0 for all of it.
    pub lines: u16,
    /// Whether it says that in a sentence, and does not draw it.
    pub words: bool,
}

/// A state of a control: what it is called, and how things are in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// How things are.
    pub says: Vec<Value>,
    /// What it is called.
    pub label: String,
}

/// What a control's states say of one thing: of a document, or of each of
/// several, if they say the same of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    /// What each state says: of several documents, of the first. If it is as
    /// one of them says, each is what a tap would make of how it is.
    pub states: Vec<Value>,
    /// The same in words, as [`Value::says`] has them; if it was changed
    /// since, and is as none of them say, only how it is, or nothing where
    /// that takes more than a few words.
    pub says: Vec<Says>,
    /// The documents it is of, if it is of any.
    pub docs: Vec<DocID>,
    /// Which of them is how it is, if it is as one says.
    pub now: Option<usize>,
    /// What the thing is.
    pub name: String,
    /// The places it has in what the states say, one for each document.
    pub at: Vec<u16>,
    /// How it is.
    pub is: Value,
}

/* IMPLEMENTATIONS */

impl Default for Group {
    /// Nothing, as large as what is around it, its parts an em apart.
    fn default() -> Self {
        Group {
            widths: Vec::new(),
            parts: Vec::new(),
            across: false,
            boxed: false,
            along: None,
            place: None,
            of: None,
            size: EM,
            gap: EM,
            pad: 0,
        }
    }
}

impl Applet {
    /// Its controls, each by its number: in the order they are written, also
    /// those not shown.
    pub fn controls(&self) -> Vec<&Control> {
        self.parts
            .iter()
            .flat_map(Part::controls)
            .collect()
    }

    /// Every value it asks of or changes that is not its own, each thing at
    /// least once.
    pub fn values(&self) -> Vec<&Value> {
        self.parts
            .iter()
            .flat_map(Part::values)
            .filter(|value| !matches!(value, Value::Own(..)))
            .collect()
    }

    /// How the thing `value` is of is now, `outer` saying it of what is not
    /// its own.
    pub fn now(&self, value: &Value, outer: Now) -> Option<Value> {
        match value {
            Value::Entry(..) | Value::Config(_) => outer(value),
            Value::Own(at, _) => {
                let is = self.own.get(usize::from(*at))?;
                Some(Value::Own(*at, *is))
            },
        }
    }

    /// Whether all of `values` are so.
    pub fn is(&self, values: &[Value], outer: Now) -> bool {
        values.iter().all(|value| {
            self.now(value, outer)
                .is_some_and(|now| now.same(value))
        })
    }

    /// It with its own values as `values` say.
    pub fn put(&self, values: &[Value]) -> Applet {
        let mut applet = self.clone();
        values
            .iter()
            .for_each(|value| match value {
                Value::Own(at, to) => {
                    applet
                        .own
                        .get_mut(usize::from(*at))
                        .into_iter()
                        .for_each(|own| *own = *to);
                },
                Value::Entry(..) | Value::Config(_) => {},
            });
        applet
    }

    /// Whether it may become `to`: only its own values ever change.
    pub fn moves(&self, to: &Applet) -> bool {
        self.parts == to.parts && self.own.len() == to.own.len()
    }

    /// The stored objects its text names.
    pub(crate) fn figures(&self) -> Vec<Hash> {
        self.parts
            .iter()
            .flat_map(Part::figures)
            .collect()
    }

    /// It in the frame of kinds added after the format froze.
    pub(crate) fn framed(&self) -> Opaque {
        Opaque {
            named: self
                .figures()
                .into_iter()
                .map(Named::File)
                .collect(),
            bytes: bytes(self),
            kind: KIND,
        }
    }

    /// The applet `frame`, of its kind, holds, if this build knows all of
    /// its parts.
    pub(crate) fn read(frame: &Opaque) -> Option<Self> {
        let applet: Applet = whole(&frame.bytes).ok()?;
        (applet.framed() == *frame).then_some(applet)
    }
}

impl Part {
    /// The parts it holds.
    pub fn parts(&self) -> Vec<&Part> {
        match self {
            Part::While(_, parts) | Part::Row(parts) => parts.iter().collect(),
            Part::Each(states) => states.iter().flatten().collect(),
            Part::Group(group) => group.parts.iter().collect(),
            _ => Vec::new(),
        }
    }

    /// The controls in it, in the order they are written.
    pub fn controls(&self) -> Vec<&Control> {
        let own = match self {
            Part::Control(control) => Some(control),
            _ => None,
        };
        let within = self.parts().into_iter();
        own.into_iter()
            .chain(within.flat_map(Part::controls))
            .collect()
    }

    fn values(&self) -> Vec<&Value> {
        let own = match self {
            Part::While(values, _) => values.iter().collect(),
            Part::Control(control) => control.values(),
            _ => Vec::new(),
        };
        let within = self.parts().into_iter();
        own.into_iter()
            .chain(within.flat_map(Part::values))
            .collect()
    }

    fn figures(&self) -> Vec<Hash> {
        let own = match self {
            Part::Text(blocks) => &blocks[..],
            _ => &[],
        };
        let within = self.parts().into_iter();
        own.iter()
            .flat_map(Block::figures)
            .chain(within.flat_map(Part::figures))
            .collect()
    }
}

impl Control {
    /// Which state holds, `now` saying how things are: the first that all it
    /// is of is as.
    pub fn chosen(&self, now: Now) -> Option<usize> {
        self.holds(&self.things(now)?, |_| true)
    }

    /// Whether it does anything: all it is of that is not the applet's own is
    /// as one of its states says, and there is room for what the others do.
    pub fn open(&self, now: Now) -> bool {
        let Some(things) = self.things(now) else {
            return false;
        };
        let outer = |is: &Value| !matches!(is, Value::Own(..));
        let fit = || {
            things
                .iter()
                .enumerate()
                .all(|(at, is)| self.fits(at, is))
        };
        self.holds(&things, outer)
            .is_some()
            && fit()
    }

    /// The state a tap on it goes on to, if it is one that goes from each to
    /// the next: from none, the second.
    pub fn next(&self, now: Now) -> Option<usize> {
        let to = self
            .chosen(now)
            .map_or(1, |chosen| chosen + 1);
        self.open(now)
            .then(|| to % self.states.len())
    }

    /// The values that make state `to` hold: what it says of all that is
    /// otherwise now, or nothing if the control does nothing.
    pub fn moves(&self, to: usize, now: Now) -> Vec<Value> {
        self.things(now)
            .filter(|_| self.open(now))
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .filter_map(|(at, is)| Some((self.made(at, to, &is)?, is)))
            .filter(|(made, is)| made != is)
            .map(|(made, _)| made)
            .collect()
    }

    /// What its states say of all that is not the applet's own, what they say
    /// alike of several documents told once.
    pub fn told(&self, now: Now) -> Vec<Told> {
        let clock = match now(&Value::Config(Piece::Clock(Clock::Full))) {
            Some(Value::Config(Piece::Clock(clock))) => clock,
            _ => Clock::Full,
        };
        let first = self
            .states
            .first()
            .map_or(&[][..], |state| &state.says);
        first
            .iter()
            .enumerate()
            .filter(|(_, value)| !matches!(value, Value::Own(..)))
            .filter_map(|(at, value)| self.tell(at, &now(value)?, clock))
            .fold(Vec::new(), |mut all: Vec<Told>, one| {
                let alike = all.iter_mut().find(|told| {
                    !told.docs.is_empty()
                        && told.name == one.name
                        && told.says == one.says
                        && told.now == one.now
                });
                match alike {
                    Some(told) => {
                        told.docs.extend(one.docs);
                        told.at.extend(one.at);
                    },
                    None => all.push(one),
                }
                all
            })
    }

    /// What its states say of the thing at `at`, which is as `is` now, the
    /// hours as `clock` tells them: each as it would make that, if one holds.
    fn tell(&self, at: usize, is: &Value, clock: Clock) -> Option<Told> {
        let now = self
            .alike(at, is)
            .into_iter()
            .position(|alike| alike);
        let states: Vec<Value> = (0..self.states.len())
            .filter_map(|to| match now {
                Some(_) => self.made(at, to, is),
                None => self.states[to]
                    .says
                    .get(at)
                    .cloned(),
            })
            .collect();
        let (name, told) = match pieces(&states) {
            Some(pieces) => Piece::apart(&pieces, clock),
            None => {
                let told = states
                    .iter()
                    .map(|says| says.says(clock));
                (states.first()?.name(), told.collect())
            },
        };
        let says = match (now, is) {
            (Some(_), _) => told,
            (
                None,
                Value::Config(
                    Piece::Layout(..)
                    | Piece::Preset(..)
                    | Piece::Spaces(_)
                    | Piece::Pages(_),
                ),
            ) => Vec::new(),
            (None, is) => vec![is.says(clock)],
        };
        Some(Told {
            docs: is.doc().into_iter().collect(),
            at: vec![u16::try_from(at).ok()?],
            is: is.clone(),
            states,
            name,
            says,
            now,
        })
    }

    /// What it is of: each thing as its first state says it, and the spaces
    /// of the library as every state does, for the documents they hold.
    fn values(&self) -> Vec<&Value> {
        let spaces =
            |value: &&Value| matches!(value, Value::Config(Piece::Spaces(_)));
        let mut states = self
            .states
            .iter()
            .map(|state| &state.says);
        let first = states.next().into_iter().flatten();
        first
            .chain(states.flatten().filter(spaces))
            .collect()
    }

    /// Whether each of its states says that the thing at `at` is so, that
    /// being as `is` now.
    fn alike(&self, at: usize, is: &Value) -> Vec<bool> {
        match (self.graft(at), is) {
            (Some(graft), Value::Config(Piece::Pages(now))) => {
                graft.stands(now)
            },
            (_, Value::Config(Piece::Spaces(now))) => self
                .ways(at, now, |ways| Spaces::stands(ways, now))
                .unwrap_or_else(|| vec![false; self.states.len()]),
            _ => self
                .states
                .iter()
                .map(|state| state.says.get(at))
                .map(|says| says.is_some_and(|says| says.same(is)))
                .collect(),
        }
    }

    /// The thing at `at`, which is as `is` now, made as state `to` says.
    fn made(&self, at: usize, to: usize, is: &Value) -> Option<Value> {
        let says = self.states.get(to)?.says.get(at)?;
        Some(match (self.graft(at), is) {
            (Some(graft), Value::Config(Piece::Pages(now))) => {
                Value::Config(Piece::Pages(graft.moved(to, now)))
            },
            (_, Value::Config(Piece::Spaces(now))) => {
                let moved = |ways: &[&Spaces]| Spaces::moved(ways, to, now);
                let moved = self.ways(at, now, moved)?;
                Value::Config(Piece::Spaces(moved))
            },
            _ => says.clone(),
        })
    }

    /// Whether the thing at `at`, which is as `is` now, can be had as each
    /// state says: the library has room for its pages, and the spaces that
    /// things go into.
    fn fits(&self, at: usize, is: &Value) -> bool {
        match (self.graft(at), is) {
            (Some(graft), Value::Config(Piece::Pages(now))) => {
                let mut states = 0..self.states.len();
                states.all(|to| graft.moved(to, now).len() <= PAGES)
            },
            (_, Value::Config(Piece::Spaces(now))) => self
                .ways(at, now, |ways| Spaces::open(ways, now))
                .unwrap_or(true),
            _ => true,
        }
    }

    /// The library's pages as its states have them, if those are what is at
    /// `at`, and they differ by some of them only.
    fn graft(&self, at: usize) -> Option<Graft<'_, Page>> {
        let lists = self
            .states
            .iter()
            .map(|state| match state.says.get(at) {
                Some(Value::Config(Piece::Pages(pages))) => Some(&pages[..]),
                _ => None,
            })
            .collect::<Option<Vec<&[Page]>>>()?;
        Graft::new(lists, Page::kin)
    }

    /// What `tell` says of the library's spaces as its states have them, if
    /// those are what is at `at`; `now` being how they are, which may have a
    /// space that a state makes.
    fn ways<T>(
        &self,
        at: usize,
        now: &Spaces,
        tell: impl Fn(&[&Spaces]) -> T,
    ) -> Option<T> {
        let ways = self
            .states
            .iter()
            .map(|state| match state.says.get(at) {
                Some(Value::Config(Piece::Spaces(spaces))) => Some(spaces),
                _ => None,
            })
            .collect::<Option<Vec<&Spaces>>>()?;
        Some(match Spaces::met(&ways, now) {
            Some(met) => tell(
                &met.iter()
                    .collect::<Vec<&Spaces>>(),
            ),
            None => tell(&ways),
        })
    }

    /// The things it is of, in the order its states say them, each as it is
    /// now; nothing if there are none, or one is gone.
    fn things(&self, now: Now) -> Option<Vec<Value>> {
        let says = &self.states.first()?.says;
        says.iter()
            .map(now)
            .collect::<Option<Vec<Value>>>()
            .filter(|things| !things.is_empty())
    }

    /// The first state that those of `things`, all it is of, that are `of` it
    /// are as.
    fn holds(&self, things: &[Value], of: fn(&Value) -> bool) -> Option<usize> {
        let alike: Vec<Vec<bool>> = things
            .iter()
            .enumerate()
            .filter(|(_, is)| of(is))
            .map(|(at, is)| self.alike(at, is))
            .collect();
        (0..self.states.len()).find(|n| alike.iter().all(|alike| alike[*n]))
    }
}

impl Told {
    /// The pages of the library each state has that not all do, if it is of
    /// those, and not changed since.
    pub fn pages(&self) -> Option<Vec<Vec<Page>>> {
        self.now?;
        Piece::pages(&pieces(&self.states)?)
    }

    /// The pages by which each state is told from the others: as
    /// [`Told::pages`], or all it has if one of them has none of its own.
    pub fn divided(&self) -> Option<Vec<Vec<Page>>> {
        self.now?;
        Piece::divided(&pieces(&self.states)?)
    }

    /// Whether it is as state `n` says, which others may, too.
    pub fn holds(&self, n: usize) -> bool {
        self.now
            .is_some_and(|now| self.states.get(now) == self.states.get(n))
    }

    /// Whether it is two ways the library's spaces can be that differ only by
    /// what one of them is called, or in, or that it is gone.
    pub fn slight(&self) -> bool {
        let ways = self.spaces().unwrap_or_default();
        matches!(ways[..], [was, is] if was.slight(is))
    }

    /// The library's spaces as each state has them, if it is of those.
    pub fn spaces(&self) -> Option<Vec<&Spaces>> {
        Piece::spaces(&pieces(&self.states)?)
    }

    /// The panels each state has, none where they are not there, if it is of
    /// those.
    pub fn panels(&self) -> Option<Vec<Vec<Docked>>> {
        Piece::docked(&pieces(&self.states)?)
    }
}

impl Value {
    /// Whether it and `other` say the same of the same thing.
    pub fn same(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Entry(one, is), Value::Entry(two, then)) => {
                one == two && is.same(then)
            },
            (Value::Config(one), Value::Config(two)) => one.same(two),
            _ => self == other,
        }
    }

    /// Whether it and `other` are of the same thing.
    pub fn of(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Entry(one, is), Value::Entry(two, then)) => {
                one == two && is.of(then)
            },
            (Value::Config(one), Value::Config(two)) => {
                one.part() == two.part()
            },
            (Value::Own(one, _), Value::Own(two, _)) => one == two,
            _ => false,
        }
    }

    /// How what it is of is, `card` saying what the library does of a
    /// document, and `piece` how a part of the tablet is set.
    pub fn now(
        &self,
        card: impl Fn(DocID) -> Option<Card>,
        piece: impl Fn(Of) -> Option<Piece>,
    ) -> Option<Value> {
        match self {
            Value::Entry(doc, fact) => {
                Some(Value::Entry(*doc, card(*doc)?.fact(fact)))
            },
            Value::Config(is) => piece(is.part()).map(Value::Config),
            Value::Own(..) => None,
        }
    }

    /// Whether an applet may change it: anything the person sets, but not
    /// what a device only notes, as where a document was left.
    pub fn settable(&self) -> bool {
        !matches!(
            self,
            Value::Entry(_, Fact::Last(_) | Fact::Created(_))
        )
    }

    /// The document it is of, if it is of one.
    pub fn doc(&self) -> Option<DocID> {
        match self {
            Value::Config(_) | Value::Own(..) => None,
            Value::Entry(doc, _) => Some(*doc),
        }
    }

    /// The documents it says something of.
    pub fn docs(&self) -> Vec<DocID> {
        match self {
            Value::Config(Piece::Spaces(spaces)) => spaces
                .filed
                .keys()
                .copied()
                .collect(),
            _ => self.doc().into_iter().collect(),
        }
    }

    /// What it is of, as the device names it.
    pub fn name(&self) -> String {
        match self {
            Value::Config(piece) => piece.name(),
            Value::Entry(_, fact) => fact.name(),
            Value::Own(..) => String::new(),
        }
    }

    /// What it says, in a few words, the hours as `clock` tells them: nothing
    /// if what it is of is not there, and no words if all there is to say is
    /// that it is.
    pub fn says(&self, clock: Clock) -> Says {
        match self {
            Value::Config(piece) => piece.says(clock),
            Value::Entry(_, fact) => fact.says(),
            Value::Own(_, is) => Some(is.to_string()),
        }
    }

    /// What it says, in a few words, the hours as `clock` tells them, a word
    /// also where that is nothing.
    pub fn told(&self, clock: Clock) -> String {
        match self {
            Value::Config(piece) => piece.timed(clock),
            Value::Entry(_, fact) => fact.told(),
            Value::Own(_, is) => is.to_string(),
        }
    }
}

record!(Applet { parts, own } ext);

record!(Control { look, label, states } ext);

record!(State { label, says } ext);

tagged!(Value {
    0 => Own(at, is),
    1 => Config(piece),
    2 => Entry(doc, fact),
});

tagged!(Look {
    0 => Button,
    1 => Switch,
    2 => Check,
    3 => Choice,
    4 => Steps,
});

record!(View {
    which,
    sight,
    words,
    facet,
    lines
} ext);

record!(Label {
    words,
    size,
    strong,
    quiet
} ext);

tagged!(Facet {
    0 => Hours,
    1 => Days,
    2 => Words,
    3 => Time,
});

tagged!(Sight {
    1 => Both,
    2 => Now,
    3 => State(n),
});

tagged!(Place {
    0 => Start,
    1 => Middle,
    2 => End,
});

impl Encode for Group {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.parts);
        w.put(&self.widths);
        w.put(&self.of);
        w.put(&self.place);
        w.put(&self.along);
        w.put(&self.size);
        w.put(&self.gap);
        w.put(&self.pad);
        w.put(&self.across);
        w.put(&self.boxed);
        w.ext();
    }
}

impl Encode for Part {
    fn encode(&self, w: &mut Writer) {
        match self {
            Part::While(values, parts) => {
                w.uint(WHILE);
                w.put(values);
                w.put(parts);
            },
            Part::Control(control) => {
                w.uint(CONTROL);
                w.put(control);
            },
            Part::Text(blocks) => {
                w.uint(TEXT);
                w.put(blocks);
            },
            Part::Row(parts) => {
                w.uint(ROW);
                w.put(parts);
            },
            Part::Each(states) => {
                w.uint(EACH);
                w.put(states);
            },
            Part::Shows(view) => {
                w.uint(SHOWS);
                w.put(view);
            },
            Part::Group(group) => {
                w.uint(GROUP);
                w.put(group);
            },
            Part::Label(label) => {
                w.uint(LABEL);
                w.put(label);
            },
            Part::Space(free) => {
                w.uint(SPACE);
                w.put(free);
            },
            Part::Line => w.uint(LINE),
        }
    }
}

impl Decode for Part {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        part(r, 0)
    }
}

/// The part `r` is at, `depth` deep in others.
fn part(r: &mut Reader<'_>, depth: u8) -> Result<Part> {
    if depth >= DEPTH {
        return Err(Error::Range);
    }
    let within = |r: &mut Reader<'_>| r.list(|r| part(r, depth + 1));
    Ok(match r.uint()? {
        WHILE => Part::While(r.get()?, within(r)?),
        CONTROL => Part::Control(r.get()?),
        EACH => Part::Each(r.list(within)?),
        ROW => Part::Row(within(r)?),
        TEXT => Part::Text(r.get()?),
        LABEL => Part::Label(r.get()?),
        SPACE => Part::Space(r.get()?),
        LINE => Part::Line,
        SHOWS => Part::Shows(r.get()?),
        GROUP => {
            let group = Group {
                parts: within(r)?,
                widths: r.get()?,
                of: r.get()?,
                place: r.get()?,
                along: r.get()?,
                size: r.get()?,
                gap: r.get()?,
                pad: r.get()?,
                across: r.get()?,
                boxed: r.get()?,
            };
            r.ext()?;
            Part::Group(group)
        },
        _ => return Err(Error::Range),
    })
}

/// `values` as parts of the configuration, if they all are.
fn pieces(values: &[Value]) -> Option<Vec<&Piece>> {
    values
        .iter()
        .map(|value| match value {
            Value::Config(piece) => Some(piece),
            Value::Entry(..) | Value::Own(..) => None,
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::codec::Ext;
    use crate::geom::Sp;
    use crate::glyph::Body;
    use crate::hash::DeviceID;
    use crate::meta::Root;
    use crate::meta::Work;
    use crate::panels::standard;
    use crate::profile::Preset;
    use crate::profile::Profile;
    use crate::profile::Size;
    use crate::richtext::Figure;
    use crate::richtext::Inline;
    use crate::routine::DAILY;
    use crate::routine::Days;
    use crate::routine::Hours;
    use crate::routine::Routine;
    use crate::session::Params;
    use crate::shelves::Filter;
    use crate::shelves::Section;
    use crate::shelves::Shelves;
    use crate::spaces::HOME;
    use crate::version::Stamp;

    fn doc(n: u8) -> DocID {
        DocID::new([n; 16])
    }

    fn text(words: &str) -> Part {
        Part::Text(vec![Block::Para(vec![Inline::Text(
            words.into(),
        )])])
    }

    fn control(look: Look, states: Vec<Vec<Value>>) -> Control {
        let states = states
            .into_iter()
            .zip(["One", "Two", "Three"])
            .map(|(says, label)| State {
                label: label.into(),
                says,
            })
            .collect();
        Control {
            label: "Label".into(),
            states,
            look,
        }
    }

    fn size(size: Size) -> Value {
        Value::Config(Piece::Answers(size))
    }

    fn tag(n: u8, tag: &str, has: bool) -> Value {
        Value::Entry(doc(n), Fact::Tag(tag.into(), has))
    }

    /// One with every kind of part, value and look.
    pub(crate) fn sample() -> Applet {
        let figure = Figure {
            object: Hash::of(b"svg"),
            height: Sp(10),
            width: Sp(20),
        };
        let own = |is| vec![Value::Own(0, is)];
        let sizes = [Size::Small, Size::Medium, Size::Large];
        Applet {
            parts: vec![
                text("Which size reads best?"),
                Part::Control(control(
                    Look::Choice,
                    sizes
                        .map(|is| vec![size(is)])
                        .into(),
                )),
                Part::Row(vec![
                    Part::Control(control(
                        Look::Switch,
                        [false, true]
                            .map(|has| vec![tag(1, "Vision", has)])
                            .into(),
                    )),
                    Part::Control(control(Look::Check, vec![own(0), own(1)])),
                ]),
                Part::While(
                    own(1),
                    vec![Part::Text(vec![Block::Math(figure)])],
                ),
                Part::Control(control(Look::Button, vec![own(0), own(1)])),
                Part::Control(control(Look::Steps, vec![own(0), own(1)])),
                Part::Each(vec![
                    vec![
                        Part::Label(Label {
                            words: "Small".into(),
                            strong: true,
                            quiet: true,
                            size: 90,
                        }),
                        Part::Space(250),
                        Part::Line,
                    ],
                    vec![Part::Shows(View::default())],
                    Vec::new(),
                ]),
                Part::Group(Group {
                    parts: [
                        (Sight::State(1), None),
                        (Sight::Both, Some(Facet::Days)),
                        (Sight::Now, Some(Facet::Words)),
                        (Sight::Now, Some(Facet::Time)),
                    ]
                    .map(|(sight, facet)| {
                        Part::Shows(View {
                            which: vec![0, 2],
                            words: true,
                            lines: 5,
                            facet,
                            sight,
                        })
                    })
                    .into(),
                    along: Some(Place::Middle),
                    place: Some(Place::End),
                    widths: vec![2, 0, 1],
                    across: true,
                    boxed: true,
                    of: Some(1),
                    size: 150,
                    gap: 160,
                    pad: 110,
                }),
            ],
            own: vec![0],
        }
    }

    /// How things are: a device's profile, and the entries of documents.
    struct World {
        cards: Vec<(DocID, Card)>,
        profile: Profile,
        applet: Applet,
    }

    impl World {
        /// One of `count` documents without tags, and `applet`.
        fn of(count: u8, applet: Applet) -> Self {
            let card = Card {
                title: "Title".into(),
                work: Work::default(),
                place: String::new(),
                created: Stamp(1),
                hidden: false,
                locked: false,
                last: None,
            };
            World {
                cards: (1..=count)
                    .map(|n| (doc(n), card.clone()))
                    .collect(),
                profile: Profile::default(),
                applet,
            }
        }

        fn now(&self, value: &Value) -> Option<Value> {
            self.applet.now(value, &|value| {
                let card = |doc| {
                    let mut cards = self.cards.iter();
                    let (_, card) = cards.find(|(id, _)| *id == doc)?;
                    Some(card.clone())
                };
                value.now(card, |part| Some(self.profile.piece(part)))
            })
        }

        /// Makes all of `values` so.
        fn put(&mut self, values: Vec<Value>) {
            self.applet = self.applet.put(&values);
            values
                .into_iter()
                .for_each(|value| match value {
                    Value::Entry(doc, fact) => self
                        .cards
                        .iter_mut()
                        .filter(|(id, _)| *id == doc)
                        .for_each(|(_, card)| card.put(fact.clone())),
                    Value::Config(piece) => self.profile.put(piece),
                    Value::Own(..) => {},
                });
        }

        /// Chooses state `to` of control `n`.
        fn choose(&mut self, n: usize, to: usize) {
            let values =
                self.applet.controls()[n].moves(to, &|value| self.now(value));
            self.put(values);
        }

        fn chosen(&self, n: usize) -> Option<usize> {
            self.applet.controls()[n].chosen(&|value| self.now(value))
        }

        fn tags(&self) -> Vec<Vec<String>> {
            self.cards
                .iter()
                .map(|(_, card)| card.work.tags.clone())
                .collect()
        }
    }

    /// An applet of one button that tags three documents, and has the text
    /// of answers be large.
    fn button() -> Applet {
        let state = |has, is| {
            let tags = (1..=3).map(|n| tag(n, "Vision", has));
            tags.chain([size(is)]).collect()
        };
        Applet {
            parts: vec![Part::Control(control(
                Look::Button,
                vec![
                    state(false, Size::Medium),
                    state(true, Size::Large),
                ],
            ))],
            own: Vec::new(),
        }
    }

    #[test]
    fn a_button_makes_its_change_and_takes_it_back_every_time() {
        let mut world = World::of(3, button());
        let was = (world.cards.clone(), world.profile.clone());
        (0..3).for_each(|_| {
            assert_eq!(world.chosen(0), Some(0));
            let next = |world: &World| {
                world.applet.controls()[0].next(&|value| world.now(value))
            };
            assert_eq!(next(&world), Some(1));
            world.choose(0, 1);
            assert_eq!(world.tags(), vec![vec!["Vision".to_owned()]; 3]);
            assert_eq!(world.profile.settings.answers, Size::Large);
            assert_eq!(
                (world.chosen(0), next(&world)),
                (Some(1), Some(0))
            );
            world.choose(0, 0);
            assert_eq!((&world.cards, &world.profile), (&was.0, &was.1));
        });
    }

    #[test]
    fn once_any_of_its_things_is_otherwise_a_control_does_nothing() {
        let large = || size(Size::Large);
        let since = [
            vec![size(Size::Small)],
            vec![size(Size::Medium)],
            vec![tag(2, "Vision", false)],
            (1..=3)
                .map(|n| tag(n, "Vision", false))
                .collect(),
        ];
        let still = |world: &World| {
            let control = &world.applet.controls()[0];
            let now = |value: &Value| world.now(value);
            assert_eq!(
                (control.chosen(&now), control.next(&now)),
                (None, None)
            );
            assert!(!control.open(&now));
            (0..2).for_each(|to| assert_eq!(control.moves(to, &now), []));
        };
        since
            .into_iter()
            .for_each(|since| {
                let mut world = World::of(3, button());
                world.choose(0, 1);
                world.put(since);
                still(&world);
                world.put(
                    (1..=3)
                        .map(|n| tag(n, "vision", true))
                        .collect(),
                );
                world.put(vec![large()]);
                assert_eq!(world.chosen(0), Some(1), "as it left them again");
                world.choose(0, 0);
                assert_eq!(world.tags(), vec![Vec::<String>::new(); 3]);
                assert_eq!(world.profile.settings.answers, Size::Medium);
            });
        let mut world = World::of(3, button());
        world.cards.remove(1);
        still(&world);
    }

    #[test]
    fn what_a_bubble_offers_is_told_from_how_things_are_now() {
        let mut spaces = Spaces::default();
        spaces.seat(1, "Physics", HOME);
        spaces.file(doc(1), 1);
        let spaced = |spaces: &Spaces| {
            vec![Value::Config(Piece::Spaces(spaces.clone()))]
        };
        let mut out = spaces.clone();
        out.file(doc(1), HOME);
        let states = vec![spaced(&spaces), spaced(&out)];
        let button = control(Look::Button, states);
        spaces.seat(2, "Math", HOME);
        spaces.file(doc(2), 1);
        let is = spaced(&spaces).remove(0);
        let told = button.told(&|_| Some(is.clone()));
        let ways = told[0].spaces().unwrap();
        assert_eq!(told[0].now, Some(0));
        assert_eq!(ways[0], &spaces, "as it is, with what came since");
        assert_eq!(
            (ways[1].at(&doc(1)), ways[1].at(&doc(2))),
            (HOME, 1)
        );
        assert_eq!(ways[1].name(2), "Math");
    }

    #[test]
    fn two_bubbles_of_one_setting_are_undone_the_newer_first() {
        let sized = |from, to| {
            let states = vec![vec![size(from)], vec![size(to)]];
            Applet {
                parts: vec![Part::Control(control(Look::Button, states))],
                own: Vec::new(),
            }
        };
        let newer = sized(Size::Large, Size::Small);
        let mut world = World::of(3, button());
        let first = world.cards.clone();
        let mut turn = |applet: &Applet, to: usize, open: bool| {
            world.applet = applet.clone();
            let is = (world.cards.clone(), world.profile.clone());
            let now = |value: &Value| world.now(value);
            assert_eq!(applet.controls()[0].open(&now), open);
            world.choose(0, to);
            let after = (world.cards.clone(), world.profile.clone());
            assert_eq!(is == after, !open);
            after
        };
        turn(&button(), 1, true);
        turn(&newer, 1, true);
        turn(&button(), 0, false);
        turn(&newer, 0, true);
        let (cards, profile) = turn(&button(), 0, true);
        assert_eq!((cards, profile), (first, Profile::default()));
    }

    /// A page of the library that shows the documents tagged `tag`.
    fn page(tag: &str) -> Page {
        Page::Upright(Shelves::Section(Section {
            filter: Filter::Tag(tag.into()),
            title: tag.into(),
            ..Section::default()
        }))
    }

    /// A button that adds a page for `tag` to `pages`.
    fn paging(pages: &[Page], tag: &str) -> Applet {
        let with = [pages, &[page(tag)]].concat();
        let states = [pages.to_vec(), with]
            .map(|pages| vec![Value::Config(Piece::Pages(pages))]);
        Applet {
            parts: vec![Part::Control(control(
                Look::Switch,
                states.into(),
            ))],
            own: Vec::new(),
        }
    }

    #[test]
    fn two_bubbles_each_add_a_page_and_take_back_only_that() {
        let first = vec![Page::default()];
        let older = paging(&first, "Rivers");
        let newer = paging(&[&first[..], &[page("Rivers")]].concat(), "Lakes");
        let mut world = World::of(0, older.clone());
        let mut turn = |applet: &Applet, to: usize, tags: &[&str]| {
            world.applet = applet.clone();
            assert_eq!(world.chosen(0), Some(1 - to), "{tags:?}");
            world.choose(0, to);
            assert_eq!(world.chosen(0), Some(to), "{tags:?}");
            let pages: Vec<Page> = tags
                .iter()
                .map(|tag| page(tag))
                .collect();
            let pages = [&first[..], &pages].concat();
            assert_eq!(world.profile.divided(HOME), pages);
        };
        turn(&older, 1, &["Rivers"]);
        turn(&newer, 1, &["Rivers", "Lakes"]);
        turn(&older, 0, &["Lakes"]);
        turn(&newer, 0, &[]);
        turn(&newer, 1, &["Lakes"]);
        turn(&older, 1, &["Rivers", "Lakes"]);
        turn(&newer, 0, &["Rivers"]);
        turn(&older, 0, &[]);
        assert_eq!(
            world.profile,
            Profile::default(),
            "as never divided"
        );
    }

    #[test]
    fn a_page_the_person_changed_since_is_let_be() {
        let mut world = World::of(0, paging(&[Page::default()], "Rivers"));
        let told = |world: &World| {
            let control = &world.applet.controls()[0];
            control
                .told(&|value| world.now(value))
                .remove(0)
        };
        world.choose(0, 1);
        let is = told(&world);
        assert_eq!(is.name, "Library page “Rivers”");
        assert_eq!(
            (is.says, is.now),
            (vec![None, Some(String::new())], Some(1))
        );
        world
            .profile
            .pages
            .insert(0, page("Mine"));
        world.profile.pages.reverse();
        assert_eq!(world.chosen(0), Some(1), "others are not its");
        world.choose(0, 0);
        assert_eq!(
            world.profile.pages,
            [Page::default(), page("Mine")]
        );
        world.choose(0, 1);
        let named = Page::Upright(Shelves::Section(Section {
            filter: Filter::Tag("Rivers".into()),
            title: "Streams".into(),
            ..Section::default()
        }));
        let made = world.profile.pages.clone();
        world.profile.pages = vec![Page::default(), named];
        let is = world.profile.pages.clone();
        assert_eq!(world.chosen(0), None, "it is named otherwise");
        (0..2).for_each(|to| world.choose(0, to));
        assert_eq!(world.profile.pages, is, "and let be");
        world.profile.pages = made;
        assert_eq!(world.chosen(0), Some(1));
        world.profile.pages = vec![page("Mine")];
        assert_eq!(world.chosen(0), Some(0), "gone, as if never made");
        let swap = [page("Rivers"), page("Seas")]
            .map(|page| vec![Value::Config(Piece::Pages(vec![page]))]);
        world.applet.parts =
            vec![Part::Control(control(Look::Switch, swap.into()))];
        assert_eq!(world.chosen(0), None);
        let is = told(&world);
        assert_eq!((is.says, is.now), (Vec::new(), None));
        assert!(!world.applet.controls()[0].open(&|value| world.now(value)));
    }

    #[test]
    fn its_own_values_change_only_by_its_controls_and_nothing_else_does() {
        let mut world = World::of(1, sample());
        let hidden = |world: &World| {
            let Part::While(values, _) = &world.applet.parts[3] else {
                panic!()
            };
            !world
                .applet
                .is(values, &|value| world.now(value))
        };
        assert!(hidden(&world));
        world.choose(2, 1);
        assert_eq!(world.applet.own, [1]);
        assert!(!hidden(&world));
        assert!(sample().moves(&world.applet));
        assert_eq!(world.chosen(4), Some(1), "of the same value");
        world.choose(4, 0);
        assert_eq!(world.applet, sample());
        world.put(vec![Value::Own(7, 1)]);
        assert_eq!(world.applet, sample(), "it has no such value");
        assert!(!sample().moves(&button()));
    }

    #[test]
    fn what_a_control_would_change_is_told_once_for_all_it_is_alike_of() {
        let world = World::of(3, button());
        let told = |world: &World| {
            world.applet.controls()[0].told(&|value| world.now(value))
        };
        type Line = (
            String,
            Vec<Says>,
            Vec<DocID>,
            Vec<u16>,
            Option<usize>,
        );
        let line = |told: Told| -> Line {
            (told.name, told.says, told.docs, told.at, told.now)
        };
        let told = |world: &World| -> Vec<Line> {
            told(world)
                .into_iter()
                .map(line)
                .collect()
        };
        let of = |name: &str, says: &[Option<&str>], docs: &[u8], now| {
            let at = match docs {
                [] => vec![3],
                docs => docs
                    .iter()
                    .map(|n| u16::from(*n) - 1)
                    .collect(),
            };
            let says = says
                .iter()
                .map(|says| says.map(str::to_owned));
            let docs = docs.iter().map(|n| doc(*n));
            (
                name.to_owned(),
                says.collect(),
                docs.collect(),
                at,
                now,
            )
        };
        let vision = "Tag \u{201c}Vision\u{201d}";
        let has = [None, Some("")];
        let answers = &Piece::Answers(Size::Small).name();
        let sizes = ["Medium", "Large"].map(Some);
        assert_eq!(
            told(&world),
            [
                of(vision, &has, &[1, 2, 3], Some(0)),
                of(answers, &sizes, &[], Some(0)),
            ]
        );
        let mut since = world;
        since.put(vec![tag(2, "Vision", true), size(Size::Small)]);
        assert_eq!(
            told(&since),
            [
                of(vision, &has, &[1, 3], Some(0)),
                of(vision, &has, &[2], Some(1)),
                of(answers, &[Some("Small")], &[], None),
            ],
            "and what was changed since, as it is"
        );
        let own = sample();
        let own = own.controls()[2].told(&|value| since.now(value));
        assert_eq!(own, [], "its own values are not told");
    }

    #[test]
    fn a_preset_is_told_by_its_name_whether_it_is_there_or_not() {
        let panels = standard(Root::Epub);
        let preset = Preset {
            name: "Reading".into(),
            id: 4,
            panels,
        };
        let says = |preset| State {
            says: vec![Value::Config(Piece::Preset(4, preset))],
            label: String::new(),
        };
        let states = vec![says(None), says(Some(preset))];
        let control = Control {
            label: "Keep it".into(),
            look: Look::Button,
            states,
        };
        [0, 1].into_iter().for_each(|now| {
            let is = &control.states[now].says[0];
            let told = control.told(&|_| Some(is.clone()));
            assert_eq!(told[0].name, "Preset “Reading”");
            let items =
                "Highlighter, Eraser, Previous document, Undo and 11 more";
            assert_eq!(told[0].says, [None, Some(items.to_owned())]);
            assert_eq!(told[0].now, Some(now));
        });
    }

    #[test]
    fn a_job_is_told_by_the_tablet_s_own_clock() {
        let routine = Routine {
            on: Some(DeviceID::new([3; 16])),
            session: doc(1),
            params: Params::default(),
            words: "What is new?".into(),
            title: "News".into(),
            hours: Hours::At(vec![420]),
            days: Days::Week(DAILY),
            zone: "Europe/Oslo".into(),
            id: 7,
        };
        let is = Value::Config(Piece::Routine(7, Some(routine)));
        let control = control(Look::Button, vec![vec![is.clone()]]);
        let told = |clock| {
            let now = |value: &Value| match value {
                Value::Config(Piece::Clock(_)) => {
                    Some(Value::Config(Piece::Clock(clock)))
                },
                _ => Some(is.clone()),
            };
            control.told(&now)[0].says[0].clone()
        };
        let by = |hour| format!("Every day at {hour}, Oslo time");
        assert_eq!(told(Clock::Full).unwrap(), by("07:00"));
        assert_eq!(told(Clock::Half).unwrap(), by("7:00 AM"));
    }

    #[test]
    fn it_names_every_thing_it_is_of_but_its_own_values() {
        let applet = sample();
        let values = applet.values();
        assert_eq!(values.len(), 2);
        assert!(values[0].of(&size(Size::Large)));
        assert!(values[1].of(&tag(1, "vision", true)));
        assert!(!values[1].of(&tag(2, "Vision", true)));
        assert!(!values[0].of(&Value::Config(
            Profile::default().piece(Of::Clock)
        )));
    }

    #[test]
    fn an_older_build_keeps_one_as_a_kind_it_does_not_know() {
        let body = Body::Applet(Box::new(sample()));
        let written = bytes(&body);
        assert_eq!(whole::<Body>(&written), Ok(body.clone()));
        let mut r = Reader::new(&written);
        assert_eq!(r.uint(), Ok(11), "the frame's tag");
        let frame: Opaque = r.get().unwrap();
        assert_eq!(frame.named, [Named::File(Hash::of(b"svg"))]);
        assert_eq!(body.named(), frame.named);
    }

    #[test]
    fn one_with_parts_of_a_newer_build_stays_as_it_came() {
        let mut w = Writer::new();
        w.uint(1);
        w.uint(99);
        let frame = |bytes, named| {
            Body::Opaque(Box::new(Opaque {
                kind: KIND,
                named,
                bytes,
            }))
        };
        let newer = frame(w.finish(), Vec::new());
        assert_eq!(whole(&bytes(&newer)), Ok(newer));
        let mut more = Writer::new();
        more.put(&Vec::<Part>::new());
        more.put(&Vec::<u16>::new());
        more.put(&Ext::default().with(2, vec![1]));
        let more = frame(more.finish(), Vec::new());
        assert_eq!(
            whole(&bytes(&more)),
            Ok(more),
            "or that says more"
        );
        let misnamed = frame(bytes(&sample()), Vec::new());
        assert_eq!(whole(&bytes(&misnamed)), Ok(misnamed));
    }

    #[test]
    fn parts_nest_only_so_deep() {
        let nested = |deep: u8| {
            let parts = (1..deep).fold(vec![text("in")], |parts, _| {
                vec![Part::Row(parts)]
            });
            let own = Vec::new();
            whole::<Applet>(&bytes(&Applet { parts, own })).is_ok()
        };
        assert!(nested(DEPTH));
        assert!(!nested(DEPTH + 1));
    }
}
