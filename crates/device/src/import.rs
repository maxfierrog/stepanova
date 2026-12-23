//! # Import Module
//!
//! `stepanova import FILE...`: files PDFs and EPUBs into the store as new
//! documents, PDFs titled by their file names and EPUBs as they title
//! themselves, while Stepanova is not running. With a server, its own
//! `import` does the same from afar, and what a file says of itself is read
//! here once it is fetched.

use anyhow::Context;
use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use stepanova_core::epub;
use stepanova_core::epub::Setting;
use stepanova_core::glyph::Arrange;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Pdf;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Meta;
use stepanova_epub::book::Epub;
use stepanova_epub::book::Fault;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use crate::os::clock::stamp;
use crate::reader::pdf::Book;
use crate::reader::pdf::Bytes;
use crate::store::docs::Store;

/* API STRUCTURES */

/// What a book's file says of it: who wrote it, and how many pages it has,
/// or words, if it has no pages of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) author: Option<String>,
    pub(crate) count: Option<u32>,
}

/* IMPLEMENTATIONS */

impl Facts {
    /// What `bytes`, the file of the book whose root is `root`, says of it:
    /// nothing if it cannot be read, or the root is no book's.
    pub(crate) fn of(root: &Body, bytes: Arc<Bytes>) -> Self {
        let read = match root {
            Body::Pdf(pdf) => paged(bytes, pdf.media),
            Body::Epub(_) => worded(&bytes)
                .ok()
                .map(|(_, facts)| facts),
            _ => None,
        };
        read.unwrap_or_default()
    }
}

/// Imports every file in `paths` into the store at `root`.
pub(crate) fn run(root: &Path, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        bail!("Usage: stepanova import FILE...");
    }
    let mut store = Store::open(root)?;
    paths.iter().try_for_each(|path| {
        let path = Path::new(path);
        let bytes = fs::read(path)
            .with_context(|| format!("Cannot read {}", path.display()))?;
        let bytes = Bytes::new(bytes);
        let media = Hash::of(&bytes);
        let (body, title, facts) = match worded(&bytes) {
            Err(Fault::Foreign) => {
                let facts = paged(Arc::clone(&bytes), media);
                (pdf(media), None, facts)
            },
            Ok((title, facts)) => (epub(media), title, Some(facts)),
            Err(fault) => {
                bail!("{} cannot be read: {fault}.", path.display())
            },
        };
        let facts = facts.ok_or_else(|| {
            anyhow!(
                "{} is no book this build can read.",
                path.display()
            )
        })?;
        let title = title.unwrap_or_else(|| {
            path.file_stem()
                .map_or("Untitled".into(), |stem| {
                    stem.to_string_lossy().into_owned()
                })
        });
        let meta = Meta {
            author: facts.author,
            count: facts.count,
            ..Meta::new(title, stamp())
        };
        let doc = store.import(&bytes, &meta, body)?;
        println!("{doc} {} ({})", path.display(), meta.title);
        Ok(())
    })
}

/* Utilities for import */

/// What the PDF in `bytes`, stored as `media`, says of itself.
fn paged(bytes: Arc<Bytes>, media: Hash) -> Option<Facts> {
    let book = Book::open(bytes, media)?;
    Some(Facts {
        count: Some(u32::try_from(book.len()).ok()?),
        author: None,
    })
}

/// The title of the EPUB in `bytes`, if it has one, and what it says of
/// itself.
fn worded(bytes: &[u8]) -> Result<(Option<String>, Facts), Fault> {
    let mut book = Epub::open(bytes)?;
    let words = book.text().words();
    let facts = Facts {
        author: book.author().map(str::to_owned),
        count: u32::try_from(words).ok(),
    };
    Ok((book.title().map(str::to_owned), facts))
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

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_epub::pack::book;
    use tempfile::tempdir;

    use crate::reader::pdf::test::letter;

    #[test]
    fn books_are_filed_with_what_their_files_say() {
        let dir = tempdir().unwrap();
        let named = ("On Rivers", "A. Writer");
        let files = [
            ("a.epub", book(named, &["<p>Two words.</p>"], &[])),
            ("b.pdf", letter(3)),
            ("c.txt", b"neither".to_vec()),
        ];
        let paths = files.map(|(name, bytes)| {
            let path = dir.path().join(name);
            fs::write(&path, bytes).unwrap();
            path.to_string_lossy().into_owned()
        });
        let root = dir.path().join("store");
        run(&root, &paths[..2]).unwrap();
        assert!(run(&root, &paths[2..]).is_err());
        let store = Store::open(&root).unwrap();
        let mut filed: Vec<(String, &str, Option<u32>, Option<String>)> = store
            .catalog()
            .into_iter()
            .map(|(_, meta)| {
                let kind = meta.root.name();
                (meta.title, kind, meta.count, meta.author)
            })
            .collect();
        filed.sort();
        let author = Some("A. Writer".to_owned());
        assert_eq!(
            filed,
            [
                ("On Rivers".to_owned(), "EPUB", Some(2), author),
                ("b".to_owned(), "PDF", Some(3), None),
            ]
        );
    }
}
