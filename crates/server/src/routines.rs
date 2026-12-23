//! # Routines Module
//!
//! What the agent is asked at set times. A few times a minute the server
//! looks at how each tablet is set. A run is due once the tablet's clock
//! reached a time of a routine that is on for it, if the routine said so by
//! then, which the versions of the tablet's settings tell. Of the runs
//! missed, as when the server was off, the latest alone is made up for.
//! Each has a ticket made of the routine and the time, so none runs twice.
//! One that fails is tried again a few times, and then what is delivered is
//! why. The answer waits under its ticket, and the news tells the tablet of
//! it, which puts it in the session: only the tablet writes there.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use anyhow::Result;
use stepanova_core::codec::open;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::Hash;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Profile;
use stepanova_core::routine::DAYS;
use stepanova_core::routine::Routine;
use stepanova_core::routine::hour;
use stepanova_core::session::Answer;
use stepanova_core::session::Asked;
use stepanova_core::session::Reply;
use stepanova_core::version;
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
use crate::jobs::Asker;
use crate::settings::zoned;

/* CONSTANTS */

/// How often the server looks at what is due.
const LOOK: Duration = Duration::from_secs(20);
/// How many seconds after a run began it is tried again, if it failed.
const REST: i64 = 600;
/// How many times a run is tried.
const TRIES: u64 = 3;
/// How many seconds a run missed is made up for.
const LATE: i64 = 7 * SECONDS;
/// The seconds of a day.
const SECONDS: i64 = 86_400;

const MONTHS: [&str; 12] = [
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

/* STRUCTURES */

/// Keeps the time for the routines of every tablet.
pub(crate) struct Keeper {
    /// When each run was last begun, in seconds since 1970.
    begun: BTreeMap<Hash, i64>,
    agendas: BTreeMap<DeviceID, Agenda>,
    service: Arc<Service>,
}

/// The routines a tablet has on, each with since when it says what it does,
/// as version `head` of how the tablet is set has them.
struct Agenda {
    routines: Vec<(Routine, i64)>,
    zone: TimeZone,
    clock: Clock,
    head: Hash,
}

/// A run that is due.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Due {
    pub(crate) routine: Routine,
    pub(crate) device: DeviceID,
    /// The day, on the tablet's clock: "Wednesday 23 December".
    pub(crate) day: String,
    /// The time of day, as the tablet tells it: "07:00".
    pub(crate) time: String,
    pub(crate) year: i32,
    pub(crate) ticket: Hash,
    /// Whether it is not tried again.
    pub(crate) last: bool,
}

/* IMPLEMENTATIONS */

impl Service {
    /// Asks the agent, from now on, what is to be asked at set times, until
    /// the server ends.
    pub fn attend(self: &Arc<Self>) {
        let service = Arc::clone(self);
        let mut keeper = Keeper::new(Arc::clone(self));
        thread::spawn(move || {
            while !service
                .ending
                .load(Ordering::Relaxed)
            {
                keeper.look(now());
                thread::sleep(LOOK);
            }
        });
    }
}

impl Keeper {
    pub(crate) fn new(service: Arc<Service>) -> Self {
        Self {
            agendas: BTreeMap::new(),
            begun: BTreeMap::new(),
            service,
        }
    }

    /// Begins every run that is due `now` and was not begun for a while.
    /// What fails is logged, and looked at again.
    pub(crate) fn look(&mut self, now: i64) {
        self.begun
            .retain(|_, at| now - *at < LATE + SECONDS);
        let due = self
            .due(now)
            .inspect_err(|e| eprintln!("stepanova-server: routines: {e:#}"))
            .unwrap_or_default();
        due.into_iter().for_each(|due| {
            let rested = self
                .begun
                .get(&due.ticket)
                .is_none_or(|at| now - at >= REST);
            if !rested {
                return;
            }
            self.begun.insert(due.ticket, now);
            let title = due.routine.title.clone();
            if let Err(e) = self.service.undertake(due) {
                eprintln!("stepanova-server: routine {title:?}: {e:#}");
            }
        });
    }

    /// The latest run of each routine due by `now`.
    fn due(&mut self, now: i64) -> Result<Vec<Due>> {
        let tablets = self.service.tablets()?;
        tablets
            .iter()
            .try_for_each(|(device, head)| {
                let known = self
                    .agendas
                    .get(device)
                    .is_some_and(|agenda| agenda.head == *head);
                if !known {
                    let agenda = self
                        .service
                        .agenda(*device, *head)?;
                    self.agendas
                        .insert(*device, agenda);
                }
                anyhow::Ok(())
            })?;
        Ok(tablets
            .iter()
            .filter_map(|(device, _)| {
                Some((*device, self.agendas.get(device)?))
            })
            .flat_map(|(device, agenda)| agenda.due(device, now))
            .collect())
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

    /// What `device` has the agent asked, as version `head` of how it is set
    /// has it.
    fn agenda(&self, device: DeviceID, head: Hash) -> Result<Agenda> {
        let profile: Profile = self.says(head)?;
        let named = Some(&profile.zone).filter(|zone| zoned(zone));
        let zone = match named {
            Some(zone) => TimeZone::from_posix_tz(zone)?,
            None => TimeZone::local().unwrap_or_else(|_| TimeZone::utc()),
        };
        let routines = profile
            .routines
            .into_iter()
            .filter(|routine| routine.on == Some(device))
            .map(|routine| {
                let since = self.since(head, &routine)?;
                Ok((routine, since))
            })
            .collect::<Result<_>>()?;
        Ok(Agenda {
            clock: profile.settings.clock,
            routines,
            zone,
            head,
        })
    }

    /// Since when, in seconds since 1970, the settings at version `head` have
    /// said `routine` as it is.
    fn since(&self, head: Hash, routine: &Routine) -> Result<i64> {
        let first = version::ancestry(&self.objects, head)
            .map_while(Result::ok)
            .take_while(|(_, head)| {
                let says = self
                    .objects
                    .read(&head.tree)
                    .ok()
                    .and_then(|bytes| open::<Profile>(&bytes).ok());
                says.is_some_and(|says| says.routines.contains(routine))
            })
            .last();
        let (_, head) = first.context("Its settings cannot be read.")?;
        Ok(head.time.0 / 1_000)
    }

    /// Has the agent answer what is `due`, on a thread of its own, unless it
    /// did, or does now. Nothing if there is no agent, or no such session any
    /// more.
    pub(crate) fn undertake(self: &Arc<Self>, due: Due) -> Result<()> {
        let doc = due.routine.session;
        let held = self.tables().head(doc)?;
        let (Some((version, _)), Some(_)) = (held, &self.agent) else {
            return Ok(());
        };
        let Some(session) = self.whole(version)? else {
            return Ok(());
        };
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
        let mut db = self.tables();
        let failed = matches!(
            db.job(&due.ticket)?,
            Some((JobState::Failed(_), _))
        );
        let settled = self
            .settled(&db, &due.ticket)?
            .is_some();
        if (settled && !failed) || self.ending.load(Ordering::Relaxed) {
            return Ok(());
        }
        let begun = self.begin(&mut db, (ask, Some(asker)), TRIES)?;
        let job = match begun.job {
            Err(why) => {
                let excuse = JobState::Done(self.excuse(&due, why)?);
                return db.ran(due.device, ask, excuse);
            },
            Ok(job) => job,
        };
        drop(db);
        let due = Due {
            last: begun.tries >= TRIES,
            ..due
        };
        let service = Arc::clone(self);
        thread::spawn(move || service.run((&ask, &session), &job, Some(&due)));
        Ok(())
    }

    /// What is delivered in place of an answer to `due`: why there is none.
    pub(crate) fn excuse(&self, due: &Due, why: &str) -> Result<Answer> {
        let source = format!("{}{why}", due.heading());
        Ok(Answer {
            context: self.keep(&[Part::Text(due.asks())])?,
            label: due.routine.params.label(),
            applets: Vec::new(),
            reply: Reply {
                blocks: self.set(&source, false)?,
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
            .filter_map(|(routine, since)| {
                let (at, local) = self.latest(routine, now)?;
                let day = local.week_day() as usize;
                let month = usize::from(local.month()) - 1;
                (at >= *since).then(|| Due {
                    day: format!(
                        "{} {} {}",
                        DAYS[(day + 6) % 7],
                        local.month_day(),
                        MONTHS[month]
                    ),
                    time: hour(
                        u16::from(local.hour()) * 60
                            + u16::from(local.minute()),
                        self.clock,
                    ),
                    ticket: routine.ticket(device, at),
                    routine: routine.clone(),
                    year: local.year(),
                    last: false,
                    device,
                })
            })
            .collect()
    }

    /// The last time by `now` that `routine` is to run at, within a week: in
    /// seconds since 1970, and on the tablet's clock.
    fn latest(&self, routine: &Routine, now: i64) -> Option<(i64, DateTime)> {
        let today = now.div_euclid(SECONDS) + 1;
        (0..=8)
            .map(|back| today - back)
            .filter(|day| routine.days >> (day + 3).rem_euclid(7) & 1 == 1)
            .flat_map(|day| {
                routine
                    .times
                    .iter()
                    .filter_map(move |minute| self.moment(day, *minute))
            })
            .map(|time| (time.unix_time(), time))
            .filter(|(at, _)| (now - LATE..=now).contains(at))
            .max_by_key(|(at, _)| *at)
    }

    /// Minute `minute` of day `day`, counted since 1970, on the tablet's
    /// clock: the first of two, and the first after one the clock skips.
    fn moment(&self, day: i64, minute: u16) -> Option<DateTime> {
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
        let Routine { title, times, .. } = &self.routine;
        let at = match times.len() {
            0 | 1 => String::new(),
            _ => format!(", {}", self.time),
        };
        format!("## {title}\n\n{}{at}\n\n", self.day)
    }
}

/// Now, in seconds since 1970.
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

#[cfg(test)]
mod test {
    use super::*;

    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Body;
    use stepanova_core::hash::DocID;
    use stepanova_core::routine::DAILY;
    use stepanova_core::routine::WORK;
    use stepanova_core::session;
    use stepanova_core::session::Params;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Item;
    use stepanova_core::wire::Request;
    use stepanova_core::wire::Response;
    use stepanova_core::wire::Spent;
    use tempfile::TempDir;

    use crate::Answerer;
    use crate::bubble::test::DEVICE;
    use crate::bubble::test::set_at;
    use crate::claude::Completion;
    use crate::jobs::test::reopened;
    use crate::jobs::test::served;
    use crate::jobs::test::settled;
    use crate::jobs::test::stored;
    use crate::locked;

    const SESSION: DocID = DocID::new([6; 16]);
    /// Monday 9 March 2026, 08:00 in New York, which had moved its clocks an
    /// hour ahead the day before.
    const MONDAY: i64 = 1_773_057_600;

    fn routine(days: u16, times: &[u16]) -> Routine {
        Routine {
            words: "What is new in rivers?".into(),
            params: Params::default(),
            times: times.to_vec(),
            title: "Rivers".into(),
            on: Some(DEVICE),
            session: SESSION,
            id: 1,
            days,
        }
    }

    fn agenda(routine: Routine, since: i64) -> Agenda {
        Agenda {
            zone: TimeZone::from_posix_tz("America/New_York").unwrap(),
            routines: vec![(routine, since)],
            head: Hash::of(b"head"),
            clock: Clock::Full,
        }
    }

    /// When the latest run by `now` was due, and on which day.
    fn latest(routine: Routine, now: i64) -> Option<(String, i64)> {
        let agenda = agenda(routine.clone(), i64::MIN);
        let (at, _) = agenda.latest(&routine, now)?;
        let due = agenda.due(DEVICE, now).pop()?;
        assert_eq!(due.ticket, routine.ticket(DEVICE, at));
        Some((format!("{} {}", due.day, due.time), at))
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
            "## Rivers\n\nMonday 9 March, 1:00 AM\n\n"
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
                let pose = Request::Pose {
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

    /// Has `keeper` look at what is due `now`, and waits for what it began.
    fn look(keeper: &mut Keeper, now: i64) {
        keeper.look(now);
        while !locked(&keeper.service.running).is_empty() {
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
        look(&mut keeper, MONDAY + REST);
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

    #[test]
    fn a_run_that_fails_is_tried_again_and_then_says_why() {
        let (answerer, asked) = counting(|n| (n == 1).then_some("It fell."));
        let (_dir, service) = agreed(answerer, 0);
        let mut keeper = Keeper::new(Arc::clone(&service));
        look(&mut keeper, MONDAY);
        assert!(ran(&service).is_empty(), "nothing to tell yet");
        look(&mut keeper, MONDAY + REST - 1);
        assert_eq!(locked(&asked).len(), 1, "it rests first");
        look(&mut keeper, MONDAY + REST);
        assert!(done(&ran(&service)[0].1).ends_with("It fell."));
        let tomorrow = MONDAY + SECONDS;
        (0..5).for_each(|n| look(&mut keeper, tomorrow + n * REST));
        assert_eq!(locked(&asked).len(), 2 + TRIES as usize);
        let runs = ran(&service);
        assert_eq!(runs.len(), 2);
        assert_eq!(
            done(&runs[1].1),
            "## Rivers\n\nTuesday 10 March\n\nOverloaded."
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
        look(&mut keeper, tomorrow + REST);
        assert_eq!(locked(&asked).len(), 1);
        let ask = ran(&service)[0].0;
        let unknown = Asked {
            ticket: Hash::of(b"none"),
            ..ask
        };
        let told = service.handle(Request::Ask(unknown));
        assert!(
            matches!(told, Response::Refused { .. }),
            "{told:?}"
        );
        let state = settled(&service, ask.ticket);
        assert!(matches!(state, Response::Job(JobState::Done(_))));
    }
}
