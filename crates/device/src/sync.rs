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

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use stepanova_core::codec::Kind;
use stepanova_core::codec::Object;
use stepanova_core::codec::open;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::meta::Meta;
use stepanova_core::richtext::Block;
use stepanova_core::session::Answer;
use stepanova_core::version::Head;
use stepanova_core::version::Mint;
use stepanova_core::wire::Ask;
use stepanova_core::wire::Hello;
use stepanova_core::wire::Item;
use stepanova_core::wire::JobState;
use stepanova_core::wire::PROTOCOL;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;

use crate::os::log::say;
use crate::os::net::Remote;
use crate::os::net::lost;
use crate::ports::Report;
use crate::reader::pdf::Book;
use crate::reader::pdf::Bytes;
use crate::store::backup::Acked;
use crate::store::backup::Asked;
use crate::store::backup::Outbox;
use crate::store::backup::Pulled;
use crate::store::docs;
use crate::store::docs::Gone;
use crate::store::docs::Reply;
use crate::store::docs::Task;

/* CONSTANTS */

const SOURCE: &str = env!("CARGO_PKG_REPOSITORY");
const LONGEST: Duration = Duration::from_secs(15 * 60);
const POLL: Duration = Duration::from_secs(15 * 60);
const RETRY: Duration = Duration::from_secs(5);
const ASKING: Duration = Duration::from_secs(3);

/* TYPE ALIASES */

/// The objects fetched for one document, by name.
type Fetched = BTreeMap<Hash, Vec<u8>>;

/* ENUMERATIONS */

/// What the sync thread is asked to do, in this order within a pass. A
/// question, and taking one back, last until the server is done with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Command {
    /// Pushes what the server lacks of a document.
    Push(DocID),
    /// Puts a session's question to the server, naming the latest head it
    /// holds of the session, until its job is no longer running.
    Ask(Asked),
    /// Takes back the question under a ticket.
    Cancel(Hash),
    /// Deletes a document on the server.
    Delete(DocID),
    /// Pulls what changed on the server.
    Pull,
    /// Asks what each tier is, and what it cost from a day on.
    Tiers(u64),
}

/* API STRUCTURES */

/// The sync thread's lines: to the server, to the store, and to the app,
/// and who the device is.
pub(crate) struct Mirror {
    reports: Sender<Report>,
    store: Sender<Task>,
    device: DeviceID,
    remote: Remote,
}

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
        thread::spawn(move || self.run(&inbox, cursor));
        commands
    }
}

/* Utilities for Mirror */

impl Mirror {
    fn run(&self, inbox: &Receiver<Command>, mut cursor: u64) {
        let mut waiting = BTreeSet::new();
        let mut backoff = RETRY;
        let mut failed = false;
        let mut linked = None;
        loop {
            let wait = match (failed, waiting.is_empty()) {
                (true, _) => backoff,
                (false, false) => ASKING,
                (false, true) => POLL,
            };
            match inbox.recv_timeout(wait) {
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) if waiting.is_empty() => {
                    waiting.insert(Command::Pull);
                },
                Err(RecvTimeoutError::Timeout) => {},
                Ok(command) => {
                    waiting.insert(command);
                },
            }
            waiting.extend(inbox.try_iter());
            let passed = self.pass(&waiting, &mut cursor);
            let link = !matches!(&passed, Err(e) if lost(e));
            if linked.replace(link) != Some(link) {
                let _ = self
                    .reports
                    .send(Report::Link(link));
            }
            match passed {
                Ok(settled) => {
                    waiting.retain(|command| !settled.contains(command));
                    (failed, backoff) = (false, RETRY);
                },
                Err(e) if e.is::<Gone>() => return,
                Err(e) => {
                    say(format_args!("stepanova: sync: {e:#}"));
                    failed = true;
                    backoff = (backoff * 2).min(LONGEST);
                },
            }
        }
    }

    /// One pass over the server: a hello, then each of `commands`, each
    /// logged if the server refuses it. Returns those settled: all but the
    /// questions, and the takings back, the server is not done with. Fails,
    /// for the whole pass to be tried again, if the server cannot be
    /// reached or understood, or stops answering midway.
    fn pass(
        &self,
        commands: &BTreeSet<Command>,
        cursor: &mut u64,
    ) -> Result<BTreeSet<Command>> {
        let ours = hello(self.device);
        let request = Request::Hello(ours.clone());
        let Response::Hello(theirs) = self.remote.ask(request)? else {
            bail!("The server did not say hello.");
        };
        if ours.agree(&theirs).is_none() {
            bail!("The server speaks no protocol this build does.");
        }
        let server = theirs.device;
        let served = self.ask(|reply| Task::Serve { reply, server })?;
        let Some(rebased) = served else {
            bail!("The store cannot record the server.");
        };
        if let Some(docs) = rebased {
            *cursor = 0;
            docs.into_iter()
                .map(Command::Push)
                .try_for_each(|command| {
                    self.perform(command, cursor)
                        .map(drop)
                })?;
        }
        let mut settled = BTreeSet::new();
        commands
            .iter()
            .try_for_each(|&command| {
                if self.perform(command, cursor)? {
                    settled.insert(command);
                }
                anyhow::Ok(())
            })?;
        Ok(settled)
    }

    /// Runs `command`, logging why if the server refuses it: whether it is
    /// settled. A question refused is settled as failed. Fails only if the
    /// server stops answering.
    fn perform(&self, command: Command, cursor: &mut u64) -> Result<bool> {
        let done = match command {
            Command::Cancel(ticket) => self.cancel(ticket),
            Command::Tiers(since) => self.tiers(since).map(|()| true),
            Command::Delete(doc) => self.remove(doc).map(|()| true),
            Command::Push(doc) => self.push(doc).map(|()| true),
            Command::Ask(asked) => self.asked(asked),
            Command::Pull => self.pull(cursor).map(|()| true),
        };
        match done {
            Err(e) if lost(&e) || e.is::<Gone>() => Err(e),
            Err(e) => {
                say(format_args!(
                    "stepanova: sync: {command:?}: {e:#}"
                ));
                if let Command::Ask(asked) = command {
                    let failed = JobState::Failed(format!("{e:#}"));
                    let _ = self
                        .reports
                        .send(Report::Answered(asked, failed));
                }
                Ok(true)
            },
            Ok(settled) => Ok(settled),
        }
    }

    /// Puts question `asked` to the server, naming the latest head it holds
    /// of the session, and reports its answer, its figures stored first,
    /// once the job is no longer running: whether it is not.
    fn asked(&self, asked: Asked) -> Result<bool> {
        let doc = asked.doc;
        let refs = self.ask(|reply| Task::Refs { reply, doc })?;
        let Some(version) = refs.and_then(|refs| refs.base) else {
            bail!("Session {doc} is not backed up.");
        };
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
            Response::Refused(why) => bail!("Refused: {why}"),
            Response::Job(state) => state,
            other => bail!("Unexpected answer: {other:?}"),
        };
        if state == JobState::Running {
            return Ok(false);
        }
        if let JobState::Done(answer) = &state {
            self.hold(asked.ticket, answer)?;
        }
        let _ = self
            .reports
            .send(Report::Answered(asked, state));
        Ok(true)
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

    /// Asks what each tier is, and what it cost from day `since` on, and
    /// reports it.
    fn tiers(&self, since: u64) -> Result<()> {
        let tiers = match self
            .remote
            .ask(Request::Tiers { since })?
        {
            Response::Tiers(tiers) => tiers,
            other => bail!("Unexpected answer: {other:?}"),
        };
        let _ = self
            .reports
            .send(Report::Tiers(since, tiers));
        Ok(())
    }

    /// Takes back the question under `ticket`: settled once the server
    /// says where its job is, or knows of none.
    fn cancel(&self, ticket: Hash) -> Result<bool> {
        match self
            .remote
            .ask(Request::Cancel(ticket))?
        {
            Response::Job(_) | Response::Refused(_) => {},
            other => bail!("Unexpected answer: {other:?}"),
        }
        let _ = self
            .store
            .send(Task::Taken(ticket));
        Ok(true)
    }

    /// Pushes what the server lacks of `doc`, recording what it took even
    /// if it refuses something.
    fn push(&self, doc: DocID) -> Result<()> {
        let outbox = self.ask(|reply| Task::Outbox { reply, doc })?;
        let Some(outbox) = outbox.flatten() else {
            return Ok(());
        };
        let mut acked = Acked::default();
        let sent = self.send((doc, &outbox), &mut acked);
        let _ = self
            .store
            .send(Task::Pushed { acked, doc });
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
        let _ = self.store.send(Task::Forget(doc));
        Ok(())
    }

    /// Pulls what changed on the server after sequence `cursor`, then moves
    /// the cursor past it. A document that cannot be taken is logged and
    /// passed over, until it changes again; if the server is lost midway,
    /// the pass fails, to be tried again, and the cursor stays.
    fn pull(&self, cursor: &mut u64) -> Result<()> {
        let request = Request::Feed {
            since: *cursor,
            wait: false,
        };
        let Response::Feed { items, next } = self.remote.ask(request)? else {
            bail!("The server sent no feed.");
        };
        let taken: Vec<(DocID, Result<Option<Meta>>)> = latest(items)
            .into_iter()
            .filter(|(_, latest)| !latest.deleted)
            .map(|(doc, latest)| (doc, self.take(doc, latest)))
            .collect();
        let cut = taken
            .iter()
            .any(|(_, taken)| matches!(taken, Err(e) if lost(e)));
        taken
            .into_iter()
            .for_each(|(doc, taken)| self.tell(doc, taken));
        if cut {
            bail!("The server was lost while pulling.");
        }
        if next != *cursor {
            *cursor = next;
            let _ = self.store.send(Task::Pulled(next));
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
        let mut fetched = Fetched::new();
        let pages = match head {
            Some(head) => self.fetch(head, &mut fetched)?,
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
                self.shown(version, &mut fetched)
                    .map(drop)
            })?;
        let pulled = Pulled {
            objects: fetched.into_values().collect(),
            mints,
            pages,
            card,
            head,
        };
        self.ask(|reply| Task::Pull { reply, pulled, doc })?
            .ok_or_else(|| anyhow!("The store could not take {doc}."))
    }

    /// Fetches checkpoint `head` and what it shows into `fetched`, if the
    /// device lacks it. Returns the page count of the book it shows, if it
    /// is one.
    fn fetch(&self, head: Hash, fetched: &mut Fetched) -> Result<Option<u32>> {
        if self.lacks(vec![head])?.is_empty() {
            return Ok(None);
        }
        let tree = self.shown(head, fetched)?;
        Ok(match &tree.body {
            Body::Pdf(pdf) => self.pages(pdf.media, fetched),
            _ => None,
        })
    }

    /// Fetches into `fetched` checkpoint `head`, its tree, and the files
    /// that tree names which neither the device nor `fetched` holds, then
    /// the same of the versions its links stamp, as far as the server holds
    /// them. Returns the tree.
    fn shown(&self, head: Hash, fetched: &mut Fetched) -> Result<Tree> {
        let checkpoint = self.remote.get(head)?;
        let name = open::<Head>(&checkpoint)?.tree;
        let bytes = self.remote.get(name)?;
        let tree: Tree = open(&bytes)?;
        fetched.extend([(head, checkpoint), (name, bytes)]);
        let files = tree
            .files()
            .into_iter()
            .filter(|file| !fetched.contains_key(file))
            .collect();
        self.lacks(files)?
            .into_iter()
            .try_for_each(|file| {
                fetched.insert(file, self.remote.get(file)?);
                anyhow::Ok(())
            })?;
        let linked = tree
            .heads()
            .into_iter()
            .filter(|linked| !fetched.contains_key(linked))
            .collect();
        self.lacks(linked)?
            .into_iter()
            .for_each(|linked| drop(self.shown(linked, fetched)));
        Ok(tree)
    }

    /// The page count of book `media`, read from `fetched` if it is there,
    /// or else from the store.
    fn pages(&self, media: Hash, fetched: &Fetched) -> Option<u32> {
        let bytes = match fetched.get(&media) {
            Some(file) => Bytes::new(file.clone()),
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
    fn tell(&self, doc: DocID, taken: Result<Option<Meta>>) {
        match taken {
            Err(e) => say(format_args!("stepanova: sync: pull {doc}: {e:#}")),
            Ok(Some(meta)) => {
                let _ = self
                    .reports
                    .send(Report::Filed(doc, Box::new(meta)));
            },
            Ok(None) => {},
        }
    }

    /// Asks the store for `task`, and waits for its answer however long it
    /// takes: the sync thread keeps nothing alive meanwhile, and a late
    /// answer read as none would drop a push or fail a question.
    fn ask<T>(&self, task: impl FnOnce(Reply<T>) -> Task) -> Result<Option<T>> {
        docs::wait(&self.store, task)
    }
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
            Item::Job { .. } => {},
        });
    docs
}

/// Fails unless `response` says the server took what it was sent.
fn taken(response: Response) -> Result<()> {
    match response {
        Response::Conflict { head } => bail!("The server holds {head:?}."),
        Response::Refused(why) => bail!("Refused: {why}"),
        Response::Ack { .. } => Ok(()),
        other => bail!("Unexpected answer: {other:?}"),
    }
}

/// This build's hello, as `device`.
fn hello(device: DeviceID) -> Hello {
    Hello {
        schemas: vec![
            (Kind::Tree, Tree::SCHEMA),
            (Kind::Head, Head::SCHEMA),
        ],
        source: SOURCE.to_owned(),
        protocol: PROTOCOL,
        device,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::meta::Root;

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
    use stepanova_core::edit::Edit;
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
    use stepanova_core::session::Params;
    use stepanova_core::session::Session;
    use stepanova_core::session::Tier;
    use stepanova_core::session::Turn;
    use stepanova_core::version::Bump;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Item;
    use stepanova_core::wire::Message;
    use stepanova_server::Agent;
    use stepanova_server::Answerer;
    use stepanova_server::Service;
    use stepanova_server::agent::Prompt;
    use stepanova_server::claude::Completion;
    use stepanova_server::claude::Models;
    use stepanova_server::http;
    use stepanova_server::reply::Formula;
    use tokio::runtime::Runtime;

    use crate::os::random::fresh;
    use crate::ports::Loaded;
    use crate::reader::pdf::test::letter;
    use crate::store::docs::Minting;
    use crate::store::docs::Store;

    /// A server on a free loopback port, and its address.
    fn served(dir: &Path) -> (Arc<Service>, String) {
        serving(Service::open(dir).unwrap())
    }

    /// `service` served on a free local port, and its address.
    fn serving(service: Service) -> (Arc<Service>, String) {
        let service = Arc::new(service);
        let runtime = Runtime::new().unwrap();
        let listener = runtime
            .block_on(http::bind("127.0.0.1:0".parse().unwrap()))
            .unwrap();
        let address = listener.local_addr().unwrap();
        let served = Arc::clone(&service);
        thread::spawn(move || runtime.block_on(http::serve(served, listener)));
        (service, format!("http://{address}"))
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
    fn mirrored(base: &str, store: &Sender<Task>, device: DeviceID) -> Mirror {
        let (reports, _) = channel();
        Mirror::new(Remote::new(base), store.clone(), reports, device)
    }

    /// One pass of `mirror` over `commands`, pulling from `cursor`.
    fn passed(
        mirror: &Mirror,
        commands: &[Command],
        cursor: &mut u64,
    ) -> Result<()> {
        let commands = commands.iter().copied().collect();
        mirror
            .pass(&commands, cursor)
            .map(drop)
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
    fn fleeting() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            drop(listener);
            let hello = Response::Hello(hello(DeviceID::new([9; 16])));
            answer(&stream, &seal(&Message::Response(hello)));
        });
        format!("http://{address}")
    }

    /// Reads one request from `stream`, then answers it with `body` and
    /// closes the connection.
    fn answer(mut stream: &TcpStream, body: &[u8]) {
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
    fn a_question_is_answered_through_the_server_its_figures_kept() {
        let dir = scratch("ask");
        let answerer: Answerer = Arc::new(|_: &Prompt, _: &AtomicBool| {
            Ok(Completion {
                tokens: 0,
                markdown: "It is $x$.".into(),
                model: "claude-opus-5-5".into(),
            })
        });
        let draw = |tex: &str, _: bool| {
            Some(Formula {
                svg: tex.as_bytes().to_vec(),
                height: Sp(5),
                width: Sp(9),
                depth: Sp(1),
            })
        };
        let agent = Agent {
            models: Models::all("model"),
            answerer,
        };
        let service = Service::open(&dir.join("server"))
            .unwrap()
            .answering(agent)
            .drawing(Arc::new(draw));
        let (_service, base) = serving(service);
        let (tasks, device, keeper) = kept(&dir.join("device"));
        let doc = fresh();
        let mut live = Doc::new(Body::Session(Session { width: Sp(1 << 24) }));
        let open = Body::Turn(Box::new(Turn::open()));
        live.apply(&Edit::Insert {
            tree: Tree::leaf(GlyphID(1), open),
            parent: GlyphID::ROOT,
            at: 0,
        })
        .unwrap();
        tasks
            .send(Task::Create {
                tree: live.tree(),
                next: live.next(),
                meta: Meta::new("Session".into(), Stamp(1)),
                doc,
            })
            .unwrap();
        let line = [(0, 100), (1 << 24, 100)]
            .map(|(x, y)| geom::Point::new(Sp(x), Sp(y)));
        let turn = GlyphID(1);
        let cut = session::cutoff(&live, turn, &line, Params::default());
        let cut = cut.unwrap();
        live.apply(&cut).unwrap();
        tasks
            .send(Task::Journal {
                edit: cut,
                doc,
                seq: 1,
            })
            .unwrap();
        let (tree, next) = (live.tree(), live.next());
        let head = ask(&tasks, |reply| Task::Stamp {
            reply,
            tree,
            next,
            seq: 1,
            doc,
        })
        .unwrap()
        .unwrap();
        let ticket = session::ticket(doc, &head, turn, 2);
        let pend =
            session::pend(&live, turn, (ticket, Params::default())).unwrap();
        tasks
            .send(Task::Journal {
                edit: pend,
                doc,
                seq: 2,
            })
            .unwrap();
        let asked = Asked { ticket, turn, doc };
        let (reports, answers) = channel();
        let mirror =
            Mirror::new(Remote::new(&base), tasks.clone(), reports, device);
        let mut cursor = 0;
        let mut commands = vec![Command::Push(doc), Command::Ask(asked)];
        let deadline = Instant::now() + Duration::from_secs(10);
        let state = loop {
            passed(&mirror, &commands, &mut cursor).unwrap();
            if let Ok(Report::Answered(answered, state)) = answers.try_recv() {
                assert_eq!(answered, asked);
                break state;
            }
            assert!(Instant::now() < deadline, "no answer came");
            commands = vec![Command::Ask(asked)];
            thread::sleep(Duration::from_millis(20));
        };
        let JobState::Done(answer) = state else {
            panic!("an answer: {state:?}");
        };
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
        passed(&mirror, &[Command::Tiers(0)], &mut cursor).unwrap();
        let told = answers
            .try_iter()
            .find_map(|report| match report {
                Report::Tiers(since, tiers) => Some((since, tiers)),
                _ => None,
            });
        let (since, tiers) = told.expect("the tiers, told");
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
        let remote = Remote::new(&format!("http://{address}"));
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
                    if let Task::Pull { pulled, .. } = &task {
                        let books = pulled
                            .objects
                            .iter()
                            .filter(|bytes| **bytes == book);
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
        let Ok(Report::Filed(_, meta)) = filed.try_recv() else {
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
        let (device, cursor) = (store.device(), store.cursor());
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
        while fs::read_to_string(&path).unwrap() == cursor.to_string() {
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
            service.get(png).is_some(),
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
        let Ok(Report::Filed(restored, meta)) =
            filed.recv_timeout(Duration::from_secs(20))
        else {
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
