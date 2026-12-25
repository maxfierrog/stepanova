//! # Ink Module
//!
//! Pictures of what a turn holds, for the agent to read: handwriting is sent
//! as an image, never transcribed. Strokes are drawn on white in their
//! colours, each segment as wide as its spots' pressure makes it, over
//! highlights, over images laid where they sit, over pages, which are drawn
//! only as they are shown. What is drawn is read in frames: cut to what it
//! shows, with a margin, at about a hundred dots per inch, its width never
//! past what the model reads well, and, if it is taller, cut into frames
//! that high, top first, so every turn reaches the model at the same
//! density. Any other part of it can be drawn as well, as sharp as asked.

use std::iter;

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
pub const DENSITY: f64 = 1.5;
/// The longest side a picture has, in pixels.
pub const LONGEST: f64 = 1568.0;
/// The blank around what a picture shows, in pixels.
const MARGIN: f64 = 16.0;
/// Scaled points per point.
pub const POINT: f64 = 65_536.0;

/* TYPE ALIASES */

/// A spot of a stroke, in a picture's space, with the width it is drawn
/// at there.
pub type Dab = (Point, Sp);

/// Draws what lies in an area of a page, at so many pixels to the point: its
/// pixels, and the area they fill, which may be larger.
pub type Painter = Box<dyn Fn(Rect, f64) -> Option<(Pixmap, Rect)>>;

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
    /// A page, drawn as it is shown: what draws it, and where it is laid.
    Page(Painter, Rect),
}

/* IMPLEMENTATIONS */

/// PNGs of `marks`, one of each frame they are read in, top first; none if
/// they show nothing.
pub fn pictures(marks: &[Mark]) -> Vec<Vec<u8>> {
    frames(marks)
        .into_iter()
        .filter_map(|frame| {
            let scale = fitting(frame, (LONGEST, LONGEST), DENSITY);
            drawn(marks, frame, scale)?
                .encode_png()
                .ok()
        })
        .collect()
}

/// The frames `marks` are read in: each as wide as all they show, with the
/// margin around it, and no higher than is read well, top first; none if
/// they show nothing.
pub fn frames(marks: &[Mark]) -> Vec<Rect> {
    let Some(shown) = marks
        .iter()
        .filter_map(bounds)
        .reduce(Rect::join)
    else {
        return Vec::new();
    };
    let wide = (shown.max.x.0 - shown.min.x.0) as f64 / POINT;
    let scale = DENSITY.min((LONGEST - 2.0 * MARGIN) / wide.max(1.0));
    let sp = |pixels: f64| Sp((pixels / scale * POINT).round() as i64);
    let (edge, high) = (sp(MARGIN), sp(LONGEST));
    let all = Rect {
        min: shown.min + -Point::new(edge, edge),
        max: shown.max + Point::new(edge, edge),
    };
    iter::successors(Some(all.min.y), |top| Some(*top + high))
        .take_while(|top| *top < all.max.y)
        .map(|top| Rect {
            max: Point::new(all.max.x, all.max.y.min(top + high)),
            min: Point::new(all.min.x, top),
        })
        .collect()
}

/// How many pixels to the point make `frame` as large as `room`, wide and
/// high, holds, but no more than `most`.
pub fn fitting(frame: Rect, room: (f64, f64), most: f64) -> f64 {
    let side = |from: Sp, to: Sp| ((to - from).0 as f64 / POINT).max(0.1);
    let wide = side(frame.min.x, frame.max.x);
    let high = side(frame.min.y, frame.max.y);
    most.min(room.0 / wide)
        .min(room.1 / high)
}

/// What `marks` show in `frame`, `scale` pixels to the point, on white.
pub fn drawn(marks: &[Mark], frame: Rect, scale: f64) -> Option<Pixmap> {
    let size = |from: Sp, to: Sp| {
        let side = (to - from).0 as f64 / POINT * scale;
        side.round().max(1.0) as u32
    };
    let mut out = Pixmap::new(
        size(frame.min.x, frame.max.x),
        size(frame.min.y, frame.max.y),
    )?;
    out.fill(Color::WHITE);
    let at = |p: Point| {
        let x = (p.x - frame.min.x).0 as f64 / POINT * scale;
        let y = (p.y - frame.min.y).0 as f64 / POINT * scale;
        (x as f32, y as f32)
    };
    let mut layers: Vec<&Mark> = marks
        .iter()
        .filter(|mark| {
            bounds(mark).is_some_and(|area| area.meet(frame).is_some())
        })
        .collect();
    layers.sort_by_key(|mark| match mark {
        Mark::Ink(_, paint) if paint.under() => 2,
        Mark::Image { .. } => 1,
        Mark::Page(..) => 0,
        Mark::Ink(..) => 3,
    });
    layers
        .into_iter()
        .for_each(|mark| match mark {
            Mark::Image { pixels, area, mask } => {
                let clip = mask
                    .as_deref()
                    .and_then(|points| clip(points, &at, &out));
                lay(&mut out, (pixels, *area), &at, clip.as_ref());
            },
            Mark::Page(painter, area) => {
                let page = area
                    .meet(frame)
                    .and_then(|shown| painter(shown, scale));
                if let Some((pixels, area)) = page {
                    lay(&mut out, (&pixels, area), &at, None);
                }
            },
            Mark::Ink(spots, paint) => {
                ink(&mut out, (spots, *paint), &at, scale);
            },
        });
    Some(out)
}

/// Lays `pixels` on `out` over `area`, mapped by `at`, where `clip`, if any,
/// lets them through.
fn lay(
    out: &mut Pixmap,
    (pixels, area): (&Pixmap, Rect),
    at: &dyn Fn(Point) -> (f32, f32),
    clip: Option<&Mask>,
) {
    let (x0, y0) = at(area.min);
    let (x1, y1) = at(area.max);
    let sx = (x1 - x0) / pixels.width().max(1) as f32;
    let sy = (y1 - y0) / pixels.height().max(1) as f32;
    let place = Transform::from_scale(sx, sy).post_translate(x0, y0);
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    out.draw_pixmap(0, 0, pixels.as_ref(), &paint, place, clip);
}

/// The mask letting through the inside of the polygon through `points`,
/// mapped by `at`, over `out`.
pub(crate) fn clip(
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
pub fn bounds(mark: &Mark) -> Option<Rect> {
    match mark {
        Mark::Image { area, .. } | Mark::Page(_, area) => Some(*area),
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
