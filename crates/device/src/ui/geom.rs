//! # Geometry Module
//!
//! Integer panel geometry: points, the dots a stroke is stamped with, and
//! areas (inclusive rectangles of pixels) that track what needs repainting.

/* CONSTANTS */

/// The panel of the reMarkable Paper Pro, in pixels: every frame the app
/// draws lies within it.
pub(crate) const PANEL: (i32, i32) = (1620, 2160);

/* TYPE ALIASES */

/// A point with a radius, in pixels: one stamp of a stroke.
pub(crate) type Dot = (Point, i32);

/* API STRUCTURES */

/// A position on the panel, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Point {
    pub(crate) x: i32,
    pub(crate) y: i32,
}

/// A rectangle of pixels, inclusive of both corners, or nothing at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Area {
    bounds: Option<(i32, i32, i32, i32)>,
}

/* IMPLEMENTATIONS */

impl Point {
    /// The point at `(x, y)`.
    pub(crate) fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// The distance to `other`, in pixels.
    pub(crate) fn gap(self, other: Point) -> f64 {
        let dx = f64::from(self.x - other.x);
        let dy = f64::from(self.y - other.y);
        dx.hypot(dy)
    }
}

impl Area {
    /// The rectangle from `(x0, y0)` to `(x1, y1)`, both inclusive.
    pub(crate) fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Area {
        Area {
            bounds: Some((x0, y0, x1, y1)),
        }
    }

    /// The `w` by `h` rectangle whose top left pixel is `(x, y)`.
    pub(crate) fn sized(x: i32, y: i32, w: i32, h: i32) -> Area {
        Area::new(x, y, x + w - 1, y + h - 1)
    }

    /// The square of half-side `r` centred on `(x, y)`.
    pub(crate) fn around(x: i32, y: i32, r: i32) -> Area {
        Area::new(x - r, y - r, x + r, y + r)
    }

    /// The corners, unless the area is empty.
    pub(crate) fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
        self.bounds
    }

    /// Whether the area holds no pixel.
    pub(crate) fn empty(&self) -> bool {
        self.bounds.is_none()
    }

    /// Width and height in pixels.
    pub(crate) fn size(&self) -> (i32, i32) {
        self.bounds
            .map_or((0, 0), |(x0, y0, x1, y1)| {
                (x1 - x0 + 1, y1 - y0 + 1)
            })
    }

    /// The number of pixels covered.
    pub(crate) fn pixels(&self) -> i64 {
        let (w, h) = self.size();
        i64::from(w) * i64::from(h)
    }

    /// Smallest area covering both `self` and `other`.
    pub(crate) fn join(self, other: Area) -> Area {
        let bounds = match (self.bounds, other.bounds) {
            (Some(a), Some(b)) => Some((
                a.0.min(b.0),
                a.1.min(b.1),
                a.2.max(b.2),
                a.3.max(b.3),
            )),
            (a, b) => a.or(b),
        };
        Area { bounds }
    }

    /// The pixels shared with `other`.
    pub(crate) fn clip(self, other: Area) -> Area {
        let bounds = match (self.bounds, other.bounds) {
            (Some(a), Some(b)) => Some((
                a.0.max(b.0),
                a.1.max(b.1),
                a.2.min(b.2),
                a.3.min(b.3),
            )),
            _ => None,
        };
        let bounds = bounds.filter(|(x0, y0, x1, y1)| x0 <= x1 && y0 <= y1);
        Area { bounds }
    }

    /// The area grown by `by` pixels on every side (shrunk when negative).
    pub(crate) fn grow(self, by: i32) -> Area {
        let bounds = self
            .bounds
            .map(|(x0, y0, x1, y1)| (x0 - by, y0 - by, x1 + by, y1 + by))
            .filter(|(x0, y0, x1, y1)| x0 <= x1 && y0 <= y1);
        Area { bounds }
    }

    /// The area moved by `(dx, dy)`.
    pub(crate) fn shift(self, dx: i32, dy: i32) -> Area {
        let bounds = self
            .bounds
            .map(|(x0, y0, x1, y1)| (x0 + dx, y0 + dy, x1 + dx, y1 + dy));
        Area { bounds }
    }

    /// Whether `p` lies inside the area.
    pub(crate) fn contains(&self, p: Point) -> bool {
        self.bounds
            .is_some_and(|(x0, y0, x1, y1)| {
                (x0..=x1).contains(&p.x) && (y0..=y1).contains(&p.y)
            })
    }

    /// Whether the two areas share any pixel.
    pub(crate) fn meets(&self, other: Area) -> bool {
        !self.clip(other).empty()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn join_covers_both() {
        let a = Area::around(10, 10, 2);
        let b = Area::around(20, 5, 1);
        assert_eq!(a.join(b), Area::new(8, 4, 21, 12));
        assert_eq!(Area::default().join(a), a);
    }

    #[test]
    fn clip_keeps_the_overlap_or_nothing() {
        let a = Area::new(0, 0, 10, 10);
        assert_eq!(
            a.clip(Area::new(5, 5, 20, 20)),
            Area::new(5, 5, 10, 10)
        );
        assert!(
            a.clip(Area::new(11, 0, 20, 10))
                .empty()
        );
        assert!(a.clip(Area::default()).empty());
    }

    #[test]
    fn meets_contains_and_sizes() {
        let a = Area::sized(0, 0, 11, 11);
        assert!(a.meets(Area::new(10, 10, 20, 20)));
        assert!(!a.meets(Area::new(11, 0, 20, 10)));
        assert!(a.contains(Point::new(10, 0)));
        assert!(
            !a.grow(-1)
                .contains(Point::new(10, 0))
        );
        assert_eq!(a.size(), (11, 11));
        assert_eq!(a.pixels(), 121);
        assert!(
            Area::sized(0, 0, 2, 2)
                .grow(-1)
                .empty()
        );
    }
}
