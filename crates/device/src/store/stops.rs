//! # Stops Module
//!
//! What the device was at when it stopped: a file that crashes whatever
//! draws or reads it is to do so twice, not at every start. Each kind of
//! such work has a file of lines, one for each time a thing was begun and
//! did not end. It is written before the work begins, so it is down whatever
//! that does to the process; it is a few bytes, and needs no sync to outlive
//! one.

use std::fmt::Display;
use std::fs;
use std::io;
use std::path::PathBuf;

use crate::os::log::say;
use crate::store::docs::Store;

/* CONSTANTS */

/// The file of the documents whose previews are being drawn, and the one in
/// which older builds listed those never drawn again.
const COVERING: &str = "covering";
const COVERLESS: &str = "coverless";
/// That of the books' files being read for what they say of themselves.
const READING: &str = "reading";
/// How often a thing may stop the device.
const STOPS: usize = 2;

/* API STRUCTURES */

/// The things of one kind begun and not ended, in the file it names.
#[derive(Clone)]
pub(crate) struct Stops(PathBuf);

/* IMPLEMENTATIONS */

impl Stops {
    /// Notes that `thing` is begun. Whether it may be: not once that stopped
    /// the device twice.
    pub(crate) fn begun(&self, thing: impl Display) -> bool {
        let thing = thing.to_string();
        let mut begun = self.lines();
        let times = begun
            .iter()
            .filter(|begun| **begun == thing)
            .count();
        if times >= STOPS {
            say!("store: {thing} stopped two runs; it is left alone");
            return false;
        }
        begun.push(thing);
        let _ = self.keep(&begun);
        true
    }

    /// Notes that `thing` ended, and the device goes on.
    pub(crate) fn ended(&self, thing: impl Display) {
        let thing = thing.to_string();
        let mut begun = self.lines();
        begun.retain(|begun| *begun != thing);
        let _ = self.keep(&begun);
    }
}

impl Store {
    /// The previews being drawn, of documents.
    pub(crate) fn covering(&self) -> Stops {
        let covering = Stops(self.root.join(COVERING));
        let never = Stops(self.root.join(COVERLESS));
        let listed = never.lines();
        let all = [covering.lines(), listed.clone(), listed].concat();
        if never.0.exists() && covering.keep(&all).is_ok() {
            let _ = fs::remove_file(never.0);
        }
        covering
    }

    /// The files of books being read.
    pub(crate) fn reading(&self) -> Stops {
        Stops(self.root.join(READING))
    }
}

/* Utilities for Stops */

impl Stops {
    fn lines(&self) -> Vec<String> {
        fs::read_to_string(&self.0)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Has the file hold `lines`, or what it held, should they not fit.
    fn keep(&self, lines: &[String]) -> io::Result<()> {
        let tmp = self.0.with_extension("tmp");
        fs::write(&tmp, lines.join("\n"))?;
        fs::rename(tmp, &self.0)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use tempfile::tempdir;

    #[test]
    fn what_stopped_two_runs_is_begun_no_more() {
        let dir = tempdir().unwrap();
        let reading = || {
            Store::open(dir.path())
                .unwrap()
                .reading()
        };
        let begun = |thing| reading().begun(thing);
        assert!(begun("bad"));
        reading().ended("bad");
        assert!(
            begun("bad") && begun("good"),
            "it ended in between"
        );
        assert!(begun("bad"), "one stop is forgiven");
        assert!(!begun("bad") && !begun("bad"), "two are not");
        assert!(begun("good"), "another is begun all the same");
        fs::create_dir(dir.path().join("reading.tmp")).unwrap();
        reading().ended("bad");
        assert!(
            !begun("bad"),
            "what cannot be written is as it was"
        );
    }

    #[test]
    fn what_an_older_build_drew_no_more_stays_undrawn() {
        let dir = tempdir().unwrap();
        let file = |name| dir.path().join(name);
        let covering = || {
            Store::open(dir.path())
                .unwrap()
                .covering()
        };
        fs::write(file(COVERLESS), "bad\nworse\n").unwrap();
        fs::write(file(COVERING), "late").unwrap();
        let begun = |thing| covering().begun(thing);
        assert!(!begun("bad") && !begun("worse"));
        assert!(!file(COVERLESS).exists(), "it is taken in");
        assert!(!begun("bad"), "for good");
        assert!(begun("late"), "that stopped it once");
        assert!(!begun("late"));
    }
}
