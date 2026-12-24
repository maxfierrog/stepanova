//! # Geometry Module
//!
//! Integer panel geometry: points, the dots a stroke is stamped with, and
//! areas (inclusive rectangles of pixels) that track what needs repainting.

/* CONSTANTS */

/// The panel of the reMarkable Paper Pro, in pixels: every frame the app
/// draws lies within it.
pub const PANEL: (i32, i32) = (1620, 2160);

/// How tall the screen is while it is `wide` across: the panel is one way
/// up or the other.
pub const fn tall(wide: i32) -> i32 {
    PANEL.0 + PANEL.1 - wide
}

/* TYPE ALIASES */

/// A point with a radius, in pixels: one stamp of a stroke.
pub type Dot = (Point, i32);

/* ENUMERATIONS */

/// How the screen is turned on the panel, as the person holds the tablet:
/// which of the panel's edges is the top of what they see. The app works
/// in the screen's coordinates; the screen thread and the input readers
/// turn them to and from the panel's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Facing {
    /// The panel's top: as the panel is made, portrait.
    #[default]
    Up,
    /// The panel's right edge: the tablet turned a quarter to the left.
    Right,
    /// The panel's bottom: upside down.
    Down,
    /// The panel's left edge: the tablet turned a quarter to the right.
    Left,
}

/* API STRUCTURES */

/// A position on the panel, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    /// How far right.
    pub x: i32,
    /// How far down.
    pub y: i32,
}

/// A rectangle of pixels, inclusive of both corners, or nothing at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Area {
    bounds: Option<(i32, i32, i32, i32)>,
}

/* IMPLEMENTATIONS */

impl Facing {
    /// Every turn, a quarter more each, clockwise.
    pub const ALL: [Facing; 4] = [
        Facing::Up,
        Facing::Right,
        Facing::Down,
        Facing::Left,
    ];

    /// The screen's size, as turned, on a panel `panel` wide and high.
    pub fn size(self, panel: (i32, i32)) -> (i32, i32) {
        match self {
            Facing::Up | Facing::Down => panel,
            Facing::Right | Facing::Left => (panel.1, panel.0),
        }
    }

    /// Where the screen's point `p` lies on a panel `panel` wide and high.
    pub fn panel(self, p: Point, (w, h): (i32, i32)) -> Point {
        match self {
            Facing::Right => Point::new(w - 1 - p.y, p.x),
            Facing::Down => Point::new(w - 1 - p.x, h - 1 - p.y),
            Facing::Left => Point::new(p.y, h - 1 - p.x),
            Facing::Up => p,
        }
    }

    /// Where the panel's point `p` lies on the screen, on a panel `panel`
    /// wide and high.
    pub fn screen(self, p: Point, (w, h): (i32, i32)) -> Point {
        match self {
            Facing::Right => Point::new(p.y, w - 1 - p.x),
            Facing::Down => Point::new(w - 1 - p.x, h - 1 - p.y),
            Facing::Left => Point::new(h - 1 - p.y, p.x),
            Facing::Up => p,
        }
    }

    /// The panel's pixels under the screen's area `a`.
    pub fn area(self, a: Area, panel: (i32, i32)) -> Area {
        let Some((x0, y0, x1, y1)) = a.bounds() else {
            return a;
        };
        let (p, q) = (
            self.panel(Point::new(x0, y0), panel),
            self.panel(Point::new(x1, y1), panel),
        );
        Area::new(
            p.x.min(q.x),
            p.y.min(q.y),
            p.x.max(q.x),
            p.y.max(q.y),
        )
    }

    /// The screen's dot `dot` as the panel shows it.
    pub fn dot(self, (at, r): Dot, panel: (i32, i32)) -> Dot {
        (self.panel(at, panel), r)
    }

    /// The pixels `src` of the screen's area `area`, row by row, laid out
    /// as the panel holds them, and the panel's area they cover.
    pub fn pixels(
        self,
        area: Area,
        src: &[u32],
        panel: (i32, i32),
    ) -> (Area, Vec<u32>) {
        let turned = self.area(area, panel);
        let (Some((ax, ay, ..)), Some((x0, y0, ..))) =
            (area.bounds(), turned.bounds())
        else {
            return (turned, Vec::new());
        };
        let width = area.size().0;
        let at = |x, y| {
            let on = self.screen(Point::new(x, y), panel);
            (on.y - ay) * width + on.x - ax
        };
        let (wide, tall) = turned.size();
        let mut pixels = vec![0; (wide * tall) as usize];
        pixels
            .chunks_mut(wide as usize)
            .zip(y0..)
            .for_each(|(row, y)| {
                let (from, next) = (at(x0, y), at(x0 + 1, y));
                let step = (next - from) as isize;
                row.iter_mut()
                    .zip(0..)
                    .for_each(|(pixel, n)| {
                        *pixel = src[(from as isize + n * step) as usize];
                    });
            });
        (turned, pixels)
    }
}

impl Point {
    /// The point at `(x, y)`.
    pub fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// The distance to `other`, in pixels.
    pub fn gap(self, other: Point) -> f64 {
        let dx = f64::from(self.x - other.x);
        let dy = f64::from(self.y - other.y);
        dx.hypot(dy)
    }
}

impl Area {
    /// The rectangle from `(x0, y0)` to `(x1, y1)`, both inclusive.
    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Area {
        Area {
            bounds: Some((x0, y0, x1, y1)),
        }
    }

    /// The `w` by `h` rectangle whose top left pixel is `(x, y)`.
    pub const fn sized(x: i32, y: i32, w: i32, h: i32) -> Area {
        Area::new(x, y, x + w - 1, y + h - 1)
    }

    /// The square of half-side `r` centred on `(x, y)`.
    pub fn around(x: i32, y: i32, r: i32) -> Area {
        Area::new(x - r, y - r, x + r, y + r)
    }

    /// The corners, unless the area is empty.
    pub fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
        self.bounds
    }

    /// Whether the area holds no pixel.
    pub fn empty(&self) -> bool {
        self.bounds.is_none()
    }

    /// Width and height in pixels.
    pub fn size(&self) -> (i32, i32) {
        self.bounds
            .map_or((0, 0), |(x0, y0, x1, y1)| {
                (x1 - x0 + 1, y1 - y0 + 1)
            })
    }

    /// The number of pixels covered.
    pub fn pixels(&self) -> i64 {
        let (w, h) = self.size();
        i64::from(w) * i64::from(h)
    }

    /// Smallest area covering both `self` and `other`.
    pub fn join(self, other: Area) -> Area {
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
    pub fn clip(self, other: Area) -> Area {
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
    pub fn grow(self, by: i32) -> Area {
        let bounds = self
            .bounds
            .map(|(x0, y0, x1, y1)| (x0 - by, y0 - by, x1 + by, y1 + by))
            .filter(|(x0, y0, x1, y1)| x0 <= x1 && y0 <= y1);
        Area { bounds }
    }

    /// The four sides of an outline of it, `thick` pixels thick, inside it,
    /// as far as they fall on `screen`.
    pub fn sides(self, thick: i32, screen: Area) -> Vec<Area> {
        let Some((x0, y0, x1, y1)) = self.bounds else {
            return Vec::new();
        };
        let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
        [
            Area::sized(x0, y0, w, thick),
            Area::sized(x0, y1 + 1 - thick, w, thick),
            Area::sized(x0, y0, thick, h),
            Area::sized(x1 + 1 - thick, y0, thick, h),
        ]
        .into_iter()
        .map(|side| side.clip(screen))
        .filter(|side| !side.empty())
        .collect()
    }

    /// The area moved by `(dx, dy)`.
    pub fn shift(self, dx: i32, dy: i32) -> Area {
        let bounds = self
            .bounds
            .map(|(x0, y0, x1, y1)| (x0 + dx, y0 + dy, x1 + dx, y1 + dy));
        Area { bounds }
    }

    /// Whether `p` lies inside the area.
    pub fn contains(&self, p: Point) -> bool {
        self.bounds
            .is_some_and(|(x0, y0, x1, y1)| {
                (x0..=x1).contains(&p.x) && (y0..=y1).contains(&p.y)
            })
    }

    /// Whether the two areas share any pixel.
    pub fn meets(&self, other: Area) -> bool {
        !self.clip(other).empty()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn turns_map_the_screen_onto_the_panel_and_back() {
        let panel = (6, 4);
        Facing::ALL
            .into_iter()
            .for_each(|turn| {
                let (w, h) = turn.size(panel);
                (0..h).for_each(|y| {
                    (0..w).for_each(|x| {
                        let p = Point::new(x, y);
                        let on = turn.panel(p, panel);
                        assert!(
                            on.x < panel.0 && on.y < panel.1,
                            "{turn:?} {p:?}"
                        );
                        assert_eq!(turn.screen(on, panel), p, "{turn:?}");
                    });
                });
            });
        let top = Facing::Right.panel(Point::new(0, 0), panel);
        assert_eq!(
            top,
            Point::new(5, 0),
            "the screen's corner at the top right"
        );
        let area = Area::sized(1, 1, 2, 1);
        let (turned, pixels) = Facing::Right.pixels(area, &[7, 8], panel);
        assert_eq!(turned, Facing::Right.area(area, panel));
        let first = Facing::Right.panel(Point::new(1, 1), panel);
        let (x0, y0, ..) = turned.bounds().unwrap();
        let at = ((first.y - y0) * turned.size().0 + first.x - x0) as usize;
        assert_eq!(pixels[at], 7, "each pixel where its point lands");
    }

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
