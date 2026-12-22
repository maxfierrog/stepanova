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
use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::codec::bytes;
use crate::codec::record;
use crate::codec::whole;
use crate::hash::DocID;
use crate::meta::Root;
use crate::session::Params;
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
const SHELVES: u16 = 26;
const SLEEPS: u16 = 28;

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
    /// The settings.
    pub settings: Settings,
    /// The time zone the tablet was last known to be in, by its name, such
    /// as "America/New_York"; empty if it never was.
    pub zone: String,
    /// How the person divided the library.
    pub shelves: Shelves,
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
    /// The edge it docks to.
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
    /// Its brightness, as a fraction of the most it can. Boost raises every
    /// step, up to full brightness at the last.
    pub fn level(&self) -> f32 {
        let top = if self.boost { 1.0 } else { USUAL };
        match self.on {
            true => top * f32::from(self.step) / f32::from(STEPS),
            false => 0.0,
        }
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
        let divided = self.shelves != Shelves::default();
        let ext = [
            (THUMBS, Some(choice(thumbs))),
            (OPEN, Some(choice(open))),
            (TIER, asked.then(|| bytes(&asks.tier))),
            (EFFORT, asked.then(|| bytes(&asks.effort))),
            (HAND, (hand == Hand::Left).then(|| vec![1])),
            (PRESETS, listed(&self.presets)),
            (LAYOUTS, listed(&self.layouts)),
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
            (SHELVES, divided.then(|| bytes(&self.shelves))),
            (
                SLEEPS,
                (idle != IDLE).then(|| idle.to_le_bytes().to_vec()),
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
            roams: ext.get(STAYS) != Some(&[1]),
            thumbs: choice(THUMBS, Open::First),
            open: choice(OPEN, Open::Last),
            asks,
            clock,
            hand,
        };
        let ext = ext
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
        let (layouts, ext) = ext.take(LAYOUTS, |bytes| whole(bytes).ok());
        let (shelves, ext) = ext.take(SHELVES, |bytes| whole(bytes).ok());
        let (uses, ext) = ext.take(USES, |bytes| whole(bytes).ok());
        let uses: Vec<(DocID, u16)> = uses.unwrap_or_default();
        Ok(Profile {
            settings,
            presets: presets.unwrap_or_default(),
            layouts: layouts.unwrap_or_default(),
            shelves: shelves.unwrap_or_default(),
            uses: uses.into_iter().collect(),
            zone,
            ext,
        })
    }
}

record!(Preset { id, name, panels });

record!(Layout { root, panels });

impl Encode for Docked {
    fn encode(&self, w: &mut Writer) {
        w.uint(u64::from(self.edge));
        w.put(&self.items);
    }
}

impl Decode for Docked {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Docked {
            edge: r.small()?,
            items: r.get()?,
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

    use crate::session::Effort;
    use crate::session::Tier;
    use crate::shelves::WHOLE;

    use crate::codec::open;
    use crate::codec::seal;

    #[test]
    fn profiles_round_trip_with_tags_from_newer_builds() {
        let asks = Params {
            effort: Effort::High,
            tier: Tier::Strongest,
        };
        let settings = Settings {
            thumbs: Open::Last,
            open: Open::First,
            clock: Clock::Half,
            hand: Hand::Left,
            locked: Some(3),
            idle: 300,
            roams: false,
            lamp: Lamp {
                boost: true,
                step: 10,
                on: true,
            },
            asks,
        };
        let profile = Profile {
            ext: Ext::default().with(200, vec![1, 2, 3]),
            zone: "Europe/Oslo".into(),
            shelves: {
                let mut shelves = Shelves::default();
                shelves.divide(WHOLE, true);
                shelves
            },
            presets: vec![Preset {
                panels: vec![Docked {
                    items: vec![1, 2, 3],
                    edge: 2,
                }],
                name: "Lecture notes".into(),
                id: 3,
            }],
            layouts: vec![Layout {
                panels: Vec::new(),
                root: Root::Session,
            }],
            uses: BTreeMap::from([(DocID::new([5; 16]), 3)]),
            settings,
        };
        assert_eq!(open::<Profile>(&seal(&profile)), Ok(profile));
    }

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
