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
use crate::glyph::Body;
use crate::link::Link;
use crate::version::Mint;
use crate::version::Stamp;

/* CONSTANTS */

const HIDDEN: u16 = 2;
const LOCKED: u16 = 4;
const MINTS: u16 = 10;
const LINKS: u16 = 12;
const PAGES: u16 = 6;
const SYNCED: u16 = 14;
const ROOT: u16 = 16;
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

/// What kind of document an entry is, by its root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Root {
    /// A conversation with the agent.
    Session,
    /// A handwritten note.
    Canvas,
    /// A PDF.
    Pdf,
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
    /// What the server last acknowledged of it, if it ever did.
    pub synced: Option<Synced>,
    /// What kind of document it is.
    pub root: Root,
    /// The links it holds, as the working copy was last saved.
    pub links: Vec<Link>,
    /// Tags this build does not know.
    pub ext: Ext,
}

/// What the server last acknowledged of a document's entry: its card, and
/// how many of its versions, oldest first. What differs from it has yet to
/// be sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Synced {
    /// The card.
    pub card: Card,
    /// How many versions.
    pub mints: u32,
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

/// What of a document's entry the device and the server share. Each field
/// is last-writer-wins on its own: a writer names the fields it changed,
/// and the server takes them in the order they arrive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// The screen it was last left at.
    pub last: Option<Last>,
    /// Its title.
    pub title: String,
    /// When it was created.
    pub created: Stamp,
    /// Kept out of the library.
    pub hidden: bool,
    /// Its content cannot change.
    pub locked: bool,
}

/* IMPLEMENTATIONS */

impl Card {
    /// Its creation time.
    pub const CREATED: u16 = 16;
    /// Its hidden flag.
    pub const HIDDEN: u16 = 2;
    /// Its locked flag.
    pub const LOCKED: u16 = 4;
    /// Its title.
    pub const TITLE: u16 = 1;
    /// Its last screen.
    pub const LAST: u16 = 8;
    /// Every field.
    pub const ALL: u16 = 31;

    /// The fields in which it and `other` differ.
    pub fn differs(&self, other: &Card) -> u16 {
        [
            (Card::CREATED, self.created != other.created),
            (Card::HIDDEN, self.hidden != other.hidden),
            (Card::LOCKED, self.locked != other.locked),
            (Card::TITLE, self.title != other.title),
            (Card::LAST, self.last != other.last),
        ]
        .into_iter()
        .filter(|(_, differ)| *differ)
        .fold(0, |fields, (field, _)| fields | field)
    }

    /// The card with the `fields` of `other` in place of its own.
    pub fn with(self, other: &Card, fields: u16) -> Card {
        let take = |field: u16| fields & field != 0;
        Card {
            created: pick(take(Card::CREATED), self.created, other.created),
            hidden: pick(take(Card::HIDDEN), self.hidden, other.hidden),
            locked: pick(take(Card::LOCKED), self.locked, other.locked),
            title: pick(take(Card::TITLE), self.title, other.title.clone()),
            last: pick(take(Card::LAST), self.last, other.last),
        }
    }
}

impl Root {
    /// The kind of document whose root is `body`, if it can be a root.
    pub fn of(body: &Body) -> Option<Root> {
        match body {
            Body::Session(_) => Some(Root::Session),
            Body::Canvas => Some(Root::Canvas),
            Body::Pdf(_) => Some(Root::Pdf),
            _ => None,
        }
    }

    /// What the library calls it.
    pub fn name(self) -> &'static str {
        match self {
            Root::Session => "AI session",
            Root::Canvas => "Note",
            Root::Pdf => "PDF",
        }
    }

    /// What an entry without its tag is: a PDF if it counts pages, or
    /// else a note.
    fn inferred(pages: Option<u32>) -> Root {
        match pages {
            Some(_) => Root::Pdf,
            None => Root::Canvas,
        }
    }

    /// The tag its root body is written with.
    pub(crate) fn tag(self) -> u64 {
        match self {
            Root::Session => 8,
            Root::Canvas => 0,
            Root::Pdf => 2,
        }
    }

    /// The root whose body's tag is next in `r`.
    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Root> {
        let tag = r.uint()?;
        [Root::Session, Root::Canvas, Root::Pdf]
            .into_iter()
            .find(|root| root.tag() == tag)
            .ok_or(Error::Range)
    }
}

impl Meta {
    /// The entry of a new document titled `title`, made and opened at
    /// `now`: a note, unflagged, unversioned, never left.
    pub fn new(title: String, now: Stamp) -> Meta {
        Meta {
            ext: Ext::default(),
            links: Vec::new(),
            mints: Vec::new(),
            root: Root::Canvas,
            synced: None,
            created: now,
            opened: now,
            hidden: false,
            locked: false,
            pages: None,
            last: None,
            title,
        }
    }

    /// What of it the device and the server share.
    pub fn card(&self) -> Card {
        Card {
            title: self.title.clone(),
            created: self.created,
            hidden: self.hidden,
            locked: self.locked,
            last: self.last,
        }
    }

    /// The entry with `card` in place of what it shares.
    pub fn carded(self, card: Card) -> Meta {
        Meta {
            created: card.created,
            hidden: card.hidden,
            locked: card.locked,
            title: card.title,
            last: card.last,
            ..self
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
    /// `now`: it keeps what the document is (its kind and page count), and
    /// nothing of its history or flags.
    pub fn copy(&self, title: String, now: Stamp) -> Meta {
        Meta {
            pages: self.pages,
            root: self.root,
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
                view.put(&last);
                ext.with(LAST, view.finish())
            },
            None => ext,
        };
        let ext = match self.root == Root::inferred(self.pages) {
            false => {
                let mut kind = Writer::new();
                kind.uint(self.root.tag());
                ext.with(ROOT, kind.finish())
            },
            true => ext,
        };
        let ext = match &self.synced {
            Some(synced) => {
                let mut state = Writer::new();
                state.put(&synced.card);
                state.uint(u64::from(synced.mints));
                ext.with(SYNCED, state.finish())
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
        let links = ext
            .get(LINKS)
            .and_then(links)
            .filter(|list| !list.is_empty());
        let ext = match links {
            Some(_) => ext.without(LINKS),
            None => ext,
        };
        let synced = ext.get(SYNCED).and_then(synced);
        let ext = match synced {
            Some(_) => ext.without(SYNCED),
            None => ext,
        };
        let pages = ext.get(PAGES).and_then(pages);
        let kind = ext.get(ROOT).and_then(root);
        let ext = match kind {
            Some(_) => ext.without(ROOT),
            None => ext,
        };
        Ok(Meta {
            pages,
            synced,
            root: kind.unwrap_or(Root::inferred(pages)),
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

impl Encode for Last {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.origin);
        w.uint(u64::from(self.zoom));
        w.uint(
            self.page
                .map_or(0, |n| u64::from(n) + 1),
        );
    }
}

impl Decode for Last {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let origin: Point = r.get()?;
        let zoom = u32::try_from(r.uint()?).map_err(|_| Error::Range)?;
        let page = match r.uint()? {
            0 => None,
            n => Some(u32::try_from(n - 1).map_err(|_| Error::Range)?),
        };
        Ok(Last { origin, page, zoom })
    }
}

impl Encode for Card {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.title);
        w.put(&self.created);
        w.bool(self.hidden);
        w.bool(self.locked);
        w.bool(self.last.is_some());
        if let Some(last) = &self.last {
            w.put(last);
        }
        w.put(&Ext::default());
    }
}

impl Decode for Card {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let title = r.str()?;
        let created = r.get()?;
        let hidden = r.bool()?;
        let locked = r.bool()?;
        let last = match r.bool()? {
            true => Some(r.get()?),
            false => None,
        };
        r.get::<Ext>()?;
        Ok(Card {
            created,
            hidden,
            locked,
            title,
            last,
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
    Reader::new(bytes).get().ok()
}

fn root(bytes: &[u8]) -> Option<Root> {
    Root::read(&mut Reader::new(bytes)).ok()
}

fn synced(bytes: &[u8]) -> Option<Synced> {
    let mut state = Reader::new(bytes);
    let card = state.get().ok()?;
    let mints = u32::try_from(state.uint().ok()?).ok()?;
    Some(Synced { card, mints })
}

/// `theirs` if `take`, else `ours`.
fn pick<T>(take: bool, ours: T, theirs: T) -> T {
    match take {
        true => theirs,
        false => ours,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::open;
    use crate::codec::seal;
    use crate::geom::Sp;

    #[test]
    fn a_card_takes_only_the_fields_it_is_told_to() {
        let meta = Meta::new("Ours".into(), Stamp(1));
        let ours = meta.card();
        let theirs = Card {
            title: "Theirs".into(),
            hidden: true,
            ..ours.clone()
        };
        assert_eq!(ours.differs(&theirs), Card::TITLE | Card::HIDDEN);
        let merged = ours.with(&theirs, Card::TITLE);
        assert_eq!(merged.title, "Theirs");
        assert!(!merged.hidden, "a field not named stays");
        assert_eq!(merged.with(&theirs, Card::ALL), theirs);
        assert_eq!(meta.clone().carded(meta.card()), meta);
    }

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
            synced: None,
            root: Root::Canvas,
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
                    synced: None,
                    root: Root::Canvas,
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
