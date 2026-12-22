//! # Sync Module
//!
//! Backing the library up to the server and restoring it, on a thread of
//! its own. It works in passes: each takes every command asked for so far,
//! says hello once, then runs each. A push offers the hashes of what the
//! server may need for a document, sends the objects it lacks, commits the
//! latest checkpoint against the one the server last acknowledged, sets the
//! card's changed fields, and adds the versions the server lacks, recording
//! each acknowledgement so the next push starts from there. A pull reads
//! what changed on the server since the last, document by document: it
//! fetches the objects the device lacks, restores the documents it lacks
//! and takes the cards and versions of those it has, then tells the app. A
//! command the server refuses is logged and left for a later one; nothing
//! on the device changes. A pass that cannot reach the server, or loses it
//! midway, is tried again whole, ever more slowly, until it can; between
//! passes, the thread pulls now and then.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::error;
use std::fmt;
use std::fs::File;
use std::panic;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;
use std::time::Instant;

use anyhow::Error;
use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use stepanova_core::codec::open;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::meta::Meta;
use stepanova_core::objects::Objects;
use stepanova_core::pairing::Secret;
use stepanova_core::pairing::proves;
use stepanova_core::richtext::Block;
use stepanova_core::session::Answer;
use stepanova_core::session::Asked;
use stepanova_core::version::Head;
use stepanova_core::version::Mint;
use stepanova_core::wire::Again;
use stepanova_core::wire::Ask;
use stepanova_core::wire::Hello;
use stepanova_core::wire::Item;
use stepanova_core::wire::JobState;
use stepanova_core::wire::PROTOCOL;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;

use crate::os::log::say;
use crate::os::map::Map;
use crate::os::net::Failing;
use crate::os::net::Key;
use crate::os::net::Refused;
use crate::os::net::Remote;
use crate::os::net::again;
use crate::os::net::lost;
use crate::os::net::told;
use crate::ports::Reach;
use crate::ports::Report;
use crate::reader::pdf::Book;
use crate::reader::pdf::Bytes;
use crate::store::backup::Acked;
use crate::store::backup::Bond;
use crate::store::backup::Kept;
use crate::store::backup::Outbox;
use crate::store::backup::Pulled;
use crate::store::backup::discard;
use crate::store::docs;
use crate::store::docs::Gone;
use crate::store::docs::Reply;
use crate::store::docs::Task;

/* CONSTANTS */

/// Why a device does not pair with a server that cannot show it knows the
/// code.
const IMPOSTOR: &str = "What answers there is not the code's server.";
/// The status a server out of room answers with.
const FULL: u16 = 507;
const LONGEST: Duration = Duration::from_secs(15 * 60);
const POLL: Duration = Duration::from_secs(15 * 60);
const RETRY: Duration = Duration::from_secs(5);
/// The first gap before a question is asked again.
const ASKING: Duration = Duration::from_secs(3);
/// The longest gap before a question is asked again, and the longest wait
/// after a failed pass while questions are listed.
const WAITING: Duration = Duration::from_secs(60);

/* TYPE ALIASES */

/// The objects fetched for one document, by name: small ones held, files
/// staged.
type Fetched = BTreeMap<Hash, Kept>;

/// A question as the store lists it: its ticket, and whether it is listed
/// to take back.
type Listed = (Hash, bool);

/* ENUMERATIONS */

/// What the sync thread is asked to do. A pass runs them in the phases
/// [`Mirror::pass`] lists, whatever order they came in. Questions are not
/// commands: the store lists them, and every pass reads the lists.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Command {
    /// Pushes what the server lacks of a document.
    Push(DocID),
    /// Deletes a document on the server.
    Delete(DocID),
    /// Pulls what changed on the server.
    Pull,
    /// Wakes the thread to the questions the store lists.
    Asks,
}

/* API STRUCTURES */

/// Backing up: the one owner of the sync thread, while one runs, so that
/// one runs only while the device is paired, and one at a time, each
/// resuming where the store says the last left off.
pub(crate) struct Backup {
    commands: Option<Sender<Command>>,
    current: Arc<AtomicU64>,
    reports: Sender<Report>,
    store: Sender<Task>,
    bond: Option<Bond>,
    device: DeviceID,
    key: Key,
}

/// What a pass leaves behind: the commands to try again, and, of all that
/// failed, the first document and why, as a person reads it.
#[derive(Debug, Default)]
struct Left {
    why: Option<(Option<DocID>, String)>,
    commands: BTreeSet<Command>,
}

/// The sync thread's lines: to the server, to the store, and to the app,
/// and who the device is.
pub(crate) struct Mirror {
    linked: RefCell<Option<Reach>>,
    pin: Cell<Option<Hash>>,
    read: Cell<u16>,
    current: Arc<AtomicU64>,
    reports: Sender<Report>,
    store: Sender<Task>,
    device: DeviceID,
    remote: Remote,
    epoch: u64,
}

/// When each question the store lists, to ask or to take back, is next
/// put to the server: at once when it is new to its list; [`ASKING`] after
/// each asking the server is working on it; and otherwise after a gap that
/// grows by half with each asking, from [`ASKING`] to [`WAITING`].
#[derive(Default)]
struct Pace {
    due: BTreeMap<Listed, (Instant, Duration)>,
}

/// Why a pass ended at its hello though the server answered: not as one
/// this build can talk to. The link counts as down.
#[derive(Debug)]
struct Unheard(String);

/// What the feed says of one document, folded to the latest.
#[derive(Default)]
struct Latest {
    mints: Option<Vec<Mint>>,
    card: Option<Card>,
    head: Option<Hash>,
    deleted: bool,
}

/* IMPLEMENTATIONS */

impl Mirror {
    /// The lines to the server through `remote`, the store through
    /// `store` and the app through `reports`, for device `device`.
    pub(crate) fn new(
        remote: Remote,
        store: Sender<Task>,
        reports: Sender<Report>,
        device: DeviceID,
    ) -> Self {
        Self {
            current: Arc::new(AtomicU64::new(0)),
            linked: RefCell::new(None),
            read: Cell::new(PROTOCOL.1),
            pin: Cell::new(None),
            epoch: 0,
            reports,
            store,
            device,
            remote,
        }
    }

    /// Starts the sync thread, which runs `first`, then pulls from sequence
    /// `cursor`. Returns where to send it commands; it ends when every
    /// sender is gone.
    pub(crate) fn spawn(
        self,
        first: Vec<Command>,
        cursor: u64,
    ) -> Sender<Command> {
        let (commands, inbox) = channel();
        first
            .into_iter()
            .chain([Command::Pull])
            .for_each(|command| {
                let _ = commands.send(command);
            });
        thread::spawn(move || self.survive(&inbox, cursor));
        commands
    }
}

impl Backup {
    /// Backing up `device`'s library, kept by `store`, telling the app
    /// through `reports`; nothing runs until it starts.
    pub(crate) fn new(
        store: Sender<Task>,
        reports: Sender<Report>,
        device: DeviceID,
    ) -> Self {
        Self {
            current: Arc::new(AtomicU64::new(0)),
            key: Key::default(),
            commands: None,
            bond: None,
            reports,
            store,
            device,
        }
    }

    /// Backs up to the server `bond` names, if the device is paired with
    /// it, through a new sync thread in place of any before: `docs` are
    /// pushed and the deletes the server has yet to take are sent, then
    /// the feed is read on from where it was. Otherwise stops backing up.
    pub(crate) fn start(&mut self, bond: &Bond, docs: Vec<DocID>) {
        self.stop();
        let Some(token) = bond.token.clone() else {
            return;
        };
        let Ok(Some(((cursor, read), deletes))) =
            docs::ask(&self.store, Task::Resume)
        else {
            return;
        };
        let first = docs
            .into_iter()
            .map(Command::Push)
            .chain(
                deletes
                    .into_iter()
                    .map(Command::Delete),
            )
            .collect();
        self.key = Arc::new(Mutex::new(bond.pin));
        let key = Arc::clone(&self.key);
        let remote = Remote::keyed(&bond.address, key).carrying(Some(token));
        self.bond = Some(bond.clone());
        let (store, reports) = (self.store.clone(), self.reports.clone());
        let mirror = Mirror {
            current: Arc::clone(&self.current),
            epoch: self.current.load(Ordering::SeqCst),
            read: Cell::new(read),
            pin: Cell::new(bond.pin),
            ..Mirror::new(remote, store, reports, self.device)
        };
        self.commands = Some(mirror.spawn(first, cursor));
    }

    /// Stops backing up: the sync thread ends once it hears nothing more,
    /// and from now on nothing it does reaches the store or the app.
    pub(crate) fn stop(&mut self) {
        (self.commands, self.bond) = (None, None);
        let epoch = self
            .current
            .fetch_add(1, Ordering::SeqCst)
            + 1;
        let _ = self.store.send(Task::Epoch(epoch));
    }

    /// The server backed up to, sending the device's token, while the
    /// device is paired with it.
    pub(crate) fn remote(&self) -> Option<Remote> {
        let bond = self.bond.as_ref()?;
        let key = Arc::clone(&self.key);
        let remote = Remote::keyed(&bond.address, key);
        Some(remote.carrying(bond.token.clone()))
    }

    /// Asks the sync thread, if one runs, for `command`.
    pub(crate) fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }

    /// Backing up as if a sync thread ran and heard on `commands`, for
    /// tests of what is asked of it.
    #[cfg(test)]
    pub(crate) fn sending(
        commands: Sender<Command>,
        store: Sender<Task>,
    ) -> Self {
        Self {
            current: Arc::new(AtomicU64::new(0)),
            commands: Some(commands),
            reports: channel().0,
            key: Key::default(),
            bond: None,
            device: DeviceID::new([0; 16]),
            store,
        }
    }
}

/* Utilities for Mirror */

impl Mirror {
    /// Runs the thread from feed sequence `cursor`, and again, ever more
    /// slowly, after a pass that panics, from where the store says it left
    /// off.
    fn survive(&self, inbox: &Receiver<Command>, cursor: u64) {
        let mut wait = RETRY;
        let mut from = (cursor, BTreeSet::new());
        let run = |(cursor, first)| {
            AssertUnwindSafe(move || self.run(inbox, cursor, first))
        };
        while let Err(panic) = panic::catch_unwind(run(from.clone())) {
            let why = panic
                .downcast_ref::<&str>()
                .map(|why| (*why).to_owned())
                .or_else(|| {
                    panic
                        .downcast_ref::<String>()
                        .cloned()
                })
                .unwrap_or_default();
            say(format_args!("stepanova: sync: panicked: {why}"));
            thread::sleep(wait);
            wait = (wait * 2).min(LONGEST);
            from = self.resumed().unwrap_or(from);
        }
    }

    /// Where to run again from, as the store says the last pass left off:
    /// the cursor, the protocol it was read under, which this thread takes,
    /// and the deletes left, with a pull.
    fn resumed(&self) -> Option<(u64, BTreeSet<Command>)> {
        let ((cursor, read), deletes) = self.ask(Task::Resume).ok()??;
        self.read.set(read);
        let first = deletes
            .into_iter()
            .map(Command::Delete)
            .chain([Command::Pull])
            .collect();
        Some((cursor, first))
    }

    fn run(
        &self,
        inbox: &Receiver<Command>,
        mut cursor: u64,
        mut waiting: BTreeSet<Command>,
    ) {
        let mut pulled = Instant::now();
        let mut pace = Pace::default();
        let mut backoff = RETRY;
        let mut failed = false;
        loop {
            if self.stale() {
                return;
            }
            let Ok(listed) = self.ask(Task::Questions) else {
                return;
            };
            let tickets = listed
                .unwrap_or_default()
                .tickets();
            let pull = POLL.saturating_sub(pulled.elapsed());
            let next = pace
                .next(&tickets, Instant::now())
                .min(pull);
            let questions = !tickets.is_empty();
            match inbox.recv_timeout(wait(failed, backoff, questions, next)) {
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) if pulled.elapsed() >= POLL => {
                    waiting.insert(Command::Pull);
                },
                Err(RecvTimeoutError::Timeout) => {},
                Ok(command) => {
                    waiting.insert(command);
                },
            }
            waiting.extend(inbox.try_iter());
            match self.pass(&waiting, &mut cursor, &mut pace) {
                Ok(left) => {
                    self.reach(Reach::Up);
                    if waiting.contains(&Command::Pull) {
                        pulled = Instant::now();
                    }
                    waiting = left.commands;
                    failed = !waiting.is_empty();
                    backoff = match failed {
                        true => (backoff * 2).min(LONGEST),
                        false => RETRY,
                    };
                },
                Err(e) if e.is::<Gone>() => return,
                Err(e) => {
                    say(format_args!("stepanova: sync: {e:#}"));
                    self.fell(&e);
                    failed = true;
                    backoff = (backoff * 2).min(LONGEST);
                },
            }
        }
    }

    /// One pass over the server, in phases: a hello; the pushes among
    /// `commands`; the questions the store lists that `pace` says are due,
    /// taken back, then asked; then the deletes among `commands`; and a
    /// pull, if asked for or if anything was sent, so that the feed is read
    /// up to its end: a server whose feed ends before went back to an
    /// earlier state, and takes everything again, as a new one does. What
    /// the server refuses for good, and lists of questions that cannot be
    /// read, are logged and passed over; what it cannot do for now is left,
    /// and returned to be tried again, each document on its own. Once done,
    /// it says so, with the server's identity, or what is stuck. Fails, for
    /// the whole pass to be tried again, if the server or the store cannot
    /// be reached or understood, or stops answering midway.
    fn pass(
        &self,
        commands: &BTreeSet<Command>,
        cursor: &mut u64,
        pace: &mut Pace,
    ) -> Result<Left> {
        let (theirs, agreed) = greet(&self.remote, self.device)?;
        if agreed > self.read.get() {
            *cursor = 0;
            self.read.set(agreed);
        }
        self.heard();
        self.pinned();
        let server = theirs.device;
        let back = theirs
            .tail
            .is_some_and(|tail| tail < *cursor);
        let served = self.ask(|reply| Task::Serve {
            reply,
            server,
            back,
        })?;
        let Some(rebased) = served else {
            bail!("The store cannot record the server.");
        };
        if rebased.is_some() {
            *cursor = 0;
        }
        let mut left = Left::default();
        let pushes: BTreeSet<Command> = commands
            .iter()
            .filter(|command| matches!(command, Command::Push(_)))
            .cloned()
            .chain(
                rebased
                    .into_iter()
                    .flatten()
                    .map(Command::Push),
            )
            .collect();
        let deletes = commands
            .iter()
            .filter(|command| matches!(command, Command::Delete(_)));
        let sends = !pushes.is_empty() || deletes.clone().next().is_some();
        pushes
            .into_iter()
            .try_for_each(|command| self.perform(command, cursor, &mut left))?;
        match self.questions(pace) {
            Err(e) if fatal(&e) => return Err(e),
            Err(e) => say(format_args!("stepanova: sync: questions: {e:#}")),
            Ok(()) => {},
        }
        let pull = sends || commands.contains(&Command::Pull);
        deletes
            .cloned()
            .chain(pull.then_some(Command::Pull))
            .try_for_each(|command| self.perform(command, cursor, &mut left))?;
        self.tell(match left.why.clone() {
            None => Report::Synced(self.remote.key(), theirs.version),
            Some((doc, why)) => Report::Stuck(doc, why),
        });
        Ok(left)
    }

    /// Tells the app the server said hello as one this build can talk to:
    /// it is in reach, unless it has refused the device, which only a pass
    /// going through belies.
    fn heard(&self) {
        let refused = matches!(*self.linked.borrow(), Some(Reach::Refused(_)));
        if !refused {
            self.reach(Reach::Up);
        }
    }

    /// Has the store pin the certificate the server showed, the first time
    /// it shows one.
    fn pinned(&self) {
        let key = self.remote.key();
        if key.is_some() && key != self.pin.get() {
            self.pin.set(key);
            key.into_iter()
                .for_each(|key| self.keep(Task::Pin(key)));
        }
    }

    /// Tells the app what a pass that failed with `e` says: whether the
    /// server is out of reach, cannot be talked to, or refuses the device.
    fn fell(&self, e: &Error) {
        let refused = e
            .downcast_ref::<Refused>()
            .filter(|refused| refused.again == Again::Allowed);
        let reach = match (refused, e.downcast_ref::<Unheard>()) {
            (Some(refused), _) => Reach::Refused(refused.why.clone()),
            (_, Some(Unheard(why))) => Reach::Unheard(why.clone()),
            _ if lost(e) => Reach::Down,
            _ => return,
        };
        self.reach(reach);
    }

    /// Tells the app whether the server can be reached, if that changed.
    fn reach(&self, reach: Reach) {
        let before = self
            .linked
            .replace(Some(reach.clone()));
        if before.as_ref() != Some(&reach) {
            self.tell(Report::Link(reach));
        }
    }

    /// Runs `command`. If it fails, logs why and notes it in `left`, to be
    /// tried again unless the server refuses it for good. Fails itself only
    /// if the server or the store is lost.
    fn perform(
        &self,
        command: Command,
        cursor: &mut u64,
        left: &mut Left,
    ) -> Result<()> {
        let done = match &command {
            Command::Delete(doc) => self.remove(*doc),
            Command::Push(doc) => self.push(*doc),
            Command::Pull => self.pull(cursor),
            Command::Asks => Ok(()),
        };
        let Err(e) = done else {
            return Ok(());
        };
        if fatal(&e) {
            return Err(e);
        }
        say(format_args!(
            "stepanova: sync: {command:?}: {e:#}"
        ));
        let doc = match &command {
            Command::Delete(doc) | Command::Push(doc) => Some(*doc),
            Command::Asks | Command::Pull => None,
        };
        left.why
            .get_or_insert_with(|| (doc, told(&e)));
        if passing(&e) {
            left.commands.insert(command);
        }
        Ok(())
    }

    /// Takes back every question the store lists to take back, then asks
    /// every other question it lists, as [`Mirror::asked`] does: those
    /// `pace` says are due. What fails is logged and tried again when due;
    /// a question the server refuses for good is reported failed, saying
    /// why.
    fn questions(&self, pace: &mut Pace) -> Result<()> {
        let Some(listed) = self.ask(Task::Questions)? else {
            bail!("The store cannot list its questions.");
        };
        let due = pace.take(&listed.tickets(), Instant::now());
        listed
            .cancelling
            .iter()
            .filter(|ticket| due.contains(&(**ticket, true)))
            .try_for_each(|ticket| {
                let cancelled = self.cancel(*ticket);
                pace.asked((*ticket, true), Instant::now(), false);
                match cancelled {
                    Err(e) if fatal(&e) => Err(e),
                    Err(e) => {
                        say(format_args!(
                            "stepanova: sync: cancel {ticket}: {e:#}"
                        ));
                        Ok(())
                    },
                    Ok(()) => Ok(()),
                }
            })?;
        listed
            .asking
            .iter()
            .filter(|asked| due.contains(&(asked.ticket, false)))
            .filter(|asked| {
                !listed
                    .cancelling
                    .contains(&asked.ticket)
            })
            .try_for_each(|asked| {
                let working = self.asked(*asked);
                let busy = matches!(working, Ok(true));
                pace.asked((asked.ticket, false), Instant::now(), busy);
                match working {
                    Err(e) if fatal(&e) => Err(e),
                    Err(e) => {
                        say(format_args!(
                            "stepanova: sync: ask {asked}: {e:#}"
                        ));
                        self.refused(*asked, &e);
                        Ok(())
                    },
                    Ok(_) => Ok(()),
                }
            })
    }

    /// Reports question `asked` failed if `e` is the server refusing it for
    /// good, saying why; otherwise the question waits.
    fn refused(&self, asked: Asked, e: &Error) {
        let Some(refused) = e.downcast_ref::<Refused>() else {
            return;
        };
        if refused.again == Again::Never {
            let failed = JobState::Failed(refused.why.clone());
            self.tell(Report::Answered(asked, failed));
        }
    }

    /// Puts question `asked` to the server, from the version it was sent
    /// from, once the server holds that version (asked as the server
    /// alone knows it, whatever history the device keeps), reporting
    /// whether it does yet and pushing its session again while it does
    /// not, and reports its answer, its figures stored
    /// first, once the job is no longer running. Until then the question
    /// waits, asked again when due; so does an answer whose figures could
    /// not be held, which is paid for and fetched again rather than given
    /// up. Returns whether the server is working on it.
    fn asked(&self, asked: Asked) -> Result<bool> {
        let Asked { version, doc, .. } = asked;
        let lacks = match self
            .remote
            .ask(Request::Have(vec![version]))?
        {
            Response::Missing(lacks) => lacks,
            other => bail!("Unexpected answer: {other:?}"),
        };
        let waits = !lacks.is_empty();
        self.tell(Report::Backing(asked, waits));
        if waits {
            match self.push(doc) {
                Err(e) if fatal(&e) => return Err(e),
                Err(e) => {
                    say(format_args!("stepanova: sync: push {doc}: {e:#}"))
                },
                Ok(()) => {},
            }
            return Ok(false);
        }
        let ask = Ask {
            ticket: asked.ticket,
            turn: asked.turn,
            session: doc,
            version,
        };
        let state = match self
            .remote
            .ask(Request::Ask(ask))?
        {
            Response::Job(state) => state,
            other => bail!("Unexpected answer: {other:?}"),
        };
        if state == JobState::Running {
            return Ok(true);
        }
        let held = match &state {
            JobState::Done(answer) => self.hold(asked.ticket, answer),
            JobState::Failed(_) | JobState::Cancelled => Ok(()),
            JobState::Running => Ok(()),
        };
        match held {
            Err(e) if fatal(&e) => return Err(e),
            Err(e) => {
                say(format_args!(
                    "stepanova: sync: hold {asked}: {e:#}"
                ));
                return Ok(false);
            },
            Ok(()) => {},
        }
        self.tell(Report::Answered(asked, state));
        Ok(false)
    }

    /// Stores the figures of `answer`, to `ticket`, that the device lacks,
    /// held until the question is answered.
    fn hold(&self, ticket: Hash, answer: &Answer) -> Result<()> {
        let figures = answer
            .reply
            .blocks
            .iter()
            .flat_map(Block::figures)
            .collect();
        let objects = self
            .lacks(figures)?
            .into_iter()
            .map(|figure| self.remote.get(figure))
            .collect::<Result<_>>()?;
        self.ask(|reply| Task::Hold {
            objects,
            reply,
            ticket,
        })?
        .ok_or_else(|| anyhow!("The store cannot hold the answer's figures."))
    }

    /// Takes back the question under `ticket`, dropping it from the store's
    /// list once the server says where its job is, or knows of none.
    fn cancel(&self, ticket: Hash) -> Result<()> {
        let answer = self
            .remote
            .ask(Request::Cancel(ticket));
        match answer {
            Err(e) if again(&e) == Some(Again::Never) => {},
            Ok(Response::Job(_)) => {},
            Ok(other) => bail!("Unexpected answer: {other:?}"),
            Err(e) => return Err(e),
        }
        self.keep(Task::Taken(ticket));
        Ok(())
    }

    /// Pushes what the server lacks of `doc`, recording what it took even
    /// if it refuses something.
    fn push(&self, doc: DocID) -> Result<()> {
        let outbox = self.ask(|reply| Task::Outbox { reply, doc })?;
        let Some(outbox) = outbox.flatten() else {
            return Ok(());
        };
        let mut acked = Acked {
            mints: outbox.sent,
            ..Acked::default()
        };
        let sent = self.send((doc, &outbox), &mut acked);
        self.keep(Task::Pushed { acked, doc });
        sent
    }

    /// Sends the objects the server lacks, then commits the latest
    /// checkpoint, sets the card's changed fields and adds each version, in
    /// that order, noting in `acked` what the server took and stopping at
    /// what it does not.
    fn send(
        &self,
        (doc, outbox): (DocID, &Outbox),
        acked: &mut Acked,
    ) -> Result<()> {
        let hashes = outbox.hashes.clone();
        let Response::Missing(missing) = self
            .remote
            .ask(Request::Have(hashes))?
        else {
            bail!("The server did not say what it lacks.");
        };
        missing
            .into_iter()
            .try_for_each(|hash| {
                let read =
                    self.ask(|reply| Task::Media { reply, media: hash })?;
                let bytes =
                    read.ok_or_else(|| anyhow!("{hash} cannot be read."))?;
                self.remote
                    .put(hash, bytes.as_ref())
            })?;
        let (base, head) = (outbox.base, outbox.head);
        if base != Some(head) {
            self.commit(doc, (base, head))?;
            acked.head = Some(head);
        }
        if let Some((card, fields)) = outbox.card.clone() {
            let request = Request::Card {
                card: card.clone(),
                fields,
                doc,
            };
            taken(self.remote.ask(request)?)?;
            acked.card = Some(card);
        }
        outbox
            .mints
            .iter()
            .try_for_each(|mint| {
                let mint = mint.clone();
                taken(
                    self.remote
                        .ask(Request::Mint { mint, doc })?,
                )?;
                acked.mints += 1;
                Ok(())
            })
    }

    /// Commits checkpoint `head` of `doc` over `base`, or else over the
    /// head the server holds, which it takes only if `head` descends from
    /// it: a checkpoint of the device's own whose acknowledgement was lost.
    fn commit(
        &self,
        doc: DocID,
        (base, head): (Option<Hash>, Hash),
    ) -> Result<()> {
        let answer = self
            .remote
            .ask(Request::Commit { base, head, doc })?;
        let Response::Conflict { head: Some(held) } = answer else {
            return taken(answer);
        };
        let base = Some(held);
        taken(
            self.remote
                .ask(Request::Commit { base, head, doc })?,
        )
    }

    /// Deletes `doc` on the server.
    fn remove(&self, doc: DocID) -> Result<()> {
        taken(
            self.remote
                .ask(Request::Delete(doc))?,
        )?;
        self.keep(Task::Forget(doc));
        Ok(())
    }

    /// Pulls what changed on the server after sequence `cursor`, then moves
    /// the cursor past it. A document that cannot be taken is logged and
    /// passed over, until it changes again; if the server cannot send one
    /// for now, the rest are taken, and the pull fails with the cursor where
    /// it was, to be tried again, as it does at once if the server is lost
    /// midway or refuses the device.
    fn pull(&self, cursor: &mut u64) -> Result<()> {
        let request = Request::Feed {
            since: *cursor,
            wait: false,
        };
        let Response::Feed { items, next } = self.remote.ask(request)? else {
            bail!("The server sent no feed.");
        };
        let mut late = None;
        let fell = latest(items)
            .into_iter()
            .filter(|(_, latest)| !latest.deleted)
            .find_map(|(doc, latest)| match self.take(doc, latest) {
                Err(e) if fatal(&e) => Some(e),
                Err(e) if passing(&e) => {
                    late.get_or_insert(e);
                    None
                },
                taken => {
                    self.filed(doc, taken);
                    None
                },
            });
        if let Some(e) = fell.or(late) {
            return Err(e);
        }
        if next != *cursor {
            *cursor = next;
            self.keep(Task::Pulled(next, self.read.get()));
        }
        Ok(())
    }

    /// Hands the store what the server holds of `doc`, with the objects the
    /// device lacks for it, each fetched once. Returns its entry if that
    /// changed.
    fn take(&self, doc: DocID, latest: Latest) -> Result<Option<Meta>> {
        let Latest {
            mints, card, head, ..
        } = latest;
        let objects = self
            .ask(Task::Objects)?
            .ok_or_else(|| anyhow!("The store has no objects to stage in."))?;
        let mut fetched = Fetched::new();
        let gathered = self.gather((head, &mints), &objects, &mut fetched);
        let pages = match gathered {
            Ok(pages) => pages,
            Err(e) => {
                discard(fetched.into_iter().collect());
                return Err(e);
            },
        };
        let pulled = Pulled {
            objects: fetched.into_iter().collect(),
            mints,
            pages,
            card,
            head,
        };
        self.ask(|reply| Task::Pull { reply, pulled, doc })?
            .ok_or_else(|| anyhow!("The store could not take {doc}."))
    }

    /// Fetches into `fetched` what the device lacks of checkpoint `head`
    /// and of versions `mints`, staging files in `objects`: the page count
    /// of the book `head` holds, if the device lacked it.
    fn gather(
        &self,
        (head, mints): (Option<Hash>, &Option<Vec<Mint>>),
        objects: &Objects,
        fetched: &mut Fetched,
    ) -> Result<Option<u32>> {
        let pages = match head {
            Some(head) => self.fetch(head, objects, fetched)?,
            None => None,
        };
        let versions = mints
            .iter()
            .flatten()
            .map(|mint| mint.head)
            .filter(|version| !fetched.contains_key(version));
        self.lacks(versions.collect())?
            .into_iter()
            .try_for_each(|version| {
                self.shown(version, objects, fetched)
                    .map(drop)
            })?;
        Ok(pages)
    }

    /// Fetches into `fetched` checkpoint `head` as [`Mirror::shown`] does,
    /// if the device lacks it: the page count of the book it holds, if any.
    fn fetch(
        &self,
        head: Hash,
        objects: &Objects,
        fetched: &mut Fetched,
    ) -> Result<Option<u32>> {
        if self.lacks(vec![head])?.is_empty() {
            return Ok(None);
        }
        let tree = self.shown(head, objects, fetched)?;
        Ok(match &tree.body {
            Body::Pdf(pdf) => self.pages(pdf.media, fetched),
            _ => None,
        })
    }

    /// Fetches into `fetched` checkpoint `head` and its tree, held, and the
    /// files that tree names which neither the device nor `fetched` holds,
    /// staged in `objects` as they arrive; then the same of the versions
    /// its links stamp, as far as the server holds them. Returns the tree.
    fn shown(
        &self,
        head: Hash,
        objects: &Objects,
        fetched: &mut Fetched,
    ) -> Result<Tree> {
        let checkpoint = self.remote.get(head)?;
        let name = open::<Head>(&checkpoint)?.tree;
        let bytes = self.remote.get(name)?;
        let tree: Tree = open(&bytes)?;
        let held = [(head, checkpoint), (name, bytes)];
        fetched.extend(held.map(|(hash, bytes)| (hash, Kept::Held(bytes))));
        let files = tree
            .files()
            .into_iter()
            .filter(|file| !fetched.contains_key(file))
            .collect();
        self.lacks(files)?
            .into_iter()
            .try_for_each(|file| {
                let staged = self.staged(file, objects)?;
                fetched.insert(file, Kept::Staged(staged));
                anyhow::Ok(())
            })?;
        let linked = tree
            .heads()
            .into_iter()
            .filter(|linked| !fetched.contains_key(linked))
            .collect();
        self.lacks(linked)?
            .into_iter()
            .try_for_each(|linked| {
                match self.shown(linked, objects, fetched) {
                    Err(e) if fatal(&e) => Err(e),
                    _ => Ok(()),
                }
            })?;
        Ok(tree)
    }

    /// Streams file `file` from the server into `objects`: where it is
    /// staged. Fails as the server lost only if reading it failed.
    fn staged(&self, file: Hash, objects: &Objects) -> Result<PathBuf> {
        let mut body = self.remote.stream(file)?;
        objects
            .stage(file, &mut body)
            .map_err(|e| match body.cut() {
                true => e.into(),
                false => anyhow!("{file} cannot be staged: {e}"),
            })
    }

    /// The page count of book `media`, read from where `fetched` staged
    /// it, or else from the store, mapped rather than read.
    fn pages(&self, media: Hash, fetched: &Fetched) -> Option<u32> {
        let bytes = match fetched.get(&media) {
            Some(Kept::Staged(path)) => {
                Bytes::new(Map::new(&File::open(path).ok()?).ok()?)
            },
            Some(Kept::Held(bytes)) => Bytes::new(bytes.clone()),
            None => Bytes::new(
                self.ask(|reply| Task::Media { reply, media })
                    .ok()??,
            ),
        };
        let book = Book::open(bytes, media)?;
        u32::try_from(book.len()).ok()
    }

    /// Those of `hashes` the device lacks.
    fn lacks(&self, hashes: Vec<Hash>) -> Result<Vec<Hash>> {
        self.ask(|reply| Task::Lacks { reply, hashes })?
            .ok_or_else(|| anyhow!("The store cannot say what it lacks."))
    }

    /// Tells the app of `doc`'s entry, if `taken` changed it, or logs why it
    /// could not be taken.
    fn filed(&self, doc: DocID, taken: Result<Option<Meta>>) {
        match taken {
            Err(e) => say(format_args!("stepanova: sync: pull {doc}: {e:#}")),
            Ok(Some(meta)) => {
                self.tell(Report::Filed(doc, Box::new(meta)));
            },
            Ok(None) => {},
        }
    }

    /// Asks the store for `task`, and waits for its answer however long it
    /// takes: the sync thread keeps nothing alive meanwhile, and a late
    /// answer read as none would drop a push or fail a question.
    fn ask<T>(&self, task: impl FnOnce(Reply<T>) -> Task) -> Result<Option<T>> {
        let epoch = self.epoch;
        docs::wait(&self.store, |reply| {
            Task::Sync(epoch, Box::new(task(reply)))
        })
    }

    /// Sends the store `task`, done only if no sync thread has started
    /// since this one.
    fn keep(&self, task: Task) {
        let _ = self
            .store
            .send(Task::Sync(self.epoch, Box::new(task)));
    }

    /// Tells the app `report`, unless a sync thread has started since this
    /// one, or backing up stopped.
    fn tell(&self, report: Report) {
        if !self.stale() {
            let _ = self.reports.send(report);
        }
    }

    /// Whether a sync thread has started since this one, or backing up
    /// stopped.
    fn stale(&self) -> bool {
        self.current.load(Ordering::SeqCst) != self.epoch
    }
}

impl fmt::Display for Unheard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl error::Error for Unheard {}

impl Pace {
    /// Those of `listed`, every question listed, that are due `now`; every
    /// other question is forgotten.
    fn take(
        &mut self,
        listed: &BTreeSet<Listed>,
        now: Instant,
    ) -> BTreeSet<Listed> {
        self.due
            .retain(|key, _| listed.contains(key));
        listed
            .iter()
            .filter(|key| {
                self.due
                    .get(key)
                    .is_none_or(|(at, _)| *at <= now)
            })
            .copied()
            .collect()
    }

    /// Notes question `key` asked `now`, the server working on it if
    /// `busy`.
    fn asked(&mut self, key: Listed, now: Instant, busy: bool) {
        let grown =
            |(_, gap): &(Instant, Duration)| (*gap * 3 / 2).min(WAITING);
        let gap = match busy {
            false => self
                .due
                .get(&key)
                .map_or(ASKING, grown),
            true => ASKING,
        };
        self.due
            .insert(key, (now + gap, gap));
    }

    /// How long after `now` the first of `listed` is due; at once if one is
    /// new, and [`POLL`] if there are none.
    fn next(&self, listed: &BTreeSet<Listed>, now: Instant) -> Duration {
        listed
            .iter()
            .map(|key| match self.due.get(key) {
                Some((at, _)) => at.saturating_duration_since(now),
                None => Duration::ZERO,
            })
            .min()
            .unwrap_or(POLL)
    }
}

/// How long the sync thread waits for a command before its next pass,
/// `questions` saying whether the store lists any: after a failed pass,
/// `backoff`, but no more than [`WAITING`] while questions wait; else until
/// `next`, when a question or the pull is next due.
fn wait(
    failed: bool,
    backoff: Duration,
    questions: bool,
    next: Duration,
) -> Duration {
    match (failed, questions) {
        (true, true) => backoff.min(WAITING),
        (true, false) => backoff,
        (false, _) => next,
    }
}

/// Whether `e` ends a pass, the work it had left kept for the next: the
/// server lost, refusing the device, or out of room for anything; or the
/// store gone.
fn fatal(e: &Error) -> bool {
    let denied = again(e) == Some(Again::Allowed);
    let full = e
        .downcast_ref::<Failing>()
        .is_some_and(|failing| failing.0 == FULL);
    lost(e) || denied || full || e.is::<Gone>()
}

/// Whether what failed with `e` is worth trying again as it is: the server
/// failed itself, or cannot take it for now.
fn passing(e: &Error) -> bool {
    e.is::<Failing>() || again(e) == Some(Again::Later)
}

/// What `items` say of each document, folded to the latest.
fn latest(items: Vec<Item>) -> BTreeMap<DocID, Latest> {
    let mut docs: BTreeMap<DocID, Latest> = BTreeMap::new();
    items
        .into_iter()
        .for_each(|item| match item {
            Item::Head { doc, head } => {
                let latest = docs.entry(doc).or_default();
                (latest.head, latest.deleted) = (Some(head), false);
            },
            Item::Mints { mints, doc } => {
                docs.entry(doc).or_default().mints = Some(mints)
            },
            Item::Card { card, doc } => {
                docs.entry(doc).or_default().card = Some(card)
            },
            Item::Deleted(doc) => {
                docs.entry(doc)
                    .or_default()
                    .deleted = true
            },
        });
    docs
}

/// Fails unless `response` says the server took what it was sent.
fn taken(response: Response) -> Result<()> {
    match response {
        Response::Conflict { head } => bail!("The server holds {head:?}."),
        Response::Ack { .. } => Ok(()),
        other => bail!("Unexpected answer: {other:?}"),
    }
}

/// Says hello to the server at `remote` as `device`, and keeps the newest
/// protocol both speak for its later requests: the server's hello, and
/// that protocol. Fails as [`Unheard`] if it answers, but not as a server
/// this build can talk to; as refused if it is not the server the device
/// trusts.
pub(crate) fn greet(remote: &Remote, device: DeviceID) -> Result<(Hello, u16)> {
    let ours = Hello::ours(device);
    let theirs = match remote.ask(Request::Hello(ours.clone())) {
        Ok(Response::Hello(theirs)) => theirs,
        Ok(other) => {
            say(format_args!(
                "stepanova: sync: not a hello: {other:?}"
            ));
            let why = "The server did not say hello.".to_owned();
            return Err(Unheard(why).into());
        },
        Err(e) if lost(&e) || e.is::<Refused>() => return Err(e),
        Err(e) => return Err(Unheard(format!("{e:#}")).into()),
    };
    let Some(agreed) = ours.agree(&theirs) else {
        let why = "The server speaks no protocol this build does.";
        return Err(Unheard(why.to_owned()).into());
    };
    remote.agree(agreed);
    Ok((theirs, agreed))
}

/// The answer of the server at `remote` to `request` from `device`, asked
/// after a hello, or why there is none, as a person reads it.
pub(crate) fn query(
    remote: &Remote,
    device: DeviceID,
    request: Request,
) -> Result<Response, String> {
    greet(remote, device).map_err(|e| told(&e))?;
    remote.answer(request)
}

/// Pairs `device` with the server at `remote` by `code`, as typed: what it
/// grants, once it proves that it knows the code too, under the very
/// certificate it showed; or why there is none, as a person reads it.
pub(crate) fn pair(
    remote: &Remote,
    device: DeviceID,
    code: &str,
) -> Result<Response, String> {
    greet(remote, device).map_err(|e| told(&e))?;
    let key = remote.key().ok_or(IMPOSTOR)?;
    let secret = Secret::new(code, key);
    let proof = secret.asks(device);
    let answer = remote.answer(Request::Pair { device, proof })?;
    let Response::Grant { token, proof } = &answer else {
        return Ok(answer);
    };
    match proves(*proof, secret.grants(device, token)) {
        true => Ok(answer),
        false => Err(IMPOSTOR.to_owned()),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    use crate::os::net::UNTRUSTED;

    use crate::os::net::ELDER;

    use crate::ports::Ports;
    use crate::ports::Query;

    use stepanova_core::wire::Address;

    use stepanova_core::wire::NOT_PAIRED;

    use stepanova_core::meta::Root;

    use std::env;
    use std::fs;
    use std::io::BufRead;
    use std::io::BufReader;
    use std::io::Read;
    use std::io::Write;
    use std::iter;
    use std::net::SocketAddr;
    use std::net::TcpListener;
    use std::net::TcpStream;
    use std::path::Path;
    use std::path::PathBuf;
    use std::process;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;
    use std::thread::JoinHandle;
    use std::time::Duration;
    use std::time::Instant;

    use stepanova_core::codec::Ext;
    use stepanova_core::codec::seal;
    use stepanova_core::digest::Print;
    use stepanova_core::geom;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Pdf;
    use stepanova_core::hash::Hash;
    use stepanova_core::meta::Change;
    use stepanova_core::meta::Meta;
    use stepanova_core::session;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Params;
    use stepanova_core::session::Tier;
    use stepanova_core::version::Bump;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Item;
    use stepanova_core::wire::Message;
    use stepanova_server::Agent;
    use stepanova_server::Answerer;
    use stepanova_server::BUDGET;
    use stepanova_server::Service;
    use stepanova_server::agent::Prompt;
    use stepanova_server::claude::Completion;
    use stepanova_server::claude::Models;
    use stepanova_server::http;
    use stepanova_server::pair::code;
    use stepanova_server::reply::Formula;
    use tokio::runtime::Runtime;

    use crate::os::random::fresh;
    use crate::ports::Loaded;
    use crate::reader::pdf::test::letter;
    use crate::store::docs::Minting;
    use crate::store::docs::Store;

    /// A server on a free loopback port, and its address.
    fn served(dir: &Path) -> (Arc<Service>, Address) {
        serving(Service::open(dir).unwrap())
    }

    /// `service` served on a free local port, and its address.
    fn serving(service: Service) -> (Arc<Service>, Address) {
        listening(service.opened())
    }

    /// `service`, answering only the devices paired with it, served on a
    /// free local port, and its address.
    fn listening(service: Service) -> (Arc<Service>, Address) {
        let service = Arc::new(service);
        let runtime = Runtime::new().unwrap();
        let listener = runtime
            .block_on(http::bind("127.0.0.1:0".parse().unwrap()))
            .unwrap();
        let address = listener.local_addr().unwrap();
        let served = Arc::clone(&service);
        thread::spawn(move || runtime.block_on(http::serve(served, listener)));
        (service, Address::from(address))
    }

    /// Checkpoints `doc` as record `seq`, its tree naming file `png`.
    fn draw(store: &Sender<Task>, doc: DocID, (seq, png): (u64, Hash)) {
        let tree = holding(png);
        let next = seq + 1;
        let checkpoint = Task::Checkpoint {
            tree,
            next,
            seq,
            doc,
        };
        store.send(checkpoint).unwrap();
    }

    /// A book of file `media`, its pages blank.
    fn holding(media: Hash) -> Tree {
        let arrange = Arrange::Column;
        Tree::leaf(GlyphID::ROOT, Body::Pdf(Pdf { media, arrange }))
    }

    /// Asks the store for `task`, and waits for its answer however long it
    /// takes: the sync thread keeps nothing alive meanwhile, and a late
    /// answer read as none would drop a push or fail a question.
    fn ask<T>(
        store: &Sender<Task>,
        task: impl FnOnce(Reply<T>) -> Task,
    ) -> Result<Option<T>> {
        docs::ask(store, task)
    }

    /// The document `doc` as the store loads it.
    fn load(store: &Sender<Task>, doc: DocID) -> Loaded {
        ask(store, |reply| Task::Load { reply, doc })
            .unwrap()
            .unwrap()
    }

    /// Waits until the store has nothing left to push for `doc`.
    fn settled(store: &Sender<Task>, doc: DocID) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while ask(store, |reply| Task::Outbox { reply, doc })
            .unwrap()
            .flatten()
            .is_some()
        {
            assert!(Instant::now() < deadline, "the push never landed");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// A fresh directory for test `name`.
    fn scratch(name: &str) -> PathBuf {
        let dir =
            env::temp_dir().join(format!("sync-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// A store in `dir` on a thread of its own: its line, its device and
    /// its thread.
    fn kept(dir: &Path) -> (Sender<Task>, DeviceID, JoinHandle<()>) {
        let store = Store::open(dir).unwrap();
        let device = store.device();
        let (tasks, inbox) = channel();
        let keeper = thread::spawn(move || store.run(inbox));
        (tasks, device, keeper)
    }

    /// A new note titled `title` holding file `bytes`, checkpointed once:
    /// the note and the file.
    fn written(
        store: &Sender<Task>,
        title: &str,
        bytes: Vec<u8>,
    ) -> (DocID, Hash) {
        let doc = fresh();
        let meta = Meta::new(title.into(), Stamp(1));
        store
            .send(Task::Create {
                meta,
                tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
                next: 1,
                doc,
            })
            .unwrap();
        let png = ask(store, |reply| Task::Put { bytes, reply })
            .unwrap()
            .unwrap();
        draw(store, doc, (1, png));
        (doc, png)
    }

    /// The lines of a sync thread for `store`, as `device`, to the server
    /// at `base`.
    fn mirrored(
        base: &Address,
        store: &Sender<Task>,
        device: DeviceID,
    ) -> Mirror {
        let (reports, _) = channel();
        Mirror::new(Remote::new(base), store.clone(), reports, device)
    }

    /// `address`, reached in the clear, as the servers these tests fake
    /// are.
    fn plain(address: SocketAddr) -> Address {
        Address {
            secure: false,
            ..Address::from(address)
        }
    }

    /// Mints version `n` of `doc`, its tree naming file `png`.
    fn minted(store: &Sender<Task>, (doc, png): (DocID, Hash), n: u8) {
        let minting = Minting {
            print: Print::new([n; 32]),
            message: format!("Version {n}"),
            tree: holding(png),
            bump: Bump::Minor,
            seq: 1 + u64::from(n),
            next: 3,
        };
        ask(store, |reply| Task::Mint {
            reply,
            minting,
            doc,
        })
        .unwrap()
        .unwrap();
    }

    /// One pass of `mirror` over `commands`, pulling from `cursor`.
    fn passed(
        mirror: &Mirror,
        commands: &[Command],
        cursor: &mut u64,
    ) -> Result<()> {
        let commands = commands.iter().cloned().collect();
        mirror
            .pass(&commands, cursor, &mut Pace::default())
            .map(drop)
    }

    /// A server in `dir` whose agent answers with `answerer`, drawing each
    /// formula as its LaTeX: the server, and its base URL.
    fn agent(dir: &Path, answerer: Answerer) -> (Arc<Service>, Address) {
        let draw = |tex: &str, _: bool| {
            Some(Formula {
                svg: tex.as_bytes().to_vec(),
                height: Sp(5),
                width: Sp(9),
                depth: Sp(1),
            })
        };
        let agent = Agent {
            budget: BUDGET,
            models: Models::all("model"),
            daily: None,
            answerer,
        };
        let service = Service::open(&dir.join("server"))
            .unwrap()
            .answering(agent)
            .drawing(Arc::new(draw));
        serving(service)
    }

    /// An agent answering `markdown` at once, labelled as asked.
    fn answering(markdown: &'static str) -> Answerer {
        Arc::new(move |_: &Prompt, _: &AtomicBool| {
            Ok(Completion {
                cut: false,
                markdown: markdown.into(),
                model: "model".into(),
                tokens: 0,
            })
        })
    }

    /// A new session in `store`, its one turn open: the session, and what
    /// it holds.
    fn opened(store: &Sender<Task>) -> (DocID, Doc) {
        let doc = fresh();
        let width = Sp(1 << 24);
        let live = session::new(width);
        store
            .send(Task::Create {
                meta: Meta::new("Session".into(), Stamp(1)),
                tree: live.tree(),
                next: live.next(),
                doc,
            })
            .unwrap();
        (doc, live)
    }

    /// Cuts the turn of session `doc`, held in `store` as `live`, at height
    /// `y` with `params`, journaled as record `seq` and checkpointed: the
    /// version.
    fn recut(
        store: &Sender<Task>,
        doc: DocID,
        live: &mut Doc,
        y: i64,
        params: Params,
        seq: u64,
    ) -> Hash {
        let line =
            [(0, y), (1 << 24, y)].map(|(x, y)| geom::Point::new(Sp(x), Sp(y)));
        let edit = session::cutoff(live, GlyphID(1), &line, params).unwrap();
        live.apply(&edit).unwrap();
        store
            .send(Task::Journal { edit, doc, seq })
            .unwrap();
        let (tree, next) = (live.tree(), live.next());
        ask(store, |reply| Task::Stamp {
            reply,
            tree,
            next,
            seq,
            doc,
        })
        .unwrap()
        .unwrap()
    }

    /// Sends the question above the cut of session `doc`, held in `store`
    /// as `live`, from `version`, journaled as record `seq`: the question.
    fn sent(
        store: &Sender<Task>,
        doc: DocID,
        live: &mut Doc,
        version: Hash,
        seq: u64,
    ) -> Asked {
        let (asked, edit) = session::send(live, doc, version, seq).unwrap();
        live.apply(&edit).unwrap();
        store
            .send(Task::Journal { edit, doc, seq })
            .unwrap();
        asked
    }

    /// Passes of `mirror`, the first over `commands`, until it reports an
    /// answer or a while passes: the answer reported, if any.
    fn reported(
        mirror: &Mirror,
        commands: &[Command],
        answers: &Receiver<Report>,
    ) -> Option<(Asked, JobState)> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut cursor = 0;
        passed(mirror, commands, &mut cursor).unwrap();
        loop {
            let reported = answers
                .try_iter()
                .find_map(|report| match report {
                    Report::Answered(asked, state) => Some((asked, state)),
                    _ => None,
                });
            if reported.is_some() || Instant::now() > deadline {
                return reported;
            }
            thread::sleep(Duration::from_millis(20));
            passed(mirror, &[], &mut cursor).unwrap();
        }
    }

    /// What the store would push of `doc`.
    fn outbox(store: &Sender<Task>, doc: DocID) -> Option<Outbox> {
        ask(store, |reply| Task::Outbox { reply, doc })
            .unwrap()
            .flatten()
    }

    /// The head the server `service` holds of `doc`, if any.
    fn held(service: &Arc<Service>, doc: DocID) -> Option<Hash> {
        let request = Request::Feed {
            since: 0,
            wait: false,
        };
        let Response::Feed { items, .. } = service.handle(request) else {
            panic!("a feed");
        };
        items
            .into_iter()
            .rev()
            .find_map(|item| match item {
                Item::Head { doc: of, head } if of == doc => Some(head),
                _ => None,
            })
    }

    /// A server that says hello once and is then gone; its address.
    fn fleeting() -> Address {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            drop(listener);
            let hello = Response::Hello(Hello::ours(DeviceID::new([9; 16])));
            answer(&stream, &seal(&Message::Response(hello)));
        });
        plain(address)
    }

    /// A server that says hello, then refuses all else asked of it, worth
    /// asking `again` then; its address.
    fn refusing(again: Again) -> Address {
        greeting(Response::refused(again, "Busy."))
    }

    /// A server that says hello, then answers all else asked of it with
    /// `then`; its address.
    fn greeting(then: Response) -> Address {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            listener
                .incoming()
                .map_while(Result::ok)
                .zip(0..)
                .for_each(|(stream, n)| {
                    let response = match n {
                        0 => {
                            Response::Hello(Hello::ours(DeviceID::new([9; 16])))
                        },
                        _ => then.clone(),
                    };
                    answer(&stream, &seal(&Message::Response(response)));
                });
        });
        plain(address)
    }

    /// A server speaking only protocol 2, which says hello and refuses all
    /// else asked of it: its address, and how many requests but hellos
    /// reached it.
    fn elder() -> (Address, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let asked = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&asked);
        thread::spawn(move || {
            listener
                .incoming()
                .map_while(Result::ok)
                .for_each(|stream| {
                    let ours = Hello::ours(DeviceID::new([9; 16]));
                    let response = match open::<Message>(&heard(&stream)) {
                        Ok(Message::Request(Request::Hello(_))) => {
                            let old = (2, 2);
                            Response::Hello(Hello {
                                protocol: old,
                                ..ours
                            })
                        },
                        _ => {
                            counted.fetch_add(1, Ordering::SeqCst);
                            Response::refused(Again::Never, "No.")
                        },
                    };
                    reply(&stream, &seal(&Message::Response(response)));
                });
        });
        (plain(address), asked)
    }

    /// A server that says hello to everything, speaking only a protocol
    /// no build speaks; its address.
    fn foreign() -> Address {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            listener
                .incoming()
                .map_while(Result::ok)
                .for_each(|stream| {
                    let ours = Hello::ours(DeviceID::new([9; 16]));
                    let theirs = Hello {
                        protocol: (99, 99),
                        ..ours
                    };
                    let hello = Response::Hello(theirs);
                    answer(&stream, &seal(&Message::Response(hello)));
                });
        });
        plain(address)
    }

    /// Reads one request from `stream`, then answers it with `body` and
    /// closes the connection.
    fn answer(stream: &TcpStream, body: &[u8]) {
        heard(stream);
        reply(stream, body);
    }

    /// The body of the request on `stream`.
    fn heard(stream: &TcpStream) -> Vec<u8> {
        let mut reader = BufReader::new(stream);
        let length = iter::from_fn(|| {
            let mut line = String::new();
            reader.read_line(&mut line).ok()?;
            (!line.trim().is_empty()).then_some(line)
        })
        .filter_map(|line| {
            let line = line.to_ascii_lowercase();
            line.strip_prefix("content-length:")?
                .trim()
                .parse()
                .ok()
        })
        .last()
        .unwrap_or(0);
        let mut request = vec![0; length];
        reader
            .read_exact(&mut request)
            .unwrap();
        request
    }

    /// Answers on `stream` with `body`, then closes it.
    fn reply(mut stream: &TcpStream, body: &[u8]) {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n",
            body.len()
        );
        stream
            .write_all(head.as_bytes())
            .unwrap();
        stream.write_all(body).unwrap();
    }

    #[test]
    fn only_a_server_out_of_room_ends_a_pass_by_failing() {
        let [failing, full] = [500, FULL].map(|code| Failing(code).into());
        assert!(
            !fatal(&failing) && passing(&failing),
            "the rest go on"
        );
        assert!(fatal(&full), "nothing else would fit");
        let later: Error = Refused {
            again: Again::Later,
            why: "Busy.".into(),
        }
        .into();
        assert!(!fatal(&later) && passing(&later));
    }

    #[test]
    fn a_recut_question_waits_for_its_version_and_is_answered_as_sent() {
        let dir = scratch("recut");
        let (service, base) = agent(&dir, answering("Yes."));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, mut live) = opened(&tasks);
        let first = Params {
            effort: Effort::Low,
            tier: Tier::Fast,
        };
        let v1 = recut(&tasks, doc, &mut live, 100, first, 1);
        let quiet = mirrored(&base, &tasks, device);
        let mut cursor = 0;
        passed(&quiet, &[Command::Push(doc)], &mut cursor).unwrap();
        assert_eq!(
            held(&service, doc),
            Some(v1),
            "the first cut backed up"
        );
        let second = Params {
            effort: Effort::High,
            tier: Tier::Strongest,
        };
        let v2 = recut(&tasks, doc, &mut live, 200, second, 2);
        let asked = sent(&tasks, doc, &mut live, v2, 3);
        let (reports, answers) = channel();
        let mirror =
            Mirror::new(Remote::new(&base), tasks.clone(), reports, device);
        passed(&mirror, &[], &mut cursor).unwrap();
        let early: Vec<Report> = answers
            .try_iter()
            .filter(|report| {
                !matches!(report, Report::Synced(..) | Report::Link(_))
            })
            .collect();
        let waits = |report: &Report| match report {
            Report::Backing(at, waits) => *at == asked && *waits,
            _ => false,
        };
        assert!(
            matches!(&early[..], [report] if waits(report)),
            "nothing asked from the first cut's version: {}",
            early.len()
        );
        assert_eq!(
            held(&service, doc),
            Some(v2),
            "pushed as it waits"
        );
        let job = service.handle(Request::Job(asked.ticket));
        assert_eq!(
            job,
            Response::refused(Again::Never, "No such job.")
        );
        let answered = reported(&mirror, &[], &answers);
        let Some((_, JobState::Done(answer))) = answered else {
            panic!("an answer: {answered:?}");
        };
        assert_eq!(
            answer.label, "strongest · high",
            "the answer is to the question the turn shows"
        );
        drop((quiet, mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_question_is_asked_whatever_history_the_device_keeps() {
        let dir = scratch("swept");
        let (_service, base) = agent(&dir, answering("Yes."));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, mut live) = opened(&tasks);
        let params = Params::default();
        let head = recut(&tasks, doc, &mut live, 100, params, 1);
        let asked = sent(&tasks, doc, &mut live, head, 2);
        let stamp = |seq| {
            let (tree, next) = (live.tree(), live.next());
            ask(&tasks, |reply| Task::Stamp {
                reply,
                tree,
                next,
                seq,
                doc,
            })
            .unwrap()
            .unwrap()
        };
        let between = stamp(2);
        stamp(2);
        let name = between.to_string();
        let objects = dir.join("device").join("objects");
        fs::remove_file(
            objects
                .join(&name[..2])
                .join(&name),
        )
        .unwrap();
        let (reports, answers) = channel();
        let mirror =
            Mirror::new(Remote::new(&base), tasks.clone(), reports, device);
        let answered = reported(&mirror, &[Command::Push(doc)], &answers);
        let Some((found, JobState::Done(_))) = answered else {
            panic!("answered, a checkpoint between swept: {answered:?}");
        };
        assert_eq!(found, asked);
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_answer_whose_figures_cannot_be_fetched_waits() {
        let dir = scratch("figureless");
        let (service, base) = agent(&dir, answering("It is $x$."));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, mut live) = opened(&tasks);
        let params = Params::default();
        let head = recut(&tasks, doc, &mut live, 100, params, 1);
        let asked = sent(&tasks, doc, &mut live, head, 2);
        let (reports, answers) = channel();
        let mirror =
            Mirror::new(Remote::new(&base), tasks.clone(), reports, device);
        let mut cursor = 0;
        passed(&mirror, &[Command::Push(doc)], &mut cursor).unwrap();
        let job = || service.handle(Request::Job(asked.ticket));
        let deadline = Instant::now() + Duration::from_secs(10);
        let answer = loop {
            if let Response::Job(JobState::Done(answer)) = job() {
                break answer;
            }
            assert!(Instant::now() < deadline, "never done");
            thread::sleep(Duration::from_millis(20));
        };
        let objects = dir.join("server").join("objects");
        answer
            .reply
            .blocks
            .iter()
            .flat_map(Block::figures)
            .for_each(|figure| {
                let name = figure.to_string();
                fs::remove_file(
                    objects
                        .join(&name[..2])
                        .join(&name),
                )
                .unwrap();
            });
        let _ = answers.try_iter().count();
        passed(&mirror, &[], &mut cursor).unwrap();
        let told = answers
            .try_iter()
            .any(|report| matches!(report, Report::Answered(..)));
        assert!(
            !told,
            "neither failed nor answered without its figures"
        );
        assert!(matches!(job(), Response::Job(JobState::Done(_))));
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_deleted_sessions_running_question_is_taken_back() {
        let dir = scratch("abandon");
        let answerer: Answerer = Arc::new(|_: &Prompt, stop: &AtomicBool| {
            let until = Instant::now() + Duration::from_secs(20);
            while !stop.load(Ordering::Relaxed) && Instant::now() < until {
                thread::sleep(Duration::from_millis(5));
            }
            Ok(Completion {
                cut: false,
                markdown: "Paid for, unread.".into(),
                model: "model".into(),
                tokens: 0,
            })
        });
        let (service, base) = agent(&dir, answerer);
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, mut live) = opened(&tasks);
        let params = Params::default();
        let head = recut(&tasks, doc, &mut live, 100, params, 1);
        let asked = sent(&tasks, doc, &mut live, head, 2);
        let (reports, answers) = channel();
        let mirror =
            Mirror::new(Remote::new(&base), tasks.clone(), reports, device);
        let mut cursor = 0;
        passed(&mirror, &[Command::Push(doc)], &mut cursor).unwrap();
        let job = || service.handle(Request::Job(asked.ticket));
        assert_eq!(
            job(),
            Response::Job(JobState::Running),
            "pushed, then asked, in one pass"
        );
        tasks
            .send(Task::Delete { doc })
            .unwrap();
        passed(&mirror, &[Command::Delete(doc)], &mut cursor).unwrap();
        assert_eq!(
            job(),
            Response::Job(JobState::Cancelled),
            "taken back"
        );
        passed(&mirror, &[], &mut cursor).unwrap();
        let told = answers
            .try_iter()
            .any(|report| matches!(report, Report::Answered(..)));
        assert!(
            !told,
            "nothing reported of a session that is gone"
        );
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_question_restored_on_another_device_is_left_to_its_sender() {
        let dir = scratch("restored");
        let (_service, base) = agent(&dir, answering("Yes."));
        let (one, first, keeper) = kept(&dir.join("one"));
        let (doc, mut live) = opened(&one);
        let params = Params::default();
        let head = recut(&one, doc, &mut live, 100, params, 1);
        let asked = sent(&one, doc, &mut live, head, 2);
        let (tree, next) = (live.tree(), live.next());
        ask(&one, |reply| Task::Stamp {
            reply,
            tree,
            next,
            seq: 2,
            doc,
        })
        .unwrap()
        .unwrap();
        let mut cursor = 0;
        let pushing = mirrored(&base, &one, first);
        passed(&pushing, &[Command::Push(doc)], &mut cursor).unwrap();
        let (two, second, other) = kept(&dir.join("two"));
        let (reports, answers) = channel();
        let mirror =
            Mirror::new(Remote::new(&base), two.clone(), reports, second);
        let mut pulled = 0;
        passed(&mirror, &[Command::Pull], &mut pulled).unwrap();
        passed(&mirror, &[], &mut pulled).unwrap();
        assert!(
            load(&two, doc)
                .doc
                .turn(asked.turn)
                .is_some(),
            "restored"
        );
        let listed = ask(&two, Task::Questions)
            .unwrap()
            .unwrap();
        assert!(
            listed.asking.is_empty(),
            "not its question to ask"
        );
        let told = answers
            .try_iter()
            .any(|report| matches!(report, Report::Answered(..)));
        assert!(!told, "nor to seal");
        let (reports, answers) = channel();
        let sender =
            Mirror::new(Remote::new(&base), one.clone(), reports, first);
        let answered = reported(&sender, &[], &answers);
        assert!(
            matches!(answered, Some((at, JobState::Done(_))) if at == asked),
            "its sender's: {answered:?}"
        );
        drop((pushing, mirror, sender, one, two));
        keeper.join().unwrap();
        other.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unreadable_question_lists_stop_no_pass_and_keep_no_deleted_note() {
        let dir = scratch("unlisted");
        let (service, base) = served(&dir);
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, _) = opened(&tasks);
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, &[Command::Push(doc)], &mut 0).unwrap();
        assert!(held(&service, doc).is_some(), "backed up");
        fs::write(dir.join("device/asking"), [0xff, 0xfe]).unwrap();
        tasks
            .send(Task::Delete { doc })
            .unwrap();
        let listed = ask(&tasks, Task::Questions).unwrap();
        assert_eq!(listed, None, "the lists cannot be read");
        let folder = dir
            .join("device/docs")
            .join(doc.to_string());
        assert!(!folder.exists(), "the note is gone all the same");
        let gone = [Command::Delete(doc)];
        passed(&mirror, &gone, &mut 0).expect("the pass goes on");
        let request = Request::Feed {
            since: 0,
            wait: false,
        };
        let Response::Feed { items, .. } = service.handle(request) else {
            panic!("a feed");
        };
        assert_eq!(
            items.last(),
            Some(&Item::Deleted(doc)),
            "and on the server"
        );
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_question_is_asked_at_once_then_by_how_the_server_answers() {
        let (one, two) = (Hash::of(b"one"), Hash::of(b"two"));
        let (asking, back) = ((one, false), (one, true));
        let start = Instant::now();
        let mut pace = Pace::default();
        let both = BTreeSet::from([asking, (two, false)]);
        assert_eq!(
            pace.next(&BTreeSet::new(), start),
            POLL,
            "nothing due"
        );
        assert_eq!(
            pace.next(&both, start),
            Duration::ZERO,
            "new, at once"
        );
        assert_eq!(pace.take(&both, start), both);
        pace.asked(asking, start, false);
        assert_eq!(
            pace.next(&BTreeSet::from([asking]), start),
            ASKING
        );
        let soon = start + Duration::from_secs(1);
        let only = BTreeSet::from([asking]);
        assert!(
            pace.take(&only, soon).is_empty(),
            "not again so soon"
        );
        let gaps: Vec<Duration> = (0..12)
            .scan(start + ASKING, |at, _| {
                pace.asked(asking, *at, false);
                let gap = pace.next(&only, *at);
                *at += gap;
                Some(gap)
            })
            .collect();
        assert!(
            gaps.windows(2)
                .all(|pair| pair[0] <= pair[1]),
            "{gaps:?}"
        );
        assert_eq!(
            gaps.last(),
            Some(&WAITING),
            "a minute at the most"
        );
        let later = start + Duration::from_secs(600);
        pace.asked(asking, later, true);
        assert_eq!(
            pace.next(&only, later),
            ASKING,
            "while it is worked on"
        );
        let taking = BTreeSet::from([back]);
        let a_second = later + Duration::from_secs(1);
        assert_eq!(
            pace.take(&taking, a_second),
            taking,
            "taken back at once"
        );
        pace.asked(back, a_second, false);
        let listed = BTreeSet::from([asking, back]);
        let next = pace.next(&listed, a_second);
        assert_eq!(
            next,
            Duration::ZERO,
            "its asking forgotten, so new"
        );
    }

    #[test]
    fn a_failing_link_is_tried_again_within_a_minute_while_questions_wait() {
        let long = Duration::from_secs(15 * 60);
        assert_eq!(wait(true, long, true, ASKING), WAITING);
        assert!(WAITING <= Duration::from_secs(60));
        assert_eq!(
            wait(true, long, false, POLL),
            long,
            "nothing waits"
        );
        assert_eq!(wait(false, long, true, ASKING), ASKING);
        assert_eq!(wait(false, RETRY, false, POLL), POLL);
    }

    #[test]
    fn a_search_of_content_reports_what_the_server_found() {
        let dir = scratch("searched");
        let (_service, base) = served(&dir);
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (reports, heard) = channel();
        let mirror =
            Mirror::new(Remote::new(&base), tasks.clone(), reports, device);
        let search = Request::Search("outer measure".into());
        let found = Remote::new(&base).answer(search);
        assert_eq!(found, Ok(Response::Hits(Vec::new())));
        passed(&mirror, &[], &mut 0).unwrap();
        let synced = heard
            .try_iter()
            .any(|report| match report {
                Report::Synced(_, version) => {
                    version == env!("CARGO_PKG_VERSION")
                },
                _ => false,
            });
        assert!(
            synced,
            "a pass done says so, and the server's version"
        );
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_server_this_build_cannot_talk_to_shows_the_link_down() {
        let dir = scratch("foreign");
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (reports, heard) = channel();
        let remote = Remote::new(&foreign());
        let mirror = Mirror::new(remote, tasks.clone(), reports, device);
        let commands = mirror.spawn(Vec::new(), 0);
        let link = heard
            .recv_timeout(Duration::from_secs(10))
            .ok();
        assert!(
            matches!(link, Some(Report::Link(Reach::Unheard(_)))),
            "cannot be talked to"
        );
        drop((commands, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_query_is_answered_by_the_server_paired_with_apart_from_backing_up() {
        let dir = scratch("query");
        let (_service, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (reports, heard) = channel();
        let mut ports = Ports::new(channel().0, tasks.clone(), channel().0)
            .reporting(reports, device);
        let search = Query::Search("outer".into());
        let answer = || {
            iter::from_fn(|| {
                heard
                    .recv_timeout(Duration::from_secs(10))
                    .ok()
            })
            .find_map(|report| match report {
                Report::Queried(query, answer, _) => Some((query, answer)),
                _ => None,
            })
        };
        ports.query(search.clone());
        let unpaired = (search.clone(), Err(NOT_PAIRED.to_owned()));
        assert_eq!(answer(), Some(unpaired), "nowhere to ask");
        let bond = Bond {
            pin: None,
            token: Some("token".into()),
            address: base,
        };
        ports.connect(&bond, Vec::new());
        ports.query(search.clone());
        let found = (search, Ok(Response::Hits(Vec::new())));
        assert_eq!(
            answer(),
            Some(found),
            "asked of the server paired with"
        );
        drop((ports, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_request_newer_than_the_server_speaks_is_never_sent() {
        let (address, asked) = elder();
        let device = DeviceID::new([4; 16]);
        let key = Arc::new(Mutex::new(Some(Hash::of(b"certificate"))));
        let remote = Remote::keyed(&address, key);
        let paired = pair(&remote, device, "KQMXABCD");
        assert_eq!(paired, Err(ELDER.to_owned()), "told why, at once");
        let found = query(&remote, device, Request::Search("x".into()));
        assert_eq!(
            found,
            Err("No.".to_owned()),
            "an older one is sent"
        );
        assert_eq!(
            asked.load(Ordering::SeqCst),
            1,
            "the search alone"
        );
    }

    #[test]
    fn a_feed_read_under_an_older_protocol_is_read_again() {
        let dir = scratch("reread");
        let (_service, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, _) = written(&tasks, "Again", letter(1));
        let mirror = mirrored(&base, &tasks, device);
        let mut cursor = 0;
        passed(&mirror, &[Command::Push(doc)], &mut cursor).unwrap();
        let end = cursor;
        assert!(end > 0, "a push reads the feed up to its end");
        let elder = PROTOCOL.1 - 1;
        tasks
            .send(Task::Pulled(end, elder))
            .unwrap();
        let read = |under: u16| {
            let mirror = Mirror {
                read: Cell::new(under),
                ..mirrored(&base, &tasks, device)
            };
            passed(&mirror, &[Command::Pull], &mut end.clone()).unwrap();
            let (resumed, _) = ask(&tasks, Task::Resume)
                .unwrap()
                .unwrap();
            resumed
        };
        assert_eq!(
            read(PROTOCOL.1),
            (end, elder),
            "read on, to nothing"
        );
        let again = (end, PROTOCOL.1);
        assert_eq!(read(elder), again, "read again from the start");
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pairing_keeps_the_certificate_it_was_shown() {
        let dir = scratch("pairkey");
        let (service, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (reports, heard) = channel();
        let ports = Ports::new(channel().0, tasks.clone(), channel().0)
            .reporting(reports, device);
        let code = code(&dir.join("server")).unwrap();
        ports.query(Query::Pair(base, code));
        let paired = iter::from_fn(|| {
            heard
                .recv_timeout(Duration::from_secs(10))
                .ok()
        })
        .find_map(|report| match report {
            Report::Queried(_, Ok(Response::Grant { .. }), key) => Some(key),
            _ => None,
        });
        assert_eq!(
            paired,
            Some(Some(service.key())),
            "the server's own"
        );
        drop((ports, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    /// Copies directory `from`, and all in it, to `to`.
    fn copied(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        fs::read_dir(from)
            .unwrap()
            .map(Result::unwrap)
            .for_each(|entry| {
                let into = to.join(entry.file_name());
                match entry.path().is_dir() {
                    true => copied(&entry.path(), &into),
                    false => drop(fs::copy(entry.path(), into).unwrap()),
                }
            });
    }

    #[test]
    fn a_server_restored_from_a_backup_takes_all_it_lost_again() {
        let dir = scratch("setback");
        let (_first, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (old, png) = written(&tasks, "Old", letter(1));
        let mut mirror = mirrored(&base, &tasks, device);
        let mut cursor = 0;
        passed(&mirror, &[Command::Push(old)], &mut cursor).unwrap();
        copied(&dir.join("server"), &dir.join("backup"));
        let (new, _) = written(&tasks, "New", letter(2));
        (2..5).for_each(|seq| {
            draw(&tasks, old, (seq, png));
            let pushes = [Command::Push(old), Command::Push(new)];
            passed(&mirror, &pushes, &mut cursor).unwrap();
        });
        fs::remove_file(dir.join("backup/LOCK")).unwrap();
        let (second, base) = served(&dir.join("backup"));
        assert!(
            held(&second, new).is_none(),
            "written since the backup"
        );
        mirror = mirrored(&base, &tasks, device);
        passed(&mirror, &[Command::Pull], &mut cursor).unwrap();
        [old, new]
            .into_iter()
            .for_each(|doc| {
                assert!(outbox(&tasks, doc).is_none(), "nothing waits");
                assert!(held(&second, doc).is_some());
            });
        let before = held(&second, old);
        draw(&tasks, old, (5, png));
        passed(&mirror, &[Command::Push(old)], &mut cursor).unwrap();
        assert_ne!(
            held(&second, old),
            before,
            "and what is new after"
        );
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_note_the_server_cannot_take_for_now_waits_alone() {
        let dir = scratch("stuck");
        let (service, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (sick, _) = written(&tasks, "Sick", letter(1));
        let head = outbox(&tasks, sick)
            .unwrap()
            .head
            .to_string();
        let shares = |doc: DocID| {
            let needs = outbox(&tasks, doc).unwrap().hashes;
            needs
                .iter()
                .any(|hash| hash.to_string()[..2] == head[..2])
        };
        let well = (2..)
            .map(|pages| written(&tasks, "Well", letter(pages)).0)
            .find(|doc| !shares(*doc))
            .unwrap();
        let blocked = dir
            .join("server/objects")
            .join(&head[..2]);
        let mode = |m| fs::set_permissions(&blocked, Permissions::from_mode(m));
        fs::create_dir_all(&blocked).unwrap();
        mode(0o500).unwrap();
        let (reports, heard) = channel();
        let remote = Remote::new(&base);
        let mirror = Mirror::new(remote, tasks.clone(), reports, device);
        let pushes = [sick, well]
            .map(Command::Push)
            .into();
        let pace = &mut Pace::default();
        let left = mirror
            .pass(&pushes, &mut 0, pace)
            .unwrap();
        assert!(
            held(&service, well).is_some(),
            "the other is backed up"
        );
        assert_eq!(
            left.commands,
            [Command::Push(sick)].into(),
            "kept"
        );
        let told = |report: &Report| match report {
            Report::Stuck(doc, why) => Some((*doc, why.clone())),
            Report::Synced(..) => panic!("not all is synced"),
            _ => None,
        };
        let stuck = heard
            .try_iter()
            .find_map(|report| told(&report));
        let why = "The server failed (500).".to_owned();
        assert_eq!(stuck, Some((Some(sick), why)));
        mode(0o700).unwrap();
        let left = mirror
            .pass(&left.commands, &mut 0, pace)
            .unwrap();
        assert!(left.commands.is_empty());
        assert!(held(&service, sick).is_some(), "once it can");
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_server_that_does_not_know_the_code_is_never_paired_with() {
        let dir = scratch("impostor");
        let service = Service::open(&dir.join("server")).unwrap();
        let (service, base) = listening(service);
        let device = DeviceID::new([4; 16]);
        let remote = Remote::new(&base);
        assert!(
            pair(&remote, device, "KQMXABCD").is_err(),
            "no code yet"
        );
        let elsewhere = Hash::of(b"the certificate of a machine between");
        let code = code(&dir.join("server")).unwrap();
        let relayed = Request::Pair {
            proof: Secret::new(&code, elsewhere).asks(device),
            device,
        };
        let refused = remote.answer(relayed);
        assert_eq!(refused, Err("That is not the code.".to_owned()));
        let key = Arc::new(Mutex::new(Some(elsewhere)));
        let granting = greeting(Response::Grant {
            token: "token".into(),
            proof: elsewhere,
        });
        let paired = pair(&Remote::keyed(&granting, key), device, &code);
        assert_eq!(paired, Err(IMPOSTOR.to_owned()));
        drop(service);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_server_refusing_the_device_says_so() {
        let dir = scratch("unpaired");
        let service = Service::open(&dir.join("server")).unwrap();
        let (_service, base) = listening(service);
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (reports, heard) = channel();
        let remote = Remote::new(&base);
        let mirror = Mirror::new(remote, tasks.clone(), reports, device);
        let waiting = BTreeSet::from([Command::Pull]);
        (0..2).for_each(|_| {
            let failed = mirror.pass(&waiting, &mut 0, &mut Pace::default());
            mirror.fell(&failed.unwrap_err());
        });
        let links: Vec<Reach> = heard
            .try_iter()
            .filter_map(|report| match report {
                Report::Link(reach) => Some(reach),
                _ => None,
            })
            .collect();
        let refused = Reach::Refused(NOT_PAIRED.into());
        assert_eq!(links, [Reach::Up, refused], "and not up again");
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_link_is_up_from_the_hello_not_from_the_whole_pass() {
        let dir = scratch("hello");
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (reports, heard) = channel();
        let remote = Remote::new(&fleeting());
        let mirror = Mirror::new(remote, tasks.clone(), reports, device);
        let waiting = BTreeSet::from([Command::Pull]);
        let failed = mirror.pass(&waiting, &mut 0, &mut Pace::default());
        mirror.fell(&failed.unwrap_err());
        let links: Vec<Reach> = heard
            .try_iter()
            .filter_map(|report| match report {
                Report::Link(reach) => Some(reach),
                _ => None,
            })
            .collect();
        assert_eq!(links, [Reach::Up, Reach::Down]);
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_device_is_backed_up_once_paired_by_the_code_its_server_gave() {
        let dir = scratch("paired");
        let service = Service::open(&dir.join("server")).unwrap();
        let (service, base) = listening(service);
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let unpaired = mirrored(&base, &tasks, device);
        let refused = passed(&unpaired, &[Command::Pull], &mut 0).unwrap_err();
        assert_eq!(
            again(&refused),
            Some(Again::Allowed),
            "not paired"
        );
        let code = code(&dir.join("server")).unwrap();
        let remote = Remote::new(&base);
        let wrong = pair(&remote, device, "AAAAAAAA").unwrap_err();
        assert_eq!(wrong, "That is not the code.");
        let paired = pair(&remote, device, &code);
        let Ok(Response::Grant { token, .. }) = paired else {
            panic!("a token: {paired:?}");
        };
        let (reports, _) = channel();
        let remote = Remote::new(&base).carrying(Some(token));
        let paired = Mirror::new(remote, tasks.clone(), reports, device);
        let (doc, _) = opened(&tasks);
        passed(&paired, &[Command::Push(doc)], &mut 0).unwrap();
        assert!(held(&service, doc).is_some(), "backed up");
        drop((unpaired, paired, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_question_fails_only_when_the_server_refuses_it_for_good() {
        let dir = scratch("refused");
        let (_service, base) = served(&dir);
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, mut live) = opened(&tasks);
        let head = recut(&tasks, doc, &mut live, 100, Params::default(), 1);
        let asked = sent(&tasks, doc, &mut live, head, 2);
        let (reports, answers) = channel();
        let mirror =
            Mirror::new(Remote::new(&base), tasks.clone(), reports, device);
        let answered = reported(&mirror, &[Command::Push(doc)], &answers);
        let failed = JobState::Failed("No model is set up.".into());
        assert_eq!(
            answered,
            Some((asked, failed)),
            "in the server's words"
        );
        let quiet = |when: Again| {
            let (reports, answers) = channel();
            let remote = Remote::new(&refusing(when));
            let mirror = Mirror::new(remote, tasks.clone(), reports, device);
            let passed = passed(&mirror, &[], &mut 0);
            let told = answers
                .try_iter()
                .any(|report| matches!(report, Report::Answered(..)));
            (
                passed
                    .err()
                    .as_ref()
                    .and_then(again),
                told,
            )
        };
        assert_eq!(quiet(Again::Later), (None, false), "it waits");
        let denied = quiet(Again::Allowed);
        assert_eq!(
            denied,
            (Some(Again::Allowed), false),
            "the pass ends"
        );
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_question_is_answered_through_the_server_its_figures_kept() {
        let dir = scratch("ask");
        let (_service, base) = agent(&dir, answering("It is $x$."));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, mut live) = opened(&tasks);
        let params = Params::default();
        let head = recut(&tasks, doc, &mut live, 100, params, 1);
        let asked = sent(&tasks, doc, &mut live, head, 2);
        let (reports, answers) = channel();
        let mirror =
            Mirror::new(Remote::new(&base), tasks.clone(), reports, device);
        let pushed = [Command::Push(doc)];
        let answered = reported(&mirror, &pushed, &answers);
        let Some((answered, JobState::Done(answer))) = answered else {
            panic!("an answer: {answered:?}");
        };
        assert_eq!(answered, asked);
        assert_eq!(answer.reply.source, "It is $x$.");
        let figures: Vec<Hash> = answer
            .reply
            .blocks
            .iter()
            .flat_map(Block::figures)
            .collect();
        assert_eq!(figures.len(), 1);
        let lacks = ask(&tasks, |reply| Task::Lacks {
            hashes: figures,
            reply,
        });
        assert_eq!(
            lacks.unwrap(),
            Some(Vec::new()),
            "its figure is kept"
        );
        let since = 0;
        let told = Remote::new(&base).answer(Request::Tiers { since });
        let Ok(Response::Tiers(tiers)) = told else {
            panic!("the tiers: {told:?}");
        };
        assert_eq!((since, tiers.len()), (0, 3));
        assert_eq!(tiers[2].tier, Tier::Strongest);
        assert_eq!(tiers[2].model, "model");
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    /// A server that cannot be reached fails every pass, and leaves the
    /// store open for the app's writing.
    #[test]
    fn an_unreachable_server_leaves_the_store_open() {
        let dir = scratch("unreachable");
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, _) = written(&tasks, "Note", b"png".to_vec());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let (reports, _reports) = channel();
        let remote = Remote::new(&plain(address));
        let commands = Mirror::new(remote, tasks.clone(), reports, device)
            .spawn(vec![Command::Push(doc)], 0);
        thread::sleep(Duration::from_secs(1));
        let loaded = ask(&tasks, |reply| Task::Load { reply, doc });
        assert!(
            matches!(loaded, Ok(Some(_))),
            "the store still answers the app"
        );
        drop((commands, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_push_lands_after_the_acknowledgement_of_one_before_was_lost() {
        let dir = scratch("lost");
        let (service, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, png) = written(&tasks, "Lost", letter(1));
        let sent = outbox(&tasks, doc).unwrap();
        sent.hashes
            .iter()
            .for_each(|&media| {
                let bytes = ask(&tasks, |reply| Task::Media { reply, media });
                let bytes = bytes.unwrap().unwrap();
                service
                    .put(media, bytes.as_ref())
                    .unwrap();
            });
        let head = sent.head;
        let commit = Request::Commit {
            base: None,
            head,
            doc,
        };
        assert!(matches!(
            service.handle(commit),
            Response::Ack { .. }
        ));
        draw(&tasks, doc, (2, png));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, &[Command::Push(doc)], &mut 0).unwrap();
        let left = outbox(&tasks, doc);
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(
            left, None,
            "every push after it conflicts, for good"
        );
    }

    #[test]
    fn backing_up_runs_only_while_paired_and_sends_the_deletes_left() {
        let dir = scratch("backup");
        let (_service, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, _) = written(&tasks, "Gone", letter(1));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, &[Command::Push(doc)], &mut 0).unwrap();
        tasks
            .send(Task::Delete { doc })
            .unwrap();
        let (reports, _heard) = channel();
        let mut backup = Backup::new(tasks.clone(), reports, device);
        let unpaired = Bond {
            pin: None,
            address: base.clone(),
            token: None,
        };
        backup.start(&unpaired, Vec::new());
        assert!(backup.commands.is_none(), "nothing runs unpaired");
        let paired = Bond {
            pin: None,
            token: Some("token".into()),
            ..unpaired
        };
        backup.start(&paired, Vec::new());
        let deadline = Instant::now() + Duration::from_secs(10);
        let left = iter::repeat_with(|| {
            thread::sleep(Duration::from_millis(20));
            let resume = ask(&tasks, Task::Resume).unwrap();
            resume.unwrap().1
        })
        .find(|left| left.is_empty() || Instant::now() > deadline);
        assert_eq!(
            left,
            Some(Vec::new()),
            "the server took the delete"
        );
        drop((backup, mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_a_sync_thread_replaced_does_reaches_neither_store_nor_app() {
        let dir = scratch("epoch");
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, png) = written(&tasks, "Epoch", letter(1));
        minted(&tasks, (doc, png), 1);
        tasks.send(Task::Epoch(1)).unwrap();
        let card = outbox(&tasks, doc).and_then(|o| o.card);
        let acked = |epoch| {
            let acked = Acked {
                card: card.clone().map(|(card, _)| card),
                mints: 1,
                ..Acked::default()
            };
            Task::Sync(epoch, Box::new(Task::Pushed { acked, doc }))
        };
        tasks.send(acked(0)).unwrap();
        let sent = |tasks: &Sender<Task>| outbox(tasks, doc).map(|o| o.sent);
        assert_eq!(
            sent(&tasks),
            Some(0),
            "the replaced thread's dropped"
        );
        let unanswered = ask(&tasks, |reply| {
            Task::Sync(0, Box::new(Task::Outbox { reply, doc }))
        });
        assert!(matches!(unanswered, Ok(None)), "nor answered");
        tasks.send(acked(1)).unwrap();
        assert_eq!(
            sent(&tasks),
            Some(1),
            "the current thread's taken"
        );
        let (reports, heard) = channel();
        let remote = Remote::new(&Address::parse("127.0.0.1:9").unwrap());
        let replaced = Mirror {
            current: Arc::new(AtomicU64::new(1)),
            ..Mirror::new(remote, tasks.clone(), reports, device)
        };
        replaced.tell(Report::Link(Reach::Up));
        assert!(heard.try_recv().is_err(), "the app told nothing");
        drop((replaced, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_server_is_trusted_by_the_certificate_it_showed_first() {
        let dir = scratch("pinned");
        let (service, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let bond = Bond {
            token: Some("token".into()),
            address: base.clone(),
            pin: None,
        };
        tasks
            .send(Task::Pair(bond.clone()))
            .unwrap();
        let (reports, _heard) = channel();
        let mut backup = Backup::new(tasks.clone(), reports, device);
        backup.start(&bond, Vec::new());
        let path = dir.join("device").join("bond");
        let deadline = Instant::now() + Duration::from_secs(10);
        let pinned = iter::repeat_with(|| {
            thread::sleep(Duration::from_millis(20));
            let text = fs::read_to_string(&path).unwrap_or_default();
            text.lines()
                .nth(2)
                .and_then(Hash::parse)
        })
        .find(|pin| pin.is_some() || Instant::now() > deadline);
        assert_eq!(
            pinned,
            Some(Some(service.key())),
            "the one it showed"
        );
        let other = Some(Hash::of(b"another certificate"));
        let stranger = Remote::keyed(&base, Arc::new(Mutex::new(other)));
        let refused = query(&stranger, device, Request::Search("x".into()));
        assert_eq!(
            refused,
            Err(UNTRUSTED.to_owned()),
            "another is not"
        );
        drop((backup, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_document_waits_to_be_sent_until_the_server_takes_it() {
        let dir = scratch("waiting");
        let (_service, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, _) = written(&tasks, "Waiting", letter(1));
        let waiting = || {
            ask(&tasks, Task::Waiting)
                .unwrap()
                .unwrap()
        };
        assert_eq!(waiting(), 1, "never sent");
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, &[Command::Push(doc)], &mut 0).unwrap();
        assert_eq!(waiting(), 0, "taken");
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_thread_run_again_starts_from_where_the_store_says() {
        let dir = scratch("resumed");
        let (tasks, device, keeper) = kept(&dir);
        let (doc, _) = written(&tasks, "Gone", letter(1));
        tasks
            .send(Task::Pulled(5, 2))
            .unwrap();
        tasks
            .send(Task::Delete { doc })
            .unwrap();
        let mirror = mirrored(
            &plain("127.0.0.1:9".parse().unwrap()),
            &tasks,
            device,
        );
        let from = mirror.resumed();
        let first = BTreeSet::from([Command::Delete(doc), Command::Pull]);
        assert_eq!(
            from,
            Some((5, first)),
            "the cursor and the deletes left"
        );
        assert_eq!(
            mirror.read.get(),
            2,
            "read under the protocol kept"
        );
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_acknowledgement_told_twice_skips_no_version() {
        let dir = scratch("twice");
        let (_service, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, png) = written(&tasks, "Twice", letter(1));
        minted(&tasks, (doc, png), 1);
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, &[Command::Push(doc)], &mut 0).unwrap();
        let acked = Acked {
            mints: 1,
            ..Acked::default()
        };
        tasks
            .send(Task::Pushed { acked, doc })
            .unwrap();
        minted(&tasks, (doc, png), 2);
        let left = outbox(&tasks, doc).expect("the second version");
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!((left.sent, left.mints.len()), (1, 1));
    }

    #[test]
    fn a_pass_that_loses_the_server_midway_is_tried_again() {
        let dir = scratch("cut");
        let (tasks, device, keeper) = kept(&dir);
        let (doc, _) = written(&tasks, "Cut", letter(1));
        let mirror = mirrored(&fleeting(), &tasks, device);
        let pushed = passed(&mirror, &[Command::Push(doc)], &mut 0);
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(
            pushed.is_err(),
            "the push is dropped, never tried again"
        );
    }

    #[test]
    fn a_file_the_device_cannot_stage_is_not_the_server_lost() {
        let dir = scratch("unstaged");
        let (_service, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, _) = written(&tasks, "Book", letter(2));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, &[Command::Push(doc)], &mut 0).unwrap();
        drop((mirror, tasks));
        keeper.join().unwrap();
        let (tasks, other, keeper) = kept(&dir.join("other"));
        let tmp = dir
            .join("other")
            .join("objects")
            .join("tmp");
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o555)).unwrap();
        let mirror = mirrored(&base, &tasks, other);
        let mut cursor = 0;
        let pulled = passed(&mirror, &[Command::Pull], &mut cursor);
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)).unwrap();
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(pulled.is_ok(), "{pulled:?}");
        assert_ne!(
            cursor, 0,
            "passed over, not fetched again every poll"
        );
    }

    #[test]
    fn a_server_lost_midway_through_a_pull_fails_the_pass() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let doc = DocID::new([7; 16]);
        let head = Hash::of(b"a head the server never sends");
        thread::spawn(move || {
            let ours = Hello::ours(DeviceID::new([9; 16]));
            let items = vec![Item::Head { doc, head }];
            let answers = [
                Response::Hello(ours),
                Response::Feed { items, next: 1 },
            ];
            listener
                .incoming()
                .map_while(Result::ok)
                .zip(answers)
                .for_each(|(stream, response)| {
                    answer(&stream, &seal(&Message::Response(response)));
                });
        });
        let dir = scratch("lostpull");
        let (tasks, device, keeper) = kept(&dir);
        let mirror = mirrored(&plain(address), &tasks, device);
        let mut cursor = 0;
        let pulled = passed(&mirror, &[Command::Pull], &mut cursor);
        drop((mirror, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(
            pulled.is_err(),
            "the pass went through: {pulled:?}"
        );
    }

    #[test]
    fn a_restore_fetches_a_book_once_whatever_its_versions() {
        let dir = scratch("book");
        let (_service, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let book = letter(3);
        let (doc, png) = written(&tasks, "Book", book.clone());
        (0..4u8).for_each(|n| {
            let minting = Minting {
                print: Print::new([n + 1; 32]),
                message: format!("Version {n}"),
                tree: holding(png),
                bump: Bump::Minor,
                seq: 2 + u64::from(n),
                next: 3,
            };
            ask(&tasks, |reply| Task::Mint {
                reply,
                minting,
                doc,
            })
            .unwrap()
            .unwrap();
        });
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, &[Command::Push(doc)], &mut 0).unwrap();
        assert_eq!(outbox(&tasks, doc), None, "backed up");
        drop((mirror, tasks));
        keeper.join().unwrap();
        let (tasks, other, keeper) = kept(&dir.join("other"));
        let (proxy, inbox) = channel();
        let copies = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&copies);
        let store = tasks.clone();
        let forward = thread::spawn(move || {
            inbox
                .iter()
                .for_each(|task: Task| {
                    let inner = match &task {
                        Task::Sync(_, inner) => inner.as_ref(),
                        task => task,
                    };
                    if let Task::Pull { pulled, .. } = inner {
                        let books =
                            pulled
                                .objects
                                .iter()
                                .filter(|(hash, kept)| {
                                    let staged =
                                        matches!(kept, Kept::Staged(_));
                                    *hash == Hash::of(&book) && staged
                                });
                        counted.fetch_add(books.count(), Ordering::Relaxed);
                    }
                    store.send(task).unwrap();
                })
        });
        let (reports, filed) = channel();
        let remote = Remote::new(&base);
        let mirror = Mirror::new(remote, proxy, reports, other);
        passed(&mirror, &[Command::Pull], &mut 0).unwrap();
        drop(mirror);
        forward.join().unwrap();
        drop(tasks);
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
        let restored = filed
            .try_iter()
            .find_map(|report| match report {
                Report::Filed(_, meta) => Some(meta),
                _ => None,
            });
        let Some(meta) = restored else {
            panic!("nothing restored");
        };
        assert_eq!((meta.mints.len(), meta.pages), (4, Some(3)));
        assert_eq!(
            copies.load(Ordering::Relaxed),
            1,
            "copies of the book fetched and held at once"
        );
    }

    #[test]
    fn a_note_deleted_offline_stays_deleted_after_a_restart() {
        let dir = scratch("back");
        let (_service, base) = served(&dir.join("server"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, png) = written(&tasks, "Diary", letter(1));
        let mirror = mirrored(&base, &tasks, device);
        let mut cursor = 0;
        let both = [Command::Push(doc), Command::Pull];
        passed(&mirror, &both, &mut cursor).unwrap();
        draw(&tasks, doc, (2, png));
        passed(&mirror, &[Command::Push(doc)], &mut cursor).unwrap();
        tasks
            .send(Task::Delete { doc })
            .unwrap();
        drop((mirror, tasks));
        keeper.join().unwrap();
        let store = Store::open(&dir.join("device")).unwrap();
        let docs: Vec<DocID> = store
            .catalog()
            .into_iter()
            .map(|(doc, _)| doc)
            .collect();
        let (device, (cursor, _)) = (store.device(), store.cursor());
        let deletes = store
            .pending()
            .into_iter()
            .map(Command::Delete);
        let pushes = docs.into_iter().map(Command::Push);
        let first: Vec<Command> = pushes.chain(deletes).collect();
        let (tasks, inbox) = channel();
        let keeper = thread::spawn(move || store.run(inbox));
        let (reports, filed) = channel();
        let remote = Remote::new(&base);
        let sync = Mirror::new(remote, tasks.clone(), reports, device)
            .spawn(first, cursor);
        let path = dir.join("device").join("cursor");
        let deadline = Instant::now() + Duration::from_secs(20);
        let pulled = || {
            let text = fs::read_to_string(&path).unwrap();
            text.lines()
                .next()
                .map(str::to_owned)
        };
        while pulled() == Some(cursor.to_string()) {
            assert!(Instant::now() < deadline, "no pull");
            thread::sleep(Duration::from_millis(20));
        }
        let back = filed
            .try_iter()
            .find_map(|report| match report {
                Report::Filed(_, meta) => Some(meta.title),
                _ => None,
            });
        drop((sync, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(back, None, "the deleted note came back");
    }

    #[test]
    fn a_new_server_takes_every_note_again() {
        let dir = scratch("moved");
        let (_old, first) = served(&dir.join("old"));
        let (new, second) = served(&dir.join("new"));
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let (doc, png) = written(&tasks, "Moved", letter(1));
        let old = mirrored(&first, &tasks, device);
        passed(&old, &[Command::Push(doc)], &mut 0).unwrap();
        draw(&tasks, doc, (2, png));
        let moved = mirrored(&second, &tasks, device);
        passed(&moved, &[Command::Push(doc)], &mut 0).unwrap();
        let head = held(&new, doc);
        drop((old, moved, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(
            head.is_some(),
            "the new server never gets the note"
        );
    }

    #[test]
    fn a_library_backs_up_and_restores_with_its_cards_and_versions() {
        let dir = env::temp_dir().join(format!("sync-push-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (service, base) = served(&dir.join("server"));
        let store = Store::open(&dir.join("device")).unwrap();
        let device = store.device();
        let (tasks, inbox) = channel();
        let keeper = thread::spawn(move || store.run(inbox));
        let doc = fresh();
        let meta = Meta {
            title: "Synced".into(),
            ext: Ext::default(),
            synced: None,
            root: Root::Canvas,
            links: Vec::new(),
            mints: Vec::new(),
            created: Stamp(1),
            opened: Stamp(1),
            hidden: false,
            locked: false,
            pages: None,
            last: None,
        };
        tasks
            .send(Task::Create {
                meta,
                tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
                next: 1,
                doc,
            })
            .unwrap();
        let png = ask(&tasks, |reply| Task::Put {
            bytes: letter(2),
            reply,
        })
        .unwrap()
        .unwrap();
        draw(&tasks, doc, (1, png));
        let (reports, _filed) = channel();
        let remote = Remote::new(&base);
        let mirror = Mirror::new(remote, tasks.clone(), reports, device);
        let sync = mirror.spawn(vec![Command::Push(doc)], 0);
        settled(&tasks, doc);
        assert!(
            service.get(png).is_ok(),
            "the file went with its tree"
        );
        draw(&tasks, doc, (2, png));
        let minting = Minting {
            print: Print::new([1; 32]),
            message: "First".into(),
            tree: holding(png),
            bump: Bump::Minor,
            next: 3,
            seq: 2,
        };
        let mints = ask(&tasks, |reply| Task::Mint {
            reply,
            minting,
            doc,
        })
        .unwrap()
        .unwrap();
        let title = Change::Title("Renamed".into());
        let changes = vec![title];
        tasks
            .send(Task::Entry { changes, doc })
            .unwrap();
        sync.send(Command::Push(doc))
            .unwrap();
        settled(&tasks, doc);
        let Response::Feed { items, .. } = service.handle(Request::Feed {
            since: 0,
            wait: false,
        }) else {
            panic!("a feed");
        };
        let heads: Vec<Hash> = items
            .iter()
            .filter_map(|item| match item {
                Item::Head { head, .. } => Some(*head),
                _ => None,
            })
            .collect();
        assert_eq!(
            heads.last(),
            Some(&mints[0].head),
            "one commit per push, the latest checkpoint: the version's"
        );
        assert_eq!(heads.len(), 2);
        let versions = Item::Mints {
            mints: mints.clone(),
            doc,
        };
        assert!(items.contains(&versions));
        let card = items
            .iter()
            .rev()
            .find_map(|item| match item {
                Item::Card { card, .. } => Some(card.title.clone()),
                _ => None,
            });
        assert_eq!(card.as_deref(), Some("Renamed"));
        let latest = ask(&tasks, |reply| Task::Outbox { reply, doc }).unwrap();
        assert_eq!(latest, Some(None), "nothing left to push");
        let tree = load(&tasks, doc).doc.tree();
        drop((sync, tasks));
        keeper.join().unwrap();

        let store = Store::open(&dir.join("other")).unwrap();
        let other = store.device();
        let (tasks, inbox) = channel();
        let keeper = thread::spawn(move || store.run(inbox));
        let (reports, filed) = channel();
        let remote = Remote::new(&base);
        let mirror = Mirror::new(remote, tasks.clone(), reports, other);
        let sync = mirror.spawn(Vec::new(), 0);
        let restored = iter::from_fn(|| {
            filed
                .recv_timeout(Duration::from_secs(20))
                .ok()
        })
        .find_map(|report| match report {
            Report::Filed(doc, meta) => Some((doc, meta)),
            _ => None,
        });
        let Some((restored, meta)) = restored else {
            panic!("nothing restored");
        };
        assert_eq!(restored, doc);
        assert_eq!(meta.title, "Renamed");
        assert_eq!(meta.mints, mints);
        assert_eq!(meta.pages, Some(2));
        assert_eq!(seal(&load(&tasks, doc).doc.tree()), seal(&tree));
        let lacks = ask(&tasks, |reply| Task::Lacks {
            hashes: vec![png, mints[0].head],
            reply,
        });
        assert_eq!(
            lacks.unwrap(),
            Some(Vec::new()),
            "files and versions"
        );
        let outbox = ask(&tasks, |reply| Task::Outbox { reply, doc });
        assert_eq!(
            outbox.unwrap(),
            Some(None),
            "nothing to push back"
        );
        drop((sync, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
