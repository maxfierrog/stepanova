//! # Paint Module
//!
//! Turns damaged areas into strips: blocks of finished pixels for the screen
//! thread to present, each with the refresh class that picks its waveform.
//! The caller stamps content into a strip first, then the scene's nodes are
//! drawn over it with tiny-skia. Lines and what a picture is cut to are drawn
//! the same wherever else pixels show them.

use stepanova_core::geom::Shape;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Raster;
use tiny_skia::BlendMode;
use tiny_skia::FillRule;
use tiny_skia::IntSize;
use tiny_skia::LineCap;
use tiny_skia::LineJoin;
use tiny_skia::Mask;
use tiny_skia::Paint;
use tiny_skia::Path;
use tiny_skia::PathBuilder;
use tiny_skia::Pixmap;
use tiny_skia::PixmapMut;
use tiny_skia::PixmapPaint;
use tiny_skia::Stroke;
use tiny_skia::StrokeDash;
use tiny_skia::Transform;

use std::hash::Hash;

use crate::geom::Area;
use crate::pixels::Pixels;
use crate::pixels::WHITE;
use crate::print::Ink;
use crate::print::Mark;
use crate::print::Printed;
use crate::print::outlined;
use crate::scene::Scene;

/* CONSTANTS */

const OPAQUE: u32 = 0xff00_0000;
const SLACK: i64 = 13;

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

    /// The strip as a picture, if it has any pixels.
    pub fn picture(&self) -> Option<Pixmap> {
        let (w, h) = self.area.size();
        let bytes = self
            .pixels
            .iter()
            .flat_map(|px| {
                let [b, g, r, _] = px.to_le_bytes();
                [r, g, b, u8::MAX]
            })
            .collect();
        Pixmap::from_vec(bytes, IntSize::from_wh(w as u32, h as u32)?)
    }

    /// Draws the nodes of `scene` that meet the strip over its pixels.
    pub fn draw<I: Copy + Eq + Hash>(&mut self, scene: &Scene<I>) {
        let marks: Vec<Printed> = scene
            .nodes()
            .iter()
            .filter(|n| n.area.meets(self.area))
            .filter_map(|n| {
                let (x, y, ..) = n.area.bounds()?;
                let (w, h) = n.area.size();
                let frame = (x as f32, y as f32, w as f32, h as f32);
                Some(outlined(&n.look, frame))
            })
            .flatten()
            .collect();
        if !marks.is_empty() {
            self.lay(|out, at| {
                marks
                    .iter()
                    .for_each(|mark| show(out, mark, at));
            });
        }
    }

    /// Lays what `draw` draws over the strip's pixels: it is given what to
    /// draw on, and where that takes the panel's pixels to.
    pub fn lay(&mut self, draw: impl Fn(&mut PixmapMut, Transform)) {
        let (w, h) = self.area.size();
        let corner = self.area.bounds();
        let pixmap = Pixmap::new(w as u32, h as u32);
        if let Some(((x, y, ..), mut pixmap)) = corner.zip(pixmap) {
            let at = Transform::from_translate(-x as f32, -y as f32);
            draw(&mut pixmap.as_mut(), at);
            over(&mut self.pixels, pixmap.data());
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

/// Draws the line along `path` on `out`, where `at` takes it, in `ink`: how
/// wide it is, and how long its dashes are and the gaps between them.
pub fn line(
    out: &mut PixmapMut,
    path: &Path,
    (width, dash): (f32, Option<[f32; 2]>),
    ink: Ink,
    at: Transform,
) {
    let stroke = Stroke {
        dash: dash.and_then(|dash| StrokeDash::new(dash.to_vec(), 0.0)),
        line_join: LineJoin::Round,
        line_cap: LineCap::Round,
        width,
        ..Stroke::default()
    };
    out.stroke_path(path, &paint(ink), &stroke, at, None);
}

/// The part of a picture of `size` where what `at` takes there of `pixels`,
/// the image of `raster`, shows: that inside `mask`, in the raster's space.
pub fn inside(
    (raster, mask): (&Raster, &Shape),
    pixels: &Pixmap,
    (size, at): ((u32, u32), Transform),
) -> Option<Mask> {
    let part = |at: Sp, of: Sp, count: u32| {
        (at.0 as f64 / of.0.max(1) as f64 * f64::from(count)) as f32
    };
    let mut path = PathBuilder::new();
    mask.corners()
        .into_iter()
        .map(|corner| {
            let x = part(corner.x, raster.width, pixels.width());
            (x, part(corner.y, raster.height, pixels.height()))
        })
        .enumerate()
        .for_each(|(n, (x, y))| match n {
            0 => path.move_to(x, y),
            _ => path.line_to(x, y),
        });
    path.close();
    let path = path.finish()?;
    let mut mask = Mask::new(size.0, size.1)?;
    mask.fill_path(&path, FillRule::Winding, true, at);
    Some(mask)
}

/* Utilities for Strip */

/// Draws `printed`, a mark a look is made of, on `out`, where `at` takes the
/// panel's pixels to.
fn show(out: &mut PixmapMut, printed: &Printed, at: Transform) {
    let at = at.pre_concat(printed.at);
    match &printed.mark {
        Mark::Fill(path, rule, ink) => {
            out.fill_path(path, &paint(*ink), *rule, at, None);
        },
        Mark::Pixels(picture) => {
            let paint = PixmapPaint::default();
            let source = picture.pixmap().as_ref();
            out.draw_pixmap(0, 0, source, &paint, at, None);
        },
        Mark::Plate(drawing, again) => drawing.paint(out, at, *again),
        Mark::Line(path, width, ink) => line(out, path, *width, *ink, at),
        Mark::Raster(..)
        | Mark::Words(..)
        | Mark::Part(_)
        | Mark::Page(_)
        | Mark::Lead(_)
        | Mark::Said(_) => {},
    }
}

/// What draws in `ink`.
fn paint(ink: Ink) -> Paint<'static> {
    let [b, g, r, _] = ink.rgb.to_le_bytes();
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, u8::MAX);
    if ink.under {
        paint.blend_mode = BlendMode::Darken;
    }
    paint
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
    use crate::scene::Look;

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
