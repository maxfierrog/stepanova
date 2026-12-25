//! # Routine Module
//!
//! What the agent is asked over and over, at set times, as a person agreed
//! to in a session: the words it is asked with, when, and the session its
//! answers go to. When is a set of days, and hours on each of them, by the
//! clock of one place, which it keeps to wherever the tablet is taken; so its
//! hours are never told without that place. It is a part of how a tablet is
//! set, so it is offered, changed, taken back and kept as every setting is.
//! It runs for the one tablet it says, as another set up from that one says
//! it too.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::codec::tagged;
use crate::hash::DeviceID;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::profile::Clock;
use crate::session::Params;

/* CONSTANTS */

/// The minutes of a day.
pub const DAY: u16 = 24 * 60;
/// The minutes of an hour.
const HOUR: u16 = 60;
/// The most times a day one runs that says each of them.
pub const TIMES: usize = 24;
/// How many times of a day are told with its days, and not after them.
const FEW: usize = 3;
/// The fewest minutes between two runs of one that goes round by the clock.
pub const LEAST: u16 = 5;
/// The months of the year.
pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
/// The most days from one run to the next.
pub const MOST: u16 = 366;
/// Every day of the week, by their bits.
pub const DAILY: u16 = 0b111_1111;
/// Monday to Friday, by their bits.
pub const WORK: u16 = 0b001_1111;
/// The last day of a month, whichever that is, by its bit.
pub const LAST: u32 = 1 << 31;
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
/// What there is to say of one after its tablet: that this is one, and that
/// more follows.
const ON: u64 = 1;
const MORE: u64 = 2;

/* ENUMERATIONS */

/// The days one runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Days {
    /// Every so many days, counted from one of them, itself since 1970.
    Every(u16, u32),
    /// Dates of the month, the first the lowest bit, and [`LAST`].
    Month(u32),
    /// Days of the week, Monday the lowest bit.
    Week(u16),
}

/// The hours one runs at, in minutes of the day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hours {
    /// Every so many minutes, the first of them, and the last there may be.
    Every(u16, u16, u16),
    /// These, in order.
    At(Vec<u16>),
}

/* API STRUCTURES */

/// Something the agent is asked at set times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routine {
    /// The tablet it runs for; none if it is off.
    pub on: Option<DeviceID>,
    /// The session its answers go to.
    pub session: DocID,
    /// What the agent is asked with.
    pub params: Params,
    /// What the person calls it.
    pub title: String,
    /// What the agent is asked.
    pub words: String,
    /// The time zone whose clock it goes by, such as "America/New_York";
    /// empty if nothing says yet, which is where the tablet is.
    pub zone: String,
    /// The hours it runs at on each of its days.
    pub hours: Hours,
    /// The days it runs on.
    pub days: Days,
    /// What it is known by, shared with none, presets included.
    pub id: u16,
}

/* IMPLEMENTATIONS */

impl Days {
    /// Whether `day`, counted since 1970, is one of them.
    pub fn has(self, day: i64) -> bool {
        match self {
            Days::Week(set) => set >> weekday(day) & 1 == 1,
            Days::Every(step, from) => {
                let since = day - i64::from(from);
                since >= 0 && since % i64::from(step.max(1)) == 0
            },
            Days::Month(set) => {
                let last = date(day + 1) == 1 && set & LAST != 0;
                last || set >> (date(day) - 1) & 1 == 1
            },
        }
    }

    /// Them in a sentence: "every day", "on Mondays and Fridays".
    pub fn told(self) -> String {
        match self {
            Days::Week(set) => match set & DAILY {
                DAILY => "every day".into(),
                WORK => "on weekdays".into(),
                set => match spell(set) {
                    Some((first, last)) => {
                        format!("on {}s to {}s", DAYS[first], DAYS[last])
                    },
                    None => {
                        let named: Vec<String> = DAYS
                            .iter()
                            .enumerate()
                            .filter(|(n, _)| set >> n & 1 == 1)
                            .map(|(_, day)| format!("{day}s"))
                            .collect();
                        format!("on {}", joined(&named))
                    },
                },
            },
            Days::Every(step, from) => match step {
                0 | 1 => "every day".into(),
                2 => "every other day".into(),
                7 => format!("on {}s", DAYS[weekday(from.into())]),
                14 => format!("every other {}", DAYS[weekday(from.into())]),
                step => format!("every {step} days"),
            },
            Days::Month(set) => {
                let dates = (0..31)
                    .filter(|n| set >> n & 1 == 1)
                    .map(|n| format!("the {}", ordinal(n + 1)));
                let last = (set & LAST != 0).then(|| "the last day".to_owned());
                let all: Vec<String> = dates.chain(last).collect();
                format!("on {} of the month", joined(&all))
            },
        }
    }
}

impl Hours {
    /// The minutes of the day they are, in order.
    pub fn minutes(&self) -> Vec<u16> {
        match self {
            Hours::Every(step, from, to) => (*from..=(*to).min(DAY - 1))
                .step_by(usize::from((*step).max(1)))
                .collect(),
            Hours::At(times) => times.clone(),
        }
    }

    /// Whether they go round by the clock all day, never resting.
    pub fn whole(&self) -> bool {
        matches!(
            self,
            Hours::Every(step, from, to) if from < step && *to >= DAY - 1
        )
    }

    /// How long it is from one to the next, if that is what is said of them,
    /// and from when to when they are, if they do not go round all day:
    /// "Every 20 minutes", "09:00 to 17:00".
    pub fn round(&self, clock: Clock) -> Option<(String, Option<String>)> {
        let Hours::Every(step, from, to) = self else {
            return None;
        };
        let every = format!("Every {}", length(*step));
        let [from, to] = [from, to].map(|minute| hour(*minute, clock));
        let part = match self.whole() {
            true if HOUR.is_multiple_of((*step).max(1)) => None,
            true => Some(format!("from {from}")),
            false => Some(format!("{from} to {to}")),
        };
        Some((every, part))
    }

    /// Them in a sentence, as `clock` counts: "at 07:00 and 18:30", "every 20
    /// minutes from 09:00 to 17:00".
    fn told(&self, clock: Clock) -> String {
        match self {
            Hours::At(times) => {
                let times: Vec<String> = times
                    .iter()
                    .map(|minute| hour(*minute, clock))
                    .collect();
                format!("at {}", joined(&times))
            },
            Hours::Every(step, from, to) => {
                let every = format!("every {}", length(*step));
                let from = hour(*from, clock);
                match self.whole() {
                    true if *step <= HOUR && HOUR.is_multiple_of(*step) => {
                        every
                    },
                    true => format!("{every} from {from}"),
                    false => {
                        format!("{every} from {from} to {}", hour(*to, clock))
                    },
                }
            },
        }
    }
}

impl Routine {
    /// It, moved to when `other` runs.
    pub fn moved(&self, other: &Routine) -> Routine {
        Routine {
            hours: other.hours.clone(),
            zone: other.zone.clone(),
            days: other.days,
            on: other.on,
            ..self.clone()
        }
    }

    /// Whether it is due at a minute of a day, that counted since 1970, by
    /// the clock it goes by.
    pub fn due(&self, (day, minute): (i64, u16)) -> bool {
        self.days.has(day)
            && self
                .hours
                .minutes()
                .contains(&minute)
    }

    /// When it runs, in a few words, hours counted as `clock` does, and by
    /// the clock of which place: "Every day at 07:00, New York time".
    pub fn when(&self, clock: Clock) -> String {
        begun(&self.runs(clock))
    }

    /// The same as what says most of it at a glance, and the rest: "Every 45
    /// minutes", and "Weekdays, 09:45 to 17:00, New York time"; or "Weekdays
    /// at 07:00", and "New York time".
    pub fn pace(&self, clock: Clock) -> (String, String) {
        let days = self.days.told();
        let daily = self.days == Days::Week(DAILY);
        let (head, some, part) = match (&self.hours, self.hours.round(clock)) {
            (_, Some((every, part))) => {
                (every, (!daily).then(|| begun(&days)), part)
            },
            (Hours::At(times), _) if times.len() > FEW => {
                let times: Vec<String> = times
                    .iter()
                    .map(|minute| hour(*minute, clock))
                    .collect();
                (begun(&days), None, Some(times.join(", ")))
            },
            _ => (begun(&self.said(clock)), None, None),
        };
        let from = match self.days {
            Days::Every(step, from) if step > 1 => {
                Some(format!("from {}", named(from.into())))
            },
            _ => None,
        };
        let told = !daily || part.is_some() || head.contains(':');
        let rest: Vec<String> = [some, from, part]
            .into_iter()
            .flatten()
            .chain(self.by().filter(|_| told))
            .collect();
        (head, begun(&rest.join(", ")))
    }

    /// The same in a sentence: "every day at 07:00, New York time".
    pub fn runs(&self, clock: Clock) -> String {
        let said = self.said(clock);
        let daily = self.days == Days::Week(DAILY);
        match self.by() {
            Some(by) if !daily || said.contains(':') => {
                format!("{said}, {by}")
            },
            _ => said,
        }
    }

    /// The same, but not by whose clock.
    fn said(&self, clock: Clock) -> String {
        let (days, hours) = (self.days.told(), self.hours.told(clock));
        match self.hours {
            Hours::Every(..) if self.days == Days::Week(DAILY) => hours,
            Hours::Every(..) => format!("{hours} {days}"),
            Hours::At(_) => format!("{days} {hours}"),
        }
    }

    /// It by the clock of `zone`, where the tablet is, if nothing says yet by
    /// which.
    pub fn settled(self, zone: &str) -> Routine {
        let zone = match self.zone.is_empty() {
            true => zone.to_owned(),
            false => self.zone,
        };
        Routine { zone, ..self }
    }

    /// Whose clock it goes by, if that is said: "New York time".
    pub fn by(&self) -> Option<String> {
        (!self.zone.is_empty()).then(|| told(&self.zone))
    }

    /// Whether it runs when `other` does, and for the same tablet.
    pub fn keeps(&self, other: &Routine) -> bool {
        (
            self.id,
            self.on,
            self.days,
            &self.hours,
            &self.zone,
        ) == (
            other.id,
            other.on,
            other.days,
            &other.hours,
            &other.zone,
        )
    }

    /// The ticket of its run for `device` at minute `minute` of day `day`,
    /// counted since 1970 by the clock it goes by, which is part of it: the
    /// same however often it is made, and wherever the tablet is taken
    /// meanwhile, so it runs once.
    pub fn ticket(&self, device: DeviceID, (day, minute): (i64, u16)) -> Hash {
        let mut w = Writer::new();
        w.str("routine");
        w.raw(device.bytes());
        w.uint(self.id.into());
        w.raw(&day.to_le_bytes());
        w.uint(minute.into());
        if !self.zone.is_empty() {
            w.str(&self.zone);
        }
        Hash::of(&w.finish())
    }

    /// The ticket the same run had while nothing said by whose clock it goes.
    pub fn former(&self, device: DeviceID, of: (i64, u16)) -> Hash {
        let bare = Routine {
            zone: String::new(),
            ..self.clone()
        };
        bare.ticket(device, of)
    }
}

tagged!(Days {
    0 => Week(set),
    1 => Month(set),
    2 => Every(step, from),
});

tagged!(Hours {
    0 => At(times),
    1 => Every(step, from, to),
});

/// What it always said comes first, and what only some say, that go by the
/// clock of a place or other than by the week, after its tablet: a build from
/// before that refuses those alone.
impl Encode for Routine {
    fn encode(&self, w: &mut Writer) {
        let plain = match (&self.days, &self.hours) {
            (Days::Week(set), Hours::At(times)) if self.zone.is_empty() => {
                Some((*set, &times[..]))
            },
            _ => None,
        };
        let (days, times) = plain.unwrap_or_default();
        let on = self.on.map_or(0, |_| ON);
        w.put(&self.id);
        w.put(&self.title);
        w.put(&self.words);
        w.put(&days);
        w.put(times);
        w.put(&self.session);
        w.put(&self.params);
        w.uint(on | plain.map_or(MORE, |_| 0));
        self.on
            .iter()
            .for_each(|device| w.put(device));
        if plain.is_none() {
            w.put(&self.days);
            w.put(&self.hours);
            w.put(&self.zone);
            w.ext();
        }
    }
}

impl Decode for Routine {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let (id, title, words) = (r.get()?, r.get()?, r.get()?);
        let (days, times): (u16, Vec<u16>) = (r.get()?, r.get()?);
        let (session, params) = (r.get()?, r.get()?);
        let flags = r.uint()?;
        if flags > ON | MORE {
            return Err(Error::Range);
        }
        let on = (flags & ON != 0)
            .then(|| r.get())
            .transpose()?;
        let (days, hours, zone) = match flags & MORE != 0 {
            false => (Days::Week(days), Hours::At(times), String::new()),
            true => {
                let said = (r.get()?, r.get()?, r.get()?);
                r.ext()?;
                said
            },
        };
        Ok(Routine {
            session,
            params,
            title,
            words,
            zone,
            hours,
            days,
            on,
            id,
        })
    }
}

/// Minute `minute` of a day as `clock` tells it.
pub fn hour(minute: u16, clock: Clock) -> String {
    let (hour, minute) = (minute / HOUR, minute % HOUR);
    let half = match hour < 12 {
        false => "PM",
        true => "AM",
    };
    match clock {
        Clock::Half => format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1),
        Clock::Full => format!("{hour:02}:{minute:02}"),
    }
}

/// `minutes` as how long they are, after "every": "20 minutes", "hour", "6
/// hours".
pub fn length(minutes: u16) -> String {
    match (minutes / HOUR, minutes % HOUR) {
        (1, 0) => "hour".into(),
        (hours, 0) => format!("{hours} hours"),
        _ => format!("{minutes} minutes"),
    }
}

/// The first and the last of the days of the week in `set`, if they are three
/// or more in a row.
fn spell(set: u16) -> Option<(usize, usize)> {
    let count = set.count_ones() as usize;
    let holds = |n: usize| set >> (n % DAYS.len()) & 1 == 1;
    (0..DAYS.len())
        .filter(|_| (3..DAYS.len()).contains(&count))
        .map(|first| (first, first + count - 1))
        .find(|(first, last)| (*first..=*last).all(holds))
        .map(|(first, last)| (first, last % DAYS.len()))
}

/// The place time zone `zone` is called by: "New York".
pub fn city(zone: &str) -> String {
    let (_, city) = zone
        .rsplit_once('/')
        .unwrap_or(("", zone));
    city.replace('_', " ")
}

/// The clock of time zone `zone`, by its place: "New York time".
pub fn told(zone: &str) -> String {
    match city(zone) {
        city if ["UTC", "GMT"].contains(&&*city) => city,
        city => format!("{city} time"),
    }
}

/// `words`, which go on a sentence, as they begin one: "on Mondays" as
/// "Mondays".
pub fn begun(words: &str) -> String {
    let bare = words
        .strip_prefix("on ")
        .unwrap_or(words);
    let mut letters = bare.chars();
    let first = letters
        .next()
        .map(|letter| letter.to_uppercase());
    first
        .into_iter()
        .flatten()
        .chain(letters)
        .collect()
}

/// `n` as it counts a thing in a row: "1st", "22nd".
pub fn ordinal(n: u32) -> String {
    let end = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{n}{end}")
}

/// `day`, counted since 1970, by its date and its month: "24 December".
pub fn named(day: i64) -> String {
    let (_, month, date) = dated(day);
    format!("{date} {}", MONTHS[month as usize - 1])
}

/// Which day of the week `day`, counted since 1970, is, Monday being 0.
pub fn weekday(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

/// The year, the month and the date of `day`, counted since 1970, the month
/// and the date from 1.
pub fn dated(day: i64) -> (i64, u32, u32) {
    let days = day + 719_468;
    let era = days.div_euclid(146_097);
    let of = days.rem_euclid(146_097);
    let year = (of - of / 1_460 + of / 36_524 - of / 146_096) / 365;
    let left = of - (365 * year + year / 4 - year / 100);
    let turn = (5 * left + 2) / 153;
    let month = (turn + 2) % 12 + 1;
    let early = i64::from(month <= 2);
    (
        year + era * 400 + early,
        month as u32,
        (left - (153 * turn + 2) / 5 + 1) as u32,
    )
}

/// The day, counted since 1970, that has this year, month and date, if there
/// is such a one.
pub fn day(year: i64, month: u32, date: u32) -> Option<i64> {
    let about = (year - 1970) * 365 + (year - 1969).div_euclid(4);
    let from = about + i64::from(month) * 30 - 45;
    (from..from + 90).find(|day| dated(*day) == (year, month, date))
}

/// The date of `day`, counted since 1970, in its month, from 1.
fn date(day: i64) -> u32 {
    dated(day).2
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

    use proptest::prelude::*;

    use crate::codec::bytes;
    use crate::codec::whole;

    /// Thursday 1 January 1970 is day 0; this is Monday 9 March 2026.
    const MONDAY: i64 = 20_521;

    fn routine(days: Days, hours: Hours) -> Routine {
        Routine {
            session: DocID::new([1; 16]),
            words: "What is new?".into(),
            zone: "America/New_York".into(),
            title: "News".into(),
            params: Params::default(),
            on: None,
            id: 1,
            hours,
            days,
        }
    }

    fn week(set: u16, times: &[u16]) -> Routine {
        routine(Days::Week(set), Hours::At(times.to_vec()))
    }

    #[test]
    fn it_is_due_on_its_days_at_its_times() {
        let due = |routine: &Routine, days: i64| -> Vec<(i64, u16)> {
            (0..days)
                .flat_map(|day| (0..DAY).map(move |minute| (day, minute)))
                .filter(|(day, minute)| routine.due((MONDAY + day, *minute)))
                .collect()
        };
        let fridays = week(0b001_0000, &[5, DAY - 1]);
        assert_eq!(due(&fridays, 10), [(4, 5), (4, DAY - 1)]);
        assert!(
            week(DAILY, &[0]).due((MONDAY - 1, 0)),
            "Sunday's first"
        );
        let noon = || Hours::At(vec![720]);
        let from = MONDAY as u32 + 1;
        let third = routine(Days::Every(3, from), noon());
        assert_eq!(due(&third, 9), [(1, 720), (4, 720), (7, 720)]);
        let ends = routine(Days::Month(LAST | 1), noon());
        assert_eq!(
            due(&ends, 60),
            [(22, 720), (23, 720), (52, 720), (53, 720)]
        );
        let work = Hours::Every(240, 540, 1020);
        let hours = routine(Days::Week(DAILY), work);
        assert_eq!(due(&hours, 1), [(0, 540), (0, 780), (0, 1020)]);
        let round = Hours::Every(20, 0, DAY - 1);
        assert_eq!(round.minutes().len(), 72);
        assert_eq!(round.minutes()[71], 23 * 60 + 40);
    }

    #[test]
    fn when_it_runs_is_told_in_a_few_words_with_whose_clock_it_goes_by() {
        let (full, half) = (Clock::Full, Clock::Half);
        let every = Hours::Every;
        let daily = Days::Week(DAILY);
        let seven = || Hours::At(vec![420]);
        let told = |days, hours, clock| routine(days, hours).when(clock);
        [
            (
                daily,
                seven(),
                full,
                "Every day at 07:00, New York time",
            ),
            (
                Days::Week(WORK),
                Hours::At(vec![420, 1110]),
                full,
                "Weekdays at 07:00 and 18:30, New York time",
            ),
            (
                Days::Week(0b100_0101),
                Hours::At(vec![0]),
                half,
                "Mondays, Wednesdays and Sundays at 12:00 AM, New York time",
            ),
            (
                daily,
                every(20, 0, DAY - 1),
                full,
                "Every 20 minutes",
            ),
            (daily, every(60, 0, DAY - 1), full, "Every hour"),
            (
                daily,
                every(360, 60, DAY - 1),
                full,
                "Every 6 hours from 01:00, New York time",
            ),
            (
                Days::Week(WORK),
                every(20, 540, 1020),
                half,
                "Every 20 minutes from 9:00 AM to 5:00 PM on weekdays, New \
                 York time",
            ),
            (
                Days::Every(3, 0),
                seven(),
                full,
                "Every 3 days at 07:00, New York time",
            ),
            (
                Days::Every(14, MONDAY as u32),
                seven(),
                full,
                "Every other Monday at 07:00, New York time",
            ),
            (
                Days::Month(0b10_0000_0000_0001 | LAST),
                seven(),
                full,
                "The 1st, the 14th and the last day of the month at 07:00, \
                 New York time",
            ),
        ]
        .into_iter()
        .for_each(|(days, hours, clock, says)| {
            assert_eq!(told(days, hours, clock), says);
        });
        let nowhere = Routine {
            zone: String::new(),
            ..week(DAILY, &[420])
        };
        assert_eq!(nowhere.when(full), "Every day at 07:00");
        assert_eq!(super::told("UTC"), "UTC");
    }

    #[test]
    fn the_most_of_when_it_runs_is_told_first_and_the_rest_after() {
        let every = Hours::Every;
        let daily = Days::Week(DAILY);
        let work = Days::Week(WORK);
        let four = Hours::At(vec![420, 540, 720, 1110]);
        let seven = || Hours::At(vec![420]);
        [
            (
                work,
                every(45, 585, 1020),
                [
                    "Every 45 minutes",
                    "Weekdays, 09:45 to 17:00, New York time",
                ],
            ),
            (
                daily,
                every(360, 60, DAY - 1),
                ["Every 6 hours", "From 01:00, New York time"],
            ),
            (
                daily,
                every(20, 0, DAY - 1),
                ["Every 20 minutes", ""],
            ),
            (
                work,
                seven(),
                ["Weekdays at 07:00", "New York time"],
            ),
            (
                work,
                four,
                [
                    "Weekdays",
                    "07:00, 09:00, 12:00, 18:30, New York time",
                ],
            ),
            (
                Days::Every(2, MONDAY as u32),
                seven(),
                [
                    "Every other day at 07:00",
                    "From 9 March, New York time",
                ],
            ),
        ]
        .into_iter()
        .for_each(|(days, hours, told)| {
            let (head, rest) = routine(days, hours).pace(Clock::Full);
            assert_eq!([head, rest], told);
        });
    }

    #[test]
    fn one_that_says_only_what_it_always_could_is_written_as_it_was() {
        let plain = Routine {
            on: Some(DeviceID::new([3; 16])),
            zone: String::new(),
            ..week(WORK, &[420])
        };
        let mut w = Writer::new();
        w.put(&(1_u16, "News".to_owned()));
        w.put(&("What is new?".to_owned(), WORK));
        w.put(&(vec![420_u16], DocID::new([1; 16])));
        w.put(&(Params::default(), plain.on));
        assert_eq!(bytes(&plain), w.finish());
        let said = Routine {
            zone: "Europe/Oslo".into(),
            ..plain.clone()
        };
        let every = Routine {
            hours: Hours::Every(20, 0, DAY - 1),
            on: None,
            ..plain.clone()
        };
        [plain, said, every]
            .into_iter()
            .for_each(|one| assert_eq!(whole(&bytes(&one)), Ok(one)));
    }

    proptest! {
        #[test]
        fn a_day_and_its_date_say_the_same(at in -30_000_i64..80_000) {
            let (year, month, date) = dated(at);
            prop_assert_eq!(day(year, month, date), Some(at));
            let (_, _, next) = dated(at + 1);
            prop_assert!(next == date + 1 || next == 1);
        }
    }

    #[test]
    fn a_run_has_one_ticket_of_its_own() {
        let (one, two) = (DeviceID::new([1; 16]), DeviceID::new([2; 16]));
        let news = week(DAILY, &[420]);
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
