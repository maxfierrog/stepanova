//! # Battery Module
//!
//! The tablet's battery, read from the kernel's power supply class: its
//! charge, whether it is charging, and its health where the gauge reports
//! it. The pen's own batteries are listed there too, without a type.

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

/// How much of its design capacity the battery still holds, in percent, if
/// the gauge reports both.
pub(crate) fn health() -> Option<u8> {
    let supply = supply()?;
    let number = |name| {
        read(&supply.join(name))?
            .parse::<u64>()
            .ok()
    };
    let (full, design) = (
        number("charge_full")?,
        number("charge_full_design")?,
    );
    let percent = (full * 100).checked_div(design)?;
    u8::try_from(percent.min(100)).ok()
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
