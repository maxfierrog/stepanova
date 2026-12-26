//! # Pack Module
//!
//! What the app holds, whole and plain, for the tests of what reads it: each
//! says only what it is about, and has the rest from here. Those that try all
//! there is to it, at random or in a store left for later revisions, write
//! theirs out, so that whoever adds a fact has to say what it is there.

use crate::hash::DocID;
use crate::hash::Hash;
use crate::richtext::Block;
use crate::richtext::Inline;
use crate::routine::DAILY;
use crate::routine::Days;
use crate::routine::Hours;
use crate::routine::Routine;
use crate::session::Answer;
use crate::session::Params;
use crate::session::Reply;

/* IMPLEMENTATIONS */

/// A job, "News", at seven every day by the tablet's clock, and on for none.
pub fn daily() -> Routine {
    Routine {
        session: DocID::new([1; 16]),
        words: "What is new?".into(),
        hours: Hours::At(vec![420]),
        params: Params::default(),
        days: Days::Week(DAILY),
        title: "News".into(),
        zone: String::new(),
        on: None,
        id: 1,
    }
}

/// An answer of one paragraph, `words`, with nothing under it.
pub fn saying(words: &str) -> Answer {
    Answer {
        reply: Reply {
            blocks: vec![Block::Para(vec![Inline::Text(words.into())])],
            source: words.into(),
        },
        label: "balanced · medium".into(),
        context: Hash::of(b"context"),
        applets: Vec::new(),
    }
}
