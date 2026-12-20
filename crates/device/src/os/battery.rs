//! # Battery Module
//!
//! The charge of the tablet's battery, read from the kernel's power supply
//! class. The pen's own batteries are listed there too, without a type.

use std::fs;
use std::path::Path;

/* CONSTANTS */

const SUPPLIES: &str = "/sys/class/power_supply";

/* IMPLEMENTATIONS */

/// The battery's charge in percent, if a battery reports one.
pub(crate) fn level() -> Option<u8> {
    fs::read_dir(SUPPLIES)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .find(|path| read(&path.join("type")).as_deref() == Some("Battery"))
        .and_then(|path| read(&path.join("capacity")))
        .and_then(|text| text.parse::<u8>().ok())
        .map(|level| level.min(100))
}

/* Utilities for level */

fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_owned())
}
