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
use crate::codec::bytes;
use crate::codec::whole;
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

/* CONSTANTS */

const OWNER: u16 = 2;

/* API STRUCTURES */

/// A link a document holds: what of which source it shows, the frame it
/// sits in, the page or the turn that is on, and when it was taken.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    /// What it shows, in which source.
    pub path: Path,
    /// The bounds of its mask where it sits, in the space of its owner.
    pub frame: Rect,
    /// The page or the turn it is on, or the root of a document without
    /// any, or in a list written before links said so.
    pub owner: GlyphID,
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
        let ext = match self.owner {
            GlyphID::ROOT => Ext::default(),
            owner => Ext::default().with(OWNER, bytes(&owner)),
        };
        w.put(&ext);
    }
}

impl Decode for Link {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let (path, frame, when) = (r.get()?, r.get()?, r.get()?);
        let ext: Ext = r.get()?;
        let owner = ext
            .get(OWNER)
            .map_or(Ok(GlyphID::ROOT), whole)?;
        Ok(Link {
            frame,
            owner,
            path,
            when,
        })
    }
}

/// The links glyph `id` of `doc` and what it holds are.
fn held(doc: &Doc, id: GlyphID) -> Vec<Link> {
    match doc.body(id) {
        Some(Body::Portal(portal)) if portal.linked => framed(doc, id, portal)
            .into_iter()
            .collect(),
        Some(Body::Opaque(_)) => Vec::new(),
        _ => doc
            .kids(id)
            .iter()
            .flat_map(|kid| held(doc, *kid))
            .collect(),
    }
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
        owner: owner(doc, id),
    })
}

/// The page or the turn of `doc` that glyph `id` is on, or else the root.
fn owner(doc: &Doc, id: GlyphID) -> GlyphID {
    let up = |below: &GlyphID| {
        (*below != GlyphID::ROOT)
            .then(|| doc.up(*below))
            .flatten()
    };
    iter::successors(Some(id), up)
        .find(|at| matches!(doc.body(*at), Some(Body::Page | Body::Turn(_))))
        .unwrap_or(GlyphID::ROOT)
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

    use crate::capture::Source;
    use crate::capture::paste;
    use crate::capture::quote;
    use crate::geom::Place;
    use crate::geom::Shape;
    use crate::geom::Sp;
    use crate::glyph::Raster;
    use crate::glyph::test::marked;
    use crate::path::Selector;
    use crate::portal::Stamped;
    use crate::version::Semver;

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
            owner: GlyphID(3),
            frame: rect,
        }
    }

    #[test]
    fn a_link_listed_before_links_named_their_page_still_reads() {
        let named = link(0, 1);
        assert_eq!(whole::<Link>(&bytes(&named)).unwrap(), named);
        let older = Link {
            owner: GlyphID::ROOT,
            ..named
        };
        let mut w = Writer::new();
        w.put(&older.path);
        w.put(&older.frame);
        w.put(&older.when);
        w.put(&Ext::default());
        assert_eq!(whole::<Link>(&w.finish()).unwrap(), older);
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

    #[test]
    fn a_link_on_a_page_says_which() {
        let mut doc = marked();
        let source = Source {
            version: Stamped {
                number: Semver::default(),
                head: Hash::of(b"head"),
            },
            doc: DocID::new([1; 16]),
            cite: "Source".into(),
            when: Stamp(1),
        };
        let picture = Raster {
            height: Sp(100),
            width: Sp(900),
            png: Hash::of(b"png"),
            px: (9, 1),
        };
        let page = GlyphID::page(4);
        let entry = quote(
            &doc,
            (GlyphID::ROOT, None),
            picture,
            &source,
            true,
        );
        let at = Place::IDENTITY.moved(Point::new(Sp(7), Sp(8)));
        let edit = paste(&doc, page, 0, &entry.unwrap(), at);
        doc.apply(&edit).unwrap();
        let links = Link::all(&doc);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].owner, page);
        assert_eq!(links[0].frame.min, Point::new(Sp(7), Sp(8)));
    }
}
