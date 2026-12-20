//! # Layout Module
//!
//! Auto-layout as Figma does it, computed by taffy: a frame stacks fixed-size
//! children along an axis, with padding around them and a gap between.

use taffy::Dimension;
use taffy::FlexDirection;
use taffy::Layout;
use taffy::LengthPercentage;
use taffy::NodeId;
use taffy::Rect;
use taffy::Size;
use taffy::Style;
use taffy::TaffyTree;
use taffy::prelude::TaffyMaxContent;

use crate::ui::geom::Area;

/* ENUMERATIONS */

/// The direction a stack runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    Horizontal,
    Vertical,
}

/* API STRUCTURES */

/// An auto-layout frame: its size, and where each child sits in it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stack {
    pub(crate) items: Vec<Area>,
    pub(crate) size: (i32, i32),
}

/* IMPLEMENTATIONS */

impl Stack {
    /// Lays out children of the given `sizes` along `axis`, with `pad`
    /// pixels of padding on every side and `gap` pixels between them.
    pub(crate) fn new(
        axis: Axis,
        pad: f32,
        gap: f32,
        sizes: &[(f32, f32)],
    ) -> Self {
        solve(axis, pad, gap, sizes).unwrap_or_default()
    }

    /// The stack placed with its top left pixel at `(x, y)`.
    pub(crate) fn at(mut self, x: i32, y: i32) -> Self {
        self.items = self
            .items
            .into_iter()
            .map(|a| a.shift(x, y))
            .collect();
        self
    }
}

/* Utilities for Stack */

fn solve(
    axis: Axis,
    pad: f32,
    gap: f32,
    sizes: &[(f32, f32)],
) -> Option<Stack> {
    let mut tree: TaffyTree<()> = TaffyTree::new();
    let kids = sizes
        .iter()
        .map(|&(w, h)| tree.new_leaf(leaf(w, h)).ok())
        .collect::<Option<Vec<NodeId>>>()?;
    let root = tree
        .new_with_children(frame(axis, pad, gap), &kids)
        .ok()?;
    tree.compute_layout(root, Size::MAX_CONTENT)
        .ok()?;
    let size = tree.layout(root).ok()?.size;
    let items = kids
        .iter()
        .map(|kid| tree.layout(*kid).ok().map(place))
        .collect::<Option<Vec<Area>>>()?;
    Some(Stack {
        size: (
            size.width.round() as i32,
            size.height.round() as i32,
        ),
        items,
    })
}

fn leaf(w: f32, h: f32) -> Style {
    Style {
        size: Size {
            width: Dimension::length(w),
            height: Dimension::length(h),
        },
        flex_shrink: 0.0,
        ..Style::default()
    }
}

fn frame(axis: Axis, pad: f32, gap: f32) -> Style {
    let direction = match axis {
        Axis::Horizontal => FlexDirection::Row,
        Axis::Vertical => FlexDirection::Column,
    };
    let edge = LengthPercentage::length(pad);
    Style {
        padding: Rect {
            bottom: edge,
            right: edge,
            left: edge,
            top: edge,
        },
        gap: Size {
            height: LengthPercentage::length(gap),
            width: LengthPercentage::length(gap),
        },
        flex_direction: direction,
        ..Style::default()
    }
}

fn place(layout: &Layout) -> Area {
    let (x, y) = (layout.location.x, layout.location.y);
    let (w, h) = (layout.size.width, layout.size.height);
    Area::sized(
        x.round() as i32,
        y.round() as i32,
        w.round() as i32,
        h.round() as i32,
    )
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
