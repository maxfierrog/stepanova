//! # Agenda Module
//!
//! The scheduled jobs of a tablet, in the words the agent reads and offers
//! them in: what each asks, on which days and at which times, by the clock of
//! which place, and the session its answers go to. A job is made, changed and
//! taken away as a preset is, by its title.

use std::slice;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use serde_json::Map;
use serde_json::Value;
use stepanova_core::config::Piece;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Profile;
use stepanova_core::routine::DAILY;
use stepanova_core::routine::DAY;
use stepanova_core::routine::DAYS;
use stepanova_core::routine::Days;
use stepanova_core::routine::Hours;
use stepanova_core::routine::LAST;
use stepanova_core::routine::LEAST;
use stepanova_core::routine::MOST;
use stepanova_core::routine::Routine;
use stepanova_core::routine::TIMES;
use stepanova_core::routine::WORK;
use stepanova_core::routine::day;
use stepanova_core::routine::length;
use stepanova_core::routine::told as named;
use stepanova_core::session::Effort;
use stepanova_core::session::Tier;
use stepanova_core::words::alike;

use crate::Service;
use crate::routines::now;
use crate::routines::today;
use crate::settings::zoned;
use crate::tools::Kind;
use crate::tools::fits;
use crate::tools::said;
use crate::work::flat;
use crate::work::free;
use crate::work::unseen;

/* CONSTANTS */

/// The most jobs a tablet has, and the most characters of the title and of
/// the words of one.
const JOBS: usize = 20;
const TITLE: usize = 60;
const WORDS: usize = 100_000;
/// What is said of the days and the hours of one that says neither which
/// they are.
const ROUND: [&str; 3] = ["every", "from", "to"];
/// What an interval of days, and one of the day, is said in, each with how
/// many of the first it is.
const SPANS: [(&str, u16); 2] = [("day", 1), ("week", 7)];
const UNITS: [(&str, u16); 4] = [
    ("minute", 1),
    ("min", 1),
    ("hour", 60),
    ("hr", 60),
];
/// What is said of a job.
const SAYS: [Kind; 1] = [(
    "job",
    &[
        "remove", "effort", "title", "words", "times", "model", "days", "zone",
        "on",
    ],
)];

/* IMPLEMENTATIONS */

impl Service {
    /// The sessions the jobs of `profile` answer in that are deleted.
    pub(crate) fn gone(&self, profile: &Profile) -> Result<Vec<DocID>> {
        let db = self.tables();
        let mut gone = Vec::new();
        for routine in &profile.routines {
            if db.head(routine.session)?.is_none() {
                gone.push(routine.session);
            }
        }
        Ok(gone)
    }
}

/// The job of `profile` that `args` name, as they would have it, for the
/// tablet and the session of `asker`, which it answers in if its own is one
/// of those `gone`: a new one if there is none so called, or none if they
/// take it away.
pub(crate) fn set(
    profile: &Profile,
    (title, args): (&str, &Value),
    asker: (DeviceID, DocID),
    gone: &[DocID],
) -> Result<Piece> {
    let args = &fits(args, &SAYS)?;
    let known = profile
        .routines
        .iter()
        .find(|routine| alike(&routine.title, title.trim()));
    if args["remove"] == true {
        let id = known
            .map(|routine| routine.id)
            .with_context(|| format!("There is no job {title:?}."))?;
        return Ok(Piece::Routine(id, None));
    }
    let blank = || fresh(profile, title, asker);
    let before = known
        .cloned()
        .map_or_else(blank, Ok)?;
    let mut routine = altered(before, args, asker)
        .with_context(|| format!("The job {title:?}"))?;
    let other = profile
        .routines
        .iter()
        .any(|other| {
            other.id != routine.id && alike(&other.title, &routine.title)
        });
    if other {
        bail!("There is a job {:?} already.", routine.title);
    }
    if gone.contains(&routine.session) {
        routine.session = asker.1;
    }
    Ok(Piece::Routine(routine.id, Some(routine)))
}

/// `routine`, of a file from elsewhere, as `profile` can have it beside its
/// own, for the tablet and the session of `asker`, if it is like those the
/// agent may offer.
pub(crate) fn taken(
    profile: &Profile,
    routine: &Routine,
    asker: (DeviceID, DocID),
) -> Result<Routine> {
    let known = |title: &str| {
        profile
            .routines
            .iter()
            .any(|routine| alike(&routine.title, title))
    };
    let title = flat(&routine.title);
    ensure!(!title.is_empty(), "The job has no title.");
    let zone = match routine.zone.as_str() {
        "" => profile.zone.clone(),
        name => zoned(name)
            .with_context(|| format!("There is no time zone {name:?}."))?,
    };
    let blank = fresh(
        profile,
        &free(&title, "", |title| !known(title)),
        asker,
    )?;
    let words = shown(&routine.words);
    ensure!(
        !words.trim().is_empty(),
        "The job {title:?} asks nothing."
    );
    ensure!(
        title.chars().count() <= TITLE && words.chars().count() <= WORDS,
        "The job {title:?} is longer than one may be."
    );
    ensure!(
        runs(&routine.hours, routine.days),
        "The job {title:?} has no times it could run at."
    );
    Ok(Routine {
        hours: routine.hours.clone(),
        params: routine.params,
        days: routine.days,
        words,
        zone,
        ..blank
    })
}

/// The jobs of `profile`, for the agent, one that runs on `device` being
/// on, and one whose session is one of those `gone` answering nowhere.
pub(crate) fn told(
    profile: &Profile,
    device: DeviceID,
    gone: &[DocID],
) -> String {
    let jobs: String = profile
        .routines
        .iter()
        .map(|routine| {
            let Routine {
                session,
                params,
                title,
                words,
                ..
            } = routine;
            let on = match routine.on == Some(device) {
                false => "off",
                true => "on",
            };
            let (when, asks) = (routine.when(Clock::Full), params.label());
            let lost = match gone.contains(session) {
                true => {
                    ", which is deleted, so it does not run until it is \
                     changed, and answers where that was asked"
                },
                false => "",
            };
            format!(
                "\n- {title:?}, {on}: {when}, {asks}, answered in the session \
                 {session}{lost}, asked: {words:?}"
            )
        })
        .collect();
    let zone = &profile.zone;
    let here = match zone.is_empty() {
        false => format!(" (the tablet is at {}, {zone})", named(zone)),
        true => String::new(),
    };
    match jobs.is_empty() {
        true => format!("Scheduled jobs{here}: none"),
        false => format!("Scheduled jobs{here}:{jobs}"),
    }
}

/// A job of `profile` called `title` that says nothing yet, on for the
/// tablet of `asker`, its answers for that session.
fn fresh(
    profile: &Profile,
    title: &str,
    (device, session): (DeviceID, DocID),
) -> Result<Routine> {
    if profile.routines.len() >= JOBS {
        bail!("There are {JOBS} jobs, as many as there may be.");
    }
    Ok(Routine {
        id: profile
            .offered()
            .context("There are as many jobs as there may be.")?,
        title: flat(title),
        params: profile.settings.asks,
        words: String::new(),
        hours: Hours::At(Vec::new()),
        zone: profile.zone.clone(),
        days: Days::Week(DAILY),
        on: Some(device),
        session,
    })
}

/// `routine` once it is as `args` say.
fn altered(
    routine: Routine,
    args: &Value,
    (device, _): (DeviceID, DocID),
) -> Result<Routine> {
    let named = |name: &str| said(args, name);
    let tier = named("model")
        .map(|to| {
            Tier::ALL
                .into_iter()
                .find(|tier| tier.name() == to)
                .with_context(|| format!("has no model {to:?}."))
        })
        .transpose()?;
    let effort = named("effort")
        .map(|to| {
            Effort::ALL
                .into_iter()
                .find(|effort| effort.name() == to)
                .with_context(|| format!("has no effort {to:?}."))
        })
        .transpose()?;
    let mut params = routine.params;
    params.tier = tier.unwrap_or(params.tier);
    params.effort = effort.unwrap_or(params.effort);
    let zone = match named("zone") {
        Some(name) => zoned(name).with_context(|| {
            format!("has no time zone {name:?}: \"Europe/Paris\" is one.")
        })?,
        None => routine.zone,
    };
    let today = today(&zone, now());
    let routine = Routine {
        title: named("title").map_or(routine.title, flat),
        words: named("words").map_or(routine.words, shown),
        days: match args.get("days") {
            Some(given) => days(given, today)?,
            None => routine.days,
        },
        hours: match args.get("times") {
            Some(given) => times(given)?,
            None => routine.hours,
        },
        on: match args["on"].as_bool() {
            Some(on) => on.then_some(device),
            None => routine.on,
        },
        params,
        zone,
        ..routine
    };
    if routine.words.is_empty() {
        bail!("needs words, what you are to be asked each time.");
    }
    [
        ("title", &routine.title, TITLE),
        ("words", &routine.words, WORDS),
    ]
    .into_iter()
    .filter(|(name, ..)| *name == "title" || named(name).is_some())
    .map(|(name, text, most)| (name, text.chars().count(), most))
    .find(|(_, long, most)| long > most)
    .map_or(Ok(()), |(name, long, most)| {
        bail!("has {name} of {long} characters, and {most} is the most.")
    })?;
    if routine.hours.minutes().is_empty() {
        bail!("needs times, such as [\"07:00\"].");
    }
    Ok(routine)
}

/// Whether the agent may have a job run at `hours` on `days`.
fn runs(hours: &Hours, days: Days) -> bool {
    let day = match days {
        Days::Month(set) => set != 0,
        Days::Every(step, _) => (1..=MOST).contains(&step),
        Days::Week(set) => (1..=DAILY).contains(&set),
    };
    let hour = match hours {
        Hours::Every(step, from, to) => {
            (LEAST..=DAY).contains(step) && from <= to && *to < DAY
        },
        Hours::At(times) => {
            (1..=TIMES).contains(&times.len())
                && times.is_sorted_by(|one, two| one < two)
                && times
                    .iter()
                    .all(|time| *time < DAY)
        },
    };
    day && hour
}

/// `words` with nothing in them that the user, who is to agree to them, does
/// not see.
fn shown(words: &str) -> String {
    words.replace(|c| c != '\n' && unseen(c), "")
}

/// The days `given` says, those counted from one that it does not say being
/// counted from `today`.
fn days(given: &Value, today: i64) -> Result<Days> {
    let one = |name: &Value| {
        let name = name
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        DAYS.iter()
            .position(|day| {
                name.len() >= 3
                    && day
                        .to_lowercase()
                        .starts_with(name.trim_end_matches('s'))
            })
            .map(|n| 1 << n)
    };
    let set = match given {
        Value::String(all) if all == "every day" => Some(Days::Week(DAILY)),
        Value::String(all) if all == "weekdays" => Some(Days::Week(WORK)),
        Value::Array(names) if !names.is_empty() => names
            .iter()
            .map(one)
            .try_fold(0, |set, day| Some(set | day?))
            .map(Days::Week),
        Value::Object(said) if said.contains_key("dates") => {
            dates(&said["dates"]).map(Days::Month)
        },
        Value::Object(said) if said.contains_key("every") => {
            return every(given, today);
        },
        _ => None,
    };
    set.context(
        "runs on \"every day\", on \"weekdays\", on a list of days such as \
         [\"Monday\", \"Friday\"], every few days, {\"every\": 3, \"from\": \
         \"2026-12-24\"}, or on dates of the month, {\"dates\": [1, 15, \
         \"last\"]}.",
    )
}

/// The dates of the month `given` lists, by their bits.
fn dates(given: &Value) -> Option<u32> {
    let one = |date: &Value| match (count(date), date.as_str()) {
        (Some(date @ 1..=31), _) => Some(1 << (date - 1)),
        (_, Some("last")) => Some(LAST),
        _ => None,
    };
    given
        .as_array()
        .filter(|dates| !dates.is_empty())?
        .iter()
        .map(one)
        .try_fold(0, |set, date| Some(set | date?))
}

/// Every so many days, as `given` says it, from the day it does, or `today`.
fn every(given: &Value, today: i64) -> Result<Days> {
    let step = total(&given["every"], &SPANS)
        .filter(|step| (1..=MOST).contains(step))
        .with_context(|| {
            format!(
                "runs every so many days or weeks, up to {MOST} days, not \
                 {}; for months, give the dates.",
                given["every"]
            )
        })?;
    let from = match given
        .get("from")
        .filter(|from| !from.is_null())
    {
        Some(from) => from
            .as_str()
            .and_then(dated)
            .with_context(|| {
                format!("counts from a day such as \"2026-12-24\", not {from}.")
            })?,
        None => today,
    };
    Ok(match step {
        1 => Days::Week(DAILY),
        step => Days::Every(step, u32::try_from(from)?),
    })
}

/// The day `name` is, counted since 1970, if it is one.
fn dated(name: &str) -> Option<i64> {
    let mut parts = name.splitn(3, '-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let date = parts.next()?.parse().ok()?;
    (1970..=9999)
        .contains(&year)
        .then(|| day(year, month, date))
        .flatten()
}

/// The number `given` is, or begins with.
fn count(given: &Value) -> Option<u64> {
    let words = given.as_str().unwrap_or_default();
    let first = words
        .split_whitespace()
        .next()
        .and_then(|word| word.parse().ok());
    given.as_u64().or(first)
}

/// How many of the first of `units` `given` comes to, a whole number of them:
/// a number of those, or words such as "1 hour 30 minutes".
fn total(given: &Value, units: &[(&str, u16)]) -> Option<u16> {
    let words = given.as_str().unwrap_or_default();
    let plain = given
        .as_f64()
        .or(words.trim().parse().ok());
    let words = words.to_lowercase();
    let summed = || {
        let (sum, left) = words
            .split([' ', ','])
            .filter(|word| !word.is_empty() && *word != "and")
            .try_fold((0.0, None), |(sum, many), word| {
                if let Ok(more) = word.parse::<f64>() {
                    return many
                        .is_none()
                        .then_some((sum, Some(more)));
                }
                let one = word.trim_end_matches('s');
                let (_, size) = units
                    .iter()
                    .find(|(unit, _)| *unit == one)?;
                Some((sum + many.unwrap_or(1.0) * f64::from(*size), None))
            })?;
        left.is_none().then_some(sum)
    };
    let all = plain.or_else(summed)?;
    let whole =
        all.fract() == 0.0 && (0.0..=f64::from(u16::MAX)).contains(&all);
    whole.then_some(all as u16)
}

/// The minute of the day `time` is, as "07:00" is.
fn minute(time: &str) -> Option<u16> {
    let (hour, minute) = time.trim().split_once(':')?;
    let (hour, minute): (u16, u16) = (hour.parse().ok()?, minute.parse().ok()?);
    let time = hour
        .checked_mul(60)?
        .checked_add(minute)?;
    (minute < 60 && time < DAY).then_some(time)
}

/// The times of the day `given` says: those it lists, in order, or every so
/// often.
fn times(given: &Value) -> Result<Hours> {
    if given.get("every").is_some() {
        return round(given);
    }
    let one = slice::from_ref(given);
    let mut times = given
        .as_array()
        .map_or(one, Vec::as_slice)
        .iter()
        .map(|time| minute(time.as_str()?))
        .collect::<Option<Vec<u16>>>()
        .filter(|times| (1..=TIMES).contains(&times.len()))
        .with_context(|| {
            format!(
                "runs at a list of 1 to {TIMES} times from \"00:00\" to \
                 \"23:59\", or every so often, {{\"every\": \"20 minutes\", \
                 \"from\": \"09:00\", \"to\": \"17:00\"}}."
            )
        })?;
    times.sort_unstable();
    times.dedup();
    Ok(even(&times).unwrap_or(Hours::At(times)))
}

/// What `times` are if they go round the clock evenly: every so many minutes.
fn even(times: &[u16]) -> Option<Hours> {
    let step = DAY / times.len() as u16;
    let even = times.len() > 2
        && usize::from(step) * times.len() == usize::from(DAY)
        && times
            .windows(2)
            .all(|pair| pair[1] - pair[0] == step);
    even.then(|| Hours::Every(step, times[0], DAY - 1))
}

/// Every so many minutes or hours, as `given` says it: from when to when, or
/// all day long, which that has to go into.
fn round(given: &Value) -> Result<Hours> {
    if let Some(other) = given
        .as_object()
        .into_iter()
        .flat_map(Map::keys)
        .find(|word| !ROUND.contains(&&***word))
    {
        bail!("has times that say {other:?}, beside every, from and to.");
    }
    let every = &given["every"];
    let step = total(every, &UNITS)
        .with_context(|| {
            format!(
                "runs every so many minutes or hours, such as \"90 minutes\" \
                 or \"2 hours\", not {every}."
            )
        })
        .map(Some)?
        .filter(|step| (LEAST..DAY).contains(step))
        .with_context(|| {
            format!("runs at most every {LEAST} minutes, and once a day.")
        })?;
    let at = |name: &str| {
        given
            .get(name)
            .filter(|time| !time.is_null())
            .map(|time| {
                time.as_str()
                    .and_then(minute)
                    .with_context(|| {
                        format!(
                            "runs {name} a time such as \"09:00\", not {time}."
                        )
                    })
            })
            .transpose()
    };
    let (from, to) = (at("from")?, at("to")?);
    let hours = Hours::Every(step, from.unwrap_or(0), to.unwrap_or(DAY - 1));
    if hours.minutes().len() < 2 {
        bail!("runs but once from then to then: give that time instead.");
    }
    if to.is_none() && !DAY.is_multiple_of(step) {
        bail!(
            "runs every {}, which does not go into a day: give from when to \
             when, or another step.",
            length(step)
        );
    }
    Ok(hours)
}

#[cfg(test)]
mod test {
    use super::*;

    use serde_json::json;

    use crate::tools::test::spells;

    const ASKER: (DeviceID, DocID) =
        (DeviceID::new([1; 16]), DocID::new([2; 16]));

    #[test]
    fn the_agent_is_told_every_word_a_job_is_made_of() {
        assert!(spells("bubble", &SAYS));
    }

    #[test]
    fn a_job_is_as_it_is_written_or_not_at_all() {
        let made = |more: Value| {
            let mut args = json!({ "times": ["07:00"], "words": "New?" });
            let with = more.as_object().unwrap().clone();
            args.as_object_mut()
                .unwrap()
                .extend(with);
            args["job"] = "Rivers".into();
            let profile = Profile::default();
            set(&profile, ("Rivers", &args), ASKER, &[])
        };
        let off = made(json!({ "on": "false" })).unwrap();
        let Piece::Routine(_, Some(off)) = off else {
            panic!("a job: {off:?}");
        };
        assert_eq!(off.on, None, "in words too");
        let why = |more| format!("{:#}", made(more).unwrap_err());
        let other = why(json!({ "day": ["Friday"] }));
        assert!(
            other.contains("\"day\" does not go with"),
            "{other}"
        );
        let long = why(json!({ "words": "я".repeat(WORDS + 1) }));
        assert!(long.contains("100001 characters"), "{long}");
        assert!(made(json!({ "words": "я".repeat(WORDS) })).is_ok());
    }

    #[test]
    fn a_job_runs_at_any_interval_by_the_clock_of_its_place() {
        let profile = Profile {
            zone: "America/New_York".into(),
            ..Profile::default()
        };
        let made = |more: Value| {
            let mut args = json!({ "words": "New?", "job": "Rivers" });
            let with = more.as_object().unwrap().clone();
            args.as_object_mut()
                .unwrap()
                .extend(with);
            match set(&profile, ("Rivers", &args), ASKER, &[])? {
                Piece::Routine(_, Some(job)) => Ok(job.when(Clock::Full)),
                other => bail!("no job: {other:?}"),
            }
        };
        let seven = "07:00";
        [
            (
                json!({ "times": { "every": "20 minutes" } }),
                "Every 20 minutes",
            ),
            (
                json!({ "times": { "every": "6 hours", "from": "01:00" } }),
                "Every 6 hours from 01:00, New York time",
            ),
            (
                json!({ "times": ["01:00", "19:00", "07:00", "13:00"] }),
                "Every 6 hours from 01:00, New York time",
            ),
            (
                json!({ "times": ["07:00", "19:00"] }),
                "Every day at 07:00 and 19:00, New York time",
            ),
            (
                json!({
                    "times": { "every": "hour", "from": "9:00", "to": "17:00" },
                    "days": "weekdays",
                    "zone": "europe/paris"
                }),
                "Every hour from 09:00 to 17:00 on weekdays, Paris time",
            ),
            (
                json!({ "times": { "every": "1 hour 30 minutes" } }),
                "Every 90 minutes from 00:00, New York time",
            ),
            (
                json!({ "times": { "every": "1.5 hours", "from": null } }),
                "Every 90 minutes from 00:00, New York time",
            ),
            (
                json!({ "times": seven, "days": { "every": 3 } }),
                "Every 3 days at 07:00, New York time",
            ),
            (
                json!({
                    "days": { "every": "2 weeks", "from": "2026-12-25" },
                    "times": seven
                }),
                "Every other Friday at 07:00, New York time",
            ),
            (
                json!({
                    "days": { "every": 14, "from": "2026-12-25" },
                    "times": [seven]
                }),
                "Every other Friday at 07:00, New York time",
            ),
            (
                json!({ "days": { "dates": [1, "last"] }, "times": [seven] }),
                "The 1st and the last day of the month at 07:00, New York \
                 time",
            ),
        ]
        .into_iter()
        .for_each(|(more, says)| {
            assert_eq!(made(more.clone()).unwrap(), says, "{more}");
        });
        [
            json!({ "times": { "every": "2 minutes" } }),
            json!({ "times": { "every": "50 minutes" } }),
            json!({ "times": { "every": "5 moons" } }),
            json!({ "times": { "every": "two hours" } }),
            json!({ "times": { "every": "half an hour" } }),
            json!({ "times": { "every": "1 hour", "from": 9, "to": 17 } }),
            json!({ "times": seven, "days": { "every": "1 month" } }),
            json!({ "times": seven, "days": { "every": 2, "from": 20 } }),
            json!({ "times": { "every": "1 hour", "till": "09:00" } }),
            json!({ "times": { "every": "6 hours", "to": "05:00" } }),
            json!({ "times": seven, "days": { "every": 0 } }),
            json!({ "times": seven, "days": { "dates": [32] } }),
            json!({
                "days": { "every": 2, "from": "2026-02-30" },
                "times": seven
            }),
            json!({ "times": seven, "zone": "Mars/Olympus" }),
        ]
        .into_iter()
        .for_each(|more| assert!(made(more.clone()).is_err(), "{more}"));
        let told = told(&profile, ASKER.0, &[]);
        assert!(
            told.contains("New York time, America/New_York"),
            "{told}"
        );
    }

    #[test]
    fn a_job_has_a_title_of_its_own_and_a_session_that_is_there() {
        let mut profile = Profile::default();
        for title in ["Rivers", "Lakes"] {
            let args = json!({ "times": ["07:00"], "words": title });
            let job = set(&profile, (title, &args), ASKER, &[]).unwrap();
            profile.put(job);
        }
        let taken = json!({ "title": "rivers" });
        assert!(set(&profile, ("Lakes", &taken), ASKER, &[]).is_err());
        let here = (ASKER.0, DocID::new([3; 16]));
        let later = json!({ "times": ["08:00"] });
        let answers = |gone: &[DocID]| {
            let job = set(&profile, ("Lakes", &later), here, gone).unwrap();
            match job {
                Piece::Routine(_, Some(job)) => job.session,
                other => panic!("a job: {other:?}"),
            }
        };
        assert_eq!(answers(&[]), ASKER.1, "where it did");
        assert_eq!(answers(&[ASKER.1]), here.1);
        let told = |gone: &[DocID]| told(&profile, ASKER.0, gone);
        assert!(!told(&[]).contains("deleted"));
        assert!(told(&[ASKER.1]).contains("which is deleted"));
    }
}
