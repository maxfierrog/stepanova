//! # Capture Module
//!
//! Turning a selection into a portal, and a portal into an edit. A lasso or
//! rectangle drawn over a surface covers the strokes at least half of whose
//! spots it holds, and the portals at least half of whose frame (its
//! corners and its centre, where it sits) it holds; other kinds wait.
//! Capturing deep copies what it covers into a new portal's snap, portals
//! kept whole, so they still lead to their own sources, moved so that the
//! shape's bounds start at the origin, with the shape as the portal's mask
//! and the snap's digest as what was taken. Copy and Link make the same
//! portal but for its linked bit. Pasting gives the portal fresh ids from
//! the destination and the place it lands at.

use std::iter;

use crate::digest::subtree;
use crate::edit::Edit;
use crate::geom::Place;
use crate::geom::Point;
use crate::geom::Shape;
use crate::geom::Sp;
use crate::glyph::Body;
use crate::glyph::Doc;
use crate::glyph::GlyphID;
use crate::glyph::Tree;
use crate::hash::DocID;
use crate::path::Path;
use crate::path::Selector;
use crate::portal::Form;
use crate::portal::Origin;
use crate::portal::Portal;
use crate::portal::Stamped;
use crate::version::Stamp;

/* API STRUCTURES */

/// Where a capture comes from: the document, the version of it the copy
/// is taken from, a line citing it, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// The version taken.
    pub version: Stamped,
    /// A line naming the document.
    pub cite: String,
    /// The document.
    pub doc: DocID,
    /// When it is taken.
    pub when: Stamp,
}

/* IMPLEMENTATIONS */

/// The glyphs among the kids of `owner` that `shape` covers, in z-order.
pub fn covers(doc: &Doc, owner: GlyphID, shape: &Shape) -> Vec<GlyphID> {
    doc.kids(owner)
        .iter()
        .copied()
        .filter(|kid| covered(doc, *kid, shape))
        .collect()
}

/// A portal holding `kids`, the glyphs of `owner` of `doc` that `shape`
/// covers, over `under` if there is something under them, such as an image
/// of the page it was drawn on, filling the shape's bounds; taken from
/// `source`, linked if `linked`; none if it holds nothing, or if `shape`
/// is a lasso of fewer than three points, which no reader would take. Its
/// ids start from 1, for [`paste`] to replace.
pub fn capture(
    doc: &Doc,
    (owner, under): (GlyphID, Option<Body>),
    (shape, kids): (&Shape, &[GlyphID]),
    source: &Source,
    linked: bool,
) -> Option<Tree> {
    let thin = matches!(shape, Shape::Lasso(points) if points.len() < 3);
    if thin || (kids.is_empty() && under.is_none()) {
        return None;
    }
    let bounds = shape.bounds();
    let back = -bounds.min;
    let copies = under
        .map(|body| Tree::leaf(GlyphID(0), body))
        .into_iter()
        .chain(
            kids.iter()
                .filter_map(|kid| moved(&doc.tree_of(*kid)?, back)),
        )
        .collect();
    let snap = Tree {
        kids: copies,
        ..Tree::leaf(GlyphID(0), Body::Snap)
    };
    let portal = Portal {
        origin: Origin {
            version: source.version,
            cite: source.cite.clone(),
            path: Path {
                sel: Selector::Shape(shape.clone()),
                chain: chain(doc, owner),
                doc: source.doc,
            },
            when: source.when,
        },
        mask: vec![shape.moved(back)],
        taken: subtree(&snap),
        form: Form::Region,
        linked,
    };
    let tree = Tree {
        kids: vec![snap],
        ..Tree::leaf(GlyphID(0), Body::Portal(Box::new(portal)))
    };
    Some(numbered(tree, &mut 1))
}

/// The edit that pastes `entry` into `doc` as kid `at` of `parent`, with
/// fresh ids, sitting at `place`.
pub fn paste(
    doc: &Doc,
    parent: GlyphID,
    at: u32,
    entry: &Tree,
    place: Place,
) -> Edit {
    let tree = Tree {
        place,
        ..numbered(entry.clone(), &mut doc.next())
    };
    Edit::Insert { parent, tree, at }
}

/// Whether `shape` covers glyph `id` of `doc`.
pub fn covered(doc: &Doc, id: GlyphID, shape: &Shape) -> bool {
    match doc.body(id) {
        Some(Body::Stroke(stroke)) => {
            let spots: Vec<Point> = stroke
                .spots()
                .map(|spot| spot.at)
                .collect();
            mostly(&spots, shape)
        },
        Some(Body::Portal(portal)) => {
            let Some(frame) = portal.frame() else {
                return false;
            };
            let place = doc
                .place(id)
                .unwrap_or(Place::IDENTITY);
            let (min, max) = (frame.min, frame.max);
            let mid = Point::new(
                Sp((min.x.0 + max.x.0) / 2),
                Sp((min.y.0 + max.y.0) / 2),
            );
            let points = [
                min,
                Point::new(max.x, min.y),
                max,
                Point::new(min.x, max.y),
                mid,
            ]
            .map(|at| place.apply(at));
            mostly(&points, shape)
        },
        Some(
            Body::Highlight(_)
            | Body::Session(_)
            | Body::Raster(_)
            | Body::Reply(_)
            | Body::Turn(_)
            | Body::Canvas
            | Body::Pdf(_)
            | Body::Page
            | Body::Opaque(_)
            | Body::Snap,
        )
        | None => false,
    }
}

/// Whether `shape` holds at least half of `points`, and there are some.
fn mostly(points: &[Point], shape: &Shape) -> bool {
    let bounds = shape.bounds();
    let inside = points
        .iter()
        .filter(|at| bounds.holds(**at) && shape.holds(**at))
        .count();
    !points.is_empty() && 2 * inside >= points.len()
}

/// `tree` moved by `by`: a stroke's spots moved, a portal's place moved,
/// and anything else left out.
fn moved(tree: &Tree, by: Point) -> Option<Tree> {
    match &tree.body {
        Body::Stroke(stroke) => Some(Tree {
            body: Body::Stroke(stroke.moved(by)),
            ..tree.clone()
        }),
        Body::Portal(_) => Some(Tree {
            place: tree.place.moved(by),
            ..tree.clone()
        }),
        Body::Highlight(_)
        | Body::Session(_)
        | Body::Raster(_)
        | Body::Reply(_)
        | Body::Turn(_)
        | Body::Canvas
        | Body::Pdf(_)
        | Body::Page
        | Body::Opaque(_)
        | Body::Snap => None,
    }
}

/// The ids from the root's kid down to `id`.
fn chain(doc: &Doc, id: GlyphID) -> Vec<GlyphID> {
    let mut chain: Vec<GlyphID> = iter::successors(Some(id), |at| {
        (*at != GlyphID::ROOT)
            .then(|| doc.up(*at))
            .flatten()
    })
    .take_while(|at| *at != GlyphID::ROOT)
    .collect();
    chain.reverse();
    chain
}

/// `tree` with ids counted from `next` in depth-first order.
fn numbered(tree: Tree, next: &mut u64) -> Tree {
    let id = GlyphID(*next);
    *next += 1;
    let kids = tree
        .kids
        .into_iter()
        .map(|kid| numbered(kid, next))
        .collect();
    Tree { id, kids, ..tree }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::geom::Rect;

    use crate::glyph::Brush;
    use crate::glyph::Paint;
    use crate::glyph::Raster;
    use crate::glyph::Spot;
    use crate::glyph::Stroke;
    use crate::hash::Hash;
    use crate::session;
    use crate::session::Params;
    use crate::version::Semver;

    fn line(x: i64, y: i64) -> Body {
        let spot = |x: i64| Spot {
            at: Point::new(Sp(x), Sp(y)),
            pressure: 100,
        };
        let brush = Brush {
            version: 1,
            min: Sp(100),
            max: Sp(400),
        };
        let paint = Paint { tone: 0, color: 0 };
        Body::Stroke(
            Stroke::new(
                brush,
                paint,
                &[spot(x), spot(x + 40), spot(x + 80)],
            )
            .unwrap(),
        )
    }

    fn note(bodies: Vec<Body>) -> Doc {
        let mut doc = Doc::new(Body::Canvas);
        bodies
            .into_iter()
            .for_each(|body| {
                let edit = Edit::Insert {
                    tree: Tree::leaf(GlyphID(doc.next()), body),
                    at: doc.kids(GlyphID::ROOT).len() as u32,
                    parent: GlyphID::ROOT,
                };
                doc.apply(&edit).unwrap();
            });
        doc
    }

    fn source() -> Source {
        Source {
            version: Stamped {
                number: Semver::default(),
                head: Hash::of(b"head"),
            },
            cite: "Note".into(),
            doc: DocID::new([1; 16]),
            when: Stamp(0),
        }
    }

    /// A capture of what `shape` covers on the root of `doc`.
    fn take(doc: &Doc, shape: &Shape, linked: bool) -> Option<Tree> {
        let kids = covers(doc, GlyphID::ROOT, shape);
        let owner = (GlyphID::ROOT, None);
        capture(doc, owner, (shape, &kids), &source(), linked)
    }

    fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Shape {
        Shape::Rect(Rect {
            min: Point::new(Sp(x0), Sp(y0)),
            max: Point::new(Sp(x1), Sp(y1)),
        })
    }

    #[test]
    fn a_shape_covers_strokes_mostly_inside_it() {
        let doc = note(vec![line(0, 0), line(60, 100), line(500, 0)]);
        let covered = covers(&doc, GlyphID::ROOT, &rect(-10, -10, 101, 200));
        assert_eq!(
            covered,
            [GlyphID(1), GlyphID(2)],
            "the middle one by half"
        );
        assert!(
            covers(&doc, GlyphID::ROOT, &rect(1000, 0, 2000, 10)).is_empty()
        );
    }

    #[test]
    fn a_portal_is_covered_by_its_frame_and_copied_whole() {
        let doc = note(vec![line(100, 200)]);
        let entry = take(&doc, &rect(90, 190, 300, 300), true).unwrap();
        let mut into = note(vec![line(0, 0)]);
        let place = Place::new(1, 1, Point::new(Sp(1000), Sp(1000))).unwrap();
        into.apply(&paste(&into, GlyphID::ROOT, 1, &entry, place))
            .unwrap();
        let around = rect(990, 990, 1300, 1200);
        let covered = covers(&into, GlyphID::ROOT, &around);
        assert_eq!(covered.len(), 1, "the portal, by its frame");
        assert!(matches!(
            into.body(covered[0]),
            Some(Body::Portal(_))
        ));
        let again = take(&into, &around, false).unwrap();
        let held = &again.kids[0].kids[0];
        assert!(
            matches!(held.body, Body::Portal(_)),
            "kept a portal"
        );
        assert_eq!(
            held.place.apply(Point::default()),
            Point::new(Sp(10), Sp(10)),
            "moved with the rest"
        );
        assert!(
            covers(&into, GlyphID::ROOT, &rect(990, 990, 1050, 1050))
                .is_empty(),
            "not by a corner"
        );
    }

    #[test]
    fn a_pasted_link_stays_a_link_with_its_snap_first() {
        let doc = note(vec![line(100, 200)]);
        let entry = take(&doc, &rect(90, 190, 300, 300), true).unwrap();
        let mut into = note(Vec::new());
        let place = Place::new(1, 1, Point::new(Sp(1000), Sp(1000))).unwrap();
        into.apply(&paste(&into, GlyphID::ROOT, 0, &entry, place))
            .unwrap();
        let portal = into.kids(GlyphID::ROOT)[0];
        let Some(Body::Portal(linked)) = into.body(portal).cloned() else {
            panic!("a portal");
        };
        let unlinked = Body::Portal(Box::new(Portal {
            linked: false,
            ..*linked
        }));
        let set = Edit::Set {
            body: unlinked,
            id: portal,
        };
        assert!(
            into.apply(&set).is_err(),
            "a link is not unlinked"
        );
        let snap = Tree::leaf(GlyphID(into.next()), Body::Snap);
        let first = Edit::Insert {
            parent: portal,
            tree: snap,
            at: 0,
        };
        assert!(
            into.apply(&first).is_err(),
            "nor its snap pushed down"
        );
        assert!(
            Doc::from(into.tree(), into.next()).is_ok(),
            "it loads"
        );
    }

    #[test]
    fn a_capture_copies_to_the_origin_and_pastes_with_fresh_ids() {
        let doc = note(vec![line(100, 200)]);
        let shape = rect(90, 190, 300, 300);
        let entry = take(&doc, &shape, true).unwrap();
        let Body::Portal(portal) = &entry.body else {
            panic!("a portal");
        };
        assert!(portal.linked);
        assert_eq!(portal.taken, subtree(&entry.kids[0]));
        let Body::Stroke(copy) = &entry.kids[0].kids[0].body else {
            panic!("a stroke");
        };
        let first = copy.spots().next().unwrap().at;
        assert_eq!(
            first,
            Point::new(Sp(10), Sp(10)),
            "moved to the mask"
        );
        let mut into = note(vec![line(0, 0), line(0, 50)]);
        let place = Place::new(1, 1, Point::new(Sp(7), Sp(7))).unwrap();
        let edit = paste(&into, GlyphID::ROOT, 2, &entry, place);
        into.apply(&edit).unwrap();
        assert_eq!(into.kids(GlyphID::ROOT).len(), 3);
        assert!(take(&doc, &rect(0, 0, 5, 5), false).is_none());
    }

    #[test]
    fn a_portal_pasted_wholly_below_a_fresh_cut_is_refused() {
        let source = note(vec![line(100, 200)]);
        let entry = take(&source, &rect(90, 190, 300, 300), false).unwrap();
        let mut doc = session::new(Sp(10_000));
        let ink = Edit::Insert {
            tree: Tree::leaf(GlyphID(2), line(0, 0)),
            parent: GlyphID(1),
            at: 0,
        };
        doc.apply(&ink).unwrap();
        let level = [
            Point::new(Sp(0), Sp(100)),
            Point::new(Sp(10_000), Sp(100)),
        ];
        let params = Params::default();
        let cut = session::cutoff(&doc, GlyphID(1), &level, params).unwrap();
        doc.apply(&cut).unwrap();
        let at = |y| Place::new(1, 1, Point::new(Sp(0), Sp(y))).unwrap();
        let end = doc.kids(GlyphID(1)).len() as u32;
        let below = paste(&doc, GlyphID(1), end, &entry, at(500));
        assert!(doc.apply(&below).is_err(), "as ink there is");
        let across = paste(&doc, GlyphID(1), end, &entry, at(0));
        assert!(
            doc.apply(&across).is_ok(),
            "reaching above the cut"
        );
    }

    #[test]
    fn a_lasso_too_thin_to_read_back_captures_nothing() {
        let doc = Doc::new(Body::Canvas);
        let ends = Shape::Lasso(vec![
            Point::new(Sp(0), Sp(0)),
            Point::new(Sp(600_000), Sp(0)),
        ]);
        let page = Raster {
            height: Sp(1),
            width: Sp(600_000),
            px: (1, 1),
            png: Hash::of(b"png"),
        };
        let under = (GlyphID::ROOT, Some(Body::Raster(page)));
        let taken = capture(&doc, under, (&ends, &[]), &source(), false);
        assert!(
            taken.is_none(),
            "no portal its reader would refuse"
        );
    }
}
