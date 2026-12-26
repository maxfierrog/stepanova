//! # Profile Module
//!
//! The device's own state, kept apart from every document: its settings, how
//! panels are arranged, the library's pages and spaces, and the scheduled
//! jobs. A profile is written whole; [`config`](crate::config) has the pieces
//! it is changed and brought back in. Fields added after the first
//! schema travel as non-critical extension tags, read with their defaults when
//! absent, and tags written by a newer build are kept when an older one
//! rewrites the profile. A setting whose value this build does not know, which
//! a newer build may write, reads as its default, so one such value never costs
//! the rest. Arrangements of panels this build cannot read are kept as they
//! were too, until the person makes others.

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
use crate::codec::record;
use crate::codec::tagged;
use crate::hash::DocID;
use crate::meta::Root;
use crate::routine::Routine;
use crate::session::Params;
use crate::shelves::Page;
use crate::shelves::Shelves;
use crate::spaces::Spaces;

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
const SPACES: u16 = 40;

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
    /// The spaces in it, each with pages of its own.
    pub spaces: Spaces,
    /// The highest code of a panel item the device had when the person's
    /// arrangements were last brought up to what it has; 0 if that was
    /// before revision 28.
    pub knows: u16,
    /// The highest id a preset, a routine or a space ever had, still there or
    /// not; 0 if none had one, or not since revision 30.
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

impl Size {
    /// Every size, smallest first.
    pub const ALL: [Size; 3] = [Size::Small, Size::Medium, Size::Large];
}

impl Profile {
    /// The same profile, on a tablet that is set as `tablet` is: what is a
    /// library's own stays, and what is the tablet's, whichever library it
    /// shows, is as there.
    pub fn on(self, tablet: &Profile) -> Self {
        let Settings {
            thumbs: _,
            open: _,
            asks: _,
            answers: _,
            clock,
            hand,
            roams,
            locked,
            lamp,
            idle,
        } = tablet.settings;
        Self {
            settings: Settings {
                clock,
                hand,
                roams,
                locked,
                lamp,
                idle,
                ..self.settings
            },
            zone: tablet.zone.clone(),
            ..self
        }
    }
}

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
        let set = &self.settings;
        let asked = set.asks != Params::default();
        let turns = set.locked.map(u16::from);
        let idle = (set.idle != IDLE).then(|| set.idle.to_le_bytes());
        let ext = self.ext.clone();
        w.put(&set.clock);
        w.put(
            &ext.said(ZONE, &self.zone)
                .some(THUMBS, Some(&set.thumbs))
                .some(OPEN, Some(&set.open))
                .some(TIER, asked.then_some(&set.asks.tier))
                .some(EFFORT, asked.then_some(&set.asks.effort))
                .some(LOCKED, turns.as_ref())
                .some(SLEEPS, idle.as_ref())
                .own(KNOWS, &self.knows.to_le_bytes())
                .own(SPENT, &self.spent.to_le_bytes())
                .own(PRESETS, &self.presets)
                .own(ROUTINES, &self.routines)
                .own(LAYOUTS, &self.layouts)
                .own(ANSWERS, &set.answers)
                .own(SPACES, &self.spaces)
                .own(PAGES, &self.pages)
                .own(STAYS, &!set.roams)
                .own(USES, &self.uses)
                .own(HAND, &set.hand)
                .own(LAMP, &set.lamp),
        );
    }
}

impl Decode for Profile {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let clock = match r.uint()? {
            1 => Clock::Half,
            _ => Clock::Full,
        };
        let mut ext: Ext = r.get()?;
        let turns: Option<u16> = ext.take(LOCKED);
        let (tier, effort) = (ext.take(TIER), ext.take(EFFORT));
        let idle = ext.take(SLEEPS);
        let settings = Settings {
            locked: turns.and_then(|n| {
                u8::try_from(n)
                    .ok()
                    .filter(|n| *n < 4)
            }),
            thumbs: ext
                .take(THUMBS)
                .unwrap_or(Open::First),
            open: ext
                .take(OPEN)
                .unwrap_or(Open::Last),
            idle: idle.map_or(IDLE, u16::from_le_bytes),
            answers: ext.pull(ANSWERS),
            roams: !ext.pull::<bool>(STAYS),
            hand: ext.pull(HAND),
            lamp: ext.pull(LAMP),
            asks: Params {
                effort: effort.unwrap_or_default(),
                tier: tier.unwrap_or_default(),
            },
            clock,
        };
        let lone: Option<Shelves> = ext.take(SHELVES);
        let zone = ext.text(ZONE);
        let routines: Vec<Routine> = ext.pull(ROUTINES);
        let routines = routines
            .into_iter()
            .map(|routine| routine.settled(&zone))
            .collect();
        let lone = lone.map(|shelves| vec![Page::upright(shelves)]);
        Ok(Profile {
            pages: ext
                .take(PAGES)
                .or(lone)
                .unwrap_or_default(),
            knows: u16::from_le_bytes(ext.pull(KNOWS)),
            spent: u16::from_le_bytes(ext.pull(SPENT)),
            zone,
            presets: ext.pull(PRESETS),
            routines,
            layouts: ext.pull(LAYOUTS),
            spaces: ext.pull(SPACES),
            uses: ext.pull(USES),
            settings,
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

impl Encode for Lamp {
    fn encode(&self, w: &mut Writer) {
        w.uint(self.step.into());
        w.put(&(self.on, self.boost));
    }
}

impl Decode for Lamp {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let step = r.small()?;
        let (on, boost) = r.get()?;
        match step {
            1..=STEPS => Ok(Lamp { boost, step, on }),
            _ => Err(Error::Range),
        }
    }
}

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

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::open;
    use crate::codec::seal;

    #[test]
    fn presets_a_newer_build_grew_are_kept_as_written() {
        let preset = |id, name: &str| Preset {
            panels: Vec::new(),
            name: name.into(),
            id,
        };
        [1u16, 2]
            .into_iter()
            .for_each(|many| {
                let mut newer = Writer::new();
                newer.uint(many.into());
                (1..=many).for_each(|id| {
                    newer.put(&preset(id, "Mine"));
                    newer.uint(7);
                });
                let written = newer.finish();
                let profile = Profile {
                    ext: Ext::default().with(PRESETS, written.clone()),
                    ..Profile::default()
                };
                let read: Profile = open(&seal(&profile)).unwrap();
                assert_eq!(seal(&read), seal(&profile), "{many}");
            });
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
