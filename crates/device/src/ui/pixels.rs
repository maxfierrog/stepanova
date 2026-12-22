//! # Pixels Module
//!
//! Writes into a block of RGB32 pixels that stands for an area of the panel:
//! the framebuffer itself, or a strip being prepared for it. Ink is stamped as
//! runs of discs the same way wherever it lands, so a stroke drawn wet on the
//! panel and later redrawn into a strip covers exactly the same pixels.

use crate::ui::geom::Area;
use crate::ui::geom::Dot;
use crate::ui::geom::Point;

/* CONSTANTS */

/// Opaque white.
pub(crate) const WHITE: u32 = 0xffff_ffff;

/// Opaque black.
pub(crate) const BLACK: u32 = 0xff00_0000;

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
pub(crate) enum Op {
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
pub(crate) enum Palette {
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
pub(crate) struct Pixels<'a> {
    data: &'a mut [u32],
    origin: (i32, i32),
    stride: usize,
    frame: Area,
}

/* IMPLEMENTATIONS */

impl<'a> Pixels<'a> {
    /// Pixels for `frame`, whose top left pixel is `data[0]`.
    pub(crate) fn new(data: &'a mut [u32], stride: usize, frame: Area) -> Self {
        let (x, y, _, _) = frame.bounds().unwrap_or_default();
        Self {
            origin: (x, y),
            stride,
            frame,
            data,
        }
    }

    /// The same pixels, writable only inside `area`.
    pub(crate) fn within(&mut self, area: Area) -> Pixels<'_> {
        Pixels {
            frame: self.frame.clip(area),
            origin: self.origin,
            stride: self.stride,
            data: self.data,
        }
    }

    /// The area these pixels may write.
    pub(crate) fn frame(&self) -> Area {
        self.frame
    }

    /// Sets every pixel of `area` to `value`.
    pub(crate) fn fill(&mut self, area: Area, value: u32) {
        let Some((x0, y0, x1, y1)) = area.clip(self.frame).bounds() else {
            return;
        };
        (y0..=y1).for_each(|y| self.run(y, (x0, x1), Op::Set(value)));
    }

    /// Stamps discs from `a` to `b`, tapering between their radii, except
    /// inside `holes`. Returns the area the stamps may have changed.
    pub(crate) fn segment(
        &mut self,
        a: Dot,
        b: Dot,
        op: Op,
        holes: &[Area],
    ) -> Area {
        let (dx, dy) = (b.0.x - a.0.x, b.0.y - a.0.y);
        let steps = dx.abs().max(dy.abs()).max(1);
        (0..=steps)
            .map(|i| {
                let x = a.0.x + dx * i / steps;
                let y = a.0.y + dy * i / steps;
                let r = a.1 + (b.1 - a.1) * i / steps;
                self.disc(Point::new(x, y), r, op, holes)
            })
            .fold(Area::default(), Area::join)
    }

    /// Copies `src`, the pixels of `area` row by row, and reports the most
    /// that the pixels replaced and the pixels written hold.
    /// Copies `src`, laid out row by row as `area`, over the pixels it
    /// covers, leaving those under its clear pixels as they are.
    pub(crate) fn lay(&mut self, area: Area, src: &[u32]) {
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
    pub(crate) fn blit(&mut self, area: Area, src: &[u32]) -> (Palette, Area) {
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
            let (row, span) = differ(to, from);
            to.copy_from_slice(from);
            let span = span.map_or(Area::default(), |(first, last)| {
                Area::sized(x0 + first as i32, y, (last - first + 1) as i32, 1)
            });
            (most.max(row), changed.join(span))
        });
        (before.max(self.palette(changed)), changed)
    }

    /// The pixels of `area` inside the frame, row by row, as
    /// [`Self::blit`] takes them back.
    pub(crate) fn copy(&mut self, area: Area) -> Vec<u32> {
        let Some((x0, y0, x1, y1)) = area.clip(self.frame).bounds() else {
            return Vec::new();
        };
        (y0..=y1)
            .flat_map(|y| self.span(y, x0, x1).to_vec())
            .collect()
    }

    /// The most the pixels of `area` hold.
    pub(crate) fn palette(&mut self, area: Area) -> Palette {
        let Some((x0, y0, x1, y1)) = area.clip(self.frame).bounds() else {
            return Palette::Mono;
        };
        (y0..=y1)
            .filter_map(|y| {
                self.span(y, x0, x1)
                    .iter()
                    .map(|p| kind(*p))
                    .max()
            })
            .max()
            .unwrap_or(Palette::Mono)
    }

    /// The writable pixels of row `y` from `x0` to `x1`, both inclusive,
    /// which must lie inside the frame.
    pub(crate) fn span(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u32] {
        let row = (y - self.origin.1) as usize * self.stride;
        let start = row + (x0 - self.origin.0) as usize;
        &mut self.data[start..=start + (x1 - x0) as usize]
    }
}

/* Utilities for Pixels */

impl Pixels<'_> {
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

/// The most the pixels of `old` that `new` changes held, and where the
/// first and last of them are.
fn differ(old: &[u32], new: &[u32]) -> (Palette, Option<(usize, usize)>) {
    old.iter()
        .zip(new)
        .enumerate()
        .filter(|(_, (a, b))| (**a ^ **b) & COLOR != 0)
        .fold(
            (Palette::Mono, None),
            |(most, span), (i, (a, _))| {
                let span = span.map_or((i, i), |(first, _)| (first, i));
                (most.max(kind(*a)), Some(span))
            },
        )
}

fn kind(pixel: u32) -> Palette {
    let [b, g, r, _] = pixel.to_le_bytes();
    match (pixel & COLOR, r == g && g == b) {
        (0 | COLOR, _) => Palette::Mono,
        (_, true) => Palette::Gray,
        (_, false) => Palette::Color,
    }
}

fn isqrt(n: i32) -> i32 {
    (n.max(0) as f64).sqrt() as i32
}

#[cfg(test)]
mod test {
    use super::*;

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

    #[test]
    fn within_limits_writes() {
        let mut data = canvas(10, 1);
        let mut px = Pixels::new(&mut data, 10, Area::sized(0, 0, 10, 1));
        px.within(Area::new(2, 0, 3, 0))
            .fill(Area::sized(0, 0, 10, 1), BLACK);
        assert_eq!(&data[1..5], &[WHITE, BLACK, BLACK, WHITE]);
    }
}
