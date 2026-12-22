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
//! answer came or not.

use std::cell::Cell;
use std::io;
use std::io::ErrorKind;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use serde_json::Value;
use serde_json::json;
use stepanova_core::codec::Reader;
use stepanova_core::codec::Writer;
use stepanova_core::codec::open;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::Hash;
use stepanova_core::portal::Origin;
use stepanova_core::session::Answer;
use stepanova_core::session::Reply;
use stepanova_core::session::Stage;
use stepanova_core::session::Tier;
use stepanova_core::session::Turn;
use stepanova_core::version::Head;
use stepanova_core::wire::Again;
use stepanova_core::wire::Ask;
use stepanova_core::wire::JobState;
use stepanova_core::wire::Response;
use stepanova_core::wire::TierState;
use tiny_skia::Pixmap;

use crate::Answerer;
use crate::BUDGET;
use crate::Service;
use crate::agent::Fact;
use crate::agent::Lookups;
use crate::agent::Part;
use crate::agent::Prompt;
use crate::agent::prompt;
use crate::claude::Unanswered;
use crate::db::Db;
use crate::reply::convert;

/* CONSTANTS */

/// How many times a job is started before the server gives it up: once,
/// and once more if the server stopped while answering it.
const TRIES: u64 = 2;
/// Why a question goes unanswered once the day's tokens are spent.
const SPENT: &str =
    "The day's tokens are spent; send it again after midnight (UTC).";

/* Utilities for Service */

impl Service {
    /// Takes `ask` as a job, unless it is one already: the job's state. A
    /// version the server does not yet hold whole is refused for now, and
    /// one it cannot read for good.
    /// A job recorded as running that no thread runs, as when the server
    /// stopped while answering, is started again, up to [`TRIES`] starts in
    /// all. The version is read, and the turn checked, without the tables,
    /// which other requests go on using meanwhile; they are checked again
    /// before the job is recorded, in case the same question came twice.
    /// The question is drawn, and answered, on the job's own thread.
    pub(crate) fn ask(self: &Arc<Self>, ask: Ask) -> Result<Response> {
        if let Some(state) = self.settled(&self.tables(), &ask.ticket)? {
            return Ok(Response::Job(state));
        }
        let Some(agent) = &self.agent else {
            let why = "No model is set up.";
            return Ok(Response::refused(Again::Never, why));
        };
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
        let twice = db.start(ask.ticket, ask.session)? > TRIES;
        let spent: u64 = db
            .usage(today())?
            .iter()
            .map(|(_, tokens)| tokens)
            .sum();
        let over = agent
            .daily
            .is_some_and(|daily| spent >= daily);
        let why = match (twice, over) {
            (true, _) => Some("The server stopped while answering it, twice."),
            (_, true) => Some(SPENT),
            _ => None,
        };
        if let Some(why) = why {
            let failed = JobState::Failed(why.into());
            db.work(ask.ticket, ask.session, failed.clone())?;
            return Ok(Response::Job(failed));
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(ask.ticket, Arc::clone(&stop));
        drop(db);
        let service = Arc::clone(self);
        let answerer = Arc::clone(&agent.answerer);
        thread::spawn(move || service.run(&ask, &version, &answerer, &stop));
        Ok(Response::Job(JobState::Running))
    }

    /// The state of the job under `ticket`, as `db` records it, unless
    /// there is none, or it is recorded as running with no thread to run
    /// it, and so is to be started.
    fn settled(&self, db: &Db, ticket: &Hash) -> Result<Option<JobState>> {
        let runs = || {
            self.running
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains_key(ticket)
        };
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
        let failing = self
            .failing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let tiers = db
            .usage(since)?
            .into_iter()
            .map(|(tier, tokens)| TierState {
                model: agent.models.of(tier).to_owned(),
                up: !failing.contains(&tier),
                tokens,
                tier,
            })
            .collect();
        Ok(Response::Tiers(tiers))
    }

    /// Notes whether tier `tier`'s last answer came.
    fn note(&self, tier: Tier, came: bool) {
        let mut failing = self
            .failing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if came {
            failing.remove(&tier);
        } else {
            failing.insert(tier);
        }
    }

    /// Stops the job under `ticket`, if it is running: the job's state.
    pub(crate) fn cancel(&self, db: &mut Db, ticket: Hash) -> Result<Response> {
        let Some((state, session)) = db.job(&ticket)? else {
            return Ok(Response::refused(Again::Never, "No such job."));
        };
        if state != JobState::Running {
            return Ok(Response::Job(state));
        }
        let running = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&ticket);
        if let Some(stop) = running {
            stop.store(true, Ordering::Relaxed);
        }
        db.work(ticket, session, JobState::Cancelled)?;
        Ok(Response::Job(JobState::Cancelled))
    }

    /// Answers `ask` from `version` with `answerer`, then records the
    /// answer, or why there is none, unless the job was stopped meanwhile.
    fn run(
        &self,
        ask: &Ask,
        version: &Doc,
        answerer: &Answerer,
        stop: &AtomicBool,
    ) {
        let budget = self
            .agent
            .as_ref()
            .map_or(BUDGET, |agent| agent.budget);
        let answered = catch_unwind(AssertUnwindSafe(|| {
            let prompt = self
                .drawn(version, ask.turn)?
                .ok_or_else(|| anyhow!("That turn asks nothing."))?;
            self.answered(&prompt.within(budget), answerer, stop)
        }));
        let state = match answered {
            Err(_) => JobState::Failed("The server failed.".into()),
            Ok(Err(e)) => JobState::Failed(format!("{e:#}")),
            Ok(Ok(answer)) => JobState::Done(answer),
        };
        let mut db = self.tables();
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&ask.ticket);
        let running = matches!(
            db.job(&ask.ticket),
            Ok(Some((JobState::Running, _)))
        );
        if running && !stop.load(Ordering::Relaxed) {
            let recorded = db.work(ask.ticket, ask.session, state);
            if let Err(e) = recorded {
                eprintln!("stepanova-server: job {}: {e:#}", ask.ticket);
            }
        }
    }

    /// The model's answer to `prompt`, as rich text, its formulas stored,
    /// with the question as the model read it stored first, as its context.
    fn answered(
        &self,
        prompt: &Prompt,
        answerer: &Answerer,
        stop: &AtomicBool,
    ) -> Result<Answer> {
        let asked = prompt
            .turns
            .last()
            .map_or(&[][..], |said| &said.parts);
        let context = self.keep(asked)?;
        let tier = prompt.params.tier;
        let completion = answerer(prompt, stop);
        let tokens = match &completion {
            Err(e) => e
                .downcast_ref::<Unanswered>()
                .map_or(0, |unanswered| unanswered.tokens),
            Ok(completion) => completion.tokens,
        };
        let counted = self
            .tables()
            .used(today(), tier, tokens);
        if let Err(e) = counted {
            eprintln!("stepanova-server: usage of {tier:?}: {e:#}");
        }
        if !stop.load(Ordering::Relaxed) {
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
        let math = self.math.as_ref();
        let draw =
            |tex: &str, apart: bool| math.and_then(|draw| draw(tex, apart));
        let converted = convert(&completion.markdown, &draw);
        converted
            .objects
            .iter()
            .try_for_each(|object| self.objects.put(object).map(drop))?;
        let reply = Reply {
            blocks: converted.blocks,
            source: completion.markdown,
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
        let label = [Some(prompt.params.label()), left, cut]
            .into_iter()
            .flatten()
            .collect::<Vec<String>>()
            .join(" · ");
        Ok(Answer {
            context,
            reply,
            label,
        })
    }

    /// Turn `turn` of `version` as the model reads it, drawn with the
    /// images, stored questions and facts of quoted sources the server
    /// holds; nothing if it asks nothing. Fails if one of them cannot be
    /// read, rather than ask without it.
    fn drawn(&self, version: &Doc, turn: GlyphID) -> Result<Option<Prompt>> {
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
        let facts = |origin: &Origin| self.fact(origin);
        let look = Lookups {
            image: &image,
            stored: &stored,
            facts: &facts,
        };
        let drawn = prompt(version, turn, &look);
        match failed.take() {
            Some(e) => Err(e),
            None => Ok(drawn),
        }
    }

    /// Stores `parts`, a question as the model reads it: each image as an
    /// object, and a list of the parts naming them, whose name it returns.
    fn keep(&self, parts: &[Part]) -> Result<Hash> {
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

    /// What the server knows now of the source `origin` quotes: changed
    /// since the version quoted, deleted (its card kept, its head gone), or
    /// as quoted, or unknown to it.
    fn fact(&self, origin: &Origin) -> Fact {
        let db = self.tables();
        let doc = origin.path.doc;
        match (db.head(doc), db.card(doc)) {
            (Ok(Some((head, _))), _) if head != origin.version.head => {
                Fact::Newer
            },
            (Ok(None), Ok(Some(_))) => Fact::Deleted,
            _ => Fact::Same,
        }
    }

    /// The document checkpoint `head` holds, if the server holds all of it
    /// a question is drawn from: the checkpoint, its tree, and every file
    /// the tree names, such as a quoted image. The versions its links stamp
    /// may be missing; a push sends them only as far as the device holds
    /// them.
    fn whole(&self, head: Hash) -> Result<Option<Doc>> {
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

/// Today, in days since 1970 (UTC).
fn today() -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    now.as_secs() / 86_400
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
mod test {
    use super::*;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Params;

    use std::env;
    use std::fs;
    use std::path::Path;
    use std::path::PathBuf;
    use std::process;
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
    use stepanova_core::session::Session;
    use stepanova_core::session::Stage;
    use stepanova_core::session::Turn;
    use stepanova_core::version::Head;
    use stepanova_core::version::Stamp;

    use crate::Agent;
    use crate::claude::Models;
    use stepanova_core::wire::Request;

    use crate::claude::Completion;
    use crate::reply::Formula;

    /// A session version, stored, asking a question in turn 1.
    fn asked(service: &Service) -> Hash {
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
    fn stored(service: &Service, tree: &Tree) -> Hash {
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

    fn served(name: &str, answerer: Answerer) -> (Arc<Service>, PathBuf) {
        let dir = env::temp_dir()
            .join(format!("stepanova-jobs-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        (reopened(&dir, answerer), dir)
    }

    /// The server keeping its tables in `dir`, opened again, answering with
    /// `answerer`. One before that stopped would have let go of its lock;
    /// here it may still be answering.
    fn reopened(dir: &Path, answerer: Answerer) -> Arc<Service> {
        let _ = fs::remove_file(dir.join("LOCK"));
        let draw = |tex: &str, _: bool| {
            Some(Formula {
                svg: tex.as_bytes().to_vec(),
                height: Sp(5),
                width: Sp(9),
                depth: Sp(1),
            })
        };
        let models = Models::all("model");
        let service = Service::open(dir)
            .unwrap()
            .answering(Agent {
                budget: BUDGET,
                daily: None,
                answerer,
                models,
            })
            .drawing(Arc::new(draw));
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
                tokens: 1,
            })
        })
    }

    /// The state of the job under `ticket` once it is not running, or the
    /// last one seen after a while.
    fn settled(service: &Arc<Service>, ticket: Hash) -> Response {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let state = service.handle(Request::Job(ticket));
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
                    tokens: 42,
                }),
                _ => Err(anyhow::anyhow!("Overloaded.")),
            }
        });
        let (service, dir) = served("tiers", answerer);
        let version = asked(&service);
        let ask = |ticket: &[u8]| Ask {
            session: DocID::new([3; 16]),
            ticket: Hash::of(ticket),
            turn: GlyphID(1),
            version,
        };
        let tiers = |service: &Arc<Service>| match service
            .handle(Request::Tiers { since: 0 })
        {
            Response::Tiers(tiers) => tiers,
            other => panic!("tiers: {other:?}"),
        };
        let fresh = tiers(&service);
        assert_eq!(fresh.len(), 3, "every tier, before any answer");
        assert!(
            fresh
                .iter()
                .all(|tier| tier.up && tier.tokens == 0)
        );
        service.handle(Request::Ask(ask(b"first")));
        settled(&service, Hash::of(b"first"));
        let strongest = |service| tiers(service)[2].clone();
        assert_eq!(
            strongest(&service),
            TierState {
                model: "model".into(),
                tier: Tier::Strongest,
                tokens: 42,
                up: true,
            }
        );
        service.handle(Request::Ask(ask(b"second")));
        settled(&service, Hash::of(b"second"));
        assert!(!strongest(&service).up, "its last answer failed");
        let later = Request::Tiers { since: today() + 1 };
        let Response::Tiers(later) = service.handle(later) else {
            panic!("tiers");
        };
        assert_eq!(
            later[2].tokens, 0,
            "nothing counted from tomorrow"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_question_the_server_stopped_answering_is_answered_after_a_restart() {
        let (waiting, release) = (Arc::default(), Arc::default());
        let (first, dir) = served("restart", blocking(&waiting, &release));
        let ask = Ask {
            session: DocID::new([3; 16]),
            version: asked(&first),
            ticket: Hash::of(b"restart"),
            turn: GlyphID(1),
        };
        let asking = Request::Ask(ask.clone());
        let running = Response::Job(JobState::Running);
        assert_eq!(
            first.handle(asking.clone()),
            running,
            "before any answer"
        );
        waited(&waiting);
        let again = reopened(&dir, answering("Yes."));
        assert_eq!(again.handle(asking), running, "started again");
        let Response::Job(JobState::Done(answer)) = settled(&again, ask.ticket)
        else {
            panic!("an answer");
        };
        assert_eq!(answer.reply.source, "Yes.");
        release.store(true, Ordering::Relaxed);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_question_fails_once_the_days_tokens_are_spent() {
        let (served, dir) = served("daily", answering("Yes."));
        drop(served);
        let service = Service::open(&dir)
            .unwrap()
            .answering(Agent {
                answerer: answering("Yes."),
                models: Models::all("model"),
                daily: Some(100),
                budget: BUDGET,
            });
        let service = Arc::new(service);
        let ask = |ticket: &[u8]| Ask {
            session: DocID::new([3; 16]),
            version: asked(&service),
            ticket: Hash::of(ticket),
            turn: GlyphID(1),
        };
        let spend = |tokens| {
            service
                .tables()
                .used(today(), Tier::Fast, tokens)
                .unwrap()
        };
        spend(99);
        let under = service.handle(Request::Ask(ask(b"under")));
        assert_eq!(
            under,
            Response::Job(JobState::Running),
            "under it"
        );
        spend(1);
        let over = service.handle(Request::Ask(ask(b"over")));
        let failed = Response::Job(JobState::Failed(SPENT.into()));
        assert_eq!(over, failed, "past it");
        settled(&service, Hash::of(b"under"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_question_is_started_twice_at_most() {
        let (waiting, release) = (Arc::default(), Arc::default());
        let (first, dir) = served("tries", blocking(&waiting, &release));
        let ask = Ask {
            session: DocID::new([3; 16]),
            version: asked(&first),
            ticket: Hash::of(b"tries"),
            turn: GlyphID(1),
        };
        let asking = Request::Ask(ask.clone());
        first.handle(asking.clone());
        waited(&waiting);
        let asked: Arc<AtomicBool> = Arc::default();
        let second = reopened(&dir, blocking(&asked, &release));
        let running = Response::Job(JobState::Running);
        assert_eq!(second.handle(asking.clone()), running);
        waited(&asked);
        let third = reopened(&dir, answering("Yes."));
        let Response::Job(JobState::Failed(why)) = third.handle(asking) else {
            panic!("given up");
        };
        assert!(why.contains("twice"), "{why}");
        release.store(true, Ordering::Relaxed);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_an_answer_that_never_came_cost_is_counted() {
        let failing: Answerer = Arc::new(|_: &Prompt, _: &AtomicBool| {
            let why = "The answer broke off.".into();
            Err(Unanswered { tokens: 9, why }.into())
        });
        let (service, dir) = served("unanswered", failing);
        let ask = Ask {
            session: DocID::new([3; 16]),
            version: asked(&service),
            ticket: Hash::of(b"unanswered"),
            turn: GlyphID(1),
        };
        service.handle(Request::Ask(ask.clone()));
        let failed = JobState::Failed("The answer broke off.".into());
        assert_eq!(
            settled(&service, ask.ticket),
            Response::Job(failed)
        );
        let Response::Tiers(tiers) =
            service.handle(Request::Tiers { since: 0 })
        else {
            panic!("tiers");
        };
        assert_eq!(
            tiers[2].tokens, 9,
            "the strongest tier asked, and paid"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_answer_cut_at_its_length_is_kept_and_says_so() {
        let answerer: Answerer = Arc::new(|_: &Prompt, _: &AtomicBool| {
            Ok(Completion {
                markdown: "It is".into(),
                model: "model".into(),
                tokens: 1,
                cut: true,
            })
        });
        let (service, dir) = served("cut", answerer);
        let ask = Ask {
            session: DocID::new([3; 16]),
            version: asked(&service),
            ticket: Hash::of(b"ticket"),
            turn: GlyphID(1),
        };
        service.handle(Request::Ask(ask.clone()));
        let Response::Job(JobState::Done(answer)) =
            settled(&service, ask.ticket)
        else {
            panic!("an answer");
        };
        assert_eq!(answer.label, "strongest · high · cut short");
        assert_eq!(answer.reply.source, "It is");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_version_held_but_in_part_is_asked_once_it_is_whole() {
        let (service, dir) = served("part", answering("Yes."));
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
        let turn = Body::Turn(Box::new(Turn::Reply { label }));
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
        let ask = Ask {
            session: DocID::new([3; 16]),
            version: stored(&service, &tree),
            ticket: Hash::of(b"ticket"),
            turn: GlyphID(1),
        };
        let early = service.handle(Request::Ask(ask.clone()));
        let why = "The server does not yet hold all of that version.";
        assert_eq!(early, Response::refused(Again::Later, why));
        service.objects.put(svg).unwrap();
        let whole = service.handle(Request::Ask(ask.clone()));
        let why = "That turn asks nothing.";
        assert_eq!(
            whole,
            Response::refused(Again::Never, why),
            "read"
        );
        let broken = Tree::leaf(GlyphID::ROOT, Body::Snap);
        let broken = Ask {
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
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_question_is_answered_as_rich_text_and_not_fed() {
        let answerer: Answerer = Arc::new(|prompt: &Prompt, _: &AtomicBool| {
            assert_eq!(prompt.turns.len(), 1);
            Ok(Completion {
                cut: false,
                tokens: 0,
                markdown: "It is $x$.".into(),
                model: "claude-opus-5-5".into(),
            })
        });
        let (service, dir) = served("answer", answerer);
        let ask = Ask {
            session: DocID::new([3; 16]),
            version: asked(&service),
            ticket: Hash::of(b"ticket"),
            turn: GlyphID(1),
        };
        let fed = |service: &Arc<Service>| {
            let since = Request::Feed {
                since: 0,
                wait: false,
            };
            match service.handle(since) {
                Response::Feed { items, .. } => items.len(),
                other => panic!("a feed: {other:?}"),
            }
        };
        let before = fed(&service);
        let first = service.handle(Request::Ask(ask.clone()));
        assert_eq!(first, Response::Job(JobState::Running));
        let Response::Job(JobState::Done(answer)) =
            settled(&service, ask.ticket)
        else {
            panic!("an answer");
        };
        assert_eq!(answer.label, "strongest · high");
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
        let again = service.handle(Request::Ask(ask.clone()));
        assert_eq!(
            again,
            Response::Job(JobState::Done(answer.clone())),
            "a retry"
        );
        assert_eq!(fed(&service), before, "the answer is not fed");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_answer_a_session_cannot_hold_fails_and_the_feed_goes_on() {
        let answers = [
            format!("{}deep", "> ".repeat(20)),
            "   \n".into(),
            "panic".into(),
        ];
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
                            tokens: 0,
                            markdown: markdown.clone(),
                            model: "claude-opus-5-5".into(),
                        })
                    });
                let (service, dir) = served(&format!("unheld-{n}"), answerer);
                let ask = Ask {
                    session: DocID::new([3; 16]),
                    version: asked(&service),
                    ticket: Hash::of(&[n as u8]),
                    turn: GlyphID(1),
                };
                service.handle(Request::Ask(ask.clone()));
                let state = settled(&service, ask.ticket);
                assert!(
                    matches!(state, Response::Job(JobState::Failed(_))),
                    "answer {n}: {state:?}"
                );
                let feed = service.handle(Request::Feed {
                    since: 0,
                    wait: false,
                });
                assert!(matches!(feed, Response::Feed { .. }), "{feed:?}");
                let again = service.handle(Request::Job(ask.ticket));
                assert!(matches!(again, Response::Job(_)), "not poisoned");
                fs::remove_dir_all(dir).unwrap();
            });
    }

    #[test]
    fn a_job_taken_back_stays_cancelled() {
        let answerer: Answerer = Arc::new(|_: &Prompt, stop: &AtomicBool| {
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(5));
            }
            Ok(Completion {
                cut: false,
                tokens: 0,
                markdown: "Too late.".into(),
                model: "claude-opus-5-5".into(),
            })
        });
        let (service, dir) = served("cancel", answerer);
        let ask = Ask {
            session: DocID::new([3; 16]),
            version: asked(&service),
            ticket: Hash::of(b"slow"),
            turn: GlyphID(1),
        };
        service.handle(Request::Ask(ask.clone()));
        let cancelled = service.handle(Request::Cancel(ask.ticket));
        assert_eq!(cancelled, Response::Job(JobState::Cancelled));
        thread::sleep(Duration::from_millis(100));
        let state = service.handle(Request::Job(ask.ticket));
        assert_eq!(
            state,
            Response::Job(JobState::Cancelled),
            "the late answer is dropped"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
