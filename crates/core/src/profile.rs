//! # Profile Module
//!
//! The device's own state, kept apart from every document: for now, its
//! settings, among them the model parameters new questions start with. A
//! profile is replaced whole and never merged. Fields added after the first
//! schema travel as non-critical extension tags, read with their defaults
//! when absent, and tags written by a newer build are kept when an older
//! one rewrites the profile. A setting whose value this build
//! does not know, which a newer build may write, reads as its default, so
//! one such value never costs the rest. Arrangements of panels this build
//! cannot read are kept as they were too, until the person makes others.

use std::collections::BTreeMap;

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::codec::bytes;
use crate::codec::record;
use crate::codec::tagged;
use crate::codec::whole;
use crate::hash::DocID;
use crate::meta::Root;
use crate::routine::Routine;
use crate::session::Params;
use crate::shelves::Page;
use crate::shelves::Shelves;

/* CONSTANTS */

const THUMBS: u16 = 2;
const OPEN: u16 = 4;
const TIER: u16 = 6;
const EFFORT: u16 = 8;
const HAND: u16 = 10;
const PRESETS: u16 = 12;
const USES: u16 = 14;
const LAYOUTS: u16 = 16;
const ZONE: u16 = 18;
const STAYS: u16 = 20;
const LAMP: u16 = 22;
const LOCKED: u16 = 24;
/// How the library's one page is divided, until revision 24.
const SHELVES: u16 = 26;
const SLEEPS: u16 = 28;
const PAGES: u16 = 30;
const ANSWERS: u16 = 32;
const KNOWS: u16 = 34;
const SPENT: u16 = 36;
const ROUTINES: u16 = 38;

/// How many minutes left alone the tablet goes to sleep after, unless the
/// person says otherwise.
const IDLE: u16 = 20;

/// How many steps the front light has.
pub const STEPS: u8 = 10;
/// How bright the last step is without boost, of the most it can be.
const USUAL: f32 = 0.8;

/* ENUMERATIONS */

/// How the clock counts hours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Clock {
    /// From 0 to 23.
    #[default]
    Full,
    /// From 1 to 12, with AM and PM.
    Half,
}

/// The hand a person writes with: panels and menus keep to the other
/// side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Hand {
    /// The right: panels and menus keep to the left.
    #[default]
    Right,
    /// The left: panels and menus keep to the right.
    Left,
}

/// How large the text of answers is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Size {
    /// Between the two.
    #[default]
    Medium,
    /// The smallest.
    Small,
    /// The largest.
    Large,
}

/// Which screen of a document something uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Open {
    /// Its first page or screen.
    #[default]
    First,
    /// The screen it was last left at.
    Last,
}

/* API STRUCTURES */

/// The device's state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    /// How the person arranged the panels of all documents of a kind, for
    /// each kind they did; the others are arranged as the device has them.
    pub layouts: Vec<Layout>,
    /// The preset each document uses, by its id, for those that use one;
    /// the others are arranged as all of their kind.
    pub uses: BTreeMap<DocID, u16>,
    /// The presets the person made.
    pub presets: Vec<Preset>,
    /// What the agent is asked at set times.
    pub routines: Vec<Routine>,
    /// The settings.
    pub settings: Settings,
    /// The time zone the tablet was last known to be in, by its name, such
    /// as "America/New_York"; empty if it never was.
    pub zone: String,
    /// The library's pages, as the person divided them; empty while it has
    /// one, undivided.
    pub pages: Vec<Page>,
    /// The highest code of a panel item the device had when the person's
    /// arrangements were last brought up to what it has; 0 if that was
    /// before revision 28.
    pub knows: u16,
    /// The highest id a preset or a routine ever had, still there or not; 0
    /// if none had one, or not since revision 30.
    pub spent: u16,
    /// Tags this build does not know, kept as they were.
    pub ext: Ext,
}

/// An arrangement of panels the person made and named, which documents
/// use by its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    /// Its panels.
    pub panels: Vec<Docked>,
    /// Its name.
    pub name: String,
    /// What documents call it by.
    pub id: u16,
}

/// How the person arranged the panels of all documents of a kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The panels.
    pub panels: Vec<Docked>,
    /// The kind.
    pub root: Root,
}

/// A panel as a preset keeps it: the edge it docks to and its items, in
/// the device's codes, which this crate does not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Docked {
    /// Its items, in order.
    pub items: Vec<u16>,
    /// How far along the edge it is, in thousandths of the room it has to
    /// move, from the top or the left; none if the person left it where the
    /// design puts it.
    pub place: Option<u16>,
    /// The edge it docks to, at most 3.
    pub edge: u8,
}

/// The settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// What library thumbnails show.
    pub thumbs: Open,
    /// Where documents open.
    pub open: Open,
    /// The model parameters a new question starts with.
    pub asks: Params,
    /// How large the text of answers is.
    pub answers: Size,
    /// How the clock counts hours.
    pub clock: Clock,
    /// The hand the person writes with.
    pub hand: Hand,
    /// Whether the time zone follows where the tablet is.
    pub roams: bool,
    /// The way the screen is locked to, whichever way the tablet is held:
    /// how many quarter turns to the left the tablet was held at. None if
    /// the screen follows it.
    pub locked: Option<u8>,
    /// The front light.
    pub lamp: Lamp,
    /// How many minutes left alone the tablet goes to sleep after; 0 for
    /// never.
    pub idle: u16,
}

/// The front light as the person set it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lamp {
    /// Whether it goes past its usual brightest.
    pub boost: bool,
    /// How bright it is, from 1 to [`STEPS`].
    pub step: u8,
    /// Whether it is lit.
    pub on: bool,
}

/* IMPLEMENTATIONS */

impl Default for Settings {
    fn default() -> Self {
        Self {
            asks: Params::default(),
            answers: Size::Medium,
            thumbs: Open::First,
            hand: Hand::Right,
            clock: Clock::Full,
            open: Open::Last,
            lamp: Lamp::default(),
            roams: true,
            locked: None,
            idle: IDLE,
        }
    }
}

impl Default for Lamp {
    fn default() -> Self {
        Self {
            step: STEPS / 2,
            boost: false,
            on: false,
        }
    }
}

impl Lamp {
    /// Its brightness, as a fraction of the most it can: the most under
    /// boost, which goes past every step, whatever it was set to before and
    /// goes back to after.
    pub fn level(&self) -> f32 {
        match (self.boost, self.on) {
            (true, _) => 1.0,
            (_, true) => USUAL * f32::from(self.step) / f32::from(STEPS),
            _ => 0.0,
        }
    }

    /// Whether it shines at all.
    pub fn shines(&self) -> bool {
        self.boost || self.on
    }

    /// Whether step `step` of it is lit.
    pub fn lights(&self, step: u8) -> bool {
        self.boost || (self.on && step <= self.step)
    }
}

impl Object for Profile {
    const KIND: Kind = Kind::Profile;
    const SCHEMA: u8 = 1;
}

impl Encode for Profile {
    fn encode(&self, w: &mut Writer) {
        let clock = match self.settings.clock {
            Clock::Full => 0,
            Clock::Half => 1,
        };
        w.uint(clock);
        let choice = |open| match open {
            Open::First => vec![0],
            Open::Last => vec![1],
        };
        let asks = self.settings.asks;
        let uses: Vec<(DocID, u16)> = self
            .uses
            .iter()
            .map(|(doc, id)| (*doc, *id))
            .collect();
        let answers = match self.settings.answers {
            Size::Medium => None,
            Size::Small => Some(vec![0]),
            Size::Large => Some(vec![2]),
        };
        let (knows, spent) = (self.knows, self.spent);
        let Settings {
            thumbs,
            open,
            hand,
            roams,
            locked,
            idle,
            lamp,
            ..
        } = self.settings;
        let asked = asks != Params::default();
        let lit = lamp != Lamp::default();
        let ext = [
            (THUMBS, Some(choice(thumbs))),
            (OPEN, Some(choice(open))),
            (TIER, asked.then(|| bytes(&asks.tier))),
            (EFFORT, asked.then(|| bytes(&asks.effort))),
            (HAND, (hand == Hand::Left).then(|| vec![1])),
            (PRESETS, listed(&self.presets)),
            (ROUTINES, listed(&self.routines)),
            (LAYOUTS, listed(&self.layouts)),
            (PAGES, listed(&self.pages)),
            (USES, listed(&uses)),
            (
                ZONE,
                (!self.zone.is_empty()).then(|| self.zone.clone().into()),
            ),
            (STAYS, (!roams).then(|| vec![1])),
            (
                LAMP,
                lit.then(|| vec![lamp.step, lamp.on.into(), lamp.boost.into()]),
            ),
            (LOCKED, locked.map(|turns| vec![turns])),
            (
                SLEEPS,
                (idle != IDLE).then(|| idle.to_le_bytes().to_vec()),
            ),
            (ANSWERS, answers),
            (
                KNOWS,
                (knows != 0).then(|| knows.to_le_bytes().to_vec()),
            ),
            (
                SPENT,
                (spent != 0).then(|| spent.to_le_bytes().to_vec()),
            ),
        ]
        .into_iter()
        .filter_map(|(tag, value)| Some((tag, value?)))
        .fold(self.ext.clone(), |ext, (tag, value)| {
            ext.with(tag, value)
        });
        w.put(&ext);
    }
}

impl Decode for Profile {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let clock = match r.uint()? {
            1 => Clock::Half,
            _ => Clock::Full,
        };
        let ext: Ext = r.get()?;
        let choice = |tag, default| match ext.get(tag) {
            Some([0]) => Open::First,
            Some([1]) => Open::Last,
            _ => default,
        };
        let asks = Params {
            effort: read(&ext, EFFORT),
            tier: read(&ext, TIER),
        };
        let hand = match ext.get(HAND) {
            Some([1]) => Hand::Left,
            _ => Hand::Right,
        };
        let zone = ext
            .get(ZONE)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_default();
        let settings = Settings {
            locked: match ext.get(LOCKED) {
                Some([turns @ 0..=3]) => Some(*turns),
                _ => None,
            },
            lamp: match ext.get(LAMP) {
                Some([step @ 1..=STEPS, on, boost]) => Lamp {
                    boost: *boost == 1,
                    on: *on == 1,
                    step: *step,
                },
                _ => Lamp::default(),
            },
            idle: match ext.get(SLEEPS) {
                Some([low, high]) => u16::from_le_bytes([*low, *high]),
                _ => IDLE,
            },
            answers: match ext.get(ANSWERS) {
                Some([0]) => Size::Small,
                Some([2]) => Size::Large,
                _ => Size::Medium,
            },
            roams: ext.get(STAYS) != Some(&[1]),
            thumbs: choice(THUMBS, Open::First),
            open: choice(OPEN, Open::Last),
            asks,
            clock,
            hand,
        };
        let number = |tag| match ext.get(tag) {
            Some([low, high]) => u16::from_le_bytes([*low, *high]),
            _ => 0,
        };
        let (knows, spent) = (number(KNOWS), number(SPENT));
        let ext = ext
            .without(ANSWERS)
            .without(KNOWS)
            .without(SPENT)
            .without(THUMBS)
            .without(OPEN)
            .without(TIER)
            .without(EFFORT)
            .without(LOCKED)
            .without(SLEEPS)
            .without(STAYS)
            .without(LAMP)
            .without(ZONE)
            .without(HAND);
        let (presets, ext) = ext.take(PRESETS, |bytes| whole(bytes).ok());
        let (routines, ext) = ext.take(ROUTINES, |bytes| whole(bytes).ok());
        let (layouts, ext) = ext.take(LAYOUTS, |bytes| whole(bytes).ok());
        let (pages, ext) = ext.take(PAGES, |bytes| whole(bytes).ok());
        let (lone, ext) = ext.take(SHELVES, |bytes| {
            let shelves: Shelves = whole(bytes).ok()?;
            Some(vec![Page::Upright(shelves)])
        });
        let (uses, ext) = ext.take(USES, |bytes| whole(bytes).ok());
        let uses: Vec<(DocID, u16)> = uses.unwrap_or_default();
        Ok(Profile {
            settings,
            routines: routines.unwrap_or_default(),
            presets: presets.unwrap_or_default(),
            layouts: layouts.unwrap_or_default(),
            pages: pages.or(lone).unwrap_or_default(),
            uses: uses.into_iter().collect(),
            knows,
            spent,
            zone,
            ext,
        })
    }
}

tagged!(Size { 0 => Small, 1 => Medium, 2 => Large });

tagged!(Open { 0 => First, 1 => Last });

tagged!(Clock { 0 => Full, 1 => Half });

tagged!(Hand { 0 => Right, 1 => Left });

record!(Preset { id, name, panels });

record!(Layout { root, panels });

impl Encode for Docked {
    fn encode(&self, w: &mut Writer) {
        let place = self
            .place
            .map_or(0, |place| u64::from(place) + 1);
        w.uint((place << 2) | u64::from(self.edge & 3));
        w.put(&self.items);
    }
}

impl Decode for Docked {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let at: u32 = r.small()?;
        let place = match at >> 2 {
            0 => None,
            place => Some(u16::try_from(place - 1).map_err(|_| Error::Range)?),
        };
        Ok(Docked {
            edge: (at & 3) as u8,
            items: r.get()?,
            place,
        })
    }
}

/// The value of tag `tag` of `ext`, or the default if it does not read.
fn read<T: Decode + Default>(ext: &Ext, tag: u16) -> T {
    ext.get(tag)
        .and_then(|bytes| whole(bytes).ok())
        .unwrap_or_default()
}

/// The bytes of `list`, unless it is empty.
fn listed<T: Encode>(list: &[T]) -> Option<Vec<u8>> {
    (!list.is_empty()).then(|| bytes(list))
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::open;
    use crate::codec::seal;

    #[test]
    fn arrangements_that_cannot_be_read_are_kept_until_others_are_made() {
        let odd = vec![9, 9, 9];
        let profile = Profile {
            ext: Ext::default()
                .with(PRESETS, odd.clone())
                .with(LAYOUTS, odd.clone()),
            ..Profile::default()
        };
        let mut read = open::<Profile>(&seal(&profile)).unwrap();
        assert!(read.presets.is_empty());
        read.settings.hand = Hand::Left;
        let again = open::<Profile>(&seal(&read)).unwrap();
        assert_eq!(
            again.ext.get(PRESETS),
            Some(odd.as_slice()),
            "kept"
        );
        read.presets.push(Preset {
            panels: Vec::new(),
            name: "Mine".into(),
            id: 1,
        });
        let again = open::<Profile>(&seal(&read)).unwrap();
        assert_eq!(again.presets, read.presets, "made anew");
        assert_eq!(again.ext.get(LAYOUTS), Some(odd.as_slice()));
    }

    #[test]
    fn unknown_values_read_as_defaults() {
        let mut w = Writer::new();
        w.uint(Kind::Profile as u64);
        w.uint(1);
        w.uint(7);
        w.put(
            &Ext::default()
                .with(THUMBS, vec![9])
                .with(OPEN, vec![0]),
        );
        let settings = open::<Profile>(&w.finish())
            .unwrap()
            .settings;
        let expected = Settings {
            asks: Params::default(),
            answers: Size::Medium,
            thumbs: Open::First,
            open: Open::First,
            hand: Hand::Right,
            clock: Clock::Full,
            lamp: Lamp::default(),
            roams: true,
            locked: None,
            idle: IDLE,
        };
        assert_eq!(settings, expected);
    }
}
