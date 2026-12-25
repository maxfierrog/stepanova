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
//! instead of the stock UI: it would start unlocked, whoever holds the tablet,
//! where a restart asks for its own passcode. That makes ending the process
//! outright a safe last resort: once an exit is asked for, [`bound`] ends the
//! process if it is still running a few seconds later, so a stalled thread can
//! never keep the panel. It ends it with `_exit`, which runs no destructors
//! that could hang.
//!
//! Signals that end the process are blocked in every thread, and one thread
//! waits for them, rather than handled: the vendor engine puts a handler of
//! its own in place of any other, from its own thread, and answers a signal
//! by freeing the framebuffer under whoever is still drawing.

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use libc::_exit;
use libc::F_GETFL;
use libc::F_SETFD;
use libc::F_SETFL;
use libc::FD_CLOEXEC;
use libc::O_NONBLOCK;
use libc::SIG_BLOCK;
use libc::SIGHUP;
use libc::SIGINT;
use libc::SIGTERM;
use libc::STDERR_FILENO;
use libc::fcntl;
use libc::pthread_sigmask;
use libc::sigaddset;
use libc::sigemptyset;
use libc::sigwait;
use libc::write;
use stepanova_core::hash::DeviceID;

use std::env;
use std::fs;
use std::io;
use std::io::ErrorKind;
use std::mem::zeroed;
use std::os::fd::AsRawFd;
use std::os::fd::FromRawFd;
use std::os::fd::OwnedFd;
use std::os::fd::RawFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::ChildStdin;
use std::process::Command;
use std::process::Stdio;
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use crate::os::back;
use crate::os::back::WAIT;
use crate::os::log::say;
use crate::os::power::systemctl;
use crate::os::sysfs::listed;

/* CONSTANTS */

const LOCKFILES: [&str; 2] = ["/tmp/epframebuffer.lock", "/tmp/epd.lock"];
const UNLOCK: &str = "/sys/power/wake_unlock";
const LOCK: &str = "/sys/power/wake_lock";
const NAME: &str = "stepanova";
/// What the program is told, to go on in another library.
pub(crate) const STEP: &str = "step";
/// What starts the stock UI, and before that has systemd forget how often
/// it was started: the tablet restarts once that is too often.
const START: &str = "start xochitl";
const PARDON: &str = "reset-failed xochitl";
/// The file there is while the screen is locked, gone with a restart.
const SEAL: &str = "/run/stepanova.locked";

/* API STRUCTURES */

/// Takeover of the panel, released on drop.
pub(crate) struct Takeover {
    stop: Arc<AtomicBool>,
    pipe: OwnedFd,
}

/* IMPLEMENTATIONS */

impl Takeover {
    /// Stops the stock UI and starts watching for termination signals. No
    /// other thread may have started: one that had would still take them.
    /// The watchdog starts first, so that it can still be ended by one.
    pub(crate) fn begin() -> Result<Self> {
        let _ = fs::write(LOCK, NAME);
        back::relieve();
        let pipe = watchdog().context("Failed to start the watchdog.")?;
        let stop = heed().context("Failed to wait for signals.")?;
        if let Err(e) = systemctl("stop xochitl") {
            say!("{e:#}");
        }
        clear();
        Ok(Self {
            pipe: pipe.into(),
            stop,
        })
    }

    /// Goes on with the takeover this process began as another program, which
    /// handed it the end of its watchdog's `pipe` ([`Takeover::step`]). No
    /// other thread may have started, as for [`Takeover::begin`].
    pub(crate) fn resume(pipe: RawFd) -> Result<Self> {
        if unsafe { fcntl(pipe, F_SETFD, FD_CLOEXEC) } != 0 {
            bail!("There is no takeover to go on with.");
        }
        let pipe = unsafe { OwnedFd::from_raw_fd(pipe) };
        let stop = heed().context("Failed to wait for signals.")?;
        clear();
        Ok(Self { pipe, stop })
    }

    /// Becomes this very build started anew, told to step into `library`:
    /// the same process under the same watchdog, the panel still its own, and
    /// nothing else left of what it was. Returns only if it cannot, and why.
    pub(crate) fn step(&self, library: DeviceID) -> io::Error {
        let pipe = self.pipe.as_raw_fd();
        let rest = listed(Path::new("/proc/self/fd"))
            .iter()
            .filter_map(|dir| {
                dir.file_name()?
                    .to_str()?
                    .parse()
                    .ok()
            })
            .filter(|fd: &RawFd| *fd > STDERR_FILENO && *fd != pipe)
            .collect::<Vec<RawFd>>();
        rest.into_iter().for_each(|fd| {
            unsafe { fcntl(fd, F_SETFD, FD_CLOEXEC) };
        });
        unsafe { fcntl(pipe, F_SETFD, 0) };
        let itself = env::args_os()
            .next()
            .unwrap_or_default();
        Command::new("/proc/self/exe")
            .arg0(itself)
            .args([STEP, &library.to_string(), &pipe.to_string()])
            .exec()
    }

    /// Whether a termination signal has been received.
    pub(crate) fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

impl Drop for Takeover {
    fn drop(&mut self) {
        let _ = systemctl(PARDON);
        let back = match Path::new(SEAL).exists() {
            true => systemctl("reboot"),
            false => systemctl(START),
        };
        if let Err(e) = back {
            say!("{e:#}");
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
        say!("lock: {e}");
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
        end(&format!("still running {after:?} after exit"))
    });
}

/// Ends the process at once, as [`bound`] does, saying `why`.
pub(crate) fn end(why: &str) -> ! {
    let line = format!("stepanova: {why}; ending now\n");
    unsafe {
        let flags = fcntl(STDERR_FILENO, F_GETFL);
        fcntl(STDERR_FILENO, F_SETFL, flags | O_NONBLOCK);
        write(STDERR_FILENO, line.as_ptr().cast(), line.len());
        _exit(3)
    }
}

/* Utilities for Takeover */

/// Has the vendor engine find the screen held by no other.
fn clear() {
    LOCKFILES
        .iter()
        .for_each(|f| drop(fs::remove_file(f)));
}

/// Blocks the signals that end the process, in this thread and in those it
/// starts from now on, and waits for one on a thread of its own: whether
/// one came. Processes started from now on inherit the block.
fn heed() -> io::Result<Arc<AtomicBool>> {
    let signals = unsafe {
        let mut set = zeroed();
        sigemptyset(&mut set);
        [SIGTERM, SIGINT, SIGHUP]
            .into_iter()
            .for_each(|signal| {
                sigaddset(&mut set, signal);
            });
        match pthread_sigmask(SIG_BLOCK, &set, null_mut()) {
            0 => set,
            e => return Err(io::Error::from_raw_os_error(e)),
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    let came = Arc::clone(&stop);
    thread::spawn(move || {
        let mut signal = 0;
        while unsafe { sigwait(&signals, &mut signal) } != 0 {}
        came.store(true, Ordering::Relaxed);
    });
    Ok(stop)
}

/// Starts the process that outlives this one: once it is gone, however it
/// went, the stock UI starts again, or a locked tablet restarts, and the
/// process waits to be called back.
fn watchdog() -> Result<ChildStdin> {
    let script = format!(
        "read _; if [ -e {SEAL} ]; then exec systemctl reboot; fi; \
         systemctl {PARDON}; systemctl {START}; echo {NAME} > {UNLOCK}; exec \"$0\" {WAIT}"
    );
    let mut child = Command::new("sh")
        .args(["-c", &script])
        .arg(
            env::args_os()
                .next()
                .unwrap_or_default(),
        )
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
