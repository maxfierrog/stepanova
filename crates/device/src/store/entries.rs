//! # Entries Module
//!
//! How the store shares library entries with the server: what a document's
//! entry shares is a card, and the server holds it in versions, each naming
//! the one it followed. The device makes one as it sends it, and records it
//! first, so that one whose acknowledgement was lost is known again. Where
//! the server's latest is another's, that and what the device changed since
//! the last version both had become one.

use anyhow::Result;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::hash::NewsID;
use stepanova_core::meta::Card;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Sent;
use stepanova_core::meta::Synced;
use stepanova_core::version::Mint;

use crate::os::clock::stamp;
use crate::store::docs::Store;

/* API STRUCTURES */

/// A version of an entry to send: the one it follows, the last the server
/// acknowledged, itself, and its card and head, sealed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Draft {
    pub(crate) objects: [Vec<u8>; 2],
    pub(crate) from: Option<Hash>,
    pub(crate) to: Hash,
}

/// The versions of an entry the device knows by name: the last the server
/// acknowledged, and the one sent since, which it may have or not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Names {
    pub(crate) held: Option<Hash>,
    pub(crate) sent: Option<Hash>,
}

/// What the server holds of an entry: its latest version, the card that has,
/// and whether the version the device sent last came before it, or is it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Theirs {
    pub(crate) arrived: bool,
    pub(crate) latest: Hash,
    pub(crate) card: Card,
}

/* IMPLEMENTATIONS */

impl Store {
    /// The next version of the entry of `doc` the server lacks, if it lacks
    /// any: the one sent before that it has yet to acknowledge, or else one
    /// of the entry as it is, recorded as sent.
    pub(super) fn draft(&self, doc: DocID) -> Result<Option<Draft>> {
        if !self.exists(doc) {
            return Ok(None);
        }
        let mut meta = self.entry(doc)?;
        if !unsent(&meta) {
            return Ok(None);
        }
        let new = meta.sent.is_none();
        let sent = meta
            .sent
            .take()
            .unwrap_or_else(|| Sent {
                card: meta.card(),
                time: stamp(),
            });
        let from = meta
            .synced
            .as_ref()
            .and_then(|synced| synced.head);
        let objects = sent.objects(self.device(), from);
        if new {
            meta.sent = Some(sent);
            self.file(doc, &meta)?;
        }
        let to = Hash::of(&objects[1]);
        Ok(Some(Draft { objects, from, to }))
    }

    /// The versions of the entry of `doc` the device knows by name, if it
    /// has that document.
    pub(super) fn names(&self, doc: DocID) -> Result<Option<Names>> {
        if !self.exists(doc) {
            return Ok(None);
        }
        let meta = self.entry(doc)?;
        let held = meta
            .synced
            .and_then(|synced| synced.head);
        let sent = meta.sent.map(|sent| {
            let [_, head] = sent.objects(self.device(), held);
            Hash::of(&head)
        });
        Ok(Some(Names { held, sent }))
    }

    /// Records that the server, whose news then ended with item `heard`,
    /// took version `to` of the entry of `doc`.
    pub(super) fn entered(
        &self,
        doc: DocID,
        (to, heard): (Hash, NewsID),
    ) -> Result<()> {
        self.hear(heard)?;
        if self
            .names(doc)?
            .and_then(|names| names.sent)
            != Some(to)
        {
            return Ok(());
        }
        let mut meta = self.entry(doc)?;
        let mints = held(&meta);
        if let Some(sent) = meta.sent.take() {
            meta.synced = Some(Synced {
                card: sent.card,
                head: Some(to),
                mints,
            });
        }
        self.file(doc, &meta)
    }
}

/// How many versions of the document `meta` is of the server acknowledged.
pub(super) fn held(meta: &Meta) -> u32 {
    meta.synced
        .as_ref()
        .map_or(0, |synced| synced.mints)
}

/// Whether the server has yet to take what the entry `meta` shares, or to
/// acknowledge that it did.
pub(super) fn unsent(meta: &Meta) -> bool {
    let card = meta.card();
    let same = |synced: &Synced| {
        synced
            .card
            .changes(&card)
            .is_empty()
    };
    meta.sent.is_some()
        || !meta
            .synced
            .as_ref()
            .is_some_and(same)
}

/// `meta` with what the server holds of it: `entry`, changed by what the
/// device changed since the last version both had, and `mints`, if they
/// extend the device's versions. What the server holds becomes what it last
/// acknowledged.
pub(super) fn merged(
    meta: Meta,
    entry: Option<Theirs>,
    mints: Option<Vec<Mint>>,
) -> Meta {
    let meta = match entry {
        Some(theirs) => joined(meta, theirs),
        None => meta,
    };
    let Some(theirs) = mints else {
        return meta;
    };
    let (mints, count) = versions(&meta, theirs);
    let synced = meta.synced.clone();
    Meta {
        synced: synced.map(|synced| Synced {
            mints: count,
            ..synced
        }),
        mints,
        ..meta
    }
}

/// `meta` with what `theirs` says, but for what the device changed since the
/// last version both had.
fn joined(meta: Meta, theirs: Theirs) -> Meta {
    let mints = held(&meta);
    let base = match theirs.arrived {
        true => meta
            .sent
            .as_ref()
            .map(|sent| &sent.card),
        false => meta
            .synced
            .as_ref()
            .map(|synced| &synced.card),
    };
    let card = meta
        .card()
        .merged(base, &theirs.card);
    Meta {
        synced: Some(Synced {
            head: Some(theirs.latest),
            card: theirs.card,
            mints,
        }),
        sent: None,
        ..meta.carded(card)
    }
}

/// The versions of `meta` once the server holds `theirs`, and how many of
/// them the server holds: theirs if they extend the device's, or else the
/// device's own, of which the server holds as many as it shares.
fn versions(meta: &Meta, theirs: Vec<Mint>) -> (Vec<Mint>, u32) {
    let ahead = !meta.unread() && theirs.starts_with(&meta.mints);
    let behind = meta.mints.starts_with(&theirs);
    let count = theirs.len() as u32;
    match (ahead, behind) {
        (false, false) => (meta.mints.clone(), held(meta)),
        (false, true) => (meta.mints.clone(), count),
        (true, _) => (theirs, count),
    }
}
