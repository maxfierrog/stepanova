//! # Elsewhere Module
//!
//! How the store takes in what was done to a document elsewhere: what was
//! written there, once the server has all that was written here; and that it
//! was deleted, unless something was written here that the server never had,
//! with which it then comes back. A document the app has open is the app's,
//! and stays as it is until it is closed.

use anyhow::Result;
use stepanova_core::codec::open;
use stepanova_core::glyph::Doc;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::link::Link;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::session;
use stepanova_core::version::Head;
use stepanova_core::version::Refs;

use crate::import::Facts;
use crate::store::backup::rooted;
use crate::store::docs::Store;
use crate::store::docs::sealed;
use crate::store::entries::held;
use crate::store::journal::Journal;

/* API STRUCTURES */

/// What became of a document deleted elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fate {
    /// It stays, with something the server never had, and is to be sent.
    Kept,
    /// It is open, and stays until it is closed.
    Open,
    /// It is gone from the device too.
    Gone,
}

/* IMPLEMENTATIONS */

impl Store {
    /// What `doc` is to hold: checkpoint `head`, which is stored, and was
    /// made elsewhere of `over`, which the server has. Nothing if the
    /// document is open, or was changed since that.
    pub(super) fn newer(
        &self,
        doc: DocID,
        (over, head): (Option<Hash>, Hash),
    ) -> Result<Option<Doc>> {
        let refs = self.refs(doc)?;
        let open = self.shown.contains(&doc);
        if over != Some(refs.head) || open || !self.quiet(doc, &refs)? {
            return Ok(None);
        }
        Ok(self.version(head).ok())
    }

    /// Has `doc` hold `content`, that of checkpoint `head`, as
    /// [`Store::newer`] says, its entry filed as that has it: so power lost
    /// before this has it done over.
    pub(super) fn advance(
        &mut self,
        doc: DocID,
        head: Hash,
        content: &Doc,
    ) -> Result<()> {
        let refs = Refs {
            head,
            ..self.refs(doc)?
        };
        self.point(doc, &refs.based(Some(head)))?;
        self.dismiss(doc);
        self.reconciled(doc, content);
        Ok(())
    }

    /// Has the latest checkpoint of `doc` follow `latest`, which the server
    /// holds, and which has something it lacks: what the document holds stays
    /// as it is, as the app may have it open.
    pub(super) fn join(&mut self, doc: DocID, latest: Hash) -> Result<()> {
        let refs = self.refs(doc)?;
        let ours: Head = open(&self.objects.read(&refs.head)?)?;
        let joined = Head {
            parent: Some(latest),
            ..ours
        };
        let head = self
            .objects
            .put(&sealed(&joined)?)?;
        let refs = Refs { head, ..refs };
        self.point(doc, &refs.based(Some(latest)))
    }

    /// Takes `doc` as deleted elsewhere: it goes from here too, its entry
    /// first, so that what is left of it if power is lost is no document.
    /// What is changed in its entry alone goes with it.
    pub(super) fn cede(&mut self, doc: DocID) -> Result<Fate> {
        if !self.exists(doc) {
            return Ok(Fate::Gone);
        }
        if self.shown.contains(&doc) {
            return Ok(Fate::Open);
        }
        let (refs, meta) = (self.refs(doc)?, self.entry(doc)?);
        let had = refs.base == Some(refs.head)
            && meta.mints.len() <= held(&meta) as usize
            && !meta.unread();
        if !had || !self.quiet(doc, &refs)? {
            self.unsynced(doc, false)?;
            return Ok(Fate::Kept);
        }
        self.unlist(doc)?;
        self.erase(doc)?;
        Ok(Fate::Gone)
    }

    /// Whether `doc` is all in its latest checkpoint, at `refs`, with no
    /// edit since, and none of its questions waits.
    pub(super) fn quiet(&self, doc: DocID, refs: &Refs) -> Result<bool> {
        let asks = self
            .questions()?
            .asking
            .iter()
            .any(|asked| asked.doc == doc);
        if asks || self.unsaved.contains_key(&doc) {
            return Ok(false);
        }
        let journal = self.dir(doc).join("journal");
        let (records, rest) = Journal::replay(&journal, refs.seq)?;
        Ok(records.is_empty() && !rest)
    }
}

/// `meta` as the entry of a document that holds `content`, whose file, if
/// it is a book, says `facts` of itself.
pub(super) fn described(meta: Meta, content: &Doc, facts: Facts) -> Meta {
    Meta {
        count: facts
            .count
            .or_else(|| session::count(content))
            .or(meta.count),
        author: facts.author.or(meta.author),
        root: rooted(content).unwrap_or(Root::Canvas),
        links: Link::all(content),
        ..meta
    }
}
