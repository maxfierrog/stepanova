//! # Session Module
//!
//! A conversation with the agent, as a document: a column of turns. A turn is
//! the user's, written like a page, or the agent's reply. The user's turn is
//! open while it is being written. Asking it cuts it a little under its
//! writing, with the model parameters to ask with; a cutoff drawn across it
//! first takes away what is below. Sending it makes it pending, under a ticket
//! and naming the version it was sent from; the answer seals it, with the
//! context the agent saw, and is added below as a reply turn holding the
//! reply's rich text; without one it is open to writing again. What each stage
//! of a turn may hold, which moves between stages there are, and the edits that
//! make them, are decided here; a document enforces them.

use std::fmt;
use std::iter;
use std::sync::Arc;

use crate::applet::Applet;
use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::codec::record;
use crate::codec::tagged;
use crate::edit::Edit;
use crate::edit::Outcome;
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
        /// The context the agent saw, where no question above it has that:
        /// it was asked by a routine.
        context: Option<Hash>,
        /// What its grey line says: the model that answered, the tier and
        /// the effort asked with, and anything the server left out of the
        /// context.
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
    /// Cut, ready to send; it may still be written in, and is cut anew when
    /// it is sent.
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

/// A cutoff: the line across a turn, in its space, under what it asks, and
/// the model parameters it asks with.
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

/// A question awaiting its answer: the turn of session `doc` that asks it, sent
/// from version `version`, under `ticket`; or, where that is the root, what a
/// routine asked in it. As a line, it is the four in that order (session, turn,
/// ticket, version), apart by spaces.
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

/// What the agent answered to a question: its reply, the interactive bubbles
/// it left under it, the grey line to put under its text, and the hash of
/// the context it saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The interactive bubbles.
    pub applets: Vec<Applet>,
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

impl Answer {
    /// The stored objects its text and its interactive bubbles name.
    pub fn figures(&self) -> Vec<Hash> {
        self.reply
            .blocks
            .iter()
            .flat_map(Block::figures)
            .chain(
                self.applets
                    .iter()
                    .flat_map(Applet::figures),
            )
            .collect()
    }
}

impl Asked {
    /// Whether a routine asked it, and so no turn did.
    pub fn routine(&self) -> bool {
        self.turn == GlyphID::ROOT
    }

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
    /// may still change. A reply takes highlights at any time; a question
    /// takes ink and portals only until it is sent.
    pub fn accepts(&self, at: usize, kid: &Body) -> bool {
        !self.frozen() && self.holds(at, kid)
    }

    /// Whether it may hold `kid` at index `at`, at any stage: a reply holds
    /// its reply first, and interactive bubbles and highlights after it; a
    /// question holds ink and portals.
    pub fn holds(&self, at: usize, kid: &Body) -> bool {
        match (self, kid) {
            (Turn::Reply { .. }, Body::Highlight(_) | Body::Applet(_)) => {
                at > 0
            },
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
}

impl Params {
    /// The grey line under a reply asked with these, such as "balanced ·
    /// medium".
    pub fn label(self) -> String {
        format!("{} · {}", self.tier.name(), self.effort.name())
    }
}

/// The edit that has turn `turn` of `doc` ask what it holds above `line`,
/// in the turn's space, with `params`: it removes every glyph lying wholly
/// below the line, and cuts the turn under the rest as [`close`] does.
/// Nothing unless the turn is a question not sent yet, the line has two
/// points, and something is left.
pub fn cutoff(
    doc: &Doc,
    turn: GlyphID,
    line: &[Point],
    params: Params,
) -> Option<Edit> {
    if line.len() < 2 {
        return None;
    }
    let (below, kept): (Vec<GlyphID>, Vec<GlyphID>) = doc
        .kids(turn)
        .iter()
        .partition(|kid| beneath(doc, **kid, line));
    let removed = below
        .into_iter()
        .map(|id| Edit::Remove { id });
    let cut = under(doc, turn, &kept, params)?;
    Some(Edit::Batch(removed.chain([cut]).collect()))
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
    let first = Edit::insert(GlyphID::ROOT, 0, Tree::leaf(GlyphID(1), turn));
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

/// The edit that has the last turn of `doc` ask all it holds, with
/// `params`: cut a little under its lowest writing, whatever cut it had.
/// Nothing unless the last turn is a question not sent yet that holds
/// writing.
pub fn close(doc: &Doc, params: Params) -> Option<Edit> {
    let (turn, _) = last(doc)?;
    under(doc, turn, doc.kids(turn), params)
}

/// The edit that cuts turn `turn` of `doc`, a question not sent yet, across
/// the session, a fiftieth of its width under the lowest writing of `kept`,
/// to ask with `params`; nothing if none of them is writing.
fn under(
    doc: &Doc,
    turn: GlyphID,
    kept: &[GlyphID],
    params: Params,
) -> Option<Edit> {
    let Turn::Ask(Stage::Open | Stage::Cut(_)) = doc.turn(turn)? else {
        return None;
    };
    let Body::Session(Session { width }) = *doc.body(GlyphID::ROOT)? else {
        return None;
    };
    let lowest = kept
        .iter()
        .flat_map(|kid| points(doc, *kid))
        .map(|point| point.y)
        .max()?;
    let y = lowest + Sp(width.0 / 50);
    let cut = Cut {
        line: vec![Point::new(Sp(0), y), Point::new(width, y)],
        params,
    };
    Some(set(turn, Turn::Ask(Stage::Cut(cut))))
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
/// and the edit returning the turn to being written.
pub fn withdraw(doc: &Doc) -> Option<(Hash, Edit)> {
    let (turn, Turn::Ask(Stage::Pending { ticket, .. })) = last(doc)? else {
        return None;
    };
    Some((*ticket, cancel(doc, turn)?))
}

/// How many turns session `doc` has: its questions and its answers, but for
/// one waiting to be written; nothing if it is no session.
pub fn count(doc: &Doc) -> Option<u32> {
    let session = doc.body(GlyphID::ROOT)?;
    let blank = |id: &GlyphID| {
        let open = matches!(doc.turn(*id), Some(Turn::Ask(Stage::Open)));
        open && doc.kids(*id).is_empty()
    };
    let turns = || {
        doc.kids(GlyphID::ROOT)
            .iter()
            .filter(|id| !blank(id))
            .count() as u32
    };
    matches!(session, Body::Session(_)).then(turns)
}

/// `doc` with nothing for an answer to what its last turn asks, or would ask,
/// and a new one below, so that nobody sends that: as it is, if nothing is
/// written there, or it is no session.
pub fn silenced(mut doc: Doc) -> Outcome<Doc> {
    [closing, sending, emptied]
        .iter()
        .try_for_each(|step| {
            step(&doc)
                .iter()
                .try_for_each(|edit| doc.apply(edit).map(drop))
        })?;
    Ok(doc)
}

/// The edit that closes what is written in the last turn of `doc`.
fn closing(doc: &Doc) -> Option<Edit> {
    close(doc, Params::default())
}

/// The edit that has the last turn of `doc` wait, on nobody.
fn sending(doc: &Doc) -> Option<Edit> {
    let nobody = DocID::new([0; 16]);
    send(doc, nobody, Hash::new([0; 32]), 0).map(|(_, edit)| edit)
}

/// The edit that answers the turn that waits in `doc` with nothing.
fn emptied(doc: &Doc) -> Option<Edit> {
    let Turn::Ask(Stage::Pending { ticket, .. }) = last(doc)?.1 else {
        return None;
    };
    let reply = Reply {
        source: String::new(),
        blocks: Vec::new(),
    };
    let empty = Answer {
        context: Hash::new([0; 32]),
        applets: Vec::new(),
        label: String::new(),
        reply,
    };
    answer(doc, ticket, empty)
}

/// What ends question `asked` of `doc` once its job ended with `answer`,
/// or with none, as when it failed or was taken back: the answer placed
/// under it; or the turn returned to being written, unless it waits on
/// another ticket by then. Of a routine's, only the answer.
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
        Some(answer) if asked.routine() => deliver(doc, answer),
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

/// The edit that takes turn `turn` of `doc` back from the agent: by way of
/// its cut, open to writing again; nothing unless it is pending.
fn cancel(doc: &Doc, turn: GlyphID) -> Option<Edit> {
    let Some(Turn::Ask(Stage::Pending { cut, .. })) = doc.turn(turn) else {
        return None;
    };
    let back = Turn::Ask(Stage::Cut(cut.clone()));
    Some(Edit::Batch(vec![
        set(turn, back),
        set(turn, Turn::open()),
    ]))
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
    let context = answer.context;
    let (reply, after) = replied(doc, answer, None);
    let open = Tree::leaf(GlyphID(after), Body::Turn(Box::new(Turn::open())));
    let place = |tree, n| Edit::insert(GlyphID::ROOT, (at + n) as u32, tree);
    Some(Edit::Batch(vec![
        set(asked, Turn::Ask(Stage::Answered { context, cut })),
        place(reply, 1),
        place(open, 2),
    ]))
}

/// The edit that puts `answer`, which a routine asked for, into `doc`: above
/// the question being written or awaited, if there is one, or else last,
/// with a new open turn below. Nothing if it is there already.
pub fn deliver(doc: &Doc, answer: Answer) -> Option<Edit> {
    if delivered(doc, &answer.context).is_some() {
        return None;
    }
    let turns = doc.kids(GlyphID::ROOT);
    let (_, turn) = last(doc)?;
    let at = turns.len() - usize::from(!turn.closed());
    let context = Some(answer.context);
    let (reply, after) = replied(doc, answer, context);
    let open = Tree::leaf(GlyphID(after), Body::Turn(Box::new(Turn::open())));
    let place = |tree, at: usize| Edit::insert(GlyphID::ROOT, at as u32, tree);
    let below = turn
        .closed()
        .then(|| place(open, at + 1));
    Some(Edit::Batch(
        iter::once(place(reply, at))
            .chain(below)
            .collect(),
    ))
}

/// The answer in `doc` that a routine asked for in `context`, if it is
/// there.
pub fn delivered(doc: &Doc, context: &Hash) -> Option<GlyphID> {
    let asked = |id: &&GlyphID| {
        matches!(
            doc.turn(**id),
            Some(Turn::Reply { context: Some(is), .. }) if is == context
        )
    };
    doc.kids(GlyphID::ROOT)
        .iter()
        .find(asked)
        .copied()
}

/// The reply turn that has `answer`, and `asked` as its context, new in
/// `doc`; and the id after those it has.
fn replied(doc: &Doc, answer: Answer, asked: Option<Hash>) -> (Tree, u64) {
    let Answer {
        applets,
        reply,
        label,
        ..
    } = answer;
    let next = doc.next();
    let applets = applets
        .into_iter()
        .map(|applet| Body::Applet(Box::new(applet)));
    let kids: Vec<Tree> = iter::once(Body::Reply(Arc::new(reply)))
        .chain(applets)
        .zip(next + 1..)
        .map(|(body, id)| Tree::leaf(GlyphID(id), body))
        .collect();
    let after = next + 1 + kids.len() as u64;
    let turn = Turn::Reply {
        context: asked,
        label,
    };
    let reply = Tree {
        kids,
        ..Tree::leaf(GlyphID(next), Body::Turn(Box::new(turn)))
    };
    (reply, after)
}

record!(Session { width });

record!(Asked {
    doc,
    version,
    ticket,
    turn
});

impl Encode for Turn {
    fn encode(&self, w: &mut Writer) {
        match self {
            Turn::Ask(stage) => {
                w.uint(0);
                stage_to(w, stage);
            },
            Turn::Reply { context, label } => {
                w.uint(1);
                w.str(label);
                w.uint(3);
                w.put(context);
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
        let stage = match (r.uint()?, label) {
            (3, Some(label)) => return reply(r, label),
            (_, Some(_)) => return Err(Error::Range),
            (0, _) => Stage::Open,
            (1, _) => Stage::Cut(r.get()?),
            (2, _) => {
                r.hash()?;
                Stage::Cut(r.get()?)
            },
            (3, _) => match r.get()? {
                (Some(context), Some(cut)) => Stage::Answered { context, cut },
                _ => return Err(Error::Range),
            },
            (4, _) => Stage::Pending {
                ticket: r.hash()?,
                version: r.hash()?,
                cut: r.get()?,
            },
            _ => return Err(Error::Range),
        };
        Ok(Turn::Ask(stage))
    }
}

impl Encode for Cut {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.line);
        w.put(&self.params);
        w.ext();
    }
}

impl Decode for Cut {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let line: Vec<Point> = r.get()?;
        if line.len() < 2 {
            return Err(Error::Range);
        }
        let params = r.get()?;
        r.ext()?;
        Ok(Cut { line, params })
    }
}

record!(Params { tier, effort });

tagged!(Tier { 0 => Fast, 1 => Balanced, 2 => Strongest });

tagged!(Effort { 0 => Low, 1 => Medium, 2 => High });

record!(Reply { blocks, source });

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

/// Reads the reply `label` belongs to, from its sealed state: the context,
/// if it has that itself, and no cut.
fn reply(r: &mut Reader<'_>, label: String) -> Result<Turn> {
    match r.get()? {
        (context, None::<Cut>) => Ok(Turn::Reply { context, label }),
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
    match doc.body(id) {
        Some(Body::Stroke(stroke)) => stroke
            .spots()
            .map(|spot| spot.at)
            .collect(),
        Some(Body::Portal(portal)) => portal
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
        .all(|pair| clears(pair[0], pair[1], point))
}

/// Whether `point` is strictly below the segment from `a` to `b`, or the
/// segment is not over its x.
fn clears(a: Point, b: Point, point: Point) -> bool {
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

    use crate::applet::test::sample;
    use crate::glyph::test::stroke;

    use crate::applet::Value;
    use crate::geom::Rect;
    use crate::glyph::Highlight;
    use crate::path::Quote;
    use crate::path::Span;

    use crate::glyph::Paint;
    use crate::richtext::Inline;

    fn left(applet: Applet) -> Body {
        Body::Applet(Box::new(applet))
    }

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
        ink_from((0, 0), (40, 30))
    }

    #[test]
    fn a_session_keeps_its_rules_whatever_edits_it_is_sent() {
        let width = Sp(1_000_000);
        let mut doc = Doc::new(Body::Session(Session { width }));
        let ask = |stage| Body::Turn(Box::new(Turn::Ask(stage)));
        let insert = |parent, id, body, at| {
            Edit::insert(parent, at, Tree::leaf(GlyphID(id), body))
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
            context: None,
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
        Body::Stroke(stroke(&[(a.0, a.1, 100), (b.0, b.1, 100)]))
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
    fn a_question_closes_under_its_writing_and_is_written_in_again() {
        let width = Sp(1_000);
        let mut doc = new(width);
        let insert = |id, body, at| {
            Edit::insert(GlyphID(1), at, Tree::leaf(GlyphID(id), body))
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
        assert!(doc.apply(&below).is_ok(), "the cut is no barrier");
    }

    #[test]
    fn an_older_sessions_cut_above_other_writing_moves_under_all_of_it() {
        let line = vec![point(0, 100), point(1000, 100)];
        let older = Cut {
            params: cut().params,
            line,
        };
        let turn = Body::Turn(Box::new(Turn::Ask(Stage::Cut(older))));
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
        let edit = close(&doc, Params::default()).expect("asks");
        doc.apply(&edit).unwrap();
        let Some(Turn::Ask(Stage::Cut(cut))) = doc.turn(GlyphID(1)) else {
            panic!("cut");
        };
        assert_eq!(cut.params, Params::default(), "as it is sent now");
        assert!(
            !beneath(&doc, GlyphID(3), &cut.line),
            "all it holds"
        );
        let line = [point(0, -1), point(1000, -1)];
        let nothing = cutoff(&doc, GlyphID(1), &line, cut.params);
        assert_eq!(nothing, None, "nothing left to ask");
    }

    fn answered(context: &[u8]) -> Answer {
        let source = String::from("What is new.");
        Answer {
            reply: Reply {
                blocks: vec![Block::Para(vec![Inline::Text(source.clone())])],
                source,
            },
            context: Hash::of(context),
            label: "Fast · low".into(),
            applets: vec![sample()],
        }
    }

    #[test]
    fn what_a_routine_asked_is_answered_above_what_is_being_written() {
        let mut doc = new(Sp(1_000));
        let ink = Edit::insert(
            GlyphID(1),
            0,
            Tree::leaf(GlyphID(2), ink_from((0, 0), (90, 30))),
        );
        doc.apply(&ink).unwrap();
        let ran = Asked {
            doc: DocID::new([1; 16]),
            version: Hash::of(b"v"),
            ticket: Hash::of(b"t"),
            turn: GlyphID::ROOT,
        };
        assert_eq!(Asked::parse(&ran.to_string()), Some(ran));
        assert!(ran.routine());
        assert_eq!(settle(&doc, &ran, None), None, "failed: nothing");
        let first = settle(&doc, &ran, Some(answered(b"one"))).unwrap();
        doc.apply(&first).unwrap();
        let turns = doc.kids(GlyphID::ROOT).to_vec();
        assert_eq!(turns.len(), 2, "no other to write in");
        assert_eq!(
            turns[1],
            GlyphID(1),
            "still last, still written in"
        );
        assert_eq!(
            doc.kids(turns[0]).len(),
            2,
            "the reply and its bubble"
        );
        assert_eq!(delivered(&doc, &Hash::of(b"one")), Some(turns[0]));
        assert_eq!(delivered(&doc, &Hash::of(b"two")), None);
        assert_eq!(
            settle(&doc, &ran, Some(answered(b"one"))),
            None,
            "it comes once, however often it is told"
        );
        let closing = close(&doc, Params::default()).unwrap();
        doc.apply(&closing).unwrap();
        let session = DocID::new([1; 16]);
        let (asked, sending) = send(&doc, session, Hash::of(b"v"), 3).unwrap();
        doc.apply(&sending).unwrap();
        let second = settle(&doc, &ran, Some(answered(b"two"))).unwrap();
        doc.apply(&second).unwrap();
        let turns = doc.kids(GlyphID::ROOT).to_vec();
        assert_eq!(turns.len(), 3);
        assert_eq!(
            last(&doc).unwrap().0,
            GlyphID(1),
            "awaited meanwhile"
        );
        let own = settle(&doc, &asked, Some(answered(b"own"))).unwrap();
        doc.apply(&own).unwrap();
        assert_eq!(doc.kids(GlyphID::ROOT).len(), 5);
        assert_eq!(last(&doc).unwrap().1, &Turn::open());
        assert_eq!(
            count(&doc),
            Some(4),
            "but for the one to write in"
        );
    }

    #[test]
    fn a_question_is_cut_sent_taken_back_sent_again_and_answered() {
        let width = Sp(1_000_000);
        let mut doc = Doc::new(Body::Session(Session { width }));
        let insert = |parent, id, body, at| {
            Edit::insert(parent, at, Tree::leaf(GlyphID(id), body))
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
        let strongest = Params {
            tier: Tier::Strongest,
            ..params
        };
        let closing = close(&doc, strongest).unwrap();
        doc.apply(&closing).unwrap();
        let (first, sending) = send(&doc, session, version, 7).unwrap();
        let Some(Turn::Ask(Stage::Cut(cut))) = doc.turn(GlyphID(1)) else {
            panic!("cut");
        };
        assert_eq!(cut.params, strongest, "cut anew to ask harder");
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
        assert!(
            send(&doc, session, version, 9).is_none(),
            "cut before it is sent"
        );
        let closing = close(&doc, params).unwrap();
        doc.apply(&closing).unwrap();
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
            applets: vec![sample()],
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
        let bubble = doc.kids(turns[1])[1];
        assert_eq!(doc.body(bubble), Some(&left(sample())));
        let chosen = sample().put(&[Value::Own(0, 1)]);
        let choose = |body| Edit::Set { id: bubble, body };
        let undo = doc
            .apply(&choose(left(chosen)))
            .unwrap();
        assert_eq!(
            undo,
            choose(left(sample())),
            "a choice can be undone"
        );
        doc.apply(&undo).unwrap();
        assert!(
            doc.apply(&choose(left(Applet::default())))
                .is_err(),
            "what it is never changes"
        );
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
        let more = Edit::insert(GlyphID(1), 1, Tree::leaf(GlyphID(3), ink()));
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
                context: None,
                label: "balanced · high".into(),
            },
            Turn::Reply {
                context: Some(Hash::of(b"context")),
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

    #[test]
    fn a_cut_of_one_point_does_not_read() {
        let params = Params::default();
        let read = |line| {
            let mut cut = Writer::new();
            cut.put(&Cut { line, params });
            Reader::new(&cut.finish()).get::<Cut>()
        };
        assert!(read(vec![Point::default(); 2]).is_ok());
        assert_eq!(read(vec![Point::default()]), Err(Error::Range));
    }
}
