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
//!
//! A PDF's root holds a page node for each page that has kids, in ascending
//! page order, under ids reserved for pages. A page without kids has no node:
//! inserting into a page creates its node, and removing its last kid removes
//! it, so an edit and its inverse stay exact.

use std::collections::BTreeMap;
use std::iter;
use std::mem;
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
use crate::geom::Place;
use crate::geom::Point;
use crate::geom::Rect;
use crate::geom::Sp;
use crate::hash::Hash;
use crate::path::Span;
use crate::portal::Portal;
use crate::richtext::Block;
use crate::session::PLAIN;
use crate::session::Reply;
use crate::session::Session;
use crate::session::Stage;
use crate::session::Turn;

/* CONSTANTS */

/// Full pen pressure.
pub const PRESSURE: u16 = u16::MAX;

const HIGHLIGHT: u64 = 4;
const CANVAS: u64 = 0;
const STROKE: u64 = 1;
const PORTAL: u64 = 5;
const PAGE: u64 = 3;
const SNAP: u64 = 6;
const PDF: u64 = 2;
const SESSION: u64 = 8;
const RASTER: u64 = 7;
const REPLY: u64 = 10;
const TURN: u64 = 9;
const OPAQUE: u64 = 11;
const PAGES: u64 = 1 << 63;
const DEPTH: u8 = 64;
const PLACE: u16 = 2;

/* ENUMERATIONS */

/// What a glyph is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// A highlight on a span of a page's text.
    Highlight(Highlight),
    /// A selection copied or linked from a source: its snap first, then
    /// its annotations.
    Portal(Box<Portal>),
    /// A pen stroke.
    Stroke(Stroke),
    /// The root of a PDF: its pages, as the file has them.
    Pdf(Pdf),
    /// The root of a handwritten note: an unbounded surface for strokes.
    Canvas,
    /// A PDF page, holding what is written on it in its own space.
    Page,
    /// What a portal holds: the glyphs copied, frozen while it is linked.
    Snap,
    /// An image of what a region of a page showed, in a portal's snap.
    Raster(Raster),
    /// The root of a conversation with the agent: a column of turns.
    Session(Session),
    /// A turn of a session.
    Turn(Box<Turn>),
    /// The agent's reply, at the head of its turn.
    Reply(Arc<Reply>),
    /// A glyph of a kind a newer build writes, kept as it came.
    Opaque(Box<Opaque>),
}

/// A stored object a glyph names, which must be kept while the glyph is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Named {
    /// A checkpoint: kept with its tree, and what that tree names.
    Head(Hash),
    /// A file, such as a PDF: kept as it is.
    File(Hash),
}

/// How a PDF's pages are laid out for reading; the view applies it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Arrange {
    /// Two pages side by side, as a book opens.
    Spreads,
    /// One page under the other.
    #[default]
    Column,
    /// One page beside the other.
    Row,
}

/* API STRUCTURES */

/// A glyph of a kind this build does not know, as a newer build wrote it
/// in the frame kept for kinds added after the format froze: kept as it
/// came, frozen, drawn as nothing, put in no edit, and loaded wherever it
/// is; the stored objects it names are kept with it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Opaque {
    /// The stored objects it names.
    pub named: Vec<Named>,
    /// What it holds, as the build that knows its kind writes it.
    pub bytes: Vec<u8>,
    /// Its kind, as that build numbers it.
    pub kind: u64,
}

/// A glyph's identity within its document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlyphID(pub u64);

/// A PDF root: the file, by the hash of its bytes, and its arrangement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pdf {
    /// The PDF file.
    pub media: Hash,
    /// How its pages are laid out.
    pub arrange: Arrange,
}

/// An image of what a region of a page showed: a stored PNG, `px` pixels
/// across and down, shown `width` by `height` from its glyph's origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Raster {
    /// How tall it shows.
    pub height: Sp,
    /// How wide it shows.
    pub width: Sp,
    /// Its pixels across and down.
    pub px: (u32, u32),
    /// The PNG.
    pub png: Hash,
}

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

/// A highlight: the text it marks, and how.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Highlight {
    /// The text.
    pub span: Span,
    /// How it is marked.
    pub paint: Paint,
}

/// What a stroke or a highlight lays down.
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
    /// Where it sits in its parent.
    pub place: Place,
    /// The glyph's id.
    pub id: GlyphID,
    /// What it is.
    pub body: Body,
}

/// A document: its glyphs, and the next id to hand out. While it is laid
/// down as it was (loaded, or a refused batch undone), it is `lax`: what
/// goes back in is checked by what its parent holds, not what it takes.
#[derive(Clone, Debug)]
pub struct Doc {
    nodes: BTreeMap<GlyphID, Node>,
    next: u64,
    lax: bool,
}

/* STRUCTURES */

#[derive(Clone, Debug)]
struct Node {
    kids: Vec<GlyphID>,
    place: Place,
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

    /// The id of page `n`, counted from 0.
    pub fn page(n: u32) -> GlyphID {
        GlyphID(PAGES + u64::from(n))
    }

    /// The page number, if the id is a page's.
    pub fn number(self) -> Option<u32> {
        u32::try_from(self.0.checked_sub(PAGES)?).ok()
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

    /// The same stroke moved by `by`.
    pub fn moved(&self, by: Point) -> Self {
        let origin = Point::new(
            Sp(self
                .origin
                .x
                .0
                .saturating_add(by.x.0)),
            Sp(self
                .origin
                .y
                .0
                .saturating_add(by.y.0)),
        );
        Self {
            spots: Arc::clone(&self.spots),
            origin,
            ..*self
        }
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

impl Body {
    /// The stored objects the glyph names: a PDF's file, an image, a
    /// reply's figures, the version a linked portal stamps, kept as long as
    /// the link exists, the version a pending question was sent from,
    /// kept, and backed up, while it waits, or what an opaque glyph says it
    /// names.
    pub fn named(&self) -> Vec<Named> {
        match self {
            Body::Portal(portal) if portal.linked => {
                vec![Named::Head(portal.origin.version.head)]
            },
            Body::Turn(turn) => match &**turn {
                Turn::Ask(Stage::Pending { version, .. }) => {
                    vec![Named::Head(*version)]
                },
                Turn::Ask(_) | Turn::Reply { .. } => Vec::new(),
            },
            Body::Reply(reply) => reply
                .blocks
                .iter()
                .flat_map(Block::figures)
                .map(Named::File)
                .collect(),
            Body::Raster(raster) => vec![Named::File(raster.png)],
            Body::Pdf(pdf) => vec![Named::File(pdf.media)],
            Body::Opaque(opaque) => opaque.named.clone(),
            Body::Portal(_)
            | Body::Highlight(_)
            | Body::Session(_)
            | Body::Stroke(_)
            | Body::Canvas
            | Body::Page
            | Body::Snap => Vec::new(),
        }
    }

    /// The portal it is, if it is one.
    pub fn portal(&self) -> Option<&Portal> {
        match self {
            Body::Portal(portal) => Some(portal),
            Body::Highlight(_)
            | Body::Session(_)
            | Body::Raster(_)
            | Body::Stroke(_)
            | Body::Reply(_)
            | Body::Turn(_)
            | Body::Canvas
            | Body::Pdf(_)
            | Body::Page
            | Body::Opaque(_)
            | Body::Snap => None,
        }
    }
}

impl Tree {
    /// Every stored object the glyphs of the tree name.
    pub fn named(&self) -> Vec<Named> {
        self.body
            .named()
            .into_iter()
            .chain(
                self.kids
                    .iter()
                    .flat_map(Tree::named),
            )
            .collect()
    }

    /// Every file the glyphs of the tree name, leaving out the versions.
    pub fn files(&self) -> Vec<Hash> {
        self.named()
            .into_iter()
            .filter_map(|named| match named {
                Named::File(hash) => Some(hash),
                Named::Head(_) => None,
            })
            .collect()
    }

    /// Every version the tree names: those its links stamp, and those its
    /// pending questions were sent from.
    pub fn heads(&self) -> Vec<Hash> {
        self.named()
            .into_iter()
            .filter_map(|named| match named {
                Named::Head(hash) => Some(hash),
                Named::File(_) => None,
            })
            .collect()
    }

    /// A glyph without kids.
    pub fn leaf(id: GlyphID, body: Body) -> Self {
        Self {
            place: Place::IDENTITY,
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
            place: Place::IDENTITY,
            up: GlyphID::ROOT,
            kids: Vec::new(),
            body: root,
        };
        Self {
            nodes: BTreeMap::from([(GlyphID::ROOT, node)]),
            lax: false,
            next: 1,
        }
    }

    /// The document `tree` describes, handing out ids from `next`: laid
    /// down by what each glyph holds, as it was when written.
    pub fn from(tree: Tree, next: u64) -> Outcome<Self> {
        if tree.id != GlyphID::ROOT {
            return Err(Refusal::Taken(tree.id));
        }
        if tree.place != Place::IDENTITY {
            return Err(Refusal::Rejects(GlyphID::ROOT));
        }
        let mut doc = Self::new(tree.body);
        doc.next = next.max(1);
        doc.lax = true;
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
        doc.lax = false;
        Ok(doc)
    }

    /// The whole document as a tree.
    pub fn tree(&self) -> Tree {
        self.extract(GlyphID::ROOT)
    }

    /// Glyph `id` and its subtree, detached, if it is there.
    pub fn tree_of(&self, id: GlyphID) -> Option<Tree> {
        self.nodes
            .contains_key(&id)
            .then(|| self.extract(id))
    }

    /// Where glyph `id` sits in its parent, if it is there.
    pub fn place(&self, id: GlyphID) -> Option<Place> {
        self.nodes
            .get(&id)
            .map(|node| node.place)
    }

    /// The parent of glyph `id`, if it is there; the root is its own.
    pub fn up(&self, id: GlyphID) -> Option<GlyphID> {
        self.nodes
            .get(&id)
            .map(|node| node.up)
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

    /// Glyph `id`, if it is a session's turn.
    pub fn turn(&self, id: GlyphID) -> Option<&Turn> {
        match self.body(id)? {
            Body::Turn(turn) => Some(turn),
            _ => None,
        }
    }

    /// Applies `edit`, returning the edit that undoes it. A refused edit
    /// leaves the document unchanged.
    pub fn apply(&mut self, edit: &Edit) -> Outcome<Edit> {
        match edit {
            Edit::Insert { parent, tree, at } => {
                self.insert(*parent, *at, tree)
            },
            Edit::Set { body, id } => self.set(*id, body),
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
        let blank = self.blank(parent);
        let host = match &blank {
            Some(page) => page,
            None => self
                .nodes
                .get(&parent)
                .ok_or(Refusal::Missing(parent))?,
        };
        let placed = placed(&tree.body, (parent, &host.body)) && unplaced(tree);
        let shifted = host
            .kids
            .iter()
            .enumerate()
            .skip(at as usize)
            .all(|(n, kid)| {
                let body = self
                    .nodes
                    .get(kid)
                    .map(|node| &node.body);
                body.is_some_and(|body| holds(&host.body, n + 1, body))
            });
        let takes = match self.lax {
            true => holds(&host.body, at as usize, &tree.body),
            false => accepts(&host.body, at as usize, (&tree.body, tree.place)),
        };
        let fits = takes
            && nests(tree)
            && placed
            && shifted
            && tree.body != Body::Snap;
        if self.frozen(parent) {
            return Err(Refusal::Frozen(parent));
        }
        if !fits || at as usize > host.kids.len() || !self.follows(parent, at) {
            return Err(Refusal::Rejects(parent));
        }
        if tree.body == Body::Page && tree.id.number().is_none() {
            return Err(Refusal::Taken(tree.id));
        }
        let ids = ids(tree);
        let clash = ids.iter().find(|id| {
            let page = **id == tree.id && tree.body == Body::Page;
            id.counted() == page || self.nodes.contains_key(id)
        });
        if let Some(id) = clash.or(repeated(&ids)) {
            return Err(Refusal::Taken(*id));
        }
        if tree.body == Body::Page && !self.slot(tree, at) {
            return Err(Refusal::Rejects(parent));
        }
        if let Some(page) = blank {
            self.open(parent, page);
        }
        self.graft(parent, tree);
        let kids = &mut self
            .nodes
            .get_mut(&parent)
            .ok_or(Refusal::Missing(parent))?
            .kids;
        kids.insert(at as usize, tree.id);
        let top = ids
            .iter()
            .filter(|id| id.counted())
            .map(|id| id.0 + 1)
            .max();
        self.next = self.next.max(top.unwrap_or(0));
        Ok(Edit::Remove { id: tree.id })
    }

    /// The node a page about to receive its first kid gets, if `id` is a
    /// page of a PDF without one.
    fn blank(&self, id: GlyphID) -> Option<Node> {
        id.number()?;
        let root = &self
            .nodes
            .get(&GlyphID::ROOT)?
            .body;
        let pdf = matches!(root, Body::Pdf(_));
        (pdf && !self.nodes.contains_key(&id)).then(|| Node {
            place: Place::IDENTITY,
            up: GlyphID::ROOT,
            kids: Vec::new(),
            body: Body::Page,
        })
    }

    /// Adds `page`'s node at its place among the root's pages.
    fn open(&mut self, id: GlyphID, page: Node) {
        self.nodes.insert(id, page);
        if let Some(root) = self.nodes.get_mut(&GlyphID::ROOT) {
            let at = root
                .kids
                .partition_point(|k| *k < id);
            root.kids.insert(at, id);
        }
    }

    /// Whether `at` is where the page `tree` belongs among the root's
    /// pages, and the page has kids, since an empty page has no node.
    fn slot(&self, tree: &Tree, at: u32) -> bool {
        let Some(root) = self.nodes.get(&GlyphID::ROOT) else {
            return false;
        };
        let place = root
            .kids
            .partition_point(|k| *k < tree.id);
        !tree.kids.is_empty() && place == at as usize
    }

    /// Whether glyph `id` is in the snap of a linked portal, or is that
    /// snap, or is an opaque glyph or in one: frozen, so nothing in it
    /// changes.
    pub fn frozen(&self, id: GlyphID) -> bool {
        let mut at = id;
        loop {
            let Some(node) = self.nodes.get(&at) else {
                return false;
            };
            let linked = node.body == Body::Snap
                && matches!(
                    self.nodes.get(&node.up).map(|up| &up.body),
                    Some(Body::Portal(portal)) if portal.linked
                );
            let sent = at != id
                && matches!(&node.body, Body::Turn(turn) if turn.frozen());
            let opaque = matches!(node.body, Body::Opaque(_));
            if linked || opaque || (sent && !self.lax) {
                return true;
            }
            if at == GlyphID::ROOT {
                return false;
            }
            at = node.up;
        }
    }

    fn remove(&mut self, id: GlyphID) -> Outcome<Edit> {
        let node = self
            .nodes
            .get(&id)
            .ok_or(Refusal::Missing(id))?;
        let turn = matches!(node.body, Body::Turn(_)) && !self.lax;
        if id == GlyphID::ROOT || node.body == Body::Snap || turn {
            return Err(Refusal::Rejects(id));
        }
        if self.frozen(id) {
            return Err(Refusal::Frozen(id));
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
        let empty = kids.is_empty();
        ids(&tree)
            .iter()
            .for_each(|gone| drop(self.nodes.remove(gone)));
        if empty && parent.number().is_some() {
            self.close(parent);
        }
        let at = at as u32;
        Ok(Edit::Insert { parent, tree, at })
    }

    /// Gives glyph `id` `body`, of the kind it has, if its parent still
    /// takes it where it is and it still takes every kid it has. Refused for
    /// the root and anything frozen.
    fn set(&mut self, id: GlyphID, body: &Body) -> Outcome<Edit> {
        let node = self
            .nodes
            .get(&id)
            .ok_or(Refusal::Missing(id))?;
        let kind = mem::discriminant(&node.body) == mem::discriminant(body);
        let moves = match (&node.body, body) {
            (Body::Turn(from), Body::Turn(to)) => from.moves(to) || self.lax,
            (Body::Portal(from), Body::Portal(to)) => {
                from.linked == to.linked && from.origin == to.origin
            },
            _ => true,
        };
        if id == GlyphID::ROOT || !kind || !moves {
            return Err(Refusal::Rejects(id));
        }
        if self.frozen(id) {
            return Err(Refusal::Frozen(id));
        }
        let up = self
            .nodes
            .get(&node.up)
            .ok_or(Refusal::Missing(node.up))?;
        if !placed(body, (node.up, &up.body)) {
            return Err(Refusal::Rejects(id));
        }
        let at = up
            .kids
            .iter()
            .position(|kid| *kid == id)
            .unwrap_or(0);
        let held = node
            .kids
            .iter()
            .enumerate()
            .all(|(n, kid)| {
                self.nodes
                    .get(kid)
                    .is_some_and(|k| holds(body, n, &k.body))
            });
        let takes = match self.lax {
            true => holds(&up.body, at, body),
            false => accepts(&up.body, at, (body, node.place)),
        };
        if !takes || !held {
            return Err(Refusal::Rejects(id));
        }
        let node = self
            .nodes
            .get_mut(&id)
            .ok_or(Refusal::Missing(id))?;
        let body = mem::replace(&mut node.body, body.clone());
        Ok(Edit::Set { body, id })
    }

    /// Whether a turn may go at index `at` of `parent`, if that is a
    /// session: only after the last turn, and only once that is closed, so
    /// one question at most is open, and it is last.
    fn follows(&self, parent: GlyphID, at: u32) -> bool {
        let Some(Body::Session(_)) = self.body(parent) else {
            return true;
        };
        let kids = self.kids(parent);
        let last = kids
            .last()
            .and_then(|id| self.turn(*id));
        let end = at as usize == kids.len();
        self.lax || (end && last.is_none_or(Turn::closed))
    }

    /// Removes an empty page's node.
    fn close(&mut self, page: GlyphID) {
        self.nodes.remove(&page);
        if let Some(root) = self.nodes.get_mut(&GlyphID::ROOT) {
            root.kids.retain(|k| *k != page);
        }
    }

    fn batch(&mut self, edits: &[Edit]) -> Outcome<Edit> {
        let next = self.next;
        let mut undo: Vec<Edit> = Vec::new();
        let outcome = edits.iter().try_for_each(|edit| {
            if matches!(edit, Edit::Batch(_)) {
                return Err(Refusal::Nested);
            }
            undo.push(self.apply(edit)?);
            Ok(())
        });
        undo.reverse();
        let undo: Vec<Edit> = undo
            .into_iter()
            .flat_map(|inverse| match inverse {
                Edit::Batch(edits) => edits,
                edit => vec![edit],
            })
            .collect();
        if let Err(refusal) = outcome {
            self.lax = true;
            undo.iter()
                .for_each(|inverse| drop(self.apply(inverse)));
            self.lax = false;
            self.next = next;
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
            place: tree.place,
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
            place: node.place,
            id,
        }
    }
}

/// Whether `parent` may hold `kid` at index `at`, once it is there: what
/// it takes, what a turn holds that it no longer takes, and anything in or
/// under an opaque glyph, which no edit puts there.
fn holds(parent: &Body, at: usize, kid: &Body) -> bool {
    match (parent, kid) {
        (Body::Opaque(_), _) | (_, Body::Opaque(_)) => true,
        (Body::Turn(turn), kid) => turn.holds(at, kid),
        _ => accepts(parent, at, (kid, Place::IDENTITY)),
    }
}

/// Whether `parent` takes `kid`, placed at its place, at index `at`, as an
/// edit puts it there.
fn accepts(parent: &Body, at: usize, (kid, place): (&Body, Place)) -> bool {
    match (parent, kid) {
        (Body::Turn(turn), kid) => turn.accepts(at, kid, place),
        (Body::Session(_), Body::Turn(_)) => true,
        (Body::Portal(_), Body::Snap) => at == 0,
        (Body::Portal(_), Body::Stroke(_)) => at > 0,
        (Body::Canvas | Body::Page | Body::Snap, Body::Portal(_)) => true,
        (Body::Canvas | Body::Page | Body::Snap, Body::Stroke(_)) => true,
        (Body::Snap, Body::Raster(_)) => true,
        (Body::Page, Body::Highlight(_)) | (Body::Pdf(_), Body::Page) => true,
        _ => false,
    }
}

/// A paint: its tone, then its colour.
fn paint(r: &mut Reader<'_>) -> Result<Paint> {
    let byte =
        |r: &mut Reader<'_>| u8::try_from(r.uint()?).map_err(|_| Error::Range);
    Ok(Paint {
        tone: byte(r)?,
        color: byte(r)?,
    })
}

/// Whether `body` belongs where `parent`, whose body is `host`, would hold
/// it: a highlight covers some text, all of it on the page that holds it;
/// or, on a reply, its plain text, with no boxes.
fn placed(body: &Body, (parent, host): (GlyphID, &Body)) -> bool {
    let Body::Highlight(highlight) = body else {
        return true;
    };
    let quads = &highlight.span.quads;
    if matches!(host, Body::Turn(turn) if matches!(**turn, Turn::Reply { .. }))
    {
        return quads.is_empty() && highlight.span.extractor == PLAIN;
    }
    let page = parent.number();
    let near = |sp: Sp| sp.0.unsigned_abs() < LIMIT.unsigned_abs();
    let inside = |r: &Rect| {
        [r.min.x, r.min.y, r.max.x, r.max.y]
            .into_iter()
            .all(near)
    };
    !quads.is_empty()
        && quads
            .iter()
            .all(|(n, r)| Some(*n) == page && inside(r))
}

/// Whether no page in `tree` is placed: page space is the page's own.
fn unplaced(tree: &Tree) -> bool {
    let page = tree.body == Body::Page;
    (!page || tree.place == Place::IDENTITY) && tree.kids.iter().all(unplaced)
}

/// Whether every glyph below the top of `tree` is a kind its parent holds
/// where it stands, and every portal holds its snap.
fn nests(tree: &Tree) -> bool {
    let portal = matches!(tree.body, Body::Portal(_));
    let snapped = tree
        .kids
        .first()
        .is_some_and(|kid| kid.body == Body::Snap);
    (!portal || snapped)
        && tree
            .kids
            .iter()
            .enumerate()
            .all(|(at, kid)| holds(&tree.body, at, &kid.body) && nests(kid))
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
    let add = |a: i64, b: i64| {
        a.checked_add(b)
            .ok_or(Error::Range)
    };
    let x = add(last.at.x.0, r.int()?)?;
    let y = add(last.at.y.0, r.int()?)?;
    let pressure = add(i64::from(last.pressure), r.int()?)?;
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
        let ext = match self.place == Place::IDENTITY {
            false => {
                let mut place = Writer::new();
                place.put(&self.place);
                Ext::default().with(PLACE, place.finish())
            },
            true => Ext::default(),
        };
        w.put(&ext);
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
            Body::Highlight(highlight) => {
                w.uint(HIGHLIGHT);
                w.put(&highlight.span);
                w.uint(u64::from(highlight.paint.tone));
                w.uint(u64::from(highlight.paint.color));
            },
            Body::Stroke(stroke) => {
                w.uint(STROKE);
                w.put(stroke);
            },
            Body::Pdf(pdf) => {
                w.uint(PDF);
                w.hash(&pdf.media);
                w.uint(match pdf.arrange {
                    Arrange::Column => 0,
                    Arrange::Row => 1,
                    Arrange::Spreads => 2,
                });
            },
            Body::Portal(portal) => {
                w.uint(PORTAL);
                w.put(portal.as_ref());
            },
            Body::Raster(raster) => {
                w.uint(RASTER);
                w.hash(&raster.png);
                w.put(&raster.width);
                w.put(&raster.height);
                w.uint(u64::from(raster.px.0));
                w.uint(u64::from(raster.px.1));
            },
            Body::Session(session) => {
                w.uint(SESSION);
                w.put(session);
            },
            Body::Reply(reply) => {
                w.uint(REPLY);
                w.put(reply.as_ref());
            },
            Body::Turn(turn) => {
                w.uint(TURN);
                w.put(turn.as_ref());
            },
            Body::Opaque(opaque) => {
                w.uint(OPAQUE);
                w.put(opaque.as_ref());
            },
            Body::Canvas => w.uint(CANVAS),
            Body::Page => w.uint(PAGE),
            Body::Snap => w.uint(SNAP),
        }
        w.put(&Ext::default());
    }
}

impl Decode for Body {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let body = match r.uint()? {
            HIGHLIGHT => Body::Highlight(Highlight {
                span: r.get()?,
                paint: paint(r)?,
            }),
            STROKE => Body::Stroke(r.get()?),
            PDF => Body::Pdf(Pdf {
                media: r.hash()?,
                arrange: match r.uint()? {
                    0 => Arrange::Column,
                    1 => Arrange::Row,
                    2 => Arrange::Spreads,
                    _ => return Err(Error::Range),
                },
            }),
            PORTAL => Body::Portal(Box::new(r.get()?)),
            RASTER => {
                let png = r.hash()?;
                let width: Sp = r.get()?;
                let height: Sp = r.get()?;
                let pixels = |r: &mut Reader<'_>| {
                    u32::try_from(r.uint()?).map_err(|_| Error::Range)
                };
                let px = (pixels(r)?, pixels(r)?);
                Body::Raster(Raster {
                    height,
                    width,
                    png,
                    px,
                })
            },
            SESSION => Body::Session(r.get()?),
            REPLY => Body::Reply(Arc::new(r.get()?)),
            TURN => Body::Turn(Box::new(r.get()?)),
            OPAQUE => Body::Opaque(Box::new(r.get()?)),
            CANVAS => Body::Canvas,
            PAGE => Body::Page,
            SNAP => Body::Snap,
            _ => return Err(Error::Range),
        };
        r.get::<Ext>()?;
        Ok(body)
    }
}

impl Encode for Opaque {
    fn encode(&self, w: &mut Writer) {
        w.uint(self.kind);
        w.uint(self.named.len() as u64);
        self.named
            .iter()
            .for_each(|named| match named {
                Named::Head(hash) => {
                    w.uint(0);
                    w.hash(hash);
                },
                Named::File(hash) => {
                    w.uint(1);
                    w.hash(hash);
                },
            });
        w.bytes(&self.bytes);
    }
}

impl Decode for Opaque {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let kind = r.uint()?;
        let count = r.count()?;
        let named = (0..count)
            .map(|_| {
                Ok(match r.uint()? {
                    0 => Named::Head(r.hash()?),
                    1 => Named::File(r.hash()?),
                    _ => return Err(Error::Range),
                })
            })
            .collect::<Result<Vec<Named>>>()?;
        Ok(Opaque {
            bytes: r.bytes()?.to_vec(),
            named,
            kind,
        })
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
        let paint = paint(r)?;
        let origin: Point = r.get()?;
        let brush = Brush { version, min, max };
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
    let ext: Ext = r.get()?;
    let place = match ext.get(PLACE) {
        Some(bytes) => {
            let mut tag = Reader::new(bytes);
            let place = tag.get::<Place>()?;
            tag.end()?;
            place
        },
        None => Place::IDENTITY,
    };
    if ext.has(PLACE) && place == Place::IDENTITY {
        return Err(Error::Range);
    }
    Ok(Tree {
        place,
        body,
        kids,
        id,
    })
}

fn valid(stroke: &Stroke) -> Result<()> {
    let mut r = Reader::new(&stroke.spots);
    let mut last = Spot {
        at: stroke.origin,
        pressure: 0,
    };
    let mut first = true;
    while let Some(spot) = step(&mut r, last)? {
        let far = |sp: Sp| sp.0.unsigned_abs() >= LIMIT.unsigned_abs();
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

    use crate::geom::Rect;
    use crate::path::Extractor;
    use crate::path::Quote;

    use crate::codec::open;
    use crate::codec::seal;

    fn pdf() -> Doc {
        let media = Hash::of(b"%PDF");
        let arrange = Arrange::Column;
        Doc::new(Body::Pdf(Pdf { media, arrange }))
    }

    fn ink(doc: &mut Doc, page: u32, id: u64) -> Edit {
        let tree = Tree::leaf(GlyphID(id), Body::Stroke(stroke(&[(1, 2, 3)])));
        let parent = GlyphID::page(page);
        doc.apply(&Edit::Insert {
            tree,
            parent,
            at: 0,
        })
        .unwrap()
    }

    #[test]
    fn a_place_tag_reads_whole_or_not_at_all() {
        let place = Place::new(1, 2, Point::new(Sp(3), Sp(4))).unwrap();
        let mut value = Writer::new();
        value.put(&place);
        let mut value = value.finish();
        value.push(0);
        let ext = Ext::default().with(PLACE, value);
        let mut w = Writer::new();
        w.uint(0);
        w.put(&Body::Canvas);
        w.uint(0);
        w.put(&ext);
        let bytes = w.finish();
        assert!(
            Reader::new(&bytes)
                .get::<Tree>()
                .is_err()
        );
    }

    #[test]
    fn writing_on_a_page_makes_its_node_and_erasing_unmakes_it() {
        let mut doc = pdf();
        ink(&mut doc, 3, 1);
        ink(&mut doc, 1, 2);
        let pages = [GlyphID::page(1), GlyphID::page(3)];
        assert_eq!(doc.kids(GlyphID::ROOT), pages);
        let undo = doc
            .apply(&Edit::Remove { id: GlyphID(1) })
            .unwrap();
        assert_eq!(doc.kids(GlyphID::ROOT), &pages[..1]);
        doc.apply(&undo).unwrap();
        assert_eq!(doc.kids(GlyphID::ROOT), pages);
        assert_eq!(doc.next(), 3);
        let copy = Doc::from(doc.tree(), doc.next()).unwrap();
        assert_eq!(copy.tree(), doc.tree());
    }

    #[test]
    fn page_ids_are_reserved_and_pages_keep_their_order() {
        let mut doc = pdf();
        let wrong = Tree::leaf(
            GlyphID::page(0),
            Body::Stroke(stroke(&[(0, 0, 0)])),
        );
        let at = Edit::Insert {
            parent: GlyphID::page(0),
            tree: wrong,
            at: 0,
        };
        assert_eq!(
            doc.apply(&at),
            Err(Refusal::Taken(GlyphID::page(0)))
        );
        let empty = Tree::leaf(GlyphID::page(2), Body::Page);
        let insert = |tree, at| Edit::Insert {
            parent: GlyphID::ROOT,
            tree,
            at,
        };
        assert!(
            doc.apply(&insert(empty, 0))
                .is_err()
        );
        ink(&mut doc, 5, 1);
        let mut late = Tree::leaf(GlyphID::page(7), Body::Page);
        late.kids.push(Tree::leaf(
            GlyphID(2),
            Body::Stroke(stroke(&[(0, 0, 0)])),
        ));
        assert!(
            doc.apply(&insert(late.clone(), 0))
                .is_err()
        );
        assert!(doc.apply(&insert(late, 1)).is_ok());
    }

    #[test]
    fn undoing_a_batch_that_made_a_page_is_one_flat_batch() {
        let mut doc = pdf();
        let make = |id| Edit::Insert {
            tree: Tree::leaf(GlyphID(id), Body::Stroke(stroke(&[(0, 0, 0)]))),
            parent: GlyphID::page(2),
            at: 0,
        };
        let undo = doc
            .apply(&Edit::Batch(vec![make(1), make(2)]))
            .unwrap();
        let redo = doc.apply(&undo).unwrap();
        assert!(doc.kids(GlyphID::ROOT).is_empty());
        doc.apply(&redo).unwrap();
        assert_eq!(doc.kids(GlyphID::page(2)).len(), 2);
    }

    #[test]
    fn an_opaque_glyph_loads_anywhere_and_no_edit_touches_it() {
        let kept = Named::File(Hash::of(b"kept"));
        let foreign = || {
            Body::Opaque(Box::new(Opaque {
                named: vec![kept],
                bytes: vec![1],
                kind: 99,
            }))
        };
        let tree = Tree {
            kids: vec![Tree::leaf(GlyphID(1), foreign())],
            ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
        };
        assert!(
            tree.named().contains(&kept),
            "what it names is kept"
        );
        let mut doc = Doc::from(tree, 2).expect("it loads");
        assert!(doc.frozen(GlyphID(1)));
        let remove = Edit::Remove { id: GlyphID(1) };
        assert!(doc.apply(&remove).is_err(), "kept as it came");
        let set = Edit::Set {
            id: GlyphID(1),
            body: Body::Snap,
        };
        assert!(doc.apply(&set).is_err());
        let insert = |parent, tree| Edit::Insert {
            parent,
            tree,
            at: 0,
        };
        let another = Tree::leaf(GlyphID(2), foreign());
        let put = insert(GlyphID::ROOT, another);
        assert!(doc.apply(&put).is_err(), "put in no edit");
        let ink = Tree::leaf(GlyphID(3), Body::Stroke(stroke_body()));
        assert!(
            doc.apply(&insert(GlyphID(1), ink))
                .is_err(),
            "nor in it"
        );
        let reply = Turn::Reply {
            label: "Fast".into(),
        };
        let asked = Turn::Ask(Stage::Open);
        let session = Tree {
            kids: [asked, reply]
                .into_iter()
                .zip([1, 2])
                .map(|(turn, id)| Tree {
                    kids: vec![Tree::leaf(GlyphID(10 + id), foreign())],
                    ..Tree::leaf(GlyphID(id), Body::Turn(Box::new(turn)))
                })
                .collect(),
            ..Tree::leaf(
                GlyphID::ROOT,
                Body::Session(Session { width: Sp(1 << 20) }),
            )
        };
        assert!(Doc::from(session, 20).is_ok(), "in any turn");
    }

    #[test]
    fn inserted_trees_are_checked_at_every_level() {
        let mut doc = Doc::new(Body::Canvas);
        let mut stroke =
            Tree::leaf(GlyphID(1), Body::Stroke(stroke(&[(0, 0, 0)])));
        stroke
            .kids
            .push(Tree::leaf(GlyphID(2), Body::Canvas));
        let insert = Edit::Insert {
            parent: GlyphID::ROOT,
            tree: stroke,
            at: 0,
        };
        assert_eq!(
            doc.apply(&insert),
            Err(Refusal::Rejects(GlyphID::ROOT))
        );
        let mut pdf = pdf();
        let far = GlyphID::page(0).0 + (1 << 33);
        let mut page = Tree::leaf(GlyphID(far), Body::Page);
        page.kids.push(Tree::leaf(
            GlyphID(3),
            Body::Stroke(stroke_body()),
        ));
        let insert = Edit::Insert {
            parent: GlyphID::ROOT,
            tree: page,
            at: 0,
        };
        assert!(pdf.apply(&insert).is_err());
    }

    fn stroke_body() -> Stroke {
        stroke(&[(0, 0, 0)])
    }

    #[test]
    fn a_highlight_must_cover_text_on_its_own_page() {
        let mut doc = pdf();
        let insert = |page: u32, on: Vec<u32>| {
            let mut mark = highlight();
            mark.span.quads = on
                .into_iter()
                .map(|n| (n, mark.span.quads[0].1))
                .collect();
            Edit::Insert {
                tree: Tree::leaf(GlyphID(9), Body::Highlight(mark)),
                parent: GlyphID::page(page),
                at: 0,
            }
        };
        assert!(
            doc.apply(&insert(2, vec![]))
                .is_err(),
            "no text"
        );
        assert!(
            doc.apply(&insert(2, vec![2, 3]))
                .is_err(),
            "another page"
        );
        assert!(
            doc.apply(&insert(2, vec![2]))
                .is_ok()
        );
    }

    #[test]
    fn a_refused_batch_leaves_the_counter_alone() {
        let mut doc = Doc::new(Body::Canvas);
        let stroke =
            |id| Tree::leaf(GlyphID(id), Body::Stroke(stroke(&[(0, 0, 0)])));
        let insert = |id| Edit::Insert {
            parent: GlyphID::ROOT,
            tree: stroke(id),
            at: 0,
        };
        let refused = Edit::Batch(vec![
            insert(1000),
            Edit::Remove { id: GlyphID(5) },
        ]);
        assert!(doc.apply(&refused).is_err());
        assert_eq!(doc.next(), 1);
    }

    #[test]
    fn pdf_trees_round_trip() {
        let mut doc = pdf();
        ink(&mut doc, 4, 1);
        let mark = || Body::Highlight(highlight());
        let insert = |parent| Edit::Insert {
            tree: Tree::leaf(GlyphID(2), mark()),
            at: 0,
            parent,
        };
        doc.apply(&insert(GlyphID::page(4)))
            .unwrap();
        let tree = doc.tree();
        assert_eq!(open::<Tree>(&seal(&tree)), Ok(tree));
        let mut note = Doc::new(Body::Canvas);
        let refused = note.apply(&insert(GlyphID::ROOT));
        assert_eq!(refused, Err(Refusal::Rejects(GlyphID::ROOT)));
    }

    fn highlight() -> Highlight {
        let corner = |x, y| Point::new(Sp(x), Sp(y));
        let quad = Rect {
            min: corner(0, 0),
            max: corner(100, 20),
        };
        let span = Span {
            quads: vec![(4, quad)],
            extractor: Extractor::default(),
            quote: Quote::default(),
            from: 0,
            to: 7,
        };
        let paint = Paint { tone: 1, color: 0 };
        Highlight { span, paint }
    }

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
