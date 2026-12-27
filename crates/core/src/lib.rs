//! # Stepanova Core
//!
//! Platform-independent functionality shared by the device client and the
//! server: the document model, its byte format, and content-addressed
//! storage. Nothing in this crate may depend on device hardware, a display,
//! or a network, so that it builds and tests on any host.

#![forbid(unsafe_code)]

pub mod applet;
#[cfg(test)]
mod arb;
pub mod backdrop;
pub mod bundle;
pub mod capture;
pub mod codec;
pub mod color;
pub mod config;
pub mod digest;
pub mod edit;
pub mod entry;
pub mod epub;
pub mod geom;
pub mod glyph;
pub mod graft;
pub mod hash;
pub mod link;
pub mod meta;
pub mod objects;
#[cfg(any(test, feature = "pack"))]
pub mod pack;
pub mod pairing;
pub mod panels;
pub mod parcel;
pub mod path;
pub mod portal;
pub mod profile;
pub mod reach;
pub mod richtext;
pub mod routine;
pub mod session;
pub mod shelves;
pub mod spaces;
pub mod tells;
pub mod version;
pub mod wire;
pub mod words;

/* CONSTANTS */

/// The version of this crate, as declared in its manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
