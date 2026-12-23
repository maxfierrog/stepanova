//! # Battery Module
//!
//! The tablet's battery, read from the kernel's power supply class: its
//! charge, whether it is charging, and its health where the gauge reports
//! it. The pen's battery is listed there twice, as it last told the panel
//! while it wrote, and as the tablet's side reads it while it charges there.

use std::ffi::OsStr;
use std::path::Path;
use std::path::PathBuf;

use crate::os::sysfs::listed;
use crate::os::sysfs::number;
use crate::os::sysfs::read;

/* CONSTANTS */

const SUPPLIES: &str = "/sys/class/power_supply";
/// What the names of the pen's batteries hold.
const PEN: &str = "marker";
/// The kinds of supply that power the tablet; the pen has its own.
const CHARGERS: [&str; 2] = ["Mains", "USB"];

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

/// The pen's charge in percent, if it has told it.
pub(crate) fn pen() -> Option<u8> {
    marker(Path::new(SUPPLIES))
}

/// What the battery is doing, if a battery reports it.
pub(crate) fn charge() -> Option<Charge> {
    match read(&supply()?, "status")?.as_str() {
        "Charging" => Some(Charge::Charging),
        "Full" => Some(Charge::Full),
        _ => Some(Charge::Draining),
    }
}

/// Whether a charger powers the tablet, whether or not the battery takes
/// any of it: one that is full does not.
pub(crate) fn plugged() -> bool {
    powered(Path::new(SUPPLIES))
}

/// How much of its design capacity the battery still holds, in percent, if
/// the gauge reports both.
pub(crate) fn health() -> Option<u8> {
    let supply = supply()?;
    let full = number(&supply, "charge_full")? * 100;
    let design = number(&supply, "charge_full_design")?;
    Some(full.checked_div(design)?.min(100) as u8)
}

/* Utilities for level and plugged */

fn powered(supplies: &Path) -> bool {
    listed(supplies).iter().any(|dir| {
        let kind = read(dir, "type");
        kind.is_some_and(|kind| CHARGERS.contains(&kind.as_str()))
            && number(dir, "online") == Some(1)
    })
}

/// The charge of the pen among `supplies`: of the one that is there now, or
/// else as last told. One that never told says 0.
fn marker(supplies: &Path) -> Option<u8> {
    listed(supplies)
        .into_iter()
        .filter(|dir| {
            let name = dir
                .file_name()
                .and_then(OsStr::to_str);
            name.is_some_and(|name| name.contains(PEN))
        })
        .filter_map(|dir| {
            let level = number(&dir, "capacity").filter(|n| *n > 0)?;
            Some((number(&dir, "present") == Some(1), level))
        })
        .max_by_key(|(here, _)| *here)
        .map(|(_, level)| level.min(100) as u8)
}

fn supply() -> Option<PathBuf> {
    listed(SUPPLIES)
        .into_iter()
        .find(|dir| read(dir, "type").as_deref() == Some("Battery"))
}

#[cfg(test)]
mod test {
    use super::*;

    use std::fs;

    use tempfile::tempdir;

    #[test]
    fn the_pens_charge_is_the_one_it_told_last_or_tells_now() {
        let root = tempdir().unwrap();
        let tell = |name: &str, capacity: &str, present: &str| {
            let dir = root.path().join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("capacity"), capacity).unwrap();
            fs::write(dir.join("present"), present).unwrap();
        };
        tell("battery", "82\n", "1\n");
        assert_eq!(marker(root.path()), None, "the tablet's own");
        tell("nfc-marker-battery", "0\n", "0\n");
        tell("elants-marker-battery", "0\n", "0\n");
        assert_eq!(marker(root.path()), None, "never told");
        tell("elants-marker-battery", "95\n", "0\n");
        assert_eq!(marker(root.path()), Some(95), "as last told");
        tell("nfc-marker-battery", "97\n", "1\n");
        assert_eq!(marker(root.path()), Some(97), "as it charges");
    }

    #[test]
    fn a_full_battery_on_its_charger_is_still_plugged_in() {
        let root = tempdir().unwrap();
        let supply = |name: &str, facts: [(&str, &str); 2]| {
            let dir = root.path().join(name);
            fs::create_dir_all(&dir).unwrap();
            facts
                .into_iter()
                .for_each(|(fact, says)| {
                    fs::write(dir.join(fact), says).unwrap();
                });
        };
        let full = ("status", "Not charging\n");
        supply("battery", [("type", "Battery\n"), full]);
        supply("pen", [("type", "Wireless\n"), ("online", "1\n")]);
        assert!(
            !powered(root.path()),
            "the pen's charge is not its own"
        );
        supply("charger", [("type", "USB\n"), ("online", "1\n")]);
        assert!(powered(root.path()));
        supply("charger", [("type", "USB\n"), ("online", "0\n")]);
        assert!(!powered(root.path()));
    }
}
