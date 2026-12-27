//! # Ink Module
//!
//! Pictures of what a turn holds, for the agent to read: handwriting is sent
//! as an image, never transcribed. It is drawn on white, from the marks an
//! export is made of, the lowest first: pages, which are drawn only as they
//! are shown, and on them pictures, highlights and strokes, a pixel wide at
//! least. What is drawn is read in frames: cut to what it shows, with a
//! margin, at about a hundred dots per inch, its width never past what the
//! model reads well, and, if it is taller, cut into frames that high, top
//! first, so every turn reaches the model at the same density. Any other part
//! of it can be drawn as well, as sharp as asked.

use std::iter;

use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Shape;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Raster;
use stepanova_ui::paint;
use stepanova_ui::print::Mark as Drawn;
use stepanova_ui::print::Printed;
use tiny_skia::Color;
use tiny_skia::FilterQuality;
use tiny_skia::Mask;
use tiny_skia::Pixmap;
use tiny_skia::PixmapPaint;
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

/// Draws what lies in an area of a page, at so many pixels to the point: its
/// pixels, and the area they fill, which may be larger.
pub type Painter = Box<dyn Fn(Rect, f64) -> Option<(Pixmap, Rect)>>;

/* ENUMERATIONS */

/// Something a picture shows, in its space.
pub enum Mark {
    /// A page, drawn as it is shown: what draws it, and where it is laid.
    Page(Painter, Rect),
    /// Pixels, and where they are laid.
    Image(Pixmap, Rect),
    /// A line, as all that is written is drawn.
    Line(Printed),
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
/// they show nothing. One that would end across a mark ends in the widest gap
/// a little above that, if there is one.
pub fn frames(marks: &[Mark]) -> Vec<Rect> {
    let Some(shown) = marks
        .iter()
        .map(bounds)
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
    let mut spans: Vec<(Sp, Sp)> = marks
        .iter()
        .map(bounds)
        .map(|area| (area.min.y, area.max.y))
        .collect();
    spans.sort_unstable();
    let end = |top: Sp| match top + high < all.max.y {
        true => clear(&spans, (top + Sp(high.0 / 4 * 3), top + high)),
        false => all.max.y,
    };
    let next =
        |(_, foot): &(Sp, Sp)| (*foot < all.max.y).then(|| (*foot, end(*foot)));
    iter::successors(Some((all.min.y, end(all.min.y))), next)
        .map(|(top, foot)| Rect {
            max: Point::new(all.max.x, foot),
            min: Point::new(all.min.x, top),
        })
        .collect()
}

/// Where between `least` and `most` to end a frame, `spans` the heights that
/// its marks take, in order: at the most, unless one goes across that; or else
/// in the middle of the widest gap, if there is any.
fn clear(spans: &[(Sp, Sp)], (least, most): (Sp, Sp)) -> Sp {
    let across = |(top, foot): &(Sp, Sp)| *top < most && *foot > most;
    if !spans.iter().any(across) {
        return most;
    }
    spans
        .iter()
        .scan(least, |from, (top, foot)| {
            let gap = (*from, *top);
            *from = (*from).max(*foot);
            Some(gap)
        })
        .filter(|(from, to)| from < to && *to < most)
        .max_by_key(|(from, to)| to.0 - from.0)
        .map_or(most, |(from, to)| Sp((from.0 + to.0) / 2))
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
    let to = Transform::from_translate(-pt(frame.min.x), -pt(frame.min.y))
        .post_scale(scale as f32, scale as f32);
    marks
        .iter()
        .filter(|mark| bounds(mark).meet(frame).is_some())
        .for_each(|mark| match mark {
            Mark::Page(painter, area) => {
                let page = area
                    .meet(frame)
                    .and_then(|shown| painter(shown, scale));
                if let Some((pixels, area)) = page {
                    lay(&mut out, (&pixels, area), to);
                }
            },
            Mark::Image(pixels, area) => lay(&mut out, (pixels, *area), to),
            Mark::Line(line) => trace(&mut out, line, to),
        });
    Some(out)
}

/// Lays `pixels` on `out` over `area`, where `to` takes it.
fn lay(out: &mut Pixmap, (pixels, area): (&Pixmap, Rect), to: Transform) {
    let part =
        |from: Sp, to: Sp, count: u32| pt(to - from) / count.max(1) as f32;
    let at = to
        .pre_translate(pt(area.min.x), pt(area.min.y))
        .pre_scale(
            part(area.min.x, area.max.x, pixels.width()),
            part(area.min.y, area.max.y, pixels.height()),
        );
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    out.draw_pixmap(0, 0, pixels.as_ref(), &paint, at, None);
}

/// Draws `line` on `out`, where `to` takes it, a pixel wide at least.
fn trace(out: &mut Pixmap, line: &Printed, to: Transform) {
    let Drawn::Line(path, (width, dash), ink) = &line.mark else {
        return;
    };
    let at = to.pre_concat(line.at);
    let width = (width.max(1.0 / at.sx), *dash);
    paint::line(&mut out.as_mut(), path, width, *ink, at);
}

/// What of `pixels`, which are what `raster` shows, `mask` lets show.
pub(crate) fn inside(
    raster: &Raster,
    mask: &Shape,
    pixels: &Pixmap,
) -> Option<Mask> {
    let size = (pixels.width(), pixels.height());
    paint::inside(
        (raster, mask),
        pixels,
        (size, Transform::identity()),
    )
}

/// What `mark` covers.
pub fn bounds(mark: &Mark) -> Rect {
    match mark {
        Mark::Page(_, area) | Mark::Image(_, area) => *area,
        Mark::Line(line) => line.area.into(),
    }
}

/// `sp` in points.
fn pt(sp: Sp) -> f32 {
    (sp.0 as f64 / POINT) as f32
}

#[cfg(test)]
mod test {
    use super::*;

    use std::sync::Arc;

    use stepanova_core::color::Color as Hue;
    use stepanova_core::glyph::Paint as Pen;
    use stepanova_core::hash::Hash;
    use stepanova_ui::print::Ink;
    use tiny_skia::PathBuilder;

    const BLACK: Pen = Pen { color: 0, tone: 0 };

    /// A line from one point to another, `width` points wide.
    fn line(from: (f32, f32), to: (f32, f32), width: f32, paint: Pen) -> Mark {
        let mut path = PathBuilder::new();
        path.move_to(from.0, from.1);
        path.line_to(to.0, to.1);
        let path = path.finish().unwrap();
        let half = width / 2.0;
        let bounds = path
            .bounds()
            .outset(half, half)
            .unwrap();
        let mark = Drawn::Line(Arc::new(path), (width, None), Ink::from(paint));
        let at = Transform::identity();
        Mark::Line(Printed::new(mark, bounds, at).unwrap())
    }

    fn dark(png: &[u8]) -> usize {
        Pixmap::decode_png(png)
            .unwrap()
            .pixels()
            .iter()
            .filter(|pixel| pixel.red() < 64)
            .count()
    }

    #[test]
    fn ink_is_drawn_black_on_white_cut_to_what_it_shows() {
        let stroke = line((100.0, 100.0), (300.0, 200.0), 4.0, BLACK);
        let pages = pictures(&[stroke]);
        assert_eq!(pages.len(), 1);
        let pixels = Pixmap::decode_png(&pages[0]).unwrap();
        let expect = |extent: f64| (extent * DENSITY + 2.0 * MARGIN) as u32;
        let size = [pixels.width(), pixels.height()];
        let off = [
            size[0].abs_diff(expect(204.0)),
            size[1].abs_diff(expect(104.0)),
        ];
        assert!(off.iter().all(|off| *off <= 1), "{size:?}");
        assert!(dark(&pages[0]) > 300);
        assert!(pictures(&[]).is_empty(), "nothing to show");
    }

    #[test]
    fn a_highlight_colours_what_it_covers_and_leaves_it_legible() {
        let across = |y, width, paint| line((0.0, y), (200.0, y), width, paint);
        let paint = |tone, color: Hue| Pen {
            color: color.code(),
            tone,
        };
        let marks = [
            across(50.0, 4.0, paint(0, Hue::Blue)),
            across(50.0, 30.0, paint(1, Hue::Yellow)),
            across(90.0, 4.0, BLACK),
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
        let yellow = count(Hue::Yellow.tint());
        let black = count(Hue::Black.rgb());
        assert!(yellow > 5_000, "the band: {yellow}");
        assert!(black > 1_000, "{black}");
        let (x, y) = (100.0 * DENSITY + MARGIN, MARGIN + 15.0 * DENSITY);
        let within = pixels
            .pixel(x as u32, y as u32)
            .unwrap();
        let (r, g) = (within.red(), within.green());
        let blue = Hue::Blue.rgb().to_le_bytes();
        assert!(
            r <= blue[2] && g <= blue[1],
            "ink under it: {r} {g}"
        );
    }

    #[test]
    fn a_picture_shows_only_inside_what_it_was_cut_to() {
        let sp = |v: i64| Sp(v * 65_536);
        let raster = Raster {
            png: Hash::of(b"picture"),
            height: sp(50),
            width: sp(50),
            px: (100, 100),
        };
        let left = Rect {
            max: Point::new(sp(25), sp(50)),
            min: Point::default(),
        };
        let pixels = Pixmap::new(100, 100).unwrap();
        let mask = inside(&raster, &Shape::Rect(left), &pixels).unwrap();
        let at = |x: usize| mask.data()[50 * 100 + x];
        assert_eq!([at(10), at(48), at(52), at(90)], [255, 255, 0, 0]);
    }

    #[test]
    fn a_wide_picture_keeps_its_width_within_bounds() {
        let stroke = line((0.0, 0.0), (5_000.0, 100.0), 1.0, BLACK);
        let pages = pictures(&[stroke]);
        let pixels = Pixmap::decode_png(&pages[0]).unwrap();
        assert!(f64::from(pixels.width()) <= LONGEST + 1.0);
        let shows = pixels
            .pixels()
            .iter()
            .filter(|pixel| pixel.red() < 200)
            .count();
        assert!(shows > 1_000, "as thin as it is: {shows}");
    }

    #[test]
    fn a_long_question_is_cut_between_its_lines_of_writing() {
        (24..44).for_each(|pitch| {
            let rows: Vec<f32> = (0..1_800 / pitch)
                .map(|row| (row * pitch) as f32)
                .collect();
            let marks: Vec<Mark> = rows
                .iter()
                .flat_map(|y| {
                    [0.0, 200.0]
                        .map(|x| line((x, *y), (x + 8.0, y + 14.0), 1.2, BLACK))
                })
                .collect();
            let frames = frames(&marks);
            let whole = |y: &f32| {
                frames
                    .iter()
                    .any(|at| pt(at.min.y) <= *y && y + 14.0 <= pt(at.max.y))
            };
            assert!(frames.len() > 1);
            assert!(rows.iter().all(whole), "{pitch} apart");
        });
    }

    #[test]
    fn a_tall_turn_is_cut_into_pages_at_the_same_density() {
        let stroke = line((0.0, 0.0), (300.0, 2_500.0), 4.0, BLACK);
        let pages = pictures(&[stroke]);
        let tall = (2504.0 * DENSITY + 2.0 * MARGIN).ceil();
        assert_eq!(pages.len(), (tall / LONGEST).ceil() as usize);
        let first = Pixmap::decode_png(&pages[0]).unwrap();
        assert_eq!(f64::from(first.height()), LONGEST, "a full page");
        let expect = (304.0 * DENSITY + 2.0 * MARGIN) as u32;
        assert!(first.width().abs_diff(expect) <= 1, "not shrunk");
        assert!(
            pages
                .iter()
                .all(|page| dark(page) > 0),
            "ink on each"
        );
    }
}
