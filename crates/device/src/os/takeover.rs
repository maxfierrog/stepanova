//! # Takeover Module
//!
//! Exclusive ownership of the panel. A [`Takeover`] stops the stock UI
//! (`xochitl`) and holds a wake lock so the device cannot autosuspend while it
//! is down; dropping the takeover restores both. The stock UI must always come
//! back, because it is what unlocks the encrypted disk after a reboot, so a
//! detached watchdog also restores it however this process ends. The watchdog
//! blocks reading a pipe whose write end only this process holds: the kernel
//! closes it on any exit, including `SIGKILL` and aborts, so nothing polls.
//! While the screen is locked, a file says so, and the tablet is restarted
//! instead of the stock UI: it would start unlocked, whoever holds the
//! tablet, where a restart asks for its own passcode.
//! That makes ending the process outright a safe last resort: once an exit
//! is asked for, [`bound`] ends the process if it is still running a few
//! seconds later, so a stalled thread can never keep the panel. It ends it
//! with `_exit`, which runs no destructors that could hang.

use anyhow::Context;
use anyhow::Error;
use anyhow::Result;
use anyhow::bail;
use libc::_exit;
use libc::F_GETFL;
use libc::F_SETFL;
use libc::O_NONBLOCK;
use libc::STDERR_FILENO;
use libc::fcntl;
use libc::write;
use signal_hook::consts::SIGHUP;
use signal_hook::consts::SIGINT;
use signal_hook::consts::SIGTERM;
use signal_hook::flag;

use std::fs;
use std::io::ErrorKind;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::ChildStdin;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use crate::os::log::say;
use crate::os::power;

/* CONSTANTS */

const LOCKFILES: [&str; 2] = ["/tmp/epframebuffer.lock", "/tmp/epd.lock"];
const UNLOCK: &str = "/sys/power/wake_unlock";
const LOCK: &str = "/sys/power/wake_lock";
const NAME: &str = "stepanova";
/// The file there is while the screen is locked, gone with a restart.
const SEAL: &str = "/run/stepanova.locked";

/* API STRUCTURES */

/// Takeover of the panel, released on drop.
pub(crate) struct Takeover {
    stop: Arc<AtomicBool>,
    _pipe: ChildStdin,
}

/* IMPLEMENTATIONS */

impl Takeover {
    /// Stops the stock UI and starts watching for termination signals.
    pub(crate) fn begin() -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        [SIGTERM, SIGINT, SIGHUP]
            .into_iter()
            .try_for_each(|s| flag::register(s, stop.clone()).map(drop))
            .context("Failed to register signal handlers.")?;
        let _ = fs::write(LOCK, NAME);
        let pipe = watchdog().context("Failed to start the watchdog.")?;
        if let Err(e) = systemctl("stop") {
            say(format_args!("stepanova: {e:#}"));
        }
        LOCKFILES
            .iter()
            .for_each(|f| drop(fs::remove_file(f)));
        Ok(Self { _pipe: pipe, stop })
    }

    /// Whether a termination signal has been received.
    pub(crate) fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

impl Drop for Takeover {
    fn drop(&mut self) {
        let back = match Path::new(SEAL).exists() {
            true => power::restart().map_err(Error::from),
            false => systemctl("start"),
        };
        if let Err(e) = back {
            say(format_args!("stepanova: {e:#}"));
        }
        let _ = fs::write(UNLOCK, NAME);
    }
}

/// Says whether the screen is locked, for whatever ends the takeover.
pub(crate) fn seal(locked: bool) {
    let sealed = match locked {
        false => fs::remove_file(SEAL),
        true => fs::write(SEAL, ""),
    };
    if let Err(e) = sealed.or_else(|e| match e.kind() {
        ErrorKind::NotFound => Ok(()),
        _ => Err(e),
    }) {
        say(format_args!("stepanova: lock: {e}"));
    }
}

/// Ends the process if it is still running `after` from now; the watchdog
/// then restores the stock UI. Data is safe: edits reach the journal before
/// any checkpoint, and checkpoints replace files atomically. Its last log
/// line goes straight to the file, without waiting and without the lock
/// other writers may hold, so a stalled terminal cannot hold it.
pub(crate) fn bound(after: Duration) {
    thread::spawn(move || {
        thread::sleep(after);
        let line = format!(
            "stepanova: still running {after:?} after exit; ending now\n"
        );
        unsafe {
            let flags = fcntl(STDERR_FILENO, F_GETFL);
            fcntl(STDERR_FILENO, F_SETFL, flags | O_NONBLOCK);
            write(STDERR_FILENO, line.as_ptr().cast(), line.len());
            _exit(3)
        };
    });
}

/* Utilities for Takeover */

fn watchdog() -> Result<ChildStdin> {
    let script = format!(
        "read _; if [ -e {SEAL} ]; then systemctl reboot; \
         else systemctl start xochitl; fi; echo {NAME} > {UNLOCK}"
    );
    let mut child = Command::new("sh")
        .args(["-c", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    child
        .stdin
        .take()
        .context("The watchdog has no input pipe.")
}

fn systemctl(action: &str) -> Result<()> {
    let status = Command::new("systemctl")
        .args([action, "xochitl"])
        .status()
        .with_context(|| format!("Failed to run systemctl {action}."))?;
    if !status.success() {
        bail!("systemctl {action} xochitl exited with {status}.");
    }
    Ok(())
}
