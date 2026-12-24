//! # Mend Module
//!
//! What the store puts right as it opens, of what the tablet left as it
//! stopped or its disk damaged: a folder a deletion left is removed, a
//! document whose entry is damaged or was never written gets one made of
//! what it holds, and one with edits its latest checkpoint lacks is noted,
//! to be checkpointed before it is sent.

use std::fs;
use std::io;

use anyhow::Result;
use stepanova_core::codec::open;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Synced;
use stepanova_core::version::Head;
use stepanova_core::version::Refs;

use crate::import::Facts;
use crate::os::clock::stamp;
use crate::os::log::say;
use crate::store::backup::UNTITLED;
use crate::store::docs::META;
use crate::store::docs::REFS;
use crate::store::docs::Store;
use crate::store::docs::Written;
use crate::store::docs::stored;
use crate::store::elsewhere::described;
use crate::store::journal::Journal;

/* IMPLEMENTATIONS */

impl Store {
    /// Puts right what it can of every document, saying what it cannot. A
    /// journal of one whose content is on the server alone was left by its
    /// unloading, as a checkpoint held all of it by then.
    pub(super) fn mend(&mut self) {
        let Ok(folders) = fs::read_dir(self.root.join("docs")) else {
            return;
        };
        let docs: Vec<DocID> = folders
            .filter_map(|folder| {
                DocID::parse(folder.ok()?.file_name().to_str()?)
            })
            .collect();
        docs.into_iter().for_each(|doc| {
            if let Err(e) = self.whole_again(doc) {
                say!("store: {doc} is left as it is: {e:#}");
            }
            let dir = self.dir(doc).join("journal");
            let here = self.here(doc).is_ok();
            match Journal::left(&dir) {
                true if here => drop(self.behind.insert(doc)),
                true => drop(fs::remove_dir_all(&dir)),
                false => {},
            }
        });
    }

    /// Checkpoints `doc` if edits of it were journaled alone as the tablet
    /// stopped, unless the app has it open, which does so itself.
    pub(super) fn absorb(&mut self, doc: DocID) -> Result<()> {
        if self.shown.contains(&doc) || !self.behind.contains(&doc) {
            return Ok(());
        }
        let loaded = self.opened(doc)?;
        if loaded.seq > loaded.kept {
            let written = Written::of(&loaded.doc, loaded.seq);
            self.roomy(|store| store.checkpoint(doc, &written))?;
        } else {
            Journal::new(&self.dir(doc).join("journal")).prune()?;
        }
        self.behind.remove(&doc);
        Ok(())
    }
}

/* Utilities for Store */

impl Store {
    /// Puts right the folder of `doc`. Without an entry, it is what a
    /// deletion left, if the server had all it holds or it holds nothing,
    /// and is removed. Otherwise it was cut off before that was written; or,
    /// where the entry does not read, damaged: it is described anew. A copy
    /// is kept of a damaged entry, which stays until there is another.
    fn whole_again(&mut self, doc: DocID) -> Result<()> {
        let dir = self.dir(doc);
        let entry = stored::<Meta>(&dir.join(META));
        if matches!(entry, Ok(Some(_))) {
            return Ok(());
        }
        let refs = stored::<Refs>(&dir.join(REFS))?;
        match (entry, refs) {
            (Err(e), _) if e.is::<io::Error>() => Err(e),
            (Err(e), Some(refs)) => {
                say!("store: the entry of {doc}: {e:#}");
                let path = dir.join(META);
                if let Err(e) = fs::copy(&path, path.with_extension("old")) {
                    say!("store: it is not kept: {e}");
                }
                self.redescribe(doc, &refs)
            },
            (Ok(_), Some(refs))
                if refs.base != Some(refs.head)
                    || Journal::left(&dir.join("journal")) =>
            {
                self.redescribe(doc, &refs)
            },
            (Err(e), None) => Err(e),
            (Ok(_), _) => self.erase(doc),
        }
    }

    /// Files an entry of `doc`, at `refs`, made of what it holds, if that
    /// reads or the server had some of it. What the server has of it goes
    /// over that, for which its news is read from the start.
    fn redescribe(&mut self, doc: DocID, refs: &Refs) -> Result<()> {
        let content = match self.version(refs.head) {
            Err(e) if refs.base.is_none() => return Err(e),
            content => content.ok(),
        };
        let head = self.objects.read(&refs.head).ok();
        let head: Option<Head> = head.and_then(|bytes| open(&bytes).ok());
        let time = head.map_or_else(stamp, |head| head.time);
        let blank = Meta::new(UNTITLED.into(), time);
        let synced = refs.base.map(|_| Synced {
            card: blank.card(),
            head: None,
            mints: 0,
        });
        let meta = Meta { synced, ..blank };
        let meta = match &content {
            Some(content) => described(meta, content, Facts::default()),
            None if refs.base == Some(refs.head) => Meta {
                home: Home::Server,
                ..meta
            },
            None => meta,
        };
        self.roomy(|store| store.file(doc, &meta))?;
        self.reread()
    }
}
