//! # Bundle Module
//!
//! The file that documents leave a library in, for another to take in: a
//! front of a fixed length, which says what follows and which revision of the
//! format it is in; the bundle, sealed, which lists the documents and every
//! stored object they are made of; and those objects, in that order, each as
//! it is stored. The documents are known by their numbers, from 1, and by
//! nothing the library knew them by.
//!
//! The front is as long as what programs look for the start of a PDF in, so
//! that none takes a book inside a bundle for the file itself.

use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::REVISION;
use crate::codec::Reader;
use crate::codec::Writer;
use crate::codec::record;
use crate::config::Piece;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::meta::Card;

/* CONSTANTS */

/// How long the front of a file is, in bytes.
pub const FRONT: usize = 1024;
/// What it starts with.
const MAGIC: &[u8] = b"Stepanova\n";

/* API STRUCTURES */

/// What is in a file, but for the bytes of its objects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    /// Every object its documents are made of, and how long it is, in the
    /// order they follow.
    pub files: Vec<(Hash, u64)>,
    /// Parts of a configuration that go along, to be offered.
    pub pieces: Vec<Piece>,
    /// Its documents, by number.
    pub docs: Vec<Packed>,
}

/// A document in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packed {
    /// Its tree, one of the objects.
    pub tree: Hash,
    /// What the library says of it.
    pub card: Card,
    /// The next id a glyph of it may have.
    pub next: u64,
}

/// What a file starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Front {
    /// The revision of the format that what follows is in.
    pub revision: u32,
    /// The hash of the bundle, as sealed.
    pub bundle: Hash,
    /// How long that is.
    pub len: u64,
}

/* IMPLEMENTATIONS */

impl Front {
    /// The front of a file holding `bundle`, as sealed.
    pub fn of(bundle: &[u8]) -> Self {
        Self {
            bundle: Hash::of(bundle),
            len: bundle.len() as u64,
            revision: REVISION,
        }
    }

    /// Its bytes: as many as [`FRONT`] says.
    pub fn written(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.raw(MAGIC);
        w.uint(u64::from(self.revision));
        w.hash(&self.bundle);
        w.uint(self.len);
        let mut bytes = w.finish();
        bytes.resize(FRONT, 0);
        bytes
    }

    /// The front that `bytes` start with, if they are of such a file.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let rest = bytes
            .get(..FRONT)?
            .strip_prefix(MAGIC)?;
        let mut r = Reader::new(rest);
        Some(Self {
            revision: r.small().ok()?,
            bundle: r.hash().ok()?,
            len: r.uint().ok()?,
        })
    }
}

/// The id of the document with this number in a file.
pub fn numbered(number: usize) -> DocID {
    DocID::new((number as u128).to_be_bytes())
}

impl Object for Bundle {
    const KIND: Kind = Kind::Bundle;
    const SCHEMA: u8 = 1;
}

record!(Bundle { docs, files, pieces } ext);

record!(Packed { tree, next, card } ext);

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_front_is_read_back_and_nothing_else_is_one() {
        let front = Front::of(b"what is in it");
        let bytes = front.written();
        assert_eq!(bytes.len(), FRONT);
        assert_eq!(Front::read(&bytes), Some(front));
        assert_eq!(
            Front::read(&bytes[..FRONT - 1]),
            None,
            "cut short"
        );
        let mut other = bytes;
        other[0] = b's';
        assert_eq!(Front::read(&other), None);
    }
}
