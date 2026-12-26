//! # Print Module
//!
//! What the interface draws, and what is written on a document, as marks:
//! outlines, lines, words and pictures, each where it lies. Those of a
//! document are in points, for a file or a picture of it, as large as anyone
//! likes. Those of a look are what it is painted with on the panel, too; the
//! ink there alone is painted without them, pixel by pixel.

use std::iter;
use std::sync::Arc;

use stepanova_core::backdrop::Again;
use stepanova_core::geom;
use stepanova_core::geom::BP;
use stepanova_core::geom::Place;
use stepanova_core::geom::Scale;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Highlight;
use stepanova_core::glyph::Paint;
use stepanova_core::glyph::Raster;
use stepanova_core::glyph::Stroke;
use stepanova_core::path::Path as Target;
use stepanova_draw::drawing::Drawing;
use tiny_skia::FillRule;
use tiny_skia::Path;
use tiny_skia::PathBuilder;
use tiny_skia::Rect;
use tiny_skia::Transform;

use crate::bubble::laid::Frame;
use crate::icon::Icon;
use crate::icon::Part;
use crate::scene::Align;
use crate::scene::Look;
use crate::scene::Picture;
use crate::text::Line;
use crate::text::Run;
use crate::token::GROUND;
use crate::token::PAPER;
use crate::token::Type;
use crate::widget::measure;
use crate::widget::wrap;

/* CONSTANTS */

/// A pixel of the panel, in points.
pub const PIXEL: f32 = 72.0 / 229.0;
/// How long the dashes of a dashed ring are, and the gaps between.
const DASH: [f32; 2] = [10.0, 10.0];
/// The same of an icon.
const FINE: [f32; 2] = [5.0, 5.0];
const KAPPA: f32 = 0.447_715;
const ELLIPSIS: char = '…';
/// A line this long has no length to see, and is drawn all the same.
const HAIR: f32 = 0.01;
/// How words nobody sees are set, how far their lines are apart, in sizes of
/// theirs, and the part of a line that is above where it sits.
const SAID: Type = Type::new(22.0, 400.0);
const LED: f32 = 1.3;
const SITS: f32 = 0.8;

/* TYPE ALIASES */

/// How a line of a look's words is told as a mark, in an ink, in a space.
type Says = fn(Line, Ink, Transform) -> Option<Printed>;

/* ENUMERATIONS */

/// Something drawn, in units of its own.
#[derive(Clone, Debug)]
pub enum Mark {
    /// A picture a document keeps, in points from its corner, and the part of
    /// it that shows, if not all does.
    Raster(Raster, Option<geom::Shape>),
    /// A drawing, in points from its corner, and where it is again, all over
    /// what it covers.
    Plate(Arc<Drawing>, Again),
    /// What a path encloses.
    Fill(Arc<Path>, FillRule, Ink),
    /// The line along a path, how wide it is, and how long its dashes are and
    /// the gaps between them, if it has any.
    Line(Arc<Path>, (f32, Option<[f32; 2]>), Ink),
    /// Words, from where the pen starts on the baseline.
    Words(Vec<Run>, Ink),
    /// Pixels drawn beforehand, a unit each.
    Pixels(Picture),
    /// The picture this part of the file the document is of is, over all it
    /// covers.
    Part(String),
    /// This page, from 0, of that file.
    Page(usize),
    /// Nothing to see: a way to what is there.
    Lead(Target),
    /// Nothing to see: words that a picture under them shows, for whoever
    /// searches or copies them.
    Said(Vec<Run>),
}

/* API STRUCTURES */

/// What a mark is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ink {
    /// Whether it only darkens what it covers, as a highlighter does.
    pub under: bool,
    /// Its colour, as `0xRRGGBB`.
    pub rgb: u32,
}

/// A mark where it lies.
#[derive(Clone, Debug)]
pub struct Printed {
    /// What takes its units to the document's points.
    pub at: Transform,
    /// The part of the document it covers.
    pub area: Bounds,
    /// What it is.
    pub mark: Mark,
}

/// An area of a document, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    /// How far right its left side is.
    pub left: f32,
    /// How far right its right side is.
    pub right: f32,
    /// How far down it starts.
    pub top: f32,
    /// How far down it ends.
    pub foot: f32,
}

/// Where the space of a glyph lies in its document: how many times as large
/// it is there, and where it starts, in scaled points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    from: (f64, f64),
    by: f64,
}

/* IMPLEMENTATIONS */

impl Ink {
    /// The grey `level`.
    pub fn grey(level: u8) -> Self {
        Self {
            rgb: u32::from(level) * 0x0001_0101,
            under: false,
        }
    }
}

impl From<Paint> for Ink {
    fn from(paint: Paint) -> Self {
        Self {
            rgb: paint.shown() & 0xff_ffff,
            under: paint.under(),
        }
    }
}

impl From<Rect> for Bounds {
    fn from(rect: Rect) -> Self {
        Self {
            right: rect.right(),
            foot: rect.bottom(),
            left: rect.left(),
            top: rect.top(),
        }
    }
}

impl From<Bounds> for geom::Rect {
    fn from(area: Bounds) -> Self {
        let sp = |v: f32| Sp((f64::from(v) * BP as f64).round() as i64);
        Self {
            max: geom::Point::new(sp(area.right), sp(area.foot)),
            min: geom::Point::new(sp(area.left), sp(area.top)),
        }
    }
}

impl Bounds {
    /// From the corner of a document, as wide and tall as `size`.
    pub fn sized((right, foot): (f32, f32)) -> Self {
        Self {
            right,
            foot,
            ..Self::default()
        }
    }

    /// How wide and how tall it is.
    pub fn size(&self) -> (f32, f32) {
        (self.right - self.left, self.foot - self.top)
    }

    /// The least area around both.
    pub fn join(self, other: Self) -> Self {
        Self {
            right: self.right.max(other.right),
            foot: self.foot.max(other.foot),
            left: self.left.min(other.left),
            top: self.top.min(other.top),
        }
    }

    /// It with `by` more on every side.
    pub fn grown(self, by: f32) -> Self {
        Self {
            right: self.right + by,
            foot: self.foot + by,
            left: self.left - by,
            top: self.top - by,
        }
    }

    /// Whether the two have a part in common.
    pub fn meets(&self, other: &Self) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.foot
            && other.top < self.foot
    }
}

impl Space {
    /// The space of what starts at `from` in its document, as large as it is.
    pub fn of(from: geom::Point) -> Self {
        Self {
            from: (from.x.0 as f64, from.y.0 as f64),
            by: 1.0,
        }
    }

    /// The space of what sits at `place` in this one.
    pub fn within(&self, place: Place) -> Self {
        let corner = place.apply(geom::Point::default());
        let (num, den) = place.scale();
        Self {
            from: (
                self.from.0 + corner.x.0 as f64 * self.by,
                self.from.1 + corner.y.0 as f64 * self.by,
            ),
            by: self.by * f64::from(num) / f64::from(den.max(1)),
        }
    }

    /// What takes its points to those of the document.
    pub fn points(&self) -> Transform {
        let (x, y) = self.at(geom::Point::default());
        let by = self.by as f32;
        Transform::from_row(by, 0.0, 0.0, by, x, y)
    }

    /// Where `rect` of it lies in the document.
    pub fn rect(&self, rect: geom::Rect) -> Bounds {
        let ((left, top), (right, foot)) =
            (self.at(rect.min), self.at(rect.max));
        Bounds {
            right,
            foot,
            left,
            top,
        }
    }

    /// Where `point` of it lies in the document.
    fn at(&self, point: geom::Point) -> (f32, f32) {
        let on = |from: f64, v: Sp| {
            ((from + v.0 as f64 * self.by) / BP as f64) as f32
        };
        (on(self.from.0, point.x), on(self.from.1, point.y))
    }

    /// How its lengths are told in pixels of the panel.
    fn scale(&self) -> Scale {
        Scale::zoom((self.by * 100.0).round().max(1.0) as u32)
    }
}

impl Printed {
    /// `mark` at `at`, covering `bounds` of its own units.
    pub fn new(mark: Mark, bounds: Rect, at: Transform) -> Option<Self> {
        let area = bounds.transform(at)?.into();
        Some(Self { area, mark, at })
    }

    /// What `path`, at `at`, encloses.
    fn fill(path: Path, ink: Ink, at: Transform) -> Option<Self> {
        let bounds = path.bounds();
        let mark = Mark::Fill(Arc::new(path), FillRule::Winding, ink);
        Self::new(mark, bounds, at)
    }

    /// The line `width` wide along `path`, at `at`, dashed as `dash` says.
    fn line(
        path: Path,
        (width, dash): (f32, Option<[f32; 2]>),
        ink: Ink,
        at: Transform,
    ) -> Option<Self> {
        let bounds = path
            .bounds()
            .outset(width / 2.0, width / 2.0)?;
        let mark = Mark::Line(Arc::new(path), (width, dash), ink);
        Self::new(mark, bounds, at)
    }
}

impl Line {
    /// Where its pen starts, set in the middle of the height of `at` and to
    /// the side of it that `align` says.
    fn within(&self, align: Align, at: Rect) -> (f32, f32) {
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

/// The marks of a pen's `stroke`, written in `space`: a line for each part of
/// it that is as wide all along, as the panel shows it at its full size.
pub fn stroke(stroke: &Stroke, space: &Space) -> Vec<Printed> {
    let scale = space.scale();
    let dots: Vec<((f32, f32), i64)> = stroke
        .spots()
        .map(|spot| {
            let radius = stroke.brush.radius(spot.pressure);
            (space.at(spot.at), scale.px(radius))
        })
        .collect();
    let first = dots
        .first()
        .map(|dot| (*dot, *dot));
    let steps = dots
        .windows(2)
        .map(|pair| (pair[0], pair[1]));
    let mut runs: Vec<(i64, Vec<(f32, f32)>)> = Vec::new();
    first
        .filter(|_| dots.len() == 1)
        .into_iter()
        .chain(steps)
        .flat_map(|(from, to)| tapered(from, to))
        .for_each(|(radius, from, to)| match runs.last_mut() {
            Some((wide, points)) if *wide == radius => points.push(to),
            _ => runs.push((radius, vec![from, to])),
        });
    let ink = Ink::from(stroke.paint);
    runs.into_iter()
        .filter_map(|(radius, points)| {
            let width = (2 * radius + 1) as f32 * PIXEL;
            let path = through(&points)?;
            Printed::line(path, (width, None), ink, Transform::identity())
        })
        .collect()
}

/// The marks of `highlight`, whose lines are in `space`: a band with round
/// ends along each, as tall as the line, or as wide, if it is narrower than
/// tall.
pub fn bands(highlight: &Highlight, space: &Space) -> Vec<Printed> {
    let ink = Ink::from(highlight.paint);
    highlight
        .span
        .quads
        .iter()
        .filter_map(|(_, line)| {
            let area = space.rect(*line);
            let (wide, tall) = area.size();
            let width = wide.min(tall);
            let half = width / 2.0;
            let points = [
                (area.left + half, area.top + half),
                (area.right - half, area.foot - half),
            ];
            let path = through(&points)?;
            Printed::line(path, (width, None), ink, Transform::identity())
        })
        .collect()
}

/// The marks of `look`, drawn over `frame` of a space that `at` takes to the
/// document.
pub fn look(look: &Look, frame: Frame, at: Transform) -> Vec<Printed> {
    parts(look, (frame, at), |line, ink, at| {
        words(&line.runs, ink, (line.path?.bounds(), at))
    })
}

/// The marks of `look` over `frame` of the panel, its words as what their
/// outline encloses.
pub(crate) fn outlined(look: &Look, frame: Frame) -> Vec<Printed> {
    parts(
        look,
        (frame, Transform::identity()),
        |line, ink, at| Printed::fill(line.path?, ink, at),
    )
}

/// The marks of `look`, its words as `says` tells a line of them, the pen
/// starting at the start of the space it is given.
fn parts(
    look: &Look,
    ((x, y, wide, tall), at): (Frame, Transform),
    says: Says,
) -> Vec<Printed> {
    let Some(area) = Rect::from_xywh(x, y, wide, tall) else {
        return Vec::new();
    };
    let corner = at.pre_translate(x, y);
    let one = match look {
        Look::Label {
            text,
            align,
            kind,
            color,
        } => {
            let line = fit(text, *kind, area.width());
            let (x, y) = line.within(*align, area);
            says(line, Ink::grey(*color), at.pre_translate(x, y))
        },
        Look::Ring {
            radius,
            width,
            color,
        } => ring((*radius, *width, None), *color, (area, at)),
        Look::Dashes {
            radius,
            width,
            color,
        } => ring((*radius, *width, Some(DASH)), *color, (area, at)),
        Look::Fill { radius, color } => rounded(area, *radius)
            .and_then(|path| Printed::fill(path, Ink::grey(*color), at)),
        Look::Icon { icon, color } => {
            return drawn(*icon, *color, wide, corner);
        },
        Look::Disc { color } => disc(area, Ink::grey(*color), at),
        Look::Swatch { rgb } => {
            let ink = Ink {
                rgb: rgb & 0xff_ffff,
                under: false,
            };
            disc(area, ink, at)
        },
        Look::Image(picture) => {
            let map = picture.pixmap();
            let size = (map.width() as f32, map.height() as f32);
            Rect::from_xywh(0.0, 0.0, size.0, size.1).and_then(|bounds| {
                Printed::new(Mark::Pixels(picture.clone()), bounds, corner)
            })
        },
        Look::Plate { plate, scale } => {
            let at = corner.pre_scale(*scale, *scale);
            let (wide, tall) = plate.0.size;
            let mark = Mark::Plate(Arc::clone(&plate.0), Again::Never);
            Rect::from_xywh(0.0, 0.0, wide, tall)
                .and_then(|bounds| Printed::new(mark, bounds, at))
        },
        Look::Path { path, scale, color } => {
            let at = corner.pre_scale(*scale, *scale);
            let ink = Ink::grey(*color);
            let mark = Mark::Fill(Arc::clone(path), FillRule::Winding, ink);
            Printed::new(mark, path.bounds(), at)
        },
    };
    one.into_iter().collect()
}

/// The words of `runs`, the pen starting at the start of the space `at` takes
/// to the document, with their outline within `bounds` of it.
pub fn words(
    runs: &[Run],
    ink: Ink,
    (bounds, at): (Rect, Transform),
) -> Option<Printed> {
    Printed::new(Mark::Words(runs.to_vec(), ink), bounds, at)
}

/// `words`, which a picture over `area` shows, unseen in lines all over it.
pub fn said(words: &str, area: Bounds) -> Vec<Printed> {
    let (wide, tall) = area.size();
    let long = measure(words, SAID) as f32;
    let by = (wide * tall / (long * SAID.size * LED)).sqrt();
    if !by.is_normal() {
        return Vec::new();
    }
    let lines = wrap(words, SAID, (wide / by) as i32, usize::MAX);
    let step = tall / lines.len() as f32;
    lines
        .iter()
        .zip(0..)
        .map(|(line, n): (_, i32)| {
            let line = format!("{line} ");
            let set = Line::set(SAID.face, &line, SAID.size, SAID.weight);
            let top = area.top + step * n as f32;
            Printed {
                at: Transform::from_row(
                    by,
                    0.0,
                    0.0,
                    by,
                    area.left,
                    top + step * SITS,
                ),
                area: Bounds {
                    foot: top + step,
                    top,
                    ..area
                },
                mark: Mark::Said(set.runs),
            }
        })
        .collect()
}

/// The black hair around `rect` of `space`, with round corners, as links have.
pub fn frame(rect: geom::Rect, radius: Sp, space: &Space) -> Option<Printed> {
    let Bounds {
        right,
        foot,
        left,
        top,
    } = space.rect(rect);
    let area = Rect::from_ltrb(left, top, right, foot)?;
    let radius = (radius.0 as f64 * space.by / BP as f64) as f32;
    let path = rounded(area, radius)?;
    let ink = Ink::grey(0);
    Printed::line(path, (PIXEL, None), ink, Transform::identity())
}

/// `mark`, told in points of the document, over `area` of it.
pub fn over(area: Bounds, mark: Mark) -> Printed {
    Printed {
        at: Transform::identity(),
        area,
        mark,
    }
}

/// The parts of the way from one dot of a stroke to the next that are each as
/// wide all along: its radius in pixels, where it starts, and where it ends.
fn tapered(
    (from, thick): ((f32, f32), i64),
    (to, thin): ((f32, f32), i64),
) -> impl Iterator<Item = (i64, (f32, f32), (f32, f32))> {
    let parts = (thin - thick).abs().max(1);
    let on = move |n: i64| {
        let part = n as f32 / parts as f32;
        (
            from.0 + (to.0 - from.0) * part,
            from.1 + (to.1 - from.1) * part,
        )
    };
    let way = (thin - thick).signum();
    (0..parts).map(move |n| (thick + way * n, on(n), on(n + 1)))
}

/// The path from the first of `points` through the others: one of no length
/// is made just long enough to be drawn.
fn through(points: &[(f32, f32)]) -> Option<Path> {
    let (first, rest) = points.split_first()?;
    let still = rest
        .iter()
        .all(|point| point == first);
    let nudge = still.then_some((first.0 + HAIR, first.1));
    let mut path = PathBuilder::new();
    path.move_to(first.0, first.1);
    rest.iter()
        .filter(|_| !still)
        .copied()
        .chain(nudge)
        .for_each(|(x, y)| path.line_to(x, y));
    path.finish()
}

/// The line along the inside of the rounded `area`.
fn ring(
    (radius, width, dash): (f32, f32, Option<[f32; 2]>),
    color: u8,
    (area, at): (Rect, Transform),
) -> Option<Printed> {
    let half = width / 2.0;
    let inner = area.inset(half, half)?;
    let path = rounded(inner, radius - half)?;
    Printed::line(path, (width, dash), Ink::grey(color), at)
}

/// The disc in the middle of `area`.
fn disc(area: Rect, ink: Ink, at: Transform) -> Option<Printed> {
    let radius = area.width().min(area.height()) / 2.0;
    let mut path = PathBuilder::new();
    path.push_circle(
        area.left() + area.width() / 2.0,
        area.top() + area.height() / 2.0,
        radius,
    );
    Printed::fill(path.finish()?, ink, at)
}

/// The marks of `icon`, `wide` units across.
fn drawn(icon: Icon, color: u8, wide: f32, at: Transform) -> Vec<Printed> {
    let scale = wide / icon.view();
    let at = at.pre_scale(scale, scale);
    let width = match icon.scales() {
        true => icon.width(),
        false => icon.width() / scale,
    };
    icon.paths()
        .into_iter()
        .flat_map(|(path, part)| {
            let under = match part {
                Part::Solid => Some(color),
                Part::Shade => Some(GROUND),
                Part::Blank => Some(PAPER),
                Part::Dashes | Part::Line => None,
            };
            let dash = matches!(part, Part::Dashes)
                .then_some(FINE.map(|long| long / scale));
            let ground = under.and_then(|grey| {
                Printed::fill(path.clone(), Ink::grey(grey), at)
            });
            let line = Printed::line(path, (width, dash), Ink::grey(color), at);
            iter::once(ground).chain([line])
        })
        .flatten()
        .collect()
}

/// `text` as one line, cut short with an ellipsis to fit `width`: the
/// longest cut that fits is found by bisection, so a long title is shaped
/// a handful of times, not once per character.
fn fit(text: &str, kind: Type, width: f32) -> Line {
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

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::PRESSURE;
    use stepanova_core::glyph::Spot;
    use stepanova_core::path::Extractor;
    use stepanova_core::path::Quote;
    use stepanova_core::path::Span;

    use crate::token::BODY;

    const INK: Paint = Paint { color: 0, tone: 0 };

    fn point((x, y): (i64, i64)) -> geom::Point {
        geom::Point::new(Sp(x * BP), Sp(y * BP))
    }

    /// How wide the lines of `marks` are, in pixels of the panel, and whether
    /// each only darkens.
    fn widths(marks: &[Printed]) -> Vec<(i32, bool)> {
        marks
            .iter()
            .filter_map(|printed| match &printed.mark {
                Mark::Line(_, (width, _), ink) => {
                    Some(((width / PIXEL).round() as i32, ink.under))
                },
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_stroke_is_a_line_for_each_of_its_widths_and_a_dot_one_for_itself() {
        let brush = Brush {
            max: Scale::PANEL.sp(9),
            min: Scale::PANEL.sp(2),
            version: 1,
        };
        let written = |spots: &[((i64, i64), u16)]| {
            let spots: Vec<Spot> = spots
                .iter()
                .map(|(at, pressure)| Spot {
                    pressure: *pressure,
                    at: point(*at),
                })
                .collect();
            let written = Stroke::new(brush, INK, &spots).unwrap();
            stroke(&written, &Space::of(point((100, 0))))
        };
        let even = written(&[((0, 0), 0), ((50, 0), 0), ((50, 50), 0)]);
        assert_eq!(
            widths(&even).len(),
            1,
            "one line, however it bends"
        );
        assert!(
            (even[0].area.left - 100.0).abs() < 1.0,
            "in its space"
        );
        let dot = written(&[((10, 10), 0)]);
        assert_eq!(
            widths(&dot),
            [widths(&even)[0]],
            "as wide as it is"
        );
        let harder = widths(&written(&[((0, 0), 0), ((50, 0), PRESSURE)]));
        let steps = harder.windows(2);
        assert!(harder.len() > 3, "{harder:?}");
        assert!(
            steps
                .into_iter()
                .all(|two| two[1].0 == two[0].0 + 2)
        );
    }

    #[test]
    fn a_highlight_is_a_band_as_tall_as_each_line_that_only_darkens() {
        let line = |top: i64| geom::Rect {
            min: point((10, top)),
            max: point((90, top + 12)),
        };
        let highlight = Highlight {
            span: Span {
                quads: vec![(0, line(0)), (0, line(20))],
                extractor: Extractor::default(),
                quote: Quote::default(),
                from: 0,
                to: 9,
            },
            paint: Paint { color: 0, tone: 1 },
        };
        let marks = bands(&highlight, &Space::of(point((0, 100))));
        let tall = (12.0 / PIXEL).round() as i32;
        assert_eq!(widths(&marks), [(tall, true); 2]);
        let area = marks[1].area;
        let sides = [area.left, area.top, area.right, area.foot];
        let due = [10.0, 120.0, 90.0, 132.0];
        let near = |(a, b): (&f32, &f32)| (a - b).abs() < 0.5;
        assert!(sides.iter().zip(&due).all(near), "{area:?}");
    }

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
    fn a_label_says_its_words_from_where_it_is_aligned() {
        let from = |align| {
            let label = Look::label("Ponds", BODY, 0, align);
            let marks = look(
                &label,
                (100.0, 0.0, 400.0, 60.0),
                Transform::identity(),
            );
            let Mark::Words(runs, _) = &marks[0].mark else {
                panic!("words");
            };
            assert_eq!(&*runs[0].text, "Ponds");
            marks[0].at.tx
        };
        let [start, middle, end] =
            [Align::Start, Align::Center, Align::End].map(from);
        assert!((start - 100.0).abs() < 2.0, "{start}");
        assert!(((start + end) / 2.0 - middle).abs() < 1.5);
        assert!(end > 300.0 && end < 500.0, "{end}");
    }
}
