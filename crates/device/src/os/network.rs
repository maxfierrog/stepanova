//! # Network Module
//!
//! The tablet's link to the outside: whether its radios are off, as in
//! airplane mode, and if not, whether Wi-Fi is connected; and airplane
//! mode itself, through the kernel's switch for each kind of radio, which
//! the system's own network service follows, and which holds for a radio
//! taken out and brought back too, as the tablet does with Wi-Fi each time
//! it sleeps.

use std::fs::OpenOptions;
use std::io;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

use crate::os::log::say;
use crate::os::sysfs::listed;
use crate::os::sysfs::read;

/* CONSTANTS */

/// Where the kernel lists network interfaces.
const NETS: &str = "/sys/class/net";
/// Where it lists the switches of radios, and where it is told to switch.
const RADIOS: &str = "/sys/class/rfkill";
const SWITCH: &str = "/dev/rfkill";
/// The kinds of radio airplane mode turns off, Wi-Fi and Bluetooth, as the
/// kernel numbers them; the one that reads a pen in its holder is none.
const FLIES: [u8; 2] = [1, 2];
/// What the kernel calls switching all radios of a kind, now and from now on.
const ALL: u8 = 3;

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
    if let Err(e) = switch(Path::new(SWITCH), flies) {
        say!("radio: {e}");
    }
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

/// Tells the kernel at `switch` to turn off each kind of radio that `flies`
/// has off, or on again, in one write each.
fn switch(switch: &Path, flies: bool) -> io::Result<()> {
    let mut switch = OpenOptions::new()
        .write(true)
        .open(switch)?;
    FLIES
        .into_iter()
        .try_for_each(|kind| {
            switch.write_all(&[0, 0, 0, 0, kind, ALL, u8::from(flies), 0])
        })
}

#[cfg(test)]
mod test {
    use super::*;

    use std::fs;

    use tempfile::tempdir;

    #[test]
    fn airplane_mode_turns_off_wifi_and_bluetooth_from_then_on() {
        let root = tempdir().unwrap();
        let told = root.path().join("rfkill");
        fs::write(&told, "").unwrap();
        switch(&told, true).unwrap();
        let off = [[0, 0, 0, 0, 1, 3, 1, 0], [0, 0, 0, 0, 2, 3, 1, 0]];
        assert_eq!(fs::read(&told).unwrap(), off.concat());
        switch(&told, false).unwrap();
        let on = [[0, 0, 0, 0, 1, 3, 0, 0], [0, 0, 0, 0, 2, 3, 0, 0]];
        assert_eq!(fs::read(&told).unwrap(), on.concat());
        assert!(switch(&root.path().join("none"), true).is_err());
    }

    #[test]
    fn the_link_is_told_by_the_radios_and_no_other_switch() {
        let root = tempdir().unwrap();
        let (nets, radios) = (
            root.path().join("net"),
            root.path().join("rfkill"),
        );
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
        file(&radios.join("rfkill0"), "soft", "1\n");
        assert_eq!(
            linked(&nets, &radios),
            Link::Online,
            "the pen's holder is no radio"
        );
        file(&radios.join("rfkill1"), "soft", "1\n");
        assert_eq!(
            linked(&nets, &radios),
            Link::Airplane,
            "though up yet"
        );
        file(&radios.join("rfkill1"), "soft", "0\n");
        file(&wlan, "operstate", "down\n");
        assert_eq!(linked(&nets, &radios), Link::Offline);
        let none = root.path().join("none");
        assert_eq!(
            linked(&none, &none),
            Link::Offline,
            "no radio at all"
        );
    }
}
