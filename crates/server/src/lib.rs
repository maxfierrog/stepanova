//! # Stepanova Server
//!
//! The self-hosted server the device backs up to and restores from. The
//! service answers the wire's requests against its objects and its tables:
//! it says which objects it lacks, takes a document's new head only if the
//! head it holds is the one the device last saw and the new head descends
//! from it through checkpoints it holds, and feeds every change back in the
//! order it took them. A retried commit gets the answer the first got.

pub mod db;
pub mod http;

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use stepanova_core::codec::Kind;
use stepanova_core::codec::Object;
use stepanova_core::codec::open;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::Hash;
use stepanova_core::objects::Objects;
use stepanova_core::version::Head;
use stepanova_core::wire::Hello;
use stepanova_core::wire::PROTOCOL;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;

use crate::db::Db;

/* CONSTANTS */

const SOURCE: &str = env!("CARGO_PKG_REPOSITORY");

/* API STRUCTURES */

/// The server.
pub struct Service {
    objects: Objects,
    db: Mutex<Db>,
    id: DeviceID,
}

/* IMPLEMENTATIONS */

impl Service {
    /// The server keeping its objects and tables in `dir`, which is created
    /// if missing, and known as `id`.
    pub fn open(dir: &Path, id: DeviceID) -> Result<Service> {
        fs::create_dir_all(dir)?;
        Ok(Service {
            objects: Objects::open(&dir.join("objects"))?,
            db: Mutex::new(Db::open(&dir.join("server.db"))?),
            id,
        })
    }

    /// Answers `request`.
    pub fn handle(&self, request: Request) -> Response {
        self.answer(request)
            .unwrap_or_else(|e| Response::Refused(format!("{e:#}")))
    }

    /// Stores `bytes`, refusing them unless they are object `hash`.
    pub fn put(&self, hash: Hash, bytes: &[u8]) -> Result<()> {
        if Hash::of(bytes) != hash {
            bail!("The bytes are not object {hash}.");
        }
        self.objects.put(bytes)?;
        Ok(())
    }

    /// Object `hash`, if the server holds it.
    pub fn get(&self, hash: Hash) -> Option<Vec<u8>> {
        self.objects.read(&hash).ok()
    }

    /// The server's own hello.
    pub fn hello(&self) -> Hello {
        let schemas = vec![
            (Kind::Tree, Tree::SCHEMA),
            (Kind::Head, Head::SCHEMA),
        ];
        Hello {
            source: SOURCE.to_owned(),
            protocol: PROTOCOL,
            device: self.id,
            schemas,
        }
    }
}

/* Utilities for Service */

impl Service {
    fn answer(&self, request: Request) -> Result<Response> {
        let mut db = self
            .db
            .lock()
            .map_err(|_| anyhow!("The tables are poisoned."))?;
        Ok(match request {
            Request::Hello(_) => Response::Hello(self.hello()),
            Request::Have(hashes) => Response::Missing(
                hashes
                    .into_iter()
                    .filter(|hash| !self.objects.has(hash))
                    .collect(),
            ),
            Request::Commit { base, head, doc } => {
                let held = db.head(doc)?;
                match held {
                    Some((now, seq)) if now == head => Response::Ack { seq },
                    _ if held.map(|(now, _)| now) != base => {
                        Response::Conflict {
                            head: held.map(|(now, _)| now),
                        }
                    },
                    _ if !self.descends(head, base)? => Response::Refused(
                        "The head does not descend from its base.".into(),
                    ),
                    _ => Response::Ack {
                        seq: db.set(doc, head)?,
                    },
                }
            },
            Request::Feed { since, .. } => {
                let (items, next) = db.feed(since)?;
                Response::Feed { items, next }
            },
            Request::Delete(doc) => Response::Ack {
                seq: db.delete(doc)?,
            },
        })
    }

    /// Whether checkpoint `head` reaches `base` through the parents of
    /// checkpoints the server holds, or reaches the start if `base` is none;
    /// the server must hold `head`'s own tree too, as only the checkpoints
    /// before it may have lost theirs.
    fn descends(&self, head: Hash, base: Option<Hash>) -> Result<bool> {
        let tree = self
            .objects
            .read(&head)
            .ok()
            .map(|bytes| open::<Head>(&bytes))
            .transpose()?
            .map(|checkpoint| checkpoint.tree);
        if !tree.is_some_and(|tree| self.objects.has(&tree)) {
            return Ok(false);
        }
        let mut at = Some(head);
        while let Some(hash) = at {
            if Some(hash) == base {
                return Ok(true);
            }
            let Ok(bytes) = self.objects.read(&hash) else {
                return Ok(false);
            };
            at = open::<Head>(&bytes)?.parent;
        }
        Ok(base.is_none())
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::env;
    use std::path::PathBuf;
    use std::process;

    use stepanova_core::codec::seal;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::hash::DocID;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Item;

    fn service(name: &str) -> (Service, PathBuf) {
        let dir = env::temp_dir().join(format!(
            "stepanova-server-{name}-{}",
            process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        (
            Service::open(&dir, DeviceID::new([9; 16])).unwrap(),
            dir,
        )
    }

    /// Stores a checkpoint following `parent` and returns its hash.
    fn checkpoint(service: &Service, parent: Option<Hash>, n: u64) -> Hash {
        let tree = Tree::leaf(GlyphID::ROOT, Body::Canvas);
        let tree = seal(&tree);
        service
            .put(Hash::of(&tree), &tree)
            .unwrap();
        let head = Head {
            device: DeviceID::new([1; 16]),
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
    fn heads_move_by_compare_and_swap_and_feed_back_in_order() {
        let (service, dir) = service("commit");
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
            Response::Refused(_)
        ));
        let feed = service.handle(Request::Feed {
            since: seq,
            wait: false,
        });
        assert_eq!(
            feed,
            Response::Feed {
                items: vec![Item::Head { doc, head: second }],
                next: later,
            }
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_server_names_the_objects_it_lacks_and_refuses_wrong_bytes() {
        let (service, dir) = service("have");
        let held = checkpoint(&service, None, 1);
        let lacked = Hash::of(b"lacked");
        assert_eq!(
            service.handle(Request::Have(vec![held, lacked])),
            Response::Missing(vec![lacked])
        );
        assert!(
            service
                .put(lacked, b"other bytes")
                .is_err()
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
