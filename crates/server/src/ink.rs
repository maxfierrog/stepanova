//! # Ink Module
//!
//! Pictures of what a turn holds, for the agent to read: handwriting is sent
//! as an image, never transcribed. Strokes are drawn on white in their
//! colours, each segment as wide as its spots' pressure makes it, over
//! highlights, over images laid where they sit; the picture is cut to what it
//! shows, with a margin, at about a hundred dots per inch, its width never
//! past what the model reads well. A taller picture is cut into pages that
//! high, top first, so every turn reaches the model at the same density.

use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Paint;
use tiny_skia::BlendMode;
use tiny_skia::Color;
use tiny_skia::FillRule;
use tiny_skia::FilterQuality;
use tiny_skia::LineCap;
use tiny_skia::Mask;
use tiny_skia::Paint as Fill;
use tiny_skia::PathBuilder;
use tiny_skia::Pixmap;
use tiny_skia::PixmapPaint;
use tiny_skia::Stroke;
use tiny_skia::Transform;

/* CONSTANTS */

/// Pixels per point: about 108 dots per inch.
const DENSITY: f64 = 1.5;
/// The longest side a picture, or a page of one, has, in pixels.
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
        /// What shows of it: inside this polygon, if any.
        mask: Option<Vec<Point>>,
        /// Its pixels, decoded.
        pixels: Pixmap,
        /// Where it is laid.
        area: Rect,
    },
    /// A stroke: its spots, each with the width it is drawn at there, and
    /// what it lays down.
    Ink(Vec<Dab>, Paint),
}

/* IMPLEMENTATIONS */

/// PNGs of `marks`, a page each, top first; none if they show nothing.
pub fn pictures(marks: &[Mark]) -> Vec<Vec<u8>> {
    let Some(bounds) = marks
        .iter()
        .filter_map(bounds)
        .reduce(Rect::join)
    else {
        return Vec::new();
    };
    let wide = (bounds.max.x.0 - bounds.min.x.0) as f64 / POINT;
    let tall = (bounds.max.y.0 - bounds.min.y.0) as f64 / POINT;
    let scale = DENSITY.min((LONGEST - 2.0 * MARGIN) / wide.max(1.0));
    let size = |extent: f64| (extent * scale + 2.0 * MARGIN).ceil() as u32;
    let (width, height) = (size(wide), size(tall));
    let page = LONGEST as u32;
    (0..height.div_ceil(page))
        .filter_map(|n| {
            let top = n * page;
            let rows = page.min(height - top);
            page_of(marks, (bounds, scale), (width, rows), top)
        })
        .collect()
}

/// The PNG of the page of `marks` `top` pixels down the picture, `size`
/// pixels wide and tall, the picture showing `bounds` at `scale` pixels to
/// the point.
fn page_of(
    marks: &[Mark],
    (bounds, scale): (Rect, f64),
    (width, rows): (u32, u32),
    top: u32,
) -> Option<Vec<u8>> {
    let mut out = Pixmap::new(width, rows)?;
    out.fill(Color::WHITE);
    let at = |p: Point| {
        let x = (p.x.0 - bounds.min.x.0) as f64 / POINT * scale + MARGIN;
        let y = (p.y.0 - bounds.min.y.0) as f64 / POINT * scale + MARGIN;
        (x as f32, y as f32 - top as f32)
    };
    let mut layers: Vec<&Mark> = marks.iter().collect();
    layers.sort_by_key(|mark| match mark {
        Mark::Ink(_, paint) if paint.under() => 1,
        Mark::Image { .. } => 0,
        Mark::Ink(..) => 2,
    });
    layers
        .into_iter()
        .for_each(|mark| match mark {
            Mark::Image { pixels, area, mask } => {
                let clip = mask
                    .as_deref()
                    .and_then(|points| clip(points, &at, &out));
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
                let clip = clip.as_ref();
                out.draw_pixmap(0, 0, pixels.as_ref(), &paint, place, clip);
            },
            Mark::Ink(spots, paint) => {
                ink(&mut out, (spots, *paint), &at, scale);
            },
        });
    out.encode_png().ok()
}

/// The mask letting through the inside of the polygon through `points`,
/// mapped by `at`, over `out`.
fn clip(
    points: &[Point],
    at: &dyn Fn(Point) -> (f32, f32),
    out: &Pixmap,
) -> Option<Mask> {
    let mut path = PathBuilder::new();
    points
        .iter()
        .enumerate()
        .for_each(|(n, point)| {
            let (x, y) = at(*point);
            if n == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        });
    path.close();
    let path = path.finish()?;
    let mut mask = Mask::new(out.width(), out.height())?;
    mask.fill_path(
        &path,
        FillRule::Winding,
        true,
        Transform::identity(),
    );
    Some(mask)
}

/// Draws `spots` on `out` in `paint`, mapped by `at`, `scale` pixels to the
/// point.
fn ink(
    out: &mut Pixmap,
    (spots, paint): (&[Dab], Paint),
    at: &dyn Fn(Point) -> (f32, f32),
    scale: f64,
) {
    let [b, g, r, a] = paint.shown().to_le_bytes();
    let mut fill = Fill::default();
    fill.set_color_rgba8(r, g, b, a);
    fill.anti_alias = true;
    if paint.under() {
        fill.blend_mode = BlendMode::Darken;
    }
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
                    &fill,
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
        Mark::Ink(spots, _) => spots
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

    use stepanova_core::color::Color as Hue;

    const BLACK: Paint = Paint { color: 0, tone: 0 };

    fn pt(x: i64, y: i64) -> Point {
        Point::new(Sp(x * 65_536), Sp(y * 65_536))
    }

    #[test]
    fn ink_is_drawn_black_on_white_cut_to_what_it_shows() {
        let width = Sp(4 * 65_536);
        let stroke = Mark::Ink(
            vec![(pt(100, 100), width), (pt(300, 200), width)],
            BLACK,
        );
        let pages = pictures(&[stroke]);
        assert_eq!(pages.len(), 1);
        let pixels = Pixmap::decode_png(&pages[0]).unwrap();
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
        assert!(pictures(&[]).is_empty(), "nothing to show");
    }

    #[test]
    fn a_highlight_colours_what_it_covers_and_leaves_it_legible() {
        let line = |y, width: i64, paint| {
            let width = Sp(width * 65_536);
            Mark::Ink(
                vec![(pt(0, y), width), (pt(200, y), width)],
                paint,
            )
        };
        let paint = |tone, color: Hue| Paint {
            color: color.code(),
            tone,
        };
        let marks = [
            line(50, 4, paint(0, Hue::Blue)),
            line(50, 30, paint(1, Hue::Yellow)),
            line(90, 4, BLACK),
        ];
        let page = &pictures(&marks)[0];
        let pixels = Pixmap::decode_png(page).unwrap();
        let count = |rgb: u32| {
            let [b, g, r, _] = rgb.to_le_bytes();
            pixels
                .pixels()
                .iter()
                .filter(|p| (p.red(), p.green(), p.blue()) == (r, g, b))
                .count()
        };
        let [blue, yellow, black] = [
            Hue::Blue.rgb(),
            Hue::Yellow.tint(),
            Hue::Black.rgb(),
        ]
        .map(count);
        assert!(blue > 1000, "the ink, though laid first: {blue}");
        assert!(yellow > 4 * blue, "the band round it: {yellow}");
        assert!(black > 1000, "{black}");
    }

    #[test]
    fn a_masked_image_shows_only_inside_its_mask() {
        let mut pixels = Pixmap::new(100, 100).unwrap();
        pixels.fill(Color::BLACK);
        let area = Rect {
            min: pt(0, 0),
            max: pt(100, 100),
        };
        let mask = Some(vec![pt(0, 0), pt(50, 0), pt(50, 100), pt(0, 100)]);
        let image = Mark::Image { pixels, area, mask };
        let pages = pictures(&[image]);
        let page = Pixmap::decode_png(&pages[0]).unwrap();
        let shade = |x: f64, y: f64| {
            let at = |v: f64| (v * DENSITY + MARGIN) as u32;
            page.pixel(at(x), at(y))
                .unwrap()
                .red()
        };
        assert!(shade(25.0, 50.0) < 32, "inside: the image");
        assert!(shade(75.0, 50.0) > 224, "outside: the page");
    }

    #[test]
    fn a_wide_picture_keeps_its_width_within_bounds() {
        let width = Sp(65_536);
        let stroke = Mark::Ink(
            vec![(pt(0, 0), width), (pt(5000, 100), width)],
            BLACK,
        );
        let pages = pictures(&[stroke]);
        let pixels = Pixmap::decode_png(&pages[0]).unwrap();
        assert!(pixels.width() as f64 <= LONGEST + 1.0);
    }

    #[test]
    fn a_tall_turn_is_cut_into_pages_at_the_same_density() {
        let width = Sp(4 * 65_536);
        let stroke = Mark::Ink(
            vec![(pt(0, 0), width), (pt(300, 2500), width)],
            BLACK,
        );
        let pages = pictures(&[stroke]);
        let tall = (2504.0 * DENSITY + 2.0 * MARGIN).ceil();
        assert_eq!(pages.len(), (tall / LONGEST).ceil() as usize);
        let first = Pixmap::decode_png(&pages[0]).unwrap();
        assert_eq!(f64::from(first.height()), LONGEST, "a full page");
        let expect = (304.0 * DENSITY + 2.0 * MARGIN) as u32;
        assert!(first.width().abs_diff(expect) <= 1, "not shrunk");
        let dark = |png: &[u8]| {
            let pixels = Pixmap::decode_png(png).unwrap();
            pixels
                .pixels()
                .iter()
                .filter(|p| p.red() < 64)
                .count()
        };
        assert!(
            pages
                .iter()
                .all(|page| dark(page) > 0),
            "ink on each"
        );
    }
}
