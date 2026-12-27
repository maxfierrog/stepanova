//! # Sides Module
//!
//! What is beside a picture of another shape than its frame, as a narrow cover
//! in a thumbnail: the picture goes on there, in the colors it has along its
//! edge, so softened that only how they change along it is left.

use std::ops::Range;

use stepanova_ui::geom::Area;
use tiny_skia::Pixmap;
use tiny_skia::PremultipliedColorU8;

/* CONSTANTS */

/// Which part of a picture its edge is, across it: the outermost is left out,
/// as it is often worn, or a line around it.
const EDGE: (f32, f32) = (0.01, 0.04);
/// How many times as long as an edge is what each color along it is softened
/// over, and how often that is done.
const SOFT: usize = 16;
const TIMES: usize = 3;
/// How bright paper is at least, and how much of the edge of a picture on it
/// is not.
const PAPER: f32 = 235.0;
const SOLID: f32 = 0.9;
/// How much of a page a picture on it may leave free above and below it, or
/// on both sides of it, to be all there is on the page.
const FREE: f32 = 0.02;

/* TYPE ALIASES */

/// How much red, green and blue there is.
type Color = [f32; 3];

/* STRUCTURES */

/// One side of a picture: the lines `along` its edge, where on each of them
/// the edge is, and the gap beside it. The lines are rows if it is `upright`,
/// and else columns.
struct Side {
    along: Range<i32>,
    edge: Range<i32>,
    gap: Range<i32>,
    upright: bool,
}

/* IMPLEMENTATIONS */

/// Has the picture within `inner` of `pixmap` go on to all sides of it.
pub(crate) fn extend(pixmap: &mut Pixmap, inner: Area) {
    let (wide, tall) = (pixmap.width() as i32, pixmap.height() as i32);
    let Some((_, y0, _, y1)) = inner.bounds() else {
        return;
    };
    let frame = Area::sized(0, 0, wide, tall);
    [inner, Area::new(0, y0, wide - 1, y1)]
        .into_iter()
        .flat_map(|inner| sides(frame, inner))
        .for_each(|side| side.fill(pixmap));
}

/// Where the picture is that is all there is on the page within `page` of
/// `pixmap`, as high as that or as wide, but not both; nothing if there is
/// none, as on a page of text.
pub(crate) fn plate(pixmap: &Pixmap, page: Area) -> Option<Area> {
    let (left, top, right, bottom) = page.bounds()?;
    let clear = |pixel: &PremultipliedColorU8| !pixel.is_opaque();
    if pixmap.pixels().iter().any(clear) {
        return None;
    }
    let inked = |x, y| least(color(pixmap, (x, y))) < PAPER;
    let column = |x: &i32| (top..=bottom).any(|y| inked(*x, y));
    let x0 = (left..=right).find(column)?;
    let x1 = (x0..=right).rev().find(column)?;
    let row = |y: &i32| (x0..=x1).any(|x| inked(x, *y));
    let y0 = (top..=bottom).find(row)?;
    let y1 = (y0..=bottom).rev().find(row)?;
    let (wide, tall) = page.size();
    let fills = |from: i32, to: i32, whole: i32| {
        (to - from + 1) as f32 >= (1.0 - FREE) * whole as f32
    };
    let (across, down) = (fills(x0, x1, wide), fills(y0, y1, tall));
    let sides = sides(page, Area::new(x0, y0, x1, y1));
    let solid = sides
        .iter()
        .all(|side| side.solid(pixmap));
    let blurred = |side: &Side| i32::from(!side.gap.is_empty());
    let [l, r, t, b] = sides.each_ref().map(blurred);
    (across != down && solid).then(|| Area::new(x0 + l, y0 + t, x1 - r, y1 - b))
}

impl Side {
    /// The colors along its edge.
    fn colors(&self, pixmap: &Pixmap) -> Vec<Color> {
        self.along
            .clone()
            .map(|line| {
                let edge = self.edge.clone();
                mean(edge.map(|at| color(pixmap, self.at(line, at))))
            })
            .collect()
    }

    /// Whether a picture on paper ends there, rather than words, or nothing.
    fn solid(&self, pixmap: &Pixmap) -> bool {
        let colors = self.colors(pixmap);
        let inked = colors
            .iter()
            .filter(|color| least(**color) < PAPER)
            .count();
        self.gap.is_empty() || inked as f32 >= SOLID * colors.len() as f32
    }

    /// Fills its gap with the colors along its edge.
    fn fill(&self, pixmap: &mut Pixmap) {
        if self.gap.is_empty() {
            return;
        }
        let sharp = self.colors(pixmap);
        let wide = pixmap.width();
        let pixels = pixmap.pixels_mut();
        (0..TIMES)
            .fold(sharp, |colors, _| softened(&colors))
            .into_iter()
            .zip(self.along.clone())
            .flat_map(|(color, line)| {
                let gap = self.gap.clone();
                gap.map(move |at| (color, self.at(line, at)))
            })
            .for_each(|(color, (x, y))| {
                let [r, g, b] = color.map(|part| part.round() as u8);
                let color = PremultipliedColorU8::from_rgba(r, g, b, 255);
                let at = y as usize * wide as usize + x as usize;
                if let Some((pixel, color)) = pixels.get_mut(at).zip(color) {
                    *pixel = color;
                }
            });
    }

    /// The pixel at `at` on `line`.
    fn at(&self, line: i32, at: i32) -> (i32, i32) {
        match self.upright {
            false => (line, at),
            true => (at, line),
        }
    }
}

/// The left, right, upper and lower side of a picture within `inner` of
/// `frame`.
fn sides(frame: Area, inner: Area) -> [Side; 4] {
    let bounds = |area: Area| area.bounds().unwrap_or_default();
    let (left, top, right, bottom) = bounds(frame);
    let (x0, y0, x1, y1) = bounds(inner);
    let (wide, tall) = inner.size();
    let part = |long: i32| {
        let from = (EDGE.0 * long as f32) as i32;
        (
            from,
            (from + 1).max((EDGE.1 * long as f32) as i32),
        )
    };
    let side = |upright, edge, gap| Side {
        along: if upright { y0..y1 + 1 } else { x0..x1 + 1 },
        edge,
        gap,
        upright,
    };
    let ((a, b), (c, d)) = (part(wide), part(tall));
    [
        side(true, x0 + a..x0 + b, left..x0),
        side(true, x1 + 1 - b..x1 + 1 - a, x1 + 1..right + 1),
        side(false, y0 + c..y0 + d, top..y0),
        side(false, y1 + 1 - d..y1 + 1 - c, y1 + 1..bottom + 1),
    ]
}

/// The color of `pixmap` at (`x`, `y`): black outside it.
fn color(pixmap: &Pixmap, (x, y): (i32, i32)) -> Color {
    pixmap
        .pixel(x as u32, y as u32)
        .map(|pixel| [pixel.red(), pixel.green(), pixel.blue()])
        .unwrap_or_default()
        .map(f32::from)
}

/// The least there is of red, green or blue in `color`.
fn least(color: Color) -> f32 {
    color
        .into_iter()
        .fold(255.0, f32::min)
}

/// `colors`, each as those around it are, taken together.
fn softened(colors: &[Color]) -> Vec<Color> {
    let far = colors.len() / SOFT / 2 + 1;
    (0..colors.len())
        .map(|n| {
            let to = (n + far + 1).min(colors.len());
            let near = &colors[n.saturating_sub(far)..to];
            mean(near.iter().copied())
        })
        .collect()
}

/// What `colors` are together.
fn mean(colors: impl Iterator<Item = Color>) -> Color {
    let (sum, count) =
        colors.fold(([0.0; 3], 0.0), |([r, g, b], count), color| {
            let sum = [r + color[0], g + color[1], b + color[2]];
            (sum, count + 1.0)
        });
    sum.map(|part| part / f32::max(count, 1.0))
}

#[cfg(test)]
mod test {
    use super::*;

    /// A page 100 pixels wide and 140 high, each of its pixels as `drawn`
    /// says, and all of it.
    fn page(drawn: impl Fn(i32, i32) -> [u8; 3]) -> (Pixmap, Area) {
        let mut pixmap = Pixmap::new(100, 140).unwrap();
        pixmap
            .pixels_mut()
            .iter_mut()
            .zip(0..)
            .for_each(|(pixel, n)| {
                let [r, g, b] = drawn(n % 100, n / 100);
                let color = PremultipliedColorU8::from_rgba(r, g, b, 255);
                *pixel = color.unwrap();
            });
        (pixmap, Area::sized(0, 0, 100, 140))
    }

    #[test]
    fn a_picture_goes_on_beside_it_as_it_changes_along_its_edge() {
        let sky = |x: i32, y: i32| match (20..80).contains(&x) {
            true if y < 70 => [40, 90, 200],
            true => [30, 120, 40],
            false => [255; 3],
        };
        let (mut pixmap, all) = page(sky);
        let inner = plate(&pixmap, all).unwrap();
        extend(&mut pixmap, inner);
        [0, 19, 50, 80, 99]
            .into_iter()
            .for_each(|x| {
                assert_eq!(color(&pixmap, (x, 3)), [40.0, 90.0, 200.0], "{x}");
                assert_eq!(
                    color(&pixmap, (x, 136)),
                    [30.0, 120.0, 40.0],
                    "{x}"
                );
            });
        let [red, _, blue] = color(&pixmap, (4, 70));
        assert!((31.0..40.0).contains(&red) && (60.0..180.0).contains(&blue));
    }

    #[test]
    fn only_a_picture_that_is_all_there_is_on_a_page_goes_on() {
        let text = |x: i32, y: i32| match (10..90).contains(&x) && y % 9 < 3 {
            false => [255; 3],
            true => [0; 3],
        };
        let stamp = |x: i32, y: i32| match (30..70).contains(&x) {
            true if (40..90).contains(&y) => [200, 0, 0],
            _ => [255; 3],
        };
        let (written, all) = page(text);
        assert_eq!(plate(&written, all), None);
        assert_eq!(plate(&page(stamp).0, all), None);
        assert_eq!(plate(&page(|_, _| [255; 3]).0, all), None);
        assert_eq!(plate(&page(|_, _| [9; 3]).0, all), None, "no gap");
        assert_eq!(plate(&Pixmap::new(100, 140).unwrap(), all), None);
    }

    #[test]
    fn all_beside_a_picture_is_filled_wherever_it_is() {
        let places = [0, 1, 37, 99]
            .into_iter()
            .flat_map(|x| {
                [0, 2, 71, 139]
                    .into_iter()
                    .flat_map(move |y| {
                        [(1, 1), (30, 140), (100, 9), (61, 50)]
                            .map(|size| (x, y, size))
                    })
            });
        places.for_each(|(x, y, (wide, tall))| {
            let inner = Area::sized(x, y, wide.min(100 - x), tall.min(140 - y));
            let (x1, y1) = (x + inner.size().0, y + inner.size().1);
            let (mut pixmap, _) = page(|at, down| {
                match (x..x1).contains(&at) && (y..y1).contains(&down) {
                    true => [70, 80, 90],
                    false => [255; 3],
                }
            });
            extend(&mut pixmap, inner);
            let same = |pixel: &PremultipliedColorU8| {
                (pixel.red(), pixel.green(), pixel.blue()) == (70, 80, 90)
            };
            assert!(pixmap.pixels().iter().all(same), "{inner:?}");
        });
    }
}
