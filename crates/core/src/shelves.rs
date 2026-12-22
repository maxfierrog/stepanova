//! # Shelves Module
//!
//! How the person divided the library: a section, or two parts beside or
//! above each other, each divided again or not. A section shows the
//! documents of a kind, or all, in an order, as thumbnails or as rows. A
//! part is called by its spot: 1 for the whole, and for the parts of spot
//! n, 2n and 2n + 1.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::meta::Root;

/* CONSTANTS */

/// The whole library's spot.
pub const WHOLE: u32 = 1;
/// The least and the most of a split its first part may take, of 1,000.
pub const SHARES: (u16, u16) = (100, 900);
/// How deep a spot may be: past what any screen has room for.
const DEPTH: u32 = 8;

/* ENUMERATIONS */

/// The library, or a part of it.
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

impl Default for Shelves {
    fn default() -> Self {
        Self::Section(Section::default())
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

impl Encode for Section {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.title);
        match self.filter {
            Filter::Kind(kind) => {
                w.uint(1);
                w.uint(kind.tag());
            },
            Filter::Hidden => w.uint(2),
            Filter::All => w.uint(0),
        }
        w.uint(match self.order {
            Order::Created => 1,
            Order::Opened => 0,
            Order::Title => 2,
        });
        w.bool(self.rows);
    }
}

impl Decode for Section {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            title: r.str()?,
            filter: match r.uint()? {
                0 => Filter::All,
                1 => Filter::Kind(Root::read(r)?),
                2 => Filter::Hidden,
                _ => return Err(Error::Range),
            },
            order: match r.uint()? {
                0 => Order::Opened,
                1 => Order::Created,
                2 => Order::Title,
                _ => return Err(Error::Range),
            },
            rows: r.bool()?,
        })
    }
}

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
