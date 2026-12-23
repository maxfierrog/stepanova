//! # Sleep Module
//!
//! The tablet asleep, as when its power button is pressed or its cover
//! closed: suspended by systemd, as the stock interface has it, so that
//! the tablet's own scripts put its radios away and choose what may wake
//! it. The button that wakes it is one of those things, but the press
//! itself is swallowed by those scripts: that the tablet was asleep is told
//! by the time of day having gone further than the clock that stands still
//! meanwhile. While it is plugged in the tablet stays up behind its sleep
//! screen, still backing up, and is suspended once it no longer is. What is
//! being backed up as it goes to sleep is waited for, but not for ever. Nor can
//! it be suspended while the display still holds its voltage, as it does
//! for half a minute after it last drew.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;

use crate::os::battery;
use crate::os::input::Event;
use crate::os::log::say;
use crate::os::power::systemctl;
use crate::os::sysfs::listed;
use crate::os::sysfs::number;
use crate::ports::Report;

/* CONSTANTS */

/// How long the panel gets to finish showing the sleep screen.
const SETTLE: Duration = Duration::from_secs(2);
/// How long to wait before trying again: while the tablet is plugged in, or
/// after something kept it from sleeping.
const AGAIN: Duration = Duration::from_secs(10);
/// How long what is being backed up is waited for, and how often it is
/// looked at.
const PATIENCE: Duration = Duration::from_secs(120);
const LOOK: Duration = Duration::from_millis(200);
/// The least time asleep that counts: more than the time of day is ever
/// put right by at once.
const SLEPT: Duration = Duration::from_secs(1);
/// Where the kernel lists the chips on its buses, and what the one that
/// powers the display calls how long it holds its voltage, in milliseconds.
const CHIPS: &str = "/sys/bus/i2c/devices";
const HOLD: &str = "vpdd_length";
/// The longest hold believed.
const LONGEST: Duration = Duration::from_secs(60);

/* IMPLEMENTATIONS */

/// Suspends the tablet once the sleep screen shows and backing up, `busy`
/// while it is, pauses, for as long as `asleep` holds, and tells `keys` once
/// it wakes.
pub(crate) fn begin(
    asleep: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
    keys: Sender<Report>,
) {
    thread::spawn(move || {
        thread::sleep(SETTLE + held(Path::new(CHIPS)));
        while asleep.load(Ordering::SeqCst) {
            let still = pauses((&asleep, &busy), PATIENCE);
            if still && !battery::plugged() && suspend() {
                let _ = keys.send(Event::Wake.into());
                return;
            }
            thread::sleep(AGAIN);
        }
    });
}

/* Utilities for begin */

/// Waits while `busy` holds, but no longer than `limit`: whether `asleep`
/// still does then.
fn pauses((asleep, busy): (&AtomicBool, &AtomicBool), limit: Duration) -> bool {
    let from = Instant::now();
    let still = || asleep.load(Ordering::SeqCst);
    while still() && busy.load(Ordering::SeqCst) && from.elapsed() < limit {
        thread::sleep(LOOK);
    }
    still()
}

/// How long the display holds its voltage after it drew, as the one of the
/// `chips` that powers it says; no time, if none does.
fn held(chips: &Path) -> Duration {
    listed(chips)
        .iter()
        .find_map(|chip| number(chip, HOLD))
        .map_or(Duration::ZERO, Duration::from_millis)
        .min(LONGEST)
}

/// Suspends the tablet, and returns once it is awake again: whether it
/// slept at all.
fn suspend() -> bool {
    let (day, awake) = (SystemTime::now(), Instant::now());
    if let Err(e) = systemctl("start systemd-suspend.service") {
        say!("sleep: {e:#}");
    }
    let passed = day.elapsed().unwrap_or_default();
    let slept = passed.saturating_sub(awake.elapsed());
    say!(
        "slept {} s of {} s",
        slept.as_secs(),
        passed.as_secs()
    );
    slept >= SLEPT
}

#[cfg(test)]
mod test {
    use super::*;

    use std::fs;

    use tempfile::tempdir;

    #[test]
    fn what_is_being_backed_up_is_waited_for_but_not_for_ever() {
        let (asleep, busy) = (AtomicBool::new(true), AtomicBool::new(true));
        let from = Instant::now();
        let limit = Duration::from_millis(500);
        assert!(pauses((&asleep, &busy), limit));
        assert!(from.elapsed() >= limit, "waited for");
        let from = Instant::now();
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(LOOK);
                busy.store(false, Ordering::SeqCst);
            });
            assert!(pauses((&asleep, &busy), PATIENCE));
        });
        assert!(from.elapsed() >= LOOK, "until it is done");
        busy.store(true, Ordering::SeqCst);
        asleep.store(false, Ordering::SeqCst);
        assert!(
            !pauses((&asleep, &busy), PATIENCE),
            "woken meanwhile"
        );
    }

    #[test]
    fn the_display_is_waited_for_as_long_as_it_says_it_holds() {
        let root = tempdir().unwrap();
        let chips = root.path();
        assert_eq!(held(chips), Duration::ZERO, "none says");
        fs::create_dir(chips.join("1-0036")).unwrap();
        let chip = chips.join("1-0048");
        fs::create_dir(&chip).unwrap();
        let says = |text: &str| fs::write(chip.join(HOLD), text).unwrap();
        says("30000\n");
        assert_eq!(held(chips), Duration::from_secs(30));
        says("4000000000\n");
        assert_eq!(held(chips), LONGEST, "not for weeks");
    }
}
