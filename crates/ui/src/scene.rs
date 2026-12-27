//! # Scene Module
//!
//! What the interface shows, as a flat list of keyed nodes in paint order. A
//! pure function of the app's state builds a scene; comparing it with the
//! scene on the panel yields exactly the areas that changed. A scene also
//! holds tap targets, and the holes where the pen taps instead of inking.

use stepanova_draw::drawing::Drawing;
use tiny_skia::Color;
use tiny_skia::FillRule;
use tiny_skia::FilterQuality;
use tiny_skia::Mask;
use tiny_skia::Path;
use tiny_skia::Pixmap;
use tiny_skia::PixmapPaint;
use tiny_skia::Rect;
use tiny_skia::Transform;

use std::collections::HashMap;
use std::collections::HashSet;
use std::hash::Hash;
use std::sync::Arc;

use crate::geom::Area;
use crate::geom::Point;
use crate::icon::Icon;
use crate::print::rounded;
use crate::token::Type;

/* ENUMERATIONS */

/// How a node is drawn inside its area.
#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// A line of text, cut short with an ellipsis if it is too wide.
    Label {
        /// What it says.
        text: String,
        /// Where it sits.
        align: Align,
        /// The type it is set in.
        kind: Type,
        /// Its grey.
        color: u8,
    },
    /// A stroke along the inside of the area's rounded rectangle.
    Ring {
        /// How round its corners are.
        radius: f32,
        /// How wide the stroke is.
        width: f32,
        /// Its grey.
        color: u8,
    },
    /// The same, dashed.
    Dashes {
        /// How round its corners are.
        radius: f32,
        /// How wide the stroke is.
        width: f32,
        /// Its grey.
        color: u8,
    },
    /// The area's rounded rectangle, filled.
    Fill {
        /// How round its corners are.
        radius: f32,
        /// Its grey.
        color: u8,
    },
    /// An icon scaled to fill the area.
    Icon {
        /// Which.
        icon: Icon,
        /// Its grey.
        color: u8,
    },
    /// The disc inscribed in the area.
    Disc {
        /// Its grey.
        color: u8,
    },
    /// The disc inscribed in the area, in a colour (an RGB32 pixel value).
    Swatch {
        /// The colour.
        rgb: u32,
    },
    /// Pixels drawn beforehand, placed at the area's corner.
    Image(Picture),
    /// A drawing from the area's corner, `scale` times its size.
    Plate {
        /// The drawing.
        plate: Plate,
        /// How many times its size.
        scale: f32,
    },
    /// A path from the area's corner, `scale` times its size, filled.
    Path {
        /// The path.
        path: Arc<Path>,
        /// How many times its size.
        scale: f32,
        /// Its grey.
        color: u8,
    },
}

/// Where a label sits across its area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// In the middle.
    Center,
    /// At the start.
    Start,
    /// At the end.
    End,
}

/* API STRUCTURES */

/// Pixels drawn once and shown as they are. Pictures are compared by
/// identity, so a scene showing the same picture again costs nothing.
#[derive(Clone, Debug)]
pub struct Picture(Arc<Pixmap>);

/// A drawing, painted as large as it is asked for; compared by identity, as
/// pictures are.
#[derive(Clone, Debug)]
pub struct Plate(pub Arc<Drawing>);

/// One drawn part of a widget, keyed by the widget's id and its part number.
#[derive(Clone, Debug, PartialEq)]
pub struct Node<I> {
    /// How it is drawn.
    pub look: Look,
    /// Where.
    pub area: Area,
    /// Which part of the widget it is.
    pub part: u32,
    /// The widget.
    pub id: I,
}

/// One frame of the interface.
#[derive(Clone, Debug)]
pub struct Scene<I> {
    targets: Vec<(I, Area)>,
    parts: HashMap<I, u32>,
    nodes: Vec<Node<I>>,
    holes: Vec<Area>,
    pads: Vec<Area>,
    runs: Vec<I>,
}

/* IMPLEMENTATIONS */

impl Look {
    /// A line of `text` in `kind` and grey `color`, placed by `align`.
    pub fn label(text: &str, kind: Type, color: u8, align: Align) -> Look {
        Look::Label {
            text: text.to_owned(),
            align,
            color,
            kind,
        }
    }

    /// The area's rounded rectangle, corners of `radius`, filled in grey
    /// `color`.
    pub fn fill(color: u8, radius: f32) -> Look {
        Look::Fill { radius, color }
    }

    /// A line `width` wide in grey `color` along the inside of the area's
    /// rounded rectangle, corners of `radius`.
    pub fn ring(color: u8, width: f32, radius: f32) -> Look {
        Look::Ring {
            radius,
            width,
            color,
        }
    }
}

impl Look {
    /// It in an area `scale` times as large.
    pub fn scaled(&self, scale: f32) -> Look {
        let mut look = self.clone();
        match &mut look {
            Look::Ring { radius, width, .. }
            | Look::Dashes { radius, width, .. } => {
                *radius *= scale;
                *width *= scale;
            },
            Look::Plate { scale: size, .. }
            | Look::Path { scale: size, .. } => *size *= scale,
            Look::Fill { radius, .. } => *radius *= scale,
            Look::Label { kind, .. } => kind.size *= scale,
            Look::Icon { .. }
            | Look::Disc { .. }
            | Look::Swatch { .. }
            | Look::Image(_) => {},
        }
        look
    }

    /// Has it no darker than `grey`, if it is of a grey.
    pub fn pale(&mut self, grey: u8) {
        match self {
            Look::Dashes { color, .. }
            | Look::Label { color, .. }
            | Look::Fill { color, .. }
            | Look::Icon { color, .. }
            | Look::Path { color, .. }
            | Look::Ring { color, .. }
            | Look::Disc { color } => *color = (*color).max(grey),
            Look::Swatch { .. } | Look::Plate { .. } | Look::Image(_) => {},
        }
    }
}

impl<I: Copy + Eq + Hash> Default for Scene<I> {
    fn default() -> Self {
        Self::new()
    }
}

impl<I: Copy + Eq + Hash> Scene<I> {
    /// A scene showing nothing.
    pub fn new() -> Self {
        Self {
            targets: Vec::new(),
            parts: HashMap::new(),
            nodes: Vec::new(),
            holes: Vec::new(),
            pads: Vec::new(),
            runs: Vec::new(),
        }
    }

    /// Adds a part of widget `id`, drawn over everything added before it.
    pub fn push(&mut self, id: I, area: Area, look: Look) {
        let count = self.parts.entry(id).or_default();
        let part = *count;
        *count += 1;
        self.nodes.push(Node {
            look,
            area,
            part,
            id,
        });
    }

    /// Makes `area` answer taps as widget `id`, over earlier targets.
    pub fn target(&mut self, id: I, area: Area) {
        self.targets.push((id, area));
    }

    /// Has every tap on widget `id` count, however soon after another, as on
    /// a key or the way to a list's next page: on any other, two made by one
    /// movement are one.
    pub fn run(&mut self, id: I) {
        self.runs.push(id);
    }

    /// Whether every tap on widget `id` counts.
    pub fn runs(&self, id: I) -> bool {
        self.runs.contains(&id)
    }

    /// Adds all that `draw` does, on a scene whose widgets are some of these.
    pub fn nest<J>(&mut self, draw: impl FnOnce(&mut Scene<J>))
    where
        J: Copy + Eq + Hash,
        I: From<J>,
    {
        let mut scene = Scene::new();
        draw(&mut scene);
        scene
            .nodes
            .into_iter()
            .for_each(|Node { look, area, id, .. }| {
                self.push(id.into(), area, look);
            });
        scene
            .targets
            .into_iter()
            .for_each(|(id, area)| self.target(id.into(), area));
        self.runs
            .extend(scene.runs.into_iter().map(I::from));
        self.holes.extend(scene.holes);
        self.pads.extend(scene.pads);
    }

    /// Marks `area` as chrome, where the pen taps instead of inking.
    pub fn hole(&mut self, area: Area) {
        self.holes.push(area);
    }

    /// Marks `area` as a control on the page itself, which ink may lie on:
    /// there the pen taps, but its eraser erases.
    pub fn pad(&mut self, area: Area) {
        self.holes.push(area);
        self.pads.push(area);
    }

    /// The widget a tap at `p` lands on, if any.
    pub fn hit(&self, p: Point) -> Option<I> {
        self.targets
            .iter()
            .rev()
            .find(|(_, area)| area.contains(p))
            .map(|(id, _)| *id)
    }

    /// A point where a tap lands on widget `id`, if one does: tried at
    /// the centre and around it in each of its targets, topmost first.
    pub fn find(&self, id: I) -> Option<Point> {
        let points = |area: &Area| {
            let (x0, y0, x1, y1) = area.bounds().unwrap_or_default();
            let (w, h) = ((x1 - x0).max(1), (y1 - y0).max(1));
            let steps = [2, 1, 3, 0, 4];
            steps
                .into_iter()
                .flat_map(move |i| steps.map(move |j| (i, j)))
                .map(move |(i, j)| Point::new(x0 + w * i / 4, y0 + h * j / 4))
        };
        self.targets
            .iter()
            .rev()
            .filter(|(target, _)| *target == id)
            .flat_map(|(_, area)| points(area))
            .find(|p| self.hit(*p) == Some(id))
    }

    /// The widgets that answer taps.
    pub fn ids(&self) -> Vec<I> {
        let mut seen = HashSet::new();
        self.targets
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| seen.insert(*id))
            .collect()
    }

    /// The nodes, in paint order.
    pub fn nodes(&self) -> &[Node<I>] {
        &self.nodes
    }

    /// Where the pen taps, in paint order.
    pub fn holes(&self) -> &[Area] {
        &self.holes
    }

    /// Those of the holes that are controls on the page itself.
    pub fn pads(&self) -> &[Area] {
        &self.pads
    }

    /// The areas that differ between `old` and this scene: where a node
    /// appeared, disappeared, moved, or changed its look.
    pub fn diff(&self, old: &Scene<I>) -> Vec<Area> {
        let before = index(&old.nodes);
        let after = index(&self.nodes);
        let changed = self
            .nodes
            .iter()
            .filter(|n| before.get(&(n.id, n.part)) != Some(n))
            .flat_map(|n| {
                let prior = before
                    .get(&(n.id, n.part))
                    .map(|o| o.area);
                [Some(n.area), prior]
            })
            .flatten();
        let gone = old
            .nodes
            .iter()
            .filter(|n| !after.contains_key(&(n.id, n.part)))
            .map(|n| n.area);
        changed.chain(gone).collect()
    }
}

impl Picture {
    /// A picture of `pixmap`.
    pub fn new(pixmap: Pixmap) -> Self {
        Self(Arc::new(pixmap))
    }

    /// The pixels.
    pub fn pixmap(&self) -> &Pixmap {
        &self.0
    }

    /// The picture shrunk to fit `width` by `height` pixels, centred on
    /// paper.
    pub fn shrunk(&self, width: u32, height: u32) -> Option<Picture> {
        let mut pixmap = Pixmap::new(width, height)?;
        pixmap.fill(Color::WHITE);
        let (w, h) = (self.0.width() as f32, self.0.height() as f32);
        let scale = (width as f32 / w).min(height as f32 / h);
        let dx = (width as f32 - w * scale) / 2.0;
        let dy = (height as f32 - h * scale) / 2.0;
        let paint = PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..PixmapPaint::default()
        };
        let at = Transform::from_row(scale, 0.0, 0.0, scale, dx, dy);
        let source = self.0.as_ref().as_ref();
        pixmap.draw_pixmap(0, 0, source, &paint, at, None);
        Some(Picture::new(pixmap))
    }

    /// The top of the picture, `width` pixels wide and `height` tall, with
    /// its upper corners rounded by `radius`, and clear outside them.
    pub fn top(
        &self,
        (width, height): (u32, u32),
        radius: f32,
    ) -> Option<Picture> {
        let mut pixmap = Pixmap::new(width, height)?;
        let scale = width as f32 / self.0.width() as f32;
        let (wide, tall) = (width as f32, height as f32 + radius);
        let path = rounded(Rect::from_xywh(0.0, 0.0, wide, tall)?, radius)?;
        let mut mask = Mask::new(width, height)?;
        let at = Transform::identity();
        mask.fill_path(&path, FillRule::Winding, true, at);
        let paint = PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..PixmapPaint::default()
        };
        let at = Transform::from_scale(scale, scale);
        let source = self.0.as_ref().as_ref();
        pixmap.fill(Color::WHITE);
        pixmap.draw_pixmap(0, 0, source, &paint, at, None);
        pixmap.apply_mask(&mask);
        Some(Picture::new(pixmap))
    }

    /// This with its corners rounded by `radius`, for a frame whose are, and
    /// clear outside them.
    pub fn rounded(&self, radius: f32) -> Option<Picture> {
        let mut pixmap = Pixmap::clone(&self.0);
        let (wide, tall) = (pixmap.width(), pixmap.height());
        let all = Rect::from_xywh(0.0, 0.0, wide as f32, tall as f32)?;
        let path = rounded(all, radius)?;
        let mut mask = Mask::new(wide, tall)?;
        let at = Transform::identity();
        mask.fill_path(&path, FillRule::Winding, true, at);
        pixmap.apply_mask(&mask);
        Some(Picture::new(pixmap))
    }
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl PartialEq for Plate {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/* Utilities for Scene */

fn index<I: Copy + Eq + Hash>(
    nodes: &[Node<I>],
) -> HashMap<(I, u32), &Node<I>> {
    nodes
        .iter()
        .map(|n| ((n.id, n.part), n))
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    fn fill(color: u8) -> Look {
        Look::Fill { radius: 0.0, color }
    }

    #[test]
    fn a_shrunk_picture_fits_and_keeps_its_ink() {
        let mut pixmap = Pixmap::new(345, 460).unwrap();
        pixmap.fill(Color::BLACK);
        let mini = Picture::new(pixmap)
            .shrunk(72, 96)
            .unwrap();
        let pixels = mini.pixmap();
        assert_eq!((pixels.width(), pixels.height()), (72, 96));
        let middle = pixels.pixel(36, 48).unwrap();
        assert_eq!((middle.red(), middle.alpha()), (0, 255));
    }

    #[test]
    fn a_rounded_picture_is_clear_in_its_corners_alone() {
        let mut pixmap = Pixmap::new(40, 60).unwrap();
        pixmap.fill(Color::BLACK);
        let round = Picture::new(pixmap)
            .rounded(10.0)
            .unwrap();
        let alpha = |(x, y)| {
            round
                .pixmap()
                .pixel(x, y)
                .unwrap()
                .alpha()
        };
        let corners = [(0, 0), (39, 0), (0, 59), (39, 59)];
        assert_eq!(corners.map(alpha), [0; 4]);
        let sides = [(20, 0), (0, 30), (39, 30), (5, 5)];
        assert_eq!(sides.map(alpha), [255; 4]);
    }

    #[test]
    fn the_top_of_a_picture_is_as_wide_as_asked_and_round_above() {
        let mut pixmap = Pixmap::new(40, 60).unwrap();
        pixmap.fill(Color::BLACK);
        let top = Picture::new(pixmap)
            .top((20, 12), 5.0)
            .unwrap();
        let pixels = top.pixmap();
        assert_eq!((pixels.width(), pixels.height()), (20, 12));
        let alpha = |(x, y)| pixels.pixel(x, y).unwrap().alpha();
        let corners = [(0, 0), (19, 0), (0, 11), (19, 11)];
        assert_eq!(corners.map(alpha), [0, 0, 255, 255]);
    }

    #[test]
    fn a_change_deep_in_a_large_widget_is_found() {
        let draw = |last: u8| {
            let mut scene: Scene<u8> = Scene::new();
            (0..300).for_each(|n| {
                let color = if n == 299 { last } else { 0 };
                scene.push(1, Area::sized(n, 0, 1, 1), fill(color));
            });
            scene
        };
        let changed = draw(9).diff(&draw(0));
        assert_eq!(changed, vec![Area::sized(299, 0, 1, 1); 2]);
    }

    #[test]
    fn diff_finds_changed_added_and_removed_nodes() {
        let (a, b, c) = (
            Area::sized(0, 0, 10, 10),
            Area::sized(20, 0, 10, 10),
            Area::sized(40, 0, 10, 10),
        );
        let mut old = Scene::new();
        old.push(1, a, fill(0));
        old.push(2, b, fill(0));
        let mut new = Scene::new();
        new.push(1, a, fill(0));
        new.push(2, b, fill(255));
        new.push(3, c, fill(0));
        assert_eq!(new.diff(&old), vec![b, b, c]);
        assert_eq!(old.diff(&new), vec![b, b, c]);
        assert!(new.diff(&new).is_empty());
    }

    #[test]
    fn hit_prefers_the_latest_target() {
        let mut scene = Scene::new();
        scene.target(1, Area::sized(0, 0, 100, 100));
        scene.target(2, Area::sized(10, 10, 10, 10));
        assert_eq!(scene.hit(Point::new(15, 15)), Some(2));
        assert_eq!(scene.hit(Point::new(50, 50)), Some(1));
        assert_eq!(scene.hit(Point::new(150, 50)), None);
    }
}
