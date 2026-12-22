//! # Wire Module
//!
//! What the device and the server say to each other, each message one
//! sealed envelope. Every exchange starts with a hello in each direction:
//! the range of protocols each speaks, and the newest schema of each kind
//! of object each writes, so neither ever sends what the other cannot read.
//! Objects travel apart, on a raw route of their own. A device offers the
//! hashes of what it would send and is told which are missing; it commits a
//! document's head by compare-and-swap against the head it last saw, which
//! a retry gets the same answer to; and it reads a feed of what changed on
//! the server since a sequence number. A document's card travels apart from
//! its heads, field by field, and its versions one at a time. Every write
//! is idempotent. A server is reached at an [`Address`].

use std::fmt;
use std::net::SocketAddr;

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::glyph::GlyphID;
use crate::glyph::Tree;
use crate::hash::DeviceID;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::meta::Card;
use crate::path::Path;
use crate::session::Answer;
use crate::session::Tier;
use crate::version::Head;
use crate::version::Mint;

/* CONSTANTS */

/// The protocols this build speaks, oldest to newest. The newest is bumped
/// with each new request, response, item or refusal; a side sends one only
/// if the protocol both speak has it.
pub const PROTOCOL: (u16, u16) = (2, 4);
/// Where this build's source is, as both sides tell in their hellos.
pub const SOURCE: &str = env!("CARGO_PKG_REPOSITORY");
/// Why a server refuses a device it has not paired with, as both sides
/// say it.
pub const NOT_PAIRED: &str = "This device is not paired with the server.";

/// The route raw objects travel on, followed by an object's hex hash.
pub const OBJECTS: &str = "/v1/object/";

/// The route envelopes travel on.
pub const MESSAGES: &str = "/v1/message";

/// The port a server answers on unless told otherwise.
pub const PORT: u16 = 7830;

/// The hello's tag for the version of the build saying it.
const VERSION: u16 = 2;
/// The hello's tag for the last sequence of the server's feed.
const TAIL: u16 = 4;

/// How an address names a server reached over TLS, as every server is.
const SECURE: &str = "https://";
/// How an address names a server reached in the clear: only one typed so.
const PLAIN: &str = "http://";

/* ENUMERATIONS */

/// When a refused request is worth sending again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Again {
    /// Later, as it is: the server lacked something it needs, or failed.
    Later,
    /// Never as it is: it contradicts what the server holds, or asks what
    /// the server cannot do.
    Never,
    /// Once the device is allowed again: nothing it sends is taken until
    /// then.
    Allowed,
}

/// What one side sends the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// A device asking.
    Request(Request),
    /// The server answering.
    Response(Response),
}

/// What a device asks of the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Who the device is and what it speaks.
    Hello(Hello),
    /// Which of these objects the server lacks.
    Have(Vec<Hash>),
    /// Makes `head` the head of `doc`, if the server's head is `base`
    /// (none for a new document) and `head` descends from it.
    Commit {
        /// The head the device last saw, if any.
        base: Option<Hash>,
        /// The new head.
        head: Hash,
        /// The document.
        doc: DocID,
    },
    /// What changed since sequence `since`, waiting a while for something
    /// to if `wait` and nothing has.
    Feed {
        /// The sequence to read from.
        since: u64,
        /// Whether to wait for something to change.
        wait: bool,
    },
    /// Deletes `doc`.
    Delete(DocID),
    /// Sets the `fields` of `doc`'s card to those of `card`.
    Card {
        /// The fields to set, as `Card`'s field bits.
        fields: u16,
        /// Their values.
        card: Card,
        /// The document.
        doc: DocID,
    },
    /// Adds version `mint` to `doc`'s versions.
    Mint {
        /// The version.
        mint: Mint,
        /// The document.
        doc: DocID,
    },
    /// Asks the agent a session's question.
    Ask(Ask),
    /// The state of the job under a ticket.
    Job(Hash),
    /// Stops the job under a ticket.
    Cancel(Hash),
    /// What each tier is, and what it cost from day `since` on, counted
    /// in days since 1970 (UTC).
    Tiers {
        /// The first day counted.
        since: u64,
    },
    /// The glyphs whose text holds every word of a query, best first.
    Search(String),
    /// Pairs `device` with the server by the code made there: a token for
    /// its requests, if it proves that it knows it. Protocol 4.
    Pair {
        /// The device.
        device: DeviceID,
        /// Its proof (`pairing::Secret::asks`).
        proof: Hash,
    },
}

/// What the server answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Response {
    /// Who the server is and what it speaks.
    Hello(Hello),
    /// The objects asked about that the server lacks.
    Missing(Vec<Hash>),
    /// The write is durable, as of sequence `seq`.
    Ack {
        /// The server's sequence after the write.
        seq: u64,
    },
    /// The commit was refused: the server's head is `head`.
    Conflict {
        /// The server's head, if it has one.
        head: Option<Hash>,
    },
    /// What changed, and the sequence to ask from next.
    Feed {
        /// The changes, oldest first.
        items: Vec<Item>,
        /// The sequence to ask from next.
        next: u64,
    },
    /// The request was refused: why, and whether it is worth sending again.
    Refused {
        /// Why, in a sentence the device may show.
        why: String,
        /// When it is worth sending again.
        again: Again,
    },
    /// A job's state.
    Job(JobState),
    /// The agent's tiers, fastest first; none if the server has no agent.
    Tiers(Vec<TierState>),
    /// What a search found, best first.
    Hits(Vec<Hit>),
    /// The token a paired device sends with its requests. Protocol 4.
    Grant {
        /// The token.
        token: String,
        /// The server's proof that it knows the code too
        /// (`pairing::Secret::grants`).
        proof: Hash,
    },
}

/// One change in the feed. A feed frames each item with its length, and
/// skips one whose tag this build does not know (see [`Item::read`]). Tag
/// 4 is reserved: earlier servers fed a job's state under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// `doc` has a new head.
    Head {
        /// The document.
        doc: DocID,
        /// Its new head.
        head: Hash,
    },
    /// `doc` was deleted.
    Deleted(DocID),
    /// `doc` has a changed card.
    Card {
        /// Its card, every field.
        card: Card,
        /// The document.
        doc: DocID,
    },
    /// `doc` has changed versions.
    Mints {
        /// Its versions, oldest first.
        mints: Vec<Mint>,
        /// The document.
        doc: DocID,
    },
}

/// Where an agent's job is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobState {
    /// Answered.
    Done(Answer),
    /// It could not be answered, and why.
    Failed(String),
    /// Stopped before it was answered.
    Cancelled,
    /// Being answered.
    Running,
}

/* API STRUCTURES */

/// A question for the agent: turn `turn` of session `session`, as version
/// `version` holds it, answered under `ticket`. The cut in that version
/// carries the model parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    /// The session.
    pub session: DocID,
    /// The version asked from, which the server must hold.
    pub version: Hash,
    /// What the answer comes under.
    pub ticket: Hash,
    /// The turn asked.
    pub turn: GlyphID,
}

/// A glyph a search found: where it is, a snippet of its text, and the
/// words of the snippet that matched, as ranges of its characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// The matched words.
    pub marks: Vec<(u32, u32)>,
    /// The snippet.
    pub snippet: String,
    /// Where the glyph is.
    pub path: Path,
}

/// What a tier is: its model, the tokens it cost over the period asked
/// about, and whether its last answer came (or none was asked of it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TierState {
    /// The model behind it.
    pub model: String,
    /// The tokens it read and wrote.
    pub tokens: u64,
    /// Which tier.
    pub tier: Tier,
    /// Whether its last answer came.
    pub up: bool,
}

/// One side's introduction: who it is, the protocols it speaks, the newest
/// schema it writes of each kind, and where its source is (the AGPL's
/// offer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    /// The newest schema of each kind it writes.
    pub schemas: Vec<(Kind, u8)>,
    /// The protocols it speaks, oldest to newest.
    pub protocol: (u16, u16),
    /// The version of the build saying it, if it says: empty if not.
    pub version: String,
    /// Where its source is.
    pub source: String,
    /// The last sequence of a server's feed, if it says: one below what a
    /// device read up to tells that the server was put back to an earlier
    /// state.
    pub tail: Option<u64>,
    /// Who it is.
    pub device: DeviceID,
}

/// Where a server answers: a host, by name or IP address, a port, and
/// whether it is reached over TLS, as it is unless typed otherwise. It
/// reads as the base of the URLs its routes are under, and parses from
/// that, or from a host alone, or a host and a port, as a person types it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Address {
    /// The host, an IPv6 address without its brackets.
    pub host: String,
    /// Whether it is reached over TLS.
    pub secure: bool,
    /// The port.
    pub port: u16,
}

/* IMPLEMENTATIONS */

impl Address {
    /// The address `text` gives, if it gives one: `host`, `host:port`,
    /// `[ipv6]:port`, or any of those as a URL's base; the port is [`PORT`]
    /// unless it says otherwise.
    pub fn parse(text: &str) -> Option<Address> {
        let text = text.trim();
        let plain = text.strip_prefix(PLAIN);
        let secure = plain.is_none();
        let text = plain
            .or_else(|| text.strip_prefix(SECURE))
            .unwrap_or(text);
        let text = text
            .strip_suffix('/')
            .unwrap_or(text);
        let (host, port) = match text.strip_prefix('[') {
            Some(bracketed) => {
                let (host, rest) = bracketed.split_once(']')?;
                (host, rest.strip_prefix(':'))
            },
            None => match text.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (text, None),
            },
        };
        let port = port.map_or(Some(PORT), |port| port.parse().ok())?;
        let odd = |c: char| c.is_whitespace() || "/?#@[]".contains(c);
        let named = !host.is_empty() && !host.contains(odd);
        named.then(|| Address {
            host: host.to_owned(),
            secure,
            port,
        })
    }

    /// The address as a person reads it: the host, and the port only if
    /// it is not the usual one.
    pub fn shown(&self) -> String {
        let host = self.bracketed();
        match self.port {
            PORT => host,
            port => format!("{host}:{port}"),
        }
    }

    /// The host and the port, as a URL names them.
    pub fn authority(&self) -> String {
        format!("{}:{}", self.bracketed(), self.port)
    }

    /// The host as a URL names it: an IPv6 address in brackets.
    fn bracketed(&self) -> String {
        match self.host.contains(':') {
            true => format!("[{}]", self.host),
            false => self.host.clone(),
        }
    }
}

impl From<SocketAddr> for Address {
    fn from(address: SocketAddr) -> Self {
        Address {
            host: address.ip().to_string(),
            port: address.port(),
            secure: true,
        }
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scheme = if self.secure { SECURE } else { PLAIN };
        write!(f, "{scheme}{}", self.authority())
    }
}

impl Hello {
    /// This build's hello, as `device`: the protocols it speaks, its source,
    /// and the newest schema of each kind it writes.
    pub fn ours(device: DeviceID) -> Hello {
        Hello {
            schemas: vec![
                (Kind::Tree, Tree::SCHEMA),
                (Kind::Head, Head::SCHEMA),
            ],
            version: env!("CARGO_PKG_VERSION").to_owned(),
            source: SOURCE.to_owned(),
            protocol: PROTOCOL,
            tail: None,
            device,
        }
    }

    /// The newest protocol both this and `other` speak, if any.
    pub fn agree(&self, other: &Hello) -> Option<u16> {
        let low = self
            .protocol
            .0
            .max(other.protocol.0);
        let high = self
            .protocol
            .1
            .min(other.protocol.1);
        (low <= high).then_some(high)
    }

    /// The schema of `kind` that both sides read: the older of the two
    /// they write, or none if `other` does not know the kind.
    pub fn schema(&self, other: &Hello, kind: Kind) -> Option<u8> {
        let of = |hello: &Hello| {
            hello
                .schemas
                .iter()
                .find(|(at, _)| *at == kind)
                .map(|(_, schema)| *schema)
        };
        Some(of(self)?.min(of(other)?))
    }
}

impl Object for Message {
    const KIND: Kind = Kind::Message;
    const SCHEMA: u8 = 1;
}

impl Encode for Message {
    fn encode(&self, w: &mut Writer) {
        match self {
            Message::Request(request) => {
                w.uint(0);
                request.encode(w);
            },
            Message::Response(response) => {
                w.uint(1);
                response.encode(w);
            },
        }
        w.put(&Ext::default());
    }
}

impl Decode for Message {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let message = match r.uint()? {
            0 => Message::Request(r.get()?),
            1 => Message::Response(r.get()?),
            _ => return Err(Error::Range),
        };
        r.get::<Ext>()?;
        Ok(message)
    }
}

impl Encode for Request {
    fn encode(&self, w: &mut Writer) {
        match self {
            Request::Hello(hello) => {
                w.uint(0);
                w.put(hello);
            },
            Request::Have(hashes) => {
                w.uint(1);
                hashes_to(w, hashes);
            },
            Request::Commit { base, head, doc } => {
                w.uint(2);
                w.raw(doc.bytes());
                w.bool(base.is_some());
                if let Some(base) = base {
                    w.hash(base);
                }
                w.hash(head);
            },
            Request::Feed { since, wait } => {
                w.uint(3);
                w.uint(*since);
                w.bool(*wait);
            },
            Request::Delete(doc) => {
                w.uint(4);
                w.raw(doc.bytes());
            },
            Request::Card { fields, card, doc } => {
                w.uint(5);
                w.raw(doc.bytes());
                w.uint(u64::from(*fields));
                w.put(card);
            },
            Request::Mint { mint, doc } => {
                w.uint(6);
                w.raw(doc.bytes());
                w.put(mint);
            },
            Request::Ask(ask) => {
                w.uint(7);
                w.raw(ask.session.bytes());
                w.hash(&ask.version);
                w.hash(&ask.ticket);
                w.uint(ask.turn.0);
            },
            Request::Job(ticket) => {
                w.uint(8);
                w.hash(ticket);
            },
            Request::Cancel(ticket) => {
                w.uint(9);
                w.hash(ticket);
            },
            Request::Tiers { since } => {
                w.uint(10);
                w.uint(*since);
            },
            Request::Search(text) => {
                w.uint(11);
                w.str(text);
            },
            Request::Pair { device, proof } => {
                w.uint(14);
                w.raw(device.bytes());
                w.hash(proof);
            },
        }
    }
}

impl Decode for Request {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.uint()? {
            0 => Request::Hello(r.get()?),
            1 => Request::Have(hashes_from(r)?),
            2 => {
                let doc = doc(r)?;
                let base = match r.bool()? {
                    true => Some(r.hash()?),
                    false => None,
                };
                let head = r.hash()?;
                Request::Commit { base, head, doc }
            },
            3 => Request::Feed {
                since: r.uint()?,
                wait: r.bool()?,
            },
            4 => Request::Delete(doc(r)?),
            5 => Request::Card {
                doc: doc(r)?,
                fields: u16::try_from(r.uint()?).map_err(|_| Error::Range)?,
                card: r.get()?,
            },
            6 => Request::Mint {
                doc: doc(r)?,
                mint: r.get()?,
            },
            7 => Request::Ask(Ask {
                session: doc(r)?,
                version: r.hash()?,
                ticket: r.hash()?,
                turn: GlyphID(r.uint()?),
            }),
            8 => Request::Job(r.hash()?),
            9 => Request::Cancel(r.hash()?),
            10 => Request::Tiers { since: r.uint()? },
            11 => Request::Search(r.str()?),
            14 => Request::Pair {
                device: device(r)?,
                proof: r.hash()?,
            },
            _ => return Err(Error::Range),
        })
    }
}

impl Encode for Response {
    fn encode(&self, w: &mut Writer) {
        match self {
            Response::Hello(hello) => {
                w.uint(0);
                w.put(hello);
            },
            Response::Missing(hashes) => {
                w.uint(1);
                hashes_to(w, hashes);
            },
            Response::Ack { seq } => {
                w.uint(2);
                w.uint(*seq);
            },
            Response::Conflict { head } => {
                w.uint(3);
                w.bool(head.is_some());
                if let Some(head) = head {
                    w.hash(head);
                }
            },
            Response::Feed { items, next } => {
                w.uint(4);
                w.uint(items.len() as u64);
                items.iter().for_each(|item| {
                    let mut framed = Writer::new();
                    framed.put(item);
                    w.bytes(&framed.finish());
                });
                w.uint(*next);
            },
            Response::Refused { why, again } => {
                w.uint(5);
                w.put(again);
                w.str(why);
            },
            Response::Job(state) => {
                w.uint(6);
                w.put(state);
            },
            Response::Tiers(tiers) => {
                w.uint(7);
                w.uint(tiers.len() as u64);
                tiers
                    .iter()
                    .for_each(|tier| w.put(tier));
            },
            Response::Hits(hits) => {
                w.uint(8);
                w.uint(hits.len() as u64);
                hits.iter()
                    .for_each(|hit| w.put(hit));
            },
            Response::Grant { token, proof } => {
                w.uint(11);
                w.str(token);
                w.hash(proof);
            },
        }
    }
}

impl Decode for Response {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.uint()? {
            0 => Response::Hello(r.get()?),
            1 => Response::Missing(hashes_from(r)?),
            2 => Response::Ack { seq: r.uint()? },
            3 => Response::Conflict {
                head: match r.bool()? {
                    true => Some(r.hash()?),
                    false => None,
                },
            },
            4 => {
                let count = r.count()?;
                let items = (0..count)
                    .map(|_| Item::read(r.bytes()?))
                    .collect::<Result<Vec<Option<Item>>>>()?;
                Response::Feed {
                    items: items
                        .into_iter()
                        .flatten()
                        .collect(),
                    next: r.uint()?,
                }
            },
            5 => Response::Refused {
                again: r.get()?,
                why: r.str()?,
            },
            6 => Response::Job(r.get()?),
            7 => {
                let count = r.count()?;
                let tiers = (0..count)
                    .map(|_| r.get::<TierState>())
                    .collect::<Result<Vec<TierState>>>()?;
                Response::Tiers(tiers)
            },
            8 => {
                let count = r.count()?;
                let hits = (0..count)
                    .map(|_| r.get::<Hit>())
                    .collect::<Result<Vec<Hit>>>()?;
                Response::Hits(hits)
            },
            11 => Response::Grant {
                token: r.str()?,
                proof: r.hash()?,
            },
            _ => return Err(Error::Range),
        })
    }
}

impl Encode for Item {
    fn encode(&self, w: &mut Writer) {
        match self {
            Item::Head { doc, head } => {
                w.uint(0);
                w.raw(doc.bytes());
                w.hash(head);
            },
            Item::Deleted(doc) => {
                w.uint(1);
                w.raw(doc.bytes());
            },
            Item::Card { card, doc } => {
                w.uint(2);
                w.raw(doc.bytes());
                w.put(card);
            },
            Item::Mints { mints, doc } => {
                w.uint(3);
                w.raw(doc.bytes());
                w.uint(mints.len() as u64);
                mints
                    .iter()
                    .for_each(|mint| w.put(mint));
            },
        }
    }
}

impl Item {
    /// The item `bytes` hold, and nothing more; none if its tag is one this
    /// build does not know, whatever follows the tag.
    pub fn read(bytes: &[u8]) -> Result<Option<Item>> {
        let r = &mut Reader::new(bytes);
        let item = match r.uint()? {
            0 => Item::Head {
                doc: doc(r)?,
                head: r.hash()?,
            },
            1 => Item::Deleted(doc(r)?),
            2 => Item::Card {
                doc: doc(r)?,
                card: r.get()?,
            },
            3 => {
                let doc = doc(r)?;
                let count = r.count()?;
                let mints = (0..count)
                    .map(|_| r.get::<Mint>())
                    .collect::<Result<Vec<Mint>>>()?;
                Item::Mints { mints, doc }
            },
            _ => return Ok(None),
        };
        r.end()?;
        Ok(Some(item))
    }
}

impl Encode for Again {
    fn encode(&self, w: &mut Writer) {
        w.uint(match self {
            Again::Allowed => 2,
            Again::Later => 0,
            Again::Never => 1,
        });
    }
}

impl Decode for Again {
    /// Any value this build does not know reads as [`Again::Later`].
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.uint()? {
            1 => Again::Never,
            2 => Again::Allowed,
            _ => Again::Later,
        })
    }
}

impl Request {
    /// The oldest protocol that has this request: one newer than the
    /// protocol both sides agreed on is never sent.
    /// Every request is listed: one added later must say which protocol
    /// brought it, or a device would send it to a server that answers it
    /// as a malformed message.
    pub fn since(&self) -> u16 {
        match self {
            Request::Commit { .. }
            | Request::Tiers { .. }
            | Request::Feed { .. }
            | Request::Card { .. }
            | Request::Mint { .. }
            | Request::Search(_)
            | Request::Delete(_)
            | Request::Cancel(_)
            | Request::Hello(_)
            | Request::Have(_)
            | Request::Ask(_)
            | Request::Job(_) => PROTOCOL.0,
            Request::Pair { .. } => 4,
        }
    }
}

impl Response {
    /// A refusal of a request worth sending `again` then, saying `why`.
    pub fn refused(again: Again, why: impl Into<String>) -> Self {
        Response::Refused {
            why: why.into(),
            again,
        }
    }
}

impl JobState {
    /// What the job left once it ended: its answer if it is done, none if
    /// it failed or was cancelled; nothing while it runs.
    pub fn ended(self) -> Option<Option<Answer>> {
        match self {
            JobState::Failed(_) | JobState::Cancelled => Some(None),
            JobState::Done(answer) => Some(Some(answer)),
            JobState::Running => None,
        }
    }
}

impl Encode for JobState {
    fn encode(&self, w: &mut Writer) {
        match self {
            JobState::Running => w.uint(0),
            JobState::Done(answer) => {
                w.uint(1);
                w.put(answer);
            },
            JobState::Failed(why) => {
                w.uint(2);
                w.str(why);
            },
            JobState::Cancelled => w.uint(3),
        }
    }
}

impl Decode for JobState {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.uint()? {
            0 => JobState::Running,
            1 => JobState::Done(r.get()?),
            2 => JobState::Failed(r.str()?),
            3 => JobState::Cancelled,
            _ => return Err(Error::Range),
        })
    }
}

impl Encode for Hit {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.path);
        w.str(&self.snippet);
        w.uint(self.marks.len() as u64);
        self.marks
            .iter()
            .for_each(|(from, to)| {
                w.uint(u64::from(*from));
                w.uint(u64::from(*to));
            });
    }
}

impl Decode for Hit {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let path = r.get()?;
        let snippet = r.str()?;
        let count = r.count()?;
        let marks = (0..count)
            .map(|_| {
                let from =
                    u32::try_from(r.uint()?).map_err(|_| Error::Range)?;
                let to = u32::try_from(r.uint()?).map_err(|_| Error::Range)?;
                Ok((from, to))
            })
            .collect::<Result<Vec<(u32, u32)>>>()?;
        Ok(Hit {
            snippet,
            marks,
            path,
        })
    }
}

impl Encode for TierState {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.tier);
        w.str(&self.model);
        w.uint(self.tokens);
        w.bool(self.up);
    }
}

impl Decode for TierState {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let tier = r.get()?;
        let model = r.str()?;
        let tokens = r.uint()?;
        let up = r.bool()?;
        Ok(TierState {
            model,
            tokens,
            tier,
            up,
        })
    }
}

impl Encode for Hello {
    fn encode(&self, w: &mut Writer) {
        w.raw(self.device.bytes());
        w.uint(u64::from(self.protocol.0));
        w.uint(u64::from(self.protocol.1));
        w.uint(self.schemas.len() as u64);
        self.schemas
            .iter()
            .for_each(|(kind, schema)| {
                w.uint(*kind as u64);
                w.uint(u64::from(*schema));
            });
        w.str(&self.source);
        let version = self.version.as_bytes().to_vec();
        let ext = match version.is_empty() {
            true => Ext::default(),
            false => Ext::default().with(VERSION, version),
        };
        let ext = match self.tail {
            Some(tail) => ext.with(TAIL, tail.to_le_bytes().to_vec()),
            None => ext,
        };
        w.put(&ext);
    }
}

impl Decode for Hello {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let raw: [u8; 16] = r
            .raw(16)?
            .try_into()
            .map_err(|_| Error::Range)?;
        let short = |r: &mut Reader<'_>| {
            u16::try_from(r.uint()?).map_err(|_| Error::Range)
        };
        let protocol = (short(r)?, short(r)?);
        let count = r.count()?;
        let listed = (0..count)
            .map(|_| Ok((byte(r)?, byte(r)?)))
            .collect::<Result<Vec<(u8, u8)>>>()?;
        let schemas = listed
            .into_iter()
            .filter_map(|(kind, schema)| Some((Kind::from_byte(kind)?, schema)))
            .collect();
        let source = r.str()?;
        let ext = r.get::<Ext>()?;
        let version = ext
            .get(VERSION)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_default();
        let tail = ext
            .get(TAIL)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u64::from_le_bytes);
        Ok(Hello {
            device: DeviceID::new(raw),
            protocol,
            schemas,
            version,
            source,
            tail,
        })
    }
}

/// Writes `hashes`, counted.
fn hashes_to(w: &mut Writer, hashes: &[Hash]) {
    w.uint(hashes.len() as u64);
    hashes
        .iter()
        .for_each(|hash| w.hash(hash));
}

/// Reads counted hashes.
fn hashes_from(r: &mut Reader<'_>) -> Result<Vec<Hash>> {
    let count = r.count()?;
    (0..count)
        .map(|_| r.hash())
        .collect()
}

/// Reads a document id.
fn device(r: &mut Reader<'_>) -> Result<DeviceID> {
    let raw: [u8; 16] = r
        .raw(16)?
        .try_into()
        .map_err(|_| Error::Range)?;
    Ok(DeviceID::new(raw))
}

fn doc(r: &mut Reader<'_>) -> Result<DocID> {
    let raw: [u8; 16] = r
        .raw(16)?
        .try_into()
        .map_err(|_| Error::Range)?;
    Ok(DocID::new(raw))
}

/// Reads a byte written as an unsigned number.
fn byte(r: &mut Reader<'_>) -> Result<u8> {
    u8::try_from(r.uint()?).map_err(|_| Error::Range)
}

#[cfg(test)]
mod test {
    use super::*;

    use std::collections::BTreeSet;

    #[test]
    fn a_request_is_sent_only_under_a_protocol_that_has_it() {
        let ours = Hello::ours(DeviceID::new([1; 16]));
        let elder = Hello {
            protocol: (2, 2),
            ..ours.clone()
        };
        let agreed = ours.agree(&elder);
        assert_eq!(agreed, Some(2));
        let pair = Request::Pair {
            device: DeviceID::new([1; 16]),
            proof: Hash::of(b"proof"),
        };
        assert!(pair.since() > 2, "pairing came after 2");
        let feed = Request::Feed {
            since: 0,
            wait: false,
        };
        assert!(feed.since() <= 2);
        assert_eq!(
            ours.schema(&elder, Kind::Tree),
            Some(Tree::SCHEMA)
        );
    }

    #[test]
    fn an_address_parses_as_typed_and_as_written() {
        let at = |host: &str, port| Address {
            host: host.to_owned(),
            secure: true,
            port,
        };
        let parsed = [
            ("10.11.99.2", at("10.11.99.2", PORT)),
            ("studio.local:8000", at("studio.local", 8000)),
            ("https://10.11.99.2:7830", at("10.11.99.2", PORT)),
            (
                "https://studio.local:8000/",
                at("studio.local", 8000),
            ),
            ("[::1]:9000", at("::1", 9000)),
            (" [fe80::1] ", at("fe80::1", PORT)),
        ];
        parsed
            .into_iter()
            .for_each(|(text, address)| {
                assert_eq!(Address::parse(text).as_ref(), Some(&address));
                let written = address.to_string();
                assert_eq!(Address::parse(&written), Some(address), "{text}");
            });
        let refused = [
            "",
            "a:b",
            "::1",
            "host:99999",
            "a/b",
            "ftp://a",
            "[::1",
        ];
        refused
            .into_iter()
            .for_each(|text| assert_eq!(Address::parse(text), None, "{text}"));
        assert_eq!(at("10.11.99.2", PORT).shown(), "10.11.99.2");
        assert_eq!(at("::1", 9000).shown(), "[::1]:9000");
        assert_eq!(
            at("10.11.99.2", PORT).to_string(),
            "https://10.11.99.2:7830"
        );
        let plain = Address::parse("http://127.0.0.1:9").unwrap();
        assert!(!plain.secure, "in the clear only if typed so");
        assert_eq!(plain.to_string(), "http://127.0.0.1:9");
    }

    use crate::path::Selector;

    use crate::codec::open;
    use crate::codec::seal;
    use crate::geom::Point;
    use crate::geom::Sp;
    use crate::meta::Last;
    use crate::meta::Meta;
    use crate::session::Reply;
    use crate::version::Bump;
    use crate::version::Semver;
    use crate::version::Stamp;

    fn hello(protocol: (u16, u16), schemas: Vec<(Kind, u8)>) -> Hello {
        Hello {
            device: DeviceID::new([7; 16]),
            source: "https://example.org/source".into(),
            version: String::new(),
            tail: Some(300),
            protocol,
            schemas,
        }
    }

    #[test]
    fn both_sides_agree_on_the_newest_protocol_and_the_older_schema() {
        let device = hello((1, 3), vec![(Kind::Tree, 2), (Kind::Head, 1)]);
        let server = hello((2, 5), vec![(Kind::Tree, 1)]);
        assert_eq!(device.agree(&server), Some(3));
        assert_eq!(device.schema(&server, Kind::Tree), Some(1));
        assert_eq!(
            device.schema(&server, Kind::Head),
            None,
            "unknown there"
        );
        assert_eq!(device.agree(&hello((4, 5), Vec::new())), None);
    }

    #[test]
    fn a_hello_naming_kinds_this_build_does_not_know_still_reads() {
        let mut w = Writer::new();
        w.raw(&[7; 16]);
        [1, 2, 2]
            .into_iter()
            .for_each(|n| w.uint(n));
        [(Kind::Tree as u64, 2), (200, 1)]
            .into_iter()
            .for_each(|(kind, schema)| {
                w.uint(kind);
                w.uint(schema);
            });
        w.str("https://example.org/source");
        w.put(&Ext::default());
        let bytes = w.finish();
        let read = Reader::new(&bytes)
            .get::<Hello>()
            .unwrap();
        assert_eq!(read.schemas, vec![(Kind::Tree, 2)]);
    }

    #[test]
    fn a_feed_skips_items_and_reads_refusals_it_does_not_know() {
        let doc = DocID::new([3; 16]);
        let mut newer = Writer::new();
        newer.uint(9);
        newer.str("from a newer server");
        let mut known = Writer::new();
        known.put(&Item::Deleted(doc));
        let known = known.finish();
        let mut w = Writer::new();
        w.uint(4);
        w.uint(3);
        w.bytes(&known);
        w.bytes(&newer.finish());
        w.bytes(&known);
        w.uint(7);
        let feed: Response = Reader::new(&w.finish())
            .get()
            .unwrap();
        let items = vec![Item::Deleted(doc); 2];
        assert_eq!(feed, Response::Feed { items, next: 7 });
        let mut w = Writer::new();
        w.uint(5);
        w.uint(9);
        w.str("Busy.");
        let refused: Response = Reader::new(&w.finish())
            .get()
            .unwrap();
        assert_eq!(refused, Response::refused(Again::Later, "Busy."));
    }

    #[test]
    fn every_message_round_trips() {
        let doc = DocID::new([3; 16]);
        let (a, b) = (Hash::of(b"a"), Hash::of(b"b"));
        let card = Card {
            last: Some(Last {
                origin: Point::new(Sp(3), Sp(4)),
                page: Some(2),
                zoom: 150,
            }),
            ..Meta::new("Card".into(), Stamp(5)).card()
        };
        let mint = Mint {
            number: Semver::next(None, Bump::Minor),
            message: "first".into(),
            time: Stamp(6),
            print: None,
            head: a,
        };
        let messages = [
            Message::Request(Request::Hello(hello(
                (2, 4),
                vec![(Kind::Tree, 1)],
            ))),
            Message::Request(Request::Have(vec![a, b])),
            Message::Request(Request::Commit {
                base: Some(a),
                head: b,
                doc,
            }),
            Message::Request(Request::Commit {
                base: None,
                head: b,
                doc,
            }),
            Message::Request(Request::Feed {
                since: 41,
                wait: true,
            }),
            Message::Request(Request::Delete(doc)),
            Message::Request(Request::Card {
                fields: Card::TITLE | Card::LAST,
                card: card.clone(),
                doc,
            }),
            Message::Request(Request::Mint {
                mint: mint.clone(),
                doc,
            }),
            Message::Request(Request::Ask(Ask {
                session: doc,
                version: a,
                ticket: b,
                turn: GlyphID(4),
            })),
            Message::Request(Request::Job(a)),
            Message::Request(Request::Cancel(b)),
            Message::Response(Response::Job(JobState::Running)),
            Message::Response(Response::Job(JobState::Cancelled)),
            Message::Response(Response::Job(JobState::Done(Answer {
                reply: Reply {
                    blocks: Vec::new(),
                    source: "Yes.".into(),
                },
                label: "Fast".into(),
                context: b,
            }))),
            Message::Response(Response::Job(JobState::Failed("no".into()))),
            Message::Request(Request::Tiers { since: 20_000 }),
            Message::Request(Request::Search("outer measure".into())),
            Message::Response(Response::Hits(vec![Hit {
                marks: vec![(0, 5), (6, 13)],
                snippet: "outer measure, informally".into(),
                path: Path {
                    chain: vec![GlyphID(4), GlyphID(5)],
                    sel: Selector::Whole,
                    doc,
                },
            }])),
            Message::Response(Response::Tiers(vec![TierState {
                model: "claude-haiku-5-5".into(),
                tokens: 1_200_000,
                tier: Tier::Fast,
                up: false,
            }])),
            Message::Response(Response::Missing(vec![b])),
            Message::Response(Response::Ack { seq: 42 }),
            Message::Response(Response::Conflict { head: None }),
            Message::Response(Response::Feed {
                items: vec![
                    Item::Head { doc, head: a },
                    Item::Deleted(doc),
                    Item::Card { card, doc },
                    Item::Mints {
                        mints: vec![mint.clone(), mint],
                        doc,
                    },
                ],
                next: 43,
            }),
            Message::Request(Request::Pair {
                device: DeviceID::new([8; 16]),
                proof: a,
            }),
            Message::Response(Response::Grant {
                token: "token".into(),
                proof: b,
            }),
            Message::Response(Response::refused(Again::Later, "no")),
            Message::Response(Response::refused(Again::Never, "no")),
            Message::Response(Response::refused(Again::Allowed, "no")),
            Message::Response(Response::Hello(hello(
                (2, 4),
                vec![(Kind::Tree, 1)],
            ))),
        ];
        messages
            .iter()
            .for_each(|message| {
                let again = open::<Message>(&seal(message)).unwrap();
                assert_eq!(&again, message);
            });
        let hex = |message| -> String {
            seal(message)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        };
        let written: Vec<String> = messages.iter().map(hex).collect();
        let pinned: Vec<&str> = PINNED.lines().collect();
        assert_eq!(
            written, pinned,
            "what a peer of another build reads"
        );
        let kinds: BTreeSet<u8> = messages.iter().map(kind).collect();
        assert_eq!(
            kinds,
            (0..KINDS).collect(),
            "every kind is listed"
        );
    }

    /// Each message of the round trip, encoded, in hex, one per line. A line
    /// changes only with the protocol: a peer of another build reads these.
    const PINNED: &str = include_str!("../tests/messages.txt");

    /// How many kinds of message there are.
    const KINDS: u8 = 23;

    /// The kind of `message`, numbered over requests and then responses.
    /// Every kind is named, so a new one fails to compile here until it
    /// is numbered, and the round trip then fails until it is listed.
    fn kind(message: &Message) -> u8 {
        match message {
            Message::Request(request) => match request {
                Request::Commit { .. } => 2,
                Request::Tiers { .. } => 10,
                Request::Feed { .. } => 3,
                Request::Card { .. } => 5,
                Request::Mint { .. } => 6,
                Request::Pair { .. } => 12,
                Request::Search(_) => 11,
                Request::Delete(_) => 4,
                Request::Cancel(_) => 9,
                Request::Hello(_) => 0,
                Request::Have(_) => 1,
                Request::Ask(_) => 7,
                Request::Job(_) => 8,
            },
            Message::Response(response) => match response {
                Response::Conflict { .. } => 16,
                Response::Refused { .. } => 18,
                Response::Feed { .. } => 17,
                Response::Missing(_) => 14,
                Response::Ack { .. } => 15,
                Response::Tiers(_) => 20,
                Response::Hello(_) => 13,
                Response::Grant { .. } => 22,
                Response::Hits(_) => 21,
                Response::Job(_) => 19,
            },
        }
    }
}
