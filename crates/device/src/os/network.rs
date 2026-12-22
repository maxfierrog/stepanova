//! # Network Module
//!
//! The tablet's link to the outside: whether its radios are off, as in
//! airplane mode, and if not, whether Wi-Fi is connected; and airplane
//! mode itself, through the kernel's switch for each radio, which the
//! system's own network service follows.

use std::fs;
use std::path::Path;
use std::path::PathBuf;

use crate::os::log::say;

/* CONSTANTS */

/// Where the kernel lists network interfaces.
const NETS: &str = "/sys/class/net";
/// Where it lists the switches of radios.
const RADIOS: &str = "/sys/class/rfkill";
/// The kinds of radio airplane mode turns off; the one that reads a pen in
/// its holder is none.
const FLIES: [&str; 2] = ["wlan", "bluetooth"];

/* ENUMERATIONS */

/// The tablet's link to the outside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Link {
    /// The radios are off.
    Airplane,
    /// They are on, and Wi-Fi is not connected.
    #[default]
    Offline,
    /// Wi-Fi is connected.
    Online,
}

/* IMPLEMENTATIONS */

/// The link now.
pub(crate) fn link() -> Link {
    linked(Path::new(NETS), Path::new(RADIOS))
}

/// Turns the radios off for airplane mode, or on again.
pub(crate) fn fly(flies: bool) {
    switch(Path::new(RADIOS), flies);
}

/* Utilities for link */

fn linked(nets: &Path, radios: &Path) -> Link {
    let off = |dir: &PathBuf| read(dir, "soft").as_deref() == Some("1");
    let wlan = |dir: &PathBuf| read(dir, "type").as_deref() == Some("wlan");
    let mut switches = listed(radios)
        .into_iter()
        .filter(wlan)
        .peekable();
    if switches.peek().is_some() && switches.all(|dir| off(&dir)) {
        return Link::Airplane;
    }
    let up = listed(nets)
        .into_iter()
        .filter(|dir| dir.join("wireless").exists())
        .any(|dir| read(&dir, "operstate").as_deref() == Some("up"));
    match up {
        false => Link::Offline,
        true => Link::Online,
    }
}

fn switch(radios: &Path, flies: bool) {
    let value = if flies { "1" } else { "0" };
    listed(radios)
        .into_iter()
        .filter(|dir| {
            read(dir, "type").is_some_and(|kind| FLIES.contains(&kind.as_str()))
        })
        .filter_map(|dir| fs::write(dir.join("soft"), value).err())
        .for_each(|e| say(format_args!("stepanova: radio: {e}")));
}

fn listed(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .collect()
}

fn read(dir: &Path, name: &str) -> Option<String> {
    let text = fs::read_to_string(dir.join(name)).ok()?;
    Some(text.trim().to_owned())
}

#[cfg(test)]
mod test {
    use super::*;

    use std::env;
    use std::process;

    #[test]
    fn airplane_mode_turns_off_the_radios_and_no_other_switch() {
        let root = env::temp_dir().join(format!("radios-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let (nets, radios) = (root.join("net"), root.join("rfkill"));
        let file = |dir: &Path, name: &str, text: &str| {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join(name), text).unwrap();
        };
        let wlan = nets.join("wlan0");
        fs::create_dir_all(wlan.join("wireless")).unwrap();
        file(&wlan, "operstate", "up\n");
        file(&nets.join("usb0"), "operstate", "up\n");
        [("rfkill0", "nfc"), ("rfkill1", "wlan")]
            .into_iter()
            .for_each(|(name, kind)| {
                let dir = radios.join(name);
                file(&dir, "type", kind);
                file(&dir, "soft", "0\n");
            });
        assert_eq!(linked(&nets, &radios), Link::Online);
        switch(&radios, true);
        assert_eq!(
            linked(&nets, &radios),
            Link::Airplane,
            "though up yet"
        );
        let nfc = read(&radios.join("rfkill0"), "soft");
        assert_eq!(
            nfc.as_deref(),
            Some("0"),
            "the pen's holder still reads"
        );
        switch(&radios, false);
        file(&wlan, "operstate", "down\n");
        assert_eq!(linked(&nets, &radios), Link::Offline);
        let none = root.join("none");
        assert_eq!(
            linked(&none, &none),
            Link::Offline,
            "no radio at all"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
