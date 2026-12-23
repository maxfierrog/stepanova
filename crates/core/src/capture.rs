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
//! portal but for its linked bit. What is taken of a whole glyph names the
//! glyph instead of a shape: a link, a highlight, a page, or a document; of
//! the last three a citation is made, with a highlight's words, as one is of
//! a passage of a book that has no pages to draw a shape on. Pasting
//! gives the portal fresh ids from the destination and the place it lands
//! at.

use std::iter;

use crate::digest::subtree;
use crate::edit::Edit;
use crate::geom::Place;
use crate::geom::Point;
use crate::geom::Rect;
use crate::geom::Shape;
use crate::geom::Sp;
use crate::glyph::Body;
use crate::glyph::Doc;
use crate::glyph::GlyphID;
use crate::glyph::Highlight;
use crate::glyph::Paint;
use crate::glyph::Raster;
use crate::glyph::Tree;
use crate::hash::DocID;
use crate::path::Path;
use crate::path::Selector;
use crate::path::Span;
use crate::portal::Form;
use crate::portal::Origin;
use crate::portal::Portal;
use crate::portal::Stamped;
use crate::version::Stamp;

/* CONSTANTS */

/// How deep what is captured may nest: well within what a document takes.
const DEEPEST: usize = 48;
/// How the words of a passage that is not highlighted are kept.
const PLAINLY: Paint = Paint { tone: 1, color: 0 };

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
/// `source`, linked if `linked`; none if it holds nothing, if it would nest
/// too deep, or if `shape` is a lasso of fewer than three points, which no
/// reader would take. Its frame is as large as what it holds: what reaches
/// out of the shape is inside it. Its ids start from 1, for [`paste`] to
/// replace.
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
    let frame = kids
        .iter()
        .filter_map(|kid| doc.extent(*kid))
        .fold(bounds, Rect::join);
    let back = -frame.min;
    let under = under.map(|body| Tree {
        place: Place::IDENTITY.moved(bounds.min + back),
        ..Tree::leaf(GlyphID(0), body)
    });
    let copies = under
        .into_iter()
        .chain(
            kids.iter()
                .filter_map(|kid| moved(&doc.tree_of(*kid)?, back)),
        )
        .collect();
    let wider = (frame != bounds).then(|| Shape::Rect(frame.moved(back)));
    let mask = iter::once(shape.moved(back))
        .chain(wider)
        .collect();
    let path = Path {
        sel: Selector::Shape(shape.clone()),
        chain: chain(doc, owner),
        doc: source.doc,
    };
    let form = (Form::Region, linked);
    portal((copies, mask), path, form, source)
}

/// `entry`, a portal of what glyph `id` of `doc` looks like, as taken of all
/// of that glyph, whatever becomes of its looks.
pub fn whole(entry: Tree, doc: &Doc, id: GlyphID) -> Tree {
    let Body::Portal(mut portal) = entry.body else {
        return entry;
    };
    portal.origin.path = Path {
        sel: Selector::Whole,
        chain: chain(doc, id),
        ..portal.origin.path
    };
    Tree {
        body: Body::Portal(portal),
        ..entry
    }
}

/// A portal citing all of glyph `id` of `doc`, or `passage` of its text,
/// taken from `source`, linked if `linked`: `picture`, the citation as it is
/// set, and for a highlight or a passage, the words it covers, which stay
/// text.
pub fn quote(
    doc: &Doc,
    (id, passage): (GlyphID, Option<&Span>),
    picture: Raster,
    source: &Source,
    linked: bool,
) -> Option<Tree> {
    let words = match (passage, doc.body(id)) {
        (Some(span), _) => Some((span.clone(), PLAINLY)),
        (None, Some(Body::Highlight(Highlight { span, paint }))) => {
            Some((span.clone(), *paint))
        },
        (None, _) => None,
    };
    let words = words.map(|(span, paint)| {
        let quads = Vec::new();
        let span = Span { quads, ..span };
        Body::Highlight(Highlight { span, paint })
    });
    let frame = Rect {
        max: Point::new(picture.width, picture.height),
        min: Point::default(),
    };
    let kids = iter::once(Body::Raster(picture))
        .chain(words)
        .map(|body| Tree::leaf(GlyphID(0), body))
        .collect();
    let path = Path {
        chain: chain(doc, id),
        sel: passage.map_or(Selector::Whole, |span| {
            Selector::Passage(Span {
                quads: Vec::new(),
                ..span.clone()
            })
        }),
        doc: source.doc,
    };
    let mask = vec![Shape::Rect(frame)];
    let form = (Form::Passage, linked);
    portal((kids, mask), path, form, source)
}

/// Portal `id` of `doc` once more, to be pasted: the same source, and what
/// is written over it.
pub fn again(doc: &Doc, id: GlyphID) -> Option<Tree> {
    doc.body(id)?.portal()?;
    let tree = Tree {
        place: Place::IDENTITY,
        ..doc.tree_of(id)?
    };
    Some(numbered(tree, &mut 1))
}

/// Whether `glyphs` of `doc` nest no deeper than what is captured may.
pub fn fits(doc: &Doc, glyphs: &[GlyphID]) -> bool {
    glyphs
        .iter()
        .all(|id| doc.height(*id) + 2 <= DEEPEST)
}

/// The edit that makes portal `id` of `doc` a link, if `linked`, or else a
/// copy, where it sits and with all it holds; none if it is one already, or
/// if it is a copy changed since it was taken, which is no longer what its
/// source showed.
pub fn relink(doc: &Doc, id: GlyphID, linked: bool) -> Option<Edit> {
    let parent = doc.up(id)?;
    let at = doc
        .kids(parent)
        .iter()
        .position(|kid| *kid == id)?;
    let tree = doc.tree_of(id)?;
    let portal = tree.body.portal()?;
    let same = tree
        .kids
        .first()
        .is_some_and(|snap| subtree(snap) == portal.taken);
    if portal.linked == linked || (linked && !same) {
        return None;
    }
    let body = Body::Portal(Box::new(Portal {
        linked,
        ..portal.clone()
    }));
    let insert = Edit::Insert {
        tree: Tree { body, ..tree },
        at: u32::try_from(at).ok()?,
        parent,
    };
    Some(Edit::Batch(vec![Edit::Remove { id }, insert]))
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

/// A portal of `form`, a link or not, whose snap holds `kids` cut to `mask`,
/// taken from `source` where `path` says; none if it nests too deep to be
/// put in a document, and linked to again a few times more.
fn portal(
    (kids, mask): (Vec<Tree>, Vec<Shape>),
    path: Path,
    (form, linked): (Form, bool),
    source: &Source,
) -> Option<Tree> {
    let snap = Tree {
        kids,
        ..Tree::leaf(GlyphID(0), Body::Snap)
    };
    let portal = Portal {
        origin: Origin {
            version: source.version,
            cite: source.cite.clone(),
            when: source.when,
            path,
        },
        taken: subtree(&snap),
        linked,
        form,
        mask,
    };
    let tree = Tree {
        kids: vec![snap],
        ..Tree::leaf(GlyphID(0), Body::Portal(Box::new(portal)))
    };
    (tree.height() <= DEEPEST).then(|| numbered(tree, &mut 1))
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
        Some(Body::Portal(_)) => {
            let Some(frame) = doc.extent(id) else {
                return false;
            };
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
            ];
            mostly(&points, shape)
        },
        Some(
            Body::Highlight(_)
            | Body::Session(_)
            | Body::Raster(_)
            | Body::Applet(_)
            | Body::Backdrop(_)
            | Body::Reply(_)
            | Body::Turn(_)
            | Body::Epub(_)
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
        | Body::Applet(_)
        | Body::Backdrop(_)
        | Body::Reply(_)
        | Body::Turn(_)
        | Body::Epub(_)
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

    use crate::codec::open;
    use crate::codec::seal;
    use crate::glyph::test::marked;
    use crate::glyph::test::stroke;
    use crate::hash::Hash;
    use crate::session;
    use crate::session::Params;
    use crate::version::Semver;

    fn line(x: i64, y: i64) -> Body {
        let points = [x, x + 40, x + 80].map(|x| (x, y, 100));
        Body::Stroke(stroke(&points))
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
        let shape = rect(50, 150, 300, 300);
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
            Point::new(Sp(50), Sp(50)),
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
    fn a_cutoff_takes_the_portals_wholly_below_it_and_bars_none_after() {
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
        let at = |y| Place::new(1, 1, Point::new(Sp(0), Sp(y))).unwrap();
        let pasted = |doc: &mut Doc, y| {
            let end = doc.kids(GlyphID(1)).len();
            doc.apply(&paste(doc, GlyphID(1), end as u32, &entry, at(y)))
                .expect("taken");
            end + 1
        };
        pasted(&mut doc, 500);
        assert_eq!(pasted(&mut doc, 0), 3);
        let cut = session::cutoff(&doc, GlyphID(1), &level, params).unwrap();
        doc.apply(&cut).unwrap();
        assert_eq!(
            doc.kids(GlyphID(1)).len(),
            2,
            "the ink, and the portal reaching above it"
        );
        assert_eq!(pasted(&mut doc, 500), 3, "cut, it takes more");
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

    /// The rectangle just around glyph `id` of `doc`.
    fn around(doc: &Doc, id: GlyphID) -> Shape {
        let extent = doc.extent(id).unwrap();
        let by = Point::new(Sp(5), Sp(5));
        Shape::Rect(Rect {
            min: extent.min + -by,
            max: extent.max + by,
        })
    }

    /// The portal `tree` is.
    fn held(tree: &Tree) -> &Portal {
        tree.body.portal().unwrap()
    }

    #[test]
    fn what_reaches_out_of_the_shape_is_inside_the_frame() {
        let doc = note(vec![line(0, 0)]);
        let tight = rect(20, -40, 200, 40);
        let entry = take(&doc, &tight, true).unwrap();
        let frame = held(&entry).frame().unwrap();
        assert_eq!(frame.min, Point::default());
        let ink = doc.extent(GlyphID(1)).unwrap();
        assert_eq!(
            frame.max.x,
            Sp(200 - ink.min.x.0),
            "from the ink's left to the shape's right"
        );
        let origin = &held(&entry).origin;
        assert_eq!(
            origin.path.sel,
            Selector::Shape(tight),
            "what was drawn"
        );
    }

    #[test]
    fn a_link_of_a_link_names_it_and_keeps_it_whole() {
        let doc = note(vec![line(100, 200)]);
        let entry = take(&doc, &rect(50, 150, 300, 300), true).unwrap();
        let mut into = note(Vec::new());
        let edit = paste(&into, GlyphID::ROOT, 0, &entry, Place::IDENTITY);
        into.apply(&edit).unwrap();
        let id = into.kids(GlyphID::ROOT)[0];
        let shape = around(&into, id);
        let again = take(&into, &shape, true).unwrap();
        let again = whole(again, &into, id);
        let path = &held(&again).origin.path;
        assert_eq!(path.sel, Selector::Whole);
        assert_eq!(path.chain, [id]);
        let inner = &again.kids[0].kids[0];
        assert_eq!(
            held(inner).origin,
            held(&entry).origin,
            "leading on"
        );
    }

    #[test]
    fn links_nest_only_as_deep_as_a_document_reads() {
        let mut entry = take(
            &note(vec![line(100, 200)]),
            &rect(50, 150, 300, 300),
            true,
        );
        let mut times = 0;
        while let Some(tree) = entry {
            let mut doc = note(Vec::new());
            let edit = paste(&doc, GlyphID::ROOT, 0, &tree, Place::IDENTITY);
            doc.apply(&edit).unwrap();
            let bytes = seal(&doc.tree());
            assert!(open::<Tree>(&bytes).is_ok(), "{times}");
            let id = doc.kids(GlyphID::ROOT)[0];
            let shape = around(&doc, id);
            entry = take(&doc, &shape, true);
            times += 1;
        }
        assert_eq!(times, 23, "each link holds the one before");
        let mut deep = Tree::leaf(GlyphID(1), Body::Snap);
        (0..70).for_each(|_| {
            let kids = vec![deep.clone()];
            deep = Tree {
                kids,
                ..deep.clone()
            };
        });
        let edit = Edit::Insert {
            parent: GlyphID::ROOT,
            tree: deep,
            at: 0,
        };
        assert!(
            note(Vec::new())
                .apply(&edit)
                .is_err()
        );
    }

    #[test]
    fn a_link_becomes_a_copy_and_a_copy_unchanged_a_link_again() {
        let doc = note(vec![line(100, 200), line(100, 260)]);
        let entry = take(&doc, &rect(50, 150, 300, 300), true).unwrap();
        let mut into = note(vec![line(0, 0)]);
        let edit = paste(&into, GlyphID::ROOT, 0, &entry, Place::IDENTITY);
        into.apply(&edit).unwrap();
        let before = into.tree();
        let id = into.kids(GlyphID::ROOT)[0];
        assert_eq!(relink(&into, id, true), None, "it is one");
        into.apply(&relink(&into, id, false).unwrap())
            .unwrap();
        assert!(
            !into
                .body(id)
                .unwrap()
                .portal()
                .unwrap()
                .linked
        );
        let back = relink(&into, id, true).unwrap();
        let same = again(&into, id).unwrap();
        assert_eq!(held(&same).origin, held(&entry).origin);
        assert_eq!(same.id, GlyphID(1), "ready to be pasted");
        let mut linked = into.clone();
        linked.apply(&back).unwrap();
        assert_eq!(linked.tree(), before, "as it was, where it was");
        let snap = into.kids(id)[0];
        let stroke = into.kids(snap)[0];
        into.apply(&Edit::Remove { id: stroke })
            .unwrap();
        assert_eq!(relink(&into, id, true), None, "changed since");
    }

    #[test]
    fn a_quotation_keeps_the_words_as_text() {
        let picture = Raster {
            height: Sp(100),
            width: Sp(900),
            px: (9, 1),
            png: Hash::of(b"png"),
        };
        let doc = marked();
        let mark = doc
            .kids(GlyphID::page(0))
            .first()
            .copied()
            .unwrap();
        let entry =
            quote(&doc, (mark, None), picture, &source(), true).unwrap();
        let portal = held(&entry);
        assert_eq!(portal.form, Form::Passage);
        assert_eq!(portal.origin.path.chain, [GlyphID::page(0), mark]);
        let mut into = note(Vec::new());
        let edit = paste(&into, GlyphID::ROOT, 0, &entry, Place::IDENTITY);
        into.apply(&edit).unwrap();
        let words = |body: &Body| match body {
            Body::Highlight(highlight) => {
                Some(highlight.span.quote.exact.clone())
            },
            _ => None,
        };
        let kept = entry.kids[0].kids[1].body.clone();
        assert_eq!(words(&kept), words(doc.body(mark).unwrap()));
        let page = quote(
            &doc,
            (GlyphID::page(0), None),
            picture,
            &source(),
            true,
        );
        assert_eq!(
            page.unwrap().kids[0].kids.len(),
            1,
            "a page is only cited"
        );
    }

    #[test]
    fn a_passage_is_quoted_from_the_book_that_has_it() {
        let picture = Raster {
            height: Sp(100),
            width: Sp(900),
            px: (9, 1),
            png: Hash::of(b"png"),
        };
        let marked = marked();
        let Some(Body::Highlight(highlight)) = marked.body(GlyphID(1)) else {
            panic!()
        };
        let what = (GlyphID::ROOT, Some(&highlight.span));
        let doc = Doc::new(Body::Canvas);
        let entry = quote(&doc, what, picture, &source(), true).unwrap();
        let Selector::Passage(span) = &held(&entry).origin.path.sel else {
            panic!()
        };
        assert!(span.quads.is_empty(), "it sits nowhere");
        assert_eq!(span.quote.exact, "marked");
        let kept = &entry.kids[0].kids[1].body;
        assert!(matches!(kept, Body::Highlight(kept) if kept.span == *span));
        let whole = open::<Tree>(&seal(&entry)).unwrap();
        assert_eq!(whole, entry);
    }
}
