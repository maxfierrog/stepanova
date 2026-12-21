//! # Sync Module
//!
//! Backing the library up to the server, on a thread of its own. It works
//! in passes: each takes every push asked for so far, says hello once, then
//! pushes each document. A push offers the hashes of what the server may
//! need, sends the objects it lacks, commits the latest checkpoint against
//! the one the server last acknowledged, sets the card's changed fields,
//! and adds the versions the server lacks, recording each acknowledgement
//! so the next push starts from there. A failed push is logged and left
//! for the next one; nothing on the device changes. A pass that cannot
//! reach the server is tried again, ever more slowly, until it can.

use std::collections::BTreeSet;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use anyhow::bail;
use stepanova_core::codec::Kind;
use stepanova_core::codec::Object;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::version::Head;
use stepanova_core::wire::Hello;
use stepanova_core::wire::PROTOCOL;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;

use crate::os::log::say;
use crate::os::net::Remote;
use crate::store::docs::Acked;
use crate::store::docs::Outbox;
use crate::store::docs::Task;

/* CONSTANTS */

const SOURCE: &str = env!("CARGO_PKG_REPOSITORY");
const LONGEST: Duration = Duration::from_secs(15 * 60);
const RETRY: Duration = Duration::from_secs(5);

/* ENUMERATIONS */

/// What the sync thread is asked to do, in this order within a pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Command {
    /// Pushes what the server lacks of a document.
    Push(DocID),
    /// Deletes a document on the server.
    Delete(DocID),
}

/* IMPLEMENTATIONS */

/// Starts the sync thread, which reaches the server through `remote` and
/// the store through `store`, introducing itself as `device`, and pushes
/// `docs` first. Returns where to send it commands; it ends when every
/// sender is gone.
pub(crate) fn spawn(
    remote: Remote,
    store: Sender<Task>,
    device: DeviceID,
    docs: Vec<DocID>,
) -> Sender<Command> {
    let (commands, inbox) = channel();
    docs.into_iter()
        .map(Command::Push)
        .for_each(|command| {
            let _ = commands.send(command);
        });
    thread::spawn(move || run(&remote, &store, device, &inbox));
    commands
}

fn run(
    remote: &Remote,
    store: &Sender<Task>,
    device: DeviceID,
    inbox: &Receiver<Command>,
) {
    let mut waiting = BTreeSet::new();
    let mut backoff = RETRY;
    while let Some(asked) = next(inbox, !waiting.is_empty(), backoff) {
        waiting.extend(asked);
        waiting.extend(inbox.try_iter());
        let Err(e) = pass(remote, store, device, &waiting) else {
            waiting.clear();
            backoff = RETRY;
            continue;
        };
        say(format_args!("stepanova: sync: {e:#}"));
        backoff = (backoff * 2).min(LONGEST);
    }
}

/// The next push asked for, waiting for one as long as it takes, or, if
/// pushes are `waiting` for the server already, at most `backoff`, then
/// none. Nothing once every sender is gone.
fn next(
    inbox: &Receiver<Command>,
    waiting: bool,
    backoff: Duration,
) -> Option<Option<Command>> {
    let asked = match waiting {
        true => inbox.recv_timeout(backoff),
        false => inbox
            .recv()
            .map_err(|_| RecvTimeoutError::Disconnected),
    };
    match asked {
        Ok(command) => Some(Some(command)),
        Err(RecvTimeoutError::Timeout) => Some(None),
        Err(RecvTimeoutError::Disconnected) => None,
    }
}

/// One pass over the server: a hello, then each of `commands`, each logged
/// and left for a later one if it fails. Fails, for the whole pass to be
/// tried again, only if the server cannot be reached or understood.
fn pass(
    remote: &Remote,
    store: &Sender<Task>,
    device: DeviceID,
    commands: &BTreeSet<Command>,
) -> Result<()> {
    let ours = hello(device);
    let Response::Hello(theirs) = remote.ask(Request::Hello(ours.clone()))?
    else {
        bail!("The server did not say hello.");
    };
    if ours.agree(&theirs).is_none() {
        bail!("The server speaks no protocol this build does.");
    }
    commands
        .iter()
        .filter_map(|&command| {
            let done = match command {
                Command::Delete(doc) => remove(remote, doc),
                Command::Push(doc) => push(remote, store, doc),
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

/// Pushes what the server lacks of `doc`, recording what it took even if
/// it refuses something.
fn push(remote: &Remote, store: &Sender<Task>, doc: DocID) -> Result<()> {
    let Some(outbox) = ask(store, |reply| Task::Outbox { reply, doc })? else {
        return Ok(());
    };
    let mut acked = Acked::default();
    let sent = send(remote, store, (doc, &outbox), &mut acked);
    let _ = store.send(Task::Pushed { acked, doc });
    sent
}

/// Sends the objects the server lacks, then commits the latest checkpoint,
/// sets the card's changed fields and adds each version, in that order,
/// noting in `acked` what the server took and stopping at what it does
/// not.
fn send(
    remote: &Remote,
    store: &Sender<Task>,
    (doc, outbox): (DocID, &Outbox),
    acked: &mut Acked,
) -> Result<()> {
    let hashes = outbox.hashes.clone();
    let Response::Missing(missing) = remote.ask(Request::Have(hashes))? else {
        bail!("The server did not say what it lacks.");
    };
    missing
        .into_iter()
        .try_for_each(|hash| {
            let Some(bytes) =
                ask(store, |reply| Task::Media { reply, media: hash })?
            else {
                bail!("Object {hash} cannot be read.");
            };
            remote.put(hash, bytes.as_ref())
        })?;
    let (base, head) = (outbox.base, outbox.head);
    if base != Some(head) {
        taken(remote.ask(Request::Commit { base, head, doc })?)?;
        acked.head = Some(head);
    }
    if let Some((card, fields)) = outbox.card.clone() {
        let request = Request::Card {
            card: card.clone(),
            fields,
            doc,
        };
        taken(remote.ask(request)?)?;
        acked.card = Some(card);
    }
    outbox
        .mints
        .iter()
        .try_for_each(|mint| {
            let mint = mint.clone();
            taken(remote.ask(Request::Mint { mint, doc })?)?;
            acked.mints += 1;
            Ok(())
        })
}

/// Deletes `doc` on the server.
fn remove(remote: &Remote, doc: DocID) -> Result<()> {
    taken(remote.ask(Request::Delete(doc))?)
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

/// Asks the store for `task` and waits for its answer.
fn ask<T>(
    store: &Sender<Task>,
    task: impl FnOnce(Sender<Option<T>>) -> Task,
) -> Result<Option<T>> {
    let (reply, answer) = channel();
    if store.send(task(reply)).is_err() {
        bail!("The store is gone.");
    }
    Ok(answer.recv().ok().flatten())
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
    use stepanova_core::digest::Print;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Raster;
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
        let raster = Raster {
            height: Sp(100),
            width: Sp(100),
            px: (1, 1),
            png,
        };
        let tree = Tree {
            kids: vec![Tree::leaf(GlyphID(seq), Body::Raster(raster))],
            ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
        };
        let next = seq + 1;
        let checkpoint = Task::Checkpoint {
            tree,
            next,
            seq,
            doc,
        };
        store.send(checkpoint).unwrap();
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
    fn checkpoints_reach_the_server_each_against_the_last_acknowledged() {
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
            reply,
            bytes: b"png".to_vec(),
        })
        .unwrap()
        .unwrap();
        draw(&tasks, doc, (1, png));
        let sync = spawn(
            Remote::new(&base),
            tasks.clone(),
            device,
            vec![doc],
        );
        settled(&tasks, doc);
        assert!(
            service.get(png).is_some(),
            "the file went with its tree"
        );
        draw(&tasks, doc, (2, png));
        let minting = Minting {
            tree: Tree::leaf(GlyphID::ROOT, Body::Canvas),
            print: Print::new([1; 32]),
            message: "First".into(),
            bump: Bump::Minor,
            next: 1,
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
        assert!(items.contains(&Item::Mints { mints, doc }));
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
        drop((sync, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
