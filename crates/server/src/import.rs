//! # Import Module
//!
//! PDFs and EPUBs filed into the library on the server's own computer, each
//! as a new document: by its owner, a PDF titled by its file name and an
//! EPUB as it titles itself, or by the agent. Devices pull them as they pull
//! what another device wrote, so a server running meanwhile need not be
//! told.

use std::fs;
use std::path::Path;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use stepanova_core::codec::seal;
use stepanova_core::epub;
use stepanova_core::epub::Setting;
use stepanova_core::glyph::Arrange;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::Pdf;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Sent;
use stepanova_core::meta::Work;
use stepanova_core::objects::Objects;
use stepanova_core::objects::identity;
use stepanova_core::objects::random;
use stepanova_core::version::Head;
use stepanova_core::version::Stamp;
use stepanova_epub::book::Epub;
use stepanova_epub::book::Fault;

use crate::db::Db;
use crate::tome::Tome;

/* CONSTANTS */

/// What a PDF starts with, but for what little may come before it.
const MAGIC: &[u8] = b"%PDF-";
const LEAD: usize = 1024;

/* TYPE ALIASES */

/// A document filed: its identity, its title, and who wrote it, if its file
/// says.
pub type Filed = (DocID, String, Option<String>);

/// What a file is: the root of the document it becomes, given the hash it is
/// stored under, and its title and author, if it says.
type Read = (fn(Hash) -> Body, Option<String>, Option<String>);

/* IMPLEMENTATIONS */

/// Files the PDF or EPUB at `path` into the library kept in `dir`, whether a
/// server is running on it or not.
pub fn import(dir: &Path, path: &Path) -> Result<Filed> {
    let mut db = Db::held(dir)?;
    let bytes = fs::read(path)
        .with_context(|| format!("Cannot read {}", path.display()))?;
    let (_, title, author) = match read(&bytes) {
        Err(Fault::Foreign) => {
            bail!("{} is neither a PDF nor an EPUB.", path.display())
        },
        Err(fault) => bail!("{} cannot be read: {fault}.", path.display()),
        Ok(read) => read,
    };
    if Tome::open(bytes.clone(), Hash::of(&bytes)).is_none() {
        bail!(
            "{} is damaged: it cannot be read.",
            path.display()
        );
    }
    let title = title.unwrap_or_else(|| {
        path.file_stem()
            .map_or("Untitled".into(), |stem| {
                stem.to_string_lossy().into_owned()
            })
    });
    let objects = Objects::beside(&dir.join("objects"));
    let device = identity(&dir.join("id"))?;
    let known = (title.as_str(), Work::default());
    let (doc, _) = file(&mut db, (&objects, device), &bytes, known)?;
    Ok((doc, title, author))
}

/// Files the PDF or EPUB in `bytes` as a new document titled `title`, in
/// `db` and `objects`, as written by `device`: the document, and its head.
/// `work` is what is known of the work it holds, but for who wrote it, if
/// that is for its file to say.
pub(crate) fn file(
    db: &mut Db,
    (objects, device): (&Objects, DeviceID),
    bytes: &[u8],
    (title, mut work): (&str, Work),
) -> Result<(DocID, Hash)> {
    let (root, _, author) = read(bytes)?;
    if work.authors.is_empty() {
        work.authors.extend(author);
    }
    let content = Doc::new(root(objects.put(bytes)?));
    let card = Meta::new(title.to_owned(), stamp()).card();
    let card = Card { work, ..card };
    filed(db, (objects, device), &content, card)
}

/// Files `content` as a new document of which the library says `card`, in
/// `db` and `objects`, as written by `device`: the document, and its head.
pub(crate) fn filed(
    db: &mut Db,
    (objects, device): (&Objects, DeviceID),
    content: &Doc,
    card: Card,
) -> Result<(DocID, Hash)> {
    let head = Head {
        tree: objects.put(&seal(&content.tree()))?,
        next: content.next(),
        time: stamp(),
        parent: None,
        device,
    };
    let head = objects.put(&seal(&head))?;
    let doc = DocID::new(random()?);
    db.add(doc, head, drafted((objects, device), None, card)?)?;
    Ok((doc, head))
}

/// Stores a version of an entry that says `card`, as written by `device` to
/// follow `parent`. Returns it, with the card.
pub(crate) fn drafted(
    (objects, device): (&Objects, DeviceID),
    parent: Option<Hash>,
    card: Card,
) -> Result<(Hash, Card)> {
    let time = stamp();
    let sent = Sent { card, time };
    let [card, head] = sent.objects(device, parent);
    objects.put(&card)?;
    Ok((objects.put(&head)?, sent.card))
}

/// Whether `bytes` start as a PDF does.
fn printed(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(LEAD)]
        .windows(MAGIC.len())
        .any(|window| window == MAGIC)
}

/* Utilities for import */

/// What the file holding `bytes` is, or why it is nothing to read.
pub(crate) fn read(bytes: &[u8]) -> Result<Read, Fault> {
    if printed(bytes) {
        return Ok((pdf, None, None));
    }
    let book = Epub::open(bytes)?;
    let owned = |said: Option<&str>| said.map(str::to_owned);
    Ok((epub, owned(book.title()), owned(book.author())))
}

/// The root of the PDF stored as `media`.
fn pdf(media: Hash) -> Body {
    let arrange = Arrange::Column;
    Body::Pdf(Pdf { media, arrange })
}

/// The root of the EPUB stored as `media`.
fn epub(media: Hash) -> Body {
    let setting = Setting::default();
    Body::Epub(epub::Epub { media, setting })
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

    use std::sync::Arc;

    use stepanova_core::codec::open;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::version;
    use stepanova_core::wire::Item;
    use stepanova_core::wire::Request;
    use stepanova_core::wire::Response;
    use stepanova_epub::pack::book;
    use tempfile::tempdir;

    use crate::Service;
    use crate::book::test::printed;

    #[test]
    fn a_pdf_is_filed_for_devices_to_pull_from_a_server_running() {
        let dir = tempdir().unwrap();
        let service = Arc::new(Service::open(dir.path()).unwrap());
        let file = dir.path().join("On Rivers.pdf");
        let bytes = printed(&["Rivers end."]);
        fs::write(&file, &bytes).unwrap();
        let (doc, title, _) = import(dir.path(), &file).unwrap();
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
        assert_eq!(card.title, title);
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
        let (again, ..) = import(dir.path(), &file).unwrap();
        assert_ne!(again, doc, "a document of its own each time");
        fs::write(&file, b"%PDF-1.7 the rest").unwrap();
        let broken = import(dir.path(), &file).unwrap_err();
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
        let (_, title, author) = import(dir.path(), &file).unwrap();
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
        let objects = Objects::beside(&dir.path().join("objects"));
        let content = version::doc(&objects, head).unwrap();
        let Some(Body::Epub(epub)) = content.body(GlyphID::ROOT) else {
            panic!("no book");
        };
        assert_eq!(service.get(epub.media).unwrap(), bytes);
        fs::write(&file, book(("", ""), &["<p>Water.</p>"], &[])).unwrap();
        let (_, title, author) = import(dir.path(), &file).unwrap();
        assert_eq!((title.as_str(), author), ("pg1998-images", None));
        fs::write(&file, book(named, &[], &[])).unwrap();
        let broken = import(dir.path(), &file).unwrap_err();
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
        let none = import(dir.path(), &file).unwrap_err();
        assert!(
            none.to_string()
                .contains("no library"),
            "{none}"
        );
        drop(Service::open(dir.path()).unwrap());
        let refused = import(dir.path(), &file).unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("neither a PDF nor an EPUB"),
            "{refused}"
        );
        assert!(import(dir.path(), &dir.path().join("none.pdf")).is_err());
        let objects = Objects::beside(&dir.path().join("objects"));
        assert_eq!(objects.list().unwrap(), Vec::<Hash>::new());
    }
}
