//! # Stepanova Server
//!
//! The self-hosted server the device backs up to and restores from. The
//! service answers the wire's requests against its objects and its tables:
//! it says which objects it lacks, takes a document's new head only if the
//! head it holds is the one the device last saw and the new head descends
//! from it through checkpoints it holds, and feeds every change back in the
//! order it took them. It merges a document's card field by field, and
//! adds versions only in order, each naming a checkpoint it holds. It puts
//! sessions' questions to the model, each a job of its own. A retried write
//! gets the answer the first got.

#![forbid(unsafe_code)]

mod agenda;
pub mod agent;
mod allowance;
pub mod apart;
mod arrival;
mod bubble;
pub mod catalog;
pub mod claude;
pub mod confine;
mod copier;
mod db;
pub mod export;
mod eye;
mod family;
mod fetch;
#[cfg(target_os = "linux")]
mod filter;
mod folder;
mod form;
mod gate;
pub mod harness;
pub mod http;
pub mod import;
mod ink;
pub mod jobs;
mod layout;
pub mod math;
mod offer;
mod opener;
pub mod pair;
mod parcel;
mod plain;
mod press;
pub mod prices;
mod prose;
#[cfg(test)]
mod real;
pub mod reply;
pub mod routines;
mod search;
mod settings;
mod shelf;
mod sight;
pub mod sketch;
mod spaces;
mod spending;
mod template;
pub mod tls;
mod tome;
mod tools;
#[cfg(test)]
mod trial;
pub mod vault;
mod verbatim;
mod work;

use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt::Display;
use std::fs;
use std::fs::DirBuilder;
use std::fs::File;
use std::fs::Permissions;
use std::io;
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;
use std::time::Instant;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use rustls::ServerConfig;
use stepanova_core::codec::Object;
use stepanova_core::codec::open;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::hash::NewsID;
use stepanova_core::meta::Card;
use stepanova_core::objects::Objects;
use stepanova_core::objects::identity;
use stepanova_core::objects::present;
use stepanova_core::session::Tier;
use stepanova_core::version;
use stepanova_core::version::Head;
use stepanova_core::version::Line;
use stepanova_core::version::Mint;
use stepanova_core::version::Read;
use stepanova_core::wire::Again;
use stepanova_core::wire::Hello;
use stepanova_core::wire::Message;
use stepanova_core::wire::NOT_PAIRED;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;

use crate::agent::Prompt;
use crate::claude::Claude;
use crate::claude::Completion;
use crate::claude::Models;
use crate::db::Db;
use crate::folder::ID;
use crate::folder::LOCK;
use crate::folder::OBJECTS;
use crate::folder::TABLES;
use crate::harness::Harness;
use crate::harness::forget;
use crate::import::drafted;
use crate::jobs::Asker;
use crate::jobs::Job;
use crate::opener::Reader;
use crate::reply::Formula;
use crate::reply::Tex;
use crate::routines::now;

/* CONSTANTS */

/// About how many tokens of a session a question reads at most, unless
/// the server is told otherwise: within the fast tier's cheaper prices.
pub const BUDGET: u64 = 100_000;
/// How many tokens the tiers may spend in a day, all told, unless the
/// server is told otherwise: those of four or five of the dearest questions.
pub const DAILY: u64 = 5_000_000;

/// How many versions of a line are told at once.
const PAGE: usize = 32;

/// Why a checkpoint does not take the place of the one held: that may hold
/// what this one lacks.
const FORKED: &str = "Another device changed it since; this copy lacks that.";
/// Why the news is not told from an item: the server was put back to a time
/// before it since the device said hello.
const FORGOTTEN: &str = "The server's news does not hold that.";
/// How long the server waits, as it ends, for what answers questions to.
const ENDING: Duration = Duration::from_secs(10);
const STEP: Duration = Duration::from_millis(50);
/// How many times, a step apart, a library is tried that another server
/// keeps: that one may be on its way out.
const TRIES: u32 = 20;

/* TYPE ALIASES */

/// What answers the agent's questions: given a question and a flag that
/// stops it, the model's answer.
pub type Answerer =
    Arc<dyn Fn(&Prompt, &AtomicBool) -> Result<Completion> + Send + Sync>;

/// What draws the formulas of one text, in turn, as one may define what the
/// next uses: the picture of each that it can.
pub type Draw = Arc<dyn Fn(&[Tex]) -> Vec<Option<Formula>> + Send + Sync>;

/* API STRUCTURES */

/// The agent: what answers its questions, and the model behind each tier.
pub struct Agent {
    /// The program that answers, able to use tools; without one, the
    /// answerer does.
    pub harness: Option<Harness>,
    /// Claude, which says what the server's key may use, if it has one.
    pub claude: Option<Arc<Claude>>,
    /// What answers without a harness.
    pub answerer: Answerer,
    /// The model behind each tier.
    pub models: Models,
    /// About how many tokens of a session a question reads at most.
    pub budget: u64,
    /// The most tokens the tiers may spend in a day (UTC), all told; none
    /// for no limit.
    pub daily: Option<u64>,
}

/// The server.
pub struct Service {
    running: Mutex<HashMap<Hash, Arc<Job>>>,
    /// When each device was last here, in seconds since 1970.
    seen: Mutex<HashMap<DeviceID, i64>>,
    /// The newest protocol each device that was here speaks.
    speaks: Mutex<HashMap<DeviceID, u16>>,
    failing: Mutex<HashSet<Tier>>,
    /// Whether it is ending, and so starts no more jobs.
    ending: AtomicBool,
    /// When its vault last had all it holds, in seconds since 1970: 0 if it
    /// has none.
    vaulted: AtomicI64,
    books: Mutex<Vec<Arc<Reader>>>,
    tls: Arc<ServerConfig>,
    agent: Option<Agent>,
    math: Option<Draw>,
    objects: Objects,
    db: Mutex<Db>,
    _lock: File,
    dir: PathBuf,
    id: DeviceID,
    /// Held while a bubble is composed, which numbers what it would make.
    composing: Mutex<()>,
    open: bool,
    key: Hash,
}

/* IMPLEMENTATIONS */

impl Agent {
    /// An agent that only answers, by `answerer`, a tier backed by each of
    /// `models`, with no limit on a day's tokens.
    pub fn new(answerer: Answerer, models: Models) -> Self {
        Self {
            budget: BUDGET,
            harness: None,
            claude: None,
            daily: None,
            answerer,
            models,
        }
    }
}

impl Service {
    /// The server keeping its objects and tables in `dir`, which is created
    /// if missing, and known by the identity it keeps there, made at random
    /// the first time: a device tells servers apart by it. One server at a
    /// time keeps a library, and only its owner can open its folder.
    pub fn open(dir: &Path) -> Result<Service> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        if fs::set_permissions(dir, Permissions::from_mode(0o700)).is_err() {
            log(format_args!(
                "{} may be open to all",
                dir.display()
            ));
        }
        let lock = File::create(dir.join(LOCK))?;
        let free = (0..TRIES).any(|n| {
            thread::sleep(STEP * n.min(1));
            lock.try_lock().is_ok()
        });
        if !free {
            bail!("Another server is keeping {}.", dir.display());
        }
        let path = dir.join(ID);
        let id = identity(&path)
            .with_context(|| format!("No identity in {}.", path.display()))?;
        let db = Db::open(&dir.join(TABLES))?;
        let (tls, key) = tls::kept(dir)?;
        let service = Service {
            objects: Objects::open(&dir.join(OBJECTS))?,
            running: Mutex::default(),
            seen: Mutex::default(),
            speaks: Mutex::default(),
            composing: Mutex::default(),
            ending: AtomicBool::default(),
            vaulted: AtomicI64::default(),
            db: Mutex::new(db),
            failing: Mutex::default(),
            books: Mutex::default(),
            agent: None,
            open: false,
            math: None,
            dir: dir.canonicalize()?,
            _lock: lock,
            tls,
            key,
            id,
        };
        service.enroll()?;
        service.reindex()?;
        Ok(service)
    }

    /// The same server, with `agent` answering questions.
    pub fn answering(self, agent: Agent) -> Self {
        Self {
            agent: Some(agent),
            ..self
        }
    }

    /// The fingerprint of the server's certificate, which a device pins
    /// once it reaches the server.
    pub fn key(&self) -> Hash {
        self.key
    }

    /// The server's TLS, as connections take it.
    pub(crate) fn tls(&self) -> Arc<ServerConfig> {
        Arc::clone(&self.tls)
    }

    /// The same server, answering every device, paired or not.
    pub fn opened(self) -> Self {
        Self { open: true, ..self }
    }

    /// The same server, drawing formulas with `math`.
    pub fn drawing(self, math: Draw) -> Self {
        Self {
            math: Some(math),
            ..self
        }
    }

    /// The answer to `request`, as [`Service::serve`] makes it, as it is
    /// sent: a device paired is told the last item of the news too, read once
    /// the answer is made, so that a server whose news holds it did all the
    /// answer says.
    pub fn reply(self: &Arc<Self>, request: Request, known: bool) -> Message {
        let response = self.serve(request, known);
        let last = known.then(|| self.tables().last().ok());
        Message::Response(response, last.flatten().flatten())
    }

    /// Answers `request` from a device, paired with the server if `known`:
    /// a stranger's only if it is a hello or a pairing, and the hello says no
    /// more than who answers and whether it holds anything.
    pub(crate) fn serve(
        self: &Arc<Self>,
        request: Request,
        known: bool,
    ) -> Response {
        if let (Request::Hello(theirs), true) = (&request, known) {
            locked(&self.seen).insert(theirs.device, now());
            locked(&self.speaks).insert(theirs.device, theirs.protocol.1);
        }
        match (&request, known) {
            (Request::Pair { .. }, _) | (_, true) => self.handle(request),
            (Request::Hello(_), _) => Response::Hello(self.greeting()),
            _ => Response::refused(Again::Allowed, NOT_PAIRED),
        }
    }

    /// Answers `request`, as from a device the server answers: the trusted
    /// path, in the same process, that the network never takes. What the
    /// agent kept for a session goes with it, meanwhile.
    pub fn handle(self: &Arc<Self>, request: Request) -> Response {
        let gone = match request {
            Request::Move {
                line: Line::Content(doc),
                to: None,
                ..
            }
            | Request::Delete(doc) => Some(doc),
            _ => None,
        };
        let answer = self
            .answer(request)
            .unwrap_or_else(|e| {
                Response::refused(Again::Later, format!("{e:#}"))
            });
        if let (Some(doc), Response::Ack { .. }) = (gone, &answer) {
            let dir = self.dir.clone();
            thread::spawn(move || {
                forget(&dir, doc).inspect_err(|e| {
                    log(format_args!("the folder of {doc}: {e}"));
                })
            });
        }
        answer
    }

    /// Stops the questions being answered, as when the server ends, and
    /// waits a while for what answers them to end. They stay recorded as
    /// running, so that a device that asks again has them answered anew.
    pub fn halt(&self) {
        let since = Instant::now();
        self.ending
            .store(true, Ordering::Relaxed);
        locked(&self.running)
            .values()
            .for_each(|job| {
                job.stop()
                    .store(true, Ordering::Relaxed)
            });
        while !locked(&self.running).is_empty() && since.elapsed() < ENDING {
            thread::sleep(STEP);
        }
    }

    /// Stores `bytes`, refusing them unless they are object `hash`.
    pub fn put(&self, hash: Hash, bytes: &[u8]) -> io::Result<bool> {
        if Hash::of(bytes) != hash {
            return Ok(false);
        }
        self.objects.put(bytes)?;
        Ok(true)
    }

    /// Object `hash`: an error of kind `NotFound` if the server does not
    /// hold it.
    pub fn get(&self, hash: Hash) -> io::Result<Vec<u8>> {
        self.objects.read(&hash)
    }

    /// The server's own hello.
    pub fn hello(&self) -> Hello {
        let vaulted = self
            .vaulted
            .load(Ordering::Relaxed);
        Hello {
            vaulted: (vaulted > 0).then_some(vaulted),
            ..Hello::ours(self.id)
        }
    }

    /// Takes that the vault has all the server held at `time`.
    pub(crate) fn vaulted(&self, time: i64) {
        self.vaulted
            .store(time, Ordering::Relaxed);
    }
}

/* Utilities for Service */

impl Service {
    /// The hello a stranger is answered with.
    fn greeting(&self) -> Hello {
        let bare = self.tables().bare();
        Hello {
            bare: bare.unwrap_or_default(),
            ..Hello::ours(self.id)
        }
    }

    /// The tables, locked; as a panic left them, if one did, SQLite having
    /// rolled back its own work.
    pub(crate) fn tables(&self) -> MutexGuard<'_, Db> {
        locked(&self.db)
    }

    /// Answers `request`, holding the tables only for what needs them: other
    /// requests go on using them meanwhile. What is given the tables does not
    /// ask for them again, or it would wait for itself.
    fn answer(self: &Arc<Self>, request: Request) -> Result<Response> {
        Ok(match request {
            Request::Hello(theirs) => {
                let db = self.tables();
                Response::Hello(Hello {
                    heard: match theirs.heard {
                        Some(heard) => db.named(heard)?.map(|_| heard),
                        None => None,
                    },
                    tail: Some(db.tail()?),
                    bare: db.bare()?,
                    ..self.hello()
                })
            },
            Request::Have(hashes) => Response::Missing(
                hashes
                    .into_iter()
                    .filter(|hash| !self.objects.has(hash))
                    .collect(),
            ),
            Request::Seek {
                behind,
                device,
                ask,
            } => {
                let shows = true;
                let asker = Asker {
                    behind,
                    device,
                    shows,
                };
                self.ask(ask, Some(asker))?
            },
            Request::Pose {
                behind,
                device,
                ask,
            } => {
                let shows = false;
                let asker = Asker {
                    behind,
                    device,
                    shows,
                };
                self.ask(ask, Some(asker))?
            },
            Request::Commit { base, head, doc } => {
                let line = Line::Content(doc);
                self.shift(&mut self.tables(), line, (base, Some(head)))?
            },
            Request::Move { line, from, to } => {
                self.shift(&mut self.tables(), line, (from, to))?
            },
            Request::Versions { line, from } => {
                Response::Versions(self.versions(&self.tables(), line, from)?)
            },
            Request::Feed(since, _) => {
                let (items, next) = self.tables().feed(since)?;
                Response::Feed {
                    items: items.into(),
                    next,
                }
            },
            Request::News(after) => self.news(&self.tables(), after)?,
            Request::Delete(doc) => Response::Ack {
                seq: self.tables().delete(doc)?,
            },
            Request::Card { fields, card, doc } => {
                self.card(&mut self.tables(), doc, (*card, fields))?
            },
            Request::Mint { mint, doc } => {
                self.mint(&mut self.tables(), doc, mint)?
            },
            Request::Pair { device, proof } => {
                self.pair(&mut self.tables(), proof, device)?
            },
            Request::Cancel(ticket) => {
                self.cancel(&mut self.tables(), ticket)?
            },
            Request::Tiers { since } => self.tiers(&self.tables(), since)?,
            Request::Doing(ticket) => self.doing(&ticket),
            Request::Find { docs, text } => self.search(&text, Some(&docs))?,
            Request::Search(text) => self.search(&text, None)?,
            Request::Ask(ask) => self.ask(ask, None)?,
            Request::Agent => self.agent()?,
        })
    }

    /// The news after the item named `after`, or all of it.
    fn news(&self, db: &Db, after: Option<NewsID>) -> Result<Response> {
        let since = match after {
            Some(name) => db.named(name)?,
            None => Some(0),
        };
        let Some(since) = since else {
            return Ok(Response::refused(Again::Later, FORGOTTEN));
        };
        let (mut items, _) = db.feed(since)?;
        items.retain(|item| self.waits(db, item));
        Ok(Response::News {
            items: items.into(),
            last: db.last()?,
        })
    }

    /// Moves `line` from one version to another, as [`Request::Move`] says:
    /// the one way anything a device keeps versions of changes here. The
    /// server must hold the version it moves to, and that must descend from
    /// the one it moves from. Only a document is ever deleted, and its entry
    /// stays: while it is, that takes nothing new.
    fn shift(
        &self,
        db: &mut Db,
        line: Line,
        (from, to): (Option<Hash>, Option<Hash>),
    ) -> Result<Response> {
        let held = db.at(line)?;
        let now = held.map(|(now, _)| now);
        if now == to {
            let seq = held.map_or_else(|| db.tail(), |(_, seq)| Ok(seq))?;
            return Ok(Response::Ack { seq });
        }
        if now != from {
            return Ok(Response::Conflict { head: now });
        }
        Ok(match (line, to) {
            (Line::Content(doc), None) => Response::Ack {
                seq: db.delete(doc)?,
            },
            (Line::Config(_) | Line::Entry(_), None) => {
                Response::refused(Again::Never, "That is not deleted.")
            },
            (Line::Entry(doc), _) if db.head(doc)?.is_none() => {
                Response::refused(Again::Later, format!("{doc} has no head."))
            },
            (_, Some(to)) if !self.shows(to)? => {
                Response::refused(Again::Later, "No such checkpoint.")
            },
            (_, Some(to)) if !self.descends(to, from)? => {
                Response::refused(Again::Never, FORKED)
            },
            (Line::Config(device), Some(to)) => Response::Ack {
                seq: db.turned(device, to)?,
            },
            (Line::Entry(doc), Some(to)) => match self.says(to) {
                Ok(card) => Response::Ack {
                    seq: db.entered(doc, (to, card))?,
                },
                Err(e) => Response::refused(Again::Never, format!("{e:#}")),
            },
            (Line::Content(doc), Some(to)) => Response::Ack {
                seq: db.set(doc, to)?,
            },
        })
    }

    /// What version `to` of something that is no document says: an entry's
    /// card, or a tablet's profile.
    fn says<T: Object>(&self, to: Hash) -> Result<T> {
        Ok(version::said(&self.objects, &to)?.1)
    }

    /// Has `doc`'s entry say `card`, by a version of the server's own that
    /// follows its latest.
    pub(crate) fn enter(
        &self,
        db: &mut Db,
        doc: DocID,
        card: Card,
    ) -> Result<()> {
        let latest = db.at(Line::Entry(doc))?;
        let parent = latest.map(|(latest, _)| latest);
        let entry = drafted((&self.objects, self.id), parent, card)?;
        db.entered(doc, entry)?;
        Ok(())
    }

    /// Makes the first version of every entry that has none, as before
    /// entries had versions.
    fn enroll(&self) -> Result<()> {
        let mut db = self.tables();
        db.unversioned()?
            .into_iter()
            .try_for_each(|(doc, card)| self.enter(&mut db, doc, card))
    }

    /// The versions of `line` from version `from` on, or from its latest, as
    /// far as they are held, up to [`PAGE`] of them. A device that has no
    /// configuration here yet is told of the one that moved last, which its
    /// own is to follow.
    fn versions(
        &self,
        db: &Db,
        line: Line,
        from: Option<Hash>,
    ) -> Result<Vec<(Hash, Head)>> {
        let from = match (from, db.at(line)?, line) {
            (None, None, Line::Config(_)) => db
                .configured()?
                .map(|(_, head)| head),
            (None, held, _) => held.map(|(now, _)| now),
            (from, ..) => from,
        };
        let Some(from) = from else {
            return Ok(Vec::new());
        };
        Ok(version::ancestry(&self.objects, from)
            .take(PAGE)
            .collect::<Read<_>>()?)
    }

    /// Sets the `fields` of `doc`'s card to those of `card`, as devices from
    /// before entries had versions ask, by a version of the server's own. A
    /// document needs a head first; a card that changes nothing is acknowledged
    /// as it stands.
    fn card(
        &self,
        db: &mut Db,
        doc: DocID,
        (card, fields): (Card, u16),
    ) -> Result<Response> {
        if db.head(doc)?.is_none() {
            let why = format!("{doc} has no head.");
            return Ok(Response::refused(Again::Later, why));
        }
        let held = db.card(doc)?.map(|(held, _)| held);
        let merged = match &held {
            Some(held) => held.clone().with(&card, fields),
            None => card,
        };
        if held.as_ref() != Some(&merged) {
            self.enter(db, doc, merged)?;
        }
        let seq = db.card(doc)?.map(|(_, seq)| seq);
        Ok(Response::Ack {
            seq: seq.unwrap_or_default(),
        })
    }

    /// Adds version `mint` to `doc`, once the document has a head, if its
    /// number comes after the latest version's, and the server holds its
    /// checkpoint and that checkpoint's tree. A version already added is
    /// acknowledged again.
    fn mint(&self, db: &mut Db, doc: DocID, mint: Mint) -> Result<Response> {
        let mints = db.mints(doc)?;
        if let Some((held, seq)) = mints
            .iter()
            .find(|(held, _)| held.number == mint.number)
        {
            return Ok(match held.head == mint.head {
                true => Response::Ack { seq: *seq },
                false => {
                    let why = format!("{} is taken.", mint.number);
                    Response::refused(Again::Never, why)
                },
            });
        }
        let follows = mints
            .last()
            .is_none_or(|(latest, _)| latest.number < mint.number);
        let held = db.head(doc)?.is_some() && self.shows(mint.head)?;
        Ok(match (follows, held) {
            (true, true) => Response::Ack {
                seq: db.minted(doc, mint)?,
            },
            (false, _) => {
                let why = "A later version is named already.";
                Response::refused(Again::Never, why)
            },
            (_, false) => {
                Response::refused(Again::Later, "No such checkpoint.")
            },
        })
    }

    /// Whether checkpoint `head` descends from `base` through the parents
    /// of checkpoints, as far as the server holds them; a new document,
    /// with no base, has nothing to descend from. A device sends every
    /// checkpoint since the one the server last took, so none is missing
    /// before that; one whose `head` follows from `base` by checkpoints the
    /// server lost, as one restored from an older backup did, makes another
    /// that names `base` itself.
    fn descends(&self, head: Hash, base: Option<Hash>) -> Result<bool> {
        let Some(base) = base else {
            return Ok(true);
        };
        let mut last = None;
        let found = version::ancestry(&self.objects, head)
            .inspect(|step| {
                last = step
                    .as_ref()
                    .ok()
                    .map(|(_, at)| at.parent)
            })
            .find(|step| !matches!(step, Ok((hash, _)) if *hash != base))
            .transpose()?;
        let gap = last.flatten();
        Ok(found.is_some() || gap == Some(base))
    }

    /// Whether the server holds checkpoint `head` and its tree; one that
    /// cannot be read is an error, not a checkpoint it lacks.
    fn shows(&self, head: Hash) -> Result<bool> {
        let Some(bytes) = present(self.objects.read(&head))? else {
            return Ok(false);
        };
        let checkpoint: Head = open(&bytes)?;
        Ok(self.objects.has(&checkpoint.tree))
    }
}

/// Every device paired with the server keeping its tables in `dir`, by
/// identity, in hex.
pub fn devices(dir: &Path) -> Result<Vec<String>> {
    let db = Db::held(dir)?;
    Ok(db
        .devices()?
        .iter()
        .map(DeviceID::to_string)
        .collect())
}

/// Unpairs the device paired with the server keeping its tables in `dir`
/// whose identity, in hex, starts with `prefix`, if only one does: its
/// identity. Its token is refused from now on, even by a server running.
pub fn revoke(dir: &Path, prefix: &str) -> Result<String> {
    let mut db = Db::held(dir)?;
    let prefix = prefix.trim().to_ascii_lowercase();
    let found: Vec<DeviceID> = db
        .devices()?
        .into_iter()
        .filter(|device| {
            device
                .to_string()
                .starts_with(&prefix)
        })
        .collect();
    let [device] = found[..] else {
        bail!(
            "{} devices start with {prefix:?}; give more of one.",
            found.len()
        );
    };
    db.revoke(device)?;
    Ok(device.to_string())
}

/// Writes `what` to the server's log, if that can be written: one on a full
/// disk ends nothing.
pub(crate) fn log(what: impl Display) {
    let line = format!("stepanova-server: {what}");
    match cfg!(test) {
        false => drop(writeln!(io::stderr(), "{line}")),
        true => eprintln!("{line}"),
    }
}

/// What `mutex` holds, locked, as a panic left it, if one did.
pub(crate) fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod test {
    use super::*;

    use rusqlite::Connection;
    use stepanova_core::codec::seal;
    use stepanova_core::edit::Edit;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Tree;
    use stepanova_core::meta::Meta;
    use stepanova_core::meta::Sent;
    use stepanova_core::meta::Work;
    use stepanova_core::richtext::Block;
    use stepanova_core::richtext::Inline;
    use stepanova_core::session;
    use stepanova_core::session::Answer;
    use stepanova_core::session::Params;
    use stepanova_core::session::Reply;
    use stepanova_core::version::Bump;
    use stepanova_core::version::Semver;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Item;
    use tempfile::TempDir;
    use tempfile::tempdir;

    use crate::agent::test::ink;

    fn service() -> (TempDir, Arc<Service>) {
        let dir = tempdir().unwrap();
        let service = Service::open(dir.path()).unwrap();
        (dir, Arc::new(service))
    }

    /// Stores a checkpoint following `parent` and returns its hash.
    fn checkpoint(service: &Service, parent: Option<Hash>, n: u64) -> Hash {
        wrote(service, 1, parent, n)
    }

    /// As [`checkpoint`], written by device `device`.
    fn wrote(
        service: &Service,
        device: u8,
        parent: Option<Hash>,
        n: u64,
    ) -> Hash {
        let tree = Tree::leaf(GlyphID::ROOT, Body::Canvas);
        let tree = seal(&tree);
        service
            .put(Hash::of(&tree), &tree)
            .unwrap();
        let head = Head {
            device: DeviceID::new([device; 16]),
            tree: Hash::of(&tree),
            time: Stamp(n as i64),
            next: n,
            parent,
        };
        let head = seal(&head);
        service
            .put(Hash::of(&head), &head)
            .unwrap();
        Hash::of(&head)
    }

    #[test]
    fn a_server_says_it_is_bare_until_it_holds_a_document() {
        let (_dir, service) = service();
        let says = |known| {
            let ours = Hello::ours(DeviceID::new([1; 16]));
            match service.serve(Request::Hello(ours), known) {
                Response::Hello(hello) => hello.bare,
                other => panic!("{other:?}"),
            }
        };
        assert!(
            says(true) && says(false),
            "a stranger is told too"
        );
        let head = wrote(&service, 1, None, 1);
        service.handle(Request::Commit {
            doc: DocID::new([6; 16]),
            base: None,
            head,
        });
        assert!(!says(true) && !says(false));
    }

    #[test]
    fn what_a_session_answered_is_found_by_its_words() {
        let (_dir, service) = service();
        let mut session = session::new(Sp(1 << 20));
        let written = Edit::insert(
            GlyphID(1),
            0,
            Tree::leaf(GlyphID(2), ink((0, 0), (4, 4))),
        );
        session.apply(&written).unwrap();
        let cut = session::close(&session, Params::default());
        session
            .apply(&cut.unwrap())
            .unwrap();
        let doc = DocID::new([6; 16]);
        let (asked, sending) =
            session::send(&session, doc, Hash::of(b"v"), 1).unwrap();
        session.apply(&sending).unwrap();
        let said = "Carathéodory's condition sorts the measurable sets.";
        let answer = Answer {
            reply: Reply {
                blocks: vec![Block::Para(vec![Inline::Text(said.into())])],
                source: said.into(),
            },
            label: "balanced · medium".into(),
            context: Hash::of(b"context"),
            applets: Vec::new(),
        };
        let answering = session::settle(&session, &asked, Some(answer));
        session
            .apply(&answering.unwrap())
            .unwrap();
        let tree = seal(&session.tree());
        service
            .put(Hash::of(&tree), &tree)
            .unwrap();
        let head = seal(&Head {
            device: DeviceID::new([1; 16]),
            tree: Hash::of(&tree),
            next: session.next(),
            time: Stamp(1),
            parent: None,
        });
        service
            .put(Hash::of(&head), &head)
            .unwrap();
        let commit = Request::Commit {
            head: Hash::of(&head),
            base: None,
            doc,
        };
        assert!(matches!(
            service.handle(commit),
            Response::Ack { .. }
        ));
        let search =
            |text: &str| match service.handle(Request::Search(text.into())) {
                Response::Hits(hits) => hits,
                other => panic!("hits: {other:?}"),
            };
        let hits = search("caratheodory measur");
        let [hit] = &hits[..] else {
            panic!("one reply: {hits:?}");
        };
        let reply = session.kids(GlyphID::ROOT)[1];
        let glyph = session.kids(reply)[0];
        assert_eq!(hit.path.doc, doc);
        assert_eq!(hit.path.chain, [reply, glyph]);
        let marked: Vec<String> = hit
            .marks
            .iter()
            .map(|(from, to)| {
                hit.snippet
                    .chars()
                    .skip(*from as usize)
                    .take((to - from) as usize)
                    .collect()
            })
            .collect();
        assert_eq!(marked, ["Carathéodory", "measurable"]);
        assert!(search("ink").is_empty(), "words no glyph says");
        service.handle(Request::Delete(doc));
        assert!(
            search("caratheodory").is_empty(),
            "nothing of a deleted one"
        );
    }

    #[test]
    fn heads_move_by_compare_and_swap_and_feed_back_in_order() {
        let (_dir, service) = service();
        let doc = DocID::new([1; 16]);
        let first = checkpoint(&service, None, 1);
        let second = checkpoint(&service, Some(first), 2);
        let commit = |base, head| Request::Commit { base, head, doc };
        let Response::Ack { seq } = service.handle(commit(None, first)) else {
            panic!("a new document");
        };
        assert_eq!(
            service.handle(commit(None, first)),
            Response::Ack { seq },
            "a retry"
        );
        assert_eq!(
            service.handle(commit(None, second)),
            Response::Conflict { head: Some(first) },
            "a stale base"
        );
        let Response::Ack { seq: later } =
            service.handle(commit(Some(first), second))
        else {
            panic!("a descendant");
        };
        let unrelated = checkpoint(&service, None, 3);
        assert!(matches!(
            service.handle(commit(Some(second), unrelated)),
            Response::Refused { .. }
        ));
        let feed = service.handle(Request::Feed(seq, false));
        assert_eq!(
            feed,
            Response::Feed {
                items: vec![Item::Head { doc, head: second }].into(),
                next: later,
            }
        );
    }

    #[test]
    fn how_a_device_is_set_moves_as_a_document_does_and_is_never_deleted() {
        let (_dir, service) = service();
        let line = Line::Config(DeviceID::new([1; 16]));
        let first = checkpoint(&service, None, 1);
        let second = checkpoint(&service, Some(first), 2);
        let shift =
            |line, from, to| service.handle(Request::Move { line, from, to });
        let taken = shift(line, None, Some(first));
        assert!(matches!(taken, Response::Ack { .. }));
        assert_eq!(shift(line, None, Some(first)), taken, "a retry");
        let elsewhere = Response::Conflict { head: Some(first) };
        assert_eq!(shift(line, None, Some(second)), elsewhere);
        let taken = shift(line, Some(first), Some(second));
        assert!(matches!(taken, Response::Ack { .. }));
        let unrelated = checkpoint(&service, None, 3);
        let refused =
            [None, Some(unrelated)].map(|to| shift(line, Some(second), to));
        refused
            .into_iter()
            .for_each(|answer| {
                assert!(matches!(answer, Response::Refused { .. }));
            });
        let told = |line, from| {
            let asked = Request::Versions { line, from };
            match service.handle(asked) {
                Response::Versions(versions) => versions
                    .into_iter()
                    .map(|(hash, _)| hash)
                    .collect::<Vec<Hash>>(),
                other => panic!("no versions: {other:?}"),
            }
        };
        assert_eq!(told(line, None), [second, first]);
        assert_eq!(told(line, Some(first)), [first]);
        let new = Line::Config(DeviceID::new([2; 16]));
        assert_eq!(
            told(new, None),
            [second, first],
            "the last to move"
        );
        let theirs = wrote(&service, 2, Some(second), 4);
        let taken = shift(new, None, Some(theirs));
        assert!(matches!(taken, Response::Ack { .. }));
        assert_eq!(told(line, None), [second, first], "each its own");
        assert_eq!(told(new, None), [theirs, second, first]);
        let newer = Line::Config(DeviceID::new([3; 16]));
        assert_eq!(
            told(newer, None),
            told(new, None),
            "the last of two"
        );
        let doc = Line::Content(DocID::new([1; 16]));
        assert_eq!(told(doc, None), [], "no document has the id");
        let Response::News { items, last } =
            service.handle(Request::News(None))
        else {
            panic!("no news");
        };
        let moved = |line, to| Item::Moved { line, to };
        let all = vec![moved(line, second), moved(new, theirs)];
        assert_eq!(items, all.into(), "where each is now");
        assert!(last.is_some());
    }

    #[test]
    fn a_document_moves_and_goes_as_the_older_requests_have_it() {
        let (_dir, service) = service();
        let doc = DocID::new([1; 16]);
        let line = Line::Content(doc);
        let head = checkpoint(&service, None, 1);
        let taken = service.handle(Request::Move {
            to: Some(head),
            from: None,
            line,
        });
        assert_eq!(
            service.handle(Request::Commit {
                base: None,
                head,
                doc,
            }),
            taken
        );
        let elsewhere = service.handle(Request::Move {
            from: None,
            to: None,
            line,
        });
        assert_eq!(elsewhere, Response::Conflict { head: Some(head) });
        let gone = service.handle(Request::Move {
            from: Some(head),
            to: None,
            line,
        });
        assert!(matches!(gone, Response::Ack { .. }));
        assert!(
            locked(&service.db)
                .head(doc)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn an_entry_moves_by_versions_and_older_requests_make_them_too() {
        let (_dir, service) = service();
        let doc = DocID::new([1; 16]);
        let line = Line::Entry(doc);
        let title = |title: &str| Card {
            title: title.into(),
            ..Meta::new("Title".into(), Stamp(1)).card()
        };
        let made = |parent, name: &str| {
            let (card, time) = (title(name), Stamp(2));
            let device = DeviceID::new([1; 16]);
            let objects = Sent { card, time }.objects(device, parent);
            objects.map(|bytes| {
                let hash = Hash::of(&bytes);
                assert!(service.put(hash, &bytes).unwrap());
                hash
            })[1]
        };
        let shift = |from, to| service.handle(Request::Move { line, from, to });
        let refused = |answer, when| {
            let Response::Refused { again, .. } = answer else {
                panic!("{answer:?}")
            };
            assert_eq!(again, when);
        };
        let first = made(None, "First");
        refused(shift(None, Some(first)), Again::Later);
        let head = checkpoint(&service, None, 1);
        service.handle(Request::Commit {
            base: None,
            head,
            doc,
        });
        assert!(matches!(
            shift(None, Some(first)),
            Response::Ack { .. }
        ));
        let says = |name: &str| {
            let (card, _) = service
                .tables()
                .card(doc)
                .unwrap()
                .unwrap();
            assert_eq!(card, title(name));
        };
        says("First");
        refused(shift(Some(first), Some(head)), Again::Never);
        refused(shift(Some(first), None), Again::Never);
        let set = Request::Card {
            card: Box::new(title("Older")),
            fields: Card::TITLE,
            doc,
        };
        let taken = service.handle(set.clone());
        assert_eq!(service.handle(set), taken, "a retry");
        says("Older");
        let second = made(Some(first), "Second");
        let Response::Conflict { head: Some(theirs) } =
            shift(Some(first), Some(second))
        else {
            panic!("the older device's is a version too");
        };
        let third = made(Some(theirs), "Third");
        shift(Some(theirs), Some(third));
        says("Third");
        let Response::News { items, .. } = service.handle(Request::News(None))
        else {
            panic!("no news");
        };
        let all = vec![
            Item::Head { doc, head },
            Item::Card {
                card: Box::new(title("Third")),
                doc,
            },
            Item::Moved { line, to: third },
        ];
        assert_eq!(items, all.into(), "told both ways");
    }

    #[test]
    fn an_entry_from_before_they_had_versions_is_given_its_first() {
        let (dir, service) = service();
        let named = ("A Diary", Work::default());
        let doc = service
            .file(b"%PDF-1.4 one", named)
            .unwrap();
        let of = |service: &Service| {
            let db = service.tables();
            let at = db.at(Line::Entry(doc)).unwrap();
            (at.unwrap().0, db.card(doc).unwrap().unwrap().0)
        };
        let (first, card) = of(&service);
        assert_eq!(
            service
                .says::<Card>(first)
                .unwrap(),
            card
        );
        drop(service);
        Connection::open(dir.path().join(TABLES))
            .unwrap()
            .execute("DELETE FROM lines", [])
            .unwrap();
        let again = Service::open(dir.path()).unwrap();
        let (made, same) = of(&again);
        assert_eq!(
            (again.says(made).unwrap(), same),
            (card.clone(), card)
        );
        drop(again);
        let again = Service::open(dir.path()).unwrap();
        assert_eq!(of(&again).0, made, "once");
    }

    #[test]
    fn an_entry_that_does_not_read_is_passed_over() {
        let (dir, service) = service();
        let docs = ["A Diary", "A Letter"].map(|title| {
            service
                .file(b"%PDF-1.4 one", (title, Work::default()))
                .unwrap()
        });
        drop(service);
        let tables = Connection::open(dir.path().join(TABLES)).unwrap();
        tables
            .execute("DELETE FROM lines", [])
            .unwrap();
        tables
            .execute(
                "UPDATE cards SET card = x'00' WHERE doc = ?1",
                [docs[0].bytes()],
            )
            .unwrap();
        let again = Service::open(dir.path()).unwrap();
        let versions = docs.map(|doc| {
            let at = again.tables().at(Line::Entry(doc));
            at.unwrap().is_some()
        });
        assert_eq!(versions, [false, true], "the server starts");
    }

    #[test]
    fn a_gap_is_taken_only_by_what_names_the_servers_checkpoint() {
        let (_dir, service) = service();
        let commit = |doc, base, head| {
            service.handle(Request::Commit { base, head, doc })
        };
        let taken = |response| matches!(response, Response::Ack { .. });
        let lost = Some(Hash::of(b"a checkpoint the server lacks"));
        let shared = DocID::new([3; 16]);
        let theirs = wrote(&service, 2, lost, 1);
        assert!(taken(commit(shared, None, theirs)));
        let older = wrote(&service, 1, lost, 2);
        let refused = commit(shared, Some(theirs), older);
        assert!(!taken(refused), "another device's work replaced");
        let named = wrote(&service, 1, Some(theirs), 3);
        assert!(taken(commit(shared, Some(theirs), named)));
        let own = DocID::new([4; 16]);
        let backed = wrote(&service, 1, lost, 4);
        assert!(taken(commit(own, None, backed)));
        let later = wrote(&service, 1, lost, 5);
        let refused = commit(own, Some(backed), later);
        assert!(!taken(refused), "even the same device's");
        let named = wrote(&service, 1, Some(backed), 6);
        assert!(taken(commit(own, Some(backed), named)));
    }

    #[test]
    fn a_checkpoint_is_taken_only_with_its_tree() {
        let (_dir, service) = service();
        let doc = DocID::new([5; 16]);
        let head = seal(&Head {
            tree: Hash::of(b"a tree never sent"),
            device: DeviceID::new([1; 16]),
            time: Stamp(1),
            parent: None,
            next: 1,
        });
        let hash = Hash::of(&head);
        assert!(service.put(hash, &head).unwrap());
        let commit = Request::Commit {
            base: None,
            head: hash,
            doc,
        };
        assert!(matches!(
            service.handle(commit),
            Response::Refused {
                again: Again::Later,
                ..
            }
        ));
    }

    #[test]
    fn a_library_is_kept_by_one_server_at_a_time() {
        let (dir, service) = service();
        assert!(Service::open(dir.path()).is_err());
        let ends = thread::spawn(move || {
            thread::sleep(2 * STEP);
            drop(service);
        });
        let next = Service::open(dir.path());
        assert!(next.is_ok(), "one on its way out is waited for");
        ends.join().unwrap();
    }

    #[test]
    fn a_document_deleted_takes_no_card_until_it_is_back() {
        let (_dir, service) = service();
        let doc = DocID::new([6; 16]);
        let head = checkpoint(&service, None, 1);
        let commit = |head| {
            let base = None;
            service.handle(Request::Commit { base, head, doc })
        };
        let named = || {
            let fields = Card::ALL;
            let card = Meta::new("Title".into(), Stamp(1)).card();
            let card = Box::new(card);
            let set = Request::Card { fields, card, doc };
            matches!(service.handle(set), Response::Ack { .. })
        };
        commit(head);
        assert!(named());
        service.handle(Request::Delete(doc));
        assert!(!named());
        commit(head);
        assert!(named());
    }

    #[test]
    fn cards_merge_field_by_field_and_versions_follow_in_order() {
        let (_dir, service) = service();
        let doc = DocID::new([2; 16]);
        let card = Meta::new("Title".into(), Stamp(1)).card();
        let set = |card: &Card, fields| {
            let card = Box::new(card.clone());
            service.handle(Request::Card { fields, card, doc })
        };
        assert!(
            matches!(set(&card, Card::ALL), Response::Refused { .. }),
            "no head yet"
        );
        let first = checkpoint(&service, None, 1);
        let commit = |base, head| Request::Commit { base, head, doc };
        service.handle(commit(None, first));
        let Response::Ack { seq } = set(&card, Card::ALL) else {
            panic!("a first card");
        };
        assert_eq!(
            set(&card, Card::ALL),
            Response::Ack { seq },
            "a retry"
        );
        let renamed = Card {
            title: "Renamed".into(),
            hidden: true,
            ..card.clone()
        };
        set(&renamed, Card::TITLE);
        let expected = Card {
            title: "Renamed".into(),
            ..card
        };
        let mint = |number, head| Mint {
            message: String::new(),
            time: Stamp(1),
            print: None,
            number,
            head,
        };
        let add = |mint| service.handle(Request::Mint { mint, doc });
        let one = Semver::next(None, Bump::Minor);
        let Response::Ack { seq } = add(mint(one, first)) else {
            panic!("a first version");
        };
        assert_eq!(
            add(mint(one, first)),
            Response::Ack { seq },
            "a retry"
        );
        let patch = Semver::next(Some(one), Bump::Patch);
        let refused = |response| matches!(response, Response::Refused { .. });
        let second = checkpoint(&service, Some(first), 2);
        service.handle(commit(Some(first), second));
        let skip = Semver::next(Some(patch), Bump::Patch);
        let absent = Hash::of(b"absent");
        assert!(refused(add(mint(skip, absent))), "not held");
        assert!(
            !refused(add(mint(skip, second))),
            "one between was lost"
        );
        assert!(
            refused(add(mint(patch, second))),
            "an earlier number"
        );
        let again = Semver::next(Some(skip), Bump::Patch);
        assert!(
            !refused(add(mint(again, second))),
            "the same, named again"
        );
        let Response::Feed { items, .. } =
            service.handle(Request::Feed(0, false))
        else {
            panic!("a feed");
        };
        assert!(items.items.contains(&Item::Card {
            card: Box::new(expected),
            doc
        }));
        assert_eq!(
            items.items.last(),
            Some(&Item::Mints {
                mints: vec![
                    mint(one, first),
                    mint(skip, second),
                    mint(again, second),
                ],
                doc,
            })
        );
    }

    #[test]
    fn the_server_names_the_objects_it_lacks_and_refuses_wrong_bytes() {
        let (_dir, service) = service();
        let held = checkpoint(&service, None, 1);
        let lacked = Hash::of(b"lacked");
        assert_eq!(
            service.handle(Request::Have(vec![held, lacked])),
            Response::Missing(vec![lacked])
        );
        assert!(
            !service
                .put(lacked, b"other bytes")
                .unwrap(),
            "not the object, not stored"
        );
    }
}
