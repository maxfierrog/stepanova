//! # Profile Module
//!
//! The device's own state, kept apart from every document: for now, its
//! settings. A profile is replaced whole and never merged. Fields added
//! after the first schema travel as non-critical extension tags, read with
//! their defaults when absent, and tags written by a newer build are kept
//! when an older one rewrites the profile. A setting whose value this build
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

/* CONSTANTS */

const THUMBS: u16 = 2;
const OPEN: u16 = 4;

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
    /// How the clock counts hours.
    pub clock: Clock,
}

/* IMPLEMENTATIONS */

impl Default for Settings {
    fn default() -> Self {
        Self {
            thumbs: Open::First,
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
        let ext = self
            .ext
            .clone()
            .with(THUMBS, choice(self.settings.thumbs))
            .with(OPEN, choice(self.settings.open));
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
        let settings = Settings {
            thumbs: choice(THUMBS, Open::First),
            open: choice(OPEN, Open::Last),
            clock,
        };
        Ok(Profile {
            ext: ext.without(THUMBS).without(OPEN),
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
        let settings = Settings {
            thumbs: Open::Last,
            open: Open::First,
            clock: Clock::Half,
        };
        let profile = Profile {
            ext: Ext::default().with(8, vec![1, 2, 3]),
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
            thumbs: Open::First,
            open: Open::First,
            clock: Clock::Full,
        };
        assert_eq!(settings, expected);
    }
}
