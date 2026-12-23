//! # Wire Module
//!
//! What the device and the server say to each other, each message one
//! sealed envelope. Every exchange starts with a hello in each direction:
//! the range of protocols each speaks, so neither ever sends what the other
//! cannot read.
//! Objects travel apart, on a raw route of their own. A device offers the
//! hashes of what it would send and is told which are missing; it commits a
//! document's head by compare-and-swap against the head it last saw, which
//! a retry gets the same answer to; and it reads the server's news, what
//! changed there, from after the item it read last. A document's card travels
//! apart from its heads, field by field, and its versions one at a time.
//! Every write is idempotent. A server is reached at an [`Address`].
//!
//! Every write of a [`Line`] says what it replaces, and is one of three: the
//! line is where it says, and moves; or it moved already, and that is all
//! there is to say; or it is elsewhere, and the answer says where.
//!
//! Every answer to a paired device names the last item of the news as it is
//! given. What a device believes of a server rests on the last such name it
//! was told: in its hello it says that name, and a server whose news holds
//! it holds all the device believes, for news is only ever added to. One
//! whose news does not is another server, or one put back to an earlier
//! state, and then the device believes nothing of it.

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
use crate::codec::bytes;
use crate::codec::record;
use crate::codec::tagged;
use crate::codec::whole;
use crate::hash::DeviceID;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::hash::NewsID;
use crate::meta::Card;
use crate::path::Path;
use crate::session::Answer;
use crate::session::Asked;
use crate::session::Tier;
use crate::version::Head;
use crate::version::Line;
use crate::version::Mint;

/* CONSTANTS */

/// The protocols this build speaks, oldest to newest. The newest is bumped
/// with each new request, response, item or refusal; a side sends one only
/// if the protocol both speak has it.
pub const PROTOCOL: (u16, u16) = (3, 8);
/// The states of a job, as they are written: one that left interactive
/// bubbles is another, which only a device that can show them is told.
const RUNNING: u64 = 0;
const DONE: u64 = 1;
const FAILED: u64 = 2;
const CANCELLED: u64 = 3;
const LEFT: u64 = 4;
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
/// The hello's tag for the last item of the news the device was told of.
const HEARD: u16 = 6;
/// An answer's tag for the last item of the server's news.
const LAST: u16 = 2;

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
    /// The server answering; and the last item of its news as it does, if
    /// there is any, and the device is paired with it.
    Response(Response, Option<NewsID>),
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
    /// What changed since a sequence, as before protocol 7; and a flag
    /// never used.
    Feed(u64, bool),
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
    /// Asks the agent a session's question: the cut in the version it was
    /// sent from carries the model parameters. Asked again, the answer is
    /// where its job is.
    Ask(Asked),
    /// Asks as [`Request::Ask`] does, from a device that shows interactive
    /// bubbles, and whose configuration they may be of. Protocol 8.
    Pose {
        /// The documents it has changes to that it could not send.
        behind: Vec<DocID>,
        /// The device.
        device: DeviceID,
        /// The question.
        ask: Asked,
    },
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
    /// What the job under a ticket is doing now. Protocol 5.
    Doing(Hash),
    /// What answers questions here, and what it has cost. Protocol 5.
    Agent,
    /// What changed since an item of the news, or all of it. Protocol 7.
    News(Option<NewsID>),
    /// Points `line` at version `to`, if it is at `from` (none for a new
    /// line) and `to` descends from it; or at nothing, which deletes it.
    /// Protocol 7.
    Move {
        /// The version the line is at.
        from: Option<Hash>,
        /// The version it is to be at.
        to: Option<Hash>,
        /// The line.
        line: Line,
    },
    /// The versions of `line` from one on, that one first, then the one it
    /// followed, and so on, as many as go in an answer; from its latest if
    /// none is given. Protocol 7.
    Versions {
        /// The version to tell from.
        from: Option<Hash>,
        /// The line.
        line: Line,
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
        items: Items,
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
    /// How far a job is, to show while it is waited for. Protocol 5.
    Doing {
        /// The step it is on, in a few words, such as "Comparing the two
        /// papers": empty if no such job runs.
        what: String,
        /// How many seconds ago the server took the question.
        secs: u64,
    },
    /// What answers questions, if anything does. Protocol 5.
    Agent(Option<AgentState>),
    /// What changed, and the last item of the news, to ask from next.
    /// Protocol 7.
    News {
        /// The last item, if there is any.
        last: Option<NewsID>,
        /// The changes, oldest first.
        items: Items,
    },
    /// Versions of a line, latest first, each following the next.
    /// Protocol 7.
    Versions(Vec<(Hash, Head)>),
}

/// How far what answers questions reaches on the server's computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// It runs commands as the server's own user, confined by nothing.
    Unconfined,
    /// It runs commands in a sandbox: it writes in the session's own folder
    /// alone, and reads neither the library's files nor the user's.
    Confined,
    /// It only answers: it runs nothing.
    Nothing,
}

/// One change in the news. The news frames each item with its length, and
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
        card: Box<Card>,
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
    /// `line`, not what a document holds, is at another version.
    Moved {
        /// The line.
        line: Line,
        /// The version it is at.
        to: Hash,
    },
    /// What a routine asked has its answer, for the tablet it runs for.
    Ran {
        /// The tablet.
        device: DeviceID,
        /// What it asked, which names no turn.
        ask: Asked,
    },
}

/// The changes the news carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Items {
    /// Those this build reads.
    pub items: Vec<Item>,
    /// How many more there are, of kinds this build knows, that it cannot
    /// read, as a newer one may write them. They are not written again.
    pub unread: usize,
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

/// What answers questions: the program, what it may do and what it costs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentState {
    /// What it may do, each in a few words, such as "searches the web".
    pub powers: Vec<String>,
    /// The tiers, fastest first.
    pub tiers: Vec<TierCost>,
    /// The program, as a person names it, such as "Claude Code 2.1.354".
    pub program: String,
    /// The day the prices were read, such as "2026-12-22".
    pub priced: String,
    /// The most tokens the tiers may cost in a day (UTC), all told, if
    /// there is a limit.
    pub daily: Option<u64>,
    /// How far it reaches on the server's computer.
    pub reach: Reach,
}

/// What a tier is, and what it has cost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TierCost {
    /// What a million tokens cost, read and written, in millionths of a
    /// dollar, if the server knows.
    pub price: Option<(u64, u64)>,
    /// Whether the server's key may use its model, if the server could ask.
    pub allowed: Option<bool>,
    /// Its model, as the API names it, such as "claude-sonnet-5-5".
    pub model: String,
    /// Its model, as a person names it, such as "Sonnet 5.5".
    pub name: String,
    /// What it cost this month (UTC).
    pub month: Spent,
    /// What it cost today (UTC).
    pub today: Spent,
    /// Which tier.
    pub tier: Tier,
    /// Whether its last answer came (or none was asked of it).
    pub up: bool,
}

/// What something cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    /// The tokens read and written.
    pub tokens: u64,
    /// What they cost, in millionths of a dollar, as far as the server
    /// knows the prices.
    pub micros: u64,
}

/// One side's introduction: who it is, the protocols it speaks, and where
/// its source is (the AGPL's offer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    /// The protocols it speaks, oldest to newest.
    pub protocol: (u16, u16),
    /// The version of the build saying it, if it says: empty if not.
    pub version: String,
    /// Where its source is.
    pub source: String,
    /// The last item of the server's news the device was told of, if any;
    /// and as the server answers, the same, if its news holds it.
    pub heard: Option<NewsID>,
    /// The last sequence of a server's feed, for devices that speak no
    /// protocol newer than 6.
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
    /// This build's hello, as `device`.
    pub fn ours(device: DeviceID) -> Hello {
        Hello {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            source: SOURCE.to_owned(),
            protocol: PROTOCOL,
            heard: None,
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
}

impl Object for Message {
    const KIND: Kind = Kind::Message;
    const SCHEMA: u8 = 1;
}

impl Encode for Message {
    fn encode(&self, w: &mut Writer) {
        let last = match self {
            Message::Request(request) => {
                w.uint(0);
                w.put(request);
                None
            },
            Message::Response(response, last) => {
                w.uint(1);
                w.put(response);
                last.map(|last| last.bytes().to_vec())
            },
        };
        w.put(&last.map_or_else(Ext::default, |last| {
            Ext::default().with(LAST, last)
        }));
    }
}

impl Decode for Message {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.uint()? {
            0 => {
                let request = r.get()?;
                r.ext()?;
                Message::Request(request)
            },
            1 => {
                let response = r.get()?;
                Message::Response(response, news(&r.get()?, LAST))
            },
            _ => return Err(Error::Range),
        })
    }
}

/// The item of the news `ext` names under `tag`, if it does.
fn news(ext: &Ext, tag: u16) -> Option<NewsID> {
    let bytes = ext.get(tag)?;
    Some(NewsID::new(bytes.try_into().ok()?))
}

tagged!(Request {
    0 => Hello(hello),
    1 => Have(hashes),
    2 => Commit { doc, base, head },
    3 => Feed(since, wait),
    4 => Delete(doc),
    5 => Card { doc, fields, card },
    6 => Mint { doc, mint },
    7 => Ask(asked),
    9 => Cancel(ticket),
    10 => Tiers { since },
    11 => Search(text),
    14 => Pair { device, proof },
    15 => Doing(ticket),
    16 => Agent,
    17 => News(after),
    18 => Move { line, from, to },
    19 => Versions { line, from },
    20 => Pose { device, ask, behind },
});

tagged!(Response {
    0 => Hello(hello),
    1 => Missing(hashes),
    2 => Ack { seq },
    3 => Conflict { head },
    4 => Feed { items, next },
    5 => Refused { again, why },
    6 => Job(state),
    7 => Tiers(tiers),
    8 => Hits(hits),
    11 => Grant { token, proof },
    12 => Doing { secs, what },
    13 => Agent(state),
    14 => News { items, last },
    15 => Versions(versions),
});

tagged!(Reach {
    0 => Nothing,
    1 => Confined,
    2 => Unconfined,
});

tagged!(Item {
    0 => Head { doc, head },
    1 => Deleted(doc),
    2 => Card { doc, card },
    3 => Mints { doc, mints },
    5 => Moved { line, to },
    6 => Ran { device, ask },
});

/// Each item is framed with its length, and one whose tag this build does
/// not know is passed over.
impl Encode for Items {
    fn encode(&self, w: &mut Writer) {
        let frames: Vec<Vec<u8>> = self
            .items
            .iter()
            .map(bytes)
            .collect();
        w.put(&frames);
    }
}

impl Decode for Items {
    /// Each item is framed, so one that does not read hides no other.
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let read = r.list(|r| Ok(Item::read(r.bytes()?)))?;
        Ok(Self {
            unread: read
                .iter()
                .filter(|item| item.is_err())
                .count(),
            items: read
                .into_iter()
                .flatten()
                .flatten()
                .collect(),
        })
    }
}

impl From<Vec<Item>> for Items {
    fn from(items: Vec<Item>) -> Self {
        Self { items, unread: 0 }
    }
}

impl Item {
    /// The item `bytes` hold, and nothing more; none if its tag is one this
    /// build does not know, whatever follows the tag.
    pub fn read(bytes: &[u8]) -> Result<Option<Item>> {
        match Reader::new(bytes).uint()? {
            0..=3 | 5 | 6 => whole(bytes).map(Some),
            _ => Ok(None),
        }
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
            | Request::Card { .. }
            | Request::Mint { .. }
            | Request::Search(_)
            | Request::Delete(_)
            | Request::Cancel(_)
            | Request::Hello(_)
            | Request::Have(_)
            | Request::Feed(..)
            | Request::Ask(_) => PROTOCOL.0,
            Request::Doing(_) | Request::Agent => 5,
            Request::Pair { .. } => 4,
            Request::Versions { .. }
            | Request::Move { .. }
            | Request::News(_) => 7,
            Request::Pose { .. } => 8,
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
            JobState::Done(answer) => {
                let bare = answer.applets.is_empty();
                w.uint(if bare { DONE } else { LEFT });
                w.put(&answer.reply);
                w.put(&answer.label);
                w.put(&answer.context);
                if !bare {
                    w.put(&answer.applets);
                }
            },
            JobState::Failed(why) => {
                w.uint(FAILED);
                w.put(why);
            },
            JobState::Cancelled => w.uint(CANCELLED),
            JobState::Running => w.uint(RUNNING),
        }
    }
}

impl Decode for JobState {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.uint()? {
            tag @ (DONE | LEFT) => JobState::Done(Answer {
                reply: r.get()?,
                label: r.get()?,
                context: r.get()?,
                applets: match tag {
                    LEFT => r.get()?,
                    _ => Vec::new(),
                },
            }),
            FAILED => JobState::Failed(r.get()?),
            CANCELLED => JobState::Cancelled,
            RUNNING => JobState::Running,
            _ => return Err(Error::Range),
        })
    }
}

record!(Hit {
    path,
    snippet,
    marks
});

record!(TierState {
    tier,
    model,
    tokens,
    up
});

record!(AgentState {
    program,
    reach,
    powers,
    tiers,
    daily,
    priced
} ext);

record!(TierCost {
    tier,
    model,
    name,
    allowed,
    price,
    today,
    month,
    up
} ext);

record!(Spent { tokens, micros });

impl Encode for Hello {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.device);
        w.put(&self.protocol);
        w.uint(0);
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
        let ext = match self.heard {
            Some(heard) => ext.with(HEARD, heard.bytes().to_vec()),
            None => ext,
        };
        w.put(&ext);
    }
}

impl Decode for Hello {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let device = r.get()?;
        let protocol = r.get()?;
        let count = r.count()?;
        (0..2 * count).try_for_each(|_| r.uint().map(drop))?;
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
            heard: news(&ext, HEARD),
            device,
            protocol,
            version,
            source,
            tail,
        })
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::collections::BTreeSet;

    use crate::applet::test::sample;

    #[test]
    fn a_request_is_sent_only_under_a_protocol_that_has_it() {
        let ours = Hello::ours(DeviceID::new([1; 16]));
        let elder = Hello {
            protocol: (3, 3),
            ..ours.clone()
        };
        let agreed = ours.agree(&elder);
        assert_eq!(agreed, Some(3));
        let pair = Request::Pair {
            device: DeviceID::new([1; 16]),
            proof: Hash::of(b"proof"),
        };
        assert!(pair.since() > 3, "pairing came after 3");
        assert!(Request::Feed(0, false).since() <= 3);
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

    use crate::glyph::GlyphID;
    use crate::path::Selector;

    use crate::codec::open;
    use crate::codec::seal;
    use crate::geom::Point;
    use crate::geom::Sp;
    use crate::meta::Last;
    use crate::meta::Meta;
    use crate::meta::Work;
    use crate::session::Reply;
    use crate::version::Bump;
    use crate::version::Semver;
    use crate::version::Stamp;

    fn hello(protocol: (u16, u16)) -> Hello {
        Hello {
            device: DeviceID::new([7; 16]),
            source: "https://example.org/source".into(),
            version: String::new(),
            heard: None,
            tail: Some(300),
            protocol,
        }
    }

    #[test]
    fn both_sides_agree_on_the_newest_protocol() {
        let device = hello((1, 3));
        assert_eq!(device.agree(&hello((2, 5))), Some(3));
        assert_eq!(device.agree(&hello((4, 5))), None);
    }

    #[test]
    fn a_hello_naming_schemas_as_protocol_3_does_still_reads() {
        let mut w = Writer::new();
        w.raw(&[7; 16]);
        [2, 3, 2, 1, 1, 200, 1]
            .into_iter()
            .for_each(|n| w.uint(n));
        w.str("https://example.org/source");
        w.put(&Ext::default());
        let bytes = w.finish();
        let read = Reader::new(&bytes).get::<Hello>();
        assert_eq!(read.unwrap().protocol, (2, 3));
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
        let items = vec![Item::Deleted(doc); 2].into();
        assert_eq!(feed, Response::Feed { items, next: 7 });
        let longer = [&known[..], b"a field of tomorrow"].concat();
        let mut w = Writer::new();
        w.put(&vec![longer, known]);
        let items: Items = Reader::new(&w.finish())
            .get()
            .unwrap();
        let read = vec![Item::Deleted(doc)];
        let expected = Items {
            items: read,
            unread: 1,
        };
        assert_eq!(
            items, expected,
            "one that does not read is counted"
        );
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
        let news = NewsID::new([6; 16]);
        let card = Card {
            last: Some(Last {
                origin: Point::new(Sp(3), Sp(4)),
                page: Some(2),
                zoom: 150,
            }),
            ..Meta::new("Card".into(), Stamp(5)).card()
        };
        let known = Card {
            work: Work {
                authors: vec!["Ann".into()],
                date: "1895".into(),
                ..Work::default()
            },
            ..card.clone()
        };
        let mint = Mint {
            number: Semver::next(None, Bump::Minor),
            message: "first".into(),
            time: Stamp(6),
            print: None,
            head: a,
        };
        let config = Line::Config(DeviceID::new([7; 16]));
        let version = Head {
            device: DeviceID::new([7; 16]),
            time: Stamp(1_766_448_000_000),
            parent: Some(a),
            tree: b,
            next: 0,
        };
        let messages = [
            Message::Request(Request::Hello(hello((2, 4)))),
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
            Message::Request(Request::Feed(41, false)),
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
            Message::Request(Request::Ask(Asked {
                doc,
                version: a,
                ticket: b,
                turn: GlyphID(4),
            })),
            Message::Request(Request::Cancel(b)),
            Message::Response(Response::Job(JobState::Running), None),
            Message::Response(Response::Job(JobState::Cancelled), None),
            Message::Response(
                Response::Job(JobState::Done(Answer {
                    applets: Vec::new(),
                    reply: Reply {
                        blocks: Vec::new(),
                        source: "Yes.".into(),
                    },
                    label: "Fast".into(),
                    context: b,
                })),
                None,
            ),
            Message::Response(
                Response::Job(JobState::Failed("no".into())),
                None,
            ),
            Message::Request(Request::Tiers { since: 20_000 }),
            Message::Request(Request::Search("outer measure".into())),
            Message::Response(
                Response::Hits(vec![Hit {
                    marks: vec![(0, 5), (6, 13)],
                    snippet: "outer measure, informally".into(),
                    path: Path {
                        chain: vec![GlyphID(4), GlyphID(5)],
                        sel: Selector::Whole,
                        doc,
                    },
                }]),
                None,
            ),
            Message::Response(
                Response::Tiers(vec![TierState {
                    model: "claude-haiku-5-5".into(),
                    tokens: 1_200_000,
                    tier: Tier::Fast,
                    up: false,
                }]),
                None,
            ),
            Message::Response(Response::Missing(vec![b]), None),
            Message::Response(Response::Ack { seq: 42 }, None),
            Message::Response(Response::Conflict { head: None }, None),
            Message::Response(
                Response::Feed {
                    items: Items::from(vec![
                        Item::Head { doc, head: a },
                        Item::Deleted(doc),
                        Item::Card {
                            card: Box::new(card),
                            doc,
                        },
                        Item::Mints {
                            mints: vec![mint.clone(), mint],
                            doc,
                        },
                    ]),
                    next: 43,
                },
                None,
            ),
            Message::Request(Request::Pair {
                device: DeviceID::new([8; 16]),
                proof: a,
            }),
            Message::Response(
                Response::Grant {
                    token: "token".into(),
                    proof: b,
                },
                None,
            ),
            Message::Request(Request::Doing(b)),
            Message::Request(Request::Agent),
            Message::Response(
                Response::Doing {
                    what: "Reading On Rivers".into(),
                    secs: 370,
                },
                None,
            ),
            Message::Response(Response::Agent(None), None),
            Message::Response(
                Response::Agent(Some(AgentState {
                    tiers: vec![TierCost {
                        price: Some((2_000_000, 10_000_000)),
                        model: "claude-sonnet-5-5".into(),
                        name: "Sonnet 5.5".into(),
                        today: Spent {
                            micros: 12_500,
                            tokens: 4_000,
                        },
                        month: Spent::default(),
                        tier: Tier::Balanced,
                        allowed: Some(true),
                        up: true,
                    }],
                    powers: vec!["searches the web".into()],
                    program: "Claude Code 2.1.354".into(),
                    priced: "2026-12-22".into(),
                    reach: Reach::Confined,
                    daily: Some(400_000),
                })),
                None,
            ),
            Message::Response(Response::refused(Again::Later, "no"), None),
            Message::Response(Response::refused(Again::Never, "no"), None),
            Message::Response(Response::refused(Again::Allowed, "no"), None),
            Message::Response(Response::Hello(hello((2, 4))), None),
            Message::Request(Request::Card {
                card: known,
                fields: Card::WORK,
                doc,
            }),
            Message::Request(Request::Hello(Hello {
                heard: Some(news),
                ..hello((3, 7))
            })),
            Message::Request(Request::News(None)),
            Message::Request(Request::News(Some(news))),
            Message::Response(
                Response::News {
                    items: vec![Item::Deleted(doc)].into(),
                    last: Some(news),
                },
                Some(news),
            ),
            Message::Response(Response::Ack { seq: 42 }, Some(news)),
            Message::Request(Request::Move {
                line: Line::Content(doc),
                from: Some(a),
                to: None,
            }),
            Message::Request(Request::Move {
                line: config,
                to: Some(b),
                from: None,
            }),
            Message::Request(Request::Versions {
                line: config,
                from: None,
            }),
            Message::Response(
                Response::Versions(vec![(b, version)]),
                Some(news),
            ),
            Message::Response(
                Response::News {
                    items: vec![Item::Moved {
                        line: config,
                        to: b,
                    }]
                    .into(),
                    last: Some(news),
                },
                Some(news),
            ),
            Message::Request(Request::Pose {
                device: DeviceID::new([7; 16]),
                behind: vec![doc],
                ask: Asked {
                    turn: GlyphID(4),
                    version: a,
                    ticket: b,
                    doc,
                },
            }),
            Message::Response(
                Response::Job(JobState::Done(Answer {
                    applets: vec![sample()],
                    reply: Reply {
                        blocks: Vec::new(),
                        source: "Yes.".into(),
                    },
                    label: "Fast".into(),
                    context: b,
                })),
                Some(news),
            ),
            Message::Response(
                Response::News {
                    items: vec![Item::Ran {
                        device: DeviceID::new([7; 16]),
                        ask: Asked {
                            turn: GlyphID::ROOT,
                            version: a,
                            ticket: b,
                            doc,
                        },
                    }]
                    .into(),
                    last: Some(news),
                },
                Some(news),
            ),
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
    const KINDS: u8 = 32;

    /// The kind of `message`, numbered over requests and then responses.
    /// Every kind is named, so a new one fails to compile here until it
    /// is numbered, and the round trip then fails until it is listed.
    fn kind(message: &Message) -> u8 {
        match message {
            Message::Request(request) => match request {
                Request::Versions { .. } => 29,
                Request::Commit { .. } => 2,
                Request::Tiers { .. } => 10,
                Request::Feed(..) => 3,
                Request::Card { .. } => 5,
                Request::Mint { .. } => 6,
                Request::Pair { .. } => 12,
                Request::Move { .. } => 28,
                Request::Search(_) => 11,
                Request::Delete(_) => 4,
                Request::Cancel(_) => 9,
                Request::Hello(_) => 0,
                Request::Have(_) => 1,
                Request::Doing(_) => 22,
                Request::News(_) => 26,
                Request::Agent => 23,
                Request::Ask(_) => 7,
                Request::Pose { .. } => 31,
            },
            Message::Response(response, _) => match response {
                Response::Conflict { .. } => 16,
                Response::Refused { .. } => 18,
                Response::Versions(_) => 30,
                Response::Feed { .. } => 17,
                Response::Missing(_) => 14,
                Response::Ack { .. } => 15,
                Response::Tiers(_) => 20,
                Response::Hello(_) => 13,
                Response::Grant { .. } => 8,
                Response::Doing { .. } => 24,
                Response::News { .. } => 27,
                Response::Agent(_) => 25,
                Response::Hits(_) => 21,
                Response::Job(_) => 19,
            },
        }
    }
}
