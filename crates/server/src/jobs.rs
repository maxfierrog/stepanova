//! # Jobs Module
//!
//! The agent's work. A question asked becomes a job under its ticket: the
//! server reads the session version it was asked from, then, on a thread
//! of its own, draws the question as the model reads it, puts it to the
//! model, converts the answer into rich text and stores its formulas, and
//! records the answer in the jobs table, which devices ask; the feed does
//! not carry it. A job taken back stops at once and is recorded as
//! cancelled; an answer that comes after is dropped. Asking again under a
//! ticket gets the job's state, and starts again a job the server stopped
//! while answering, once. What each attempt cost is counted, whether the
//! answer came or not. While a job runs, it says in a few words what it is
//! doing, for the device to show.

use std::cell::Cell;
use std::io;
use std::io::ErrorKind;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use serde_json::Value;
use serde_json::json;
use stepanova_core::applet::Applet;
use stepanova_core::applet::Value as Applied;
use stepanova_core::codec::Reader;
use stepanova_core::codec::Writer;
use stepanova_core::codec::open;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::portal::Origin;
use stepanova_core::richtext::Block;
use stepanova_core::session::Answer;
use stepanova_core::session::Asked;
use stepanova_core::session::Reply;
use stepanova_core::session::Stage;
use stepanova_core::session::Tier;
use stepanova_core::session::Turn;
use stepanova_core::version::Head;
use stepanova_core::wire::Again;
use stepanova_core::wire::JobState;
use stepanova_core::wire::Response;
use stepanova_core::wire::Spent;
use stepanova_core::wire::TierState;
use tiny_skia::Pixmap;

use crate::Service;
use crate::agent::Lookups;
use crate::agent::Part;
use crate::agent::Prompt;
use crate::agent::Standing;
use crate::agent::prompt;
use crate::claude::Completion;
use crate::claude::Unanswered;
use crate::db::Db;
use crate::locked;
use crate::log;
use crate::prices::name;
use crate::reply::Tex;
use crate::reply::convert;
use crate::reply::shown;
use crate::routines::Due;
use crate::sketch::Script;
use crate::sketch::Sketch;
use crate::sketch::placed;

/* CONSTANTS */

/// How many times a job is started before the server gives it up: once,
/// and once more if the server stopped while answering it.
const TRIES: u64 = 2;
/// The most characters of the step a job says it is on.
const STEP: usize = 80;
/// The most interactive bubbles an answer leaves.
const BUBBLES: usize = 8;
/// The most drawings made for one.
const SKETCHES: usize = 20;
/// About how many tokens of a session what is asked at set times reads.
const RECALL: u64 = 20_000;
/// Why a question goes unanswered that asked for more than it may, or for
/// what the model does not answer.
pub(crate) const LONG: &str = "The question took too long.";
pub(crate) const COSTLY: &str =
    "The question reached the limit of what it may cost.";
pub(crate) const STEPS: &str = "The question reached the limit of its steps.";
pub(crate) const DECLINED: &str = "The model declined the question.";
/// Why a question goes unanswered that the server began too often.
const STOPPED: &str = "The server stopped while answering it.";
/// Why a question goes unanswered once the day's tokens are spent.
pub(crate) const SPENT: &str =
    "The day's tokens are spent; send it again after midnight (UTC).";

/* API STRUCTURES */

/// A tablet that waits for an answer, and shows drawings.
#[derive(Clone, Debug)]
pub struct Asker {
    /// The documents it has changes to that it could not send.
    pub behind: Vec<DocID>,
    /// Which it is.
    pub device: DeviceID,
    /// Whether it shows interactive bubbles as they are made now.
    pub shows: bool,
}

/// A job running: what takes it back, when it began, the step it is on,
/// with whether the agent named one itself, the tablet that waits for it, if
/// that shows drawings, the bubbles left so far, and the drawings made.
pub struct Job {
    step: Mutex<(String, bool)>,
    asker: Option<Asker>,
    sketches: Mutex<Vec<Sketch>>,
    /// The bubbles left, each by its number, or none where one was taken away.
    left: Mutex<Vec<Option<Applet>>>,
    stop: AtomicBool,
    since: Instant,
}

/// A job as it was begun: how many times it was, and the job, or why there
/// is none.
pub(crate) struct Begun {
    pub(crate) job: Result<Arc<Job>, &'static str>,
    pub(crate) tries: u64,
}

/* IMPLEMENTATIONS */

impl Job {
    /// One that begins now, for `asker`, if that shows drawings.
    pub fn begun(asker: Option<Asker>) -> Self {
        Job {
            step: Mutex::new(("Thinking".into(), false)),
            stop: AtomicBool::default(),
            sketches: Mutex::default(),
            left: Mutex::default(),
            since: Instant::now(),
            asker,
        }
    }

    /// The tablet that waits for it, if that shows drawings.
    pub fn device(&self) -> Option<DeviceID> {
        self.asker
            .as_ref()
            .map(|asker| asker.device)
    }

    /// The same, if it shows interactive bubbles too.
    pub fn bubbles(&self) -> Option<DeviceID> {
        self.asker
            .as_ref()
            .filter(|asker| asker.shows)
            .map(|asker| asker.device)
    }

    /// The documents that tablet has changes to that it could not send.
    pub fn behind(&self) -> &[DocID] {
        self.asker
            .as_ref()
            .map_or(&[], |asker| &asker.behind)
    }

    /// Leaves `applet` under its answer, in the place of the one of the number
    /// `of`, if it says one, and else after the others: its own number, from
    /// 1. Fails if there is none of that number, or no room.
    pub fn leave(&self, applet: Applet, of: Option<usize>) -> Result<usize> {
        let mut left = locked(&self.left);
        match of {
            Some(of) => *slot(&mut left, of)? = Some(applet),
            None if left.iter().flatten().count() < BUBBLES => {
                left.push(Some(applet));
            },
            None => bail!("The answer has as many bubbles as it may."),
        }
        Ok(of.unwrap_or(left.len()))
    }

    /// Whether its answer has no bubble but that of the number `of`, if that
    /// says one.
    pub(crate) fn alone(&self, of: Option<usize>) -> bool {
        !locked(&self.left)
            .iter()
            .enumerate()
            .any(|(n, left)| left.is_some() && of != Some(n + 1))
    }

    /// Takes away the bubble of the number `of`. Fails if there is none.
    pub fn takes_back(&self, of: usize) -> Result<()> {
        *slot(&mut locked(&self.left), of)? = None;
        Ok(())
    }

    /// Keeps `sketch` for its answer, unless it has as many as it may: its
    /// number, from 1.
    pub(crate) fn sketched(&self, sketch: Sketch) -> Option<usize> {
        let mut sketches = locked(&self.sketches);
        let room = sketches.len() < SKETCHES;
        sketches.extend(room.then_some(sketch));
        room.then_some(sketches.len())
    }

    /// The drawing made for it already of `source`, written in `script`.
    fn known(&self, script: Script, source: &str) -> Option<Sketch> {
        let sketches = locked(&self.sketches);
        sketches
            .iter()
            .find(|sketch| sketch.shows(script, source))
            .cloned()
    }

    /// `markdown` with the drawings made where it says so.
    pub(crate) fn placed(&self, markdown: &str) -> String {
        placed(markdown, &locked(&self.sketches))
    }

    /// The interactive bubbles left under its answer.
    pub fn left(&self) -> Vec<Applet> {
        locked(&self.left)
            .iter()
            .flatten()
            .cloned()
            .collect()
    }

    /// What is set once it is taken back.
    pub fn stop(&self) -> &AtomicBool {
        &self.stop
    }

    /// Whether it was taken back.
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Says what it does from now on, unless the agent named the step it is
    /// on, which says more.
    pub fn does(&self, what: &str) {
        let mut step = locked(&self.step);
        if !step.1 {
            step.0 = line(what);
        }
    }

    /// Takes the step it is on from now on, as the agent names it.
    pub fn takes(&self, step: &str) {
        *locked(&self.step) = (line(step), true);
    }

    /// The step it is on.
    pub fn step(&self) -> String {
        locked(&self.step).0.clone()
    }
}

/* Utilities for Service */

impl Service {
    /// Takes `ask` as a job, unless it is one already: the job's state. A
    /// version the server does not yet hold whole is refused for now, and one
    /// it cannot read for good. A job recorded as running that no thread runs,
    /// as when the server stopped while answering, is started again, up to
    /// [`TRIES`] starts in all. The version is read, and the turn checked,
    /// without the tables, which other requests go on using meanwhile; they are
    /// checked again before the job is recorded, in case the same question came
    /// twice. The question is drawn, and answered, on the job's own thread, for
    /// `asker`, if that shows drawings: the answer to one that shows no
    /// interactive bubbles has none.
    pub(crate) fn ask(
        self: &Arc<Self>,
        ask: Asked,
        asker: Option<Asker>,
    ) -> Result<Response> {
        let shows = asker
            .as_ref()
            .is_some_and(|asker| asker.shows);
        let state = self.asked(ask, asker)?;
        Ok(match (state, shows) {
            (Response::Job(JobState::Done(answer)), false) => {
                Response::Job(JobState::Done(Answer {
                    applets: Vec::new(),
                    ..answer
                }))
            },
            (state, _) => state,
        })
    }

    fn asked(
        self: &Arc<Self>,
        ask: Asked,
        asker: Option<Asker>,
    ) -> Result<Response> {
        if let Some(state) = self.settled(&self.tables(), &ask.ticket)? {
            return Ok(Response::Job(state));
        }
        if ask.routine() {
            let why = "The server knows of no such run.";
            return Ok(Response::refused(Again::Never, why));
        }
        if self.agent.is_none() {
            let why = "The server has no API key, so it cannot answer.";
            return Ok(Response::refused(Again::Never, why));
        }
        let version = match self.whole(ask.version) {
            Err(e) if !e.is::<io::Error>() => {
                let why = format!("That version cannot be read: {e:#}");
                return Ok(Response::refused(Again::Never, why));
            },
            Ok(None) => {
                let why = "The server does not yet hold all of that version.";
                return Ok(Response::refused(Again::Later, why));
            },
            Ok(Some(version)) => version,
            Err(e) => return Err(e),
        };
        let asks = matches!(
            version.turn(ask.turn),
            Some(Turn::Ask(Stage::Cut(_) | Stage::Pending { .. }))
        );
        if !asks {
            let why = "That turn asks nothing.";
            return Ok(Response::refused(Again::Never, why));
        }
        let mut db = self.tables();
        if let Some(state) = self.settled(&db, &ask.ticket)? {
            return Ok(Response::Job(state));
        }
        if self.ending.load(Ordering::Relaxed) {
            let why = "The server is ending.";
            return Ok(Response::refused(Again::Later, why));
        }
        let job = match self.begin(&mut db, (ask, asker), TRIES)? {
            Begun { job: Err(why), .. } => {
                let failed = JobState::Failed(why.into());
                db.ended(&ask.ticket, &failed, None)?;
                return Ok(Response::Job(failed));
            },
            Begun { job: Ok(job), .. } => job,
        };
        drop(db);
        let service = Arc::clone(self);
        thread::spawn(move || service.run((&ask, &version), &job, None));
        Ok(Response::Job(JobState::Running))
    }

    /// Records `ask` as a job begun once more, for `asker`: the job, or why
    /// it is not to be answered, as if it was begun more than `most` times.
    pub(crate) fn begin(
        &self,
        db: &mut Db,
        (ask, asker): (Asked, Option<Asker>),
        most: u64,
    ) -> Result<Begun> {
        let tries = db.start(ask.ticket, ask.doc)?;
        let over = self.day(db)? >= 100;
        let job = match (tries > most, over) {
            (true, _) => Err(STOPPED),
            (_, true) => Err(SPENT),
            _ => {
                let job = Arc::new(Job::begun(asker));
                locked(&self.running).insert(ask.ticket, Arc::clone(&job));
                Ok(job)
            },
        };
        Ok(Begun { tries, job })
    }

    /// How much of the day's tokens `db` has as spent, in hundredths.
    pub(crate) fn day(&self, db: &Db) -> Result<u64> {
        let agent = self.agent.as_ref();
        let Some(daily) = agent.and_then(|agent| agent.daily) else {
            return Ok(0);
        };
        let usage = db.usage(today())?;
        let spent: u64 = usage
            .iter()
            .map(|(_, spent)| spent.tokens)
            .sum();
        Ok(100 * spent / daily.max(1))
    }

    /// The state of the job under `ticket`, as `db` records it, unless
    /// there is none, or it is recorded as running with no thread to run
    /// it, and so is to be started.
    pub(crate) fn settled(
        &self,
        db: &Db,
        ticket: &Hash,
    ) -> Result<Option<JobState>> {
        let runs = || locked(&self.running).contains_key(ticket);
        Ok(match db.job(ticket)? {
            Some((JobState::Running, _)) if !runs() => None,
            Some((state, _)) => Some(state),
            None => None,
        })
    }

    /// What each tier is, and what it cost from day `since` on; none if
    /// the server has no agent.
    pub(crate) fn tiers(&self, db: &Db, since: u64) -> Result<Response> {
        let Some(agent) = &self.agent else {
            return Ok(Response::Tiers(Vec::new()));
        };
        let failing = locked(&self.failing);
        let tiers = db
            .usage(since)?
            .into_iter()
            .map(|(tier, spent)| TierState {
                model: agent.models.of(tier).to_owned(),
                up: !failing.contains(&tier),
                tokens: spent.tokens,
                tier,
            })
            .collect();
        Ok(Response::Tiers(tiers))
    }

    /// How far the job under `ticket` is, if it runs.
    pub(crate) fn doing(&self, ticket: &Hash) -> Response {
        let running = locked(&self.running);
        let (what, secs) = running
            .get(ticket)
            .map(|job| (job.step(), job.since.elapsed().as_secs()))
            .unwrap_or_default();
        Response::Doing { what, secs }
    }

    /// Counts `spent` as what tier `tier` cost today.
    pub(crate) fn count(&self, tier: Tier, spent: Spent) {
        let counted = self
            .tables()
            .used(today(), tier, spent);
        if let Err(e) = counted {
            log(format_args!("usage of {tier:?}: {e:#}"));
        }
    }

    /// Notes whether tier `tier`'s last answer came.
    fn note(&self, tier: Tier, came: bool) {
        let mut failing = locked(&self.failing);
        if came {
            failing.remove(&tier);
        } else {
            failing.insert(tier);
        }
    }

    /// Stops the job under `ticket`, if it is running: the job's state.
    pub(crate) fn cancel(&self, db: &mut Db, ticket: Hash) -> Result<Response> {
        let Some((state, _)) = db.job(&ticket)? else {
            return Ok(Response::refused(Again::Never, "No such job."));
        };
        if state != JobState::Running {
            return Ok(Response::Job(state));
        }
        let running = locked(&self.running).remove(&ticket);
        if let Some(job) = running {
            job.stop
                .store(true, Ordering::Relaxed);
        }
        let state = JobState::Cancelled;
        db.ended(&ticket, &state, None)?;
        Ok(Response::Job(state))
    }

    /// Answers `ask` from `version`, or what is `due`, then records the
    /// answer, or why there is none, unless the job was taken back meanwhile.
    pub(crate) fn run(
        self: &Arc<Self>,
        (ask, version): (&Asked, &Doc),
        job: &Arc<Job>,
        due: Option<&Due>,
    ) {
        let since = Instant::now();
        let answered = catch_unwind(AssertUnwindSafe(|| {
            let agent = self
                .agent
                .as_ref()
                .ok_or_else(|| anyhow!("The server has no agent."))?;
            let prompt = self
                .looking(job.device(), |look| match due {
                    None => prompt(version, ask.turn, look),
                    Some(due) => Some(due.prompt(version, look)),
                })?
                .ok_or_else(|| anyhow!("That turn asks nothing."))?
                .within(match due {
                    Some(_) => agent.budget.min(RECALL),
                    None => agent.budget,
                });
            self.answered(&prompt, job, || match &agent.harness {
                Some(harness) => {
                    harness.answer(self, (ask, version), &prompt, job)
                },
                None => (agent.answerer)(&prompt, &job.stop),
            })
        }));
        let state = match answered {
            Err(_) => JobState::Failed("The server failed.".into()),
            Ok(Err(e)) => JobState::Failed(format!("{e:#}")),
            Ok(Ok(answer)) => JobState::Done(answer),
        };
        if let JobState::Failed(why) = &state {
            log(format_args!("job {}: {why}", ask.ticket));
        }
        let state = match due {
            Some(due) => self.excused(due, state, since.elapsed()),
            None => state,
        };
        let mut db = self.tables();
        if self.ending.load(Ordering::Relaxed) {
            let _ = db.spare(&ask.ticket);
        }
        if !job.stopped() {
            let ran = due.map(|due| (due.device, *ask));
            if let Err(e) = db.ended(&ask.ticket, &state, ran) {
                log(format_args!("job {}: {e:#}", ask.ticket));
            }
        }
        locked(&self.running).remove(&ask.ticket);
    }

    /// The answer `complete` gives to `prompt`, for `job`, as rich text, its
    /// formulas stored, with the question as the model read it stored
    /// first, as its context.
    fn answered(
        &self,
        prompt: &Prompt,
        job: &Job,
        complete: impl FnOnce() -> Result<Completion>,
    ) -> Result<Answer> {
        let asked = prompt
            .turns
            .last()
            .map_or(&[][..], |said| &said.parts);
        let context = self.keep(asked)?;
        let tier = prompt.params.tier;
        let completion = complete();
        let spent = match &completion {
            Err(e) => e
                .downcast_ref::<Unanswered>()
                .map_or(Spent::default(), |unanswered| unanswered.spent),
            Ok(completion) => completion.spent,
        };
        self.count(tier, spent);
        if !job.stopped() {
            self.note(tier, completion.is_ok());
        }
        let completion = completion?;
        if completion
            .markdown
            .trim()
            .is_empty()
        {
            bail!("The model answered nothing.");
        }
        let answer = job.placed(&completion.markdown);
        let source = format!("{}{answer}", prompt.above);
        let shows = job.device().is_some();
        let reply = Reply {
            blocks: self.set(&source, shows.then_some(job))?,
            source: shown(&source, &Some),
        };
        let mut w = Writer::new();
        w.put(&reply);
        if Reader::new(&w.finish())
            .get::<Reply>()
            .is_err()
        {
            bail!("The answer nests deeper than a session can hold.");
        }
        let left = match prompt.left {
            0 => None,
            1 => Some("1 earlier turn left out".to_owned()),
            n => Some(format!("{n} earlier turns left out")),
        };
        let cut = completion
            .cut
            .then(|| "cut short".to_owned());
        let model = Some(name(&completion.model));
        let label = [model, Some(prompt.params.label()), left, cut]
            .into_iter()
            .flatten()
            .collect::<Vec<String>>()
            .join(" · ");
        Ok(Answer {
            applets: job.left(),
            context,
            reply,
            label,
        })
    }

    /// `markdown` as rich text, its formulas stored, and its drawings, those
    /// made for `job` as they are, if it is for one that shows them.
    pub(crate) fn set(
        &self,
        markdown: &str,
        job: Option<&Job>,
    ) -> Result<Vec<Block>> {
        let draw = |texs: &[Tex]| match &self.math {
            Some(math) => math(texs),
            None => Vec::new(),
        };
        let held = |doc: &DocID| {
            let head = self.tables().head(*doc);
            head.is_ok_and(|head| head.is_some())
        };
        let sketch = |lang: &str, source: &str| {
            let (job, script) = (job?, Script::named(lang)?);
            job.known(script, source)
                .map_or_else(|| Sketch::of(script, source), Ok)
                .map(|sketch| sketch.drawing)
                .inspect_err(|e| log(format_args!("a drawing: {e:#}")))
                .ok()
        };
        let converted = convert(markdown, &draw, &held, &sketch);
        converted
            .objects
            .iter()
            .try_for_each(|object| self.objects.put(object).map(drop))?;
        Ok(converted.blocks)
    }

    /// What `draw` makes with what the server holds: images, stored
    /// questions, facts of quoted sources, and how what interactive bubbles
    /// are of is, on `device`. Fails if one of them cannot be read, rather
    /// than draw without it.
    pub(crate) fn looking<T>(
        &self,
        device: Option<DeviceID>,
        draw: impl FnOnce(&Lookups) -> T,
    ) -> Result<T> {
        let failed = Cell::new(None);
        let read = |name: &Hash| match self.objects.read(name) {
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => {
                failed.set(Some(anyhow!("{name} cannot be read: {e}")));
                None
            },
            Ok(bytes) => Some(bytes),
        };
        let image = |png: &Hash| Pixmap::decode_png(&read(png)?).ok();
        let stored = |context: &Hash| kept(context, &read);
        let facts = |origin: &Origin| self.standing(origin);
        let now = |value: &Applied| self.now(value, device);
        let look = Lookups {
            stored: &stored,
            image: &image,
            facts: &facts,
            now: &now,
        };
        let drawn = draw(&look);
        match failed.take() {
            Some(e) => Err(e),
            None => Ok(drawn),
        }
    }

    /// Stores `parts`, a question as the model reads it: each image as an
    /// object, and a list of the parts naming them, whose name it returns.
    pub(crate) fn keep(&self, parts: &[Part]) -> Result<Hash> {
        let listed = parts
            .iter()
            .map(|part| match part {
                Part::Image(png) => {
                    let name = self.objects.put(png)?;
                    Ok(json!({ "image": name.to_string() }))
                },
                Part::Text(text) => Ok(json!({ "text": text })),
            })
            .collect::<Result<Vec<Value>>>()?;
        let list = json!({ "parts": listed }).to_string();
        Ok(self.objects.put(list.as_bytes())?)
    }

    /// What the server knows now of the source `origin` quotes: of one
    /// deleted it keeps the card, and not the head.
    pub(crate) fn standing(&self, origin: &Origin) -> Standing {
        let db = self.tables();
        let doc = origin.path.doc;
        match (db.head(doc), db.card(doc)) {
            (Ok(Some((head, _))), _) if head != origin.version.head => {
                Standing::Changed
            },
            (Ok(Some(_)), _) => Standing::Same,
            (_, Ok(Some(_))) => Standing::Deleted,
            _ => Standing::Missing,
        }
    }

    /// The document checkpoint `head` holds, if the server holds all of it
    /// a question is drawn from: the checkpoint, its tree, and every file
    /// the tree names, such as a quoted image. The versions its links stamp
    /// may be missing; a push sends them only as far as the device holds
    /// them.
    pub(crate) fn whole(&self, head: Hash) -> Result<Option<Doc>> {
        if !self.shows(head)? {
            return Ok(None);
        }
        let checkpoint: Head = open(&self.objects.read(&head)?)?;
        let tree: Tree = open(
            &self
                .objects
                .read(&checkpoint.tree)?,
        )?;
        let files = tree.files();
        if !files
            .iter()
            .all(|file| self.objects.has(file))
        {
            return Ok(None);
        }
        Ok(Some(Doc::from(tree, checkpoint.next)?))
    }
}

/// The place in `left` of the bubble of the number `of`, if there is one.
fn slot(left: &mut [Option<Applet>], of: usize) -> Result<&mut Option<Applet>> {
    let known: Vec<String> = (1..)
        .zip(&*left)
        .filter(|(_, applet)| applet.is_some())
        .map(|(n, _): (usize, _)| n.to_string())
        .collect();
    of.checked_sub(1)
        .and_then(|at| left.get_mut(at))
        .filter(|applet| applet.is_some())
        .with_context(|| match known.is_empty() {
            true => "There is no bubble under your answer yet.".to_owned(),
            false => format!(
                "There is no bubble {of} under your answer, only {}.",
                known.join(", ")
            ),
        })
}

/// Today, in days since 1970 (UTC).
pub(crate) fn today() -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    now.as_secs() / 86_400
}

/// `what` on one line, cut to what a device shows.
fn line(what: &str) -> String {
    let words = what
        .split_whitespace()
        .collect::<Vec<&str>>()
        .join(" ");
    match words.char_indices().nth(STEP) {
        Some((at, _)) => format!("{}…", words[..at].trim_end()),
        None => words,
    }
}

/// The question stored under `context`, if it is, whole, as `read` reads
/// objects.
fn kept(
    context: &Hash,
    read: &impl Fn(&Hash) -> Option<Vec<u8>>,
) -> Option<Vec<Part>> {
    let list: Value = serde_json::from_slice(&read(context)?).ok()?;
    list["parts"]
        .as_array()?
        .iter()
        .map(|part| {
            if let Some(text) = part["text"].as_str() {
                return Some(Part::Text(text.to_owned()));
            }
            let name = Hash::parse(part["image"].as_str()?)?;
            Some(Part::Image(read(&name)?))
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use std::fs;
    use std::path::Path;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;
    use std::time::Instant;

    use stepanova_core::codec::seal;
    use stepanova_core::geom::Point;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Spot;
    use stepanova_core::glyph::Stroke;
    use stepanova_core::glyph::Tree;
    use stepanova_core::hash::DeviceID;
    use stepanova_core::hash::DocID;
    use stepanova_core::richtext::Block;
    use stepanova_core::richtext::Figure;
    use stepanova_core::richtext::Inline;
    use stepanova_core::session::Cut;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Params;
    use stepanova_core::session::Session;
    use stepanova_core::session::Stage;
    use stepanova_core::session::Turn;
    use stepanova_core::version::Head;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Reach;
    use stepanova_core::wire::Request;
    use stepanova_draw::drawing::Drawing;
    use tempfile::TempDir;
    use tempfile::tempdir;

    use crate::Agent;
    use crate::Answerer;
    use crate::claude::Completion;
    use crate::claude::Models;
    use crate::reply::Formula;
    use crate::reply::each;

    /// So many tokens, at no price.
    fn tokens(tokens: u64) -> Spent {
        Spent { micros: 0, tokens }
    }

    /// A session version, stored, asking a question in turn 1.
    pub(crate) fn asked(service: &Service) -> Hash {
        let spots = [(0, 0), (40, 30)].map(|(x, y)| Spot {
            at: Point::new(Sp(x << 16), Sp(y << 16)),
            pressure: 30_000,
        });
        let brush = Brush {
            version: 1,
            min: Sp(1 << 16),
            max: Sp(2 << 16),
        };
        let paint = Paint { tone: 0, color: 0 };
        let ink = Body::Stroke(Stroke::new(brush, paint, &spots).unwrap());
        let line = [(0, 900), (500, 900)]
            .map(|(x, y)| Point::new(Sp(x << 16), Sp(y << 16)));
        let params = Params {
            effort: Effort::High,
            tier: Tier::Strongest,
        };
        let cut = Cut {
            line: line.to_vec(),
            params,
        };
        let turn = Turn::Ask(Stage::Cut(cut));
        let tree = Tree {
            kids: vec![Tree {
                kids: vec![Tree::leaf(GlyphID(2), ink)],
                ..Tree::leaf(GlyphID(1), Body::Turn(Box::new(turn)))
            }],
            ..Tree::leaf(
                GlyphID::ROOT,
                Body::Session(Session {
                    width: Sp(500 << 16),
                }),
            )
        };
        stored(service, &tree)
    }

    /// `tree`, stored as a version, with no files it names: its checkpoint.
    pub(crate) fn stored(service: &Service, tree: &Tree) -> Hash {
        let tree = service
            .objects
            .put(&seal(tree))
            .unwrap();
        let head = Head {
            device: DeviceID::new([1; 16]),
            time: Stamp(1),
            parent: None,
            next: 3,
            tree,
        };
        service
            .objects
            .put(&seal(&head))
            .unwrap()
    }

    pub(crate) fn served(answerer: Answerer) -> (TempDir, Arc<Service>) {
        let dir = tempdir().unwrap();
        let service = reopened(dir.path(), answerer);
        (dir, service)
    }

    /// A question of the version [`asked`] stores in `service`, called
    /// `ticket`.
    pub(crate) fn ask(service: &Service, ticket: &[u8]) -> Asked {
        Asked {
            doc: DocID::new([3; 16]),
            ticket: Hash::of(ticket),
            version: asked(service),
            turn: GlyphID(1),
        }
    }

    /// The answer to `ask` of `service`, or its failure, once it comes.
    pub(crate) fn answered(service: &Arc<Service>, ask: &Asked) -> JobState {
        service.handle(Request::Ask(*ask));
        match settled(service, ask.ticket) {
            Response::Job(state) => state,
            other => panic!("a job: {other:?}"),
        }
    }

    /// What each tier of `service` answered since day `since`.
    fn tiers(service: &Arc<Service>, since: u64) -> Vec<TierState> {
        match service.handle(Request::Tiers { since }) {
            Response::Tiers(tiers) => tiers,
            other => panic!("tiers: {other:?}"),
        }
    }

    /// The server keeping its tables in `dir`, opened again, answering with
    /// `answerer`. One before that stopped would have let go of its lock;
    /// here it may still be answering.
    pub(crate) fn reopened(dir: &Path, answerer: Answerer) -> Arc<Service> {
        let _ = fs::remove_file(dir.join("LOCK"));
        let draw = each(|tex| {
            Some(Formula {
                svg: tex.as_bytes().to_vec(),
                height: Sp(5),
                width: Sp(9),
                depth: Sp(1),
            })
        });
        let models = Models::all("model");
        let service = Service::open(dir)
            .unwrap()
            .answering(Agent::new(answerer, models))
            .drawing(draw);
        Arc::new(service)
    }

    /// An answerer that sets `waiting` once asked, then answers nothing
    /// until `release` is set, or its job is taken back.
    fn blocking(
        waiting: &Arc<AtomicBool>,
        release: &Arc<AtomicBool>,
    ) -> Answerer {
        let (asked, held) = (Arc::clone(waiting), Arc::clone(release));
        Arc::new(move |_: &Prompt, stop: &AtomicBool| {
            asked.store(true, Ordering::Relaxed);
            while !held.load(Ordering::Relaxed) && !stop.load(Ordering::Relaxed)
            {
                thread::sleep(Duration::from_millis(5));
            }
            Err(anyhow::anyhow!("Let go."))
        })
    }

    /// Waits until `flag` is set, or a while passes.
    fn waited(flag: &AtomicBool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !flag.load(Ordering::Relaxed) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// An answerer answering `markdown` at once.
    fn answering(markdown: &'static str) -> Answerer {
        Arc::new(move |_: &Prompt, _: &AtomicBool| {
            Ok(Completion {
                cut: false,
                markdown: markdown.into(),
                model: "model".into(),
                spent: tokens(1),
            })
        })
    }

    /// The state of the job under `ticket` once it is not running, or the
    /// last one seen after a while.
    pub(crate) fn settled(service: &Arc<Service>, ticket: Hash) -> Response {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let job = service
                .tables()
                .job(&ticket)
                .unwrap();
            let state = Response::Job(job.unwrap().0);
            if state != Response::Job(JobState::Running)
                || Instant::now() > deadline
            {
                return state;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn each_tier_tells_its_model_its_cost_and_whether_it_answers() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let answerer: Answerer = Arc::new(move |_: &Prompt, _: &AtomicBool| {
            match counted.fetch_add(1, Ordering::Relaxed) {
                0 => Ok(Completion {
                    cut: false,
                    markdown: "Yes.".into(),
                    model: "model".into(),
                    spent: tokens(42),
                }),
                _ => Err(anyhow::anyhow!("Overloaded.")),
            }
        });
        let (_dir, service) = served(answerer);
        let fresh = tiers(&service, 0);
        assert_eq!(fresh.len(), 3, "every tier, before any answer");
        assert!(
            fresh
                .iter()
                .all(|tier| tier.up && tier.tokens == 0)
        );
        answered(&service, &ask(&service, b"first"));
        let strongest = |service| tiers(service, 0)[2].clone();
        assert_eq!(
            strongest(&service),
            TierState {
                model: "model".into(),
                tier: Tier::Strongest,
                tokens: 42,
                up: true,
            }
        );
        answered(&service, &ask(&service, b"second"));
        assert!(!strongest(&service).up, "its last answer failed");
        let later = tiers(&service, today() + 1);
        assert_eq!(
            later[2].tokens, 0,
            "nothing counted from tomorrow"
        );
    }

    #[test]
    fn a_job_says_what_it_is_doing_while_it_runs() {
        let (waiting, release) = (Arc::default(), Arc::default());
        let (_dir, service) = served(blocking(&waiting, &release));
        let ask = ask(&service, b"doing");
        let doing = || match service.handle(Request::Doing(ask.ticket)) {
            Response::Doing { what, secs } => (what, secs),
            other => panic!("{other:?}"),
        };
        assert_eq!(doing(), (String::new(), 0), "no such job");
        service.handle(Request::Ask(ask));
        let job = locked(&service.running)[&ask.ticket].clone();
        assert_eq!(doing().0, "Thinking");
        job.does("Reading  On\n Rivers");
        assert_eq!(doing().0, "Reading On Rivers");
        job.takes("Comparing the two papers");
        job.does("Running code");
        assert_eq!(
            doing().0,
            "Comparing the two papers",
            "as it says itself"
        );
        job.takes(&"word ".repeat(100));
        assert!(
            job.step().chars().count() <= STEP + 1,
            "on one line"
        );
        service.handle(Request::Cancel(ask.ticket));
        assert_eq!(doing(), (String::new(), 0), "taken back");
    }

    #[test]
    fn the_agent_tells_its_models_and_what_they_cost() {
        let bare = tempdir().unwrap();
        let bare = Arc::new(Service::open(bare.path()).unwrap());
        assert_eq!(bare.handle(Request::Agent), Response::Agent(None));
        let answerer: Answerer = Arc::new(|_: &Prompt, _: &AtomicBool| {
            Ok(Completion {
                spent: Spent {
                    micros: 1_500,
                    tokens: 42,
                },
                model: "claude-opus-5-5".into(),
                markdown: "Yes.".into(),
                cut: false,
            })
        });
        let dir = tempdir().unwrap();
        let service = Service::open(dir.path())
            .unwrap()
            .answering(Agent {
                daily: Some(1_000),
                ..Agent::new(answerer, Models::all("claude-opus-5-5"))
            });
        let service = Arc::new(service);
        let earlier = Spent {
            micros: 7,
            tokens: 1,
        };
        let day = today() - 40;
        let counted = service
            .tables()
            .used(day, Tier::Strongest, earlier);
        counted.unwrap();
        answered(&service, &ask(&service, b"cost"));
        let Response::Agent(Some(agent)) = service.handle(Request::Agent)
        else {
            panic!("an agent");
        };
        assert_eq!(agent.reach, Reach::Nothing, "it only answers");
        assert_eq!(agent.daily, Some(1_000));
        let strongest = &agent.tiers[2];
        assert_eq!(strongest.name, "Opus 5.5");
        assert_eq!(strongest.price, Some((4_000_000, 20_000_000)));
        assert_eq!(strongest.today.micros, 1_500);
        assert_eq!(
            strongest.month.tokens, 42,
            "not what is long past"
        );
        assert_eq!(strongest.allowed, None, "it cannot be asked");
        assert_eq!(agent.tiers[0].today, Spent::default());
    }

    #[test]
    fn a_question_the_server_stopped_answering_is_answered_after_a_restart() {
        let (waiting, release) = (Arc::default(), Arc::default());
        let (dir, first) = served(blocking(&waiting, &release));
        let ask = ask(&first, b"restart");
        let asking = Request::Ask(ask);
        let running = Response::Job(JobState::Running);
        assert_eq!(
            first.handle(asking.clone()),
            running,
            "before any answer"
        );
        waited(&waiting);
        let again = reopened(dir.path(), answering("Yes."));
        assert_eq!(again.handle(asking), running, "started again");
        let Response::Job(JobState::Done(answer)) = settled(&again, ask.ticket)
        else {
            panic!("an answer");
        };
        assert_eq!(answer.reply.source, "Yes.");
        release.store(true, Ordering::Relaxed);
    }

    #[test]
    fn a_question_asked_again_as_the_server_ends_is_not_started_there() {
        let (waiting, release) = (Arc::default(), Arc::default());
        let (_dir, service) = served(blocking(&waiting, &release));
        let ask = ask(&service, b"ending");
        service.handle(Request::Ask(ask));
        waited(&waiting);
        release.store(true, Ordering::Relaxed);
        service.halt();
        let other = Asked {
            ticket: Hash::of(b"other"),
            ..ask
        };
        let later = service.handle(Request::Ask(other));
        assert!(
            matches!(
                later,
                Response::Refused {
                    again: Again::Later,
                    ..
                }
            ),
            "{later:?}"
        );
        let job = service.tables().job(&other.ticket);
        assert_eq!(job.unwrap(), None, "no try of it is spent");
    }

    #[test]
    fn a_question_fails_once_the_days_tokens_are_spent() {
        let dir = tempdir().unwrap();
        let service = Service::open(dir.path())
            .unwrap()
            .answering(Agent {
                daily: Some(100),
                ..Agent::new(answering("Yes."), Models::all("model"))
            });
        let service = Arc::new(service);
        let spend = |count| {
            service
                .tables()
                .used(today(), Tier::Fast, tokens(count))
                .unwrap()
        };
        spend(99);
        let under = service.handle(Request::Ask(ask(&service, b"under")));
        assert_eq!(
            under,
            Response::Job(JobState::Running),
            "under it"
        );
        spend(1);
        let over = service.handle(Request::Ask(ask(&service, b"over")));
        let failed = Response::Job(JobState::Failed(SPENT.into()));
        assert_eq!(over, failed, "past it");
        settled(&service, Hash::of(b"under"));
    }

    #[test]
    fn a_question_stopped_by_a_server_that_ends_loses_no_try() {
        let (dir, first) = served(blocking(&Arc::default(), &Arc::default()));
        let ask = ask(&first, b"restarted");
        drop(first);
        let ended = (0..2 * TRIES).all(|_| {
            let (waiting, release) = (Arc::default(), Arc::default());
            let service = reopened(dir.path(), blocking(&waiting, &release));
            service.handle(Request::Ask(ask));
            waited(&waiting);
            let ending = Arc::clone(&service);
            let halted = thread::spawn(move || ending.halt());
            thread::sleep(Duration::from_millis(20));
            release.store(true, Ordering::Relaxed);
            halted.join().is_ok()
        });
        assert!(ended);
        let last = reopened(dir.path(), answering("Yes."));
        assert!(matches!(answered(&last, &ask), JobState::Done(_)));
    }

    #[test]
    fn a_question_is_started_twice_at_most() {
        let (waiting, release) = (Arc::default(), Arc::default());
        let (dir, first) = served(blocking(&waiting, &release));
        let ask = ask(&first, b"tries");
        let asking = Request::Ask(ask);
        first.handle(asking.clone());
        waited(&waiting);
        let asked: Arc<AtomicBool> = Arc::default();
        let second = reopened(dir.path(), blocking(&asked, &release));
        let running = Response::Job(JobState::Running);
        assert_eq!(second.handle(asking.clone()), running);
        waited(&asked);
        let third = reopened(dir.path(), answering("Yes."));
        let Response::Job(JobState::Failed(why)) = third.handle(asking) else {
            panic!("given up");
        };
        assert!(why.contains("stopped"), "{why}");
        release.store(true, Ordering::Relaxed);
    }

    #[test]
    fn what_an_answer_that_never_came_cost_is_counted() {
        let failing: Answerer = Arc::new(|_: &Prompt, _: &AtomicBool| {
            let why = "The answer broke off.".into();
            Err(Unanswered {
                spent: tokens(9),
                why,
            }
            .into())
        });
        let (_dir, service) = served(failing);
        let ask = ask(&service, b"unanswered");
        let failed = JobState::Failed("The answer broke off.".into());
        assert_eq!(answered(&service, &ask), failed);
        assert_eq!(
            tiers(&service, 0)[2].tokens,
            9,
            "the strongest tier asked, and paid"
        );
    }

    #[test]
    fn an_answer_cut_at_its_length_is_kept_and_says_so() {
        let answerer: Answerer = Arc::new(|_: &Prompt, _: &AtomicBool| {
            Ok(Completion {
                markdown: "It is".into(),
                model: "model".into(),
                spent: tokens(1),
                cut: true,
            })
        });
        let (_dir, service) = served(answerer);
        let ask = ask(&service, b"ticket");
        let JobState::Done(answer) = answered(&service, &ask) else {
            panic!("an answer");
        };
        assert_eq!(
            answer.label,
            "model · strongest · high · cut short"
        );
        assert_eq!(answer.reply.source, "It is");
    }

    #[test]
    fn a_drawing_in_an_answer_is_shown_by_a_tablet_that_can() {
        let markdown = "Rivers:\n\n```svg\n<svg \
                        xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 60 \
                        30\"><path d=\"M0 0H60V30Z\" fill=\"#c00\"/></svg>\n```";
        let (_dir, service) = served(answering(markdown));
        let earlier = ask(&service, b"an earlier tablet");
        let JobState::Done(answer) = answered(&service, &earlier) else {
            panic!("an answer");
        };
        let code = &answer.reply.blocks[1];
        assert!(matches!(code, Block::Code { .. }), "{code:?}");
        let ask = ask(&service, b"a tablet");
        service.handle(Request::Seek {
            device: DeviceID::new([4; 16]),
            behind: Vec::new(),
            ask,
        });
        let answer = settled(&service, ask.ticket);
        let Response::Job(JobState::Done(answer)) = answer else {
            panic!("an answer: {answer:?}");
        };
        assert_eq!(answer.reply.source, markdown, "to be read again");
        let Block::Image(figure) = &answer.reply.blocks[1] else {
            panic!("a drawing: {:?}", answer.reply.blocks);
        };
        assert_eq!(
            (figure.width, figure.height),
            (Sp(60 << 16), Sp(30 << 16))
        );
        let stored = service
            .objects
            .read(&figure.object)
            .unwrap();
        let drawing = Drawing::read(&stored).unwrap();
        assert_eq!(drawing.shapes[0].rgb, 0xcc_0000);
    }

    #[test]
    fn a_version_held_but_in_part_is_asked_once_it_is_whole() {
        let (_dir, service) = served(answering("Yes."));
        let svg = b"a formula's figure";
        let figure = Figure {
            object: Hash::of(svg),
            height: Sp(1 << 16),
            width: Sp(1 << 16),
        };
        let reply = Body::Reply(Arc::new(Reply {
            blocks: vec![Block::Math(figure)],
            source: "$$x$$".into(),
        }));
        let label = "Fast".into();
        let turn = Body::Turn(Box::new(Turn::Reply {
            context: None,
            label,
        }));
        let session = Body::Session(Session {
            width: Sp(500 << 16),
        });
        let tree = Tree {
            kids: vec![Tree {
                kids: vec![Tree::leaf(GlyphID(2), reply)],
                ..Tree::leaf(GlyphID(1), turn)
            }],
            ..Tree::leaf(GlyphID::ROOT, session)
        };
        let ask = Asked {
            doc: DocID::new([3; 16]),
            version: stored(&service, &tree),
            ticket: Hash::of(b"ticket"),
            turn: GlyphID(1),
        };
        let early = service.handle(Request::Ask(ask));
        let why = "The server does not yet hold all of that version.";
        assert_eq!(early, Response::refused(Again::Later, why));
        service.objects.put(svg).unwrap();
        let whole = service.handle(Request::Ask(ask));
        let why = "That turn asks nothing.";
        assert_eq!(
            whole,
            Response::refused(Again::Never, why),
            "read"
        );
        let broken = Tree::leaf(GlyphID::ROOT, Body::Snap);
        let broken = Asked {
            version: stored(&service, &broken),
            ..ask
        };
        let never = service.handle(Request::Ask(broken));
        assert!(
            matches!(
                never,
                Response::Refused {
                    again: Again::Never,
                    ..
                }
            ),
            "unreadable: {never:?}"
        );
    }

    #[test]
    fn a_question_is_answered_as_rich_text_and_not_fed() {
        let answerer: Answerer = Arc::new(|prompt: &Prompt, _: &AtomicBool| {
            assert_eq!(prompt.turns.len(), 1);
            Ok(Completion {
                cut: false,
                spent: tokens(0),
                markdown: "It is $x$.".into(),
                model: "claude-opus-5-5".into(),
            })
        });
        let (_dir, service) = served(answerer);
        let ask = ask(&service, b"ticket");
        let fed = |service: &Arc<Service>| {
            let since = Request::Feed(0, false);
            match service.handle(since) {
                Response::Feed { items, .. } => items.items.len(),
                other => panic!("a feed: {other:?}"),
            }
        };
        let before = fed(&service);
        let first = service.handle(Request::Ask(ask));
        assert_eq!(first, Response::Job(JobState::Running));
        let Response::Job(JobState::Done(answer)) =
            settled(&service, ask.ticket)
        else {
            panic!("an answer");
        };
        assert_eq!(answer.label, "Opus 5.5 · strongest · high");
        let object = |name: &Hash| service.objects.read(name).ok();
        let read = kept(&answer.context, &object).unwrap();
        assert!(
            matches!(read[..], [Part::Image(_)]),
            "the question as the model read it, kept as the context"
        );
        assert_eq!(answer.reply.source, "It is $x$.");
        let Block::Para(runs) = &answer.reply.blocks[0] else {
            panic!("a paragraph");
        };
        let Inline::Math { figure, .. } = &runs[1] else {
            panic!("a formula");
        };
        assert!(
            service.objects.has(&figure.object),
            "its picture stored"
        );
        let again = service.handle(Request::Ask(ask));
        assert_eq!(
            again,
            Response::Job(JobState::Done(answer.clone())),
            "a retry"
        );
        assert_eq!(fed(&service), before, "the answer is not fed");
    }

    #[test]
    fn an_answer_a_session_cannot_hold_fails_and_the_feed_goes_on() {
        let answers = ["   \n".to_owned(), "panic".into()];
        answers
            .into_iter()
            .enumerate()
            .for_each(|(n, markdown)| {
                let answerer: Answerer =
                    Arc::new(move |_: &Prompt, _: &AtomicBool| {
                        if markdown == "panic" {
                            panic!("a bug in the job");
                        }
                        Ok(Completion {
                            cut: false,
                            spent: tokens(0),
                            markdown: markdown.clone(),
                            model: "claude-opus-5-5".into(),
                        })
                    });
                let (_dir, service) = served(answerer);
                let ask = ask(&service, b"unheld");
                let state = answered(&service, &ask);
                assert!(
                    matches!(state, JobState::Failed(_)),
                    "answer {n}: {state:?}"
                );
                let feed = service.handle(Request::Feed(0, false));
                assert!(matches!(feed, Response::Feed { .. }), "{feed:?}");
                let again = service.handle(Request::Ask(ask));
                assert!(matches!(again, Response::Job(_)), "not poisoned");
            });
    }

    #[test]
    fn a_question_stopped_as_the_server_ends_stays_to_be_answered() {
        let answerer: Answerer = Arc::new(|_: &Prompt, stop: &AtomicBool| {
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(5));
            }
            bail!("Taken back.")
        });
        let (dir, service) = served(answerer);
        let ask = ask(&service, b"ended");
        service.handle(Request::Ask(ask));
        service.halt();
        assert!(locked(&service.running).is_empty(), "it ended");
        let next = reopened(dir.path(), answering("Yes."));
        next.handle(Request::Ask(ask));
        let state = settled(&next, ask.ticket);
        assert!(matches!(state, Response::Job(JobState::Done(_))));
    }

    #[test]
    fn a_job_taken_back_stays_cancelled() {
        let answerer: Answerer = Arc::new(|_: &Prompt, stop: &AtomicBool| {
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(5));
            }
            Ok(Completion {
                cut: false,
                spent: tokens(0),
                markdown: "Too late.".into(),
                model: "claude-opus-5-5".into(),
            })
        });
        let (_dir, service) = served(answerer);
        let ask = ask(&service, b"slow");
        service.handle(Request::Ask(ask));
        let cancelled = service.handle(Request::Cancel(ask.ticket));
        assert_eq!(cancelled, Response::Job(JobState::Cancelled));
        thread::sleep(Duration::from_millis(100));
        let state = service.handle(Request::Ask(ask));
        assert_eq!(
            state,
            Response::Job(JobState::Cancelled),
            "the late answer is dropped"
        );
    }
}
