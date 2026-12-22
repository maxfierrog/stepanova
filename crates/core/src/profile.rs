//! # Profile Module
//!
//! The device's own state, kept apart from every document: for now, its
//! settings, among them the model parameters new questions start with. A
//! profile is replaced whole and never merged. Fields added after the first
//! schema travel as non-critical extension tags, read with their defaults
//! when absent, and tags written by a newer build are kept when an older
//! one rewrites the profile. A setting whose value this build
//! does not know, which a newer build may write, reads as its default, so
//! one such value never costs the rest.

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
use crate::session::Effort;
use crate::session::Params;
use crate::session::Tier;

/* CONSTANTS */

const THUMBS: u16 = 2;
const OPEN: u16 = 4;
const TIER: u16 = 6;
const EFFORT: u16 = 8;
const HAND: u16 = 10;
const PRESETS: u16 = 12;
const USES: u16 = 14;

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
    /// The preset each document uses, by its id, for those that use one;
    /// the others use the default for their kind.
    pub uses: BTreeMap<DocID, u16>,
    /// The presets the person made.
    pub presets: Vec<Preset>,
    /// The settings.
    pub settings: Settings,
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
        let settings = Settings {
            thumbs: choice(THUMBS, Open::First),
            open: choice(OPEN, Open::Last),
            asks: Params { effort, tier },
            clock,
            hand,
        };
        let presets = ext
            .get(PRESETS)
            .and_then(|bytes| arranged(bytes).ok())
            .unwrap_or_default();
        let uses = ext
            .get(USES)
            .and_then(|bytes| used(bytes).ok())
            .unwrap_or_default();
        Ok(Profile {
            ext: ext
                .without(THUMBS)
                .without(OPEN)
                .without(TIER)
                .without(EFFORT)
                .without(HAND)
                .without(PRESETS)
                .without(USES),
            settings,
            presets,
            uses,
        })
    }
}

/// The bytes of `PRESETS`: the count, then each preset's id, name and
/// panels, each panel its edge and its items.
fn presets(presets: &[Preset]) -> Vec<u8> {
    let mut w = Writer::new();
    w.uint(presets.len() as u64);
    presets.iter().for_each(|preset| {
        w.uint(u64::from(preset.id));
        w.str(&preset.name);
        w.uint(preset.panels.len() as u64);
        preset
            .panels
            .iter()
            .for_each(|panel| {
                w.uint(u64::from(panel.edge));
                w.uint(panel.items.len() as u64);
                panel
                    .items
                    .iter()
                    .for_each(|item| w.uint(u64::from(*item)));
            });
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
            let panels = r.count()?;
            let panels = (0..panels)
                .map(|_| docked(&mut r))
                .collect::<Result<Vec<Docked>>>()?;
            Ok(Preset { panels, name, id })
        })
        .collect::<Result<Vec<Preset>>>()?;
    r.end()?;
    Ok(presets)
}

/// One panel of a preset, as `PRESETS` holds it.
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
            asks,
        };
        let profile = Profile {
            ext: Ext::default().with(20, vec![1, 2, 3]),
            presets: vec![Preset {
                panels: vec![Docked {
                    items: vec![1, 2, 3],
                    edge: 2,
                }],
                name: "Lecture notes".into(),
                id: 3,
            }],
            uses: BTreeMap::from([(DocID::new([5; 16]), 3)]),
            settings,
        };
        assert_eq!(open::<Profile>(&seal(&profile)), Ok(profile));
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
        };
        assert_eq!(settings, expected);
    }
}
