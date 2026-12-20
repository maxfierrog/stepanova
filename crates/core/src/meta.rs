//! # Meta Module
//!
//! A document's entry in the device's catalog: what the library shows about
//! it without opening it.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::version::Stamp;

/* CONSTANTS */

const HIDDEN: u16 = 2;
const LOCKED: u16 = 4;

/* API STRUCTURES */

/// A document's catalog entry. The flags travel as non-critical extension
/// tags, so entries written before them read as unflagged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    /// When it was created.
    pub created: Stamp,
    /// When it was last opened.
    pub opened: Stamp,
    /// Its title.
    pub title: String,
    /// Kept out of the library.
    pub hidden: bool,
    /// Its content cannot change.
    pub locked: bool,
}

/* IMPLEMENTATIONS */

impl Object for Meta {
    const KIND: Kind = Kind::Meta;
    const SCHEMA: u8 = 1;
}

impl Encode for Meta {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.title);
        w.put(&self.created);
        w.put(&self.opened);
        let flag = |ext: Ext, tag, on| match on {
            true => ext.with(tag, Vec::new()),
            false => ext,
        };
        let ext = flag(Ext::default(), HIDDEN, self.hidden);
        w.put(&flag(ext, LOCKED, self.locked));
    }
}

impl Decode for Meta {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let title = r.str()?;
        let created: Stamp = r.get()?;
        let opened: Stamp = r.get()?;
        let ext: Ext = r.get()?;
        Ok(Meta {
            hidden: ext.has(HIDDEN),
            locked: ext.has(LOCKED),
            created,
            opened,
            title,
        })
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::open;
    use crate::codec::seal;

    #[test]
    fn meta_round_trips_with_any_title() {
        let meta = Meta {
            title: "Note, 20 Dec 2026 · ✎".into(),
            created: Stamp(1),
            opened: Stamp(2),
            hidden: false,
            locked: false,
        };
        assert_eq!(open::<Meta>(&seal(&meta)), Ok(meta.clone()));
        let flagged = Meta {
            hidden: true,
            locked: true,
            ..meta
        };
        assert_eq!(open::<Meta>(&seal(&flagged)), Ok(flagged));
    }
}
