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

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::mem;
use std::sync::Arc;

use crate::hash::DeviceID;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::hash::NewsID;

/* CONSTANTS */

/// Bumped by every change to any encoder, and by every new reference an
/// older build would not keep, so stores can tell old bytes and older
/// builds refuse what they would misread. `docs/format.md` lists what each
/// adds.
pub const REVISION: u32 = 32;

const CRITICAL: u16 = 1;
/// How much memory the lists of what is read may take: this much, and as many
/// bytes for each it is read from.
const ROOM: usize = 32 << 20;
const SWELL: usize = 16;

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
    /// A document's library entry, as a version of it holds it.
    Card = 9,
    /// What is in a file that documents leave a library in.
    Bundle = 10,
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
    /// How much memory the lists it is yet to read may take.
    room: usize,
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

/// The encoding of a structure, as `record!(Name { fields })`: its fields in
/// the order given; then, if `ext` follows, a map with no defined tags. The
/// order is the format, as `docs/format.md` has it: it is never sorted.
#[macro_export]
macro_rules! record {
    ($name:ident { $($field:ident),+ } $($ext:ident)?) => {
        impl $crate::codec::Encode for $name {
            fn encode(&self, w: &mut $crate::codec::Writer) {
                $(w.put(&self.$field);)+
                $(w.$ext();)?
            }
        }

        impl $crate::codec::Decode for $name {
            fn decode(
                r: &mut $crate::codec::Reader<'_>,
            ) -> $crate::codec::Result<Self> {
                $(let $field = r.get()?;)+
                $(r.$ext()?;)?
                Ok($name { $($field),+ })
            }
        }
    };
}

/// The encoding of an enumeration, as `tagged!(Name { tag => Variant })`:
/// the variant's tag, then what it holds in the order given; then, if `ext`
/// follows, a map with no defined tags. Any other tag is refused. The tags,
/// and the order of what a variant holds, are the format: they never change.
/// Variants added since it froze follow, as `(framed, known) { Variant }`:
/// `framed` puts each in the variant that frames it, and `known` takes it
/// out again.
macro_rules! tagged {
    ($name:ident { $($tag:literal => $variant:ident
        $(($($value:ident),+))? $({ $($field:ident),+ })?),+ $(,)?
    } $(($framed:ident, $known:ident) { $($late:ident),+ })?
        $($ext:ident)?) => {
        impl $crate::codec::Encode for $name {
            fn encode(&self, w: &mut $crate::codec::Writer) {
                match self {
                    $($name::$variant $(($($value),+))?
                        $({ $($field),+ })? => {
                        w.uint($tag);
                        $($(w.put($value);)+)?
                        $($(w.put($field);)+)?
                    })+
                    $($($name::$late(..) => {
                        return w.put(&self.$framed());
                    })+)?
                }
                $(w.$ext();)?
            }
        }

        impl $crate::codec::Decode for $name {
            fn decode(
                r: &mut $crate::codec::Reader<'_>,
            ) -> $crate::codec::Result<Self> {
                let value = match r.uint()? {
                    $($tag => {
                        $($(let $value = r.get()?;)+)?
                        $($(let $field = r.get()?;)+)?
                        $name::$variant $(($($value),+))?
                            $({ $($field),+ })?
                    })+
                    _ => return Err($crate::codec::Error::Range),
                };
                $(r.$ext()?;)?
                $(let value = $name::$known(value)?;)?
                Ok(value)
            }
        }
    };
}

pub use record;
pub(crate) use tagged;

/// The bytes of `value` alone.
pub fn bytes<T: Encode + ?Sized>(value: &T) -> Vec<u8> {
    let mut w = Writer::new();
    w.put(value);
    w.finish()
}

/// The value `bytes` hold, and nothing more.
pub fn whole<T: Decode>(bytes: &[u8]) -> Result<T> {
    let mut r = Reader::new(bytes);
    let value = r.get()?;
    r.end()?;
    Ok(value)
}

/// Whether one of the kinds of `T` is tagged `tag`.
pub fn knows<T: Decode>(tag: u64) -> bool {
    !matches!(whole::<T>(&bytes(&tag)), Err(Error::Range))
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
    let found: u8 = r.small()?;
    if found != T::KIND as u8 {
        let expected = T::KIND as u8;
        return Err(Error::Kind { expected, found });
    }
    let schema = r.small()?;
    if schema != T::SCHEMA {
        return Err(Error::Schema(schema));
    }
    let value = T::decode(&mut r)?;
    r.end()?;
    Ok(value)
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

    /// A map with no tags, as ends a record that defines none.
    pub fn ext(&mut self) {
        self.put(&Ext::default());
    }

    /// Any encodable value.
    pub fn put<T: Encode + ?Sized>(&mut self, value: &T) {
        value.encode(self);
    }
}

impl<'a> Reader<'a> {
    /// A reader over `bytes`.
    pub fn new(bytes: &'a [u8]) -> Self {
        let room = ROOM + bytes.len().saturating_mul(SWELL);
        Self { bytes, room }
    }

    /// What `read` makes of `bytes`, which were read here: its lists take of
    /// the same room.
    pub fn within<T>(
        &mut self,
        bytes: &[u8],
        read: impl FnOnce(&mut Reader<'_>) -> T,
    ) -> T {
        let room = self.room;
        let mut r = Reader { bytes, room };
        let value = read(&mut r);
        self.room = r.room;
        value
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

    /// An unsigned varint that fits in a `T`.
    pub fn small<T: TryFrom<u64>>(&mut self) -> Result<T> {
        T::try_from(self.uint()?).map_err(|_| Error::Range)
    }

    /// A zigzagged signed varint.
    pub fn int(&mut self) -> Result<i64> {
        let raw = self.uint()?;
        Ok((raw >> 1) as i64 ^ -((raw & 1) as i64))
    }

    /// A count of items, at most the number of bytes left.
    pub fn count(&mut self) -> Result<usize> {
        let count = self.small()?;
        match count <= self.bytes.len() {
            true => Ok(count),
            false => Err(Error::Truncated),
        }
    }

    /// A list: its count, then each item as `item` reads it. One of more
    /// items than there is room for is refused before any is read: an item
    /// of a byte may take a hundred.
    pub fn list<T>(
        &mut self,
        mut item: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let count = self.count()?;
        self.room = count
            .checked_mul(size_of::<T>())
            .and_then(|takes| self.room.checked_sub(takes))
            .ok_or(Error::Range)?;
        (0..count)
            .map(|_| item(self))
            .collect()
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
        Ok(Hash::new(self.array()?))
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

    /// Exactly `N` raw bytes.
    pub fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let raw = self.raw(N)?;
        raw.try_into()
            .map_err(|_| Error::Truncated)
    }

    /// A map whose tags are dropped, as ends a record that defines none.
    pub fn ext(&mut self) -> Result<()> {
        self.get::<Ext>().map(drop)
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

    /// Takes out what tag `tag` holds: nothing, the tag kept, if it is not
    /// there or does not read.
    pub fn take<T: Decode>(&mut self, tag: u16) -> Option<T> {
        let read = whole(self.get(tag)?);
        self.tags
            .retain(|(t, _)| *t != tag || read.is_err());
        read.ok()
    }

    /// As [`Ext::take`], of a value a newer build may append to: what
    /// follows is passed over, and is not written again.
    pub fn start<T: Decode>(&mut self, tag: u16) -> Option<T> {
        let read = Reader::new(self.get(tag)?).get();
        self.tags
            .retain(|(t, _)| *t != tag || read.is_err());
        read.ok()
    }

    /// As [`Ext::take`], the default if nothing: one written as such, which
    /// none is, counts as unread.
    pub fn pull<T: Decode + Default + PartialEq>(&mut self, tag: u16) -> T {
        let before = self.clone();
        let value = self.take(tag).unwrap_or_default();
        if value == T::default() {
            *self = before;
        }
        value
    }

    /// Takes out tag `tag`: whether it was there, whatever it holds.
    pub fn flag(&mut self, tag: u16) -> bool {
        self.start::<()>(tag).is_some()
    }

    /// Takes out tag `tag`: the text it holds, without its length.
    pub fn text(&mut self, tag: u16) -> String {
        let text = self
            .get(tag)
            .map(String::from_utf8_lossy);
        let text = text.map_or(String::new(), Cow::into_owned);
        self.tags
            .retain(|(t, _)| *t != tag);
        text
    }

    /// The extension with `text`, without its length, under tag `tag`, unless
    /// it is empty.
    pub fn said(self, tag: u16, text: &str) -> Self {
        match text.is_empty() {
            false => self.with(tag, text.into()),
            true => self,
        }
    }

    /// The extension with `value` under tag `tag`, if there is one.
    pub fn some<T: Encode>(self, tag: u16, value: Option<&T>) -> Self {
        match value {
            Some(value) => self.with(tag, bytes(value)),
            None => self,
        }
    }

    /// The extension with `value` under tag `tag`, unless it is the default.
    pub fn own<T: Encode + Default + PartialEq>(
        self,
        tag: u16,
        value: &T,
    ) -> Self {
        self.some(tag, Some(value).filter(|v| **v != T::default()))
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
                let tag: u16 = r.small()?;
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

impl Encode for bool {
    fn encode(&self, w: &mut Writer) {
        w.bool(*self);
    }
}

impl Decode for bool {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        r.bool()
    }
}

/// Nothing, as a tag that only marks holds.
impl Encode for () {
    fn encode(&self, _: &mut Writer) {}
}

impl Decode for () {
    fn decode(_: &mut Reader<'_>) -> Result<Self> {
        Ok(())
    }
}

/// Bytes as many as the type says, without a length.
impl<const N: usize> Encode for [u8; N] {
    fn encode(&self, w: &mut Writer) {
        w.raw(self);
    }
}

impl<const N: usize> Decode for [u8; N] {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        r.array()
    }
}

/// Numbers, as varints. Not bytes: a list of them is [`Writer::bytes`].
macro_rules! numbers {
    ($($number:ident)+) => {$(
        impl Encode for $number {
            fn encode(&self, w: &mut Writer) {
                w.uint(u64::from(*self));
            }
        }

        impl Decode for $number {
            fn decode(r: &mut Reader<'_>) -> Result<Self> {
                r.small()
            }
        }
    )+};
}

numbers!(u16 u32 u64);

/// Values written by the names a type has for its raw bytes.
macro_rules! raws {
    ($($name:ident)+) => {$(
        impl Encode for $name {
            fn encode(&self, w: &mut Writer) {
                w.raw(self.bytes());
            }
        }

        impl Decode for $name {
            fn decode(r: &mut Reader<'_>) -> Result<Self> {
                Ok($name::new(r.array()?))
            }
        }
    )+};
}

raws!(Hash DocID NewsID DeviceID);

/// Values written as what they hold.
macro_rules! held {
    ($($name:ident)+) => {$(
        impl<T: Encode> Encode for $name<T> {
            fn encode(&self, w: &mut Writer) {
                w.put(self.as_ref());
            }
        }

        impl<T: Decode> Decode for $name<T> {
            fn decode(r: &mut Reader<'_>) -> Result<Self> {
                Ok($name::new(r.get()?))
            }
        }
    )+};
}

held!(Box Arc);

impl Encode for String {
    fn encode(&self, w: &mut Writer) {
        w.str(self);
    }
}

impl Decode for String {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        r.str()
    }
}

impl Encode for Vec<u8> {
    fn encode(&self, w: &mut Writer) {
        w.bytes(self);
    }
}

impl Decode for Vec<u8> {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(r.bytes()?.to_vec())
    }
}

/// A list: its count, then each item.
impl<T: Encode> Encode for [T] {
    fn encode(&self, w: &mut Writer) {
        w.uint(self.len() as u64);
        self.iter()
            .for_each(|item| w.put(item));
    }
}

impl<T: Encode> Encode for Vec<T> {
    fn encode(&self, w: &mut Writer) {
        w.put(self.as_slice());
    }
}

impl<T: Decode> Decode for Vec<T> {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        r.list(Reader::get)
    }
}

/// Whether there is a value, then the value if so.
impl<T: Encode> Encode for Option<T> {
    fn encode(&self, w: &mut Writer) {
        w.bool(self.is_some());
        self.iter()
            .for_each(|value| w.put(value));
    }
}

impl<T: Decode> Decode for Option<T> {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        r.bool()?
            .then(|| r.get())
            .transpose()
    }
}

/// Whether there is a byte, then the byte if so.
impl Encode for Option<u8> {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.map(u16::from));
    }
}

impl Decode for Option<u8> {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        r.bool()?
            .then(|| r.small())
            .transpose()
    }
}

/// A map: the list of its keys, in their order, each with what it has.
impl<K: Encode, V: Encode> Encode for BTreeMap<K, V> {
    fn encode(&self, w: &mut Writer) {
        w.uint(self.len() as u64);
        self.iter()
            .for_each(|(key, value)| {
                w.put(key);
                w.put(value);
            });
    }
}

impl<K: Decode + Ord, V: Decode> Decode for BTreeMap<K, V> {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let pairs: Vec<(K, V)> = r.get()?;
        match pairs.is_sorted_by(|a, b| a.0 < b.0) {
            true => Ok(pairs.into_iter().collect()),
            false => Err(Error::Order),
        }
    }
}

impl<A: Encode, B: Encode> Encode for (A, B) {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.0);
        w.put(&self.1);
    }
}

impl<A: Decode, B: Decode> Decode for (A, B) {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok((r.get()?, r.get()?))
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
        let twice = [2, 2, 0, 2, 0];
        let out = Ext::decode(&mut Reader::new(&twice));
        assert_eq!(out, Err(Error::Order));
    }

    #[test]
    fn a_truth_is_one_byte_of_two() {
        let read = |byte| Reader::new(&[byte]).bool();
        assert_eq!(read(0), Ok(false));
        assert_eq!(read(1), Ok(true));
        assert_eq!(read(2), Err(Error::Range));
    }

    #[test]
    fn counts_cannot_exceed_the_bytes_left() {
        assert_eq!(
            Reader::new(&[5, 1, 2]).count(),
            Err(Error::Truncated)
        );
        assert_eq!(Reader::new(&[2, 1, 2]).count(), Ok(2));
    }

    #[test]
    fn a_list_takes_no_more_room_than_there_is_shared_or_not() {
        const WIDE: usize = 1 << 16;
        let wide = |r: &mut Reader<'_>| r.list(|r| r.byte().map(|n| [n; WIDE]));
        let within = |r: &mut Reader<'_>| {
            r.within(&[1, 7], wide)
                .map(|read| read.len())
        };
        let mut r = Reader::new(&[]);
        assert!((0..ROOM / WIDE).all(|_| within(&mut r) == Ok(1)));
        assert_eq!(
            within(&mut r),
            Err(Error::Range),
            "all of it is taken"
        );
    }
}
