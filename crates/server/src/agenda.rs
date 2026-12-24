//! # Agenda Module
//!
//! The scheduled jobs of a tablet, in the words the agent reads and offers
//! them in: what each asks, on which days and at which times, and the
//! session its answers go to. A job is made, changed and taken away as a
//! preset is, by its title.

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use serde_json::Value;
use stepanova_core::config::Piece;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Profile;
use stepanova_core::routine::DAILY;
use stepanova_core::routine::DAY;
use stepanova_core::routine::DAYS;
use stepanova_core::routine::Routine;
use stepanova_core::routine::TIMES;
use stepanova_core::routine::WORK;
use stepanova_core::session::Effort;
use stepanova_core::session::Tier;
use stepanova_core::words::alike;

use crate::Service;
use crate::tools::Kind;
use crate::tools::fits;
use crate::tools::said;
use crate::work::flat;
use crate::work::unseen;

/* CONSTANTS */

/// The most jobs a tablet has, and the most characters of the title and of
/// the words of one.
const JOBS: usize = 20;
const TITLE: usize = 60;
const WORDS: usize = 100_000;
/// What is said of a job.
const SAYS: [Kind; 1] = [(
    "job",
    &[
        "remove", "effort", "title", "words", "times", "model", "days", "on",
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
    match jobs.is_empty() {
        true => "Scheduled jobs: none".into(),
        false => format!("Scheduled jobs:{jobs}"),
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
            .vacant()
            .context("There are as many jobs as there may be.")?,
        title: flat(title),
        params: profile.settings.asks,
        words: String::new(),
        times: Vec::new(),
        on: Some(device),
        days: DAILY,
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
    let routine = Routine {
        title: named("title").map_or(routine.title, flat),
        words: named("words").map_or(routine.words, shown),
        days: match args.get("days") {
            Some(given) => days(given)?,
            None => routine.days,
        },
        times: match args.get("times") {
            Some(given) => times(given)?,
            None => routine.times,
        },
        on: match args["on"].as_bool() {
            Some(on) => on.then_some(device),
            None => routine.on,
        },
        params,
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
    if routine.times.is_empty() {
        bail!("needs times, such as [\"07:00\"].");
    }
    Ok(routine)
}

/// `words` with nothing in them that the user, who is to agree to them, does
/// not see.
fn shown(words: &str) -> String {
    words.replace(|c| c != '\n' && unseen(c), "")
}

/// The days of the week `given` names, by their bits.
fn days(given: &Value) -> Result<u16> {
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
        Value::String(all) if all == "every day" => Some(DAILY),
        Value::String(all) if all == "weekdays" => Some(WORK),
        Value::Array(names) if !names.is_empty() => names
            .iter()
            .map(one)
            .try_fold(0, |set, day| Some(set | day?)),
        _ => None,
    };
    set.context(
        "runs on \"every day\", on \"weekdays\", or on a list of days, such \
         as [\"Monday\", \"Friday\"].",
    )
}

/// The times of the day `given` lists, in minutes, in order.
fn times(given: &Value) -> Result<Vec<u16>> {
    let one = |time: &Value| {
        let (hour, minute) = time
            .as_str()?
            .trim()
            .split_once(':')?;
        let (hour, minute): (u16, u16) =
            (hour.parse().ok()?, minute.parse().ok()?);
        let time = hour
            .checked_mul(60)?
            .checked_add(minute)?;
        (minute < 60 && time < DAY).then_some(time)
    };
    let mut times = given
        .as_array()
        .filter(|times| (1..=TIMES).contains(&times.len()))
        .and_then(|times| {
            times
                .iter()
                .map(one)
                .collect::<Option<Vec<u16>>>()
        })
        .with_context(|| {
            format!(
                "runs at a list of 1 to {TIMES} times from \"00:00\" to \
                 \"23:59\"."
            )
        })?;
    times.sort_unstable();
    times.dedup();
    Ok(times)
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
