//! # Icon Module
//!
//! The icon set, as the path data of the `icon/*` components in Figma and
//! of the glyphs drawn in controls. Each icon has a view, the width of the
//! box its paths are drawn in, and a stroke width. An icon of the Figma set
//! scales its stroke with its size, as Figma does; a control's glyph keeps
//! its stroke this many pixels wide at any size. Strokes have round caps and
//! joins. Some parts are also filled, with the icon's colour or with paper.

use stepanova_core::panels::ITEMS;
use stepanova_draw::drawing::path;
use tiny_skia::Path;

/* CONSTANTS */

const VIEW: f32 = 34.0;
const WIDTH: f32 = 2.5;

/// A bulb, filled when lit.
const BULB: &str = "\
     M15.625 26.875C15.625 24 11.25 21.5 11.25 16.25C11.25 13.9294 \
     12.1719 11.7038 13.8128 10.0628C15.4538 8.42187 17.6794 7.5 20 \
     7.5C22.3206 7.5 24.5462 8.42187 26.1872 10.0628C27.8281 11.7038 \
     28.75 13.9294 28.75 16.25C28.75 21.5 24.375 24 24.375 \
     26.875H15.625Z";
const LAMP_ON: &[Piece] = &[
    (BULB, Part::Solid),
    ("M16.25 31.25H23.75M17.5 35H22.5", Part::Line),
    (
        "M20 1.875V4.125M6.75 6.75L8.375 8.375M33.25 6.75L31.625 8.375M2.5 \
     16.25H4.75M35.25 16.25H37.5",
        Part::Line,
    ),
];
const LAMP_OFF: &[Piece] = &[
    (BULB, Part::Line),
    ("M16.25 31.25H23.75M17.5 35H22.5", Part::Line),
];
/// The same, moved to make room for a plus.
const SHIFTED: &str = "\
     M14.375 26.875C14.375 24 10 21.5 10 16.25C10 13.9294 10.9219 \
     11.7038 12.5628 10.0628C14.2038 8.42187 16.4294 7.5 18.75 \
     7.5C21.0706 7.5 23.2962 8.42187 24.9372 10.0628C26.5781 11.7038 \
     27.5 13.9294 27.5 16.25C27.5 21.5 23.125 24 23.125 26.875H14.375Z";
const BOOST_ON: &[Piece] = &[
    (SHIFTED, Part::Solid),
    ("M15 31.25H22.5M16.25 35H21.25", Part::Line),
    (
        "M32.5 4.375V13.125M28.125 8.75H36.875",
        Part::Line,
    ),
];
const BOOST: &[Piece] = &[
    (SHIFTED, Part::Line),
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
const OFFLINE: &[Piece] = &[
    (
        "M5 13C5.9 12.15 6.9 11.4 8 10.75M13 8.9C13.98 8.71 14.98 8.62 16 \
     8.62C20.09 8.62 24.03 10.19 27 13M9 17.5C10.05 16.45 11.3 15.65 \
     12.7 15.15M18.6 15.1C20.25 15.5 21.75 16.3 23 17.5M13 22C13.3754 \
     21.5744 13.837 21.2335 14.3542 21C14.8715 20.7665 15.4325 20.6458 \
     16 20.6458M6 6L26 26",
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
/// A capital and a small letter: how text is set.
const TYPE: &[&str] = &[
    "M4 24.5L10.75 7.5L17.5 24.5M6.4 18.5H15.1",
    "M28 15V24.5M28 19.75C28 22.4 26.1 24.6 23.75 24.6C21.4 24.6 19.5 \
     22.4 19.5 19.75C19.5 17.1 21.4 14.9 23.75 14.9C26.1 14.9 28 17.1 28 \
     19.75Z",
];
const CLOSE: &[&str] = &["M20 20L36 36M36 20L20 36"];
const REVERT: &[&str] = &[
    "M9 17C9 21.42 12.58 25 17 25C21.42 25 25 21.42 25 17C25 12.58 21.42 \
     9 17 9C14.6 9 12.45 10.06 11 11.73",
    "M10 7.5V12H14.5",
];
const BIN: &[&str] = &[
    "M8.5 11.5H25.5",
    "M14 11.5V8.5H20V11.5",
    "M10.5 11.5L11.5 25.5H22.5L23.5 11.5",
    "M15.2 15.5V21.5M18.8 15.5V21.5",
];
const PLUS: &[&str] = &["M17 10V24", "M10 17H24"];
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
/// An eraser's width: a circle as wide, of three.
const ROUND: [&[&str]; 3] = [
    &[
        "M20 17C20 18.657 18.657 20 17 20C15.343 20 14 18.657 14 17C14 15.343 \
       15.343 14 17 14C18.657 14 20 15.343 20 17Z",
    ],
    &[
        "M24 17C24 20.866 20.866 24 17 24C13.134 24 10 20.866 10 17C10 13.134 \
       13.134 10 17 10C20.866 10 24 13.134 24 17Z",
    ],
    &[
        "M28 17C28 23.075 23.075 28 17 28C10.925 28 6 23.075 6 17C6 10.925 \
       10.925 6 17 6C23.075 6 28 10.925 28 17Z",
    ],
];
const TEXT: &[&str] = &["M10 8H24M17 8V22", "M7 28H27"];
const FREE: &[&str] = &["M7 21C9 10 17 8 17 15C17 22 25 22 27 11"];
const WHOLE: &[&str] = &[
    "M6 26C11 15 16 23 20 15",
    "M21 7L28 14M28 7L21 14",
];
const PART: &[&str] = &[
    "M5 25C7.5 20 10 18 12 17.5",
    "M22 16.5C24 15.5 26.5 13 28 9",
    "M20 17C20 18.657 18.657 20 17 20C15.343 20 14 18.657 14 17C14 15.343 \
     15.343 14 17 14C18.657 14 20 15.343 20 17Z",
];
const CHEVRON: &[&str] = &["M22 6L6 28L22 50"];
const HIGHLIGHTER: &[&str] = &["M10 22L21 11L26 16L15 27H10V22Z", "M6 29H14"];
const ERASER: &[&str] = &["M6 21L17 10L25 18L16 27H11L6 21Z", "M12 16L20 24"];
const PEN: &[&str] = &["M8 24L23 9L26 12L11 27L7 28L8 24Z"];
const SEARCH: &[&str] = &[
    "M22 15C22 18.866 18.866 22 15 22C11.134 22 8 18.866 8 15C8 11.134 \
     11.134 8 15 8C18.866 8 22 11.134 22 15Z",
    "M20 20L27 27",
];
const RECENT: &[&str] = &[
    "M8.5 13C9.77846 10.9404 11.7615 9.41531 14.0803 8.70845C16.3991 \
     8.00159 18.8957 8.16109 21.1057 9.15727C23.3157 10.1535 25.0886 \
     11.9185 26.0945 14.124C27.1005 16.3296 27.2711 18.8255 26.5745 \
     21.1474C25.8779 23.4693 24.3617 25.4591 22.3078 26.7466C20.2538 \
     28.0342 17.8021 28.5319 15.4088 28.1471C13.0154 27.7622 10.8432 \
     26.5211 9.29648 24.6546C7.74971 22.7881 6.93361 20.4232 7 18",
    "M7 8V13H12",
    "M17 12V18L21 20",
];
const LASSO: &[&str] = &[
    "M8 15C8 10 13 7 18 7C23 7 28 10 28 15C28 20 23 22 17 22C13 22 10 21 9 \
     19",
    "M9 19C9 23 12 25 12 29",
];
const RECT: &[&str] = &["M6 11V6H11M23 6H28V11M28 23V28H23M11 28H6V23"];
const BACKLINK: &[&str] = &["M6 16V6H16M6 6L19 19"];
const FORWARD: &[&str] = &["M20 16V6H10M20 6L7 19"];
const UNLINK: &[&str] = &[
    "M18.8 12.2L20.5 10.5C22.4 8.6 22.4 5.5 20.5 3.5C18.5 1.6 15.4 1.6 \
     13.5 3.5L11.8 5.2",
    "M5.2 11.8L3.5 13.5C1.6 15.4 1.6 18.5 3.5 20.5C5.5 22.4 8.6 22.4 10.5 \
     20.5L12.2 18.8",
    "M8 2V5M2 8H5M16 19V22M19 16H22",
];
const LEFT: &[&str] = &["M20 9L12 17L20 25"];
const RIGHT: &[&str] = &["M14 9L22 17L14 25"];
const RAISE: &[&str] = &["M32 42V22M40 30L32 22L24 30"];
const LOWER: &[&str] = &["M32 22V42M40 34L32 42L24 34"];
const TOP: &[&str] = &["M22 20H42M32 44V27M40 35L32 27L24 35"];
const BOTTOM: &[&str] = &["M22 44H42M32 20V37M40 29L32 37L24 29"];
const LINKED: &[&str] = &["M12.5 9.16667V2.5H5.83333M12.5 2.5L3.33333 11.6667"];
const PASTE: &[&str] = &[
    "M10 9H24C25.1046 9 26 9.89543 26 11V27C26 28.1046 25.1046 29 24 \
     29H10C8.89543 29 8 28.1046 8 27V11C8 9.89543 8.89543 9 10 9Z",
    "M13 9V6H21V9",
    "M12 17H22M12 22H19",
];
/// A box as it is.
const NATURAL: &[&str] = &["M9 10H27V26H9Z"];
/// A box being drawn from one corner to the other.
const FITTED: &[&str] = &[
    "M7 13V7H13M19 7H23M29 15V11M7 19V23M29 23V29H23M17 29H13",
    "M12 12L23 23M23 15V23H15",
];
/// A page with an arrow to the left through it.
const BACK: &[&str] = &[
    "M13 11V8C13 6.89543 13.8954 6 15 6H23L29 12V26C29 27.1046 28.1046 28 \
     27 28H15C13.8954 28 13 27.1046 13 26V23",
    "M23 6V12H29",
    "M22 17H5M10 12L5 17L10 22",
];
/// A page over the edges of others.
const PILE: &[&str] = &[
    "M14 5H22L28 11V23C28 24.1046 27.1046 25 26 25H14C12.8954 25 12 24.1046 \
     12 23V7C12 5.89543 12.8954 5 14 5Z",
    "M22 5V11H28",
    "M7 10V26C7 28.2091 8.79086 30 11 30H22",
];
const VERSION: &[&str] = &[
    "M3 17H11M23 17H31",
    "M23 17C23 20.3137 20.3137 23 17 23C13.6863 23 11 20.3137 11 17C11 \
     13.6863 13.6863 11 17 11C20.3137 11 23 13.6863 23 17Z",
];
const FORK: &[&str] = &[
    "M13.5 7.5C13.5 9.433 11.933 11 10 11C8.067 11 6.5 9.433 6.5 7.5C6.5 \
     5.567 8.067 4 10 4C11.933 4 13.5 5.567 13.5 7.5Z",
    "M27.5 7.5C27.5 9.433 25.933 11 24 11C22.067 11 20.5 9.433 20.5 \
     7.5C20.5 5.567 22.067 4 24 4C25.933 4 27.5 5.567 27.5 7.5Z",
    "M20.5 26.5C20.5 28.433 18.933 30 17 30C15.067 30 13.5 28.433 13.5 \
     26.5C13.5 24.567 15.067 23 17 23C18.933 23 20.5 24.567 20.5 26.5Z",
    "M17 23V19.5M17 19.5C17 15.5 10 15.5 10 11M17 19.5C17 15.5 24 15.5 \
     24 11",
];
const PAST: &[Piece] = &[
    ("M3 17H11M23 17H31", Part::Line),
    (
        "M17 23C20.3137 23 23 20.3137 23 17C23 13.6863 20.3137 11 17 \
     11C13.6863 11 11 13.6863 11 17C11 20.3137 13.6863 23 17 23Z",
        Part::Solid,
    ),
];
const SECTION: &[&str] = &[
    "M18 7H9C8.46957 7 7.96086 7.21071 7.58579 7.58579C7.21071 7.96086 7 \
     8.46957 7 9V25C7 25.5304 7.21071 26.0391 7.58579 26.4142C7.96086 \
     26.7893 8.46957 27 9 27H25C25.5304 27 26.0391 26.7893 26.4142 \
     26.4142C26.7893 26.0391 27 25.5304 27 25V16",
    "M7 15H18",
    "M26 4V12M22 8H30",
];

const CONTENTS: &[&str] =
    &["M7.52941 9.41177H24.4706M11.2941 16H24.4706M11.2941 22.5882H24.4706"];
const FIRST: &[&str] = &[
    "M9.41177 15.0588L16 8.47059L22.5882 15.0588M9.41177 22.5882L16 \
     16L22.5882 22.5882",
];
const PREVIOUS: &[&str] = &["M9.41177 18.8235L16 12.2353L22.5882 18.8235"];
const NEXT: &[&str] = &["M9.41177 13.1765L16 19.7647L22.5882 13.1765"];
const LAST: &[&str] = &[
    "M9.41177 9.41177L16 16L22.5882 9.41177M9.41177 16.9412L16 \
     23.5294L22.5882 16.9412",
];
const DISPLAY: &[&str] = &[
    "M21 16C21 18.7614 18.7614 21 16 21C13.2386 21 11 18.7614 11 16C11 \
     13.2386 13.2386 11 16 11C18.7614 11 21 13.2386 21 16Z",
    "M16 4V7M16 25V28M4 16H7M25 16H28M7.5 7.5L9.6 9.6M22.4 22.4L24.5 \
     24.5M7.5 24.5L9.6 22.4M22.4 9.6L24.5 7.5",
];
const INPUT: &[&str] = &[
    "M7.52941 22.5882L21.6471 8.47059L24.4706 11.2941L10.3529 \
     25.4118L6.58824 26.3529L7.52941 22.5882Z",
];
/// A pencil over the line it draws.
const NOTE: &[&str] = &[
    "M7.5 21.5L20.5 8.5L24 12L11 25L6.5 26L7.5 21.5Z",
    "M17.5 11.5L21 15M17 26H26",
];
/// A page with a corner turned down, and lines on it.
const FILE: &[&str] = &[
    "M18 5H9.5C8.12 5 7 6.12 7 7.5V24.5C7 25.88 8.12 27 9.5 27H22.5C23.88 27 \
     25 25.88 25 24.5V12L18 5Z",
    "M18 5V12H25M11.5 17H20.5M11.5 22H20.5",
];
/// A book, open.
const BOOK: &[&str] = &[
    "M16 9.5C13.5 7.5 9.5 6.5 5 6.5V23.5C9.5 23.5 13.5 24.5 16 26.5C18.5 24.5 \
     22.5 23.5 27 23.5V6.5C22.5 6.5 18.5 7.5 16 9.5Z",
    "M16 9.5V26.5",
];
const LIBRARY: &[&str] = &[
    "M4.57143 4.57143H13.7143V13.7143H4.57143V4.57143Z",
    "M18.2857 4.57143H27.4286V13.7143H18.2857V4.57143Z",
    "M4.57143 18.2857H13.7143V27.4286H4.57143V18.2857Z",
    "M18.2857 18.2857H27.4286V27.4286H18.2857V18.2857Z",
];
const SERVER: &[&str] = &[
    "M8 6H24C25.1046 6 26 6.89543 26 8V12C26 13.1046 25.1046 14 24 \
     14H8C6.89543 14 6 13.1046 6 12V8C6 6.89543 6.89543 6 8 6Z",
    "M8 18H24C25.1046 18 26 18.8954 26 20V24C26 25.1046 25.1046 26 24 \
     26H8C6.89543 26 6 25.1046 6 24V20C6 18.8954 6.89543 18 8 18Z",
    "M10 10H10.01M10 22H10.01",
];
const CUTOFF: &[&str] = &[
    "M5 19H29",
    "M11 13H23M14 8H20",
    "M17 23V29M20 26L17 29L14 26",
];
const PENDING: &[&str] = &["M12 9V25M22 9V25"];
const PROMPT: &[&str] = &["M11 8L26 17L11 26V8Z"];
/// A tier's bars, shortest first.
const BARS: [&str; 3] = [
    "M7.5 24H9.5C10.3284 24 11 24.6716 11 25.5V28.5C11 29.3284 10.3284 30 \
     9.5 30H7.5C6.67157 30 6 29.3284 6 28.5V25.5C6 24.6716 6.67157 24 7.5 \
     24Z",
    "M16.5 17H18.5C19.3284 17 20 17.6716 20 18.5V28.5C20 29.3284 19.3284 30 \
     18.5 30H16.5C15.6716 30 15 29.3284 15 28.5V18.5C15 17.6716 15.6716 17 \
     16.5 17Z",
    "M25.5 10H27.5C28.3284 10 29 10.6716 29 11.5V28.5C29 29.3284 28.3284 30 \
     27.5 30H25.5C24.6716 30 24 29.3284 24 28.5V11.5C24 10.6716 24.6716 10 \
     25.5 10Z",
];
/// An effort's layers, lowest first, each drawn a stroke's half inside the
/// layer it fills.
const LAYERS: [&str; 3] = [
    "M10.5 22H23.5C23.7761 22 24 22.2239 24 22.5V24.5C24 24.7761 23.7761 25 \
     23.5 25H10.5C10.2239 25 10 24.7761 10 24.5V22.5C10 22.2239 10.2239 22 \
     10.5 22Z",
    "M10.5 15H23.5C23.7761 15 24 15.2239 24 15.5V17.5C24 17.7761 23.7761 18 \
     23.5 18H10.5C10.2239 18 10 17.7761 10 17.5V15.5C10 15.2239 10.2239 15 \
     10.5 15Z",
    "M10.5 8H23.5C23.7761 8 24 8.22386 24 8.5V10.5C24 10.7761 23.7761 11 \
     23.5 11H10.5C10.2239 11 10 10.7761 10 10.5V8.5C10 8.22386 10.2239 8 \
     10.5 8Z",
];
/// The tray holding an effort's layers, for one, two and three.
const TRAYS: [&str; 3] = [
    "M10 17H24C25.6569 17 27 18.3431 27 20V25C27 26.6569 25.6569 28 24 \
     28H10C8.34315 28 7 26.6569 7 25V20C7 18.3431 8.34315 17 10 17Z",
    "M10 10H24C25.6569 10 27 11.3431 27 13V25C27 26.6569 25.6569 28 24 \
     28H10C8.34315 28 7 26.6569 7 25V13C7 11.3431 8.34315 10 10 10Z",
    "M10 3H24C25.6569 3 27 4.34315 27 6V25C27 26.6569 25.6569 28 24 28H10C8.34315 \
     28 7 26.6569 7 25V6C7 4.34315 8.34315 3 10 3Z",
];
const AGENT: &[&str] =
    &["M16 5L18.6 12.4L26 15L18.6 17.6L16 25L13.4 17.6L6 15L13.4 12.4L16 5Z"];
const POWER: &[&str] = &[
    "M7 10H23C24.1046 10 25 10.8954 25 12V20C25 21.1046 24.1046 22 23 \
     22H7C5.89543 22 5 21.1046 5 20V12C5 10.8954 5.89543 10 7 10Z",
    "M27 14V18",
    "M15 12L12 17H17L14 22",
];
const STORAGE: &[&str] = &[
    "M25 9C25 10.933 20.9706 12.5 16 12.5C11.0294 12.5 7 10.933 7 9C7 7.067 \
     11.0294 5.5 16 5.5C20.9706 5.5 25 7.067 25 9Z",
    "M7 9V23C7 24.9 11 26.5 16 26.5C21 26.5 25 24.9 25 23V9M7 16C7 17.9 11 \
     19.5 16 19.5C21 19.5 25 17.9 25 16",
];
const ABOUT: &[&str] = &[
    "M27 16C27 22.0751 22.0751 27 16 27C9.92487 27 5 22.0751 5 16C5 9.92487 \
     9.92487 5 16 5C22.0751 5 27 9.92487 27 16Z",
    "M16 15V22M16 10.5H16.01",
];
const EXIT: &[&str] = &[
    "M12.3529 6.17647H7.05882V23.8235H12.3529M17.6471 20.2941L22.9412 \
     15L17.6471 9.70588M22.9412 15H11.4706",
];
const RESTART: &[&str] = &[
    "M23.4375 15C23.4393 16.9322 22.7778 18.8065 21.5636 20.3096C20.3494 \
     21.8127 18.6561 22.8536 16.7667 23.2582C14.8773 23.6627 12.9063 23.4066 \
     11.1831 22.5325C9.45986 21.6584 8.08886 20.2193 7.29923 18.4558C6.50959 \
     16.6923 6.34916 14.7112 6.84476 12.8436C7.34036 10.976 8.46195 9.33506 \
     10.0221 8.19509C11.5822 7.05511 13.4863 6.48515 15.4162 \
     6.58047C17.3461 6.67578 19.1848 7.43059 20.625 8.71875",
    "M23.4375 5.625V10.3125H18.75",
];
const SHUTDOWN: &[&str] = &[
    "M15 4.6875V14.0625",
    "M8.90625 8.4375C7.60398 9.65928 6.69905 11.2443 6.30891 \
     12.9868C5.91878 14.7294 6.06145 16.549 6.71842 18.2094C7.37539 19.8698 \
     8.51631 21.2944 9.99309 22.2983C11.4699 23.3022 13.2143 23.8389 15 \
     23.8389C16.7857 23.8389 18.5301 23.3022 20.0069 22.2983C21.4837 21.2944 \
     22.6246 19.8698 23.2816 18.2094C23.9385 16.549 24.0812 14.7294 23.6911 \
     12.9868C23.3009 11.2443 22.396 9.65928 21.0938 8.4375",
];

/// A folder, wider than it is tall.
const FOLDER: &str = "\
     M2 14a6 6 0 0 1 6-6h13.5a6 6 0 0 1 4.6 2.2l3.8 4.6a6 6 0 0 0 4.6 \
     2.2H54a6 6 0 0 1 6 6v25a6 6 0 0 1-6 6H8a6 6 0 0 1-6-6z";

/* TYPE ALIASES */

/// One path of an icon and how it is drawn.
type Piece = (&'static str, Part);

/// The icons of the panel items, in the order of their codes.
const PANEL: [Option<Icon>; ITEMS.len()] = [
    Some(Icon::Pen),
    Some(Icon::Highlighter),
    Some(Icon::Eraser),
    Some(Icon::Paste),
    Some(Icon::Lasso),
    Some(Icon::Rect),
    Some(Icon::Cutoff),
    Some(Icon::Undo),
    Some(Icon::Redo),
    Some(Icon::Version),
    Some(Icon::Prompt),
    Some(Icon::Contents),
    None,
    None,
    Some(Icon::First),
    Some(Icon::Previous),
    Some(Icon::Next),
    Some(Icon::Last),
    Some(Icon::Back),
    Some(Icon::Pile),
    Some(Icon::Type),
];

/* ENUMERATIONS */

/// How a part of an icon is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Filled with paper, then stroked.
    Blank,
    /// Stroked in dashes.
    Dashes,
    /// Filled with the icon's colour, then stroked.
    Solid,
    /// Filled with the grey of the ground, then stroked.
    Shade,
    /// Stroked.
    Line,
}

/// An icon of the set.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Highlighter,
    Parameters,
    Previous,
    Shutdown,
    Airplane,
    Display,
    Library,
    Restart,
    Storage,
    /// A space of the library.
    Folder,
    /// The same, in dashes: one there is not.
    Unmade,
    LampOff,
    BoostOn,
    Network,
    /// Wi-Fi struck through: not connected.
    Offline,
    Refresh,
    Contents,
    Server,
    LampOn,
    First,
    Input,
    Agent,
    Power,
    About,
    Boost,
    /// What a document is: a note, a PDF, or an EPUB. A session is
    /// [`Icon::Agent`].
    Note,
    File,
    Book,
    Exit,
    Next,
    Last,
    Sync,
    /// The pointer of a swipe hint, in a 28 by 56 box.
    Chevron,
    /// A wave stroked this many pixels wide: a pen width.
    Wave(u8),
    /// A circle, of three sizes from 0: an eraser's width.
    Round(u8),
    /// A letter over a line: a highlighter that keeps to text.
    Text,
    /// A capital and a small letter: how text is set.
    Type,
    /// A loop: a highlighter that keeps to where it is drawn.
    Free,
    /// A stroke crossed out: an eraser that takes strokes whole.
    Whole,
    /// A stroke with a gap: an eraser that takes what it goes over.
    Part,
    Eraser,
    /// The cross of a close button, in a 56 px square.
    Close,
    /// The tick of a checkbox, in a 40 px square.
    Check,
    Lock,
    Undo,
    Redo,
    Pen,
    /// A magnifier, for search.
    Search,
    /// A clock turning back, for a recent search.
    Recent,
    /// A box being drawn, for what is pasted to take its size.
    Fitted,
    /// A box, for what is pasted to keep its own size.
    Natural,
    /// A page over others: the recent documents.
    Pile,
    /// A page with an arrow back: the previous document.
    Back,
    /// A frame with a plus, for saving as a section.
    Section,
    /// A node on a line: the document's versions.
    Version,
    /// The version node filled: a past version is on view.
    Past,
    /// Two branches joining: forking a version into a document.
    Fork,
    /// A loop with a tail: the lasso.
    Lasso,
    /// Four corners: the rectangle selection.
    Rect,
    /// A clipboard: the paste tool.
    Paste,
    /// An arrow up and back: a link's way back to its source.
    Backlink,
    /// An arrow up and on: a source's way on to its links.
    Forward,
    /// A small arrow up and on: a buffer entry that is a link.
    Linked,
    /// An arrow up: bring a glyph one layer forward.
    Raise,
    /// An arrow down: send a glyph one layer backward.
    Lower,
    /// An arrow up to a bar: bring a glyph to the front.
    Top,
    /// An arrow down to a bar: send a glyph to the back.
    Bottom,
    /// A chevron to the left: a list's page before.
    Left,
    /// A chevron to the right: a list's page after.
    Right,
    /// A line with an arrow under it: the cutoff.
    Cutoff,
    /// A play triangle: send the question.
    Prompt,
    /// Two bars: take the question back.
    Pending,
    /// A circling arrow: go back to what was kept.
    Revert,
    /// A chain that is broken: be paired no more.
    Unlink,
    /// A bin: do away with it.
    Bin,
    /// A plus: place here.
    Plus,
    /// Bars of rising height, this many of three filled: a model tier.
    Tier(u8),
    /// Layers in a tray, this many of three: a reasoning effort.
    Effort(u8),
}

/* IMPLEMENTATIONS */

impl Icon {
    /// The icon of the panel item `code`, if it has one: the page item shows
    /// numbers, and a separator a line.
    pub fn item(code: u16) -> Option<Icon> {
        let at = usize::from(code).checked_sub(1)?;
        *PANEL.get(at)?
    }

    /// The width of the box the icon's path is drawn in.
    pub fn view(self) -> f32 {
        match self {
            Icon::Shutdown | Icon::Restart | Icon::Exit => 30.0,
            Icon::Display | Icon::Library | Icon::Storage => 32.0,
            Icon::Server | Icon::Input | Icon::Agent => 32.0,
            Icon::Power | Icon::About => 32.0,
            Icon::Note | Icon::File | Icon::Book => 32.0,
            Icon::Previous | Icon::First | Icon::Contents => 32.0,
            Icon::Next | Icon::Last => 32.0,
            Icon::Parameters | Icon::Network | Icon::Sync => 32.0,
            Icon::Type => 32.0,
            Icon::Offline => 32.0,
            Icon::Airplane | Icon::Refresh => 40.0,
            Icon::LampOff | Icon::BoostOn | Icon::LampOn => 40.0,
            Icon::Boost => 40.0,
            Icon::Chevron => 28.0,
            Icon::Close => 56.0,
            Icon::Check => 40.0,
            Icon::Lock => 32.0,
            Icon::Backlink | Icon::Forward => 26.0,
            Icon::Unlink => 24.0,
            Icon::Linked => 15.0,
            Icon::Raise | Icon::Lower | Icon::Top | Icon::Bottom => 64.0,
            Icon::Folder | Icon::Unmade => 62.0,
            _ => VIEW,
        }
    }

    /// The stroke width: in the icon's view if it scales, else in pixels.
    pub fn width(self) -> f32 {
        match self {
            Icon::Display | Icon::Storage | Icon::Server => 2.2,
            Icon::Agent | Icon::Power | Icon::About => 2.2,
            Icon::Note | Icon::File | Icon::Book => 2.2,
            Icon::Airplane => 3.125,
            Icon::Shutdown | Icon::Restart => 2.0625,
            Icon::Wave(width) => f32::from(width),
            Icon::Network | Icon::Offline | Icon::Sync => 2.2,
            Icon::Library | Icon::Input => 2.5,
            Icon::Previous | Icon::First | Icon::Contents => 2.5,
            Icon::Next | Icon::Last => 2.5,
            Icon::Tier(_) | Icon::Effort(_) => 2.0,
            Icon::Exit => 2.20588,
            Icon::Parameters => 2.5,
            Icon::Refresh => 3.125,
            Icon::Chevron => 4.0,
            Icon::Check => 3.0,
            Icon::Unlink => 1.8,
            Icon::Lock => 2.67,
            _ => WIDTH,
        }
    }

    /// Whether the stroke scales with the icon, as in the Figma icon set,
    /// rather than staying the same number of pixels wide.
    pub fn scales(self) -> bool {
        !matches!(
            self,
            Icon::Highlighter
                | Icon::Chevron
                | Icon::Folder
                | Icon::Unmade
                | Icon::Wave(_)
                | Icon::Eraser
                | Icon::Close
                | Icon::Check
                | Icon::Undo
                | Icon::Redo
                | Icon::Pen
        )
    }

    /// The icon's paths in its view, in drawing order, with how each is
    /// drawn.
    pub fn paths(self) -> Vec<(Path, Part)> {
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
            Icon::Airplane => AIRPLANE,
            Icon::LampOff => LAMP_OFF,
            Icon::BoostOn => BOOST_ON,
            Icon::Folder => &[(FOLDER, Part::Shade)],
            Icon::Unmade => &[(FOLDER, Part::Dashes)],
            Icon::Network => NETWORK,
            Icon::Offline => OFFLINE,
            Icon::Refresh => REFRESH,
            Icon::LampOn => LAMP_ON,
            Icon::Boost => BOOST,
            Icon::Sync => SYNC,
            Icon::Past => PAST,
            _ => &[],
        };
        let lines = self
            .data()
            .iter()
            .map(|d| (*d, Part::Line));
        pieces
            .iter()
            .copied()
            .chain(self.levels())
            .chain(lines)
            .collect()
    }

    /// The pieces of an icon showing a level of three: a tier's bars, the
    /// first ones filled, or an effort's layers in a tray as tall.
    fn levels(self) -> Vec<Piece> {
        let filled = |n: usize| if n > 0 { Part::Solid } else { Part::Line };
        match self {
            Icon::Effort(n) => LAYERS
                .iter()
                .take(usize::from(n))
                .map(|d| (*d, Part::Solid))
                .chain(
                    TRAYS
                        .get(usize::from(n).max(1) - 1)
                        .map(|d| (*d, Part::Line)),
                )
                .collect(),
            Icon::Tier(n) => BARS
                .iter()
                .enumerate()
                .map(|(i, d)| (*d, filled(usize::from(n).saturating_sub(i))))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn data(self) -> &'static [&'static str] {
        match self {
            Icon::Highlighter => HIGHLIGHTER,
            Icon::Previous => PREVIOUS,
            Icon::Shutdown => SHUTDOWN,
            Icon::Display => DISPLAY,
            Icon::Library => LIBRARY,
            Icon::Restart => RESTART,
            Icon::Storage => STORAGE,
            Icon::Chevron => CHEVRON,
            Icon::Contents => CONTENTS,
            Icon::Server => SERVER,
            Icon::First => FIRST,
            Icon::Input => INPUT,
            Icon::Agent => AGENT,
            Icon::Power => POWER,
            Icon::About => ABOUT,
            Icon::Note => NOTE,
            Icon::File => FILE,
            Icon::Book => BOOK,
            Icon::Exit => EXIT,
            Icon::Next => NEXT,
            Icon::Last => LAST,
            Icon::Round(n) => ROUND[usize::from(n).min(2)],
            Icon::Wave(_) => WAVE,
            Icon::Whole => WHOLE,
            Icon::Text => TEXT,
            Icon::Type => TYPE,
            Icon::Free => FREE,
            Icon::Part => PART,
            Icon::Eraser => ERASER,
            Icon::Close => CLOSE,
            Icon::Revert => REVERT,
            Icon::Bin => BIN,
            Icon::Plus => PLUS,
            Icon::Check => CHECK,
            Icon::Lock => LOCK,
            Icon::Undo => UNDO,
            Icon::Redo => REDO,
            Icon::Pen => PEN,
            Icon::Search => SEARCH,
            Icon::Recent => RECENT,
            Icon::Section => SECTION,
            Icon::Version => VERSION,
            Icon::Fork => FORK,
            Icon::Lasso => LASSO,
            Icon::Rect => RECT,
            Icon::Paste => PASTE,
            Icon::Natural => NATURAL,
            Icon::Fitted => FITTED,
            Icon::Pile => PILE,
            Icon::Back => BACK,
            Icon::Backlink => BACKLINK,
            Icon::Unlink => UNLINK,
            Icon::Forward => FORWARD,
            Icon::Linked => LINKED,
            Icon::Raise => RAISE,
            Icon::Lower => LOWER,
            Icon::Top => TOP,
            Icon::Bottom => BOTTOM,
            Icon::Left => LEFT,
            Icon::Right => RIGHT,
            Icon::Pending => PENDING,
            Icon::Cutoff => CUTOFF,
            Icon::Prompt => PROMPT,
            _ => &[],
        }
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
            Icon::Previous,
            Icon::Shutdown,
            Icon::Display,
            Icon::Contents,
            Icon::First,
            Icon::Next,
            Icon::Last,
            Icon::Library,
            Icon::Restart,
            Icon::Storage,
            Icon::Folder,
            Icon::Unmade,
            Icon::Server,
            Icon::Input,
            Icon::Agent,
            Icon::Power,
            Icon::About,
            Icon::Note,
            Icon::File,
            Icon::Book,
            Icon::Exit,
            Icon::Airplane,
            Icon::LampOff,
            Icon::BoostOn,
            Icon::Network,
            Icon::Offline,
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
            Icon::Type,
            Icon::Pen,
            Icon::Search,
            Icon::Recent,
            Icon::Section,
            Icon::Version,
            Icon::Past,
            Icon::Fork,
            Icon::Lasso,
            Icon::Rect,
            Icon::Paste,
            Icon::Natural,
            Icon::Fitted,
            Icon::Pile,
            Icon::Back,
            Icon::Backlink,
            Icon::Unlink,
            Icon::Forward,
            Icon::Linked,
            Icon::Left,
            Icon::Right,
            Icon::Raise,
            Icon::Lower,
            Icon::Top,
            Icon::Bottom,
            Icon::Cutoff,
            Icon::Prompt,
            Icon::Pending,
            Icon::Tier(1),
            Icon::Tier(3),
            Icon::Effort(1),
            Icon::Effort(3),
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
