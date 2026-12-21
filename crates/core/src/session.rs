//! # Session Module
//!
//! A conversation with the agent, as a document: a column of turns. A turn
//! is the user's, written like a page, or the agent's reply. The user's
//! turn is open while it is being written; a cutoff drawn across it cuts
//! it, keeping what is above the line as the question, with the model
//! parameters to ask with; sending it makes it pending, under a ticket and
//! naming the version it was sent from; the answer seals it, with the
//! context the agent saw, and is added below as a reply turn holding the
//! reply's rich text. What each stage of a turn may hold, which moves
//! between stages there are, and the edits that make them, are decided
//! here; a document enforces them.

use std::fmt;
use std::sync::Arc;

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Ext;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::edit::Edit;
use crate::geom::Place;
use crate::geom::Point;
use crate::geom::Sp;
use crate::glyph::Body;
use crate::glyph::Doc;
use crate::glyph::GlyphID;
use crate::glyph::Tree;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::path::Extractor;
use crate::richtext::Block;
use crate::richtext::blocks_from;
use crate::richtext::blocks_to;

/* CONSTANTS */

/// What reads a reply's text, for highlights on it: its plain text, as
/// [`Reply::plain`] has it.
pub const PLAIN: Extractor = Extractor {
    version: 1,
    engine: 2,
};

/* ENUMERATIONS */

/// A turn of a session: the user's question, at a stage of its life, or
/// the agent's reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    /// The agent's reply.
    Reply {
        /// What its grey line says: the tier and the effort asked with,
        /// and anything the server left out of the context.
        label: String,
    },
    /// The user's question.
    Ask(Stage),
}

/// Where a question is in its life.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Answered.
    Answered {
        /// The context the agent saw.
        context: Hash,
        /// Its cutoff.
        cut: Cut,
    },
    /// Sent, and waiting for its answer.
    Pending {
        /// The version it was sent from, which the agent reads.
        version: Hash,
        /// What the answer will come under.
        ticket: Hash,
        /// Its cutoff.
        cut: Cut,
    },
    /// Cut, ready to send.
    Cut(Cut),
    /// Being written.
    Open,
}

/// The model tier to ask: the server configures the model behind each.
/// The default is the one between.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tier {
    /// The strongest.
    Strongest,
    /// Between the two.
    #[default]
    Balanced,
    /// The fastest.
    Fast,
}

/// How hard the model thinks. The default is some.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Effort {
    /// Some.
    #[default]
    Medium,
    /// Most.
    High,
    /// Least.
    Low,
}

/* API STRUCTURES */

/// A session's root: its turns are `width` wide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    /// The width of its turns.
    pub width: Sp,
}

/// A cutoff: the line drawn across a turn, in its space, and the model
/// parameters it asks with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    /// The line, left to right.
    pub line: Vec<Point>,
    /// The parameters.
    pub params: Params,
}

/// The model parameters a question asks with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Params {
    /// How hard the model thinks.
    pub effort: Effort,
    /// The model tier.
    pub tier: Tier,
}

/// A question awaiting its answer: the turn of session `doc` that asks it,
/// sent from version `version`, under `ticket`. As a line, it is the four
/// in that order (session, turn, ticket, version), apart by spaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Asked {
    /// What the answer comes under.
    pub ticket: Hash,
    /// The version it was sent from.
    pub version: Hash,
    /// The turn.
    pub turn: GlyphID,
    /// The session.
    pub doc: DocID,
}

/// What the agent answered to a question: its reply, the grey line to put
/// under it, and the hash of the context it saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The reply.
    pub reply: Reply,
    /// The grey line.
    pub label: String,
    /// The context.
    pub context: Hash,
}

/// The agent's reply: its rich text, and the Markdown it was made from,
/// replayed as context in later turns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// The rich text.
    pub blocks: Vec<Block>,
    /// The Markdown.
    pub source: String,
}

/* IMPLEMENTATIONS */

impl Reply {
    /// The reply's plain text, which highlights on it count characters of:
    /// its blocks' plain text in order.
    pub fn plain(&self) -> String {
        self.blocks
            .iter()
            .map(Block::plain)
            .collect()
    }
}

impl Asked {
    /// The question `line` names, as [`Asked`] writes it.
    pub fn parse(line: &str) -> Option<Self> {
        let mut words = line.split(' ');
        let doc = DocID::parse(words.next()?)?;
        let turn = GlyphID(words.next()?.parse().ok()?);
        let ticket = Hash::parse(words.next()?)?;
        let version = Hash::parse(words.next()?)?;
        Some(Asked {
            version,
            ticket,
            turn,
            doc,
        })
    }
}

impl fmt::Display for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Asked { doc, turn, .. } = self;
        write!(
            f,
            "{doc} {} {} {}",
            turn.0, self.ticket, self.version
        )
    }
}

impl Stage {
    /// Its cutoff, if it has one: if it is cut, pending or answered.
    pub fn cut(&self) -> Option<&Cut> {
        match self {
            Stage::Pending { cut, .. } | Stage::Answered { cut, .. } => {
                Some(cut)
            },
            Stage::Cut(cut) => Some(cut),
            Stage::Open => None,
        }
    }
}

impl Turn {
    /// A new question, being written.
    pub fn open() -> Turn {
        Turn::Ask(Stage::Open)
    }

    /// Whether it may take `kid` at index `at`: what it holds, while it
    /// may still change, placed at `place`. A reply takes highlights at any
    /// time; a question takes ink and portals only while it is written or
    /// cut, and once cut none lying wholly below its cut, which its question
    /// would not ask.
    pub fn accepts(&self, at: usize, kid: &Body, place: Place) -> bool {
        let under = match self {
            Turn::Ask(Stage::Cut(cut)) => {
                let corners = corners(kid, place);
                let below = |point: &Point| below(&cut.line, *point);
                !corners.is_empty() && corners.iter().all(below)
            },
            Turn::Ask(_) | Turn::Reply { .. } => false,
        };
        !self.frozen() && !under && self.holds(at, kid)
    }

    /// Whether it may hold `kid` at index `at`, at any stage: a reply holds
    /// its reply first and highlights after it; a question holds ink and
    /// portals.
    pub fn holds(&self, at: usize, kid: &Body) -> bool {
        match (self, kid) {
            (Turn::Reply { .. }, Body::Highlight(_)) => at > 0,
            (Turn::Reply { .. }, Body::Reply(_)) => at == 0,
            (Turn::Ask(_), Body::Stroke(_) | Body::Portal(_)) => true,
            _ => false,
        }
    }

    /// Whether what it holds is frozen: a question sent or answered, the
    /// record of what the agent saw.
    pub fn frozen(&self) -> bool {
        matches!(
            self,
            Turn::Ask(Stage::Pending { .. } | Stage::Answered { .. })
        )
    }

    /// Whether another turn may follow it: a reply, or a question answered.
    pub fn closed(&self) -> bool {
        matches!(
            self,
            Turn::Reply { .. } | Turn::Ask(Stage::Answered { .. })
        )
    }

    /// Whether it may become `to`: a question is cut, recut or uncut, sent,
    /// taken back, and answered; a reply never changes.
    pub fn moves(&self, to: &Turn) -> bool {
        let (Turn::Ask(from), Turn::Ask(to)) = (self, to) else {
            return false;
        };
        matches!(
            (from, to),
            (Stage::Open, Stage::Cut(_))
                | (
                    Stage::Cut(_),
                    Stage::Open | Stage::Cut(_) | Stage::Pending { .. }
                )
                | (
                    Stage::Pending { .. },
                    Stage::Cut(_) | Stage::Answered { .. }
                )
        )
    }
}

impl Tier {
    /// Every tier, fastest first.
    pub const ALL: [Tier; 3] = [Tier::Fast, Tier::Balanced, Tier::Strongest];

    /// Its name, as the cutoff and the grey line show it.
    pub fn name(self) -> &'static str {
        match self {
            Tier::Strongest => "strongest",
            Tier::Balanced => "balanced",
            Tier::Fast => "fast",
        }
    }

    /// Its number, as the format writes it.
    pub fn byte(self) -> u64 {
        match self {
            Tier::Strongest => 2,
            Tier::Balanced => 1,
            Tier::Fast => 0,
        }
    }
}

impl Effort {
    /// Every effort, least first.
    pub const ALL: [Effort; 3] = [Effort::Low, Effort::Medium, Effort::High];

    /// Its name, as the cutoff, the grey line and the model's API name it.
    pub fn name(self) -> &'static str {
        match self {
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Low => "low",
        }
    }

    pub(crate) fn byte(self) -> u64 {
        match self {
            Effort::Medium => 1,
            Effort::High => 2,
            Effort::Low => 0,
        }
    }
}

impl Params {
    /// The grey line under a reply asked with these, such as "balanced ·
    /// medium".
    pub fn label(self) -> String {
        format!("{} · {}", self.tier.name(), self.effort.name())
    }
}

/// The edit that cuts turn `turn` of `doc` along `line`, in the turn's
/// space, to ask with `params`: it removes every glyph lying wholly below
/// the line and sets the turn cut, replacing any cut it had. Nothing unless
/// the turn is a question still being written or cut, and the line has two
/// points.
pub fn cutoff(
    doc: &Doc,
    turn: GlyphID,
    line: &[Point],
    params: Params,
) -> Option<Edit> {
    let open = matches!(
        doc.turn(turn),
        Some(Turn::Ask(Stage::Open | Stage::Cut(_)))
    );
    if !open || line.len() < 2 {
        return None;
    }
    let cut = Cut {
        line: line.to_vec(),
        params,
    };
    let removed = doc
        .kids(turn)
        .iter()
        .filter(|kid| beneath(doc, **kid, line))
        .map(|id| Edit::Remove { id: *id });
    let set = set(turn, Turn::Ask(Stage::Cut(cut)));
    Some(Edit::Batch(removed.chain([set]).collect()))
}

/// The ticket an answer to turn `turn` of session `session` comes under,
/// asked from version `version` with the record `seq` that sent it, so a
/// question sent again after a cancel never reuses a ticket.
pub fn ticket(session: DocID, version: &Hash, turn: GlyphID, seq: u64) -> Hash {
    let mut w = Writer::new();
    w.raw(session.bytes());
    w.hash(version);
    w.uint(turn.0);
    w.uint(seq);
    Hash::of(&w.finish())
}

/// A new session, its turns `width` wide: one turn, open to writing.
pub fn new(width: Sp) -> Doc {
    let mut doc = Doc::new(Body::Session(Session { width }));
    let turn = Body::Turn(Box::new(Turn::open()));
    let first = Edit::Insert {
        tree: Tree::leaf(GlyphID(1), turn),
        parent: GlyphID::ROOT,
        at: 0,
    };
    doc.apply(&first)
        .expect("a new session takes its first turn");
    doc
}

/// The last turn of session `doc`, and what it is.
pub fn last(doc: &Doc) -> Option<(GlyphID, &Turn)> {
    let id = *doc.kids(GlyphID::ROOT).last()?;
    Some((id, doc.turn(id)?))
}

/// The parameters the last turn of `doc` was cut or sent with, if it is
/// cut or sent and not yet answered.
pub fn asking(doc: &Doc) -> Option<Params> {
    match last(doc)?.1 {
        Turn::Ask(Stage::Cut(cut) | Stage::Pending { cut, .. }) => {
            Some(cut.params)
        },
        Turn::Ask(Stage::Open | Stage::Answered { .. }) => None,
        Turn::Reply { .. } => None,
    }
}

/// The edit that cuts the last turn of `doc`, being written, a little under
/// its lowest writing (a fiftieth of its width), to ask with `params`, as
/// sending a question no cutoff was drawn across does: it asks all of it.
/// Nothing unless the last turn is open and holds writing.
pub fn close(doc: &Doc, params: Params) -> Option<Edit> {
    let (turn, Turn::Ask(Stage::Open)) = last(doc)? else {
        return None;
    };
    let line = closing(doc, turn)?;
    cutoff(doc, turn, &line, params)
}

/// The edit that opens the last turn of `doc` to writing again if it is
/// cut as [`close`] cut it, as when a question so cut could not be sent;
/// nothing otherwise.
pub fn reopen(doc: &Doc) -> Option<Edit> {
    let (turn, Turn::Ask(Stage::Cut(cut))) = last(doc)? else {
        return None;
    };
    let closed = closing(doc, turn)? == cut.line[..];
    closed.then(|| set(turn, Turn::Ask(Stage::Open)))
}

/// The line [`close`] cuts turn `turn` of `doc` with: across the session,
/// a fiftieth of its width under the turn's lowest writing; nothing if the
/// turn holds no writing.
fn closing(doc: &Doc, turn: GlyphID) -> Option<[Point; 2]> {
    let Some(Body::Session(Session { width })) = doc.body(GlyphID::ROOT) else {
        return None;
    };
    let lowest = doc
        .kids(turn)
        .iter()
        .flat_map(|kid| points(doc, *kid))
        .map(|point| point.y)
        .max()?;
    let under = lowest + Sp(width.0 / 50);
    Some([
        Point::new(Sp(0), under),
        Point::new(*width, under),
    ])
}

/// The edit that has the last turn of `doc`, cut, ask with `params`
/// instead, as chosen since its cut was drawn; nothing unless it is cut
/// with other parameters. A question is sent with its cut's parameters,
/// which the version it is sent from must hold: retune it first.
pub fn retune(doc: &Doc, params: Params) -> Option<Edit> {
    let (turn, Turn::Ask(Stage::Cut(cut))) = last(doc)? else {
        return None;
    };
    let cut = Cut {
        line: cut.line.clone(),
        params,
    };
    let changed = Turn::Ask(Stage::Cut(cut));
    (doc.turn(turn) != Some(&changed)).then(|| set(turn, changed))
}

/// The question the last turn of session `doc`, whose id is `session`,
/// asks above its cutoff, with its cut's parameters, sent from version
/// `version` by journal record `seq`: the question, and the edit making
/// its turn wait for the answer. Nothing unless the last turn is cut.
pub fn send(
    doc: &Doc,
    session: DocID,
    version: Hash,
    seq: u64,
) -> Option<(Asked, Edit)> {
    let (turn, Turn::Ask(Stage::Cut(cut))) = last(doc)? else {
        return None;
    };
    let ticket = ticket(session, &version, turn, seq);
    let pending = Stage::Pending {
        cut: cut.clone(),
        version,
        ticket,
    };
    let asked = Asked {
        doc: session,
        version,
        ticket,
        turn,
    };
    Some((asked, set(turn, Turn::Ask(pending))))
}

/// The question the last turn of `doc` waits on, taken back: its ticket,
/// and the edit returning the turn to its cutoff, or, if it was sent with
/// none, to being written.
pub fn withdraw(doc: &Doc) -> Option<(Hash, Edit)> {
    let (turn, Turn::Ask(Stage::Pending { ticket, .. })) = last(doc)? else {
        return None;
    };
    Some((*ticket, cancel(doc, turn)?))
}

/// What ends question `asked` of `doc` once its job ended with `answer`,
/// or with none, as when it failed or was taken back: the answer placed
/// under it; or the turn returned to its cutoff, or to being written if it
/// was sent with none, unless it waits on another ticket by then.
pub fn settle(
    doc: &Doc,
    asked: &Asked,
    answer: Option<Answer>,
) -> Option<Edit> {
    let now = doc
        .turn(asked.turn)
        .and_then(|turn| self::asked(asked.doc, asked.turn, turn));
    let waits = now.is_some_and(|now| now.ticket == asked.ticket);
    match answer {
        Some(answer) => self::answer(doc, &asked.ticket, answer),
        None if waits => cancel(doc, asked.turn),
        None => None,
    }
}

/// The question turn `id` of session `session`, which is `turn`, waits
/// on, if it is pending.
pub fn asked(session: DocID, id: GlyphID, turn: &Turn) -> Option<Asked> {
    let Turn::Ask(Stage::Pending {
        version, ticket, ..
    }) = turn
    else {
        return None;
    };
    Some(Asked {
        version: *version,
        ticket: *ticket,
        doc: session,
        turn: id,
    })
}

/// The edit that takes turn `turn` of `doc` back from the agent: cut as it
/// was, if a cutoff was drawn across it, or else, as [`close`] cut it to
/// send it, open to writing again; nothing unless it is pending.
fn cancel(doc: &Doc, turn: GlyphID) -> Option<Edit> {
    let Some(Turn::Ask(Stage::Pending { cut, .. })) = doc.turn(turn) else {
        return None;
    };
    let back = set(turn, Turn::Ask(Stage::Cut(cut.clone())));
    let closed = closing(doc, turn).is_some_and(|line| cut.line == line);
    Some(match closed {
        true => Edit::Batch(vec![back, set(turn, Turn::Ask(Stage::Open))]),
        false => back,
    })
}

/// The edit that puts `answer`, which came under `ticket`, into `doc`: it
/// seals the pending turn with the context the agent saw, adds the reply
/// below it as a turn of its own, and a new open turn below that. Nothing
/// unless a turn is pending under that ticket.
pub fn answer(doc: &Doc, ticket: &Hash, answer: Answer) -> Option<Edit> {
    let turns = doc.kids(GlyphID::ROOT);
    let (at, asked, cut) = turns
        .iter()
        .enumerate()
        .find_map(|(at, id)| match doc.turn(*id) {
            Some(Turn::Ask(Stage::Pending { ticket: t, cut, .. }))
                if t == ticket =>
            {
                Some((at, *id, cut.clone()))
            },
            _ => None,
        })?;
    let Answer {
        context,
        reply,
        label,
    } = answer;
    let next = doc.next();
    let reply = Tree {
        kids: vec![Tree::leaf(
            GlyphID(next + 1),
            Body::Reply(Arc::new(reply)),
        )],
        ..Tree::leaf(
            GlyphID(next),
            Body::Turn(Box::new(Turn::Reply { label })),
        )
    };
    let open = Tree::leaf(
        GlyphID(next + 2),
        Body::Turn(Box::new(Turn::open())),
    );
    let place = |tree, n| Edit::Insert {
        parent: GlyphID::ROOT,
        at: (at + n) as u32,
        tree,
    };
    Some(Edit::Batch(vec![
        set(asked, Turn::Ask(Stage::Answered { context, cut })),
        place(reply, 1),
        place(open, 2),
    ]))
}

impl Encode for Session {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.width);
    }
}

impl Decode for Session {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Session { width: r.get()? })
    }
}

impl Encode for Turn {
    fn encode(&self, w: &mut Writer) {
        match self {
            Turn::Ask(stage) => {
                w.uint(0);
                stage_to(w, stage);
            },
            Turn::Reply { label } => {
                w.uint(1);
                w.str(label);
                w.uint(3);
                w.bool(false);
                w.bool(false);
            },
        }
    }
}

impl Decode for Turn {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let label = match r.uint()? {
            1 => Some(r.str()?),
            0 => None,
            _ => return Err(Error::Range),
        };
        let stage = match r.uint()? {
            0 => Some(Stage::Open),
            1 => Some(Stage::Cut(r.get()?)),
            2 => {
                r.hash()?;
                Some(Stage::Cut(r.get()?))
            },
            4 => Some(Stage::Pending {
                ticket: r.hash()?,
                version: r.hash()?,
                cut: r.get()?,
            }),
            3 => sealed(r)?,
            _ => return Err(Error::Range),
        };
        match (label, stage) {
            (None, Some(stage)) => Ok(Turn::Ask(stage)),
            (Some(label), None) => Ok(Turn::Reply { label }),
            _ => Err(Error::Range),
        }
    }
}

impl Encode for Cut {
    fn encode(&self, w: &mut Writer) {
        w.uint(self.line.len() as u64);
        self.line
            .iter()
            .for_each(|point| w.put(point));
        w.put(&self.params.tier);
        w.put(&self.params.effort);
        w.put(&Ext::default());
    }
}

impl Decode for Cut {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let count = r.count()?;
        let line = (0..count)
            .map(|_| r.get::<Point>())
            .collect::<Result<Vec<Point>>>()?;
        if line.len() < 2 {
            return Err(Error::Range);
        }
        let tier = r.get()?;
        let effort = r.get()?;
        r.get::<Ext>()?;
        let params = Params { effort, tier };
        Ok(Cut { line, params })
    }
}

impl Encode for Tier {
    fn encode(&self, w: &mut Writer) {
        w.uint(self.byte());
    }
}

impl Decode for Tier {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let byte = r.uint()?;
        Tier::ALL
            .into_iter()
            .find(|tier| tier.byte() == byte)
            .ok_or(Error::Range)
    }
}

impl Encode for Effort {
    fn encode(&self, w: &mut Writer) {
        w.uint(self.byte());
    }
}

impl Decode for Effort {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let byte = r.uint()?;
        Effort::ALL
            .into_iter()
            .find(|effort| effort.byte() == byte)
            .ok_or(Error::Range)
    }
}

impl Encode for Answer {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.reply);
        w.str(&self.label);
        w.hash(&self.context);
    }
}

impl Decode for Answer {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Answer {
            reply: r.get()?,
            label: r.str()?,
            context: r.hash()?,
        })
    }
}

impl Encode for Reply {
    fn encode(&self, w: &mut Writer) {
        blocks_to(w, &self.blocks);
        w.str(&self.source);
    }
}

impl Decode for Reply {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Reply {
            blocks: blocks_from(r)?,
            source: r.str()?,
        })
    }
}

/// The edit that makes turn `id` `turn`.
fn set(id: GlyphID, turn: Turn) -> Edit {
    Edit::Set {
        body: Body::Turn(Box::new(turn)),
        id,
    }
}

/// Writes `stage`: its number, then what it carries; an answered question
/// as the sealed state, its context and cut both there.
fn stage_to(w: &mut Writer, stage: &Stage) {
    match stage {
        Stage::Answered { context, cut } => {
            w.uint(3);
            w.bool(true);
            w.hash(context);
            w.bool(true);
            w.put(cut);
        },
        Stage::Pending {
            version,
            ticket,
            cut,
        } => {
            w.uint(4);
            w.hash(ticket);
            w.hash(version);
            w.put(cut);
        },
        Stage::Cut(cut) => {
            w.uint(1);
            w.put(cut);
        },
        Stage::Open => w.uint(0),
    }
}

/// Reads the sealed state: a question answered, its context and cut both
/// there, or nothing, as a reply has.
fn sealed(r: &mut Reader<'_>) -> Result<Option<Stage>> {
    let context = if r.bool()? { Some(r.hash()?) } else { None };
    let cut = if r.bool()? { Some(r.get()?) } else { None };
    match (context, cut) {
        (Some(context), Some(cut)) => {
            Ok(Some(Stage::Answered { context, cut }))
        },
        (None, None) => Ok(None),
        _ => Err(Error::Range),
    }
}

/// Whether glyph `id` of `doc` lies wholly below `line`: all its
/// `points`.
pub fn beneath(doc: &Doc, id: GlyphID, line: &[Point]) -> bool {
    let points = points(doc, id);
    !points.is_empty()
        && points
            .iter()
            .all(|point| below(line, *point))
}

/// The points that place glyph `id` of `doc` in its parent's space: every
/// spot of a stroke, every corner of a portal's frame where it is placed;
/// none for anything else.
pub fn points(doc: &Doc, id: GlyphID) -> Vec<Point> {
    let place = doc
        .place(id)
        .unwrap_or(Place::IDENTITY);
    doc.body(id)
        .map(|body| corners(body, place))
        .unwrap_or_default()
}

/// The points that bound `body` placed at `place`: a stroke's spots, or a
/// portal's frame's corners; none for anything else.
pub fn corners(body: &Body, place: Place) -> Vec<Point> {
    match body {
        Body::Stroke(stroke) => stroke
            .spots()
            .map(|spot| spot.at)
            .collect(),
        Body::Portal(portal) => portal
            .frame()
            .map(|frame| {
                let (min, max) = (frame.min, frame.max);
                [
                    min,
                    Point::new(max.x, min.y),
                    max,
                    Point::new(min.x, max.y),
                ]
                .map(|corner| place.apply(corner))
                .to_vec()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Whether `point` is strictly below `line`: below every segment of it
/// over its x, the ends extended level to either side. Exact, in integers.
fn below(line: &[Point], point: Point) -> bool {
    let xs = line.iter().map(|p| p.x.0);
    let (left, right) = (xs.clone().min(), xs.max());
    let (Some(left), Some(right)) = (left, right) else {
        return false;
    };
    let level = |x: i64| {
        line.iter()
            .filter(|p| p.x.0 == x)
            .map(|p| p.y.0)
            .max()
    };
    let x = point.x.0;
    let end = match (x < left, x > right) {
        (true, _) => level(left),
        (_, true) => level(right),
        _ => None,
    };
    if let Some(y) = end {
        return point.y.0 > y;
    }
    line.windows(2)
        .all(|pair| under(pair[0], pair[1], point))
}

/// Whether `point` is strictly below the segment from `a` to `b`, or the
/// segment is not over its x.
fn under(a: Point, b: Point, point: Point) -> bool {
    let (x, y) = (i128::from(point.x.0), i128::from(point.y.0));
    let (x0, y0, x1, y1) = (
        i128::from(a.x.0),
        i128::from(a.y.0),
        i128::from(b.x.0),
        i128::from(b.y.0),
    );
    if x < x0.min(x1) || x > x0.max(x1) {
        return true;
    }
    if x0 == x1 {
        return y > y0.max(y1);
    }
    let (dx, dy) = (x1 - x0, y1 - y0);
    let cross = (y - y0) * dx - dy * (x - x0);
    match dx > 0 {
        true => cross > 0,
        false => cross < 0,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::geom::Rect;
    use crate::glyph::Highlight;
    use crate::path::Quote;
    use crate::path::Span;

    use crate::glyph::Brush;
    use crate::glyph::Paint;
    use crate::glyph::Spot;
    use crate::glyph::Stroke;
    use crate::richtext::Inline;

    fn cut() -> Cut {
        Cut {
            line: vec![
                Point::new(Sp(0), Sp(9)),
                Point::new(Sp(90), Sp(12)),
            ],
            params: Params {
                effort: Effort::High,
                tier: Tier::Balanced,
            },
        }
    }

    fn ink() -> Body {
        let spots = [(0, 0), (40, 30)].map(|(x, y)| Spot {
            at: Point::new(Sp(x), Sp(y)),
            pressure: 100,
        });
        let brush = Brush {
            version: 1,
            min: Sp(10),
            max: Sp(30),
        };
        let paint = Paint { tone: 0, color: 0 };
        Body::Stroke(Stroke::new(brush, paint, &spots).unwrap())
    }

    #[test]
    fn a_session_keeps_its_rules_whatever_edits_it_is_sent() {
        let width = Sp(1_000_000);
        let mut doc = Doc::new(Body::Session(Session { width }));
        let ask = |stage| Body::Turn(Box::new(Turn::Ask(stage)));
        let insert = |parent, id, body, at| Edit::Insert {
            tree: Tree::leaf(GlyphID(id), body),
            parent,
            at,
        };
        let set = |body| Edit::Set {
            id: GlyphID(1),
            body,
        };
        let refused = |doc: &mut Doc, edit: &Edit| doc.apply(edit).is_err();
        doc.apply(&insert(GlyphID::ROOT, 1, ask(Stage::Open), 0))
            .unwrap();
        assert!(
            refused(&mut doc, &insert(GlyphID::ROOT, 2, ink(), 1)),
            "only turns"
        );
        assert!(
            refused(
                &mut doc,
                &insert(GlyphID::ROOT, 2, ask(Stage::Open), 1)
            ),
            "one open question, last"
        );
        doc.apply(&insert(GlyphID(1), 2, ink(), 0))
            .unwrap();
        let undo = doc
            .apply(&set(ask(Stage::Cut(cut()))))
            .unwrap();
        assert_eq!(
            undo,
            set(ask(Stage::Open)),
            "the inverse gives the old stage"
        );
        doc.apply(&insert(GlyphID(1), 3, ink(), 1))
            .unwrap();
        let pending = Stage::Pending {
            version: Hash::of(b"version"),
            ticket: Hash::of(b"ticket"),
            cut: cut(),
        };
        doc.apply(&set(ask(pending)))
            .unwrap();
        assert!(
            refused(&mut doc, &insert(GlyphID(1), 4, ink(), 2)),
            "sent"
        );
        assert!(
            refused(&mut doc, &Edit::Remove { id: GlyphID(2) }),
            "frozen ink"
        );
        assert!(
            refused(&mut doc, &set(ask(Stage::Open))),
            "no such move"
        );
        assert!(
            refused(&mut doc, &set(ink())),
            "a body keeps its kind"
        );
        assert!(
            refused(&mut doc, &Edit::Remove { id: GlyphID(1) }),
            "turns stay"
        );
        let reply = Body::Reply(Arc::new(Reply {
            blocks: Vec::new(),
            source: String::new(),
        }));
        let replied = Body::Turn(Box::new(Turn::Reply {
            label: "fast · low".into(),
        }));
        assert!(
            refused(
                &mut doc,
                &insert(GlyphID::ROOT, 5, replied.clone(), 1)
            ),
            "nothing below a pending question"
        );
        let answered = Stage::Answered {
            context: Hash::of(b"context"),
            cut: cut(),
        };
        doc.apply(&set(ask(answered)))
            .unwrap();
        doc.apply(&insert(GlyphID::ROOT, 5, replied, 1))
            .unwrap();
        doc.apply(&insert(GlyphID(5), 6, reply.clone(), 0))
            .unwrap();
        assert!(
            refused(&mut doc, &insert(GlyphID(5), 7, reply, 1)),
            "one reply"
        );
        let failed = Edit::Batch(vec![
            insert(GlyphID::ROOT, 8, ask(Stage::Open), 2),
            insert(GlyphID::ROOT, 9, ask(Stage::Open), 3),
        ]);
        assert!(refused(&mut doc, &failed));
        assert_eq!(
            doc.kids(GlyphID::ROOT).len(),
            2,
            "rolled back whole"
        );
    }

    /// A stroke from `a` to `b`.
    fn ink_from(a: (i64, i64), b: (i64, i64)) -> Body {
        let spots = [a, b].map(|(x, y)| Spot {
            at: Point::new(Sp(x), Sp(y)),
            pressure: 100,
        });
        let brush = Brush {
            version: 1,
            min: Sp(10),
            max: Sp(30),
        };
        let paint = Paint { tone: 0, color: 0 };
        Body::Stroke(Stroke::new(brush, paint, &spots).unwrap())
    }

    fn point(x: i64, y: i64) -> Point {
        Point::new(Sp(x), Sp(y))
    }

    #[test]
    fn below_a_line_is_exact_and_extends_past_its_ends() {
        let line = [point(0, 100), point(100, 200)];
        assert!(below(&line, point(50, 151)));
        assert!(
            !below(&line, point(50, 150)),
            "on the line is not below"
        );
        assert!(
            below(&line, point(150, 201)),
            "level past the right end"
        );
        assert!(
            !below(&line, point(-10, 99)),
            "level past the left end"
        );
        let bent = [point(0, 100), point(50, 300), point(100, 100)];
        assert!(
            !below(&bent, point(40, 200)),
            "above the lowest part"
        );
        assert!(below(&bent, point(50, 301)));
    }

    #[test]
    fn a_cut_question_takes_no_ink_below_its_cut_and_an_uncut_one_closes() {
        let width = Sp(1_000);
        let mut doc = new(width);
        let insert = |id, body, at| Edit::Insert {
            tree: Tree::leaf(GlyphID(id), body),
            parent: GlyphID(1),
            at,
        };
        assert_eq!(close(&doc, cut().params), None, "nothing written");
        doc.apply(&insert(2, ink_from((0, 0), (90, 30)), 0))
            .unwrap();
        doc.apply(&insert(3, ink_from((0, 60), (90, 80)), 1))
            .unwrap();
        let closing = close(&doc, cut().params).unwrap();
        doc.apply(&closing).unwrap();
        let Some(Turn::Ask(Stage::Cut(closed))) = doc.turn(GlyphID(1)) else {
            panic!("cut");
        };
        assert_eq!(doc.kids(GlyphID(1)).len(), 2, "all of it kept");
        assert!(
            closed
                .line
                .iter()
                .all(|point| point.y > Sp(80))
        );
        let written = Some(&Turn::open());
        let mut unsent = doc.clone();
        unsent
            .apply(&reopen(&doc).unwrap())
            .unwrap();
        assert_eq!(
            unsent.turn(GlyphID(1)),
            written,
            "not sent, written"
        );
        let mut sent = doc.clone();
        let session = DocID::new([1; 16]);
        let (asked, sending) = send(&sent, session, Hash::of(b"v"), 3).unwrap();
        sent.apply(&sending).unwrap();
        let mut failed = sent.clone();
        let (_, withdrawing) = withdraw(&sent).unwrap();
        sent.apply(&withdrawing).unwrap();
        assert_eq!(
            sent.turn(GlyphID(1)),
            written,
            "taken back, written"
        );
        failed
            .apply(&settle(&failed, &asked, None).unwrap())
            .unwrap();
        assert_eq!(
            failed.turn(GlyphID(1)),
            written,
            "failed, likewise"
        );
        let below = insert(4, ink_from((0, 200), (90, 210)), 2);
        assert!(doc.apply(&below).is_err(), "wholly below the cut");
        let across = insert(5, ink_from((0, 40), (90, 200)), 2);
        assert!(doc.apply(&across).is_ok(), "reaching above it");
    }

    #[test]
    fn a_refused_batch_puts_back_ink_lying_below_an_older_cut() {
        let line = vec![point(0, 100), point(1000, 100)];
        let cut = Cut {
            params: cut().params,
            line,
        };
        let turn = Body::Turn(Box::new(Turn::Ask(Stage::Cut(cut))));
        let old = Tree {
            kids: vec![Tree {
                kids: vec![
                    Tree::leaf(GlyphID(2), ink_from((0, 0), (90, 30))),
                    Tree::leaf(GlyphID(3), ink_from((0, 200), (90, 230))),
                ],
                ..Tree::leaf(GlyphID(1), turn)
            }],
            ..new(Sp(1_000)).tree()
        };
        let mut doc = Doc::from(old, 4).expect("loads as written");
        let before = doc.tree();
        let restack = Edit::Batch(vec![
            Edit::Remove { id: GlyphID(3) },
            Edit::Insert {
                tree: Tree::leaf(GlyphID(3), ink_from((0, 200), (90, 230))),
                parent: GlyphID(1),
                at: 0,
            },
        ]);
        assert!(doc.apply(&restack).is_err());
        assert_eq!(doc.tree(), before, "put back as it was");
        let lifted = Edit::Batch(vec![
            Edit::Set {
                body: ink_from((0, 20), (90, 50)),
                id: GlyphID(3),
            },
            Edit::Remove { id: GlyphID(9) },
        ]);
        assert!(doc.apply(&lifted).is_err());
        assert_eq!(doc.tree(), before, "set back as it was");
    }

    #[test]
    fn a_question_is_cut_sent_taken_back_sent_again_and_answered() {
        let width = Sp(1_000_000);
        let mut doc = Doc::new(Body::Session(Session { width }));
        let insert = |parent, id, body, at| Edit::Insert {
            tree: Tree::leaf(GlyphID(id), body),
            parent,
            at,
        };
        let open = Body::Turn(Box::new(Turn::open()));
        doc.apply(&insert(GlyphID::ROOT, 1, open, 0))
            .unwrap();
        let strokes = [
            ((0, 0), (90, 30)),
            ((0, 50), (90, 150)),
            ((0, 200), (90, 230)),
        ];
        strokes
            .into_iter()
            .zip(2..)
            .for_each(|((a, b), id)| {
                let at = id as u32 - 2;
                doc.apply(&insert(GlyphID(1), id, ink_from(a, b), at))
                    .unwrap();
            });
        let line = [point(0, 100), point(100, 120)];
        let params = cut().params;
        let cutting = cutoff(&doc, GlyphID(1), &line, params).unwrap();
        doc.apply(&cutting).unwrap();
        assert_eq!(
            doc.kids(GlyphID(1)),
            &[GlyphID(2), GlyphID(3)],
            "the stroke across the line stays; the one below it goes"
        );
        let session = DocID::new([1; 16]);
        let version = Hash::of(b"v");
        let params = cut().params;
        assert_eq!(
            retune(&doc, params),
            None,
            "cut with these already"
        );
        let strongest = Params {
            tier: Tier::Strongest,
            ..params
        };
        let retuning = retune(&doc, strongest).unwrap();
        doc.apply(&retuning).unwrap();
        let (first, sending) = send(&doc, session, version, 7).unwrap();
        let Some(Turn::Ask(Stage::Cut(cut))) = doc.turn(GlyphID(1)) else {
            panic!("cut");
        };
        assert_eq!(cut.params, strongest, "sent as retuned");
        assert_eq!(
            first.ticket,
            ticket(session, &version, GlyphID(1), 7)
        );
        doc.apply(&sending).unwrap();
        assert!(
            send(&doc, session, version, 8).is_none(),
            "sent once"
        );
        let turn = doc.turn(GlyphID(1)).unwrap();
        assert_eq!(asked(session, GlyphID(1), turn), Some(first));
        let (taken, withdrawing) = withdraw(&doc).unwrap();
        assert_eq!(taken, first.ticket);
        doc.apply(&withdrawing).unwrap();
        let (again, sending) = send(&doc, session, version, 9).unwrap();
        assert_ne!(
            again.ticket, first.ticket,
            "a new send, a new ticket"
        );
        doc.apply(&sending).unwrap();
        assert!(
            settle(&doc, &first, None).is_none(),
            "the end of a question no longer asked changes nothing"
        );
        let reply = Reply {
            blocks: vec![Block::Para(vec![Inline::Text("Yes.".into())])],
            source: "Yes.".into(),
        };
        let answered = Answer {
            context: Hash::of(b"context"),
            label: "Fast · low".into(),
            reply,
        };
        assert!(
            settle(&doc, &first, Some(answered.clone())).is_none(),
            "a stale ticket"
        );
        let edit = settle(&doc, &again, Some(answered)).unwrap();
        doc.apply(&edit).unwrap();
        let turns = doc.kids(GlyphID::ROOT).to_vec();
        assert_eq!(
            turns.len(),
            3,
            "the question, its reply, a new turn"
        );
        assert!(matches!(
            doc.turn(turns[0]),
            Some(Turn::Ask(Stage::Answered { .. }))
        ));
        assert_eq!(doc.turn(turns[2]), Some(&Turn::open()));
        assert!(matches!(
            doc.body(doc.kids(turns[1])[0]),
            Some(Body::Reply(_))
        ));
        let mark = |quads, extractor| {
            let span = Span {
                quote: Quote::default(),
                from: 0,
                to: 3,
                extractor,
                quads,
            };
            let paint = Paint { tone: 1, color: 0 };
            Body::Highlight(Highlight { span, paint })
        };
        let boxed = vec![(0, Rect::default())];
        let pdf = Extractor {
            version: 1,
            engine: 1,
        };
        let next = doc.next();
        let on = |body| insert(turns[1], next, body, 1);
        assert!(
            doc.apply(&on(mark(boxed, PLAIN)))
                .is_err(),
            "no boxes"
        );
        assert!(
            doc.apply(&on(mark(Vec::new(), pdf)))
                .is_err(),
            "its text"
        );
        doc.apply(&on(mark(Vec::new(), PLAIN)))
            .expect("a highlight of the reply's plain text");
        let another = Reply {
            blocks: Vec::new(),
            source: "No.".into(),
        };
        let second = Body::Reply(Arc::new(another));
        let ahead = insert(turns[1], doc.next(), second, 0);
        assert!(doc.apply(&ahead).is_err(), "one reply, first");
        assert!(
            Doc::from(doc.tree(), doc.next()).is_ok(),
            "it loads"
        );
    }

    #[test]
    fn a_session_with_sealed_questions_loads() {
        let sealed = Turn::Ask(Stage::Answered {
            context: Hash::of(b"context"),
            cut: cut(),
        });
        let tree = Tree {
            kids: vec![Tree {
                kids: vec![Tree::leaf(GlyphID(2), ink())],
                ..Tree::leaf(GlyphID(1), Body::Turn(Box::new(sealed)))
            }],
            ..Tree::leaf(
                GlyphID::ROOT,
                Body::Session(Session { width: Sp(1 << 20) }),
            )
        };
        let doc = Doc::from(tree, 3).unwrap();
        assert_eq!(doc.kids(GlyphID(1)), &[GlyphID(2)]);
        let more = Edit::Insert {
            tree: Tree::leaf(GlyphID(3), ink()),
            parent: GlyphID(1),
            at: 1,
        };
        assert!(
            doc.clone().apply(&more).is_err(),
            "but takes nothing more"
        );
    }

    #[test]
    fn turns_round_trip_at_every_stage_and_impossible_ones_do_not_read() {
        let turns = [
            Turn::open(),
            Turn::Ask(Stage::Cut(cut())),
            Turn::Ask(Stage::Pending {
                version: Hash::of(b"version"),
                ticket: Hash::of(b"ticket"),
                cut: cut(),
            }),
            Turn::Ask(Stage::Answered {
                context: Hash::of(b"context"),
                cut: cut(),
            }),
            Turn::Reply {
                label: "balanced · high".into(),
            },
        ];
        let mut w = Writer::new();
        w.uint(0);
        w.uint(2);
        w.hash(&Hash::of(b"ticket"));
        w.put(&cut());
        let unversioned = w.finish();
        assert_eq!(
            Reader::new(&unversioned).get::<Turn>(),
            Ok(Turn::Ask(Stage::Cut(cut()))),
            "a question sent before versions were named reads as taken back"
        );
        let asked = Asked {
            version: Hash::of(b"version"),
            ticket: Hash::of(b"ticket"),
            doc: DocID::new([2; 16]),
            turn: GlyphID(7),
        };
        assert_eq!(Asked::parse(&asked.to_string()), Some(asked));
        turns.iter().for_each(|turn| {
            let mut w = Writer::new();
            w.put(turn);
            let bytes = w.finish();
            assert_eq!(
                Reader::new(&bytes).get::<Turn>(),
                Ok(turn.clone())
            );
        });
        let impossible = |role: &[u64], state: &[u64]| {
            let mut w = Writer::new();
            role.iter()
                .for_each(|n| w.uint(*n));
            state
                .iter()
                .for_each(|n| w.uint(*n));
            let bytes = w.finish();
            Reader::new(&bytes).get::<Turn>()
        };
        assert!(
            impossible(&[1, 0], &[0]).is_err(),
            "a reply being written"
        );
        assert!(
            impossible(&[0], &[3, 0, 0]).is_err(),
            "a question sealed bare"
        );
        let reply = Reply {
            blocks: vec![Block::Para(vec![Inline::Text("Yes.".into())])],
            source: "Yes.".into(),
        };
        let mut w = Writer::new();
        w.put(&reply);
        let bytes = w.finish();
        assert_eq!(Reader::new(&bytes).get::<Reply>(), Ok(reply));
    }
}
