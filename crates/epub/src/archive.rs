//! # Archive Module
//!
//! The files an EPUB holds, which is a zip archive: a list of its files at
//! its end says where in it each starts. Each is read by its name and only
//! as far as it may go, and all of them together too, so that one made to
//! swell when it is unpacked fills no memory. What an EPUB never uses, such
//! as archives of more than four gigabytes, is not read.

use std::collections::HashMap;
use std::io::Read;

use flate2::Crc;
use flate2::read::DeflateDecoder;

use crate::book::Fault;

/* CONSTANTS */

/// The most that is unpacked of one file, in bytes.
const MOST: u64 = 32 << 20;
/// The most that is unpacked of all, however often each is read, in bytes.
const ALL: u64 = 256 << 20;
/// How much of a file its start is, in bytes.
const FIRST: u64 = 64 << 10;
/// What the list of files ends with, its length, and the longest remark
/// that may follow it.
const END: &[u8] = b"PK\x05\x06";
const TAIL: usize = 22;
const REMARK: usize = 65_535;
/// What an entry of the list starts with, and how long it is without its
/// name.
const ENTRY: &[u8] = b"PK\x01\x02";
const LISTED: usize = 46;
/// What a file starts with, and how long that is without its name.
const START: &[u8] = b"PK\x03\x04";
const HEADED: usize = 30;

/* API STRUCTURES */

/// The files of an archive, and how much more of them may be unpacked.
pub(crate) struct Archive<'a> {
    files: HashMap<String, File>,
    bytes: &'a [u8],
    left: u64,
}

/* STRUCTURES */

/// A file as the list has it: where it starts, how long it is packed, how
/// it is packed, whether it is locked, and the sum of what it holds.
#[derive(Clone, Copy, Debug)]
struct File {
    start: usize,
    packed: usize,
    way: u16,
    locked: bool,
    sum: u32,
}

/* IMPLEMENTATIONS */

impl<'a> Archive<'a> {
    /// The archive in `bytes`.
    pub(crate) fn open(bytes: &'a [u8]) -> Result<Self, Fault> {
        let from = bytes
            .len()
            .saturating_sub(TAIL + REMARK);
        let end = bytes[from..]
            .windows(END.len())
            .rposition(|part| part == END)
            .map(|at| &bytes[from + at..])
            .ok_or(Fault::Foreign)?;
        let count = short(end, 10).ok_or(Fault::Foreign)?;
        let list = long(end, 16).ok_or(Fault::Foreign)?;
        let mut rest = bytes
            .get(list..)
            .ok_or(Fault::Foreign)?;
        let files = (0..count)
            .map_while(|_| {
                let (name, file, size) = listed(rest)?;
                rest = &rest[size..];
                Some((name, file))
            })
            .collect();
        Ok(Self {
            left: ALL,
            files,
            bytes,
        })
    }

    /// What file `name` holds; nothing if it is not there, cannot be
    /// unpacked, or is too large.
    pub(crate) fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        let (held, whole) = self.unpacked(name, MOST)?;
        let mut sum = Crc::new();
        sum.update(&held);
        let sound = whole && sum.sum() == self.files.get(name)?.sum;
        sound.then_some(held)
    }

    /// What file `name` starts with, whole if it is short.
    pub(crate) fn start(&mut self, name: &str) -> Option<Vec<u8>> {
        Some(self.unpacked(name, FIRST)?.0)
    }

    /// At most `most` bytes of what file `name` holds, from its start, and
    /// whether that is all.
    fn unpacked(&mut self, name: &str, most: u64) -> Option<(Vec<u8>, bool)> {
        let file = *self.files.get(name)?;
        let packed = file.within(self.bytes)?;
        let most = most.min(self.left);
        let mut held = Vec::new();
        let read = match file.way {
            0 => packed
                .take(most + 1)
                .read_to_end(&mut held),
            8 => DeflateDecoder::new(packed)
                .take(most + 1)
                .read_to_end(&mut held),
            _ => return None,
        };
        let whole = read.is_ok() && held.len() as u64 <= most;
        held.truncate(most as usize);
        self.left -= held.len() as u64;
        Some((held, whole))
    }
}

impl File {
    /// What it is packed as, in the archive's `bytes`, if it is not locked.
    fn within<'a>(&self, bytes: &'a [u8]) -> Option<&'a [u8]> {
        let head = bytes.get(self.start..)?;
        if self.locked || !head.starts_with(START) {
            return None;
        }
        let from = HEADED + short(head, 26)? + short(head, 28)?;
        head.get(from..from.checked_add(self.packed)?)
    }
}

/// The first entry of `list`: the file's name, the file, and how long the
/// entry is.
fn listed(list: &[u8]) -> Option<(String, File, usize)> {
    if !list.starts_with(ENTRY) {
        return None;
    }
    let named = short(list, 28)?;
    let size = LISTED + named + short(list, 30)? + short(list, 32)?;
    let name = list
        .get(..size)?
        .get(LISTED..LISTED + named)?;
    let file = File {
        locked: short(list, 8)? & 1 != 0,
        way: short(list, 10)? as u16,
        sum: long(list, 16)? as u32,
        packed: long(list, 20)?,
        start: long(list, 42)?,
    };
    Some((
        String::from_utf8_lossy(name).into_owned(),
        file,
        size,
    ))
}

/// The two bytes of `bytes` at `at`, as a number.
fn short(bytes: &[u8], at: usize) -> Option<usize> {
    let part = bytes.get(at..)?.first_chunk()?;
    Some(usize::from(u16::from_le_bytes(*part)))
}

/// The four bytes of `bytes` at `at`, as a number.
fn long(bytes: &[u8], at: usize) -> Option<usize> {
    let part = bytes.get(at..)?.first_chunk()?;
    Some(u32::from_le_bytes(*part) as usize)
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::pack::pack;

    #[test]
    fn files_are_read_by_name() {
        let bytes = pack(&[("a/b.txt", b"held"), ("c", b"")]);
        let mut archive = Archive::open(&bytes).unwrap();
        assert_eq!(archive.read("a/b.txt").unwrap(), b"held");
        assert_eq!(archive.read("c").unwrap(), b"");
        assert_eq!(archive.read("../a/b.txt"), None);
        assert_eq!(archive.start("a/b.txt").unwrap(), b"held");
        let remarked = [&bytes[..], b"a remark"].concat();
        let mut archive = Archive::open(&remarked).unwrap();
        assert!(archive.read("c").is_some());
    }

    #[test]
    fn what_swells_is_not_unpacked() {
        let zeros = vec![0; MOST as usize + 1];
        let bytes = pack(&[("bomb", &zeros), ("fits", &zeros[1..])]);
        assert!(bytes.len() < 1 << 20, "a small file");
        let mut archive = Archive::open(&bytes).unwrap();
        assert_eq!(archive.read("bomb"), None);
        assert!(archive.read("fits").is_some());
        let again = (0..20)
            .filter(|_| archive.read("fits").is_some())
            .count();
        assert!(again < 8, "nor again and again: {again}");
        let mut archive = Archive::open(&bytes).unwrap();
        let starts = (0..100).filter_map(|_| archive.start("bomb"));
        assert!(
            starts
                .map(|start| start.len())
                .all(|size| size == FIRST as usize)
        );
        assert!(archive.read("fits").is_some(), "they cost little");
    }

    #[test]
    fn a_damaged_archive_is_read_no_further() {
        let bytes = pack(&[("a", &[7; 5000]), ("b", b"held")]);
        let foreign = |bytes: &[u8]| Archive::open(bytes).err();
        assert_eq!(foreign(b"PK no archive"), Some(Fault::Foreign));
        assert_eq!(foreign(b""), Some(Fault::Foreign));
        (0..bytes.len()).for_each(|at| {
            let mut bytes = bytes.clone();
            bytes[at] ^= 0xff;
            if let Ok(mut archive) = Archive::open(&bytes) {
                let held = archive.read("a");
                assert!(held.is_none_or(|held| held == [7; 5000]));
            }
            if let Ok(mut archive) = Archive::open(&bytes[..at]) {
                archive.read("b");
            }
        });
    }
}
