//! # Sleep Module
//!
//! The tablet asleep, as when its power button is pressed or its cover closed:
//! suspended by systemd, as the stock interface has it, so that the tablet's
//! own scripts put its radios away and choose what may wake it. The button that
//! wakes it is one of those things, but the press itself is swallowed by those
//! scripts: that the tablet was asleep is told by the time of day having gone
//! further than the clock that stands still meanwhile. Closing the cover over a
//! tablet that sleeps wakes it too, which nobody wants: it is put back to
//! sleep. While it is plugged in the tablet stays up behind its sleep screen,
//! still backing up, and is suspended once it no longer is. What is being
//! backed up as it goes to sleep is waited for, but not for ever. Nor can it be
//! suspended while the display still holds its voltage, as it does for half a
//! minute after it last drew: trying to would only turn its radios off and on
//! again.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;

use crate::os::back;
use crate::os::battery;
use crate::os::input;
use crate::os::input::Event;
use crate::os::log::say;
use crate::os::power::systemctl;
use crate::os::sysfs::listed;
use crate::os::sysfs::number;
use crate::ports::Report;

/* CONSTANTS */

/// How long the panel gets to begin showing the sleep screen.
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
/// powers the display calls how much longer it holds its voltage, in
/// milliseconds: all of it while it draws.
const CHIPS: &str = "/sys/bus/i2c/devices";
const LEFT: &str = "vpdd_timeout_ms";
/// The longest the display is waited for.
const LONGEST: Duration = Duration::from_secs(60);
/// How long after that it may be said to rest and not: the kernel ends a
/// timer as long as its up to two seconds late.
const LATE: Duration = Duration::from_millis(2_500);

/* IMPLEMENTATIONS */

/// Suspends the tablet once the sleep screen shows, backing up, `busy` while
/// it is, pauses, and the display rests, for as long as `asleep` holds, and
/// tells `keys` once someone wakes it.
pub(crate) fn begin(
    asleep: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
    keys: Sender<Report>,
) {
    thread::spawn(move || {
        thread::sleep(SETTLE);
        let sleeps = || {
            let backs = || busy.load(Ordering::SeqCst);
            let still = pauses(&asleep, backs, PATIENCE)
                && pauses(&asleep, || holds(Path::new(CHIPS)), LONGEST)
                && pauses(&asleep, || true, LATE);
            still && !battery::plugged() && suspend()
        };
        if rests(&asleep, (sleeps, input::shut), AGAIN) {
            let _ = keys.send(Event::Wake.into());
        }
    });
}

/* Utilities for begin */

/// Has the tablet sleep, as `sleeps` does, telling whether it did, `again`
/// after each time until it wakes with its cover not `shut`: whether it did
/// so while `asleep` held.
fn rests(
    asleep: &AtomicBool,
    (sleeps, shut): (impl Fn() -> bool, impl Fn() -> bool),
    again: Duration,
) -> bool {
    let still = || asleep.load(Ordering::SeqCst);
    while still() {
        if sleeps() && !shut() {
            return still();
        }
        thread::sleep(again);
    }
    false
}

/// Waits while `busy`, but no longer than `limit`: whether `asleep` still
/// holds then.
fn pauses(
    asleep: &AtomicBool,
    busy: impl Fn() -> bool,
    limit: Duration,
) -> bool {
    let from = Instant::now();
    let still = || asleep.load(Ordering::SeqCst);
    while still() && busy() && from.elapsed() < limit {
        thread::sleep(LOOK);
    }
    still()
}

/// Whether the display holds its voltage yet, as the one of the `chips` that
/// powers it says; not, if none does.
fn holds(chips: &Path) -> bool {
    listed(chips)
        .iter()
        .find_map(|chip| number(chip, LEFT))
        .is_some_and(|left| left > 0)
}

/// Suspends the tablet, and returns once it is awake again: whether it
/// slept at all.
fn suspend() -> bool {
    let (day, awake) = (SystemTime::now(), Instant::now());
    let people = || back::people(Path::new(back::SOURCES));
    let before = people();
    if let Err(e) = systemctl("start systemd-suspend.service") {
        say!("sleep: {e:#}");
    }
    let passed = day.elapsed().unwrap_or_default();
    let slept = passed.saturating_sub(awake.elapsed());
    say!(
        "slept {} s of {} s, woken by {}",
        slept.as_secs(),
        passed.as_secs(),
        if people() > before { "a person" } else { "something else" }
    );
    slept >= SLEPT
}

#[cfg(test)]
mod test {
    use super::*;

    use std::cell::Cell;
    use std::fs;

    use tempfile::tempdir;

    #[test]
    fn what_is_being_backed_up_is_waited_for_but_not_for_ever() {
        let (asleep, busy) = (AtomicBool::new(true), AtomicBool::new(true));
        let backs = || busy.load(Ordering::SeqCst);
        let from = Instant::now();
        let limit = Duration::from_millis(500);
        assert!(pauses(&asleep, backs, limit));
        assert!(from.elapsed() >= limit, "waited for");
        let from = Instant::now();
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(LOOK);
                busy.store(false, Ordering::SeqCst);
            });
            assert!(pauses(&asleep, backs, PATIENCE));
        });
        assert!(from.elapsed() >= LOOK, "until it is done");
        busy.store(true, Ordering::SeqCst);
        asleep.store(false, Ordering::SeqCst);
        assert!(
            !pauses(&asleep, backs, PATIENCE),
            "woken meanwhile"
        );
    }

    #[test]
    fn only_a_tablet_woken_with_its_cover_open_wakes() {
        let asleep = AtomicBool::new(true);
        let slept = Cell::new(0);
        let sleeps = || {
            slept.set(slept.get() + 1);
            slept.get() != 2
        };
        let shut = || slept.get() < 4;
        assert!(rests(&asleep, (sleeps, shut), Duration::ZERO));
        assert_eq!(slept.get(), 4, "back to sleep under its cover");
        let opened = || {
            asleep.store(false, Ordering::SeqCst);
            true
        };
        let open = || false;
        assert!(
            !rests(&asleep, (opened, open), Duration::ZERO),
            "woken by its cover meanwhile, and told so"
        );
    }

    #[test]
    fn the_display_is_waited_for_until_it_says_it_rests() {
        let root = tempdir().unwrap();
        let chips = root.path();
        assert!(!holds(chips), "none says");
        fs::create_dir(chips.join("1-0036")).unwrap();
        let chip = chips.join("1-0048");
        fs::create_dir(&chip).unwrap();
        let says = |text: &str| fs::write(chip.join(LEFT), text).unwrap();
        says("30000\n");
        assert!(holds(chips), "it draws");
        says("116\n");
        assert!(holds(chips));
        says("0\n");
        assert!(!holds(chips));
    }
}
