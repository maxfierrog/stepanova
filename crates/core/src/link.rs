//! # Link Module
//!
//! The links a document holds, and how they gather at their sources. A
//! document's entry lists the links it holds, each with what of which
//! source it shows, so a source finds its destinations without opening
//! every document. The links to one region of a source share a key: the
//! source, the glyph the region lies in, and a digest of what it selects.

use std::cmp::Reverse;
use std::iter;

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Ext;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::geom::Point;
use crate::geom::Rect;
use crate::glyph::Body;
use crate::glyph::Doc;
use crate::glyph::GlyphID;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::path::Path;
use crate::portal::Portal;
use crate::version::Stamp;

/* API STRUCTURES */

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

/// What the links to one region of a source share: the source, the glyph
/// the region lies in (the root, or a page), and a digest of the selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    /// The digest of the selector.
    pub sel: Hash,
    /// The source.
    pub doc: DocID,
    /// The glyph the region lies in.
    pub leaf: GlyphID,
}

/* IMPLEMENTATIONS */

impl Link {
    /// The links `doc` holds, in depth-first order: those inside copies
    /// and in what is written over links included, those inside a link's
    /// own content not, as they are only followed (Q-8, default (i)).
    pub fn all(doc: &Doc) -> Vec<Link> {
        held(doc, GlyphID::ROOT)
    }
}

impl Key {
    /// The key of the region `path` names.
    pub fn of(path: &Path) -> Key {
        let mut sel = Writer::new();
        sel.put(&path.sel);
        Key {
            leaf: path
                .chain
                .last()
                .copied()
                .unwrap_or(GlyphID::ROOT),
            sel: Hash::of(&sel.finish()),
            doc: path.doc,
        }
    }
}

/// `items`, each holding the link `link` reads from it, gathered by the
/// region they lead to, newest first, the regions in the order of their
/// newest link.
pub fn groups<T>(
    mut items: Vec<T>,
    link: impl Fn(&T) -> &Link,
) -> Vec<(Key, Vec<T>)> {
    items.sort_by_key(|item| Reverse(link(item).when));
    let mut groups: Vec<(Key, Vec<T>)> = Vec::new();
    items.into_iter().for_each(|item| {
        let key = Key::of(&link(&item).path);
        match groups
            .iter_mut()
            .find(|(at, _)| *at == key)
        {
            Some((_, group)) => group.push(item),
            None => groups.push((key, vec![item])),
        }
    });
    groups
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

    use crate::geom::Shape;
    use crate::geom::Sp;
    use crate::path::Selector;

    fn link(x: i64, when: i64) -> Link {
        let rect = Rect {
            min: Point::new(Sp(x), Sp(0)),
            max: Point::new(Sp(x + 10), Sp(10)),
        };
        Link {
            path: Path {
                sel: Selector::Shape(Shape::Rect(rect)),
                chain: vec![GlyphID::page(2)],
                doc: DocID::new([1; 16]),
            },
            when: Stamp(when),
            frame: rect,
        }
    }

    #[test]
    fn links_to_one_region_share_a_key_and_gather_newest_first() {
        let items = vec![(1, link(0, 1)), (2, link(50, 2)), (3, link(0, 3))];
        let groups = groups(items, |(_, link)| link);
        let order: Vec<Vec<u8>> = groups
            .iter()
            .map(|(_, items)| {
                items
                    .iter()
                    .map(|(n, _)| *n)
                    .collect()
            })
            .collect();
        assert_eq!(order, [vec![3, 1], vec![2]]);
        let key = Key::of(&link(0, 9).path);
        assert_eq!(groups[0].0, key, "the key leaves out when");
        assert_eq!(key.leaf, GlyphID::page(2), "the page it lies on");
    }
}
