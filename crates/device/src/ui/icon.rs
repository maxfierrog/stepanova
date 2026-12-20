//! # Icon Module
//!
//! The icon set, as the path data of the `icon/*` components in Figma and
//! of the glyphs drawn in controls. Each icon has a view, the width of the
//! box its paths are drawn in, and a stroke width in pixels kept at any size;
//! strokes have round caps and joins. Some parts are also filled, with the
//! icon's colour or with paper.

use svgtypes::SimplePathSegment;
use svgtypes::SimplifyingPathParser;
use tiny_skia::Path;
use tiny_skia::PathBuilder;

/* CONSTANTS */

const VIEW: f32 = 34.0;
const WIDTH: f32 = 2.5;

const LAMP_ON: &[Piece] = &[
    (
        "M15.625 26.875C15.625 24 11.25 21.5 11.25 16.25C11.25 13.9294 \
     12.1719 11.7038 13.8128 10.0628C15.4538 8.42187 17.6794 7.5 20 \
     7.5C22.3206 7.5 24.5462 8.42187 26.1872 10.0628C27.8281 11.7038 \
     28.75 13.9294 28.75 16.25C28.75 21.5 24.375 24 24.375 \
     26.875H15.625Z",
        Part::Solid,
    ),
    ("M16.25 31.25H23.75M17.5 35H22.5", Part::Line),
    (
        "M20 1.875V4.125M6.75 6.75L8.375 8.375M33.25 6.75L31.625 8.375M2.5 \
     16.25H4.75M35.25 16.25H37.5",
        Part::Line,
    ),
];
const LAMP_OFF: &[Piece] = &[
    (
        "M15.625 26.875C15.625 24 11.25 21.5 11.25 16.25C11.25 13.9294 \
     12.1719 11.7038 13.8128 10.0628C15.4538 8.42187 17.6794 7.5 20 \
     7.5C22.3206 7.5 24.5462 8.42187 26.1872 10.0628C27.8281 11.7038 \
     28.75 13.9294 28.75 16.25C28.75 21.5 24.375 24 24.375 \
     26.875H15.625Z",
        Part::Line,
    ),
    ("M16.25 31.25H23.75M17.5 35H22.5", Part::Line),
];
const BOOST_ON: &[Piece] = &[
    (
        "M14.375 26.875C14.375 24 10 21.5 10 16.25C10 13.9294 10.9219 \
     11.7038 12.5628 10.0628C14.2038 8.42187 16.4294 7.5 18.75 \
     7.5C21.0706 7.5 23.2962 8.42187 24.9372 10.0628C26.5781 11.7038 \
     27.5 13.9294 27.5 16.25C27.5 21.5 23.125 24 23.125 26.875H14.375Z",
        Part::Solid,
    ),
    ("M15 31.25H22.5M16.25 35H21.25", Part::Line),
    (
        "M32.5 4.375V13.125M28.125 8.75H36.875",
        Part::Line,
    ),
];
const BOOST: &[Piece] = &[
    (
        "M14.375 26.875C14.375 24 10 21.5 10 16.25C10 13.9294 10.9219 \
     11.7038 12.5628 10.0628C14.2038 8.42187 16.4294 7.5 18.75 \
     7.5C21.0706 7.5 23.2962 8.42187 24.9372 10.0628C26.5781 11.7038 \
     27.5 13.9294 27.5 16.25C27.5 21.5 23.125 24 23.125 26.875H14.375Z",
        Part::Line,
    ),
    ("M15 31.25H22.5M16.25 35H21.25", Part::Line),
    (
        "M32.5 4.375V13.125M28.125 8.75H36.875",
        Part::Line,
    ),
];
const NETWORK: &[Piece] = &[
    (
        "M5 13C7.97154 10.1868 11.908 8.61896 16 8.61896C20.092 8.61896 \
     24.0285 10.1868 27 13M9 17.5C10.8693 15.6677 13.3825 14.6414 16 \
     14.6414C18.6175 14.6414 21.1307 15.6677 23 17.5M13 22C13.3754 \
     21.5744 13.837 21.2335 14.3542 21C14.8715 20.7665 15.4325 20.6458 \
     16 20.6458C16.5675 20.6458 17.1285 20.7665 17.6458 21C18.163 \
     21.2335 18.6246 21.5744 19 22",
        Part::Line,
    ),
    ("M16 26H16.01", Part::Line),
];
const AIRPLANE: &[Piece] = &[(
    "M20 5C21.25 5 22 6.5 22 8.125V16.25L32.5 22.5V25.75L22 \
     22.5V29.125L25.25 31.625V34.25L20 32.75L14.75 34.25V31.625L18 \
     29.125V22.5L7.5 25.75V22.5L18 16.25V8.125C18 6.5 18.75 5 20 5Z",
    Part::Line,
)];
const ROTATION: &[Piece] = &[
    (
        "M30.625 15C30.0249 12.86 28.8044 10.9457 27.1175 9.49867C25.4306 \
     8.05161 23.3529 7.13664 21.1465 6.8692C18.9402 6.60176 16.704 \
     6.99384 14.7202 7.99596C12.7365 8.99809 11.094 10.5654 10 \
     12.5M9.375 25C9.97507 27.14 11.1956 29.0543 12.8825 \
     30.5013C14.5694 31.9484 16.6471 32.8634 18.8535 33.1308C21.0598 \
     33.3982 23.296 33.0062 25.2798 32.004C27.2635 31.0019 28.906 \
     29.4346 30 27.5",
        Part::Line,
    ),
    (
        "M30.625 7.5V15H23.125M9.375 32.5V25H16.875",
        Part::Line,
    ),
];
const REFRESH: &[Piece] = &[
    (
        "M11.25 5.625H28.75C30.8211 5.625 32.5 7.30393 32.5 \
     9.375V30.625C32.5 32.6961 30.8211 34.375 28.75 \
     34.375H11.25C9.17893 34.375 7.5 32.6961 7.5 30.625V9.375C7.5 \
     7.30393 9.17893 5.625 11.25 5.625Z",
        Part::Line,
    ),
    (
        "M13.75 21.25L21.25 13.75M14.375 28.125L26.875 15.625",
        Part::Line,
    ),
];
const SYNC: &[Piece] = &[
    (
        "M24 12C23.5989 10.455 22.7708 9.05419 21.6106 7.95791C20.4504 \
     6.86163 19.005 6.11419 17.4398 5.80114C15.8746 5.4881 14.2528 \
     5.62211 12.7602 6.18784C11.2676 6.75356 9.9645 7.72813 9 8.99999M8 \
     20C8.40113 21.545 9.2292 22.9458 10.3894 24.0421C11.5496 25.1383 \
     12.995 25.8858 14.5602 26.1988C16.1254 26.5119 17.7472 26.3779 \
     19.2398 25.8121C20.7324 25.2464 22.0355 24.2718 23 23",
        Part::Line,
    ),
    ("M24 6V12H18M8 26V20H14", Part::Line),
];
const PARAMETERS: &[Piece] = &[
    ("M4 9H28M4 23H28", Part::Line),
    (
        "M11 12.5C12.933 12.5 14.5 10.933 14.5 9C14.5 7.067 12.933 5.5 11 \
     5.5C9.067 5.5 7.5 7.067 7.5 9C7.5 10.933 9.067 12.5 11 12.5ZM21 \
     26.5C22.933 26.5 24.5 24.933 24.5 23C24.5 21.067 22.933 19.5 21 \
     19.5C19.067 19.5 17.5 21.067 17.5 23C17.5 24.933 19.067 26.5 21 \
     26.5Z",
        Part::Blank,
    ),
];

const UNDO: &[&str] = &[
    "M10 14H20C21.5913 14 23.1174 14.6321 24.2426 15.7574C25.3679 16.8826 \
     26 18.4087 26 20C26 21.5913 25.3679 23.1174 24.2426 24.2426C23.1174 \
     25.3679 21.5913 26 20 26H12",
    "M14 9L9 14L14 19",
];
const REDO: &[&str] = &[
    "M24 14H14C12.4087 14 10.8826 14.6321 9.75736 15.7574C8.63214 16.8826 \
     8 18.4087 8 20C8 21.5913 8.63214 23.1174 9.75736 24.2426C10.8826 \
     25.3679 12.4087 26 14 26H22",
    "M20 9L25 14L20 19",
];
const CLOSE: &[&str] = &["M20 20L36 36M36 20L20 36"];
const CHECK: &[&str] = &["M11 20.5L17 26.5L29 14.5"];
const LOCK: &[&str] = &[
    "M9.33 14.67H22.67C24.14 14.67 25.33 15.86 25.33 17.33V25.33C25.33 \
     26.81 24.14 28 22.67 28H9.33C7.86 28 6.67 26.81 6.67 25.33V17.33C6.67 \
     15.86 7.86 14.67 9.33 14.67Z",
    "M10.67 14.67V10.67C10.67 9.25 11.23 7.9 12.23 6.9C13.23 5.9 14.59 \
     5.33 16 5.33C17.41 5.33 18.77 5.9 19.77 6.9C20.77 7.9 21.33 9.25 \
     21.33 10.67V14.67",
];
const WAVE: &[&str] = &["M7 24C13 10 21 24 27 10"];
const CHEVRON: &[&str] = &["M22 6L6 28L22 50"];
const HIGHLIGHTER: &[&str] = &["M10 22L21 11L26 16L15 27H10V22Z", "M6 29H14"];
const ERASER: &[&str] = &["M6 21L17 10L25 18L16 27H11L6 21Z", "M12 16L20 24"];
const PEN: &[&str] = &["M8 24L23 9L26 12L11 27L7 28L8 24Z"];

/* TYPE ALIASES */

/// One path of an icon and how it is drawn.
type Piece = (&'static str, Part);

/* ENUMERATIONS */

/// How a part of an icon is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// Filled with paper, then stroked.
    Blank,
    /// Filled with the icon's colour, then stroked.
    Solid,
    /// Stroked.
    Line,
}

/// An icon of the set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    Highlighter,
    Parameters,
    Rotation,
    Airplane,
    LampOff,
    BoostOn,
    Network,
    Refresh,
    LampOn,
    Boost,
    Sync,
    /// The pointer of a swipe hint, in a 28 by 56 box.
    Chevron,
    /// A wave stroked this many pixels wide: a pen width.
    Wave(u8),
    Eraser,
    /// The cross of a close button, in a 56 px square.
    Close,
    /// The tick of a checkbox, in a 40 px square.
    Check,
    Lock,
    Undo,
    Redo,
    Pen,
}

/* IMPLEMENTATIONS */

impl Icon {
    /// The width of the box the icon's path is drawn in.
    pub(crate) fn view(self) -> f32 {
        match self {
            Icon::Parameters | Icon::Network | Icon::Sync => 32.0,
            Icon::Rotation | Icon::Airplane | Icon::Refresh => 40.0,
            Icon::LampOff | Icon::BoostOn | Icon::LampOn => 40.0,
            Icon::Boost => 40.0,
            Icon::Chevron => 28.0,
            Icon::Close => 56.0,
            Icon::Check => 40.0,
            Icon::Lock => 32.0,
            _ => VIEW,
        }
    }

    /// The stroke width in pixels.
    pub(crate) fn width(self) -> f32 {
        match self {
            Icon::Parameters | Icon::Rotation | Icon::Airplane => 3.125,
            Icon::Wave(width) => f32::from(width),
            Icon::Network | Icon::Sync => 2.75,
            Icon::Refresh => 3.125,
            Icon::Chevron => 4.0,
            Icon::Check => 3.0,
            Icon::Lock => 2.67,
            _ => WIDTH,
        }
    }

    /// The icon's paths in its view, in drawing order, with how each is
    /// drawn.
    pub(crate) fn paths(self) -> Vec<(Path, Part)> {
        self.pieces()
            .into_iter()
            .filter_map(|(d, part)| Some((path(d)?, part)))
            .collect()
    }
}

/* Utilities for Icon */

impl Icon {
    fn pieces(self) -> Vec<Piece> {
        let pieces = match self {
            Icon::Parameters => PARAMETERS,
            Icon::Rotation => ROTATION,
            Icon::Airplane => AIRPLANE,
            Icon::LampOff => LAMP_OFF,
            Icon::BoostOn => BOOST_ON,
            Icon::Network => NETWORK,
            Icon::Refresh => REFRESH,
            Icon::LampOn => LAMP_ON,
            Icon::Boost => BOOST,
            Icon::Sync => SYNC,
            _ => &[],
        };
        let lines = self
            .data()
            .iter()
            .map(|d| (*d, Part::Line));
        pieces
            .iter()
            .copied()
            .chain(lines)
            .collect()
    }

    fn data(self) -> &'static [&'static str] {
        match self {
            Icon::Highlighter => HIGHLIGHTER,
            Icon::Chevron => CHEVRON,
            Icon::Wave(_) => WAVE,
            Icon::Eraser => ERASER,
            Icon::Close => CLOSE,
            Icon::Check => CHECK,
            Icon::Lock => LOCK,
            Icon::Undo => UNDO,
            Icon::Redo => REDO,
            Icon::Pen => PEN,
            _ => &[],
        }
    }
}

fn path(d: &str) -> Option<Path> {
    let mut builder = PathBuilder::new();
    SimplifyingPathParser::from(d)
        .map_while(Result::ok)
        .for_each(|segment| trace(&mut builder, segment));
    builder.finish()
}

fn trace(builder: &mut PathBuilder, segment: SimplePathSegment) {
    let f = |v: f64| v as f32;
    match segment {
        SimplePathSegment::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x,
            y,
        } => builder.cubic_to(f(x1), f(y1), f(x2), f(y2), f(x), f(y)),
        SimplePathSegment::Quadratic { x1, y1, x, y } => {
            builder.quad_to(f(x1), f(y1), f(x), f(y))
        },
        SimplePathSegment::MoveTo { x, y } => builder.move_to(f(x), f(y)),
        SimplePathSegment::LineTo { x, y } => builder.line_to(f(x), f(y)),
        SimplePathSegment::ClosePath => builder.close(),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn every_icon_parses_inside_its_view() {
        [
            Icon::Highlighter,
            Icon::Parameters,
            Icon::Rotation,
            Icon::Airplane,
            Icon::LampOff,
            Icon::BoostOn,
            Icon::Network,
            Icon::Refresh,
            Icon::Chevron,
            Icon::Wave(4),
            Icon::LampOn,
            Icon::Eraser,
            Icon::Close,
            Icon::Check,
            Icon::Lock,
            Icon::Boost,
            Icon::Sync,
            Icon::Undo,
            Icon::Redo,
            Icon::Pen,
        ]
        .into_iter()
        .for_each(|icon| {
            let paths = icon.paths();
            assert!(!paths.is_empty(), "{icon:?}");
            paths.iter().for_each(|(path, _)| {
                let b = path.bounds();
                assert!(b.left() >= 0.0 && b.top() >= 0.0, "{icon:?}");
                assert!(b.right() <= icon.view(), "{icon:?}");
            });
        });
    }
}
