//! # Shelves Module
//!
//! How the person divided the library: into pages, and each of these into
//! a section, or two parts beside or above each other, each divided again
//! or not. A page may be divided one way with the screen upright and
//! another with it sideways. A section shows the documents of a kind, or
//! all, in an order, as thumbnails or as rows. A part is called by its
//! spot: 1 for the whole, and for the parts of spot n, 2n and 2n + 1.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::codec::record;
use crate::codec::tagged;
use crate::meta::Root;

/* CONSTANTS */

/// A whole page's spot.
pub const WHOLE: u32 = 1;
/// The least and the most of a split its first part may take, of 1,000.
pub const SHARES: (u16, u16) = (100, 900);
/// How deep a spot may be: past what any screen has room for.
const DEPTH: u32 = 8;

/* ENUMERATIONS */

/// A page of the library, by the ways the person divided it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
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

/// Which documents a section shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Filter {
    /// Those of one kind.
    Kind(Root),
    /// Those hidden, which no other shows.
    Hidden,
    /// All that are not hidden.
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

impl Default for Section {
    fn default() -> Self {
        Self {
            title: "All documents".to_owned(),
            filter: Filter::All,
            order: Order::Opened,
            rows: false,
        }
    }
}

impl Default for Page {
    fn default() -> Self {
        Self::Upright(Shelves::default())
    }
}

impl Default for Shelves {
    fn default() -> Self {
        Self::Section(Section::default())
    }
}

impl Page {
    /// How the person divided it with the screen `sideways`, or upright;
    /// none if it follows the other there.
    pub fn own(&self, sideways: bool) -> Option<&Shelves> {
        match (self, sideways) {
            (Page::Upright(shelves) | Page::Each(shelves, _), false) => {
                Some(shelves)
            },
            (Page::Sideways(shelves) | Page::Each(_, shelves), true) => {
                Some(shelves)
            },
            _ => None,
        }
    }

    /// How it is divided with the screen `sideways`, or upright, or else
    /// what it follows there.
    pub fn base(&self, sideways: bool) -> &Shelves {
        match (self, sideways) {
            (Page::Each(_, shelves), true) => shelves,
            (
                Page::Sideways(shelves)
                | Page::Upright(shelves)
                | Page::Each(shelves, _),
                _,
            ) => shelves,
        }
    }

    /// The page divided as `shelves` with the screen `sideways`, or
    /// upright, and the other way as it was.
    pub fn with(self, sideways: bool, shelves: Shelves) -> Self {
        match (self, sideways) {
            (Page::Sideways(other) | Page::Each(_, other), false) => {
                Page::Each(shelves, other)
            },
            (Page::Upright(other) | Page::Each(other, _), true) => {
                Page::Each(other, shelves)
            },
            (Page::Upright(_), false) => Page::Upright(shelves),
            (Page::Sideways(_), true) => Page::Sideways(shelves),
        }
    }

    /// The page following with the screen `sideways`, or upright, how it
    /// is divided the other way, if it is.
    pub fn follow(self, sideways: bool) -> Self {
        match (self, sideways) {
            (Page::Each(_, other), false) => Page::Sideways(other),
            (Page::Each(other, _), true) => Page::Upright(other),
            (page, _) => page,
        }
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

tagged!(Page {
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

tagged!(Filter { 0 => All, 1 => Kind(kind), 2 => Hidden });

tagged!(Order { 0 => Opened, 1 => Created, 2 => Title });

#[cfg(test)]
mod test {
    use super::*;

    fn named(title: &str) -> Shelves {
        Shelves::Section(Section {
            title: title.into(),
            ..Section::default()
        })
    }

    #[test]
    fn a_page_follows_itself_until_divided_the_other_way_too() {
        let [one, two, three] = ["One", "Two", "Three"].map(named);
        let page = Page::Upright(one.clone());
        assert_eq!(
            (page.own(false), page.own(true)),
            (Some(&one), None)
        );
        assert_eq!(page.base(true), &one, "sideways follows upright");
        let page = page.with(false, two.clone());
        assert_eq!(page, Page::Upright(two.clone()));
        let page = page.with(true, three.clone());
        assert_eq!(page.own(false), Some(&two), "upright stays");
        assert_eq!(page.base(true), &three);
        let turned = page.clone().follow(false);
        assert_eq!(turned, Page::Sideways(three.clone()));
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
            Page::Each(one, three)
        );
        assert_eq!(page.follow(true), Page::Upright(two));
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
