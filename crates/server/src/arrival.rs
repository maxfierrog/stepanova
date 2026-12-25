//! # Arrival Module
//!
//! A file that documents left another library in
//! ([`parcel`](crate::parcel)), taken into this one: all of it, or nothing.
//! Nobody vouches for such a file, so its documents are cut loose here once
//! more, whatever they were said to be; every object of theirs is looked at,
//! as what they take it for; and none may be larger, or reach further, than
//! what a tablet makes. They are new documents here, under ids of their own.

use std::collections::HashMap;
use std::collections::HashSet;
use std::error::Error;
use std::fs;
use std::io;
use std::io::ErrorKind;
use std::io::Read;

use anyhow::Result;
use anyhow::anyhow;
use anyhow::ensure;
use stepanova_core::backdrop::Again;
use stepanova_core::bundle::Bundle;
use stepanova_core::bundle::Front;
use stepanova_core::bundle::Packed;
use stepanova_core::bundle::numbered;
use stepanova_core::codec::REVISION;
use stepanova_core::codec::bytes;
use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::config::Piece;
use stepanova_core::geom::Point;
use stepanova_core::geom::Rect;
use stepanova_core::geom::Sp;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::meta::Meta;
use stepanova_core::objects::Objects;
use stepanova_core::objects::Staged;
use stepanova_core::objects::random;
use stepanova_core::parcel::Terms;
use stepanova_core::parcel::carried;
use stepanova_core::parcel::closed;
use stepanova_core::session::Session;
use stepanova_core::session::Turn;
use stepanova_core::version::Head;
use stepanova_draw::drawing::Drawing;
use stepanova_draw::sheet::POINTS;
use stepanova_draw::sheet::SHAPES;
use stepanova_draw::sheet::times;
use tiny_skia::Pixmap;

use crate::db::Db;
use crate::db::Fresh;
use crate::import::Filed;
use crate::import::drafted;
use crate::import::rooted;
use crate::import::stamp;
use crate::offer::Offer;
use crate::offer::TITLE;
use crate::opener::Reader;
use crate::parcel::LARGE;
use crate::parcel::WHOLE;
use crate::reply::shown;
use crate::work::tidied;

/* CONSTANTS */

/// What is said of a file that is not as one leaves a library.
const DAMAGED: &str = "It is damaged, or not all there.";
/// What is said of one from a build that writes what this one cannot read.
const NEWER: &str = "Made by a newer Stepanova: update this server.";
/// What is said of one that would be too much for a tablet.
const MUCH: &str = "It holds more than a tablet can show.";
/// What a PNG starts with.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The most bytes the list of what is in a file, or all that is written in a
/// document, may take, and an interactive bubble.
const LISTED: u64 = 1 << 26;
const BUBBLE: usize = 1 << 20;
/// The most pixels of an image.
const PIXELS: u64 = 1 << 24;
/// How far from its corner a document may go, in scaled points: some thirty
/// thousand screens. The ids of its glyphs go no further than the other.
const FAR: Sp = Sp(1 << 40);
const LAST: u64 = 1 << 62;

/* ENUMERATIONS */

/// What a stored object of a document is to be.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Sort {
    /// What is printed on paper, there again so.
    Print(Again),
    /// An image, this many pixels wide and high.
    Image((u32, u32)),
    /// What a drawing was made from.
    Source,
    /// An image or a drawing in an answer.
    Figure,
    /// A book: an EPUB, or else a PDF.
    Book(bool),
}

/* STRUCTURES */

/// A file unpacked: its objects, each what its name says, its documents, and
/// the parts it has of how a tablet is set.
struct Unpacked {
    files: HashMap<Hash, Staged>,
    pieces: Vec<Piece>,
    docs: Vec<Packed>,
}

/// A document of it, loose, to be filed.
struct Loose {
    /// The documents its links and copies are of, of those in the file.
    to: HashSet<DocID>,
    /// What it offers, if it is the session that does.
    offers: Vec<String>,
    card: Card,
    doc: Doc,
    id: DocID,
}

/* IMPLEMENTATIONS */

/// Files the documents of the file that starts with `front` and goes on with
/// `from` into `db` and `objects`, as written by `device`: all, or none. A
/// device that gets them puts them where `place` leads.
pub(crate) fn arrived(
    db: &mut Db,
    (objects, device): (&Objects, DeviceID),
    (front, from): (Front, &mut dyn Read),
    place: &str,
) -> Result<Vec<Filed>> {
    let unpacked = Unpacked::of(objects, front, from)?;
    let mut docs = unpacked.docs()?;
    if !unpacked.pieces.is_empty() {
        let id = DocID::new(random()?);
        let offer = Offer::of((db, objects), id, &unpacked.pieces)?;
        docs.push(Loose {
            card: Meta::new(TITLE.into(), stamp()).card(),
            to: HashSet::new(),
            offers: offer.names,
            doc: offer.doc,
            id,
        });
    }
    let named: HashSet<Hash> = docs
        .iter()
        .flat_map(|loose| loose.doc.tree().files())
        .collect();
    named
        .iter()
        .filter_map(|name| Some((name, unpacked.files.get(name)?)))
        .try_for_each(|(name, staged)| objects.adopt(name, staged))?;
    let heads = headed((objects, device), &docs)?;
    let fresh = docs
        .iter()
        .map(|loose| {
            let head = heads[&loose.id];
            let card = Card {
                place: place.to_owned(),
                ..loose.card.clone()
            };
            let entry = drafted((objects, device), None, card)?;
            Ok((loose.id, head, entry))
        })
        .collect::<Result<Vec<Fresh>>>()?;
    db.add(fresh)?;
    Ok(docs
        .into_iter()
        .map(|loose| Filed {
            author: loose
                .card
                .work
                .authors
                .first()
                .cloned(),
            title: loose.card.title,
            offers: loose.offers,
            doc: loose.id,
        })
        .collect())
}

/// Stores a version of each of `docs`, as written by `device`, and says which.
/// What a link leads to is stored before it, so that the link is stamped with
/// what is there now. Where they lead in a circle one has to be first: it is
/// stored without its links, and then again, with them.
fn headed(
    (objects, device): (&Objects, DeviceID),
    docs: &[Loose],
) -> Result<HashMap<DocID, Hash>> {
    let mut heads = HashMap::new();
    let mut rest: Vec<&Loose> = docs.iter().collect();
    let mut again: Vec<&Loose> = Vec::new();
    let store = |loose: &Loose, parent, heads: &HashMap<DocID, Hash>| {
        let tree = stamped(loose.doc.tree(), heads);
        let head = Head {
            tree: objects.put(&seal(&tree))?,
            next: loose.doc.next(),
            time: stamp(),
            parent,
            device,
        };
        anyhow::Ok(objects.put(&seal(&head))?)
    };
    while !rest.is_empty() {
        let ready = rest.iter().position(|loose| {
            loose
                .to
                .iter()
                .all(|to| heads.contains_key(to))
        });
        let loose = rest.remove(ready.unwrap_or(0));
        heads.insert(loose.id, store(loose, None, &heads)?);
        if ready.is_none() {
            again.push(loose);
        }
    }
    let last = again
        .into_iter()
        .map(|loose| {
            let first = heads.get(&loose.id).copied();
            Ok((loose.id, store(loose, first, &heads)?))
        })
        .collect::<Result<Vec<(DocID, Hash)>>>()?;
    heads.extend(last);
    Ok(heads)
}

/// `tree`, its links and copies stamped with the versions `heads` has of what
/// they are of: a link to what has none yet is a copy.
fn stamped(tree: Tree, heads: &HashMap<DocID, Hash>) -> Tree {
    let body = match tree.body {
        Body::Portal(mut portal) => {
            let head = heads.get(&portal.origin.path.doc);
            portal.linked &= head.is_some();
            if let Some(head) = head {
                portal.origin.version.head = *head;
            }
            Body::Portal(portal)
        },
        body => body,
    };
    let kids = tree
        .kids
        .into_iter()
        .map(|kid| stamped(kid, heads))
        .collect();
    Tree { body, kids, ..tree }
}

impl Unpacked {
    /// What the file that starts with `front` and goes on with `from` holds,
    /// laid by among `objects`, none of it one of them yet.
    fn of(
        objects: &Objects,
        front: Front,
        mut from: &mut dyn Read,
    ) -> Result<Self> {
        ensure!(front.revision <= REVISION, NEWER);
        ensure!(front.len <= LISTED, DAMAGED);
        let mut bytes = Vec::new();
        (&mut from)
            .take(front.len)
            .read_to_end(&mut bytes)?;
        ensure!(Hash::of(&bytes) == front.bundle, DAMAGED);
        let bundle: Bundle = open(&bytes).map_err(damaged)?;
        let whole: u128 = bundle
            .files
            .iter()
            .map(|(_, len)| u128::from(*len))
            .sum();
        let large = bundle
            .files
            .iter()
            .any(|(_, len)| *len > LARGE);
        ensure!(!large && whole <= WHOLE.into(), MUCH);
        let files = bundle
            .files
            .into_iter()
            .map(|(name, len)| {
                let part = &mut (&mut from).take(len);
                Ok((
                    name,
                    objects
                        .stage(name, part)
                        .map_err(cut)?,
                ))
            })
            .collect::<Result<_>>()?;
        ensure!(from.read(&mut [0])? == 0, DAMAGED);
        Ok(Self {
            pieces: bundle.pieces,
            docs: bundle.docs,
            files,
        })
    }

    /// Its documents, each loose, sound, and under an id nothing else has.
    fn docs(&self) -> Result<Vec<Loose>> {
        let empty = self.docs.is_empty() && self.pieces.is_empty();
        ensure!(!empty, DAMAGED);
        let ids = (1..=self.docs.len())
            .map(|n| Ok((numbered(n), DocID::new(random()?))))
            .collect::<Result<HashMap<DocID, DocID>>>()?;
        let known = |doc| ids.get(&doc).copied();
        let terms = Terms {
            cuts: &|raster, _, _| Some(raster),
            prose: &|text| shown(text, &known),
            known: &known,
        };
        let docs = self
            .docs
            .iter()
            .enumerate()
            .map(|(n, packed)| {
                let id = ids[&numbered(n + 1)];
                self.loose(id, packed, &terms)
            })
            .collect::<Result<Vec<Loose>>>()?;
        docs.iter()
            .flat_map(|loose| sorts(&loose.doc.tree()))
            .collect::<HashSet<(Hash, Sort)>>()
            .into_iter()
            .try_for_each(|(name, sort)| self.looked(name, sort))?;
        Ok(docs)
    }

    /// `packed`, to be the document `id`, loose on `terms`.
    fn loose(
        &self,
        id: DocID,
        packed: &Packed,
        terms: &Terms,
    ) -> Result<Loose> {
        let bytes = self.read(&packed.tree)?;
        ensure!(bytes.len() as u64 <= LISTED, MUCH);
        let tree: Tree = open(&bytes).map_err(damaged)?;
        let doc = Doc::from(tree, packed.next).map_err(damaged)?;
        let (doc, _) = closed(&doc, terms).map_err(damaged)?;
        let sound = doc.next() < LAST && near(&doc, GlyphID::ROOT);
        ensure!(sound, MUCH);
        Ok(Loose {
            card: tidied(carried(&packed.card), stamp()),
            to: sources(&doc.tree()),
            offers: Vec::new(),
            doc,
            id,
        })
    }

    /// Fails unless the object `name` is of this `sort`, and no more than a
    /// tablet can show.
    fn looked(&self, name: Hash, sort: Sort) -> Result<()> {
        let bytes = self.read(&name)?;
        match sort {
            Sort::Image(size) => {
                ensure!(imaged(&bytes)? == size, DAMAGED);
            },
            Sort::Figure if bytes.starts_with(PNG) => {
                imaged(&bytes)?;
            },
            Sort::Print(again) => drawn(&bytes, again)?,
            Sort::Figure => drawn(&bytes, Again::Never)?,
            Sort::Source => {
                ensure!(str::from_utf8(&bytes).is_ok(), DAMAGED);
            },
            Sort::Book(epub) => {
                let root = rooted(&bytes).map(|root| root(name));
                let same = matches!(root, Some(Body::Epub(_))) == epub;
                ensure!(root.is_some() && same, DAMAGED);
                Reader::kept(&bytes, name)?;
            },
        }
        Ok(())
    }

    /// The bytes of the object `name` of the file.
    fn read(&self, name: &Hash) -> Result<Vec<u8>> {
        let staged = self
            .files
            .get(name)
            .ok_or_else(|| anyhow!(DAMAGED))?;
        Ok(fs::read(staged.path())?)
    }
}

/// Every stored object `tree` names, and what each is to be.
fn sorts(tree: &Tree) -> Vec<(Hash, Sort)> {
    let own = match &tree.body {
        Body::Backdrop(backdrop) => vec![
            (backdrop.drawing, Sort::Print(backdrop.again)),
            (backdrop.source, Sort::Source),
        ],
        Body::Raster(raster) => vec![(raster.png, Sort::Image(raster.px))],
        Body::Epub(epub) => vec![(epub.media, Sort::Book(true))],
        Body::Pdf(pdf) => vec![(pdf.media, Sort::Book(false))],
        body => Tree::leaf(tree.id, body.clone())
            .files()
            .into_iter()
            .map(|name| (name, Sort::Figure))
            .collect(),
    };
    own.into_iter()
        .chain(tree.kids.iter().flat_map(sorts))
        .collect()
}

/// The documents the links and the copies in `tree` are of, but for those
/// that stayed behind.
fn sources(tree: &Tree) -> HashSet<DocID> {
    tree.kids
        .iter()
        .flat_map(sources)
        .chain(
            tree.body
                .portal()
                .map(|portal| portal.origin.path.doc)
                .filter(|doc| *doc != numbered(0)),
        )
        .collect()
}

/// Whether glyph `id` of `doc`, and all it holds, is where a tablet can go,
/// and of a size it can show.
fn near(doc: &Doc, id: GlyphID) -> bool {
    let within = |at: &Point| {
        let far = [at.x, at.y].map(|n| n.0.unsigned_abs());
        far.into_iter()
            .all(|n| n <= FAR.0.unsigned_abs())
    };
    let place = doc
        .place(id)
        .map(|place| place.apply(Point::default()));
    let ends = match doc.body(id) {
        Some(Body::Raster(raster)) => {
            vec![Point::new(raster.width, raster.height)]
        },
        Some(Body::Turn(turn)) => match &**turn {
            Turn::Ask(stage) => stage
                .cut()
                .map_or(Vec::new(), |cut| cut.line.clone()),
            Turn::Reply { .. } => Vec::new(),
        },
        Some(Body::Applet(applet)) if bytes(&**applet).len() > BUBBLE => {
            return false;
        },
        Some(Body::Session(Session { width })) if width.0 <= 0 => {
            return false;
        },
        _ => Vec::new(),
    };
    let extent = doc
        .extent(id)
        .map_or(Vec::new(), |Rect { min, max }| vec![min, max]);
    place
        .iter()
        .chain(&ends)
        .chain(&extent)
        .all(within)
        && doc
            .kids(id)
            .iter()
            .all(|kid| near(doc, *kid))
}

/// How many pixels wide and high the image in `png` is, if it is one, and
/// not too large.
fn imaged(png: &[u8]) -> Result<(u32, u32)> {
    let side = |at: usize| {
        png.get(at..at + 4)
            .and_then(|bytes| bytes.try_into().ok())
            .map_or(0, u32::from_be_bytes)
    };
    let (wide, high) = (side(16), side(20));
    ensure!(u64::from(wide) * u64::from(high) <= PIXELS, MUCH);
    Pixmap::decode_png(png).map_err(damaged)?;
    Ok((wide, high))
}

/// Fails unless `svg` is a drawing as this program writes them, and one a
/// tablet can draw where it is there again as `again` says.
fn drawn(svg: &[u8], again: Again) -> Result<()> {
    let drawing = Drawing::read(svg).ok_or_else(|| anyhow!(DAMAGED))?;
    let times = times(&drawing, again);
    let shapes = drawing
        .shapes
        .len()
        .saturating_mul(times);
    let points = drawing
        .points()
        .saturating_mul(times);
    ensure!(shapes <= SHAPES && points <= POINTS, MUCH);
    Ok(())
}

/// What is said where `why` is what is wrong with the file itself.
fn damaged(why: impl Error + Send + Sync + 'static) -> anyhow::Error {
    anyhow::Error::new(why).context(DAMAGED)
}

/// What is said where a part of the file is not what it should be, or could
/// not be laid by.
fn cut(why: io::Error) -> anyhow::Error {
    match why.kind() {
        ErrorKind::InvalidData => damaged(why),
        _ => why.into(),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::path::Path;

    use stepanova_core::backdrop::Backdrop;
    use stepanova_core::bundle::FRONT;
    use stepanova_core::geom::BP;
    use stepanova_core::glyph::Raster;
    use stepanova_core::portal::Portal;
    use stepanova_core::version;
    use stepanova_core::version::Stamp;
    use tempfile::TempDir;
    use tempfile::tempdir;

    use crate::Service;
    use crate::folder::OBJECTS;
    use crate::parcel::test::first;
    use crate::parcel::test::library;
    use crate::parcel::test::linked;
    use crate::parcel::test::packed;
    use crate::parcel::test::source;

    /// A new library, and what comes of taking the file in `bytes` into it.
    fn taken(bytes: &[u8]) -> (TempDir, Result<Vec<Filed>>) {
        let dir = tempdir().unwrap();
        drop(Service::open(dir.path()).unwrap());
        let objects = Objects::beside(&dir.path().join(OBJECTS));
        let mut db = Db::held(dir.path()).unwrap();
        let by = (&objects, DeviceID::new([2; 16]));
        let mut from = bytes;
        let mut start = Vec::new();
        (&mut from)
            .take(FRONT as u64)
            .read_to_end(&mut start)
            .unwrap();
        let front = Front::read(&start).unwrap();
        let came = arrived(&mut db, by, (front, &mut from), "");
        (dir, came)
    }

    /// The link in `doc` of the library in `dir`, as it was at `head`, or as
    /// it is.
    fn link(dir: &Path, doc: DocID, head: Option<Hash>) -> (Hash, Portal) {
        let db = Db::held(dir).unwrap();
        let head = head.unwrap_or(db.head(doc).unwrap().unwrap().0);
        let objects = Objects::beside(&dir.join(OBJECTS));
        let tree = version::doc(&objects, &head)
            .unwrap()
            .tree();
        let portal = first(&tree, &|body| body.portal().cloned());
        (head, portal.unwrap())
    }

    #[test]
    fn what_links_leads_to_what_came_with_it_as_it_is_there() {
        [false, true]
            .into_iter()
            .for_each(|circle| {
                let from = tempdir().unwrap();
                let (there, ..) = library(from.path(), circle);
                let bytes = packed(from.path());
                let (dir, came) = taken(&bytes);
                let came = came.unwrap();
                let titles: Vec<&str> = came
                    .iter()
                    .map(|filed| filed.title.as_str())
                    .collect();
                assert_eq!(titles, ["Field notes", "On Lakes"]);
                let (notes, lakes) = (came[0].doc, came[1].doc);
                assert!(!there.contains(&notes) && notes != lakes);
                let (now, portal) = link(dir.path(), notes, None);
                assert!(portal.linked);
                assert_eq!(portal.origin.path.doc, lakes);
                let to = portal.origin.version.head;
                let db = Db::held(dir.path()).unwrap();
                let last = db.head(lakes).unwrap().unwrap().0;
                if !circle {
                    assert_eq!(to, last, "as it is there");
                    return;
                }
                let (_, back) = link(dir.path(), lakes, None);
                assert!(back.linked && back.origin.path.doc == notes);
                let at = back.origin.version.head;
                assert!(to == last || at == now, "one is up to date");
                let (_, before) = match to == last {
                    true => link(dir.path(), notes, Some(at)),
                    false => link(dir.path(), lakes, Some(to)),
                };
                assert!(!before.linked, "one was first, without its link");
                let again = packed(dir.path());
                assert_eq!(again.len(), bytes.len(), "and can go on");
            });
    }

    #[test]
    fn of_a_file_damaged_or_cut_short_anywhere_nothing_is_taken() {
        let from = tempdir().unwrap();
        library(from.path(), false);
        let bytes = packed(from.path());
        let nothing = |bytes: &[u8]| {
            let (dir, came) = taken(bytes);
            let db = Db::held(dir.path()).unwrap();
            let objects = Objects::beside(&dir.path().join(OBJECTS));
            assert!(came.is_err());
            assert!(db.docs().unwrap().is_empty());
            assert!(objects.list().unwrap().is_empty());
        };
        (FRONT..bytes.len())
            .step_by(37)
            .for_each(|at| {
                let mut other = bytes.clone();
                other[at] ^= 0x40;
                nothing(&other);
                nothing(&bytes[..at]);
            });
        nothing(&[bytes.as_slice(), b"more"].concat());
    }
    /// The bytes of a file with one document, `tree`, and `files`.
    fn crafted(tree: &Tree, files: &[&[u8]]) -> Vec<u8> {
        let tree = seal(tree);
        let card = Meta::new("From\nafar".into(), Stamp(1)).card();
        let packed = Packed {
            tree: Hash::of(&tree),
            next: 100,
            card,
        };
        let files = [&[tree.as_slice()], files].concat();
        let bundle = seal(&Bundle {
            files: files
                .iter()
                .map(|file| (Hash::of(file), file.len() as u64))
                .collect(),
            pieces: Vec::new(),
            docs: vec![packed],
        });
        let front = Front::of(&bundle).written();
        [front, bundle, files.concat()].concat()
    }

    #[test]
    fn what_is_not_what_it_says_or_too_much_to_show_is_refused() {
        let png = Pixmap::new(20, 10)
            .unwrap()
            .encode_png()
            .unwrap();
        let mut vast = png.clone();
        vast[16..24].fill(1);
        let image = |png: &[u8], px, side| {
            let mut doc = Doc::new(Body::Canvas);
            let picture = Raster {
                png: Hash::of(png),
                height: side,
                width: side,
                px,
            };
            let source = source(numbered(9), Hash::of(png), "Afar");
            linked(&mut doc, &source, picture);
            doc.tree()
        };
        let sheet = |wide: &str, again| {
            let svg = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 \
                 {wide} 10\"><path d=\"M0 0H5V10H0Z\" \
                 fill=\"#ff0000\"/></svg>"
            );
            let drawing = Hash::of(svg.as_bytes());
            let backdrop = Backdrop {
                source: drawing,
                drawing,
                again,
            };
            let kid = Tree::leaf(GlyphID(1), Body::Backdrop(backdrop));
            let tree = Tree {
                kids: vec![kid],
                ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
            };
            (tree, svg.into_bytes())
        };
        let (paper, svg) = sheet("10", Again::Everywhere);
        let (dust, speck) = sheet("0.0001", Again::Everywhere);
        let root = |body| Tree::leaf(GlyphID::ROOT, body);
        let session = |width| root(Body::Session(Session { width }));
        let book = b"%PDF-1.7 and nothing";
        let far = Sp(FAR.0 + 1);
        let side = Sp(100 * BP);
        let cases: [(Tree, &[u8], bool); 9] = [
            (image(&png, (20, 10), side), &png, true),
            (image(&png, (10, 10), side), &png, false),
            (
                image(&vast, (1 << 24, 1 << 24), Sp(1)),
                &vast,
                false,
            ),
            (image(&png, (20, 10), far), &png, false),
            (image(&png, (20, 10), side), &svg, false),
            (paper, &svg, true),
            (dust, &speck, false),
            (session(Sp(0)), &[], false),
            (root(Body::pdf(Hash::of(book))), book, false),
        ];
        cases
            .into_iter()
            .enumerate()
            .for_each(|(n, (tree, file, good))| {
                let (_, came) = taken(&crafted(&tree, &[file]));
                assert_eq!(came.is_ok(), good, "{n}: {came:?}");
                if let Ok(came) = came {
                    assert_eq!(came[0].title, "From afar", "on one line");
                }
            });
    }
}
