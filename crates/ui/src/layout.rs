//! # Layout Module
//!
//! Auto-layout as Figma does it: a frame stacks fixed-size children along an
//! axis, with padding around them and a gap between.

use crate::geom::Area;

/* ENUMERATIONS */

/// The direction a stack runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// From left to right.
    Horizontal,
    /// From top to bottom.
    Vertical,
}

/* API STRUCTURES */

/// An auto-layout frame: its size, and where each child sits in it.
#[derive(Clone, Debug, Default)]
pub struct Stack {
    /// Where each item is.
    pub items: Vec<Area>,
    /// How large the whole is.
    pub size: (i32, i32),
}

/* IMPLEMENTATIONS */

impl Stack {
    /// Lays out children of the given `sizes` along `axis`, with `pad`
    /// pixels of padding on every side and `gap` pixels between them.
    pub fn new(axis: Axis, pad: f32, gap: f32, sizes: &[(f32, f32)]) -> Self {
        let across = Axis::Vertical == axis;
        let turned = |(x, y)| if across { (y, x) } else { (x, y) };
        let mut end = pad;
        let items = sizes
            .iter()
            .map(|size| {
                let (x, y) = turned((end, pad));
                end += turned(*size).0 + gap;
                Area::sized(pixel(x), pixel(y), pixel(size.0), pixel(size.1))
            })
            .collect();
        let deepest = sizes
            .iter()
            .map(|size| turned(*size).1)
            .fold(0.0, f32::max);
        let (w, h) = turned((end - gap + pad, deepest + 2.0 * pad));
        Self {
            size: (pixel(w), pixel(h)),
            items,
        }
    }

    /// The stack placed with its top left pixel at `(x, y)`.
    pub fn at(mut self, x: i32, y: i32) -> Self {
        self.items = self
            .items
            .into_iter()
            .map(|a| a.shift(x, y))
            .collect();
        self
    }
}

fn pixel(length: f32) -> i32 {
    length.round() as i32
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn matches_the_markup_panel_in_figma() {
        let sizes = [
            (58.0, 26.0),
            (58.0, 58.0),
            (58.0, 58.0),
            (58.0, 58.0),
        ];
        let stack = Stack::new(Axis::Vertical, 4.0, 4.0, &sizes);
        assert_eq!(stack.size, (66, 220));
        assert_eq!(stack.items[1], Area::sized(4, 34, 58, 58));
        let moved = stack.at(10, 20);
        assert_eq!(moved.items[0], Area::sized(14, 24, 58, 26));
    }
}
