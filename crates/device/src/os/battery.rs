//! # Battery Module
//!
//! The tablet's battery, read from the kernel's power supply class: its
//! charge, whether it is charging, and its health where the gauge reports
//! it. The pen's own batteries are listed there too, without a type.

use std::path::PathBuf;

use crate::os::sysfs::listed;
use crate::os::sysfs::number;
use crate::os::sysfs::read;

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
    Some(number(&supply()?, "capacity")?.min(100) as u8)
}

/// What the battery is doing, if a battery reports it.
pub(crate) fn charge() -> Option<Charge> {
    match read(&supply()?, "status")?.as_str() {
        "Charging" => Some(Charge::Charging),
        "Full" => Some(Charge::Full),
        _ => Some(Charge::Draining),
    }
}

/// How much of its design capacity the battery still holds, in percent, if
/// the gauge reports both.
pub(crate) fn health() -> Option<u8> {
    let supply = supply()?;
    let full = number(&supply, "charge_full")? * 100;
    let design = number(&supply, "charge_full_design")?;
    Some(full.checked_div(design)?.min(100) as u8)
}

/* Utilities for level */

fn supply() -> Option<PathBuf> {
    listed(SUPPLIES)
        .into_iter()
        .find(|dir| read(dir, "type").as_deref() == Some("Battery"))
}
