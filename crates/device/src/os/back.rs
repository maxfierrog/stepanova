//! # Back Module
//!
//! The way back into Stepanova from the stock interface. Once Stepanova has
//! given the screen back, the process that watched over it becomes this one,
//! `stepanova wait`, which changes nothing of the stock interface and only
//! waits: for five fingers held on the screen, or for a person to wake the
//! tablet after it slept. Then it becomes Stepanova again. The tablet also
//! wakes by itself now and then, by its clock, which counts for nothing; nor
//! does what the stock interface does on battery between two touches, its
//! page still showing: it slumbers.

use anyhow::Result;
use libc::CLOCK_MONOTONIC;
use libc::SIGTERM;
use libc::clock_gettime;
use libc::clockid_t;
use libc::kill;
use libc::timespec;

use std::env;
use std::fs;
use std::fs::OpenOptions;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process;
use std::process::Command;
use std::process::Stdio;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::channel;
use std::time::Duration;
use std::time::Instant;

use crate::os::input;
use crate::os::input::Event;
use crate::os::log::say;
use crate::os::sysfs::listed;
use crate::os::sysfs::number;
use crate::os::sysfs::read;
use crate::ports::Report;

/* CONSTANTS */

/// What the program is told, to wait.
pub(crate) const WAIT: &str = "wait";
/// The file naming the process that waits.
const WAITS: &str = "/run/stepanova.wait";
/// Where Stepanova's log goes once it is back.
const LOG: &str = "/home/root/stepanova.log";
/// Where the kernel counts what may wake the tablet.
pub(super) const SOURCES: &str = "/sys/class/wakeup";
/// Where the kernel tells of the last sleep, and what it calls a slumber, the
/// last of its word if it was broken off on the way in.
const MONITOR: &str = "/sys/devices/platform/sleep-monitor";
const SLUMBER: &str = "AUTOSLEEP";
/// What a person wakes it by: the button, the cover, the pen taken off.
const PEOPLE: [&str; 3] = ["powerkey", "FOLIO_OPENED", "UNDOCKED_PEN"];
/// How many fingers call Stepanova back, and for how long.
const FINGERS: usize = 5;
const HOLD: Duration = Duration::from_millis(700);
/// How often it looks whether the tablet slept.
const TICK: Duration = Duration::from_secs(1);
/// The least that counts as sleep.
const DOZE: Duration = Duration::from_millis(500);
/// The clock that also counts sleep.
#[cfg(target_os = "linux")]
const BOOT: clockid_t = libc::CLOCK_BOOTTIME;
#[cfg(not(target_os = "linux"))]
const BOOT: clockid_t = CLOCK_MONOTONIC;

/* STRUCTURES */

/// What tells whether a person woke the tablet: how long it has slept in
/// all, how often a person was counted before it last did, and whether it
/// has slept since that was read, slumbers aside.
struct Watch {
    slept: Duration,
    people: u64,
    dozed: bool,
}

/* IMPLEMENTATIONS */

/// Waits until Stepanova is called back, and becomes it. Returns only if it
/// cannot.
pub(crate) fn wait(panel: (i32, i32)) -> Result<()> {
    fs::write(WAITS, process::id().to_string())?;
    let (events, heard) = channel();
    input::fingers(panel, events)?;
    let mut watch = Watch {
        people: people(Path::new(SOURCES)),
        slept: slept(),
        dozed: false,
    };
    let mut since: Option<Instant> = None;
    loop {
        let left = since.map_or(TICK, |at| HOLD.saturating_sub(at.elapsed()));
        match heard.recv_timeout(left) {
            Ok(Report::Input(Event::Fingers(n))) if n >= FINGERS => {
                since.get_or_insert(Instant::now());
            },
            Ok(_) => since = None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => {},
        }
        let held = since.is_some_and(|at| at.elapsed() >= HOLD);
        let slept = (slept(), slumbered(Path::new(MONITOR)));
        if held || watch.woken(slept, people(Path::new(SOURCES))) {
            break;
        }
    }
    let why = if since.is_some() { "five fingers" } else { "woken" };
    say!("back: {why}");
    let log = |_| {
        OpenOptions::new()
            .append(true)
            .create(true)
            .open(LOG)
    };
    let [out, err] = [0, 1].map(|n| log(n).map_or(Stdio::null(), Stdio::from));
    let itself = env::args_os()
        .next()
        .unwrap_or_default();
    let failed = Command::new(itself)
        .stdout(out)
        .stderr(err)
        .exec();
    Err(failed.into())
}

/// Ends the process that waits, if there is one and it is not this one: the
/// screen is taken again.
pub(crate) fn relieve() {
    let waits = fs::read_to_string(WAITS).ok();
    let _ = fs::remove_file(WAITS);
    let Some(pid) = waits.and_then(|pid| pid.parse::<i32>().ok()) else {
        return;
    };
    let line = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let waiting = line
        .split(|byte| *byte == 0)
        .any(|word| word == WAIT.as_bytes());
    if waiting && pid != process::id() as i32 {
        unsafe { kill(pid, SIGTERM) };
    }
}

/* Utilities for wait */

impl Watch {
    /// Whether a person has woken the tablet, which has `slept` so long in
    /// all, in a slumber at last if so, `people` counted so often.
    fn woken(
        &mut self,
        (slept, slumbered): (Duration, bool),
        people: u64,
    ) -> bool {
        self.dozed |= !slumbered && slept > self.slept + DOZE;
        self.slept = slept;
        if !self.dozed {
            self.people = people;
        }
        people != self.people
    }
}

/// How often a person did what may wake the tablet, as counted in `root`.
pub(super) fn people(root: &Path) -> u64 {
    listed(root)
        .iter()
        .filter(|dir| {
            read(dir, "name").is_some_and(|name| {
                PEOPLE
                    .iter()
                    .any(|p| name.contains(p))
            })
        })
        .filter_map(|dir| number(dir, "event_count"))
        .sum()
}

/// Whether the last sleep `root` tells of was a slumber.
fn slumbered(root: &Path) -> bool {
    read(root, "last_sleep_state").is_some_and(|last| last.ends_with(SLUMBER))
}

/// How long the tablet has slept since it started.
fn slept() -> Duration {
    now(BOOT).saturating_sub(now(CLOCK_MONOTONIC))
}

fn now(clock: clockid_t) -> Duration {
    let mut at = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { clock_gettime(clock, &mut at) };
    Duration::new(at.tv_sec as u64, at.tv_nsec as u32)
}

#[cfg(test)]
mod test {
    use super::*;

    use tempfile::tempdir;

    #[test]
    fn only_a_person_waking_it_after_sleep_calls_stepanova_back() {
        let hour = |n: u64| (Duration::from_secs(3600 * n), false);
        let mut watch = Watch {
            slept: hour(1).0,
            dozed: false,
            people: 4,
        };
        assert!(!watch.woken(hour(1), 4));
        assert!(
            !watch.woken(hour(1), 5),
            "the button, going to sleep"
        );
        assert!(!watch.woken(hour(2), 5), "its clock woke it");
        assert!(!watch.woken(hour(2), 5));
        assert!(!watch.woken(hour(3), 5), "and again");
        assert!(watch.woken(hour(3), 6), "a person did");
    }

    #[test]
    fn the_button_still_puts_the_stock_interface_to_sleep() {
        let at = |secs| (Duration::from_secs(secs), true);
        let mut watch = Watch {
            slept: at(100).0,
            dozed: false,
            people: 4,
        };
        assert!(
            !watch.woken(at(130), 4),
            "slumbered, and was touched"
        );
        assert!(!watch.woken(at(130), 5), "the button, in use");
        assert!(
            !watch.woken(at(160), 6),
            "the pen, amid a slumber"
        );
        let night = (at(9000).0, false);
        assert!(
            !watch.woken(night, 6),
            "its clock woke it, asleep for real"
        );
        assert!(
            watch.woken(at(9030), 7),
            "a person did, amid a slumber"
        );
    }

    #[test]
    fn a_slumber_broken_off_is_one() {
        let root = tempdir().unwrap();
        [
            ("AUTOSLEEP\n", true),
            ("FAILED_AUTOSLEEP\n", true),
            ("SUSPEND\n", false),
            ("FAILED_SUSPEND\n", false),
        ]
        .into_iter()
        .for_each(|(last, slumber)| {
            fs::write(
                root.path()
                    .join("last_sleep_state"),
                last,
            )
            .unwrap();
            assert_eq!(slumbered(root.path()), slumber, "{last}");
        });
        assert!(!slumbered(&root.path().join("nowhere")));
    }

    #[test]
    fn people_are_counted_and_nothing_else_that_wakes_the_tablet() {
        let root = tempdir().unwrap();
        [
            ("wakeup0", "30370000.snvs:snvs-powerkey", "2"),
            ("wakeup1", "RM_HWMON_WS_FOLIO_OPENED", "37"),
            ("wakeup2", "snvs-rtc", "42"),
        ]
        .into_iter()
        .for_each(|(dir, name, count)| {
            let dir = root.path().join(dir);
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("name"), name).unwrap();
            fs::write(dir.join("event_count"), count).unwrap();
        });
        assert_eq!(people(root.path()), 39);
    }
}
