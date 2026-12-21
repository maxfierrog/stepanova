//! # Ink Module
//!
//! Pictures of what a turn holds, for the agent to read: handwriting is
//! sent as an image, never transcribed. Strokes are drawn black on white,
//! each segment as wide as its spots' pressure makes it, and images are
//! laid where they sit; the picture is cut to what it shows, with a
//! margin, at about a hundred dots per inch, its long side never past what
//! the model reads well.

use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use tiny_skia::Color;
use tiny_skia::FilterQuality;
use tiny_skia::LineCap;
use tiny_skia::Paint;
use tiny_skia::PathBuilder;
use tiny_skia::Pixmap;
use tiny_skia::PixmapPaint;
use tiny_skia::Stroke;
use tiny_skia::Transform;

/* CONSTANTS */

/// Pixels per point: about 108 dots per inch.
const DENSITY: f64 = 1.5;
/// The longest side a picture has, in pixels.
const LONGEST: f64 = 1568.0;
/// The blank around what a picture shows, in pixels.
const MARGIN: f64 = 16.0;
/// Scaled points per point.
const POINT: f64 = 65_536.0;

/* TYPE ALIASES */

/// A spot of a stroke, in a picture's space, with the width it is drawn
/// at there.
pub type Dab = (Point, Sp);

/* ENUMERATIONS */

/// Something a picture shows, in its space.
pub enum Mark {
    /// An image.
    Image {
        /// Its pixels, decoded.
        pixels: Pixmap,
        /// Where it is laid.
        area: Rect,
    },
    /// A stroke: its spots, each with the width it is drawn at there.
    Ink(Vec<Dab>),
}

/* IMPLEMENTATIONS */

/// A PNG of `marks`, or nothing if they show nothing.
pub fn picture(marks: &[Mark]) -> Option<Vec<u8>> {
    let bounds = marks
        .iter()
        .filter_map(bounds)
        .reduce(Rect::join)?;
    let wide = (bounds.max.x.0 - bounds.min.x.0) as f64 / POINT;
    let tall = (bounds.max.y.0 - bounds.min.y.0) as f64 / POINT;
    let scale = DENSITY.min((LONGEST - 2.0 * MARGIN) / wide.max(tall).max(1.0));
    let size = |extent: f64| (extent * scale + 2.0 * MARGIN).ceil() as u32;
    let mut out = Pixmap::new(size(wide), size(tall))?;
    out.fill(Color::WHITE);
    let at = |p: Point| {
        let x = (p.x.0 - bounds.min.x.0) as f64 / POINT * scale + MARGIN;
        let y = (p.y.0 - bounds.min.y.0) as f64 / POINT * scale + MARGIN;
        (x as f32, y as f32)
    };
    marks
        .iter()
        .for_each(|mark| match mark {
            Mark::Image { pixels, area } => {
                let (x0, y0) = at(area.min);
                let (x1, y1) = at(area.max);
                let sx = (x1 - x0) / pixels.width().max(1) as f32;
                let sy = (y1 - y0) / pixels.height().max(1) as f32;
                let place =
                    Transform::from_scale(sx, sy).post_translate(x0, y0);
                let paint = PixmapPaint {
                    quality: FilterQuality::Bilinear,
                    ..PixmapPaint::default()
                };
                out.draw_pixmap(0, 0, pixels.as_ref(), &paint, place, None);
            },
            Mark::Ink(spots) => ink(&mut out, spots, &at, scale),
        });
    out.encode_png().ok()
}

/// Draws `spots` on `out`, mapped by `at`, `scale` pixels to the point.
fn ink(
    out: &mut Pixmap,
    spots: &[Dab],
    at: &dyn Fn(Point) -> (f32, f32),
    scale: f64,
) {
    let mut paint = Paint::default();
    paint.set_color(Color::BLACK);
    paint.anti_alias = true;
    let pairs: Vec<(&Dab, &Dab)> = match spots {
        [only] => vec![(only, only)],
        _ => spots
            .windows(2)
            .map(|pair| (&pair[0], &pair[1]))
            .collect(),
    };
    pairs
        .into_iter()
        .for_each(|((a, wa), (b, wb))| {
            let ((x0, y0), (x1, y1)) = (at(*a), at(*b));
            let mut path = PathBuilder::new();
            path.move_to(x0, y0);
            path.line_to(x1 + 0.01, y1);
            let width = (wa.0 + wb.0) as f64 / 2.0 / POINT * scale;
            let stroke = Stroke {
                width: width.max(1.0) as f32,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            if let Some(path) = path.finish() {
                out.stroke_path(
                    &path,
                    &paint,
                    &stroke,
                    Transform::identity(),
                    None,
                );
            }
        });
}

/// What `mark` covers, its strokes' widths included.
fn bounds(mark: &Mark) -> Option<Rect> {
    match mark {
        Mark::Image { area, .. } => Some(*area),
        Mark::Ink(spots) => spots
            .iter()
            .map(|(at, width)| {
                let half = Sp(width.0 / 2 + 1);
                Rect {
                    min: Point::new(Sp(at.x.0 - half.0), Sp(at.y.0 - half.0)),
                    max: Point::new(Sp(at.x.0 + half.0), Sp(at.y.0 + half.0)),
                }
            })
            .reduce(Rect::join),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn pt(x: i64, y: i64) -> Point {
        Point::new(Sp(x * 65_536), Sp(y * 65_536))
    }

    #[test]
    fn ink_is_drawn_black_on_white_cut_to_what_it_shows() {
        let width = Sp(4 * 65_536);
        let stroke =
            Mark::Ink(vec![(pt(100, 100), width), (pt(300, 200), width)]);
        let png = picture(&[stroke]).unwrap();
        let pixels = Pixmap::decode_png(&png).unwrap();
        let expect = |extent: f64| (extent * DENSITY + 2.0 * MARGIN) as u32;
        assert!(
            pixels
                .width()
                .abs_diff(expect(204.0))
                <= 1,
            "{}",
            pixels.width()
        );
        assert!(
            pixels
                .height()
                .abs_diff(expect(104.0))
                <= 1
        );
        let dark = pixels
            .pixels()
            .iter()
            .filter(|p| p.red() < 64)
            .count();
        assert!(dark > 300, "{dark} dark pixels");
        assert!(picture(&[]).is_none(), "nothing to show");
    }

    #[test]
    fn a_large_picture_keeps_its_long_side_within_bounds() {
        let width = Sp(65_536);
        let stroke = Mark::Ink(vec![(pt(0, 0), width), (pt(5000, 100), width)]);
        let pixels = Pixmap::decode_png(&picture(&[stroke]).unwrap()).unwrap();
        assert!(pixels.width() as f64 <= LONGEST + 1.0);
    }
}
