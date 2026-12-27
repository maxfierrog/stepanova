//! # Token Module
//!
//! The design system's tokens, named as in its Figma "Tokens" collection
//! (mode "E-ink"): `color/line/strong` is [`LINE_STRONG`], and the text
//! style `Inter/Body Strong` is [`BODY_STRONG`]. Colours are grey levels,
//! since the interface never uses colour. Only tokens some screen uses are
//! defined.

use crate::text::Face;

/* CONSTANTS */

/// Marks come in three levels only, all dark enough to read on the panel
/// at a glance: black, and two greys for what matters less.
const BLACK: u8 = 0;
/// The dark grey: secondary text and muted icons.
const DARK: u8 = 64;
/// The middle grey: disabled text, outlines and rules, empty fills.
const MID: u8 = 128;
/// The ground pages lie on: a surface, never a mark.
const LIGHT: u8 = 240;
/// The grey of the inside of what is open.
const PALE: u8 = 214;
/// The grey under what answers taps without standing out.
const SOFT: u8 = 230;
const WHITE: u8 = 255;

/// `color/fill/inverse`: the instrument in hand, toggles that are on.
pub const FILL_INVERSE: u8 = BLACK;

/// `color/text/secondary`.
pub const TEXT_SECONDARY: u8 = DARK;

/// `color/icon/default`.
pub const ICON_DEFAULT: u8 = BLACK;

/// `color/text/primary`.
pub const TEXT_PRIMARY: u8 = BLACK;

/// `color/text/disabled`.
pub const TEXT_DISABLED: u8 = MID;

/// `color/line/default`: unchosen chips, fields, buttons, thumbnails.
pub const LINE_DEFAULT: u8 = MID;

/// `color/line/strong`: floaters, cards, panels, chosen options.
pub const LINE_STRONG: u8 = BLACK;

/// `color/line/subtle`: rules, dividers, hints.
pub const LINE_SUBTLE: u8 = MID;

/// `color/icon/inverse`: marks on a fill.
pub const ICON_INVERSE: u8 = WHITE;

/// `color/text/inverse`: text on a fill.
pub const TEXT_INVERSE: u8 = WHITE;

/// `color/fill/deep`: what is next to the filled part of a bar.
pub const FILL_DEEP: u8 = DARK;

/// `color/fill/empty`: the empty part of levels and bars.
pub const FILL_EMPTY: u8 = MID;

/// `color/fill/quiet`: what answers taps without standing out.
pub const FILL_QUIET: u8 = SOFT;

/// `color/fill/behind`: the back of a folder, behind what is in it.
pub const FILL_BEHIND: u8 = PALE;

/// `color/fill/level`: the filled part of levels and bars.
pub const FILL_LEVEL: u8 = BLACK;

/// `color/icon/muted`.
pub const ICON_MUTED: u8 = DARK;

/// `color/ground`: the ground pages lie on while reading.
pub const GROUND: u8 = LIGHT;

/// `color/paper`: surfaces that carry text.
pub const PAPER: u8 = WHITE;

/// `Inter/Small Strong`.
pub const SMALL_STRONG: Type = Type::new(26.0, 500.0);

/// `Inter/Body Strong`.
pub const BODY_STRONG: Type = Type::new(30.0, 500.0);

/// `Inter/Display`.
pub const DISPLAY: Type = Type::new(56.0, 500.0);

/// `Inter/Heading`.
pub const HEADING: Type = Type::new(34.0, 500.0);

/// `Inter/Title`.
pub const TITLE: Type = Type::new(44.0, 500.0);

/// `Inter/Small`.
pub const SMALL: Type = Type::new(26.0, 400.0);

/// `Inter/Caption`.
pub const CAPTION: Type = Type::new(22.0, 400.0);

/// `Inter/Caption Strong`.
pub const CAPTION_STRONG: Type = Type::new(22.0, 500.0);

/// `Inter/Body`.
pub const BODY: Type = Type::new(30.0, 400.0);

/// `stroke/default`.
pub const STROKE_DEFAULT: f32 = 2.0;

/// `stroke/chosen`: the ring around a chosen option.
pub const STROKE_CHOSEN: f32 = 2.5;

/// `stroke/thin`.
pub const STROKE_THIN: f32 = 1.5;

/// `radius/m`: chips, buttons, fields, thumbnails.
pub const RADIUS_M: f32 = 10.0;

/// `radius/l`: cards, overlays, floaters, tiles.
pub const RADIUS_L: f32 = 16.0;

/// `radius/s`: tool items, tags, steps.
pub const RADIUS_S: f32 = 6.0;

/* API STRUCTURES */

/// A text style: a face at a size in pixels and a weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    /// How heavy it is.
    pub weight: f32,
    /// How large it is, in pixels to the em.
    pub size: f32,
    /// The face.
    pub face: Face,
}

/* IMPLEMENTATIONS */

impl Type {
    /// Inter at `size` pixels and `weight`.
    pub const fn new(size: f32, weight: f32) -> Self {
        let face = Face::Inter;
        Self { weight, size, face }
    }

    /// The same, for what has to be read letter by letter, such as a
    /// password: no two characters look alike.
    pub const fn exact(self) -> Self {
        let face = Face::Exact;
        Self { face, ..self }
    }
}
