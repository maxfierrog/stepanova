//! # Parcel Module
//!
//! A document cut loose from the library it is of, to be a document of
//! another. What it is made of goes along: its writing, its pictures, its
//! book, its answers. What only means something where it was does not: the
//! versions it had, the questions the agent was sent, the settings a bubble
//! changes, and where its links lead, unless that goes along too. A link to
//! what stays behind becomes a copy, which shows and cites the same, and says
//! nothing of what was around it. A question nobody answered yet is answered
//! with nothing, so that whoever has it next does not ask it by mistake.
//!
//! A document is cut loose as it leaves and once more as it arrives, as
//! nobody vouches for a file: what is loose already stays as it is. All that
//! a glyph can be is named here, so that a new kind has to say what becomes
//! of it.

use crate::applet::Applet;
use crate::applet::Group;
use crate::applet::Part;
use crate::applet::Value;
use crate::digest::Print;
use crate::digest::subtree;
use crate::edit::Outcome;
use crate::edit::Refusal;
use crate::geom::Place;
use crate::geom::Shape;
use crate::glyph::Body;
use crate::glyph::Doc;
use crate::glyph::GlyphID;
use crate::glyph::Highlight;
use crate::glyph::Raster;
use crate::glyph::Tree;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::meta::Card;
use crate::path::Path;
use crate::path::Quote;
use crate::path::Selector;
use crate::path::Span;
use crate::portal::Origin;
use crate::portal::Portal;
use crate::portal::Stamped;
use crate::richtext::Block;
use crate::richtext::Inline;
use crate::richtext::Unknown;
use crate::session::Reply;
use crate::session::Stage;
use crate::session::Turn;
use crate::session::silenced;
use crate::version::Semver;

/* CONSTANTS */

/// What stands for a stored object, a document and a digest that stay behind.
pub const NOTHING: Hash = Hash::new([0; 32]);
const NOBODY: DocID = DocID::new([0; 16]);
const UNLIKE: Print = Print::new([0; 32]);

/* TYPE ALIASES */

/// Cuts a picture lying at a place to the shape it shows through, if it can
/// be read.
type Cuts<'a> = &'a dyn Fn(Raster, Place, &Shape) -> Option<Raster>;

/* API STRUCTURES */

/// What goes along, and what is made of the rest.
pub struct Terms<'a> {
    /// The id a document has among those that go along, if it is one.
    pub known: &'a dyn Fn(DocID) -> Option<DocID>,
    /// An answer's Markdown, with links to those alone.
    pub prose: &'a dyn Fn(&str) -> String,
    /// What a picture shows, and nothing it does not.
    pub cuts: Cuts<'a>,
}

/// How much of a document stays behind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// Where each link that leads nowhere now did lead.
    pub links: Vec<DocID>,
    /// Interactive bubbles, of what is not theirs alone.
    pub bubbles: usize,
    /// What a newer version of Stepanova wrote, or cannot be read.
    pub strange: usize,
}

/* STRUCTURES */

/// The work of cutting a document loose.
struct Knife<'a> {
    terms: &'a Terms<'a>,
    left: Left,
}

/// The copy or link that a glyph is in.
#[derive(Clone, Copy)]
struct Within<'a> {
    /// The shape its pictures show through.
    mask: Option<&'a Shape>,
    /// Whether what it was taken from goes along.
    known: bool,
}

/* IMPLEMENTATIONS */

/// `doc` cut loose, on `terms`, and what stays behind.
pub fn closed(doc: &Doc, terms: &Terms) -> Outcome<(Doc, Left)> {
    let left = Left::default();
    let mut knife = Knife { terms, left };
    let tree = knife
        .tree(&doc.tree(), None)
        .ok_or(Refusal::Rejects(GlyphID::ROOT))?;
    let loose = silenced(Doc::from(tree, doc.next())?)?;
    Ok((loose, knife.left))
}

/// What `card` says of a document wherever it is: not where it was left, nor
/// whether it is locked, nor that it is kept out of the library, unless it is
/// a template, which belongs among those.
pub fn carried(card: &Card) -> Card {
    Card {
        hidden: card.hidden && card.work.template(),
        created: card.created,
        title: card.title.clone(),
        work: card.work.clone(),
        place: String::new(),
        locked: false,
        last: None,
    }
}

impl Left {
    /// What stays behind of two documents.
    pub fn and(mut self, other: Left) -> Left {
        self.bubbles += other.bubbles;
        self.strange += other.strange;
        self.links.extend(other.links);
        self
    }
}

impl Knife<'_> {
    /// `tree`, `within` a copy or a link if it is, loose with all it holds;
    /// nothing if it stays behind.
    fn tree(&mut self, tree: &Tree, within: Option<Within>) -> Option<Tree> {
        let body = self.body(tree, within)?;
        let inner = tree
            .body
            .portal()
            .map(|portal| Within {
                known: self.knows(portal.origin.path.doc),
                mask: portal.mask.first(),
            });
        let linked = self.left.links.len();
        let kids: Vec<Tree> = tree
            .kids
            .iter()
            .filter_map(|kid| self.tree(kid, inner.or(within)))
            .collect();
        if tree
            .body
            .portal()
            .is_some_and(|portal| portal.linked)
        {
            self.left.links.truncate(linked);
        }
        if kids.is_empty() && matches!(body, Body::Page) {
            return None;
        }
        let snaps = tree.kids.first().zip(kids.first());
        let body = match body {
            Body::Portal(portal) => {
                Body::Portal(Box::new(self.portal(*portal, snaps)))
            },
            body => body,
        };
        Some(Tree {
            body,
            kids,
            ..*tree
        })
    }

    /// What `tree` itself is, loose, but for a copy or a link.
    fn body(&mut self, tree: &Tree, within: Option<Within>) -> Option<Body> {
        match &tree.body {
            Body::Highlight(Highlight { span, paint }) => {
                let known = within.is_none_or(|within| within.known);
                let span = if known { span.clone() } else { alone(span) };
                let paint = *paint;
                Some(Body::Highlight(Highlight { span, paint }))
            },
            Body::Raster(raster) => {
                let mask = within.and_then(|within| within.mask);
                let cut = match mask {
                    Some(mask) => (self.terms.cuts)(*raster, tree.place, mask),
                    None => Some(*raster),
                };
                self.left.strange += usize::from(cut.is_none());
                cut.map(Body::Raster)
            },
            Body::Applet(applet) => self
                .applet(applet)
                .map(|applet| Body::Applet(Box::new(applet))),
            Body::Reply(reply) => {
                let blocks = self.blocks(&reply.blocks);
                let source = (self.terms.prose)(&reply.source);
                Some(Body::Reply(Reply { blocks, source }.into()))
            },
            Body::Turn(turn) => Some(Body::Turn(Box::new(forgotten(turn)))),
            Body::Opaque(_) => {
                self.left.strange += 1;
                None
            },
            body @ (Body::Backdrop(_)
            | Body::Session(_)
            | Body::Portal(_)
            | Body::Stroke(_)
            | Body::Epub(_)
            | Body::Pdf(_)
            | Body::Canvas
            | Body::Page
            | Body::Snap) => Some(body.clone()),
        }
    }

    /// `portal`, which held the first of `snaps` and holds the other: one
    /// whose source stays behind is a copy that nothing can be made of but
    /// what it is.
    fn portal(
        &mut self,
        portal: Portal,
        snaps: Option<(&Tree, &Tree)>,
    ) -> Portal {
        let Origin {
            path, cite, when, ..
        } = portal.origin;
        let known = (self.terms.known)(path.doc);
        if known.is_none() && portal.linked {
            self.left.links.push(path.doc);
        }
        let same =
            |(old, new)| (subtree(old) == portal.taken).then(|| subtree(new));
        let taken = known.and(snaps).and_then(same);
        let path = match known {
            Some(doc) => Path {
                sel: self.selector(path.sel),
                chain: path.chain,
                doc,
            },
            None => Path {
                sel: Selector::Whole,
                chain: Vec::new(),
                doc: NOBODY,
            },
        };
        let version = Stamped {
            number: Semver::default(),
            head: NOTHING,
        };
        Portal {
            origin: Origin {
                version,
                path,
                cite,
                when,
            },
            linked: portal.linked && known.is_some(),
            taken: taken.unwrap_or(UNLIKE),
            mask: portal.mask,
            form: portal.form,
        }
    }

    /// `sel`, of a document that goes along.
    fn selector(&mut self, sel: Selector) -> Selector {
        match sel {
            Selector::Passage(span) => Selector::Passage(span),
            Selector::Shape(shape) => Selector::Shape(shape),
            Selector::Whole => Selector::Whole,
            Selector::Unknown { .. } => {
                self.left.strange += 1;
                Selector::Whole
            },
        }
    }

    /// `applet`, if all it is of is its own.
    fn applet(&mut self, applet: &Applet) -> Option<Applet> {
        let alone = applet
            .controls()
            .into_iter()
            .flat_map(|control| &control.states)
            .flat_map(|state| &state.says)
            .all(|value| matches!(value, Value::Own(..)));
        if !alone || !applet.values().is_empty() {
            self.left.bubbles += 1;
            return None;
        }
        Some(Applet {
            parts: self.parts(&applet.parts),
            own: applet.own.clone(),
        })
    }

    fn parts(&mut self, parts: &[Part]) -> Vec<Part> {
        parts
            .iter()
            .map(|part| self.part(part))
            .collect()
    }

    /// `part` of a bubble that is of its own alone.
    fn part(&mut self, part: &Part) -> Part {
        match part {
            Part::While(values, parts) => {
                Part::While(values.clone(), self.parts(parts))
            },
            Part::Each(states) => Part::Each(
                states
                    .iter()
                    .map(|parts| self.parts(parts))
                    .collect(),
            ),
            Part::Group(group) => Part::Group(Group {
                parts: self.parts(&group.parts),
                ..group.clone()
            }),
            Part::Text(blocks) => Part::Text(self.blocks(blocks)),
            Part::Row(parts) => Part::Row(self.parts(parts)),
            part @ (Part::Control(_)
            | Part::Shows(_)
            | Part::Label(_)
            | Part::Space(_)
            | Part::Line) => part.clone(),
        }
    }

    fn blocks(&mut self, blocks: &[Block]) -> Vec<Block> {
        blocks
            .iter()
            .map(|block| self.block(block))
            .collect()
    }

    /// `block`, whose plain text stays as it is, as highlights count on it.
    fn block(&mut self, block: &Block) -> Block {
        match block {
            Block::Heading { text, level } => Block::Heading {
                text: self.runs(text),
                level: *level,
            },
            Block::List { items, first } => Block::List {
                items: items
                    .iter()
                    .map(|blocks| self.blocks(blocks))
                    .collect(),
                first: *first,
            },
            Block::Table(rows) => {
                let mut row = |row: &Vec<Vec<Inline>>| {
                    row.iter()
                        .map(|cell| self.runs(cell))
                        .collect()
                };
                Block::Table(rows.iter().map(&mut row).collect())
            },
            Block::Quote(blocks) => Block::Quote(self.blocks(blocks)),
            Block::Para(text) => Block::Para(self.runs(text)),
            Block::Unknown(Unknown { plain, .. }) => {
                self.left.strange += 1;
                let line = plain
                    .strip_suffix('\n')
                    .unwrap_or(plain);
                Block::Para(vec![Inline::Text(line.to_owned())])
            },
            block @ (Block::Code { .. } | Block::Image(_) | Block::Math(_)) => {
                block.clone()
            },
        }
    }

    fn runs(&mut self, runs: &[Inline]) -> Vec<Inline> {
        runs.iter()
            .map(|run| self.run(run))
            .collect()
    }

    /// `run`: one that leads to what stays behind is its words.
    fn run(&mut self, run: &Inline) -> Inline {
        match run {
            Inline::Strong(runs) => Inline::Strong(self.runs(runs)),
            Inline::Emph(runs) => Inline::Emph(self.runs(runs)),
            Inline::Unknown(unknown) => {
                let plain = unknown.plain.clone();
                let to = run.leads();
                if let Some(doc) = to.and_then(self.terms.known) {
                    return Inline::link(doc, plain);
                }
                match to {
                    None => self.left.strange += 1,
                    Some(doc) => self.left.links.push(doc),
                }
                Inline::Text(plain)
            },
            run @ (Inline::Math { .. } | Inline::Code(_) | Inline::Text(_)) => {
                run.clone()
            },
        }
    }

    /// Whether `doc` goes along.
    fn knows(&self, doc: DocID) -> bool {
        (self.terms.known)(doc).is_some()
    }
}

/// `span` without the text around it.
fn alone(span: &Span) -> Span {
    let quote = Quote {
        exact: span.quote.exact.clone(),
        ..Quote::default()
    };
    Span {
        quote,
        ..span.clone()
    }
}

/// `turn` without what the server knows it by: one that waits is only cut.
fn forgotten(turn: &Turn) -> Turn {
    match turn {
        Turn::Reply { context, label } => Turn::Reply {
            context: context.map(|_| NOTHING),
            label: label.clone(),
        },
        Turn::Ask(stage) => Turn::Ask(match stage {
            Stage::Answered { cut, .. } => Stage::Answered {
                context: NOTHING,
                cut: cut.clone(),
            },
            Stage::Pending { cut, .. } | Stage::Cut(cut) => {
                Stage::Cut(cut.clone())
            },
            Stage::Open => Stage::Open,
        }),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::applet::test::sample;
    use crate::capture::Source;
    use crate::capture::paste;
    use crate::capture::quote;
    use crate::capture::relink;
    use crate::codec::seal;
    use crate::geom::Sp;
    use crate::glyph::test::stroke;
    use crate::path::Extractor;
    use crate::session;
    use crate::session::Answer;
    use crate::session::Params;
    use crate::version::Stamp;

    const FAR: DocID = DocID::new(*b"stays behind far");
    const NEAR: DocID = DocID::new(*b"goes along, near");
    const ONE: DocID = DocID::new([1; 16]);

    /// A link to words of `doc`, with others around them.
    fn link(doc: DocID) -> Tree {
        let span = Span {
            quote: Quote {
                before: "what came before".into(),
                exact: "Rivers end.".into(),
                after: "what came after".into(),
            },
            extractor: Extractor::default(),
            quads: Vec::new(),
            from: 16,
            to: 27,
        };
        let picture = Raster {
            png: Hash::of(b"png"),
            height: Sp(1_000),
            width: Sp(9_000),
            px: (90, 10),
        };
        let source = Source {
            version: Stamped {
                number: Semver::default(),
                head: Hash::of(doc.bytes()),
            },
            cite: "On Rivers".into(),
            when: Stamp(1),
            doc,
        };
        let of = Doc::new(Body::pdf(Hash::of(b"pdf")));
        let at = (GlyphID::ROOT, Some(&span));
        quote(&of, at, picture, &source, true).unwrap()
    }

    /// Writes a stroke and links to both documents into the last turn of
    /// `doc`, and sends it. Returns the question.
    fn asked(doc: &mut Doc) -> session::Asked {
        let turn = session::last(doc).unwrap().0;
        let ink = Body::Stroke(stroke(&[(0, 0, 100), (90, 90, 100)]));
        let ink = Tree::leaf(GlyphID(0), ink);
        [ink, link(FAR), link(NEAR)]
            .iter()
            .for_each(|tree| {
                let edit = paste(doc, turn, 0, tree, Place::IDENTITY);
                doc.apply(&edit).unwrap();
            });
        let cut = session::close(doc, Params::default()).unwrap();
        doc.apply(&cut).unwrap();
        let head = Hash::of(b"version");
        let (asked, sending) = session::send(doc, FAR, head, 1).unwrap();
        doc.apply(&sending).unwrap();
        asked
    }

    /// The links and copies `tree` holds, and what each holds itself.
    fn portals(tree: &Tree) -> Vec<(&Portal, &Tree)> {
        let own = tree
            .body
            .portal()
            .zip(tree.kids.first());
        let within = tree.kids.iter().flat_map(portals);
        own.into_iter()
            .chain(within)
            .collect()
    }

    /// Whether `bytes` hold `sought`.
    fn said(bytes: &[u8], sought: &[u8]) -> bool {
        bytes
            .windows(sought.len())
            .any(|held| held == sought)
    }

    #[test]
    fn a_session_leaves_with_what_it_says_and_nothing_of_its_library() {
        let mut doc = session::new(Sp(1_000_000));
        let ask = asked(&mut doc);
        let run = |doc| Inline::link(doc, "On Rivers".into());
        let blocks = vec![Block::Para(vec![run(FAR), run(NEAR)])];
        let plain = blocks[0].plain();
        let own = Applet::default();
        let answer = Answer {
            context: Hash::of(b"context"),
            applets: vec![sample(), own],
            label: "balanced".into(),
            reply: Reply {
                source: format!("[On Rivers](stepanova:{FAR})"),
                blocks,
            },
        };
        let settling = session::settle(&doc, &ask, Some(answer)).unwrap();
        doc.apply(&settling).unwrap();
        let waits = asked(&mut doc);
        let terms = Terms {
            known: &|doc| {
                [NEAR, ONE]
                    .contains(&doc)
                    .then_some(ONE)
            },
            prose: &|text| text.replace(&FAR.to_string(), ""),
            cuts: &|raster, _, _| Some(raster),
        };
        let (loose, left) = closed(&doc, &terms).unwrap();
        let expected = Left {
            links: vec![FAR; 3],
            strange: 0,
            bubbles: 1,
        };
        assert_eq!(left, expected);
        let bytes = seal(&loose.tree());
        let holds = |sought: &[u8]| said(&bytes, sought);
        let hashes = [
            Hash::of(NEAR.bytes()),
            Hash::of(FAR.bytes()),
            Hash::of(b"context"),
            Hash::of(b"version"),
            waits.ticket,
            ask.ticket,
        ];
        assert!(
            !hashes
                .iter()
                .any(|hash| holds(hash.bytes()))
        );
        assert!(!holds(FAR.to_string().as_bytes()));
        assert!(!holds(NEAR.bytes()) && !holds(FAR.bytes()));
        assert!(holds(b"Rivers end."), "the words quoted stay");
        let turns = loose.kids(GlyphID::ROOT);
        assert_eq!(
            turns.len(),
            5,
            "answered with nothing, and a new one"
        );
        let last = session::last(&loose).unwrap();
        assert!(loose.kids(last.0).is_empty() && *last.1 == Turn::open());
        let reply = loose.kids(turns[1])[0];
        let Some(Body::Reply(reply)) = loose.body(reply) else {
            panic!("no reply");
        };
        assert_eq!(
            reply.plain(),
            plain,
            "highlights keep their places"
        );
        let tree = loose.tree();
        let held = portals(&tree);
        assert_eq!(held.len(), 4);
        held.iter()
            .for_each(|(portal, snap)| {
                let along = portal.origin.path.doc == ONE;
                assert_eq!(portal.linked, along);
                assert_eq!(portal.taken == subtree(snap), along);
                let around = said(&seal(*snap), b"what came before");
                assert_eq!(around, along, "words around only what goes along");
            });
        let copy = loose
            .kids(turns[2])
            .iter()
            .find(|id| {
                let portal = loose
                    .body(**id)
                    .and_then(Body::portal);
                portal.is_some_and(|portal| !portal.linked)
            })
            .unwrap();
        assert!(
            relink(&loose, *copy, true).is_none(),
            "nor linked again"
        );
    }
}
