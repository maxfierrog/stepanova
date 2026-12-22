//! # Color Module
//!
//! The colours ink and highlights have: the code each is stored as, and
//! how it shows. The device draws them on its panel, and the server in the
//! pictures the agent reads, from this one table, so that what the person
//! marked in a colour is that colour to both.

use crate::glyph::Paint;

/* CONSTANTS */

/// The tone of a highlight; any other is ink.
pub const HIGHLIGHT: u8 = 1;

/* ENUMERATIONS */

/// The pen's colours, and the highlighter's, as tints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Color {
    /// Yellow.
    Yellow,
    /// Black.
    #[default]
    Black,
    /// Green.
    Green,
    /// Grey.
    Grey,
    /// Pink.
    Pink,
    /// Blue.
    Blue,
    /// Red.
    Red,
}

/* IMPLEMENTATIONS */

impl Color {
    /// Its value as ink, as `0xffRRGGBB`.
    pub fn rgb(self) -> u32 {
        match self {
            Color::Yellow => 0xffe0_a800,
            Color::Black => 0xff00_0000,
            Color::Green => 0xff2e_9e4f,
            Color::Grey => 0xff8c_8c8c,
            Color::Pink => 0xffd8_3a8c,
            Color::Blue => 0xff2f_5bea,
            Color::Red => 0xffd9_3a2b,
        }
    }

    /// Its value as a highlighter lays it under ink: light enough that
    /// what it covers stays legible. Black has none of its own, and is
    /// the grey every highlight had before highlights had colours.
    pub fn tint(self) -> u32 {
        match self {
            Color::Black | Color::Grey => 0xffcc_cccc,
            Color::Yellow => 0xffff_e14d,
            Color::Green => 0xffa6_e3a1,
            Color::Pink => 0xffff_a6d5,
            Color::Blue => 0xffa9_c8ff,
            Color::Red => 0xffff_a9a3,
        }
    }

    /// The colour stored as `code`: black for one this build does not
    /// know.
    pub fn of(code: u8) -> Self {
        match code {
            5 => Color::Yellow,
            4 => Color::Green,
            1 => Color::Grey,
            6 => Color::Pink,
            2 => Color::Blue,
            3 => Color::Red,
            _ => Color::Black,
        }
    }

    /// What it is stored as.
    pub fn code(self) -> u8 {
        match self {
            Color::Yellow => 5,
            Color::Black => 0,
            Color::Green => 4,
            Color::Grey => 1,
            Color::Pink => 6,
            Color::Blue => 2,
            Color::Red => 3,
        }
    }
}

impl Paint {
    /// Whether it is a highlight, which lies under all ink, whichever was
    /// laid first, and only darkens what it covers.
    pub fn under(self) -> bool {
        self.tone == HIGHLIGHT
    }

    /// The colour it shows, as `0xffRRGGBB`.
    pub fn shown(self) -> u32 {
        match self.under() {
            true => Color::of(self.color).tint(),
            false => Color::of(self.color).rgb(),
        }
    }
}
