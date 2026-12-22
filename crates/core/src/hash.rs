//! # Hash Module
//!
//! Names and identities: BLAKE3 hashes, which name every stored object by its
//! bytes, and the random identifiers of documents and devices.

use std::fmt;

/* API STRUCTURES */

/// A BLAKE3 hash: the name of an object, derived from its bytes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hash([u8; 32]);

/// A document's identity: random bytes assigned when it is created.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocID([u8; 16]);

/// A device's identity: random bytes assigned once per installation.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeviceID([u8; 16]);

/* IMPLEMENTATIONS */

impl Hash {
    /// The hash of `bytes`.
    pub fn of(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }

    /// The hash with these raw bytes.
    pub fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Its first eight bytes, as four groups of four hex digits: enough
    /// for a person to tell two apart, as when comparing a server's key
    /// as two screens show it.
    pub fn fingerprint(&self) -> String {
        self.0
            .chunks(2)
            .take(4)
            .map(|pair| format!("{:02x}{:02x}", pair[0], pair[1]))
            .collect::<Vec<String>>()
            .join(" ")
    }

    /// Parses 64 lowercase hex digits.
    pub fn parse(text: &str) -> Option<Self> {
        unhex(text)?
            .try_into()
            .ok()
            .map(Self)
    }
}

impl DocID {
    /// The identity with these raw bytes.
    pub const fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    pub fn bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// Parses 32 lowercase hex digits.
    pub fn parse(text: &str) -> Option<Self> {
        unhex(text)?
            .try_into()
            .ok()
            .map(Self)
    }
}

impl DeviceID {
    /// The identity with these raw bytes.
    pub const fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    pub fn bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Display for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex(&self.0))
    }
}

impl fmt::Debug for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Hash({self})")
    }
}

impl fmt::Display for DocID {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex(&self.0))
    }
}

impl fmt::Debug for DocID {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DocID({self})")
    }
}

impl fmt::Debug for DeviceID {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceID({})", hex(&self.0))
    }
}

/* Utilities for Hash */

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digits = text.as_bytes();
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    digits
        .chunks(2)
        .map(|pair| {
            let high = (pair[0] as char).to_digit(16)?;
            let low = (pair[1] as char).to_digit(16)?;
            let lower = pair
                .iter()
                .all(|c| !c.is_ascii_uppercase());
            lower.then_some((high * 16 + low) as u8)
        })
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn hashes_are_blake3_and_round_trip_through_hex() {
        let hash = Hash::of(b"");
        let text = hash.to_string();
        assert!(text.starts_with("af1349b9f5f9a1a6"));
        assert_eq!(Hash::parse(&text), Some(hash));
        assert_eq!(Hash::parse(&text.to_uppercase()), None);
        assert_eq!(Hash::parse("abc"), None);
    }

    #[test]
    fn doc_ids_round_trip_through_hex() {
        let id = DocID::new([7; 16]);
        assert_eq!(DocID::parse(&id.to_string()), Some(id));
    }
}
