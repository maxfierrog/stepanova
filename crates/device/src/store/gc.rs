//! # GC Module
//!
//! What the store keeps of its objects: everything a live document reaches,
//! and nothing else. A document reaches its latest checkpoint, the versions
//! it minted, and what the records of its journal not yet checkpointed
//! name; a checkpoint reaches its tree, and a tree whatever its glyphs name:
//! a PDF's file, or the version a linked portal stamps, which reaches that
//! version's tree in turn, so a link keeps its version after its source is
//! deleted. The checkpoints a document has not yet pushed to the server,
//! back to the one it last acknowledged, are kept by their heads, so a push
//! can prove its head descends from that one. What the app holds outside
//! any document, such as the buffer's
//! entries, is kept too. A sweep removes the rest. It removes nothing while
//! anything it would follow cannot be read, rather than guess. Trees never
//! change, so what each names is remembered between sweeps.

use std::collections::HashMap;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::io::ErrorKind;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Result;
use anyhow::bail;
use stepanova_core::codec::Object;
use stepanova_core::codec::open;
use stepanova_core::edit::Edit;
use stepanova_core::glyph::Named;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Meta;
use stepanova_core::objects::Objects;
use stepanova_core::version::Head;
use stepanova_core::version::Refs;

use crate::store::journal::Journal;

/* TYPE ALIASES */

/// What each tree read before names, by the tree's hash: trees never
/// change, so a sweep reads each one once.
pub(crate) type Known = HashMap<Hash, Vec<Named>>;

/* IMPLEMENTATIONS */

/// Removes every object of `objects` that neither a document under `root`
/// nor `held` reaches. Returns how many it removed.
pub(crate) fn sweep(
    root: &Path,
    objects: &Objects,
    (held, known): (&[Named], &mut Known),
) -> Result<usize> {
    let docs = fs::read_dir(root.join("docs"))?
        .map(|entry| entry.map(|e| e.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    let dirs: Vec<PathBuf> = docs
        .iter()
        .filter_map(|name| DocID::parse(name.to_str()?))
        .map(|doc| {
            root.join("docs")
                .join(doc.to_string())
        })
        .collect();
    let roots = dirs
        .iter()
        .map(|dir| reached(dir))
        .collect::<Result<Vec<Vec<Named>>>>()?;
    let chains = dirs
        .iter()
        .map(|dir| unpushed(dir, objects))
        .collect::<Result<Vec<Vec<Hash>>>>()?;
    let mut keep = follow(
        (objects, known),
        roots
            .into_iter()
            .flatten()
            .chain(held.iter().copied())
            .collect(),
    )?;
    keep.extend(chains.into_iter().flatten());
    let gone: Vec<Hash> = objects
        .list()?
        .into_iter()
        .filter(|hash| !keep.contains(hash))
        .collect();
    gone.iter()
        .try_for_each(|hash| objects.remove(hash))?;
    known.retain(|tree, _| keep.contains(tree));
    Ok(gone.len())
}

/// What the document in `dir` reaches directly: its latest checkpoint, its
/// minted versions, and what its journal's records since name. A folder
/// without refs is no document yet, and one without an entry has minted
/// nothing.
fn reached(dir: &Path) -> Result<Vec<Named>> {
    let refs = match fs::read(dir.join("refs")) {
        Ok(bytes) => open::<Refs>(&bytes)?,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mints = match fs::read(dir.join("meta")) {
        Ok(entry) => {
            let meta = open::<Meta>(&entry)?;
            if meta.unread() {
                bail!(
                    "{} has versions this build cannot read.",
                    dir.display()
                );
            }
            meta.mints
        },
        Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    let (records, _) = Journal::replay(&dir.join("journal"), refs.seq)?;
    let journaled = records
        .iter()
        .filter_map(|(_, bytes)| open::<Edit>(bytes).ok())
        .flat_map(|edit| named(&edit));
    Ok(mints
        .into_iter()
        .map(|mint| Named::Head(mint.head))
        .chain([Named::Head(refs.head)])
        .chain(journaled)
        .collect())
}

/// The checkpoints of the document in `dir` that its latest one follows,
/// back to the one the server last acknowledged: the chain a push still has
/// to send, kept by their heads alone, not their trees. A document the
/// server never acknowledged needs none, since its first push sends only
/// its latest checkpoint.
fn unpushed(dir: &Path, objects: &Objects) -> Result<Vec<Hash>> {
    let refs = match fs::read(dir.join("refs")) {
        Ok(bytes) => open::<Refs>(&bytes)?,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    if refs.base.is_none() {
        return Ok(Vec::new());
    }
    let mut chain = Vec::new();
    let mut at =
        read::<Head>(objects, &refs.head)?.and_then(|head| head.parent);
    while let Some(hash) = at.filter(|hash| Some(*hash) != refs.base) {
        chain.push(hash);
        at = read::<Head>(objects, &hash)?.and_then(|head| head.parent);
    }
    Ok(chain)
}

/// Every object `roots` reach in `objects`, following checkpoints to their
/// trees and trees to what they name, as `known` remembers it of trees read
/// before, or as reading them tells it. A missing object reaches nothing.
fn follow(
    (objects, known): (&Objects, &mut Known),
    mut roots: Vec<Named>,
) -> Result<HashSet<Hash>> {
    let mut keep = HashSet::new();
    while let Some(next) = roots.pop() {
        let (Named::Head(hash) | Named::File(hash)) = next;
        if !keep.insert(hash) {
            continue;
        }
        let Named::Head(head) = next else {
            continue;
        };
        let Some(head) = read::<Head>(objects, &head)? else {
            continue;
        };
        keep.insert(head.tree);
        if let Some(named) = known.get(&head.tree) {
            roots.extend(named.iter().copied());
            continue;
        }
        let Some(tree) = read::<Tree>(objects, &head.tree)? else {
            continue;
        };
        let named = tree.named();
        roots.extend(named.iter().copied());
        known.insert(head.tree, named);
    }
    Ok(keep)
}

/// The object `hash` names, if it is stored.
fn read<T: Object>(objects: &Objects, hash: &Hash) -> Result<Option<T>> {
    match objects.read(hash) {
        Ok(bytes) => Ok(Some(open::<T>(&bytes)?)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// What the trees an edit inserts, and the bodies it sets, name.
fn named(edit: &Edit) -> Vec<Named> {
    match edit {
        Edit::Insert { tree, .. } => tree.named(),
        Edit::Set { body, .. } => body.named(),
        Edit::Batch(edits) => edits
            .iter()
            .flat_map(named)
            .collect(),
        Edit::Remove { .. } => Vec::new(),
    }
}
