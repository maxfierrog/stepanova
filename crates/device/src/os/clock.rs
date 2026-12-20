//! # Clock Module
//!
//! The local time of day and date, in the system's time zone, and the
//! names of days.

use libc::localtime_r;
use libc::time;
use libc::time_t;
use libc::tm;
use stepanova_core::version::Stamp;
use time::OffsetDateTime;

use std::mem;
use std::ptr;

/* ENUMERATIONS */

/// How the clock counts hours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Hours {
    #[default]
    Full,
    Half,
}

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
}

/* IMPLEMENTATIONS */

impl Now {
    /// The time of day, as "14:02" or "2:02 PM".
    pub(crate) fn time(self, hours: Hours) -> String {
        let minute = self.minute;
        match hours {
            Hours::Full => format!("{:02}:{minute:02}", self.hour),
            Hours::Half => {
                let half = if self.hour < 12 { "AM" } else { "PM" };
                let hour = (self.hour + 11) % 12 + 1;
                format!("{hour}:{minute:02} {half}")
            },
        }
    }
}

/// The local time now.
pub(crate) fn now() -> Now {
    let mut out: tm = unsafe { mem::zeroed() };
    let seconds: time_t = unsafe { time(ptr::null_mut()) };
    let done = unsafe { localtime_r(&seconds, &mut out) };
    if done.is_null() {
        return Now::default();
    }
    let byte = |v: i32| u8::try_from(v).unwrap_or(0);
    Now {
        weekday: byte(out.tm_wday),
        minute: byte(out.tm_min),
        month: byte(out.tm_mon),
        hour: byte(out.tm_hour),
        day: byte(out.tm_mday),
    }
}

/// The day of `at`, as "20 Dec 2026".
pub(crate) fn day(at: Stamp) -> String {
    let Ok(time) = OffsetDateTime::from_unix_timestamp(at.0 / 1000) else {
        return String::new();
    };
    let date = time.date();
    let month = date.month().to_string();
    let short = month.get(..3).unwrap_or(&month);
    format!("{} {short} {}", date.day(), date.year())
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
        assert_eq!(now.time(Hours::Full), "14:02");
        assert_eq!(now.time(Hours::Half), "2:02 PM");
        let midnight = Now::default();
        assert_eq!(midnight.time(Hours::Half), "12:00 AM");
    }

    #[test]
    fn days_are_named_in_full() {
        assert_eq!(day(Stamp(1_797_724_800_000)), "20 Dec 2026");
    }

    #[test]
    fn the_local_time_is_in_range() {
        let now = now();
        assert!(now.weekday < 7 && now.month < 12);
        assert!(now.hour < 24 && now.minute < 60);
        assert!((1..=31).contains(&now.day));
    }
}
