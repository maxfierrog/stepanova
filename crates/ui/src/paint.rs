//! # Paint Module
//!
//! Turns damaged areas into strips: blocks of finished pixels for the screen
//! thread to present, each with the refresh class that picks its waveform.
//! The caller stamps content into a strip first, then the scene's nodes are
//! drawn over it with tiny-skia.

use stepanova_core::backdrop::Again;
use tiny_skia::Color;
use tiny_skia::FillRule;
use tiny_skia::LineCap;
use tiny_skia::LineJoin;
use tiny_skia::Paint;
use tiny_skia::Path;
use tiny_skia::PathBuilder;
use tiny_skia::Pixmap;
use tiny_skia::PixmapMut;
use tiny_skia::PixmapPaint;
use tiny_skia::Rect;
use tiny_skia::Stroke;
use tiny_skia::StrokeDash;
use tiny_skia::Transform;

use std::hash::Hash;

use crate::geom::Area;
use crate::icon::Icon;
use crate::icon::Part;
use crate::pixels::Pixels;
use crate::pixels::WHITE;
use crate::scene::Align;
use crate::scene::Look;
use crate::scene::Node;
use crate::scene::Picture;
use crate::scene::Scene;
use crate::text::Line;
use crate::token::PAPER;
use crate::token::Type;

/* CONSTANTS */

/// How long the dashes of a dashed ring are, and the gaps between.
pub(crate) const DASH: [f32; 2] = [10.0, 10.0];
const OPAQUE: u32 = 0xff00_0000;
const KAPPA: f32 = 0.447_715;
const SLACK: i64 = 13;
const ELLIPSIS: char = '…';

/* ENUMERATIONS */

/// Why an area is being refreshed, from the least to the most demanding.
/// The screen maps it, with whether the pixels are pure black and white, to
/// a waveform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// Content marks: ink erased, undone, or redone.
    Mark,
    /// Interface chrome.
    Ui,
    /// A whole new page.
    Page,
}

/* API STRUCTURES */

/// Finished pixels for an area, row by row.
pub struct Strip {
    /// The pixels, a row after another.
    pub pixels: Vec<u32>,
    /// How the panel is to show them.
    pub class: Class,
    /// What part of the screen they are of.
    pub area: Area,
}

/* STRUCTURES */

struct Layer {
    base: Transform,
    pixmap: Pixmap,
}

/* IMPLEMENTATIONS */

impl Strip {
    /// A white strip for `area`.
    pub fn new(area: Area, class: Class) -> Self {
        Self {
            pixels: vec![WHITE; area.pixels() as usize],
            class,
            area,
        }
    }

    /// The strip's pixels, for stamping content.
    pub fn pixels(&mut self) -> Pixels<'_> {
        let (w, _) = self.area.size();
        Pixels::new(&mut self.pixels, w as usize, self.area)
    }

    /// Draws the nodes of `scene` that meet the strip over its pixels.
    pub fn draw<I: Copy + Eq + Hash>(&mut self, scene: &Scene<I>) {
        let nodes: Vec<&Node<I>> = scene
            .nodes()
            .iter()
            .filter(|n| n.area.meets(self.area))
            .collect();
        let Some(mut layer) =
            Layer::new(self.area).filter(|_| !nodes.is_empty())
        else {
            return;
        };
        nodes
            .iter()
            .filter_map(|n| rect(n.area).map(|at| (&n.look, at)))
            .for_each(|(look, at)| layer.draw(look, at));
        over(&mut self.pixels, layer.pixmap.data());
    }

    /// Lays what `draw` draws over the strip's pixels: it is given what to
    /// draw on, and where that takes the panel's pixels to.
    pub fn lay(&mut self, draw: impl Fn(&mut PixmapMut, Transform)) {
        if let Some(mut layer) = Layer::new(self.area) {
            draw(&mut layer.pixmap.as_mut(), layer.base);
            over(&mut self.pixels, layer.pixmap.data());
        }
    }
}

/// Merges damaged areas that overlap, or whose union is at most 30 % larger
/// than the two apart, keeping the more demanding class.
pub fn merge(mut damage: Vec<(Area, Class)>) -> Vec<(Area, Class)> {
    damage.retain(|(area, _)| !area.empty());
    while let Some((i, j)) = pair(&damage) {
        let (b, cb) = damage.swap_remove(j);
        let (a, ca) = damage[i];
        damage[i] = (a.join(b), ca.max(cb));
    }
    damage
}

/* Utilities for Strip */

impl Line {
    /// Where its pen starts, set in the middle of the height of `at` and to
    /// the side of it that `align` says.
    pub(crate) fn within(&self, align: Align, at: Rect) -> (f32, f32) {
        let height = self.ascent - self.descent;
        let x = match align {
            Align::Center => at.left() + (at.width() - self.width) / 2.0,
            Align::Start => at.left(),
            Align::End => at.right() - self.width,
        };
        let y = at.top() + (at.height() - height) / 2.0 + self.ascent;
        (x, y)
    }
}

impl Layer {
    fn new(area: Area) -> Option<Self> {
        let (x0, y0, _, _) = area.bounds()?;
        let (w, h) = area.size();
        let pixmap = Pixmap::new(w as u32, h as u32)?;
        let base = Transform::from_translate(-x0 as f32, -y0 as f32);
        Some(Self { pixmap, base })
    }

    fn draw(&mut self, look: &Look, at: Rect) {
        match look {
            Look::Label {
                text,
                align,
                kind,
                color,
            } => self.label(text, *kind, *align, *color, at),
            Look::Ring {
                radius,
                width,
                color,
            } => self.ring(at, (*radius, *width), *color, None),
            Look::Dashes {
                radius,
                width,
                color,
            } => {
                let dash = StrokeDash::new(DASH.to_vec(), 0.0);
                self.ring(at, (*radius, *width), *color, dash);
            },
            Look::Fill { radius, color } => {
                self.fill(rounded(at, *radius), *color, self.base)
            },
            Look::Icon { icon, color } => self.icon(*icon, *color, at),
            Look::Disc { color } => self.disc(at, grey(*color)),
            Look::Swatch { rgb } => self.disc(at, *rgb),
            Look::Image(picture) => self.image(picture, at),
            Look::Plate { plate, scale } => {
                let at = self.placed(at, *scale);
                let mut out = self.pixmap.as_mut();
                plate
                    .0
                    .paint(&mut out, at, Again::Never);
            },
            Look::Path { path, scale, color } => {
                let at = self.placed(at, *scale);
                let paint = paint(*color);
                self.pixmap.fill_path(
                    path,
                    &paint,
                    FillRule::Winding,
                    at,
                    None,
                );
            },
        }
    }

    /// Where what is `scale` times its size is painted, from the corner of
    /// `at`.
    fn placed(&self, at: Rect, scale: f32) -> Transform {
        self.base
            .pre_translate(at.x(), at.y())
            .pre_scale(scale, scale)
    }

    fn ring(
        &mut self,
        at: Rect,
        (radius, width): (f32, f32),
        color: u8,
        dash: Option<StrokeDash>,
    ) {
        let half = width / 2.0;
        let inner = Rect::from_ltrb(
            at.left() + half,
            at.top() + half,
            at.right() - half,
            at.bottom() - half,
        );
        let path = inner.and_then(|r| rounded(r, radius - half));
        self.stroke(path, color, (width, dash), self.base);
    }

    fn icon(&mut self, icon: Icon, color: u8, at: Rect) {
        let scale = at.width() / icon.view();
        let at = self
            .base
            .pre_translate(at.left(), at.top())
            .pre_scale(scale, scale);
        let width = match icon.scales() {
            true => icon.width(),
            false => icon.width() / scale,
        };
        icon.paths()
            .into_iter()
            .for_each(|(path, part)| {
                match part {
                    Part::Solid => self.fill(Some(path.clone()), color, at),
                    Part::Blank => self.fill(Some(path.clone()), PAPER, at),
                    Part::Line => {},
                }
                self.stroke(Some(path), color, (width, None), at);
            });
    }

    fn label(
        &mut self,
        text: &str,
        kind: Type,
        align: Align,
        color: u8,
        at: Rect,
    ) {
        let line = fit(text, kind, at.width());
        let (x, y) = line.within(align, at);
        let at = self.base.pre_translate(x, y);
        self.fill(line.path, color, at);
    }

    fn image(&mut self, picture: &Picture, at: Rect) {
        let (x, y) = (at.left() as i32, at.top() as i32);
        let paint = PixmapPaint::default();
        let source = picture.pixmap().as_ref();
        self.pixmap
            .draw_pixmap(x, y, source, &paint, self.base, None);
    }

    fn disc(&mut self, at: Rect, rgb: u32) {
        let mut builder = PathBuilder::new();
        let (cx, cy) = (
            at.left() + at.width() / 2.0,
            at.top() + at.height() / 2.0,
        );
        builder.push_circle(cx, cy, at.width().min(at.height()) / 2.0);
        let Some(path) = builder.finish() else {
            return;
        };
        let [b, g, r, _] = rgb.to_le_bytes();
        let mut paint = paint(0);
        paint.set_color(Color::from_rgba8(r, g, b, 255));
        self.pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            self.base,
            None,
        );
    }

    fn fill(&mut self, path: Option<Path>, color: u8, at: Transform) {
        let Some(path) = path else {
            return;
        };
        let paint = paint(color);
        self.pixmap
            .fill_path(&path, &paint, FillRule::Winding, at, None);
    }

    fn stroke(
        &mut self,
        path: Option<Path>,
        color: u8,
        (width, dash): (f32, Option<StrokeDash>),
        at: Transform,
    ) {
        let Some(path) = path else {
            return;
        };
        let stroke = Stroke {
            line_join: LineJoin::Round,
            line_cap: LineCap::Round,
            width,
            dash,
            ..Stroke::default()
        };
        self.pixmap
            .stroke_path(&path, &paint(color), &stroke, at, None);
    }
}

fn grey(level: u8) -> u32 {
    OPAQUE | (u32::from(level) * 0x0001_0101)
}

/// `text` as one line, cut short with an ellipsis to fit `width`: the
/// longest cut that fits is found by bisection, so a long title is shaped
/// a handful of times, not once per character.
pub(crate) fn fit(text: &str, kind: Type, width: f32) -> Line {
    let whole = Line::set(kind.face, text, kind.size, kind.weight);
    if whole.width <= width {
        return whole;
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |n: usize| {
        let kept: String = chars[..n].iter().collect();
        let cut = format!("{}{ELLIPSIS}", kept.trim_end());
        Line::set(kind.face, &cut, kind.size, kind.weight)
    };
    let lengths: Vec<usize> = (0..chars.len()).collect();
    let fits = lengths.partition_point(|n| cut(*n).width <= width);
    cut(fits.saturating_sub(1))
}

fn paint(grey: u8) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(grey, grey, grey, 255));
    paint.anti_alias = true;
    paint
}

fn rect(area: Area) -> Option<Rect> {
    let (x0, y0, x1, y1) = area.bounds()?;
    let (l, t) = (x0 as f32, y0 as f32);
    Rect::from_ltrb(l, t, (x1 + 1) as f32, (y1 + 1) as f32)
}

/// The outline of `at` with its corners rounded, as far as it has room.
pub(crate) fn rounded(at: Rect, radius: f32) -> Option<Path> {
    let r = radius
        .min(at.width() / 2.0)
        .min(at.height() / 2.0);
    if r <= 0.0 {
        return Some(PathBuilder::from_rect(at));
    }
    let (l, t, rr, b) = (at.left(), at.top(), at.right(), at.bottom());
    let k = r * KAPPA;
    let mut p = PathBuilder::new();
    p.move_to(l + r, t);
    p.line_to(rr - r, t);
    p.cubic_to(rr - k, t, rr, t + k, rr, t + r);
    p.line_to(rr, b - r);
    p.cubic_to(rr, b - k, rr - k, b, rr - r, b);
    p.line_to(l + r, b);
    p.cubic_to(l + k, b, l, b - k, l, b - r);
    p.line_to(l, t + r);
    p.cubic_to(l, t + k, l + k, t, l + r, t);
    p.close();
    p.finish()
}

fn over(dst: &mut [u32], src: &[u8]) {
    dst.iter_mut()
        .zip(src.as_chunks::<4>().0)
        .filter(|(_, s)| s[3] > 0)
        .for_each(|(d, s)| *d = blend(*d, s));
}

fn blend(dst: u32, src: &[u8; 4]) -> u32 {
    let keep = 255 - u32::from(src[3]);
    let mix = |value: u8, shift: u32| {
        let below = (dst >> shift) & 0xff;
        (u32::from(value) + below * keep / 255) << shift
    };
    OPAQUE | mix(src[0], 16) | mix(src[1], 8) | mix(src[2], 0)
}

fn pair(damage: &[(Area, Class)]) -> Option<(usize, usize)> {
    let n = damage.len();
    (0..n)
        .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
        .find(|&(i, j)| close(damage[i].0, damage[j].0))
}

fn close(a: Area, b: Area) -> bool {
    let apart = a.pixels() + b.pixels();
    a.meets(b) || a.join(b).pixels() * 10 <= apart * SLACK
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::pixels::BLACK;
    use crate::token::BODY;

    #[test]
    fn long_text_is_cut_to_the_longest_prefix_that_fits() {
        let text = "Lebesgue measure and integration, a long title";
        let width =
            Line::new("Lebesgue measure…", BODY.size, BODY.weight).width;
        assert!((fit(text, BODY, width).width - width).abs() < 0.01);
        assert!(
            fit(text, BODY, 1.0).width
                <= Line::new("…", BODY.size, BODY.weight).width
        );
    }

    #[test]
    fn merge_joins_overlaps_and_keeps_far_areas_apart() {
        let near = Area::sized(0, 0, 10, 10);
        let touching = Area::sized(5, 5, 10, 10);
        let far = Area::sized(500, 500, 10, 10);
        let out = merge(vec![
            (near, Class::Mark),
            (far, Class::Ui),
            (touching, Class::Ui),
        ]);
        assert_eq!(out.len(), 2);
        assert!(out.contains(&(near.join(touching), Class::Ui)));
        assert!(out.contains(&(far, Class::Ui)));
    }

    #[test]
    fn nodes_draw_over_stamped_pixels() {
        let area = Area::sized(0, 0, 20, 20);
        let mut strip = Strip::new(area, Class::Ui);
        strip.pixels().fill(area, BLACK);
        let mut scene = Scene::new();
        let look = Look::Fill {
            radius: 0.0,
            color: 255,
        };
        scene.push(0, Area::sized(5, 5, 10, 10), look);
        strip.draw(&scene);
        assert_eq!(strip.pixels[0], BLACK);
        assert_eq!(strip.pixels[10 * 20 + 10], WHITE);
    }
}
