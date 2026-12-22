//! # Codec Module
//!
//! The byte format of every stored object. Integers are minimal LEB128
//! varints (signed ones zigzagged first), strings are UTF-8 as given, and
//! every record ends with an extension map. Decoding is strict: an overlong
//! varint, a disordered map, a trailing byte, or an unknown critical
//! extension refuses the object, so each value has exactly one encoding.
//!
//! A sealed object starts with its kind and schema. Its name is the BLAKE3
//! hash of the sealed bytes.

use thiserror::Error;

use std::mem;

use crate::hash::Hash;

/* CONSTANTS */

/// Bumped by every change to any encoder, and by every new reference an
/// older build would not keep, so stores can tell old bytes and older
/// builds refuse what they would misread. Revision 2 adds highlights
/// (`Body::Highlight`, `Rect`, and `Span`); revision 3 adds versions to
/// catalog entries, whose heads an older build would sweep away; revision
/// 4 adds a glyph's place in its parent; revision 5 adds portals and their
/// snaps; 6, the links in catalog entries; 7, rasters; 8, the selection
/// buffer; 9, the checkpoint the server last acknowledged, in refs; 10,
/// what the server last acknowledged of an entry, in the entry; 11,
/// sessions, their turns and replies, and edits that set a body; 12, the
/// kind of document an entry is; 13, the profile's model parameters; 14,
/// the version a pending question was sent from; 15, the frames kept for
/// glyphs, rich text and selectors of kinds added after the format froze.
pub const REVISION: u32 = 18;

const CRITICAL: u16 = 1;

/* TYPE ALIASES */

/// The result of decoding.
pub type Result<T> = std::result::Result<T, Error>;

/* ENUMERATIONS */

/// Why bytes failed to decode.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Error {
    /// A sealed object of another kind.
    #[error("expected object kind {expected}, found {found}")]
    Kind {
        /// The kind asked for.
        expected: u8,
        /// The kind found.
        found: u8,
    },
    /// An extension the decoder does not know, marked critical.
    #[error("unknown critical extension {0}")]
    Critical(u16),
    /// A sealed object written with an unknown schema.
    #[error("unknown schema {0}")]
    Schema(u8),
    /// The bytes ended inside a value.
    #[error("truncated")]
    Truncated,
    /// A varint with redundant bytes, or too large for its type.
    #[error("overlong varint")]
    Overlong,
    /// Bytes left over after the value.
    #[error("trailing bytes")]
    Trailing,
    /// A value outside its allowed range.
    #[error("value out of range")]
    Range,
    /// A map whose keys are not strictly increasing.
    #[error("map keys out of order")]
    Order,
    /// A string that is not UTF-8.
    #[error("invalid UTF-8")]
    Utf8,
}

/// What a sealed object is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    /// One journal record: an edit.
    Record = 3,
    /// A document tree.
    Tree = 1,
    /// A checkpoint of a document's working state.
    Head = 2,
    /// A document's catalog entry on the device.
    Meta = 4,
    /// A document's latest checkpoint on the device.
    Refs = 5,
    /// The device's own state.
    Profile = 6,
    /// The selection buffer on the device.
    Buffer = 7,
    /// A message between the device and the server.
    Message = 8,
}

/* API STRUCTURES */

/// Accumulates encoded bytes.
#[derive(Clone, Debug, Default)]
pub struct Writer {
    buf: Vec<u8>,
}

/// Decodes from a byte slice.
#[derive(Clone, Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
}

/// The extension map that ends a record: tags (bit 0 marks a critical
/// one) with opaque values, kept so unknown ones round-trip. Tags are kept
/// in their encoded order, so two maps with the same tags are equal.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Ext {
    tags: Vec<(u16, Vec<u8>)>,
}

/* IMPLEMENTATIONS */

/// A value with an encoding.
pub trait Encode {
    /// Appends the value's bytes.
    fn encode(&self, w: &mut Writer);
}

/// A value that decodes strictly from its encoding.
pub trait Decode: Sized {
    /// Reads one value.
    fn decode(r: &mut Reader<'_>) -> Result<Self>;
}

/// A value stored as an object of its own.
pub trait Object: Encode + Decode {
    /// The object's kind.
    const KIND: Kind;
    /// The schema this build writes.
    const SCHEMA: u8;
}

/// The sealed bytes of `value`: kind, schema, then the body.
pub fn seal<T: Object>(value: &T) -> Vec<u8> {
    let mut w = Writer::new();
    w.uint(T::KIND as u64);
    w.uint(u64::from(T::SCHEMA));
    value.encode(&mut w);
    w.finish()
}

/// Opens sealed bytes as a `T`, consuming all of them.
pub fn open<T: Object>(bytes: &[u8]) -> Result<T> {
    let mut r = Reader::new(bytes);
    let found = u8::try_from(r.uint()?).map_err(|_| Error::Range)?;
    if found != T::KIND as u8 {
        let expected = T::KIND as u8;
        return Err(Error::Kind { expected, found });
    }
    let schema = u8::try_from(r.uint()?).map_err(|_| Error::Range)?;
    if schema != T::SCHEMA {
        return Err(Error::Schema(schema));
    }
    let value = T::decode(&mut r)?;
    r.end()?;
    Ok(value)
}

impl Kind {
    /// The kind written as `byte`, if there is one.
    pub fn from_byte(byte: u8) -> Option<Kind> {
        [
            Kind::Tree,
            Kind::Head,
            Kind::Record,
            Kind::Meta,
            Kind::Refs,
            Kind::Profile,
            Kind::Buffer,
            Kind::Message,
        ]
        .into_iter()
        .find(|kind| *kind as u8 == byte)
    }
}

impl Writer {
    /// An empty writer.
    pub fn new() -> Self {
        Self::default()
    }

    /// The bytes written.
    pub fn finish(self) -> Vec<u8> {
        self.buf
    }

    /// An unsigned varint.
    pub fn uint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.buf.push((value as u8) | 0x80);
            value >>= 7;
        }
        self.buf.push(value as u8);
    }

    /// A signed varint, zigzagged.
    pub fn int(&mut self, value: i64) {
        self.uint(((value << 1) ^ (value >> 63)) as u64);
    }

    /// A boolean as one byte.
    pub fn bool(&mut self, value: bool) {
        self.buf.push(u8::from(value));
    }

    /// Length-prefixed bytes.
    pub fn bytes(&mut self, value: &[u8]) {
        self.uint(value.len() as u64);
        self.buf.extend_from_slice(value);
    }

    /// A length-prefixed UTF-8 string.
    pub fn str(&mut self, value: &str) {
        self.bytes(value.as_bytes());
    }

    /// A hash, as its 32 raw bytes.
    pub fn hash(&mut self, value: &Hash) {
        self.buf
            .extend_from_slice(value.bytes());
    }

    /// Fixed bytes, without a length.
    pub fn raw(&mut self, value: &[u8]) {
        self.buf.extend_from_slice(value);
    }

    /// Any encodable value.
    pub fn put<T: Encode>(&mut self, value: &T) {
        value.encode(self);
    }
}

impl<'a> Reader<'a> {
    /// A reader over `bytes`.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// Whether every byte has been read.
    pub fn done(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Fails unless every byte has been read.
    pub fn end(&self) -> Result<()> {
        match self.done() {
            true => Ok(()),
            false => Err(Error::Trailing),
        }
    }

    /// One raw byte.
    pub fn byte(&mut self) -> Result<u8> {
        let (first, rest) = self
            .bytes
            .split_first()
            .ok_or(Error::Truncated)?;
        self.bytes = rest;
        Ok(*first)
    }

    /// An unsigned varint, refusing redundant bytes and overflow.
    pub fn uint(&mut self) -> Result<u64> {
        let mut value = 0u64;
        let mut shift = 0u32;
        let mut byte = 0x80;
        while byte & 0x80 != 0 {
            byte = self.byte()?;
            let part = u64::from(byte & 0x7f);
            if shift == 63 && part > 1 || shift > 63 {
                return Err(Error::Overlong);
            }
            value |= part << shift;
            shift += 7;
        }
        if byte == 0 && shift > 7 {
            return Err(Error::Overlong);
        }
        Ok(value)
    }

    /// A zigzagged signed varint.
    pub fn int(&mut self) -> Result<i64> {
        let raw = self.uint()?;
        Ok((raw >> 1) as i64 ^ -((raw & 1) as i64))
    }

    /// A count of items, at most the number of bytes left.
    pub fn count(&mut self) -> Result<usize> {
        let count = usize::try_from(self.uint()?).map_err(|_| Error::Range)?;
        match count <= self.bytes.len() {
            true => Ok(count),
            false => Err(Error::Truncated),
        }
    }

    /// A boolean byte, which must be 0 or 1.
    pub fn bool(&mut self) -> Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::Range),
        }
    }

    /// Length-prefixed bytes.
    pub fn bytes(&mut self) -> Result<&'a [u8]> {
        let len = self.count()?;
        self.raw(len)
    }

    /// A length-prefixed UTF-8 string.
    pub fn str(&mut self) -> Result<String> {
        let bytes = self.bytes()?;
        String::from_utf8(bytes.to_vec()).map_err(|_| Error::Utf8)
    }

    /// A hash, from its 32 raw bytes.
    pub fn hash(&mut self) -> Result<Hash> {
        let bytes = self.raw(32)?;
        let array: [u8; 32] = bytes
            .try_into()
            .map_err(|_| Error::Truncated)?;
        Ok(Hash::new(array))
    }

    /// Exactly `len` raw bytes.
    pub fn raw(&mut self, len: usize) -> Result<&'a [u8]> {
        if len > self.bytes.len() {
            return Err(Error::Truncated);
        }
        let (head, rest) = self.bytes.split_at(len);
        self.bytes = rest;
        Ok(head)
    }

    /// Every byte left.
    pub fn rest(&mut self) -> &'a [u8] {
        mem::take(&mut self.bytes)
    }

    /// Any decodable value.
    pub fn get<T: Decode>(&mut self) -> Result<T> {
        T::decode(self)
    }
}

impl Ext {
    /// Whether tag `tag` is present.
    pub fn has(&self, tag: u16) -> bool {
        self.tags
            .iter()
            .any(|(t, _)| *t == tag)
    }

    /// The value of tag `tag`, if present.
    pub fn get(&self, tag: u16) -> Option<&[u8]> {
        self.tags
            .iter()
            .find(|(t, _)| *t == tag)
            .map(|(_, value)| value.as_slice())
    }

    /// The extension without tag `tag`.
    pub fn without(mut self, tag: u16) -> Self {
        self.tags
            .retain(|(t, _)| *t != tag);
        self
    }

    /// The extension with tag `tag` set to `value`, replacing any before.
    pub fn with(mut self, tag: u16, value: Vec<u8>) -> Self {
        self.tags
            .retain(|(t, _)| *t != tag);
        let at = self
            .tags
            .partition_point(|(t, _)| key(*t) < key(tag));
        self.tags.insert(at, (tag, value));
        self
    }
}

impl Encode for Ext {
    fn encode(&self, w: &mut Writer) {
        let mut tags: Vec<(Vec<u8>, &Vec<u8>)> = self
            .tags
            .iter()
            .map(|(tag, value)| (key(*tag), value))
            .collect();
        tags.sort();
        w.uint(tags.len() as u64);
        tags.iter()
            .for_each(|(tag, value)| {
                w.raw(tag);
                w.bytes(value);
            });
    }
}

impl Decode for Ext {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let count = r.count()?;
        let mut last: Option<Vec<u8>> = None;
        let tags = (0..count)
            .map(|_| {
                let tag = u16::try_from(r.uint()?).map_err(|_| Error::Range)?;
                let encoded = key(tag);
                if last
                    .as_ref()
                    .is_some_and(|l| *l >= encoded)
                {
                    return Err(Error::Order);
                }
                if tag & CRITICAL != 0 {
                    return Err(Error::Critical(tag));
                }
                last = Some(encoded);
                Ok((tag, r.bytes()?.to_vec()))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { tags })
    }
}

impl Encode for Hash {
    fn encode(&self, w: &mut Writer) {
        w.hash(self);
    }
}

impl Decode for Hash {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        r.hash()
    }
}

/* Utilities for Ext */

fn key(tag: u16) -> Vec<u8> {
    let mut w = Writer::new();
    w.uint(u64::from(tag));
    w.finish()
}

#[cfg(test)]
mod test {
    use super::*;

    fn uint(bytes: &[u8]) -> Result<u64> {
        let mut r = Reader::new(bytes);
        let value = r.uint()?;
        r.end()?;
        Ok(value)
    }

    #[test]
    fn varints_round_trip_at_the_edges() {
        [
            0u64,
            1,
            127,
            128,
            255,
            256,
            16_383,
            16_384,
            u64::MAX,
        ]
        .into_iter()
        .for_each(|v| {
            let mut w = Writer::new();
            w.uint(v);
            assert_eq!(uint(&w.finish()), Ok(v));
        });
        [0i64, -1, 1, i64::MIN, i64::MAX]
            .into_iter()
            .for_each(|v| {
                let mut w = Writer::new();
                w.int(v);
                assert_eq!(Reader::new(&w.finish()).int(), Ok(v));
            });
    }

    #[test]
    fn varints_refuse_redundant_bytes_and_overflow() {
        assert_eq!(uint(&[0x80, 0x00]), Err(Error::Overlong));
        assert_eq!(uint(&[0xff; 10]), Err(Error::Overlong));
        assert_eq!(uint(&[0x80]), Err(Error::Truncated));
        assert_eq!(uint(&[0x01, 0x00]), Err(Error::Trailing));
        let mut max = vec![0xff; 9];
        max.push(0x01);
        assert_eq!(uint(&max), Ok(u64::MAX));
    }

    #[test]
    fn ext_sorts_by_encoded_bytes_and_refuses_critical_tags() {
        let ext = Ext {
            tags: vec![(256, vec![1]), (2, vec![]), (128, vec![2])],
        };
        let mut w = Writer::new();
        ext.encode(&mut w);
        let bytes = w.finish();
        assert_eq!(&bytes[..2], &[3, 2]);
        assert_eq!(&bytes[3..5], &[0x80, 0x01]);
        let back = Ext::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(back.tags.len(), 3);
        let critical = [1, 3, 0];
        let out = Ext::decode(&mut Reader::new(&critical));
        assert_eq!(out, Err(Error::Critical(3)));
        let disordered = [2, 4, 0, 2, 0];
        let out = Ext::decode(&mut Reader::new(&disordered));
        assert_eq!(out, Err(Error::Order));
    }

    #[test]
    fn counts_cannot_exceed_the_bytes_left() {
        assert_eq!(
            Reader::new(&[5, 1, 2]).count(),
            Err(Error::Truncated)
        );
        assert_eq!(Reader::new(&[2, 1, 2]).count(), Ok(2));
    }
}
