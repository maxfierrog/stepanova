//! # Room Module
//!
//! What the store does when it cannot write. A checkpoint, a new document
//! and a deletion all need room before they free any, so a full disk would
//! let nothing be saved nor deleted: one that finds no room has the disk
//! swept, and a reserve set aside for this given up, and is tried once
//! more. What cannot be saved even so, or for another reason, is held here,
//! as the app may show it no longer: the document opens as it was written,
//! and is saved once it can be, tried after longer and longer waits. So are
//! the small files that say how the tablet is set, such as its profile.

use anyhow::Error;
use anyhow::Result;
use anyhow::bail;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Meta;

use std::fs;
use std::fs::File;
use std::io;
use std::io::ErrorKind;
use std::mem;
use std::time::Duration;
use std::time::Instant;

use stepanova_core::objects::replace;

use crate::os::log::say;
use crate::ports::Report;
use crate::store::docs::Loaded;
use crate::store::docs::Store;
use crate::store::docs::Why;

/* CONSTANTS */

/// The file set aside for its room, and the bytes it takes: enough for a
/// checkpoint of a long note.
const RESERVE: (&str, usize) = ("reserve", 4 << 20);
/// The wait before what could not be saved is tried again, twice as long
/// each time, up to a limit.
const SOON: Duration = Duration::from_secs(5);
const LONG: Duration = Duration::from_secs(300);

/* API STRUCTURES */

/// What could not be saved of a document: all it holds, as of journal
/// record `seq`, and its entry if the document itself could not be made.
pub(super) struct Unsaved {
    pub(super) entry: Option<Meta>,
    pub(super) tree: Tree,
    pub(super) next: u64,
    pub(super) seq: u64,
}

/* IMPLEMENTATIONS */

impl Store {
    /// Does `act`; and, if the disk has no room for it, once more after a
    /// sweep, in the room of the reserve.
    pub(crate) fn roomy<T>(
        &mut self,
        act: impl Fn(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let done = act(self);
        if !done.as_ref().is_err_and(full) {
            return done;
        }
        self.clear();
        act(self)
    }

    /// Makes what room there is to make: sweeps the disk, and gives up the
    /// reserve.
    pub(crate) fn clear(&mut self) {
        self.sweep();
        let _ = fs::remove_file(self.root.join(RESERVE.0));
        self.untidy = true;
    }

    /// Sets the reserve aside again, if it was given up and has room.
    pub(super) fn reserve(&self) {
        let (name, size) = RESERVE;
        let path = self.root.join(name);
        let there = fs::metadata(&path).map_or(0, |file| file.len());
        if there == size as u64 {
            return;
        }
        if let Err(e) = fs::write(&path, vec![0; size]) {
            say!("store: no room set aside: {e}");
            let _ = fs::remove_file(&path);
        }
    }

    /// Checkpoints `doc` as `unsaved` holds it, or makes it, if it could
    /// not be made before. What cannot be saved is held, to be tried again.
    pub(super) fn save(&mut self, doc: DocID, unsaved: Unsaved) -> Result<()> {
        let held = self.unsaved.remove(&doc);
        let entry = unsaved
            .entry
            .or(held.and_then(|held| held.entry));
        let unsaved = Unsaved { entry, ..unsaved };
        if unsaved.entry.is_none() && !self.exists(doc) {
            bail!("There is no document {doc} to save.");
        }
        self.guard(Why::Undo(doc), unsaved.tree.sourced());
        let saved = self.roomy(|store| store.write(doc, &unsaved));
        if let Err(e) = &saved {
            self.hoard(doc, unsaved, e);
        }
        saved
    }

    /// Writes what `unsaved` holds of `doc`.
    fn write(&mut self, doc: DocID, unsaved: &Unsaved) -> Result<()> {
        let Unsaved {
            entry, tree, next, ..
        } = unsaved;
        let seq = unsaved.seq;
        match entry {
            Some(meta) if !self.exists(doc) => {
                let content = Doc::from(tree.clone(), *next)?;
                self.found((doc, seq), meta, &content)?;
                self.unblock(doc, seq);
                Ok(())
            },
            _ => self.checkpoint(doc, seq, tree, *next),
        }
    }

    /// Holds what is `unsaved` of `doc` as writing it failed with `e`,
    /// unless it could never be written. A document that could not be made
    /// has no journal either, so the app is told.
    fn hoard(&mut self, doc: DocID, unsaved: Unsaved, e: &Error) {
        if !e
            .chain()
            .any(|cause| cause.is::<io::Error>())
        {
            return;
        }
        if !self.exists(doc) {
            self.block(doc, e);
        }
        self.unsaved.insert(doc, unsaved);
        self.soon();
    }

    /// Has what is held tried again soon, unless it already is to be.
    fn soon(&mut self) {
        self.retrying
            .get_or_insert_with(|| (Instant::now() + SOON, SOON));
    }

    /// Has root file `name` hold `bytes`, or be gone if there are none. What
    /// cannot be written is held, in place of any held before, to be tried
    /// again.
    pub(super) fn keep(
        &mut self,
        name: &'static str,
        bytes: Option<Vec<u8>>,
    ) -> Result<()> {
        let kept = self.roomy(|store| store.lay(name, bytes.as_deref()));
        self.unkept.remove(name);
        if kept.is_err() {
            self.unkept.insert(name, bytes);
            self.soon();
        }
        kept
    }

    /// Writes `bytes` as root file `name`, or removes it if there are none.
    fn lay(&self, name: &str, bytes: Option<&[u8]>) -> Result<()> {
        let path = self.root.join(name);
        if let Some(bytes) = bytes {
            return Ok(replace(&path, bytes)?);
        }
        match fs::remove_file(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            gone => Ok(gone.and_then(|()| File::open(&self.root)?.sync_all())?),
        }
    }

    /// Tries once more to save what is held of `doc`, if anything is.
    pub(super) fn rescue(&mut self, doc: DocID) {
        let Some(unsaved) = self.unsaved.remove(&doc) else {
            return;
        };
        if let Err(e) = self.save(doc, unsaved) {
            say!("store: {doc} is not saved yet: {e:#}");
        }
    }

    /// Tries once more to save all that is held, and sets when to again.
    pub(super) fn retry(&mut self) {
        let docs: Vec<DocID> = self
            .unsaved
            .keys()
            .copied()
            .collect();
        docs.into_iter()
            .for_each(|doc| self.rescue(doc));
        mem::take(&mut self.unkept)
            .into_iter()
            .for_each(|(name, bytes)| {
                if let Err(e) = self.keep(name, bytes) {
                    say!("store: {name} is not saved yet: {e:#}");
                }
            });
        let wait = self
            .retrying
            .take()
            .map_or(SOON, |(_, wait)| LONG.min(wait * 2));
        let done = self.unsaved.is_empty() && self.unkept.is_empty();
        self.retrying = (!done).then(|| (Instant::now() + wait, wait));
    }

    /// What is held of `doc`, if it still cannot be saved.
    pub(super) fn unsaved(&mut self, doc: DocID) -> Result<Option<Loaded>> {
        self.rescue(doc);
        let kept = self
            .refs(doc)
            .map_or(0, |refs| refs.seq);
        let Some(unsaved) = self.unsaved.get(&doc) else {
            return Ok(None);
        };
        Ok(Some(Loaded {
            doc: Doc::from(unsaved.tree.clone(), unsaved.next)?,
            seq: unsaved.seq,
            kept,
        }))
    }

    /// Deletes `doc`, the deletion recorded first, so that one made offline
    /// outlives a restart. One that cannot be recorded is not made, and the
    /// app told that the document is still there; one of a document never
    /// saved needs no record.
    pub(super) fn discard(&mut self, doc: DocID) -> Result<()> {
        if self.unsaved.contains_key(&doc) && !self.exists(doc) {
            self.dismiss(doc);
            return Ok(());
        }
        let listed = self.roomy(|store| store.condemn(doc));
        if let (Err(_), Ok(meta)) = (&listed, self.entry(doc)) {
            self.tell(Report::Filed(doc, Box::new(meta)));
        }
        listed?;
        self.erase(doc)
    }
}

/// Whether `e` is the disk having no room.
pub(super) fn full(e: &Error) -> bool {
    e.chain()
        .filter_map(|cause| cause.downcast_ref::<io::Error>())
        .any(|e| e.kind() == ErrorKind::StorageFull)
}
