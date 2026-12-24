//! # Routine Module
//!
//! What the agent is asked over and over, at set times, as a person agreed
//! to in a session: the words it is asked with, when, and the session its
//! answers go to. It is a part of how a tablet is set, so it is offered,
//! changed, taken back and kept as every setting is. It runs for the one
//! tablet it says, as another set up from that one says it too.

use crate::codec::Writer;
use crate::codec::record;
use crate::hash::DeviceID;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::profile::Clock;
use crate::session::Params;

/* CONSTANTS */

/// The minutes of a day.
pub const DAY: u16 = 24 * 60;
/// The minutes of a week.
pub const WEEK: u16 = 7 * DAY;
/// The most times a day one runs.
pub const TIMES: usize = 24;
/// Every day of the week, by their bits.
pub const DAILY: u16 = 0b111_1111;
/// Monday to Friday, by their bits.
pub const WORK: u16 = 0b001_1111;
/// The days of the week, by their bits.
pub const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/* API STRUCTURES */

/// Something the agent is asked at set times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routine {
    /// The tablet it runs for; none if it is off.
    pub on: Option<DeviceID>,
    /// The session its answers go to.
    pub session: DocID,
    /// The minutes of the day it runs at, by the tablet's clock, in order.
    pub times: Vec<u16>,
    /// What the agent is asked with.
    pub params: Params,
    /// What the person calls it.
    pub title: String,
    /// What the agent is asked.
    pub words: String,
    /// What it is known by, shared with none, presets included.
    pub id: u16,
    /// The days of the week it runs on, Monday the lowest bit.
    pub days: u16,
}

/* IMPLEMENTATIONS */

impl Routine {
    /// Whether it is due at minute `at` of the week, counted from Monday's
    /// first.
    pub fn due(&self, at: u16) -> bool {
        let (day, minute) = (at / DAY, at % DAY);
        self.days >> day & 1 == 1 && self.times.contains(&minute)
    }

    /// When it runs, in a few words, hours counted as `clock` does:
    /// "Weekdays, 07:00 and 18:30".
    pub fn when(&self, clock: Clock) -> String {
        let times: Vec<String> = self
            .times
            .iter()
            .map(|minute| hour(*minute, clock))
            .collect();
        format!("{}, {}", days(self.days), joined(&times))
    }

    /// The same in a sentence: "on weekdays at 07:00 and 18:30".
    pub(crate) fn runs(&self, clock: Clock) -> String {
        let times: Vec<String> = self
            .times
            .iter()
            .map(|minute| hour(*minute, clock))
            .collect();
        let days = match self.days & DAILY {
            DAILY => "every day".into(),
            WORK => "on weekdays".into(),
            some => format!("on {}", days(some)),
        };
        format!("{days} at {}", joined(&times))
    }

    /// Whether it runs when `other` does, and for the same tablet.
    pub fn keeps(&self, other: &Routine) -> bool {
        (self.id, self.on, self.days, &self.times)
            == (other.id, other.on, other.days, &other.times)
    }

    /// The ticket of its run for `device` at minute `minute` of day `day`,
    /// counted since 1970 on the tablet's clock: the same however often it is
    /// made, and wherever the tablet is taken meanwhile, so it runs once.
    pub fn ticket(&self, device: DeviceID, (day, minute): (i64, u16)) -> Hash {
        let mut w = Writer::new();
        w.str("routine");
        w.raw(device.bytes());
        w.uint(self.id.into());
        w.raw(&day.to_le_bytes());
        w.uint(minute.into());
        Hash::of(&w.finish())
    }
}

record!(Routine {
    id,
    title,
    words,
    days,
    times,
    session,
    params,
    on
});

/// Minute `minute` of a day as `clock` tells it.
pub fn hour(minute: u16, clock: Clock) -> String {
    let (hour, minute) = (minute / 60, minute % 60);
    let half = match hour < 12 {
        false => "PM",
        true => "AM",
    };
    match clock {
        Clock::Half => format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1),
        Clock::Full => format!("{hour:02}:{minute:02}"),
    }
}

/// The days whose bits `set` has, in a few words.
fn days(set: u16) -> String {
    let named: Vec<String> = DAYS
        .iter()
        .enumerate()
        .filter(|(n, _)| set >> n & 1 == 1)
        .map(|(_, day)| format!("{day}s"))
        .collect();
    match set & DAILY {
        DAILY => "Every day".into(),
        WORK => "Weekdays".into(),
        _ => joined(&named),
    }
}

/// `words` as a list in a sentence.
pub(crate) fn joined(words: &[String]) -> String {
    match words {
        [rest @ .., last] if !rest.is_empty() => {
            format!("{} and {last}", rest.join(", "))
        },
        _ => words.concat(),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn it_is_due_on_its_days_at_its_times() {
        let fridays = routine(0b001_0000, &[5, DAY - 1]);
        let due: Vec<u16> = (0..WEEK)
            .filter(|at| fridays.due(*at))
            .collect();
        assert_eq!(due, [4 * DAY + 5, 5 * DAY - 1]);
        assert!(
            routine(DAILY, &[0]).due(6 * DAY),
            "Sunday's first"
        );
    }

    fn routine(days: u16, times: &[u16]) -> Routine {
        Routine {
            session: DocID::new([1; 16]),
            words: "What is new?".into(),
            title: "News".into(),
            times: times.to_vec(),
            params: Params::default(),
            on: None,
            id: 1,
            days,
        }
    }

    #[test]
    fn when_it_runs_is_told_in_a_few_words() {
        let told =
            |days, times: &[u16], clock| routine(days, times).when(clock);
        let full = Clock::Full;
        assert_eq!(told(DAILY, &[420], full), "Every day, 07:00");
        assert_eq!(
            told(WORK, &[420, 1110], full),
            "Weekdays, 07:00 and 18:30"
        );
        assert_eq!(
            told(0b100_0101, &[0], Clock::Half),
            "Mondays, Wednesdays and Sundays, 12:00 AM"
        );
        assert_eq!(
            told(0b10, &[765], Clock::Half),
            "Tuesdays, 12:45 PM"
        );
    }

    #[test]
    fn a_run_has_one_ticket_of_its_own() {
        let (one, two) = (DeviceID::new([1; 16]), DeviceID::new([2; 16]));
        let news = routine(DAILY, &[420]);
        let same = Routine {
            words: "What else is new?".into(),
            ..news.clone()
        };
        let other = Routine {
            id: 2,
            ..news.clone()
        };
        assert_eq!(
            news.ticket(one, (1, 60)),
            same.ticket(one, (1, 60)),
            "reworded"
        );
        assert_ne!(
            news.ticket(one, (1, 60)),
            news.ticket(one, (1, 120))
        );
        assert_ne!(
            news.ticket(one, (1, 60)),
            news.ticket(two, (1, 60))
        );
        assert_ne!(
            news.ticket(one, (1, 60)),
            other.ticket(one, (1, 60))
        );
    }
}
