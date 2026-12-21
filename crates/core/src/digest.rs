//! # Digest Module
//!
//! Content digests: what a glyph and its subtree hold, hashed without any
//! glyph id, so a copy relabeled into another document digests the same as
//! its source, and two documents with the same content have the same
//! digest whatever their history. A digest covers a glyph's body and, in
//! order, its kids' places and digests; order is the z-order and the page
//! order. A
//! portal's digest leaves out when it was taken, from which version, and
//! the digest it took, so a copy taken again from a newer version of the
//! same content digests the same. It is a different hash family from
//! object names, which cover every byte, bookkeeping included.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::geom::Place;
use crate::glyph::Body;
use crate::glyph::Doc;
use crate::glyph::GlyphID;
use crate::glyph::Tree;
use crate::portal::Form;

/* CONSTANTS */

/// The digest scheme: changing what a digest covers bumps it.
pub const SCHEME: u8 = 2;

const CONTEXT: &str = "stepanova 2026-12 content digest";

/* API STRUCTURES */

/// A content digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Print([u8; 32]);

/* IMPLEMENTATIONS */

impl Print {
    /// The digest with these bytes.
    pub fn new(bytes: [u8; 32]) -> Self {
        Print(bytes)
    }
}

/// The digest of glyph `id` of `doc` and its subtree, if it is there.
pub fn digest(doc: &Doc, id: GlyphID) -> Option<Print> {
    let body = doc.body(id)?;
    let kids: Vec<(Place, Print)> = doc
        .kids(id)
        .iter()
        .filter_map(|kid| Some((doc.place(*kid)?, digest(doc, *kid)?)))
        .collect();
    Some(print(body, &kids))
}

/// The digest of a detached `tree`, as [`digest`] would give it in place.
pub fn subtree(tree: &Tree) -> Print {
    let kids: Vec<(Place, Print)> = tree
        .kids
        .iter()
        .map(|kid| (kid.place, subtree(kid)))
        .collect();
    print(&tree.body, &kids)
}

impl Encode for Print {
    fn encode(&self, w: &mut Writer) {
        w.raw(&self.0);
    }
}

impl Decode for Print {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let raw: [u8; 32] = r
            .raw(32)?
            .try_into()
            .unwrap_or([0; 32]);
        Ok(Print(raw))
    }
}

/// The digest of a glyph holding `body` over kids placed and digested as
/// `kids`.
fn print(body: &Body, kids: &[(Place, Print)]) -> Print {
    let mut content = Writer::new();
    content.uint(u64::from(SCHEME));
    match body {
        Body::Portal(portal) => {
            content.uint(u64::MAX);
            content.put(&portal.origin.path);
            content.str(&portal.origin.cite);
            content.uint(portal.mask.len() as u64);
            portal
                .mask
                .iter()
                .for_each(|shape| content.put(shape));
            content.bool(portal.form == Form::Region);
            content.bool(portal.linked);
        },
        body => content.put(body),
    }
    content.uint(kids.len() as u64);
    kids.iter()
        .for_each(|(place, kid)| {
            content.put(place);
            content.put(kid);
        });
    let mut hasher = blake3::Hasher::new_derive_key(CONTEXT);
    hasher.update(&content.finish());
    Print(*hasher.finalize().as_bytes())
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::edit::Edit;
    use crate::geom::Point;
    use crate::geom::Sp;
    use crate::glyph::Brush;
    use crate::glyph::Paint;
    use crate::glyph::Spot;
    use crate::glyph::Stroke;

    fn stroke(x: i64) -> Body {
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
        Body::Stroke(
            Stroke::new(brush, paint, &[spot(x), spot(x + 50)]).unwrap(),
        )
    }

    fn note(xs: &[i64]) -> Doc {
        let mut doc = Doc::new(Body::Canvas);
        xs.iter().for_each(|x| {
            let edit = Edit::Insert {
                tree: Tree::leaf(GlyphID(doc.next()), stroke(*x)),
                at: doc.kids(GlyphID::ROOT).len() as u32,
                parent: GlyphID::ROOT,
            };
            doc.apply(&edit).unwrap();
        });
        doc
    }

    #[test]
    fn digests_ignore_ids_and_history_but_not_content_or_order() {
        let (a, mut b) = (note(&[0, 100]), note(&[5, 0, 100]));
        b.apply(&Edit::Remove { id: GlyphID(1) })
            .unwrap();
        let at = |doc: &Doc| digest(doc, GlyphID::ROOT).unwrap();
        assert_eq!(at(&a), at(&b), "other ids, same content");
        assert_eq!(at(&a), subtree(&a.tree()), "detached or in place");
        assert_ne!(at(&a), at(&note(&[100, 0])), "order counts");
        assert_ne!(at(&a), at(&note(&[0, 101])), "content counts");
        let mut moved = a.tree();
        moved.kids[0].place =
            Place::new(1, 1, Point::new(Sp(5), Sp(5))).unwrap();
        let moved = Doc::from(moved, a.next()).unwrap();
        assert_ne!(at(&a), at(&moved), "where a glyph sits counts");
        assert_eq!(digest(&a, GlyphID(99)), None);
    }
}
