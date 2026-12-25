//! # Sheet Module
//!
//! What is printed on the paper of a note, as a template has it: drawings
//! read from the store once and painted under all that is written.

use std::collections::HashMap;
use std::sync::Arc;

use stepanova_core::backdrop::Again;
use stepanova_core::backdrop::Backdrop;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::Hash;
use tiny_skia::PixmapMut;
use tiny_skia::Transform;

use crate::drawing::Drawing;

/* CONSTANTS */

/// How much of a note shows as it opens, upright: its width and height, in
/// points.
pub const SCREEN: (f32, f32) = (509.0, 679.0);
/// The most shapes on a screen of paper, for a tablet to draw it.
pub const SHAPES: usize = 100_000;
/// The most points their paths may go through in all.
pub const POINTS: usize = 2_000_000;
/// Scaled points per point.
const POINT: f64 = 65_536.0;

/* API STRUCTURES */

/// What is printed on a note's paper, the lowest first, and the drawings
/// looked for so far: nothing for one that is not there or does not read.
#[derive(Default)]
pub struct Printed {
    drawings: HashMap<Hash, Option<Arc<Drawing>>>,
    backdrops: Vec<Backdrop>,
}

/* IMPLEMENTATIONS */

impl Printed {
    /// What is printed on the paper of `doc`, none of it read yet.
    pub fn of(doc: &Doc) -> Self {
        let backdrops = doc
            .kids(GlyphID::ROOT)
            .iter()
            .filter_map(|kid| match doc.body(*kid)? {
                Body::Backdrop(backdrop) => Some(*backdrop),
                _ => None,
            })
            .collect();
        Self {
            drawings: HashMap::new(),
            backdrops,
        }
    }

    /// Whether nothing is.
    pub fn is_empty(&self) -> bool {
        self.backdrops.is_empty()
    }

    /// Reads the drawings not looked for yet from what `file` finds.
    pub fn develop<B: AsRef<[u8]>>(
        &mut self,
        mut file: impl FnMut(Hash) -> Option<B>,
    ) {
        self.backdrops
            .iter()
            .for_each(|backdrop| {
                self.drawings
                    .entry(backdrop.drawing)
                    .or_insert_with(|| {
                        let file = file(backdrop.drawing)?;
                        Drawing::read(file.as_ref()).map(Arc::new)
                    });
            });
    }

    /// The part of the paper that shows it: all of each drawing, and, of one
    /// that is there without end, as many as fill a screen and lie under
    /// `ink`, what is written on it, if anything is.
    pub fn area(&self, ink: Option<Rect>) -> Option<Rect> {
        let screen = sheet((0.0, 0.0), SCREEN);
        let filled = ink.map_or(screen, |ink| ink.join(screen));
        self.read()
            .map(|(drawing, again)| {
                let (wide, tall) = drawing.size;
                let one = sheet((0.0, 0.0), drawing.size);
                let tiled = Rect {
                    min: Point::new(
                        whole(filled.min.x, wide, f64::floor),
                        whole(filled.min.y, tall, f64::floor),
                    ),
                    max: Point::new(
                        whole(filled.max.x, wide, f64::ceil),
                        whole(filled.max.y, tall, f64::ceil),
                    ),
                };
                match again {
                    Again::Below => Rect {
                        max: Point::new(one.max.x, tiled.max.y),
                        ..one
                    },
                    Again::Everywhere => tiled,
                    Again::Never => one,
                }
            })
            .reduce(Rect::join)
    }

    /// Paints it on `out`, where `at` takes the points of the paper to.
    pub fn paint(&self, out: &mut PixmapMut, at: Transform) {
        self.read()
            .for_each(|(drawing, again)| drawing.paint(out, at, again));
    }

    /// The drawings read, the lowest first, each with where it is again.
    pub fn read(&self) -> impl Iterator<Item = (&Arc<Drawing>, Again)> {
        self.backdrops
            .iter()
            .filter_map(|backdrop| {
                let read = self
                    .drawings
                    .get(&backdrop.drawing)?;
                Some((read.as_ref()?, backdrop.again))
            })
    }
}

/// The area of `size`, in points, from `at`.
fn sheet(at: (f32, f32), size: (f32, f32)) -> Rect {
    let point = |x: f32, y: f32| Point::new(sp(x), sp(y));
    Rect {
        max: point(at.0 + size.0, at.1 + size.1),
        min: point(at.0, at.1),
    }
}

/// How many times `drawing` is on a screen of paper, there again as `again`
/// says.
pub fn times(drawing: &Drawing, again: Again) -> usize {
    let fits = |screen: f32, size: f32| (screen / size).ceil() as usize;
    let (across, down) = (
        fits(SCREEN.0, drawing.size.0),
        fits(SCREEN.1, drawing.size.1),
    );
    match again {
        Again::Everywhere => across.saturating_mul(down),
        Again::Below => down,
        Again::Never => 1,
    }
}

/// `at` moved to the edge of a tile `size` points long, as `round` says.
fn whole(at: Sp, size: f32, round: fn(f64) -> f64) -> Sp {
    let size = f64::from(size) * POINT;
    Sp((round(at.0 as f64 / size) * size) as i64)
}

fn sp(points: f32) -> Sp {
    Sp((f64::from(points) * POINT) as i64)
}

#[cfg(test)]
mod test {
    use super::*;

    use std::cell::Cell;

    use stepanova_core::edit::Edit;
    use stepanova_core::glyph::Tree;
    use tiny_skia::Color;
    use tiny_skia::Pixmap;

    const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" \
                       viewBox=\"0 0 10 10\"><path d=\"M0 0H5V10H0Z\" \
                       fill=\"#ff0000\"/></svg>";

    /// A note with `backdrops` on its paper.
    fn note(backdrops: &[Backdrop]) -> Doc {
        let mut doc = Doc::new(Body::Canvas);
        backdrops
            .iter()
            .for_each(|backdrop| {
                let id = GlyphID(doc.next());
                let edit = Edit::insert(
                    GlyphID::ROOT,
                    0,
                    Tree::leaf(id, Body::Backdrop(*backdrop)),
                );
                doc.apply(&edit).unwrap();
            });
        doc
    }

    fn backdrop(svg: &str, again: Again) -> Backdrop {
        let drawing = Hash::of(svg.as_bytes());
        Backdrop {
            source: drawing,
            drawing,
            again,
        }
    }

    #[test]
    fn it_is_read_once_and_painted_where_the_paper_is() {
        let doc = note(&[backdrop(SVG, Again::Everywhere)]);
        let mut printed = Printed::of(&doc);
        assert!(!printed.is_empty() && printed.area(None).is_none());
        let asked = Cell::new(0);
        let file = |_| {
            asked.set(asked.get() + 1);
            Some(SVG.as_bytes())
        };
        printed.develop(file);
        printed.develop(file);
        assert_eq!(asked.get(), 1);
        let mut out = Pixmap::new(40, 40).unwrap();
        printed.paint(&mut out.as_mut(), Transform::from_scale(2.0, 2.0));
        let at = |x, y| out.pixel(x, y).unwrap();
        assert_eq!(at(3, 30), at(23, 3), "every tile alike");
        assert!(at(3, 3).red() == 255 && at(13, 3).alpha() == 0);
    }

    #[test]
    fn it_covers_a_screen_and_all_that_is_written_on_it() {
        let area = |again, ink| {
            let mut printed = Printed::of(&note(&[backdrop(SVG, again)]));
            printed.develop(|_| Some(SVG));
            printed.area(ink).unwrap()
        };
        assert_eq!(
            area(Again::Never, None),
            sheet((0.0, 0.0), (10.0, 10.0))
        );
        let below = area(Again::Below, None);
        assert_eq!(below, sheet((0.0, 0.0), (10.0, 680.0)));
        let ink = Some(sheet((-15.0, 700.0), (20.0, 95.0)));
        assert_eq!(area(Again::Below, ink).max.y, sp(800.0));
        let every = area(Again::Everywhere, ink);
        assert_eq!(every, sheet((-20.0, 0.0), (530.0, 800.0)));
    }

    #[test]
    fn a_drawing_that_is_missing_or_unread_shows_nothing() {
        assert!(Printed::of(&Doc::new(Body::Canvas)).is_empty());
        let backdrops = [
            backdrop("nothing", Again::Never),
            backdrop(SVG, Again::Never),
        ];
        let mut printed = Printed::of(&note(&backdrops));
        let found = Hash::of(b"nothing");
        printed.develop(|hash| (hash == found).then_some("nothing"));
        let mut out = Pixmap::new(10, 10).unwrap();
        out.fill(Color::WHITE);
        let blank = out.clone();
        printed.paint(&mut out.as_mut(), Transform::identity());
        assert_eq!(out, blank);
    }
}
