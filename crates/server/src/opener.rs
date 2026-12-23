//! # Opener Module
//!
//! PDFs and EPUBs nobody vouches for, as the agent finds them on the web,
//! opened by a program of their own.

use std::time::Duration;

use anyhow::Context;
use anyhow::Result;
use serde_json::Value;
use serde_json::json;
use stepanova_core::hash::Hash;

use crate::apart::Chore;
use crate::apart::given;
use crate::apart::say;
use crate::tome::Tome;

/* CONSTANTS */

/// The most memory a file may take to open, in bytes, and how long.
const MEMORY: u64 = 1 << 30;
const TIME: Duration = Duration::from_secs(30);
/// The most bytes of text given at once.
pub(crate) const TEXT: usize = 20_000;

/* API STRUCTURES */

/// Some of the parts of a file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Opening {
    /// The part to read on from, from 1, if there are more.
    pub(crate) next: Option<usize>,
    /// What the file is, and how many parts it has, as `PDF, 3 page(s)`.
    pub(crate) about: String,
    /// What its parts are called.
    pub(crate) unit: String,
    /// The text of each part, under a heading.
    pub(crate) text: String,
}

/* IMPLEMENTATIONS */

/// Says, on the standard output, what the file on the standard input holds
/// from part `from` on, counted from 1: what [`opened`] runs this program
/// for.
pub fn answer(from: usize) -> Result<()> {
    let said = Opening::of(given()?, from).map_or(Value::Null, |opening| {
        json!({
            "about": opening.about,
            "next": opening.next,
            "unit": opening.unit,
            "text": opening.text,
        })
    });
    say(&said);
    Ok(())
}

/// What the PDF or EPUB in `bytes` holds from part `from` on, counted from
/// 1, as far as is given at once; an error if it is damaged, or takes more
/// time or memory than a file should.
pub(crate) fn opened(bytes: Vec<u8>, from: usize) -> Result<Opening> {
    within(bytes, from, (MEMORY, TIME))
}

impl Opening {
    /// What the file in `bytes` holds from part `from` on, counted from 1,
    /// if it can be read.
    fn of(bytes: Vec<u8>, from: usize) -> Option<Self> {
        let media = Hash::of(&bytes);
        let book = Tome::open(bytes, media)?;
        let (kind, unit) = book.kind();
        let count = book.len();
        let mut text = String::new();
        let shown = (from..=count)
            .take_while(|n| {
                let more = text.len() < TEXT;
                if more {
                    text.push_str(&format!("\n--- {unit} {n} ---\n"));
                    text.push_str(&book.text(n - 1));
                }
                more
            })
            .count();
        let next = from + shown;
        Some(Self {
            about: format!("{kind}, {count} {unit}(s)"),
            next: (next <= count).then_some(next),
            unit: unit.to_owned(),
            text,
        })
    }

    /// What `said`, as [`answer`] says it, holds.
    fn said(said: &Value) -> Option<Self> {
        let named = |name: &str| {
            said[name]
                .as_str()
                .map(str::to_owned)
        };
        Some(Self {
            next: said["next"]
                .as_u64()
                .map(|next| next as usize),
            about: named("about")?,
            unit: named("unit")?,
            text: named("text")?,
        })
    }
}

/* Utilities for opener */

/// As [`opened`], but within `memory` and `time`.
fn within(
    bytes: Vec<u8>,
    from: usize,
    (memory, time): (u64, Duration),
) -> Result<Opening> {
    let chore = Chore {
        test: "opener::test::says_what_it_is_given",
        args: ["open", &from.to_string()],
        memory,
        time,
    };
    chore
        .done(bytes)?
        .and_then(|said| Opening::said(&said))
        .context("It is damaged: it cannot be read.")
}

#[cfg(test)]
mod test {
    use super::*;

    use std::env;

    use crate::book::test::printed;

    #[test]
    #[ignore = "it is run by the others, as a program of its own"]
    fn says_what_it_is_given() {
        let from = env::var("GIVEN").unwrap();
        answer(from.parse().unwrap()).unwrap();
    }

    #[test]
    fn a_file_is_read_in_a_program_of_its_own_part_by_part() {
        let bytes = printed(&["Rivers end."; 1_000]);
        let first = opened(bytes.clone(), 1).unwrap();
        assert_eq!(first.about, "PDF, 1000 page(s)");
        let start = "\n--- page 1 ---\nRivers end.\n--- page 2";
        assert!(first.text.starts_with(start));
        let next = first.next.unwrap();
        assert!((500..1_000).contains(&next), "{next}");
        let rest = opened(bytes.clone(), next).unwrap();
        let start = format!("\n--- page {next} ---\nRivers end.");
        assert!(rest.text.starts_with(&start));
        assert!(
            rest.text
                .ends_with("page 1000 ---\nRivers end.")
        );
        assert_eq!((rest.next, rest.unit.as_str()), (None, "page"));
        assert_eq!(opened(bytes, 1_001).unwrap().text, "");
        let why = opened(b"%PDF-1.7 no more".to_vec(), 1).unwrap_err();
        assert!(why.to_string().contains("damaged"), "{why}");
    }

    #[test]
    fn a_file_that_takes_too_much_is_given_up() {
        let bytes = printed(&["Rivers end."; 1_000]);
        let why = |limits| {
            within(bytes.clone(), 1, limits)
                .unwrap_err()
                .to_string()
        };
        assert!(why((0, TIME)).contains("too much memory"));
        assert!(why((MEMORY, Duration::ZERO)).contains("too much time"));
    }
}
