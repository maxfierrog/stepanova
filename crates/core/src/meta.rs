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
use crate::codec::record;
use crate::codec::seal;
use crate::codec::tagged;
use crate::entry::Fact;
use crate::geom::Point;
use crate::glyph::Body;
use crate::hash::DeviceID;
use crate::hash::Hash;
use crate::link::Link;
use crate::version::Head;
use crate::version::Mint;
use crate::version::Stamp;

/* CONSTANTS */

/// What earlier builds called a session in the title they gave it.
const SESSION: &str = "AI session";

const HIDDEN: u16 = 2;
const LOCKED: u16 = 4;
const MINTS: u16 = 10;
const LINKS: u16 = 12;
const COUNT: u16 = 6;
const SYNCED: u16 = 14;
const ROOT: u16 = 16;
const LAST: u16 = 8;
const SENT: u16 = 24;
const HOME: u16 = 18;
const AUTHOR: u16 = 20;
const WORK: u16 = 22;
const NEWS: u16 = 26;

/* ENUMERATIONS */

/// One change to a catalog entry, as its writers make them: a writer sends
/// only what it changed, so changes to other fields, from elsewhere, are
/// never undone by an old copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Who its file says wrote it.
    Author(Option<String>),
    /// How many pages, turns or words it has.
    Count(Option<u32>),
    /// The links the document holds.
    Links(Vec<Link>),
    /// When it was last opened.
    Opened(Stamp),
    /// Whether it holds an answer not seen yet.
    News(bool),
    /// Something of what every device says of it.
    Fact(Fact),
}

/// What kind of document an entry is, by its root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Root {
    /// A conversation with the agent.
    Session,
    /// A handwritten note.
    Canvas,
    /// An EPUB.
    Epub,
    /// A PDF.
    Pdf,
}

/// Where a document's content is: its entry, its preview and the links it
/// holds stay on the device either way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Home {
    /// On the device, and on the server too once it is backed up.
    #[default]
    Device,
    /// On the server alone, and to come back once that is in reach.
    Wanted,
    /// On the server alone.
    Server,
}

/* API STRUCTURES */

/// A document's catalog entry. The flags, the count, the last screen, the
/// versions and the links travel as non-critical extension tags: entries
/// written before them read as an unflagged, unversioned note without links, a
/// tag this build cannot read counts as absent, and tags from newer builds are
/// kept as they were. Versions this build cannot read are kept too, never lost
/// to a rewrite.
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
    /// It holds an answer that came while it was closed, and it has not been
    /// opened since.
    pub news: bool,
    /// How many pages a PDF has, turns a session, or words an EPUB, whose
    /// pages are as many as its type makes them; a note has none.
    pub count: Option<u32>,
    /// Who wrote it, if its file says: shown while `work` does not.
    pub author: Option<String>,
    /// The screen it was last left at, if it was left since this was kept.
    pub last: Option<Last>,
    /// Its versions, oldest first.
    pub mints: Vec<Mint>,
    /// What the server last acknowledged of it, if it ever did.
    pub synced: Option<Synced>,
    /// The version of what it shares that was sent and not acknowledged
    /// yet, if there is one: the server may have it or not.
    pub sent: Option<Sent>,
    /// What kind of document it is.
    pub root: Root,
    /// Where its content is.
    pub home: Home,
    /// What is known of the work it holds.
    pub work: Work,
    /// The links it holds, as the working copy was last saved.
    pub links: Vec<Link>,
    /// Tags this build does not know.
    pub ext: Ext,
}

/// What a library's catalogue says of a work besides its title, as whoever
/// filed it found out: a part that is not known, or that such a work does
/// not have, is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Who wrote it, in the order it names them.
    pub authors: Vec<String>,
    /// Who published it, or the journal, conference or archive it is in.
    pub publisher: String,
    /// What it is about, each in a word or a few.
    pub tags: Vec<String>,
    /// The language it is in here.
    pub language: String,
    /// Which edition or translation this is, if there are others.
    pub edition: String,
    /// The address it was had from.
    pub source: String,
    /// What it says, in a few sentences.
    pub about: String,
    /// When it first appeared: "2017-06-12", "2017-06", "1895", or in words.
    pub date: String,
    /// The number it is known by, and of which kind: "DOI 10.1000/182".
    pub id: String,
}

/// What the server last acknowledged of a document's entry: its card, the
/// version of it that has that card, if that is known, and how many of the
/// document's versions, oldest first. What differs from it has yet to be
/// sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Synced {
    /// The version of the entry.
    pub head: Option<Hash>,
    /// The card.
    pub card: Card,
    /// How many versions.
    pub mints: u32,
}

/// A version of what a document's entry shares, as it was made to be sent:
/// it follows the last the server acknowledged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    /// The card.
    pub card: Card,
    /// When it was made.
    pub time: Stamp,
}

/// A screen of a document: the point at its top left, and the zoom. In a
/// paginated document the point is in the space of a page, so it survives
/// any change in how the pages are laid out; an EPUB's pages are not of the
/// document, so there it names the character the person was at instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Last {
    /// The point at the screen's top left pixel: in the document, or in
    /// page `page`.
    pub origin: Point,
    /// The page whose space `origin` is in, from 0; in an EPUB, the first
    /// character on that page.
    pub page: Option<u32>,
    /// The zoom, in percent.
    pub zoom: u32,
}

/// What of a document's entry the device and the server share: what each
/// version of the entry holds. Of two changed apart, each keeps what it
/// changed (`entry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// The screen it was last left at.
    pub last: Option<Last>,
    /// The way to the space it is to be in where it is new, if whoever filed
    /// it said: names with "/" between them. It is no field, and what a device
    /// changes leaves it out: where a document is, each device says itself.
    pub place: String,
    /// Its title.
    pub title: String,
    /// When it was created.
    pub created: Stamp,
    /// Kept out of the library.
    pub hidden: bool,
    /// Its content cannot change.
    pub locked: bool,
    /// What is known of the work it holds.
    pub work: Work,
}

/* IMPLEMENTATIONS */

impl Work {
    /// Whether nothing is known.
    pub fn is_empty(&self) -> bool {
        *self == Work::default()
    }
}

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
    /// The work it holds.
    pub const WORK: u16 = 32;
    /// Every field.
    pub const ALL: u16 = 63;
    /// The tag of its extension that holds the work.
    const KNOWN: u16 = 2;
    /// The tag of its extension that holds the way to its space.
    const PLACE: u16 = 4;

    /// The fields in which it and `other` differ.
    pub fn differs(&self, other: &Card) -> u16 {
        [
            (Card::CREATED, self.created != other.created),
            (Card::HIDDEN, self.hidden != other.hidden),
            (Card::LOCKED, self.locked != other.locked),
            (Card::TITLE, self.title != other.title),
            (Card::LAST, self.last != other.last),
            (Card::WORK, self.work != other.work),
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
            work: pick(take(Card::WORK), self.work, other.work.clone()),
            last: pick(take(Card::LAST), self.last, other.last),
            place: self.place,
        }
    }
}

impl Sent {
    /// The version, as `device` made it to follow `parent`, and the card it
    /// names, both sealed.
    pub fn objects(
        &self,
        device: DeviceID,
        parent: Option<Hash>,
    ) -> [Vec<u8>; 2] {
        let card = seal(&self.card);
        let head = Head {
            tree: Hash::of(&card),
            time: self.time,
            next: 0,
            parent,
            device,
        };
        [card, seal(&head)]
    }
}

/// Whether nobody gave a document its `title`: it is blank, or only says what
/// the document is and the day it was made.
pub fn unnamed(title: &str) -> bool {
    let made = |name: &&str| {
        let day = title
            .strip_prefix(name)?
            .strip_prefix(", ")?;
        let mut parts = day.split(' ');
        let (day, month) = (parts.next()?, parts.next()?);
        let year = parts.next()?;
        let day = day.parse::<u8>().is_ok()
            && month
                .chars()
                .all(char::is_alphabetic)
            && year.parse::<u16>().is_ok();
        (day && parts.next().is_none()).then_some(())
    };
    title.is_empty()
        || [Root::Session.name(), Root::Canvas.name(), SESSION]
            .iter()
            .any(|name| made(name).is_some())
}

impl Root {
    /// The kind of document whose root is `body`, if it can be a root.
    pub fn of(body: &Body) -> Option<Root> {
        match body {
            Body::Session(_) => Some(Root::Session),
            Body::Canvas => Some(Root::Canvas),
            Body::Epub(_) => Some(Root::Epub),
            Body::Pdf(_) => Some(Root::Pdf),
            _ => None,
        }
    }

    /// What the library calls it.
    pub fn name(self) -> &'static str {
        match self {
            Root::Session => "AIS",
            Root::Canvas => "Note",
            Root::Epub => "EPUB",
            Root::Pdf => "PDF",
        }
    }

    /// The title of one made on `day`, as "20 Dec 2026", until it is given
    /// another: see [`unnamed`].
    pub fn dated(self, day: &str) -> String {
        format!("{}, {day}", self.name())
    }

    /// What an entry without its tag is: a PDF if it has a count, or else a
    /// note.
    fn inferred(count: Option<u32>) -> Root {
        match count {
            Some(_) => Root::Pdf,
            None => Root::Canvas,
        }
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
            work: Work::default(),
            home: Home::Device,
            root: Root::Canvas,
            synced: None,
            created: now,
            opened: now,
            author: None,
            hidden: false,
            locked: false,
            news: false,
            count: None,
            last: None,
            sent: None,
            title,
        }
    }

    /// What of it the device and the server share.
    pub fn card(&self) -> Card {
        Card {
            title: self.title.clone(),
            work: self.work.clone(),
            created: self.created,
            place: String::new(),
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
            work: card.work,
            ..self
        }
    }

    /// Who wrote it: as is known of the work, or else as its file says.
    pub fn by(&self) -> Vec<&str> {
        match self.work.authors.is_empty() {
            false => self
                .work
                .authors
                .iter()
                .map(String::as_str)
                .collect(),
            true => self
                .author
                .as_deref()
                .into_iter()
                .collect(),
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
            Change::Author(author) => self.author = author.clone(),
            Change::Opened(opened) => self.opened = *opened,
            Change::Count(count) => self.count = *count,
            Change::News(news) => self.news = *news,
            Change::Fact(fact) => {
                let mut card = self.card();
                card.put(fact.clone());
                *self = self.clone().carded(card);
            },
        }
    }

    /// The entry of a copy of this document titled `title`, made at
    /// `now`: it keeps what the document is (its kind, its count and the
    /// work it holds), and nothing of its history or flags.
    pub fn copy(&self, title: String, now: Stamp) -> Meta {
        Meta {
            author: self.author.clone(),
            work: self.work.clone(),
            count: self.count,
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
        let root = self.root != Root::inferred(self.count);
        let ext = self
            .ext
            .clone()
            .some(HIDDEN, self.hidden.then_some(&()))
            .some(LOCKED, self.locked.then_some(&()))
            .some(NEWS, self.news.then_some(&()))
            .some(ROOT, root.then_some(&self.root))
            .some(AUTHOR, self.author.as_ref())
            .some(SYNCED, self.synced.as_ref())
            .some(COUNT, self.count.as_ref())
            .some(LAST, self.last.as_ref())
            .some(SENT, self.sent.as_ref())
            .own(MINTS, &self.mints)
            .own(LINKS, &self.links)
            .own(HOME, &self.home)
            .own(WORK, &self.work);
        w.put(&ext);
    }
}

impl Decode for Meta {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let (title, created, opened) = (r.get()?, r.get()?, r.get()?);
        let mut ext: Ext = r.get()?;
        let count = ext.take(COUNT);
        let root = ext.start(ROOT);
        Ok(Meta {
            root: root.unwrap_or(Root::inferred(count)),
            hidden: ext.flag(HIDDEN),
            locked: ext.flag(LOCKED),
            news: ext.flag(NEWS),
            author: ext.take(AUTHOR),
            synced: ext.start(SYNCED),
            last: ext.start(LAST),
            sent: ext.start(SENT),
            mints: ext.pull(MINTS),
            links: ext.pull(LINKS),
            home: ext.start(HOME).unwrap_or_default(),
            work: ext.start(WORK).unwrap_or_default(),
            created,
            opened,
            count,
            title,
            ext,
        })
    }
}

tagged!(Root { 0 => Canvas, 2 => Pdf, 8 => Session, 12 => Epub });

tagged!(Home { 0 => Device, 1 => Wanted, 2 => Server });

record!(Sent { card, time });

impl Encode for Synced {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.card);
        w.put(&self.mints);
        if let Some(head) = &self.head {
            w.hash(head);
        }
    }
}

impl Decode for Synced {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let card = r.get()?;
        let mints = r.get()?;
        let head = match r.done() {
            false => Some(r.hash()?),
            true => None,
        };
        Ok(Synced { mints, card, head })
    }
}

impl Encode for Last {
    fn encode(&self, w: &mut Writer) {
        let page = self
            .page
            .map_or(0, |n| u64::from(n) + 1);
        w.put(&self.origin);
        w.put(&self.zoom);
        w.put(&page);
    }
}

impl Decode for Last {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let origin = r.get()?;
        let zoom = r.get()?;
        let page = match r.uint()? {
            0 => None,
            n => Some(u32::try_from(n - 1).map_err(|_| Error::Range)?),
        };
        Ok(Last { origin, page, zoom })
    }
}

record!(Work {
    authors, date, publisher, edition, language, id, source, about, tags
} ext);

impl Object for Card {
    const KIND: Kind = Kind::Card;
    const SCHEMA: u8 = 1;
}

impl Encode for Card {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.title);
        w.put(&self.created);
        w.put(&self.hidden);
        w.put(&self.locked);
        w.put(&self.last);
        let ext = Ext::default()
            .own(Card::KNOWN, &self.work)
            .own(Card::PLACE, &self.place);
        w.put(&ext);
    }
}

impl Decode for Card {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let (title, created) = (r.get()?, r.get()?);
        let (hidden, locked) = (r.get()?, r.get()?);
        let last = r.get()?;
        let mut ext: Ext = r.get()?;
        Ok(Card {
            work: ext
                .start(Card::KNOWN)
                .unwrap_or_default(),
            place: ext
                .start(Card::PLACE)
                .unwrap_or_default(),
            created,
            hidden,
            locked,
            title,
            last,
        })
    }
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

    use crate::codec::bytes;
    use crate::codec::open;
    use crate::codec::seal;
    use crate::codec::whole;

    #[test]
    fn a_card_says_where_a_new_document_goes_until_a_device_changes_it() {
        let meta = Meta::new("Ours".into(), Stamp(1));
        let card = Card {
            place: "Math/algebra".into(),
            ..meta.card()
        };
        let read: Card = open(&seal(&card)).unwrap();
        assert_eq!(read, card);
        assert_eq!(card.differs(&meta.card()), 0, "no field");
        assert_eq!(
            meta.card()
                .with(&card, Card::ALL)
                .place,
            ""
        );
        assert_eq!(meta.carded(card).card().place, "");
    }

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
    fn what_is_known_of_a_work_is_shared_and_goes_before_what_its_file_says() {
        let meta = Meta {
            author: Some("nietzsche_f".into()),
            ..Meta::new("The Antichrist".into(), Stamp(1))
        };
        assert_eq!(meta.by(), ["nietzsche_f"]);
        let mut found = meta.card();
        found.work.authors = vec!["Friedrich Nietzsche".into()];
        found.work.date = "1895".into();
        assert_eq!(meta.card().differs(&found), Card::WORK);
        let known = meta.clone().carded(found.clone());
        assert_eq!(known.by(), ["Friedrich Nietzsche"]);
        assert_eq!(
            known
                .copy("Again".into(), Stamp(2))
                .work,
            found.work
        );
        assert_eq!(open::<Meta>(&seal(&known)), Ok(known));
        let before = {
            let mut w = Writer::new();
            w.str("The Antichrist");
            w.put(&Stamp(1));
            w.put(&false);
            w.put(&false);
            w.put(&None::<Last>);
            w.ext();
            w.finish()
        };
        assert_eq!(
            whole::<Card>(&before),
            Ok(meta.card()),
            "as it was"
        );
        assert_eq!(bytes(&meta.card()), before);
    }

    #[test]
    fn a_change_touches_its_own_field_and_nothing_else() {
        let before = Meta::new("Note".into(), Stamp(1));
        let mut meta = before.clone();
        meta.apply(&Change::Fact(Fact::Hidden(true)));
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
    fn versions_this_build_cannot_read_survive_a_rewrite() {
        [vec![0], vec![1, 9], vec![2]]
            .into_iter()
            .for_each(|value| {
                let ext = Ext::default().with(MINTS, value);
                let meta = Meta {
                    ext: ext.clone(),
                    ..Meta::new("Kept".into(), Stamp(1))
                };
                let again = open::<Meta>(&seal(&meta)).unwrap();
                assert_eq!(again.ext, ext);
                assert_eq!(seal(&again), seal(&meta));
            });
    }

    #[test]
    fn a_tag_unread_counts_as_absent_and_unknown_tags_are_kept() {
        let ext = Ext::default()
            .with(COUNT, vec![0xff])
            .with(10, vec![1, 2]);
        let mut w = Writer::new();
        w.uint(Kind::Meta as u64);
        w.uint(1);
        w.str("Measure");
        w.put(&Stamp(1));
        w.put(&Stamp(2));
        w.put(&ext.with(HIDDEN, vec![7]));
        let meta = open::<Meta>(&w.finish()).unwrap();
        assert_eq!((meta.count, meta.hidden), (None, true));
        assert_eq!(meta.ext.get(10), Some(&[1, 2][..]));
        let again = open::<Meta>(&seal(&meta)).unwrap();
        assert_eq!(again.ext.get(10), Some(&[1, 2][..]));
    }

    #[test]
    fn a_title_that_only_says_the_day_is_none() {
        let blank =
            [Root::Session, Root::Canvas].map(|root| root.dated("3 Dec 2026"));
        assert!(
            blank
                .iter()
                .all(|title| unnamed(title))
        );
        assert!(unnamed("") && Fact::Title("AIS, 23 Dec 2026".into()).blank());
        assert!(
            unnamed("AI session, 21 Dec 2026"),
            "of an earlier build"
        );
        let named = [
            "Rivers, 23 Dec 2026",
            "AIS, 23 Dec 2026 on rivers",
            "Note, 3 rivers",
            "Note, of 23 rivers",
            "Notes",
            "AIS",
        ];
        assert!(
            !named
                .iter()
                .any(|title| unnamed(title))
        );
    }
}
