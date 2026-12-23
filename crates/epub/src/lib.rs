//! # Stepanova EPUB
//!
//! Reads EPUB files, for the device, which sets and shows them, and for the
//! server, which files them: what a book is called and who wrote it, its
//! cover, its contents, its images, and its text, every character numbered,
//! as paragraphs that say how each is meant to look. How large the type is and
//! how wide the page belong to whoever sets it. A file is never trusted: how
//! much is read of it, how deep it nests and how many parts it has are all
//! bounded, and it names only what is in it.

pub mod book;
pub mod letters;
pub mod plate;
pub mod text;

#[cfg(any(test, feature = "pack"))]
pub mod pack;

mod archive;
mod css;
mod markup;
mod mend;
mod package;
mod weave;
