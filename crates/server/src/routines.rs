//! # Routines Module
//!
//! What the agent is asked at set times. A few times a minute the server looks
//! at how each tablet is set. A run is due once the clock of the place that a
//! routine goes by, which is on for the tablet, reached a time of it, if the
//! routine said so by then, which the versions of the tablet's settings tell.
//! Of the runs missed, as when the server was off, the latest alone is made up
//! for. Each has a ticket made of the routine and the time on that clock, so
//! none runs twice. A few run at once, and one in each session, which reads
//! what those before it said, though the tablet has yet to fetch it. One that
//! fails is tried again until the next is due, a few times at most, unless it
//! would only fail again, and then what is delivered is why. None runs once
//! half of the day's tokens are spent, or for a tablet long gone. The answer
//! waits under its ticket, and the news tells the tablet of it, which puts it
//! in the session: only the tablet writes there.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::iter;
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use anyhow::Result;
use stepanova_core::codec::open;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Profile;
use stepanova_core::routine::DAYS;
use stepanova_core::routine::MONTHS;
use stepanova_core::routine::MOST;
use stepanova_core::routine::Routine;
use stepanova_core::routine::hour;
use stepanova_core::session;
use stepanova_core::session::Answer;
use stepanova_core::session::Asked;
use stepanova_core::session::Reply;
use stepanova_core::version;
use stepanova_core::wire::Item;
use stepanova_core::wire::JobState;
use tz::DateTime;
use tz::TimeZone;
use tz::UtcDateTime;
use tz::datetime::FoundDateTimeKind;

use crate::Service;
use crate::agent::Lookups;
use crate::agent::Part;
use crate::agent::Prompt;
use crate::agent::repeated;
use crate::db::Db;
use crate::erase;
use crate::jobs::Asker;
use crate::jobs::COSTLY;
use crate::jobs::DECLINED;
use crate::jobs::LONG;
use crate::jobs::STEPS;
use crate::locked;
use crate::log;
use crate::settings::zoned;

/* CONSTANTS */

/// How often the server looks at what is due.
const LOOK: Duration = Duration::from_secs(20);
/// How often it removes what was let go of.
const TIDY: Duration = Duration::from_secs(60 * 60);
/// How many seconds after a run failed it is tried again, each time.
const RESTS: [i64; 3] = [600, 3_600, 4 * 3_600];
/// Why a run failed that would only fail again.
const VAIN: [&str; 4] = [DECLINED, COSTLY, STEPS, LONG];
/// How much of the day's tokens, in hundredths, are spent before runs wait
/// for the next day: the rest is for what the person asks.
const SHARE: u64 = 50;
/// How many runs the server carries out at once.
const ABREAST: usize = 2;
/// How many seconds a run missed is made up for, and a tablet not seen has
/// its routines run.
const LATE: i64 = 7 * SECONDS;
/// The seconds of a day.
const SECONDS: i64 = 86_400;

/* API STRUCTURES */

/// Keeps the time for the routines of every tablet.
pub struct Keeper {
    under: Vec<Run>,
    agendas: BTreeMap<DeviceID, Agenda>,
    /// Until when each run, or version of how a tablet is set, that may have
    /// failed is left alone, in seconds since 1970.
    rests: BTreeMap<Hash, i64>,
    service: Arc<Service>,
}

/* STRUCTURES */

/// The routines a tablet has on, as version `head` of how it is set has them,
/// and how it counts hours.
struct Agenda {
    routines: Vec<Timed>,
    clock: Clock,
    head: Hash,
}

/// A routine, the time zone it goes by, and since when it runs as it does, in
/// seconds since 1970.
struct Timed {
    routine: Routine,
    zone: TimeZone,
    since: i64,
}

/// A run under way.
struct Run {
    /// What carries it out.
    thread: JoinHandle<()>,
    /// The session it answers in.
    session: DocID,
    ticket: Hash,
    /// How many seconds it is left alone once it ended.
    rest: i64,
}

/// A time a routine is to run at.
struct Moment {
    /// It, on the clock the routine goes by.
    local: DateTime,
    /// The day, counted since 1970 on that clock, and the minute of it.
    of: (i64, u16),
    /// It, in seconds since 1970.
    at: i64,
}

/// A run that is due.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Due {
    pub(crate) routine: Routine,
    pub(crate) device: DeviceID,
    /// The day, on the clock the routine goes by: "Wednesday 23 December".
    pub(crate) day: String,
    /// The time of day, as the tablet tells it, and whose: "07:00, New York
    /// time".
    pub(crate) time: String,
    pub(crate) year: i32,
    pub(crate) ticket: Hash,
    /// The ticket it had before the clock a routine goes by was part of one.
    former: Hash,
    /// When it was begun, in seconds since 1970, and how many seconds after
    /// it failed it is tried again, if it is.
    begun: (i64, Option<i64>),
    /// When the routine is to run next, in seconds since 1970.
    next: i64,
    /// When it was to run, in seconds since 1970.
    at: i64,
}

/* IMPLEMENTATIONS */

impl Service {
    /// Asks the agent, from now on, what is to be asked at set times, until
    /// the server ends; and removes what a person let go of for good.
    pub fn attend(self: &Arc<Self>) {
        let service = Arc::clone(self);
        let mut keeper = Keeper::new(Arc::clone(self));
        thread::spawn(move || {
            let mut tidied = None;
            while !service
                .ending
                .load(Ordering::Relaxed)
            {
                keeper.look(now());
                service.shut();
                if tidied.is_none_or(|at: Instant| at.elapsed() > TIDY) {
                    erase::tidied(&service);
                    tidied = Some(Instant::now());
                }
                thread::sleep(LOOK);
            }
        });
    }
}

impl Keeper {
    /// One for the tablets of `service`.
    pub fn new(service: Arc<Service>) -> Self {
        Self {
            agendas: BTreeMap::new(),
            rests: BTreeMap::new(),
            under: Vec::new(),
            service,
        }
    }

    /// Begins the runs due `now` that can begin, the one due first before the
    /// others: how many are under way then. What fails is logged, and looked
    /// at again after a while.
    pub fn look(&mut self, now: i64) -> usize {
        self.rests
            .retain(|_, until| *until > now);
        self.under
            .extract_if(.., |run| run.thread.is_finished())
            .for_each(|run| {
                self.rests
                    .insert(run.ticket, now + run.rest);
            });
        let due = self
            .due(now)
            .inspect_err(|e| log(format_args!("routines: {e:#}")))
            .unwrap_or_default();
        due.into_iter().for_each(|due| {
            let (ticket, title) = (due.ticket, due.routine.title.clone());
            if let Err(e) = self.begin(due, now) {
                log(format_args!("routine {title:?}: {e:#}"));
                self.rests
                    .insert(ticket, now + RESTS[0]);
            }
        });
        self.under.len()
    }

    /// The latest run of each routine due by `now`, for each tablet seen
    /// lately.
    fn due(&mut self, now: i64) -> Result<Vec<Due>> {
        let tablets = self.service.tablets()?;
        tablets
            .iter()
            .for_each(|tablet| self.learn(*tablet, now));
        let mut due: Vec<Due> = tablets
            .iter()
            .filter(|(device, _)| self.service.lately(*device, now))
            .filter_map(|(device, _)| {
                Some((*device, self.agendas.get(device)?))
            })
            .flat_map(|(device, agenda)| agenda.due(device, now))
            .collect();
        due.sort_by_key(|due| due.at);
        Ok(due)
    }

    /// Learns what `device` has the agent asked, as version `head` of how it
    /// is set has it: nothing, if that does not read, which is logged.
    fn learn(&mut self, (device, head): (DeviceID, Hash), now: i64) {
        let known = self
            .agendas
            .get(&device)
            .is_some_and(|agenda| agenda.head == head);
        if known || self.rests.contains_key(&head) {
            return;
        }
        match self
            .service
            .agenda(device, head, now)
        {
            Ok(agenda) => {
                self.agendas.insert(device, agenda);
            },
            Err(e) => {
                log(format_args!("routines of {device}: {e:#}"));
                self.rests
                    .insert(head, now + RESTS[0]);
                self.agendas.remove(&device);
            },
        }
    }

    /// Begins what is `due`, unless it is done, rests, or has to wait for
    /// another to end.
    fn begin(&mut self, due: Due, now: i64) -> Result<()> {
        let session = due.routine.session;
        let busy = self.under.len() >= ABREAST
            || self
                .under
                .iter()
                .any(|run| run.session == session)
            || self
                .rests
                .contains_key(&due.ticket);
        if busy || !self.service.wants(&due)? {
            return Ok(());
        }
        let before = self
            .agendas
            .get(&due.device)
            .map(|agenda| agenda.before(&due))
            .unwrap_or_default();
        let begun = self
            .service
            .undertake(due, &before, now)?;
        self.under.extend(begun);
        Ok(())
    }
}

/* Utilities for Service */

impl Service {
    /// The tablets the server answers that told it how they are set, each
    /// with the version that is at.
    fn tablets(&self) -> Result<Vec<(DeviceID, Hash)>> {
        let db = self.tables();
        let paired = db.devices()?;
        let mut tablets = db.tablets()?;
        tablets.retain(|(device, _)| self.open || paired.contains(device));
        Ok(tablets)
    }

    /// Whether `device` was here within a week of `now`: if it was not since
    /// the server started, as if it was then.
    fn lately(&self, device: DeviceID, now: i64) -> bool {
        let mut seen = locked(&self.seen);
        now - *seen.entry(device).or_insert(now) < LATE
    }

    /// Whether the news is to tell of `item`: not of a run once its session
    /// has the answer, or is gone, as the news is read from the start.
    pub(crate) fn waits(&self, db: &Db, item: &Item) -> bool {
        let Item::Ran { ask, .. } = item else {
            return true;
        };
        let answer = match db.job(&ask.ticket) {
            Ok(Some((JobState::Done(answer), _))) => answer,
            Ok(_) => return false,
            Err(_) => return true,
        };
        let Ok(Some((head, _))) = db.head(ask.doc) else {
            return false;
        };
        !matches!(
            self.whole(head),
            Ok(Some(doc)) if session::delivered(&doc, &answer.context).is_some()
        )
    }

    /// What `device` has the agent asked, as version `head` of how it is set
    /// has it, read `now`.
    fn agenda(&self, device: DeviceID, head: Hash, now: i64) -> Result<Agenda> {
        let profile: Profile = self.says(head)?;
        let routines = profile
            .routines
            .into_iter()
            .filter(|routine| routine.on == Some(device))
            .map(|routine| {
                Ok(Timed {
                    since: self
                        .since(head, &routine)?
                        .min(now),
                    zone: clock(&routine.zone)?,
                    routine,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Agenda {
            clock: profile.settings.clock,
            routines,
            head,
        })
    }

    /// Since when, in seconds since 1970 by the tablet's clock, the settings at
    /// version `head` have had `routine` run when it does.
    fn since(&self, head: Hash, routine: &Routine) -> Result<i64> {
        let first = version::ancestry(&self.objects, head)
            .map_while(Result::ok)
            .take_while(|(_, head)| {
                let says = self
                    .objects
                    .read(&head.tree)
                    .ok()
                    .and_then(|bytes| open::<Profile>(&bytes).ok());
                says.is_some_and(|says| {
                    says.routines
                        .iter()
                        .any(|said| said.keeps(routine))
                })
            })
            .last();
        let (_, head) = first.context("Its settings cannot be read.")?;
        Ok(head.time.0 / 1_000)
    }

    /// Whether what is `due` is still to be answered, and can be.
    fn wants(&self, due: &Due) -> Result<bool> {
        let db = self.tables();
        let done = |ticket: &Hash| {
            let state = self.settled(&db, ticket)?;
            anyhow::Ok(!matches!(state, None | Some(JobState::Failed(_))))
        };
        let open = !done(&due.ticket)?
            && !done(&due.former)?
            && self.day(&db)? < SHARE;
        Ok(
            open && self.agent.is_some()
                && !self.ending.load(Ordering::Relaxed),
        )
    }

    /// Has the agent answer what is `due` at `now`, on a thread of its own,
    /// after what the runs `before` it said. None if there is no such session
    /// any more, or the run was begun too often, which is then its answer.
    fn undertake(
        self: &Arc<Self>,
        due: Due,
        before: &[Hash],
        now: i64,
    ) -> Result<Option<Run>> {
        let doc = due.routine.session;
        let held = self.tables().head(doc)?;
        let Some((version, _)) = held else {
            return Ok(None);
        };
        let Some(session) = self.whole(version)? else {
            return Ok(None);
        };
        let session = self.caught(session, before)?;
        let ask = Asked {
            turn: GlyphID::ROOT,
            ticket: due.ticket,
            version,
            doc,
        };
        let asker = Asker {
            behind: Vec::new(),
            device: due.device,
        };
        let most = RESTS.len() as u64 + 1;
        let begun = self.begin(&mut self.tables(), (ask, asker), most)?;
        let rest = usize::try_from(begun.tries)
            .ok()
            .and_then(|tries| RESTS.get(tries.saturating_sub(1)))
            .copied();
        let due = Due {
            begun: (now, rest),
            ..due
        };
        let job = match begun.job {
            Err(why) => {
                let failed = JobState::Failed(why.into());
                let state = self.excused(&due, failed, Duration::ZERO);
                self.tables().ended(
                    &ask.ticket,
                    &state,
                    Some((due.device, ask)),
                )?;
                return Ok(None);
            },
            Ok(job) => job,
        };
        let service = Arc::clone(self);
        let run = move || service.run((&ask, &session), &job, Some(&due));
        Ok(Some(Run {
            rest: rest.unwrap_or(LATE),
            thread: thread::spawn(run),
            ticket: ask.ticket,
            session: doc,
        }))
    }

    /// `session` with the answers of the runs `before`, oldest first, that the
    /// tablet has yet to put there.
    fn caught(&self, session: Doc, before: &[Hash]) -> Result<Doc> {
        before
            .iter()
            .filter_map(|ticket| {
                let held = self.tables().job(ticket);
                match held.ok()?? {
                    (JobState::Done(answer), _) => Some(answer),
                    _ => None,
                }
            })
            .try_fold(session, |mut session, answer| {
                if let Some(edit) = session::deliver(&session, answer) {
                    session.apply(&edit)?;
                }
                Ok(session)
            })
    }

    /// `state`, what came of what is `due`, `after` it was begun, as it is
    /// told: once it failed and is not tried again, that is why, in the place
    /// of its answer.
    pub(crate) fn excused(
        &self,
        due: &Due,
        state: JobState,
        after: Duration,
    ) -> JobState {
        match state {
            JobState::Failed(why) if due.over(&why, after) => self
                .excuse(due, &why)
                .map_or(JobState::Failed(why), JobState::Done),
            state => state,
        }
    }

    /// What is delivered in place of an answer to `due`: why there is none.
    fn excuse(&self, due: &Due, why: &str) -> Result<Answer> {
        let source = format!("{}{why}", due.heading());
        Ok(Answer {
            context: self.keep(&[Part::Text(due.asks())])?,
            label: due.routine.params.label(),
            applets: Vec::new(),
            reply: Reply {
                blocks: self.set(&source, None)?,
                source,
            },
        })
    }
}

impl Agenda {
    /// The latest run of each routine, on for `device`, due by `now`.
    fn due(&self, device: DeviceID, now: i64) -> Vec<Due> {
        self.routines
            .iter()
            .filter_map(|timed| {
                let Moment { local, of, at } = timed.latest(now)?;
                let routine = &timed.routine;
                let week = usize::from(local.week_day());
                let minutes =
                    u16::from(local.hour()) * 60 + u16::from(local.minute());
                let time = iter::once(hour(minutes, self.clock))
                    .chain(routine.by())
                    .collect::<Vec<String>>();
                (at >= timed.since).then(|| Due {
                    day: format!(
                        "{} {} {}",
                        DAYS[(week + 6) % 7],
                        local.month_day(),
                        MONTHS[usize::from(local.month()) - 1]
                    ),
                    next: timed.next(at).unwrap_or(i64::MAX),
                    former: routine.former(device, of),
                    ticket: routine.ticket(device, of),
                    routine: routine.clone(),
                    year: local.year(),
                    time: time.join(", "),
                    begun: (now, None),
                    device,
                    at,
                })
            })
            .collect()
    }

    /// The tickets of the runs in the session of `due` that were due in the
    /// week before it, oldest first.
    fn before(&self, due: &Due) -> Vec<Hash> {
        let mut runs: Vec<(i64, Hash)> = self
            .routines
            .iter()
            .filter(|timed| timed.routine.session == due.routine.session)
            .flat_map(|timed| {
                near(due.at)
                    .flat_map(|day| timed.on(day))
                    .flat_map(|moment| {
                        let (routine, of) = (&timed.routine, moment.of);
                        [
                            routine.former(due.device, of),
                            routine.ticket(due.device, of),
                        ]
                        .map(|ticket| (moment.at, ticket))
                    })
            })
            .filter(|(at, ticket)| {
                (due.at - LATE..=due.at).contains(at) && *ticket != due.ticket
            })
            .collect();
        runs.sort_unstable_by_key(|(at, _)| *at);
        runs.into_iter()
            .map(|(_, ticket)| ticket)
            .collect()
    }
}

impl Timed {
    /// The last time by `now` that it is to run at, within a week.
    fn latest(&self, now: i64) -> Option<Moment> {
        near(now)
            .rev()
            .find_map(|day| {
                self.on(day)
                    .filter(|moment| moment.at <= now)
                    .max_by_key(|moment| (moment.at, Reverse(moment.of)))
            })
            .filter(|moment| moment.at >= now - LATE)
    }

    /// The first time after `at` that it is to run at, both in seconds since
    /// 1970.
    fn next(&self, at: i64) -> Option<i64> {
        let first = *near(at).start();
        (first..=first + 2 * 8 + i64::from(MOST)).find_map(|day| {
            self.on(day)
                .map(|moment| moment.at)
                .filter(|next| *next > at)
                .min()
        })
    }

    /// The times it is to run at on `day`, counted since 1970 on the clock it
    /// goes by.
    fn on(&self, day: i64) -> impl Iterator<Item = Moment> {
        let minutes = match self.routine.days.has(day) {
            true => self.routine.hours.minutes(),
            false => Vec::new(),
        };
        minutes
            .into_iter()
            .filter_map(move |minute| {
                let local = self.moment((day, minute))?;
                Some(Moment {
                    at: local.unix_time(),
                    of: (day, minute),
                    local,
                })
            })
    }

    /// Minute `minute` of day `day`, counted since 1970, on the clock it goes
    /// by: the first of two, and the first after one the clock skips.
    fn moment(&self, (day, minute): (i64, u16)) -> Option<DateTime> {
        let date = UtcDateTime::from_timespec(day * SECONDS, 0).ok()?;
        let found = DateTime::find(
            date.year(),
            date.month(),
            date.month_day(),
            (minute / 60).try_into().ok()?,
            (minute % 60).try_into().ok()?,
            0,
            0,
            self.zone.as_ref(),
        );
        let first = found
            .ok()?
            .into_inner()
            .into_iter()
            .next()?;
        Some(match first {
            FoundDateTimeKind::Normal(time) => time,
            FoundDateTimeKind::Skipped {
                after_transition, ..
            } => after_transition,
        })
    }
}

impl Due {
    /// The question for the model, in session `doc` as it stands.
    pub(crate) fn prompt(&self, doc: &Doc, look: &Lookups) -> Prompt {
        Prompt {
            above: self.heading(),
            ..repeated(doc, (self.asks(), self.routine.params), look)
        }
    }

    /// Whether it is not tried again, having failed for `why`, so long
    /// `after` it began: as when the next is due by then.
    fn over(&self, why: &str, after: Duration) -> bool {
        let (began, rest) = self.begun;
        let ended = began.saturating_add_unsigned(after.as_secs());
        VAIN.contains(&why) || rest.is_none_or(|rest| ended + rest >= self.next)
    }

    /// What the agent is asked: the words agreed on, and where they come
    /// from.
    pub(crate) fn asks(&self) -> String {
        let Due {
            day, year, time, ..
        } = self;
        let Routine { title, words, .. } = &self.routine;
        format!(
            "(Nobody wrote this just now. It is the scheduled job {title:?}, \
             in the words the user agreed to, run by itself as due on {day} \
             {year}, {time}. Its title and the day stand above your answer \
             already.)\n\n{words}"
        )
    }

    /// What stands above the answer, in Markdown.
    pub(crate) fn heading(&self) -> String {
        let Routine { title, hours, .. } = &self.routine;
        let at = match hours.minutes().len() {
            0 | 1 => String::new(),
            _ => format!(", {}", self.time),
        };
        format!("## {title}\n\n{}{at}\n\n", self.day)
    }
}

/// The days, counted since 1970, that are within a week of `at`, in seconds
/// since then, wherever the clock is.
fn near(at: i64) -> RangeInclusive<i64> {
    let day = at.div_euclid(SECONDS);
    day - 8..=day + 8
}

/// The time zone called `name`, or, if there is none so called, this
/// computer's.
fn clock(name: &str) -> Result<TimeZone> {
    Ok(match zoned(name) {
        Some(name) => TimeZone::from_posix_tz(&name)?,
        None => TimeZone::local().unwrap_or_else(|_| TimeZone::utc()),
    })
}

/// The day it is in time zone `zone` at `now`, counted since 1970, `now` in
/// seconds since then.
pub(crate) fn today(zone: &str, now: i64) -> i64 {
    local(zone, now).0
}

/// The day it is in time zone `zone` at `now`, and the minute of that day,
/// both counted as [`today`] does.
pub(crate) fn local(zone: &str, now: i64) -> (i64, i64) {
    let ahead = clock(zone)
        .ok()
        .and_then(|zone| {
            let kind = zone
                .find_local_time_type(now)
                .ok()?;
            Some(kind.ut_offset())
        })
        .unwrap_or_default();
    let there = now + i64::from(ahead);
    (
        there.div_euclid(SECONDS),
        there.rem_euclid(SECONDS) / 60,
    )
}

/// Now, in seconds since 1970.
pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

#[cfg(test)]
mod test {
    use super::*;

    use std::fs;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;

    use anyhow::bail;
    use stepanova_core::codec::seal;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Body;
    use stepanova_core::pack::daily;
    use stepanova_core::routine::DAILY;
    use stepanova_core::routine::Days;
    use stepanova_core::routine::Hours;
    use stepanova_core::routine::LAST;
    use stepanova_core::routine::WORK;
    use stepanova_core::session::Tier;
    use stepanova_core::version::Head;
    use stepanova_core::version::Line;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Hello;
    use stepanova_core::wire::Request;
    use stepanova_core::wire::Response;
    use stepanova_core::wire::Spent;
    use tempfile::TempDir;

    use crate::Agent;
    use crate::Answerer;
    use crate::bubble::test::DEVICE;
    use crate::bubble::test::set_at;
    use crate::claude::Completion;
    use crate::claude::Models;
    use crate::jobs::test::answered;
    use crate::jobs::test::ask;
    use crate::jobs::test::reopened;
    use crate::jobs::test::seek;
    use crate::jobs::test::served;
    use crate::jobs::test::settled;
    use crate::jobs::test::stored;
    use crate::reply::SCHEME;

    const SESSION: DocID = DocID::new([6; 16]);
    /// Monday 9 March 2026, 08:00 in New York, which had moved its clocks an
    /// hour ahead the day before.
    const MONDAY: i64 = 1_773_057_600;

    fn routine(days: u16, times: &[u16]) -> Routine {
        Routine {
            words: "What is new in rivers?".into(),
            hours: Hours::At(times.to_vec()),
            zone: "America/New_York".into(),
            title: "Rivers".into(),
            on: Some(DEVICE),
            days: Days::Week(days),
            session: SESSION,
            ..daily()
        }
    }

    fn agenda(routine: Routine, since: i64) -> Agenda {
        let timed = Timed {
            zone: clock(&routine.zone).unwrap(),
            routine,
            since,
        };
        Agenda {
            routines: vec![timed],
            head: Hash::of(b"head"),
            clock: Clock::Full,
        }
    }

    /// When the latest run by `now` was due, and on which day.
    fn latest(routine: Routine, now: i64) -> Option<(String, i64)> {
        let agenda = agenda(routine.clone(), i64::MIN);
        let moment = agenda.routines[0].latest(now)?;
        let due = agenda.due(DEVICE, now).pop()?;
        assert_eq!(due.ticket, routine.ticket(DEVICE, moment.of));
        let time = due.time.split(',').next()?;
        Some((format!("{} {time}", due.day), moment.at))
    }

    #[test]
    fn a_run_is_due_at_its_time_on_the_tablets_clock() {
        let hour = 3_600;
        let seven = routine(DAILY, &[7 * 60]);
        let told = |now| latest(seven.clone(), now).unwrap();
        assert_eq!(
            told(MONDAY),
            ("Monday 9 March 07:00".into(), MONDAY - hour)
        );
        assert_eq!(told(MONDAY - hour), told(MONDAY), "to the second");
        assert_eq!(
            told(MONDAY - hour - 1),
            ("Sunday 8 March 07:00".into(), MONDAY - 25 * hour)
        );
        assert_eq!(
            told(MONDAY - 26 * hour),
            (
                "Saturday 7 March 07:00".into(),
                MONDAY - 48 * hour
            ),
            "an hour more the day the clock lost one"
        );
        let skipped = latest(routine(DAILY, &[150]), MONDAY - 26 * hour);
        assert_eq!(
            skipped.unwrap().0,
            "Sunday 8 March 03:00",
            "half past two never was: the first time after"
        );
        let twice = 1_793_520_000;
        let (_, at) = latest(routine(DAILY, &[90]), twice).unwrap();
        assert_eq!(at, 1_793_511_000, "the first of two, once");
    }

    #[test]
    fn a_run_is_told_by_the_hours_the_tablet_counts() {
        let evening = routine(DAILY, &[60, 18 * 60 + 30]);
        let agenda = Agenda {
            clock: Clock::Half,
            ..agenda(evening, i64::MIN)
        };
        let due = agenda
            .due(DEVICE, MONDAY)
            .pop()
            .unwrap();
        assert_eq!(
            due.heading(),
            "## Rivers\n\nMonday 9 March, 1:00 AM, New York time\n\n"
        );
    }

    #[test]
    fn a_run_is_due_on_its_days_and_never_from_before_it_was_agreed() {
        let day = 86_400;
        let work = routine(WORK, &[7 * 60]);
        let sunday = MONDAY - day;
        assert_eq!(
            latest(work.clone(), sunday)
                .unwrap()
                .0,
            "Friday 6 March 07:00"
        );
        assert_eq!(
            latest(routine(0, &[420]), MONDAY),
            None,
            "on no day"
        );
        assert_eq!(
            latest(routine(DAILY, &[]), MONDAY),
            None,
            "at no time"
        );
        assert_eq!(latest(routine(DAILY, &[u16::MAX]), MONDAY), None);
        let twice = routine(DAILY, &[7 * 60, 7 * 60 + 30]);
        assert_eq!(
            latest(twice, MONDAY).unwrap().0,
            "Monday 9 March 07:30",
            "of those missed, the latest alone"
        );
        let due = |since| agenda(work.clone(), since).due(DEVICE, MONDAY);
        assert_eq!(due(MONDAY - 3_600).len(), 1);
        assert_eq!(
            due(MONDAY - 3_599),
            [],
            "agreed a second after it"
        );
    }

    #[test]
    fn a_run_goes_by_the_clock_of_its_place_and_by_any_interval() {
        let (hour, day) = (3_600, 86_400);
        let seven = || routine(DAILY, &[7 * 60]);
        let paris = Routine {
            zone: "Europe/Paris".into(),
            ..seven()
        };
        let six = MONDAY - 6 * hour;
        assert_eq!(
            latest(paris, MONDAY).unwrap().1,
            six,
            "wherever it is"
        );
        let monday = MONDAY.div_euclid(day) as u32;
        let at = |days: Days, hours: Hours, now: i64| {
            let routine = Routine {
                hours,
                days,
                ..seven()
            };
            let timed = agenda(routine, i64::MIN)
                .routines
                .remove(0);
            let latest = timed.latest(now)?;
            Some((latest.at, timed.next(latest.at)?))
        };
        let round = Hours::Every(20, 0, 1_439);
        let every = at(Days::Week(DAILY), round, MONDAY + 1_300);
        assert_eq!(every, Some((MONDAY + 1_200, MONDAY + 2_400)));
        let work = Hours::Every(60, 9 * 60, 17 * 60);
        let rests = at(Days::Week(WORK), work, MONDAY).unwrap();
        assert_eq!(rests.1, MONDAY + hour, "from nine");
        let friday = MONDAY - 3 * day + 10 * hour;
        assert_eq!(rests.0, friday, "to five");
        let noon = || Hours::At(vec![12 * 60]);
        let third = at(Days::Every(3, monday - 3), noon(), MONDAY);
        let ran = MONDAY - 3 * day + 5 * hour;
        assert_eq!(third, Some((ran, MONDAY + 4 * hour)));
        let yearly = at(Days::Every(366, monday - 1), noon(), MONDAY).unwrap();
        assert_eq!(yearly.1 - yearly.0, 366 * day + hour, "in winter");
        let last = at(Days::Month(LAST), noon(), MONDAY + 23 * day).unwrap();
        assert_eq!(last.0, MONDAY + 22 * day + 4 * hour, "31 March");
        assert_eq!(last.1 - last.0, 30 * day);
        assert_eq!(
            today("Asia/Tokyo", MONDAY + 4 * hour),
            i64::from(monday) + 1
        );
    }

    /// A server answering with `answerer`, told that the routine is on since
    /// `since`, and holding its session.
    fn agreed(answerer: Answerer, since: i64) -> (TempDir, Arc<Service>) {
        let (dir, service) = served(answerer);
        let doc = session::new(Sp(500 << 16));
        let version = stored(&service, &doc.tree());
        service
            .tables()
            .set(SESSION, version)
            .unwrap();
        turned(&service, vec![routine(DAILY, &[7 * 60])], since);
        (dir, service)
    }

    /// Has [`DEVICE`] be set with `routines` from `since` on, paired.
    fn turned(service: &Arc<Service>, routines: Vec<Routine>, since: i64) {
        let profile = Profile {
            zone: "America/New_York".into(),
            routines,
            ..Profile::default()
        };
        set_at(service, &profile, Stamp(since * 1_000));
        service
            .tables()
            .pair(DEVICE, Hash::of(b"token"))
            .unwrap();
    }

    /// The runs the news of `service` tells of, each with what it came to.
    fn ran(service: &Arc<Service>) -> Vec<(Asked, JobState)> {
        let Response::News { items, .. } = service.handle(Request::News(None))
        else {
            panic!("news");
        };
        items
            .items
            .into_iter()
            .filter_map(|item| match item {
                Item::Ran { device, ask } if device == DEVICE => Some(ask),
                _ => None,
            })
            .map(|ask| {
                let pose = Request::Seek {
                    behind: Vec::new(),
                    device: DEVICE,
                    ask,
                };
                match service.handle(pose) {
                    Response::Job(state) => (ask, state),
                    other => panic!("a job: {other:?}"),
                }
            })
            .collect()
    }

    /// Has `keeper` look at what is due `now` until all that ended.
    fn look(keeper: &mut Keeper, now: i64) {
        while keeper.look(now) > 0 {
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// An answerer that says what `say` makes of how often it was asked
    /// before, or fails without; and the questions it had.
    fn counting(
        say: fn(usize) -> Option<&'static str>,
    ) -> (Answerer, Arc<Mutex<Vec<Prompt>>>) {
        let asked = Arc::<Mutex<Vec<Prompt>>>::default();
        let kept = Arc::clone(&asked);
        let answerer = move |prompt: &Prompt, _: &AtomicBool| {
            let mut kept = locked(&kept);
            kept.push(prompt.clone());
            let markdown = say(kept.len() - 1).context("Overloaded.")?;
            Ok(Completion {
                markdown: markdown.into(),
                spent: Spent::default(),
                model: "model".into(),
                cut: false,
            })
        };
        (Arc::new(answerer), asked)
    }

    fn done(state: &JobState) -> &str {
        match state {
            JobState::Done(answer) => &answer.reply.source,
            other => panic!("done: {other:?}"),
        }
    }

    #[test]
    fn what_is_due_is_asked_once_and_told_in_the_news() {
        let (answerer, asked) = counting(|_| Some("It rose."));
        let (dir, service) = agreed(Arc::clone(&answerer), 0);
        let mut keeper = Keeper::new(Arc::clone(&service));
        look(&mut keeper, MONDAY);
        look(&mut keeper, MONDAY + 20);
        look(&mut keeper, MONDAY + RESTS[0]);
        let runs = ran(&service);
        assert_eq!(runs.len(), 1);
        assert_eq!(
            done(&runs[0].1),
            "## Rivers\n\nMonday 9 March\n\nIt rose."
        );
        let prompt = locked(&asked)[0].clone();
        let Some(Part::Text(asks)) = prompt.turns[0].parts.first() else {
            panic!("words");
        };
        assert_eq!(
            prompt.turns.len(),
            1,
            "nothing else is said there"
        );
        assert!(
            asks.contains("Monday 9 March 2026, 07:00"),
            "{asks}"
        );
        assert!(
            asks.ends_with("\n\nWhat is new in rivers?"),
            "{asks}"
        );
        drop((service, keeper));
        let again = reopened(dir.path(), answerer);
        let mut keeper = Keeper::new(Arc::clone(&again));
        look(&mut keeper, MONDAY + 60);
        assert_eq!(
            locked(&asked).len(),
            1,
            "nor by a server started anew"
        );
        look(&mut keeper, MONDAY + 3 * SECONDS);
        assert_eq!(
            locked(&asked).len(),
            2,
            "of three missed, the latest"
        );
        let days: Vec<String> = ran(&again)
            .iter()
            .map(|(_, state)| done(state)[11..].into())
            .collect();
        assert_eq!(
            days,
            [
                "Monday 9 March\n\nIt rose.",
                "Thursday 12 March\n\nIt rose."
            ],
            "each is news of its own"
        );
    }

    /// Has [`DEVICE`] be in time zone `zone` from `since` on.
    fn moved(service: &Arc<Service>, zone: &str, since: i64) {
        let profile = Profile {
            routines: vec![routine(DAILY, &[7 * 60])],
            zone: zone.into(),
            ..Profile::default()
        };
        set_at(service, &profile, Stamp(since * 1_000));
    }

    #[test]
    fn a_tablet_taken_to_another_time_zone_has_no_run_twice() {
        ["Europe/London", "America/Los_Angeles"]
            .into_iter()
            .for_each(|zone| {
                let (answerer, asked) = counting(|_| Some("It rose."));
                let (_dir, service) = agreed(answerer, MONDAY - 6 * 3_600);
                let mut keeper = Keeper::new(Arc::clone(&service));
                look(&mut keeper, MONDAY);
                moved(&service, zone, MONDAY + 10);
                look(&mut keeper, MONDAY + 20);
                look(&mut keeper, MONDAY + 3 * 3_600);
                assert_eq!(locked(&asked).len(), 1, "{zone}");
                look(&mut keeper, MONDAY + SECONDS + 3 * 3_600);
                assert_eq!(locked(&asked).len(), 2, "{zone}, the next day");
            });
    }

    #[test]
    fn a_job_moved_to_another_clock_runs_by_that_at_once() {
        let (hour, seven) = (3_600, routine(DAILY, &[7 * 60]));
        let by = |zone: &str| Routine {
            zone: zone.into(),
            ..seven.clone()
        };
        let (answerer, asked) = counting(|_| Some("It rose."));
        let (_dir, service) = agreed(answerer, MONDAY - 12 * hour);
        let mut keeper = Keeper::new(Arc::clone(&service));
        let mut runs = |now: i64| {
            look(&mut keeper, now);
            locked(&asked).len()
        };
        let paris = vec![by("Europe/Paris")];
        turned(&service, paris, MONDAY - 12 * hour);
        assert_eq!(runs(MONDAY - 3 * hour), 1, "after seven in Paris");
        let york = vec![by("America/New_York")];
        turned(&service, york, MONDAY - 3 * hour);
        assert_eq!(runs(MONDAY - 2 * hour), 1, "before seven there");
        assert_eq!(
            runs(MONDAY),
            2,
            "after seven there, on the same day"
        );
    }

    #[test]
    fn a_run_from_before_jobs_kept_to_a_clock_is_not_done_again() {
        let paris = Routine {
            zone: "Europe/Paris".into(),
            ..routine(DAILY, &[7 * 60])
        };
        let due = agenda(paris, MONDAY - SECONDS).due(DEVICE, MONDAY);
        let (_dir, service) = agreed(counting(|_| None).0, MONDAY);
        assert_ne!(due[0].ticket, due[0].former);
        assert!(service.wants(&due[0]).unwrap());
        let failed = JobState::Failed(String::new());
        [(failed, true), (JobState::Cancelled, false)]
            .into_iter()
            .for_each(|(state, wanted)| {
                let mut db = service.tables();
                db.start(due[0].former, SESSION)
                    .unwrap();
                db.ended(&due[0].former, &state, None)
                    .unwrap();
                drop(db);
                assert_eq!(service.wants(&due[0]).unwrap(), wanted);
            });
    }

    #[test]
    fn a_run_that_fails_is_tried_again_and_then_says_why() {
        let (answerer, asked) = counting(|n| (n == 1).then_some("It fell."));
        let (_dir, service) = agreed(answerer, 0);
        let mut keeper = Keeper::new(Arc::clone(&service));
        let [first, ..] = RESTS;
        look(&mut keeper, MONDAY);
        assert!(ran(&service).is_empty(), "nothing to tell yet");
        look(&mut keeper, MONDAY + first - 1);
        assert_eq!(locked(&asked).len(), 1, "it rests first");
        look(&mut keeper, MONDAY + first);
        assert!(done(&ran(&service)[0].1).ends_with("It fell."));
        let mut now = MONDAY + SECONDS;
        look(&mut keeper, now);
        RESTS.into_iter().for_each(|rest| {
            assert_eq!(ran(&service).len(), 1, "not yet");
            look(&mut keeper, now + rest - 1);
            now += rest;
            look(&mut keeper, now);
        });
        look(&mut keeper, now + 3_600);
        assert_eq!(locked(&asked).len(), 2 + 1 + RESTS.len());
        let runs = ran(&service);
        assert_eq!(runs.len(), 2);
        assert_eq!(
            done(&runs[1].1),
            "## Rivers\n\nTuesday 10 March\n\nOverloaded."
        );
    }

    #[test]
    fn a_run_is_given_up_once_the_next_is_due_before_another_try() {
        let (answerer, asked) = counting(|_| None);
        let (_dir, service) = agreed(answerer, 0);
        let hourly = routine(DAILY, &[7 * 60, 8 * 60]);
        turned(&service, vec![hourly], 0);
        let mut keeper = Keeper::new(Arc::clone(&service));
        let seven = MONDAY - 3_600;
        look(&mut keeper, seven);
        assert!(ran(&service).is_empty());
        look(&mut keeper, seven + RESTS[0]);
        let told = ran(&service).remove(0).1;
        assert_eq!(
            done(&told),
            "## Rivers\n\nMonday 9 March, 07:00, New York time\n\nOverloaded."
        );
        assert_eq!(locked(&asked).len(), 2);
    }

    #[test]
    fn a_run_that_would_only_fail_again_is_not_paid_for_twice() {
        let asked = Arc::<Mutex<usize>>::default();
        let kept = Arc::clone(&asked);
        let answerer = move |_: &Prompt, _: &AtomicBool| {
            *locked(&kept) += 1;
            bail!(COSTLY)
        };
        let (_dir, service) = agreed(Arc::new(answerer), 0);
        let mut keeper = Keeper::new(Arc::clone(&service));
        (0..12).for_each(|n| look(&mut keeper, MONDAY + n * RESTS[0]));
        assert_eq!(*locked(&asked), 1);
        let runs = ran(&service);
        assert!(
            done(&runs[0].1).ends_with(COSTLY),
            "and it says so"
        );
    }

    #[test]
    fn a_run_rests_once_it_ended_however_long_it_took() {
        let due = Due {
            begun: (MONDAY, Some(600)),
            next: MONDAY + 3_600,
            ..agenda(routine(DAILY, &[7 * 60]), i64::MIN)
                .due(DEVICE, MONDAY)
                .remove(0)
        };
        let over = |secs| due.over("Overloaded.", Duration::from_secs(secs));
        assert!(
            !over(2_999) && over(3_000),
            "as the next is due by then"
        );
        let last = Due {
            begun: (MONDAY, None),
            ..due.clone()
        };
        assert!(last.over("Overloaded.", Duration::ZERO));
        let (answerer, asked) = counting(|_| None);
        let (_dir, service) = agreed(answerer, 0);
        let mut keeper = Keeper::new(Arc::clone(&service));
        keeper.look(MONDAY);
        while !keeper.under[0]
            .thread
            .is_finished()
        {
            thread::sleep(Duration::from_millis(2));
        }
        look(&mut keeper, MONDAY + 1_800);
        assert_eq!(
            locked(&asked).len(),
            1,
            "seen to have ended just now"
        );
        look(&mut keeper, MONDAY + 1_800 + RESTS[0]);
        assert_eq!(locked(&asked).len(), 2);
    }

    #[test]
    fn a_run_that_failed_is_tried_again_though_its_job_was_renamed() {
        let (answerer, _) = counting(|n| (n > 0).then_some("It rose."));
        let (_dir, service) = agreed(answerer, 0);
        let mut keeper = Keeper::new(Arc::clone(&service));
        look(&mut keeper, MONDAY);
        let renamed = Routine {
            title: "The rivers".into(),
            ..routine(DAILY, &[7 * 60])
        };
        turned(&service, vec![renamed], MONDAY + 60);
        look(&mut keeper, MONDAY + RESTS[0]);
        assert_eq!(
            done(&ran(&service)[0].1),
            "## The rivers\n\nMonday 9 March\n\nIt rose."
        );
    }

    #[test]
    fn a_run_begun_too_often_says_so_whatever_its_title_links_to() {
        let (answerer, asked) = counting(|_| Some("It rose."));
        let (_dir, service) = agreed(answerer, 0);
        let linked = Routine {
            title: format!("News of [Rivers]({SCHEME}{SESSION})"),
            ..routine(DAILY, &[7 * 60])
        };
        turned(&service, vec![linked], 0);
        let mut keeper = Keeper::new(Arc::clone(&service));
        let ticket = keeper.due(MONDAY).unwrap()[0].ticket;
        (0..=RESTS.len()).for_each(|_| {
            service
                .tables()
                .start(ticket, SESSION)
                .unwrap();
        });
        let (tell, told) = mpsc::channel();
        thread::spawn(move || {
            keeper.look(MONDAY);
            tell.send(()).unwrap();
        });
        let ended = told.recv_timeout(Duration::from_secs(20));
        assert!(ended.is_ok(), "the tables are free again");
        assert!(locked(&asked).is_empty());
        let told = ran(&service).remove(0).1;
        assert!(
            done(&told).ends_with("The server stopped while answering it.")
        );
    }

    #[test]
    fn a_tablet_whose_settings_do_not_read_stops_no_other_one() {
        let (answerer, asked) = counting(|_| Some("It rose."));
        let (_dir, service) = agreed(answerer, 0);
        let other = DeviceID::new([1; 16]);
        let head = Head {
            tree: service
                .objects
                .put(b"of a later build")
                .unwrap(),
            time: Stamp(1),
            device: other,
            parent: None,
            next: 1,
        };
        let to = service
            .objects
            .put(&seal(&head))
            .unwrap();
        let line = Line::Config(other);
        let to = Some(to);
        let from = None;
        service.handle(Request::Move { line, from, to });
        service
            .tables()
            .pair(other, Hash::of(b"other"))
            .unwrap();
        let mut keeper = Keeper::new(Arc::clone(&service));
        look(&mut keeper, MONDAY);
        look(&mut keeper, MONDAY + SECONDS);
        assert_eq!(locked(&asked).len(), 2);
    }

    #[test]
    fn a_run_leaves_half_of_the_day_s_tokens_to_the_person() {
        let (answerer, asked) = counting(|_| Some("It rose."));
        let (dir, service) = agreed(Arc::clone(&answerer), 0);
        drop(service);
        let _ = fs::remove_file(dir.path().join("LOCK"));
        let agent = Agent {
            daily: Some(10),
            ..Agent::new(Arc::clone(&answerer), Models::all("model"))
        };
        let service = Service::open(dir.path())
            .unwrap()
            .answering(agent);
        let service = Arc::new(service);
        let spent = Spent {
            tokens: 5,
            micros: 0,
        };
        service.count(Tier::Fast, spent);
        let mut keeper = Keeper::new(Arc::clone(&service));
        look(&mut keeper, MONDAY);
        assert!(locked(&asked).is_empty() && ran(&service).is_empty());
        let mine = ask(&service, b"mine");
        assert!(matches!(
            answered(&service, &mine),
            JobState::Done(_)
        ));
        drop((service, keeper));
        let service = reopened(dir.path(), answerer);
        look(
            &mut Keeper::new(Arc::clone(&service)),
            MONDAY + 60,
        );
        assert_eq!(ran(&service).len(), 1, "as one with tokens again");
    }

    #[test]
    fn runs_wait_for_one_another() {
        let open = Arc::new(AtomicBool::default());
        let held = Arc::clone(&open);
        let (counted, asked) = counting(|_| Some("It rose."));
        let answerer = move |prompt: &Prompt, stop: &AtomicBool| {
            let answer = counted(prompt, stop);
            while !held.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(2));
            }
            answer
        };
        let (_dir, service) = agreed(Arc::new(answerer), 0);
        let version = service
            .tables()
            .head(SESSION)
            .unwrap()
            .unwrap()
            .0;
        let sessions = [6, 6, 7, 8].map(|n| DocID::new([n; 16]));
        let routines = sessions
            .into_iter()
            .zip(1..)
            .map(|(session, id)| {
                service
                    .tables()
                    .set(session, version)
                    .unwrap();
                Routine {
                    session,
                    id,
                    ..routine(DAILY, &[7 * 60])
                }
            })
            .collect();
        turned(&service, routines, 0);
        let mut keeper = Keeper::new(Arc::clone(&service));
        keeper.look(MONDAY);
        keeper.look(MONDAY + 20);
        let under: Vec<DocID> = keeper
            .under
            .iter()
            .map(|run| run.session)
            .collect();
        assert_eq!(
            under,
            [sessions[0], sessions[2]],
            "one in each, two in all"
        );
        open.store(true, Ordering::Relaxed);
        look(&mut keeper, MONDAY + 40);
        look(&mut keeper, MONDAY + 60);
        look(&mut keeper, MONDAY + 80);
        assert_eq!(ran(&service).len(), 4);
        let second = locked(&asked)
            .iter()
            .filter(|prompt| prompt.turns.len() == 3)
            .count();
        assert_eq!(second, 1, "which reads what the first there said");
    }

    #[test]
    fn a_tablet_long_gone_has_nothing_run_until_it_is_back() {
        let (answerer, asked) = counting(|_| Some("It rose."));
        let (_dir, service) = agreed(answerer, 0);
        let mut keeper = Keeper::new(Arc::clone(&service));
        (0..30).for_each(|day| look(&mut keeper, MONDAY + day * SECONDS));
        assert_eq!(locked(&asked).len(), 7, "a week of it");
        locked(&service.seen).insert(DEVICE, MONDAY + 30 * SECONDS);
        look(&mut keeper, MONDAY + 30 * SECONDS);
        assert_eq!(locked(&asked).len(), 8);
        let hello = Hello {
            device: DEVICE,
            ..service.hello()
        };
        service.serve(Request::Hello(hello), true);
        let seen = locked(&service.seen)[&DEVICE];
        assert!((now() - seen).abs() < 60, "as it says hello");
    }

    #[test]
    fn a_run_reads_the_answers_the_tablet_has_yet_to_fetch() {
        let (answerer, asked) = counting(|_| Some("It rose."));
        let (_dir, service) = agreed(answerer, 0);
        let mut keeper = Keeper::new(Arc::clone(&service));
        (0..4).for_each(|day| look(&mut keeper, MONDAY + day * SECONDS));
        let turns: Vec<usize> = locked(&asked)
            .iter()
            .map(|prompt| prompt.turns.len())
            .collect();
        assert_eq!(
            turns,
            [1, 3, 5, 7],
            "what was asked, and answered"
        );
    }

    #[test]
    fn a_run_reads_what_was_said_before_it() {
        let (answerer, asked) = counting(|_| Some("It rose."));
        let (_dir, service) = agreed(answerer, 0);
        let mut keeper = Keeper::new(Arc::clone(&service));
        look(&mut keeper, MONDAY);
        let (_, state) = ran(&service).remove(0);
        let JobState::Done(answer) = state else {
            panic!("done");
        };
        let mut doc = session::new(Sp(500 << 16));
        let edit = session::deliver(&doc, answer).unwrap();
        doc.apply(&edit).unwrap();
        assert!(matches!(
            doc.body(GlyphID::ROOT),
            Some(Body::Session(_))
        ));
        let version = stored(&service, &doc.tree());
        service
            .tables()
            .set(SESSION, version)
            .unwrap();
        assert!(
            ran(&service).is_empty(),
            "told no more, once it is there"
        );
        look(&mut keeper, MONDAY + SECONDS);
        let prompt = locked(&asked)[1].clone();
        let said: Vec<String> = prompt
            .turns
            .iter()
            .flat_map(|said| &said.parts)
            .map(|part| match part {
                Part::Text(text) => text.clone(),
                Part::Image(_) => "a picture".into(),
            })
            .collect();
        let [first, reply, second] = &said[..] else {
            panic!("the day before, its answer, and now: {said:#?}");
        };
        assert!(first.contains("Monday 9 March 2026"), "{first}");
        assert!(reply.ends_with("It rose."), "{reply}");
        assert!(
            second.contains("Tuesday 10 March 2026"),
            "{second}"
        );
    }

    #[test]
    fn only_what_is_on_for_a_tablet_that_is_paired_runs() {
        let (answerer, asked) = counting(|_| Some("It rose."));
        let (_dir, service) = agreed(answerer, MONDAY);
        let mut keeper = Keeper::new(Arc::clone(&service));
        look(&mut keeper, MONDAY);
        assert!(
            locked(&asked).is_empty(),
            "agreed after it was due"
        );
        let tomorrow = MONDAY + SECONDS;
        let is = routine(DAILY, &[7 * 60]);
        let off = Routine {
            on: None,
            ..is.clone()
        };
        let elsewhere = Routine {
            on: Some(DeviceID::new([9; 16])),
            ..is.clone()
        };
        let nowhere = Routine {
            session: DocID::new([8; 16]),
            ..is.clone()
        };
        turned(&service, vec![off, elsewhere, nowhere], 0);
        look(&mut keeper, tomorrow);
        assert!(
            locked(&asked).is_empty(),
            "off, another's, no session"
        );
        turned(&service, vec![is.clone()], 0);
        service
            .tables()
            .revoke(DEVICE)
            .unwrap();
        look(&mut keeper, tomorrow);
        assert!(locked(&asked).is_empty(), "no longer paired");
        turned(&service, vec![is], 0);
        look(&mut keeper, tomorrow + RESTS[0]);
        assert_eq!(locked(&asked).len(), 1);
        let ask = ran(&service)[0].0;
        let unknown = Asked {
            ticket: Hash::of(b"none"),
            ..ask
        };
        let told = service.handle(seek(unknown));
        assert!(
            matches!(told, Response::Refused { .. }),
            "{told:?}"
        );
        let state = settled(&service, ask.ticket);
        assert!(matches!(state, Response::Job(JobState::Done(_))));
    }
}
