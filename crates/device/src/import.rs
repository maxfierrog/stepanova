//! # Import Module
//!
//! `stepanova import FILE...`: files PDFs into the store as new documents,
//! titled by their file names, while Stepanova is not running. Until the
//! server imports documents, this is how a PDF reaches the tablet.

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use stepanova_core::codec::Ext;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Meta;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use crate::reader::pdf::Book;
use crate::reader::pdf::Bytes;
use crate::store::docs;
use crate::store::docs::Store;

/* IMPLEMENTATIONS */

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
        let Some(book) = Book::open(Arc::clone(&bytes), media) else {
            bail!(
                "{} is not a PDF this build can read.",
                path.display()
            );
        };
        let pages = u32::try_from(book.len())?;
        let title = path
            .file_stem()
            .map_or("Untitled".into(), |s| {
                s.to_string_lossy().into_owned()
            });
        let now = docs::now();
        let meta = Meta {
            ext: Ext::default(),
            mints: Vec::new(),
            pages: Some(pages),
            last: None,
            hidden: false,
            locked: false,
            created: now,
            opened: now,
            title,
        };
        let doc = store.import(&bytes, &meta)?;
        println!("{doc} {} ({pages} pages)", path.display());
        Ok(())
    })
}
