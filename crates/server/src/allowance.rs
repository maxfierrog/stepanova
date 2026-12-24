//! # Allowance Module
//!
//! How much one question may do with the library and the web, whatever a text
//! read for it talks the model into: how many documents it files and
//! describes, how much room the files take, and how many addresses it reads.
//! An address says something to whoever is there, so a long one is only read
//! if the question met it, in a page or a document: what is made up has room
//! for the words of a search, and not for a page of the library.

use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use anyhow::Result;
use anyhow::bail;

use crate::agent::Part;
use crate::locked;

/* CONSTANTS */

/// The most documents a question files, and the most bytes in them all.
const FILED: usize = 10;
const STORED: usize = 200 << 20;
/// The most documents it describes, and the most addresses it reads.
const DESCRIBED: usize = 100;
const READ: usize = 100;
/// The longest address, and the longest that no text it read has.
const ADDRESS: usize = 2_000;
const FREE: usize = 300;
/// How much of a long address may go before its first slash, and the most
/// bytes kept of those met.
const HOST: usize = 100;
const MET: usize = 4 << 20;

/* API STRUCTURES */

/// What a question did so far of what it may do only so much.
#[derive(Default)]
pub(crate) struct Allowance {
    described: AtomicUsize,
    stored: AtomicUsize,
    filed: AtomicUsize,
    read: AtomicUsize,
    /// The long addresses in what it read, each on a line.
    met: Mutex<String>,
}

/* IMPLEMENTATIONS */

impl Allowance {
    /// Counts a document of `bytes` bytes filed, unless it is one too many.
    pub(crate) fn files(&self, bytes: usize) -> Result<()> {
        if !takes(&self.stored, bytes, STORED) {
            bail!("One question adds at most {} MB.", STORED >> 20);
        }
        if !takes(&self.filed, 1, FILED) {
            bail!("One question adds at most {FILED} documents.");
        }
        Ok(())
    }

    /// Counts a document described, unless it is one too many.
    pub(crate) fn describes(&self) -> Result<()> {
        if !takes(&self.described, 1, DESCRIBED) {
            bail!("One question describes at most {DESCRIBED} documents.");
        }
        Ok(())
    }

    /// Counts `url` read, unless it is one too many, or longer than one may
    /// be made up.
    pub(crate) fn reads(&self, url: &str) -> Result<()> {
        if url.len() > ADDRESS {
            bail!("No address may be longer than {ADDRESS} characters.");
        }
        if url.len() > FREE && !self.knows(url) {
            bail!(
                "An address of more than {FREE} characters is read only as a \
                 page or a document gave it: read what names it first."
            );
        }
        if !takes(&self.read, 1, READ) {
            bail!(
                "One question reads at most {READ} addresses: answer from \
                 what you have."
            );
        }
        Ok(())
    }

    /// Takes in the long addresses in `parts`, which the model is given.
    pub(crate) fn meets(&self, parts: &[Part]) {
        let mut met = locked(&self.met);
        parts
            .iter()
            .filter_map(|part| match part {
                Part::Text(text) => Some(text),
                Part::Image(_) => None,
            })
            .flat_map(|text| text.split_whitespace())
            .filter(|word| word.len() > FREE - HOST && word.contains('/'))
            .for_each(|word| {
                if met.len() + word.len() < MET {
                    met.push_str(word);
                    met.push('\n');
                }
            });
    }

    /// Whether what it read gives `url`, whole or from its first slash on.
    fn knows(&self, url: &str) -> bool {
        let url = url
            .split('#')
            .next()
            .unwrap_or(url);
        let start = url
            .find("://")
            .map_or(0, |at| at + 3);
        let past = url[start..]
            .find('/')
            .map(|at| start + at)
            .filter(|at| *at <= HOST)
            .map(|at| &url[at..]);
        let met = locked(&self.met);
        met.contains(past.unwrap_or(url))
    }
}

/// Counts `more` as `taken`, unless that would be more than `most`.
fn takes(taken: &AtomicUsize, more: usize, most: usize) -> bool {
    let sum = |taken: usize| {
        taken
            .checked_add(more)
            .filter(|sum| *sum <= most)
    };
    taken
        .try_update(Ordering::Relaxed, Ordering::Relaxed, sum)
        .is_ok()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_long_address_is_read_only_as_something_gave_it() {
        let allowance = Allowance::default();
        let long = "notes".repeat(80);
        let url = |host: &str| format!("https://{host}/a?q={long}");
        assert!(
            allowance
                .reads("https://a.org/a?q=rivers")
                .is_ok()
        );
        assert!(
            allowance
                .reads(&url("a.org"))
                .is_err(),
            "made up"
        );
        let page = format!("full (/a?q={long}) text");
        allowance.meets(&[Part::Text(page)]);
        assert!(
            allowance
                .reads(&url("a.org"))
                .is_ok(),
            "as the page has it"
        );
        assert!(
            allowance
                .reads(&url(&"b.".repeat(60)))
                .is_err()
        );
        assert!(
            allowance
                .reads(&format!("{}x", url("a.org")))
                .is_err()
        );
        let whole = format!("https://a.org/{}", "x".repeat(ADDRESS));
        allowance.meets(&[Part::Text(whole.clone())]);
        assert!(
            allowance.reads(&whole).is_err(),
            "too long for any"
        );
    }

    #[test]
    fn a_question_does_so_much_and_no_more() {
        let allowance = Allowance::default();
        let done = |more: &dyn Fn() -> Result<()>| {
            (0..1_000)
                .take_while(|_| more().is_ok())
                .count()
        };
        assert_eq!(done(&|| allowance.reads("https://a.org")), READ);
        assert_eq!(done(&|| allowance.describes()), DESCRIBED);
        assert_eq!(done(&|| allowance.files(1)), FILED);
        let heavy = Allowance::default();
        assert_eq!(done(&|| heavy.files(STORED / 2)), 2);
        let heavy = Allowance::default();
        assert!(heavy.files(STORED - 1).is_ok());
        assert_eq!(done(&|| heavy.files(2)), 0);
        assert_eq!(
            done(&|| heavy.files(0)),
            FILED - 1,
            "what was refused counts for nothing"
        );
    }
}
