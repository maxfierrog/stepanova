//! # Shelves Module
//!
//! How the person divided the library: into pages, which can have a name, and
//! each of these into
//! a section, or two parts beside or above each other, each divided again
//! or not. A page may be divided one way with the screen upright and
//! another with it sideways. A section shows the documents of a kind, or
//! those with a tag, or the spaces, or all of these, in an order, as
//! thumbnails or as rows. A part
//! is called by its spot: 1 for the whole, and for the parts of spot n, 2n
//! and 2n + 1.

use std::collections::HashSet;

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::codec::record;
use crate::codec::tagged;
use crate::meta::Root;
use crate::meta::Work;

/* CONSTANTS */

/// A whole page's spot.
pub const WHOLE: u32 = 1;
/// The least and the most of a split its first part may take, of 1,000.
pub const SHARES: (u16, u16) = (100, 900);
/// The most pages the library may have, for the indicator to show them all.
pub const PAGES: usize = 9;
/// How many letters the name of a page has at most, for it to go where the
/// pages are listed.
pub const NAME: usize = 24;
/// How wide and how tall the screen is while it is upright, in pixels.
pub const SCREEN: (i32, i32) = (1620, 2160);
/// The least a section may measure across and down once divided.
pub const LEAST: (i32, i32) = (700, 730);
/// How thick a separator is.
pub const THICK: i32 = 2;
/// How deep a spot may be: past what any screen has room for.
const DEPTH: u32 = 8;
/// The tag before the name of a page that has one, among those of the ways it
/// can be divided.
const NAMED: u64 = 3;

/* ENUMERATIONS */

/// The ways the person divided a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Division {
    /// Upright only: sideways, it follows that.
    Upright(Shelves),
    /// Sideways only: upright, it follows that.
    Sideways(Shelves),
    /// Upright, and sideways.
    Each(Shelves, Shelves),
}

/// A page of the library, or a part of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shelves {
    /// Undivided.
    Section(Section),
    /// Divided in two.
    Split(Box<Split>),
}

/// Which documents and spaces a section shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Filter {
    /// Those with a tag, whatever its capitals.
    Tag(String),
    /// Those of one kind.
    Kind(Root),
    /// Those hidden, which no other shows.
    Hidden,
    /// The spaces, and no document.
    Spaces,
    /// All that are not hidden, and the spaces.
    #[default]
    All,
}

/// What a section's documents are ordered by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Order {
    /// The last opened first.
    #[default]
    Opened,
    /// The last created first.
    Created,
    /// By title, whatever its case.
    Title,
}

/* API STRUCTURES */

/// A page of the library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// How it is divided.
    pub division: Division,
    /// What the person called it, blank if nothing.
    pub name: String,
}

/// A section of the library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// Which documents it shows.
    pub filter: Filter,
    /// Its title.
    pub title: String,
    /// What its documents are ordered by.
    pub order: Order,
    /// Whether they show as rows, rather than as thumbnails.
    pub rows: bool,
}

/// A part of the library divided in two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
    /// Its first part: the left, or the upper.
    pub first: Shelves,
    /// Its second part.
    pub second: Shelves,
    /// Whether the second is below the first, rather than beside it.
    pub below: bool,
    /// How much of it the first part takes, of 1,000.
    pub share: u16,
}

/* IMPLEMENTATIONS */

impl Filter {
    /// Whether a section of it shows a document of kind `root`, `hidden` or
    /// not, of which the library says `work`.
    pub fn shows(&self, root: Root, hidden: bool, work: &Work) -> bool {
        match self {
            Filter::Tag(tag) => !hidden && work.tagged(tag).is_some(),
            Filter::Kind(kind) => !hidden && *kind == root,
            Filter::All => !hidden,
            Filter::Hidden => hidden,
            Filter::Spaces => false,
        }
    }

    /// Whether a section of it shows spaces.
    pub fn houses(&self) -> bool {
        matches!(self, Filter::Spaces | Filter::All)
    }

    /// What a section of it is titled until it is given another title.
    pub fn title(&self) -> &str {
        match self {
            Filter::Kind(Root::Session) => "AIS",
            Filter::Kind(Root::Canvas) => "Notes",
            Filter::Kind(Root::Epub) => "EPUBs",
            Filter::Kind(Root::Pdf) => "PDFs",
            Filter::All => "All documents",
            Filter::Spaces => "Spaces",
            Filter::Hidden => "Hidden",
            Filter::Tag(tag) => tag,
        }
    }
}

impl Default for Section {
    fn default() -> Self {
        Self {
            title: Filter::All.title().to_owned(),
            filter: Filter::All,
            order: Order::Opened,
            rows: false,
        }
    }
}

impl Default for Division {
    fn default() -> Self {
        Self::Upright(Shelves::default())
    }
}

impl From<Division> for Page {
    fn from(division: Division) -> Self {
        Self {
            name: String::new(),
            division,
        }
    }
}

impl Default for Shelves {
    fn default() -> Self {
        Self::Section(Section::default())
    }
}

impl Page {
    /// One without a name, divided as `shelves` with the screen upright.
    pub fn upright(shelves: Shelves) -> Self {
        Division::Upright(shelves).into()
    }

    /// The page called `name`, without what is blank around that, or nothing.
    pub fn called(self, name: &str) -> Self {
        Self {
            name: name
                .trim()
                .chars()
                .take(NAME)
                .collect(),
            ..self
        }
    }

    /// What it is called as page `number`.
    pub fn title(&self, number: usize) -> String {
        match self.name.as_str() {
            "" => format!("Page {number}"),
            name => name.to_owned(),
        }
    }

    /// How the person divided it with the screen `sideways`, or upright;
    /// none if it follows the other there.
    pub fn own(&self, sideways: bool) -> Option<&Shelves> {
        match (&self.division, sideways) {
            (
                Division::Upright(shelves) | Division::Each(shelves, _),
                false,
            ) => Some(shelves),
            (
                Division::Sideways(shelves) | Division::Each(_, shelves),
                true,
            ) => Some(shelves),
            _ => None,
        }
    }

    /// How it is divided with the screen `sideways`, or upright, or else
    /// what it follows there.
    pub fn base(&self, sideways: bool) -> &Shelves {
        match (&self.division, sideways) {
            (Division::Each(_, shelves), true) => shelves,
            (
                Division::Sideways(shelves)
                | Division::Upright(shelves)
                | Division::Each(shelves, _),
                _,
            ) => shelves,
        }
    }

    /// Whether `other` is this page, arranged otherwise: its sections show
    /// the same documents, however large and in whatever order they are.
    pub fn kin(&self, other: &Page) -> bool {
        let shown = |page: &Page| -> HashSet<Filter> {
            [false, true]
                .into_iter()
                .filter_map(|sideways| page.own(sideways))
                .flat_map(Shelves::filters)
                .cloned()
                .collect()
        };
        shown(self) == shown(other)
    }

    /// Whether it has a name, or a section of spaces alone: what no build
    /// before revision 33 can read.
    pub fn late(&self) -> bool {
        let mut own = [false, true]
            .into_iter()
            .filter_map(|sideways| self.own(sideways))
            .flat_map(Shelves::filters);
        !self.name.is_empty() || own.any(|filter| *filter == Filter::Spaces)
    }

    /// The page divided as `shelves` with the screen `sideways`, or
    /// upright, and the other way as it was.
    pub fn with(self, sideways: bool, shelves: Shelves) -> Self {
        let division = match (self.division, sideways) {
            (Division::Sideways(other) | Division::Each(_, other), false) => {
                Division::Each(shelves, other)
            },
            (Division::Upright(other) | Division::Each(other, _), true) => {
                Division::Each(other, shelves)
            },
            (Division::Upright(_), false) => Division::Upright(shelves),
            (Division::Sideways(_), true) => Division::Sideways(shelves),
        };
        Self { division, ..self }
    }

    /// The page following with the screen `sideways`, or upright, how it
    /// is divided the other way, if it is.
    pub fn follow(self, sideways: bool) -> Self {
        let division = match (self.division, sideways) {
            (Division::Each(_, other), false) => Division::Sideways(other),
            (Division::Each(other, _), true) => Division::Upright(other),
            (division, _) => division,
        };
        Self { division, ..self }
    }
}

impl Shelves {
    /// The part at `spot`, if there is one.
    pub fn at(&mut self, spot: u32) -> Option<&mut Shelves> {
        let depth = spot.checked_ilog2()?;
        (0..depth)
            .rev()
            .try_fold(self, |part, bit| match part {
                Shelves::Section(_) => None,
                Shelves::Split(split) => Some(match spot >> bit & 1 {
                    0 => &mut split.first,
                    _ => &mut split.second,
                }),
            })
    }

    /// Which documents its sections show, in order.
    fn filters(&self) -> Vec<&Filter> {
        match self {
            Shelves::Section(section) => vec![&section.filter],
            Shelves::Split(split) => {
                [split.first.filters(), split.second.filters()].concat()
            },
        }
    }

    /// The titles of its sections, in order.
    pub fn titles(&self) -> Vec<&str> {
        match self {
            Shelves::Section(section) => vec![&section.title],
            Shelves::Split(split) => {
                [split.first.titles(), split.second.titles()].concat()
            },
        }
    }

    /// The section at `spot`, if there is one.
    pub fn section(&mut self, spot: u32) -> Option<&mut Section> {
        match self.at(spot)? {
            Shelves::Section(section) => Some(section),
            Shelves::Split(_) => None,
        }
    }

    /// Divides the section at `spot`: it is the first half, and another,
    /// `below` it or beside it, showing all, the second. Returns whether
    /// it was.
    pub fn divide(&mut self, spot: u32, below: bool) -> bool {
        let deep = spot
            .checked_ilog2()
            .is_none_or(|depth| depth >= DEPTH);
        let Some(section) = self
            .section(spot)
            .filter(|_| !deep)
        else {
            return false;
        };
        let split = Split {
            first: Shelves::Section(section.clone()),
            second: Shelves::default(),
            share: 500,
            below,
        };
        if let Some(part) = self.at(spot) {
            *part = Shelves::Split(Box::new(split));
        }
        true
    }

    /// Removes the section at `spot`: what it was divided from takes its
    /// room. Returns whether it was, as the last one is not.
    pub fn remove(&mut self, spot: u32) -> bool {
        let Some(Shelves::Split(split)) = self.at(spot / 2) else {
            return false;
        };
        let left = match spot % 2 {
            0 => split.second.clone(),
            _ => split.first.clone(),
        };
        if let Some(part) = self.at(spot / 2) {
            *part = left;
        }
        true
    }

    /// Gives the first part of the split at `spot` `share` of it, of
    /// 1,000, within [`SHARES`]. Returns whether that changed.
    pub fn share(&mut self, spot: u32, share: u16) -> bool {
        let Some(Shelves::Split(split)) = self.at(spot) else {
            return false;
        };
        let before = split.share;
        split.share = share.clamp(SHARES.0, SHARES.1);
        split.share != before
    }

    /// Moves its separators that leave a section less than [`LEAST`] on a
    /// `size` screen, as little as gives all of them that, or, if there is
    /// not so much, a like part of it. Returns whether there was.
    pub fn fit(&mut self, size: (i32, i32)) -> bool {
        let least = self.least();
        self.settle(size);
        least.0 <= size.0 && least.1 <= size.1
    }

    /// As [`Shelves::fit`], with `room` for it.
    fn settle(&mut self, room: (i32, i32)) {
        let Shelves::Split(split) = self else {
            return;
        };
        let (a, b) = split.leasts();
        let whole = split.along(room);
        let share = match a + b <= whole {
            true => i32::from(split.share)
                .min((whole - b) * 1000 / whole.max(1))
                .max((a * 1000 + whole - 1) / whole.max(1)),
            false => a * 1000 / (a + b),
        };
        let share = u16::try_from(share).unwrap_or(500);
        split.share = share.clamp(SHARES.0, SHARES.1);
        let first = split.part(whole);
        let second = whole - first - THICK;
        let (one, two) = match split.below {
            false => ((first, room.1), (second, room.1)),
            true => ((room.0, first), (room.0, second)),
        };
        split.first.settle(one);
        split.second.settle(two);
    }

    /// The least it may measure for each of its sections to measure what it
    /// may.
    fn least(&self) -> (i32, i32) {
        let Shelves::Split(split) = self else {
            return LEAST;
        };
        let (first, second) = (split.first.least(), split.second.least());
        match split.below {
            false => (first.0 + second.0, first.1.max(second.1)),
            true => (first.0.max(second.0), first.1 + second.1),
        }
    }

    /// Puts the second part of the split at `spot` below the first, if it
    /// is beside it, or beside, if it is below.
    pub fn flip(&mut self, spot: u32) {
        if let Some(Shelves::Split(split)) = self.at(spot) {
            split.below = !split.below;
        }
    }

    /// Reads a part at `depth`.
    fn read(r: &mut Reader<'_>, depth: u32) -> Result<Self> {
        if depth > DEPTH {
            return Err(Error::Range);
        }
        if !r.bool()? {
            return Ok(Self::Section(r.get()?));
        }
        let below = r.bool()?;
        let share = u16::try_from(r.uint()?).map_err(|_| Error::Range)?;
        Ok(Self::Split(Box::new(Split {
            first: Self::read(r, depth + 1)?,
            second: Self::read(r, depth + 1)?,
            share: share.clamp(SHARES.0, SHARES.1),
            below,
        })))
    }
}

impl Split {
    /// The least each of its parts may measure, the way it is divided.
    pub fn leasts(&self) -> (i32, i32) {
        let (first, second) = (self.first.least(), self.second.least());
        match self.below {
            false => (first.0, second.0),
            true => (first.1, second.1),
        }
    }

    /// How much of `whole`, the way it is divided, its first part takes: the
    /// separator is after it.
    pub fn part(&self, whole: i32) -> i32 {
        whole * i32::from(self.share) / 1000 - THICK / 2
    }

    /// How much of `room` there is to divide, the way it is divided.
    fn along(&self, room: (i32, i32)) -> i32 {
        match self.below {
            false => room.0,
            true => room.1,
        }
    }
}

impl Encode for Shelves {
    fn encode(&self, w: &mut Writer) {
        match self {
            Shelves::Section(section) => {
                w.bool(false);
                w.put(section);
            },
            Shelves::Split(split) => {
                w.bool(true);
                w.bool(split.below);
                w.uint(u64::from(split.share));
                w.put(&split.first);
                w.put(&split.second);
            },
        }
    }
}

impl Decode for Shelves {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Self::read(r, 0)
    }
}

impl Encode for Page {
    fn encode(&self, w: &mut Writer) {
        if !self.name.is_empty() {
            w.uint(NAMED);
            w.put(&self.name);
        }
        w.put(&self.division);
    }
}

impl Decode for Page {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let mut ahead = r.clone();
        let mut name = String::new();
        if ahead.uint()? == NAMED {
            name = ahead.get()?;
            *r = ahead;
            if name.is_empty() {
                return Err(Error::Range);
            }
        }
        let division = r.get()?;
        Ok(Self { division, name })
    }
}

tagged!(Division {
    0 => Upright(shelves),
    1 => Sideways(shelves),
    2 => Each(upright, sideways),
});

record!(Section {
    title,
    filter,
    order,
    rows
});

tagged!(Filter {
    0 => All,
    1 => Kind(kind),
    2 => Hidden,
    3 => Tag(tag),
    4 => Spaces,
});

tagged!(Order { 0 => Opened, 1 => Created, 2 => Title });

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::bytes;
    use crate::codec::whole;

    fn named(title: &str) -> Shelves {
        Shelves::Section(Section {
            title: title.into(),
            ..Section::default()
        })
    }

    #[test]
    fn a_page_follows_itself_until_divided_the_other_way_too() {
        let [one, two, three] = ["One", "Two", "Three"].map(named);
        let page = Page::upright(one.clone());
        assert_eq!(
            (page.own(false), page.own(true)),
            (Some(&one), None)
        );
        assert_eq!(page.base(true), &one, "sideways follows upright");
        let page = page.with(false, two.clone());
        assert_eq!(page, Page::upright(two.clone()));
        let page = page.with(true, three.clone());
        assert_eq!(page.own(false), Some(&two), "upright stays");
        assert_eq!(page.base(true), &three);
        let turned = page.clone().follow(false);
        assert_eq!(turned, Division::Sideways(three.clone()).into());
        assert_eq!(
            turned.base(false),
            &three,
            "upright follows sideways"
        );
        assert_eq!(
            turned.clone().follow(true),
            turned,
            "it has no other"
        );
        assert_eq!(
            turned.with(false, one.clone()),
            Division::Each(one, three).into()
        );
        assert_eq!(page.follow(true), Page::upright(two));
    }

    #[test]
    fn a_page_keeps_its_name_however_it_is_divided() {
        let plain = Page::upright(named("One"));
        let page = plain.clone().called("  To read ");
        assert_eq!(
            (&*page.name, &*page.title(2)),
            ("To read", "To read")
        );
        assert_eq!(plain.title(2), "Page 2");
        assert!(page.late() && !plain.late() && page.kin(&plain));
        let both = page
            .clone()
            .with(true, named("Two"));
        assert_eq!(both.name, "To read");
        assert_eq!(both.clone().follow(true), page);
        assert_eq!(
            page.clone().called(" "),
            plain,
            "it has none again"
        );
        [&plain, &page, &both]
            .into_iter()
            .for_each(|page| {
                assert_eq!(whole::<Page>(&bytes(page)).as_ref(), Ok(page));
            });
        assert_eq!(
            bytes(&plain),
            bytes(&plain.division),
            "without one it is as it was before there were any"
        );
        let blank = [&[3, 0][..], &bytes(&plain)].concat();
        assert_eq!(whole::<Page>(&blank), Err(Error::Range));
    }

    #[test]
    fn a_library_is_divided_and_put_together_again() {
        let mut shelves = named("One");
        assert!(!shelves.remove(WHOLE), "the last stays");
        assert!(shelves.divide(WHOLE, false));
        assert!(
            !shelves.divide(WHOLE, false),
            "a split is no section"
        );
        shelves.section(3).unwrap().title = "Two".into();
        assert!(shelves.divide(3, true));
        shelves.section(7).unwrap().title = "Three".into();
        assert_eq!(shelves.section(6).unwrap().title, "Two");
        assert!(shelves.section(4).is_none(), "nothing there");
        assert!(shelves.share(3, 700) && !shelves.share(3, 700));
        assert!(shelves.share(3, 5));
        let Some(Shelves::Split(split)) = shelves.at(3) else {
            panic!("a split");
        };
        assert_eq!(split.share, SHARES.0);
        let mut w = Writer::new();
        w.put(&shelves);
        let bytes = w.finish();
        let read = Reader::new(&bytes).get::<Shelves>();
        assert_eq!(read.unwrap(), shelves);
        assert!(shelves.remove(6));
        assert_eq!(shelves.section(3).unwrap().title, "Three");
        assert!(shelves.remove(3));
        assert_eq!(shelves, named("One"));
    }

    #[test]
    fn a_section_shows_what_is_tagged_so_and_nothing_hidden() {
        let work = Work {
            tags: vec!["Machine Learning".into()],
            ..Work::default()
        };
        let shows =
            |filter: Filter, hidden| filter.shows(Root::Pdf, hidden, &work);
        let tag = |tag: &str| Filter::Tag(tag.into());
        assert!(shows(tag("machine learning"), false));
        assert!(!shows(tag("machine learning"), true));
        assert!(!shows(tag("Machine"), false), "the whole tag");
        assert!(shows(Filter::Kind(Root::Pdf), false));
        assert!(!shows(Filter::Kind(Root::Epub), false));
        assert!(shows(Filter::Hidden, true) && !shows(Filter::All, true));
        assert!(!shows(Filter::Spaces, false), "no document");
        assert_eq!(tag("Rivers").title(), "Rivers");
    }

    #[test]
    fn sections_are_given_the_room_they_need_if_there_is_so_much() {
        let mut shelves = Shelves::default();
        shelves.divide(WHOLE, false);
        shelves.share(WHOLE, 200);
        assert!(shelves.fit(SCREEN));
        let Shelves::Split(split) = &shelves else {
            panic!("a split");
        };
        assert!(split.part(SCREEN.0) >= LEAST.0 - THICK);
        let once = shelves.clone();
        assert!(shelves.fit(SCREEN));
        assert_eq!(shelves, once, "it fits already");
        shelves.divide(3, false);
        assert!(!shelves.fit(SCREEN), "three do not fit upright");
        assert!(
            shelves.fit((SCREEN.1, SCREEN.0)),
            "but do sideways"
        );
    }

    #[test]
    fn a_library_divided_past_all_room_is_refused() {
        let mut shelves = Shelves::default();
        let deepest = (0..20)
            .map(|depth| 1u32 << depth)
            .take_while(|spot| shelves.divide(*spot, true))
            .count();
        assert_eq!(deepest, DEPTH as usize);
        let deep = [1u8, 1, 100, 1].repeat(20);
        let read = Reader::new(&deep).get::<Shelves>();
        assert_eq!(read, Err(Error::Range), "read no deeper either");
    }
}
