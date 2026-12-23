//! # Hash Module
//!
//! Names and identities: BLAKE3 hashes, which name every stored object by its
//! bytes, and the random identifiers of documents, devices and news.

use std::fmt;

/* API STRUCTURES */

/// A name of `len` raw bytes, read and shown as lowercase hex digits.
macro_rules! named {
    ($($(#[$doc:meta])+ $name:ident($len:literal);)+) => {$(
        $(#[$doc])+
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; $len]);

        impl $name {
            /// The one with these raw bytes.
            pub const fn new(bytes: [u8; $len]) -> Self {
                Self(bytes)
            }

            /// The raw bytes.
            pub fn bytes(&self) -> &[u8; $len] {
                &self.0
            }

            /// Parses its hex digits, all of them, in lower case.
            pub fn parse(text: &str) -> Option<Self> {
                let bytes = (0..text.len())
                    .step_by(2)
                    .map(|at| {
                        let pair = text.get(at..at + 2)?;
                        u8::from_str_radix(pair, 16).ok()
                    })
                    .collect::<Option<Vec<u8>>>()?;
                let parsed = Self(bytes.try_into().ok()?);
                (parsed.to_string() == text).then_some(parsed)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0
                    .iter()
                    .try_for_each(|byte| write!(f, "{byte:02x}"))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }
    )+};
}

named! {
    /// A BLAKE3 hash: the name of an object, derived from its bytes.
    Hash(32);
    /// A document's identity: random bytes assigned when it is created.
    DocID(16);
    /// A device's identity: random bytes assigned once per installation.
    DeviceID(16);
    /// An item of a server's news: random bytes given as it is written, so
    /// that no other server has it, nor the same one put back to a time
    /// before it.
    NewsID(16);
}

/* IMPLEMENTATIONS */

impl Hash {
    /// The hash of `bytes`.
    pub fn of(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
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
