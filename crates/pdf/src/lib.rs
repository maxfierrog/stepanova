//! # Stepanova PDF
//!
//! Reads PDF files, for the device, which shows them, and for the server,
//! which reads them to the agent: each page's size, its picture, and its
//! text, with where each character sits; and the outline. Both read the same
//! text of the same page. A file is never trusted: a panic inside the
//! engine is caught, and what it was at reads as blank.

pub mod book;
mod bulk;
mod bare;
mod flat;
pub mod outline;
pub mod text;

#[cfg(any(test, feature = "pack"))]
pub mod pack;
