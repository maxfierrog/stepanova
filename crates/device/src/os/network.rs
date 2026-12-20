//! # Network Module
//!
//! Whether the tablet's Wi-Fi link is up, from the kernel's network class.

use std::fs;

/* CONSTANTS */

const NETS: &str = "/sys/class/net";

/* IMPLEMENTATIONS */

/// Whether a wireless interface is up.
pub(crate) fn wifi() -> bool {
    let Ok(entries) = fs::read_dir(NETS) else {
        return false;
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .path()
                .join("wireless")
                .exists()
        })
        .any(|entry| {
            fs::read_to_string(entry.path().join("operstate"))
                .is_ok_and(|state| state.trim() == "up")
        })
}
