//! # Battery Module
//!
//! The tablet's battery, read from the kernel's power supply class: its
//! charge and whether it is charging. The pen's own batteries are listed
//! there too, without a type.

use std::fs;
use std::path::Path;
use std::path::PathBuf;

/* CONSTANTS */

const SUPPLIES: &str = "/sys/class/power_supply";

/* ENUMERATIONS */

/// What the battery is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Charge {
    Charging,
    Draining,
    Full,
}

/* IMPLEMENTATIONS */

/// The battery's charge in percent, if a battery reports one.
pub(crate) fn level() -> Option<u8> {
    let text = read(&supply()?.join("capacity"))?;
    text.parse::<u8>()
        .ok()
        .map(|level| level.min(100))
}

/// What the battery is doing, if a battery reports it.
pub(crate) fn charge() -> Option<Charge> {
    match read(&supply()?.join("status"))?.as_str() {
        "Charging" => Some(Charge::Charging),
        "Full" => Some(Charge::Full),
        _ => Some(Charge::Draining),
    }
}

/* Utilities for level */

fn supply() -> Option<PathBuf> {
    fs::read_dir(SUPPLIES)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .find(|path| read(&path.join("type")).as_deref() == Some("Battery"))
}

fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_owned())
}
