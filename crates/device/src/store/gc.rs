//! # GC Module
//!
//! What the store keeps of its objects: everything a live document reaches, and
//! nothing else. A document reaches its latest checkpoint, the versions it
//! minted, and what the records of its journal not yet checkpointed name; a
//! checkpoint reaches its tree, and a tree whatever its glyphs name: a PDF's
//! file, or the version a linked portal stamps, which reaches that version's
//! tree in turn, so a link keeps its version after its source is deleted. A
//! document whose content is on the server alone reaches nothing, and neither
//! do the links to it reach its versions, which are on the server with it. The
//! checkpoints a document has not yet pushed to the server, back to the one it
//! last acknowledged, are kept by their heads, so a push can prove its head
//! descends from that one. What the app holds outside any document, such as the
//! buffer's entries, is kept too. A sweep removes the rest. It removes nothing
//! while anything it would follow cannot be read, rather than guess. Trees
//! never change, so what each names is remembered between sweeps.

use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::hash_map::Entry;
use std::fs;
use std::io;
use std::iter;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Result;
use anyhow::bail;
use stepanova_core::codec::Object;
use stepanova_core::codec::open;
use stepanova_core::edit::Edit;
use stepanova_core::glyph::Named;
use stepanova_core::glyph::Sourced;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_core::objects::Objects;
use stepanova_core::objects::present;
use stepanova_core::version;
use stepanova_core::version::Head;
use stepanova_core::version::Refs;

use crate::os::log::say;
use crate::store::docs::stored;
use crate::store::journal::Journal;

/* TYPE ALIASES */

/// A document, and the folder the store keeps it in.
type Folder = (DocID, PathBuf);

/// Documents without any one of which an object is not reached.
type Needs = BTreeSet<DocID>;

/* API STRUCTURES */

/// What each checkpoint and each tree read before names, by its hash: they
/// never change, so a sweep reads each one once. And of each of the `files`
/// gone through since it was stored, whether it holds what it should.
#[derive(Default)]
pub(crate) struct Known {
    pub(super) files: HashMap<Hash, bool>,
    trees: HashMap<Hash, Vec<Sourced>>,
    pub(super) heads: HashMap<Hash, Hash>,
}

/* STRUCTURES */

/// Where everything the store keeps is reached from: what the documents on
/// the device name, with the document each reaches it for, and what the app
/// holds; and the documents whose content is on the server alone.
struct Roots {
    named: Vec<(Option<DocID>, Sourced)>,
    away: HashSet<DocID>,
    dirs: Vec<PathBuf>,
}

/* IMPLEMENTATIONS */

impl Roots {
    /// The roots of the documents under `root`, and `held`.
    fn read(root: &Path, held: &[Sourced]) -> Result<Self> {
        Self::of(folders(root)?, held)
    }

    /// The roots of the documents in `folders`, and `held`.
    fn of(folders: Vec<Folder>, held: &[Sourced]) -> Result<Self> {
        let docs = folders
            .into_iter()
            .map(|(doc, dir)| {
                let meta = stored::<Meta>(&dir.join("meta"))?;
                Ok((doc, dir, meta))
            })
            .collect::<Result<Vec<_>>>()?;
        let (here, gone): (Vec<_>, Vec<_>) =
            docs.into_iter()
                .partition(|(_, _, meta)| {
                    meta.as_ref()
                        .is_none_or(|meta| meta.home == Home::Device)
                });
        let reached = here
            .iter()
            .map(|(doc, dir, meta)| {
                let named = reached(dir, meta.as_ref())?;
                Ok(named
                    .into_iter()
                    .map(|named| (Some(*doc), named))
                    .collect())
            })
            .collect::<Result<Vec<Vec<_>>>>()?;
        let held = held
            .iter()
            .map(|named| (None, *named));
        Ok(Self {
            away: gone
                .into_iter()
                .map(|(doc, ..)| doc)
                .collect(),
            dirs: here
                .into_iter()
                .map(|(_, dir, _)| dir)
                .collect(),
            named: reached
                .into_iter()
                .flatten()
                .chain(held)
                .collect(),
        })
    }

    /// Every object reached in `objects`, but for the versions of documents
    /// whose content is on the server alone.
    fn follow(&self, known: (&Objects, &mut Known)) -> Result<HashSet<Hash>> {
        let gone = |doc| self.away.contains(&doc);
        let from = self
            .named
            .iter()
            .map(|(_, named)| *named)
            .collect();
        Ok(reach(known, from, gone)?
            .into_iter()
            .filter(|(source, _)| !source.is_some_and(gone))
            .map(|(_, Named::Head(hash) | Named::File(hash))| hash)
            .collect())
    }

    /// Every object reached in `objects`, as [`Self::follow`] has them, with
    /// the documents each way to it goes through: once the content of any of
    /// those is on the server alone, nothing reaches it.
    fn needs(
        &self,
        (objects, known): (&Objects, &mut Known),
    ) -> Result<HashMap<Hash, Needs>> {
        let mut seen: HashMap<Named, Needs> = HashMap::new();
        let mut work: Vec<(Sourced, Needs)> = self
            .named
            .iter()
            .map(|(doc, named)| (*named, doc.iter().copied().collect()))
            .collect();
        while let Some(((source, named), mut needs)) = work.pop() {
            if source.is_some_and(|source| self.away.contains(&source)) {
                continue;
            }
            needs.extend(source);
            match seen.entry(named) {
                Entry::Vacant(first) => {
                    first.insert(needs.clone());
                },
                Entry::Occupied(mut other) => {
                    let before = other.get().len();
                    other
                        .get_mut()
                        .retain(|doc| needs.contains(doc));
                    if other.get().len() == before {
                        continue;
                    }
                    needs = other.get().clone();
                },
            }
            let Named::Head(head) = named else {
                continue;
            };
            let Some(tree) = known.tree(objects, head)? else {
                continue;
            };
            let below = known.names(objects, tree)?;
            work.extend(
                iter::once((None, Named::File(tree)))
                    .chain(below)
                    .map(|named| (named, needs.clone())),
            );
        }
        Ok(seen
            .into_iter()
            .map(|(Named::Head(hash) | Named::File(hash), needs)| (hash, needs))
            .collect())
    }

    /// The versions links stamp in what `docs` name, or in all there is if
    /// that is nothing, each with the document it is a version of.
    fn stamps(
        &self,
        known: (&Objects, &mut Known),
        docs: Option<&[DocID]>,
    ) -> Result<HashSet<(DocID, Hash)>> {
        let within = |doc: &Option<DocID>| {
            docs.is_none_or(|docs| doc.is_some_and(|doc| docs.contains(&doc)))
        };
        let from = self
            .named
            .iter()
            .filter(|(doc, _)| within(doc))
            .map(|(_, named)| *named)
            .collect();
        Ok(
            reach(known, from, |doc| self.away.contains(&doc))?
                .into_iter()
                .filter_map(|(source, named)| match named {
                    Named::Head(head) => Some((source?, head)),
                    Named::File(_) => None,
                })
                .collect(),
        )
    }
}

impl Known {
    /// The tree of checkpoint `head`, if that is stored.
    fn tree(&mut self, objects: &Objects, head: Hash) -> Result<Option<Hash>> {
        if let Some(tree) = self.heads.get(&head) {
            return Ok(Some(*tree));
        }
        let tree = read::<Head>(objects, &head)?.map(|read| read.tree);
        self.heads
            .extend(tree.map(|tree| (head, tree)));
        Ok(tree)
    }

    /// Whether `objects` holds what `named` names: a checkpoint only with
    /// its tree and the files that names, and only if both read. Versions
    /// its links stamp may be missing, as where they come from has none.
    pub(crate) fn holds(&mut self, objects: &Objects, named: Named) -> bool {
        let head = match named {
            Named::File(file) => return self.has(objects, file),
            Named::Head(head) => head,
        };
        let Ok(Some(tree)) = self.tree(objects, head) else {
            return false;
        };
        let names = self.names(objects, tree);
        let whole = names.is_ok_and(|names| {
            names
                .iter()
                .all(|(_, named)| match named {
                    Named::File(file) => self.has(objects, *file),
                    Named::Head(_) => true,
                })
        });
        whole && objects.has(&head) && objects.has(&tree)
    }

    /// Whether `objects` holds `file`, not known to be damaged.
    fn has(&self, objects: &Objects, file: Hash) -> bool {
        objects.has(&file) && self.files.get(&file) != Some(&false)
    }

    /// What tree `tree` names, or nothing if it is not stored.
    fn names(&mut self, objects: &Objects, tree: Hash) -> Result<Vec<Sourced>> {
        if let Some(names) = self.trees.get(&tree) {
            return Ok(names.clone());
        }
        let Some(read) = read::<Tree>(objects, &tree)? else {
            return Ok(Vec::new());
        };
        let names = read.sourced();
        self.trees
            .insert(tree, names.clone());
        Ok(names)
    }
}

/// What the documents under `root` that can be read name themselves.
pub(crate) fn begun(root: &Path) -> Result<Vec<Sourced>> {
    Ok(folders(root)?
        .into_iter()
        .filter_map(|folder| Roots::of(vec![folder], &[]).ok())
        .flat_map(|roots| roots.named)
        .map(|(_, named)| named)
        .collect())
}

/// Has `known` know of one more checkpoint that `unread` has, and puts what
/// that names there in its place; passes over what does not read. Nothing is
/// left there once all are known.
pub(crate) fn learn(
    (objects, known): (&Objects, &mut Known),
    unread: &mut Vec<Sourced>,
) {
    let mut learned = false;
    while let Some((source, named)) = unread.pop() {
        let Named::Head(head) = named else {
            continue;
        };
        if known.heads.contains_key(&head) {
            continue;
        }
        if learned {
            unread.push((source, named));
            return;
        }
        let tree = known
            .tree(objects, head)
            .ok()
            .flatten();
        let below = tree.and_then(|tree| known.names(objects, tree).ok());
        learned = tree.is_some();
        unread.extend(below.unwrap_or_default());
    }
}

/// Removes every object of `objects` that neither a document under `root`
/// nor `held` reaches. Returns how many it removed.
pub(crate) fn sweep(
    root: &Path,
    objects: &Objects,
    (held, known): (&[Sourced], &mut Known),
) -> Result<usize> {
    let roots = Roots::read(root, held)?;
    let chains = roots
        .dirs
        .iter()
        .map(|dir| unpushed(dir, objects))
        .collect::<Result<Vec<Vec<Hash>>>>()?;
    let mut keep = roots.follow((objects, known))?;
    keep.extend(chains.into_iter().flatten());
    let gone: Vec<Hash> = objects
        .list()?
        .into_iter()
        .filter(|hash| !keep.contains(hash))
        .collect();
    gone.iter()
        .try_for_each(|hash| objects.remove(hash))?;
    known
        .files
        .retain(|file, _| keep.contains(file));
    known
        .trees
        .retain(|tree, _| keep.contains(tree));
    known
        .heads
        .retain(|head, _| keep.contains(head));
    Ok(gone.len())
}

/// The bytes each of `docs` would free, were its content on the server
/// alone: those of what nothing else under `root`, nor `held`, then reaches.
pub(crate) fn weigh(
    root: &Path,
    objects: &Objects,
    (held, known): (&[Sourced], &mut Known),
    docs: &[DocID],
) -> Result<Vec<(DocID, u64)>> {
    let roots = Roots::read(root, held)?;
    let mut freed: HashMap<DocID, u64> = docs
        .iter()
        .map(|doc| (*doc, 0))
        .collect();
    roots
        .needs((objects, known))?
        .into_iter()
        .filter(|(_, needs)| {
            needs
                .iter()
                .any(|doc| freed.contains_key(doc))
        })
        .collect::<Vec<_>>()
        .into_iter()
        .try_for_each(|(hash, needs)| {
            let size = size(&objects.path(&hash))?;
            needs.iter().for_each(|doc| {
                freed
                    .entry(*doc)
                    .and_modify(|sum| *sum += size);
            });
            anyhow::Ok(())
        })?;
    Ok(docs
        .iter()
        .filter_map(|doc| Some((*doc, *freed.get(doc)?)))
        .collect())
}

/// The versions that links of the documents under `root` stamp, those of
/// documents whose content is on the server alone included, each with the
/// document it is a version of; only what `docs` stamp, if any are given.
pub(crate) fn stamped(
    root: &Path,
    known: (&Objects, &mut Known),
    docs: Option<&[DocID]>,
) -> Result<HashSet<(DocID, Hash)>> {
    Roots::read(root, &[])?.stamps(known, docs)
}

/// As [`stamped`] of all there is, as far as it can be read: what stamps a
/// document that cannot be is not told, and hides nothing another stamps.
/// Only for what may miss some: never to tell what may be let go of.
pub(crate) fn gleaned(
    root: &Path,
    (objects, known): (&Objects, &mut Known),
) -> Result<HashSet<(DocID, Hash)>> {
    let stamps = folders(root)?
        .into_iter()
        .filter_map(|folder| {
            let doc = folder.0;
            Roots::of(vec![folder], &[])
                .and_then(|roots| roots.stamps((objects, known), None))
                .inspect_err(|e| say!("store: links of {doc}: {e:#}"))
                .ok()
        })
        .flatten()
        .collect();
    Ok(stamps)
}

/// The folder of every document under `root`.
fn folders(root: &Path) -> Result<Vec<Folder>> {
    let docs = root.join("docs");
    let names = fs::read_dir(&docs)?
        .map(|entry| entry.map(|e| e.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    Ok(names
        .iter()
        .filter_map(|name| DocID::parse(name.to_str()?))
        .map(|doc| (doc, docs.join(doc.to_string())))
        .collect())
}

/// What `from` reaches in `objects`, itself included: following checkpoints
/// to their trees and trees to what they name, as `known` remembers it, or
/// as reading them tells it, but not on from the versions of documents that
/// are `gone`. A missing object reaches nothing.
fn reach(
    (objects, known): (&Objects, &mut Known),
    from: Vec<Sourced>,
    gone: impl Fn(DocID) -> bool,
) -> Result<HashSet<Sourced>> {
    let mut seen = HashSet::new();
    let mut work = from;
    while let Some(next) = work.pop() {
        let (source, named) = next;
        if !seen.insert(next) || source.is_some_and(&gone) {
            continue;
        }
        let Named::Head(head) = named else {
            continue;
        };
        let Some(tree) = known.tree(objects, head)? else {
            continue;
        };
        seen.insert((None, Named::File(tree)));
        work.extend(known.names(objects, tree)?);
    }
    Ok(seen)
}

/// What the document in `dir`, whose entry is `meta`, reaches directly: its
/// latest checkpoint, its minted versions, and what its journal's records
/// since name. A folder without refs is no document yet, and one without an
/// entry has minted nothing.
fn reached(dir: &Path, meta: Option<&Meta>) -> Result<Vec<Sourced>> {
    let Some(refs) = stored::<Refs>(&dir.join("refs"))? else {
        return Ok(Vec::new());
    };
    if meta.is_some_and(Meta::unread) {
        bail!(
            "{} has versions this build cannot read.",
            dir.display()
        );
    }
    let mints = meta.map_or(&[][..], |meta| &meta.mints);
    let (records, _) = Journal::replay(&dir.join("journal"), refs.seq)?;
    let journaled = records
        .iter()
        .filter_map(|(_, bytes)| open::<Edit>(bytes).ok())
        .flat_map(|edit| named(&edit));
    Ok(mints
        .iter()
        .map(|mint| mint.head)
        .chain([refs.head])
        .map(|head| (None, Named::Head(head)))
        .chain(journaled)
        .collect())
}

/// The checkpoints of the document in `dir` that its latest one follows,
/// back to the one the server last acknowledged: the chain a push still has
/// to send, kept by their heads alone, not their trees. A document the
/// server never acknowledged needs none, since its first push sends only
/// its latest checkpoint.
fn unpushed(dir: &Path, objects: &Objects) -> Result<Vec<Hash>> {
    let Some(refs) = stored::<Refs>(&dir.join("refs"))? else {
        return Ok(Vec::new());
    };
    if refs.base.is_none() {
        return Ok(Vec::new());
    }
    let (ahead, _) = version::since(objects, refs.head, refs.base);
    Ok(ahead
        .into_iter()
        .map(|(hash, _)| hash)
        .collect())
}

/// The object `hash` names, if it is stored.
fn read<T: Object>(objects: &Objects, hash: &Hash) -> Result<Option<T>> {
    let bytes = present(objects.read(hash))?;
    Ok(bytes
        .map(|bytes| open(&bytes))
        .transpose()?)
}

/// The bytes the file at `path` takes, or none if there is no such file.
fn size(path: &Path) -> io::Result<u64> {
    Ok(present(fs::metadata(path))?.map_or(0, |file| file.len()))
}

/// What the trees an edit inserts, and the bodies it sets, name.
pub(crate) fn named(edit: &Edit) -> Vec<Sourced> {
    match edit {
        Edit::Insert { tree, .. } => tree.sourced(),
        Edit::Set { id, body } => Tree::leaf(*id, body.clone()).sourced(),
        Edit::Batch(edits) => edits
            .iter()
            .flat_map(named)
            .collect(),
        Edit::Remove { .. } => Vec::new(),
    }
}
