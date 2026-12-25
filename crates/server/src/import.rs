//! # Import Module
//!
//! PDFs and EPUBs filed into the library on the server's own computer, each
//! as a new document: by its owner, a PDF titled by its file name and an
//! EPUB as it titles itself, or by the agent; and what left another library
//! ([`arrival`](crate::arrival)). Devices pull them as they pull what another
//! device wrote, so a server running meanwhile need not be told.

use std::fs::File;
use std::io;
use std::io::Read;
use std::path::Path;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use stepanova_core::bundle::FRONT;
use stepanova_core::bundle::Front;
use stepanova_core::codec::Object;
use stepanova_core::codec::seal;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Work;
use stepanova_core::objects::Objects;
use stepanova_core::objects::identity;
use stepanova_core::objects::random;
use stepanova_core::version::Head;
use stepanova_core::version::Stamp;

use crate::arrival::arrived;
use crate::db::Db;
use crate::folder::ID;
use crate::folder::OBJECTS;
use crate::opener::Reader;

/* CONSTANTS */

/// What a PDF starts with, but for what little may come before it, and what
/// an EPUB does.
const MAGIC: &[u8] = b"%PDF-";
const LEAD: usize = 1024;
const PACKED: &[u8] = b"PK\x03\x04";
/// What is given for a file that is piped in.
const PIPED: &str = "-";

/* TYPE ALIASES */

/// Where what is written into a library is stored, and which device writes it.
pub(crate) type By<'a> = (&'a Objects, DeviceID);

/// Makes the root of the document a file becomes of the hash it is stored
/// under.
pub(crate) type Rooted = fn(Hash) -> Body;

/* API STRUCTURES */

/// A document filed.
#[derive(Debug)]
pub struct Filed {
    /// Who wrote it, if its file says.
    pub author: Option<String>,
    /// What of how a tablet is set waits in it for a tap: what each is
    /// called.
    pub offers: Vec<String>,
    /// Its title.
    pub title: String,
    /// Its identity.
    pub doc: DocID,
}

/* IMPLEMENTATIONS */

/// Files the PDF, the EPUB, or the documents of the Stepanova file at `path`,
/// or piped in if it is "-", into the library kept in `dir`, whether a server
/// is running on it or not; a device that gets them puts them where `place`
/// leads (see [`Card`]).
pub fn import(dir: &Path, path: &Path, place: &str) -> Result<Vec<Filed>> {
    let mut db = Db::held(dir)?;
    let objects = Objects::beside(&dir.join(OBJECTS));
    let by = (&objects, identity(&dir.join(ID))?);
    let unread = || format!("Cannot read {}", path.display());
    let mut from: Box<dyn Read> = match path == Path::new(PIPED) {
        false => Box::new(File::open(path).with_context(unread)?),
        true => Box::new(io::stdin()),
    };
    let mut bytes = Vec::new();
    from.by_ref()
        .take(FRONT as u64)
        .read_to_end(&mut bytes)
        .with_context(unread)?;
    let told = |why| anyhow!("{}: {why:#}", path.display());
    if let Some(front) = Front::read(&bytes) {
        let from = (front, &mut from as &mut dyn Read);
        return arrived(&mut db, by, from, place).map_err(told);
    }
    from.read_to_end(&mut bytes)
        .with_context(unread)?;
    if rooted(&bytes).is_none() {
        bail!(
            "{} is neither a PDF, an EPUB nor a Stepanova file.",
            path.display()
        );
    }
    let reader = Reader::kept(&bytes, Hash::of(&bytes)).map_err(told)?;
    let [title, author] = reader.says().clone();
    let title = title.unwrap_or_else(|| {
        path.file_stem()
            .filter(|stem| *stem != PIPED)
            .map_or("Untitled".into(), |stem| {
                stem.to_string_lossy().into_owned()
            })
    });
    let work = Work {
        authors: author.iter().cloned().collect(),
        ..Work::default()
    };
    let card = Card {
        place: place.to_owned(),
        work,
        ..Meta::new(title.clone(), stamp()).card()
    };
    let doc = file(&mut db, by, &bytes, card)?;
    Ok(vec![Filed {
        offers: Vec::new(),
        author,
        title,
        doc,
    }])
}

/// Files the PDF or EPUB in `bytes` as a new document of which the library
/// says `card`, in `db`, as written `by` a device. It is not read here, as
/// nobody vouches for it, but by a [`Reader`].
pub(crate) fn file(
    db: &mut Db,
    by: By,
    bytes: &[u8],
    card: Card,
) -> Result<DocID> {
    let root = rooted(bytes).context("It is neither a PDF nor an EPUB.")?;
    let content = Doc::new(root(by.0.put(bytes)?));
    filed(db, by, &content, card)
}

/// Files `content` as a new document of which the library says `card`, in
/// `db`, as written `by` a device.
pub(crate) fn filed(
    db: &mut Db,
    by: By,
    content: &Doc,
    card: Card,
) -> Result<DocID> {
    let doc = DocID::new(random()?);
    let head = written(by, None, (&content.tree(), content.next()))?;
    let entry = drafted(by, None, card)?;
    db.add(vec![(doc, head, entry)])?;
    Ok(doc)
}

/// Stores a version of an entry that says `card`, as written `by` a device to
/// follow `parent`. Returns it, with the card.
pub(crate) fn drafted(
    by: By,
    parent: Option<Hash>,
    card: Card,
) -> Result<(Hash, Card)> {
    Ok((written(by, parent, (&card, 0))?, card))
}

/// Stores a version that says `what`, whose next glyph is `next`, as written
/// by `device` to follow `parent`. Returns it.
pub(crate) fn written(
    (objects, device): By,
    parent: Option<Hash>,
    (what, next): (&impl Object, u64),
) -> Result<Hash> {
    let head = Head {
        tree: objects.put(&seal(what))?,
        time: stamp(),
        parent,
        device,
        next,
    };
    Ok(objects.put(&seal(&head))?)
}

/// Whether `bytes` start as a PDF does.
fn printed(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(LEAD)]
        .windows(MAGIC.len())
        .any(|window| window == MAGIC)
}

/* Utilities for import */

/// What the file holding `bytes` becomes the root of, by how it starts, if
/// that is as a PDF or an EPUB does.
pub(crate) fn rooted(bytes: &[u8]) -> Option<Rooted> {
    match bytes {
        _ if printed(bytes) => Some(Body::pdf),
        _ if bytes.starts_with(PACKED) => Some(Body::epub),
        _ => None,
    }
}

/// The time now, as documents record it: milliseconds since the epoch.
pub(crate) fn stamp() -> Stamp {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Stamp(since.as_millis() as i64)
}

#[cfg(test)]
mod test {
    use super::*;

    use std::fs;
    use std::sync::Arc;

    use stepanova_core::codec::open;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::version;
    use stepanova_core::wire::Item;
    use stepanova_core::wire::Request;
    use stepanova_core::wire::Response;
    use stepanova_epub::pack::book;
    use stepanova_pdf::pack::printed;
    use tempfile::tempdir;

    use crate::Service;

    #[test]
    fn a_pdf_is_filed_for_devices_to_pull_from_a_server_running() {
        let dir = tempdir().unwrap();
        let service = Arc::new(Service::open(dir.path()).unwrap());
        let file = dir.path().join("On Rivers.pdf");
        let bytes = printed(&["Rivers end."]);
        fs::write(&file, &bytes).unwrap();
        let [Filed { doc, title, .. }] =
            &import(dir.path(), &file, "").unwrap()[..]
        else {
            panic!("one");
        };
        assert_eq!(title, "On Rivers");
        let feed = service.handle(Request::Feed(0, false));
        let Response::Feed { items, .. } = feed else {
            panic!("{feed:?}");
        };
        let [
            Item::Head { head, .. },
            Item::Card { card, .. },
            ..,
        ] = &items.items[..]
        else {
            panic!("{items:?}");
        };
        assert_eq!(&card.title, title);
        assert!(card.created > Stamp(0));
        let checkpoint: Head = open(&service.get(*head).unwrap()).unwrap();
        assert_eq!(checkpoint.parent, None);
        let objects = Objects::beside(&dir.path().join("objects"));
        let content = version::doc(&objects, head).unwrap();
        let Some(Body::Pdf(pdf)) = content.body(GlyphID::ROOT) else {
            panic!("no book");
        };
        assert_eq!(pdf.media, Hash::of(&bytes));
        assert_eq!(service.get(pdf.media).unwrap(), bytes);
        let again = import(dir.path(), &file, "").unwrap();
        assert_ne!(
            again[0].doc, *doc,
            "a document of its own each time"
        );
        fs::write(&file, b"%PDF-1.7 the rest").unwrap();
        let broken = import(dir.path(), &file, "").unwrap_err();
        assert!(
            broken
                .to_string()
                .contains("damaged"),
            "{broken}"
        );
    }

    #[test]
    fn an_epub_is_filed_as_it_titles_itself_and_kept_whole() {
        let dir = tempdir().unwrap();
        let service = Arc::new(Service::open(dir.path()).unwrap());
        let file = dir
            .path()
            .join("pg1998-images.epub");
        let named = ("On Rivers &amp; Seas", "A. Writer");
        let bytes = book(named, &["<p>Water.</p>"], &[]);
        fs::write(&file, &bytes).unwrap();
        let Filed { title, author, .. } = import(dir.path(), &file, "Rivers")
            .unwrap()
            .remove(0);
        assert_eq!(title, "On Rivers & Seas");
        assert_eq!(author.as_deref(), Some("A. Writer"));
        let feed = service.handle(Request::Feed(0, false));
        let Response::Feed { items, .. } = feed else {
            panic!("{feed:?}");
        };
        let [
            Item::Head { head, .. },
            Item::Card { card, .. },
            ..,
        ] = &items.items[..]
        else {
            panic!("{items:?}");
        };
        assert_eq!(card.work.authors, ["A. Writer"]);
        assert_eq!(card.place, "Rivers", "the space it is for");
        let objects = Objects::beside(&dir.path().join("objects"));
        let content = version::doc(&objects, head).unwrap();
        let Some(Body::Epub(epub)) = content.body(GlyphID::ROOT) else {
            panic!("no book");
        };
        assert_eq!(service.get(epub.media).unwrap(), bytes);
        fs::write(&file, book(("", ""), &["<p>Water.</p>"], &[])).unwrap();
        let Filed { title, author, .. } = import(dir.path(), &file, "")
            .unwrap()
            .remove(0);
        assert_eq!((title.as_str(), author), ("pg1998-images", None));
        fs::write(&file, book(named, &[], &[])).unwrap();
        let broken = import(dir.path(), &file, "").unwrap_err();
        assert!(
            broken
                .to_string()
                .contains("damaged"),
            "{broken}"
        );
    }

    #[test]
    fn what_is_no_book_or_has_no_library_is_refused() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("Book.epub");
        fs::write(&file, b"PK a book").unwrap();
        let none = import(dir.path(), &file, "").unwrap_err();
        assert!(
            none.to_string()
                .contains("no library"),
            "{none}"
        );
        drop(Service::open(dir.path()).unwrap());
        let refused = import(dir.path(), &file, "").unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("neither a PDF, an EPUB nor"),
            "{refused}"
        );
        assert!(import(dir.path(), &dir.path().join("none.pdf"), "").is_err());
        let objects = Objects::beside(&dir.path().join("objects"));
        assert_eq!(objects.list().unwrap(), Vec::<Hash>::new());
    }
}
