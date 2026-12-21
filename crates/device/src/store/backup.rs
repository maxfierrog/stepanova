//! # Backup Module
//!
//! What the store keeps of the library's backup on the server: what a push
//! of a document carries and what the server took of it, what the server
//! holds that the device lacks or changed, and the device-root files that
//! track the backup: the documents deleting, the feed's cursor, the server
//! served, and its address, and the questions put to the agent: those
//! awaiting their answers, and those to take back. Both lists follow the
//! edits journaled: a session's turn set pending under a ticket is
//! awaiting; set to anything but answered, its ticket is taken back.

use anyhow::Result;
use anyhow::bail;
use stepanova_core::codec::open;
use stepanova_core::edit::Edit;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Named;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::link::Link;
use stepanova_core::meta::Card;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::meta::Synced;
use stepanova_core::session;
use stepanova_core::session::Asked;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_core::version;
use stepanova_core::version::Head;
use stepanova_core::version::Mint;
use stepanova_core::version::Refs;

use std::collections::HashSet;
use std::fs;
use std::iter;

use crate::os::clock::stamp;
use crate::store::docs::Store;
use crate::store::docs::replace;

/* CONSTANTS */

const UNTITLED: &str = "Untitled";
const DELETING: &str = "deleting";
const CURSOR: &str = "cursor";
const SERVED: &str = "served";
pub(super) const ASKING: &str = "asking";
const CANCELLING: &str = "cancelling";

/* API STRUCTURES */

/// What a push of a document carries: the base the server last
/// acknowledged and the latest checkpoint to commit, the card's changed
/// fields, the versions to add, and the objects the server may need, by
/// hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Outbox {
    pub(crate) card: Option<(Card, u16)>,
    pub(crate) base: Option<Hash>,
    pub(crate) hashes: Vec<Hash>,
    pub(crate) mints: Vec<Mint>,
    pub(crate) head: Hash,
}

/// What the server took of a push: its new head, the card it now holds,
/// and how many of the push's versions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Acked {
    pub(crate) card: Option<Card>,
    pub(crate) head: Option<Hash>,
    pub(crate) mints: u32,
}

/// What the server holds of a document, as a pull brings it: its latest
/// checkpoint, card and versions, each if it has one, the objects the
/// device lacked for them, and, for a book the device lacked, its page
/// count, read from its file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pulled {
    pub(crate) objects: Vec<Vec<u8>>,
    pub(crate) mints: Option<Vec<Mint>>,
    pub(crate) pages: Option<u32>,
    pub(crate) card: Option<Card>,
    pub(crate) head: Option<Hash>,
}

/// The questions the store lists: those awaiting their answers, and the
/// tickets of those to take back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Questions {
    /// Those awaiting their answers.
    pub(crate) asking: Vec<Asked>,
    /// The tickets of those to take back.
    pub(crate) cancelling: Vec<Hash>,
}

/* IMPLEMENTATIONS */

impl Questions {
    /// Whether it lists nothing.
    pub(crate) fn is_empty(&self) -> bool {
        self.asking.is_empty() && self.cancelling.is_empty()
    }
}

impl Store {
    /// The questions awaiting their answers.
    pub(crate) fn asking(&self) -> Vec<Asked> {
        self.told(ASKING, Asked::parse)
    }

    /// The questions listed, to ask and to take back.
    pub(super) fn questions(&self) -> Result<Questions> {
        Ok(Questions {
            cancelling: self.listed(CANCELLING, Hash::parse)?,
            asking: self.listed(ASKING, Asked::parse)?,
        })
    }

    /// Whether the server holds version `version` of `doc`: the checkpoint
    /// it last acknowledged is that version, or descends from it.
    pub(super) fn backed(&self, doc: DocID, version: Hash) -> Result<bool> {
        let Some(base) = self.refs(doc)?.base else {
            return Ok(false);
        };
        let found = version::ancestry(&self.objects, base)
            .map(|step| step.map(|(hash, _)| hash == version))
            .find(|step| !matches!(step, Ok(false)));
        Ok(found.transpose()?.unwrap_or(false))
    }

    /// Keeps the questions as `edits`, journaled to `doc`, change them: a
    /// turn set pending is listed as awaiting; one set to anything but
    /// answered while awaiting is listed to take back.
    pub(super) fn track(&mut self, doc: DocID, edit: &Edit) -> Result<()> {
        let sets = sets(edit);
        if sets.is_empty() {
            return Ok(());
        }
        let turns: Vec<(GlyphID, Option<&Turn>)> = sets
            .into_iter()
            .map(|(id, body)| match body {
                Body::Turn(turn) => (id, Some(&**turn)),
                _ => (id, None),
            })
            .collect();
        self.settle_asks(doc, &turns)
    }

    /// Keeps the questions as session `doc`, as loaded, holds them, in
    /// case a list was not written as its edits were.
    pub(super) fn reconcile(
        &mut self,
        doc: DocID,
        content: &Doc,
    ) -> Result<()> {
        let listed: Vec<GlyphID> = self
            .asking()
            .into_iter()
            .filter(|asked| asked.doc == doc)
            .map(|asked| asked.turn)
            .collect();
        let turns: Vec<(GlyphID, Option<&Turn>)> = content
            .kids(GlyphID::ROOT)
            .iter()
            .chain(&listed)
            .map(|id| (*id, content.turn(*id)))
            .collect();
        self.settle_asks(doc, &turns)
    }

    /// Takes back every question of `doc`, as when it is deleted.
    pub(super) fn abandon(&mut self, doc: DocID) -> Result<()> {
        let turns: Vec<(GlyphID, Option<&Turn>)> = self
            .asking()
            .into_iter()
            .filter(|asked| asked.doc == doc)
            .map(|asked| (asked.turn, None))
            .collect();
        self.settle_asks(doc, &turns)
    }

    /// Stores `objects`, held for the question under `ticket` while it
    /// awaits its answer.
    pub(super) fn hold(
        &mut self,
        ticket: Hash,
        objects: &[Vec<u8>],
    ) -> Result<()> {
        let names = objects
            .iter()
            .map(|bytes| Ok(Named::File(self.objects.put(bytes)?)))
            .collect::<Result<Vec<Named>>>()?;
        self.holds
            .entry(ticket)
            .or_default()
            .extend(names);
        Ok(())
    }

    /// Drops `ticket` from the questions to take back: the server took it
    /// back, or had finished with it.
    pub(super) fn taken(&self, ticket: Hash) -> Result<()> {
        let mut cancelling = self.listed(CANCELLING, Hash::parse)?;
        cancelling.retain(|kept| *kept != ticket);
        self.list(CANCELLING, &cancelling)
    }

    /// Lists each of `turns` of session `doc` as it now stands: awaiting
    /// if pending, taken back if it was awaiting and is not answered, and
    /// otherwise not at all. Writes the lists only if they changed.
    fn settle_asks(
        &mut self,
        doc: DocID,
        turns: &[(GlyphID, Option<&Turn>)],
    ) -> Result<()> {
        let asking = self.listed(ASKING, Asked::parse)?;
        let cancelling = self.listed(CANCELLING, Hash::parse)?;
        let (mut awaiting, mut back) = (asking.clone(), cancelling.clone());
        turns
            .iter()
            .for_each(|(turn, now)| {
                let was = awaiting
                    .iter()
                    .position(|asked| asked.doc == doc && asked.turn == *turn)
                    .map(|n| awaiting.remove(n));
                let asked = now.and_then(|now| session::asked(doc, *turn, now));
                let answered =
                    matches!(now, Some(Turn::Ask(Stage::Answered { .. })));
                match (asked, was) {
                    (Some(asked), _) => {
                        awaiting.push(asked);
                        back.extend(
                            was.map(|was| was.ticket)
                                .filter(|t| *t != asked.ticket),
                        );
                    },
                    (None, Some(was)) if !answered => back.push(was.ticket),
                    (None, _) => {},
                }
            });
        let same = |a: &[Asked], b: &[Asked]| {
            a.len() == b.len()
                && a.iter()
                    .all(|asked| b.contains(asked))
        };
        if !same(&awaiting, &asking) {
            self.list(ASKING, &awaiting)?;
        }
        if back != cancelling {
            self.list(CANCELLING, &back)?;
        }
        self.holds.retain(|ticket, _| {
            awaiting
                .iter()
                .any(|a| a.ticket == *ticket)
        });
        Ok(())
    }
    /// Records that the server's feed was pulled up to sequence `next`.
    pub(super) fn advance(&self, next: u64) -> Result<()> {
        let next = next.to_string();
        replace(&self.root.join(CURSOR), next.as_bytes())
    }

    /// The documents deleted on the device that the server has yet to take
    /// as deleted.
    pub(crate) fn pending(&self) -> Vec<DocID> {
        self.told(DELETING, DocID::parse)
    }

    /// The sequence of the server's feed the device has pulled up to.
    pub(crate) fn cursor(&self) -> u64 {
        fs::read_to_string(self.root.join(CURSOR))
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0)
    }

    /// The address of the server the library backs up to, if one is set:
    /// the `server` file's first line.
    pub(crate) fn server(&self) -> Option<String> {
        let text = fs::read_to_string(self.root.join("server")).ok()?;
        let line = text.lines().next()?.trim();
        (!line.is_empty()).then(|| line.to_owned())
    }

    /// Takes what the server holds of `doc`: stores the objects pulled for
    /// it, then restores the document if the device lacks it, or else takes
    /// what the server holds of its entry, as `merged` says. Returns the
    /// entry if it changed.
    pub(super) fn pull(
        &mut self,
        doc: DocID,
        pulled: Pulled,
    ) -> Result<Option<Meta>> {
        if self
            .listed(DELETING, DocID::parse)?
            .contains(&doc)
        {
            return Ok(None);
        }
        pulled
            .objects
            .iter()
            .try_for_each(|bytes| self.objects.put(bytes).map(drop))?;
        if !self.dir(doc).join("meta").exists() {
            return self.restore(doc, pulled);
        }
        let meta = self.entry(doc)?;
        let merged = merged(meta.clone(), pulled.card, pulled.mints);
        if merged == meta {
            return Ok(None);
        }
        self.file(doc, &merged)?;
        Ok(Some(merged))
    }

    /// Writes document `doc`, which the device lacks, as the server holds
    /// it: its latest checkpoint, stored already, as both its head and its
    /// base, and an entry made of its card and versions, all acknowledged;
    /// a question it waits on is listed.
    fn restore(&mut self, doc: DocID, pulled: Pulled) -> Result<Option<Meta>> {
        let Pulled {
            mints,
            pages,
            card,
            head,
            ..
        } = pulled;
        let Some(head) = head else {
            return Ok(None);
        };
        let content = self.version(head)?;
        let mints = mints.unwrap_or_default();
        let card =
            card.unwrap_or_else(|| Meta::new(UNTITLED.into(), stamp()).card());
        let synced = Some(Synced {
            mints: mints.len() as u32,
            card: card.clone(),
        });
        let root = content
            .body(GlyphID::ROOT)
            .and_then(Root::of)
            .unwrap_or(Root::Canvas);
        let meta = Meta {
            links: Link::all(&content),
            synced,
            pages,
            mints,
            root,
            ..Meta::new(String::new(), card.created).carded(card)
        };
        self.settle(doc, &meta, |_| {
            Ok(Refs {
                base: Some(head),
                seq: 0,
                head,
            })
        })?;
        self.reconciled(doc, &content);
        Ok(Some(meta))
    }

    /// Lists `doc` as deleting, or not, durably.
    pub(super) fn deleting(&self, doc: DocID, listed: bool) -> Result<()> {
        let mut docs = self.listed(DELETING, DocID::parse)?;
        docs.retain(|kept| *kept != doc);
        if listed {
            docs.push(doc);
        }
        self.list(DELETING, &docs)
    }

    /// Records `server` as the server the device syncs with. If it is a
    /// new one, nothing counts as acknowledged any more and the feed is
    /// read from the start: returns every document to push again.
    pub(super) fn serve(&self, server: DeviceID) -> Result<Option<Vec<DocID>>> {
        let path = self.root.join(SERVED);
        if fs::read(&path).ok().as_deref() == Some(server.bytes().as_slice()) {
            return Ok(None);
        }
        let docs: Vec<DocID> = self
            .catalog()
            .into_iter()
            .map(|(doc, _)| doc)
            .collect();
        docs.iter()
            .try_for_each(|doc| self.unsynced(*doc))?;
        replace(&self.root.join(CURSOR), b"0")?;
        replace(&path, server.bytes())?;
        Ok(Some(docs))
    }

    /// Makes nothing of `doc` count as acknowledged by the server.
    fn unsynced(&self, doc: DocID) -> Result<()> {
        let refs = Refs {
            base: None,
            ..self.refs(doc)?
        };
        self.point(doc, &refs)?;
        let meta = Meta {
            synced: None,
            ..self.entry(doc)?
        };
        self.file(doc, &meta)
    }

    /// What a push of `doc` carries: the base the server last
    /// acknowledged and the latest checkpoint, the card's fields that
    /// changed since the server last took it, the versions it has yet to
    /// take, and every object the server may need for them: the
    /// checkpoints back to the base, as far as they are kept, and the
    /// latest and every unsent version's checkpoint, tree, and the files
    /// that tree names. Nothing if the server has everything.
    pub(super) fn outbox(&self, doc: DocID) -> Result<Option<Outbox>> {
        let refs = self.refs(doc)?;
        let meta = self.entry(doc)?;
        let card = meta.card();
        let synced = meta.synced.as_ref();
        let fields =
            synced.map_or(Card::ALL, |synced| synced.card.differs(&card));
        let sent = synced.map_or(0, |synced| synced.mints as usize);
        let mints = match meta.unread() {
            false => meta
                .mints
                .get(sent..)
                .unwrap_or_default()
                .to_vec(),
            true => Vec::new(),
        };
        if refs.base == Some(refs.head) && fields == 0 && mints.is_empty() {
            return Ok(None);
        }
        let mut hashes = self.chain(&refs)?;
        iter::once(refs.head)
            .chain(mints.iter().map(|mint| mint.head))
            .try_for_each(|head| {
                hashes.extend(self.shown(head)?);
                anyhow::Ok(())
            })?;
        hashes.sort();
        hashes.dedup();
        Ok(Some(Outbox {
            card: (fields != 0).then_some((card, fields)),
            base: refs.base,
            head: refs.head,
            hashes,
            mints,
        }))
    }

    /// The checkpoints from the latest back to the base, as far as they
    /// are kept.
    fn chain(&self, refs: &Refs) -> Result<Vec<Hash>> {
        Ok(version::ancestry(&self.objects, refs.head)
            .map(|step| step.map(|(hash, _)| hash))
            .take_while(
                |step| !matches!(step, Ok(hash) if Some(*hash) == refs.base),
            )
            .collect::<Result<_, _>>()?)
    }

    /// Checkpoint `head`, its tree, the files the tree names, and the same
    /// of every version its links stamp, and theirs in turn, as far as the
    /// store holds them.
    fn shown(&self, head: Hash) -> Result<Vec<Hash>> {
        let mut seen = HashSet::new();
        let mut work = vec![head];
        let mut shown = Vec::new();
        while let Some(head) = work.pop() {
            if !seen.insert(head) {
                continue;
            }
            let Some((name, tree)) = self.checkpointed(head) else {
                continue;
            };
            shown.extend(
                [head, name]
                    .into_iter()
                    .chain(tree.files()),
            );
            work.extend(tree.heads());
        }
        if !seen.is_empty() && shown.is_empty() {
            bail!("Checkpoint {head} cannot be read.");
        }
        Ok(shown)
    }

    /// The name of checkpoint `head`'s tree, and the tree, if the store
    /// holds them and they read.
    fn checkpointed(&self, head: Hash) -> Option<(Hash, Tree)> {
        let checkpoint: Head = open(&self.objects.read(&head).ok()?).ok()?;
        let tree = open(
            &self
                .objects
                .read(&checkpoint.tree)
                .ok()?,
        )
        .ok()?;
        Some((checkpoint.tree, tree))
    }

    /// Records what the server took of a push of `doc`: its new base, and
    /// the card and versions it now holds.
    pub(super) fn pushed(&self, doc: DocID, acked: Acked) -> Result<()> {
        if let Some(head) = acked.head {
            let refs = Refs {
                base: Some(head),
                ..self.refs(doc)?
            };
            self.point(doc, &refs)?;
        }
        let mut meta = self.entry(doc)?;
        let synced = meta.synced.take();
        let mints = synced
            .as_ref()
            .map_or(0, |synced| synced.mints);
        let card = acked
            .card
            .or(synced.map(|synced| synced.card));
        let Some(card) = card else {
            return Ok(());
        };
        meta.synced = Some(Synced {
            mints: mints + acked.mints,
            card,
        });
        self.file(doc, &meta)
    }
}

/// The versions of `meta` once the server holds `theirs`, and how many of
/// them the server holds: theirs if they extend the device's, or else the
/// device's own, of which the server holds as many as it shares.
/// The turns `edit` sets, and what to: a batch's in order.
fn sets(edit: &Edit) -> Vec<(GlyphID, &Body)> {
    match edit {
        Edit::Batch(edits) => edits
            .iter()
            .flat_map(sets)
            .collect(),
        Edit::Set { id, body } => vec![(*id, body)],
        Edit::Insert { .. } | Edit::Remove { .. } => Vec::new(),
    }
}

fn versions(meta: &Meta, theirs: Vec<Mint>, count: u32) -> (Vec<Mint>, u32) {
    let ahead = !meta.unread() && theirs.starts_with(&meta.mints);
    let behind = meta.mints.starts_with(&theirs);
    let held = theirs.len() as u32;
    match (ahead, behind) {
        (false, true) => (meta.mints.clone(), held),
        (false, false) => (meta.mints.clone(), count),
        (true, _) => (theirs, held),
    }
}

/// `meta` with what the server holds of it: each field of `card` the
/// device has not changed since the server last had it, and `mints` if
/// they extend the device's versions. What the server holds becomes what it
/// last acknowledged.
pub(super) fn merged(
    meta: Meta,
    card: Option<Card>,
    mints: Option<Vec<Mint>>,
) -> Meta {
    let ours = meta.card();
    let synced = meta.synced.clone();
    let dirty = synced
        .as_ref()
        .map_or(Card::ALL, |synced| synced.card.differs(&ours));
    let count = synced
        .as_ref()
        .map_or(0, |synced| synced.mints);
    let shared = card.or(synced.map(|synced| synced.card));
    let (mints, count) = match mints {
        Some(theirs) => versions(&meta, theirs, count),
        None => (meta.mints.clone(), count),
    };
    let meta = match &shared {
        Some(theirs) => meta.carded(theirs.clone().with(&ours, dirty)),
        None => meta,
    };
    Meta {
        synced: shared.map(|card| Synced { mints: count, card }),
        mints,
        ..meta
    }
}
