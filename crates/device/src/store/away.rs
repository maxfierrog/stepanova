//! # Away Module
//!
//! Documents whose content is on the server alone, to make room on the
//! tablet. Unloading one keeps its entry, so its title, its versions and the
//! links it holds stay in the library, and its preview, as it was last
//! drawn; its latest checkpoint, its versions' and its journal go, with
//! whatever nothing else names. Only what the server has acknowledged whole
//! is unloaded, and as it may have lost some of it since, the content goes
//! only once the sync thread has seen that all of it is there: until then
//! the document is parting, and is back at once if wanted. After, it comes
//! back once it is wanted and the server is in reach: the sync thread asks
//! which are wanted, fetches each, and hands it over to be stored. This is
//! apart from deleting a document, which has the server let go of it too.

use std::collections::BTreeSet;
use std::collections::HashSet;
use std::fs;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use stepanova_core::glyph::Named;
use stepanova_core::glyph::Sourced;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::link::Link;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_core::objects::present;
use stepanova_core::objects::replace;
use stepanova_core::session;
use stepanova_core::session::Asked;
use stepanova_core::version::Refs;

use crate::os::device;
use crate::os::log::say;
use crate::ports::News;
use crate::store::backup::Kept;
use crate::store::backup::owes;
use crate::store::backup::rooted;
use crate::store::docs::Store;
use crate::store::gc;

/* CONSTANTS */

/// The preview of a document whose content is on the server alone.
const COVER: &str = "cover";

/* API STRUCTURES */

/// A document to come back from the server: it, its latest checkpoint,
/// if its refs read, those of its versions, and those that links to it
/// stamp; and whether it is worn, only the latest checkpoint the server took
/// being fetched, as that alone does not read, or a file it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub(crate) stamps: BTreeSet<Hash>,
    pub(crate) latest: Option<Hash>,
    pub(crate) mints: Vec<Hash>,
    pub(crate) doc: DocID,
    pub(crate) worn: bool,
}

/// What the server should hold of a document whose content is on it alone:
/// its latest checkpoint and its versions; and, if it is parting, the
/// content still being `here`, all that they name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Distant {
    pub(crate) hashes: Vec<Hash>,
    pub(crate) doc: DocID,
    pub(crate) here: bool,
}

/* IMPLEMENTATIONS */

impl Store {
    /// Has the content of those of `docs` that the server took whole part from
    /// the tablet, and keeps what comes with each as its preview. Returns
    /// which those are; nothing changes of the others.
    pub(super) fn unload(
        &mut self,
        docs: &[(DocID, Option<Vec<u8>>)],
    ) -> Result<Vec<DocID>> {
        let whole: HashSet<DocID> = self.whole()?.into_iter().collect();
        Ok(docs
            .iter()
            .filter(|(doc, cover)| {
                let of = (*doc, whole.contains(doc));
                self.roomy(|store| store.unloaded(of, cover.as_deref()))
                    .inspect_err(|e| say!("store: {e:#}"))
                    .is_ok()
            })
            .map(|(doc, _)| *doc)
            .collect())
    }

    /// Has the content of `doc` part from the tablet, and keeps `cover` as its
    /// preview, if the server took it `whole`.
    fn unloaded(
        &mut self,
        (doc, whole): (DocID, bool),
        cover: Option<&[u8]>,
    ) -> Result<()> {
        let entry = self.entry(doc)?;
        let meta = self.counted(doc, entry);
        if meta.home == Home::Device && !whole {
            bail!("The server does not hold all of {doc} yet.");
        }
        let dir = self.dir(doc);
        if let Some(cover) = cover {
            replace(&dir.join(COVER), cover)?;
        }
        let meta = Meta {
            home: Home::Server,
            ..meta
        };
        self.file(doc, &meta)?;
        self.dismiss(doc);
        self.parting.insert(doc);
        present(fs::remove_dir_all(dir.join("journal")))?;
        Ok(())
    }

    /// Has `doc`, whose content is on the server alone, come back once that
    /// is in reach, or at once if it is still parting, if `wanted`, or stay
    /// there. Leaves any other document as it is; a worn one is sought
    /// again, if the server turned out not to have it.
    pub(crate) fn want(&mut self, doc: DocID, wanted: bool) -> Result<()> {
        if let (true, Some(lost)) = (wanted, self.worn.get_mut(&doc)) {
            *lost = false;
        }
        let meta = self.entry(doc)?;
        let home = match (meta.home, wanted) {
            (Home::Device, _) => return Ok(()),
            (_, true) => Home::Wanted,
            (_, false) => Home::Server,
        };
        self.file(doc, &Meta { home, ..meta })?;
        if wanted && self.parting.contains(&doc) && self.land(doc, &[])? {
            self.tell(News::Landed(doc, Ok(())));
        }
        Ok(())
    }

    /// Lets go of the content of `doc`, all of which the server was seen to
    /// hold.
    pub(crate) fn part(&mut self, doc: DocID) -> Result<()> {
        self.untidy |= self.parting.remove(&doc);
        Ok(())
    }

    /// Takes back every document that is parting, as when the server is not
    /// the one that took them.
    pub(super) fn stay(&mut self) {
        let docs: Vec<DocID> = self
            .parting
            .iter()
            .copied()
            .collect();
        docs.into_iter().for_each(|doc| {
            if let Err(e) = self.want(doc, true) {
                say!("store: {doc} is not back: {e:#}");
            }
        });
    }

    /// The documents unloaded that are still here, whole, as after the store
    /// closed before the server was seen to hold them.
    pub(super) fn leaving(&self) -> HashSet<DocID> {
        self.catalog()
            .into_iter()
            .filter(|(_, meta)| meta.home != Home::Device)
            .map(|(doc, _)| doc)
            .filter(|doc| {
                self.content(*doc)
                    .is_ok_and(|all| {
                        all.iter()
                            .all(|hash| self.objects.has(hash))
                    })
            })
            .collect()
    }

    /// All that the latest checkpoint of `doc` and its versions name, those
    /// included. Fails unless they are here.
    fn content(&self, doc: DocID) -> Result<Vec<Hash>> {
        let heads = self.heads(doc, &self.entry(doc)?);
        if heads.is_empty() {
            bail!("Document {doc} has no refs.");
        }
        let shown = heads
            .into_iter()
            .map(|head| self.shown(head))
            .collect::<Result<Vec<_>>>()?;
        Ok(shown.concat())
    }

    /// The checkpoints of the documents that are parting, which sweeps keep.
    pub(super) fn parted(&self) -> Vec<Sourced> {
        self.parting
            .iter()
            .filter_map(|doc| Some((*doc, self.entry(*doc).ok()?)))
            .flat_map(|(doc, meta)| self.heads(doc, &meta))
            .map(|head| (None, Named::Head(head)))
            .collect()
    }

    /// What the server should hold of each document on it alone.
    pub(crate) fn distant(&self) -> Vec<Distant> {
        self.catalog()
            .into_iter()
            .filter(|(_, meta)| meta.home != Home::Device)
            .map(|(doc, meta)| {
                let parting = self.parting.contains(&doc);
                let whole = parting.then(|| self.content(doc));
                let whole = whole.and_then(Result::ok);
                Distant {
                    here: whole.is_some(),
                    hashes: whole.unwrap_or_else(|| self.heads(doc, &meta)),
                    doc,
                }
            })
            .collect()
    }

    /// The latest checkpoint of `doc`, and those of its versions, as `meta`
    /// lists them.
    fn heads(&self, doc: DocID, meta: &Meta) -> Vec<Hash> {
        let mints = meta
            .mints
            .iter()
            .map(|mint| mint.head);
        self.latest(doc)
            .into_iter()
            .chain(mints)
            .collect()
    }

    /// Whether anything is to come back from the server, as
    /// [`Store::wanted`] has it.
    pub(crate) fn awaits(&mut self) -> Result<bool> {
        self.routines()?;
        let docs = self.catalog();
        Ok(self
            .worn
            .values()
            .any(|lost| !*lost)
            || docs
                .iter()
                .any(|(_, meta)| meta.home == Home::Wanted))
    }

    /// Whether a link that stamps a version may name what is not here: only
    /// what every version names tells which then.
    pub(crate) fn seeks(&mut self) -> Result<bool> {
        let docs = self.catalog();
        Ok(self.awaits()? || astray(&docs))
    }

    /// Has the sessions that a routine's answer waits for be wanted.
    fn routines(&mut self) -> Result<()> {
        self.asking()
            .into_iter()
            .filter(Asked::routine)
            .try_for_each(|asked| match self.entry(asked.doc) {
                Ok(meta) if meta.home == Home::Server => {
                    self.want(asked.doc, true)
                },
                _ => Ok(()),
            })
    }

    /// The documents to come back from the server, and those worn. The
    /// links that stamp them are told as far as the documents holding them
    /// can be read: one that cannot be keeps no other from coming back. A
    /// session that a routine's answer waits for is wanted by that.
    pub(crate) fn wanted(&mut self) -> Result<Vec<Wanted>> {
        self.routines()?;
        let worn: Vec<Wanted> = self
            .worn
            .iter()
            .filter(|(_, lost)| !**lost)
            .map(|(doc, _)| Wanted {
                latest: self
                    .refs(*doc)
                    .ok()
                    .map(|refs| refs.base.unwrap_or(refs.head)),
                stamps: BTreeSet::new(),
                mints: Vec::new(),
                worn: true,
                doc: *doc,
            })
            .collect();
        let docs: Vec<(DocID, Meta)> = self
            .catalog()
            .into_iter()
            .filter(|(_, meta)| meta.home == Home::Wanted)
            .collect();
        if docs.is_empty() {
            return Ok(worn);
        }
        let known = (&self.objects, &mut self.known);
        let stamps = gc::gleaned(&self.root, known)?;
        Ok(docs
            .into_iter()
            .map(|(doc, meta)| {
                let latest = self.latest(doc);
                let mints = meta
                    .mints
                    .iter()
                    .map(|mint| mint.head)
                    .filter(|head| Some(*head) != latest)
                    .collect();
                let stamps = stamps
                    .iter()
                    .filter(|(source, _)| *source == doc)
                    .map(|(_, head)| *head)
                    .collect();
                Wanted {
                    stamps,
                    latest,
                    mints,
                    doc,
                    worn: false,
                }
            })
            .chain(worn)
            .collect())
    }

    /// The latest checkpoint of `doc`, if its refs read.
    fn latest(&self, doc: DocID) -> Option<Hash> {
        self.refs(doc)
            .ok()
            .map(|refs| refs.head)
    }

    /// Those of `docs` whose content is on the server alone, or is to stay
    /// there: that of those the store lacks, while the disk has no room to
    /// spare.
    pub(crate) fn away(&self, docs: &BTreeSet<DocID>) -> BTreeSet<DocID> {
        let short = self.room > 0
            && device::disk(&self.root)
                .is_some_and(|disk| disk.size - disk.used < self.room);
        docs.iter()
            .copied()
            .filter(|doc| {
                self.here(*doc).is_err() || short && !self.exists(*doc)
            })
            .collect()
    }

    /// The versions the tablet lacks that links stamp, of documents it no
    /// longer has: as of one deleted once its content was on the server
    /// alone. What stamps them is told as far as it can be read.
    pub(crate) fn strays(&mut self) -> Result<BTreeSet<Hash>> {
        let docs = self.catalog();
        if !astray(&docs) {
            return Ok(BTreeSet::new());
        }
        let known: BTreeSet<DocID> = docs
            .iter()
            .map(|(doc, _)| *doc)
            .collect();
        let found = gc::gleaned(&self.root, (&self.objects, &mut self.known))?;
        Ok(found
            .into_iter()
            .filter(|(source, _)| !known.contains(source))
            .map(|(_, head)| head)
            .filter(|head| {
                let head = Named::Head(*head);
                !self
                    .known
                    .holds(&self.objects, head)
            })
            .collect())
    }

    /// Stores `objects`, fetched for `doc`, whose content is then on the
    /// device again, or whose latest checkpoint reads again. Returns whether
    /// it is still wanted: if not, it stores nothing.
    pub(crate) fn land(
        &mut self,
        doc: DocID,
        objects: &[(Hash, Kept)],
    ) -> Result<bool> {
        let entry = self.entry(doc);
        let worn = self.worn.contains_key(&doc);
        let Some(meta) = entry
            .ok()
            .filter(|meta| worn || meta.home == Home::Wanted)
        else {
            return Ok(false);
        };
        self.adopt(objects)?;
        self.roomy(|store| store.landed(doc, &meta))?;
        Ok(true)
    }

    /// Has the content of `doc`, whose entry is `meta`, count as here again,
    /// all of it being stored.
    fn landed(&mut self, doc: DocID, meta: &Meta) -> Result<()> {
        let content = self.version(self.refs(doc)?.head)?;
        if self.worn.contains_key(&doc) {
            let files = content.tree().files();
            let whole = files
                .into_iter()
                .map(Named::File)
                .all(|file| {
                    self.known
                        .holds(&self.objects, file)
                });
            match whole {
                false => self.worn.insert(doc, true),
                true => self.worn.remove(&doc),
            };
            return Ok(());
        }
        let meta = Meta {
            count: session::count(&content).or(meta.count),
            root: rooted(&content).unwrap_or(meta.root),
            links: Link::all(&content),
            home: Home::Device,
            ..meta.clone()
        };
        self.file(doc, &meta)?;
        self.parting.remove(&doc);
        self.reconciled(doc, &content);
        Ok(())
    }

    /// Fails if the content of `doc` is on the server alone.
    pub(super) fn here(&self, doc: DocID) -> Result<()> {
        let home = self
            .entry(doc)
            .map(|meta| meta.home);
        if home.is_ok_and(|home| home != Home::Device) {
            bail!("The content of {doc} is on the server.");
        }
        Ok(())
    }

    /// The preview kept of `doc`.
    pub(crate) fn cover(&self, doc: DocID) -> Result<Vec<u8>> {
        fs::read(self.dir(doc).join(COVER))
            .with_context(|| format!("the preview of {doc}"))
    }

    /// Those of `docs`, or of all documents, that may be unloaded, and the
    /// bytes each would free: those of what nothing else on the tablet names,
    /// which only once every version is read can be told.
    pub(super) fn spare(
        &mut self,
        docs: Option<&[DocID]>,
    ) -> Result<Vec<(DocID, Option<u64>)>> {
        let mut whole = self.whole()?;
        whole.retain(|doc| docs.is_none_or(|docs| docs.contains(doc)));
        if self.reads() {
            return Ok(whole
                .into_iter()
                .map(|doc| (doc, None))
                .collect());
        }
        let held = self.reserved();
        let known = &mut self.known;
        let freed =
            gc::weigh(&self.root, &self.objects, (&held, known), &whole)?;
        Ok(freed
            .into_iter()
            .map(|(doc, bytes)| (doc, Some(bytes)))
            .collect())
    }

    /// The documents on the tablet that the server holds whole, with every
    /// version of theirs that links stamp: those that documents it does not
    /// hold whole stamp, it may lack.
    fn whole(&mut self) -> Result<Vec<DocID>> {
        let (whole, owed): (Vec<_>, Vec<_>) = self
            .catalog()
            .into_iter()
            .filter(|(_, meta)| meta.home == Home::Device)
            .partition(|(doc, meta)| {
                self.settled(*doc, meta)
                    .unwrap_or(false)
            });
        let owed: Vec<DocID> = owed
            .into_iter()
            .map(|(doc, _)| doc)
            .collect();
        let known = (&self.objects, &mut self.known);
        let stamps = gc::stamped(&self.root, known, Some(&owed))?;
        let linked: BTreeSet<DocID> = stamps
            .into_iter()
            .map(|(source, _)| source)
            .collect();
        Ok(whole
            .into_iter()
            .map(|(doc, _)| doc)
            .filter(|doc| !linked.contains(doc))
            .collect())
    }

    /// Whether the server holds all there is of `doc`, whose entry is
    /// `meta`: its latest checkpoint, with no edit since, its card and its
    /// versions; and none of its questions waits.
    fn settled(&self, doc: DocID, meta: &Meta) -> Result<bool> {
        let refs = self.refs(doc)?;
        let has = !owes(&refs, meta) && !meta.unread();
        Ok(has && self.quiet(doc, &refs)?)
    }

    /// Points `doc`, whose content is on the server alone, at `head`, the
    /// latest the server holds of it. What was parting of it, if older, is
    /// let go of.
    pub(super) fn follow(&mut self, doc: DocID, head: Hash) -> Result<()> {
        if self.latest(doc) != Some(head) {
            self.part(doc)?;
        }
        let refs = self.refs(doc)?;
        let refs = Refs { head, ..refs };
        self.point(doc, &refs.based(Some(head)))
    }
}

/// Whether any of `docs`, which are all there are, links to one that is not
/// among them.
fn astray(docs: &[(DocID, Meta)]) -> bool {
    let known: BTreeSet<DocID> = docs
        .iter()
        .map(|(doc, _)| *doc)
        .collect();
    docs.iter()
        .flat_map(|(_, meta)| &meta.links)
        .any(|link| !known.contains(&link.path.doc))
}
