//! # Pairing Module
//!
//! How a device and a server come to trust each other over any network:
//! each proves to the other that it knows a code the person carried from
//! one to the other, and neither sends it. Both make a secret of the code
//! and of the certificate the server shows, so that a machine between
//! them, which must show a certificate of its own, is proved to under a
//! secret that is not the server's, and can pass neither for the server
//! nor for the device. All it could do with a proof is try every code
//! against it, which making the secret is slow to prevent: a code holds
//! minutes, and trying them all takes far longer.

use blake3::Hash as Digest;
use blake3::Hasher;
use blake3::keyed_hash;

use crate::hash::DeviceID;
use crate::hash::Hash;

/* CONSTANTS */

/// What a code is made of: letters that cannot be misread, which the
/// device's keyboard types without its digits.
pub const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ";
/// How many letters a code has.
pub const LENGTH: usize = 8;

/// What the secret's hash is for, apart from any other use of BLAKE3.
const CONTEXT: &str = "stepanova 2026-12-22 pairing secret";
/// How many times the secret is hashed over: a fraction of a second.
const ROUNDS: u32 = 1 << 18;
/// What a device's proof starts with.
const ASKS: u8 = 0;
/// What a server's proof starts with, so that neither passes for the
/// other's.
const GRANTS: u8 = 1;

/* API STRUCTURES */

/// What only a device and a server that know the same code, and see the
/// same certificate, have in common.
#[derive(Clone, Copy)]
pub struct Secret(Hash);

/* IMPLEMENTATIONS */

impl Secret {
    /// The secret of `code`, as typed (case, spaces and dashes do not
    /// count), with a server whose certificate's fingerprint is `key`.
    pub fn new(code: &str, key: Hash) -> Self {
        let letters: String = code
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|ch| ch.to_ascii_uppercase())
            .collect();
        let mut hasher = Hasher::new_derive_key(CONTEXT);
        hasher.update(key.bytes());
        hasher.update(letters.as_bytes());
        let first = Hash::new(*hasher.finalize().as_bytes());
        Self((0..ROUNDS).fold(first, |last, _| Hash::of(last.bytes())))
    }

    /// The secret a server kept as `raw`.
    pub fn kept(raw: Hash) -> Self {
        Self(raw)
    }

    /// Its raw bytes, for the server to keep while the code holds.
    pub fn raw(&self) -> Hash {
        self.0
    }

    /// What proves to the server that `device` knows the code.
    pub fn asks(&self, device: DeviceID) -> Hash {
        self.proof(ASKS, device, "")
    }

    /// What proves to `device` that whoever gave it `token` knows the code.
    pub fn grants(&self, device: DeviceID, token: &str) -> Hash {
        self.proof(GRANTS, device, token)
    }

    fn proof(&self, side: u8, device: DeviceID, token: &str) -> Hash {
        let said = [
            &[side],
            device.bytes().as_slice(),
            token.as_bytes(),
        ];
        Hash::new(*keyed_hash(self.0.bytes(), &said.concat()).as_bytes())
    }
}

/// Whether the proof `given` is the one `due`, told in the same time
/// wherever they differ.
pub fn proves(given: Hash, due: Hash) -> bool {
    Digest::from_bytes(*given.bytes()) == Digest::from_bytes(*due.bytes())
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_proof_holds_only_for_its_code_certificate_side_device_and_token() {
        let key = Hash::of(b"certificate");
        let (one, other) = (DeviceID::new([1; 16]), DeviceID::new([2; 16]));
        let secret = Secret::new("ABCDEFGH", key);
        let typed = Secret::new("abcd-efgh ", key);
        assert!(
            proves(typed.asks(one), secret.asks(one)),
            "as typed"
        );
        let kept = Secret::kept(secret.raw());
        assert!(
            proves(kept.asks(one), secret.asks(one)),
            "as kept"
        );
        let wrong = Secret::new("ABCDEFGJ", key);
        assert!(!proves(wrong.asks(one), secret.asks(one)));
        let between = Secret::new("ABCDEFGH", Hash::of(b"another"));
        assert!(
            !proves(between.asks(one), secret.asks(one)),
            "relayed"
        );
        assert!(!proves(secret.asks(other), secret.asks(one)));
        let granted = secret.grants(one, "token");
        assert!(!proves(granted, secret.grants(one, "nekot")));
        assert!(!proves(secret.grants(one, ""), secret.asks(one)));
    }
}
