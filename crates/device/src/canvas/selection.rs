//! # Selection Module
//!
//! What a lasso or a rectangle chose on the note: the shape drawn, in
//! document space, and the glyphs it covers. The lasso's shape is the loop
//! its stroke traced; the rectangle's spans the stroke's first and last
//! points. The selection is drawn as its outline over the note, and its
//! menu floats below it, or above it when there is no room: Copy and Link,
//! then, set apart, Delete, greyed where the note cannot change.

use std::hash::Hash;

use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Shape;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::PRESSURE;
use stepanova_core::glyph::Spot;
use stepanova_core::glyph::Stroke;

use crate::canvas::panels::Tool;
use crate::ui::geom::Area;
use crate::ui::ink;
use crate::ui::ink::Color;
use crate::ui::ink::Mark;
use crate::ui::ink::Width;
use crate::ui::scene::Scene;
use crate::ui::token::BODY_STRONG;
use crate::ui::viewport::Viewport;
use crate::ui::widget;
use crate::ui::widget::Mode;
use crate::ui::widget::Slot;

/* CONSTANTS */

const MENU: i32 = 80;
const GAP: i32 = 24;

/* ENUMERATIONS */

/// What the selection menu does to what is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Act {
    /// Makes a copy for the buffer.
    Copy,
    /// Makes a link for the buffer.
    Link,
    /// Deletes it.
    Delete,
    /// The menu itself.
    Menu,
}

/* API STRUCTURES */

/// What a selecting instrument chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    /// The glyphs chosen, in z-order.
    pub(crate) glyphs: Vec<GlyphID>,
    /// The shape drawn, in document space.
    pub(crate) shape: Shape,
}

/* IMPLEMENTATIONS */

impl Selection {
    /// The shape `stroke` drew with `tool`: its loop for the lasso, the
    /// rectangle across its ends for the rectangle. None for a stroke too
    /// small to choose anything.
    pub(crate) fn drawn(stroke: &Stroke, tool: Tool) -> Option<Shape> {
        let points: Vec<Point> = stroke
            .spots()
            .map(|spot| spot.at)
            .collect();
        match tool {
            Tool::Lasso if points.len() >= 3 => Some(Shape::Lasso(points)),
            Tool::Rect => {
                let (a, b) = (points.first()?, points.last()?);
                let rect = Rect {
                    min: Point::new(a.x.min(b.x), a.y.min(b.y)),
                    max: Point::new(a.x.max(b.x), a.y.max(b.y)),
                };
                (rect.min != rect.max).then_some(Shape::Rect(rect))
            },
            _ => None,
        }
    }

    /// The outline as the panel shows it at `view`: a thin line along the
    /// shape, closed.
    pub(crate) fn outline(&self, view: &Viewport) -> Option<ink::Shape> {
        let corners: Vec<Point> = match &self.shape {
            Shape::Lasso(points) => points.clone(),
            Shape::Rect(rect) => vec![
                rect.min,
                Point::new(rect.max.x, rect.min.y),
                rect.max,
                Point::new(rect.min.x, rect.max.y),
            ],
        };
        let spots: Vec<Spot> = corners
            .iter()
            .chain(corners.first())
            .map(|at| Spot {
                pressure: PRESSURE,
                at: *at,
            })
            .collect();
        let mark = Mark::ink(Width::Thin, Color::Black);
        let stroke = Stroke::new(mark.brush, mark.paint, &spots)?;
        Some(ink::Shape::of(&stroke, view))
    }

    /// Adds the menu by the selection, seen at `view`, on a `size` screen;
    /// Delete is greyed unless `deletable`.
    pub(crate) fn menu<I>(
        &self,
        scene: &mut Scene<I>,
        size: (i32, i32),
        view: &Viewport,
        deletable: bool,
    ) where
        I: Copy + Eq + Hash + From<Act>,
    {
        let word = |text: &str, act: Act, mode| Slot::Word {
            text: text.to_owned(),
            kind: BODY_STRONG,
            id: act.into(),
            mode,
        };
        let delete = if deletable { Mode::Button } else { Mode::Greyed };
        let slots = [
            word("Copy", Act::Copy, Mode::Button),
            Slot::Rule,
            word("Link", Act::Link, Mode::Button),
            Slot::Rule,
            word("Delete", Act::Delete, delete),
        ];
        let width = widget::wide(&slots);
        let bounds = self.area(view);
        let (x0, y0, x1, y1) = bounds.bounds().unwrap_or_default();
        let x =
            ((x0 + x1 - width) / 2).clamp(GAP, (size.0 - width - GAP).max(GAP));
        let below = y1 + GAP;
        let y = match below + MENU + GAP <= size.1 {
            true => below,
            false => (y0 - GAP - MENU).max(GAP),
        };
        widget::bar(scene, Act::Menu.into(), (x, y), MENU, &slots);
    }

    /// Where the selection's shape lands on the panel at `view`.
    pub(crate) fn area(&self, view: &Viewport) -> Area {
        let bounds = self.shape.bounds();
        let (a, b) = (view.px(bounds.min), view.px(bounds.max));
        Area::new(a.x, a.y, b.x, b.y)
    }
}
