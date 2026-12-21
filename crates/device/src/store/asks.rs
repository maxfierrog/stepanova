//! # Asks Module
//!
//! The questions a device's sessions put to the agent, as the store lists
//! them in device-root files: those awaiting their answers, and the tickets
//! of those to take back. Both lists follow the edits journaled: a turn set
//! pending is awaiting; set to anything but answered, its ticket is taken
//! back. Loading or restoring a session reconciles them with what it holds,
//! and deleting it takes its questions back. Only the device that sent a
//! question lists it, and so asks it and seals its answer: a session from
//! another device waits for that one's checkpoint. The sync thread reads
//! the lists on every pass.

use anyhow::Result;
use std::collections::BTreeSet;

use stepanova_core::codec::open;
use stepanova_core::edit::Edit;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Named;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::session;
use stepanova_core::session::Asked;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_core::version::Head;

use crate::store::docs::Store;

/* CONSTANTS */

pub(super) const ASKING: &str = "asking";
const CANCELLING: &str = "cancelling";

/* API STRUCTURES */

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
    /// The ticket of every question it lists, with whether it is listed to
    /// take back.
    pub(crate) fn tickets(&self) -> BTreeSet<(Hash, bool)> {
        let asking = self
            .asking
            .iter()
            .map(|asked| (asked.ticket, false));
        let cancelling = self
            .cancelling
            .iter()
            .map(|ticket| (*ticket, true));
        asking.chain(cancelling).collect()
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

    /// Whether this device wrote checkpoint `head`: it sent the questions
    /// pending from it.
    fn wrote(&self, head: Hash) -> bool {
        let written = self
            .objects
            .read(&head)
            .ok()
            .and_then(|bytes| open::<Head>(&bytes).ok());
        written.is_some_and(|head| head.device == self.device())
    }

    /// Drops `ticket` from the questions to take back: the server took it
    /// back, or had finished with it.
    pub(super) fn taken(&self, ticket: Hash) -> Result<()> {
        let mut cancelling = self.listed(CANCELLING, Hash::parse)?;
        cancelling.retain(|kept| *kept != ticket);
        self.list(CANCELLING, &cancelling)
    }

    /// Lists each of `turns` of session `doc` as it now stands: awaiting
    /// if pending, sent from a version this device wrote; taken back if it
    /// was awaiting and is not answered; and otherwise not at all. Writes
    /// the lists only if they changed.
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
                let asked = now
                    .and_then(|now| session::asked(doc, *turn, now))
                    .filter(|asked| self.wrote(asked.version));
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
}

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
