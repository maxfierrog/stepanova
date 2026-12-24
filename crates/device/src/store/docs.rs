//! # Docs Module
//!
//! The documents on the tablet, kept by one thread that does every write in
//! the order the app asks for it. A load goes through the same queue, so it
//! always sees the writes asked for before it. Under the store's directory:
//!
//! - `FORMAT`: the layout's generation and the codec's revision
//! - `LOCK`: held while a build has the store open
//! - `device`: the device's identity
//! - `objects/`: trees, heads and files (PDFs, images), named by hash
//! - `docs/<doc>/refs`: the latest checkpoint, the journal record it ends
//!   at, and the checkpoint the server last acknowledged
//! - `docs/<doc>/meta`: the document's catalog entry
//! - `docs/<doc>/journal/`: the edits since that checkpoint
//! - `docs/<doc>/cover`: the preview of one whose content is on the server
//! - `buffer` and `profile`: the selection buffer and the device's settings
//! - `config`: the latest version of those settings, and the one the server
//!   last took
//! - `bond` and `cursor`: the server to back up to, and how far its news
//!   was pulled
//! - `coverless`, `covering`, `suspect`: previews that stopped the app
//!
//! Loading a document opens its checkpoint and replays its journal, in
//! order, up to the first record that does not apply or does not follow the
//! one before it (a record lost to a failed write leaves such a gap); what
//! was kept is then checkpointed, and the journal set aside whole as
//! `journal.<seq>.<time>`, so the rest is never replayed again, nor lost.

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use memmap2::Mmap;
use stepanova_core::applet::Value;
use stepanova_core::codec::Object;
use stepanova_core::codec::REVISION;
use stepanova_core::codec::bytes;
use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::codec::whole;
use stepanova_core::config::Piece;
use stepanova_core::digest::Print;
use stepanova_core::edit::Edit;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::Named;
use stepanova_core::glyph::Sourced;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Change;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::objects::Objects;
use stepanova_core::objects::identity;
use stepanova_core::objects::replace;
use stepanova_core::portal::Buffer;
use stepanova_core::profile::Profile;
use stepanova_core::session;
use stepanova_core::version;
use stepanova_core::version::Bump;
use stepanova_core::version::Head;
use stepanova_core::version::Mint;
use stepanova_core::version::Refs;
use stepanova_core::version::Semver;
use thiserror::Error;

use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt::Display;
use std::fs;
use std::fs::File;
use std::io;
use std::io::ErrorKind;
use std::iter;
use std::mem;
use std::ops::RangeInclusive;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::path::Path;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;
use std::time::Instant;

use crate::os::clock::stamp;
use crate::os::device;
use crate::os::device::Disk;
use crate::os::log::say;
use crate::os::map::map;
use crate::os::random::fresh;
use crate::ports::News;
use crate::ports::Report;
use crate::store::backup::Bond;
use crate::store::gc;
use crate::store::gc::Known;
use crate::store::history::PROFILE;
use crate::store::journal::Journal;
use crate::store::passcode::Passcode;
use crate::store::room::Unsaved;
use crate::store::room::full;

/* CONSTANTS */

/// What the tablet is to be brought to, while it is.
const PROMISE: &str = "promise";

/// The revisions read as they are: every change since only added kinds and
/// tags, so their bytes decode unchanged (a converter that does nothing).
pub(crate) const READS: RangeInclusive<u32> = 1..=30;
/// The file holding the passcode.
const PASSCODE: &str = "passcode";
const ANSWER: Duration = Duration::from_secs(30);
const TRIES: u32 = 20;
const STEP: Duration = Duration::from_millis(50);
const PAUSE: Duration = Duration::from_secs(2);
const GENERATION: u32 = 1;
/// How many checkpoints are replaced before a sweep takes the old ones.
const LOOSE: u32 = 128;
const COVERLESS: &str = "coverless";
const COVERING: &str = "covering";
pub(crate) const SUSPECT: &str = "suspect";
/// The files of books being read for what they say of themselves, each once
/// for each time that ended the process; and how often it may.
const READING: &str = "reading";
const STOPS: usize = 2;
/// The files of a document's folder that hold its entry and where it stands.
pub(super) const META: &str = "meta";
pub(super) const REFS: &str = "refs";

/* TYPE ALIASES */

/// Something to do in the store's thread, handing back an error to be told.
pub(crate) type Act = Box<dyn FnOnce(&mut Store) -> Result<()> + Send>;

/* ENUMERATIONS */

/// What the app asks of the store.
pub(crate) enum Task {
    /// Writes a new document holding `tree`, handing out ids from `next`,
    /// and its catalog entry, of the kind the tree's root is.
    Create {
        tree: Tree,
        meta: Meta,
        next: u64,
        doc: DocID,
    },
    /// Has a document whose content is on the server alone come back once
    /// that is in reach, if wanted, or stay there.
    Want { doc: DocID, wanted: bool },
    /// Has the content of a document the server took whole part from the
    /// tablet, keeping `cover`, a PNG, as its preview, and answers on
    /// `reply` once it does, or with nothing if the server has yet to take
    /// any of it.
    Unload {
        reply: Reply<()>,
        cover: Option<Vec<u8>>,
        doc: DocID,
    },
    /// Answers on the reply with the documents that may be unloaded, and the
    /// bytes each would free.
    Spare(Reply<Vec<(DocID, u64)>>),
    /// Writes a new document holding `tree`, handing out ids from `next`,
    /// and its catalog entry, answering on `reply` once it is written, or
    /// with nothing if it could not be.
    Fork {
        reply: Reply<()>,
        meta: Meta,
        tree: Tree,
        next: u64,
        doc: DocID,
    },
    /// Takes a checkpoint of a document at journal record `seq`.
    Checkpoint {
        tree: Tree,
        doc: DocID,
        next: u64,
        seq: u64,
    },
    /// Appends edit number `seq` to a document's journal.
    Journal { edit: Edit, doc: DocID, seq: u64 },
    /// Loads a document as of every earlier task, answering on `reply`: it
    /// is open from then on if it `opens`, and may not change by itself.
    Load {
        reply: Reply<Loaded>,
        opens: bool,
        doc: DocID,
    },
    /// Takes a document as closed.
    Shut(DocID),
    /// Changes a document's catalog entry as `changes` say, field by field;
    /// its versions only [`Task::Mint`] adds to.
    Entry { doc: DocID, changes: Vec<Change> },
    /// Checkpoints a document as it stands, at journal record `seq`, and
    /// answers on `reply` with that checkpoint, or nothing if it could not
    /// be written.
    Stamp {
        reply: Reply<Hash>,
        tree: Tree,
        next: u64,
        seq: u64,
        doc: DocID,
    },
    /// Checkpoints a document as it stands, mints that checkpoint, and
    /// answers on `reply` with the document's versions, or nothing if the
    /// version could not be written.
    Mint {
        reply: Reply<Vec<Mint>>,
        minting: Minting,
        doc: DocID,
    },
    /// Removes a document; its objects go at the next sweep. Until the
    /// server takes the deletion too, the document is listed as deleting,
    /// so no pull brings it back.
    Delete { doc: DocID },
    /// Replaces the device's profile.
    Profile(Profile),
    /// Writes down that things are to be as these values say, whatever
    /// happens before they are; or, with none, that they are by now.
    Promise(Vec<Value>),
    /// Makes a version of how the tablet is set, if it changed since the
    /// latest, without waiting for the person to leave it alone.
    Snapshot,
    /// Keeps the passcode the tablet asks for, or that it asks for none.
    Passcode(Option<Passcode>),
    /// Backs up to the server the bond names from now on, sending the
    /// token pairing gave and trusting the certificate it pins.
    Pair(Bond),
    /// Forgets the token the server gave, so nothing is backed up.
    Unpair,
    /// Answers a question of the app's, which leaves what is kept as it is:
    /// each change has a task of its own.
    Tell(Act),
    /// Answers on the reply with what the store takes of its disk, once it
    /// has swept.
    Footprint(Reply<Footprint>),
    /// Makes everything durable, answering on the sender when done.
    Flush(Sender<()>),
    /// A sync thread starts at this epoch: the tasks of those started
    /// before are dropped from now on.
    Epoch(u64),
    /// Does what the sync thread started at an epoch asks, only if none has
    /// started since; else drops it, unanswered.
    Sync(u64, Act),
    /// Keeps `buffer` as the selection buffer, and what it names through
    /// sweeps, in place of what was kept before.
    Buffer(Buffer),
    /// Drops what a routine asked of a session under a ticket from the
    /// questions, as its answer is there, once that is saved.
    Taken(DocID, Hash),
    /// Ends the store after the batch it arrives in, even while others,
    /// such as the sync thread, still hold a line to it.
    Close,
    /// Stores `bytes` as a file, held until the next buffer, answering on
    /// `reply` with its hash, or nothing if it could not be written.
    Put { reply: Reply<Hash>, bytes: Vec<u8> },
}

/// Why the store guards something from its sweeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Why {
    /// The document named it as it was loaded or in an edit since, and undo
    /// may bring it back.
    Undo(DocID),
    /// The question under this ticket awaits its answer, which shows it.
    Asked(Hash),
    /// The buffer holds it, or the app just stored it to be put somewhere.
    Buffer,
    /// The sync thread fetched it, or was told it is here, and what names
    /// it is yet to come; or it is to send it.
    Synced,
}

/* API STRUCTURES */

/// What the store takes of its disk: the bytes its documents take (their
/// objects and journals), and the disk's space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Footprint {
    /// The bytes the documents take.
    pub(crate) documents: u64,
    /// The disk's space.
    pub(crate) disk: Disk,
}

/// Why asking the store failed: it is gone, and nothing more can be asked
/// of it.
#[derive(Debug, Error)]
#[error("The store is gone.")]
pub(crate) struct Gone;

/// A document as loaded, with the number of its last journal record, and
/// of the last its latest checkpoint holds.
pub(crate) struct Loaded {
    pub(crate) doc: Doc,
    pub(crate) kept: u64,
    pub(crate) seq: u64,
}

/// A version to mint: the document as it stands, at journal record `seq`,
/// its digest, and what to call the version.
pub(crate) struct Minting {
    pub(crate) message: String,
    pub(crate) print: Print,
    pub(crate) tree: Tree,
    pub(crate) bump: Bump,
    pub(crate) next: u64,
    pub(crate) seq: u64,
}

/// The store. `guards` is what sweeps leave alone though nothing on the disk
/// names it, or may not for long, by [`Why`]; `worn` lists the documents whose
/// latest checkpoint does not read, or a file it shows, though the server took
/// it, each with whether the server turned out not to have it either; `loose`
/// is how many checkpoints were replaced since the last sweep; `blocked`, the
/// documents whose journal takes no more records, each with the last it
/// refused; `answered`, what routines asked, each with the session its answer
/// was put in, until that is saved; `unkept`, the root files yet to be written,
/// each with what it is to hold, or nothing if it is to go; `retrying`, when
/// those and what is `unsaved` are next tried, and after what wait; `settles`,
/// when what the tablet is set to is next made a version of; `parting`, the
/// documents unloaded whose content is still here, until the server is seen to
/// hold all of it; `behind`, those whose journal had more than their latest
/// checkpoint as the store opened; and `shown`, the documents the app has open.
pub(crate) struct Store {
    pub(super) guards: HashMap<Why, HashSet<Sourced>>,
    pub(super) worn: HashMap<DocID, bool>,
    pub(super) journals: HashMap<DocID, Journal>,
    pub(super) unkept: HashMap<&'static str, Option<Vec<u8>>>,
    pub(super) unsaved: HashMap<DocID, Unsaved>,
    pub(super) parting: HashSet<DocID>,
    pub(super) shown: HashSet<DocID>,
    pub(super) behind: HashSet<DocID>,
    pub(super) blocked: HashMap<DocID, u64>,
    pub(super) answered: Vec<(DocID, Hash)>,
    pub(super) objects: Objects,
    device: DeviceID,
    pub(super) known: Known,
    telling: Option<Sender<Report>>,
    pub(super) retrying: Option<(Instant, Duration)>,
    pub(super) settles: Option<Instant>,
    pub(super) untidy: bool,
    epoch: u64,
    loose: u32,
    pub(super) root: PathBuf,
    _lock: File,
}

/// Where the store answers a task: with what was asked for, or with
/// nothing if that failed.
pub(crate) struct Reply<T>(Sender<Option<T>>);

/* IMPLEMENTATIONS */

impl<T> Reply<T> {
    /// Answers with what `result` holds, or nothing, handing back its
    /// error to be told.
    pub(crate) fn send(&self, result: Result<T>) -> Result<()> {
        match result {
            Ok(value) => {
                let _ = self.0.send(Some(value));
                Ok(())
            },
            Err(e) => {
                let _ = self.0.send(None);
                Err(e)
            },
        }
    }
}

impl Store {
    /// Opens the store in `root`, creating it if needed, once no other holds
    /// it: a program that was being started as another ended holds it until
    /// it runs. A store written by another layout or codec revision is
    /// refused, never overwritten. A deletion that was recorded, but cut
    /// short, is finished. It sweeps once its first batch of tasks is done,
    /// off the way to the first screen.
    pub(crate) fn open(root: &Path) -> Result<Self> {
        fs::create_dir_all(root.join("docs"))?;
        let lock = File::create(root.join("LOCK"))?;
        let free = (0..TRIES).any(|n| {
            thread::sleep(STEP * n.min(1));
            lock.try_lock().is_ok()
        });
        if !free {
            bail!("Another Stepanova is using {}.", root.display());
        }
        format(root)?;
        let path = root.join("device");
        let device = identity(&path)
            .with_context(|| format!("No identity in {}.", path.display()))?;
        let objects = Objects::open(&root.join("objects"))?;
        let mut store = Self {
            journals: HashMap::new(),
            blocked: HashMap::new(),
            parting: HashSet::new(),
            shown: HashSet::new(),
            behind: HashSet::new(),
            root: root.to_path_buf(),
            telling: None,
            retrying: None,
            settles: None,
            untidy: true,
            epoch: 0,
            loose: 0,
            guards: HashMap::new(),
            worn: HashMap::new(),
            unsaved: HashMap::new(),
            unkept: HashMap::new(),
            answered: Vec::new(),
            known: Known::default(),
            _lock: lock,
            objects,
            device,
        };
        store.guard(Why::Buffer, named(&store.buffer()?));
        store.finish();
        store.mend();
        store.fulfil();
        store.unsettled();
        store.parting = store.leaving();
        Ok(store)
    }

    /// Every document with a catalog entry.
    pub(crate) fn catalog(&self) -> Vec<(DocID, Meta)> {
        let Ok(entries) = fs::read_dir(self.root.join("docs")) else {
            return Vec::new();
        };
        entries
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| {
                let doc = DocID::parse(entry.file_name().to_str()?)?;
                let bytes = fs::read(entry.path().join("meta")).ok()?;
                let meta = open::<Meta>(&bytes).inspect_err(|e| {
                    say!("store: meta {doc}: {e:?}");
                });
                Some((doc, self.counted(doc, meta.ok()?)))
            })
            .collect()
    }

    /// `meta`, the entry of `doc`, with its turns counted if it is a
    /// session's kept before they were.
    pub(super) fn counted(&self, doc: DocID, meta: Meta) -> Meta {
        if meta.root != Root::Session || meta.count.is_some() {
            return meta;
        }
        let content = self
            .refs(doc)
            .and_then(|refs| self.version(refs.head));
        let count = content
            .ok()
            .and_then(|content| session::count(&content));
        Meta { count, ..meta }
    }

    /// Files the book in `bytes`, whose root is `root`, as a new document
    /// with catalog entry `meta`, and returns its id. The file is stored
    /// once, by its hash.
    pub(crate) fn import(
        &mut self,
        bytes: &[u8],
        meta: &Meta,
        root: Body,
    ) -> Result<DocID> {
        self.objects.put(bytes)?;
        let doc = fresh();
        self.create(doc, meta, root)?;
        Ok(doc)
    }

    /// The selection buffer as kept, or an empty one.
    pub(crate) fn buffer(&self) -> Result<Buffer> {
        self.kept("buffer")
    }

    /// The device's profile; where that does not read, as its latest version
    /// has it, or a fresh one if there is none yet.
    pub(crate) fn profile(&self) -> Result<Profile> {
        let latest = || {
            let past = self.past().unwrap_or_default();
            past.into_iter()
                .next()
                .map(|past| past.profile)
        };
        Ok(self
            .sound(PROFILE)?
            .or_else(latest)
            .unwrap_or_default())
    }

    /// The passcode the tablet asks for, if one is set. A file that cannot
    /// be read, or is none, fails: it is never taken for no passcode.
    pub(crate) fn passcode(&self) -> Result<Option<Passcode>> {
        let path = self.root.join(PASSCODE);
        match fs::read_to_string(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => bail!("{} cannot be read: {e}", path.display()),
            Ok(text) => Passcode::read(&text)
                .map(Some)
                .with_context(|| format!("{} is damaged", path.display())),
        }
    }

    /// The device's identity.
    pub(crate) fn device(&self) -> DeviceID {
        self.device
    }

    /// Where the app marks the document whose preview it is drawing.
    pub(crate) fn mark(&self) -> PathBuf {
        self.root.join(COVERING)
    }

    /// The documents whose previews are not drawn: those listed in
    /// `coverless`, and the one a leftover `covering` mark names, whose
    /// preview stopped the process while being drawn, which joins the list.
    /// A mark survives the process ending however it ends, so a file that
    /// crashes the renderer crashes it once, not at every start.
    pub(crate) fn coverless(&self) -> HashSet<DocID> {
        let mark = self.root.join(COVERING);
        let suspect = self.root.join(SUSPECT);
        let named = |path: &Path| {
            fs::read_to_string(path)
                .ok()
                .and_then(|text| DocID::parse(text.trim()))
        };
        let Ok(listed) = self.listed(COVERLESS, DocID::parse) else {
            return HashSet::new();
        };
        let mut docs: HashSet<DocID> = listed.into_iter().collect();
        let Some(doc) = named(&mark) else {
            let _ = fs::remove_file(&suspect);
            return docs;
        };
        if named(&suspect) != Some(doc) {
            say!(
                "store: drawing {doc}'s preview stopped the last \
                 run; it is tried once more"
            );
            if replace(&suspect, doc.to_string().as_bytes()).is_ok() {
                let _ = fs::remove_file(mark);
            }
            return docs;
        }
        say!(
            "store: drawing {doc}'s preview stopped the last two \
             runs; its previews are no longer drawn"
        );
        docs.insert(doc);
        let listed: Vec<DocID> = docs.iter().copied().collect();
        if self
            .list(COVERLESS, &listed)
            .is_ok()
        {
            let _ = fs::remove_file(mark);
            let _ = fs::remove_file(suspect);
        }
        docs
    }

    /// Notes that the file `media` is about to be read for what it says of
    /// itself. Whether it may be: not once that ended the process twice.
    pub(crate) fn begun(&self, media: Hash) -> Result<bool> {
        let mut begun = self.listed(READING, Hash::parse)?;
        let times = begun
            .iter()
            .filter(|begun| **begun == media)
            .count();
        if times == STOPS {
            say!("store: reading {media} stopped two runs; it is left alone");
            return Ok(false);
        }
        begun.push(media);
        self.list(READING, &begun)?;
        Ok(true)
    }

    /// Notes that the file `media` was read, and the process goes on.
    pub(crate) fn ended(&self, media: Hash) -> Result<()> {
        let mut begun = self.listed(READING, Hash::parse)?;
        begun.retain(|begun| *begun != media);
        self.list(READING, &begun)
    }

    /// The same store, telling the app through `telling` whenever a
    /// document cannot be saved, and when it can again, and of one that has
    /// to come back from the server.
    pub(crate) fn telling(self, telling: Sender<Report>) -> Self {
        Self {
            telling: Some(telling),
            ..self
        }
    }

    /// Does tasks in order until every sender is gone, making each batch
    /// durable before waiting for more. A task that panics is logged and
    /// its journals closed, and the store carries on, so one bad task never
    /// costs every write after it. Once anything may have come loose, it
    /// sweeps when no task has come for a moment, or as it stops, so a
    /// sweep never holds up the tasks queued behind it; and what could not
    /// be saved it tries again in time, and last as it stops.
    pub(crate) fn run(mut self, tasks: Receiver<Task>) {
        loop {
            let next = match self.pause() {
                Some(pause) => tasks.recv_timeout(pause),
                None => tasks
                    .recv()
                    .map_err(|_| RecvTimeoutError::Disconnected),
            };
            let first = match next {
                Ok(first) => first,
                Err(RecvTimeoutError::Timeout) => {
                    let swept = catch_unwind(AssertUnwindSafe(|| self.idle()));
                    if swept.is_err() {
                        say!("store: a sweep panicked");
                        self.known = Known::default();
                    }
                    continue;
                },
                Err(RecvTimeoutError::Disconnected) => break,
            };
            let batch: Vec<Task> = iter::once(first)
                .chain(tasks.try_iter())
                .collect();
            let closing = batch
                .iter()
                .any(|task| matches!(task, Task::Close));
            batch.into_iter().for_each(|task| {
                let done = catch_unwind(AssertUnwindSafe(|| self.task(task)));
                if done.is_err() {
                    say!("store: a task panicked");
                    self.sync();
                    self.journals.clear();
                }
            });
            self.sync();
            if closing {
                break;
            }
        }
        self.retry();
        if let Err(e) = self.snapshot() {
            say!("store: {e:#}");
        }
        self.tidy();
    }
}

/* Utilities for Store */

impl Store {
    /// What the store takes of its disk.
    fn footprint(&mut self) -> Result<Footprint> {
        self.tidy();
        let disk = device::disk(&self.root)
            .context("The disk's space cannot be read.")?;
        let documents = ["objects", "docs"]
            .into_iter()
            .map(|dir| weight(&self.root.join(dir)))
            .sum();
        Ok(Footprint { documents, disk })
    }

    /// How long to wait for a task before there is anything else to do.
    pub(super) fn pause(&self) -> Option<Duration> {
        let now = Instant::now();
        let retry = self
            .retrying
            .map(|(due, _)| due.saturating_duration_since(now));
        let settle = self
            .settles
            .map(|due| due.saturating_duration_since(now));
        self.untidy
            .then_some(PAUSE)
            .into_iter()
            .chain(settle)
            .chain(retry)
            .min()
    }

    /// Does what waited for no task to come: saves what could not be saved,
    /// or makes a version of how the tablet is set, if either is due, or else
    /// sweeps.
    pub(super) fn idle(&mut self) {
        let now = Instant::now();
        let retries = self.retrying.map(|(at, _)| at);
        match (retries, self.settles) {
            (Some(at), _) if at <= now => self.retry(),
            (_, Some(at)) if at <= now => self.task(Task::Snapshot),
            _ => self.tidy(),
        }
    }

    pub(super) fn task(&mut self, task: Task) {
        let outcome = match task {
            Task::Checkpoint {
                tree,
                doc,
                next,
                seq,
            } => {
                let entry = None;
                let unsaved = Unsaved {
                    entry,
                    tree,
                    next,
                    seq,
                };
                self.save(doc, unsaved)
            },
            Task::Journal { edit, doc, seq } => self.journal(doc, seq, &edit),
            Task::Load { reply, opens, doc } => {
                let loaded = self.load(doc).and_then(|loaded| {
                    if opens {
                        self.check(doc, &loaded.doc.tree().files())?;
                    }
                    Ok(loaded)
                });
                match opens && loaded.is_ok() {
                    true => drop(self.shown.insert(doc)),
                    false => self.unrecalled(doc),
                }
                reply.send(loaded.with_context(|| format!("load {doc}")))
            },
            Task::Shut(doc) => {
                self.shown.remove(&doc);
                self.unrecalled(doc);
                Ok(())
            },
            Task::Create {
                tree,
                meta,
                next,
                doc,
            } => {
                let unsaved = Unsaved {
                    entry: Some(meta),
                    seq: 0,
                    tree,
                    next,
                };
                self.shown.insert(doc);
                self.save(doc, unsaved)
            },
            Task::Fork {
                reply,
                meta,
                tree,
                next,
                doc,
            } => {
                let fork = |store: &mut Self| {
                    store.fork(doc, &meta, tree.clone(), next)
                };
                reply.send(self.roomy(fork))
            },
            Task::Unload { reply, cover, doc } => {
                let cover = cover.as_deref();
                reply.send(self.roomy(|store| store.unload(doc, cover)))
            },
            Task::Want { doc, wanted } => {
                self.roomy(|store| store.want(doc, wanted))
            },
            Task::Spare(reply) => reply.send(self.spare()),
            Task::Delete { doc } => {
                self.untidy = true;
                self.discard(doc)
            },
            Task::Pair(bond) => self.roomy(|store| store.bind(&bond)),
            Task::Unpair => self.unpair(),
            Task::Tell(act) => act(self),
            Task::Footprint(reply) => reply.send(self.footprint()),
            Task::Entry { doc, changes } => {
                self.roomy(|store| store.change(doc, &changes))
            },
            Task::Stamp {
                reply,
                tree,
                next,
                seq,
                doc,
            } => {
                let unsaved = Unsaved {
                    entry: None,
                    tree,
                    next,
                    seq,
                };
                let stamped = self
                    .save(doc, unsaved)
                    .and_then(|()| Ok(self.refs(doc)?.head));
                reply.send(stamped)
            },
            Task::Mint {
                reply,
                minting,
                doc,
            } => reply.send(self.mint(doc, minting)),
            Task::Profile(profile) => {
                self.unsettled();
                sealed(&profile)
                    .and_then(|bytes| self.keep(PROFILE, Some(bytes)))
            },
            Task::Promise(values) => {
                let kept = (!values.is_empty()).then(|| bytes(&values));
                self.keep(PROMISE, kept)
            },
            Task::Snapshot => self.snapshot(),
            Task::Passcode(code) => {
                let text = code.map(|code| code.text().into());
                self.keep(PASSCODE, text)
            },
            Task::Close => Ok(()),
            Task::Buffer(buffer) => {
                self.guards.remove(&Why::Buffer);
                self.guard(Why::Buffer, named(&buffer));
                sealed(&buffer)
                    .and_then(|bytes| self.keep("buffer", Some(bytes)))
            },
            Task::Put { reply, bytes } => {
                let put = self.objects.put(&bytes);
                if let Ok(hash) = put {
                    self.guard(Why::Buffer, [(None, Named::File(hash))]);
                }
                reply.send(put.map_err(Into::into))
            },
            Task::Flush(done) => {
                self.sync();
                let _ = done.send(());
                Ok(())
            },
            Task::Taken(doc, ticket) => {
                self.answered.push((doc, ticket));
                Ok(())
            },
            Task::Sync(epoch, act) if epoch == self.epoch => act(self),
            Task::Sync(..) => Ok(()),
            Task::Epoch(epoch) => {
                self.epoch = epoch;
                Ok(())
            },
        };
        if let Err(e) = outcome {
            say!("store: {e:#}");
        }
    }

    /// The documents on the tablet.
    pub(crate) fn ids(&self) -> Vec<DocID> {
        self.catalog()
            .into_iter()
            .map(|(doc, _)| doc)
            .collect()
    }

    /// The file stored as `media`, such as a PDF, or what an object holds.
    pub(crate) fn media(&self, media: Hash) -> Result<Mmap> {
        let file = self.objects.file(&media);
        file.and_then(|file| map(&file))
            .with_context(|| format!("media {media}"))
    }

    /// The store's objects, for the sync thread to stage the files it
    /// fetches in.
    pub(crate) fn staging(&mut self) -> Objects {
        self.guards.remove(&Why::Synced);
        self.objects.clone()
    }

    /// Does `act`, which stores the last of what the sync thread fetched.
    pub(crate) fn fetched<T>(&mut self, act: impl FnOnce(&mut Self) -> T) -> T {
        let done = act(self);
        self.guards.remove(&Why::Synced);
        done
    }

    /// Has `doc` open at an older checkpoint: its latest does not read, and
    /// the server does not have it either.
    pub(crate) fn lose(&mut self, doc: DocID) -> Result<()> {
        self.worn.insert(doc, true);
        Ok(())
    }

    /// Those of `named` the store lacks. Sweeps leave the others alone
    /// until the rest of what the sync thread fetches is stored, or it
    /// begins to fetch another document.
    pub(crate) fn lacks(&mut self, named: &[Named]) -> Vec<Hash> {
        let (here, lacks): (Vec<_>, Vec<_>) =
            named
                .iter()
                .copied()
                .partition(|named| {
                    self.known
                        .holds(&self.objects, *named)
                });
        let here = here
            .into_iter()
            .map(|named| (None, named));
        self.guard(Why::Synced, here);
        lacks
            .into_iter()
            .map(|(Named::Head(hash) | Named::File(hash))| hash)
            .collect()
    }

    /// Keeps `names` from every sweep until `why` no longer holds: until
    /// it is taken out of the guards.
    pub(super) fn guard(
        &mut self,
        why: Why,
        names: impl IntoIterator<Item = Sourced>,
    ) {
        self.guards
            .entry(why)
            .or_default()
            .extend(names);
    }

    /// Applies `changes` to `doc`'s stored entry, or to the one it is to be
    /// made with. An entry missing or unreadable is left alone, never
    /// written over.
    fn change(&mut self, doc: DocID, changes: &[Change]) -> Result<()> {
        let unmade = !self.exists(doc);
        let held = self
            .unsaved
            .get_mut(&doc)
            .and_then(|unsaved| unsaved.entry.as_mut());
        if let (true, Some(meta)) = (unmade, held) {
            changes
                .iter()
                .for_each(|change| meta.apply(change));
            return Ok(());
        }
        let mut meta = self.entry(doc)?;
        changes
            .iter()
            .for_each(|change| meta.apply(change));
        self.file(doc, &meta)
    }

    /// Adds `mint` to `doc`'s entry, after its versions, if it is newer.
    fn mint(&mut self, doc: DocID, minting: Minting) -> Result<Vec<Mint>> {
        let mut meta = self.entry(doc)?;
        if meta.unread() {
            bail!("Document {doc} has versions this build cannot read.");
        }
        if version::fresh(&minting.print, &meta.mints) {
            bail!("Nothing changed in {doc} since its latest version.");
        }
        let Minting {
            message,
            print,
            tree,
            bump,
            next,
            seq,
        } = minting;
        let unsaved = Unsaved {
            entry: None,
            tree,
            next,
            seq,
        };
        self.save(doc, unsaved)?;
        let head = self.refs(doc)?.head;
        let last = meta
            .mints
            .last()
            .map(|mint| mint.number);
        let number = Semver::next(last, bump);
        if last.is_some_and(|last| last >= number) {
            bail!("Version {number} of {doc} is not newer.");
        }
        meta.mints.push(Mint {
            print: Some(print),
            time: stamp(),
            message,
            number,
            head,
        });
        self.roomy(|store| store.file(doc, &meta))?;
        Ok(meta.mints)
    }

    fn create(&mut self, doc: DocID, meta: &Meta, root: Body) -> Result<()> {
        self.found((doc, 0), meta, &Doc::new(root))
    }

    fn fork(
        &mut self,
        doc: DocID,
        meta: &Meta,
        tree: Tree,
        next: u64,
    ) -> Result<()> {
        let content = Doc::from(tree, next)?;
        self.found((doc, 0), meta, &content)
    }

    /// The document checkpoint `head` names.
    pub(crate) fn version(&self, head: Hash) -> Result<Doc> {
        Ok(version::doc(&self.objects, &head)?)
    }

    /// Writes document `doc` holding `content`, as of journal record `seq`,
    /// with no history, and its catalog entry `meta`.
    pub(super) fn found(
        &mut self,
        (doc, seq): (DocID, u64),
        meta: &Meta,
        content: &Doc,
    ) -> Result<()> {
        let (tree, next) = (content.tree(), content.next());
        let root = Root::of(&tree.body).unwrap_or(meta.root);
        let meta = &Meta {
            root,
            ..meta.clone()
        };
        self.settle(doc, meta, |store| {
            Ok(Refs {
                head: store.head(None, &tree, next)?,
                past: Vec::new(),
                base: None,
                seq,
            })
        })
    }

    /// Writes the folder of document `doc`, which must not exist, or exist
    /// only half made, without an entry: its refs, as `refs` makes them once
    /// the folder is durable, and its catalog entry `meta`. Nothing is left
    /// of it if any of that fails.
    pub(super) fn settle(
        &mut self,
        doc: DocID,
        meta: &Meta,
        refs: impl FnOnce(&Self) -> Result<Refs>,
    ) -> Result<()> {
        let dir = self.dir(doc);
        if self.exists(doc) {
            bail!("Document {doc} already exists.");
        }
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        fs::create_dir(&dir)?;
        let docs = self.root.join("docs");
        let made = File::open(docs)
            .and_then(|folder| folder.sync_all())
            .map_err(anyhow::Error::from)
            .and_then(|()| refs(self))
            .and_then(|refs| {
                self.point(doc, &refs)?;
                self.file(doc, meta)
            });
        if made.is_err() {
            let _ = fs::remove_dir_all(&dir);
        }
        made
    }

    /// Finishes the deletions recorded whose documents are still there, in
    /// whole or in part, as after power was lost midway.
    fn finish(&mut self) {
        self.pending()
            .into_iter()
            .filter(|doc| self.dir(*doc).exists())
            .collect::<Vec<DocID>>()
            .into_iter()
            .for_each(|doc| {
                let done = self.erase(doc);
                if let Err(e) = done {
                    say!("store: {doc} is still there: {e:#}");
                }
            });
    }

    /// Has things be as was written down that they are to be, if they were
    /// not all when the tablet stopped. What cannot be done is logged, and
    /// not tried again.
    fn fulfil(&mut self) {
        let path = self.root.join(PROMISE);
        let Ok(kept) = fs::read(&path) else {
            return;
        };
        let values: Vec<Value> = whole(&kept).unwrap_or_default();
        values
            .into_iter()
            .for_each(|value| {
                let done = match value {
                    Value::Entry(doc, fact) => self.roomy(|store| {
                        store.change(doc, &[Change::Fact(fact.clone())])
                    }),
                    Value::Config(piece) => {
                        self.roomy(|store| store.set(piece.clone()))
                    },
                    Value::Own(..) => Ok(()),
                };
                if let Err(e) = done {
                    say!("store: a change is not made: {e:#}");
                }
            });
        if let Err(e) = self.keep(PROMISE, None) {
            say!("store: {e:#}");
        }
    }

    /// Has the tablet be set as `piece` says.
    fn set(&mut self, piece: Piece) -> Result<()> {
        let mut profile = self.profile()?;
        profile.put(piece);
        self.keep(PROFILE, Some(sealed(&profile)?))
    }

    /// Removes `doc`, whose deletion is recorded. Its questions are taken
    /// back; a failure to is logged, and never keeps the note.
    pub(super) fn erase(&mut self, doc: DocID) -> Result<()> {
        if let Err(e) = self.abandon(doc) {
            say!("store: questions of {doc}: {e:#}");
        }
        self.delete(doc)
    }

    /// Removes the entry of `doc`, durably, after which it is no document.
    pub(super) fn unlist(&self, doc: DocID) -> Result<()> {
        let dir = self.dir(doc);
        fs::remove_file(dir.join(META))?;
        Ok(File::open(dir)?.sync_all()?)
    }

    /// Lets go of what undo might bring back in `doc`, unless the app has
    /// it open, or what was last written of it is yet to be saved.
    fn unrecalled(&mut self, doc: DocID) {
        let wanted =
            self.shown.contains(&doc) || self.unsaved.contains_key(&doc);
        if !wanted {
            self.guards.remove(&Why::Undo(doc));
        }
    }

    /// Lets go of what is in memory of `doc`, which is no longer.
    pub(super) fn dismiss(&mut self, doc: DocID) {
        self.journals.remove(&doc);
        self.unsaved.remove(&doc);
        self.guards.remove(&Why::Undo(doc));
        self.worn.remove(&doc);
        self.parting.remove(&doc);
        self.behind.remove(&doc);
        self.unblock(doc, u64::MAX);
    }

    fn delete(&mut self, doc: DocID) -> Result<()> {
        self.dismiss(doc);
        fs::remove_dir_all(self.dir(doc))?;
        File::open(self.root.join("docs"))?.sync_all()?;
        Ok(())
    }

    fn journal(&mut self, doc: DocID, seq: u64, edit: &Edit) -> Result<()> {
        if let Some(refused) = self.blocked.get_mut(&doc) {
            *refused = seq;
            self.guard(Why::Undo(doc), gc::named(edit));
            bail!("Document {doc} needs a checkpoint before more records.");
        }
        if !self.journals.contains_key(&doc) {
            self.here(doc)?;
        }
        self.guard(Why::Undo(doc), gc::named(edit));
        let record = sealed(edit)?;
        let appended = self
            .append(doc, seq, &record)
            .or_else(|e| match full(&e) {
                true => {
                    self.sweep();
                    self.append(doc, seq, &record)
                },
                false => Err(e),
            });
        if let Err(e) = &appended {
            self.block(doc, e);
            self.blocked.insert(doc, seq);
        }
        appended?;
        self.unsaved.remove(&doc);
        self.track(doc, edit)
    }

    /// Appends `record` to the journal of `doc`, numbered `seq`.
    fn append(&mut self, doc: DocID, seq: u64, record: &[u8]) -> Result<()> {
        let dir = self.dir(doc).join("journal");
        let journal = self
            .journals
            .entry(doc)
            .or_insert_with(|| Journal::new(&dir));
        Ok(journal.append(seq, record)?)
    }

    /// Checkpoints `doc` as holding `tree`, as of journal record `seq`.
    pub(super) fn checkpoint(
        &mut self,
        doc: DocID,
        seq: u64,
        tree: &Tree,
        next: u64,
    ) -> Result<()> {
        let dir = self.dir(doc);
        let refs = self.refs(doc)?;
        self.here(doc)?;
        let head = self.head(Some(refs.head), tree, next)?;
        self.journals
            .entry(doc)
            .or_insert_with(|| Journal::new(&dir.join("journal")))
            .roll()?;
        self.point(doc, &Refs { head, seq, ..refs })?;
        self.behind.remove(&doc);
        self.unblock(doc, seq);
        self.loose += 1;
        self.untidy |= self.loose >= LOOSE;
        let pruned = self
            .journals
            .get(&doc)
            .map(Journal::prune);
        if let Some(Err(e)) = pruned {
            say!("store: {doc} kept old journal files: {e}");
        }
        Ok(())
    }

    fn load(&mut self, doc: DocID) -> Result<Loaded> {
        let loaded = match self.unsaved(doc)? {
            Some(loaded) => return Ok(loaded),
            None => self.opened(doc)?,
        };
        self.guard(Why::Undo(doc), loaded.doc.tree().sourced());
        Ok(loaded)
    }

    /// Document `doc` as its latest checkpoint and its journal hold it.
    pub(super) fn opened(&mut self, doc: DocID) -> Result<Loaded> {
        let refs = self.refs(doc)?;
        self.here(doc)?;
        let content = match self.version(refs.head) {
            Ok(content) => content,
            Err(e) => return self.recover(doc, &refs, e),
        };
        let mut loaded = Loaded {
            doc: content,
            kept: refs.seq,
            seq: refs.seq,
        };
        let dir = self.dir(doc).join("journal");
        let (records, rest) = Journal::replay(&dir, refs.seq)?;
        let total = records.len();
        let applied = records
            .into_iter()
            .take_while(|(seq, bytes)| {
                let next = *seq == loaded.seq + 1;
                let edit = open::<Edit>(bytes)
                    .ok()
                    .filter(|_| next);
                let fine = edit.is_some_and(|e| loaded.doc.apply(&e).is_ok());
                if fine {
                    loaded.seq = *seq;
                }
                fine
            })
            .count();
        if applied < total || rest {
            let aside = format!("journal.{}.{}", loaded.seq, stamp().0);
            say!(
                "store: {doc}: kept {applied} of {total} journal \
                 records{}; the journal is set aside as {aside}",
                if rest { " and left a damaged part unread" } else { "" }
            );
            let parent = Some(refs.head);
            if let Err(e) = self.repair((doc, parent), &aside, &loaded) {
                say!(
                    "store: {doc}: repair failed: {e:#}; no \
                     journal records until a checkpoint"
                );
                self.block(doc, &e);
            }
        }
        self.reconciled(doc, &loaded.doc);
        Ok(loaded)
    }

    /// Reconciles the questions of `doc` with `content`, as loaded or
    /// restored, saying why if it cannot.
    pub(super) fn reconciled(&mut self, doc: DocID, content: &Doc) {
        if let Err(e) = self.reconcile(doc, content) {
            say!("store: {doc}: questions: {e:#}");
        }
    }

    /// Checkpoints what was `loaded` of `doc`, as following `parent`, then
    /// sets its journal aside as `aside`: in that order, so the records kept
    /// are never reachable only from the journal set aside, which nothing
    /// reads.
    pub(super) fn repair(
        &mut self,
        (doc, parent): (DocID, Option<Hash>),
        aside: &str,
        loaded: &Loaded,
    ) -> Result<()> {
        let refs = self.refs(doc)?;
        let (tree, next) = (loaded.doc.tree(), loaded.doc.next());
        let head = self.head(parent, &tree, next)?;
        let seq = loaded.seq;
        self.point(doc, &Refs { head, seq, ..refs })?;
        self.shelve(doc, aside)
    }

    /// Sets the journal of `doc` aside as `aside`, where nothing reads it.
    pub(super) fn shelve(&mut self, doc: DocID, aside: &str) -> Result<()> {
        self.journals.remove(&doc);
        let dir = self.dir(doc);
        match fs::rename(dir.join("journal"), dir.join(aside)) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            moved => Ok(moved?),
        }
    }

    fn head(
        &self,
        parent: Option<Hash>,
        tree: &Tree,
        next: u64,
    ) -> Result<Hash> {
        let tree = self.objects.put(&sealed(tree)?)?;
        let head = Head {
            device: self.device,
            time: stamp(),
            parent,
            tree,
            next,
        };
        Ok(self.objects.put(&sealed(&head)?)?)
    }

    pub(super) fn refs(&self, doc: DocID) -> Result<Refs> {
        stored(&self.dir(doc).join(REFS))?
            .with_context(|| format!("Document {doc} has no refs."))
    }

    /// Points `doc` at `refs`, durably.
    pub(super) fn point(&self, doc: DocID, refs: &Refs) -> Result<()> {
        Ok(replace(
            &self.dir(doc).join(REFS),
            &sealed(refs)?,
        )?)
    }

    /// Whether there is a document `doc`: a folder without an entry is
    /// none, but what a write cut short left of one.
    pub(super) fn exists(&self, doc: DocID) -> bool {
        self.dir(doc).join(META).exists()
    }

    /// The catalog entry of `doc`, as stored.
    pub(super) fn entry(&self, doc: DocID) -> Result<Meta> {
        stored(&self.dir(doc).join(META))?
            .with_context(|| format!("Document {doc} has no entry."))
    }

    /// Files `meta` as the catalog entry of `doc`, durably.
    pub(super) fn file(&self, doc: DocID, meta: &Meta) -> Result<()> {
        Ok(replace(
            &self.dir(doc).join(META),
            &sealed(meta)?,
        )?)
    }

    /// The root file `name`, as [`Store::sound`] reads it, or the default if
    /// there is none.
    fn kept<T: Object + Default>(&self, name: &str) -> Result<T> {
        Ok(self
            .sound(name)?
            .unwrap_or_default())
    }

    /// The root file `name`, sealed, if there is one. One that does not decode
    /// is moved aside to `<name>.old`, not lost; one that cannot be read at
    /// all fails, rather than be written over later as if it had been empty.
    pub(super) fn sound<T: Object>(&self, name: &str) -> Result<Option<T>> {
        let path = self.root.join(name);
        match stored(&path) {
            Err(e) if e.is::<io::Error>() => {
                Err(e.context(format!("{} cannot be read", path.display())))
            },
            Err(e) => {
                say!("store: unreadable {name} ({e}); kept aside");
                fs::rename(&path, path.with_extension("old"))?;
                Ok(None)
            },
            kept => kept,
        }
    }

    /// What the root file `name` lists, a line each, as `parse` reads the
    /// lines, a line it cannot read passed over; nothing if there is no
    /// such file. A file that cannot be read fails, so that no list is
    /// written back without what could not be read.
    pub(super) fn listed<T>(
        &self,
        name: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Result<Vec<T>> {
        let text = match fs::read_to_string(self.root.join(name)) {
            Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
            read => read?,
        };
        Ok(text
            .lines()
            .filter_map(parse)
            .collect())
    }

    /// What the root file `name` lists, as [`Store::listed`] reads it, or
    /// nothing, saying why, if it cannot be read.
    pub(super) fn told<T>(
        &self,
        name: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Vec<T> {
        self.listed(name, parse)
            .unwrap_or_else(|e| {
                say!("store: {name}: {e:#}");
                Vec::new()
            })
    }

    /// Tells the app `report`, if it listens.
    pub(super) fn tell(&self, news: News) {
        if let Some(telling) = &self.telling {
            let _ = telling.send(news.into());
        }
    }

    /// Lists `items` in the root file `name`, a line each, durably.
    pub(super) fn list<T: Display>(
        &self,
        name: &str,
        items: &[T],
    ) -> Result<()> {
        let lines: String = items
            .iter()
            .map(|item| format!("{item}\n"))
            .collect();
        Ok(replace(&self.root.join(name), lines.as_bytes())?)
    }

    /// What is kept for longer than what the app and the sync thread are
    /// doing: the figures of answers yet to be placed, and what the
    /// buffer's entries name.
    pub(super) fn reserved(&self) -> Vec<Sourced> {
        self.guards
            .iter()
            .filter(|(why, _)| match why {
                Why::Asked(_) | Why::Buffer => true,
                Why::Undo(_) | Why::Synced => false,
            })
            .flat_map(|(_, names)| names)
            .copied()
            .collect()
    }

    /// Sweeps if anything may have come loose since the last sweep, saying
    /// what it swept or why it could not: then the next checkpoint has it
    /// tried again. What is guarded stays. Sets the reserve aside after.
    pub(super) fn tidy(&mut self) {
        if mem::take(&mut self.untidy) {
            self.sweep();
            self.reserve();
        }
    }

    /// Sweeps, as [`Store::tidy`] does, whether anything came loose or not.
    pub(super) fn sweep(&mut self) {
        let held: Vec<Sourced> = self
            .guards
            .values()
            .flatten()
            .copied()
            .chain(self.parted())
            .collect();
        self.loose = 0;
        let swept = self.recent().and_then(|recent| {
            let held = [held, recent].concat();
            let known = &mut self.known;
            gc::sweep(&self.root, &self.objects, (&held, known))
        });
        match swept {
            Ok(0) => {},
            Ok(n) => say!("store: swept {n} old objects"),
            Err(e) => {
                self.loose = LOOSE;
                say!("store: no sweep: {e:#}");
            },
        }
    }

    /// Makes every journal durable, and lets go of what is answered in them.
    /// One that cannot be is blocked, as a record that failed: no more
    /// records until a checkpoint.
    fn sync(&mut self) {
        let failed: Vec<(DocID, anyhow::Error)> = self
            .journals
            .iter_mut()
            .filter_map(|(doc, journal)| {
                Some((*doc, journal.sync().err()?.into()))
            })
            .collect();
        failed
            .into_iter()
            .for_each(|(doc, e)| {
                say!("store: {doc}: {e}");
                self.block(doc, &e);
            });
        self.acquit();
    }

    /// Takes no more records for `doc` until a checkpoint, as `e`, a write
    /// that failed, says; tells the app if it took them until now.
    pub(super) fn block(&mut self, doc: DocID, e: &anyhow::Error) {
        if self.blocked.contains_key(&doc) {
            return;
        }
        self.blocked.insert(doc, 0);
        let why = match full(e) {
            true => "the device is full",
            false => "the device could not write it",
        };
        self.tell(News::Saving(doc, Some(why.to_owned())));
    }

    /// Takes records for `doc` again, all being saved up to record `seq`,
    /// unless it refused a later one; tells the app if it did not until now.
    pub(super) fn unblock(&mut self, doc: DocID, seq: u64) {
        let refused = self.blocked.get(&doc);
        if refused.is_some_and(|refused| *refused <= seq) {
            self.blocked.remove(&doc);
            self.tell(News::Saving(doc, None));
        }
    }

    pub(super) fn dir(&self, doc: DocID) -> PathBuf {
        self.root
            .join("docs")
            .join(doc.to_string())
    }
}

/// Asks `store` for what `task` asks: nothing if that failed, or if the
/// store took longer than [`ANSWER`] to answer, as the app, which keeps
/// the screen alive, cannot wait longer; an error if the store is gone.
pub(crate) fn ask<T>(
    store: &Sender<Task>,
    task: impl FnOnce(Reply<T>) -> Task,
) -> Result<Option<T>> {
    asked(store, task, Some(ANSWER))
}

/// Asks `store` for what `task` asks, and waits for the answer however long
/// the store takes, as the sync thread can: nothing if that failed; an
/// error if the store is gone.
pub(crate) fn wait<T>(
    store: &Sender<Task>,
    task: impl FnOnce(Reply<T>) -> Task,
) -> Result<Option<T>> {
    asked(store, task, None)
}

/// The task to answer with what `act` makes of the store.
pub(crate) fn tell<T: Send + 'static>(
    act: impl FnOnce(&Store) -> Result<T> + Send + 'static,
) -> impl FnOnce(Reply<T>) -> Task {
    |reply| Task::Tell(Box::new(move |store| reply.send(act(store))))
}

fn asked<T>(
    store: &Sender<Task>,
    task: impl FnOnce(Reply<T>) -> Task,
    patience: Option<Duration>,
) -> Result<Option<T>> {
    let (reply, answer) = channel();
    if store
        .send(task(Reply(reply)))
        .is_err()
    {
        return Err(Gone.into());
    }
    let answered = match patience {
        Some(patience) => answer.recv_timeout(patience),
        None => answer
            .recv()
            .map_err(|_| RecvTimeoutError::Disconnected),
    };
    match answered {
        Ok(answer) => Ok(answer),
        Err(RecvTimeoutError::Timeout) => {
            say!("the store did not answer");
            Ok(None)
        },
        Err(RecvTimeoutError::Disconnected) => Ok(None),
    }
}

/// The bytes the files under `dir` take, every level down.
fn weight(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => weight(&entry.path()),
            _ => entry
                .metadata()
                .map_or(0, |data| data.len()),
        })
        .sum()
}

/// Checks the store's revision. A store from a revision in [`READS`] is
/// taken as it is and marked with this one, so older builds then refuse it
/// rather than misread what this one writes; any other is refused.
fn format(root: &Path) -> Result<()> {
    let path = root.join("FORMAT");
    let line = |revision: u32| {
        format!("stepanova-store {GENERATION} {revision} blake3\n")
    };
    let expected = line(REVISION);
    match fs::read_to_string(&path) {
        Ok(found) if found == expected => Ok(()),
        Ok(found)
            if READS
                .clone()
                .any(|r| found == line(r)) =>
        {
            Ok(replace(&path, expected.as_bytes())?)
        },
        Ok(found) => bail!(
            "Store {} is {found:?}, not {expected:?}.",
            root.display()
        ),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            Ok(replace(&path, expected.as_bytes())?)
        },
        Err(e) => bail!(
            "Store {} FORMAT is unreadable: {e}.",
            root.display()
        ),
    }
}
/// The sealed file at `path`, if there is one.
pub(super) fn stored<T: Object>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(open(&bytes)?)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// The sealed bytes of `value`, refused unless they open again: the store
/// never writes what it could not read back.
pub(super) fn sealed<T: Object>(value: &T) -> Result<Vec<u8>> {
    let bytes = seal(value);
    open::<T>(&bytes).context("It would not read back")?;
    Ok(bytes)
}

/// What the entries of `buffer` name, for sweeps to keep.
fn named(buffer: &Buffer) -> Vec<Sourced> {
    buffer
        .entries
        .iter()
        .flat_map(Tree::sourced)
        .collect()
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use tempfile::TempDir;
    use tempfile::tempdir;

    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::thread::JoinHandle;

    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Pdf;
    use stepanova_core::hash::NewsID;
    use stepanova_core::session::Asked;
    use stepanova_core::wire::Address;
    use stepanova_core::wire::PROTOCOL;

    use stepanova_core::entry::Fact;
    use stepanova_core::link::Link;
    use stepanova_core::meta::Card;
    use stepanova_core::meta::Home;
    use stepanova_core::meta::Synced;

    use stepanova_core::geom;
    use stepanova_core::session;
    use stepanova_core::session::Answer;
    use stepanova_core::session::Params;
    use stepanova_core::session::Session;
    use stepanova_core::session::Turn;

    use crate::canvas::session::test::stroke;
    use crate::store::asks::ASKING;
    use crate::store::away::Distant;
    use crate::store::backup::Acked;
    use crate::store::backup::Kept;
    use crate::store::backup::Pulled;
    use crate::store::backup::Trail;
    use crate::store::entries::Theirs;
    use crate::store::entries::merged;

    use stepanova_core::version::Stamp;

    use stepanova_core::digest::digest;

    use stepanova_core::digest::Print;
    use stepanova_core::path::Path;
    use stepanova_core::path::Selector;
    use stepanova_core::portal::Form;
    use stepanova_core::portal::Origin;
    use stepanova_core::portal::Portal;
    use stepanova_core::portal::Stamped;

    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::mpsc::channel;
    use std::thread;

    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Named;
    use stepanova_core::glyph::Raster;
    use stepanova_core::profile::Clock;
    use stepanova_core::version::Bump;
    use stepanova_core::version::Semver;

    use crate::ui::geom::Point;
    use crate::ui::ink::Ink;
    use crate::ui::ink::Mark;
    use crate::ui::ink::Width;
    use crate::ui::viewport::Viewport;
    use stepanova_core::color::Color;

    fn insert(doc: &Doc, x: i32) -> Edit {
        let mut ink = Ink::new(
            Mark::ink(Width::Medium, Color::Black),
            Viewport::default(),
        );
        ink.push(Point::new(x, 10), 100);
        ink.push(Point::new(x + 20, 30), 100);
        let body = Body::Stroke(ink.glyph().unwrap());
        Edit::insert(
            GlyphID::ROOT,
            doc.kids(GlyphID::ROOT).len() as u32,
            Tree::leaf(GlyphID(doc.next()), body),
        )
    }

    fn meta() -> Meta {
        Meta::new("Note, 20 Dec 2026".into(), Stamp(1))
    }

    /// A fresh directory that a store runs in, which goes once the store has
    /// ended: before that, what it writes last would bring the directory
    /// back. The store ends once nothing can send it tasks.
    pub(crate) struct Stocked {
        keeper: Option<JoinHandle<()>>,
        dir: TempDir,
    }

    impl Stocked {
        /// One with a new store in it, and what sends that tasks.
        pub(crate) fn new() -> (Self, Sender<Task>) {
            let dir = tempdir().unwrap();
            let store = Store::open(dir.path()).unwrap();
            let (tasks, inbox) = channel();
            let keeper = Some(thread::spawn(move || store.run(inbox)));
            (Self { keeper, dir }, tasks)
        }

        pub(crate) fn path(&self) -> PathBuf {
            self.dir.path().to_owned()
        }

        /// The store as it is on the disk, once all that sent it tasks is
        /// gone.
        pub(crate) fn kept(&mut self) -> Store {
            self.end();
            Store::open(self.dir.path()).unwrap()
        }

        /// The bytes of file `name` in the store.
        pub(crate) fn file(&self, name: &str) -> Vec<u8> {
            fs::read(self.dir.path().join(name)).unwrap_or_default()
        }

        /// Has `store` run again, and what sends it tasks.
        pub(crate) fn run(&mut self, store: Store) -> Sender<Task> {
            let (tasks, inbox) = channel();
            self.keeper = Some(thread::spawn(move || store.run(inbox)));
            tasks
        }

        fn end(&mut self) {
            self.keeper
                .take()
                .map(JoinHandle::join);
        }
    }

    impl Drop for Stocked {
        fn drop(&mut self) {
            self.end();
        }
    }

    /// The root of the PDF in `bytes`.
    fn pdf(bytes: &[u8]) -> Body {
        let arrange = Arrange::Column;
        let media = Hash::of(bytes);
        Body::Pdf(Pdf { media, arrange })
    }

    /// A store with a note the server has some of: a stroke of it is in a
    /// checkpoint since, and another in its journal. Holds the store, the
    /// note, and what it holds.
    fn owing() -> (TempDir, Store, DocID, Doc) {
        let (dir, mut store, doc) = noted();
        let mut live = Doc::new(Body::Canvas);
        [40, 140, 240]
            .into_iter()
            .zip(1..)
            .for_each(|(y, seq)| {
                let edit = wrote(&mut live, y);
                store.task(Task::Journal { edit, doc, seq });
                if seq < 3 {
                    store.task(checkpoint(doc, &live, seq));
                }
                if seq == 1 {
                    acked(&mut store, doc);
                }
            });
        let refs = store.refs(doc).unwrap();
        assert!(refs.base.is_some() && refs.base != Some(refs.head));
        (dir, store, doc, live)
    }

    /// What makes `doc`, a blank note.
    fn created(doc: DocID) -> Task {
        Task::Create {
            tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
            meta: meta(),
            next: 1,
            doc,
        }
    }

    /// Empties object `hash` of `store`, as a worn disk might.
    fn damage(store: &Store, hash: Hash) {
        let path = store.objects.path(&hash);
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"").unwrap();
    }

    fn checkpoint(doc: DocID, live: &Doc, seq: u64) -> Task {
        Task::Checkpoint {
            tree: live.tree(),
            next: live.next(),
            doc,
            seq,
        }
    }

    /// A store in a fresh directory, holding one blank note.
    fn noted() -> (TempDir, Store, DocID) {
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let doc = fresh();
        store.task(created(doc));
        (dir, store, doc)
    }

    /// As [`noted`], a stroke in the note as record 1, and a record 3 that
    /// never follows it: the store, the note, and what it holds.
    fn gapped() -> (TempDir, Store, DocID, Doc) {
        let (dir, mut store, doc) = noted();
        let mut live = Doc::new(Body::Canvas);
        let first = wrote(&mut live, 50);
        store
            .journal(doc, 1, &first)
            .unwrap();
        store
            .journal(doc, 3, &insert(&live, 150))
            .unwrap();
        (dir, store, doc, live)
    }

    /// The thread keeping the store in `dir`, ending once nothing holds
    /// its line, and its line.
    fn kept(dir: &TempDir) -> (JoinHandle<()>, Sender<Task>) {
        let store = Store::open(dir.path()).unwrap();
        let (tasks, inbox) = channel();
        (thread::spawn(move || store.run(inbox)), tasks)
    }

    /// Writes a stroke at `x` in `live`: the edit.
    fn wrote(live: &mut Doc, x: i32) -> Edit {
        let edit = insert(live, x);
        live.apply(&edit).unwrap();
        edit
    }

    /// A reply to hand the store, and where its answer comes.
    fn asked<T>() -> (Reply<T>, Receiver<Option<T>>) {
        let (reply, answer) = channel();
        (Reply(reply), answer)
    }

    fn load(tasks: &Sender<Task>, doc: DocID) -> Option<Loaded> {
        let opens = true;
        ask(tasks, |reply| Task::Load { reply, opens, doc }).unwrap()
    }

    #[test]
    fn questions_are_listed_as_their_turns_are_sent_taken_back_and_answered() {
        let dir = tempdir().unwrap();
        let doc = fresh();
        let mut store = Store::open(dir.path()).unwrap();
        let mut live = Doc::new(Body::Session(Session { width: Sp(1 << 20) }));
        let open = Body::Turn(Box::new(Turn::open()));
        let first =
            Edit::insert(GlyphID::ROOT, 0, Tree::leaf(GlyphID(1), open));
        live.apply(&first).unwrap();
        let ink = Edit::insert(
            GlyphID(1),
            0,
            Tree::leaf(GlyphID(2), Body::Stroke(stroke(100))),
        );
        live.apply(&ink).unwrap();
        store.task(Task::Create {
            tree: live.tree(),
            next: live.next(),
            meta: meta(),
            doc,
        });
        let params = Params::default();
        let mut seq = 0;
        let mut journal = |store: &mut Store, live: &mut Doc, edit: Edit| {
            live.apply(&edit).unwrap();
            seq += 1;
            store.task(Task::Journal { edit, doc, seq });
        };
        let written = |device: DeviceID| Head {
            tree: Hash::of(b"tree"),
            time: Stamp(1),
            parent: None,
            next: 3,
            device,
        };
        let version = store
            .objects
            .put(&seal(&written(store.device())))
            .unwrap();
        let foreign = store
            .objects
            .put(&seal(&written(DeviceID::new([7; 16]))))
            .unwrap();
        let edit = session::close(&live, params).unwrap();
        journal(&mut store, &mut live, edit);
        assert!(
            store.asking().is_empty(),
            "a cut asks nothing yet"
        );
        let (_, edit) = session::send(&live, doc, foreign, 2).unwrap();
        let mut elsewhere = live.clone();
        elsewhere.apply(&edit).unwrap();
        store.reconciled(doc, &elsewhere);
        assert!(
            store.asking().is_empty(),
            "another device's to ask"
        );
        let (one, edit) = session::send(&live, doc, version, 2).unwrap();
        journal(&mut store, &mut live, edit);
        assert_eq!(store.asking(), [one]);
        let (_, edit) = session::withdraw(&live).unwrap();
        journal(&mut store, &mut live, edit);
        assert!(store.asking().is_empty());
        let cancelling = |store: &Store| {
            store
                .questions()
                .unwrap()
                .cancelling
        };
        assert_eq!(cancelling(&store), [one.ticket], "taken back");
        store.taken(one.ticket).unwrap();
        assert!(cancelling(&store).is_empty());
        let edit = session::close(&live, params).unwrap();
        journal(&mut store, &mut live, edit);
        let (two, edit) = session::send(&live, doc, version, 4).unwrap();
        journal(&mut store, &mut live, edit);
        fs::remove_file(dir.path().join(ASKING)).unwrap();
        assert!(store.asking().is_empty(), "the list was lost");
        store.load(doc).unwrap();
        assert_eq!(
            store.asking().len(),
            1,
            "and found again on loading"
        );
        let runs = |ticket: &[u8]| Asked {
            ticket: Hash::of(ticket),
            turn: GlyphID::ROOT,
            version,
            doc,
        };
        let (news, later) = (runs(b"news"), runs(b"later"));
        [news, later, news]
            .into_iter()
            .for_each(|asked| store.ran(asked).unwrap());
        store.load(doc).unwrap();
        assert_eq!(
            store.asking().len(),
            3,
            "each once, loaded or not"
        );
        store.taken(news.ticket).unwrap();
        assert_eq!(
            store.asking(),
            [two, later],
            "it is in the session"
        );
        let elsewhere = Asked {
            doc: DocID::new([8; 16]),
            ..news
        };
        store.ran(elsewhere).unwrap();
        assert_eq!(store.asking().len(), 2, "of no session here");
        let filed = |store: &Store, home: Home| {
            let meta = store.entry(doc).unwrap();
            store
                .file(doc, &Meta { home, ..meta })
                .unwrap();
            store.questions().unwrap().asking
        };
        assert_eq!(
            filed(&store, Home::Server),
            [two],
            "until it is back"
        );
        let wanted = store.wanted().unwrap();
        assert_eq!(
            wanted[0].doc, doc,
            "and it is to come back for that"
        );
        assert_eq!(store.entry(doc).unwrap().home, Home::Wanted);
        assert_eq!(filed(&store, Home::Device), [two, later]);
        let answer = Answer {
            reply: session::Reply {
                blocks: Vec::new(),
                source: String::new(),
            },
            context: Hash::of(b"context"),
            label: "balanced · medium".into(),
            applets: Vec::new(),
        };
        let edit = session::settle(&live, &two, Some(answer)).unwrap();
        journal(&mut store, &mut live, edit);
        assert_eq!(store.asking(), [later], "answered");
        assert!(
            cancelling(&store).is_empty(),
            "nothing to take back"
        );
    }

    #[test]
    fn the_sync_thread_waits_for_a_late_store_where_the_app_gives_up() {
        let late = || {
            let (tasks, inbox) = channel::<Task>();
            thread::spawn(move || {
                let Ok(Task::Spare(reply)) = inbox.recv() else {
                    return;
                };
                thread::sleep(Duration::from_millis(200));
                let _ = reply.send(Ok(Vec::new()));
            });
            tasks
        };
        let patience = Some(Duration::from_millis(20));
        let hurried = super::asked(&late(), Task::Spare, patience);
        assert_eq!(hurried.unwrap(), None, "the app gives up");
        let waited = wait(&late(), Task::Spare);
        assert!(waited.unwrap().is_some(), "the sync thread waits");
    }

    #[test]
    fn the_server_is_kept_and_its_address_outlives_its_token() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(store.bond().unwrap(), None);
        let paired = Bond {
            address: Address::parse("10.11.99.2").unwrap(),
            token: Some("t1".into()),
            pin: None,
        };
        store.bind(&paired).unwrap();
        assert_eq!(store.bond().unwrap(), Some(paired.clone()));
        store.unpair().unwrap();
        let unpaired = Bond {
            token: None,
            ..paired
        };
        assert_eq!(store.bond().unwrap(), Some(unpaired));
    }

    #[test]
    fn a_feed_read_by_a_build_of_older_protocols_is_read_again() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(store.trail(), Trail::default());
        let [one, two] = [1, 2].map(|n| NewsID::new([n; 16]));
        store.hear(Some(two)).unwrap();
        store.read(one).unwrap();
        let trail = Trail {
            heard: Some(two),
            read: Some(one),
        };
        assert_eq!(store.trail(), trail);
        let path = dir.path().join("cursor");
        let older = format!("{one}\n{two}\n{}\n", PROTOCOL.1 - 1);
        fs::write(&path, older).unwrap();
        let again = Trail {
            read: None,
            ..trail
        };
        assert_eq!(
            store.trail(),
            again,
            "but what was heard still holds"
        );
        fs::write(&path, "5\n6\n").unwrap();
        assert_eq!(
            store.trail(),
            Trail::default(),
            "nor has it names"
        );
    }

    #[test]
    fn a_list_that_cannot_be_read_is_never_written_back_short() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let (one, two) = (fresh(), fresh());
        store.condemn(one).unwrap();
        let path = dir.path().join("deleting");
        let locked = fs::Permissions::from_mode(0o000);
        fs::set_permissions(&path, locked).unwrap();
        assert!(
            store.condemn(two).is_err(),
            "not read, not written"
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(store.pending(), [one], "still listed");
    }

    #[test]
    fn a_store_still_held_is_waited_for_a_moment() {
        let dir = tempdir().unwrap();
        let first = Store::open(dir.path()).unwrap();
        assert!(
            Store::open(dir.path()).is_err(),
            "never two at once"
        );
        let ending = thread::spawn(move || {
            thread::sleep(STEP * 3);
            drop(first);
        });
        assert!(Store::open(dir.path()).is_ok());
        ending.join().unwrap();
    }

    #[test]
    fn documents_survive_journal_checkpoint_and_reopening() {
        let dir = tempdir().unwrap();
        let doc = fresh();
        let (worker, tasks) = kept(&dir);
        tasks.send(created(doc)).unwrap();
        let mut live = Doc::new(Body::Canvas);
        (1..=3).for_each(|seq| {
            let edit = wrote(&mut live, seq as i32 * 50);
            tasks
                .send(Task::Journal { edit, doc, seq })
                .unwrap();
        });
        let loaded = load(&tasks, doc).unwrap();
        assert_eq!(loaded.seq, 3);
        assert_eq!(seal(&loaded.doc.tree()), seal(&live.tree()));
        tasks
            .send(checkpoint(doc, &live, 3))
            .unwrap();
        let edit = Edit::Remove { id: GlyphID(1) };
        live.apply(&edit).unwrap();
        tasks
            .send(Task::Journal { edit, doc, seq: 4 })
            .unwrap();
        drop(tasks);
        worker.join().unwrap();

        let store = Store::open(dir.path()).unwrap();
        assert_eq!(store.catalog(), vec![(doc, meta())]);
        let (tasks, inbox) = channel();
        let worker = thread::spawn(move || store.run(inbox));
        let loaded = load(&tasks, doc).unwrap();
        assert_eq!(loaded.seq, 4);
        assert_eq!(seal(&loaded.doc.tree()), seal(&live.tree()));
        assert!(load(&tasks, fresh()).is_none());
        drop(tasks);
        worker.join().unwrap();
    }

    #[test]
    fn a_refused_record_keeps_what_came_before_it() {
        let dir = tempdir().unwrap();
        let doc = fresh();
        let (worker, tasks) = kept(&dir);
        tasks.send(created(doc)).unwrap();
        let mut live = Doc::new(Body::Canvas);
        let edit = wrote(&mut live, 50);
        let again = edit.clone();
        tasks
            .send(Task::Journal { edit, doc, seq: 1 })
            .unwrap();
        let edit = again;
        tasks
            .send(Task::Journal { edit, doc, seq: 2 })
            .unwrap();
        let loaded = load(&tasks, doc).unwrap();
        assert_eq!(loaded.seq, 1);
        assert_eq!(seal(&loaded.doc.tree()), seal(&live.tree()));
        let reloaded = load(&tasks, doc).unwrap();
        assert_eq!(reloaded.seq, 1);
        drop(tasks);
        worker.join().unwrap();
        let folder = dir
            .path()
            .join("docs")
            .join(doc.to_string());
        let aside = fs::read_dir(folder)
            .unwrap()
            .filter_map(|entry| Some(entry.ok()?.path()))
            .find(|path| {
                path.to_string_lossy()
                    .contains("journal.1.")
            })
            .unwrap();
        assert!(
            fs::read_dir(aside)
                .unwrap()
                .count()
                > 0,
            "nothing lost"
        );
    }

    #[test]
    fn the_buffer_is_kept_and_what_it_names_outlives_sweeps() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let objects = Objects::open(&dir.path().join("objects")).unwrap();
        let (held, loose) = (
            objects.put(b"held").unwrap(),
            objects.put(b"loose").unwrap(),
        );
        let buffer = Buffer {
            entries: vec![holding(held)],
        };
        let (tasks, inbox) = channel();
        let worker = thread::spawn(move || store.run(inbox));
        tasks
            .send(Task::Buffer(buffer.clone()))
            .unwrap();
        drop(tasks);
        worker.join().unwrap();
        let left = objects.list().unwrap();
        assert!(left.contains(&held), "held");
        assert!(!left.contains(&loose), "swept");
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(
            store.buffer().unwrap(),
            buffer,
            "kept across a restart"
        );
        let kept =
            store.guards[&Why::Buffer].contains(&(None, Named::File(held)));
        assert!(kept, "and from the next sweep");
    }

    /// A tree naming file `png`: a raster showing it.
    fn holding(png: Hash) -> Tree {
        let raster = Raster {
            height: Sp(10),
            width: Sp(10),
            px: (1, 1),
            png,
        };
        Tree::leaf(GlyphID(1), Body::Raster(raster))
    }

    #[test]
    fn the_first_batch_after_opening_sweeps_what_no_head_reaches() {
        let (dir, mut store, doc) = noted();
        let mut live = Doc::new(Body::Canvas);
        (1..=3).for_each(|seq| {
            let edit = wrote(&mut live, seq as i32 * 40);
            store.task(Task::Journal { edit, doc, seq });
            store.task(checkpoint(doc, &live, seq));
        });
        store.sync();
        drop(store);
        let objects = Objects::open(&dir.path().join("objects")).unwrap();
        assert_eq!(
            objects.list().unwrap().len(),
            8,
            "nothing swept yet"
        );
        let entry = dir
            .path()
            .join("docs")
            .join(doc.to_string())
            .join("meta");
        fs::remove_file(entry).unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(
            objects.list().unwrap().len(),
            8,
            "not while opening"
        );
        let (tasks, inbox) = channel();
        let worker = thread::spawn(move || store.run(inbox));
        let loaded = load(&tasks, doc).unwrap();
        assert_eq!(seal(&loaded.doc.tree()), seal(&live.tree()));
        drop(tasks);
        worker.join().unwrap();
        assert_eq!(
            objects.list().unwrap().len(),
            4,
            "after the first batch, even with a half-made entry: the latest \
             head and tree; the heads before it are not kept, as the server \
             never had the note; and those of how the tablet is set"
        );
    }

    #[test]
    fn a_minted_version_outlives_sweeps_and_forks_into_a_new_document() {
        let dir = tempdir().unwrap();
        let (doc, copy) = (fresh(), fresh());
        let (worker, tasks) = kept(&dir);
        tasks.send(created(doc)).unwrap();
        let mut live = Doc::new(Body::Canvas);
        wrote(&mut live, 40);
        let mints = minted(&tasks, doc, &live, 1, "First").unwrap();
        assert_eq!(mints.len(), 1);
        let (head, then) = (mints[0].head, live.tree());
        assert!(
            minted(&tasks, doc, &live, 1, "Stale").is_none(),
            "nothing changed, nothing minted"
        );
        (2..=3).for_each(|seq| {
            wrote(&mut live, seq as i32 * 40);
            tasks
                .send(checkpoint(doc, &live, seq))
                .unwrap();
        });
        tasks
            .send(Task::Entry {
                changes: vec![Change::Fact(Fact::Hidden(true))],
                doc,
            })
            .unwrap();
        drop(tasks);
        worker.join().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let entry = store.catalog().remove(0).1;
        assert_eq!(
            entry.mints.len(),
            1,
            "a stale entry keeps the version"
        );
        let (tasks, inbox) = channel();
        let worker = thread::spawn(move || store.run(inbox));
        let answer = ask(&tasks, tell(move |store| store.version(head)));
        let version = answer.unwrap().unwrap();
        assert_eq!(
            seal(&version.tree()),
            seal(&then),
            "kept by the sweep"
        );
        let answer = ask(&tasks, |reply| Task::Fork {
            tree: version.tree(),
            next: version.next(),
            meta: meta(),
            doc: copy,
            reply,
        });
        assert_eq!(answer.unwrap(), Some(()), "forked");
        let forked = load(&tasks, copy).unwrap();
        assert_eq!(seal(&forked.doc.tree()), seal(&then));
        let latest = load(&tasks, doc).unwrap();
        assert_eq!(seal(&latest.doc.tree()), seal(&live.tree()));
        drop(tasks);
        worker.join().unwrap();
    }

    /// A note of three strokes, the first minted, each checkpointed, and
    /// swept, whose latest tree is then damaged: how many strokes it opens
    /// with, `base` checkpoints back being what the server acknowledged.
    fn survives(base: Option<usize>) -> Option<usize> {
        let (dir, mut store, doc) = noted();
        let mut live = Doc::new(Body::Canvas);
        let mut heads = Vec::new();
        (1..=3u64).for_each(|seq| {
            wrote(&mut live, seq as i32 * 40);
            let (tree, next) = (live.tree(), live.next());
            match seq {
                1 => {
                    let minting = Minting {
                        print: digest(&live, GlyphID::ROOT).unwrap(),
                        message: "First".into(),
                        bump: Bump::Minor,
                        next,
                        tree,
                        seq,
                    };
                    store.mint(doc, minting).unwrap();
                },
                _ => store
                    .checkpoint(doc, seq, &tree, next)
                    .unwrap(),
            }
            heads.push(store.refs(doc).unwrap().head);
        });
        let refs = store.refs(doc).unwrap();
        let base = base.map(|back| heads[heads.len() - 1 - back]);
        store
            .point(doc, &Refs { base, ..refs })
            .unwrap();
        let mut known = Known::default();
        gc::sweep(dir.path(), &store.objects, (&[], &mut known)).unwrap();
        let head: Head = open(
            &store
                .objects
                .read(&heads[2])
                .unwrap(),
        )
        .unwrap();
        let tree = store.objects.path(&head.tree);
        fs::remove_file(&tree).unwrap();
        fs::write(&tree, b"damaged").unwrap();
        let loaded = store.load(doc).ok()?;
        Some(
            loaded
                .doc
                .kids(GlyphID::ROOT)
                .len(),
        )
    }

    #[test]
    fn a_damaged_note_opens_at_its_version_after_a_sweep() {
        let found = [
            ("pushed", survives(Some(0))),
            ("one behind", survives(Some(1))),
            ("two behind", survives(Some(2))),
            ("never pushed", survives(None)),
        ];
        assert!(
            found
                .iter()
                .all(|(_, n)| *n == Some(1)),
            "{found:?}"
        );
    }

    /// Damages the tree of the latest checkpoint of `doc`.
    fn wear(store: &Store, doc: DocID) {
        let head = store.refs(doc).unwrap().head;
        let bytes = store.objects.read(&head).unwrap();
        let checkpoint: Head = open(&bytes).unwrap();
        damage(store, checkpoint.tree);
    }

    /// A bond with a server, as once paired with it.
    fn bond() -> Bond {
        Bond {
            address: Address::parse("server.local").unwrap(),
            token: Some("token".into()),
            pin: None,
        }
    }

    #[test]
    fn a_damaged_checkpoint_the_server_has_comes_back_from_it() {
        let (_dir, mut store, doc) = noted();
        store.bind(&bond()).unwrap();
        let mut live = Doc::new(Body::Canvas);
        wrote(&mut live, 40);
        store.task(checkpoint(doc, &live, 1));
        wrote(&mut live, 80);
        store.task(checkpoint(doc, &live, 2));
        acked(&mut store, doc);
        let server = stored(&store);
        let since = wrote(&mut live, 120);
        store
            .journal(doc, 3, &since)
            .unwrap();
        let head = store.refs(doc).unwrap().head;
        wear(&store, doc);
        assert!(store.load(doc).is_err(), "never at an older one");
        assert_eq!(
            store.outbox(doc).unwrap(),
            None,
            "nor that pushed"
        );
        let wanted = store.wanted().unwrap();
        assert_eq!(wanted[0].latest, Some(head));
        assert!(store.land(doc, &server).unwrap());
        assert_eq!(store.wanted().unwrap(), Vec::new());
        let loaded = store.load(doc).unwrap();
        assert_eq!(
            loaded.doc.tree(),
            live.tree(),
            "and the ink since"
        );
    }

    #[test]
    fn a_damaged_checkpoint_never_sent_gives_way_to_the_servers() {
        let (dir, mut store, doc) = noted();
        store.bind(&bond()).unwrap();
        let mut live = Doc::new(Body::Canvas);
        wrote(&mut live, 40);
        store.task(checkpoint(doc, &live, 1));
        acked(&mut store, doc);
        let (sent, server) = (live.tree(), stored(&store));
        let base = store.refs(doc).unwrap().head;
        wrote(&mut live, 80);
        store.task(checkpoint(doc, &live, 2));
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        swept(&mut store);
        damage(&store, store.refs(doc).unwrap().head);
        assert!(store.load(doc).is_err());
        let wanted = store.wanted().unwrap();
        assert_eq!(wanted[0].latest, Some(base));
        assert!(store.land(doc, &server).unwrap());
        let loaded = store.load(doc).unwrap();
        assert_eq!(
            loaded.doc.tree(),
            sent,
            "what the server took last"
        );
        assert_eq!(store.outbox(doc).unwrap(), None);
    }

    #[test]
    fn a_damaged_checkpoint_the_server_lost_too_opens_at_an_older_one() {
        let (_dir, mut store, doc) = noted();
        store.bind(&bond()).unwrap();
        let mut live = Doc::new(Body::Canvas);
        wrote(&mut live, 40);
        store.task(checkpoint(doc, &live, 1));
        let older = live.tree();
        wrote(&mut live, 80);
        store.task(checkpoint(doc, &live, 2));
        acked(&mut store, doc);
        let base = store.refs(doc).unwrap().head;
        wear(&store, doc);
        assert!(store.load(doc).is_err());
        store.lose(doc).unwrap();
        assert_eq!(store.wanted().unwrap(), Vec::new());
        let loaded = store.load(doc).unwrap();
        assert_eq!(loaded.doc.tree(), older);
        let outbox = store.outbox(doc).unwrap().unwrap();
        assert_eq!(outbox.base, Some(base));
        let mut chain = version::ancestry(&store.objects, outbox.head);
        let (_, head) = chain.next().unwrap().unwrap();
        assert_eq!(head.parent, Some(base), "so the server takes it");
    }

    /// Mints `live` as journal record `seq` of `doc`, called `message`.
    fn minted(
        tasks: &Sender<Task>,
        doc: DocID,
        live: &Doc,
        seq: u64,
        message: &str,
    ) -> Option<Vec<Mint>> {
        let minting = Minting {
            print: digest(live, GlyphID::ROOT).unwrap(),
            message: message.into(),
            bump: Bump::Minor,
            next: live.next(),
            tree: live.tree(),
            seq,
        };
        ask(tasks, |reply| Task::Mint {
            minting,
            reply,
            doc,
        })
        .unwrap()
    }

    #[test]
    fn an_entry_never_overwrites_one_it_cannot_read() {
        let (_dir, mut store, doc) = noted();
        let path = store.dir(doc).join("meta");
        fs::write(&path, b"damaged").unwrap();
        store.task(Task::Entry {
            changes: vec![Change::Fact(Fact::Hidden(true))],
            doc,
        });
        assert_eq!(
            fs::read(&path).unwrap(),
            b"damaged",
            "left for repair"
        );
    }

    #[test]
    fn a_link_keeps_its_version_after_its_source_is_deleted() {
        let dir = tempdir().unwrap();
        let (source, note) = (fresh(), fresh());
        let (worker, tasks) = kept(&dir);
        [source, note]
            .into_iter()
            .for_each(|doc| {
                tasks.send(created(doc)).unwrap();
            });
        let mut live = Doc::new(Body::Canvas);
        wrote(&mut live, 40);
        let head = minted(&tasks, source, &live, 1, "Linked").unwrap()[0].head;
        let copied = live.tree().kids.remove(0);
        let snap = Tree {
            kids: vec![Tree {
                id: GlyphID(3),
                ..copied
            }],
            ..Tree::leaf(GlyphID(2), Body::Snap)
        };
        let portal = Portal {
            origin: Origin {
                version: Stamped {
                    number: Semver::next(None, Bump::Minor),
                    head,
                },
                cite: "Source".into(),
                path: Path {
                    chain: Vec::new(),
                    sel: Selector::Whole,
                    doc: source,
                },
                when: Stamp(1),
            },
            taken: Print::new([0; 32]),
            form: Form::Region,
            mask: Vec::new(),
            linked: true,
        };
        let link = Edit::insert(
            GlyphID::ROOT,
            0,
            Tree {
                kids: vec![snap],
                ..Tree::leaf(GlyphID(1), Body::Portal(Box::new(portal)))
            },
        );
        tasks
            .send(Task::Journal {
                edit: link,
                doc: note,
                seq: 1,
            })
            .unwrap();
        tasks
            .send(Task::Delete { doc: source })
            .unwrap();
        drop(tasks);
        worker.join().unwrap();
        let objects = Objects::open(&dir.path().join("objects")).unwrap();
        assert!(objects.has(&head), "kept by the journal");
        let (worker, tasks) = kept(&dir);
        let loaded = load(&tasks, note).unwrap();
        tasks
            .send(checkpoint(note, &loaded.doc, 1))
            .unwrap();
        drop(tasks);
        worker.join().unwrap();
        let (worker, tasks) = kept(&dir);
        assert!(
            ask(&tasks, tell(move |store| store.version(head)))
                .unwrap()
                .is_some(),
            "kept by the checkpoint"
        );
        let answer = ask(&tasks, |reply| {
            Task::Sync(0, Box::new(move |s| reply.send(s.outbox(note))))
        });
        let outbox = answer.unwrap().flatten().unwrap();
        assert!(
            outbox.hashes.contains(&head),
            "and backed up with the note that links it"
        );
        drop(tasks);
        worker.join().unwrap();
    }

    /// Has the server take all `store` would push of `doc`.
    fn acked(store: &mut Store, doc: DocID) {
        let outbox = store
            .outbox(doc)
            .unwrap()
            .expect("something to push");
        let mints = outbox.sent + outbox.mints.len() as u32;
        let acked = Acked {
            head: Some(outbox.head),
            mints,
        };
        if let Some(draft) = store.draft(doc).unwrap() {
            store
                .entered(doc, draft.to)
                .unwrap();
        }
        store.pushed(doc, acked).unwrap();
        assert_eq!(store.outbox(doc).unwrap(), None);
    }

    #[test]
    fn a_change_the_tablet_stopped_in_the_middle_of_is_finished() {
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let file = b"%PDF-1.4 a book";
        let doc = store
            .import(file, &meta(), pdf(file))
            .unwrap();
        let tagged = |has| Fact::Tag("New".into(), has);
        let missing = DocID::new([9; 16]);
        let values = vec![
            Value::Entry(missing, tagged(true)),
            Value::Entry(doc, tagged(true)),
            Value::Config(Piece::Clock(Clock::Half)),
        ];
        store
            .keep(PROMISE, Some(bytes(&values)))
            .unwrap();
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        assert_eq!(listed(&store, doc).work.tags, ["New"]);
        let profile = store.profile().unwrap();
        assert_eq!(
            profile.settings.clock,
            Clock::Half,
            "the rest, though one of them is gone"
        );
        store
            .change(doc, &[Change::Fact(tagged(false))])
            .unwrap();
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        let tags = listed(&store, doc).work.tags;
        assert!(tags.is_empty(), "done once, and not again");
    }

    /// Every object of `store`, by its name.
    fn stored(store: &Store) -> Vec<(Hash, Kept)> {
        let hashes = store.objects.list().unwrap();
        hashes
            .into_iter()
            .map(|hash| {
                let bytes = store.objects.read(&hash).unwrap();
                (hash, Kept::Held(bytes))
            })
            .collect()
    }

    /// Unloads `doc`, the server seen to hold all of it.
    fn parted(store: &mut Store, doc: DocID) {
        store.unload(doc, None).unwrap();
        store.part(doc).unwrap();
    }

    /// The entry of `doc`, as the library lists it.
    fn listed(store: &Store, doc: DocID) -> Meta {
        store
            .catalog()
            .into_iter()
            .find(|(id, _)| *id == doc)
            .unwrap()
            .1
    }

    #[test]
    fn a_document_unloaded_leaves_all_but_its_entry_and_comes_back_whole() {
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let file = b"%PDF-1.4 a big book";
        let doc = store
            .import(file, &meta(), pdf(file))
            .unwrap();
        assert!(
            store.spare().unwrap().is_empty(),
            "never backed up"
        );
        assert!(store.unload(doc, None).is_err());
        assert!(store.load(doc).is_ok(), "and nothing let go of");
        acked(&mut store, doc);
        let spare = store.spare().unwrap();
        assert_eq!(spare.len(), 1);
        assert!(spare[0].1 >= file.len() as u64, "{spare:?}");
        let content = store.load(doc).unwrap().doc.tree();
        let server = stored(&store);
        store
            .unload(doc, Some(b"a preview"))
            .unwrap();
        store.part(doc).unwrap();
        store.tidy();
        assert_eq!(store.objects.list().unwrap(), Vec::new());
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        assert_eq!(store.cover(doc).unwrap(), b"a preview");
        assert_eq!(listed(&store, doc).home, Home::Server);
        assert!(store.load(doc).is_err(), "nothing to open");
        assert!(
            store.refs(doc).is_ok(),
            "nor is it taken for damaged"
        );
        assert_eq!(store.pushes().len(), 0);
        assert_eq!(store.wanted().unwrap(), Vec::new());
        store.want(doc, true).unwrap();
        let wanted = store.wanted().unwrap();
        let head = store.refs(doc).unwrap().head;
        assert_eq!(wanted[0].latest, Some(head));
        assert!(store.land(doc, &server).unwrap());
        assert_eq!(listed(&store, doc).home, Home::Device);
        assert_eq!(store.load(doc).unwrap().doc.tree(), content);
        store.tidy();
        assert!(store.load(doc).is_ok(), "and it is kept");
    }

    #[test]
    fn a_document_unloaded_stays_until_the_server_is_seen_to_hold_it() {
        let dir = tempdir().unwrap();
        let (telling, heard) = channel();
        let mut store = Store::open(dir.path()).unwrap();
        let doc = store
            .import(b"%PDF-1.4", &meta(), pdf(b"%PDF-1.4"))
            .unwrap();
        acked(&mut store, doc);
        let content = store.load(doc).unwrap().doc.tree();
        store.unload(doc, None).unwrap();
        swept(&mut store);
        drop(store);
        let mut store = Store::open(dir.path())
            .unwrap()
            .telling(telling);
        swept(&mut store);
        let [distant] = &store.distant()[..] else {
            panic!("one is on the server");
        };
        assert!(distant.here);
        let file = Hash::of(b"%PDF-1.4");
        assert!(distant.hashes.contains(&file), "{distant:?}");
        let echo = Pulled {
            head: Some(store.refs(doc).unwrap().head),
            ..Pulled::default()
        };
        store.pull(doc, &echo).unwrap();
        store.want(doc, true).unwrap();
        assert!(matches!(
            heard.try_recv(),
            Ok(Report::News(News::Landed(of, Ok(())))) if of == doc
        ));
        assert_eq!(store.load(doc).unwrap().doc.tree(), content);
        parted(&mut store, doc);
        swept(&mut store);
        assert_eq!(store.objects.list().unwrap(), Vec::new());
        let checkpoint = store.refs(doc).unwrap().head;
        let distant = Distant {
            hashes: vec![checkpoint],
            here: false,
            doc,
        };
        assert_eq!(store.distant(), [distant]);
    }

    #[test]
    fn a_document_wanted_no_longer_is_not_stored_as_it_comes() {
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let doc = store
            .import(b"%PDF-1.4", &meta(), pdf(b"%PDF-1.4"))
            .unwrap();
        acked(&mut store, doc);
        let server = stored(&store);
        parted(&mut store, doc);
        store.tidy();
        store.want(doc, true).unwrap();
        store.want(doc, false).unwrap();
        assert!(!store.land(doc, &server).unwrap());
        assert_eq!(store.objects.list().unwrap(), Vec::new());
        assert_eq!(listed(&store, doc).home, Home::Server);
    }

    #[test]
    fn an_edit_not_backed_up_keeps_its_note_on_the_tablet() {
        let (_dir, mut store, doc) = noted();
        acked(&mut store, doc);
        assert_eq!(store.spare().unwrap().len(), 1);
        let mut live = Doc::new(Body::Canvas);
        let edit = wrote(&mut live, 50);
        store
            .journal(doc, 1, &edit)
            .unwrap();
        assert!(store.spare().unwrap().is_empty());
        assert!(store.unload(doc, None).is_err());
        store.task(checkpoint(doc, &live, 1));
        assert!(store.unload(doc, None).is_err());
        acked(&mut store, doc);
        parted(&mut store, doc);
        let more = insert(&live, 90);
        assert!(
            store
                .journal(doc, 2, &more)
                .is_err()
        );
    }

    #[test]
    fn an_entry_changed_while_its_content_is_away_is_pushed_alone() {
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let doc = store
            .import(b"%PDF-1.4", &meta(), pdf(b"%PDF-1.4"))
            .unwrap();
        acked(&mut store, doc);
        parted(&mut store, doc);
        store.tidy();
        store.task(Task::Entry {
            changes: vec![Change::Fact(Fact::Title("Renamed".into()))],
            doc,
        });
        assert_eq!(store.pushes().len(), 1);
        let outbox = store.outbox(doc).unwrap().unwrap();
        let draft = store.draft(doc).unwrap().unwrap();
        let card: Card = open(&draft.objects[0]).unwrap();
        assert_eq!(card.title, "Renamed");
        assert_eq!(outbox.hashes, Vec::new());
        acked(&mut store, doc);
        assert_eq!(store.pushes().len(), 0);
    }

    #[test]
    fn a_pull_leaves_the_content_of_a_document_away_on_the_server() {
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let doc = store
            .import(b"%PDF-1.4", &meta(), pdf(b"%PDF-1.4"))
            .unwrap();
        acked(&mut store, doc);
        parted(&mut store, doc);
        store.tidy();
        let head = Hash::of(b"as another tablet left it");
        let card = Card {
            title: "Theirs".into(),
            ..meta().card()
        };
        let entry = Theirs {
            latest: Hash::of(b"as it named it"),
            arrived: false,
            card,
        };
        let pulled = Pulled {
            entry: Some(entry),
            head: Some(head),
            ..Pulled::default()
        };
        let taken = store
            .pull(doc, &pulled)
            .unwrap()
            .unwrap();
        assert_eq!(
            (taken.title.as_str(), taken.home),
            ("Theirs", Home::Server)
        );
        store.want(doc, true).unwrap();
        let wanted = store.wanted().unwrap();
        assert_eq!(wanted[0].latest, Some(head));
        assert_eq!(store.outbox(doc).unwrap(), None);
    }

    /// What was taken of version `head` of `doc`: a link, if `linked`, or a
    /// copy.
    pub(crate) fn taken((doc, head): (DocID, Hash), linked: bool) -> Body {
        let origin = Origin {
            version: Stamped {
                number: Semver::next(None, Bump::Minor),
                head,
            },
            cite: "Book".into(),
            path: Path {
                chain: Vec::new(),
                sel: Selector::Whole,
                doc,
            },
            when: Stamp(1),
        };
        let mask = vec![geom::Shape::Lasso(vec![
            geom::Point::new(Sp(0), Sp(0)),
            geom::Point::new(Sp(900), Sp(0)),
            geom::Point::new(Sp(900), Sp(900)),
        ])];
        Body::Portal(Box::new(Portal {
            taken: Print::new([0; 32]),
            form: Form::Region,
            linked,
            mask,
            origin,
        }))
    }

    #[test]
    fn a_link_to_a_document_does_not_keep_its_file_once_it_is_unloaded() {
        let (_dir, mut store, note) = noted();
        let file = b"%PDF-1.4 a big book";
        let book = store
            .import(file, &meta(), pdf(file))
            .unwrap();
        acked(&mut store, book);
        let head = store.refs(book).unwrap().head;
        let body = taken((book, head), true);
        let mut live = Doc::new(Body::Canvas);
        let edit = Edit::insert(
            GlyphID::ROOT,
            0,
            Tree {
                kids: vec![Tree::leaf(GlyphID(2), Body::Snap)],
                ..Tree::leaf(GlyphID(1), body)
            },
        );
        live.apply(&edit).unwrap();
        store.task(checkpoint(note, &live, 1));
        let links = Link::all(&live);
        assert_eq!(links.len(), 1);
        let entry = store.entry(note).unwrap();
        store
            .file(note, &Meta { links, ..entry })
            .unwrap();
        let spare = store.spare().unwrap();
        assert!(
            spare.is_empty(),
            "the note's link is not backed up"
        );
        acked(&mut store, note);
        let freed = store.spare().unwrap();
        let freed = freed
            .iter()
            .find(|(doc, _)| *doc == book);
        assert!(freed.unwrap().1 >= file.len() as u64, "{freed:?}");
        let server = stored(&store);
        parted(&mut store, book);
        store.tidy();
        assert!(!store.objects.has(&Hash::of(file)));
        assert!(!store.objects.has(&head));
        assert_eq!(
            store
                .load(note)
                .unwrap()
                .doc
                .tree(),
            live.tree()
        );
        wrote(&mut live, 40);
        store.task(checkpoint(note, &live, 2));
        assert!(
            store
                .outbox(note)
                .unwrap()
                .is_some()
        );
        let broken = fresh();
        store.task(created(broken));
        let worn = store.refs(broken).unwrap().head;
        damage(&store, worn);
        store.want(book, true).unwrap();
        let wanted = store.wanted().unwrap();
        assert_eq!(wanted[0].latest, Some(head));
        assert_eq!(
            wanted[0].stamps,
            BTreeSet::from([head]),
            "a note that does not read hides no other's links"
        );
        store.delete(broken).unwrap();
        assert!(store.land(book, &server).unwrap());
        store.tidy();
        assert!(store.objects.has(&Hash::of(file)));
    }

    /// An edit that pastes the picture `png`, as glyph 1 of a note.
    fn pasted(png: Hash) -> Edit {
        let raster = Raster {
            height: Sp(9),
            width: Sp(9),
            px: (1, 1),
            png,
        };
        let copy = taken((fresh(), Hash::of(b"a version")), false);
        let shown = Tree {
            kids: vec![Tree::leaf(GlyphID(3), Body::Raster(raster))],
            ..Tree::leaf(GlyphID(2), Body::Snap)
        };
        Edit::insert(
            GlyphID::ROOT,
            0,
            Tree {
                kids: vec![shown],
                ..Tree::leaf(GlyphID(1), copy)
            },
        )
    }

    /// Has `store` sweep, with an empty buffer, as after a deletion.
    fn swept(store: &mut Store) {
        store.task(Task::Buffer(Buffer::default()));
        store.untidy = true;
        store.tidy();
    }

    #[test]
    fn what_undo_may_bring_back_outlives_a_sweep() {
        let (dir, mut store, doc) = noted();
        let png = store
            .objects
            .put(b"a picture")
            .unwrap();
        let mut live = Doc::new(Body::Canvas);
        let edits = [pasted(png), Edit::Remove { id: GlyphID(1) }];
        edits
            .iter()
            .zip(1..)
            .for_each(|(edit, seq)| {
                live.apply(edit).unwrap();
                store
                    .journal(doc, seq, edit)
                    .unwrap();
            });
        store.task(checkpoint(doc, &live, 2));
        swept(&mut store);
        assert!(
            store.objects.has(&png),
            "the note may be open still"
        );
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        swept(&mut store);
        assert!(
            !store.objects.has(&png),
            "nothing can undo that far"
        );
    }

    #[test]
    fn what_is_yet_to_be_placed_outlives_sweeps_until_it_is() {
        let (_dir, mut store, doc) = noted();
        let there = |store: &mut Store, bytes: &[u8]| {
            store.untidy = true;
            store.tidy();
            store.objects.has(&Hash::of(bytes))
        };
        let (reply, _heard) = channel();
        store.task(Task::Put {
            bytes: b"a cutting".to_vec(),
            reply: Reply(reply),
        });
        assert!(there(&mut store, b"a cutting"), "just stored");
        store.task(Task::Buffer(Buffer::default()));
        assert!(
            !there(&mut store, b"a cutting"),
            "another is held"
        );
        let asked = Asked {
            version: Hash::of(b"version"),
            ticket: Hash::of(b"monday"),
            turn: GlyphID::ROOT,
            doc,
        };
        store.ran(asked).unwrap();
        let known = store
            .objects
            .put(b"a figure known")
            .unwrap();
        let figures = [Hash::of(b"a figure"), known];
        store
            .hold(asked.ticket, &figures, &[b"a figure".to_vec()])
            .unwrap();
        store.task(Task::Buffer(Buffer::default()));
        assert!(
            there(&mut store, b"a figure")
                && there(&mut store, b"a figure known"),
            "its answer is to come"
        );
        store.taken(asked.ticket).unwrap();
        assert!(
            !there(&mut store, b"a figure"),
            "nothing shows it"
        );
    }

    #[test]
    fn what_undo_might_bring_back_goes_once_the_note_is_shut() {
        let (_dir, mut store, doc) = noted();
        let png = store
            .objects
            .put(b"a picture")
            .unwrap();
        let mut live = Doc::new(Body::Canvas);
        live.apply(&pasted(png)).unwrap();
        live.apply(&Edit::Remove { id: GlyphID(1) })
            .unwrap();
        store
            .journal(doc, 1, &pasted(png))
            .unwrap();
        store.task(checkpoint(doc, &live, 1));
        store.task(Task::Shut(doc));
        swept(&mut store);
        assert!(!store.objects.has(&png), "nothing can undo that");
    }

    #[test]
    fn what_a_note_held_as_it_opened_outlives_a_sweep() {
        let (dir, mut store, doc) = noted();
        let png = store
            .objects
            .put(b"a picture")
            .unwrap();
        let mut live = Doc::new(Body::Canvas);
        live.apply(&pasted(png)).unwrap();
        store.task(checkpoint(doc, &live, 1));
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        store.load(doc).unwrap();
        let gone = Edit::Remove { id: GlyphID(1) };
        live.apply(&gone).unwrap();
        store
            .journal(doc, 2, &gone)
            .unwrap();
        store.task(checkpoint(doc, &live, 2));
        swept(&mut store);
        assert!(store.objects.has(&png), "undo names it");
        acked(&mut store, doc);
        parted(&mut store, doc);
        swept(&mut store);
        assert!(
            !store.objects.has(&png),
            "the note is not here any more"
        );
    }

    #[test]
    fn what_the_store_said_it_holds_stays_until_the_next_haul() {
        let (_dir, mut store, _) = noted();
        let png = store
            .objects
            .put(b"a picture")
            .unwrap();
        assert_eq!(store.lacks(&[Named::File(png)]), Vec::new());
        swept(&mut store);
        assert!(
            store.objects.has(&png),
            "what names it is on its way"
        );
        store.staging();
        swept(&mut store);
        assert!(!store.objects.has(&png), "nothing came");
    }

    #[test]
    fn room_made_for_a_fetch_leaves_what_came_of_it_already() {
        let (_dir, mut store, _) = noted();
        let bytes = b"a book".to_vec();
        let book = Hash::of(&bytes);
        let full = Cell::new(true);
        let come = [(book, Kept::Held(bytes))];
        store.adopt(&come).unwrap();
        let next = store.roomy(|store| match full.replace(false) {
            true => Err(io::Error::from(ErrorKind::StorageFull).into()),
            false => Ok(store
                .objects
                .put(b"its checkpoint")?),
        });
        assert!(next.is_ok(), "in the room made");
        assert!(
            store.objects.has(&book),
            "swept with what was loose"
        );
    }

    #[test]
    fn checkpoints_replaced_are_swept_in_time() {
        let (_dir, mut store, doc) = noted();
        store.tidy();
        let mut live = Doc::new(Body::Canvas);
        let mut kept = |store: &mut Store, seq| {
            wrote(&mut live, seq as i32);
            store.task(checkpoint(doc, &live, seq));
        };
        kept(&mut store, 1);
        assert!(!store.untidy, "one is not worth a sweep");
        store.loose += LOOSE - 2;
        kept(&mut store, 2);
        assert!(store.untidy, "many are");
        store.tidy();
        let left = store.objects.list().unwrap();
        assert_eq!(left.len(), 2, "the latest and its tree");
        let head = store.refs(doc).unwrap().head;
        damage(&store, head);
        store.known = Known::default();
        store.untidy = true;
        store.tidy();
        let other = fresh();
        store.task(created(other));
        store.task(checkpoint(other, &Doc::new(Body::Canvas), 1));
        assert!(store.untidy, "one that failed is tried again");
    }

    #[test]
    fn an_imported_pdf_keeps_its_file_until_deleted() {
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let doc = store
            .import(b"%PDF-1.4 bytes", &meta(), pdf(b"%PDF-1.4 bytes"))
            .unwrap();
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        let loaded = store.load(doc).unwrap();
        let Some(Body::Pdf(pdf)) = loaded.doc.body(GlyphID::ROOT) else {
            panic!("not a PDF");
        };
        assert!(store.objects.has(&pdf.media));
        let (reply, answer) = asked();
        let media = pdf.media;
        store.task(tell(move |store| store.media(media))(reply));
        let map = answer.recv().unwrap().unwrap();
        assert_eq!(map.as_ref(), b"%PDF-1.4 bytes");
        drop(map);
        store.task(Task::Delete { doc });
        store.tidy();
        assert!(
            !store.objects.has(&pdf.media),
            "freed by the next sweep"
        );
    }

    #[test]
    fn a_deletion_cut_short_is_finished_on_opening() {
        let dir = tempdir().unwrap();
        let (doc, other) = (fresh(), fresh());
        let mut store = Store::open(dir.path()).unwrap();
        store.task(created(doc));
        store.task(created(other));
        store.condemn(doc).unwrap();
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        let left: Vec<DocID> = store
            .catalog()
            .into_iter()
            .map(|(doc, _)| doc)
            .collect();
        assert_eq!(left, [other], "neither back nor half there");
        assert_eq!(store.pending(), [doc], "still to tell the server");
    }

    #[test]
    fn a_checkpoint_cut_short_loses_nothing_the_journal_holds() {
        let dir = tempdir().unwrap();
        let doc = fresh();
        let mut store = Store::open(dir.path()).unwrap();
        store
            .create(doc, &meta(), Body::Canvas)
            .unwrap();
        let mut live = Doc::new(Body::Canvas);
        let edit = wrote(&mut live, 50);
        store
            .journal(doc, 1, &edit)
            .unwrap();
        let folder = store.dir(doc);
        let mode = |m| fs::set_permissions(&folder, Permissions::from_mode(m));
        mode(0o555).unwrap();
        let cut = store.checkpoint(doc, 1, &live.tree(), live.next());
        mode(0o755).unwrap();
        assert!(cut.is_err(), "its refs cannot be written");
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        let loaded = store.load(doc).unwrap();
        assert_eq!(loaded.doc.tree(), live.tree());
    }

    #[test]
    fn a_failed_create_leaves_nothing_a_journal_could_fill() {
        let dir = tempdir().unwrap();
        let doc = fresh();
        let mut store = Store::open(dir.path()).unwrap();
        let objects = dir.path().join("objects");
        let mode = |m| fs::set_permissions(&objects, Permissions::from_mode(m));
        mode(0o555).unwrap();
        let created = store.create(doc, &meta(), Body::Canvas);
        mode(0o755).unwrap();
        assert!(created.is_err());
        let edit = insert(&Doc::new(Body::Canvas), 50);
        assert!(
            store
                .journal(doc, 1, &edit)
                .is_err()
        );
        assert!(!store.dir(doc).exists());
    }

    #[test]
    fn older_revisions_open_and_are_marked_newer_ones_are_refused() {
        let dir = tempdir().unwrap();
        Store::open(dir.path()).unwrap();
        let line =
            |r: u32| format!("stepanova-store {GENERATION} {r} blake3\n");
        fs::write(dir.path().join("FORMAT"), line(1)).unwrap();
        drop(Store::open(dir.path()).unwrap());
        let found = fs::read_to_string(dir.path().join("FORMAT")).unwrap();
        assert_eq!(found, line(REVISION));
        let other = "stepanova-store 9 1 blake3\n".to_owned();
        [line(REVISION + 1), other]
            .into_iter()
            .for_each(|line| {
                fs::write(dir.path().join("FORMAT"), &line).unwrap();
                assert!(Store::open(dir.path()).is_err(), "{line}");
            });
    }

    #[test]
    fn a_pull_from_a_replaced_sync_thread_leaves_nothing_staged() {
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        store.task(Task::Epoch(1));
        let bytes = b"a book";
        let hash = Hash::of(bytes);
        let staged = store
            .objects
            .stage(hash, &mut &bytes[..])
            .unwrap();
        let path = staged.path().to_owned();
        let pulled = Pulled {
            objects: vec![(hash, Kept::Staged(staged))],
            ..Pulled::default()
        };
        let doc = fresh();
        let pull = move |store: &mut Store| store.pull(doc, &pulled).map(drop);
        store.task(Task::Sync(0, Box::new(pull)));
        assert!(!path.exists(), "dropped with the pull");
        assert!(!store.objects.has(&hash), "and not adopted");
    }

    #[test]
    fn files_staged_for_a_document_deleted_meanwhile_are_dropped() {
        let dir = tempdir().unwrap();
        let doc = fresh();
        let mut store = Store::open(dir.path()).unwrap();
        store.condemn(doc).unwrap();
        let bytes = b"a book";
        let hash = Hash::of(bytes);
        let staged = store
            .objects
            .stage(hash, &mut &bytes[..])
            .unwrap();
        let path = staged.path().to_owned();
        let pulled = Pulled {
            objects: vec![(hash, Kept::Staged(staged))],
            ..Pulled::default()
        };
        let taken = store.pull(doc, &pulled).unwrap();
        assert_eq!(taken, None, "not taken");
        drop(pulled);
        assert!(!path.exists(), "nor left staged");
        assert!(!store.objects.has(&hash));
    }

    #[test]
    fn a_note_that_cannot_be_saved_is_told_once_until_it_can_be() {
        let dir = tempdir().unwrap();
        let doc = fresh();
        let (telling, heard) = channel();
        let mut store = Store::open(dir.path())
            .unwrap()
            .telling(telling);
        store
            .create(doc, &meta(), Body::Canvas)
            .unwrap();
        let mut live = Doc::new(Body::Canvas);
        let first = wrote(&mut live, 50);
        let folders = [store.dir(doc), store.dir(doc).join("journal")];
        let mode = |m| {
            folders
                .iter()
                .filter(|folder| folder.exists())
                .for_each(|folder| {
                    fs::set_permissions(folder, Permissions::from_mode(m))
                        .unwrap();
                });
        };
        mode(0o555);
        let refused = [1, 2].map(|seq| store.journal(doc, seq, &first));
        mode(0o755);
        assert!(
            refused.iter().all(Result::is_err),
            "nothing written"
        );
        store
            .checkpoint(doc, 2, &live.tree(), live.next())
            .unwrap();
        let why = "the device could not write it".to_owned();
        let heard: Vec<_> = heard
            .try_iter()
            .map(|report| match report {
                Report::News(News::Saving(doc, why)) => (doc, why),
                _ => panic!("only that"),
            })
            .collect();
        assert_eq!(
            heard,
            [(doc, Some(why)), (doc, None)],
            "once each"
        );
    }

    /// Has every object the store in `dir` writes fail, if `broken`, or
    /// succeed again.
    fn jam(dir: &TempDir, broken: bool) {
        let [objects, aside] =
            ["objects", "jammed"].map(|name| dir.path().join(name));
        match broken {
            true => {
                fs::rename(&objects, &aside).unwrap();
                fs::write(&objects, b"no folder").unwrap();
            },
            false => {
                fs::remove_file(&objects).unwrap();
                fs::rename(&aside, &objects).unwrap();
            },
        }
    }

    /// Has the journal of `doc` take no record.
    fn stop(store: &mut Store, doc: DocID) {
        store.journals.remove(&doc);
        let journal = store.dir(doc).join("journal");
        let _ = fs::remove_dir_all(&journal);
        fs::write(journal, b"no folder").unwrap();
    }

    #[test]
    fn what_could_not_be_saved_opens_as_written_and_is_saved_later() {
        let (dir, mut store, doc) = noted();
        let mut live = Doc::new(Body::Canvas);
        stop(&mut store, doc);
        let edit = wrote(&mut live, 40);
        store.task(Task::Journal { edit, doc, seq: 1 });
        jam(&dir, true);
        store.task(checkpoint(doc, &live, 1));
        let loaded = store.load(doc).unwrap();
        assert_eq!(loaded.doc.tree(), live.tree(), "held meanwhile");
        assert_eq!(
            (loaded.kept, loaded.seq),
            (0, 1),
            "and not as kept"
        );
        assert_eq!(store.pushes(), [doc], "nor as backed up");
        jam(&dir, false);
        fs::remove_file(store.dir(doc).join("journal")).unwrap();
        store.retry();
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        let loaded = store.load(doc).unwrap();
        assert_eq!(loaded.doc.tree(), live.tree(), "saved by itself");
    }

    #[test]
    fn what_a_routine_asked_is_awaited_until_its_answer_is_saved() {
        let (dir, mut store, doc) = noted();
        let asked = Asked {
            version: Hash::of(b"version"),
            ticket: Hash::of(b"monday"),
            turn: GlyphID::ROOT,
            doc,
        };
        store.ran(asked).unwrap();
        let mut live = Doc::new(Body::Canvas);
        stop(&mut store, doc);
        let edit = wrote(&mut live, 40);
        store.task(Task::Journal { edit, doc, seq: 1 });
        jam(&dir, true);
        store.task(checkpoint(doc, &live, 1));
        store.task(Task::Taken(doc, asked.ticket));
        store.sync();
        assert_eq!(
            store.asking(),
            [asked],
            "the answer could be lost"
        );
        jam(&dir, false);
        fs::remove_file(store.dir(doc).join("journal")).unwrap();
        store.retry();
        store.sync();
        assert!(store.asking().is_empty(), "it is saved");
    }

    #[test]
    fn a_note_begun_while_nothing_can_be_written_is_saved_later() {
        let dir = tempdir().unwrap();
        let (telling, heard) = channel();
        let mut store = Store::open(dir.path())
            .unwrap()
            .telling(telling);
        let doc = fresh();
        let mut live = Doc::new(Body::Canvas);
        jam(&dir, true);
        store.task(Task::Create {
            tree: live.tree(),
            next: live.next(),
            meta: meta(),
            doc,
        });
        let told = |heard: &Receiver<Report>| match heard.try_recv() {
            Ok(Report::News(News::Saving(of, why))) => {
                Some((of, why.is_some()))
            },
            _ => None,
        };
        assert_eq!(told(&heard), Some((doc, true)), "said");
        store.task(Task::Entry {
            changes: vec![Change::Fact(Fact::Title("Begun".into()))],
            doc,
        });
        let edit = wrote(&mut live, 40);
        store.task(Task::Journal { edit, doc, seq: 1 });
        jam(&dir, false);
        store.retry();
        assert_eq!(store.entry(doc).unwrap().title, "Begun");
        assert_eq!(
            told(&heard),
            None,
            "the stroke since is not saved"
        );
        store.task(checkpoint(doc, &live, 1));
        assert_eq!(told(&heard), Some((doc, false)), "now all is");
        let edit = wrote(&mut live, 80);
        store.task(Task::Journal { edit, doc, seq: 2 });
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        let loaded = store.load(doc).unwrap();
        assert_eq!(loaded.doc.tree(), live.tree());
    }

    #[test]
    fn what_could_not_be_saved_is_tried_again_unasked() {
        let (dir, store, doc) = noted();
        let (tasks, inbox) = channel();
        let keeper = thread::spawn(move || store.run(inbox));
        let mut live = Doc::new(Body::Canvas);
        wrote(&mut live, 40);
        jam(&dir, true);
        tasks
            .send(checkpoint(doc, &live, 1))
            .unwrap();
        ask(&tasks, tell(|store| Ok(store.pushes()))).unwrap();
        jam(&dir, false);
        drop(tasks);
        keeper.join().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let loaded = store.load(doc).unwrap();
        assert_eq!(
            loaded.doc.tree(),
            live.tree(),
            "at the latest on closing"
        );
    }

    #[test]
    fn a_sweep_leaves_what_a_note_that_could_not_be_saved_holds() {
        let (dir, mut store, doc) = noted();
        let png = store
            .objects
            .put(b"a picture")
            .unwrap();
        let mut live = Doc::new(Body::Canvas);
        live.apply(&pasted(png)).unwrap();
        jam(&dir, true);
        store.task(checkpoint(doc, &live, 1));
        jam(&dir, false);
        swept(&mut store);
        assert!(store.objects.has(&png));
    }

    #[test]
    fn a_full_disk_gives_up_the_reserve_and_what_is_loose() {
        let (dir, mut store, _doc) = noted();
        swept(&mut store);
        let reserve = dir.path().join("reserve");
        let size = || fs::metadata(&reserve).map_or(0, |file| file.len());
        assert!(size() > 1 << 20, "room is set aside");
        let loose = store
            .objects
            .put(b"nothing names it")
            .unwrap();
        let act = |store: &mut Store| {
            let full = io::Error::from(ErrorKind::StorageFull);
            let room = !reserve.exists() && !store.objects.has(&loose);
            room.then_some(1)
                .ok_or_else(|| full.into())
        };
        assert_eq!(store.roomy(act).unwrap(), 1);
        store.tidy();
        assert!(size() > 1 << 20, "and set aside again");
        let failed = |_: &mut Store| -> Result<()> { bail!("not for room") };
        assert!(store.roomy(failed).is_err());
        assert!(reserve.exists(), "kept for when it is");
    }

    #[test]
    fn a_note_that_could_not_be_deleted_shows_again() {
        let dir = tempdir().unwrap();
        let (telling, heard) = channel();
        let mut store = Store::open(dir.path())
            .unwrap()
            .telling(telling);
        let doc = fresh();
        store
            .create(doc, &meta(), Body::Canvas)
            .unwrap();
        fs::create_dir(dir.path().join("deleting")).unwrap();
        store.task(Task::Delete { doc });
        assert!(store.exists(doc));
        assert!(matches!(
            heard.try_recv(),
            Ok(Report::News(News::Filed(of, _))) if of == doc
        ));
    }

    #[test]
    fn a_repair_that_cannot_be_written_still_opens_the_document() {
        let (_dir, mut store, doc, live) = gapped();
        let folder = store.dir(doc);
        let mode = |m| fs::set_permissions(&folder, Permissions::from_mode(m));
        mode(0o555).unwrap();
        let loaded = store.load(doc);
        mode(0o755).unwrap();
        let loaded = loaded.unwrap();
        assert_eq!(loaded.seq, 1);
        let next = insert(&live, 200);
        assert!(
            store
                .journal(doc, 2, &next)
                .is_err(),
            "nothing behind it"
        );
        let mut live = loaded.doc;
        live.apply(&next).unwrap();
        store
            .checkpoint(doc, 2, &live.tree(), live.next())
            .unwrap();
        let after = wrote(&mut live, 250);
        assert!(
            store
                .journal(doc, 3, &after)
                .is_ok()
        );
    }

    #[test]
    fn the_store_never_writes_a_tree_it_cannot_read_and_opens_past_one() {
        let (_dir, mut store, doc) = noted();
        let before = store.load(doc).unwrap();
        let deep = (1..=80).rev().fold(
            Tree::leaf(GlyphID(81), Body::Snap),
            |inner, n| Tree {
                kids: vec![inner],
                ..Tree::leaf(GlyphID(n), Body::Snap)
            },
        );
        let tree = Tree {
            kids: vec![deep],
            ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
        };
        assert!(
            store
                .checkpoint(doc, 1, &tree, 82)
                .is_err()
        );
        let after = store.load(doc).unwrap();
        assert_eq!(seal(&after.doc.tree()), seal(&before.doc.tree()));
        let refs = store.refs(doc).unwrap();
        let head = Head {
            tree: store
                .objects
                .put(&seal(&tree))
                .unwrap(),
            parent: Some(refs.head),
            device: store.device,
            time: Stamp(2),
            next: 82,
        };
        let head = store
            .objects
            .put(&seal(&head))
            .unwrap();
        let unread = Refs { head, ..refs };
        replace(&store.dir(doc).join("refs"), &seal(&unread)).unwrap();
        let opened = store.load(doc).unwrap();
        assert_eq!(
            seal(&opened.doc.tree()),
            seal(&before.doc.tree()),
            "at the newest checkpoint that reads"
        );
        assert_ne!(
            store.refs(doc).unwrap().head,
            head,
            "and repaired"
        );
    }

    #[test]
    fn the_footprint_counts_what_documents_take_of_the_disk() {
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let empty = store.footprint().unwrap();
        store.task(Task::Create {
            meta: meta(),
            tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
            doc: fresh(),
            next: 1,
        });
        let file = vec![7; 10_000];
        store.objects.put(&file).unwrap();
        let written = store.footprint().unwrap();
        assert!(
            written.documents >= empty.documents + 10_000,
            "{empty:?} then {written:?}"
        );
        let disk = written.disk;
        assert!(
            disk.size > 0 && disk.used <= disk.size,
            "{disk:?}"
        );
    }

    #[test]
    fn a_session_kept_before_its_turns_were_counted_is_counted() {
        let (_dir, mut store, _) = noted();
        let doc = fresh();
        let content = session::new(Sp(1 << 20));
        let meta = Meta {
            root: Root::Session,
            ..meta()
        };
        store
            .found((doc, 0), &meta, &content)
            .unwrap();
        let listed = store
            .catalog()
            .into_iter()
            .find(|(id, _)| *id == doc)
            .unwrap();
        assert_eq!(listed.1.count, session::count(&content));
        assert!(listed.1.count.is_some());
    }

    #[test]
    fn a_folder_left_without_its_entry_is_made_again() {
        let (_dir, mut store, doc) = noted();
        fs::remove_file(store.dir(doc).join("meta")).unwrap();
        let again = Meta {
            title: "Again".into(),
            ..meta()
        };
        store.task(Task::Create {
            meta: again,
            tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
            next: 1,
            doc,
        });
        let entry = fs::read(store.dir(doc).join("meta")).unwrap();
        assert_eq!(open::<Meta>(&entry).unwrap().title, "Again");
    }

    #[test]
    fn a_pull_takes_only_what_the_device_did_not_change() {
        let first = Semver::next(None, Bump::Minor);
        let second = Semver::next(Some(first), Bump::Minor);
        let mint = |n: u8| Mint {
            number: first,
            head: Hash::of(&[n]),
            message: String::new(),
            time: Stamp(1),
            print: None,
        };
        let synced = meta().card();
        let ours = Meta {
            title: "Ours".into(),
            mints: vec![mint(1)],
            synced: Some(Synced {
                card: synced.clone(),
                head: None,
                mints: 0,
            }),
            ..meta()
        };
        let theirs = Card {
            title: "Theirs".into(),
            hidden: true,
            ..synced
        };
        let entry = Theirs {
            latest: Hash::of(b"theirs"),
            card: theirs.clone(),
            arrived: false,
        };
        let pulled = merged(ours.clone(), Some(entry), None);
        assert_eq!(pulled.title, "Ours", "changed here, so kept");
        assert!(pulled.hidden, "unchanged here, so taken");
        assert_eq!(pulled.mints, ours.mints);
        let synced = pulled.synced.unwrap();
        assert_eq!(synced.card, theirs);
        assert_eq!(synced.mints, 0, "a version the server never had");
        let both = merged(ours.clone(), None, Some(vec![mint(1), mint(2)]));
        assert_eq!(both.mints, vec![mint(1), mint(2)]);
        assert_eq!(both.synced.unwrap().mints, 2);
        let apart = merged(ours.clone(), None, Some(vec![mint(3)]));
        let after = Mint {
            number: second,
            ..mint(1)
        };
        assert_eq!(apart.mints, [mint(3), after], "both kept");
        assert_eq!(apart.synced.unwrap().mints, 1);
    }

    #[test]
    fn a_preview_that_stopped_two_runs_in_a_row_is_never_drawn_again() {
        let dir = tempdir().unwrap();
        let doc = fresh();
        let store = Store::open(dir.path()).unwrap();
        assert!(store.coverless().is_empty());
        fs::write(store.mark(), doc.to_string()).unwrap();
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        assert!(
            store.coverless().is_empty(),
            "one stop is forgiven"
        );
        assert!(!store.mark().exists(), "the mark is taken up");
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        assert!(store.coverless().is_empty());
        fs::write(store.mark(), doc.to_string()).unwrap();
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        assert!(
            store.coverless().is_empty(),
            "a clean run in between"
        );
        fs::write(store.mark(), doc.to_string()).unwrap();
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        assert!(
            store.coverless().contains(&doc),
            "two in a row are not"
        );
        assert!(!store.mark().exists());
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        assert!(
            store.coverless().contains(&doc),
            "and stays listed"
        );
    }

    #[test]
    fn a_book_whose_reading_stopped_two_runs_is_read_no_more() {
        let dir = tempdir().unwrap();
        let (bad, good) = (Hash::of(b"bad"), Hash::of(b"good"));
        let begun = |media| {
            Store::open(dir.path())
                .unwrap()
                .begun(media)
                .unwrap()
        };
        assert!(begun(bad));
        Store::open(dir.path())
            .unwrap()
            .ended(bad)
            .unwrap();
        assert!(
            begun(bad) && begun(good),
            "it was read in between"
        );
        assert!(begun(bad), "one stop is forgiven");
        assert!(!begun(bad) && !begun(bad), "two are not");
        assert!(begun(good), "another is read all the same");
    }

    #[test]
    fn a_repair_that_cannot_checkpoint_leaves_the_journal_in_place() {
        let (dir, mut store, doc, _) = gapped();
        let objects = dir.path().join("objects");
        let mode = |m| fs::set_permissions(&objects, Permissions::from_mode(m));
        mode(0o555).unwrap();
        let loaded = store.load(doc);
        mode(0o755).unwrap();
        assert_eq!(loaded.unwrap().seq, 1);
        let folder = store.dir(doc);
        assert!(
            folder.join("journal").exists(),
            "the kept record stays"
        );
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        let again = store.load(doc).unwrap();
        assert_eq!(
            again.seq, 1,
            "and loads, then repairs, on the next try"
        );
        assert!(!folder.join("journal").exists());
        let reloaded = store.load(doc).unwrap();
        assert_eq!(
            reloaded
                .doc
                .kids(GlyphID::ROOT)
                .len(),
            1
        );
    }

    #[test]
    fn the_passcode_persists_and_is_never_taken_for_none() {
        let (dir, mut store, _) = noted();
        assert_eq!(store.passcode().unwrap(), None);
        let code = Some(Passcode::new("0417"));
        store.task(Task::Passcode(code));
        assert_eq!(store.passcode().unwrap(), code);
        fs::write(dir.path().join(PASSCODE), "junk").unwrap();
        assert!(store.passcode().is_err(), "damaged, not gone");
        store.task(Task::Passcode(None));
        assert_eq!(store.passcode().unwrap(), None);
    }

    #[test]
    fn the_revisions_opened_are_the_ones_documented() {
        let format = include_str!("../../../../docs/format.md");
        let (first, last) = (READS.start(), READS.end());
        assert_eq!(*last, REVISION - 1);
        [
            format!("opens revisions {first} to {last} unchanged"),
            format!("in `READS`, {first}-{last} |"),
        ]
        .iter()
        .for_each(|said| assert!(format.contains(said), "{said}"));
    }

    #[test]
    fn settings_that_cannot_be_saved_are_saved_once_they_can_be() {
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let set = |clock| {
            let mut profile = Profile::default();
            profile.settings.clock = clock;
            Task::Profile(profile)
        };
        let clock = |store: &Store| {
            store
                .profile()
                .unwrap()
                .settings
                .clock
        };
        let mode = |m| {
            fs::set_permissions(dir.path(), Permissions::from_mode(m)).unwrap()
        };
        store.task(set(Clock::Full));
        mode(0o500);
        store.task(set(Clock::Half));
        let code = Some(Passcode::new("0417"));
        store.task(Task::Passcode(code));
        assert_eq!(clock(&store), Clock::Full, "there is no room");
        store.retry();
        assert!(store.retrying.is_some(), "it is tried again");
        mode(0o700);
        store.retry();
        assert_eq!(clock(&store), Clock::Half);
        assert_eq!(store.passcode().unwrap(), code);
        assert!(store.retrying.is_none(), "and then no more");
        mode(0o500);
        store.task(set(Clock::Full));
        mode(0o700);
        store.task(set(Clock::Half));
        store.retry();
        assert_eq!(clock(&store), Clock::Half, "the latest alone");
    }

    #[test]
    fn the_profile_persists_and_a_bad_one_is_kept_aside() {
        let dir = tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let read = |store: &Store| store.profile().unwrap();
        assert_eq!(read(&store), Profile::default());
        let mut profile = Profile::default();
        profile.settings.clock = Clock::Half;
        store.task(Task::Profile(profile.clone()));
        assert_eq!(read(&store), profile);
        let path = dir.path().join("profile");
        let mode = |m| fs::set_permissions(&path, Permissions::from_mode(m));
        mode(0o000).unwrap();
        assert!(store.profile().is_err(), "not taken for none");
        mode(0o600).unwrap();
        assert_eq!(read(&store), profile, "nor lost");
        fs::write(&path, b"junk").unwrap();
        assert_eq!(read(&store), Profile::default());
        assert!(
            dir.path()
                .join("profile.old")
                .exists()
        );
    }

    #[test]
    fn a_second_store_on_the_same_directory_is_refused() {
        let dir = tempdir().unwrap();
        let first = Store::open(dir.path()).unwrap();
        assert!(Store::open(dir.path()).is_err());
        drop(first);
        assert!(Store::open(dir.path()).is_ok());
    }

    #[test]
    fn a_document_left_without_an_entry_is_kept_with_what_was_never_sent() {
        let (dir, store, doc, live) = owing();
        fs::remove_file(store.dir(doc).join(META)).unwrap();
        drop(store);
        let mut store = Store::open(dir.path()).unwrap();
        assert_eq!(listed(&store, doc).title, "Untitled");
        assert_eq!(store.load(doc).unwrap().doc.tree(), live.tree());
    }

    #[test]
    fn a_document_with_nothing_that_reads_is_left_as_it_is() {
        let (dir, store, doc, _) = owing();
        let folder = store.dir(doc);
        damage(&store, store.refs(doc).unwrap().head);
        drop(store);
        fs::write(folder.join(META), b"damaged").unwrap();
        (0..2).for_each(|_| drop(Store::open(dir.path()).unwrap()));
        assert!(folder.join("journal").exists(), "never sent");
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(listed(&store, doc).home, Home::Device);
    }

    #[test]
    fn an_unloaded_document_whose_entry_is_damaged_stays_on_the_server() {
        let (dir, mut store, doc) = noted();
        store.task(Task::Pair(bond()));
        acked(&mut store, doc);
        store
            .read(NewsID::new([5; 16]))
            .unwrap();
        parted(&mut store, doc);
        store.tidy();
        let entry = store.dir(doc).join(META);
        drop(store);
        fs::write(&entry, b"damaged").unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(listed(&store, doc).home, Home::Server);
        assert!(
            store.trail().read.is_none(),
            "its entry comes again"
        );
        let old = fs::read(entry.with_extension("old")).unwrap();
        assert_eq!(old, b"damaged", "to look into");
    }
}
