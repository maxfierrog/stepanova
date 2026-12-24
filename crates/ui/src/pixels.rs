//! # Pixels Module
//!
//! Writes into a block of RGB32 pixels that stands for an area of the panel:
//! the framebuffer itself, or a strip being prepared for it. Ink is stamped as
//! runs of discs the same way wherever it lands, so a stroke drawn wet on the
//! panel and later redrawn into a strip covers exactly the same pixels.

use std::ops::RangeInclusive;

use crate::geom::Area;
use crate::geom::Dot;
use crate::geom::Point;

/* CONSTANTS */

/// Opaque white.
pub const WHITE: u32 = 0xffff_ffff;

/// Opaque black.
pub const BLACK: u32 = 0xff00_0000;

const BAYER: [[u8; 4]; 4] = [
    [0, 8, 2, 10],
    [12, 4, 14, 6],
    [3, 11, 1, 9],
    [15, 7, 13, 5],
];
const OPAQUE: u32 = 0xff00_0000;
const COLOR: u32 = 0x00ff_ffff;

/* ENUMERATIONS */

/// How ink changes the pixels it covers. Every operation is idempotent, so
/// the overlapping stamps of one stroke never darken each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Sets black the pixels an ordered dither of this density (of 16) picks.
    Dither(u8),
    /// Keeps the darker of each pixel and this colour, channel by channel.
    Darken(u32),
    /// Sets pixels to this value.
    Set(u32),
}

/// The most a block of pixels holds, from the least to the most demanding
/// for the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Palette {
    /// Pure black and white only.
    Mono,
    /// Greys too.
    Gray,
    /// Colours too.
    Color,
}

/* API STRUCTURES */

/// Mutable pixels covering `frame`, laid out in rows of `stride` pixels that
/// start at `origin`. Writes outside `frame` are dropped.
pub struct Pixels<'a> {
    data: &'a mut [u32],
    origin: (i32, i32),
    stride: usize,
    frame: Area,
}

/* IMPLEMENTATIONS */

impl<'a> Pixels<'a> {
    /// Pixels for `frame`, whose top left pixel is `data[0]`.
    pub fn new(data: &'a mut [u32], stride: usize, frame: Area) -> Self {
        let (x, y, _, _) = frame.bounds().unwrap_or_default();
        Self {
            origin: (x, y),
            stride,
            frame,
            data,
        }
    }

    /// The area these pixels may write.
    pub fn frame(&self) -> Area {
        self.frame
    }

    /// Sets every pixel of `area` to `value`.
    pub fn fill(&mut self, area: Area, value: u32) {
        let Some((x0, y0, x1, y1)) = area.clip(self.frame).bounds() else {
            return;
        };
        (y0..=y1).for_each(|y| self.run(y, (x0, x1), Op::Set(value)));
    }

    /// Darkens every pixel of `area` by `tint`, as a highlighter does.
    pub fn shade(&mut self, area: Area, tint: u32) {
        let Some((x0, y0, x1, y1)) = area.clip(self.frame).bounds() else {
            return;
        };
        (y0..=y1).for_each(|y| self.run(y, (x0, x1), Op::Darken(tint)));
    }

    /// Stamps discs from `a` to `b`, tapering between their radii, except
    /// inside `holes`. Returns the area the stamps may have changed.
    pub fn segment(&mut self, a: Dot, b: Dot, op: Op, holes: &[Area]) -> Area {
        let wide = (i64::from(b.0.x) - i64::from(a.0.x)).abs();
        let tall = (i64::from(b.0.y) - i64::from(a.0.y)).abs();
        let steps = wide.max(tall).max(1);
        let part = |from: i32, to: i32, i: i64| {
            let way = i64::from(to) - i64::from(from);
            (i64::from(from) + way * i / steps) as i32
        };
        self.reached((a, b), steps)
            .map(|i| {
                let at =
                    Point::new(part(a.0.x, b.0.x, i), part(a.0.y, b.0.y, i));
                self.disc(at, part(a.1, b.1, i), op, holes)
            })
            .fold(Area::default(), Area::join)
    }

    /// Copies `src`, laid out row by row as `area`, over the pixels it
    /// covers, leaving those under its clear pixels as they are.
    pub fn lay(&mut self, area: Area, src: &[u32]) {
        let Some((x0, y0, x1, y1)) = area.clip(self.frame).bounds() else {
            return;
        };
        let (ax, ay, _, _) = area.bounds().unwrap_or_default();
        let (width, _) = area.size();
        (y0..=y1).for_each(|y| {
            let start = ((y - ay) * width + x0 - ax) as usize;
            let from = &src[start..start + (x1 - x0 + 1) as usize];
            self.span(y, x0, x1)
                .iter_mut()
                .zip(from)
                .filter(|(_, p)| **p & OPAQUE != 0)
                .for_each(|(to, p)| *to = *p | OPAQUE);
        });
    }

    /// Copies `src`, laid out row by row as `area`, over the pixels it
    /// covers. Returns the part whose pixels changed, which alone needs a
    /// refresh, and the most its pixels hold, before and after.
    pub fn blit(&mut self, area: Area, src: &[u32]) -> (Palette, Area) {
        let Some((x0, y0, x1, y1)) = area.clip(self.frame).bounds() else {
            return (Palette::Mono, Area::default());
        };
        let (ax, ay, _, _) = area.bounds().unwrap_or_default();
        let (width, _) = area.size();
        let start = (Palette::Mono, Area::default());
        let (before, changed) = (y0..=y1).fold(start, |(most, changed), y| {
            let start = ((y - ay) * width + x0 - ax) as usize;
            let from = &src[start..start + (x1 - x0 + 1) as usize];
            let to = self.span(y, x0, x1);
            let Some((first, last)) = differ(to, from) else {
                return (most, changed);
            };
            let row = holds(&to[first..=last]);
            to.copy_from_slice(from);
            let (first, last) = (x0 + first as i32, x0 + last as i32);
            let span = Area::new(first, y, last, y);
            (most.max(row), changed.join(span))
        });
        (before.max(self.palette(changed)), changed)
    }

    /// The pixels of `area` inside the frame, row by row, as
    /// [`Self::blit`] takes them back.
    pub fn copy(&mut self, area: Area) -> Vec<u32> {
        let Some((x0, y0, x1, y1)) = area.clip(self.frame).bounds() else {
            return Vec::new();
        };
        (y0..=y1)
            .flat_map(|y| self.span(y, x0, x1).to_vec())
            .collect()
    }

    /// The most the pixels of `area` hold.
    pub fn palette(&mut self, area: Area) -> Palette {
        let Some((x0, y0, x1, y1)) = area.clip(self.frame).bounds() else {
            return Palette::Mono;
        };
        (y0..=y1)
            .map(|y| holds(self.span(y, x0, x1)))
            .max()
            .unwrap_or(Palette::Mono)
    }

    /// The writable pixels of row `y` from `x0` to `x1`, both inclusive,
    /// which must lie inside the frame.
    pub fn span(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u32] {
        let row = (y - self.origin.1) as usize * self.stride;
        let start = row + (x0 - self.origin.0) as usize;
        &mut self.data[start..=start + (x1 - x0) as usize]
    }
}

/* Utilities for Pixels */

impl Pixels<'_> {
    /// Which of the `steps` along the segment between two dots may stamp
    /// discs within the frame: of a long line seen from near, only those
    /// that show are worth the time.
    fn reached(&self, (a, b): (Dot, Dot), steps: i64) -> RangeInclusive<i64> {
        let room = self.frame.grow(a.1.max(b.1) + 1);
        let Some((x0, y0, x1, y1)) = room.bounds() else {
            return RangeInclusive::new(1, 0);
        };
        let (first, last) = [(a.0.x, b.0.x, x0, x1), (a.0.y, b.0.y, y0, y1)]
            .map(|(from, to, low, high)| {
                let within = low <= from && from <= high;
                let way = i64::from(to) - i64::from(from);
                let at = |edge: i32| {
                    (i64::from(edge) - i64::from(from)) * steps / way
                };
                match (way, within) {
                    (0, false) => (1, 0),
                    (0, true) => (0, steps),
                    _ => (
                        at(low).min(at(high)) - 1,
                        at(low).max(at(high)) + 1,
                    ),
                }
            })
            .into_iter()
            .fold((0, steps), |(first, last), (from, to)| {
                (first.max(from), last.min(to))
            });
        first..=last
    }

    fn disc(&mut self, c: Point, r: i32, op: Op, holes: &[Area]) -> Area {
        (c.y - r..=c.y + r).for_each(|y| {
            let half = isqrt(r * r - (y - c.y) * (y - c.y));
            self.cut(y, (c.x - half, c.x + half), op, holes);
        });
        Area::around(c.x, c.y, r)
    }

    fn cut(&mut self, y: i32, run: (i32, i32), op: Op, holes: &[Area]) {
        let Some((hole, rest)) = holes.split_first() else {
            return self.run(y, run, op);
        };
        let Some((hx0, hx1)) = cross(*hole, y, run) else {
            return self.cut(y, run, op, rest);
        };
        [(run.0, hx0 - 1), (hx1 + 1, run.1)]
            .into_iter()
            .filter(|(a, b)| a <= b)
            .for_each(|part| self.cut(y, part, op, rest));
    }

    fn run(&mut self, y: i32, (x0, x1): (i32, i32), op: Op) {
        let line = Area::new(x0, y, x1, y).clip(self.frame);
        let Some((x0, _, x1, _)) = line.bounds() else {
            return;
        };
        let cells = self.span(y, x0, x1);
        match op {
            Op::Dither(level) => (x0..=x1)
                .zip(cells)
                .filter(|(x, _)| {
                    BAYER[(y & 3) as usize][(x & 3) as usize] < level
                })
                .for_each(|(_, p)| *p = BLACK),
            Op::Darken(color) => cells
                .iter_mut()
                .for_each(|p| *p = darken(*p, color)),
            Op::Set(value) => cells.fill(value),
        }
    }
}

fn cross(hole: Area, y: i32, run: (i32, i32)) -> Option<(i32, i32)> {
    let (x0, y0, x1, y1) = hole.bounds()?;
    let hit = y0 <= y && y <= y1 && x0 <= run.1 && run.0 <= x1;
    hit.then_some((x0, x1))
}

fn darken(pixel: u32, color: u32) -> u32 {
    let channel = |value: u32, shift: u32| (value >> shift) & 0xff;
    [16, 8, 0]
        .into_iter()
        .fold(OPAQUE, |acc, shift| {
            acc | channel(pixel, shift).min(channel(color, shift)) << shift
        })
}

/// Where the first and the last of the pixels are that `new` changes in
/// `old`, if it changes any: most rows change none, which comparing them
/// whole tells at once.
fn differ(old: &[u32], new: &[u32]) -> Option<(usize, usize)> {
    if old == new {
        return None;
    }
    let differs = |(a, b): (&u32, &u32)| (a ^ b) & COLOR != 0;
    let first = old
        .iter()
        .zip(new)
        .position(differs)?;
    let last = old
        .iter()
        .zip(new)
        .rposition(differs)?;
    Some((first, last))
}

/// The most `pixels` hold, told without a branch for each, so that many
/// are looked at together.
fn holds(pixels: &[u32]) -> Palette {
    let (hue, tone) = pixels
        .iter()
        .map(|pixel| pixel & COLOR)
        .fold((0, false), |(hue, tone), color| {
            let grey = (color & 0xff) * 0x0001_0101;
            let mono = (color == 0) | (color == COLOR);
            (hue | (color ^ grey), tone | !mono)
        });
    match (hue, tone) {
        (0, false) => Palette::Mono,
        (0, true) => Palette::Gray,
        _ => Palette::Color,
    }
}

fn isqrt(n: i32) -> i32 {
    (n.max(0) as f64).sqrt() as i32
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::geom::Facing;
    use std::time::Instant;

    #[test]
    fn a_row_holds_the_most_of_its_pixels() {
        let (grey, red) = (0xff80_8080, 0xffd9_3a2b);
        let rows: [(&[u32], Palette); 5] = [
            (&[BLACK, WHITE, 0x0000_0000], Palette::Mono),
            (&[BLACK, grey, WHITE], Palette::Gray),
            (&[grey, red, WHITE], Palette::Color),
            (&[0xffff_ff00], Palette::Color),
            (&[], Palette::Mono),
        ];
        rows.into_iter()
            .for_each(|(row, most)| assert_eq!(holds(row), most, "{row:x?}"));
        let old = [WHITE, BLACK, WHITE, BLACK];
        assert_eq!(differ(&old, &old), None);
        let clear = old.map(|pixel| pixel & COLOR);
        assert_eq!(differ(&old, &clear), None, "alike to the eye");
        let new = [WHITE, WHITE, WHITE, WHITE];
        assert_eq!(differ(&old, &new), Some((1, 3)));
    }

    #[test]
    #[ignore = "a measure, not a test: run it in a release build"]
    fn how_long_a_page_takes() {
        let (w, h) = (1620, 2160);
        let area = Area::sized(0, 0, w, h);
        let page = |shift: usize| -> Vec<u32> {
            (0..(w * h) as usize)
                .map(|n| if (n / 7 + shift) % 23 < 3 { BLACK } else { WHITE })
                .collect()
        };
        let (one, two) = (page(0), page(5));
        let mut data = one.clone();
        let mut laid = |src: &[u32]| {
            let since = Instant::now();
            Pixels::new(&mut data, w as usize, area).blit(area, src);
            since.elapsed()
        };
        let changed = laid(&two);
        let same = laid(&two);
        let since = Instant::now();
        let wide = Area::sized(0, 0, h, w);
        let turned = Facing::Right.pixels(wide, &one, (w, h));
        println!(
            "another page {changed:?}, the same {same:?}, turned {:?}: {}",
            since.elapsed(),
            turned.1.len()
        );
    }

    #[test]
    fn a_segment_stamps_what_shows_of_it_however_long_it_is() {
        let frame = Area::sized(100, 50, 80, 60);
        let whole = |a: Dot, b: Dot| {
            let mut data = canvas(80, 60);
            let mut pixels = Pixels::new(&mut data, 80, frame);
            let (dx, dy) = (b.0.x - a.0.x, b.0.y - a.0.y);
            let steps = dx.abs().max(dy.abs()).max(1);
            (0..=steps).for_each(|i| {
                let x = a.0.x + dx * i / steps;
                let y = a.0.y + dy * i / steps;
                let r = a.1 + (b.1 - a.1) * i / steps;
                pixels.disc(Point::new(x, y), r, Op::Set(BLACK), &[]);
            });
            data
        };
        let drawn = |a: Dot, b: Dot| {
            let mut data = canvas(80, 60);
            Pixels::new(&mut data, 80, frame).segment(
                a,
                b,
                Op::Set(BLACK),
                &[],
            );
            data
        };
        let mut seed = 7u64;
        let mut next = |most: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 33) % most) as i32
        };
        (0..5_000).for_each(|_| {
            let mut dot = |r| {
                let at = Point::new(next(1200) - 400, next(1200) - 400);
                (at, next(r))
            };
            let (a, b) = (dot(12), dot(12));
            assert!(drawn(a, b) == whole(a, b), "{a:?} {b:?}");
        });
        let far = 40_000;
        let (a, b) = (
            (Point::new(-far, 80), 3),
            (Point::new(far, 80), 3),
        );
        let across = drawn(a, b);
        let row = &across[30 * 80..31 * 80];
        assert!(
            row.iter().all(|p| *p == BLACK),
            "a line right across"
        );
    }

    fn canvas(w: i32, h: i32) -> Vec<u32> {
        vec![WHITE; (w * h) as usize]
    }

    #[test]
    fn segments_skip_holes_and_stay_in_frame() {
        let mut data = canvas(40, 20);
        let mut px = Pixels::new(&mut data, 40, Area::sized(0, 0, 40, 20));
        let hole = Area::new(15, 0, 24, 19);
        let a = (Point::new(-5, 10), 3);
        let b = (Point::new(45, 10), 3);
        px.segment(a, b, Op::Set(BLACK), &[hole]);
        assert_eq!(data[10 * 40 + 10], BLACK);
        assert_eq!(data[10 * 40 + 20], WHITE);
        assert_eq!(data[10 * 40 + 30], BLACK);
        assert_eq!(data[0], WHITE);
    }

    #[test]
    fn frames_offset_from_their_origin() {
        let mut data = canvas(10, 10);
        let mut px = Pixels::new(&mut data, 10, Area::sized(100, 200, 10, 10));
        px.fill(Area::new(95, 205, 101, 205), BLACK);
        assert_eq!(&data[50..53], &[BLACK, BLACK, WHITE]);
    }

    #[test]
    fn darken_is_idempotent_and_keeps_black() {
        let yellow = 0xffff_e14d;
        assert_eq!(
            darken(WHITE, yellow),
            darken(darken(WHITE, yellow), yellow)
        );
        assert_eq!(darken(BLACK, yellow), BLACK);
        assert_eq!(
            darken(WHITE, yellow),
            yellow,
            "white takes the tint"
        );
        let grey = 0xff80_8080;
        assert_eq!(
            darken(grey, yellow),
            0xff80_804d,
            "channel by channel"
        );
    }

    #[test]
    fn blit_reports_the_palette_before_and_after() {
        let mut data = canvas(4, 4);
        let frame = Area::sized(0, 0, 4, 4);
        let area = Area::sized(1, 1, 2, 2);
        let mono = [BLACK, WHITE, WHITE, BLACK];
        let (out, _) = Pixels::new(&mut data, 4, frame).blit(area, &mono);
        assert_eq!(out, Palette::Mono);
        assert_eq!(data[5], BLACK);
        let grey = [0xff80_8080, WHITE, WHITE, WHITE];
        let (out, _) = Pixels::new(&mut data, 4, frame).blit(area, &grey);
        assert_eq!(out, Palette::Gray);
        let (out, _) = Pixels::new(&mut data, 4, frame).blit(area, &mono);
        assert_eq!(out, Palette::Gray);
        let red = [0xffd9_3a2b, WHITE, WHITE, WHITE];
        let (out, _) = Pixels::new(&mut data, 4, frame).blit(area, &red);
        assert_eq!(out, Palette::Color);
    }

    #[test]
    fn blit_reports_only_what_changed() {
        let mut data = canvas(4, 4);
        let frame = Area::sized(0, 0, 4, 4);
        let grey = 0xff80_8080;
        data[0] = grey;
        let area = Area::sized(0, 0, 4, 4);
        let mut same: Vec<u32> = data.clone();
        let (out, changed) = Pixels::new(&mut data, 4, frame).blit(area, &same);
        assert!(
            changed.empty(),
            "nothing changed, nothing to refresh"
        );
        assert_eq!(
            out,
            Palette::Mono,
            "the grey that stays is no matter"
        );
        same[10] = BLACK;
        let (out, changed) = Pixels::new(&mut data, 4, frame).blit(area, &same);
        assert_eq!(changed, Area::sized(2, 2, 1, 1));
        assert_eq!(out, Palette::Mono, "ink on white is quick");
    }
}
