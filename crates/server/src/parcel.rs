//! # Parcel Module
//!
//! The file a document leaves this library in for another, `Title.stepanova`:
//! the document cut loose from here
//! ([`parcel`](stepanova_core::parcel)), and with it, if asked for, those it
//! links to, one step away. What a picture hides behind the shape it was cut
//! to is taken out of the picture itself, as whoever has the file has all of
//! it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fs::File;
use std::io;
use std::io::Cursor;
use std::io::Read;
use std::iter;
use std::path::PathBuf;
use std::vec::IntoIter;

use anyhow::Context;
use anyhow::Result;
use anyhow::ensure;
use stepanova_core::bundle::Bundle;
use stepanova_core::bundle::Front;
use stepanova_core::bundle::Packed;
use stepanova_core::bundle::numbered;
use stepanova_core::codec::seal;
use stepanova_core::config::Piece;
use stepanova_core::geom::Place;
use stepanova_core::geom::Point;
use stepanova_core::geom::Shape;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::Raster;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::parcel::Left;
use stepanova_core::parcel::Terms;
use stepanova_core::parcel::carried;
use stepanova_core::parcel::closed;
use tiny_skia::Pixmap;
use tiny_skia::PremultipliedColorU8;

use crate::catalog::Catalog;
use crate::catalog::Held;
use crate::ink::inside;
use crate::offer::Named;
use crate::reply::shown;
use crate::work::several;

/* CONSTANTS */

/// The most bytes an object of a file may have, and all of them.
pub(crate) const LARGE: u64 = 1 << 28;
pub(crate) const WHOLE: u64 = 1 << 30;

/* ENUMERATIONS */

/// Some of the bytes of a file.
enum Part {
    /// These.
    Bytes(Vec<u8>),
    /// All that a stored file has.
    Stored(PathBuf),
}

/* API STRUCTURES */

/// A document, and maybe others, ready to leave in one file.
pub(crate) struct Parcel {
    /// The titles of its documents, the one asked for first.
    pub(crate) titles: Vec<String>,
    /// What stays behind of them all.
    pub(crate) left: Left,
    /// Its bytes, and how many they are.
    pub(crate) from: Parts,
    pub(crate) len: u64,
}

/// The parts of a file, read one after another, each opened once it is come
/// to.
pub(crate) struct Parts {
    rest: IntoIter<Part>,
    now: Box<dyn Read>,
}

/* STRUCTURES */

/// What takes documents out of a library, and what it made and named so far.
struct Shears<'a> {
    catalog: &'a Catalog,
    /// What was made on the way: pictures cut, and trees.
    made: RefCell<HashMap<Hash, Vec<u8>>>,
    /// All that is to be in the file, in order.
    named: RefCell<Vec<Hash>>,
}

/* IMPLEMENTATIONS */

impl Parcel {
    /// The file that `held` of `catalog` leaves in, and with it those it
    /// links to that go `along`.
    pub(crate) fn of(
        catalog: &Catalog,
        held: &Held,
        along: &dyn Fn(&Held) -> bool,
    ) -> Result<Self> {
        let all: Vec<&Held> = iter::once(held)
            .chain(
                sources(catalog, held)?
                    .into_iter()
                    .filter(|held| along(held)),
            )
            .collect();
        let shears = Shears {
            named: RefCell::default(),
            made: RefCell::default(),
            catalog,
        };
        let numbers: HashMap<DocID, DocID> = all
            .iter()
            .zip(1..)
            .map(|(held, n)| (held.id, numbered(n)))
            .collect();
        let known = |doc| numbers.get(&doc).copied();
        let terms = Terms {
            cuts: &|raster, place, mask| shears.cut(raster, place, mask),
            prose: &|text| shown(text, &known),
            known: &known,
        };
        let cut = |held: &&Held| {
            let (doc, left) = closed(&catalog.opened(held)?, &terms)?;
            Ok((shears.packed(held, &doc), left))
        };
        let (docs, left): (Vec<Packed>, Vec<Left>) = all
            .iter()
            .map(cut)
            .collect::<Result<_>>()?;
        let (from, len) = shears.parts(docs, Vec::new())?;
        Ok(Self {
            left: left
                .into_iter()
                .fold(Left::default(), Left::and),
            titles: all
                .iter()
                .map(|held| held.title())
                .collect(),
            from,
            len,
        })
    }

    /// The file that `part` of how the tablet of `catalog` is set leaves in.
    pub(crate) fn part(catalog: &Catalog, part: &Named) -> Result<Self> {
        let shears = Shears {
            named: RefCell::default(),
            made: RefCell::default(),
            catalog,
        };
        let (from, len) = shears.parts(Vec::new(), vec![part.loose()])?;
        Ok(Self {
            titles: vec![part.name.clone()],
            left: Left::default(),
            from,
            len,
        })
    }

    /// What stays behind, in words, if anything does.
    pub(crate) fn less(&self) -> Option<String> {
        let said: Vec<String> = [
            several(
                self.left.links.len(),
                "link left as a copy",
                "links left as copies",
            ),
            several(
                self.left.bubbles,
                "interactive bubble left out",
                "interactive bubbles left out",
            ),
            several(
                self.left.strange,
                "part left out that this server does not know",
                "parts left out that this server does not know",
            ),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!said.is_empty()).then(|| said.join(" "))
    }
}

impl Shears<'_> {
    /// `raster`, which lies at `place`, without what `mask` hides of it: as
    /// it is, if that is nothing.
    fn cut(
        &self,
        raster: Raster,
        place: Place,
        mask: &Shape,
    ) -> Option<Raster> {
        let png = self
            .catalog
            .read(&raster.png)
            .ok()?;
        let mut pixels = Pixmap::decode_png(&png).ok()?;
        let back = -place.apply(Point::default());
        let through = inside(&raster, &mask.moved(back), &pixels)?;
        let blank = PremultipliedColorU8::from_rgba(255, 255, 255, 255)?;
        let hidden: Vec<&mut PremultipliedColorU8> = pixels
            .pixels_mut()
            .iter_mut()
            .zip(through.data())
            .filter(|(pixel, through)| **through == 0 && **pixel != blank)
            .map(|(pixel, _)| pixel)
            .collect();
        if hidden.is_empty() {
            return Some(raster);
        }
        hidden
            .into_iter()
            .for_each(|pixel| *pixel = blank);
        let png = pixels.encode_png().ok()?;
        let name = Hash::of(&png);
        self.made
            .borrow_mut()
            .insert(name, png);
        Some(Raster {
            png: name,
            ..raster
        })
    }

    /// `doc`, what is left of `held`, as a file has it.
    fn packed(&self, held: &Held, doc: &Doc) -> Packed {
        let bytes = seal(&doc.tree());
        let tree = Hash::of(&bytes);
        let named = doc.tree().files();
        self.named.borrow_mut().push(tree);
        self.named
            .borrow_mut()
            .extend(named);
        self.made
            .borrow_mut()
            .insert(tree, bytes);
        Packed {
            card: carried(&held.card),
            next: doc.next(),
            tree,
        }
    }

    /// The file of `docs`, all those packed, and of `pieces`, and how long it
    /// is.
    fn parts(
        self,
        docs: Vec<Packed>,
        pieces: Vec<Piece>,
    ) -> Result<(Parts, u64)> {
        let mut seen = HashSet::new();
        let mut names = self.named.take();
        names.retain(|name| seen.insert(*name));
        let files = names
            .iter()
            .map(|name| Ok((*name, self.part(name)?)))
            .collect::<Result<Vec<(Hash, (Part, u64))>>>()?;
        let bundle = seal(&Bundle {
            files: files
                .iter()
                .map(|(name, (_, len))| (*name, *len))
                .collect(),
            pieces,
            docs,
        });
        let front = Front::of(&bundle).written();
        let sizes = files
            .iter()
            .map(|(_, (_, len))| len);
        let len = (front.len() + bundle.len()) as u64 + sizes.sum::<u64>();
        ensure!(len <= WHOLE, "It comes to more than 1 GB.");
        let rest: Vec<Part> = [front, bundle]
            .into_iter()
            .map(Part::Bytes)
            .chain(
                files
                    .into_iter()
                    .map(|(_, (part, _))| part),
            )
            .collect();
        let parts = Parts {
            now: Box::new(io::empty()),
            rest: rest.into_iter(),
        };
        Ok((parts, len))
    }

    /// The object `name`, made here or stored, and how long it is.
    fn part(&self, name: &Hash) -> Result<(Part, u64)> {
        let (part, len) = match self.made.borrow_mut().remove(name) {
            Some(bytes) => {
                let len = bytes.len() as u64;
                (Part::Bytes(bytes), len)
            },
            None => {
                let path = self.catalog.path(name);
                let about = path
                    .metadata()
                    .context("The server lacks one of its files")?;
                (Part::Stored(path), about.len())
            },
        };
        ensure!(
            len <= LARGE,
            "It holds a file of more than 256 MB."
        );
        Ok((part, len))
    }
}

impl Read for Parts {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let read = self.now.read(buf)?;
            if read > 0 || buf.is_empty() {
                return Ok(read);
            }
            self.now = match self.rest.next() {
                Some(Part::Stored(path)) => Box::new(File::open(path)?),
                Some(Part::Bytes(bytes)) => Box::new(Cursor::new(bytes)),
                None => return Ok(0),
            };
        }
    }
}

/// All of `catalog` that `held` links to, in the order it does.
fn sources<'a>(catalog: &'a Catalog, held: &'a Held) -> Result<Vec<&'a Held>> {
    let nobody = |_| None;
    let terms = Terms {
        cuts: &|raster, _, _| Some(raster),
        prose: &|_| String::new(),
        known: &nobody,
    };
    let (_, left) = closed(&catalog.opened(held)?, &terms)?;
    let mut seen = HashSet::from([held.id]);
    Ok(left
        .links
        .into_iter()
        .filter(|doc| seen.insert(*doc))
        .filter_map(|doc| catalog.holds(doc))
        .collect())
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use std::fs;
    use std::path::Path;

    use stepanova_core::bundle::FRONT;
    use stepanova_core::capture::Source;
    use stepanova_core::capture::capture;
    use stepanova_core::capture::paste;
    use stepanova_core::codec::open;
    use stepanova_core::geom::BP;
    use stepanova_core::geom::Rect;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Tree;
    use stepanova_core::hash::DeviceID;
    use stepanova_core::meta::Card;
    use stepanova_core::meta::Meta;
    use stepanova_core::objects::Objects;
    use stepanova_core::portal::Stamped;
    use stepanova_core::version::Head;
    use stepanova_core::version::Semver;
    use stepanova_core::version::Stamp;
    use tempfile::tempdir;
    use tiny_skia::Color;

    use crate::Service;
    use crate::db::Db;
    use crate::export::Target;
    use crate::export::Wanted;
    use crate::folder::OBJECTS;
    use crate::import::filed;

    /// What is in a file with these `bytes`: its documents, and its objects.
    fn unpacked(bytes: &[u8]) -> (Vec<Packed>, HashMap<Hash, Vec<u8>>) {
        let front = Front::read(bytes).unwrap();
        let (bundle, rest) = bytes[FRONT..].split_at(front.len as usize);
        assert_eq!(Hash::of(bundle), front.bundle);
        let bundle: Bundle = open(bundle).unwrap();
        let mut at = 0;
        let objects = bundle
            .files
            .iter()
            .map(|(name, len)| {
                let from = at;
                at += *len as usize;
                let bytes = rest[from..at].to_vec();
                assert_eq!(Hash::of(&bytes), *name);
                (*name, bytes)
            })
            .collect();
        assert_eq!(at, rest.len(), "and nothing more");
        (bundle.docs, objects)
    }

    /// The version `head` of `doc`, titled `cite`, to link to.
    pub(crate) fn source(doc: DocID, head: Hash, cite: &str) -> Source {
        Source {
            version: Stamped {
                number: Semver::default(),
                head,
            },
            cite: cite.into(),
            when: Stamp(1),
            doc,
        }
    }

    /// Pastes a link to `source` in `notes`, under all that is there,
    /// quoting `picture` as a lasso cut it from corner to corner.
    pub(crate) fn linked(notes: &mut Doc, source: &Source, picture: Raster) {
        let side = picture.width;
        let half = Shape::Lasso(vec![
            Point::default(),
            Point::new(side, Sp(0)),
            Point::new(Sp(0), side),
        ]);
        let blank = Doc::new(Body::Canvas);
        let under = (GlyphID::ROOT, Some(Body::Raster(picture)));
        let link = capture(&blank, under, (&half, &[]), source, true);
        let edit = paste(
            notes,
            GlyphID::ROOT,
            0,
            &link.unwrap(),
            Place::IDENTITY,
        );
        notes.apply(&edit).unwrap();
    }

    /// A library of a note that links to half of what is drawn on another,
    /// and that one, which links back if they are in a `circle`; their ids,
    /// that picture, and the version the first links to.
    pub(crate) fn library(
        dir: &Path,
        circle: bool,
    ) -> ([DocID; 2], Hash, Hash) {
        drop(Service::open(dir).unwrap());
        let objects = Objects::beside(&dir.join(OBJECTS));
        let by = (&objects, DeviceID::new([1; 16]));
        let mut db = Db::held(dir).unwrap();
        let card = |title: &str| Meta::new(title.into(), Stamp(1)).card();
        let mut black = Pixmap::new(10, 10).unwrap();
        black.fill(Color::BLACK);
        let png = objects
            .put(&black.encode_png().unwrap())
            .unwrap();
        let side = Sp(100 * BP);
        let picture = Raster {
            height: side,
            px: (10, 10),
            width: side,
            png,
        };
        let mut blank = Doc::new(Body::Canvas);
        let lakes = filed(&mut db, by, &blank, card("On Lakes")).unwrap();
        let head = db.head(lakes).unwrap().unwrap().0;
        let mut doc = Doc::new(Body::Canvas);
        linked(
            &mut doc,
            &source(lakes, head, "On Lakes"),
            picture,
        );
        let notes = filed(&mut db, by, &doc, card("Field notes")).unwrap();
        if circle {
            let to = db.head(notes).unwrap().unwrap().0;
            linked(
                &mut blank,
                &source(notes, to, "Field notes"),
                picture,
            );
            let next = Head {
                tree: objects
                    .put(&seal(&blank.tree()))
                    .unwrap(),
                next: blank.next(),
                parent: Some(head),
                device: by.1,
                time: Stamp(2),
            };
            let next = objects.put(&seal(&next)).unwrap();
            db.set(lakes, next).unwrap();
        }
        ([notes, lakes], png, head)
    }

    /// The bytes of the file that the note of the library in `dir` leaves in,
    /// with all it links to.
    pub(crate) fn packed(dir: &Path) -> Vec<u8> {
        let catalog = Catalog::of(dir).unwrap();
        let notes = catalog
            .find("field notes", false)
            .held[0];
        let mut parcel = Parcel::of(&catalog, notes, &|_| true).unwrap();
        let mut bytes = Vec::new();
        parcel
            .from
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    }

    /// The first glyph of `tree` that `is` one.
    pub(crate) fn first<T>(
        tree: &Tree,
        is: &dyn Fn(&Body) -> Option<T>,
    ) -> Option<T> {
        is(&tree.body).or_else(|| {
            tree.kids
                .iter()
                .find_map(|kid| first(kid, is))
        })
    }

    #[test]
    fn only_what_a_document_itself_links_to_goes_along_and_nothing_hidden() {
        let dir = tempdir().unwrap();
        let ([notes, lakes], png, _) = library(dir.path(), false);
        let objects = Objects::beside(&dir.path().join(OBJECTS));
        let by = (&objects, DeviceID::new([1; 16]));
        let mut db = Db::held(dir.path()).unwrap();
        let side = Sp(100 * BP);
        let picture = Raster {
            height: side,
            px: (10, 10),
            width: side,
            png,
        };
        let mut quoting = |inside: DocID, outside: DocID, title: &str| {
            let [inside, outside] = [inside, outside].map(|doc| {
                let head = db.head(doc).unwrap().unwrap().0;
                source(doc, head, "It")
            });
            let mut quoted = Doc::new(Body::Canvas);
            linked(&mut quoted, &inside, picture);
            let link = quoted.kids(GlyphID::ROOT)[0];
            let under = (GlyphID::ROOT, None);
            let all = Shape::Rect(Rect {
                max: Point::new(side, side),
                min: Point::default(),
            });
            let taken =
                capture(&quoted, under, (&all, &[link]), &outside, true);
            let mut doc = Doc::new(Body::Canvas);
            let edit = paste(
                &doc,
                GlyphID::ROOT,
                0,
                &taken.unwrap(),
                Place::IDENTITY,
            );
            doc.apply(&edit).unwrap();
            let card = Card {
                hidden: title == "Diary",
                ..Meta::new(title.into(), Stamp(1)).card()
            };
            filed(&mut db, by, &doc, card).unwrap()
        };
        let diary = quoting(lakes, notes, "Diary");
        quoting(diary, lakes, "On Rivers");
        quoting(lakes, diary, "On Weirs");
        let out = dir.path().join("out");
        let sent = |words: &str, hidden: bool, all: bool| {
            let wanted = Wanted {
                target: Target::Stepanova,
                words: words.into(),
                linked: true,
                out: Some(out.join(format!("{words} {hidden} {all}"))),
                hidden,
                all,
            };
            let told = wanted
                .export(dir.path(), &mut Vec::new())
                .unwrap();
            told.done[0].clone()
        };
        fs::create_dir(&out).unwrap();
        let rivers = "On Rivers, On Lakes.";
        assert!(sent("rivers", false, false).ends_with(rivers));
        assert!(
            sent("rivers", true, false).ends_with(rivers),
            "its own"
        );
        assert!(sent("rivers", false, true).ends_with(rivers));
        let weirs = "On Weirs. 1 link left as a copy.";
        assert!(sent("weirs", false, false).ends_with(weirs));
        let weirs = "On Weirs, Diary. 1 link left as a copy.";
        assert!(
            sent("weirs", true, false).ends_with(weirs),
            "the diary's"
        );
    }

    #[test]
    fn a_file_has_nothing_of_the_library_nor_what_a_picture_hides() {
        let dir = tempdir().unwrap();
        let (docs, png, head) = library(dir.path(), false);
        let catalog = Catalog::of(dir.path()).unwrap();
        let notes = catalog
            .find("field notes", false)
            .held[0];
        [false, true]
            .into_iter()
            .for_each(|linked| {
                let mut parcel =
                    Parcel::of(&catalog, notes, &|_| linked).unwrap();
                let said = parcel.less();
                let mut bytes = Vec::new();
                parcel
                    .from
                    .read_to_end(&mut bytes)
                    .unwrap();
                assert_eq!(parcel.len, bytes.len() as u64);
                let holds = |sought: &[u8]| {
                    bytes
                        .windows(sought.len())
                        .any(|held| held == sought)
                };
                assert!(
                    !docs
                        .iter()
                        .any(|doc| holds(doc.bytes()))
                );
                assert!(!holds(head.bytes()) && !holds(png.bytes()));
                let (held, objects) = unpacked(&bytes);
                assert_eq!(parcel.titles.len(), 1 + usize::from(linked));
                assert_eq!(held.len(), parcel.titles.len());
                assert_eq!(parcel.left.links.is_empty(), linked);
                assert_eq!(held[0].card.title, "Field notes");
                let tree: Tree = open(&objects[&held[0].tree]).unwrap();
                let portal = first(&tree, &|body| body.portal().cloned());
                let portal = portal.unwrap();
                assert_eq!(portal.linked, linked);
                let to = numbered(if linked { 2 } else { 0 });
                assert_eq!(portal.origin.path.doc, to);
                let picture = first(&tree, &|body| match body {
                    Body::Raster(raster) => Some(raster.png),
                    _ => None,
                });
                let picture = &objects[&picture.unwrap()];
                let picture = Pixmap::decode_png(picture).unwrap();
                let red = |x, y| picture.pixel(x, y).unwrap().red();
                assert_eq!([red(1, 1), red(8, 8)], [0, 255], "cut in two");
                let less = (!linked).then(|| "1 link left as a copy.".into());
                assert_eq!(less, said);
            });
    }
}
