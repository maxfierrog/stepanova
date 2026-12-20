//! # Geometry Module
//!
//! Document coordinates. Positions and lengths are integers in sp, 1/65536 of
//! a PostScript point, fine enough that PDF, formula, and CSS lengths all
//! convert exactly. A [`Scale`] maps sp to panel pixels and back; a pixel
//! stored as sp always maps back to the same pixel.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;

/* CONSTANTS */

/// One PostScript point (1/72 in), in sp.
pub const BP: i64 = 65_536;

/// One inch, in sp.
pub const INCH: i64 = 72 * BP;

/// The magnitude no stored coordinate may reach.
pub const LIMIT: i64 = 1 << 62;

const DPI: i64 = 229;

/* API STRUCTURES */

/// A length or coordinate in sp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sp(pub i64);

/// A position in sp, with y growing downward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Point {
    /// Horizontal position.
    pub x: Sp,
    /// Vertical position.
    pub y: Sp,
}

/// A rectangle from `min` up to, but not including, `max`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    /// Its top left corner.
    pub min: Point,
    /// Its bottom right corner, just outside it.
    pub max: Point,
}

/// A mapping from sp to pixels: `px = floor(sp × num / den)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    num: i64,
    den: i64,
}

/* IMPLEMENTATIONS */

impl Point {
    /// The point at `(x, y)`.
    pub fn new(x: Sp, y: Sp) -> Self {
        Self { x, y }
    }
}

impl Scale {
    /// The Paper Pro's 229 dpi panel at 100 %.
    pub const PANEL: Scale = Scale {
        num: DPI,
        den: INCH,
    };

    /// The panel at `percent` % zoom.
    pub fn zoom(percent: u32) -> Scale {
        Scale {
            num: DPI * i64::from(percent.max(1)),
            den: INCH * 100,
        }
    }

    /// The pixel holding `sp`.
    pub fn px(&self, sp: Sp) -> i64 {
        let wide = i128::from(sp.0) * i128::from(self.num);
        wide.div_euclid(i128::from(self.den)) as i64
    }

    /// The smallest sp inside pixel `px`, so that `px(sp(p)) == p`.
    pub fn sp(&self, px: i64) -> Sp {
        let wide = -i128::from(px) * i128::from(self.den);
        Sp(-(wide.div_euclid(i128::from(self.num))) as i64)
    }

    /// Pixels per sp, as a numerator over a denominator.
    pub fn ratio(&self) -> (i64, i64) {
        (self.num, self.den)
    }
}

impl Encode for Sp {
    fn encode(&self, w: &mut Writer) {
        w.int(self.0);
    }
}

impl Decode for Sp {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let value = r.int()?;
        match value.unsigned_abs() < LIMIT.unsigned_abs() {
            true => Ok(Sp(value)),
            false => Err(Error::Range),
        }
    }
}

impl Encode for Point {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.x);
        w.put(&self.y);
    }
}

impl Decode for Point {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Point::new(r.get()?, r.get()?))
    }
}

impl Rect {
    /// Whether `p` lies inside.
    pub fn holds(&self, p: Point) -> bool {
        let across = self.min.x <= p.x && p.x < self.max.x;
        across && self.min.y <= p.y && p.y < self.max.y
    }
}

impl Encode for Rect {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.min);
        w.put(&self.max);
    }
}

impl Decode for Rect {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let (min, max): (Point, Point) = (r.get()?, r.get()?);
        match min.x <= max.x && min.y <= max.y {
            true => Ok(Rect { min, max }),
            false => Err(Error::Range),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn pixels_round_trip_through_sp() {
        let scale = Scale::PANEL;
        (-3000..3000).for_each(|px| assert_eq!(scale.px(scale.sp(px)), px));
        assert_eq!(scale.px(Sp(INCH)), DPI);
        assert_eq!(scale.px(Sp(-1)), -1);
        let double = Scale::zoom(200);
        (-3000..3000).for_each(|px| assert_eq!(double.px(double.sp(px)), px));
        assert_eq!(double.px(Sp(INCH)), 2 * DPI);
        assert_eq!(Scale::zoom(100).px(Sp(INCH)), DPI);
    }

    #[test]
    fn coordinates_beyond_the_limit_are_refused() {
        let mut w = Writer::new();
        w.int(LIMIT);
        let out = Sp::decode(&mut Reader::new(&w.finish()));
        assert_eq!(out, Err(Error::Range));
    }
}
