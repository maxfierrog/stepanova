//! # Power Module
//!
//! Restarting and powering off the tablet through systemd, once Stepanova
//! has given the screen back.

use std::io;
use std::process::Command;

/* IMPLEMENTATIONS */

/// Restarts the tablet.
pub(crate) fn restart() -> io::Result<()> {
    systemctl("reboot")
}

/// Powers the tablet off.
pub(crate) fn shutdown() -> io::Result<()> {
    systemctl("poweroff")
}

fn systemctl(verb: &str) -> io::Result<()> {
    Command::new("systemctl")
        .arg(verb)
        .status()
        .map(drop)
}
