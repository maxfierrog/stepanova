//! # Stepanova Core
//!
//! Platform-independent functionality shared by the device client and the
//! server: the document model, its byte format, and content-addressed
//! storage. Nothing in this crate may depend on device hardware, a display,
//! or a network, so that it builds and tests on any host.

#![forbid(unsafe_code)]

#[cfg(test)]
mod arb;
pub mod capture;
pub mod codec;
pub mod color;
pub mod digest;
pub mod edit;
pub mod geom;
pub mod glyph;
pub mod hash;
pub mod link;
pub mod meta;
pub mod objects;
pub mod pairing;
pub mod path;
pub mod portal;
pub mod profile;
pub mod richtext;
pub mod session;
pub mod shelves;
pub mod version;
pub mod wire;

/* CONSTANTS */

/// The version of this crate, as declared in its manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn version_is_declared() {
        assert!(!VERSION.is_empty());
    }
}
