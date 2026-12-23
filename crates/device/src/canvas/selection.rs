//! # Selection Module
//!
//! What a lasso or a rectangle chose on the note: the shape drawn, in
//! document space, and the glyphs it covers; or, tapped, the whole of what
//! was under it. The lasso's shape is the loop its stroke traced; the
//! rectangle's spans the stroke's first and last points. The selection is
//! drawn as its outline over the note, and its menu floats below it, or
//! above it when there is no room, or, for something as large as a page,
//! below where it was tapped: what was tapped, Copy and Link, Unlink or
//! Relink for something pasted, then Delete, each greyed where it cannot
//! be done.

use std::hash::Hash;

use stepanova_core::geom;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Scale;
use stepanova_core::geom::Shape;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Stroke;
use stepanova_core::path::Span;

use crate::canvas::panels::Tool;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::ink;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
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
/// How far around a tap its menu keeps clear, to be tapped again.
const TAP: i32 = 48;

/* ENUMERATIONS */

/// What the selection menu does to what is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Act {
    /// Makes a copy for the buffer.
    Copy,
    /// Makes a link for the buffer.
    Link,
    /// Makes the link chosen a copy, which leads nowhere.
    Unlink,
    /// Makes the copy chosen, unchanged since, a link to its source.
    Relink,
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

/// What a tap picked whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A highlight of text.
    Highlight,
    /// The document: all of a note, of a book, or of a session.
    Document,
    /// The strokes near a stroke, and near those.
    Drawing,
    /// A link or a copy.
    Pasted,
    /// A paragraph of an EPUB.
    Passage,
    /// One stroke.
    Stroke,
    /// A page of a book, or a turn of a session.
    Page,
}

/* API STRUCTURES */

/// What a selecting instrument chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    /// The glyphs chosen, in z-order.
    pub(crate) glyphs: Vec<GlyphID>,
    /// What of an EPUB's text it is, if that is what was chosen.
    pub(crate) passage: Option<Span>,
    /// What a tap picked, or nothing if a shape was drawn.
    pub(crate) whole: Option<Whole>,
    /// The shape drawn, or the outline of what was tapped, in document
    /// space.
    pub(crate) shape: Shape,
    /// What the glyphs are kids of: the canvas, or a page.
    pub(crate) owner: GlyphID,
}

/// Something a tap picked whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Whole {
    pub(crate) kind: Kind,
    /// The glyph, or the one tapped of a drawing.
    pub(crate) id: GlyphID,
    /// Where it was tapped, in document space.
    pub(crate) at: Point,
}

/// What the menu of a selection offers.
pub(crate) struct Offer {
    /// What was tapped, in words.
    pub(crate) name: Option<String>,
    /// Unlink or Relink, if it may be either.
    pub(crate) turn: Option<Act>,
    /// Whether it may be deleted.
    pub(crate) deletes: bool,
    /// Whether a copy of it may be made.
    pub(crate) copies: bool,
    /// Whether a link to it may be made.
    pub(crate) links: bool,
}

/* IMPLEMENTATIONS */

impl Kind {
    /// Whether it is what is written on, rather than something on it.
    pub(crate) fn paper(self) -> bool {
        matches!(self, Kind::Document | Kind::Page)
    }
}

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
        let corners = self.shape.corners();
        ink::outline(&corners, view)
    }

    /// The one glyph chosen, if it is one that lies over others.
    pub(crate) fn single(&self) -> Option<GlyphID> {
        let kind = self.whole.map(|whole| whole.kind);
        let lies = matches!(kind, None | Some(Kind::Pasted | Kind::Stroke));
        match self.glyphs.as_slice() {
            [id] if lies => Some(*id),
            _ => None,
        }
    }

    /// Adds the menu by the selection, seen at `view`, on a `size` screen,
    /// with what `offer` says it may do.
    pub(crate) fn menu<I>(
        &self,
        scene: &mut Scene<I>,
        size: (i32, i32),
        view: &Viewport,
        offer: &Offer,
    ) where
        I: Copy + Eq + Hash + From<Act>,
    {
        let word = |text: &str, act: Act, mode| Slot::Word {
            text: text.to_owned(),
            kind: BODY_STRONG,
            id: act.into(),
            mode,
        };
        let may = |may| if may { Mode::Button } else { Mode::Greyed };
        let name = offer
            .name
            .as_ref()
            .map(|name| Slot::Word {
                text: name.clone(),
                id: Act::Menu.into(),
                mode: Mode::Label,
                kind: BODY,
            });
        let turn = offer.turn.map(|act| {
            let text = if act == Act::Unlink { "Unlink" } else { "Relink" };
            word(text, act, Mode::Button)
        });
        let words = name
            .into_iter()
            .chain([
                word("Copy", Act::Copy, may(offer.copies)),
                word("Link", Act::Link, may(offer.links)),
            ])
            .chain(turn)
            .chain([word("Delete", Act::Delete, may(offer.deletes))]);
        let slots: Vec<Slot<I>> = words
            .flat_map(|word| [Slot::Rule, word])
            .skip(1)
            .collect();
        let deletable = offer.deletes;
        let width = widget::wide(&slots);
        let single = self.single().is_some();
        let tall = if single { MENU + RULE + LAYERS } else { MENU };
        let bounds = self.anchor(view);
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

    /// What the menu keeps clear of: the selection's shape, or, of what is
    /// written on, where it was tapped.
    fn anchor(&self, view: &Viewport) -> Area {
        match self.whole {
            Some(whole) if whole.kind.paper() => {
                let at = view.px(whole.at);
                Area::around(at.x, at.y, TAP)
            },
            _ => self.area(view),
        }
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
