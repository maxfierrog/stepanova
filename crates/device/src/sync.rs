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
//! command that fails is logged and left for a later one; nothing on the
//! device changes. A pass that cannot reach the server is tried again, ever
//! more slowly, until it can; between passes, the thread pulls now and
//! then.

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
use stepanova_core::version::Head;
use stepanova_core::version::Mint;
use stepanova_core::wire::Hello;
use stepanova_core::wire::Item;
use stepanova_core::wire::PROTOCOL;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;

use crate::os::log::say;
use crate::os::net::Remote;
use crate::ports::Report;
use crate::reader::pdf::Book;
use crate::reader::pdf::Bytes;
use crate::store::docs::Acked;
use crate::store::docs::Outbox;
use crate::store::docs::Pulled;
use crate::store::docs::Task;

/* CONSTANTS */

const SOURCE: &str = env!("CARGO_PKG_REPOSITORY");
const LONGEST: Duration = Duration::from_secs(15 * 60);
const POLL: Duration = Duration::from_secs(15 * 60);
const RETRY: Duration = Duration::from_secs(5);

/* ENUMERATIONS */

/// What the sync thread is asked to do, in this order within a pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Command {
    /// Pushes what the server lacks of a document.
    Push(DocID),
    /// Deletes a document on the server.
    Delete(DocID),
    /// Pulls what changed on the server.
    Pull,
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

    /// Starts the sync thread, which pushes `docs` and then pulls from
    /// sequence `cursor` first. Returns where to send it commands; it ends
    /// when every sender is gone.
    pub(crate) fn spawn(
        self,
        docs: Vec<DocID>,
        cursor: u64,
    ) -> Sender<Command> {
        let (commands, inbox) = channel();
        docs.into_iter()
            .map(Command::Push)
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
        loop {
            let wait = match waiting.is_empty() {
                false => backoff,
                true => POLL,
            };
            let Some(asked) = next(inbox, wait) else {
                return;
            };
            waiting.insert(asked);
            waiting.extend(inbox.try_iter());
            let Err(e) = self.pass(&waiting, &mut cursor) else {
                waiting.clear();
                backoff = RETRY;
                continue;
            };
            say(format_args!("stepanova: sync: {e:#}"));
            backoff = (backoff * 2).min(LONGEST);
        }
    }

    /// One pass over the server: a hello, then each of `commands`, each
    /// logged and left for a later one if it fails. Fails, for the whole
    /// pass to be tried again, only if the server cannot be reached or
    /// understood.
    fn pass(
        &self,
        commands: &BTreeSet<Command>,
        cursor: &mut u64,
    ) -> Result<()> {
        let ours = hello(self.device);
        let request = Request::Hello(ours.clone());
        let Response::Hello(theirs) = self.remote.ask(request)? else {
            bail!("The server did not say hello.");
        };
        if ours.agree(&theirs).is_none() {
            bail!("The server speaks no protocol this build does.");
        }
        commands
            .iter()
            .filter_map(|&command| {
                let done = match command {
                    Command::Delete(doc) => self.remove(doc),
                    Command::Push(doc) => self.push(doc),
                    Command::Pull => self.pull(cursor),
                };
                Some((command, done.err()?))
            })
            .for_each(|(command, e)| {
                say(format_args!(
                    "stepanova: sync: {command:?}: {e:#}"
                ))
            });
        Ok(())
    }

    /// Pushes what the server lacks of `doc`, recording what it took even
    /// if it refuses something.
    fn push(&self, doc: DocID) -> Result<()> {
        let outbox = self.ask(|reply| Task::Outbox { reply, doc })?;
        let Some(outbox) = outbox else {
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
            taken(
                self.remote
                    .ask(Request::Commit { base, head, doc })?,
            )?;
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

    /// Deletes `doc` on the server.
    fn remove(&self, doc: DocID) -> Result<()> {
        taken(
            self.remote
                .ask(Request::Delete(doc))?,
        )
    }

    /// Pulls what changed on the server after sequence `cursor`, then moves
    /// the cursor past it, unless some document could not be taken: then
    /// all of it is pulled again next time.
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
        let whole = taken
            .iter()
            .all(|(_, taken)| taken.is_ok());
        taken
            .into_iter()
            .for_each(|(doc, taken)| self.tell(doc, taken));
        if whole && next != *cursor {
            *cursor = next;
            let _ = self.store.send(Task::Pulled(next));
        }
        Ok(())
    }

    /// Hands the store what the server holds of `doc`, with the objects the
    /// device lacks for it. Returns its entry if that changed.
    fn take(&self, doc: DocID, latest: Latest) -> Result<Option<Meta>> {
        let Latest {
            mints, card, head, ..
        } = latest;
        let (mut objects, pages) = match head {
            Some(head) => self.fetch(head)?,
            None => (Vec::new(), None),
        };
        let versions = mints
            .iter()
            .flatten()
            .map(|mint| mint.head);
        self.lacks(versions.collect())?
            .into_iter()
            .try_for_each(|version| {
                objects.extend(self.shown(version)?.0);
                anyhow::Ok(())
            })?;
        let pulled = Pulled {
            objects,
            mints,
            pages,
            card,
            head,
        };
        self.ask(|reply| Task::Pull { reply, pulled, doc })?
            .ok_or_else(|| anyhow!("The store could not take {doc}."))
    }

    /// The bytes of checkpoint `head` and of what it shows, if the device
    /// lacks it, and the page count of the book it shows, if it is one.
    fn fetch(&self, head: Hash) -> Result<(Vec<Vec<u8>>, Option<u32>)> {
        match self.lacks(vec![head])?.is_empty() {
            false => self.shown(head),
            true => Ok((Vec::new(), None)),
        }
    }

    /// The bytes of checkpoint `head`, of its tree, and of the files that
    /// tree names which the device lacks; and the page count of the book
    /// the tree is, if it is one.
    fn shown(&self, head: Hash) -> Result<(Vec<Vec<u8>>, Option<u32>)> {
        let checkpoint = self.remote.get(head)?;
        let bytes = self
            .remote
            .get(open::<Head>(&checkpoint)?.tree)?;
        let tree: Tree = open(&bytes)?;
        let files = self
            .lacks(tree.files())?
            .into_iter()
            .map(|file| Ok((file, self.remote.get(file)?)))
            .collect::<Result<Vec<(Hash, Vec<u8>)>>>()?;
        let pages = match &tree.body {
            Body::Pdf(pdf) => self.pages(pdf.media, &files),
            _ => None,
        };
        let files = files
            .into_iter()
            .map(|(_, file)| file);
        let objects = [checkpoint, bytes]
            .into_iter()
            .chain(files);
        Ok((objects.collect(), pages))
    }

    /// The page count of book `media`, read from `files` if it is among
    /// them, or else from the store.
    fn pages(&self, media: Hash, files: &[(Hash, Vec<u8>)]) -> Option<u32> {
        let fetched = files
            .iter()
            .find(|(hash, _)| *hash == media);
        let bytes = match fetched {
            Some((_, file)) => Bytes::new(file.clone()),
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

    /// Asks the store for `task` and waits for its answer.
    fn ask<T>(
        &self,
        task: impl FnOnce(Sender<Option<T>>) -> Task,
    ) -> Result<Option<T>> {
        let (reply, answer) = channel();
        if self
            .store
            .send(task(reply))
            .is_err()
        {
            bail!("The store is gone.");
        }
        Ok(answer.recv().ok().flatten())
    }
}

/// The next command asked for, waiting at most `wait` for one, and asking
/// for a pull if none comes. Nothing once every sender is gone.
fn next(inbox: &Receiver<Command>, wait: Duration) -> Option<Command> {
    match inbox.recv_timeout(wait) {
        Err(RecvTimeoutError::Disconnected) => None,
        Err(RecvTimeoutError::Timeout) => Some(Command::Pull),
        Ok(command) => Some(command),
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

    use std::env;
    use std::fs;
    use std::path::Path;
    use std::process;
    use std::sync::Arc;
    use std::time::Duration;
    use std::time::Instant;

    use stepanova_core::codec::Ext;
    use stepanova_core::codec::seal;
    use stepanova_core::digest::Print;
    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Pdf;
    use stepanova_core::hash::Hash;
    use stepanova_core::meta::Change;
    use stepanova_core::meta::Meta;
    use stepanova_core::version::Bump;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Item;
    use stepanova_server::Service;
    use stepanova_server::http;
    use tokio::runtime::Runtime;

    use crate::os::random::fresh;
    use crate::ports::Loaded;
    use crate::reader::pdf::test::letter;
    use crate::store::docs::Minting;
    use crate::store::docs::Store;

    /// A server on a free loopback port, and its address.
    fn served(dir: &Path) -> (Arc<Service>, String) {
        let service =
            Arc::new(Service::open(dir, DeviceID::new([9; 16])).unwrap());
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

    /// Asks the store for `task` and waits for its answer.
    fn ask<T>(
        store: &Sender<Task>,
        task: impl FnOnce(Sender<Option<T>>) -> Task,
    ) -> Result<Option<T>> {
        let (reply, answer) = channel();
        store.send(task(reply))?;
        Ok(answer.recv()?)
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
            .is_some()
        {
            assert!(Instant::now() < deadline, "the push never landed");
            thread::sleep(Duration::from_millis(20));
        }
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
            .send(Task::Create { meta, doc })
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
        let sync = mirror.spawn(vec![doc], 0);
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
        assert_eq!(latest, None);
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
        assert_eq!(outbox.unwrap(), None, "nothing to push back");
        drop((sync, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
