//! # Profile Module
//!
//! The device's own state, kept apart from every document: for now, its
//! settings. A profile is replaced whole and never merged. Fields added
//! later travel as extension tags, so a profile written by a newer build
//! keeps them when an older one rewrites it.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;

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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// How the clock counts hours.
    pub clock: Clock,
}

/* IMPLEMENTATIONS */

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
        w.put(&self.ext);
    }
}

impl Decode for Profile {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let clock = match r.uint()? {
            0 => Clock::Full,
            1 => Clock::Half,
            _ => return Err(Error::Range),
        };
        Ok(Profile {
            settings: Settings { clock },
            ext: r.get()?,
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
        let profile = Profile {
            settings: Settings { clock: Clock::Half },
            ext: Ext::default().with(8, vec![1, 2, 3]),
        };
        assert_eq!(open::<Profile>(&seal(&profile)), Ok(profile));
    }

    #[test]
    fn an_unknown_clock_is_refused() {
        let mut w = Writer::new();
        w.uint(Kind::Profile as u64);
        w.uint(1);
        w.uint(7);
        w.put(&Ext::default());
        assert_eq!(open::<Profile>(&w.finish()), Err(Error::Range));
    }
}
