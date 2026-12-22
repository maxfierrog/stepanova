//! # Sysfs Module
//!
//! What the kernel says of the tablet's devices: a folder for each device of
//! a kind, and in it a file for each fact.

use std::fs;
use std::path::Path;
use std::path::PathBuf;

/* IMPLEMENTATIONS */

/// The folders of the devices listed in `dir`, by name.
pub(crate) fn listed(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect();
    dirs.sort();
    dirs
}

/// What the file `name` in `dir` says, if it can be read.
pub(crate) fn read(dir: &Path, name: &str) -> Option<String> {
    let text = fs::read_to_string(dir.join(name)).ok()?;
    Some(text.trim().to_owned())
}

/// The number the file `name` in `dir` says, if it does.
pub(crate) fn number(dir: &Path, name: &str) -> Option<u64> {
    read(dir, name)?.parse().ok()
}
