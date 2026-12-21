//! # Sync Module
//!
//! Backing the library up to the server, on a thread of its own. It works
//! in passes: each takes every push asked for so far, says hello once, then
//! pushes each document. A push offers the hashes of what the server may
//! need, sends the objects it lacks, commits the latest checkpoint against
//! the one the server last acknowledged, and records the acknowledgement as
//! the next push's base. A failed push is logged and left for the next one;
//! nothing on the device changes. A pass that cannot reach the server is
//! tried again, ever more slowly, until it can.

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
use crate::store::docs::Outbox;
use crate::store::docs::Task;

/* CONSTANTS */

const SOURCE: &str = env!("CARGO_PKG_REPOSITORY");
const LONGEST: Duration = Duration::from_secs(15 * 60);
const RETRY: Duration = Duration::from_secs(5);

/* ENUMERATIONS */

/// What the sync thread is asked to do.
pub(crate) enum Command {
    /// Pushes a document's latest checkpoint.
    Push(DocID),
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
        .for_each(|doc| drop(commands.send(Command::Push(doc))));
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
        waiting.extend(
            inbox
                .try_iter()
                .map(|Command::Push(doc)| doc),
        );
        match pass(remote, store, device, &waiting) {
            Ok(()) => (waiting.clear(), backoff = RETRY).1,
            Err(e) => {
                say(format_args!("stepanova: sync: {e:#}"));
                backoff = (backoff * 2).min(LONGEST);
            },
        }
    }
}

/// The next push asked for, waiting for one as long as it takes, or, if
/// pushes are `waiting` for the server already, at most `backoff`, then
/// none. Nothing once every sender is gone.
fn next(
    inbox: &Receiver<Command>,
    waiting: bool,
    backoff: Duration,
) -> Option<Option<DocID>> {
    let asked = match waiting {
        true => inbox.recv_timeout(backoff),
        false => inbox
            .recv()
            .map_err(|_| RecvTimeoutError::Disconnected),
    };
    match asked {
        Ok(Command::Push(doc)) => Some(Some(doc)),
        Err(RecvTimeoutError::Timeout) => Some(None),
        Err(RecvTimeoutError::Disconnected) => None,
    }
}

/// One pass over the server: a hello, then a push of each of `docs`, each
/// logged and left for the next push if it fails. Fails, for the whole pass
/// to be tried again, only if the server cannot be reached or understood.
fn pass(
    remote: &Remote,
    store: &Sender<Task>,
    device: DeviceID,
    docs: &BTreeSet<DocID>,
) -> Result<()> {
    let ours = hello(device);
    let Response::Hello(theirs) = remote.ask(Request::Hello(ours.clone()))?
    else {
        bail!("The server did not say hello.");
    };
    if ours.agree(&theirs).is_none() {
        bail!("The server speaks no protocol this build does.");
    }
    docs.iter()
        .filter_map(|&doc| Some((doc, push(remote, store, doc).err()?)))
        .for_each(|(doc, e)| {
            say(format_args!("stepanova: sync: {doc}: {e:#}"))
        });
    Ok(())
}

/// Pushes `doc`'s latest checkpoint, if the server lacks it.
fn push(remote: &Remote, store: &Sender<Task>, doc: DocID) -> Result<()> {
    let Some(outbox) = ask(store, |reply| Task::Outbox { reply, doc })? else {
        return Ok(());
    };
    let Outbox { base, head, hashes } = outbox;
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
    match remote.ask(Request::Commit { base, head, doc })? {
        Response::Ack { .. } => {
            let _ = store.send(Task::Pushed { head, doc });
            Ok(())
        },
        Response::Conflict { head } => bail!("The server holds {head:?}."),
        Response::Refused(why) => bail!("Refused: {why}"),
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
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Raster;
    use stepanova_core::hash::Hash;
    use stepanova_core::meta::Meta;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Item;
    use stepanova_server::Service;
    use stepanova_server::http;
    use tokio::runtime::Runtime;

    use crate::os::random::fresh;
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
            .into_iter()
            .filter_map(|item| match item {
                Item::Head { head, .. } => Some(head),
                Item::Deleted(_) => None,
            })
            .collect();
        assert_eq!(heads.len(), 2, "one commit per checkpoint pushed");
        let latest = ask(&tasks, |reply| Task::Outbox { reply, doc }).unwrap();
        assert_eq!(latest, None);
        drop((sync, tasks));
        keeper.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
