//! # Light Module
//!
//! The front light, through the kernel's backlight class: a brightness from
//! zero to the device's maximum. Which backlight the Paper Pro exposes, and
//! how its boost works, is still to be confirmed on hardware; a device
//! without a backlight simply stays dark.

use std::fs;
use std::path::Path;
use std::path::PathBuf;

use crate::os::log::say;

/* CONSTANTS */

const LIGHTS: &str = "/sys/class/backlight";

/* IMPLEMENTATIONS */

/// The current brightness as a fraction of the maximum, if there is a light.
pub(crate) fn level() -> Option<f32> {
    let dir = light()?;
    let max = read(&dir, "max_brightness")?;
    let now = read(&dir, "brightness")?;
    Some(now as f32 / max.max(1) as f32)
}

/// Sets the brightness to `fraction` of the maximum, if there is a light.
pub(crate) fn set(fraction: f32) {
    let Some(dir) = light() else {
        return;
    };
    let Some(max) = read(&dir, "max_brightness") else {
        return;
    };
    let value = (fraction.clamp(0.0, 1.0) * max as f32).round() as u32;
    if let Err(e) = fs::write(dir.join("brightness"), value.to_string()) {
        say(format_args!("stepanova: light: {e}"));
    }
}

/* Utilities for set */

fn light() -> Option<PathBuf> {
    let mut lights: Vec<PathBuf> = fs::read_dir(LIGHTS)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .collect();
    lights.sort();
    lights.into_iter().next()
}

fn read(dir: &Path, name: &str) -> Option<u32> {
    fs::read_to_string(dir.join(name))
        .ok()?
        .trim()
        .parse()
        .ok()
}
