//! # Clock Module
//!
//! Local times and dates, in the system's time zone, with the one set of
//! day and month names the interface uses: the time of day, a short date,
//! and the day of a stored time.

use libc::localtime_r;
use libc::time;
use libc::time_t;
use libc::tm;
use stepanova_core::profile::Clock;
use stepanova_core::version::Stamp;

use std::mem;
use std::ptr;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

/* CONSTANTS */

const DAY: time_t = 24 * 60 * 60;
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct",
    "Nov", "Dec",
];

/* API STRUCTURES */

/// A local time, to the minute.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Now {
    /// Days since Sunday.
    pub(crate) weekday: u8,
    /// Minutes past the hour.
    pub(crate) minute: u8,
    /// Months since January.
    pub(crate) month: u8,
    /// Hours since midnight.
    pub(crate) hour: u8,
    /// Day of the month, from 1.
    pub(crate) day: u8,
    /// The year.
    pub(crate) year: i32,
}

/* IMPLEMENTATIONS */

impl Now {
    /// The time of day, as "14:02" or "2:02 PM".
    pub(crate) fn time(self, clock: Clock) -> String {
        let minute = self.minute;
        match clock {
            Clock::Full => format!("{:02}:{minute:02}", self.hour),
            Clock::Half => {
                let half = if self.hour < 12 { "AM" } else { "PM" };
                let hour = (self.hour + 11) % 12 + 1;
                format!("{hour}:{minute:02} {half}")
            },
        }
    }
}

impl Now {
    /// The date without the year, as "Sun 20 Dec".
    pub(crate) fn date(self) -> String {
        let weekday = WEEKDAYS[usize::from(self.weekday % 7)];
        let month = MONTHS[usize::from(self.month % 12)];
        format!("{weekday} {} {month}", self.day)
    }
}

/// The time now, as documents record it: milliseconds since the epoch.
pub(crate) fn stamp() -> Stamp {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Stamp(since.as_millis() as i64)
}

/// Today, in days since 1970 (UTC), as the server counts usage.
pub(crate) fn today() -> u64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    since.as_secs() / DAY as u64
}

/// The year, the month from 1, and the day of the month from 1, of day
/// `days` since 1970 (UTC), in the Gregorian calendar.
pub(crate) fn civil(days: u64) -> (u64, u8, u8) {
    let since = days + 719_468;
    let (era, of) = (since / 146_097, since % 146_097);
    let year = (of - of / 1460 + of / 36_524 - of / 146_096) / 365;
    let into = of - (365 * year + year / 4 - year / 100);
    let march = (5 * into + 2) / 153;
    let day = into - (153 * march + 2) / 5 + 1;
    let month = if march < 10 { march + 3 } else { march - 9 };
    let year = year + era * 400 + u64::from(month <= 2);
    (year, month as u8, day as u8)
}

/// The local time now.
pub(crate) fn now() -> Now {
    let seconds: time_t = unsafe { time(ptr::null_mut()) };
    local(seconds)
}

/// How long until the minute turns.
pub(crate) fn turn() -> Duration {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let into = Duration::from_millis((since.as_millis() % 60_000) as u64);
    Duration::from_secs(60).saturating_sub(into)
}

/// The local day of `at`, as "20 Dec 2026".
pub(crate) fn day(at: Stamp) -> String {
    let moment = local(at.0.div_euclid(1000) as time_t);
    let month = MONTHS[usize::from(moment.month % 12)];
    format!("{} {month} {}", moment.day, moment.year)
}

/// The local day of `at`, as "2 Dec", with the year only when it is not
/// this year's.
pub(crate) fn brief(at: Stamp) -> String {
    let moment = local(at.0.div_euclid(1000) as time_t);
    let month = MONTHS[usize::from(moment.month % 12)];
    match moment.year == now().year {
        true => format!("{} {month}", moment.day),
        false => format!("{} {month} {}", moment.day, moment.year),
    }
}

/// The local day of `at` in words: "today", "yesterday", or as [`brief`]
/// has it.
pub(crate) fn ago(at: Stamp) -> String {
    let day = |seconds: time_t| {
        let moment = local(seconds);
        (moment.year, moment.month, moment.day)
    };
    let now: time_t = unsafe { time(ptr::null_mut()) };
    let then = day(at.0.div_euclid(1000) as time_t);
    match then {
        _ if then == day(now) => "today".to_owned(),
        _ if then == day(now - DAY) => "yesterday".to_owned(),
        _ => brief(at),
    }
}

/// The local time `seconds` after the epoch.
fn local(seconds: time_t) -> Now {
    let mut out: tm = unsafe { mem::zeroed() };
    let done = unsafe { localtime_r(&seconds, &mut out) };
    if done.is_null() {
        return Now::default();
    }
    let byte = |v: i32| u8::try_from(v).unwrap_or(0);
    Now {
        weekday: byte(out.tm_wday),
        year: out.tm_year + 1900,
        minute: byte(out.tm_min),
        month: byte(out.tm_mon),
        hour: byte(out.tm_hour),
        day: byte(out.tm_mday),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn times_read_in_either_count_of_hours() {
        let now = Now {
            minute: 2,
            hour: 14,
            ..Now::default()
        };
        assert_eq!(now.time(Clock::Full), "14:02");
        assert_eq!(now.time(Clock::Half), "2:02 PM");
        let midnight = Now::default();
        assert_eq!(midnight.time(Clock::Half), "12:00 AM");
    }

    #[test]
    fn day_numbers_read_as_dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(59), (1970, 3, 1));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(civil(20_484), (2026, 1, 31));
        assert_eq!(civil(21_173), (2027, 12, 21));
    }

    #[test]
    fn days_are_named_in_local_time() {
        let noon = Stamp(1_797_768_000_000);
        assert_eq!(day(noon), "20 Dec 2026");
        assert!(
            local(1_797_768_000)
                .date()
                .ends_with(" 20 Dec")
        );
    }

    #[test]
    fn the_local_time_is_in_range() {
        let now = now();
        assert!(now.weekday < 7 && now.month < 12);
        assert!(now.hour < 24 && now.minute < 60);
        assert!((1..=31).contains(&now.day));
    }
}
