//! # Import Module
//!
//! PDFs filed into the library on the server's own computer, each as a new
//! document: by its owner, titled by its file name, or by the agent.
//! Devices pull them as they pull what another device wrote, so a server
//! running meanwhile need not be told.

use std::fs;
use std::path::Path;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use stepanova_core::codec::seal;
use stepanova_core::glyph::Arrange;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::Pdf;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Meta;
use stepanova_core::objects::Objects;
use stepanova_core::objects::identity;
use stepanova_core::objects::random;
use stepanova_core::version::Head;
use stepanova_core::version::Stamp;

use crate::db::Db;

/* CONSTANTS */

/// What a PDF starts with, but for what little may come before it.
const MAGIC: &[u8] = b"%PDF-";
const LEAD: usize = 1024;

/* IMPLEMENTATIONS */

/// Files the PDF at `path` into the library kept in `dir`, whether a server
/// is running on it or not: the document it is from now on, and its title.
pub fn import(dir: &Path, path: &Path) -> Result<(DocID, String)> {
    let mut db = Db::held(dir)?;
    let bytes = fs::read(path)
        .with_context(|| format!("Cannot read {}", path.display()))?;
    if !printed(&bytes) {
        bail!("{} is not a PDF.", path.display());
    }
    let title = path
        .file_stem()
        .map_or("Untitled".into(), |stem| {
            stem.to_string_lossy().into_owned()
        });
    let objects = Objects::beside(&dir.join("objects"));
    let device = identity(&dir.join("id"))?;
    let (doc, _) = file(&mut db, (&objects, device), &bytes, &title)?;
    Ok((doc, title))
}

/// Files the PDF in `bytes` as a new document titled `title`, in `db` and
/// `objects`, as written by `device`: the document, and its head.
pub(crate) fn file(
    db: &mut Db,
    (objects, device): (&Objects, DeviceID),
    bytes: &[u8],
    title: &str,
) -> Result<(DocID, Hash)> {
    let media = objects.put(bytes)?;
    let arrange = Arrange::Column;
    let content = Doc::new(Body::Pdf(Pdf { media, arrange }));
    let head = Head {
        tree: objects.put(&seal(&content.tree()))?,
        next: content.next(),
        time: stamp(),
        parent: None,
        device,
    };
    let head = objects.put(&seal(&head))?;
    let doc = DocID::new(random()?);
    db.set(doc, head)?;
    db.carded(doc, Meta::new(title.to_owned(), stamp()).card())?;
    Ok((doc, head))
}

/// Whether `bytes` start as a PDF does.
pub(crate) fn printed(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(LEAD)]
        .windows(MAGIC.len())
        .any(|window| window == MAGIC)
}

/* Utilities for import */

/// The time now, as documents record it: milliseconds since the epoch.
fn stamp() -> Stamp {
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
    use stepanova_core::hash::Hash;
    use stepanova_core::version;
    use stepanova_core::wire::Item;
    use stepanova_core::wire::Request;
    use stepanova_core::wire::Response;
    use tempfile::tempdir;

    use crate::Service;

    #[test]
    fn a_pdf_is_filed_for_devices_to_pull_from_a_server_running() {
        let dir = tempdir().unwrap();
        let service = Arc::new(Service::open(dir.path()).unwrap());
        let file = dir.path().join("On Rivers.pdf");
        let bytes = b"\n%PDF-1.7 the rest";
        fs::write(&file, bytes).unwrap();
        let (doc, title) = import(dir.path(), &file).unwrap();
        assert_eq!(title, "On Rivers");
        let feed = service.handle(Request::Feed(0, false));
        let Response::Feed { items, .. } = feed else {
            panic!("{feed:?}");
        };
        let [Item::Head { head, .. }, Item::Card { card, .. }] = &items.0[..]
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
        assert_eq!(pdf.media, Hash::of(bytes));
        assert_eq!(service.get(pdf.media).unwrap(), bytes);
        let (again, _) = import(dir.path(), &file).unwrap();
        assert_ne!(again, doc, "a document of its own each time");
    }

    #[test]
    fn what_is_no_pdf_or_has_no_library_is_refused() {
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
                .contains("not a PDF"),
            "{refused}"
        );
        assert!(import(dir.path(), &dir.path().join("none.pdf")).is_err());
        let objects = Objects::beside(&dir.path().join("objects"));
        assert_eq!(objects.list().unwrap(), Vec::<Hash>::new());
    }
}
