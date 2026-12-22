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

pub mod agent;
pub mod claude;
mod db;
pub mod http;
mod ink;
mod jobs;
pub mod math;
mod pair;
pub mod reply;
mod search;
pub mod tls;

use std::collections::HashMap;
use std::collections::HashSet;
use std::fs;
use std::fs::File;
use std::io;
use std::io::ErrorKind;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;

use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use rustls::ServerConfig;
use stepanova_core::codec::open;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::objects::Objects;
use stepanova_core::session::Tier;
use stepanova_core::version;
use stepanova_core::version::Bump;
use stepanova_core::version::Head;
use stepanova_core::version::Mint;
use stepanova_core::version::Semver;
use stepanova_core::wire::Again;
use stepanova_core::wire::Hello;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;

use crate::agent::Prompt;
use crate::claude::Completion;
use crate::claude::Models;
use crate::db::Db;
use crate::pair::Code;
use crate::pair::random;
use crate::reply::Formula;

/* CONSTANTS */

/// About how many tokens of a session a question reads at most, unless
/// the server is told otherwise: within the fast tier's cheaper prices.
pub const BUDGET: u64 = 100_000;
/// How many tokens the tiers may spend in a day, all told, unless the
/// server is told otherwise.
pub const DAILY: u64 = 5_000_000;

const SOURCE: &str = env!("CARGO_PKG_REPOSITORY");

/* TYPE ALIASES */

/// What answers the agent's questions: given a question and a flag that
/// stops it, the model's answer.
pub type Answerer =
    Arc<dyn Fn(&Prompt, &AtomicBool) -> Result<Completion> + Send + Sync>;

/// What draws a formula: given its LaTeX and whether it is set apart, its
/// picture, if it can.
pub type Draw = Arc<dyn Fn(&str, bool) -> Option<Formula> + Send + Sync>;

/* API STRUCTURES */

/// The agent: what answers its questions, and the model behind each tier.
pub struct Agent {
    /// What answers.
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
    running: Mutex<HashMap<Hash, Arc<AtomicBool>>>,
    failing: Mutex<HashSet<Tier>>,
    pairing: Mutex<Option<Code>>,
    tls: Arc<ServerConfig>,
    agent: Option<Agent>,
    math: Option<Draw>,
    objects: Objects,
    db: Mutex<Db>,
    id: DeviceID,
    open: bool,
    key: Hash,
}

/// Who sent a request, as the network tells: whether the server answers
/// it, by the token it carried (or why that cannot be told), and whether
/// it came from the server's own computer.
pub(crate) struct Caller {
    pub(crate) allowed: Result<bool, String>,
    pub(crate) local: bool,
}

/* IMPLEMENTATIONS */

impl Service {
    /// The server keeping its objects and tables in `dir`, which is created
    /// if missing, and known by the identity it keeps there, made at random
    /// the first time: a device tells servers apart by it.
    pub fn open(dir: &Path) -> Result<Service> {
        fs::create_dir_all(dir)?;
        let id = identity(dir)?;
        let db = Db::open(&dir.join("server.db"))?;
        let (tls, key) = tls::kept(dir)?;
        let service = Service {
            objects: Objects::open(&dir.join("objects"))?,
            running: Mutex::new(HashMap::new()),
            pairing: Mutex::new(None),
            db: Mutex::new(db),
            failing: Mutex::default(),
            agent: None,
            open: false,
            math: None,
            tls,
            key,
            id,
        };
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

    /// Who sent a request carrying `token`, if any, from the server's own
    /// computer if `local`.
    pub(crate) fn caller(&self, token: Option<&str>, local: bool) -> Caller {
        let allowed = self
            .allows(token)
            .map_err(|e| format!("{e:#}"));
        Caller { allowed, local }
    }

    /// Answers `request` from `caller`: a device the server does not
    /// answer (see [`Service::allows`]) only its hello and its pairing,
    /// and a code only to the server's own computer.
    pub(crate) fn serve(
        self: &Arc<Self>,
        request: Request,
        caller: &Caller,
    ) -> Response {
        match (&request, &caller.allowed) {
            (Request::Pairing, _) if !caller.local => Response::refused(
                Again::Never,
                "A code is given only on the server's own computer.",
            ),
            (
                Request::Hello(_) | Request::Pair { .. } | Request::Pairing,
                _,
            )
            | (_, Ok(true)) => self.handle(request),
            (_, Ok(false)) => Response::refused(
                Again::Allowed,
                "This device is not paired with the server.",
            ),
            (_, Err(why)) => Response::refused(Again::Later, why.clone()),
        }
    }

    /// Answers `request`, as from a device the server answers: the trusted
    /// path, in the same process, that the network never takes.
    pub fn handle(self: &Arc<Self>, request: Request) -> Response {
        self.answer(request)
            .unwrap_or_else(|e| {
                Response::refused(Again::Later, format!("{e:#}"))
            })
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
        Hello::ours(self.id, SOURCE)
    }
}

/* Utilities for Service */

impl Service {
    /// The code given to pair a device with, if any, locked.
    pub(crate) fn pairing(&self) -> MutexGuard<'_, Option<Code>> {
        self.pairing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The tables, locked; as a panic left them, if one did, SQLite having
    /// rolled back its own work.
    pub(crate) fn tables(&self) -> MutexGuard<'_, Db> {
        self.db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn answer(self: &Arc<Self>, request: Request) -> Result<Response> {
        if let Request::Ask(ask) = request {
            return self.ask(ask);
        }
        let mut db = self.tables();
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
                    _ if !self.descends(head, base)? => Response::refused(
                        Again::Never,
                        "The head does not descend from its base.",
                    ),
                    _ => {
                        let seq = db.set(doc, head)?;
                        self.index(&mut db, doc, head);
                        Response::Ack { seq }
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
            Request::Card { fields, card, doc } => {
                self.card(&mut db, doc, (card, fields))?
            },
            Request::Mint { mint, doc } => self.mint(&mut db, doc, mint)?,
            Request::Cancel(ticket) => self.cancel(&mut db, ticket)?,
            Request::Ask(_) => unreachable!("asked above"),
            Request::Tiers { since } => self.tiers(&db, since)?,
            Request::Search(text) => self.search(&db, &text)?,
            Request::Pair { code, device } => {
                self.pair(&mut db, &code, device)?
            },
            Request::Pairing => self.code()?,
            Request::Job(ticket) => match db.job(&ticket)? {
                Some((state, _)) => Response::Job(state),
                None => Response::refused(Again::Never, "No such job."),
            },
        })
    }

    /// Sets the `fields` of `doc`'s card to those of `card`. A document
    /// needs a head first; a card that changes nothing is acknowledged as
    /// it stands.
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
        let Some((held, seq)) = db.card(doc)? else {
            let seq = db.carded(doc, card)?;
            return Ok(Response::Ack { seq });
        };
        let merged = held.clone().with(&card, fields);
        Ok(Response::Ack {
            seq: match merged == held {
                false => db.carded(doc, merged)?,
                true => seq,
            },
        })
    }

    /// Adds version `mint` to `doc`, once the document has a head, if its
    /// number follows the latest version's by one bump, and the server holds
    /// its checkpoint and that checkpoint's tree, which differs from the
    /// latest version's. A version already added is acknowledged again.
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
        let latest = mints
            .last()
            .map(|(latest, _)| latest);
        let number = latest.map(|latest| latest.number);
        let follows = [Bump::Major, Bump::Minor, Bump::Patch]
            .into_iter()
            .any(|bump| Semver::next(number, bump) == mint.number);
        let held = db.head(doc)?.is_some() && self.shows(mint.head)?;
        let same = latest.is_some_and(|latest| latest.head == mint.head);
        Ok(match (follows, held, same) {
            (true, true, false) => Response::Ack {
                seq: db.minted(doc, mint)?,
            },
            (false, ..) => Response::refused(Again::Never, "The number skips."),
            (_, false, _) => {
                Response::refused(Again::Later, "No such checkpoint.")
            },
            (.., true) => {
                Response::refused(Again::Never, "Nothing new to mint.")
            },
        })
    }

    /// Whether checkpoint `head` reaches `base` through the parents of
    /// checkpoints the server holds; a new document, with no base, has
    /// nothing to descend from. The server must hold `head`'s tree too, as
    /// only the checkpoints before it may have lost theirs.
    fn descends(&self, head: Hash, base: Option<Hash>) -> Result<bool> {
        if !self.shows(head)? {
            return Ok(false);
        }
        let Some(base) = base else {
            return Ok(true);
        };
        let found = version::ancestry(&self.objects, head)
            .find(|step| !matches!(step, Ok((hash, _)) if *hash != base));
        Ok(found.transpose()?.is_some())
    }

    /// Whether the server holds checkpoint `head` and its tree.
    fn shows(&self, head: Hash) -> Result<bool> {
        let tree = self
            .objects
            .read(&head)
            .ok()
            .map(|bytes| open::<Head>(&bytes))
            .transpose()?
            .map(|checkpoint| checkpoint.tree);
        Ok(tree.is_some_and(|tree| self.objects.has(&tree)))
    }
}

/// Every device paired with the server keeping its tables in `dir`, by
/// identity, in hex.
pub fn devices(dir: &Path) -> Result<Vec<String>> {
    let db = Db::open(&dir.join("server.db"))?;
    Ok(db
        .devices()?
        .iter()
        .map(hex)
        .collect())
}

/// Unpairs the device paired with the server keeping its tables in `dir`
/// whose identity, in hex, starts with `prefix`, if only one does: its
/// identity. Its token is refused from now on, even by a server running.
pub fn revoke(dir: &Path, prefix: &str) -> Result<String> {
    let mut db = Db::open(&dir.join("server.db"))?;
    let prefix = prefix.trim().to_ascii_lowercase();
    let found: Vec<DeviceID> = db
        .devices()?
        .into_iter()
        .filter(|device| hex(device).starts_with(&prefix))
        .collect();
    let [device] = found[..] else {
        bail!(
            "{} devices start with {prefix:?}; give more of one.",
            found.len()
        );
    };
    db.revoke(device)?;
    Ok(hex(&device))
}

/// `device`'s identity in hex.
fn hex(device: &DeviceID) -> String {
    device
        .bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The identity the server keeps in `dir`, made at random the first time
/// and written whole or not at all. It is made only when none was ever
/// written: one that cannot be read fails, rather than make every device
/// take the server for a new one and send it everything again.
fn identity(dir: &Path) -> Result<DeviceID> {
    let path = dir.join("id");
    match fs::read(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => {},
        Err(e) => bail!("{} cannot be read: {e}", path.display()),
        Ok(bytes) => {
            let raw: [u8; 16] = bytes
                .try_into()
                .map_err(|_| anyhow!("The id file is malformed."))?;
            return Ok(DeviceID::new(raw));
        },
    }
    let raw: [u8; 16] = random(16)?
        .try_into()
        .map_err(|_| anyhow!("Too few random bytes."))?;
    let written = dir.join("id.tmp");
    let mut file = File::create(&written)?;
    file.write_all(&raw)?;
    file.sync_all()?;
    fs::rename(&written, &path)?;
    File::open(dir)?.sync_all()?;
    Ok(DeviceID::new(raw))
}

#[cfg(test)]
mod test {
    use super::*;

    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    use stepanova_core::glyph::Tree;

    use std::env;
    use std::path::PathBuf;
    use std::process;

    use stepanova_core::codec::seal;
    use stepanova_core::geom::Point;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::meta::Meta;
    use stepanova_core::richtext::Block;
    use stepanova_core::richtext::Inline;
    use stepanova_core::session;
    use stepanova_core::session::Answer;
    use stepanova_core::session::Params;
    use stepanova_core::session::Reply;
    use stepanova_core::version::Stamp;
    use stepanova_core::wire::Item;

    fn service(name: &str) -> (Arc<Service>, PathBuf) {
        let dir = env::temp_dir().join(format!(
            "stepanova-server-{name}-{}",
            process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let service = Service::open(&dir).unwrap();
        (Arc::new(service), dir)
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
    fn the_identity_is_never_made_anew_for_a_read_that_fails() {
        let dir = env::temp_dir().join(format!("id-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let first = identity(&dir).unwrap();
        assert_eq!(identity(&dir).unwrap(), first, "kept");
        let path = dir.join("id");
        let mode = |m| fs::set_permissions(&path, Permissions::from_mode(m));
        mode(0o000).unwrap();
        let unread = identity(&dir);
        mode(0o600).unwrap();
        assert!(unread.is_err(), "not made anew");
        assert_eq!(identity(&dir).unwrap(), first, "still the same");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_a_session_answered_is_found_by_its_words() {
        let (service, dir) = service("search");
        let mut session = session::new(Sp(1 << 20));
        let line = [
            Point::new(Sp(0), Sp(10)),
            Point::new(Sp(900), Sp(10)),
        ];
        let cut =
            session::cutoff(&session, GlyphID(1), &line, Params::default());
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
        fs::remove_dir_all(dir).unwrap();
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
            Response::Refused { .. }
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
    fn cards_merge_field_by_field_and_versions_follow_in_order() {
        let (service, dir) = service("cards");
        let doc = DocID::new([2; 16]);
        let card = Meta::new("Title".into(), Stamp(1)).card();
        let set = |card: &Card, fields| {
            let card = card.clone();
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
        assert!(refused(add(mint(patch, first))), "nothing new");
        let second = checkpoint(&service, Some(first), 2);
        service.handle(commit(Some(first), second));
        let skip = Semver::next(Some(patch), Bump::Patch);
        assert!(
            refused(add(mint(skip, second))),
            "a skipped number"
        );
        let absent = Hash::of(b"absent");
        assert!(refused(add(mint(patch, absent))), "not held");
        assert!(matches!(
            add(mint(patch, second)),
            Response::Ack { .. }
        ));
        let Response::Feed { items, .. } = service.handle(Request::Feed {
            since: 0,
            wait: false,
        }) else {
            panic!("a feed");
        };
        assert!(items.contains(&Item::Card {
            card: expected,
            doc
        }));
        assert_eq!(
            items.last(),
            Some(&Item::Mints {
                mints: vec![mint(one, first), mint(patch, second)],
                doc,
            })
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
            !service
                .put(lacked, b"other bytes")
                .unwrap(),
            "not the object, not stored"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
