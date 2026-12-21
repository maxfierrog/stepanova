//! # Journal Module
//!
//! The edits made to a document since its last checkpoint, appended as
//! records to segment files named by the sequence number of their first
//! record. A record is `[len u32 LE][check 8 B][seq varint][edit]`: `len`
//! counts what follows the check, and the check is the start of its BLAKE3
//! hash. A crash mid-write leaves a torn record at the end; replay stops at
//! the first record that does not check out and cuts the segment there.

use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io;
use std::io::ErrorKind;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

use stepanova_core::codec::Reader;
use stepanova_core::codec::Writer;
use stepanova_core::hash::Hash;

use crate::os::log::say;

/* CONSTANTS */

const CHECK: usize = 8;
const LEN: usize = 4;

/* TYPE ALIASES */

/// A journal record: its sequence number and its sealed edit.
pub(crate) type Record = (u64, Vec<u8>);

/* ENUMERATIONS */

/// How a journal segment ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// With a damaged frame and more bytes after it.
    Damaged,
    /// After its last whole frame.
    Whole,
    /// With a frame cut short by the end of the file.
    Torn,
}

/* API STRUCTURES */

/// The journal of one document.
#[derive(Debug)]
pub(crate) struct Journal {
    file: Option<File>,
    dir: PathBuf,
    dirty: bool,
}

/* IMPLEMENTATIONS */

impl Journal {
    /// The journal kept in `dir`.
    pub(crate) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            dirty: false,
            file: None,
        }
    }

    /// Appends record `seq`, opening a new segment if none is open. The
    /// bytes reach the kernel at once; [`Self::sync`] makes them durable. A
    /// write that fails part way (a full disk) is cut back off, and the
    /// segment stays open, so no torn record sits between whole ones and
    /// hides the records after it from replay.
    pub(crate) fn append(&mut self, seq: u64, record: &[u8]) -> io::Result<()> {
        let mut file = match self.file.take() {
            Some(file) => file,
            None => self.segment(seq)?,
        };
        let end = file.metadata()?.len();
        let written = file.write_all(&frame(seq, record));
        if written.is_err() {
            let _ = file.set_len(end);
        }
        self.file = Some(file);
        written?;
        self.dirty = true;
        Ok(())
    }

    /// Makes every appended record durable.
    pub(crate) fn sync(&mut self) -> io::Result<()> {
        if let (true, Some(file)) = (self.dirty, &self.file) {
            file.sync_data()?;
        }
        self.dirty = false;
        Ok(())
    }

    /// Closes the open segment, so the next record starts a new one.
    pub(crate) fn roll(&mut self) -> io::Result<()> {
        self.sync()?;
        self.file = None;
        Ok(())
    }

    /// Deletes every segment. Call it after [`Self::roll`], once a
    /// checkpoint holds all their records.
    pub(crate) fn prune(&self) -> io::Result<()> {
        segments(&self.dir)?
            .into_iter()
            .try_for_each(fs::remove_file)
    }

    /// The records in `dir` numbered after `after`, in order, cutting off a
    /// torn tail.
    pub(crate) fn replay(
        dir: &Path,
        after: u64,
    ) -> io::Result<(Vec<Record>, bool)> {
        let paths = segments(dir)?;
        let mut out = Vec::new();
        let mut rest = false;
        for (n, path) in paths.iter().enumerate() {
            let (records, end) = read(path)?;
            out.extend(records);
            if end != End::Whole {
                rest = end == End::Damaged || n + 1 < paths.len();
                break;
            }
        }
        out.retain(|(seq, _)| *seq > after);
        Ok((out, rest))
    }
}

/* Utilities for Journal */

impl Journal {
    /// A new segment for records from `seq`. The journal's directory is
    /// made if missing, but never its document's: a journal cannot bring a
    /// deleted or half-made document back.
    fn segment(&self, seq: u64) -> io::Result<File> {
        match fs::create_dir(&self.dir) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
            Err(_) => {},
            Ok(()) => File::open(
                self.dir
                    .parent()
                    .unwrap_or(&self.dir),
            )?
            .sync_all()?,
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join(format!("{seq:020}")))?;
        File::open(&self.dir)?.sync_all()?;
        Ok(file)
    }
}

fn segments(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(Vec::new());
    };
    let mut paths = entries
        .map(|entry| entry.map(|e| e.path()))
        .collect::<io::Result<Vec<PathBuf>>>()?;
    paths.sort();
    Ok(paths)
}

/// The whole records of the segment at `path`, and how it ends. A torn
/// write, a last frame cut short by the end of the file, is cut off; it
/// stays if the cut cannot be written, as on a read-only disk. A damaged
/// frame with more after it is left as it is.
fn read(path: &Path) -> io::Result<(Vec<Record>, End)> {
    let bytes = fs::read(path)?;
    let (records, good) = parse(&bytes);
    let rest = &bytes[good..];
    let end = match rest {
        [] => End::Whole,
        _ if torn(rest) => End::Torn,
        _ => End::Damaged,
    };
    if end == End::Torn {
        let cut = OpenOptions::new()
            .write(true)
            .open(path)
            .and_then(|file| file.set_len(good as u64));
        if let Err(e) = cut {
            say(format_args!(
                "stepanova: journal: torn tail kept: {e}"
            ));
        }
    }
    Ok((records, end))
}

/// Whether `rest`, all that follows a segment's last whole frame, is a
/// frame cut short by the end of the file.
fn torn(rest: &[u8]) -> bool {
    let short = rest
        .get(..LEN)
        .and_then(|b| b.try_into().ok())
        .is_none_or(|len| {
            LEN + CHECK + u32::from_le_bytes(len) as usize > rest.len()
        });
    short && (1..rest.len()).all(|at| next(&rest[at..]).is_none())
}

fn frame(seq: u64, record: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.uint(seq);
    w.raw(record);
    let body = w.finish();
    let len = (body.len() as u32).to_le_bytes();
    let check = Hash::of(&body);
    [&len[..], &check.bytes()[..CHECK], &body].concat()
}

fn parse(bytes: &[u8]) -> (Vec<Record>, usize) {
    let mut records = Vec::new();
    let mut at = 0;
    while let Some((record, used)) = next(&bytes[at..]) {
        records.push(record);
        at += used;
    }
    (records, at)
}

fn next(bytes: &[u8]) -> Option<(Record, usize)> {
    let len = u32::from_le_bytes(bytes.get(..LEN)?.try_into().ok()?) as usize;
    let check = bytes.get(LEN..LEN + CHECK)?;
    let body = bytes.get(LEN + CHECK..LEN + CHECK + len)?;
    if Hash::of(body).bytes()[..CHECK] != *check {
        return None;
    }
    let mut r = Reader::new(body);
    let seq = r.uint().ok()?;
    Some(((seq, r.rest().to_vec()), LEN + CHECK + len))
}

#[cfg(test)]
mod test {
    use super::*;

    use std::env;
    use std::process;

    fn dir(name: &str) -> PathBuf {
        let dir =
            env::temp_dir().join(format!("journal-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn records_replay_in_order_after_a_point() {
        let dir = dir("order");
        let mut journal = Journal::new(&dir);
        (1..=3).for_each(|seq| {
            journal
                .append(seq, &[seq as u8; 5])
                .unwrap()
        });
        journal.roll().unwrap();
        journal.append(4, b"four").unwrap();
        journal.sync().unwrap();
        let (records, _) = Journal::replay(&dir, 1).unwrap();
        let seqs: Vec<u64> = records
            .iter()
            .map(|(s, _)| *s)
            .collect();
        assert_eq!(seqs, vec![2, 3, 4]);
        assert_eq!(records[2].1, b"four");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_torn_tail_is_cut_off() {
        let dir = dir("torn");
        let mut journal = Journal::new(&dir);
        journal
            .append(1, b"whole")
            .unwrap();
        journal
            .append(2, b"torn record")
            .unwrap();
        journal.sync().unwrap();
        let path = segments(&dir).unwrap()[0].clone();
        let size = fs::metadata(&path).unwrap().len();
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(size - 3)
            .unwrap();
        let (records, rest) = Journal::replay(&dir, 0).unwrap();
        assert_eq!(records, vec![(1, b"whole".to_vec())]);
        assert!(!rest, "a cut tail leaves nothing unread");
        assert!(fs::metadata(&path).unwrap().len() < size - 3);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn damage_to_a_length_mid_segment_is_kept_and_reported() {
        let dir = dir("length");
        let mut journal = Journal::new(&dir);
        journal.append(1, b"one").unwrap();
        journal.append(2, b"two").unwrap();
        journal
            .append(3, b"three")
            .unwrap();
        journal.sync().unwrap();
        let path = segments(&dir).unwrap()[0].clone();
        let mut bytes = fs::read(&path).unwrap();
        let second = frame(1, b"one").len();
        bytes[second + 3] ^= 0x01;
        fs::write(&path, &bytes).unwrap();
        let (records, rest) = Journal::replay(&dir, 0).unwrap();
        let after = fs::read(&path).unwrap().len();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(records, vec![(1, b"one".to_vec())]);
        assert_eq!(after, bytes.len(), "nothing cut");
        assert!(rest, "something is left unread");
    }

    #[test]
    fn damage_mid_segment_is_kept_and_reported() {
        let dir = dir("damaged");
        let mut journal = Journal::new(&dir);
        journal.append(1, b"one").unwrap();
        journal.append(2, b"two").unwrap();
        journal
            .append(3, b"three")
            .unwrap();
        journal.sync().unwrap();
        let path = segments(&dir).unwrap()[0].clone();
        let mut bytes = fs::read(&path).unwrap();
        let second = frame(1, b"one").len() + LEN;
        bytes[second] ^= 0xff;
        fs::write(&path, &bytes).unwrap();
        let (records, rest) = Journal::replay(&dir, 0).unwrap();
        assert_eq!(records, vec![(1, b"one".to_vec())]);
        assert!(rest, "something is left unread");
        assert_eq!(fs::read(&path).unwrap(), bytes, "nothing cut");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pruning_drops_closed_segments() {
        let dir = dir("prune");
        let mut journal = Journal::new(&dir);
        journal.append(1, b"one").unwrap();
        journal.roll().unwrap();
        journal.prune().unwrap();
        assert!(
            Journal::replay(&dir, 0)
                .unwrap()
                .0
                .is_empty()
        );
        let _ = fs::remove_dir_all(dir);
    }
}
