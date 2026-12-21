//! # Token Module
//!
//! The design system's tokens, named as in its Figma "Tokens" collection
//! (mode "E-ink"): `color/line/strong` is [`LINE_STRONG`], and the text
//! style `Inter/Body Strong` is [`BODY_STRONG`]. Colours are grey levels,
//! since the interface never uses colour. Only tokens some screen uses are
//! defined.

/* CONSTANTS */

const GREY_10: u8 = 26;
const GREY_28: u8 = 71;
const GREY_45: u8 = 115;
const GREY_55: u8 = 140;
const GREY_72: u8 = 184;
const GREY_80: u8 = 204;
const GREY_88: u8 = 224;
const GREY_94: u8 = 240;
const WHITE: u8 = 255;

/// `color/fill/inverse`: the instrument in hand, toggles that are on.
pub(crate) const FILL_INVERSE: u8 = GREY_10;

/// `color/text/secondary`.
pub(crate) const TEXT_SECONDARY: u8 = GREY_45;

/// `color/icon/default`.
pub(crate) const ICON_DEFAULT: u8 = GREY_10;

/// `color/text/primary`.
pub(crate) const TEXT_PRIMARY: u8 = GREY_10;

/// `color/text/disabled`.
pub(crate) const TEXT_DISABLED: u8 = GREY_72;

/// `color/line/default`: unchosen chips, fields, buttons, thumbnails.
pub(crate) const LINE_DEFAULT: u8 = GREY_80;

/// `color/line/strong`: floaters, cards, panels, chosen options.
pub(crate) const LINE_STRONG: u8 = GREY_10;

/// `color/line/subtle`: rules, dividers, hints.
pub(crate) const LINE_SUBTLE: u8 = GREY_88;

/// `color/icon/inverse`: marks on a fill.
pub(crate) const ICON_INVERSE: u8 = WHITE;

/// `color/text/inverse`: text on a fill.
pub(crate) const TEXT_INVERSE: u8 = WHITE;

/// `color/fill/empty`: the empty part of levels and bars.
pub(crate) const FILL_EMPTY: u8 = GREY_88;

/// `color/fill/level`: the filled part of levels and bars.
pub(crate) const FILL_LEVEL: u8 = GREY_28;

/// `color/icon/muted`.
pub(crate) const ICON_MUTED: u8 = GREY_55;

/// `color/ground`: the ground pages lie on while reading.
pub(crate) const GROUND: u8 = GREY_94;

/// `color/paper`: surfaces that carry text.
pub(crate) const PAPER: u8 = WHITE;

/// `Inter/Small Strong`.
pub(crate) const SMALL_STRONG: Type = Type::new(26.0, 500.0);

/// `Inter/Body Strong`.
pub(crate) const BODY_STRONG: Type = Type::new(30.0, 500.0);

/// `Inter/Display`.
pub(crate) const DISPLAY: Type = Type::new(56.0, 500.0);

/// `Inter/Heading`.
pub(crate) const HEADING: Type = Type::new(34.0, 500.0);

/// `Inter/Title`.
pub(crate) const TITLE: Type = Type::new(44.0, 500.0);

/// `Inter/Small`.
pub(crate) const SMALL: Type = Type::new(26.0, 400.0);

/// `Inter/Caption`.
pub(crate) const CAPTION: Type = Type::new(22.0, 400.0);

/// `Inter/Caption Strong`.
pub(crate) const CAPTION_STRONG: Type = Type::new(22.0, 500.0);

/// `Inter/Body`.
pub(crate) const BODY: Type = Type::new(30.0, 400.0);

/// `stroke/default`.
pub(crate) const STROKE_DEFAULT: f32 = 2.0;

/// `stroke/chosen`: the ring around a chosen option.
pub(crate) const STROKE_CHOSEN: f32 = 2.5;

/// `stroke/thin`.
pub(crate) const STROKE_THIN: f32 = 1.5;

/// `radius/m`: chips, buttons, fields, thumbnails.
pub(crate) const RADIUS_M: f32 = 10.0;

/// `radius/l`: cards, overlays, floaters, tiles.
pub(crate) const RADIUS_L: f32 = 16.0;

/// `radius/s`: tool items, tags, steps.
pub(crate) const RADIUS_S: f32 = 6.0;

/* API STRUCTURES */

/// A text style: Inter at a size in pixels and a weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Type {
    pub(crate) weight: f32,
    pub(crate) size: f32,
}

/* IMPLEMENTATIONS */

impl Type {
    /// Inter at `size` pixels and `weight`.
    pub(crate) const fn new(size: f32, weight: f32) -> Self {
        Self { weight, size }
    }
}
