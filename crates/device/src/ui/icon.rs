//! # Icon Module
//!
//! The icon set, as the path data of the `icon/*` components in Figma and
//! of the glyphs drawn in controls. Each icon has a view, the width of the
//! box its path is drawn in, and a stroke width in pixels kept at any size;
//! strokes have round caps and joins.

use svgtypes::SimplePathSegment;
use svgtypes::SimplifyingPathParser;
use tiny_skia::Path;
use tiny_skia::PathBuilder;

/* CONSTANTS */

const VIEW: f32 = 34.0;
const WIDTH: f32 = 2.5;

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
const WAVE: &[&str] = &["M7 24C13 10 21 24 27 10"];
const CHEVRON: &[&str] = &["M22 6L6 28L22 50"];
const HIGHLIGHTER: &[&str] = &["M10 22L21 11L26 16L15 27H10V22Z", "M6 29H14"];
const ERASER: &[&str] = &["M6 21L17 10L25 18L16 27H11L6 21Z", "M12 16L20 24"];
const PEN: &[&str] = &["M8 24L23 9L26 12L11 27L7 28L8 24Z"];

/* ENUMERATIONS */

/// An icon of the set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    Highlighter,
    /// The pointer of a swipe hint, in a 28 by 56 box.
    Chevron,
    /// A wave stroked this many pixels wide: a pen width.
    Wave(u8),
    Eraser,
    /// The cross of a close button, in a 56 px square.
    Close,
    Undo,
    Redo,
    Pen,
}

/* IMPLEMENTATIONS */

impl Icon {
    /// The width of the box the icon's path is drawn in.
    pub(crate) fn view(self) -> f32 {
        match self {
            Icon::Chevron => 28.0,
            Icon::Close => 56.0,
            _ => VIEW,
        }
    }

    /// The stroke width in pixels.
    pub(crate) fn width(self) -> f32 {
        match self {
            Icon::Wave(width) => f32::from(width),
            Icon::Chevron => 4.0,
            _ => WIDTH,
        }
    }

    /// The icon's outline in its view, ready to be stroked.
    pub(crate) fn path(self) -> Option<Path> {
        let mut builder = PathBuilder::new();
        self.data()
            .iter()
            .flat_map(|d| SimplifyingPathParser::from(*d))
            .map_while(Result::ok)
            .for_each(|segment| trace(&mut builder, segment));
        builder.finish()
    }
}

/* Utilities for Icon */

impl Icon {
    fn data(self) -> &'static [&'static str] {
        match self {
            Icon::Highlighter => HIGHLIGHTER,
            Icon::Chevron => CHEVRON,
            Icon::Wave(_) => WAVE,
            Icon::Eraser => ERASER,
            Icon::Close => CLOSE,
            Icon::Undo => UNDO,
            Icon::Redo => REDO,
            Icon::Pen => PEN,
        }
    }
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
            Icon::Chevron,
            Icon::Wave(4),
            Icon::Eraser,
            Icon::Close,
            Icon::Undo,
            Icon::Redo,
            Icon::Pen,
        ]
        .into_iter()
        .for_each(|icon| {
            let b = icon
                .path()
                .expect("icon path")
                .bounds();
            assert!(b.left() >= 0.0 && b.top() >= 0.0);
            assert!(b.right() <= icon.view());
        });
    }
}
