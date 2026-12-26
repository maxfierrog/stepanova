//! # Clock Module
//!
//! Local times and dates, with the one set of day and month names the
//! interface uses: the time of day, a short date, and the day of a stored
//! time. They are in the time zone the app settled on, whose rules are read
//! from the system's tables, and until it settles on one, in the system's,
//! which the tablet leaves at universal time.

use stepanova_core::profile::Clock;
use stepanova_core::version::Stamp;
use tz::DateTime;
use tz::TimeZone;

#[cfg(test)]
use std::cell::Cell;
use std::sync::LazyLock;
use std::sync::PoisonError;
use std::sync::RwLock;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

/* CONSTANTS */

const DAY: i64 = 24 * 60 * 60;
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct",
    "Nov", "Dec",
];

/// The time zone the app settled on, or else the system's.
static ZONE: LazyLock<RwLock<TimeZone>> = LazyLock::new(|| {
    RwLock::new(TimeZone::local().unwrap_or_else(|_| TimeZone::utc()))
});

#[cfg(test)]
thread_local! {
    /// How much time a test has had pass at once.
    static PASSED: Cell<Duration> = const { Cell::new(Duration::ZERO) };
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
    #[cfg(test)]
    let since = since + PASSED.get();
    Stamp(since.as_millis() as i64)
}

/// This moment, as whatever waits on the app's thread has it.
pub(crate) fn instant() -> Instant {
    #[cfg(test)]
    return Instant::now() + PASSED.get();
    #[cfg(not(test))]
    Instant::now()
}

/// Has `time` pass at once, for whatever this thread has wait or stamps.
#[cfg(test)]
pub(crate) fn pass(time: Duration) {
    PASSED.set(PASSED.get() + time);
}

/// The local time now.
pub(crate) fn now() -> Now {
    local(seconds())
}

/// The minutes since 1970 on the clock of the time zone named `zone`, as if
/// no clock ever changed: in the one the app settled on, if the system knows
/// none by that name.
pub(crate) fn minutes(zone: &str) -> i64 {
    let zone = named(zone);
    let settled = ZONE
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    let rules = zone.as_ref().unwrap_or(&settled);
    let ahead = rules
        .find_local_time_type(seconds())
        .map_or(0, |kind| kind.ut_offset());
    (seconds() + i64::from(ahead)).div_euclid(60)
}

/// How long until the minute turns.
pub(crate) fn turn() -> Duration {
    Duration::from_millis(60_000 - (stamp().0 % 60_000) as u64)
}

/// The local time of day of `at`, as "14:02" or "2:02 PM".
pub(crate) fn hour(at: Stamp, clock: Clock) -> String {
    local(at.0.div_euclid(1000)).time(clock)
}

/// The local day of `at`, as "20 Dec 2026".
pub(crate) fn day(at: Stamp) -> String {
    let moment = local(at.0.div_euclid(1000));
    let month = MONTHS[usize::from(moment.month % 12)];
    format!("{} {month} {}", moment.day, moment.year)
}

/// The date `written` as "2017-06-12", as "12 Jun 2017", or as "2017-06",
/// as "Jun 2017"; any other as it is.
pub(crate) fn spelled(written: &str) -> String {
    let parts: Option<Vec<usize>> = written
        .split('-')
        .map(|part| part.parse().ok())
        .collect();
    let month = |n: usize| {
        MONTHS
            .get(n.checked_sub(1)?)
            .copied()
    };
    let spelled = match parts.as_deref() {
        Some([year, n, day]) => {
            month(*n).map(|month| format!("{day} {month} {year}"))
        },
        Some([year, n]) => month(*n).map(|month| format!("{month} {year}")),
        _ => None,
    };
    spelled.unwrap_or_else(|| written.to_owned())
}

/// The local day of `at`, as "2 Dec", with the year only when it is not
/// this year's.
pub(crate) fn brief(at: Stamp) -> String {
    let moment = local(at.0.div_euclid(1000));
    let month = MONTHS[usize::from(moment.month % 12)];
    match moment.year == now().year {
        true => format!("{} {month}", moment.day),
        false => format!("{} {month} {}", moment.day, moment.year),
    }
}

/// The local day of `at` in words: "today", "yesterday", or as [`brief`]
/// has it.
pub(crate) fn ago(at: Stamp) -> String {
    let day = |seconds| {
        let moment = local(seconds);
        (moment.year, moment.month, moment.day)
    };
    let now = seconds();
    let then = day(at.0.div_euclid(1000));
    match then {
        _ if then == day(now) => "today".to_owned(),
        _ if then == day(now - DAY) => "yesterday".to_owned(),
        _ => brief(at),
    }
}

/// Tells local times in the time zone named `zone`, such as
/// "America/New_York", from now on. Returns whether the system knows one by
/// that name; if not, nothing changes.
pub(crate) fn settle(zone: &str) -> bool {
    let Some(rules) = named(zone) else {
        return false;
    };
    *ZONE
        .write()
        .unwrap_or_else(PoisonError::into_inner) = rules;
    true
}

/// The rules of the time zone named `zone`, if the system knows one by that
/// name.
fn named(zone: &str) -> Option<TimeZone> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/_+-".contains(c);
    let named = !zone.starts_with('/') && zone.chars().all(plain);
    named
        .then(|| TimeZone::from_posix_tz(zone).ok())
        .flatten()
}

/// Seconds since the epoch.
fn seconds() -> i64 {
    stamp().0 / 1000
}

/// The local time `seconds` after the epoch.
fn local(seconds: i64) -> Now {
    let zone = ZONE
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    told(seconds, &zone).unwrap_or_default()
}

/// The time `seconds` after the epoch in `zone`, if it has a rule for it.
fn told(seconds: i64, zone: &TimeZone) -> Option<Now> {
    let at = DateTime::from_timespec(seconds, 0, zone.as_ref()).ok()?;
    Some(Now {
        weekday: at.week_day(),
        month: at.month() - 1,
        day: at.month_day(),
        minute: at.minute(),
        year: at.year(),
        hour: at.hour(),
    })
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
    fn a_time_zone_tells_its_own_time_summer_and_winter() {
        let zone = TimeZone::from_posix_tz("America/New_York").unwrap();
        let time = |seconds| {
            let now = told(seconds, &zone).unwrap();
            format!("{} {}", now.date(), now.time(Clock::Full))
        };
        assert_eq!(time(1_797_917_160), "Tue 22 Dec 00:26");
        assert_eq!(
            time(1_814_000_000),
            "Sat 26 Jun 04:53",
            "daylight time"
        );
        let known = [
            "",
            "/etc/localtime",
            "../passwd",
            "No/Land",
            "a b",
        ];
        assert!(
            known
                .iter()
                .all(|name| !settle(name))
        );
    }

    #[test]
    fn the_minutes_of_a_place_are_those_of_its_clock() {
        let tokyo = minutes("Asia/Tokyo");
        assert!((539..=541).contains(&(tokyo - minutes("Etc/UTC"))));
        let here = minutes("No/Land").rem_euclid(1_440);
        let now = now();
        let told = i64::from(now.hour) * 60 + i64::from(now.minute);
        assert!(
            (here - told).rem_euclid(1_440) < 2,
            "the app's own"
        );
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
