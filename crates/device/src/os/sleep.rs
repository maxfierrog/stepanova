//! # Sleep Module
//!
//! The tablet asleep, as when its power button is pressed or its cover
//! closed: suspended by systemd, as the stock interface has it, so that
//! the tablet's own scripts put its radios away and choose what may wake
//! it. The button that wakes it is one of those things, but the press
//! itself is swallowed by those scripts: that the tablet was asleep is told
//! by the time of day having gone further than the clock that stands still
//! meanwhile. While it charges the tablet stays up behind its sleep screen,
//! still backing up, and is suspended once it no longer does.

use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;

use crate::os::battery;
use crate::os::battery::Charge;
use crate::os::input::Event;
use crate::os::log::say;

/* CONSTANTS */

/// How long the panel gets to finish showing the sleep screen.
const SETTLE: Duration = Duration::from_secs(2);
/// How long to wait before trying again: while the tablet charges, or after
/// something kept it from sleeping.
const AGAIN: Duration = Duration::from_secs(10);
/// The least time asleep that counts: more than the time of day is ever
/// put right by at once.
const SLEPT: Duration = Duration::from_secs(1);

/* IMPLEMENTATIONS */

/// Suspends the tablet once the sleep screen shows, for as long as
/// `asleep` holds, and tells `keys` once it wakes.
pub(crate) fn begin<T>(asleep: Arc<AtomicBool>, keys: Sender<T>)
where
    T: From<Event> + Send + 'static,
{
    thread::spawn(move || {
        thread::sleep(SETTLE);
        while asleep.load(Ordering::SeqCst) {
            if !charging() && suspend() {
                let _ = keys.send(Event::Wake.into());
                return;
            }
            thread::sleep(AGAIN);
        }
    });
}

/* Utilities for begin */

fn charging() -> bool {
    matches!(
        battery::charge(),
        Some(Charge::Charging | Charge::Full)
    )
}

/// Suspends the tablet, and returns once it is awake again: whether it
/// slept at all.
fn suspend() -> bool {
    let (day, awake) = (SystemTime::now(), Instant::now());
    let done = Command::new("systemctl")
        .args(["start", "systemd-suspend.service"])
        .status();
    if let Err(e) = done {
        say(format_args!("stepanova: sleep: {e}"));
    }
    let passed = day.elapsed().unwrap_or_default();
    let slept = passed.saturating_sub(awake.elapsed());
    say(format_args!(
        "stepanova: slept {} s of {} s",
        slept.as_secs(),
        passed.as_secs()
    ));
    slept >= SLEPT
}
