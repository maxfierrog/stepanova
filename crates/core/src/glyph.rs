//! # Glyph Module
//!
//! The document model: a tree of glyphs under one root. Each glyph has an id
//! unique in its document, a body saying what it is, and ordered kids. A
//! [`Doc`] holds the tree as an arena for editing; a [`Tree`] is the same
//! glyphs detached, as stored and as carried by edits.
//!
//! Applying an edit is a pure function of the document and the edit: it
//! checks the document's invariants, then changes it and returns the edit
//! that undoes it.

use std::collections::BTreeMap;
use std::iter;
use std::sync::Arc;

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::edit::Edit;
use crate::edit::Outcome;
use crate::edit::Refusal;
use crate::geom::LIMIT;
use crate::geom::Point;
use crate::geom::Sp;

/* CONSTANTS */

/// Full pen pressure.
pub const PRESSURE: u16 = u16::MAX;

const CANVAS: u64 = 0;
const STROKE: u64 = 1;
const PAGES: u64 = 1 << 63;
const DEPTH: u8 = 64;

/* ENUMERATIONS */

/// What a glyph is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// A pen stroke.
    Stroke(Stroke),
    /// The root of a handwritten note: an unbounded surface for strokes.
    Canvas,
}

/* API STRUCTURES */

/// A glyph's identity within its document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlyphID(pub u64);

/// How a stroke's radius follows pressure, from `min` at none to `max` at
/// full; `version` pins the curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Brush {
    /// The curve's version.
    pub version: u8,
    /// The radius at no pressure.
    pub min: Sp,
    /// The radius at full pressure.
    pub max: Sp,
}

/// What a stroke lays down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Paint {
    /// 0 for ink, 1 for a highlight under ink.
    pub tone: u8,
    /// The colour; 0 is black.
    pub color: u8,
}

/// One point of a stroke, with the pen's pressure there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Spot {
    /// How hard it pressed, up to [`PRESSURE`].
    pub pressure: u16,
    /// Where the pen was.
    pub at: Point,
}

/// A pen stroke: its brush and paint, its first point, and its spots as
/// canonical deltas, so equal strokes have equal bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stroke {
    /// How its radius follows pressure.
    pub brush: Brush,
    /// What it lays down.
    pub paint: Paint,
    spots: Arc<[u8]>,
    origin: Point,
}

/// A glyph detached from a document, with its subtree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    /// Its kids, in order.
    pub kids: Vec<Tree>,
    /// The glyph's id.
    pub id: GlyphID,
    /// What it is.
    pub body: Body,
}

/// A document: its glyphs, and the next id to hand out.
#[derive(Clone, Debug)]
pub struct Doc {
    nodes: BTreeMap<GlyphID, Node>,
    next: u64,
}

/* STRUCTURES */

#[derive(Clone, Debug)]
struct Node {
    kids: Vec<GlyphID>,
    up: GlyphID,
    body: Body,
}

/* IMPLEMENTATIONS */

impl GlyphID {
    /// The root of every document.
    pub const ROOT: GlyphID = GlyphID(0);

    /// Whether the id is one a document hands out to new glyphs.
    pub fn counted(self) -> bool {
        (1..PAGES).contains(&self.0)
    }
}

impl Brush {
    /// The radius at `pressure`.
    pub fn radius(&self, pressure: u16) -> Sp {
        let span = i128::from(self.max.0 - self.min.0);
        let part = span * i128::from(pressure) / i128::from(PRESSURE);
        Sp(self.min.0 + part as i64)
    }
}

impl Stroke {
    /// A stroke through `spots`, or `None` if there are none.
    pub fn new(brush: Brush, paint: Paint, spots: &[Spot]) -> Option<Self> {
        let origin = spots.first()?.at;
        let mut w = Writer::new();
        let mut last = Spot {
            pressure: 0,
            at: origin,
        };
        spots.iter().for_each(|spot| {
            w.int(spot.at.x.0 - last.at.x.0);
            w.int(spot.at.y.0 - last.at.y.0);
            w.int(i64::from(spot.pressure) - i64::from(last.pressure));
            last = *spot;
        });
        Some(Self {
            spots: w.finish().into(),
            origin,
            brush,
            paint,
        })
    }

    /// The stroke's spots, in order.
    pub fn spots(&self) -> impl Iterator<Item = Spot> + '_ {
        let mut r = Reader::new(&self.spots);
        let mut last = Spot {
            at: self.origin,
            pressure: 0,
        };
        iter::from_fn(move || {
            let spot = step(&mut r, last).ok()??;
            last = spot;
            Some(spot)
        })
    }
}

impl Tree {
    /// A glyph without kids.
    pub fn leaf(id: GlyphID, body: Body) -> Self {
        Self {
            kids: Vec::new(),
            body,
            id,
        }
    }
}

impl Doc {
    /// A document holding only a root of kind `root`.
    pub fn new(root: Body) -> Self {
        let node = Node {
            up: GlyphID::ROOT,
            kids: Vec::new(),
            body: root,
        };
        Self {
            nodes: BTreeMap::from([(GlyphID::ROOT, node)]),
            next: 1,
        }
    }

    /// The document `tree` describes, handing out ids from `next`.
    pub fn from(tree: Tree, next: u64) -> Outcome<Self> {
        if tree.id != GlyphID::ROOT {
            return Err(Refusal::Taken(tree.id));
        }
        let mut doc = Self::new(tree.body);
        doc.next = next.max(1);
        tree.kids
            .into_iter()
            .enumerate()
            .try_for_each(|(at, kid)| {
                let parent = GlyphID::ROOT;
                let at = at as u32;
                doc.apply(&Edit::Insert {
                    tree: kid,
                    parent,
                    at,
                })
                .map(drop)
            })?;
        Ok(doc)
    }

    /// The whole document as a tree.
    pub fn tree(&self) -> Tree {
        self.extract(GlyphID::ROOT)
    }

    /// The id the next new glyph takes.
    pub fn next(&self) -> u64 {
        self.next
    }

    /// The kids of `id`, in order.
    pub fn kids(&self, id: GlyphID) -> &[GlyphID] {
        self.nodes
            .get(&id)
            .map_or(&[], |n| n.kids.as_slice())
    }

    /// The body of `id`.
    pub fn body(&self, id: GlyphID) -> Option<&Body> {
        self.nodes
            .get(&id)
            .map(|n| &n.body)
    }

    /// Applies `edit`, returning the edit that undoes it. A refused edit
    /// leaves the document unchanged.
    pub fn apply(&mut self, edit: &Edit) -> Outcome<Edit> {
        match edit {
            Edit::Insert { parent, tree, at } => {
                self.insert(*parent, *at, tree)
            },
            Edit::Remove { id } => self.remove(*id),
            Edit::Batch(edits) => self.batch(edits),
        }
    }
}

/* Utilities for Doc */

impl Doc {
    fn insert(
        &mut self,
        parent: GlyphID,
        at: u32,
        tree: &Tree,
    ) -> Outcome<Edit> {
        let host = self
            .nodes
            .get(&parent)
            .ok_or(Refusal::Missing(parent))?;
        if !accepts(&host.body, &tree.body) || at as usize > host.kids.len() {
            return Err(Refusal::Rejects(parent));
        }
        let ids = ids(tree);
        let clash = ids
            .iter()
            .find(|id| !id.counted() || self.nodes.contains_key(id));
        if let Some(id) = clash.or(repeated(&ids)) {
            return Err(Refusal::Taken(*id));
        }
        self.graft(parent, tree);
        let kids = &mut self
            .nodes
            .get_mut(&parent)
            .ok_or(Refusal::Missing(parent))?
            .kids;
        kids.insert(at as usize, tree.id);
        let top = ids.iter().map(|id| id.0 + 1).max();
        self.next = self.next.max(top.unwrap_or(0));
        Ok(Edit::Remove { id: tree.id })
    }

    fn remove(&mut self, id: GlyphID) -> Outcome<Edit> {
        let node = self
            .nodes
            .get(&id)
            .ok_or(Refusal::Missing(id))?;
        if id == GlyphID::ROOT {
            return Err(Refusal::Rejects(id));
        }
        let parent = node.up;
        let tree = self.extract(id);
        let kids = &mut self
            .nodes
            .get_mut(&parent)
            .ok_or(Refusal::Missing(parent))?
            .kids;
        let at = kids
            .iter()
            .position(|k| *k == id)
            .unwrap_or(0);
        kids.remove(at);
        ids(&tree)
            .iter()
            .for_each(|gone| drop(self.nodes.remove(gone)));
        let at = at as u32;
        Ok(Edit::Insert { parent, tree, at })
    }

    fn batch(&mut self, edits: &[Edit]) -> Outcome<Edit> {
        let mut undo: Vec<Edit> = Vec::new();
        let outcome = edits.iter().try_for_each(|edit| {
            if matches!(edit, Edit::Batch(_)) {
                return Err(Refusal::Nested);
            }
            undo.push(self.apply(edit)?);
            Ok(())
        });
        undo.reverse();
        if let Err(refusal) = outcome {
            undo.iter()
                .for_each(|inverse| drop(self.apply(inverse)));
            return Err(refusal);
        }
        Ok(Edit::Batch(undo))
    }

    fn graft(&mut self, up: GlyphID, tree: &Tree) {
        let node = Node {
            kids: tree
                .kids
                .iter()
                .map(|k| k.id)
                .collect(),
            body: tree.body.clone(),
            up,
        };
        self.nodes.insert(tree.id, node);
        tree.kids
            .iter()
            .for_each(|kid| self.graft(tree.id, kid));
    }

    fn extract(&self, id: GlyphID) -> Tree {
        let Some(node) = self.nodes.get(&id) else {
            return Tree::leaf(id, Body::Canvas);
        };
        Tree {
            kids: node
                .kids
                .iter()
                .map(|k| self.extract(*k))
                .collect(),
            body: node.body.clone(),
            id,
        }
    }
}

fn accepts(parent: &Body, kid: &Body) -> bool {
    matches!((parent, kid), (Body::Canvas, Body::Stroke(_)))
}

fn ids(tree: &Tree) -> Vec<GlyphID> {
    iter::once(tree.id)
        .chain(tree.kids.iter().flat_map(ids))
        .collect()
}

fn repeated(ids: &[GlyphID]) -> Option<&GlyphID> {
    let mut seen: Vec<&GlyphID> = ids.iter().collect();
    seen.sort();
    seen.windows(2)
        .find(|pair| pair[0] == pair[1])
        .map(|pair| pair[0])
}

fn step(r: &mut Reader<'_>, last: Spot) -> Result<Option<Spot>> {
    if r.done() {
        return Ok(None);
    }
    let x = last.at.x.0 + r.int()?;
    let y = last.at.y.0 + r.int()?;
    let pressure = i64::from(last.pressure) + r.int()?;
    let pressure = u16::try_from(pressure).map_err(|_| Error::Range)?;
    let at = Point::new(Sp(x), Sp(y));
    Ok(Some(Spot { at, pressure }))
}

/* Codec for glyphs */

impl Object for Tree {
    const KIND: Kind = Kind::Tree;
    const SCHEMA: u8 = 1;
}

impl Encode for Tree {
    fn encode(&self, w: &mut Writer) {
        w.uint(self.id.0);
        w.put(&self.body);
        w.uint(self.kids.len() as u64);
        self.kids
            .iter()
            .for_each(|k| w.put(k));
        w.put(&Ext::default());
    }
}

impl Decode for Tree {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        tree(r, 0)
    }
}

impl Encode for Body {
    fn encode(&self, w: &mut Writer) {
        match self {
            Body::Stroke(stroke) => {
                w.uint(STROKE);
                w.put(stroke);
            },
            Body::Canvas => w.uint(CANVAS),
        }
        w.put(&Ext::default());
    }
}

impl Decode for Body {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let body = match r.uint()? {
            STROKE => Body::Stroke(r.get()?),
            CANVAS => Body::Canvas,
            _ => return Err(Error::Range),
        };
        r.get::<Ext>()?;
        Ok(body)
    }
}

impl Encode for Stroke {
    fn encode(&self, w: &mut Writer) {
        w.uint(u64::from(self.brush.version));
        w.put(&self.brush.min);
        w.put(&self.brush.max);
        w.uint(u64::from(self.paint.tone));
        w.uint(u64::from(self.paint.color));
        w.put(&self.origin);
        w.bytes(&self.spots);
    }
}

impl Decode for Stroke {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let byte = |r: &mut Reader<'_>| {
            u8::try_from(r.uint()?).map_err(|_| Error::Range)
        };
        let version = byte(r)?;
        let min: Sp = r.get()?;
        let max: Sp = r.get()?;
        let tone = byte(r)?;
        let color = byte(r)?;
        let origin: Point = r.get()?;
        let brush = Brush { version, min, max };
        let paint = Paint { color, tone };
        let spots: Arc<[u8]> = r.bytes()?.into();
        let stroke = Stroke {
            origin,
            brush,
            paint,
            spots,
        };
        valid(&stroke)?;
        Ok(stroke)
    }
}

fn tree(r: &mut Reader<'_>, depth: u8) -> Result<Tree> {
    if depth >= DEPTH {
        return Err(Error::Range);
    }
    let id = GlyphID(r.uint()?);
    let body: Body = r.get()?;
    let count = r.count()?;
    let kids = (0..count)
        .map(|_| tree(r, depth + 1))
        .collect::<Result<Vec<Tree>>>()?;
    r.get::<Ext>()?;
    Ok(Tree { body, kids, id })
}

fn valid(stroke: &Stroke) -> Result<()> {
    let mut r = Reader::new(&stroke.spots);
    let mut last = Spot {
        at: stroke.origin,
        pressure: 0,
    };
    let mut first = true;
    while let Some(spot) = step(&mut r, last)? {
        let far = |sp: Sp| sp.0.abs() >= LIMIT;
        if far(spot.at.x) || far(spot.at.y) || first && spot.at != stroke.origin
        {
            return Err(Error::Range);
        }
        first = false;
        last = spot;
    }
    match first {
        true => Err(Error::Truncated),
        false => Ok(()),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::open;
    use crate::codec::seal;

    fn stroke(points: &[(i64, i64, u16)]) -> Stroke {
        let spots: Vec<Spot> = points
            .iter()
            .map(|&(x, y, pressure)| Spot {
                at: Point::new(Sp(x), Sp(y)),
                pressure,
            })
            .collect();
        let brush = Brush {
            version: 1,
            min: Sp(10),
            max: Sp(30),
        };
        let paint = Paint { tone: 0, color: 0 };
        Stroke::new(brush, paint, &spots).unwrap()
    }

    fn insert(doc: &Doc, id: u64, s: Stroke) -> Edit {
        Edit::Insert {
            tree: Tree::leaf(GlyphID(id), Body::Stroke(s)),
            parent: GlyphID::ROOT,
            at: doc.kids(GlyphID::ROOT).len() as u32,
        }
    }

    #[test]
    fn strokes_keep_their_spots_and_round_trip() {
        let s = stroke(&[(5, 5, 100), (-7, 12, 65_535), (-7, 12, 0)]);
        let spots: Vec<(i64, i64, u16)> = s
            .spots()
            .map(|p| (p.at.x.0, p.at.y.0, p.pressure))
            .collect();
        assert_eq!(
            spots,
            vec![(5, 5, 100), (-7, 12, 65_535), (-7, 12, 0)]
        );
        let tree = Tree::leaf(GlyphID(1), Body::Stroke(s));
        assert_eq!(open::<Tree>(&seal(&tree)), Ok(tree));
    }

    #[test]
    fn brushes_interpolate_by_pressure() {
        let s = stroke(&[(0, 0, 0)]);
        assert_eq!(s.brush.radius(0), Sp(10));
        assert_eq!(s.brush.radius(PRESSURE), Sp(30));
        assert_eq!(s.brush.radius(PRESSURE / 2), Sp(19));
    }

    #[test]
    fn edits_return_inverses_that_restore_the_tree() {
        let mut doc = Doc::new(Body::Canvas);
        let empty = seal(&doc.tree());
        let a = insert(&doc, 1, stroke(&[(0, 0, 1)]));
        let undo_a = doc.apply(&a).unwrap();
        let b = insert(&doc, 2, stroke(&[(9, 9, 1), (10, 10, 2)]));
        let undo_b = doc.apply(&b).unwrap();
        let both = seal(&doc.tree());
        let erase = Edit::Batch(vec![
            Edit::Remove { id: GlyphID(1) },
            Edit::Remove { id: GlyphID(2) },
        ]);
        let unerase = doc.apply(&erase).unwrap();
        assert!(doc.kids(GlyphID::ROOT).is_empty());
        doc.apply(&unerase).unwrap();
        assert_eq!(seal(&doc.tree()), both);
        doc.apply(&undo_b).unwrap();
        doc.apply(&undo_a).unwrap();
        assert_eq!(seal(&doc.tree()), empty);
        assert_eq!(doc.next(), 3);
    }

    #[test]
    fn refusals_leave_the_document_unchanged() {
        let mut doc = Doc::new(Body::Canvas);
        doc.apply(&insert(&doc, 1, stroke(&[(0, 0, 1)])))
            .unwrap();
        let before = seal(&doc.tree());
        let reused = insert(&doc, 1, stroke(&[(0, 0, 1)]));
        assert_eq!(
            doc.apply(&reused),
            Err(Refusal::Taken(GlyphID(1)))
        );
        let canvas = Edit::Insert {
            tree: Tree::leaf(GlyphID(5), Body::Canvas),
            parent: GlyphID::ROOT,
            at: 0,
        };
        assert_eq!(
            doc.apply(&canvas),
            Err(Refusal::Rejects(GlyphID::ROOT))
        );
        let half = Edit::Batch(vec![
            Edit::Remove { id: GlyphID(1) },
            Edit::Remove { id: GlyphID(9) },
        ]);
        assert_eq!(
            doc.apply(&half),
            Err(Refusal::Missing(GlyphID(9)))
        );
        assert_eq!(seal(&doc.tree()), before);
    }

    #[test]
    fn documents_rebuild_from_their_trees() {
        let mut doc = Doc::new(Body::Canvas);
        doc.apply(&insert(&doc, 4, stroke(&[(0, 0, 1)])))
            .unwrap();
        let copy = Doc::from(doc.tree(), doc.next()).unwrap();
        assert_eq!(seal(&copy.tree()), seal(&doc.tree()));
        assert_eq!(copy.next(), 5);
    }

    #[test]
    fn decoding_refuses_malformed_strokes() {
        let mut w = Writer::new();
        w.uint(1);
        w.int(0);
        w.int(0);
        w.uint(0);
        w.uint(0);
        w.int(0);
        w.int(0);
        w.bytes(&[]);
        let out = Stroke::decode(&mut Reader::new(&w.finish()));
        assert_eq!(out, Err(Error::Truncated));
    }
}
