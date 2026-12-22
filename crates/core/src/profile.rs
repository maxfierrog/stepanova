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
use crate::hash::DocID;
use crate::meta::Root;
use crate::session::Effort;
use crate::session::Params;
use crate::session::Tier;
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
        let ext = self
            .ext
            .clone()
            .with(THUMBS, choice(self.settings.thumbs))
            .with(OPEN, choice(self.settings.open));
        let ext = match asks == Params::default() {
            true => ext,
            false => ext
                .with(TIER, vec![asks.tier.byte() as u8])
                .with(EFFORT, vec![asks.effort.byte() as u8]),
        };
        let ext = match self.settings.hand {
            Hand::Left => ext.with(HAND, vec![1]),
            Hand::Right => ext,
        };
        let ext = match self.presets.is_empty() {
            false => ext.with(PRESETS, presets(&self.presets)),
            true => ext,
        };
        let ext = match self.uses.is_empty() {
            false => ext.with(USES, uses(&self.uses)),
            true => ext,
        };
        let ext = match self.layouts.is_empty() {
            false => ext.with(LAYOUTS, layouts(&self.layouts)),
            true => ext,
        };
        let ext = match self.zone.is_empty() {
            false => ext.with(ZONE, self.zone.clone().into_bytes()),
            true => ext,
        };
        let ext = match self.settings.roams {
            false => ext.with(STAYS, vec![1]),
            true => ext,
        };
        let Lamp { step, on, boost } = self.settings.lamp;
        let ext = match self.settings.lamp == Lamp::default() {
            false => ext.with(LAMP, vec![step, on.into(), boost.into()]),
            true => ext,
        };
        let ext = match self.settings.locked {
            Some(turns) => ext.with(LOCKED, vec![turns]),
            None => ext,
        };
        let ext = match self.shelves == Shelves::default() {
            false => ext.with(SHELVES, shelved(&self.shelves)),
            true => ext,
        };
        let idle = self.settings.idle;
        let ext = match idle == IDLE {
            false => ext.with(SLEEPS, idle.to_le_bytes().to_vec()),
            true => ext,
        };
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
        let level = |tag| match ext.get(tag) {
            Some([byte]) => Some(u64::from(*byte)),
            _ => None,
        };
        let tier = Tier::ALL
            .into_iter()
            .find(|tier| level(TIER) == Some(tier.byte()))
            .unwrap_or_default();
        let effort = Effort::ALL
            .into_iter()
            .find(|effort| level(EFFORT) == Some(effort.byte()))
            .unwrap_or_default();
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
            asks: Params { effort, tier },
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
        let (presets, ext) = taken(ext, PRESETS, arranged);
        let (layouts, ext) = taken(ext, LAYOUTS, laid);
        let (uses, ext) = taken(ext, USES, used);
        let (shelves, ext) = taken(ext, SHELVES, |bytes| {
            let mut r = Reader::new(bytes);
            let shelves = r.get()?;
            r.end()?;
            Ok(shelves)
        });
        Ok(Profile {
            settings,
            presets,
            layouts,
            shelves,
            uses,
            zone,
            ext,
        })
    }
}

/// What `read` makes of `tag` in `ext`, and `ext` without it; or, if it
/// cannot be read whole, nothing, and `ext` as it is, the tag kept.
fn taken<T: Default>(
    ext: Ext,
    tag: u16,
    read: fn(&[u8]) -> Result<T>,
) -> (T, Ext) {
    match ext.get(tag).map(read) {
        Some(Ok(value)) => (value, ext.without(tag)),
        Some(Err(_)) | None => (T::default(), ext),
    }
}

/// The bytes of `SHELVES`.
fn shelved(shelves: &Shelves) -> Vec<u8> {
    let mut w = Writer::new();
    w.put(shelves);
    w.finish()
}

/// The bytes of `PRESETS`: the count, then each preset's id, name and
/// panels.
fn presets(presets: &[Preset]) -> Vec<u8> {
    let mut w = Writer::new();
    w.uint(presets.len() as u64);
    presets.iter().for_each(|preset| {
        w.uint(u64::from(preset.id));
        w.str(&preset.name);
        put(&mut w, &preset.panels);
    });
    w.finish()
}

/// The presets the bytes of `PRESETS` hold.
fn arranged(bytes: &[u8]) -> Result<Vec<Preset>> {
    let mut r = Reader::new(bytes);
    let count = r.count()?;
    let presets = (0..count)
        .map(|_| {
            let id = small(r.uint()?)?;
            let name = r.str()?;
            let panels = panels(&mut r)?;
            Ok(Preset { panels, name, id })
        })
        .collect::<Result<Vec<Preset>>>()?;
    r.end()?;
    Ok(presets)
}

/// The bytes of `LAYOUTS`: the count, then each kind's root body tag and
/// panels.
fn layouts(layouts: &[Layout]) -> Vec<u8> {
    let mut w = Writer::new();
    w.uint(layouts.len() as u64);
    layouts.iter().for_each(|layout| {
        w.uint(layout.root.tag());
        put(&mut w, &layout.panels);
    });
    w.finish()
}

/// The layouts the bytes of `LAYOUTS` hold.
fn laid(bytes: &[u8]) -> Result<Vec<Layout>> {
    let mut r = Reader::new(bytes);
    let count = r.count()?;
    let layouts = (0..count)
        .map(|_| {
            let root = Root::read(&mut r)?;
            let panels = panels(&mut r)?;
            Ok(Layout { panels, root })
        })
        .collect::<Result<Vec<Layout>>>()?;
    r.end()?;
    Ok(layouts)
}

/// Writes a count of `panels`, then each one's edge and items.
fn put(w: &mut Writer, panels: &[Docked]) {
    w.uint(panels.len() as u64);
    panels.iter().for_each(|panel| {
        w.uint(u64::from(panel.edge));
        w.uint(panel.items.len() as u64);
        panel
            .items
            .iter()
            .for_each(|item| w.uint(u64::from(*item)));
    });
}

/// The panels `put` wrote.
fn panels(r: &mut Reader<'_>) -> Result<Vec<Docked>> {
    let count = r.count()?;
    (0..count)
        .map(|_| docked(r))
        .collect()
}

/// One panel, as `put` wrote it.
fn docked(r: &mut Reader<'_>) -> Result<Docked> {
    let edge = u8::try_from(r.uint()?).map_err(|_| Error::Range)?;
    let count = r.count()?;
    let items = (0..count)
        .map(|_| small(r.uint()?))
        .collect::<Result<Vec<u16>>>()?;
    Ok(Docked { items, edge })
}

/// The bytes of `USES`: the count, then each document's raw identity and
/// the id of the preset it uses.
fn uses(uses: &BTreeMap<DocID, u16>) -> Vec<u8> {
    let mut w = Writer::new();
    w.uint(uses.len() as u64);
    uses.iter().for_each(|(doc, id)| {
        w.raw(doc.bytes());
        w.uint(u64::from(*id));
    });
    w.finish()
}

/// The preset each document uses, as the bytes of `USES` hold them.
fn used(bytes: &[u8]) -> Result<BTreeMap<DocID, u16>> {
    let mut r = Reader::new(bytes);
    let count = r.count()?;
    let uses = (0..count)
        .map(|_| {
            let raw: [u8; 16] = r
                .raw(16)?
                .try_into()
                .map_err(|_| Error::Truncated)?;
            Ok((DocID::new(raw), small(r.uint()?)?))
        })
        .collect::<Result<BTreeMap<DocID, u16>>>()?;
    r.end()?;
    Ok(uses)
}

/// `value` as a `u16`, refusing more.
fn small(value: u64) -> Result<u16> {
    u16::try_from(value).map_err(|_| Error::Range)
}

#[cfg(test)]
mod test {
    use super::*;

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
