//! # Sync Module
//!
//! Backing the library up to the server and restoring it, on a thread of its
//! own. It works in passes, and the store alone says what one has to do: what
//! the server has yet to take ([`Owed`]), the documents wanted back and the
//! questions listed. The app only says when, and how much ([`Command`]). A
//! push offers the hashes of what the server may need for a document, sends
//! the objects it lacks, commits the latest checkpoint against the one the
//! server last acknowledged, sets the card's changed fields, and adds the
//! versions the server lacks, recording each acknowledgement so the next push
//! starts from there. A pull reads what changed on the server since the last,
//! document by document: it fetches the objects the device lacks, restores the
//! documents it lacks and takes the cards and versions of those it has, then
//! tells the app. What the server refuses is logged, and stays owed; nothing
//! on the device changes. A pass that cannot reach the server, or loses it
//! midway, is tried again whole, ever more slowly, until it can; between
//! passes, the thread pulls now and then.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashSet;
use std::fmt;
use std::fs::File;
use std::io;
use std::io::ErrorKind;
use std::io::Read;
use std::iter;
use std::mem;
use std::panic;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::time::Duration;
use std::time::Instant;

use anyhow::Context;
use anyhow::Error;
use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use stepanova_core::codec;
use stepanova_core::codec::open;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::Named;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::hash::NewsID;
use stepanova_core::meta::Card;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Sent;
use stepanova_core::objects::Objects;
use stepanova_core::objects::Stage;
use stepanova_core::objects::Staged;
use stepanova_core::session::Answer;
use stepanova_core::session::Asked;
use stepanova_core::version::Head;
use stepanova_core::version::Line;
use stepanova_core::version::Mint;
use stepanova_core::wire::Again;
use stepanova_core::wire::ERASES;
use stepanova_core::wire::Hello;
use stepanova_core::wire::Item;
use stepanova_core::wire::Items;
use stepanova_core::wire::JobState;
use stepanova_core::wire::PROTOCOL;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;
use stepanova_pdf::book::Bytes;
use thiserror::Error;

use crate::import::Facts;
use crate::library::content::Sought;
use crate::os::clock::stamp;
use crate::os::deep::deep;
use crate::os::log::say;
use crate::os::map::map;
use crate::os::net::FULL;
use crate::os::net::Failing;
use crate::os::net::Key;
use crate::os::net::PARTED;
use crate::os::net::Refused;
use crate::os::net::Remote;
use crate::os::net::Stream;
use crate::os::net::UNTRUSTED;
use crate::os::net::again;
use crate::os::net::lost;
use crate::os::net::told;
use crate::ports::News;
use crate::ports::Reach;
use crate::ports::Report;
use crate::store::away::Distant;
use crate::store::away::Wanted;
use crate::store::backup::Acked;
use crate::store::backup::Bond;
use crate::store::backup::Kept;
use crate::store::backup::Outbox;
use crate::store::backup::Owed;
use crate::store::backup::Pulled;
use crate::store::backup::Trail;
use crate::store::docs;
use crate::store::docs::Gone;
use crate::store::docs::Store;
use crate::store::docs::Task;
use crate::store::elsewhere::Fate;
use crate::store::entries::Draft;
use crate::store::entries::Names;
use crate::store::entries::Theirs;
use crate::store::history::Parcel;
use crate::store::history::Past;

/* CONSTANTS */

/// Why what this build cannot decode, whose bytes were as named, is left.
const NEWER: &str = "A newer version of the app wrote it.";
/// Why a server this build cannot talk to, or not of that, is not asked.
const OLDER: &str = "The server needs a newer Stepanova.";
/// Why what the store has no room for, or cannot write, is not had.
pub(crate) const UNKEPT: &str = "The tablet could not store it.";
/// Why a document the store cannot read whole is not backed up.
const UNREAD: &str = "The tablet cannot read all of it.";
/// Why a document is not backed up that others keep changing meanwhile.
const UNSETTLED: &str = "It is being changed elsewhere.";
/// How many versions of a document or its entry are sent in a row at most:
/// the one sent before, what changed since, that again if the server was at
/// another's, and some more if it still is.
const OFFERS: usize = 8;
/// What follows the title of a document written on two tablets, where what
/// was written on the other is kept as one of its own.
const OTHER: &str = "(other copy)";
const LONGEST: Duration = Duration::from_secs(15 * 60);
const POLL: Duration = Duration::from_secs(15 * 60);
const RETRY: Duration = Duration::from_secs(5);
/// How long a file comes before the sync thread looks at what else is due.
const GLANCE: Duration = Duration::from_secs(1);
/// The first gap before a question is asked again.
const ASKING: Duration = Duration::from_secs(3);
/// The longest gap before a question is asked again, and the longest wait
/// after a failed pass while questions are listed or documents wanted back.
const WAITING: Duration = Duration::from_secs(60);

/* TYPE ALIASES */

/// The objects fetched for one document: small ones held, files staged;
/// a checkpoint after all it names, in the order they are to be stored.
type Fetched = Vec<(Hash, Kept)>;

/// A question as the store lists it: its ticket, and whether it is listed
/// to take back.
type Listed = (Hash, bool);

/* ENUMERATIONS */

/// How much the sync thread is asked to do: each does what the one before it
/// does too. What there is to do, the store says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Command {
    /// What a person waits for: the questions the store lists, and the
    /// documents it wants back.
    #[default]
    Look,
    /// All of it: what the server has yet to take is sent, and what changed on
    /// it is taken in.
    Sync,
}

/// What became of a line on the server that was to move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shift {
    /// It stays at this version, which the one it was to move to does not
    /// follow.
    Stays(Hash),
    /// It moved.
    Done,
    /// The server has nothing of it.
    Gone,
}

/* API STRUCTURES */

/// Backing up: the one owner of the sync thread, while one runs, so that
/// one runs only while the device is paired, and one at a time, each
/// resuming where the store says the last left off; `busy` while a pass is
/// on, and what tells the thread once it is `over`.
pub(crate) struct Backup {
    commands: Option<Sender<Command>>,
    reports: Sender<Report>,
    busy: Arc<AtomicBool>,
    over: Arc<AtomicBool>,
    store: Sender<Task>,
    bond: Option<Bond>,
    device: DeviceID,
    key: Key,
}

/// What a pass leaves behind: of all that failed, the first document and why,
/// as a person reads it; whether trying any of it again may do; and whether
/// some of the news waits, to be read again: for its document to be closed,
/// or as it could not be taken in.
#[derive(Debug, Default)]
struct Left {
    why: Option<(Option<DocID>, String)>,
    again: bool,
    waits: bool,
}

/// The sync thread's lines: to the server, to the store, and to the app, and
/// who the device is; what was asked for during a pass, for the next, and
/// `busy` while one is on, and `over` once nothing it does is to reach the
/// store or the app; what the news being read has yet to say, by
/// document; when each question is next asked; the documents the link was
/// last lost in the middle of, `heavy` for it, and the `part` that came of
/// the last file that was on its way then; the document that is `landing`, with
/// the bytes of its files that are here whole; and whether something else is
/// seen to `amid` one.
pub(crate) struct Mirror {
    news: RefCell<BTreeMap<DocID, Latest>>,
    inbox: Option<Receiver<Command>>,
    heavy: RefCell<BTreeSet<DocID>>,
    linked: RefCell<Option<Reach>>,
    part: RefCell<Option<Stage>>,
    landing: Cell<Option<(DocID, u64)>>,
    late: Cell<Command>,
    pace: RefCell<Pace>,
    pin: Cell<Option<Hash>>,
    reports: Sender<Report>,
    busy: Arc<AtomicBool>,
    over: Arc<AtomicBool>,
    store: Sender<Task>,
    device: DeviceID,
    remote: Remote,
    amid: Cell<bool>,
    /// The protocol spoken with the server, once it said hello.
    spoken: Cell<u16>,
}

/// A file as it comes from the server, what a person waits for seen to in
/// between.
struct Coming<'a> {
    mirror: &'a Mirror,
    seen: Instant,
    body: Stream,
    at: u64,
}

/// When each question the store lists, to ask or to take back, is next
/// put to the server: at once when it is new to its list; [`ASKING`] after
/// each asking the server is working on it; and otherwise after a gap that
/// grows by half with each asking, from [`ASKING`] to [`WAITING`]; and those
/// the server was `told` of, by their tickets.
#[derive(Default)]
struct Pace {
    due: BTreeMap<Listed, (Instant, Duration)>,
    told: BTreeSet<Hash>,
}

/// Why a pass ended at its hello though the server answered: not as one
/// this build can talk to. The link counts as down.
#[derive(Debug, Error)]
#[error("{0}")]
struct Unheard(String);

/// What is fetched for one document: the objects, staged in the store's;
/// and why part of it cannot be had, if any.
struct Haul {
    missed: Option<String>,
    fetched: Fetched,
    objects: Objects,
}

/// What the news says of one document, folded to the latest.
#[derive(Clone, Default)]
struct Latest {
    mints: Option<Vec<Mint>>,
    entry: Option<Hash>,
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
            linked: RefCell::new(None),
            late: Cell::new(Command::Sync),
            heavy: RefCell::default(),
            part: RefCell::default(),
            landing: Cell::new(None),
            amid: Cell::new(false),
            spoken: Cell::default(),
            news: RefCell::default(),
            pace: RefCell::default(),
            busy: Arc::default(),
            over: Arc::default(),
            inbox: None,
            pin: Cell::new(None),
            reports,
            store,
            device,
            remote,
        }
    }

    /// Starts the sync thread, with a pass over all there is. Returns where to
    /// send it commands; it ends when every sender is gone.
    pub(crate) fn spawn(mut self) -> Sender<Command> {
        let (commands, inbox) = channel();
        self.inbox = Some(inbox);
        if let Err(e) = deep(move || self.run()) {
            say!("sync: not started: {e}");
        }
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
            busy: Arc::default(),
            over: Arc::default(),
            key: Key::default(),
            commands: None,
            bond: None,
            reports,
            store,
            device,
        }
    }

    /// Backs up to the server `bond` names, if the device is paired with it,
    /// through a new sync thread in place of any before. Otherwise stops
    /// backing up.
    pub(crate) fn start(&mut self, bond: &Bond) {
        self.stop();
        let Some(token) = bond.token.clone() else {
            return;
        };
        self.key = Arc::new(Mutex::new(bond.pin));
        let key = Arc::clone(&self.key);
        let remote = Remote::keyed(&bond.address, key).carrying(Some(token));
        self.bond = Some(bond.clone());
        let (store, reports) = (self.store.clone(), self.reports.clone());
        let mirror = Mirror {
            busy: Arc::clone(&self.busy),
            over: Arc::clone(&self.over),
            pin: Cell::new(bond.pin),
            ..Mirror::new(remote, store, reports, self.device)
        };
        self.commands = Some(mirror.spawn());
    }

    /// Stops backing up: the sync thread ends once it hears nothing more,
    /// and from now on nothing it does reaches the store or the app.
    pub(crate) fn stop(&mut self) {
        (self.commands, self.bond) = (None, None);
        mem::take(&mut self.over).store(true, Ordering::SeqCst);
    }

    /// The server backed up to, sending the device's token, while the
    /// device is paired with it.
    pub(crate) fn remote(&self) -> Option<Remote> {
        let bond = self.bond.as_ref()?;
        let key = Arc::clone(&self.key);
        let remote = Remote::keyed(&bond.address, key);
        Some(remote.carrying(bond.token.clone()))
    }

    /// Whether nothing is backed up.
    pub(crate) fn stopped(&self) -> bool {
        self.commands.is_none()
    }

    /// Whether a pass is on, as it goes.
    pub(crate) fn busy(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.busy)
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
            commands: Some(commands),
            reports: channel().0,
            busy: Arc::default(),
            over: Arc::default(),
            key: Key::default(),
            bond: None,
            device: DeviceID::new([0; 16]),
            store,
        }
    }
}

/* Utilities for Mirror */

impl Mirror {
    /// Runs the thread: a pass whenever one is due or asked for. One that
    /// failed is tried again, whole, ever more slowly.
    fn run(&self) {
        let Some(inbox) = &self.inbox else {
            return;
        };
        let mut pulled = Instant::now();
        let mut backoff = RETRY;
        let mut failed = false;
        while !self.stale() {
            let Ok(listed) = self.ask(|store| store.questions()) else {
                return;
            };
            let listed = listed.unwrap_or_default();
            let tickets = listed.tickets();
            let pull = listed
                .soon
                .unwrap_or(POLL)
                .min(POLL.saturating_sub(pulled.elapsed()));
            let now = Instant::now();
            let next = self
                .pace
                .borrow()
                .next(&tickets, now)
                .min(pull);
            let awaited = self
                .ask(Store::awaits)
                .ok()
                .flatten()
                .unwrap_or(false);
            let urgent = awaited || !tickets.is_empty();
            let late = self.late.take();
            let pause = match late {
                Command::Look => wait(failed, backoff, urgent, next),
                Command::Sync => Duration::ZERO,
            };
            let asked = match inbox.recv_timeout(pause) {
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    (now.elapsed() >= pull).then_some(Command::Sync)
                },
                Ok(command) => Some(command),
            };
            let called = asked.is_some();
            let command = inbox
                .try_iter()
                .chain(asked)
                .chain(failed.then_some(Command::Sync))
                .fold(late, Command::max);
            self.busy
                .store(true, Ordering::SeqCst);
            let passed = caught(|| self.pass(command));
            self.busy
                .store(false, Ordering::SeqCst);
            failed = match passed {
                Ok(left) => {
                    self.reach(Reach::Up);
                    if command == Command::Sync {
                        pulled = Instant::now();
                    }
                    left.again
                },
                Err(e) if e.is::<Gone>() => return,
                Err(e) => {
                    say!("sync: {e:#}");
                    if called {
                        self.linked.take();
                    }
                    self.fell(&e);
                    true
                },
            };
            backoff = match failed {
                true => (backoff * 2).min(LONGEST),
                false => RETRY,
            };
        }
    }

    /// One pass over the server: a hello; what a person waits for, as
    /// [`Mirror::tend`] says; and, unless `command` is but to look and the
    /// device goes on with the server, all that the server has yet to take,
    /// then all that is news there, one thing at a time, and after each what a
    /// person waits for by then; what the link was lost in the middle of goes
    /// after all else, to hold up nothing. What the server refuses for good,
    /// and lists of questions that cannot be read, are logged and passed over;
    /// what it cannot do for now is to be tried again, each document on its
    /// own. Once done, it says what is stuck, or, if the store owes the server
    /// nothing and that has every question, that all is synced, with the
    /// server's identity; if anything is owed still, or changed meanwhile, it
    /// says neither. Fails, for the whole pass to be tried again, if the server
    /// or the store cannot be reached or understood, or stops answering midway.
    fn pass(&self, command: Command) -> Result<Left> {
        self.news.take();
        let (theirs, anew) = self.begin()?;
        let mut left = Left::default();
        self.tend(true, &mut left)?;
        if anew || command == Command::Sync {
            for owed in self.owed()? {
                self.settle(owed, &mut left)?;
                self.tend(self.called().is_some(), &mut left)?;
            }
            let pulled = self.pull(&mut left);
            left.noted(None, pulled)?;
            self.tend(true, &mut left)?;
        }
        self.fetches(true, &mut left)?;
        if anew || command == Command::Sync {
            tolerate(self.strays(), "versions linked")?;
            self.tend(true, &mut left)?;
        }
        self.part.take();
        let waits = left.waits || self.owes()? || self.unasked()?;
        self.tell(match left.why.clone() {
            Some((doc, why)) => News::Stuck(doc, why),
            None if waits => News::Rested,
            None => News::Synced(self.remote.key(), Box::new(theirs)),
        });
        Ok(left)
    }

    /// Says hello to the server. Returns its own, and whether the device
    /// starts over with it: its news does not hold the last item the device
    /// was told of, or it was told of none.
    fn begin(&self) -> Result<(Hello, bool)> {
        let heard = self.trail()?.heard;
        let (theirs, spoken) = greet(&self.remote, self.device, heard)?;
        self.spoken.set(spoken);
        self.heard();
        self.pinned();
        let anew = heard.is_none() || theirs.heard != heard;
        if anew {
            self.anew(heard.is_none())?;
        }
        Ok((theirs, anew))
    }

    /// Starts over with the server, whose news lacks the last item the
    /// device was told of; or, if the device is `lost`, not it, as nothing
    /// says what it was told. What the server has of each document tells
    /// what it still counts as having taken.
    fn anew(&self, lost: bool) -> Result<()> {
        let docs = self.need(UNREAD, |store| Ok(store.ids()))?;
        if !docs.is_empty() {
            let (items, _) = self.news(None)?;
            let there = latest(items.items);
            docs.into_iter()
                .try_for_each(|doc| self.settled(doc, there.get(&doc), lost))?;
        }
        self.need("The store cannot start over.", Store::doubt)
    }

    /// Settles what the server, which says `there` of `doc`, still counts as
    /// having taken of it, once the device starts over. What it lists as
    /// deleted was so after what the device last had it take, if the device
    /// is `lost` and the server has that, and goes from there too; otherwise
    /// it may have come back since, and is sent again, unless its content is
    /// not here to send. Its entry is a version of the server's still if
    /// that has it.
    fn settled(
        &self,
        doc: DocID,
        there: Option<&Latest>,
        lost: bool,
    ) -> Result<()> {
        let gone = there.is_some_and(|there| there.deleted);
        let names = self
            .names(doc)?
            .unwrap_or_default();
        let head: Vec<Hash> = names.head.into_iter().collect();
        if gone
            && (lost && self.missing(head)?.is_empty()
                || self
                    .away([doc].into())?
                    .contains(&doc))
        {
            return Ok(());
        }
        let held = names.held;
        let latest = there.and_then(|there| there.entry);
        let still = match (held, latest) {
            (Some(held), Some(latest)) => {
                self.passed(Line::Entry(doc), (latest, None), held)?
            },
            (Some(_), None) => false,
            (None, _) => lost,
        };
        self.need(UNKEPT, move |store| store.unsynced(doc, still))
    }

    /// How far the device follows the server's news.
    fn trail(&self) -> Result<Trail> {
        let why = "The store cannot say where it is.";
        self.need(why, |store| Ok(store.trail()))
    }

    /// Whether the link was last lost in the middle of `doc`.
    fn heavy(&self, doc: DocID) -> bool {
        self.heavy.borrow().contains(&doc)
    }

    /// `done`, of `doc`, noting whether the link was lost in the middle of it.
    fn carried<T>(&self, doc: DocID, done: Result<T>) -> Result<T> {
        let mut heavy = self.heavy.borrow_mut();
        match &done {
            Err(e) if lost(e) => heavy.insert(doc),
            _ => heavy.remove(&doc),
        };
        done
    }

    /// All that the server has yet to take, with a version of how the tablet
    /// is set now.
    fn owed(&self) -> Result<Vec<Owed>> {
        let why = "The store cannot say what it owes.";
        let mut owed = self.need(why, |store| {
            store.recorded();
            Ok(store.owed())
        })?;
        owed.sort_by_key(|owed| {
            owed.doc()
                .is_some_and(|doc| self.heavy(doc))
        });
        Ok(owed)
    }

    /// Whether there is any, or will be once the settings are left alone.
    fn owes(&self) -> Result<bool> {
        let why = "The store cannot say what it owes.";
        self.need(why, |store| {
            Ok(store.settling() || !store.owed().is_empty())
        })
    }

    /// Whether the server has yet to be told of any question, the pace saying
    /// of which it was, or of one taken back; or may have, as they do not read.
    fn unasked(&self) -> Result<bool> {
        let pace = self.pace.borrow();
        let told = |asked: &Asked| {
            asked.routine() || pace.told.contains(&asked.ticket)
        };
        let listed = self.ask(|store| store.questions())?;
        Ok(listed.is_none_or(|listed| {
            !listed.cancelling.is_empty() || !listed.asking.iter().all(told)
        }))
    }

    /// Tells the app the server said hello as one this build can talk to: it
    /// is in reach, unless it has refused the device, which only a pass going
    /// through belies.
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
                .for_each(|key| self.keep(move |store| store.pin(key)));
        }
    }

    /// Tells the app what a pass that failed with `e` says: whether the
    /// server is out of reach, cannot be talked to, or refuses the device;
    /// whether the network answers in its place; or what else stands in the
    /// way, as a server that is out of room.
    fn fell(&self, e: &Error) {
        let refused = e
            .downcast_ref::<Refused>()
            .filter(|refused| refused.again == Again::Allowed);
        let foreign = refused.is_some_and(|refused| refused.why == UNTRUSTED);
        let reach = match (refused, e.downcast_ref::<Unheard>()) {
            _ if (foreign || lost(e)) && self.remote.gated() => Reach::Gated,
            (Some(refused), _) => Reach::Refused(refused.why.clone()),
            (_, Some(Unheard(why))) => Reach::Unheard(why.clone()),
            _ if lost(e) => Reach::Down,
            _ => return self.tell(News::Stuck(None, told(e))),
        };
        self.reach(reach);
    }

    /// Tells the app whether the server can be reached, if that changed.
    fn reach(&self, reach: Reach) {
        let before = self
            .linked
            .replace(Some(reach.clone()));
        if before.as_ref() != Some(&reach) {
            self.tell(News::Link(reach));
        }
    }

    /// Sends the server all it has yet to take, as far as it takes it, in the
    /// middle of a pass. What that has yet to take in of a document goes in
    /// before it is pushed: after, it would be older than what the server then
    /// holds, and undo a change just sent; amid a file on its way, that
    /// document waits, as one the link was lost in the middle of always does.
    /// Deletions wait for the next pass: what comes back of one is read from
    /// the start of the news, which a pull that then ends would say was read.
    fn sent(&self, left: &mut Left) -> Result<()> {
        let waits = |doc: DocID| {
            let unread = self
                .news
                .borrow()
                .contains_key(&doc);
            self.heavy(doc) || self.amid.get() && unread
        };
        self.owed()?
            .into_iter()
            .filter(|owed| !matches!(owed, Owed::Deletion(_)))
            .filter(|owed| !owed.doc().is_some_and(waits))
            .try_for_each(|owed| {
                owed.doc()
                    .map_or(Ok(()), |doc| self.admit(doc, left))?;
                self.settle(owed, left)
            })
    }

    /// Sends the server what is `owed`, noting in `left` why it cannot take
    /// it. Fails itself only if the server or the store is lost.
    fn settle(&self, owed: Owed, left: &mut Left) -> Result<()> {
        let done = match owed {
            Owed::Deletion(doc) => self.remove(doc),
            Owed::Doc(doc) => self.carried(doc, self.push(doc)),
            Owed::Config => self.configure(),
        };
        left.noted(owed.doc(), done)
    }

    /// Does what a person waits for: fetches the documents the store wants
    /// back, and sees to those unloaded, if the app `called` for that; tells
    /// the server what the person let go of for good; and asks the questions
    /// due, as [`Mirror::questions`] says.
    fn tend(&self, called: bool, left: &mut Left) -> Result<()> {
        if called {
            self.fetches(false, left)?;
            let audited = self.audit(left);
            tolerate(audited, "documents unloaded")?;
        }
        tolerate(self.erase(), "letting go")?;
        tolerate(self.questions(left), "questions").map(drop)
    }

    /// Asks the questions due, as [`Mirror::questions`] says, amid a file on
    /// its way: what fails of it is seen to when that has come, as is all the
    /// app calls for meanwhile.
    fn meanwhile(&self) {
        if !self.amid.replace(true) {
            let done = self.questions(&mut Left::default());
            let _ = tolerate(done, "questions");
            self.amid.set(false);
        }
    }

    /// Has the store read every version there is, if what it is asked next
    /// depends on that: one at a time, so that nothing the app asks of it
    /// waits for more, and with what else is due seen to as it goes on.
    fn ready(&self) -> Result<()> {
        if self.ask(Store::seeks)? != Some(true) {
            return Ok(());
        }
        let mut seen = Instant::now();
        while self.ask(|store| Ok(store.reads()))? == Some(true) {
            if seen.elapsed() >= GLANCE {
                self.meanwhile();
                seen = Instant::now();
            }
        }
        Ok(())
    }

    /// Has the store know the version that the server is at of each document
    /// it wants back, as another tablet may have written in it since the news
    /// was last read. Returns those documents.
    fn sought_back(&self, left: &mut Left) -> Result<Vec<Wanted>> {
        self.ready()?;
        let list = || self.ask(Store::wanted);
        let wanted = list()?.unwrap_or_default();
        let mut newer = false;
        for wanted in wanted
            .iter()
            .filter(|wanted| !wanted.worn)
        {
            let known = wanted.latest;
            let line = Line::Content(wanted.doc);
            let latest = self
                .latest(line)?
                .map(|(latest, _)| latest)
                .filter(|latest| Some(*latest) != known);
            let Some((latest, known)) = latest.zip(known) else {
                continue;
            };
            if !self.passed(line, (latest, None), known)? {
                continue;
            }
            let latest = Latest {
                head: Some(latest),
                ..Latest::default()
            };
            let meta = self.take(wanted.doc, latest, left)?;
            self.filed(wanted.doc, meta);
            newer = true;
        }
        match newer {
            true => Ok(list()?.unwrap_or_default()),
            false => Ok(wanted),
        }
    }

    /// Fetches every document the store wants back, and tells the app how
    /// each went. One the server cannot send for now is tried again; one it
    /// refuses, or does not have, is wanted no longer. Those that the link
    /// was lost in the middle of are fetched only if `all` are.
    fn fetches(&self, all: bool, left: &mut Left) -> Result<()> {
        let wanted = match self.sought_back(left) {
            Err(e) if fatal(&e) => return Err(e),
            Err(e) => {
                say!("sync: what is newer: {e:#}");
                self.ask(Store::wanted)?
                    .unwrap_or_default()
            },
            Ok(wanted) => wanted,
        };
        wanted
            .into_iter()
            .filter(|wanted| all || !self.heavy(wanted.doc))
            .try_for_each(|wanted| {
                let doc = wanted.doc;
                self.landing.set(Some((doc, 0)));
                let landed = self.land(wanted, left);
                self.landing.set(None);
                let landed = match self.carried(doc, landed) {
                    Ok(true) => Ok(()),
                    Err(e) if fatal(&e) => return Err(e),
                    Ok(false) => return Ok(()),
                    Err(e) => {
                        say!("sync: fetch {doc}: {e:#}");
                        let again = passing(&e);
                        left.again |= again;
                        if !again {
                            self.keep(move |store| store.want(doc, false));
                        }
                        Err((told(&e), again))
                    },
                };
                self.tell(News::Landed(doc, landed));
                Ok(())
            })
    }

    /// Fetches the content of the document `wanted`, and hands it to the
    /// store: its latest checkpoint, whole, and its versions as far as they
    /// can be had, noting in `left` why one cannot. Returns whether it is
    /// still wanted by then. A worn one that the server does not have whole
    /// either is left to open as far as it reads, and that noted.
    fn land(&self, wanted: Wanted, left: &mut Left) -> Result<bool> {
        let (doc, worn) = (wanted.doc, wanted.worn);
        let mut haul = self.haul()?;
        let fetched = self.regain(wanted, &mut haul);
        let objects = haul.fetched;
        if let Err(e) = fetched {
            if !worn || fatal(&e) || passing(&e) {
                return Err(e);
            }
            self.keep(move |store| store.lose(doc));
            left.missed(doc, Some(told(&e)));
            return Ok(true);
        }
        let landed = self.fetched(move |store| store.land(doc, &objects));
        left.missed(doc, haul.missed);
        landed
    }

    /// Fetches into `haul` what of the document `wanted` is to come back.
    fn regain(&self, wanted: Wanted, haul: &mut Haul) -> Result<()> {
        let latest = wanted
            .latest
            .ok_or_else(|| anyhow!(UNREAD))?;
        self.shown(latest, haul)?;
        wanted
            .mints
            .into_iter()
            .try_for_each(|version| self.sought(version, haul))?;
        self.linked(wanted.stamps, haul)
    }

    /// Takes back every question the store lists to take back, then asks every
    /// other question it lists, as [`Mirror::asked`] does: those the pace says
    /// are due. Before one is asked the first time, all the store owes the
    /// server is sent, for the agent to read what was last written, and it is
    /// not asked if it was taken back by then. What fails is logged and tried
    /// again when due; a question the server refuses for good is reported
    /// failed, saying why.
    fn questions(&self, left: &mut Left) -> Result<()> {
        let list = || {
            let why = "The store cannot list its questions.";
            self.need(why, |store| store.questions())
        };
        let mut listed = list()?;
        let due = self
            .pace
            .borrow_mut()
            .take(&listed.tickets(), Instant::now());
        listed
            .cancelling
            .iter()
            .filter(|ticket| due.contains(&(**ticket, true)))
            .try_for_each(|ticket| {
                let cancelled = self.cancel(*ticket);
                self.pace.borrow_mut().asked(
                    (*ticket, true),
                    Instant::now(),
                    false,
                );
                tolerate(cancelled, format_args!("cancel {ticket}")).map(drop)
            })?;
        let fresh: Vec<Asked> = listed
            .asking
            .iter()
            .filter(|asked| !asked.routine())
            .filter(|asked| {
                self.pace
                    .borrow()
                    .fresh(&(asked.ticket, false))
            })
            .copied()
            .collect();
        if !fresh.is_empty() {
            fresh
                .into_iter()
                .for_each(|asked| self.tell(News::Backing(asked, true)));
            self.sent(left)?;
            listed = list()?;
        }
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
                self.pace.borrow_mut().asked(
                    (asked.ticket, false),
                    Instant::now(),
                    busy,
                );
                let told = working
                    .map(drop)
                    .inspect_err(|e| self.refused(*asked, e));
                tolerate(told, format_args!("ask {asked}")).map(drop)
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
            self.tell(News::Answered(asked, failed));
        }
    }

    /// Puts question `asked` to the server, from the version it was sent from,
    /// once the server holds that version (asked as the server alone knows it,
    /// whatever history the device keeps), reporting whether it does yet and
    /// pushing its session again while it does not, and reports its answer, its
    /// figures stored first, once the job is no longer running. Until then the
    /// question waits, asked again when due; so does an answer whose figures
    /// could not be held, which is paid for and fetched again rather than given
    /// up. The server is told what changed here that it could not be sent. Once
    /// it is answered, what the agent added meanwhile is pulled next. Notes
    /// that it has the question, and returns whether it is working on
    /// it. What a routine asked was never sent from here.
    fn asked(&self, asked: Asked) -> Result<bool> {
        if !asked.routine() && !self.backed(asked)? {
            return Ok(false);
        }
        let state = match self.remote.ask(Request::Seek {
            device: self.device,
            behind: self.need(UNREAD, |store| Ok(store.pushes()))?,
            ask: asked,
        })? {
            Response::Job(state) => state,
            other => bail!("Unexpected answer: {other:?}"),
        };
        self.pace
            .borrow_mut()
            .told
            .insert(asked.ticket);
        if state == JobState::Running {
            self.follow(asked);
            return Ok(true);
        }
        let held = match &state {
            JobState::Done(answer) => self.hold(asked.ticket, answer),
            JobState::Failed(_) | JobState::Cancelled => Ok(()),
            JobState::Running => Ok(()),
        };
        if !tolerate(held, format_args!("hold {asked}"))? {
            return Ok(false);
        }
        self.tell(News::Answered(asked, state));
        self.late.set(Command::Sync);
        Ok(false)
    }

    /// Whether the server holds the version question `asked` was sent from,
    /// which is reported; if not, pushes its session again.
    fn backed(&self, asked: Asked) -> Result<bool> {
        let Asked { version, doc, .. } = asked;
        let waits = !self
            .missing(vec![version])?
            .is_empty();
        self.tell(News::Backing(asked, waits));
        if waits {
            tolerate(self.push(doc), format_args!("push {doc}"))?;
        }
        Ok(!waits)
    }

    /// Reports what the server does for question `asked` now, if it says:
    /// one too old to say is not asked for more.
    fn follow(&self, asked: Asked) {
        let told = self
            .remote
            .ask(Request::Doing(asked.ticket));
        if let Ok(Response::Doing { what, secs }) = told
            && !what.is_empty()
        {
            self.tell(News::Doing(asked, (secs, what)));
        }
    }

    /// Stores the figures of `answer`, to `ticket`, that the device lacks: all
    /// are held until the question is answered.
    fn hold(&self, ticket: Hash, answer: &Answer) -> Result<()> {
        let figures = answer.figures();
        let named = figures
            .iter()
            .copied()
            .map(Named::File)
            .collect();
        let objects = self
            .lacks(named)?
            .into_iter()
            .map(|figure| self.remote.get(figure))
            .collect::<Result<Vec<_>>>()?;
        let why = "The store cannot hold the answer's figures.";
        self.need(why, move |store| {
            store.hold(ticket, &figures, &objects)
        })
    }

    /// Has the server let go for good of what the store lists, dropping each
    /// from the list once it did, or never will. They wait while it is too old
    /// to know how.
    fn erase(&self) -> Result<()> {
        if self.spoken.get() < ERASES {
            return Ok(());
        }
        let why = "The store cannot list what goes for good.";
        self.need(why, |store| store.erasing())?
            .into_iter()
            .try_for_each(|gone| {
                match self
                    .remote
                    .ask(Request::Erase(gone))
                {
                    Err(e) if again(&e) == Some(Again::Never) => {
                        say!("sync: not let go of: {e:#}");
                    },
                    answer => taken(answer?)?,
                }
                self.keep(move |store| store.purged(gone));
                Ok(())
            })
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
        self.keep(move |store| store.taken(ticket));
        Ok(())
    }

    /// Pushes what the server lacks of `doc`.
    fn push(&self, doc: DocID) -> Result<()> {
        settled(|| self.give(doc))
    }

    /// Sends the server what it lacks of `doc`, recording what it took even
    /// if it refuses something. Fails if the store cannot read what to send.
    /// Returns whether there is more, once what it holds from elsewhere is
    /// followed.
    fn give(&self, doc: DocID) -> Result<bool> {
        let outbox = self.need(UNREAD, move |store| store.outbox(doc))?;
        let Some(outbox) = outbox else {
            return Ok(false);
        };
        let mut acked = Acked {
            mints: outbox.sent,
            ..Acked::default()
        };
        let sent = self.send((doc, &outbox), &mut acked);
        let kept = self.believe(move |store| store.pushed(doc, acked));
        sent.and_then(|more| kept.map(|()| more))
    }

    /// Sends the objects the server lacks, then commits the latest
    /// checkpoint, sends what changed in the entry and adds each version, in
    /// that order, noting in `acked` what the server took and stopping at
    /// what it does not. A version of a checkpoint that neither holds is
    /// forgotten: it went with a server that was put back to an earlier
    /// state. If the server holds something of the document that
    /// was written elsewhere, that is followed first; and if it was deleted
    /// from another device, it comes back with what was written since, its
    /// entry and its versions with it: returns whether it is to be sent
    /// again, for either.
    fn send(
        &self,
        (doc, outbox): (DocID, &Outbox),
        acked: &mut Acked,
    ) -> Result<bool> {
        self.missing(outbox.hashes.clone())?
            .into_iter()
            .try_for_each(|hash| self.put(hash))?;
        let (base, head) = (outbox.base, outbox.head);
        if base != Some(head) {
            let line = Line::Content(doc);
            match self.shift(line, (base, head))? {
                Shift::Stays(at) if !self.passed(line, (at, base), head)? => {
                    return self.join(doc, at).map(|()| true);
                },
                Shift::Gone => return self.unsync(doc).map(|()| true),
                Shift::Done => acked.head = Some(head),
                Shift::Stays(_) => {},
            }
        }
        settled(|| self.offer(doc))?;
        outbox
            .mints
            .iter()
            .try_for_each(|mint| {
                let lost = !outbox.hashes.contains(&mint.head)
                    && !self
                        .missing(vec![mint.head])?
                        .is_empty();
                if lost {
                    let number = mint.number;
                    say!("sync: {doc}: {number} is nowhere now");
                    return self
                        .need(UNKEPT, move |store| store.unname(doc, number));
                }
                let mint = mint.clone();
                taken(
                    self.remote
                        .ask(Request::Mint { mint, doc })?,
                )?;
                acked.mints += 1;
                anyhow::Ok(())
            })?;
        Ok(false)
    }

    /// Has the store take the server as having nothing of `doc`.
    fn unsync(&self, doc: DocID) -> Result<()> {
        self.need(UNKEPT, move |store| store.unsynced(doc, false))
    }

    /// Has what the device has of `doc` follow `latest`, which the server
    /// holds, and which was written elsewhere: that is kept as a document of
    /// its own first, unless the device's is known to have all of it, as
    /// where the server was put back to an earlier state, or where both hold
    /// the same.
    fn join(&self, doc: DocID, latest: Hash) -> Result<()> {
        let names = self
            .names(doc)?
            .unwrap_or_default();
        let same = match names
            .head
            .map(|head| self.tree(head))
        {
            Some(ours) => {
                let theirs = open::<Head>(&self.remote.get(latest)?);
                ours? == Some(theirs.map_err(newer)?.tree)
            },
            None => false,
        };
        if !same && !names.past.contains(&latest) {
            say!("sync: {doc} was written elsewhere too, and both are kept");
            self.spare(doc, latest)?;
        }
        self.believe(move |store| store.join(doc, latest))
    }

    /// The tree of checkpoint `head`, if the store holds that.
    fn tree(&self, head: Hash) -> Result<Option<Hash>> {
        let held = self.ask(move |store| store.media(head))?;
        let checkpoint = held.and_then(|held| open::<Head>(&held).ok());
        Ok(checkpoint.map(|checkpoint| checkpoint.tree))
    }

    /// Has the server keep `latest`, which it holds of `doc`, as a document
    /// of its own too, entered as that is but for its title. Done before, it
    /// is the same document.
    fn spare(&self, doc: DocID, latest: Hash) -> Result<()> {
        let mut name = [0; 16];
        name.copy_from_slice(&latest.bytes()[..16]);
        let copy = DocID::new(name);
        self.swap(Line::Content(copy), None, Some(latest))?;
        let Some((_, head)) = self.latest(Line::Entry(doc))? else {
            return Ok(());
        };
        let card: Card = open(&self.remote.get(head.tree)?).map_err(newer)?;
        let sent = Sent {
            card: Card {
                title: format!("{} {OTHER}", card.title),
                ..card
            },
            time: stamp(),
        };
        let objects = sent.objects(self.device, None);
        self.lodge(&objects)?;
        let to = Some(Hash::of(&objects[1]));
        self.swap(Line::Entry(copy), None, to)
            .map(drop)
    }

    /// Sends the next version of the entry of `doc` the server lacks, which
    /// follows the last that the server acknowledged. If it is at another by
    /// then, what that says is taken in, for the next to follow it. Returns
    /// whether there was one.
    fn offer(&self, doc: DocID) -> Result<bool> {
        let line = Line::Entry(doc);
        let draft = self.need(UNREAD, move |store| {
            store
                .draft(doc)
                .with_context(|| format!("entry of {doc}"))
        })?;
        let Some(Draft { objects, from, to }) = draft else {
            return Ok(false);
        };
        self.lodge(&objects)?;
        let shift = match self.swap(line, from, Some(to))? {
            Shift::Gone => self.swap(line, None, Some(to))?,
            shift => shift,
        };
        if let Shift::Stays(at) = shift {
            let pulled = Pulled {
                entry: self.theirs(doc, Some(at))?,
                ..Pulled::default()
            };
            let filed = self.merge(doc, pulled)?;
            self.filed(doc, filed);
            return Ok(true);
        }
        self.believe(move |store| store.entered(doc, to))?;
        Ok(true)
    }

    /// Those of `hashes` the server does not hold.
    fn missing(&self, hashes: Vec<Hash>) -> Result<Vec<Hash>> {
        let answer = self
            .remote
            .ask(Request::Have(hashes))?;
        let Response::Missing(missing) = answer else {
            bail!("The server did not say what it lacks.");
        };
        Ok(missing)
    }

    /// Sends the server object `hash`, which the store holds.
    fn put(&self, hash: Hash) -> Result<()> {
        let bytes = self
            .ask(move |store| store.media(hash))?
            .ok_or_else(|| anyhow!("{hash} cannot be read."))?;
        self.remote
            .put(hash, bytes.as_ref())
    }

    /// Sends the server `objects`, which are the device's own.
    fn lodge(&self, objects: &[Vec<u8>]) -> Result<()> {
        objects
            .iter()
            .try_for_each(|bytes| {
                self.remote
                    .put(Hash::of(bytes), bytes)
            })
    }

    /// Asks the server whether it still holds the documents on it alone,
    /// noting in `left` each of which it lacks any. What it lacks of one
    /// just unloaded, whose content is still here, it is sent; only once it
    /// holds all of it is the store to let go of that.
    fn audit(&self, left: &mut Left) -> Result<()> {
        let distant = self
            .ask(|store| Ok(store.distant()))?
            .unwrap_or_default();
        let hashes: BTreeSet<Hash> = distant
            .iter()
            .flat_map(|distant| distant.hashes.iter().copied())
            .collect();
        if hashes.is_empty() {
            return Ok(());
        }
        let missing = self.missing(hashes.into_iter().collect())?;
        let lacked: HashSet<Hash> = missing.into_iter().collect();
        distant
            .into_iter()
            .try_for_each(|distant| self.mend(distant, &lacked, left))
    }

    /// Sends the server what of `distant` is among those it `lacked`, if it
    /// is here, and has the store let go of it, or notes in `left` why not.
    fn mend(
        &self,
        distant: Distant,
        lacked: &HashSet<Hash>,
        left: &mut Left,
    ) -> Result<()> {
        let Distant { hashes, here, doc } = distant;
        let mut wants = hashes
            .into_iter()
            .filter(|hash| lacked.contains(hash));
        let sent = match here {
            true => wants.try_for_each(|hash| self.put(hash)),
            false if wants.next().is_some() => Err(anyhow!(PARTED)),
            false => return Ok(()),
        };
        match sent {
            Ok(()) => self.keep(move |store| store.part(doc)),
            Err(e) if fatal(&e) => return Err(e),
            Err(e) => left.missed(doc, Some(told(&e))),
        }
        Ok(())
    }

    /// Moves `line` on the server from version `from` to `to`, or else from
    /// where the server says it is, which it leaves only if `to` descends
    /// from that, as from one of the device's own whose acknowledgement was
    /// lost.
    fn shift(
        &self,
        line: Line,
        (from, to): (Option<Hash>, Hash),
    ) -> Result<Shift> {
        let shift = self.swap(line, from, Some(to))?;
        let Shift::Stays(at) = shift else {
            return Ok(shift);
        };
        match self.swap(line, Some(at), Some(to)) {
            Err(e) if again(&e) == Some(Again::Never) => Ok(shift),
            again => again,
        }
    }

    /// Has the server move `line` to version `to`, or delete it, if it is at
    /// version `from`, or holds nothing of it.
    fn swap(
        &self,
        line: Line,
        from: Option<Hash>,
        to: Option<Hash>,
    ) -> Result<Shift> {
        match self
            .remote
            .ask(Request::Move { line, from, to })?
        {
            Response::Conflict { head: Some(at) } => Ok(Shift::Stays(at)),
            Response::Conflict { head: None } => Ok(Shift::Gone),
            answer => taken(answer).map(|()| Shift::Done),
        }
    }

    /// The version `line` is at on the server, if it holds any.
    fn latest(&self, line: Line) -> Result<Option<(Hash, Head)>> {
        let held = versions(&self.remote, line, None)?;
        Ok(held.into_iter().next())
    }

    /// Pushes the versions of how the tablet is set that the server lacks.
    /// If the latest it holds is one they do not know of, as after either
    /// was put back to an earlier state, or another tablet's, if this one
    /// is new, they are made to follow it first: nothing is lost of either.
    fn configure(&self) -> Result<()> {
        let line = Line::Config(self.device);
        let Some(parcel) = self.parcel()? else {
            return Ok(());
        };
        let latest = self
            .latest(line)?
            .filter(|(latest, _)| parcel.base != Some(*latest))
            .filter(|(latest, _)| !parcel.hashes.contains(latest));
        let parcel = match latest {
            None => parcel,
            Some((latest, head)) => {
                let objects = [head.tree, latest]
                    .into_iter()
                    .map(|hash| self.remote.get(hash))
                    .collect::<Result<Vec<_>>>()?;
                self.believe(move |store| store.rejoin(latest, &objects))?;
                match self.parcel()? {
                    Some(parcel) => parcel,
                    None => return Ok(()),
                }
            },
        };
        self.missing(parcel.hashes)?
            .into_iter()
            .try_for_each(|hash| self.put(hash))?;
        let done = match self.shift(line, (parcel.base, parcel.head))? {
            Shift::Gone => self.shift(line, (None, parcel.head))?,
            done => done,
        };
        if done != Shift::Done {
            bail!("The server holds others: {done:?}.");
        }
        self.believe(move |store| store.shifted(parcel.head))
    }

    /// What a push of how the tablet is set carries, if anything.
    fn parcel(&self) -> Result<Option<Parcel>> {
        self.need(
            "The tablet cannot read how it is set.",
            Store::parcel,
        )
    }

    /// Deletes `doc` on the server, if the store has it deleted here: one
    /// it could not delete is still there. What is deleted is named: if the
    /// server holds something of it from elsewhere, that comes back.
    fn remove(&self, doc: DocID) -> Result<()> {
        let held = self.need(UNREAD, move |store| store.deletion(doc))?;
        let Some(held) = held else {
            say!("sync: {doc} is not deleted here");
            return Ok(());
        };
        let line = Line::Content(doc);
        let ours = |at| held.is_empty() || held.contains(at);
        let shift = match self.swap(line, held.first().copied(), None)? {
            Shift::Stays(at) if ours(&at) => self.swap(line, Some(at), None)?,
            shift => shift,
        };
        if shift != Shift::Done {
            say!("sync: {doc} was written elsewhere, and comes back");
            return self.need(UNKEPT, move |store| store.regret(doc));
        }
        self.believe(move |store| store.forget(doc))
    }

    /// The server's news after item `read`, or all of it, and its last item.
    fn news(&self, read: Option<NewsID>) -> Result<(Items, Option<NewsID>)> {
        match self
            .remote
            .ask(Request::News(read))?
        {
            Response::News { items, last } => Ok((items, last)),
            _ => bail!("The server sent no news."),
        }
    }

    /// Pulls what changed on the server since the last item of its news the
    /// device took in, as [`Mirror::changed`] does, then records the last
    /// item as taken in; or fails, for all of it to be pulled again, as it
    /// is by the next pull if some of it waits.
    fn pull(&self, left: &mut Left) -> Result<()> {
        let read = self.trail()?.read;
        let (items, last) = self.news(read)?;
        let Some(last) = last.filter(|last| Some(*last) != read) else {
            return Ok(());
        };
        self.believe(|_| Ok(()))?;
        self.changed(items, left)?;
        if !left.waits {
            self.keep(move |store| store.read(last));
        }
        Ok(())
    }

    /// Takes in `items`, what changed on the server: each document on its
    /// own, noting what cannot be had whole, and why; and after each, does
    /// what a person waits for. An item that does not read waits for a build
    /// that reads it. Fails only if the server or the store is lost.
    fn changed(&self, items: Items, left: &mut Left) -> Result<()> {
        let Items { items, unread } = items;
        let ran = ran(&items, self.device);
        self.news.replace(latest(items));
        self.admits(false, left)?;
        ran.into_iter()
            .try_for_each(|asked| {
                self.need(UNKEPT, move |store| store.ran(asked))
            })?;
        self.admits(true, left)?;
        match unread {
            0 => Ok(()),
            _ => left.waiting(None, anyhow!(NEWER)),
        }
    }

    /// Takes in the news, one document after another, but for those the link
    /// was lost in the middle of, unless `all` are to go in; and after each,
    /// does what a person waits for.
    fn admits(&self, all: bool, left: &mut Left) -> Result<()> {
        let next = || {
            self.news
                .borrow()
                .keys()
                .copied()
                .find(|doc| all || !self.heavy(*doc))
        };
        while let Some(doc) = next() {
            let admitted = self.admit(doc, left);
            self.carried(doc, admitted)?;
            self.aside(left)?;
        }
        Ok(())
    }

    /// Takes in what the news says of `doc`, if anything, and sends what the
    /// device has besides, as it may follow that only now. Fails only if the
    /// server or the store is lost.
    fn admit(&self, doc: DocID, left: &mut Left) -> Result<()> {
        let news = self
            .news
            .borrow()
            .get(&doc)
            .cloned();
        let Some(latest) = news else {
            return Ok(());
        };
        let before = left
            .why
            .take_if(|(of, _)| *of == Some(doc));
        let deleted = latest.deleted;
        let taken = match deleted {
            true => self.cede(doc, left).map(|()| None),
            false => self.take(doc, latest, left),
        };
        self.news.borrow_mut().remove(&doc);
        match taken {
            Ok(None) => {
                let gone = deleted && self.names(doc)?.is_none();
                left.why = before
                    .filter(|_| !gone)
                    .or(left.why.take());
                Ok(())
            },
            Ok(meta) => {
                self.filed(doc, meta);
                self.settle(Owed::Doc(doc), left)
            },
            Err(e) => left.waiting(Some(doc), e),
        }
    }

    /// Does, in the middle of a pull, what a person waits for, as
    /// [`Mirror::tend`] says; and first sends what changed, if the app asked
    /// for that since it was last looked.
    fn aside(&self, left: &mut Left) -> Result<()> {
        let called = self.called();
        if called == Some(Command::Sync) {
            self.sent(left)?;
        }
        self.tend(called.is_some(), left)
    }

    /// What the app asked for since it was last looked what it did. If that
    /// is for all to be synced, the next pass does so too.
    fn called(&self) -> Option<Command> {
        let asked = self
            .inbox
            .iter()
            .flat_map(Receiver::try_iter)
            .max();
        if asked == Some(Command::Sync) {
            self.late.set(Command::Sync);
        }
        asked
    }

    /// Takes `doc` as deleted elsewhere, if the server still lacks it: it
    /// goes from the device too, and the app is told; or, with something
    /// written here that the server never had, it is sent again; or it
    /// waits, noted in `left`, to be closed.
    fn cede(&self, doc: DocID, left: &mut Left) -> Result<()> {
        let line = Line::Content(doc);
        let here = self.names(doc)?.is_some();
        if !here || self.latest(line)?.is_some() {
            return Ok(());
        }
        match self.need(UNKEPT, move |store| store.cede(doc))? {
            Fate::Gone => self.tell(News::Gone(doc)),
            Fate::Kept => return self.settle(Owed::Doc(doc), left),
            Fate::Open => left.waits = true,
        }
        Ok(())
    }

    /// Hands the store what the server holds of `doc`, with the objects the
    /// device lacks for it, each fetched once, as far as they can be had;
    /// or without them, if its content is to stay on the server, but told
    /// what that now is, as the library says what it links to. Returns its
    /// entry if that changed, and notes in `left` why something is missing,
    /// or that it waits for the document to be closed.
    fn take(
        &self,
        doc: DocID,
        latest: Latest,
        left: &mut Left,
    ) -> Result<Option<Meta>> {
        let Latest {
            mints, entry, head, ..
        } = latest;
        let entry = self.theirs(doc, entry)?;
        let mut haul = self.haul()?;
        let away = !self.away([doc].into())?.is_empty();
        let names = self.names(doc)?;
        let known = names
            .as_ref()
            .and_then(|names| names.head);
        let content = head
            .filter(|_| away && head != known)
            .map(|head| haul.had(self.content(head)))
            .transpose()?
            .flatten();
        let names = names.filter(|_| !away);
        let head = match &names {
            Some(names) => self.newer(doc, names, head)?,
            None => head,
        };
        let over = names.and_then(|names| names.head);
        let facts = match away {
            false => self.gather((head, &mints), &mut haul)?,
            true => Facts::default(),
        };
        let pulled = Pulled {
            objects: haul.fetched,
            content,
            mints,
            facts,
            entry,
            over,
            head,
        };
        let filed = self.merge(doc, pulled)?;
        let left_there = filed
            .as_ref()
            .is_some_and(|meta| meta.home != Home::Device);
        let unkept = (left_there && !away).then(|| UNKEPT.to_owned());
        left.missed(doc, haul.missed.or(unkept));
        if over.is_some() && head.is_some() {
            let now = self.names(doc)?;
            left.waits |= now.is_some_and(|now| now.head != head);
        }
        Ok(filed)
    }

    /// The checkpoint that is to replace the latest the device, which knows
    /// `names` of `doc`, has of it: the latest the server holds, once the
    /// news said that is `told`, if it was made of the device's; or none.
    /// One made of what the device had before is dealt with as the device
    /// pushes its own.
    fn newer(
        &self,
        doc: DocID,
        names: &Names,
        told: Option<Hash>,
    ) -> Result<Option<Hash>> {
        let line = Line::Content(doc);
        let (base, head) = (names.base, names.head);
        let known = |latest: &Hash| [base, head].contains(&Some(*latest));
        let (Some(ours), Some(_)) = (head, told.filter(|told| !known(told)))
        else {
            return Ok(None);
        };
        let latest = self
            .latest(line)?
            .map(|(latest, _)| latest)
            .filter(|latest| !known(latest));
        let Some(latest) = latest else {
            return Ok(None);
        };
        let follows =
            base == head || self.passed(line, (latest, base), ours)?;
        Ok(follows.then_some(latest))
    }

    /// The versions of `doc` the device knows by name, if it has that
    /// document.
    fn names(&self, doc: DocID) -> Result<Option<Names>> {
        self.need(UNREAD, move |store| store.names(doc))
    }

    /// Hands the store `pulled`, what the server holds of `doc`. Returns its
    /// entry, if that changed.
    fn merge(&self, doc: DocID, pulled: Pulled) -> Result<Option<Meta>> {
        self.fetched(move |store| store.pull(doc, &pulled))
    }

    /// What the server holds of the entry of `doc`, unless the device has
    /// that already: version `latest`, or, if the news did not say, none for
    /// a document the device has, and wherever it is for one it lacks.
    fn theirs(
        &self,
        doc: DocID,
        latest: Option<Hash>,
    ) -> Result<Option<Theirs>> {
        let line = Line::Entry(doc);
        let names = self.names(doc)?;
        let latest = match (latest, &names) {
            (None, None) => self
                .latest(line)?
                .map(|(latest, _)| latest),
            _ => latest,
        };
        let Names { held, sent, .. } = names.unwrap_or_default();
        let Some(latest) = latest.filter(|latest| held != Some(*latest)) else {
            return Ok(None);
        };
        let arrived = match sent {
            Some(sent) => self.passed(line, (latest, held), sent)?,
            None => false,
        };
        let head: Head = open(&self.remote.get(latest)?).map_err(newer)?;
        let card = open(&self.remote.get(head.tree)?).map_err(newer)?;
        Ok(Some(Theirs {
            arrived,
            latest,
            card,
        }))
    }

    /// Whether version `sent` of `line` is version `latest` on the server, or
    /// came before it, since version `held`.
    fn passed(
        &self,
        line: Line,
        (latest, held): (Hash, Option<Hash>),
        sent: Hash,
    ) -> Result<bool> {
        let mut next = Some(latest);
        while let Some(from) = next {
            let page = versions(&self.remote, line, Some(from))?;
            let named = |name| {
                page.iter()
                    .any(|(at, _)| Some(*at) == name)
            };
            if named(Some(sent)) {
                return Ok(true);
            }
            let ended = named(held);
            next = page
                .last()
                .and_then(|(_, head)| head.parent)
                .filter(|_| !ended);
        }
        Ok(false)
    }

    /// Nothing fetched yet.
    fn haul(&self) -> Result<Haul> {
        let objects = self.need(UNKEPT, |store| Ok(store.staging()))?;
        Ok(Haul {
            fetched: Fetched::new(),
            missed: None,
            objects,
        })
    }

    /// Those of `docs` whose content is to stay on the server.
    fn away(&self, docs: BTreeSet<DocID>) -> Result<BTreeSet<DocID>> {
        if docs.is_empty() {
            return Ok(docs);
        }
        self.need(UNREAD, move |store| Ok(store.away(&docs)))
    }

    /// Fetches the versions the device lacks that links stamp, of documents
    /// it no longer has, as far as the server holds them: links go on
    /// opening at them.
    fn strays(&self) -> Result<()> {
        self.ready()?;
        let strays = self
            .ask(Store::strays)?
            .unwrap_or_default();
        if strays.is_empty() {
            return Ok(());
        }
        let mut haul = self.haul()?;
        self.linked(strays, &mut haul)?;
        let objects = haul.fetched;
        self.fetched(move |store| store.adopt(&objects))
    }

    /// Fetches into `haul` what the device lacks of checkpoint `head` and of
    /// versions `mints`, as far as each can be had: what the file of the
    /// book `head` holds says of it, if the device lacked it.
    fn gather(
        &self,
        (head, mints): (Option<Hash>, &Option<Vec<Mint>>),
        haul: &mut Haul,
    ) -> Result<Facts> {
        let fetched = head.map(|head| self.fetch(head, haul));
        let facts = match fetched {
            Some(fetched) => haul
                .had(fetched)?
                .unwrap_or_default(),
            None => Facts::default(),
        };
        let versions = mints
            .iter()
            .flatten()
            .map(|mint| mint.head)
            .filter(|version| !haul.has(version));
        let versions = versions.map(Named::Head).collect();
        self.lacks(versions)?
            .into_iter()
            .try_for_each(|version| self.sought(version, haul))?;
        Ok(facts)
    }

    /// Fetches into `haul` checkpoint `version` as [`Mirror::shown`] does,
    /// if it can be had.
    fn sought(&self, version: Hash, haul: &mut Haul) -> Result<()> {
        let shown = self.shown(version, haul);
        haul.had(shown).map(drop)
    }

    /// Fetches into `haul` checkpoint `head` as [`Mirror::shown`] does, if
    /// the device lacks it: what the file of the book it holds says of it,
    /// if it holds one.
    fn fetch(&self, head: Hash, haul: &mut Haul) -> Result<Facts> {
        let lacks = self.lacks(vec![Named::Head(head)])?;
        let tree = match lacks.is_empty() {
            false => Some(self.shown(head, haul)?),
            true => match self.tree(head)? {
                Some(media) => self
                    .ask(move |store| store.media(media))?
                    .and_then(|held| open(&held).ok()),
                None => None,
            },
        };
        Ok(tree
            .and_then(|tree: Tree| self.facts(&tree.body, &haul.fetched))
            .unwrap_or_default())
    }

    /// What checkpoint `head` holds, none of its files fetched.
    fn content(&self, head: Hash) -> Result<Doc> {
        let head: Head = open(&self.remote.get(head)?).map_err(newer)?;
        let tree = open(&self.remote.get(head.tree)?).map_err(newer)?;
        Ok(Doc::from(tree, head.next)?)
    }

    /// Fetches into `haul` checkpoint `head` as [`Mirror::whole`] does, or
    /// nothing, if any of it cannot be. Returns its tree.
    fn shown(&self, head: Hash, haul: &mut Haul) -> Result<Tree> {
        let before = haul.fetched.len();
        self.whole(head, haul)
            .inspect_err(|_| haul.fetched.truncate(before))
    }

    /// Fetches into `haul` the files the tree of checkpoint `head` names
    /// which neither the device nor `haul` holds, staged as they arrive;
    /// then the same of the versions its links stamp, but for those of
    /// documents whose content is to stay on the server; and last that tree
    /// and `head`, held. Returns the tree.
    fn whole(&self, head: Hash, haul: &mut Haul) -> Result<Tree> {
        let checkpoint = self.remote.get(head)?;
        let name = open::<Head>(&checkpoint)
            .map_err(newer)?
            .tree;
        let bytes = self.remote.get(name)?;
        let tree: Tree = open(&bytes).map_err(newer)?;
        let files = tree
            .files()
            .into_iter()
            .filter(|file| !haul.has(file))
            .map(Named::File)
            .collect();
        self.lacks(files)?
            .into_iter()
            .try_for_each(|file| {
                let staged = self.staged(file, &haul.objects)?;
                haul.fetched
                    .push((file, Kept::Staged(staged)));
                anyhow::Ok(())
            })?;
        let named = tree.sourced();
        let sources = named
            .iter()
            .filter_map(|(source, _)| *source)
            .collect();
        let away = self.away(sources)?;
        let heads = named
            .into_iter()
            .filter(|(source, _)| {
                !source.is_some_and(|source| away.contains(&source))
            })
            .filter_map(|(_, named)| match named {
                Named::Head(head) => Some(head),
                Named::File(_) => None,
            })
            .collect();
        self.linked(heads, haul)?;
        let held = [(name, bytes), (head, checkpoint)];
        haul.fetched
            .extend(held.map(|(hash, bytes)| (hash, Kept::Held(bytes))));
        Ok(tree)
    }

    /// Fetches into `haul` those of `heads`, which links stamp, that neither
    /// the device nor `haul` holds, as [`Mirror::shown`] does, as far as the
    /// server holds them.
    fn linked(&self, heads: BTreeSet<Hash>, haul: &mut Haul) -> Result<()> {
        let heads = heads
            .into_iter()
            .filter(|head| !haul.has(head))
            .map(Named::Head)
            .collect();
        self.lacks(heads)?
            .into_iter()
            .try_for_each(|head| match self.shown(head, haul) {
                Err(e) if fatal(&e) => Err(e),
                _ => Ok(()),
            })
    }

    /// Streams file `file` from the server into `objects`, staged.
    /// If the disk has no room, it is streamed once more after the
    /// store makes some. Fails as the server lost only if reading it failed.
    fn staged(&self, file: Hash, objects: &Objects) -> Result<Staged> {
        let staged = match self.come(file, objects)? {
            Err(e) if e.kind() == ErrorKind::StorageFull => {
                self.ask(|store| {
                    store.clear();
                    Ok(())
                })?;
                self.come(file, objects)?
            },
            staged => staged,
        };
        staged.map_err(|e| {
            say!("sync: {file} cannot be staged: {e}");
            anyhow!(UNKEPT)
        })
    }

    /// Streams file `file` from the server into `objects`, or fails to keep
    /// it: from where it stopped, if part of it came before, and again from
    /// where the link is lost, as long as more of it comes each time. Fails
    /// itself if the server is lost, what came being held for the next pass.
    fn come(
        &self,
        file: Hash,
        objects: &Objects,
    ) -> Result<io::Result<Staged>> {
        let part = self
            .part
            .take()
            .filter(|part| part.hash() == file);
        let mut part = match part.map_or_else(|| objects.begin(file), Ok) {
            Err(e) => return Ok(Err(e)),
            Ok(part) => part,
        };
        let filled = loop {
            let from = part.held();
            match self.more(&mut part) {
                Err(e) if !lost(&e) || part.held() == from => {
                    self.part.replace(Some(part));
                    return Err(e);
                },
                Ok(filled) => break filled,
                Err(_) => {},
            }
        };
        Ok(filled.and_then(|()| part.done()))
    }

    /// Streams the rest of the file `part` is of into it, or fails to keep
    /// it, what a person waits for seen to in between. Fails itself if the
    /// server is lost, or refuses.
    fn more(&self, part: &mut Stage) -> Result<io::Result<()>> {
        let body = self
            .remote
            .stream(part.hash(), part.held())?;
        let known = part.held() - body.from();
        let mut coming = Coming {
            seen: Instant::now(),
            at: body.from(),
            mirror: self,
            body,
        };
        let mut again = coming.by_ref().take(known);
        let filled = io::copy(&mut again, &mut io::sink())
            .and_then(|_| part.fill(&mut coming));
        match filled {
            Err(e) if coming.body.cut() => Err(e.into()),
            filled => {
                let at = coming.at;
                self.landing
                    .update(|landing| landing.map(|(doc, n)| (doc, n + at)));
                Ok(filled)
            },
        }
    }

    /// What the file of the book whose root is `root` says of it, read from
    /// where `fetched` staged it, or else from the store, mapped rather than
    /// read; none if the root is no book's, or reading it ended the process
    /// before.
    fn facts(&self, root: &Body, fetched: &Fetched) -> Option<Facts> {
        let media = match root {
            Body::Epub(epub) => epub.media,
            Body::Pdf(pdf) => pdf.media,
            _ => return None,
        };
        let may = self.ask(move |store| Ok(store.reading().begun(media)));
        if may.is_ok_and(|may| may == Some(false)) {
            return None;
        }
        let staged = fetched
            .iter()
            .find(|(hash, _)| *hash == media);
        let bytes = match staged.map(|(_, kept)| kept) {
            Some(Kept::Staged(staged)) => {
                Bytes::new(map(&File::open(staged.path()).ok()?).ok()?)
            },
            Some(Kept::Held(bytes)) => Bytes::new(bytes.clone()),
            None => Bytes::new(
                self.ask(move |store| store.media(media))
                    .ok()??,
            ),
        };
        let facts = Facts::of(root, bytes);
        let _ = self.ask(move |store| {
            store.reading().ended(media);
            Ok(())
        });
        Some(facts)
    }

    /// Those of `named` the device lacks, or holds only in part.
    fn lacks(&self, named: Vec<Named>) -> Result<Vec<Hash>> {
        let why = "The store cannot say what it lacks.";
        self.need(why, move |store| Ok(store.lacks(&named)))
    }

    /// Tells the app of `doc`'s entry, if it changed: `meta`.
    fn filed(&self, doc: DocID, meta: Option<Meta>) {
        if let Some(meta) = meta {
            self.tell(News::Filed(doc, Box::new(meta)));
        }
    }

    /// Asks the store for what `act` makes of it, and waits however long that
    /// takes: the sync thread keeps nothing alive meanwhile, and a late
    /// answer read as none would drop a push or fail a question. Nothing if
    /// it failed, or if this thread is over.
    fn ask<T: Send + 'static>(
        &self,
        act: impl Fn(&mut Store) -> Result<T> + Send + 'static,
    ) -> Result<Option<T>> {
        self.once(move |store| store.roomy(act))
    }

    /// As [`Mirror::ask`], but `act` is tried once, whatever room there is.
    fn once<T: Send + 'static>(
        &self,
        act: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> Result<Option<T>> {
        docs::wait(&self.store, |reply| {
            self.task(move |store| reply.send(act(store)))
        })
    }

    /// The task to have the store do `act`, dropped, unanswered, if this
    /// thread is over by then.
    fn task(
        &self,
        act: impl FnOnce(&mut Store) -> Result<()> + Send + 'static,
    ) -> Task {
        let over = Arc::clone(&self.over);
        Task::Sync(Box::new(move |store| {
            match over.load(Ordering::SeqCst) {
                false => act(store),
                true => Ok(()),
            }
        }))
    }

    /// Has the store keep by `act` the last of what was fetched, once it
    /// knows how far the server's news went, as [`Mirror::believe`] does.
    /// Once: it makes room as it goes, and what it moved into place is not
    /// staged for a second try.
    fn fetched<T: Send + 'static>(
        &self,
        act: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let heard = self.remote.heard();
        let act = move |store: &mut Store| {
            store.roomy(|store| store.hear(heard))?;
            act(store)
        };
        self.once(move |store| store.fetched(act))?
            .ok_or_else(|| anyhow!(UNKEPT))
    }

    /// As [`Mirror::ask`], but failing, for this reason, without an answer.
    fn need<T: Send + 'static>(
        &self,
        why: &'static str,
        act: impl Fn(&mut Store) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.ask(act)?
            .ok_or_else(|| anyhow!(why))
    }

    /// Has the store do `act`, which records what the server just took or
    /// said it holds, once it knows the last item of the server's news by
    /// then. By that item a server put back to an earlier state is noticed:
    /// it may not hold that any more. While none is known, as of a server
    /// that never had any, each pass compares everything.
    fn believe(
        &self,
        act: impl Fn(&mut Store) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        let heard = self.remote.heard();
        self.need(UNKEPT, move |store| {
            store.hear(heard)?;
            act(store)
        })
    }

    /// Has the store do `act`, unless this thread is over by then, without
    /// waiting for it.
    fn keep(&self, act: impl Fn(&mut Store) -> Result<()> + Send + 'static) {
        let _ = self
            .store
            .send(self.task(|store| store.roomy(act)));
    }

    /// Tells the app `report`, unless this thread is over.
    fn tell(&self, news: News) {
        if !self.stale() {
            let _ = self.reports.send(news.into());
        }
    }

    /// Whether this thread is over: another runs in its place, or backing up
    /// stopped.
    fn stale(&self) -> bool {
        self.over.load(Ordering::SeqCst)
    }
}

impl Left {
    /// Notes `why` part of `doc` is missing, if it is, unless something
    /// failed before.
    fn missed(&mut self, doc: DocID, why: Option<String>) {
        let why = why.map(|why| (Some(doc), why));
        self.why = self.why.take().or(why);
    }

    /// Notes why `done`, of `doc` if of any, failed, if it did. Fails itself
    /// only if that ends the pass.
    fn noted(&mut self, doc: Option<DocID>, done: Result<()>) -> Result<()> {
        let Err(e) = done else {
            return Ok(());
        };
        if fatal(&e) {
            return Err(e);
        }
        let what = doc.map_or("all".to_owned(), |doc| doc.to_string());
        say!("sync: {what}: {e:#}");
        self.again |= passing(&e);
        self.why
            .get_or_insert_with(|| (doc, told(&e)));
        Ok(())
    }

    /// The same of news of `doc`, if of any, that could not be taken in, as
    /// `e` says: it is to be read again.
    fn waiting(&mut self, doc: Option<DocID>, e: Error) -> Result<()> {
        self.waits = true;
        self.noted(doc, Err(e))
    }
}

impl Coming<'_> {
    /// Tells how far the document this is of has come back, if it is one that
    /// does.
    fn told(&self) {
        let landing = self.mirror.landing.get();
        if let Some(((doc, here), whole)) = landing.zip(self.body.whole()) {
            let far = (here + self.at, here + whole);
            self.mirror
                .tell(News::Coming(doc, far));
        }
    }
}

impl Read for Coming<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if self.seen.elapsed() >= GLANCE {
            self.told();
            self.mirror.meanwhile();
            self.seen = Instant::now();
        }
        let read = self.body.read(bytes)?;
        self.at += read as u64;
        Ok(read)
    }
}

impl Haul {
    /// What `done` fetched; or nothing, and why noted, the first time, if it
    /// cannot be had. Fails if trying again may do, or if that ends the
    /// pass.
    fn had<T>(&mut self, done: Result<T>) -> Result<Option<T>> {
        let e = match done {
            Ok(fetched) => return Ok(Some(fetched)),
            Err(e) => e,
        };
        if fatal(&e) || passing(&e) {
            return Err(e);
        }
        say!("sync: passed over: {e:#}");
        self.missed
            .get_or_insert_with(|| told(&e));
        Ok(None)
    }

    /// Whether object `hash` was fetched.
    fn has(&self, hash: &Hash) -> bool {
        self.fetched
            .iter()
            .any(|(fetched, _)| fetched == hash)
    }
}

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
        self.told
            .retain(|ticket| listed.contains(&(*ticket, false)));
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

    /// Whether question `key` was never asked.
    fn fresh(&self, key: &Listed) -> bool {
        !self.due.contains_key(key)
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
/// `urgent` saying whether the store lists questions or wants documents back:
/// after a failed pass, `backoff`, but no more than [`WAITING`] while it
/// does; else until `next`, when a question or the pull is next due.
fn wait(
    failed: bool,
    backoff: Duration,
    urgent: bool,
    next: Duration,
) -> Duration {
    match (failed, urgent) {
        (true, true) => backoff.min(WAITING),
        (true, false) => backoff,
        (false, _) => next,
    }
}

/// What `work` comes to; if it panics, that it failed, the log saying why.
fn caught<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        let why = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref().copied());
        say!("sync: panicked: {}", why.unwrap_or_default());
        bail!("Stepanova failed as it synced.")
    })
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

/// Why an object whose bytes are as named does not decode, as `e` says.
fn newer(e: codec::Error) -> Error {
    say!("sync: not read: {e}");
    anyhow!(NEWER)
}

/// Whether `done` went well; if not, says why, as of `what`, and passes over
/// it, unless it ends the pass.
fn tolerate(done: Result<()>, what: impl fmt::Display) -> Result<bool> {
    let Err(e) = done else {
        return Ok(true);
    };
    if fatal(&e) {
        return Err(e);
    }
    say!("sync: {what}: {e:#}");
    Ok(false)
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
            Item::Moved {
                line: Line::Entry(doc),
                to,
            } => docs.entry(doc).or_default().entry = Some(to),
            Item::Deleted(doc) => {
                let latest = Latest {
                    deleted: true,
                    ..Latest::default()
                };
                docs.insert(doc, latest);
            },
            Item::Moved {
                line: Line::Config(_) | Line::Content(_),
                ..
            }
            | Item::Card { .. }
            | Item::Ran { .. } => {},
        });
    docs
}

/// What `items` say routines on for `device` asked, and is answered.
fn ran(items: &[Item], device: DeviceID) -> Vec<Asked> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Ran { device: on, ask } if *on == device => Some(*ask),
            _ => None,
        })
        .collect()
}

/// The versions of `line` the server at `remote` holds from `from` on, or
/// from its latest.
pub(crate) fn versions(
    remote: &Remote,
    line: Line,
    from: Option<Hash>,
) -> Result<Vec<(Hash, Head)>> {
    match remote.ask(Request::Versions { line, from })? {
        Response::Versions(versions) => Ok(versions),
        other => bail!("Unexpected answer: {other:?}"),
    }
}

/// The versions of how `device` was set that the server at `remote` holds
/// from version `from` on, with what each says.
pub(crate) fn older(
    remote: &Remote,
    device: DeviceID,
    from: Hash,
) -> Result<Vec<Past>> {
    let line = Line::Config(device);
    versions(remote, line, Some(from))?
        .into_iter()
        .map(|(_, head)| {
            let profile = open(&remote.get(head.tree)?).map_err(newer)?;
            Ok(Past { profile, head })
        })
        .collect()
}

/// Runs `offer` until it says there is no more, a few times at most.
fn settled(offer: impl Fn() -> Result<bool>) -> Result<()> {
    iter::repeat_with(offer)
        .take(OFFERS)
        .find(|offered| !matches!(offered, Ok(true)))
        .unwrap_or_else(|| Err(anyhow!(UNSETTLED)))
        .map(drop)
}

/// Fails unless `response` says the server took what it was sent.
fn taken(response: Response) -> Result<()> {
    match response {
        Response::Conflict { head } => bail!("The server holds {head:?}."),
        Response::Ack { .. } => Ok(()),
        other => bail!("Unexpected answer: {other:?}"),
    }
}

/// Says hello to the server at `remote` as `device`, which `heard` that item
/// of its news last: the server's hello, which names that item too if its
/// news holds it, and the protocol both speak. Fails as [`Unheard`] if it answers, but not as a server
/// this build can talk to; as refused if it is not the server the device
/// trusts.
pub(crate) fn greet(
    remote: &Remote,
    device: DeviceID,
    heard: Option<NewsID>,
) -> Result<(Hello, u16)> {
    let ours = Hello {
        heard,
        ..Hello::ours(device)
    };
    let theirs = match remote.ask(Request::Hello(ours.clone())) {
        Ok(Response::Hello(theirs)) => theirs,
        Ok(other) => {
            say!("sync: not a hello: {other:?}");
            let why = "The server did not say hello.".to_owned();
            return Err(Unheard(why).into());
        },
        Err(e) if lost(&e) || e.is::<Refused>() => return Err(e),
        Err(e) => return Err(Unheard(format!("{e:#}")).into()),
    };
    let Some(spoken) = ours.agree(&theirs) else {
        let why = match theirs.protocol.1 < PROTOCOL.0 {
            true => OLDER,
            false => "This tablet needs a newer Stepanova.",
        };
        return Err(Unheard(why.to_owned()).into());
    };
    Ok((theirs, spoken))
}

/// What `ask` has of the server at `remote`, once it said hello to `device`,
/// or why nothing, as a person reads it: it may speak no protocol as new as
/// `needs`.
pub(crate) fn aside<T>(
    remote: &Remote,
    (device, needs): (DeviceID, u16),
    ask: impl FnOnce(&Remote) -> Result<T>,
) -> Result<T, String> {
    greet(remote, device, None)
        .and_then(|(_, spoken)| match spoken < needs {
            true => Err(Unheard(OLDER.to_owned()).into()),
            false => ask(remote),
        })
        .map_err(|e| told(&e))
}

/// What the server at `remote`, once it said hello, finds of what is `sought`.
pub(crate) fn find(remote: &Remote, sought: &Sought) -> Result<Response> {
    let text = sought.words.clone();
    remote.ask(match sought.docs.clone() {
        Some(docs) => Request::Find { text, docs },
        None => Request::Search(text),
    })
}

#[cfg(test)]
pub(crate) mod trial;

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    use crate::os::net::UNTRUSTED;

    use crate::ports::Ports;
    use crate::ports::Query;

    use stepanova_core::richtext::Block;
    use stepanova_core::wire::Address;
    use stepanova_core::wire::Erased;
    use stepanova_core::wire::Held;

    use stepanova_core::wire::NOT_PAIRED;

    use std::env;
    use std::fs;
    use std::io::BufRead;
    use std::io::BufReader;
    use std::io::Read;
    use std::io::Write;
    use std::iter;
    use std::net::TcpListener;
    use std::net::TcpStream;
    use std::path::Path;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::OnceLock;
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::AtomicU64;
    use std::sync::atomic::Ordering;
    use std::thread;
    use std::thread::JoinHandle;
    use std::time::Duration;
    use std::time::Instant;

    use stepanova_core::codec::seal;
    use stepanova_core::digest::Print;
    use stepanova_core::edit::Edit;
    use stepanova_core::entry::Fact;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Pdf;
    use stepanova_core::glyph::Tree;
    use stepanova_core::hash::Hash;
    use stepanova_core::meta::Card;
    use stepanova_core::meta::Change;
    use stepanova_core::meta::Meta;
    use stepanova_core::pack::daily;
    use stepanova_core::portal::Buffer;
    use stepanova_core::profile::Profile;
    use stepanova_core::routine::Hours;
    use stepanova_core::routine::Routine;
    use stepanova_core::session;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Params;
    use stepanova_core::session::Tier;
    use stepanova_core::version::Bump;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Item;
    use stepanova_core::wire::Message;
    use stepanova_core::wire::Spent;
    use stepanova_pdf::pack::letter;
    use stepanova_server::Agent;
    use stepanova_server::Answerer;
    use stepanova_server::Service;
    use stepanova_server::agent::Prompt;
    use stepanova_server::claude::Completion;
    use stepanova_server::claude::Models;
    use stepanova_server::http;
    use stepanova_server::reply::Formula;
    use stepanova_server::reply::each;
    use tempfile::tempdir;
    use tokio::runtime::Runtime;

    use crate::canvas::session::test::stroke;
    use crate::os::random::fresh;
    use crate::ports::Loaded;
    use crate::store::docs::Minting;
    use crate::store::docs::Reply;
    use crate::store::docs::Written;
    use crate::store::docs::tell;

    /// A server on a free loopback port, and its address.
    pub(crate) fn served(dir: &Path) -> (Arc<Service>, Address) {
        serving(Service::open(dir).unwrap())
    }

    /// `service` served on a free local port, and its address.
    fn serving(service: Service) -> (Arc<Service>, Address) {
        listening(service.opened())
    }

    /// `service`, answering only the devices paired with it, served on a
    /// free local port, and its address.
    pub(crate) fn listening(service: Service) -> (Arc<Service>, Address) {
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
        let written = Written {
            tree: holding(png),
            next: seq + 1,
            seq,
        };
        store
            .send(Task::Checkpoint { written, doc })
            .unwrap();
    }

    /// A book of file `media`, its pages blank.
    fn holding(media: Hash) -> Tree {
        let arrange = Arrange::Column;
        Tree::leaf(GlyphID::ROOT, Body::Pdf(Pdf { media, arrange }))
    }

    /// Asks the store for `task`, and waits for its answer however long it
    /// takes: the sync thread keeps nothing alive meanwhile, and a late
    /// answer read as none would drop a push or fail a question.
    pub(super) fn ask<T>(
        store: &Sender<Task>,
        task: impl FnOnce(Reply<T>) -> Task,
    ) -> Result<Option<T>> {
        docs::ask(store, task)
    }

    /// What `act` makes of `store`, asked as a sync thread asks it.
    pub(super) fn made<T: Send + 'static>(
        store: &Sender<Task>,
        act: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> Option<T> {
        ask(store, |reply| {
            Task::Sync(Box::new(move |store| reply.send(act(store))))
        })
        .unwrap()
    }

    /// The document `doc` as the store loads it.
    pub(super) fn load(store: &Sender<Task>, doc: DocID) -> Loaded {
        let opens = true;
        ask(store, |reply| Task::Load { reply, opens, doc })
            .unwrap()
            .unwrap()
    }

    /// What `made` makes, asked until it does, or a while passes.
    pub(super) fn until<T>(mut made: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(20);
        iter::repeat_with(|| {
            assert!(Instant::now() < deadline, "it never came");
            thread::sleep(Duration::from_millis(20));
            made()
        })
        .find_map(|made| made)
        .unwrap()
    }

    /// Waits until the store has nothing left to push for `doc`.
    fn settled(store: &Sender<Task>, doc: DocID) {
        until(|| {
            outbox(store, doc)
                .is_none()
                .then_some(())
        });
    }

    /// A thread, waited for once this is dropped.
    pub(crate) struct Keeper(Option<JoinHandle<()>>);

    impl Drop for Keeper {
        fn drop(&mut self) {
            let _ = self.0.take().map(JoinHandle::join);
        }
    }

    /// A store in `dir` on a thread of its own: its thread, ending once
    /// nothing holds its line, its line and its device.
    pub(crate) fn kept(dir: &Path) -> (Keeper, Sender<Task>, DeviceID) {
        keeping(Store::open(dir).unwrap())
    }

    /// The same of `store`.
    pub(crate) fn keeping(store: Store) -> (Keeper, Sender<Task>, DeviceID) {
        let device = store.device();
        let (tasks, inbox) = channel();
        let keeper = thread::spawn(move || store.run(inbox));
        (Keeper(Some(keeper)), tasks, device)
    }

    /// A new note titled `title` holding file `bytes`, checkpointed once:
    /// the note and the file.
    pub(crate) fn written(
        store: &Sender<Task>,
        title: &str,
        bytes: Vec<u8>,
    ) -> (DocID, Hash) {
        let doc = fresh();
        let meta = Meta::new(title.into(), Stamp(1));
        store
            .send(Task::Create {
                written: Written::of(&Doc::new(Body::Canvas), 0),
                meta,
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
    pub(crate) fn mirrored(
        base: &Address,
        store: &Sender<Task>,
        device: DeviceID,
    ) -> Mirror {
        hearing(base, store, device).0
    }

    /// As [`mirrored`], and what the sync thread reports.
    pub(super) fn hearing(
        base: &Address,
        store: &Sender<Task>,
        device: DeviceID,
    ) -> (Mirror, Receiver<Report>) {
        let (reports, heard) = channel();
        let remote = Remote::new(base);
        (
            Mirror::new(remote, store.clone(), reports, device),
            heard,
        )
    }

    /// Mints version `n` of `doc`, its tree naming file `png`.
    fn minted(
        store: &Sender<Task>,
        (doc, png): (DocID, Hash),
        n: u8,
    ) -> Vec<Mint> {
        let minting = Minting {
            written: Written {
                tree: holding(png),
                seq: 1 + u64::from(n),
                next: 3,
            },
            print: Print::new([n; 32]),
            message: format!("Version {n}"),
            bump: Bump::Minor,
        };
        ask(store, |reply| Task::Mint {
            reply,
            minting,
            doc,
        })
        .unwrap()
        .unwrap()
    }

    /// One pass of `mirror`, as `command` says.
    pub(crate) fn passed(mirror: &Mirror, command: Command) -> Result<()> {
        mirror.fresh(command).map(drop)
    }

    impl Mirror {
        /// One pass as `command` says, every question due.
        pub(super) fn fresh(&self, command: Command) -> Result<Left> {
            self.pace.take();
            self.pass(command)
        }
    }

    /// A server in `dir` whose agent answers with `answerer`, drawing each
    /// formula as its LaTeX: the server, and its base URL.
    pub(super) fn agent(
        dir: &Path,
        answerer: Answerer,
    ) -> (Arc<Service>, Address) {
        let draw = each(|tex| {
            Some(Formula {
                svg: tex.as_bytes().to_vec(),
                height: Sp(5),
                width: Sp(9),
                depth: Sp(1),
            })
        });
        let agent = Agent::new(answerer, Models::all("model"));
        let service = Service::open(&dir.join("server"))
            .unwrap()
            .answering(agent)
            .drawing(draw);
        serving(service)
    }

    /// An agent answering `markdown` at once, labelled as asked.
    pub(super) fn answering(markdown: &'static str) -> Answerer {
        Arc::new(move |_: &Prompt, _: &AtomicBool| {
            Ok(Completion {
                cut: false,
                markdown: markdown.into(),
                model: "model".into(),
                spent: Spent::default(),
            })
        })
    }

    /// A new session in `store`, its one turn open: the session, and what
    /// it holds.
    fn opened(store: &Sender<Task>) -> (DocID, Doc) {
        let doc = fresh();
        let width = Sp(1 << 24);
        let mut live = session::new(width);
        let ink = Edit::insert(
            GlyphID(1),
            0,
            Tree::leaf(GlyphID(2), Body::Stroke(stroke(100))),
        );
        live.apply(&ink).unwrap();
        store
            .send(Task::Create {
                meta: Meta::new("Session".into(), Stamp(1)),
                written: Written::of(&live, 0),
                doc,
            })
            .unwrap();
        (doc, live)
    }

    /// Cuts the turn of session `doc`, held in `store` as `live`, with
    /// `params`, journaled as record `seq` and checkpointed: the version.
    fn recut(
        store: &Sender<Task>,
        doc: DocID,
        live: &mut Doc,
        params: Params,
        seq: u64,
    ) -> Hash {
        let edit = session::close(live, params).unwrap();
        live.apply(&edit).unwrap();
        store
            .send(Task::Journal { edit, doc, seq })
            .unwrap();
        ask(store, |reply| Task::Stamp {
            written: Written::of(live, seq),
            reply,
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

    /// A new session in `store`, and the question it sent, from its first
    /// cut.
    pub(super) fn asking(store: &Sender<Task>) -> (Asked, Doc) {
        let (doc, mut live) = opened(store);
        let head = recut(store, doc, &mut live, Params::default(), 1);
        (sent(store, doc, &mut live, head, 2), live)
    }

    /// Whether an answer, or its failure, is among what `answers` holds.
    fn told(answers: &Receiver<Report>) -> bool {
        answers
            .try_iter()
            .any(|report| matches!(report, Report::News(News::Answered(..))))
    }

    /// The first of `reports` to come that `of` makes something of.
    fn first<T>(
        reports: &Receiver<Report>,
        of: impl Fn(Report) -> Option<T>,
    ) -> Option<T> {
        let within = Duration::from_secs(20);
        iter::from_fn(|| reports.recv_timeout(within).ok()).find_map(of)
    }

    /// Passes of `mirror`, the first as `command` says, until it reports an
    /// answer: the answer reported.
    fn reported(
        mirror: &Mirror,
        command: Command,
        answers: &Receiver<Report>,
    ) -> (Asked, JobState) {
        passed(mirror, command).unwrap();
        until(|| {
            passed(mirror, Command::Look).unwrap();
            answers
                .try_iter()
                .find_map(|report| match report {
                    Report::News(News::Answered(asked, state)) => {
                        Some((asked, state))
                    },
                    _ => None,
                })
        })
    }

    /// What the store would push of `doc`.
    fn outbox(store: &Sender<Task>, doc: DocID) -> Option<Outbox> {
        made(store, move |store| store.outbox(doc)).flatten()
    }

    /// Has `store` take the latest version of the entry of `doc` as taken by
    /// the server.
    fn entered(store: &Sender<Task>, doc: DocID) {
        made(store, move |store| {
            let draft = store
                .draft(doc)?
                .expect("something to send");
            store.entered(doc, draft.to)
        })
        .expect("room for it");
    }

    /// What the server `service` says of `doc`, if anything.
    fn carded(service: &Arc<Service>, doc: DocID) -> Option<Card> {
        fed(service)
            .into_iter()
            .find_map(|item| match item {
                Item::Card { card, doc: named } if named == doc => Some(*card),
                _ => None,
            })
    }

    /// All the server `service` tells the devices paired with it.
    pub(super) fn fed(service: &Arc<Service>) -> Vec<Item> {
        match service.handle(Request::News(None)) {
            Response::News { items, .. } => items.items,
            other => panic!("no news: {other:?}"),
        }
    }

    /// Points `doc` at `head` on `service`, from `base`.
    fn moved(
        service: &Arc<Service>,
        doc: DocID,
        (base, head): (Option<Hash>, Option<Hash>),
    ) {
        let taken = service.handle(Request::Move {
            line: Line::Content(doc),
            from: base,
            to: head,
        });
        assert!(matches!(taken, Response::Ack { .. }), "{taken:?}");
    }

    /// Has the entry of `doc` on `service` say `card`, by another tablet.
    fn described(service: &Arc<Service>, doc: DocID, card: Card) {
        let line = Line::Entry(doc);
        let asked = Request::Versions { from: None, line };
        let Response::Versions(versions) = service.handle(asked) else {
            panic!("its versions");
        };
        let from = versions
            .first()
            .map(|(latest, _)| *latest);
        let time = Stamp(2);
        let to = Sent { card, time }
            .objects(DeviceID::new([7; 16]), from)
            .map(|bytes| {
                let hash = Hash::of(&bytes);
                assert!(service.put(hash, &bytes).unwrap());
                hash
            })
            .last()
            .copied();
        let taken = service.handle(Request::Move { from, line, to });
        assert!(matches!(taken, Response::Ack { .. }), "{taken:?}");
    }

    /// `ask`, as `device` sends it.
    fn seek(device: DeviceID, ask: Asked) -> Request {
        Request::Seek {
            behind: Vec::new(),
            device,
            ask,
        }
    }

    /// Where the server or the device keeping its files in `root` keeps
    /// object `hash`.
    pub(super) fn object(root: &Path, hash: Hash) -> PathBuf {
        Objects::beside(&root.join("objects")).path(&hash)
    }

    /// The head the server `service` holds of `doc`, if any.
    pub(crate) fn held(service: &Arc<Service>, doc: DocID) -> Option<Hash> {
        latest(fed(service))
            .remove(&doc)
            .filter(|latest| !latest.deleted)
            .and_then(|latest| latest.head)
    }

    /// A server in the clear that has `serve` see to each connection, one
    /// after the other, and is gone once that is done with them; its address.
    pub(super) fn clear(
        serve: impl FnMut(TcpStream) -> Option<()> + Send + 'static,
    ) -> Address {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            listener
                .incoming()
                .map_while(Result::ok)
                .try_for_each(serve)
        });
        Address {
            secure: false,
            ..Address::from(address)
        }
    }

    /// One answering the request numbered `n`, from 0, with what `answers`
    /// makes of both, and gone once that is nothing; its address.
    fn faked(
        mut answers: impl FnMut(usize, Option<Message>) -> Option<Response>
        + Send
        + 'static,
    ) -> Address {
        let mut asked = 0..;
        clear(move |stream| {
            let body = request(&stream).map(|(.., body)| body);
            let request = open::<Message>(&body.unwrap_or_default()).ok();
            let answer = answers(asked.next()?, request)?;
            let answer = Message::Response(answer, Some(TOLD));
            respond(&stream, 200, &seal(&answer));
            Some(())
        })
    }

    /// A faked server that knows nothing and takes nothing, but for what
    /// `answers` makes of a request.
    fn refusing(
        mut answers: impl FnMut(&Request) -> Option<Response> + Send + 'static,
    ) -> Address {
        let refused = || Some(Response::refused(Again::Never, "No."));
        faked(move |_, request| {
            let Some(Message::Request(request)) = request else {
                return refused();
            };
            answers(&request).or_else(|| match request {
                Request::Versions { .. } => {
                    Some(Response::Versions(Vec::new()))
                },
                Request::Have(_) => Some(Response::Missing(Vec::new())),
                Request::Hello(_) => Some(hello(PROTOCOL)),
                Request::News(_) => Some(Response::News {
                    items: Vec::new().into(),
                    last: None,
                }),
                _ => refused(),
            })
        })
    }

    /// The last item of a faked server's news.
    const TOLD: NewsID = NewsID::new([9; 16]);

    /// What a faked server says hello with, speaking `protocol`.
    fn hello(protocol: (u16, u16)) -> Response {
        Response::Hello(Hello {
            heard: Some(TOLD),
            protocol,
            ..Hello::ours(DeviceID::new([9; 16]))
        })
    }

    /// A server that says hello, then gives `answers`, one each, and is
    /// then gone; its address.
    pub(crate) fn greeting(answers: Vec<Response>) -> Address {
        let mut answers = iter::once(hello(PROTOCOL)).chain(answers);
        faked(move |_, _| answers.next())
    }

    /// The request that came over `stream`: its path, whether it is a put,
    /// and its body.
    pub(super) fn request(
        stream: &TcpStream,
    ) -> Option<(String, bool, Vec<u8>)> {
        let mut reader = BufReader::new(stream);
        let head: Vec<String> = iter::from_fn(|| {
            let mut line = String::new();
            reader.read_line(&mut line).ok()?;
            (!line.trim().is_empty()).then_some(line)
        })
        .collect();
        let mut first = head.first()?.split(' ');
        let (method, path) = (first.next()?, first.next()?.to_owned());
        let length = head.iter().find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length:")?
                .trim()
                .parse()
                .ok()
        });
        let mut body = vec![0; length.unwrap_or(0)];
        reader.read_exact(&mut body).ok()?;
        Some((path, method == "PUT", body))
    }

    /// Answers on `stream` with `code` and `body`, after which it closes.
    pub(super) fn respond(mut stream: &TcpStream, code: u16, body: &[u8]) {
        let length = body.len();
        let head = format!(
            "HTTP/1.1 {code} Done\r\nContent-Length: {length}\r\n\
             Connection: close\r\n\r\n"
        );
        let _ = stream
            .write_all(head.as_bytes())
            .and_then(|()| stream.write_all(body));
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
        let dir = tempdir().unwrap();
        let (service, base) = agent(dir.path(), answering("Yes."));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, mut live) = opened(&tasks);
        let first = Params {
            effort: Effort::Low,
            tier: Tier::Fast,
        };
        let v1 = recut(&tasks, doc, &mut live, first, 1);
        let quiet = mirrored(&base, &tasks, device);
        passed(&quiet, Command::Sync).unwrap();
        assert_eq!(
            held(&service, doc),
            Some(v1),
            "the first cut backed up"
        );
        let second = Params {
            effort: Effort::High,
            tier: Tier::Strongest,
        };
        let v2 = recut(&tasks, doc, &mut live, second, 2);
        let asked = sent(&tasks, doc, &mut live, v2, 3);
        let (mirror, answers) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Look).unwrap();
        let early: Vec<Report> = answers
            .try_iter()
            .filter(|report| {
                !matches!(
                    report,
                    Report::News(News::Synced(..) | News::Link(_))
                )
            })
            .collect();
        let waits = |report: &Report| match report {
            Report::News(News::Backing(at, waits)) => *at == asked && *waits,
            _ => false,
        };
        assert!(waits(&early[0]), "it is said to wait");
        assert_eq!(
            held(&service, doc),
            Some(v2),
            "pushed as it waits"
        );
        let answered = reported(&mirror, Command::Look, &answers);
        let (_, JobState::Done(answer)) = answered else {
            panic!("an answer: {answered:?}");
        };
        assert_eq!(
            answer.label, "model, strongest, high",
            "the answer is to the question the turn shows"
        );
    }

    #[test]
    fn what_a_routine_asked_meanwhile_comes_with_the_news() {
        let dir = tempdir().unwrap();
        let (service, base) = agent(dir.path(), answering("It rose."));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let [doc, second] = [(); 2].map(|()| opened(&tasks).0);
        let (mirror, answers) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let routine = |session, on| Routine {
            hours: Hours::At(vec![0, 720]),
            on: Some(on),
            session,
            ..daily()
        };
        let put = |bytes: Vec<u8>| {
            let hash = Hash::of(&bytes);
            mirror
                .remote
                .put(hash, &bytes)
                .unwrap();
            hash
        };
        let other = DeviceID::new([7; 16]);
        [(doc, device), (second, other)]
            .into_iter()
            .for_each(|(session, on)| {
                let profile = Profile {
                    routines: vec![routine(session, on)],
                    ..Profile::default()
                };
                let head = Head {
                    tree: put(seal(&profile)),
                    time: Stamp(1),
                    parent: None,
                    device: on,
                    next: 0,
                };
                let moved = service.handle(Request::Move {
                    line: Line::Config(on),
                    to: Some(put(seal(&head))),
                    from: None,
                });
                assert!(matches!(moved, Response::Ack { .. }));
            });
        service.attend();
        until(|| (runs(&service) == 2).then_some(()));
        let list = dir
            .path()
            .join("device")
            .join("asking");
        fs::create_dir(&list).unwrap();
        let _ = passed(&mirror, Command::Sync);
        fs::remove_dir(&list).unwrap();
        passed(&mirror, Command::Sync).unwrap();
        let named = made(&tasks, |store| store.questions())
            .unwrap()
            .asking;
        assert_eq!(
            named.len(),
            1,
            "not lost as the list could not be kept"
        );
        let (asked, state) = reported(&mirror, Command::Sync, &answers);
        assert!(asked.routine());
        assert_eq!(asked.doc, doc);
        let JobState::Done(answer) = state else {
            panic!("an answer: {state:?}");
        };
        assert!(
            answer
                .reply
                .source
                .ends_with("It rose.")
        );
        let listed = || {
            made(&tasks, |store| store.questions())
                .unwrap()
                .asking
        };
        assert_eq!(listed(), [asked], "until it is in the session");
        tasks
            .send(Task::Taken(doc, asked.ticket))
            .unwrap();
        passed(&mirror, Command::Sync).unwrap();
        assert!(
            listed().is_empty(),
            "nor what is on for another tablet"
        );
    }

    /// Of how many runs the news of `service` tells.
    fn runs(service: &Arc<Service>) -> usize {
        let Response::News { items, .. } = service.handle(Request::News(None))
        else {
            panic!("news");
        };
        let ran = |item: &&Item| matches!(item, Item::Ran { .. });
        items
            .items
            .iter()
            .filter(ran)
            .count()
    }

    #[test]
    fn all_is_synced_only_once_the_server_has_every_question() {
        let dir = tempdir().unwrap();
        let yes = || answering("Yes.");
        let (ending, first) = agent(&dir.path().join("first"), yes());
        let (_service, second) = agent(&dir.path().join("second"), yes());
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        asking(&tasks);
        ending.halt();
        let synced = |base: &Address| {
            let (mirror, heard) = hearing(base, &tasks, device);
            passed(&mirror, Command::Sync).unwrap();
            heard
                .try_iter()
                .any(|report| matches!(report, Report::News(News::Synced(..))))
        };
        assert!(
            !synced(&first),
            "sent, but the server takes no question"
        );
        assert!(synced(&second), "asked, answered or not");
    }

    #[test]
    fn a_question_is_asked_whatever_history_the_device_keeps() {
        let dir = tempdir().unwrap();
        let (_service, base) = agent(dir.path(), answering("Yes."));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (asked, live) = asking(&tasks);
        let doc = asked.doc;
        let stamp = |seq| {
            ask(&tasks, |reply| Task::Stamp {
                written: Written::of(&live, seq),
                reply,
                doc,
            })
            .unwrap()
            .unwrap()
        };
        let between = stamp(2);
        stamp(2);
        let name = between.to_string();
        let objects = dir
            .path()
            .join("device")
            .join("objects");
        fs::remove_file(
            objects
                .join(&name[..2])
                .join(&name),
        )
        .unwrap();
        let (mirror, answers) = hearing(&base, &tasks, device);
        let answered = reported(&mirror, Command::Sync, &answers);
        let (found, JobState::Done(_)) = answered else {
            panic!("answered, a checkpoint between swept: {answered:?}");
        };
        assert_eq!(found, asked);
    }

    #[test]
    fn an_answer_whose_figures_cannot_be_fetched_waits() {
        let dir = tempdir().unwrap();
        let (service, base) = agent(dir.path(), answering("It is $x$."));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (asked, _) = asking(&tasks);
        let (mirror, answers) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let job = || service.handle(seek(device, asked));
        let answer = until(|| match job() {
            Response::Job(JobState::Done(answer)) => Some(answer),
            _ => None,
        });
        let objects = dir
            .path()
            .join("server")
            .join("objects");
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
        passed(&mirror, Command::Look).unwrap();
        let told = told(&answers);
        assert!(
            !told,
            "neither failed nor answered without its figures"
        );
        assert!(matches!(job(), Response::Job(JobState::Done(_))));
    }

    #[test]
    fn a_deleted_sessions_running_question_is_taken_back() {
        let dir = tempdir().unwrap();
        let answerer: Answerer = Arc::new(|_: &Prompt, stop: &AtomicBool| {
            let until = Instant::now() + Duration::from_secs(20);
            while !stop.load(Ordering::Relaxed) && Instant::now() < until {
                thread::sleep(Duration::from_millis(5));
            }
            Ok(Completion {
                cut: false,
                markdown: "Paid for, unread.".into(),
                model: "model".into(),
                spent: Spent::default(),
            })
        });
        let (service, base) = agent(dir.path(), answerer);
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (asked, _) = asking(&tasks);
        let doc = asked.doc;
        let (mirror, answers) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let job = || service.handle(seek(device, asked));
        assert_eq!(
            job(),
            Response::Job(JobState::Running),
            "pushed, then asked, in one pass"
        );
        tasks
            .send(Task::Delete { doc })
            .unwrap();
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(
            job(),
            Response::Job(JobState::Cancelled),
            "taken back"
        );
        passed(&mirror, Command::Look).unwrap();
        let told = told(&answers);
        assert!(
            !told,
            "nothing reported of a session that is gone"
        );
    }

    #[test]
    fn a_pass_that_panics_is_one_that_failed() {
        let listed: [u8; 2] = [1, 2];
        let failed = [
            caught(|| Ok(listed[listed.len()])),
            caught(|| panic!("said")),
        ];
        assert!(failed.iter().all(Result::is_err));
        assert_eq!(caught(|| Ok(listed.len())).unwrap(), 2);
    }

    #[test]
    fn a_note_the_device_could_not_delete_stays_on_the_server() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let device = dir.path().join("device");
        let (_keeper, tasks, id) = kept(&device);
        let (doc, _) = written(&tasks, "Kept", letter(1));
        let (mirror, _heard) = hearing(&base, &tasks, id);
        passed(&mirror, Command::Sync).unwrap();
        let head = held(&service, doc);
        assert!(head.is_some());
        fs::create_dir(device.join("deleting")).unwrap();
        tasks
            .send(Task::Delete { doc })
            .unwrap();
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(held(&service, doc), head);
        load(&tasks, doc);
    }

    #[test]
    fn a_question_restored_on_another_device_is_left_to_its_sender() {
        let dir = tempdir().unwrap();
        let (_service, base) = agent(dir.path(), answering("Yes."));
        let (_keeper, one, first) = kept(&dir.path().join("one"));
        let (asked, live) = asking(&one);
        let doc = asked.doc;
        ask(&one, |reply| Task::Stamp {
            written: Written::of(&live, 2),
            reply,
            doc,
        })
        .unwrap()
        .unwrap();
        let pushing = mirrored(&base, &one, first);
        passed(&pushing, Command::Sync).unwrap();
        let (_other, two, second) = kept(&dir.path().join("two"));
        let (mirror, answers) = hearing(&base, &two, second);
        passed(&mirror, Command::Sync).unwrap();
        passed(&mirror, Command::Look).unwrap();
        assert!(
            load(&two, doc)
                .doc
                .turn(asked.turn)
                .is_some(),
            "restored"
        );
        let listed = made(&two, |store| store.questions()).unwrap();
        assert!(
            listed.asking.is_empty(),
            "not its question to ask"
        );
        let told = told(&answers);
        assert!(!told, "nor to seal");
        let (sender, answers) = hearing(&base, &one, first);
        let answered = reported(&sender, Command::Look, &answers);
        assert!(
            matches!(answered, (at, JobState::Done(_)) if at == asked),
            "its sender's: {answered:?}"
        );
    }

    #[test]
    fn unreadable_question_lists_stop_no_pass_and_keep_no_deleted_note() {
        let dir = tempdir().unwrap();
        let (service, base) = served(dir.path());
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, _) = opened(&tasks);
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        assert!(held(&service, doc).is_some(), "backed up");
        fs::write(dir.path().join("device/asking"), [0xff, 0xfe]).unwrap();
        tasks
            .send(Task::Delete { doc })
            .unwrap();
        let listed = made(&tasks, |store| store.questions());
        assert_eq!(listed, None, "the lists cannot be read");
        let folder = dir
            .path()
            .join("device/docs")
            .join(doc.to_string());
        assert!(!folder.exists(), "the note is gone all the same");
        passed(&mirror, Command::Sync).expect("the pass goes on");
        let items = fed(&service);
        assert_eq!(
            items.last(),
            Some(&Item::Deleted(doc)),
            "and on the server"
        );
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
    fn a_server_this_build_cannot_talk_to_shows_the_link_down() {
        let dir = tempdir().unwrap();
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (mirror, heard) = hearing(
            &faked(|_, _| Some(hello((99, 99)))),
            &tasks,
            device,
        );
        let _commands = mirror.spawn();
        let link = heard
            .recv_timeout(Duration::from_secs(10))
            .ok();
        assert!(
            matches!(
                link,
                Some(Report::News(News::Link(Reach::Unheard(_))))
            ),
            "cannot be talked to"
        );
    }

    #[test]
    fn a_query_is_answered_by_the_server_paired_with_apart_from_backing_up() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (reports, heard) = channel();
        let mut ports = Ports::new(channel().0, tasks.clone(), channel().0)
            .reporting(reports, device);
        let sought = Sought {
            docs: Some(vec![DocID::new([7; 16])]),
            words: "outer".into(),
        };
        let search = Query::Search(sought);
        let answer = || {
            first(&heard, |report| match report {
                Report::News(News::Queried(query, answer)) => {
                    Some((query, answer))
                },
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
        ports.connect(&bond);
        ports.query(search.clone());
        let found = (search, Ok(Response::Hits(Vec::new())));
        assert_eq!(
            answer(),
            Some(found),
            "asked of the server paired with"
        );
    }

    #[test]
    fn what_is_let_go_of_goes_from_the_server_and_a_document_comes_back() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let mirror = mirrored(&base, &tasks, device);
        let [one, two] = ["One", "Two"].map(|title| {
            let (doc, _) = written(&tasks, title, vec![1]);
            doc
        });
        let edit = |seq: u8| {
            let bytes = vec![seq];
            let png = ask(&tasks, |reply| Task::Put { bytes, reply });
            draw(&tasks, one, (seq.into(), png.unwrap().unwrap()));
            passed(&mirror, Command::Sync).unwrap();
        };
        edit(5);
        edit(6);
        passed(&mirror, Command::Sync).unwrap();
        let holds = || {
            let asked = service.handle(Request::Holdings);
            let Response::Holdings(held) = asked else {
                panic!("what it holds: {asked:?}");
            };
            held
        };
        let gone = |held: &Held, whole| Erased {
            head: held.head,
            doc: held.doc,
            whole,
        };
        let old = holds().old;
        let had = old
            .iter()
            .find(|held| held.doc == one);
        let had = gone(had.unwrap(), false);
        tasks
            .send(Task::Delete { doc: two })
            .unwrap();
        passed(&mirror, Command::Sync).unwrap();
        let deleted = gone(&holds().deleted[0], true);
        assert_eq!(deleted.doc, two);
        let back = Query::Restore(deleted).put(&Remote::new(&base));
        assert!(
            matches!(back, Ok(Response::Ack { .. })),
            "{back:?}"
        );
        assert_eq!(holds().deleted, []);
        passed(&mirror, Command::Sync).unwrap();
        let listed = ask(&tasks, tell(move |store| store.entry(two)));
        assert_eq!(
            listed.unwrap().unwrap().title,
            "Two",
            "here again"
        );
        tasks
            .send(Task::Delete { doc: two })
            .unwrap();
        passed(&mirror, Command::Sync).unwrap();
        let purge = tell(move |store| store.purge(vec![had, deleted]));
        ask(&tasks, purge).unwrap();
        passed(&mirror, Command::Look).unwrap();
        let held = holds();
        assert_eq!(held.deleted, []);
        assert!(
            held.old
                .iter()
                .all(|held| held.doc != one)
        );
        let left = ask(&tasks, tell(|store| store.erasing()));
        assert_eq!(left.unwrap(), Some(Vec::new()), "heard");
        edit(7);
        let old = holds().old;
        let held = old
            .iter()
            .find(|held| held.doc == one);
        assert_eq!(
            held.map(|held| held.count),
            Some(1),
            "it goes on from there"
        );
    }

    #[test]
    fn a_server_that_cannot_let_go_of_things_is_not_asked_to() {
        let dir = tempdir().unwrap();
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (requests, heard) = channel();
        let older = refusing(move |request| {
            requests
                .send(request.clone())
                .ok()?;
            let older = (PROTOCOL.0, ERASES - 1);
            matches!(request, Request::Hello(_)).then(|| hello(older))
        });
        let remote = Remote::new(&older);
        let told = aside(&remote, (device, ERASES), |remote| {
            remote.ask(Request::Holdings)
        });
        assert_eq!(told, Err(OLDER.to_owned()));
        let gone = Erased {
            doc: DocID::new([1; 16]),
            head: Hash::of(b"head"),
            whole: true,
        };
        let purge = tell(move |store| store.purge(vec![gone]));
        ask(&tasks, purge).unwrap();
        let _ = passed(&mirrored(&older, &tasks, device), Command::Look);
        let odd = heard.try_iter().find(|request| {
            matches!(request, Request::Holdings | Request::Erase(_))
        });
        assert_eq!(odd, None);
        let left = ask(&tasks, tell(|store| store.erasing()));
        assert_eq!(left.unwrap(), Some(vec![gone]), "it waits");
    }

    #[test]
    fn a_search_of_some_documents_names_them() {
        let sought = Sought {
            docs: Some(vec![DocID::new([7; 16])]),
            words: "outer".into(),
        };
        let (requests, heard) = channel();
        let address = faked(move |_, request| {
            let Some(Message::Request(request)) = request else {
                return None;
            };
            requests.send(request).ok()?;
            Some(Response::Hits(Vec::new()))
        });
        let found = find(&Remote::new(&address), &sought).unwrap();
        assert_eq!(found, Response::Hits(Vec::new()));
        assert!(
            matches!(heard.recv(), Ok(Request::Find { docs, .. })
            if Some(&docs) == sought.docs.as_ref())
        );
    }

    #[test]
    fn a_server_too_old_for_the_tablet_is_said_to_be() {
        let address = faked(|_, _| Some(hello((3, PROTOCOL.0 - 1))));
        let device = DeviceID::new([4; 16]);
        let found = aside(&Remote::new(&address), (device, 0), |_| Ok(()));
        let why = "The server needs a newer Stepanova.";
        assert_eq!(found, Err(why.to_owned()));
    }

    /// Copies directory `from`, and all in it, to `to`.
    pub(super) fn copied(from: &Path, to: &Path) {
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
        let dir = tempdir().unwrap();
        let (_first, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (old, png) = written(&tasks, "Old", letter(1));
        let mut mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        copied(
            &dir.path().join("server"),
            &dir.path().join("backup"),
        );
        let (new, _) = written(&tasks, "New", letter(2));
        (2..5).for_each(|seq| {
            draw(&tasks, old, (seq, png));
            passed(&mirror, Command::Sync).unwrap();
        });
        fs::remove_file(dir.path().join("backup/LOCK")).unwrap();
        let (second, base) = served(&dir.path().join("backup"));
        assert!(
            held(&second, new).is_none(),
            "written since the backup"
        );
        mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        [old, new]
            .into_iter()
            .for_each(|doc| {
                assert!(outbox(&tasks, doc).is_none(), "nothing waits");
                assert!(held(&second, doc).is_some());
            });
        let before = held(&second, old);
        draw(&tasks, old, (5, png));
        passed(&mirror, Command::Sync).unwrap();
        assert_ne!(
            held(&second, old),
            before,
            "and what is new after"
        );
    }

    /// Serves a copy of the library in `from`, put in `to`: another server
    /// that says it is the same.
    fn restored(from: &Path, to: &Path) -> (Arc<Service>, Address) {
        copied(from, to);
        let _ = fs::remove_file(to.join("LOCK"));
        served(to)
    }

    #[test]
    fn a_server_put_back_that_went_on_since_is_not_taken_for_the_same() {
        let dir = tempdir().unwrap();
        let [at, backup, back] =
            ["server", "backup", "back"].map(|name| dir.path().join(name));
        let (first, base) = served(&at);
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (_, png) = written(&tasks, "Old", letter(1));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        copied(&at, &backup);
        let (new, _) = written(&tasks, "New", letter(2));
        passed(&mirror, Command::Sync).unwrap();
        let (second, base) = restored(&backup, &back);
        let (_other, theirs, other) = kept(&dir.path().join("other"));
        let (doc, _) = written(&theirs, "Theirs", letter(3));
        let mirror = mirrored(&base, &theirs, other);
        passed(&mirror, Command::Sync).unwrap();
        (2..6).for_each(|seq| {
            draw(&theirs, doc, (seq, png));
            let _ = passed(&mirror, Command::Sync);
        });
        let last = |service: &Arc<Service>, doc| {
            let head = held(service, doc);
            let line = Line::Content(doc);
            let (from, to) = (head, head);
            match service.handle(Request::Move { line, from, to }) {
                Response::Ack { seq } => seq,
                other => panic!("not taken: {other:?}"),
            }
        };
        assert!(
            last(&second, doc) > last(&first, new),
            "it went on further"
        );
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        assert!(
            held(&second, new).is_some(),
            "what it lost is back"
        );
        assert!(outbox(&tasks, new).is_none());
    }

    #[test]
    fn a_server_put_back_before_a_pass_ended_takes_what_it_lost_again() {
        let dir = tempdir().unwrap();
        let [at, backup] =
            ["server", "backup"].map(|name| dir.path().join(name));
        let (_first, base) = served(&at);
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        written(&tasks, "Old", letter(1));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        copied(&at, &backup);
        let (new, _) = written(&tasks, "New", letter(2));
        mirror.push(new).unwrap();
        assert!(
            outbox(&tasks, new).is_none(),
            "taken, and no news read"
        );
        let (second, base) = restored(&backup, &dir.path().join("back"));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        assert!(
            held(&second, new).is_some(),
            "what it lost is back"
        );
    }

    /// Has the tablet sleep after `idle` minutes, and makes a version of it.
    fn idles(store: &Sender<Task>, idle: u16) {
        let mut profile = Profile::default();
        profile.settings.idle = idle;
        store
            .send(Task::Profile(profile))
            .unwrap();
        store.send(Task::Snapshot).unwrap();
        ask(store, Task::Footprint).unwrap();
    }

    /// After how many minutes the versions `service` holds of how `device`
    /// was set had it sleep, latest first.
    fn slept(remote: &Remote, device: DeviceID) -> Vec<u16> {
        let line = Line::Config(device);
        let latest = versions(remote, line, None).unwrap()[0].0;
        older(remote, device, latest)
            .unwrap()
            .into_iter()
            .map(|past| past.profile.settings.idle)
            .collect()
    }

    /// The versions the tablet has yet to send of how it is set.
    fn unsent(store: &Sender<Task>) -> Option<Parcel> {
        made(store, Store::parcel).unwrap()
    }

    #[test]
    fn how_the_tablet_is_set_is_backed_up_version_by_version() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        [5, 30]
            .into_iter()
            .for_each(|idle| idles(&tasks, idle));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(slept(&mirror.remote, device), [30, 5]);
        assert_eq!(unsent(&tasks), None);
        let before = mirror.trail().unwrap();
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(slept(&mirror.remote, device), [30, 5]);
        assert_eq!(
            mirror.trail().unwrap(),
            before,
            "nothing went again"
        );
        idles(&tasks, 45);
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(slept(&mirror.remote, device), [45, 30, 5]);
    }

    #[test]
    fn a_tablet_put_back_or_new_goes_on_from_the_versions_the_server_has() {
        let dir = tempdir().unwrap();
        let [at, backup] =
            ["device", "backup"].map(|name| dir.path().join(name));
        let (_service, base) = served(&dir.path().join("server"));
        let (keeper, tasks, device) = kept(&at);
        idles(&tasks, 5);
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        copied(&at, &backup);
        idles(&tasks, 30);
        passed(&mirror, Command::Sync).unwrap();
        drop((mirror, tasks, keeper));
        let _ = fs::remove_file(backup.join("LOCK"));
        let (_back, tasks, same) = kept(&backup);
        assert_eq!(same, device);
        idles(&tasks, 45);
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(slept(&mirror.remote, device), [45, 30, 5]);
        assert_eq!(unsent(&tasks), None);
        let (_new, tasks, other) = kept(&dir.path().join("new"));
        idles(&tasks, 60);
        let mirror = mirrored(&base, &tasks, other);
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(slept(&mirror.remote, other), [60, 45, 30, 5]);
        assert_eq!(slept(&mirror.remote, device), [45, 30, 5]);
    }

    #[test]
    fn a_server_put_back_takes_the_versions_it_lost_again() {
        let dir = tempdir().unwrap();
        let [at, backup, back] =
            ["server", "backup", "back"].map(|name| dir.path().join(name));
        let (_first, base) = served(&at);
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        idles(&tasks, 5);
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        copied(&at, &backup);
        [30, 45]
            .into_iter()
            .for_each(|idle| idles(&tasks, idle));
        passed(&mirror, Command::Sync).unwrap();
        let (_second, base) = restored(&backup, &back);
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(slept(&mirror.remote, device), [45, 30, 5]);
        assert_eq!(unsent(&tasks), None);
    }

    #[test]
    fn a_library_moved_to_another_computer_is_still_the_same() {
        let dir = tempdir().unwrap();
        let at = dir.path().join("server");
        let (_first, base) = served(&at);
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, _) = written(&tasks, "Moved", letter(1));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let before = mirror.trail().unwrap();
        let (_second, base) = restored(&at, &dir.path().join("moved"));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Look).unwrap();
        assert_eq!(
            mirror.trail().unwrap(),
            before,
            "nothing is sent again"
        );
        assert!(outbox(&tasks, doc).is_none());
    }

    #[test]
    fn a_note_the_server_cannot_take_for_now_waits_alone() {
        let dir = tempdir().unwrap();
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let well = written(&tasks, "Well", letter(2)).0;
        let entry = made(&tasks, move |store| store.draft(well)).flatten();
        let entry = entry.expect("something to send");
        let needs = [
            outbox(&tasks, well)
                .unwrap()
                .hashes,
            entry
                .objects
                .map(|object| Hash::of(&object))
                .into(),
        ]
        .concat();
        let folder = |hash: &Hash| hash.to_string()[..2].to_owned();
        let sick = written(&tasks, "Sick", letter(1)).0;
        let shut = outbox(&tasks, sick)
            .unwrap()
            .hashes
            .iter()
            .map(folder)
            .find(|shut| {
                needs
                    .iter()
                    .all(|hash| folder(hash) != *shut)
            })
            .expect("a folder only the sick one needs");
        let (service, base) = served(&dir.path().join("server"));
        let blocked = dir
            .path()
            .join("server/objects")
            .join(shut);
        let mode = |m| fs::set_permissions(&blocked, Permissions::from_mode(m));
        fs::create_dir_all(&blocked).unwrap();
        mode(0o500).unwrap();
        let (mirror, heard) = hearing(&base, &tasks, device);
        let left = mirror.pass(Command::Sync).unwrap();
        assert!(
            held(&service, well).is_some(),
            "the other is backed up"
        );
        assert!(left.again, "tried again");
        let told = |report: &Report| match report {
            Report::News(News::Stuck(doc, why)) => Some((*doc, why.clone())),
            Report::News(News::Synced(..)) => panic!("not all is synced"),
            _ => None,
        };
        let stuck = heard
            .try_iter()
            .find_map(|report| told(&report));
        let why = "The server failed (500).".to_owned();
        assert_eq!(stuck, Some((Some(sick), why)));
        mode(0o700).unwrap();
        let left = mirror.pass(Command::Sync).unwrap();
        assert!(!left.again);
        assert!(held(&service, sick).is_some(), "once it can");
    }

    #[test]
    fn a_question_fails_only_when_the_server_refuses_it_for_good() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(dir.path());
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (asked, _) = asking(&tasks);
        let (mirror, answers) = hearing(&base, &tasks, device);
        let answered = reported(&mirror, Command::Sync, &answers);
        let why = "The server has nothing to answer questions with.";
        let failed = JobState::Failed(why.into());
        assert_eq!(answered, (asked, failed), "in the server's words");
        let quiet = |when: Again| {
            let busy = faked(move |n, request| match (n, request) {
                (0, _) => Some(hello(PROTOCOL)),
                (_, Some(Message::Request(Request::News(_), ..))) => {
                    let (items, last) = (Vec::new().into(), None);
                    Some(Response::News { items, last })
                },
                _ => Some(Response::refused(when, "Busy.")),
            });
            let (mirror, answers) = hearing(&busy, &tasks, device);
            let passed = passed(&mirror, Command::Look);
            let told = told(&answers);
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
    }

    #[test]
    fn all_that_was_written_is_sent_before_a_question_is_asked() {
        let dir = tempdir().unwrap();
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (note, _) = written(&tasks, "Notes", b"a file".to_vec());
        let head = outbox(&tasks, note).unwrap().head;
        let held = Arc::new(OnceLock::new());
        let server: Arc<OnceLock<Arc<Service>>> = Arc::default();
        let (seen, behind) = (Arc::clone(&held), Arc::clone(&server));
        let answers: Answerer = Arc::new(move |prompt, stop| {
            let have = Request::Have(vec![head]);
            let lacks = behind.get().unwrap().handle(have);
            let _ = seen.set(lacks == Response::Missing(Vec::new()));
            answering("Yes.")(prompt, stop)
        });
        let (service, base) = agent(dir.path(), answers);
        let _ = server.set(service);
        asking(&tasks);
        let (mirror, answers) = hearing(&base, &tasks, device);
        let (_, state) = reported(&mirror, Command::Sync, &answers);
        assert!(matches!(state, JobState::Done(_)), "{state:?}");
        assert_eq!(
            held.get(),
            Some(&true),
            "the note, though not linked"
        );
    }

    #[test]
    fn a_question_taken_back_while_the_rest_is_sent_is_not_asked() {
        let dir = tempdir().unwrap();
        let (_keeper, tasks, device) = kept(dir.path());
        written(&tasks, "Notes", b"a file".to_vec());
        asking(&tasks);
        ask(&tasks, Task::Footprint).unwrap();
        let (posed, poses) = channel();
        let list = dir.path().join("asking");
        assert!(!fs::read(&list).unwrap().is_empty());
        let base = refusing(move |request| {
            match request {
                Request::Hello(_) | Request::News(_) => {},
                Request::Seek { .. } => posed.send(()).unwrap(),
                _ => fs::write(&list, "").unwrap(),
            }
            None
        });
        let (mirror, _answers) = hearing(&base, &tasks, device);
        let _ = passed(&mirror, Command::Look);
        assert!(poses.try_recv().is_err());
    }

    #[test]
    fn a_deletion_the_server_refuses_is_never_told_as_synced() {
        let dir = tempdir().unwrap();
        let (_keeper, tasks, device) = kept(dir.path());
        let (note, _) = written(&tasks, "Notes", b"a file".to_vec());
        let base = refusing(|_| None);
        let (mirror, heard) = hearing(&base, &tasks, device);
        tasks
            .send(Task::Delete { doc: note })
            .unwrap();
        let _ = passed(&mirror, Command::Sync);
        let _ = passed(&mirror, Command::Look);
        let told: Vec<Report> = heard.try_iter().collect();
        let synced =
            |told: &Report| matches!(told, Report::News(News::Synced(..)));
        assert!(!told.iter().any(synced), "{}", told.len());
        assert!(matches!(
            told.last(),
            Some(Report::News(News::Stuck(..)))
        ));
    }

    #[test]
    fn a_question_names_what_could_not_be_sent() {
        let dir = tempdir().unwrap();
        let (_keeper, tasks, device) = kept(dir.path());
        let (note, _) = written(&tasks, "Notes", b"a file".to_vec());
        let (asked, _) = asking(&tasks);
        let (named, names) = channel();
        let base = refusing(move |request| {
            if let Request::Seek { behind, .. } = request {
                let _ = named.send(behind.clone());
            }
            None
        });
        let (mirror, _answers) = hearing(&base, &tasks, device);
        let done = passed(&mirror, Command::Look);
        let behind = names.try_recv();
        let behind = behind.unwrap_or_else(|_| panic!("{done:?}"));
        assert!(
            behind.contains(&note),
            "{behind:?} without {note}"
        );
        assert!(
            behind.contains(&asked.doc),
            "nor could the session"
        );
    }

    #[test]
    fn a_question_is_answered_through_the_server_its_figures_kept() {
        let dir = tempdir().unwrap();
        let (_service, base) = agent(dir.path(), answering("It is $x$."));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (asked, _) = asking(&tasks);
        let (mirror, answers) = hearing(&base, &tasks, device);
        let answered = reported(&mirror, Command::Sync, &answers);
        let (answered, JobState::Done(answer)) = answered else {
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
        let named: Vec<Named> = figures
            .into_iter()
            .map(Named::File)
            .collect();
        assert_eq!(
            made(&tasks, move |store| Ok(store.lacks(&named))),
            Some(Vec::new()),
            "its figure is kept"
        );
        let told = Remote::new(&base).answer(Request::Agent);
        let Ok(Response::Agent(Some(state))) = told else {
            panic!("the agent: {told:?}");
        };
        assert_eq!(state.tiers.len(), 3);
        assert_eq!(state.tiers[2].tier, Tier::Strongest);
        assert_eq!(state.tiers[2].model, "model");
    }

    #[test]
    fn what_the_agent_added_comes_right_after_its_answer() {
        let dir = tempdir().unwrap();
        let (other, at) = (
            dir.path().join("other"),
            Arc::new(OnceLock::<Address>::new()),
        );
        let server = at.clone();
        let adding = Arc::new(move |_: &Prompt, _: &AtomicBool| {
            thread::sleep(Duration::from_millis(300));
            let (_keeper, tasks, device) = kept(&other);
            written(&tasks, "Rivers", b"png".to_vec());
            let mirror = mirrored(server.wait(), &tasks, device);
            passed(&mirror, Command::Sync).unwrap();
            Ok(Completion {
                markdown: "Added.".into(),
                model: "model".into(),
                spent: Spent::default(),
                cut: false,
            })
        });
        let (_service, base) = agent(dir.path(), adding);
        at.set(base.clone()).unwrap();
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        asking(&tasks);
        let (mirror, reports) = hearing(&base, &tasks, device);
        let _commands = mirror.spawn();
        let filed = first(&reports, |report| match report {
            Report::News(News::Filed(_, meta)) => Some(meta.title),
            _ => None,
        });
        assert_eq!(filed.as_deref(), Some("Rivers"));
    }

    /// A server that cannot be reached fails every pass, and leaves the
    /// store open for the app's writing.
    #[test]
    fn an_unreachable_server_leaves_the_store_open() {
        let dir = tempdir().unwrap();
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, _) = written(&tasks, "Note", b"png".to_vec());
        let base = Address::parse("http://127.0.0.1:9").unwrap();
        let mirror = mirrored(&base, &tasks, device);
        let _commands = mirror.spawn();
        thread::sleep(Duration::from_secs(1));
        let opens = false;
        let loaded = ask(&tasks, |reply| Task::Load { reply, opens, doc });
        assert!(
            matches!(loaded, Ok(Some(_))),
            "the store still answers the app"
        );
    }

    #[test]
    fn a_push_lands_after_the_acknowledgement_of_one_before_was_lost() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, png) = written(&tasks, "Lost", letter(1));
        let sent = outbox(&tasks, doc).unwrap();
        sent.hashes
            .iter()
            .for_each(|&media| {
                let bytes = ask(&tasks, tell(move |store| store.media(media)));
                let bytes = bytes.unwrap().unwrap();
                service
                    .put(media, bytes.as_ref())
                    .unwrap();
            });
        moved(&service, doc, (None, Some(sent.head)));
        draw(&tasks, doc, (2, png));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let left = outbox(&tasks, doc);
        assert_eq!(
            left, None,
            "every push after it conflicts, for good"
        );
    }

    #[test]
    fn backing_up_runs_only_while_paired_and_sends_the_deletes_left() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, _) = written(&tasks, "Gone", letter(1));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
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
        backup.start(&unpaired);
        assert!(backup.commands.is_none(), "nothing runs unpaired");
        let paired = Bond {
            pin: None,
            token: Some("token".into()),
            ..unpaired
        };
        backup.start(&paired);
        until(|| {
            held(&service, doc)
                .is_none()
                .then_some(())
        });
        assert!(
            Arc::strong_count(&backup.over) > 1,
            "the thread hears once it is over"
        );
    }

    #[test]
    fn what_was_fetched_is_stored_in_one_try() {
        let dir = tempdir().unwrap();
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let remote = Remote::new(&Address::parse("127.0.0.1:9").unwrap());
        let mirror = Mirror::new(remote, tasks.clone(), channel().0, device);
        let bytes = b"a book".to_vec();
        let book = Hash::of(&bytes);
        let objects = mirror
            .need(UNKEPT, |store| Ok(store.staging()))
            .unwrap();
        let staged = objects
            .stage(book, &mut &bytes[..])
            .unwrap();
        let come = [(book, Kept::Staged(staged))];
        let tried = Arc::new(AtomicU64::new(0));
        let tries = tried.clone();
        let full = mirror.fetched(move |store| {
            tries.fetch_add(1, Ordering::Relaxed);
            store.adopt(&come)?;
            Err::<(), _>(io::Error::from(ErrorKind::StorageFull).into())
        });
        assert!(full.is_err());
        assert_eq!(
            tried.load(Ordering::Relaxed),
            1,
            "it is moved by then"
        );
        assert!(
            objects.has(&book),
            "and stays, to be named or swept"
        );
    }

    #[test]
    fn what_a_sync_thread_replaced_does_reaches_neither_store_nor_app() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("device");
        let (_keeper, tasks, device) = kept(&root);
        let (doc, png) = written(&tasks, "Replaced", letter(1));
        minted(&tasks, (doc, png), 1);
        entered(&tasks, doc);
        let (reports, heard) = channel();
        let mut backup = Backup::new(tasks.clone(), channel().0, device);
        let [replaced, current] = [(); 2].map(|()| {
            backup.stop();
            let remote = Remote::new(&Address::parse("127.0.0.1:9").unwrap());
            Mirror {
                over: Arc::clone(&backup.over),
                ..Mirror::new(remote, tasks.clone(), reports.clone(), device)
            }
        });
        let acked = Acked {
            mints: 1,
            ..Acked::default()
        };
        let sent = |mirror: &Mirror| {
            let outbox = mirror.ask(move |store| store.outbox(doc));
            outbox
                .unwrap()
                .flatten()
                .map(|outbox| outbox.sent)
        };
        replaced.keep(move |store| store.pushed(doc, acked));
        assert_eq!(
            sent(&current),
            Some(0),
            "the replaced thread's dropped"
        );
        assert_eq!(sent(&replaced), None, "nor answered");
        current.keep(move |store| store.pushed(doc, acked));
        assert_eq!(
            sent(&current),
            Some(1),
            "the current thread's taken"
        );
        let book = Hash::of(b"a book");
        let staged = current
            .haul()
            .unwrap()
            .objects
            .stage(book, &mut &b"a book"[..])
            .unwrap();
        let path = staged.path().to_owned();
        let pulled = Pulled {
            objects: vec![(book, Kept::Staged(staged))],
            ..Pulled::default()
        };
        assert!(
            replaced
                .merge(fresh(), pulled)
                .is_err()
        );
        current.names(doc).unwrap();
        assert!(!path.exists(), "what it fetched goes with it");
        assert!(
            !object(&root, book).exists(),
            "and is not adopted"
        );
        replaced.tell(News::Link(Reach::Up));
        assert!(heard.try_recv().is_err(), "the app told nothing");
    }

    #[test]
    fn a_server_is_trusted_by_the_certificate_it_showed_first() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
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
        backup.start(&bond);
        let path = dir
            .path()
            .join("device")
            .join("bond");
        let pinned = until(|| {
            let text = fs::read_to_string(&path).ok()?;
            text.lines()
                .nth(2)
                .and_then(Hash::parse)
        });
        assert_eq!(pinned, service.key(), "the one it showed");
        let other = Some(Hash::of(b"another certificate"));
        let stranger = Remote::keyed(&base, Arc::new(Mutex::new(other)));
        let refused = aside(&stranger, (device, 0), |_| Ok(()));
        assert_eq!(
            refused,
            Err(UNTRUSTED.to_owned()),
            "another is not"
        );
    }

    #[test]
    fn a_document_waits_to_be_sent_until_the_server_takes_it() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let waiting = || {
            ask(&tasks, tell(|store| Ok(store.owed().len())))
                .unwrap()
                .unwrap()
        };
        let (doc, _) = written(&tasks, "Waiting", letter(1));
        assert_eq!(waiting(), 1, "never sent");
        let (mirror, heard) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(waiting(), 0, "taken");
        tasks
            .send(Task::Delete { doc })
            .unwrap();
        assert_eq!(waiting(), 1, "so does its deletion");
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(waiting(), 0, "taken too");
        let version = first(&heard, |report| match report {
            Report::News(News::Synced(_, theirs)) => Some(theirs.version),
            _ => None,
        });
        assert_eq!(
            version.as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn an_acknowledgement_told_twice_skips_no_version() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, png) = written(&tasks, "Twice", letter(1));
        minted(&tasks, (doc, png), 1);
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let acked = Acked {
            mints: 1,
            ..Acked::default()
        };
        made(&tasks, move |store| store.pushed(doc, acked)).unwrap();
        minted(&tasks, (doc, png), 2);
        let left = outbox(&tasks, doc).expect("the second version");
        assert_eq!((left.sent, left.mints.len()), (1, 1));
    }

    #[test]
    fn a_file_the_device_cannot_stage_is_not_the_server_lost() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, _) = written(&tasks, "Book", letter(2));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let (_keeper, tasks, other) = kept(&dir.path().join("other"));
        let tmp = dir
            .path()
            .join("other")
            .join("objects")
            .join("tmp");
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o555)).unwrap();
        let (mirror, heard) = hearing(&base, &tasks, other);
        let pulled = passed(&mirror, Command::Sync);
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(pulled.is_ok(), "{pulled:?}");
        let trail = mirror.trail().unwrap();
        assert!(
            trail.read.is_some(),
            "not fetched again every poll"
        );
        let (which, _) = stuck(&heard).expect("not synced");
        assert_eq!(which, Some(doc));
        assert_eq!(
            away(&tasks),
            BTreeSet::from([doc]),
            "shown as there"
        );
        assert_eq!(fetched(&mirror, (&tasks, doc), &heard), Ok(()));
        load(&tasks, doc);
    }

    #[test]
    fn a_checkpoint_is_stored_after_all_it_names() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let mirror = mirrored(&base, &tasks, device);
        let (_other, theirs, second) = kept(&dir.path().join("other"));
        let other = mirrored(&base, &theirs, second);
        (1..9).for_each(|n| {
            let (doc, png) = written(&tasks, "Book", letter(n));
            passed(&mirror, Command::Sync).unwrap();
            let head = held(&service, doc).unwrap();
            let mut haul = other.haul().unwrap();
            let tree = other
                .shown(head, &mut haul)
                .unwrap();
            let order: Vec<Hash> = haul
                .fetched
                .into_iter()
                .map(|(hash, _)| hash)
                .collect();
            assert_eq!(order, [png, Hash::of(&seal(&tree)), head]);
        });
    }

    #[test]
    fn a_restore_cut_short_is_finished_by_the_next_pull() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, png) = written(&tasks, "Book", letter(2));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let head = held(&service, doc).unwrap();
        let checkpoint = service.get(head).unwrap();
        let tree = open::<Head>(&checkpoint)
            .unwrap()
            .tree;
        let cuts = [vec![head], vec![head, tree]];
        cuts.iter()
            .zip(["first", "second"])
            .for_each(|(stored, name)| {
                let root = dir.path().join(name);
                let (_keeper, tasks, device) = kept(&root);
                stored.iter().for_each(|hash| {
                    let bytes = service.get(*hash).unwrap();
                    ask(&tasks, |reply| Task::Put { bytes, reply })
                        .unwrap()
                        .unwrap();
                });
                let mirror = mirrored(&base, &tasks, device);
                passed(&mirror, Command::Sync).unwrap();
                load(&tasks, doc);
                let media = tell(move |store| store.media(png));
                let file = ask(&tasks, media).unwrap();
                assert!(file.is_some(), "its file, after the {name} cut");
            });
    }

    #[test]
    fn a_damaged_checkpoint_is_fetched_not_replaced_by_an_older_one() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let bond = Bond {
            token: Some("token".into()),
            address: base.clone(),
            pin: None,
        };
        tasks
            .send(Task::Pair(bond))
            .unwrap();
        let (doc, _) = written(&tasks, "Worn", letter(1));
        let new = redrawn(&tasks, (doc, 2), &letter(2));
        let (mirror, heard) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let head = held(&service, doc).unwrap();
        let checkpoint = service.get(head).unwrap();
        let tree = open::<Head>(&checkpoint)
            .unwrap()
            .tree;
        let wear = |root| {
            let path = object(&dir.path().join(root), tree);
            fs::remove_file(&path).unwrap();
            fs::write(&path, b"worn").unwrap();
        };
        let opened = || {
            let opens = true;
            let load = |reply| Task::Load { reply, opens, doc };
            ask(&tasks, load).unwrap()
        };
        let landed = || {
            first(&heard, |report| match report {
                Report::News(News::Landed(of, landed)) => Some((of, landed)),
                _ => None,
            })
        };
        wear("device");
        assert!(opened().is_none(), "not an older one");
        passed(&mirror, Command::Look).unwrap();
        assert_eq!(landed(), Some((doc, Ok(()))));
        assert_eq!(
            media(&load(&tasks, doc).doc.tree().body),
            Some(new)
        );
        assert_eq!(held(&service, doc), Some(head), "untouched");
        wear("device");
        wear("server");
        assert!(opened().is_none());
        passed(&mirror, Command::Look).unwrap();
        assert_eq!(
            landed(),
            Some((doc, Ok(()))),
            "as far as it can be"
        );
        let older = load(&tasks, doc).doc.tree();
        assert_ne!(media(&older.body), Some(new));
    }

    #[test]
    fn a_damaged_book_is_fetched_again_as_it_is_opened() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let books = [1, 2].map(|n| {
            let bytes = letter(n);
            let file = Hash::of(&bytes);
            (written(&tasks, "Worn", bytes).0, file)
        });
        let (mirror, heard) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let bond = Bond {
            token: Some("token".into()),
            address: base.clone(),
            pin: None,
        };
        tasks
            .send(Task::Pair(bond))
            .unwrap();
        let wear = |root, file| {
            let path = object(&dir.path().join(root), file);
            fs::remove_file(&path).unwrap();
            fs::write(&path, b"worn").unwrap();
        };
        let opened = |doc, opens| {
            let load = |reply| Task::Load { reply, opens, doc };
            ask(&tasks, load)
                .unwrap()
                .is_some()
        };
        let whole = |file| {
            let bytes = ask(&tasks, tell(move |store| store.media(file)));
            Hash::of(&bytes.unwrap().unwrap()) == file
        };
        let [(doc, file), (lost, other)] = books;
        wear("device", file);
        wear("device", other);
        wear("server", other);
        assert!(opened(doc, false), "to draw its preview");
        assert!(!opened(doc, true) && !opened(lost, true));
        passed(&mirror, Command::Look).unwrap();
        let landed: BTreeSet<DocID> = heard
            .try_iter()
            .filter_map(|report| match report {
                Report::News(News::Landed(doc, Ok(()))) => Some(doc),
                _ => None,
            })
            .collect();
        assert_eq!(landed, BTreeSet::from([doc, lost]));
        assert!(opened(doc, true) && whole(file));
        assert!(opened(lost, true) && !whole(other), "as it is");
    }

    /// Wants `doc` back, and has a pass of `mirror` fetch it: what the app
    /// is told, as `heard`.
    fn fetched(
        mirror: &Mirror,
        (store, doc): (&Sender<Task>, DocID),
        heard: &Receiver<Report>,
    ) -> Result<(), (String, bool)> {
        let wanted = true;
        store
            .send(Task::Want { doc, wanted })
            .unwrap();
        passed(mirror, Command::Look).unwrap();
        first(heard, |report| match report {
            Report::News(News::Landed(_, landed)) => Some(landed),
            _ => None,
        })
        .expect("told")
    }

    #[test]
    fn a_document_the_server_lacks_part_of_is_shown_and_comes_later() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let mirror = mirrored(&base, &tasks, device);
        let (well, _) = written(&tasks, "Well", letter(1));
        let (part, png) = written(&tasks, "Part", letter(2));
        passed(&mirror, Command::Sync).unwrap();
        let file = service.get(png).unwrap();
        fs::remove_file(object(&dir.path().join("server"), png)).unwrap();
        let (_other, tasks, second) = kept(&dir.path().join("other"));
        let (mirror, heard) = hearing(&base, &tasks, second);
        passed(&mirror, Command::Sync).unwrap();
        let why = "The server does not hold all of it.".to_owned();
        assert_eq!(stuck(&heard), Some((Some(part), why.clone())));
        load(&tasks, well);
        assert_eq!(
            away(&tasks),
            BTreeSet::from([part]),
            "shown as there"
        );
        let landed = fetched(&mirror, (&tasks, part), &heard);
        assert_eq!(landed, Err((why, false)));
        service.put(png, &file).unwrap();
        assert_eq!(fetched(&mirror, (&tasks, part), &heard), Ok(()));
        let body = load(&tasks, part).doc.tree().body;
        assert_eq!(media(&body), Some(png));
        assert_eq!(away(&tasks), BTreeSet::new());
    }

    #[test]
    fn a_document_a_newer_version_wrote_is_shown_not_passed_over() {
        let dir = tempdir().unwrap();
        let (service, address) = served(&dir.path().join("server"));
        let tree = b"a tree of tomorrow";
        service
            .put(Hash::of(tree), tree)
            .unwrap();
        let head = seal(&Head {
            device: DeviceID::new([7; 16]),
            tree: Hash::of(tree),
            time: Stamp(1),
            parent: None,
            next: 1,
        });
        service
            .put(Hash::of(&head), &head)
            .unwrap();
        let doc = fresh();
        let head = Hash::of(&head);
        moved(&service, doc, (None, Some(head)));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (mirror, heard) = hearing(&address, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let why = "A newer version of the app wrote it.".to_owned();
        assert_eq!(stuck(&heard), Some((Some(doc), why)));
        assert_eq!(away(&tasks), BTreeSet::from([doc]));
        assert_eq!(outbox(&tasks, doc), None, "nothing of it to send");
    }

    #[test]
    fn a_version_the_server_lacks_part_of_keeps_no_document_away() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let mirror = mirrored(&base, &tasks, device);
        let (doc, old) = written(&tasks, "Two", letter(1));
        minted(&tasks, (doc, old), 1);
        let new = redrawn(&tasks, (doc, 3), &letter(2));
        passed(&mirror, Command::Sync).unwrap();
        fs::remove_file(object(&dir.path().join("server"), old)).unwrap();
        let (_other, tasks, second) = kept(&dir.path().join("other"));
        let (mirror, heard) = hearing(&base, &tasks, second);
        passed(&mirror, Command::Sync).unwrap();
        let (which, _) = stuck(&heard).expect("a version is missing");
        assert_eq!(which, Some(doc));
        let latest = load(&tasks, doc).doc.tree().body;
        assert_eq!(media(&latest), Some(new));
        unloaded(&tasks, doc);
        assert_eq!(fetched(&mirror, (&tasks, doc), &heard), Ok(()));
        load(&tasks, doc);
    }

    #[test]
    fn what_changes_during_a_pull_is_sent_before_its_end_and_not_undone() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (mut mirror, heard) = hearing(&base, &tasks, device);
        let one = written(&tasks, "Old", letter(1)).0;
        let two = written(&tasks, "Old", letter(2)).0;
        passed(&mirror, Command::Sync).unwrap();
        let items = fed(&service);
        let (first, last) = (one.min(two), one.max(two));
        let changes = vec![Change::Fact(Fact::Title("New".into()))];
        tasks
            .send(Task::Entry { changes, doc: last })
            .unwrap();
        let (commands, inbox) = channel();
        mirror.inbox = Some(inbox);
        commands
            .send(Command::Sync)
            .unwrap();
        heard.try_iter().for_each(drop);
        mirror
            .changed(items.into(), &mut Left::default())
            .unwrap();
        let card = |doc| carded(&service, doc).map(|card| card.title);
        assert_eq!(card(first).as_deref(), Some("Old"));
        assert_eq!(card(last).as_deref(), Some("New"), "sent");
        let told = heard
            .try_iter()
            .filter(|told| matches!(told, Report::News(News::Filed(..))));
        assert_eq!(told.count(), 0, "nothing older than it came in");
        assert!(
            outbox(&tasks, last).is_none(),
            "and nothing is owed"
        );
        let late = mirror.late.take();
        assert_eq!(late, Command::Sync, "the rest, for the next");
    }

    #[test]
    fn a_document_opened_during_a_pull_comes_before_its_end() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (mut mirror, heard) = hearing(&base, &tasks, device);
        let (doc, _) = written(&tasks, "Away", letter(1));
        passed(&mirror, Command::Sync).unwrap();
        unloaded(&tasks, doc);
        tasks
            .send(Task::Want { wanted: true, doc })
            .unwrap();
        let (commands, inbox) = channel();
        mirror.inbox = Some(inbox);
        let came = || {
            heard.try_iter().for_each(drop);
            let news = Items::from(fed(&service));
            mirror
                .changed(news, &mut Left::default())
                .unwrap();
            heard.try_iter().any(
                |told| matches!(told, Report::News(News::Landed(at, Ok(()))) if at == doc),
            )
        };
        assert!(!came(), "nobody asked");
        commands
            .send(Command::Look)
            .unwrap();
        assert!(came(), "the app did");
        load(&tasks, doc);
    }

    #[test]
    fn a_question_sent_during_a_pull_undoes_nothing_the_pull_has_yet_to_do() {
        let dir = tempdir().unwrap();
        let (service, base) = agent(dir.path(), answering("Yes."));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let mirror = mirrored(&base, &tasks, device);
        let docs = [("One", 1), ("Two", 2)]
            .map(|(title, n)| written(&tasks, title, letter(n)).0);
        let last = docs.into_iter().max().unwrap();
        passed(&mirror, Command::Sync).unwrap();
        let card = Card {
            title: "By the agent".into(),
            ..carded(&service, last).unwrap()
        };
        described(&service, last, card);
        let changes = vec![Change::Fact(Fact::Hidden(true))];
        tasks
            .send(Task::Entry { changes, doc: last })
            .unwrap();
        let _asked = asking(&tasks);
        mirror
            .changed(fed(&service).into(), &mut Left::default())
            .unwrap();
        let here = made(&tasks, move |store| {
            let mut docs = store.catalog().into_iter();
            Ok(docs.find(|(doc, _)| *doc == last))
        });
        let here = here.flatten().unwrap().1;
        let there = carded(&service, last).unwrap();
        assert_eq!(
            [
                (here.title, here.hidden),
                (there.title, there.hidden)
            ],
            [(); 2].map(|()| ("By the agent".into(), true))
        );
    }

    #[test]
    fn why_a_pass_fails_is_told_though_the_server_is_in_reach() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (mirror, heard) = hearing(&base, &tasks, device);
        mirror.fell(&anyhow!("The server has no room."));
        assert_eq!(
            stuck(&heard),
            Some((None, "The server has no room.".into()))
        );
    }

    #[test]
    fn a_change_that_does_not_read_holds_back_no_other() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let mirror = mirrored(&base, &tasks, device);
        let (doc, _) = written(&tasks, "Well", letter(1));
        passed(&mirror, Command::Sync).unwrap();
        let (_other, tasks, second) = kept(&dir.path().join("other"));
        let mirror = mirrored(&base, &tasks, second);
        let items = Items {
            items: fed(&service),
            unread: 1,
        };
        let mut left = Left::default();
        mirror
            .changed(items, &mut left)
            .unwrap();
        assert!(left.waits, "so the news is read again");
        load(&tasks, doc);
    }

    #[test]
    fn a_restore_fetches_a_book_once_whatever_its_versions() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let book = letter(3);
        let (doc, png) = written(&tasks, "Book", book.clone());
        (1..=4).for_each(|n| drop(minted(&tasks, (doc, png), n)));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(outbox(&tasks, doc), None, "backed up");
        let (_keeper, tasks, other) = kept(&dir.path().join("other"));
        let (mirror, filed) = hearing(&base, &tasks, other);
        let news = latest(mirror.news(None).unwrap().0.items);
        let mut haul = mirror.haul().unwrap();
        mirror
            .gather((news[&doc].head, &news[&doc].mints), &mut haul)
            .unwrap();
        let books = haul
            .fetched
            .iter()
            .filter(|(hash, _)| *hash == Hash::of(&book));
        assert_eq!(
            books.count(),
            1,
            "copies fetched and held at once"
        );
        passed(&mirror, Command::Sync).unwrap();
        let meta = first(&filed, |report| match report {
            Report::News(News::Filed(_, meta)) => Some(meta),
            _ => None,
        })
        .expect("restored");
        assert_eq!((meta.mints.len(), meta.count), (4, Some(3)));
    }

    /// Unloads `doc`, and has it swept from the device.
    pub(super) fn unloaded(store: &Sender<Task>, doc: DocID) {
        store
            .send(Task::Buffer(Buffer::default()))
            .unwrap();
        let docs = vec![(doc, None)];
        let gone = ask(store, |reply| Task::Unload { reply, docs });
        assert_eq!(
            gone.unwrap(),
            Some(vec![doc]),
            "the server holds it whole"
        );
        made(store, move |store| store.part(doc)).unwrap();
        ask(store, Task::Footprint).unwrap();
    }

    /// Has `store` unload `doc`, and says nothing of the server holding it.
    fn leaves(store: &Sender<Task>, doc: DocID) {
        let docs = vec![(doc, None)];
        let gone = ask(store, |reply| Task::Unload { reply, docs });
        assert_eq!(
            gone.unwrap(),
            Some(vec![doc]),
            "the server took it whole"
        );
    }

    /// Has a pass of `mirror` do nothing but what every pass does, and then
    /// the store of `tasks` let go of what it may.
    fn checked(mirror: &Mirror, tasks: &Sender<Task>) {
        passed(mirror, Command::Look).unwrap();
        swept(tasks);
        ask(tasks, Task::Footprint).unwrap();
    }

    #[test]
    fn what_the_server_lost_of_a_document_unloaded_is_sent_again() {
        let dir = tempdir().unwrap();
        let at = dir.path().join("server");
        let (service, base) = served(&at);
        let device = dir.path().join("device");
        let (_keeper, tasks, id) = kept(&device);
        let (doc, png) = written(&tasks, "Book", letter(3));
        let (mirror, heard) = hearing(&base, &tasks, id);
        passed(&mirror, Command::Sync).unwrap();
        fs::remove_file(object(&at, png)).unwrap();
        leaves(&tasks, doc);
        checked(&mirror, &tasks);
        assert_eq!(service.get(png).unwrap(), letter(3), "sent again");
        assert!(
            !object(&device, png).exists(),
            "and only then let go of"
        );
        let landed = fetched(&mirror, (&tasks, doc), &heard);
        assert_eq!(landed, Ok(()));
        assert_eq!(
            media(&load(&tasks, doc).doc.tree().body),
            Some(png)
        );
    }

    #[test]
    fn a_document_unloaded_that_the_server_no_longer_has_is_said() {
        let dir = tempdir().unwrap();
        let (_first, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, _) = written(&tasks, "Book", letter(3));
        let (mirror, heard) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        leaves(&tasks, doc);
        checked(&mirror, &tasks);
        assert_eq!(stuck(&heard), None);
        let (_second, base) = served(&dir.path().join("another"));
        let (mirror, heard) = hearing(&base, &tasks, device);
        (0..2).for_each(|_| {
            passed(&mirror, Command::Sync).unwrap();
            let (of, _) = stuck(&heard).expect("not synced");
            assert_eq!(of, Some(doc));
        });
    }

    #[test]
    fn a_document_unloaded_as_the_server_changed_is_kept_and_backed_up() {
        let dir = tempdir().unwrap();
        let (_first, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, png) = written(&tasks, "Book", letter(3));
        let (mirror, _heard) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        leaves(&tasks, doc);
        let (service, base) = served(&dir.path().join("another"));
        let (mirror, _heard) = hearing(&base, &tasks, device);
        checked(&mirror, &tasks);
        assert_eq!(away(&tasks), BTreeSet::new());
        assert_eq!(service.get(png).unwrap(), letter(3));
        assert!(held(&service, doc).is_some());
        load(&tasks, doc);
    }

    /// The documents whose content the store has on the server alone.
    fn away(store: &Sender<Task>) -> BTreeSet<DocID> {
        made(store, |store| {
            let docs = store.ids().into_iter().collect();
            Ok(store.away(&docs))
        })
        .unwrap()
    }

    #[test]
    fn a_document_unloaded_comes_back_from_the_server_once_wanted() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, png) = written(&tasks, "Book", letter(3));
        minted(&tasks, (doc, png), 1);
        draw(&tasks, doc, (3, png));
        let (mirror, heard) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let tree = load(&tasks, doc).doc.tree();
        unloaded(&tasks, doc);
        let lacks = || {
            let lacks =
                move |store: &mut Store| Ok(store.lacks(&[Named::File(png)]));
            made(&tasks, lacks).unwrap()
        };
        assert_eq!(lacks(), vec![png], "gone from the device");
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(lacks(), vec![png], "and left there by a pull");
        let wanted = true;
        tasks
            .send(Task::Want { doc, wanted })
            .unwrap();
        passed(&mirror, Command::Look).unwrap();
        let landed = first(&heard, |report| match report {
            Report::News(News::Landed(of, landed)) => Some((of, landed)),
            _ => None,
        });
        assert_eq!(landed, Some((doc, Ok(()))));
        assert_eq!(seal(&load(&tasks, doc).doc.tree()), seal(&tree));
        assert_eq!(lacks(), Vec::new());
        assert_eq!(away(&tasks), BTreeSet::new());
        assert_eq!(outbox(&tasks, doc), None);
    }

    #[test]
    fn a_tablet_short_of_room_takes_new_documents_without_their_content() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, one, device) = kept(&dir.path().join("one"));
        let (doc, png) = written(&one, "Book", letter(3));
        passed(&mirrored(&base, &one, device), Command::Sync).unwrap();
        let store = Store::open(&dir.path().join("two")).unwrap();
        let (_other, two, device) = keeping(store.sparing(u64::MAX));
        let (mirror, heard) = hearing(&base, &two, device);
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(stuck(&heard), None, "all is as it should be");
        assert_eq!(away(&two), BTreeSet::from([doc]));
        let lacks =
            move |store: &mut Store| Ok(store.lacks(&[Named::File(png)]));
        assert_eq!(made(&two, lacks), Some(vec![png]));
        let entries = made(&two, |store| Ok(store.catalog())).unwrap();
        assert_eq!(entries[0].1.title, "Book");
        assert_eq!(fetched(&mirror, (&two, doc), &heard), Ok(()));
        let there = seal(&load(&one, doc).doc.tree());
        assert_eq!(
            seal(&load(&two, doc).doc.tree()),
            there,
            "once wanted"
        );
    }

    #[test]
    fn a_document_the_server_does_not_have_is_wanted_no_longer() {
        let dir = tempdir().unwrap();
        let (_old, first_base) = served(&dir.path().join("old"));
        let (_new, second) = served(&dir.path().join("new"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, _) = written(&tasks, "Moved", letter(1));
        let old = mirrored(&first_base, &tasks, device);
        passed(&old, Command::Sync).unwrap();
        unloaded(&tasks, doc);
        let wanted = true;
        tasks
            .send(Task::Want { doc, wanted })
            .unwrap();
        let (moved, heard) = hearing(&second, &tasks, device);
        passed(&moved, Command::Sync).unwrap();
        let landed = first(&heard, |report| match report {
            Report::News(News::Landed(_, landed)) => Some(landed),
            _ => None,
        });
        assert!(
            matches!(landed, Some(Err((_, false)))),
            "{landed:?}"
        );
        assert_eq!(made(&tasks, Store::wanted), Some(Vec::new()));
        assert_eq!(
            away(&tasks),
            BTreeSet::from([doc]),
            "still listed"
        );
    }

    #[test]
    fn a_link_in_a_note_pulled_does_not_bring_a_book_back() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, png) = written(&tasks, "Book", letter(2));
        let mints = minted(&tasks, (doc, png), 1);
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        unloaded(&tasks, doc);
        let mut haul = mirror.haul().unwrap();
        assert_eq!(away(&tasks), BTreeSet::from([doc]));
        mirror
            .shown(mints[0].head, &mut haul)
            .unwrap();
        assert!(haul.has(&png), "asked for by itself");
    }

    #[test]
    fn a_note_deleted_offline_stays_deleted_after_a_restart() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, png) = written(&tasks, "Diary", letter(1));
        let mirror = mirrored(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        draw(&tasks, doc, (2, png));
        passed(&mirror, Command::Sync).unwrap();
        tasks
            .send(Task::Delete { doc })
            .unwrap();
        drop((mirror, tasks, keeper));
        let store = Store::open(&dir.path().join("device")).unwrap();
        let (device, read) = (store.device(), store.trail().read);
        let (tasks, inbox) = channel();
        thread::spawn(move || store.run(inbox));
        let (mirror, filed) = hearing(&base, &tasks, device);
        let _commands = mirror.spawn();
        until(|| {
            let trail = made(&tasks, |store| Ok(store.trail()));
            (trail.unwrap().read != read).then_some(())
        });
        let back = filed
            .try_iter()
            .find_map(|report| match report {
                Report::News(News::Filed(_, meta)) => Some(meta.title),
                _ => None,
            });
        assert_eq!(back, None, "the deleted note came back");
    }

    #[test]
    fn a_new_server_takes_every_note_again() {
        let dir = tempdir().unwrap();
        let (_old, first) = served(&dir.path().join("old"));
        let (new, second) = served(&dir.path().join("new"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, png) = written(&tasks, "Moved", letter(1));
        let old = mirrored(&first, &tasks, device);
        passed(&old, Command::Sync).unwrap();
        draw(&tasks, doc, (2, png));
        let moved = mirrored(&second, &tasks, device);
        passed(&moved, Command::Sync).unwrap();
        let head = held(&new, doc);
        assert!(
            head.is_some(),
            "the new server never gets the note"
        );
    }

    /// Has `store` hold `bytes` as a file, and checkpoints `doc` as record
    /// `seq` naming it: the file.
    pub(super) fn redrawn(
        store: &Sender<Task>,
        (doc, seq): (DocID, u64),
        bytes: &[u8],
    ) -> Hash {
        let bytes = bytes.to_vec();
        let png = ask(store, |reply| Task::Put { bytes, reply })
            .unwrap()
            .unwrap();
        draw(store, doc, (seq, png));
        png
    }

    /// The file of the book `doc` is, as `service` holds it, if it does.
    fn shows(service: &Arc<Service>, doc: DocID) -> Option<Hash> {
        let head = service
            .get(held(service, doc)?)
            .unwrap();
        let tree = open::<Head>(&head).unwrap().tree;
        let tree: Tree = open(&service.get(tree).unwrap()).unwrap();
        media(&tree.body)
    }

    /// The file of the book `body` is, if it is one.
    pub(super) fn media(body: &Body) -> Option<Hash> {
        match body {
            Body::Pdf(pdf) => Some(pdf.media),
            _ => None,
        }
    }

    /// Why a pass left something behind, as the last report `heard` of one
    /// says; nothing if that says all is synced.
    fn stuck(heard: &Receiver<Report>) -> Option<(Option<DocID>, String)> {
        heard
            .try_iter()
            .filter_map(|report| match report {
                Report::News(News::Stuck(doc, why)) => Some(Some((doc, why))),
                Report::News(News::Synced(..)) => Some(None),
                _ => None,
            })
            .last()
            .expect("a pass that ended")
    }

    /// Sweeps `store`, as it does by itself once a document is deleted.
    fn swept(store: &Sender<Task>) {
        let gone = Task::Delete { doc: fresh() };
        store
            .send(Task::Buffer(Buffer::default()))
            .unwrap();
        store.send(gone).unwrap();
        ask(store, Task::Footprint).unwrap();
    }

    #[test]
    fn what_is_written_in_a_note_deleted_elsewhere_is_backed_up() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, _) = written(&tasks, "Shared", letter(1));
        let (mirror, heard) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let head = held(&service, doc);
        moved(&service, doc, (head, None));
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(
            held(&service, doc),
            None,
            "not by its being there"
        );
        let newer = redrawn(&tasks, (doc, 2), b"written since");
        passed(&mirror, Command::Sync).unwrap();
        assert_eq!(shows(&service, doc), Some(newer));
        assert_eq!(stuck(&heard), None, "nothing waits");
        assert_eq!(outbox(&tasks, doc), None);
    }

    /// A server that says hello as `service` does, and is gone at once.
    fn leaving(service: &Arc<Service>) -> Address {
        let mut answers = Some(Response::Hello(service.hello()));
        faked(move |_, _| answers.take())
    }

    #[test]
    fn a_link_lost_after_a_new_servers_hello_drops_no_push() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, _) = written(&tasks, "Unsent", letter(1));
        let cut = mirrored(&leaving(&service), &tasks, device);
        let end = cut
            .pass(Command::Look)
            .unwrap_err();
        assert!(lost(&end), "right after the hello");
        let (mirror, heard) = hearing(&base, &tasks, device);
        mirror.pace.swap(&cut.pace);
        mirror.pass(Command::Look).unwrap();
        assert!(held(&service, doc).is_some());
        assert_eq!(stuck(&heard), None);
    }

    #[test]
    fn a_folder_that_does_not_read_stops_no_other_and_is_said() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (well, _) = written(&tasks, "Well", letter(1));
        let (broken, _) = written(&tasks, "Broken", letter(2));
        ask(&tasks, tell(|store| Ok(store.pushes().len()))).unwrap();
        let folder = dir
            .path()
            .join("device/docs")
            .join(broken.to_string());
        fs::remove_file(folder.join("refs")).unwrap();
        let (mirror, heard) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        assert!(held(&service, well).is_some());
        let (doc, _) = stuck(&heard).expect("not synced");
        assert_eq!(doc, Some(broken));
        assert_eq!(
            ask(&tasks, tell(|store| Ok(store.pushes().len()))).unwrap(),
            Some(1)
        );
    }

    #[test]
    fn a_note_deleted_before_it_was_pushed_is_not_missed() {
        let dir = tempdir().unwrap();
        let (_service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, _) = written(&tasks, "Brief", letter(1));
        tasks
            .send(Task::Delete { doc })
            .unwrap();
        let (mirror, heard) = hearing(&base, &tasks, device);
        passed(&mirror, Command::Sync).unwrap();
        let told = heard.try_iter().last();
        assert!(!matches!(
            told,
            Some(Report::News(News::Stuck(..)))
        ));
        let pending = made(&tasks, |store| Ok(store.pending()));
        assert_eq!(pending, Some(Vec::new()));
    }

    #[test]
    fn a_library_backs_up_and_restores_with_its_cards_and_versions() {
        let dir = tempdir().unwrap();
        let (service, base) = served(&dir.path().join("server"));
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (doc, png) = written(&tasks, "Synced", letter(2));
        let (mirror, _filed) = hearing(&base, &tasks, device);
        let sync = mirror.spawn();
        settled(&tasks, doc);
        assert!(
            service.get(png).is_ok(),
            "the file went with its tree"
        );
        draw(&tasks, doc, (2, png));
        let mints = minted(&tasks, (doc, png), 1);
        let changes = vec![Change::Fact(Fact::Hidden(true))];
        tasks
            .send(Task::Entry { changes, doc })
            .unwrap();
        sync.send(Command::Sync).unwrap();
        settled(&tasks, doc);
        let items = fed(&service);
        let heads: Vec<Hash> = items
            .iter()
            .filter_map(|item| match item {
                Item::Head { head, .. } => Some(*head),
                _ => None,
            })
            .collect();
        assert_eq!(
            heads,
            [mints[0].head],
            "the version's, the latest"
        );
        let mint = mints[0].clone();
        let named = service.handle(Request::Mint { mint, doc });
        let writes = 7;
        assert_eq!(
            named,
            Response::Ack { seq: writes },
            "a head and an entry, told twice, then the same and a version"
        );
        let versions = Item::Mints {
            mints: mints.clone(),
            doc,
        };
        assert!(items.contains(&versions));
        let card = items
            .iter()
            .rev()
            .find_map(|item| match item {
                Item::Card { card, .. } => Some(card.hidden),
                _ => None,
            });
        assert_eq!(card, Some(true));
        assert_eq!(outbox(&tasks, doc), None, "nothing left to push");
        let tree = load(&tasks, doc).doc.tree();
        let (_keeper, tasks, other) = kept(&dir.path().join("other"));
        let (mirror, filed) = hearing(&base, &tasks, other);
        let _sync = mirror.spawn();
        let (restored, meta) = first(&filed, |report| match report {
            Report::News(News::Filed(doc, meta)) => Some((doc, meta)),
            _ => None,
        })
        .expect("restored");
        assert_eq!(restored, doc);
        assert!(meta.hidden);
        assert_eq!(meta.mints, mints);
        assert_eq!(meta.count, Some(2));
        let latest = service.get(mints[0].head).unwrap();
        let latest: Head = open(&latest).unwrap();
        assert_eq!(meta.opened, latest.time, "as it was last left");
        assert_eq!(seal(&load(&tasks, doc).doc.tree()), seal(&tree));
        let named = [Named::File(png), Named::Head(mints[0].head)];
        assert_eq!(
            made(&tasks, move |store| Ok(store.lacks(&named))),
            Some(Vec::new()),
            "files and versions"
        );
        assert_eq!(outbox(&tasks, doc), None, "nothing to push back");
    }

    /// What `heard` holds of how the link went.
    fn links(heard: &Receiver<Report>) -> Vec<Reach> {
        heard
            .try_iter()
            .filter_map(|report| match report {
                Report::News(News::Link(reach)) => Some(reach),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_server_refusing_the_device_says_so() {
        let dir = tempdir().unwrap();
        let service = Service::open(&dir.path().join("server")).unwrap();
        let (_service, base) = listening(service);
        let (_keeper, tasks, device) = kept(&dir.path().join("device"));
        let (mirror, heard) = hearing(&base, &tasks, device);
        (0..2).for_each(|_| {
            let failed = mirror.fresh(Command::Sync);
            mirror.fell(&failed.unwrap_err());
        });
        let refused = Reach::Refused(NOT_PAIRED.into());
        assert_eq!(
            links(&heard),
            [Reach::Up, refused],
            "and not up again"
        );
    }

    #[test]
    fn a_server_lost_midway_fails_the_pass_the_link_up_until_then() {
        let dir = tempdir().unwrap();
        let (_keeper, tasks, device) = kept(dir.path());
        let (doc, _) = written(&tasks, "Cut", letter(1));
        let head = Hash::of(b"a head the server never sends");
        let items = vec![Item::Head { doc, head }];
        [
            Vec::new(),
            vec![Response::News {
                items: items.into(),
                last: None,
            }],
        ]
        .into_iter()
        .for_each(|answers| {
            let (mirror, heard) = hearing(&greeting(answers), &tasks, device);
            let failed = passed(&mirror, Command::Sync);
            mirror.fell(&failed.expect_err("dropped, never tried again"));
            assert_eq!(links(&heard), [Reach::Up, Reach::Down]);
        });
    }
}
