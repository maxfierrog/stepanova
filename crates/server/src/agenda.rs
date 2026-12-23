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

use crate::shelf::clipped;
use crate::tools::identified;
use crate::tools::said;

/* CONSTANTS */

/// The most jobs a tablet has, and the most characters of the title and of
/// the words of one.
const JOBS: usize = 20;
const TITLE: usize = 60;
const WORDS: usize = 4_000;

/* IMPLEMENTATIONS */

/// The job of `profile` that `args` name, as they would have it, for the
/// tablet and the session of `asker`: a new one if there is none so called,
/// or none if they take it away.
pub(crate) fn set(
    profile: &Profile,
    (title, args): (&str, &Value),
    asker: (DeviceID, DocID),
) -> Result<Piece> {
    let known = profile
        .routines
        .iter()
        .find(|routine| {
            routine.title.to_lowercase() == title.trim().to_lowercase()
        });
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
    let routine = altered(before, args, asker)
        .with_context(|| format!("The job {title:?}"))?;
    Ok(Piece::Routine(routine.id, Some(routine)))
}

/// The jobs of `profile`, for the agent, one that runs on `device` being
/// on.
pub(crate) fn told(profile: &Profile, device: DeviceID) -> String {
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
            format!(
                "\n- {title:?}, {on}: {when}, {asks}, answered in the session \
                 {session}, asked: {words:?}"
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
        title: clipped(title.trim(), TITLE),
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
    let words = |name: &str, most| {
        said(args, name).map(|words| clipped(words.trim(), most))
    };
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
        title: words("title", TITLE).unwrap_or(routine.title),
        words: words("words", WORDS).unwrap_or(routine.words),
        days: match args.get("days") {
            Some(given) => days(given)?,
            None => routine.days,
        },
        times: match args.get("times") {
            Some(given) => times(given)?,
            None => routine.times,
        },
        session: match named("session") {
            Some(session) => identified(session)?,
            None => routine.session,
        },
        on: match args["on"].as_bool() {
            Some(on) => on.then_some(device),
            None => routine.on,
        },
        id: routine.id,
        params,
    };
    if routine.words.is_empty() {
        bail!("needs words, what you are to be asked each time.");
    }
    if routine.times.is_empty() {
        bail!("needs times, such as [\"07:00\"].");
    }
    Ok(routine)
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
