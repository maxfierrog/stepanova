//! # Text Module
//!
//! A book's text as a reader sets it: every character in one run, numbered
//! from the book's first, and the paragraphs it is in, each saying how it
//! is meant to look. Lengths are in ems of the book's type, or parts of the
//! room lines have, so they hold at any size. The numbers are of the file
//! alone, whatever its type is set in, so what they mark stays marked:
//! [`READER`] changes with whatever would number them otherwise.

use std::ops::Range;

use stepanova_core::path::Heading;

/* CONSTANTS */

/// The version of the rules that number a book's characters.
pub const READER: u32 = 2;

/* ENUMERATIONS */

/// How the lines of a paragraph are aligned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    /// To both sides, but for the last.
    #[default]
    Justify,
    /// In the middle.
    Center,
    /// To the right.
    Right,
    /// To the left.
    Left,
}

/// The letters text is set in, whichever it is written in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Case {
    /// As it is written.
    #[default]
    Written,
    /// In capitals.
    Upper,
    /// In small letters.
    Lower,
}

/// What a paragraph is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// An image, by the name of its file in the book, and what it is said
    /// to show.
    Image(String, String),
    /// Text.
    Text,
    /// A line across, between two parts.
    Rule,
}

/* API STRUCTURES */

/// The text of a book.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    /// Its paragraphs, in reading order.
    pub paras: Vec<Para>,
    /// Its headings, as it lists them, or else as they stand in it.
    pub heads: Vec<Heading>,
    /// Its words that lead elsewhere in it, as they stand in it.
    pub leads: Vec<Lead>,
    /// Every character, a line's end after each paragraph's.
    pub plain: Vec<char>,
}

/// Words that lead elsewhere in the book, as those of a note's mark do.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Lead {
    /// Their characters.
    pub chars: Range<u32>,
    /// The character they lead to.
    pub to: u32,
}

/// A paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct Para {
    /// What hangs to the left of its first line, as an item's number does.
    pub marker: Option<String>,
    /// Its text by how it is set, in order, a run after another.
    pub runs: Vec<Run>,
    /// How far its first line is indented, more than the others.
    pub indent: Length,
    /// The room to its right.
    pub right: Length,
    /// Its characters, without the line's end after them.
    pub chars: Range<u32>,
    /// The room to its left.
    pub left: Length,
    /// How its lines are aligned.
    pub align: Align,
    /// The room above it, in ems.
    pub above: f32,
    /// Whether it starts a page.
    pub fresh: bool,
    /// Whether it is a heading, which stays with what follows it.
    pub head: bool,
    /// What it is.
    pub kind: Kind,
}

/// Characters of a paragraph set alike.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// Which.
    pub chars: Range<u32>,
    /// How they are set.
    pub style: Style,
}

/// How text is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// Whether it is in italics.
    pub italic: bool,
    /// Whether it is typed, every letter as wide as another.
    pub typed: bool,
    /// The letters it is in.
    pub case: Case,
    /// Whether it is bold.
    pub bold: bool,
    /// Whether its small letters are small capitals.
    pub caps: bool,
    /// How large it is, the book's type being 1.
    pub size: f32,
    /// How far it is above its line, in ems.
    pub rise: f32,
}

/// How long something is: so many ems, and so large a part of the room
/// across.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Length {
    /// The part of the room.
    pub part: f32,
    /// The ems.
    pub ems: f32,
}

/* IMPLEMENTATIONS */

impl Default for Style {
    fn default() -> Self {
        Self {
            case: Case::Written,
            italic: false,
            typed: false,
            bold: false,
            caps: false,
            size: 1.0,
            rise: 0.0,
        }
    }
}

impl Length {
    /// How long it is where an em is `em` long and there is `room` across.
    pub fn of(&self, em: f32, room: f32) -> f32 {
        self.ems * em + self.part * room
    }

    /// The two together.
    pub fn and(self, other: Self) -> Self {
        Self {
            part: self.part + other.part,
            ems: self.ems + other.ems,
        }
    }
}

/// Where in `plain`, a book's characters, `quote` stands: at `from`, or else
/// the nearest place to it, as when another reader numbered the characters,
/// or read less of the book; if it says something, and stands anywhere.
pub fn find(plain: &[char], from: u32, quote: &str) -> Option<u32> {
    let blank = |c: char| if c.is_whitespace() { ' ' } else { c };
    let sought: Vec<char> = quote.chars().map(blank).collect();
    if sought.is_empty() {
        return None;
    }
    let says = |held: &[char]| {
        held.len() >= sought.len()
            && held
                .iter()
                .zip(&sought)
                .all(|(held, sought)| blank(*held) == *sought)
    };
    if plain
        .get(from as usize..)
        .is_some_and(says)
    {
        return Some(from);
    }
    plain
        .windows(sought.len())
        .enumerate()
        .filter(|(_, held)| says(held))
        .map(|(at, _)| at as u32)
        .min_by_key(|at| at.abs_diff(from))
}

impl Text {
    /// How many words it has: runs of characters with no space in them, but
    /// for those of signs alone.
    pub fn words(&self) -> usize {
        self.plain
            .split(|c| c.is_whitespace())
            .filter(|word| {
                word.iter()
                    .any(|c| c.is_alphanumeric())
            })
            .count()
    }

    /// Its characters `chars`, as they are written.
    pub fn slice(&self, chars: Range<u32>) -> &[char] {
        let end = self.plain.len();
        let to = (chars.end as usize).min(end);
        &self.plain[(chars.start as usize).min(to)..to]
    }

    /// The paragraph character `at` is in, by its place among them; the
    /// last if it is past them all.
    pub fn para(&self, at: u32) -> usize {
        self.paras
            .partition_point(|para| para.chars.end < at)
            .min(self.paras.len().saturating_sub(1))
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_quote_is_found_where_it_is_counted_or_else_the_nearest() {
        let plain: Vec<char> = "one two\none two"
            .chars()
            .collect();
        assert_eq!(find(&plain, 8, "one"), Some(8));
        assert_eq!(find(&plain, 9, "one two"), Some(8));
        assert_eq!(find(&plain, 1, "one"), Some(0));
        assert_eq!(
            find(&plain, 90, "two one"),
            Some(4),
            "over a line"
        );
        assert_eq!(find(&plain, 0, "three"), None);
        assert_eq!(find(&plain, 3, ""), None, "it quotes nothing");
    }
}
