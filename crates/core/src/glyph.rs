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

use crate::applet;
use crate::applet::Applet;
use crate::backdrop;
use crate::backdrop::Backdrop;
use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::codec::bytes;
use crate::codec::record;
use crate::codec::tagged;
use crate::codec::whole;
use crate::edit::Edit;
use crate::edit::Outcome;
use crate::edit::Refusal;
use crate::epub;
use crate::epub::BOOK;
use crate::epub::Epub;
use crate::epub::Setting;
use crate::geom::LIMIT;
use crate::geom::Place;
use crate::geom::Point;
use crate::geom::Rect;
use crate::geom::Sp;
use crate::hash::DocID;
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

const PAGES: u64 = 1 << 63;
const DEPTH: u8 = 64;
const PLACE: u16 = 2;

/* TYPE ALIASES */

/// A stored object, and the document it is a version of, if a link says so.
pub type Sourced = (Option<DocID>, Named);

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
    /// The root of an EPUB: its text, set as it says, and highlights of it.
    Epub(Epub),
    /// An interactive bubble of a reply.
    Applet(Box<Applet>),
    /// What is printed on a note's paper, under its strokes.
    Backdrop(Backdrop),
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
    /// The root of the PDF stored as `media`, as it is filed.
    pub fn pdf(media: Hash) -> Self {
        let arrange = Arrange::Column;
        Self::Pdf(Pdf { media, arrange })
    }

    /// The root of the EPUB stored as `media`, as it is filed.
    pub fn epub(media: Hash) -> Self {
        let setting = Setting::default();
        Self::Epub(Epub { media, setting })
    }

    /// The stored objects the glyph names: a book's file, an image, what is
    /// printed on a note, a reply's figures, the version a linked portal
    /// stamps, kept as long as the link exists, the version a pending question
    /// was sent from, kept, and backed up, while it waits, or what an opaque
    /// glyph says it names.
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
            Body::Backdrop(backdrop) => backdrop.framed().named,
            Body::Applet(applet) => applet.framed().named,
            Body::Epub(epub) => epub.framed().named,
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
            _ => None,
        }
    }

    /// It in the frame of kinds added after the format froze, if it is one
    /// of them.
    fn framed(&self) -> Body {
        match self {
            Body::Applet(applet) => Body::Opaque(Box::new(applet.framed())),
            Body::Backdrop(backdrop) => {
                Body::Opaque(Box::new(backdrop.framed()))
            },
            Body::Epub(epub) => Body::Opaque(Box::new(epub.framed())),
            body => body.clone(),
        }
    }

    /// `body`, out of its frame if this build knows the kind framed and all
    /// that is said there; or else as it is, unless it is an EPUB, of which
    /// nothing could be shown.
    fn known(body: Body) -> Result<Body> {
        let Body::Opaque(frame) = body else {
            return Ok(body);
        };
        let known = match frame.kind {
            backdrop::KIND => Backdrop::read(&frame).map(Body::Backdrop),
            applet::KIND => Applet::read(&frame)
                .map(Box::new)
                .map(Body::Applet),
            epub::KIND => Some(Body::Epub(Epub::read(&frame)?)),
            _ => None,
        };
        Ok(known.unwrap_or(Body::Opaque(frame)))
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

    /// Every stored object the glyphs of the tree name, each with the
    /// document it is a version of, if a link stamps it.
    pub fn sourced(&self) -> Vec<Sourced> {
        let source = self
            .body
            .portal()
            .filter(|portal| portal.linked)
            .map(|portal| portal.origin.path.doc);
        self.body
            .named()
            .into_iter()
            .map(|named| (source, named))
            .chain(
                self.kids
                    .iter()
                    .flat_map(Tree::sourced),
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

    /// How many glyphs deep it goes, itself included.
    pub fn height(&self) -> usize {
        1 + self
            .kids
            .iter()
            .map(Tree::height)
            .max()
            .unwrap_or(0)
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
                doc.apply(&Edit::insert(parent, at, kid))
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

    /// Glyph `id`, and each glyph that holds the one before, up to the root.
    pub fn above(&self, id: GlyphID) -> impl Iterator<Item = GlyphID> {
        iter::successors(Some(id), |at| {
            (*at != GlyphID::ROOT)
                .then(|| self.up(*at))
                .flatten()
        })
    }

    /// The bounds of glyph `id` in the space of what holds it: of a stroke,
    /// its ink; of a copy or a link, its frame where it sits; of a
    /// highlight, its text's boxes. Nothing for the rest.
    pub fn extent(&self, id: GlyphID) -> Option<Rect> {
        let node = self.nodes.get(&id)?;
        match &node.body {
            Body::Highlight(highlight) => highlight
                .span
                .quads
                .iter()
                .map(|(_, quad)| *quad)
                .reduce(Rect::join),
            Body::Portal(portal) => {
                let frame = portal.frame()?;
                Some(Rect {
                    min: node.place.apply(frame.min),
                    max: node.place.apply(frame.max),
                })
            },
            Body::Stroke(stroke) => {
                let reach = stroke.brush.max;
                let reach = Point::new(reach, reach);
                stroke
                    .spots()
                    .map(|spot| Rect {
                        min: spot.at + -reach,
                        max: spot.at + reach,
                    })
                    .reduce(Rect::join)
            },
            Body::Session(_)
            | Body::Raster(_)
            | Body::Opaque(_)
            | Body::Applet(_)
            | Body::Backdrop(_)
            | Body::Reply(_)
            | Body::Turn(_)
            | Body::Epub(_)
            | Body::Canvas
            | Body::Pdf(_)
            | Body::Page
            | Body::Snap => None,
        }
    }

    /// How many glyphs deep glyph `id` goes, itself included.
    pub fn height(&self, id: GlyphID) -> usize {
        1 + self
            .kids(id)
            .iter()
            .map(|kid| self.height(*kid))
            .max()
            .unwrap_or(0)
    }

    /// How many glyphs hold glyph `id`, one in another, up to the root.
    fn depth(&self, id: GlyphID) -> usize {
        self.above(id).skip(1).count()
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
        let ranked = matches!(host.body, Body::Turn(_) | Body::Portal(_));
        let later = if ranked { host.kids.as_slice() } else { &[] };
        let shifted = later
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
            false => accepts(&host.body, at as usize, &tree.body),
        };
        let deep = self.depth(parent) + tree.height() >= usize::from(DEPTH);
        let fits = takes
            && !deep
            && nests(tree)
            && placed
            && shifted
            && tree.body != Body::Snap;
        if self.frozen(parent) {
            return Err(Refusal::Frozen(parent));
        }
        if !fits
            || at as usize > host.kids.len()
            || !self.follows(&tree.body, (parent, at))
        {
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
        let up = |at| self.body(self.up(at)?);
        self.above(id)
            .any(|at| match self.body(at) {
                Some(Body::Snap) => {
                    matches!(up(at), Some(Body::Portal(p)) if p.linked)
                },
                Some(Body::Turn(turn)) => {
                    at != id && turn.frozen() && !self.lax
                },
                Some(Body::Opaque(_)) => !self.lax,
                _ => false,
            })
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
        Ok(Edit::insert(parent, at, tree))
    }

    /// Gives the root `body`, if it is an EPUB's, and that is the same book
    /// set in another way. No other root ever changes.
    fn reset(&mut self, body: &Body) -> Outcome<Edit> {
        let refused = Refusal::Rejects(GlyphID::ROOT);
        let node = self
            .nodes
            .get_mut(&GlyphID::ROOT)
            .ok_or(refused.clone())?;
        match (&node.body, body) {
            (Body::Epub(from), Body::Epub(to)) if from.media == to.media => {
                let body = mem::replace(&mut node.body, body.clone());
                let id = GlyphID::ROOT;
                Ok(Edit::Set { body, id })
            },
            _ => Err(refused),
        }
    }

    /// Gives glyph `id` `body`, of the kind it has, if its parent still
    /// takes it where it is and it still takes every kid it has. Refused for
    /// anything frozen, and for the root but as [`reset`](Self::reset) has
    /// it.
    fn set(&mut self, id: GlyphID, body: &Body) -> Outcome<Edit> {
        if id == GlyphID::ROOT {
            return self.reset(body);
        }
        let node = self
            .nodes
            .get(&id)
            .ok_or(Refusal::Missing(id))?;
        let kind = mem::discriminant(&node.body) == mem::discriminant(body);
        let moves = match (&node.body, body) {
            (Body::Turn(from), Body::Turn(to)) => from.moves(to) || self.lax,
            (Body::Applet(from), Body::Applet(to)) => from.moves(to),
            (Body::Portal(from), Body::Portal(to)) => {
                from.linked == to.linked && from.origin == to.origin
            },
            _ => true,
        };
        if !kind || !moves {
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
            false => accepts(&up.body, at, body),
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

    /// Whether turn `body` may go at index `at` of `parent`, if that is a
    /// session: only after the last turn, and only once that is closed, so
    /// one question at most is open, and it is last; what a routine asked is
    /// answered above that one.
    fn follows(&self, body: &Body, (parent, at): (GlyphID, u32)) -> bool {
        let Some(Body::Session(_)) = self.body(parent) else {
            return true;
        };
        let kids = self.kids(parent);
        let last = kids
            .last()
            .and_then(|id| self.turn(*id));
        let own = matches!(
            body,
            Body::Turn(turn)
                if matches!(**turn, Turn::Reply { context: Some(_), .. })
        );
        let end = match last.is_none_or(Turn::closed) {
            false if own => Some(kids.len() - 1),
            true => Some(kids.len()),
            false => None,
        };
        self.lax || end == Some(at as usize)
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
        _ => accepts(parent, at, kid),
    }
}

/// Whether `parent` takes `kid` at index `at`, as an edit puts it there.
fn accepts(parent: &Body, at: usize, kid: &Body) -> bool {
    match (parent, kid) {
        (Body::Turn(turn), kid) => turn.accepts(at, kid),
        (Body::Session(_), Body::Turn(_)) => true,
        (Body::Portal(_), Body::Snap) => at == 0,
        (Body::Portal(_), Body::Stroke(_)) => at > 0,
        (Body::Canvas | Body::Page | Body::Snap, Body::Portal(_)) => true,
        (Body::Canvas | Body::Page | Body::Snap, Body::Stroke(_)) => true,
        (Body::Snap, Body::Raster(_) | Body::Highlight(_)) => true,
        (Body::Canvas, Body::Backdrop(_)) => true,
        (Body::Page, Body::Highlight(_)) | (Body::Pdf(_), Body::Page) => true,
        (Body::Epub(_), Body::Highlight(_)) => true,
        _ => false,
    }
}

/// Whether `body` belongs where `parent`, whose body is `host`, would hold
/// it: a highlight covers some text, all of it on the page that holds it;
/// or, on a reply or in an EPUB, its plain text, with no boxes; or, in a
/// snap, it is the words quoted, with none either.
fn placed(body: &Body, (parent, host): (GlyphID, &Body)) -> bool {
    let Body::Highlight(highlight) = body else {
        return true;
    };
    if matches!(host, Body::Opaque(_)) {
        return true;
    }
    let quads = &highlight.span.quads;
    if matches!(host, Body::Turn(turn) if matches!(**turn, Turn::Reply { .. }))
    {
        return quads.is_empty() && highlight.span.extractor == PLAIN;
    }
    if matches!(host, Body::Epub(_)) {
        return quads.is_empty() && highlight.span.extractor.engine == BOOK;
    }
    if *host == Body::Snap {
        return quads.is_empty();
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
/// where it stands, and belongs there, and every portal holds its snap.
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
            .all(|(at, kid)| {
                holds(&tree.body, at, &kid.body)
                    && placed(&kid.body, (tree.id, &tree.body))
                    && nests(kid)
            })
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
        w.put(&self.id);
        w.put(&self.body);
        w.put(&self.kids);
        let ext = match self.place == Place::IDENTITY {
            false => Ext::default().with(PLACE, bytes(&self.place)),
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

impl Encode for Doc {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.tree());
        w.uint(self.next());
    }
}

impl Decode for Doc {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Doc::from(r.get()?, r.uint()?).map_err(|_| Error::Range)
    }
}

tagged!(Body {
    0 => Canvas,
    1 => Stroke(stroke),
    2 => Pdf(pdf),
    3 => Page,
    4 => Highlight(highlight),
    5 => Portal(portal),
    6 => Snap,
    7 => Raster(raster),
    8 => Session(session),
    9 => Turn(turn),
    10 => Reply(reply),
    11 => Opaque(opaque),
} (framed, known) { Epub, Applet, Backdrop } ext);

tagged!(Arrange { 0 => Column, 1 => Row, 2 => Spreads });

record!(Pdf { media, arrange });

record!(Highlight { span, paint });

record!(Raster {
    png,
    width,
    height,
    px
});

record!(Opaque { kind, named, bytes });

tagged!(Named { 0 => Head(hash), 1 => File(hash) });

impl Encode for Stroke {
    fn encode(&self, w: &mut Writer) {
        w.uint(u64::from(self.brush.version));
        w.put(&(self.brush.min, self.brush.max));
        w.put(&self.paint);
        w.put(&self.origin);
        w.bytes(&self.spots);
    }
}

impl Decode for Stroke {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let version = r.small()?;
        let (min, max) = r.get()?;
        let stroke = Stroke {
            brush: Brush { version, min, max },
            paint: r.get()?,
            origin: r.get()?,
            spots: r.bytes()?.into(),
        };
        valid(&stroke)?;
        Ok(stroke)
    }
}

impl Encode for Paint {
    fn encode(&self, w: &mut Writer) {
        w.uint(u64::from(self.tone));
        w.uint(u64::from(self.color));
    }
}

impl Decode for Paint {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Paint {
            tone: r.small()?,
            color: r.small()?,
        })
    }
}

impl Encode for GlyphID {
    fn encode(&self, w: &mut Writer) {
        w.uint(self.0);
    }
}

impl Decode for GlyphID {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        r.uint().map(GlyphID)
    }
}

fn tree(r: &mut Reader<'_>, depth: u8) -> Result<Tree> {
    if depth >= DEPTH {
        return Err(Error::Range);
    }
    let id = r.get()?;
    let body = r.get()?;
    let kids = r.list(|r| tree(r, depth + 1))?;
    let ext: Ext = r.get()?;
    let place = match ext.get(PLACE) {
        Some(bytes) => whole(bytes)?,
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
pub(crate) mod test {
    use super::*;

    use crate::codec::open;
    use crate::codec::seal;
    use crate::geom::Rect;
    use crate::path::Extractor;
    use crate::path::Quote;

    fn pdf() -> Doc {
        let media = Hash::of(b"%PDF");
        let arrange = Arrange::Column;
        Doc::new(Body::Pdf(Pdf { media, arrange }))
    }

    /// A PDF whose first page holds one highlight, of the word "marked".
    pub(crate) fn marked() -> Doc {
        let quad = Rect {
            min: Point::new(Sp(10), Sp(10)),
            max: Point::new(Sp(60), Sp(20)),
        };
        let quote = Quote {
            before: "a ".into(),
            exact: "marked".into(),
            after: " word".into(),
        };
        let span = Span {
            extractor: Extractor::default(),
            quads: vec![(0, quad)],
            from: 2,
            to: 8,
            quote,
        };
        let paint = Paint { tone: 1, color: 0 };
        let body = Body::Highlight(Highlight { span, paint });
        let mut doc = pdf();
        doc.apply(&Edit::insert(
            GlyphID::page(0),
            0,
            Tree::leaf(GlyphID(1), body),
        ))
        .unwrap();
        doc
    }

    fn ink(doc: &mut Doc, page: u32, id: u64) -> Edit {
        let tree = Tree::leaf(GlyphID(id), Body::Stroke(stroke(&[(1, 2, 3)])));
        let parent = GlyphID::page(page);
        doc.apply(&Edit::insert(parent, 0, tree))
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
        let at = Edit::insert(GlyphID::page(0), 0, wrong);
        assert_eq!(
            doc.apply(&at),
            Err(Refusal::Taken(GlyphID::page(0)))
        );
        let empty = Tree::leaf(GlyphID::page(2), Body::Page);
        let insert = |tree, at| Edit::insert(GlyphID::ROOT, at, tree);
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
        let make = |id| {
            Edit::insert(
                GlyphID::page(2),
                0,
                Tree::leaf(GlyphID(id), Body::Stroke(stroke(&[(0, 0, 0)]))),
            )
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
    fn what_stands_on_an_opaque_glyph_loads_with_it() {
        let strange = Body::Opaque(Box::new(Opaque {
            named: Vec::new(),
            bytes: vec![1],
            kind: 99,
        }));
        let kids = [
            Body::Stroke(stroke(&[(0, 0, 0)])),
            Body::Highlight(highlight()),
        ]
        .map(|body| Tree::leaf(GlyphID(2), body));
        kids.into_iter().for_each(|kid| {
            let host = |id| Tree {
                kids: vec![kid.clone()],
                ..Tree::leaf(id, strange.clone())
            };
            let under = Tree {
                kids: vec![host(GlyphID(1))],
                ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
            };
            assert!(Doc::from(host(GlyphID::ROOT), 10).is_ok());
            assert!(Doc::from(under, 10).is_ok());
        });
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
        let insert = |parent, tree| Edit::insert(parent, 0, tree);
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
            context: None,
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
        let insert = Edit::insert(GlyphID::ROOT, 0, stroke);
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
        let insert = Edit::insert(GlyphID::ROOT, 0, page);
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
            Edit::insert(
                GlyphID::page(page),
                0,
                Tree::leaf(GlyphID(9), Body::Highlight(mark)),
            )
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
        let insert = |id| Edit::insert(GlyphID::ROOT, 0, stroke(id));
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
        let insert =
            |parent| Edit::insert(parent, 0, Tree::leaf(GlyphID(2), mark()));
        doc.apply(&insert(GlyphID::page(4)))
            .unwrap();
        let tree = doc.tree();
        assert_eq!(open::<Tree>(&seal(&tree)), Ok(tree));
        let mut note = Doc::new(Body::Canvas);
        let refused = note.apply(&insert(GlyphID::ROOT));
        assert_eq!(refused, Err(Refusal::Rejects(GlyphID::ROOT)));
    }

    /// Taken in, it could be removed, and that not undone.
    #[test]
    fn a_page_comes_with_no_highlight_of_another() {
        let mark = Tree::leaf(GlyphID(2), Body::Highlight(highlight()));
        let page = |n| Tree {
            kids: vec![mark.clone()],
            ..Tree::leaf(GlyphID::page(n), Body::Page)
        };
        let put = |n| pdf().apply(&Edit::insert(GlyphID::ROOT, 0, page(n)));
        assert!(put(4).is_ok());
        assert_eq!(put(3), Err(Refusal::Rejects(GlyphID::ROOT)));
    }

    #[test]
    fn a_highlight_is_not_set_to_one_of_another_page() {
        let mut doc = marked();
        let id = GlyphID(1);
        let body = Body::Highlight(highlight());
        let moved = doc.apply(&Edit::Set { body, id });
        assert_eq!(moved, Err(Refusal::Rejects(id)));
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

    /// A stroke, 10 to 30 sp in radius, through `points`, each at a
    /// pressure.
    pub(crate) fn stroke(points: &[(i64, i64, u16)]) -> Stroke {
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
        Edit::insert(
            GlyphID::ROOT,
            doc.kids(GlyphID::ROOT).len() as u32,
            Tree::leaf(GlyphID(id), Body::Stroke(s)),
        )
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
        let canvas = Edit::insert(
            GlyphID::ROOT,
            0,
            Tree::leaf(GlyphID(5), Body::Canvas),
        );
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
