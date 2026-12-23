//! # Worn Module
//!
//! Documents whose latest checkpoint does not read, as after the disk
//! damaged it. An older one that does may be all there is; but opened, it is
//! checkpointed as the newest, and a push then puts it in place of what the
//! server holds, which may be the only good copy. So one that is newer than
//! what the server last took is opened, and otherwise the document waits
//! until the sync thread has fetched that again; it opens at an older
//! checkpoint only if no server has it, or none is paired with.

use anyhow::Error;
use anyhow::Result;
use anyhow::bail;
use stepanova_core::glyph::Doc;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_core::version;
use stepanova_core::version::Refs;

use crate::os::clock::stamp;
use crate::os::log::say;
use crate::ports::Report;
use crate::store::docs::Loaded;
use crate::store::docs::Store;

/* IMPLEMENTATIONS */

impl Store {
    /// Opens `doc`, whose latest checkpoint does not read, as `unread` says,
    /// at the newest that does, its journal set aside. Fails, for it to be
    /// fetched, if the server holds a newer one than that.
    pub(super) fn recover(
        &mut self,
        doc: DocID,
        refs: &Refs,
        unread: Error,
    ) -> Result<Loaded> {
        let lost = self.worn.get(&doc) == Some(&true);
        let (content, parent) = match (self.unsent(refs), refs.base) {
            (Some(content), _) => (content, Some(refs.head)),
            (None, Some(base)) if self.paired() && !lost => {
                return self.wear(doc, refs, base);
            },
            (None, base) => {
                let older = self.older(doc, refs.head);
                (older.ok_or(unread)?, base.filter(|_| lost))
            },
        };
        let loaded = Loaded {
            doc: content,
            kept: refs.seq,
            seq: refs.seq,
        };
        let aside = aside(refs);
        say!(
            "store: {doc}: its latest checkpoint cannot be read; opened at \
             the newest that can, the journal set aside as {aside}"
        );
        self.repair((doc, parent), &aside, &loaded)?;
        self.worn.remove(&doc);
        self.reconciled(doc, &loaded.doc);
        Ok(loaded)
    }

    /// Has the sync thread fetch checkpoint `base` of `doc`, the last the
    /// server took, and tells the app it is on its way: always fails, as
    /// there is nothing to open until then. What was journaled since `base`
    /// follows it once it is here; what follows a later checkpoint that
    /// does not read follows nothing, and is set aside.
    fn wear(&mut self, doc: DocID, refs: &Refs, base: Hash) -> Result<Loaded> {
        if refs.head != base {
            self.shelve(doc, &aside(refs))?;
            let refs = Refs {
                base: Some(base),
                seq: refs.seq,
                head: base,
            };
            self.point(doc, &refs)?;
        }
        self.worn.insert(doc, false);
        let meta = Meta {
            home: Home::Wanted,
            ..self.entry(doc)?
        };
        self.tell(Report::Filed(doc, Box::new(meta)));
        bail!("The latest checkpoint of {doc} has to come from the server.");
    }

    /// The newest checkpoint that reads of those, up to `refs.head`, that
    /// the server has yet to take.
    fn unsent(&self, refs: &Refs) -> Option<Doc> {
        self.line(refs.head)
            .take_while(|hash| Some(*hash) != refs.base)
            .find_map(|hash| self.version(hash).ok())
    }

    /// The newest checkpoint of `doc` that reads of those up to `head`, or
    /// else of its versions.
    fn older(&self, doc: DocID, head: Hash) -> Option<Doc> {
        let mints = self
            .entry(doc)
            .map(|meta| meta.mints)
            .unwrap_or_default();
        self.line(head)
            .chain(mints.iter().rev().map(|m| m.head))
            .find_map(|hash| self.version(hash).ok())
    }

    /// Checkpoint `head` and those it follows, newest first, as far as they
    /// read, whether their trees do or not.
    fn line(&self, head: Hash) -> impl Iterator<Item = Hash> {
        version::ancestry(&self.objects, head)
            .map_while(Result::ok)
            .map(|(hash, _)| hash)
    }

    /// Whether the store is paired with a server, to fetch from.
    fn paired(&self) -> bool {
        self.bond()
            .ok()
            .flatten()
            .is_some_and(|bond| bond.token.is_some())
    }
}

/// What the journal of a document at `refs` is called once set aside.
fn aside(refs: &Refs) -> String {
    format!("journal.{}.{}", refs.seq, stamp().0)
}
