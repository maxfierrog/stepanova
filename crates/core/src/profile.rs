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

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::session::Effort;
use crate::session::Params;
use crate::session::Tier;

/* CONSTANTS */

const THUMBS: u16 = 2;
const OPEN: u16 = 4;
const TIER: u16 = 6;
const EFFORT: u16 = 8;
const HAND: u16 = 10;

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
    /// The settings.
    pub settings: Settings,
    /// Tags this build does not know, kept as they were.
    pub ext: Ext,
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
        Ok(Profile {
            ext: ext
                .without(THUMBS)
                .without(OPEN)
                .without(TIER)
                .without(EFFORT)
                .without(HAND),
            settings,
        })
    }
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
            ext: Ext::default().with(12, vec![1, 2, 3]),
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
