//! # Asks Module
//!
//! The questions a device's sessions put to the agent, as the store lists
//! them in device-root files: those awaiting their answers, and the tickets
//! of those to take back. Both lists follow the edits journaled: a turn set
//! pending is awaiting; set to anything but answered, its ticket is taken
//! back. Loading or restoring a session reconciles them with what it holds,
//! and deleting it takes its questions back. Only the device that sent a
//! question lists it, and so asks it and seals its answer: a session from
//! another device waits for that one's checkpoint. What a routine asked is
//! listed too, once the server says it is answered, until the answer is in
//! its session. The sync thread reads the lists on every pass.

use anyhow::Result;
use std::collections::BTreeSet;
use std::mem;
use std::time::Duration;

use stepanova_core::codec::open;
use stepanova_core::edit::Edit;
use stepanova_core::glyph::Body;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Named;
use stepanova_core::glyph::Sourced;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Home;
use stepanova_core::routine::DAY;
use stepanova_core::routine::Routine;
use stepanova_core::session;
use stepanova_core::session::Asked;
use stepanova_core::session::Stage;
use stepanova_core::session::Turn;
use stepanova_core::version::Head;
use stepanova_core::wire::Erased;

use crate::os::clock;
use crate::os::log::say;
use crate::store::docs::Store;
use crate::store::docs::Why;

/* CONSTANTS */

pub(super) const ASKING: &str = "asking";
const CANCELLING: &str = "cancelling";
const ERASING: &str = "erasing";
const MINUTE: Duration = Duration::from_secs(60);
/// How many minutes after a routine is due its answer is looked for, farther
/// and farther apart, for as long as the agent may take: one that runs often
/// would otherwise have the tablet look every minute.
const LOOKS: [u16; 8] = [1, 2, 3, 5, 8, 13, 20, 30];
/// How many minutes ahead of its being due it is thought of.
const AHEAD: u16 = 15;

/* API STRUCTURES */

/// The questions the store lists: those awaiting their answers, and the
/// tickets of those to take back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Questions {
    /// Those awaiting their answers.
    pub(crate) asking: Vec<Asked>,
    /// The tickets of those to take back.
    pub(crate) cancelling: Vec<Hash>,
    /// How long until what a routine asks may next be answered, if one is due
    /// soon, or was just now.
    pub(crate) soon: Option<Duration>,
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

    /// The questions listed, to ask and to take back: but for those of a
    /// routine whose session is on the server alone, which wait for it to
    /// come back, as [`Store::wanted`] has it.
    pub(crate) fn questions(&self) -> Result<Questions> {
        let here = |doc: DocID| {
            self.entry(doc)
                .is_ok_and(|meta| meta.home == Home::Device)
        };
        let mut asking = self.listed(ASKING, Asked::parse)?;
        asking.retain(|asked| !asked.routine() || here(asked.doc));
        Ok(Questions {
            cancelling: self.listed(CANCELLING, Hash::parse)?,
            soon: self.awaited(),
            asking,
        })
    }

    /// How long until what a routine on for this tablet asks may next be
    /// answered, if that is soon.
    fn awaited(&self) -> Option<Duration> {
        let mut routines = self.profile().ok()?.routines;
        routines.retain(|routine| routine.on == Some(self.device()));
        let now: Vec<(Routine, i64)> = routines
            .into_iter()
            .map(|routine| {
                let now = clock::minutes(&routine.zone);
                (routine, now)
            })
            .collect();
        let turns = turns(&now)?;
        Some(clock::turn() + MINUTE * u32::from(turns - 1))
    }

    /// Lists `asked`, which a routine asked and the server has the answer
    /// to, if the library has its session.
    pub(crate) fn ran(&self, asked: Asked) -> Result<()> {
        let mut asking = self.listed(ASKING, Asked::parse)?;
        if asking.contains(&asked) || self.entry(asked.doc).is_err() {
            return Ok(());
        }
        asking.push(asked);
        self.list(ASKING, &asking)
    }

    /// Keeps the questions as `edits`, journaled to `doc`, change them: a
    /// turn set pending is listed as awaiting; one set to anything but
    /// answered while awaiting is listed to take back.
    pub(super) fn track(&mut self, doc: DocID, edit: &Edit) -> Result<()> {
        let sets = sets(edit);
        let turns: Vec<(GlyphID, Option<&Turn>)> = sets
            .into_iter()
            .filter(|(id, _)| *id != GlyphID::ROOT)
            .map(|(id, body)| match body {
                Body::Turn(turn) => (id, Some(&**turn)),
                _ => (id, None),
            })
            .collect();
        if turns.is_empty() {
            return Ok(());
        }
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
            .filter(|asked| asked.doc == doc && !asked.routine())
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

    /// Holds the `figures` of the answer to the question under `ticket` while
    /// it awaits that, those the store lacked being `objects`.
    pub(crate) fn hold(
        &mut self,
        ticket: Hash,
        figures: &[Hash],
        objects: &[Vec<u8>],
    ) -> Result<()> {
        let names: Vec<Sourced> = figures
            .iter()
            .map(|figure| (None, Named::File(*figure)))
            .collect();
        self.guard(Why::Asked(ticket), names);
        objects
            .iter()
            .try_for_each(|bytes| self.objects.put(bytes).map(drop))?;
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

    /// What the person let go of for good, for the server to hear.
    pub(crate) fn erasing(&self) -> Result<Vec<Erased>> {
        self.listed(ERASING, Erased::parse)
    }

    /// Lists `gone` as let go of for good.
    pub(crate) fn purge(&self, gone: Vec<Erased>) -> Result<()> {
        let mut erasing = self.erasing()?;
        erasing.retain(|kept| !gone.contains(kept));
        self.list(ERASING, &[erasing, gone].concat())
    }

    /// Drops `gone` from what the server is to let go of, as it heard.
    pub(crate) fn purged(&self, gone: Erased) -> Result<()> {
        let mut erasing = self.erasing()?;
        erasing.retain(|kept| *kept != gone);
        self.list(ERASING, &erasing)
    }

    /// Drops `ticket` from the questions to take back, as the server took it
    /// back, or had finished with it; and what a routine asked under it from
    /// those awaiting their answers, as its answer is in the session.
    pub(crate) fn taken(&mut self, ticket: Hash) -> Result<()> {
        let mut asking = self.listed(ASKING, Asked::parse)?;
        let was = asking.len();
        asking.retain(|kept| !kept.routine() || kept.ticket != ticket);
        if asking.len() != was {
            self.guards
                .remove(&Why::Asked(ticket));
            return self.list(ASKING, &asking);
        }
        let mut cancelling = self.listed(CANCELLING, Hash::parse)?;
        cancelling.retain(|kept| *kept != ticket);
        self.list(CANCELLING, &cancelling)
    }

    /// Drops what is answered in sessions all saved from the questions. Until
    /// they are, the tablet stopping would lose the answers, which are then
    /// asked for again.
    pub(super) fn acquit(&mut self) {
        let (kept, saved) = mem::take(&mut self.answered)
            .into_iter()
            .partition(|(doc, _)| {
                self.unsaved.contains_key(doc) || self.blocked.contains_key(doc)
            });
        let saved: Vec<(DocID, Hash)> = saved;
        self.answered = kept;
        saved
            .into_iter()
            .for_each(|(doc, ticket)| {
                if let Err(e) = self.roomy(|store| store.taken(ticket)) {
                    say!("store: {doc} still awaits {ticket}: {e:#}");
                }
            });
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
        self.guards
            .retain(|why, _| match why {
                Why::Asked(ticket) => awaiting
                    .iter()
                    .any(|asked| asked.ticket == *ticket),
                Why::Undo(_) | Why::Buffer | Why::Synced => true,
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

/// How often the minute turns until what one of `routines` asks may be
/// answered, each with the minutes since 1970 on the clock it goes by: once
/// at the least; nothing if none is due soon, or was just now.
fn turns(routines: &[(Routine, i64)]) -> Option<u16> {
    let day = i64::from(DAY);
    let due = |by: i64| {
        routines
            .iter()
            .any(|(routine, now)| {
                let at = now + by;
                let minute = at.rem_euclid(day) as u16;
                routine.due((at.div_euclid(day), minute))
            })
    };
    (1..=AHEAD).find(|turn| {
        LOOKS
            .iter()
            .any(|ago| due(i64::from(*turn) - i64::from(*ago)))
    })
}

#[cfg(test)]
mod test {
    use super::*;

    use std::iter;

    use stepanova_core::pack::daily;
    use stepanova_core::routine::Days;
    use stepanova_core::routine::Hours;

    #[test]
    fn an_answer_is_looked_for_less_and_less_once_a_routine_was_due() {
        let sundays = Routine {
            hours: Hours::At(vec![DAY - 3]),
            days: Days::Week(0b100_0000),
            ..daily()
        };
        let sunday = (0..)
            .find(|day| sundays.days.has(*day))
            .unwrap();
        let at = (sunday + 1) * i64::from(DAY) - 3;
        let turns = |at: i64| super::turns(&[(sundays.clone(), at)]);
        let last = LOOKS[LOOKS.len() - 1];
        let (ahead, last) = (i64::from(AHEAD), i64::from(last));
        assert_eq!(turns(at - ahead), None, "it is not due soon");
        assert_eq!(
            turns(at + 1 - ahead),
            Some(AHEAD),
            "a minute after"
        );
        assert_eq!(turns(at), Some(1));
        assert_eq!(turns(at + 5), Some(3), "on Monday");
        assert_eq!(turns(at + last - 1), Some(1));
        assert_eq!(turns(at + last), None, "not for ever");
        assert_eq!(super::turns(&[]), None);
        let often = Routine {
            hours: Hours::Every(30, 0, DAY - 1),
            ..sundays.clone()
        };
        let next = |at: &i64| {
            super::turns(&[(often.clone(), *at)])
                .map(|turns| at + i64::from(turns))
        };
        let noon = sunday * i64::from(DAY) + 720;
        let looks = iter::successors(Some(noon), next)
            .take_while(|at| *at < noon + 60)
            .count();
        assert_eq!(looks, 16, "of the sixty minutes of an hour");
    }
}
