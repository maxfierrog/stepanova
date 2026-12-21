//! # Random Module
//!
//! Fresh identities, from the kernel's random source, or from the clock in
//! the unlikely case that it cannot be read.

use std::fs::File;
use std::io::Read;

use stepanova_core::hash::DocID;

use crate::os::clock::stamp;

/* CONSTANTS */

const SOURCE: &str = "/dev/urandom";

/* IMPLEMENTATIONS */

/// A fresh document identity.
pub(crate) fn fresh() -> DocID {
    DocID::new(bytes())
}

/// `N` random bytes.
pub(crate) fn bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    let read = File::open(SOURCE).and_then(|mut f| f.read_exact(&mut bytes));
    if read.is_err() {
        let seed = stamp().0.to_le_bytes();
        bytes
            .iter_mut()
            .zip(seed.iter().cycle())
            .for_each(|(b, s)| *b = *s);
    }
    bytes
}
