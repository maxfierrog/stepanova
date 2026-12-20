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
use crate::geom::Point;
use crate::version::Stamp;

/* CONSTANTS */

const HIDDEN: u16 = 2;
const LOCKED: u16 = 4;
const PAGES: u16 = 6;
const LAST: u16 = 8;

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
    /// The screen it was last left at, if it was left since this was kept.
    pub last: Option<Last>,
}

/// A screen of a document: the point at its top left, and the zoom. In a
/// paginated document the point is in the space of a page, so it survives
/// any change in how the pages are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Last {
    /// The point at the screen's top left pixel: in the document, or in
    /// page `page`.
    pub origin: Point,
    /// The page whose space `origin` is in, from 0.
    pub page: Option<u32>,
    /// The zoom, in percent.
    pub zoom: u32,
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
        let ext = match self.last {
            Some(last) => {
                let mut view = Writer::new();
                view.put(&last.origin);
                view.uint(u64::from(last.zoom));
                view.uint(
                    last.page
                        .map_or(0, |n| u64::from(n) + 1),
                );
                ext.with(LAST, view.finish())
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
        let last = match ext.get(LAST) {
            Some(bytes) => {
                let mut view = Reader::new(bytes);
                let origin: Point = view.get()?;
                let zoom =
                    u32::try_from(view.uint()?).map_err(|_| Error::Range)?;
                let page = match view.done() {
                    true => None,
                    false => Some(view.uint()?),
                };
                view.end()?;
                match page {
                    Some(0) => Some(Last {
                        page: None,
                        origin,
                        zoom,
                    }),
                    Some(n) => Some(Last {
                        page: Some(
                            u32::try_from(n - 1).map_err(|_| Error::Range)?,
                        ),
                        origin,
                        zoom,
                    }),
                    None => None,
                }
            },
            None => None,
        };
        Ok(Meta {
            hidden: ext.has(HIDDEN),
            locked: ext.has(LOCKED),
            pages,
            last,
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
    use crate::geom::Sp;

    #[test]
    fn meta_round_trips_with_any_title() {
        let meta = Meta {
            title: "Note, 20 Dec 2026 · ✎".into(),
            created: Stamp(1),
            opened: Stamp(2),
            hidden: false,
            locked: false,
            pages: None,
            last: None,
        };
        assert_eq!(open::<Meta>(&seal(&meta)), Ok(meta.clone()));
        let origin = Point::new(Sp(-5), Sp(1 << 40));
        let flagged = Meta {
            last: Some(Last {
                page: Some(3),
                zoom: 70,
                origin,
            }),
            pages: Some(608),
            hidden: true,
            locked: true,
            ..meta
        };
        assert_eq!(open::<Meta>(&seal(&flagged)), Ok(flagged));
    }
}
