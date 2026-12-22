//! # Power Module
//!
//! What systemd does for Stepanova: it suspends, restarts and powers off
//! the tablet, and stops and starts the stock UI.

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;

use std::process::Command;

/* IMPLEMENTATIONS */

/// Has systemd do what `words` say, such as `reboot`, waiting until it is
/// done.
pub(crate) fn systemctl(words: &str) -> Result<()> {
    let status = Command::new("systemctl")
        .args(words.split(' '))
        .status()
        .with_context(|| format!("Failed to run systemctl {words}."))?;
    if !status.success() {
        bail!("systemctl {words} exited with {status}.");
    }
    Ok(())
}
