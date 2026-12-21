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
use crate::geom::Point;
use crate::link::Link;
use crate::version::Mint;
use crate::version::Stamp;

/* CONSTANTS */

const HIDDEN: u16 = 2;
const LOCKED: u16 = 4;
const MINTS: u16 = 10;
const LINKS: u16 = 12;
const PAGES: u16 = 6;
const LAST: u16 = 8;

/* ENUMERATIONS */

/// One change to a catalog entry, as its writers make them: a writer sends
/// only what it changed, so changes to other fields, from elsewhere, are
/// never undone by an old copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// The links the document holds.
    Links(Vec<Link>),
    /// Its title.
    Title(String),
    /// Kept out of the library, or not.
    Hidden(bool),
    /// Its content cannot change, or can.
    Locked(bool),
    /// When it was last opened.
    Opened(Stamp),
    /// The screen it was last left at.
    Left(Last),
}

/* API STRUCTURES */

/// A document's catalog entry. The flags, the page count, the last screen,
/// the versions and the links travel as non-critical extension tags:
/// entries written before them read as an unflagged, unversioned note
/// without links, a tag this build
/// cannot read counts as absent, and tags from newer builds are kept as
/// they were. Versions this build cannot read are kept too, never lost to
/// a rewrite.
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
    /// Its versions, oldest first.
    pub mints: Vec<Mint>,
    /// The links it holds, as the working copy was last saved.
    pub links: Vec<Link>,
    /// Tags this build does not know.
    pub ext: Ext,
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

impl Meta {
    /// The entry of a new document titled `title`, made and opened at
    /// `now`: a note, unflagged, unversioned, never left.
    pub fn new(title: String, now: Stamp) -> Meta {
        Meta {
            ext: Ext::default(),
            links: Vec::new(),
            mints: Vec::new(),
            created: now,
            opened: now,
            hidden: false,
            locked: false,
            pages: None,
            last: None,
            title,
        }
    }

    /// Whether it holds versions this build cannot read, which a rewrite
    /// keeps and nothing may add to.
    pub fn unread(&self) -> bool {
        self.ext.has(MINTS)
    }

    /// Applies `change`.
    pub fn apply(&mut self, change: &Change) {
        match change {
            Change::Links(links) => self.links = links.clone(),
            Change::Title(title) => self.title = title.clone(),
            Change::Hidden(hidden) => self.hidden = *hidden,
            Change::Locked(locked) => self.locked = *locked,
            Change::Opened(opened) => self.opened = *opened,
            Change::Left(last) => self.last = Some(*last),
        }
    }

    /// The entry of a copy of this document titled `title`, made at
    /// `now`: it keeps what the document is (its page count), and nothing
    /// of its history or flags.
    pub fn copy(&self, title: String, now: Stamp) -> Meta {
        Meta {
            pages: self.pages,
            ..Meta::new(title, now)
        }
    }
}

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
        let ext = flag(self.ext.clone(), HIDDEN, self.hidden);
        let ext = flag(ext, LOCKED, self.locked);
        let ext = match self.pages {
            Some(pages) => {
                let mut count = Writer::new();
                count.uint(u64::from(pages));
                ext.with(PAGES, count.finish())
            },
            None => ext,
        };
        let ext = match self.mints.is_empty() {
            false => {
                let mut list = Writer::new();
                list.uint(self.mints.len() as u64);
                self.mints
                    .iter()
                    .for_each(|mint| list.put(mint));
                ext.with(MINTS, list.finish())
            },
            true => ext,
        };
        let ext = match self.links.is_empty() {
            false => {
                let mut list = Writer::new();
                list.uint(self.links.len() as u64);
                self.links
                    .iter()
                    .for_each(|link| list.put(link));
                ext.with(LINKS, list.finish())
            },
            true => ext,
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
        let mints = ext
            .get(MINTS)
            .and_then(mints)
            .filter(|list| !list.is_empty());
        let ext = match mints {
            Some(_) => ext.without(MINTS),
            None => ext,
        };
        let links = ext.get(LINKS).and_then(links);
        let ext = match links {
            Some(_) => ext.without(LINKS),
            None => ext,
        };
        Ok(Meta {
            pages: ext.get(PAGES).and_then(pages),
            last: ext.get(LAST).and_then(last),
            mints: mints.unwrap_or_default(),
            links: links.unwrap_or_default(),
            hidden: ext.has(HIDDEN),
            locked: ext.has(LOCKED),
            ext: ext
                .without(HIDDEN)
                .without(LOCKED)
                .without(PAGES)
                .without(LAST),
            created,
            opened,
            title,
        })
    }
}

/// A page count tag, if it reads as one.
fn pages(bytes: &[u8]) -> Option<u32> {
    let mut count = Reader::new(bytes);
    let pages = u32::try_from(count.uint().ok()?).ok()?;
    count.end().ok()?;
    Some(pages)
}

/// A version list tag, if it reads as one. An empty list is never written,
/// so one does not read.
fn mints(bytes: &[u8]) -> Option<Vec<Mint>> {
    let mut list = Reader::new(bytes);
    let count = list.count().ok()?;
    let mints = (0..count)
        .map(|_| list.get::<Mint>().ok())
        .collect::<Option<Vec<Mint>>>()?;
    list.end().ok()?;
    Some(mints)
}

/// A link list tag, if it reads as one.
fn links(bytes: &[u8]) -> Option<Vec<Link>> {
    let mut list = Reader::new(bytes);
    let count = list.count().ok()?;
    let links = (0..count)
        .map(|_| list.get::<Link>().ok())
        .collect::<Option<Vec<Link>>>()?;
    list.end().ok()?;
    Some(links)
}

/// A last screen tag, if it reads as one. A newer build may append fields,
/// which are ignored; the first shape, without a page, is not read.
fn last(bytes: &[u8]) -> Option<Last> {
    let mut view = Reader::new(bytes);
    let origin: Point = view.get().ok()?;
    let zoom = u32::try_from(view.uint().ok()?).ok()?;
    let page = match view.uint().ok()? {
        0 => None,
        n => Some(u32::try_from(n - 1).ok()?),
    };
    Some(Last { origin, page, zoom })
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::open;
    use crate::codec::seal;
    use crate::geom::Sp;

    #[test]
    fn a_change_touches_its_own_field_and_nothing_else() {
        let before = Meta::new("Note".into(), Stamp(1));
        let mut meta = before.clone();
        meta.apply(&Change::Hidden(true));
        assert!(meta.hidden);
        assert_eq!(
            Meta {
                hidden: false,
                ..meta.clone()
            },
            before
        );
        meta.apply(&Change::Opened(Stamp(9)));
        assert_eq!(meta.opened, Stamp(9));
        assert!(meta.hidden, "an earlier change stays");
    }

    #[test]
    fn meta_round_trips_with_any_title() {
        let meta = Meta {
            links: Vec::new(),
            title: "Note, 20 Dec 2026 · ✎".into(),
            ext: Ext::default(),
            mints: Vec::new(),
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

    #[test]
    fn versions_this_build_cannot_read_survive_a_rewrite() {
        [vec![0], vec![1, 9], vec![2]]
            .into_iter()
            .for_each(|value| {
                let ext = Ext::default().with(MINTS, value);
                let meta = Meta {
                    links: Vec::new(),
                    title: "Kept".into(),
                    ext: ext.clone(),
                    mints: Vec::new(),
                    created: Stamp(1),
                    opened: Stamp(2),
                    hidden: false,
                    locked: false,
                    pages: None,
                    last: None,
                };
                let again = open::<Meta>(&seal(&meta)).unwrap();
                assert_eq!(again.ext, ext);
                assert_eq!(seal(&again), seal(&meta));
            });
    }

    #[test]
    fn a_tag_unread_counts_as_absent_and_unknown_tags_are_kept() {
        let ext = Ext::default()
            .with(PAGES, vec![0xff])
            .with(10, vec![1, 2]);
        let mut w = Writer::new();
        w.uint(Kind::Meta as u64);
        w.uint(1);
        w.str("Measure");
        w.put(&Stamp(1));
        w.put(&Stamp(2));
        w.put(&ext.with(HIDDEN, Vec::new()));
        let meta = open::<Meta>(&w.finish()).unwrap();
        assert_eq!((meta.pages, meta.hidden), (None, true));
        assert_eq!(meta.ext.get(10), Some(&[1, 2][..]));
        let again = open::<Meta>(&seal(&meta)).unwrap();
        assert_eq!(again.ext.get(10), Some(&[1, 2][..]));
    }
}
