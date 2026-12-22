//! # Random Module
//!
//! Fresh identities, from the kernel's random source, or from the clock in
//! the unlikely case that it cannot be read.

use std::array;

use stepanova_core::hash::DocID;
use stepanova_core::objects::random;

use crate::os::clock::stamp;

/* IMPLEMENTATIONS */

/// A fresh document identity.
pub(crate) fn fresh() -> DocID {
    DocID::new(bytes())
}

/// `N` random bytes.
pub(crate) fn bytes<const N: usize>() -> [u8; N] {
    let seed = stamp().0.to_le_bytes();
    random().unwrap_or_else(|_| array::from_fn(|n| seed[n % 8]))
}
