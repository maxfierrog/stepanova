//! # Selection Module
//!
//! What a lasso or a rectangle chose on the note: the shape drawn, in
//! document space, and the glyphs it covers. The lasso's shape is the loop
//! its stroke traced; the rectangle's spans the stroke's first and last
//! points. The selection is drawn as its outline over the note, and its
//! menu floats below it, or above it when there is no room: Copy and Link,
//! then, set apart, Delete, greyed where the note cannot change.

use std::hash::Hash;

use stepanova_core::geom;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Scale;
use stepanova_core::geom::Shape;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Stroke;

use crate::canvas::panels::Tool;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::ink;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::ICON_DEFAULT;
use crate::ui::token::ICON_MUTED;
use crate::ui::viewport::Viewport;
use crate::ui::widget;
use crate::ui::widget::Mode;
use crate::ui::widget::Slot;

/* CONSTANTS */

const LAYERS: i32 = 80;
const MENU: i32 = 80;
const ICON: i32 = 64;
const EDGE: i32 = 16;
const RULE: i32 = 2;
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
    /// Brings the one glyph chosen one layer forward.
    Raise,
    /// Sends it one layer backward.
    Lower,
    /// Brings it to the front.
    Top,
    /// Sends it to the back.
    Bottom,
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
    /// What the glyphs are kids of: the canvas, or a page.
    pub(crate) owner: GlyphID,
}

/* IMPLEMENTATIONS */

impl Selection {
    /// The shape `stroke` drew with `tool`: its loop for the lasso, the
    /// rectangle across its ends for the rectangle. None for a stroke too
    /// small to choose anything, such as a lasso that thins to a line.
    pub(crate) fn drawn(stroke: &Stroke, tool: Tool) -> Option<Shape> {
        let points: Vec<Point> = stroke
            .spots()
            .map(|spot| spot.at)
            .collect();
        match tool {
            Tool::Lasso => {
                let points = geom::simplified(&points, Scale::PANEL.sp(1));
                (points.len() >= 3).then_some(Shape::Lasso(points))
            },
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
        let mark = ink::Mark::ink(ink::Width::Thin, ink::Color::Black);
        ink::outline(&corners, mark, view)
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
        let single = self.glyphs.len() == 1;
        let tall = if single { MENU + RULE + LAYERS } else { MENU };
        let bounds = self.area(view);
        let (x0, y0, x1, y1) = bounds.bounds().unwrap_or_default();
        let x =
            ((x0 + x1 - width) / 2).clamp(GAP, (size.0 - width - GAP).max(GAP));
        let below = y1 + GAP;
        let y = match below + tall + GAP <= size.1 {
            true => below,
            false => (y0 - GAP - tall).max(GAP),
        };
        if !single {
            widget::bar(scene, Act::Menu.into(), (x, y), MENU, &slots);
            return;
        }
        let card = Area::sized(x, y, width, tall);
        widget::card(scene, Act::Menu.into(), card);
        scene.hole(card);
        widget::row(scene, Act::Menu.into(), (x, y), MENU, &slots);
        let rule = Area::sized(x, y + MENU, width, RULE);
        widget::divider(scene, Act::Menu.into(), rule);
        let layers = [
            (Act::Raise, Icon::Raise),
            (Act::Lower, Icon::Lower),
            (Act::Top, Icon::Top),
            (Act::Bottom, Icon::Bottom),
        ];
        let room = width - 2 * EDGE - ICON;
        let top = y + MENU + RULE + (LAYERS - ICON) / 2;
        layers
            .into_iter()
            .enumerate()
            .for_each(|(n, (act, icon))| {
                let left = x + EDGE + room * n as i32 / 3;
                let area = Area::sized(left, top, ICON, ICON);
                let color = if deletable { ICON_DEFAULT } else { ICON_MUTED };
                scene.push(act.into(), area, Look::Icon { color, icon });
                if deletable {
                    scene.target(act.into(), area);
                }
            });
    }

    /// Where the selection's shape lands on the panel at `view`.
    pub(crate) fn area(&self, view: &Viewport) -> Area {
        let bounds = self.shape.bounds();
        let (a, b) = (view.px(bounds.min), view.px(bounds.max));
        Area::new(a.x, a.y, b.x, b.y)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Spot;

    fn trace(at: &[(i64, i64)]) -> Stroke {
        let spots: Vec<Spot> = at
            .iter()
            .map(|(x, y)| Spot {
                at: Point::new(Sp(*x), Sp(*y)),
                pressure: 100,
            })
            .collect();
        let brush = Brush {
            version: 1,
            min: Sp(100),
            max: Sp(400),
        };
        let paint = Paint { tone: 0, color: 0 };
        Stroke::new(brush, paint, &spots).unwrap()
    }

    #[test]
    fn a_lasso_that_thins_to_a_line_chooses_nothing() {
        let y = 5_000_000;
        let flick = [(5_000_000, y), (5_200_000, y), (5_400_000, y)];
        let tap = [
            (5_000_000, y),
            (5_000_100, y + 100),
            (5_000_000, y),
        ];
        assert_eq!(
            Selection::drawn(&trace(&flick), Tool::Lasso),
            None
        );
        assert_eq!(Selection::drawn(&trace(&tap), Tool::Lasso), None);
        let around = [(0, 0), (900_000, 0), (900_000, 900_000), (0, 10)];
        let Some(Shape::Lasso(kept)) =
            Selection::drawn(&trace(&around), Tool::Lasso)
        else {
            panic!("a loop is a lasso");
        };
        assert!(kept.len() >= 3);
    }
}
