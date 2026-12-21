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
//! - `buffer` and `profile`: the selection buffer and the device's settings
//! - `server` and `cursor`: the server to back up to, and how far its feed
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
use stepanova_core::codec::Object;
use stepanova_core::codec::REVISION;
use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::digest::Print;
use stepanova_core::edit::Edit;
use stepanova_core::glyph::Arrange;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Named;
use stepanova_core::glyph::Pdf;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::link::Link;
use stepanova_core::meta::Card;
use stepanova_core::meta::Change;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::meta::Synced;
use stepanova_core::objects::Objects;
use stepanova_core::portal::Buffer;
use stepanova_core::profile::Profile;
use stepanova_core::version;
use stepanova_core::version::Bump;
use stepanova_core::version::Head;
use stepanova_core::version::Mint;
use stepanova_core::version::Refs;
use stepanova_core::version::Semver;

use std::collections::HashMap;
use std::collections::HashSet;
use std::fs;
use std::fs::File;
use std::io::ErrorKind;
use std::io::Write;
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
use std::time::Duration;

use crate::os::clock::stamp;
use crate::os::log::say;
use crate::os::map::Map;
use crate::os::random;
use crate::os::random::fresh;
use crate::store::gc;
use crate::store::gc::Known;
use crate::store::journal::Journal;

/* CONSTANTS */

/// The revisions read as they are: every change since only added kinds and
/// tags, so their bytes decode unchanged (a converter that does nothing).
const READS: RangeInclusive<u32> = 1..=11;
const PAUSE: Duration = Duration::from_secs(2);
const GENERATION: u32 = 1;
const COVERLESS: &str = "coverless";
const COVERING: &str = "covering";
const UNTITLED: &str = "Untitled";
const DELETING: &str = "deleting";
const CURSOR: &str = "cursor";
const SERVED: &str = "served";
const SUSPECT: &str = "suspect";

/* ENUMERATIONS */

/// What a push of a document carries: the base the server last
/// acknowledged and the latest checkpoint to commit, the card's changed
/// fields, the versions to add, and the objects the server may need, by
/// hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Outbox {
    pub(crate) card: Option<(Card, u16)>,
    pub(crate) base: Option<Hash>,
    pub(crate) hashes: Vec<Hash>,
    pub(crate) mints: Vec<Mint>,
    pub(crate) head: Hash,
}

/// What the server took of a push: its new head, the card it now holds,
/// and how many of the push's versions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Acked {
    pub(crate) card: Option<Card>,
    pub(crate) head: Option<Hash>,
    pub(crate) mints: u32,
}

/// What the server holds of a document, as a pull brings it: its latest
/// checkpoint, card and versions, each if it has one, the objects the
/// device lacked for them, and, for a book the device lacked, its page
/// count, read from its file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pulled {
    pub(crate) objects: Vec<Vec<u8>>,
    pub(crate) mints: Option<Vec<Mint>>,
    pub(crate) pages: Option<u32>,
    pub(crate) card: Option<Card>,
    pub(crate) head: Option<Hash>,
}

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
    /// Writes a new document holding `tree`, handing out ids from `next`,
    /// and its catalog entry, answering on `reply` once it is written, or
    /// with nothing if it could not be.
    Fork {
        reply: Sender<Option<()>>,
        meta: Meta,
        tree: Tree,
        next: u64,
        doc: DocID,
    },
    /// Loads the document checkpoint `head` names, answering on `reply`.
    Version {
        reply: Sender<Option<Doc>>,
        head: Hash,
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
    /// Loads a document as of every earlier task, answering on `reply`.
    Load {
        reply: Sender<Option<Loaded>>,
        doc: DocID,
    },
    /// Changes a document's catalog entry as `changes` say, field by field;
    /// its versions only [`Task::Mint`] adds to.
    Entry { doc: DocID, changes: Vec<Change> },
    /// Checkpoints a document as it stands, at journal record `seq`, and
    /// answers on `reply` with that checkpoint, or nothing if it could not
    /// be written.
    Stamp {
        reply: Sender<Option<Hash>>,
        tree: Tree,
        next: u64,
        seq: u64,
        doc: DocID,
    },
    /// Checkpoints a document as it stands, mints that checkpoint, and
    /// answers on `reply` with the document's versions, or nothing if the
    /// version could not be written.
    Mint {
        reply: Sender<Option<Vec<Mint>>>,
        minting: Minting,
        doc: DocID,
    },
    /// Removes a document; its objects go at the next sweep. Until the
    /// server takes the deletion too, the document is listed as deleting,
    /// so no pull brings it back.
    Delete { doc: DocID },
    /// Lists `doc` as deleted on the server too: it is deleting no longer.
    Forget(DocID),
    /// Records that the server says it is `server`, answering on `reply`
    /// with every document to push again if it is not the server the
    /// device last synced with: then nothing counts as acknowledged, and
    /// the feed is read from the start.
    Serve {
        reply: Sender<Option<Option<Vec<DocID>>>>,
        server: DeviceID,
    },
    /// Replaces the device's profile.
    Profile(Profile),
    /// Reads a file stored for a document, such as a PDF, answering on
    /// `reply`.
    Media {
        reply: Sender<Option<Map>>,
        media: Hash,
    },
    /// Makes everything durable, answering on the sender when done.
    Flush(Sender<()>),
    /// Answers on `reply` with what a push of `doc` carries, or nothing if
    /// it has nothing to push or cannot be read.
    Outbox {
        reply: Sender<Option<Outbox>>,
        doc: DocID,
    },
    /// Records what the server took of a push of `doc`.
    Pushed { acked: Acked, doc: DocID },
    /// Keeps `buffer` as the selection buffer, and what it names through
    /// sweeps, in place of what was kept before.
    Buffer(Buffer),
    /// Answers on `reply` with those of `hashes` the store lacks.
    Lacks {
        reply: Sender<Option<Vec<Hash>>>,
        hashes: Vec<Hash>,
    },
    /// Takes what the server holds of `doc`, as `pulled`, answering on
    /// `reply` once it has, with its entry if that changed.
    Pull {
        reply: Sender<Option<Option<Meta>>>,
        pulled: Pulled,
        doc: DocID,
    },
    /// Records that the device has pulled the server's feed up to sequence
    /// `next`.
    Pulled(u64),
    /// Ends the store after the batch it arrives in, even while others,
    /// such as the sync thread, still hold a line to it.
    Close,
    /// Stores `bytes` as a file, held until the next buffer, answering on
    /// `reply` with its hash, or nothing if it could not be written.
    Put {
        reply: Sender<Option<Hash>>,
        bytes: Vec<u8>,
    },
}

/* API STRUCTURES */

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

/// The store.
pub(crate) struct Store {
    journals: HashMap<DocID, Journal>,
    blocked: HashSet<DocID>,
    objects: Objects,
    device: DeviceID,
    known: Known,
    held: Vec<Named>,
    untidy: bool,
    root: PathBuf,
    _lock: File,
}

/* IMPLEMENTATIONS */

impl Store {
    /// Opens the store in `root`, creating it if needed. A store written by
    /// another layout or codec revision is refused, never overwritten. It
    /// sweeps once its first batch of tasks is done, off the way to the
    /// first screen.
    pub(crate) fn open(root: &Path) -> Result<Self> {
        fs::create_dir_all(root.join("docs"))?;
        let lock = File::create(root.join("LOCK"))?;
        if lock.try_lock().is_err() {
            bail!("Another Stepanova is using {}.", root.display());
        }
        format(root)?;
        let device = device(root)?;
        let objects = Objects::open(&root.join("objects"))?;
        let mut store = Self {
            journals: HashMap::new(),
            blocked: HashSet::new(),
            root: root.to_path_buf(),
            untidy: true,
            held: Vec::new(),
            known: Known::new(),
            _lock: lock,
            objects,
            device,
        };
        store.held = named(&store.buffer());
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
                    say(format_args!(
                        "stepanova: store: meta {doc}: {e:?}"
                    ));
                });
                Some((doc, meta.ok()?))
            })
            .collect()
    }

    /// Files the PDF in `bytes` as a new document with catalog entry `meta`,
    /// and returns its id. The file is stored once, by its hash.
    pub(crate) fn import(
        &mut self,
        bytes: &[u8],
        meta: &Meta,
    ) -> Result<DocID> {
        let media = self.objects.put(bytes)?;
        let arrange = Arrange::Column;
        let doc = fresh();
        self.create(doc, meta, Body::Pdf(Pdf { media, arrange }))?;
        Ok(doc)
    }

    /// The selection buffer as kept, or an empty one. A buffer this build
    /// cannot read is moved aside to `buffer.old`.
    pub(crate) fn buffer(&self) -> Buffer {
        let path = self.root.join("buffer");
        let Ok(bytes) = fs::read(&path) else {
            return Buffer::default();
        };
        open::<Buffer>(&bytes).unwrap_or_else(|e| {
            say(format_args!(
                "stepanova: store: unreadable buffer ({e}); kept aside"
            ));
            let _ = fs::rename(&path, path.with_extension("old"));
            Buffer::default()
        })
    }

    /// The device's profile, or a fresh one if there is none yet. A profile
    /// this build cannot read is moved aside to `profile.old`, not lost.
    pub(crate) fn profile(&self) -> Profile {
        let path = self.root.join("profile");
        let Ok(bytes) = fs::read(&path) else {
            return Profile::default();
        };
        open::<Profile>(&bytes).unwrap_or_else(|e| {
            say(format_args!(
                "stepanova: store: unreadable profile ({e}); kept aside"
            ));
            let _ = fs::rename(&path, path.with_extension("old"));
            Profile::default()
        })
    }

    /// Where the app marks the document whose preview it is drawing.
    /// The device's identity.
    pub(crate) fn device(&self) -> DeviceID {
        self.device
    }

    /// The documents deleted on the device that the server has yet to take
    /// as deleted.
    pub(crate) fn pending(&self) -> Vec<DocID> {
        fs::read_to_string(self.root.join(DELETING))
            .unwrap_or_default()
            .lines()
            .filter_map(DocID::parse)
            .collect()
    }

    /// The sequence of the server's feed the device has pulled up to.
    pub(crate) fn cursor(&self) -> u64 {
        fs::read_to_string(self.root.join(CURSOR))
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0)
    }

    /// The address of the server the library backs up to, if one is set:
    /// the `server` file's first line.
    pub(crate) fn server(&self) -> Option<String> {
        let text = fs::read_to_string(self.root.join("server")).ok()?;
        let line = text.lines().next()?.trim();
        (!line.is_empty()).then(|| line.to_owned())
    }

    pub(crate) fn mark(&self) -> PathBuf {
        self.root.join(COVERING)
    }

    /// The documents whose previews are not drawn: those listed in
    /// `coverless`, and the one a leftover `covering` mark names, whose
    /// preview stopped the process while being drawn, which joins the list.
    /// A mark survives the process ending however it ends, so a file that
    /// crashes the renderer crashes it once, not at every start.
    pub(crate) fn coverless(&self) -> HashSet<DocID> {
        let list = self.root.join(COVERLESS);
        let mark = self.root.join(COVERING);
        let suspect = self.root.join(SUSPECT);
        let named = |path: &Path| {
            fs::read_to_string(path)
                .ok()
                .and_then(|text| DocID::parse(text.trim()))
        };
        let mut docs: HashSet<DocID> = fs::read_to_string(&list)
            .unwrap_or_default()
            .lines()
            .filter_map(DocID::parse)
            .collect();
        let Some(doc) = named(&mark) else {
            let _ = fs::remove_file(&suspect);
            return docs;
        };
        if named(&suspect) != Some(doc) {
            say(format_args!(
                "stepanova: store: drawing {doc}'s preview stopped the last \
                 run; it is tried once more"
            ));
            if replace(&suspect, doc.to_string().as_bytes()).is_ok() {
                let _ = fs::remove_file(mark);
            }
            return docs;
        }
        say(format_args!(
            "stepanova: store: drawing {doc}'s preview stopped the last two \
             runs; its previews are no longer drawn"
        ));
        docs.insert(doc);
        let lines: Vec<String> = docs
            .iter()
            .map(DocID::to_string)
            .collect();
        let kept = replace(
            &list,
            format!("{}\n", lines.join("\n")).as_bytes(),
        );
        if kept.is_ok() {
            let _ = fs::remove_file(mark);
            let _ = fs::remove_file(suspect);
        }
        docs
    }

    /// Does tasks in order until every sender is gone, making each batch
    /// durable before waiting for more. A task that panics is logged and
    /// its journals closed, and the store carries on, so one bad task never
    /// costs every write after it. Once anything may have come loose, it
    /// sweeps when no task has come for a moment, or as it stops, so a
    /// sweep never holds up the tasks queued behind it.
    pub(crate) fn run(mut self, tasks: Receiver<Task>) {
        loop {
            let next = match self.untidy {
                true => tasks.recv_timeout(PAUSE),
                false => tasks
                    .recv()
                    .map_err(|_| RecvTimeoutError::Disconnected),
            };
            let first = match next {
                Ok(first) => first,
                Err(RecvTimeoutError::Timeout) => {
                    self.tidy();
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
                    say(format_args!("stepanova: store: a task panicked"));
                    self.sync();
                    self.journals.clear();
                }
            });
            self.sync();
            if closing {
                break;
            }
        }
        self.tidy();
    }
}

/* Utilities for Store */

impl Store {
    fn task(&mut self, task: Task) {
        let outcome = match task {
            Task::Checkpoint {
                tree,
                doc,
                next,
                seq,
            } => self.checkpoint(doc, seq, tree, next),
            Task::Journal { edit, doc, seq } => self.journal(doc, seq, &edit),
            Task::Load { reply, doc } => {
                let loaded = self.load(doc).inspect_err(|e| {
                    say(format_args!(
                        "stepanova: store: load {doc}: {e:#}"
                    ));
                });
                let _ = reply.send(loaded.ok());
                Ok(())
            },
            Task::Create {
                tree,
                meta,
                next,
                doc,
            } => Doc::from(tree, next)
                .map_err(anyhow::Error::from)
                .and_then(|content| self.found(doc, &meta, &content)),
            Task::Fork {
                reply,
                meta,
                tree,
                next,
                doc,
            } => {
                let forked = self.fork(doc, &meta, tree, next);
                let _ = reply.send(forked.as_ref().ok().copied());
                forked
            },
            Task::Version { reply, head } => {
                let version = self
                    .version(head)
                    .inspect_err(|e| {
                        say(format_args!(
                            "stepanova: store: version {head}: {e:#}"
                        ));
                    });
                let _ = reply.send(version.ok());
                Ok(())
            },
            Task::Delete { doc } => {
                self.untidy = true;
                self.deleting(doc, true)
                    .and_then(|()| self.delete(doc))
            },
            Task::Forget(doc) => self.deleting(doc, false),
            Task::Serve { reply, server } => {
                let served = self.serve(server);
                let _ = reply.send(served.as_ref().ok().cloned());
                served.map(drop)
            },
            Task::Entry { doc, changes } => self.change(doc, &changes),
            Task::Stamp {
                reply,
                tree,
                next,
                seq,
                doc,
            } => {
                let stamped = self
                    .checkpoint(doc, seq, tree, next)
                    .and_then(|()| Ok(self.refs(doc)?.head));
                let _ = reply.send(stamped.as_ref().ok().copied());
                stamped.map(drop)
            },
            Task::Mint {
                reply,
                minting,
                doc,
            } => {
                let minted = self.mint(doc, minting);
                let _ = reply.send(minted.as_ref().ok().cloned());
                minted.map(drop)
            },
            Task::Media { reply, media } => {
                let file = self.objects.file(&media);
                let read = file
                    .and_then(|f| Map::new(&f))
                    .inspect_err(|e| {
                        say(format_args!(
                            "stepanova: store: media {media}: {e}"
                        ));
                    });
                let _ = reply.send(read.ok());
                Ok(())
            },
            Task::Profile(profile) => {
                let path = self.root.join("profile");
                sealed(&profile).and_then(|bytes| replace(&path, &bytes))
            },
            Task::Outbox { reply, doc } => {
                let outbox = self.outbox(doc);
                let _ = reply.send(
                    outbox
                        .as_ref()
                        .ok()
                        .cloned()
                        .flatten(),
                );
                outbox.map(drop)
            },
            Task::Pushed { acked, doc } => self.pushed(doc, acked),
            Task::Close => Ok(()),
            Task::Lacks { reply, hashes } => {
                let lacks = hashes
                    .into_iter()
                    .filter(|hash| !self.objects.has(hash))
                    .collect();
                let _ = reply.send(Some(lacks));
                Ok(())
            },
            Task::Pull { reply, pulled, doc } => {
                let pull = self.pull(doc, pulled);
                let _ = reply.send(pull.as_ref().ok().cloned());
                pull.map(drop)
            },
            Task::Pulled(next) => {
                let next = next.to_string();
                replace(&self.root.join(CURSOR), next.as_bytes())
            },
            Task::Buffer(buffer) => {
                self.held = named(&buffer);
                let path = self.root.join("buffer");
                sealed(&buffer).and_then(|bytes| replace(&path, &bytes))
            },
            Task::Put { reply, bytes } => {
                let put = self.objects.put(&bytes);
                if let Ok(hash) = put {
                    self.held.push(Named::File(hash));
                }
                let _ = reply.send(put.as_ref().ok().copied());
                put.map(drop).map_err(Into::into)
            },
            Task::Flush(done) => {
                self.sync();
                let _ = done.send(());
                Ok(())
            },
        };
        if let Err(e) = outcome {
            say(format_args!("stepanova: store: {e:#}"));
        }
    }

    /// Applies `changes` to `doc`'s stored entry. An entry missing or
    /// unreadable is left alone, never written over.
    fn change(&self, doc: DocID, changes: &[Change]) -> Result<()> {
        let path = self.dir(doc).join("meta");
        let mut meta: Meta = open(&fs::read(&path)?)?;
        changes
            .iter()
            .for_each(|change| meta.apply(change));
        replace(&path, &sealed(&meta)?)
    }

    /// Adds `mint` to `doc`'s entry, after its versions, if it is newer.
    fn mint(&mut self, doc: DocID, minting: Minting) -> Result<Vec<Mint>> {
        let path = self.dir(doc).join("meta");
        let mut meta: Meta = open(&fs::read(&path)?)?;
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
        self.checkpoint(doc, seq, tree, next)?;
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
        replace(&path, &sealed(&meta)?)?;
        Ok(meta.mints)
    }

    fn create(&mut self, doc: DocID, meta: &Meta, root: Body) -> Result<()> {
        self.found(doc, meta, &Doc::new(root))
    }

    fn fork(
        &mut self,
        doc: DocID,
        meta: &Meta,
        tree: Tree,
        next: u64,
    ) -> Result<()> {
        let content = Doc::from(tree, next)?;
        self.found(doc, meta, &content)
    }

    /// The document the newest checkpoint from `head` back holds that can
    /// be read, and whether that is an older one than `head`.
    fn newest(&self, head: Hash) -> Result<(Doc, bool)> {
        let latest = self.version(head);
        let Err(unread) = latest else {
            return Ok((latest?, false));
        };
        let parent = |hash: &Hash| {
            let bytes = self.objects.read(hash).ok()?;
            open::<Head>(&bytes).ok()?.parent
        };
        iter::successors(parent(&head), parent)
            .find_map(|hash| self.version(hash).ok())
            .map(|content| (content, true))
            .ok_or(unread)
    }

    /// The document checkpoint `head` names.
    fn version(&self, head: Hash) -> Result<Doc> {
        let head: Head = open(&self.objects.read(&head)?)?;
        let tree: Tree = open(&self.objects.read(&head.tree)?)?;
        Ok(Doc::from(tree, head.next)?)
    }

    /// Writes document `doc` holding `content`, with no history, and its
    /// catalog entry `meta`.
    fn found(&mut self, doc: DocID, meta: &Meta, content: &Doc) -> Result<()> {
        let (tree, next) = (content.tree(), content.next());
        let root = Root::of(&tree.body).unwrap_or(meta.root);
        let meta = &Meta {
            root,
            ..meta.clone()
        };
        self.settle(doc, meta, |store| {
            Ok(Refs {
                head: store.head(None, &tree, next)?,
                base: None,
                seq: 0,
            })
        })
    }

    /// Writes the folder of document `doc`, which must not exist, or exist
    /// only half made, without an entry: its refs, as `refs` makes them once
    /// the folder is durable, and its catalog entry `meta`. Nothing is left
    /// of it if any of that fails.
    fn settle(
        &mut self,
        doc: DocID,
        meta: &Meta,
        refs: impl FnOnce(&Self) -> Result<Refs>,
    ) -> Result<()> {
        let dir = self.dir(doc);
        if dir.join("meta").exists() {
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
                replace(&dir.join("refs"), &sealed(&refs)?)?;
                replace(&dir.join("meta"), &sealed(meta)?)
            });
        if made.is_err() {
            let _ = fs::remove_dir_all(&dir);
        }
        made
    }

    /// Takes what the server holds of `doc`: stores the objects pulled for
    /// it, then restores the document if the device lacks it, or else takes
    /// what the server holds of its entry, as `merged` says. Returns the
    /// entry if it changed.
    fn pull(&mut self, doc: DocID, pulled: Pulled) -> Result<Option<Meta>> {
        if self.pending().contains(&doc) {
            return Ok(None);
        }
        pulled
            .objects
            .iter()
            .try_for_each(|bytes| self.objects.put(bytes).map(drop))?;
        let path = self.dir(doc).join("meta");
        if !path.exists() {
            return self.restore(doc, pulled);
        }
        let meta: Meta = open(&fs::read(&path)?)?;
        let merged = merged(meta.clone(), pulled.card, pulled.mints);
        if merged == meta {
            return Ok(None);
        }
        replace(&path, &sealed(&merged)?)?;
        Ok(Some(merged))
    }

    /// Writes document `doc`, which the device lacks, as the server holds
    /// it: its latest checkpoint, stored already, as both its head and its
    /// base, and an entry made of its card and versions, all acknowledged.
    fn restore(&mut self, doc: DocID, pulled: Pulled) -> Result<Option<Meta>> {
        let Pulled {
            mints,
            pages,
            card,
            head,
            ..
        } = pulled;
        let Some(head) = head else {
            return Ok(None);
        };
        let content = self.version(head)?;
        let mints = mints.unwrap_or_default();
        let card =
            card.unwrap_or_else(|| Meta::new(UNTITLED.into(), stamp()).card());
        let synced = Some(Synced {
            mints: mints.len() as u32,
            card: card.clone(),
        });
        let root = content
            .body(GlyphID::ROOT)
            .and_then(Root::of)
            .unwrap_or(Root::Canvas);
        let meta = Meta {
            links: Link::all(&content),
            synced,
            pages,
            mints,
            root,
            ..Meta::new(String::new(), card.created).carded(card)
        };
        self.settle(doc, &meta, |_| {
            Ok(Refs {
                base: Some(head),
                seq: 0,
                head,
            })
        })?;
        Ok(Some(meta))
    }

    /// Lists `doc` as deleting, or not, durably.
    fn deleting(&self, doc: DocID, listed: bool) -> Result<()> {
        let mut docs = self.pending();
        docs.retain(|kept| *kept != doc);
        if listed {
            docs.push(doc);
        }
        let lines: String = docs
            .iter()
            .map(|doc| format!("{doc}\n"))
            .collect();
        replace(&self.root.join(DELETING), lines.as_bytes())
    }

    /// Records `server` as the server the device syncs with. If it is a
    /// new one, nothing counts as acknowledged any more and the feed is
    /// read from the start: returns every document to push again.
    fn serve(&self, server: DeviceID) -> Result<Option<Vec<DocID>>> {
        let path = self.root.join(SERVED);
        if fs::read(&path).ok().as_deref() == Some(server.bytes().as_slice()) {
            return Ok(None);
        }
        let docs: Vec<DocID> = self
            .catalog()
            .into_iter()
            .map(|(doc, _)| doc)
            .collect();
        docs.iter()
            .try_for_each(|doc| self.unsynced(*doc))?;
        replace(&self.root.join(CURSOR), b"0")?;
        replace(&path, server.bytes())?;
        Ok(Some(docs))
    }

    /// Makes nothing of `doc` count as acknowledged by the server.
    fn unsynced(&self, doc: DocID) -> Result<()> {
        let refs = Refs {
            base: None,
            ..self.refs(doc)?
        };
        replace(&self.dir(doc).join("refs"), &sealed(&refs)?)?;
        let path = self.dir(doc).join("meta");
        let meta: Meta = open(&fs::read(&path)?)?;
        let meta = Meta {
            synced: None,
            ..meta
        };
        replace(&path, &sealed(&meta)?)
    }

    fn delete(&mut self, doc: DocID) -> Result<()> {
        self.journals.remove(&doc);
        self.blocked.remove(&doc);
        fs::remove_dir_all(self.dir(doc))?;
        File::open(self.root.join("docs"))?.sync_all()?;
        Ok(())
    }

    fn journal(&mut self, doc: DocID, seq: u64, edit: &Edit) -> Result<()> {
        if self.blocked.contains(&doc) {
            bail!("Document {doc} needs a checkpoint before more records.");
        }
        let dir = self.dir(doc).join("journal");
        let record = sealed(edit)?;
        let appended = self
            .journals
            .entry(doc)
            .or_insert_with(|| Journal::new(&dir))
            .append(seq, &record);
        if appended.is_err() {
            self.blocked.insert(doc);
        }
        Ok(appended?)
    }

    fn checkpoint(
        &mut self,
        doc: DocID,
        seq: u64,
        tree: Tree,
        next: u64,
    ) -> Result<()> {
        let dir = self.dir(doc);
        let Refs {
            head: parent, base, ..
        } = self.refs(doc)?;
        let head = self.head(Some(parent), &tree, next)?;
        let journal = self
            .journals
            .entry(doc)
            .or_insert_with(|| Journal::new(&dir.join("journal")));
        journal.roll()?;
        replace(
            &dir.join("refs"),
            &sealed(&Refs { base, head, seq })?,
        )?;
        self.blocked.remove(&doc);
        if let Err(e) = journal.prune() {
            say(format_args!(
                "store: {doc} kept old journal files: {e}"
            ));
        }
        Ok(())
    }

    fn load(&mut self, doc: DocID) -> Result<Loaded> {
        let refs = self.refs(doc)?;
        let (content, fell) = self.newest(refs.head)?;
        let mut loaded = Loaded {
            doc: content,
            kept: refs.seq,
            seq: refs.seq,
        };
        if fell {
            let aside = format!("journal.{}.{}", loaded.seq, stamp().0);
            say(format_args!(
                "stepanova: store: {doc}: its latest checkpoint cannot be \
                 read; opened at the newest that can, the journal set aside \
                 as {aside}"
            ));
            self.repair(doc, &aside, &loaded)?;
            return Ok(loaded);
        }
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
            say(format_args!(
                "stepanova: store: {doc}: kept {applied} of {total} journal \
                 records{}; the journal is set aside as {aside}",
                if rest { " and left a damaged part unread" } else { "" }
            ));
            if let Err(e) = self.repair(doc, &aside, &loaded) {
                say(format_args!(
                    "stepanova: store: {doc}: repair failed: {e:#}; no \
                     journal records until a checkpoint"
                ));
                self.blocked.insert(doc);
            }
        }
        Ok(loaded)
    }

    /// Checkpoints what was `loaded` of `doc`, then sets its journal aside
    /// as `aside`: in that order, so the records kept are never reachable
    /// only from the journal set aside, which nothing reads.
    fn repair(
        &mut self,
        doc: DocID,
        aside: &str,
        loaded: &Loaded,
    ) -> Result<()> {
        self.journals.remove(&doc);
        let dir = self.dir(doc);
        let Refs {
            head: parent, base, ..
        } = self.refs(doc)?;
        let (tree, next) = (loaded.doc.tree(), loaded.doc.next());
        let head = self.head(Some(parent), &tree, next)?;
        let seq = loaded.seq;
        replace(
            &dir.join("refs"),
            &sealed(&Refs { base, head, seq })?,
        )?;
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

    /// What a push of `doc` carries: the base the server last
    /// acknowledged and the latest checkpoint, the card's fields that
    /// changed since the server last took it, the versions it has yet to
    /// take, and every object the server may need for them: the
    /// checkpoints back to the base, as far as they are kept, and the
    /// latest and every unsent version's checkpoint, tree, and the files
    /// that tree names. Nothing if the server has everything.
    fn outbox(&self, doc: DocID) -> Result<Option<Outbox>> {
        let refs = self.refs(doc)?;
        let meta: Meta = open(&fs::read(self.dir(doc).join("meta"))?)?;
        let card = meta.card();
        let synced = meta.synced.as_ref();
        let fields =
            synced.map_or(Card::ALL, |synced| synced.card.differs(&card));
        let sent = synced.map_or(0, |synced| synced.mints as usize);
        let mints = match meta.unread() {
            false => meta
                .mints
                .get(sent..)
                .unwrap_or_default()
                .to_vec(),
            true => Vec::new(),
        };
        if refs.base == Some(refs.head) && fields == 0 && mints.is_empty() {
            return Ok(None);
        }
        let mut hashes = self.chain(&refs)?;
        iter::once(refs.head)
            .chain(mints.iter().map(|mint| mint.head))
            .try_for_each(|head| {
                hashes.extend(self.shown(head)?);
                anyhow::Ok(())
            })?;
        hashes.sort();
        hashes.dedup();
        Ok(Some(Outbox {
            card: (fields != 0).then_some((card, fields)),
            base: refs.base,
            head: refs.head,
            hashes,
            mints,
        }))
    }

    /// The checkpoints from the latest back to the base, as far as they
    /// are kept.
    fn chain(&self, refs: &Refs) -> Result<Vec<Hash>> {
        let mut chain = Vec::new();
        let mut at = Some(refs.head);
        while let Some(hash) = at.filter(|hash| Some(*hash) != refs.base) {
            let Ok(bytes) = self.objects.read(&hash) else {
                break;
            };
            chain.push(hash);
            at = open::<Head>(&bytes)?.parent;
        }
        Ok(chain)
    }

    /// Checkpoint `head`, its tree, the files the tree names, and the same
    /// of every version its links stamp, and theirs in turn, as far as the
    /// store holds them.
    fn shown(&self, head: Hash) -> Result<Vec<Hash>> {
        let mut seen = HashSet::new();
        let mut work = vec![head];
        let mut shown = Vec::new();
        while let Some(head) = work.pop() {
            if !seen.insert(head) {
                continue;
            }
            let Some((name, tree)) = self.checkpointed(head) else {
                continue;
            };
            shown.extend(
                [head, name]
                    .into_iter()
                    .chain(tree.files()),
            );
            work.extend(tree.heads());
        }
        if !seen.is_empty() && shown.is_empty() {
            bail!("Checkpoint {head} cannot be read.");
        }
        Ok(shown)
    }

    /// The name of checkpoint `head`'s tree, and the tree, if the store
    /// holds them and they read.
    fn checkpointed(&self, head: Hash) -> Option<(Hash, Tree)> {
        let checkpoint: Head = open(&self.objects.read(&head).ok()?).ok()?;
        let tree = open(
            &self
                .objects
                .read(&checkpoint.tree)
                .ok()?,
        )
        .ok()?;
        Some((checkpoint.tree, tree))
    }

    /// Records what the server took of a push of `doc`: its new base, and
    /// the card and versions it now holds.
    fn pushed(&self, doc: DocID, acked: Acked) -> Result<()> {
        if let Some(head) = acked.head {
            let refs = Refs {
                base: Some(head),
                ..self.refs(doc)?
            };
            replace(&self.dir(doc).join("refs"), &sealed(&refs)?)?;
        }
        let path = self.dir(doc).join("meta");
        let mut meta: Meta = open(&fs::read(&path)?)?;
        let synced = meta.synced.take();
        let mints = synced
            .as_ref()
            .map_or(0, |synced| synced.mints);
        let card = acked
            .card
            .or(synced.map(|synced| synced.card));
        let Some(card) = card else {
            return Ok(());
        };
        meta.synced = Some(Synced {
            mints: mints + acked.mints,
            card,
        });
        replace(&path, &sealed(&meta)?)
    }

    fn refs(&self, doc: DocID) -> Result<Refs> {
        let bytes = fs::read(self.dir(doc).join("refs"))
            .with_context(|| format!("Document {doc} has no refs."))?;
        Ok(open(&bytes)?)
    }

    /// Sweeps if anything may have come loose since the last sweep, saying
    /// what it swept or why it could not.
    fn tidy(&mut self) {
        if !mem::take(&mut self.untidy) {
            return;
        }
        let known = &mut self.known;
        match gc::sweep(&self.root, &self.objects, (&self.held, known)) {
            Ok(0) => {},
            Ok(n) => say(format_args!(
                "stepanova: store: swept {n} old objects"
            )),
            Err(e) => say(format_args!("stepanova: store: no sweep: {e:#}")),
        }
    }

    fn sync(&mut self) {
        self.journals
            .values_mut()
            .filter_map(|journal| journal.sync().err())
            .for_each(|e| say(format_args!("stepanova: store: {e}")));
    }

    fn dir(&self, doc: DocID) -> PathBuf {
        self.root
            .join("docs")
            .join(doc.to_string())
    }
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
            replace(&path, expected.as_bytes())
        },
        Ok(found) => bail!(
            "Store {} is {found:?}, not {expected:?}.",
            root.display()
        ),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            replace(&path, expected.as_bytes())
        },
        Err(e) => bail!(
            "Store {} FORMAT is unreadable: {e}.",
            root.display()
        ),
    }
}
/// The versions of `meta` once the server holds `theirs`, and how many of
/// them the server holds: theirs if they extend the device's, or else the
/// device's own, of which the server holds as many as it shares.
fn versions(meta: &Meta, theirs: Vec<Mint>, count: u32) -> (Vec<Mint>, u32) {
    let ahead = !meta.unread() && theirs.starts_with(&meta.mints);
    let behind = meta.mints.starts_with(&theirs);
    let held = theirs.len() as u32;
    match (ahead, behind) {
        (false, true) => (meta.mints.clone(), held),
        (false, false) => (meta.mints.clone(), count),
        (true, _) => (theirs, held),
    }
}

/// The sealed bytes of `value`, refused unless they open again: the store
/// never writes what it could not read back.
fn sealed<T: Object>(value: &T) -> Result<Vec<u8>> {
    let bytes = seal(value);
    open::<T>(&bytes).context("It would not read back")?;
    Ok(bytes)
}

/// `meta` with what the server holds of it: each field of `card` the
/// device has not changed since the server last had it, and `mints` if
/// they extend the device's versions. What the server holds becomes what it
/// last acknowledged.
fn merged(meta: Meta, card: Option<Card>, mints: Option<Vec<Mint>>) -> Meta {
    let ours = meta.card();
    let synced = meta.synced.clone();
    let dirty = synced
        .as_ref()
        .map_or(Card::ALL, |synced| synced.card.differs(&ours));
    let count = synced
        .as_ref()
        .map_or(0, |synced| synced.mints);
    let shared = card.or(synced.map(|synced| synced.card));
    let (mints, count) = match mints {
        Some(theirs) => versions(&meta, theirs, count),
        None => (meta.mints.clone(), count),
    };
    let meta = match &shared {
        Some(theirs) => meta.carded(theirs.clone().with(&ours, dirty)),
        None => meta,
    };
    Meta {
        synced: shared.map(|card| Synced { mints: count, card }),
        mints,
        ..meta
    }
}

fn device(root: &Path) -> Result<DeviceID> {
    let path = root.join("device");
    if let Ok(bytes) = fs::read(&path) {
        let raw: [u8; 16] = bytes
            .try_into()
            .ok()
            .context("The device file is malformed.")?;
        return Ok(DeviceID::new(raw));
    }
    let raw = random::bytes();
    replace(&path, &raw)?;
    Ok(DeviceID::new(raw))
}

/// What the entries of `buffer` name, for sweeps to keep.
fn named(buffer: &Buffer) -> Vec<Named> {
    buffer
        .entries
        .iter()
        .flat_map(Tree::named)
        .collect()
}

fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let written = File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written?;
    let dir = path
        .parent()
        .unwrap_or(Path::new("."));
    File::open(dir)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::version::Stamp;

    use stepanova_core::digest::digest;

    use stepanova_core::digest::Print;
    use stepanova_core::path::Path;
    use stepanova_core::path::Selector;
    use stepanova_core::portal::Form;
    use stepanova_core::portal::Origin;
    use stepanova_core::portal::Portal;
    use stepanova_core::portal::Stamped;

    use stepanova_core::codec::Ext;

    use std::env;
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::process;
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
    use crate::ui::ink::Color;
    use crate::ui::ink::Ink;
    use crate::ui::ink::Mark;
    use crate::ui::ink::Width;
    use crate::ui::viewport::Viewport;

    fn root(name: &str) -> PathBuf {
        let dir =
            env::temp_dir().join(format!("store-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn insert(doc: &Doc, x: i32) -> Edit {
        let mut ink = Ink::new(
            Mark::ink(Width::Medium, Color::Black),
            Viewport::default(),
        );
        ink.push(Point::new(x, 10), 100);
        ink.push(Point::new(x + 20, 30), 100);
        let body = Body::Stroke(ink.glyph().unwrap());
        Edit::Insert {
            tree: Tree::leaf(GlyphID(doc.next()), body),
            at: doc.kids(GlyphID::ROOT).len() as u32,
            parent: GlyphID::ROOT,
        }
    }

    fn meta() -> Meta {
        Meta {
            title: "Note, 20 Dec 2026".into(),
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
        }
    }

    fn load(tasks: &Sender<Task>, doc: DocID) -> Option<Loaded> {
        let (reply, answer) = channel();
        tasks
            .send(Task::Load { reply, doc })
            .unwrap();
        answer.recv().unwrap()
    }

    #[test]
    fn documents_survive_journal_checkpoint_and_reopening() {
        let dir = root("survive");
        let doc = fresh();
        let (tasks, inbox) = channel();
        let store = Store::open(&dir).unwrap();
        let worker = thread::spawn(move || store.run(inbox));
        tasks
            .send(Task::Create {
                meta: meta(),
                tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
                next: 1,
                doc,
            })
            .unwrap();
        let mut live = Doc::new(Body::Canvas);
        (1..=3).for_each(|seq| {
            let edit = insert(&live, seq as i32 * 50);
            live.apply(&edit).unwrap();
            tasks
                .send(Task::Journal { edit, doc, seq })
                .unwrap();
        });
        let loaded = load(&tasks, doc).unwrap();
        assert_eq!(loaded.seq, 3);
        assert_eq!(seal(&loaded.doc.tree()), seal(&live.tree()));
        let tree = live.tree();
        let next = live.next();
        tasks
            .send(Task::Checkpoint {
                tree,
                doc,
                next,
                seq: 3,
            })
            .unwrap();
        let edit = Edit::Remove { id: GlyphID(1) };
        live.apply(&edit).unwrap();
        tasks
            .send(Task::Journal { edit, doc, seq: 4 })
            .unwrap();
        drop(tasks);
        worker.join().unwrap();

        let store = Store::open(&dir).unwrap();
        assert_eq!(store.catalog(), vec![(doc, meta())]);
        let (tasks, inbox) = channel();
        let worker = thread::spawn(move || store.run(inbox));
        let loaded = load(&tasks, doc).unwrap();
        assert_eq!(loaded.seq, 4);
        assert_eq!(seal(&loaded.doc.tree()), seal(&live.tree()));
        assert!(load(&tasks, fresh()).is_none());
        drop(tasks);
        worker.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_refused_record_keeps_what_came_before_it() {
        let dir = root("refused");
        let doc = fresh();
        let (tasks, inbox) = channel();
        let store = Store::open(&dir).unwrap();
        let worker = thread::spawn(move || store.run(inbox));
        tasks
            .send(Task::Create {
                meta: meta(),
                tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
                next: 1,
                doc,
            })
            .unwrap();
        let mut live = Doc::new(Body::Canvas);
        let edit = insert(&live, 50);
        live.apply(&edit).unwrap();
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
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_buffer_is_kept_and_what_it_names_outlives_sweeps() {
        let dir = root("hold");
        let store = Store::open(&dir).unwrap();
        let objects = Objects::open(&dir.join("objects")).unwrap();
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
        let store = Store::open(&dir).unwrap();
        assert_eq!(store.buffer(), buffer, "kept across a restart");
        assert_eq!(store.held, vec![Named::File(held)]);
        drop(store);
        fs::remove_dir_all(dir).unwrap();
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
        let dir = root("sweep");
        let doc = fresh();
        let mut store = Store::open(&dir).unwrap();
        store.task(Task::Create {
            meta: meta(),
            tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
            next: 1,
            doc,
        });
        let mut live = Doc::new(Body::Canvas);
        (1..=3).for_each(|seq| {
            let edit = insert(&live, seq as i32 * 40);
            live.apply(&edit).unwrap();
            store.task(Task::Journal { edit, doc, seq });
            let (tree, next) = (live.tree(), live.next());
            store.task(Task::Checkpoint {
                tree,
                doc,
                next,
                seq,
            });
        });
        store.sync();
        drop(store);
        let objects = Objects::open(&dir.join("objects")).unwrap();
        assert_eq!(
            objects.list().unwrap().len(),
            8,
            "nothing swept yet"
        );
        let entry = dir
            .join("docs")
            .join(doc.to_string())
            .join("meta");
        fs::remove_file(entry).unwrap();
        let store = Store::open(&dir).unwrap();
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
            2,
            "after the first batch, even with a half-made entry: the latest \
             head and tree; the heads before it are not kept, as the server \
             never had the note"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_minted_version_outlives_sweeps_and_forks_into_a_new_document() {
        let dir = root("mint");
        let (doc, copy) = (fresh(), fresh());
        let (tasks, inbox) = channel();
        let store = Store::open(&dir).unwrap();
        let worker = thread::spawn(move || store.run(inbox));
        tasks
            .send(Task::Create {
                meta: meta(),
                tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
                next: 1,
                doc,
            })
            .unwrap();
        let mut live = Doc::new(Body::Canvas);
        let edit = insert(&live, 40);
        live.apply(&edit).unwrap();
        let mints = minted(&tasks, doc, &live, 1, "First").unwrap();
        assert_eq!(mints.len(), 1);
        let (head, then) = (mints[0].head, live.tree());
        assert!(
            minted(&tasks, doc, &live, 1, "Stale").is_none(),
            "nothing changed, nothing minted"
        );
        (2..=3).for_each(|seq| {
            let edit = insert(&live, seq as i32 * 40);
            live.apply(&edit).unwrap();
            let (tree, next) = (live.tree(), live.next());
            tasks
                .send(Task::Checkpoint {
                    tree,
                    doc,
                    next,
                    seq,
                })
                .unwrap();
        });
        tasks
            .send(Task::Entry {
                changes: vec![Change::Hidden(true)],
                doc,
            })
            .unwrap();
        drop(tasks);
        worker.join().unwrap();
        let store = Store::open(&dir).unwrap();
        let entry = store.catalog().remove(0).1;
        assert_eq!(
            entry.mints.len(),
            1,
            "a stale entry keeps the version"
        );
        let (tasks, inbox) = channel();
        let worker = thread::spawn(move || store.run(inbox));
        let (reply, answer) = channel();
        tasks
            .send(Task::Version { reply, head })
            .unwrap();
        let version = answer.recv().unwrap().unwrap();
        assert_eq!(
            seal(&version.tree()),
            seal(&then),
            "kept by the sweep"
        );
        let (reply, answer) = channel();
        tasks
            .send(Task::Fork {
                tree: version.tree(),
                next: version.next(),
                meta: meta(),
                doc: copy,
                reply,
            })
            .unwrap();
        assert_eq!(answer.recv().unwrap(), Some(()), "forked");
        let forked = load(&tasks, copy).unwrap();
        assert_eq!(seal(&forked.doc.tree()), seal(&then));
        let latest = load(&tasks, doc).unwrap();
        assert_eq!(seal(&latest.doc.tree()), seal(&live.tree()));
        drop(tasks);
        worker.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    /// Mints `live` as journal record `seq` of `doc`, called `message`.
    fn minted(
        tasks: &Sender<Task>,
        doc: DocID,
        live: &Doc,
        seq: u64,
        message: &str,
    ) -> Option<Vec<Mint>> {
        let (reply, answer) = channel();
        let minting = Minting {
            print: digest(live, GlyphID::ROOT).unwrap(),
            message: message.into(),
            bump: Bump::Minor,
            next: live.next(),
            tree: live.tree(),
            seq,
        };
        tasks
            .send(Task::Mint {
                minting,
                reply,
                doc,
            })
            .unwrap();
        answer.recv().unwrap()
    }

    #[test]
    fn an_entry_never_overwrites_one_it_cannot_read() {
        let dir = root("unread");
        let doc = fresh();
        let mut store = Store::open(&dir).unwrap();
        store.task(Task::Create {
            meta: meta(),
            tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
            next: 1,
            doc,
        });
        let path = store.dir(doc).join("meta");
        fs::write(&path, b"damaged").unwrap();
        store.task(Task::Entry {
            changes: vec![Change::Hidden(true)],
            doc,
        });
        assert_eq!(
            fs::read(&path).unwrap(),
            b"damaged",
            "left for repair"
        );
        drop(store);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_link_keeps_its_version_after_its_source_is_deleted() {
        let dir = root("link");
        let (source, note) = (fresh(), fresh());
        let (tasks, inbox) = channel();
        let store = Store::open(&dir).unwrap();
        let worker = thread::spawn(move || store.run(inbox));
        [source, note]
            .into_iter()
            .for_each(|doc| {
                tasks
                    .send(Task::Create {
                        meta: meta(),
                        tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
                        next: 1,
                        doc,
                    })
                    .unwrap();
            });
        let mut live = Doc::new(Body::Canvas);
        let edit = insert(&live, 40);
        live.apply(&edit).unwrap();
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
        let link = Edit::Insert {
            tree: Tree {
                kids: vec![snap],
                ..Tree::leaf(GlyphID(1), Body::Portal(Box::new(portal)))
            },
            parent: GlyphID::ROOT,
            at: 0,
        };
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
        let objects = Objects::open(&dir.join("objects")).unwrap();
        assert!(objects.has(&head), "kept by the journal");
        let store = Store::open(&dir).unwrap();
        let (tasks, inbox) = channel();
        let worker = thread::spawn(move || store.run(inbox));
        let version = |tasks: &Sender<Task>| {
            let (reply, answer) = channel();
            tasks
                .send(Task::Version { reply, head })
                .unwrap();
            answer.recv().unwrap()
        };
        let loaded = load(&tasks, note).unwrap();
        let (tree, next) = (loaded.doc.tree(), loaded.doc.next());
        tasks
            .send(Task::Checkpoint {
                doc: note,
                seq: 1,
                tree,
                next,
            })
            .unwrap();
        drop(tasks);
        worker.join().unwrap();
        let store = Store::open(&dir).unwrap();
        let (tasks, inbox) = channel();
        let worker = thread::spawn(move || store.run(inbox));
        assert!(
            version(&tasks).is_some(),
            "kept by the checkpoint"
        );
        let (reply, answer) = channel();
        tasks
            .send(Task::Outbox { reply, doc: note })
            .unwrap();
        let outbox = answer.recv().unwrap().unwrap();
        assert!(
            outbox.hashes.contains(&head),
            "and backed up with the note that links it"
        );
        drop(tasks);
        worker.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_imported_pdf_keeps_its_file_until_deleted() {
        let dir = root("import");
        let mut store = Store::open(&dir).unwrap();
        let doc = store
            .import(b"%PDF-1.4 bytes", &meta())
            .unwrap();
        drop(store);
        let mut store = Store::open(&dir).unwrap();
        let loaded = store.load(doc).unwrap();
        let Some(Body::Pdf(pdf)) = loaded.doc.body(GlyphID::ROOT) else {
            panic!("not a PDF");
        };
        assert!(store.objects.has(&pdf.media));
        let (reply, answer) = channel();
        let media = pdf.media;
        store.task(Task::Media { reply, media });
        let map = answer.recv().unwrap().unwrap();
        assert_eq!(map.as_ref(), b"%PDF-1.4 bytes");
        drop(map);
        store.task(Task::Delete { doc });
        store.tidy();
        assert!(
            !store.objects.has(&pdf.media),
            "freed by the next sweep"
        );
        drop(store);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_create_leaves_nothing_a_journal_could_fill() {
        let dir = root("failed");
        let doc = fresh();
        let mut store = Store::open(&dir).unwrap();
        let objects = dir.join("objects");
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
    fn replay_stops_at_a_gap_in_the_records() {
        let dir = root("gap");
        let doc = fresh();
        let mut store = Store::open(&dir).unwrap();
        store
            .create(doc, &meta(), Body::Canvas)
            .unwrap();
        let mut live = Doc::new(Body::Canvas);
        let first = insert(&live, 50);
        live.apply(&first).unwrap();
        let unrelated = insert(&live, 150);
        store
            .journal(doc, 1, &first)
            .unwrap();
        store
            .journal(doc, 3, &unrelated)
            .unwrap();
        let loaded = store.load(doc).unwrap();
        assert_eq!(loaded.seq, 1, "record 3 never follows 1");
        assert_eq!(
            loaded
                .doc
                .kids(GlyphID::ROOT)
                .len(),
            1
        );
        drop(store);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn older_revisions_open_and_are_marked_newer_ones_are_refused() {
        let dir = root("revision");
        Store::open(&dir).unwrap();
        let line =
            |r: u32| format!("stepanova-store {GENERATION} {r} blake3\n");
        fs::write(dir.join("FORMAT"), line(1)).unwrap();
        drop(Store::open(&dir).unwrap());
        let found = fs::read_to_string(dir.join("FORMAT")).unwrap();
        assert_eq!(found, line(REVISION));
        fs::write(dir.join("FORMAT"), line(REVISION + 1)).unwrap();
        assert!(Store::open(&dir).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_repair_that_cannot_be_written_still_opens_the_document() {
        let dir = root("unrepaired");
        let doc = fresh();
        let mut store = Store::open(&dir).unwrap();
        store
            .create(doc, &meta(), Body::Canvas)
            .unwrap();
        let mut live = Doc::new(Body::Canvas);
        let first = insert(&live, 50);
        live.apply(&first).unwrap();
        store
            .journal(doc, 1, &first)
            .unwrap();
        store
            .journal(doc, 3, &insert(&live, 150))
            .unwrap();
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
        let (tree, after) = (loaded.doc.tree(), loaded.doc.next());
        store
            .checkpoint(doc, 1, tree, after)
            .unwrap();
        assert!(
            store
                .journal(doc, 2, &next)
                .is_ok()
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_store_never_writes_a_tree_it_cannot_read_and_opens_past_one() {
        let dir = root("readback");
        let doc = fresh();
        let mut store = Store::open(&dir).unwrap();
        store.task(Task::Create {
            meta: meta(),
            tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
            next: 1,
            doc,
        });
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
                .checkpoint(doc, 1, tree.clone(), 82)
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
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_left_without_its_entry_is_made_again() {
        let dir = root("halfmade");
        let doc = fresh();
        let mut store = Store::open(&dir).unwrap();
        store.task(Task::Create {
            meta: meta(),
            tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
            next: 1,
            doc,
        });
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
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pull_takes_only_what_the_device_did_not_change() {
        let mint = |n: u8| Mint {
            number: Semver::next(None, Bump::Minor),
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
                mints: 0,
            }),
            ..meta()
        };
        let theirs = Card {
            title: "Theirs".into(),
            hidden: true,
            ..synced
        };
        let pulled = merged(ours.clone(), Some(theirs.clone()), None);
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
        assert_eq!(apart.mints, ours.mints, "diverged: kept");
        assert_eq!(apart.synced.unwrap().mints, 0);
    }

    #[test]
    fn a_preview_that_stopped_two_runs_in_a_row_is_never_drawn_again() {
        let dir = root("coverless");
        let doc = fresh();
        let store = Store::open(&dir).unwrap();
        assert!(store.coverless().is_empty());
        fs::write(store.mark(), doc.to_string()).unwrap();
        drop(store);
        let store = Store::open(&dir).unwrap();
        assert!(
            store.coverless().is_empty(),
            "one stop is forgiven"
        );
        assert!(!store.mark().exists(), "the mark is taken up");
        drop(store);
        let store = Store::open(&dir).unwrap();
        assert!(store.coverless().is_empty());
        fs::write(store.mark(), doc.to_string()).unwrap();
        drop(store);
        let store = Store::open(&dir).unwrap();
        assert!(
            store.coverless().is_empty(),
            "a clean run in between"
        );
        fs::write(store.mark(), doc.to_string()).unwrap();
        drop(store);
        let store = Store::open(&dir).unwrap();
        assert!(
            store.coverless().contains(&doc),
            "two in a row are not"
        );
        assert!(!store.mark().exists());
        drop(store);
        let store = Store::open(&dir).unwrap();
        assert!(
            store.coverless().contains(&doc),
            "and stays listed"
        );
        drop(store);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_repair_that_cannot_checkpoint_leaves_the_journal_in_place() {
        let dir = root("ordered");
        let doc = fresh();
        let mut store = Store::open(&dir).unwrap();
        store
            .create(doc, &meta(), Body::Canvas)
            .unwrap();
        let mut live = Doc::new(Body::Canvas);
        let first = insert(&live, 50);
        live.apply(&first).unwrap();
        store
            .journal(doc, 1, &first)
            .unwrap();
        store
            .journal(doc, 3, &insert(&live, 150))
            .unwrap();
        let objects = dir.join("objects");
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
        let mut store = Store::open(&dir).unwrap();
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
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_profile_persists_and_a_bad_one_is_kept_aside() {
        let dir = root("profile");
        let mut store = Store::open(&dir).unwrap();
        assert_eq!(store.profile(), Profile::default());
        let mut profile = Profile::default();
        profile.settings.clock = Clock::Half;
        store.task(Task::Profile(profile.clone()));
        assert_eq!(store.profile(), profile);
        fs::write(dir.join("profile"), b"junk").unwrap();
        assert_eq!(store.profile(), Profile::default());
        assert!(dir.join("profile.old").exists());
        drop(store);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_second_store_on_the_same_directory_is_refused() {
        let dir = root("lock");
        let first = Store::open(&dir).unwrap();
        assert!(Store::open(&dir).is_err());
        drop(first);
        assert!(Store::open(&dir).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn other_formats_are_refused() {
        let dir = root("format");
        Store::open(&dir).unwrap();
        fs::write(dir.join("FORMAT"), "stepanova-store 9 1 blake3\n").unwrap();
        assert!(Store::open(&dir).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
