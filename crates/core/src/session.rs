//! # Session Module
//!
//! A conversation with the agent, as a document: a column of turns. A turn
//! is the user's, written like a page, or the agent's reply. The user's
//! turn is open while it is being written; a cutoff drawn across it cuts
//! it, keeping what is above the line as the question, with the model
//! parameters to ask with; sending it makes it pending, under a ticket;
//! the answer seals it, with the context the agent saw, and is added below
//! as a reply turn holding the reply's rich text. What each state of a turn
//! may hold is decided here.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Ext;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::geom::Point;
use crate::geom::Sp;
use crate::glyph::Body;
use crate::hash::Hash;
use crate::richtext::Block;
use crate::richtext::blocks_from;
use crate::richtext::blocks_to;

/* ENUMERATIONS */

/// Whose a turn is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Role {
    /// The agent's reply.
    Reply {
        /// What its grey line says: the model, and anything left out of
        /// the context.
        label: String,
    },
    /// The user's question.
    Ask,
}

/// Where a turn is in its life.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Done: an asked turn the agent answered, or a reply.
    Sealed {
        /// The context the agent saw, for an asked turn.
        context: Option<Hash>,
        /// Its cutoff, for an asked turn.
        cut: Option<Cut>,
    },
    /// Sent, and waiting for its answer.
    Pending {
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// The strongest.
    Strongest,
    /// Between the two.
    Balanced,
    /// The fastest.
    Fast,
}

/// How hard the model thinks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effort {
    /// Some.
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

/// A turn of a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    /// Where it is in its life.
    pub state: State,
    /// Whose it is.
    pub role: Role,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// How hard the model thinks.
    pub effort: Effort,
    /// The model tier.
    pub tier: Tier,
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

impl Turn {
    /// A new turn of the user's, being written.
    pub fn open() -> Turn {
        Turn {
            state: State::Open,
            role: Role::Ask,
        }
    }

    /// Whether it may take `kid` at index `at`: what it holds, while it
    /// may still change. A reply takes highlights whatever its state; an
    /// asked turn takes ink and portals only while it is written or cut.
    pub fn accepts(&self, at: usize, kid: &Body) -> bool {
        let open = matches!(self.state, State::Open | State::Cut(_));
        self.holds(at, kid) && (open || self.role != Role::Ask)
    }

    /// Whether it may hold `kid` at index `at`, in any state: a reply holds
    /// its reply first and highlights after it; an asked turn holds ink and
    /// portals.
    pub fn holds(&self, at: usize, kid: &Body) -> bool {
        match (&self.role, kid) {
            (Role::Reply { .. }, Body::Highlight(_)) => at > 0,
            (Role::Reply { .. }, Body::Reply(_)) => at == 0,
            (Role::Ask, Body::Stroke(_) | Body::Portal(_)) => true,
            _ => false,
        }
    }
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
        match &self.role {
            Role::Ask => w.uint(0),
            Role::Reply { label } => {
                w.uint(1);
                w.str(label);
            },
        }
        match &self.state {
            State::Open => w.uint(0),
            State::Cut(cut) => {
                w.uint(1);
                w.put(cut);
            },
            State::Pending { ticket, cut } => {
                w.uint(2);
                w.hash(ticket);
                w.put(cut);
            },
            State::Sealed { context, cut } => {
                w.uint(3);
                optional(w, context.as_ref(), |w, hash| w.hash(hash));
                optional(w, cut.as_ref(), |w, cut| w.put(cut));
            },
        }
    }
}

impl Decode for Turn {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let role = match r.uint()? {
            0 => Role::Ask,
            1 => Role::Reply { label: r.str()? },
            _ => return Err(Error::Range),
        };
        let state = match r.uint()? {
            0 => State::Open,
            1 => State::Cut(r.get()?),
            2 => State::Pending {
                ticket: r.hash()?,
                cut: r.get()?,
            },
            3 => State::Sealed {
                context: if r.bool()? { Some(r.hash()?) } else { None },
                cut: if r.bool()? { Some(r.get()?) } else { None },
            },
            _ => return Err(Error::Range),
        };
        Ok(Turn { state, role })
    }
}

impl Encode for Cut {
    fn encode(&self, w: &mut Writer) {
        w.uint(self.line.len() as u64);
        self.line
            .iter()
            .for_each(|point| w.put(point));
        w.uint(match self.params.tier {
            Tier::Fast => 0,
            Tier::Balanced => 1,
            Tier::Strongest => 2,
        });
        w.uint(match self.params.effort {
            Effort::Low => 0,
            Effort::Medium => 1,
            Effort::High => 2,
        });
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
        let tier = match r.uint()? {
            0 => Tier::Fast,
            1 => Tier::Balanced,
            2 => Tier::Strongest,
            _ => return Err(Error::Range),
        };
        let effort = match r.uint()? {
            0 => Effort::Low,
            1 => Effort::Medium,
            2 => Effort::High,
            _ => return Err(Error::Range),
        };
        r.get::<Ext>()?;
        let params = Params { effort, tier };
        Ok(Cut { line, params })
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

/// Writes whether `value` is there, then it, if it is.
fn optional<T>(
    w: &mut Writer,
    value: Option<&T>,
    put: impl Fn(&mut Writer, &T),
) {
    w.bool(value.is_some());
    if let Some(value) = value {
        put(w, value);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::sync::Arc;

    use crate::edit::Edit;
    use crate::edit::Refusal;
    use crate::glyph::Brush;
    use crate::glyph::Doc;
    use crate::glyph::GlyphID;
    use crate::glyph::Paint;
    use crate::glyph::Spot;
    use crate::glyph::Stroke;
    use crate::glyph::Tree;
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
    fn a_turn_takes_ink_until_it_is_sent_and_changes_only_its_state() {
        let width = Sp(1_000_000);
        let mut doc = Doc::new(Body::Session(Session { width }));
        let turn = |state| {
            Body::Turn(Box::new(Turn {
                state,
                role: Role::Ask,
            }))
        };
        let insert = |parent, id, body, at| Edit::Insert {
            tree: Tree::leaf(GlyphID(id), body),
            parent,
            at,
        };
        doc.apply(&insert(GlyphID::ROOT, 1, turn(State::Open), 0))
            .unwrap();
        assert_eq!(
            doc.apply(&insert(GlyphID::ROOT, 2, ink(), 1)),
            Err(Refusal::Rejects(GlyphID::ROOT)),
            "a session holds only turns"
        );
        doc.apply(&insert(GlyphID(1), 2, ink(), 0))
            .unwrap();
        let set = |body| Edit::Set {
            id: GlyphID(1),
            body,
        };
        let undo = doc
            .apply(&set(turn(State::Cut(cut()))))
            .unwrap();
        doc.apply(&insert(GlyphID(1), 3, ink(), 1))
            .unwrap();
        let pending = State::Pending {
            ticket: Hash::of(b"ticket"),
            cut: cut(),
        };
        doc.apply(&set(turn(pending)))
            .unwrap();
        assert_eq!(
            doc.apply(&insert(GlyphID(1), 4, ink(), 2)),
            Err(Refusal::Rejects(GlyphID(1))),
            "a sent turn takes nothing more"
        );
        assert_eq!(
            doc.apply(&set(ink())),
            Err(Refusal::Rejects(GlyphID(1))),
            "a body keeps its kind"
        );
        assert_eq!(
            undo,
            set(turn(State::Open)),
            "the inverse gives back the body it had"
        );
        let reply = Body::Reply(Arc::new(Reply {
            blocks: Vec::new(),
            source: String::new(),
        }));
        let answer = Turn {
            role: Role::Reply {
                label: "Fast".into(),
            },
            state: State::Sealed {
                context: None,
                cut: None,
            },
        };
        let answer = Body::Turn(Box::new(answer));
        doc.apply(&insert(GlyphID::ROOT, 5, answer, 1))
            .unwrap();
        doc.apply(&insert(GlyphID(5), 6, reply.clone(), 0))
            .unwrap();
        assert_eq!(
            doc.apply(&insert(GlyphID(5), 7, reply, 1)),
            Err(Refusal::Rejects(GlyphID(5))),
            "one reply, at the head of its turn"
        );
    }

    #[test]
    fn turns_round_trip_in_every_state() {
        let states = [
            State::Open,
            State::Cut(cut()),
            State::Pending {
                ticket: Hash::of(b"ticket"),
                cut: cut(),
            },
            State::Sealed {
                context: Some(Hash::of(b"context")),
                cut: Some(cut()),
            },
            State::Sealed {
                context: None,
                cut: None,
            },
        ];
        let roles = [
            Role::Ask,
            Role::Reply {
                label: "Balanced · high".into(),
            },
        ];
        roles
            .iter()
            .flat_map(|role| {
                states
                    .iter()
                    .map(move |state| (role, state))
            })
            .for_each(|(role, state)| {
                let turn = Turn {
                    state: state.clone(),
                    role: role.clone(),
                };
                let mut w = Writer::new();
                w.put(&turn);
                let bytes = w.finish();
                assert_eq!(Reader::new(&bytes).get::<Turn>(), Ok(turn));
            });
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
