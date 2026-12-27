//! # Things Module
//!
//! How the things are that interactive bubbles are of, and how the tablet is
//! set that shows them: gathered in one way wherever one is laid out, on the
//! tablet, for the agent to look at, and in a file.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use stepanova_core::applet::Applet;
use stepanova_core::applet::Value;
use stepanova_core::config::Part as Of;
use stepanova_core::config::Piece;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Root;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Hand;
use stepanova_core::profile::Size;
use stepanova_core::session::Effort;
use stepanova_core::session::Params;
use stepanova_core::session::Tier;

use crate::bubble::fold::Peek;
use crate::bubble::object::Kit;

/* CONSTANTS */

/// Parts of the configuration that tell how a bubble shows things: the hours,
/// the panels and the side they are on, how large its text is, and the model
/// asked where nothing else is said. What each is here says nothing.
const MANNERS: [Value; 6] = [
    Value::Config(Piece::Effort(Effort::Medium)),
    Value::Config(Piece::Tier(Tier::Balanced)),
    Value::Config(Piece::Layout(Root::Canvas, None)),
    Value::Config(Piece::Answers(Size::Medium)),
    Value::Config(Piece::Clock(Clock::Full)),
    Value::Config(Piece::Hand(Hand::Right)),
];

/* TYPE ALIASES */

/// How the thing a value is of is, and what a document is called.
pub type Sayings<'a> = (
    &'a dyn Fn(&Value) -> Option<Value>,
    &'a dyn Fn(DocID) -> Option<String>,
);

/* API STRUCTURES */

/// How things are that the interactive bubbles of a session are of, and
/// what the documents among them are called.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Things {
    /// What the documents known are called.
    pub titles: BTreeMap<DocID, String>,
    /// How the things known are.
    pub values: Vec<Value>,
    /// What of which space the person looks at in the bubble they are for.
    pub peek: Peek,
    /// Whether no other bubble stands by the one they are for, so that what
    /// it is about is plain from the answer.
    pub alone: bool,
}

/* IMPLEMENTATIONS */

impl Things {
    /// How what `asked` are of is, and what any bubble is told by, as `now`
    /// says each is, and what `title` says each document is called. No setting
    /// or title is asked for twice: bubbles that sort documents into spaces
    /// each hold all that are in any.
    pub fn known(asked: &[&Value], (now, title): Sayings<'_>) -> Things {
        let mut parts = BTreeSet::new();
        let values: Vec<Value> = asked
            .iter()
            .copied()
            .chain(&MANNERS)
            .filter(|value| value.settable())
            .filter(|value| match value {
                Value::Config(piece) => parts.insert(piece.part()),
                _ => true,
            })
            .filter_map(now)
            .collect();
        let docs: BTreeSet<DocID> = asked
            .iter()
            .copied()
            .chain(&values)
            .flat_map(Value::docs)
            .collect();
        Things {
            titles: docs
                .into_iter()
                .filter_map(|doc| Some((doc, title(doc)?)))
                .collect(),
            values,
            ..Things::default()
        }
    }

    /// Those of what `applet` is of, and of what any is told by.
    pub fn of(&self, applet: &Applet) -> Things {
        let now = |value: &Value| self.now(value);
        let title = |doc| self.titles.get(&doc).cloned();
        Things {
            alone: self.alone,
            peek: self.peek,
            ..Things::known(&applet.values(), (&now, &title))
        }
    }

    /// How the thing `value` is of is, if it is known.
    pub fn now(&self, value: &Value) -> Option<Value> {
        self.values
            .iter()
            .find(|known| known.of(value))
            .cloned()
    }

    /// How `part` of the tablet is set, if that is known.
    pub fn piece(&self, part: Of) -> Option<&Piece> {
        self.values
            .iter()
            .find_map(|known| match known {
                Value::Config(piece) if piece.part() == part => Some(piece),
                _ => None,
            })
    }

    /// How the thing `value` is of is, also if it is one of `applet`'s own.
    pub fn on(&self, applet: &Applet, value: &Value) -> Option<Value> {
        applet.now(value, &|value| self.now(value))
    }

    /// How the tablet is set that shows them, with `em` pixels to the em.
    pub(super) fn kit(&self, em: f32) -> Kit<'_> {
        Kit {
            clock: match self.piece(Of::Clock) {
                Some(Piece::Clock(clock)) => *clock,
                _ => Clock::default(),
            },
            hand: match self.piece(Of::Hand) {
                Some(Piece::Hand(hand)) => *hand,
                _ => Hand::default(),
            },
            notes: match self.piece(Of::Layout(Root::Canvas)) {
                Some(Piece::Layout(_, panels)) => panels.as_deref(),
                _ => None,
            },
            titles: &self.titles,
            peek: self.peek,
            home: &[],
            em,
        }
    }

    /// The model the tablet asks anything by, and how hard that thinks, as
    /// far as is known.
    pub(super) fn usual(&self) -> Option<Params> {
        let asks = [Of::Effort, Of::Tier].map(|part| self.piece(part));
        match asks {
            [
                Some(Piece::Effort(effort)),
                Some(Piece::Tier(tier)),
            ] => Some(Params {
                effort: *effort,
                tier: *tier,
            }),
            _ => None,
        }
    }
}

/// `applet` and `things` as a tap leaves them that has its first control go
/// to state `to`.
pub fn tapped(applet: &Applet, things: &Things, to: usize) -> (Applet, Things) {
    let now = |value: &Value| things.on(applet, value);
    let made = applet
        .controls()
        .first()
        .map(|control| control.moves(to, &now))
        .unwrap_or_default();
    let values = things
        .values
        .iter()
        .map(|is| {
            made.iter()
                .find(|made| made.of(is))
                .unwrap_or(is)
        })
        .cloned()
        .collect();
    let things = Things {
        titles: things.titles.clone(),
        alone: things.alone,
        peek: things.peek,
        values,
    };
    (applet.put(&made), things)
}

#[cfg(test)]
mod test {
    use super::*;

    use std::cell::Cell;

    use stepanova_core::applet::Part;
    use stepanova_core::spaces::Spaces;

    use crate::bubble::applet::test::doc;
    use crate::bubble::applet::test::holding;

    #[test]
    fn what_many_bubbles_hold_is_asked_for_once() {
        let filed = [(doc(1), 1), (doc(2), 1)];
        let spaces = Value::Config(Piece::Spaces(Spaces {
            filed: filed.into(),
            ..Spaces::default()
        }));
        let counts = [Cell::new(0), Cell::new(0)];
        let count = |n: usize| counts[n].set(counts[n].get() + 1);
        let now = |value: &Value| {
            count(0);
            Some(value.clone())
        };
        let title = |_| {
            count(1);
            Some("A title".to_owned())
        };
        let all = Things::known(&[&spaces; 4], (&now, &title));
        let counted = counts.each_ref().map(Cell::get);
        assert_eq!(counted, [1 + MANNERS.len(), filed.len()]);
        let one = holding(vec![Part::While(vec![spaces], Vec::new())]);
        assert_eq!(all.of(&one), all, "all there is to know");
    }
}
