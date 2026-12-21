//! # Portal Module
//!
//! What copying and linking make of a selection. A portal holds a deep copy
//! of the selected glyphs in its snap, its first kid, cut to the shapes
//! that selected them (its mask), and says where they came from: the
//! source's path, a citation, the version of the source they were taken
//! from, and when. The digest of the snap as taken tells whether a copy has
//! been edited since. A linked portal is frozen, a faithful snapshot that
//! the source counts among its destinations; an unlinked one is a copy that
//! may be edited and that only remembers its origin. Ink written over a
//! portal is its annotation, its kids after the snap. A document's entry
//! lists the links it holds, so a source finds its destinations without
//! opening every document.

use std::iter;

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::digest::Print;
use crate::geom::Point;
use crate::geom::Rect;
use crate::geom::Shape;
use crate::glyph::Body;
use crate::glyph::Doc;
use crate::glyph::GlyphID;
use crate::glyph::Tree;
use crate::hash::Hash;
use crate::path::Path;
use crate::version::Semver;
use crate::version::Stamp;

/* ENUMERATIONS */

/// How a portal shows what it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    /// Text set as a quotation, behind a rule, over its citation.
    Passage,
    /// Its snap as it looked, in a hairline frame.
    Region,
}

/* API STRUCTURES */

/// A selection copied or linked from a source.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Portal {
    /// Where its content came from.
    pub origin: Origin,
    /// The shapes that selected it, in the snap's space.
    pub mask: Vec<Shape>,
    /// The digest of the snap as it was taken.
    pub taken: Print,
    /// How it shows.
    pub form: Form,
    /// Whether it is a link: frozen, and counted by its source.
    pub linked: bool,
}

/// Where a portal's content came from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Origin {
    /// The version of the source it was taken from.
    pub version: Stamped,
    /// A line naming the source, as citations do.
    pub cite: String,
    /// What was selected, in which document.
    pub path: Path,
    /// When it was taken.
    pub when: Stamp,
}

/// A version of a document, by number and by the checkpoint it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stamped {
    /// Its number.
    pub number: Semver,
    /// Its checkpoint.
    pub head: Hash,
}

/// A link a document holds: what of which source it shows, the frame it
/// sits in, and when it was taken.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    /// What it shows, in which source.
    pub path: Path,
    /// The bounds of its mask where it sits, in the space of the document's
    /// root.
    pub frame: Rect,
    /// When it was taken.
    pub when: Stamp,
}

/// The selection buffer as the device keeps it: the copies and links put
/// aside, newest first, each a portal ready to paste.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Buffer {
    /// The entries.
    pub entries: Vec<Tree>,
}

/* IMPLEMENTATIONS */

impl Object for Buffer {
    const KIND: Kind = Kind::Buffer;
    const SCHEMA: u8 = 1;
}

impl Encode for Buffer {
    fn encode(&self, w: &mut Writer) {
        w.uint(self.entries.len() as u64);
        self.entries
            .iter()
            .for_each(|entry| w.put(entry));
        w.put(&Ext::default());
    }
}

impl Decode for Buffer {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let count = r.count()?;
        let entries = (0..count)
            .map(|_| r.get::<Tree>())
            .collect::<Result<Vec<Tree>>>()?;
        r.get::<Ext>()?;
        Ok(Buffer { entries })
    }
}

impl Portal {
    /// Its frame, in the space of its snap: the bounds of its mask.
    pub fn frame(&self) -> Option<Rect> {
        self.mask
            .iter()
            .map(Shape::bounds)
            .reduce(Rect::join)
    }
}

impl Link {
    /// The links `doc` holds, in depth-first order: those inside copies
    /// and in what is written over links included, those inside a link's
    /// own content not, as they are only followed (Q-8, default (i)).
    pub fn all(doc: &Doc) -> Vec<Link> {
        held(doc, GlyphID::ROOT)
    }
}

impl Encode for Portal {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.origin);
        w.uint(self.mask.len() as u64);
        self.mask
            .iter()
            .for_each(|shape| w.put(shape));
        w.put(&self.taken);
        w.uint(match self.form {
            Form::Region => 0,
            Form::Passage => 1,
        });
        w.bool(self.linked);
        w.put(&Ext::default());
    }
}

impl Decode for Portal {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let origin: Origin = r.get()?;
        let count = r.count()?;
        let mask = (0..count)
            .map(|_| r.get::<Shape>())
            .collect::<Result<Vec<Shape>>>()?;
        let taken: Print = r.get()?;
        let form = match r.uint()? {
            0 => Form::Region,
            1 => Form::Passage,
            _ => return Err(Error::Range),
        };
        let linked = r.bool()?;
        r.get::<Ext>()?;
        Ok(Portal {
            origin,
            linked,
            taken,
            mask,
            form,
        })
    }
}

impl Encode for Origin {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.path);
        w.str(&self.cite);
        w.put(&self.version.number);
        w.hash(&self.version.head);
        w.put(&self.when);
    }
}

impl Decode for Origin {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let path: Path = r.get()?;
        let cite = r.str()?;
        let number: Semver = r.get()?;
        let head = r.hash()?;
        let when: Stamp = r.get()?;
        Ok(Origin {
            version: Stamped { number, head },
            cite,
            path,
            when,
        })
    }
}

impl Encode for Link {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.path);
        w.put(&self.frame);
        w.put(&self.when);
        w.put(&Ext::default());
    }
}

impl Decode for Link {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let path: Path = r.get()?;
        let frame: Rect = r.get()?;
        let when: Stamp = r.get()?;
        r.get::<Ext>()?;
        Ok(Link { frame, path, when })
    }
}

/// The links glyph `id` of `doc` and what it holds are.
fn held(doc: &Doc, id: GlyphID) -> Vec<Link> {
    let own = match doc.body(id) {
        Some(Body::Portal(portal)) if portal.linked => framed(doc, id, portal),
        _ => None,
    };
    let frozen = |kid: &&GlyphID| doc.frozen(**kid);
    own.into_iter()
        .chain(
            doc.kids(id)
                .iter()
                .filter(|kid| !frozen(kid))
                .flat_map(|kid| held(doc, *kid)),
        )
        .collect()
}

/// Portal `id` of `doc` as a link.
fn framed(doc: &Doc, id: GlyphID, portal: &Portal) -> Option<Link> {
    let bounds = portal.frame()?;
    Some(Link {
        frame: Rect {
            min: lifted(doc, id, bounds.min),
            max: lifted(doc, id, bounds.max),
        },
        path: portal.origin.path.clone(),
        when: portal.origin.when,
    })
}

/// Point `at`, in the space of glyph `id` of `doc`, in the space of the
/// root: moved by the place of the glyph and of each one above it.
fn lifted(doc: &Doc, id: GlyphID, at: Point) -> Point {
    let up = |below: &GlyphID| {
        (*below != GlyphID::ROOT)
            .then(|| doc.up(*below))
            .flatten()
    };
    iter::successors(Some(id), up).fold(at, |at, glyph| {
        doc.place(glyph)
            .map_or(at, |place| place.apply(at))
    })
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::digest::digest;
    use crate::edit::Edit;
    use crate::edit::Refusal;
    use crate::geom::Place;
    use crate::geom::Sp;
    use crate::glyph::Brush;
    use crate::glyph::Paint;
    use crate::glyph::Spot;
    use crate::glyph::Stroke;
    use crate::glyph::Tree;
    use crate::hash::DocID;
    use crate::path::Selector;

    fn stroke(id: u64) -> Tree {
        let spot = |x: i64| Spot {
            at: Point::new(Sp(x), Sp(10)),
            pressure: 100,
        };
        let brush = Brush {
            version: 1,
            min: Sp(100),
            max: Sp(400),
        };
        let paint = Paint { tone: 0, color: 0 };
        let stroke = Stroke::new(brush, paint, &[spot(0), spot(50)]).unwrap();
        Tree::leaf(GlyphID(id), Body::Stroke(stroke))
    }

    fn portal(linked: bool, number: u32) -> Portal {
        let rect = Rect {
            min: Point::new(Sp(0), Sp(0)),
            max: Point::new(Sp(100), Sp(100)),
        };
        Portal {
            origin: Origin {
                version: Stamped {
                    number: Semver {
                        major: 0,
                        minor: number,
                        patch: 0,
                    },
                    head: Hash::of(&number.to_le_bytes()),
                },
                cite: "Lecture notes".into(),
                path: Path {
                    chain: vec![GlyphID(7)],
                    sel: Selector::Shape(Shape::Rect(rect)),
                    doc: DocID::new([4; 16]),
                },
                when: Stamp(i64::from(number)),
            },
            mask: vec![Shape::Rect(rect)],
            taken: Print::new([number as u8; 32]),
            form: Form::Region,
            linked,
        }
    }

    /// A note holding portal 1, its snap 2 with stroke 3 copied, and
    /// annotation 4.
    fn note(linked: bool) -> Doc {
        let snap = Tree {
            kids: vec![stroke(3)],
            ..Tree::leaf(GlyphID(2), Body::Snap)
        };
        let body = Body::Portal(Box::new(portal(linked, 1)));
        let tree = Tree {
            kids: vec![snap, stroke(4)],
            ..Tree::leaf(GlyphID(1), body)
        };
        let mut doc = Doc::new(Body::Canvas);
        let insert = Edit::Insert {
            parent: GlyphID::ROOT,
            at: 0,
            tree,
        };
        doc.apply(&insert).unwrap();
        doc
    }

    #[test]
    fn a_portal_holds_its_snap_first_and_annotations_after() {
        let doc = note(false);
        assert_eq!(doc.kids(GlyphID(1)), [GlyphID(2), GlyphID(4)]);
        let again = Doc::from(doc.tree(), doc.next()).unwrap();
        assert_eq!(again.tree(), doc.tree(), "a portal round trips");
        let bare = Tree::leaf(
            GlyphID(9),
            Body::Portal(Box::new(portal(false, 1))),
        );
        let mut empty = Doc::new(Body::Canvas);
        let insert = |tree| Edit::Insert {
            parent: GlyphID::ROOT,
            at: 0,
            tree,
        };
        assert!(
            empty.apply(&insert(bare)).is_err(),
            "never without a snap"
        );
        let mut doc = note(false);
        let before = Edit::Insert {
            parent: GlyphID(1),
            tree: stroke(9),
            at: 0,
        };
        assert!(
            doc.apply(&before).is_err(),
            "nothing before the snap"
        );
        let snap = Edit::Insert {
            tree: Tree::leaf(GlyphID(9), Body::Snap),
            parent: GlyphID(1),
            at: 1,
        };
        assert!(doc.apply(&snap).is_err(), "one snap");
        assert!(
            doc.apply(&Edit::Remove { id: GlyphID(2) })
                .is_err()
        );
    }

    #[test]
    fn a_linked_snap_is_frozen_but_its_annotations_are_not() {
        let mut doc = note(true);
        let frozen = Err(Refusal::Frozen(GlyphID(3)));
        assert_eq!(
            doc.apply(&Edit::Remove { id: GlyphID(3) }),
            frozen
        );
        let into = Edit::Insert {
            parent: GlyphID(2),
            tree: stroke(9),
            at: 0,
        };
        assert_eq!(doc.apply(&into), Err(Refusal::Frozen(GlyphID(2))));
        assert!(
            doc.apply(&Edit::Remove { id: GlyphID(4) })
                .is_ok()
        );
        let mut copy = note(false);
        assert!(
            copy.apply(&Edit::Remove { id: GlyphID(3) })
                .is_ok(),
            "a copy edits"
        );
    }

    #[test]
    fn a_document_lists_its_links_where_they_sit() {
        let doc = note(true);
        let links = Link::all(&doc);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].path, portal(true, 1).origin.path);
        assert!(
            Link::all(&note(false)).is_empty(),
            "a copy is no link"
        );
        let mut placed = note(true).tree();
        placed.kids[0].place =
            Place::new(1, 1, Point::new(Sp(5), Sp(7))).unwrap();
        let placed = Doc::from(placed, doc.next()).unwrap();
        let frame = Link::all(&placed)[0].frame;
        assert_eq!(
            frame.min,
            Point::new(Sp(5), Sp(7)),
            "moved where it sits"
        );
    }

    #[test]
    fn a_link_inside_a_link_is_not_counted() {
        let inner = Tree {
            kids: vec![Tree {
                kids: vec![stroke(13)],
                ..Tree::leaf(GlyphID(12), Body::Snap)
            }],
            ..Tree::leaf(
                GlyphID(11),
                Body::Portal(Box::new(portal(true, 2))),
            )
        };
        let outer = |linked| {
            let snap = Tree {
                kids: vec![inner.clone()],
                ..Tree::leaf(GlyphID(2), Body::Snap)
            };
            let body = Body::Portal(Box::new(portal(linked, 1)));
            let tree = Tree {
                kids: vec![snap],
                ..Tree::leaf(GlyphID(1), body)
            };
            let mut doc = Doc::new(Body::Canvas);
            let insert = Edit::Insert {
                parent: GlyphID::ROOT,
                at: 0,
                tree,
            };
            doc.apply(&insert).unwrap();
            doc
        };
        let whens = |doc: &Doc| {
            Link::all(doc)
                .iter()
                .map(|link| link.when)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            whens(&outer(true)),
            [Stamp(1)],
            "the inner only followed"
        );
        assert_eq!(
            whens(&outer(false)),
            [Stamp(2)],
            "the inner, in a copy"
        );
    }

    #[test]
    fn a_portal_digests_by_content_not_by_when_or_version() {
        let with = |portal: Portal| {
            let mut doc = note(false);
            let tree = doc.tree();
            let mut kids = tree.kids;
            kids[0].body = Body::Portal(Box::new(portal));
            let tree = Tree { kids, ..tree };
            doc = Doc::from(tree, doc.next()).unwrap();
            digest(&doc, GlyphID::ROOT).unwrap()
        };
        assert_eq!(with(portal(false, 1)), with(portal(false, 2)));
        assert_ne!(
            with(portal(false, 1)),
            with(portal(true, 1)),
            "linking counts"
        );
    }
}
