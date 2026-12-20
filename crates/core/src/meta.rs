//! # Meta Module
//!
//! A document's entry in the device's catalog: what the library shows about
//! it without opening it.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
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
const PAGES: u16 = 6;

/* API STRUCTURES */

/// A document's catalog entry. The flags and the page count travel as
/// non-critical extension tags, so entries written before them read as an
/// unflagged note.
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
    /// For a PDF, its number of pages; a note has none.
    pub pages: Option<u32>,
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
        let ext = flag(ext, LOCKED, self.locked);
        let ext = match self.pages {
            Some(pages) => {
                let mut count = Writer::new();
                count.uint(u64::from(pages));
                ext.with(PAGES, count.finish())
            },
            None => ext,
        };
        w.put(&ext);
    }
}

impl Decode for Meta {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let title = r.str()?;
        let created: Stamp = r.get()?;
        let opened: Stamp = r.get()?;
        let ext: Ext = r.get()?;
        let pages = match ext.get(PAGES) {
            Some(bytes) => {
                let mut count = Reader::new(bytes);
                let pages = count.uint()?;
                count.end()?;
                Some(u32::try_from(pages).map_err(|_| Error::Range)?)
            },
            None => None,
        };
        Ok(Meta {
            hidden: ext.has(HIDDEN),
            locked: ext.has(LOCKED),
            pages,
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
            pages: None,
        };
        assert_eq!(open::<Meta>(&seal(&meta)), Ok(meta.clone()));
        let flagged = Meta {
            pages: Some(608),
            hidden: true,
            locked: true,
            ..meta
        };
        assert_eq!(open::<Meta>(&seal(&flagged)), Ok(flagged));
    }
}
