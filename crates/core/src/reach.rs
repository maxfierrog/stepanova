//! # Reach Module
//!
//! What stored things lead to: a checkpoint to its tree, and a tree to
//! whatever its glyphs name, such as a PDF's file, or the version a link
//! stamps, which leads on in turn. Whoever lets go of objects follows this to
//! tell what is still needed. Checkpoints and trees never change, so what each
//! leads to is remembered, and read once.

use std::collections::HashMap;
use std::collections::HashSet;

use crate::codec::Object;
use crate::codec::open;
use crate::glyph::Named;
use crate::glyph::Sourced;
use crate::glyph::Tree;
use crate::hash::DocID;
use crate::hash::Hash;
use crate::objects::Objects;
use crate::objects::present;
use crate::version::Head;
use crate::version::Read;

/* API STRUCTURES */

/// What each checkpoint and each tree read before leads to, by its hash.
#[derive(Default)]
pub struct Known {
    trees: HashMap<Hash, Vec<Sourced>>,
    heads: HashMap<Hash, Step>,
}

/* STRUCTURES */

/// What a checkpoint says: its tree, and the one before it.
#[derive(Clone, Copy)]
struct Step {
    parent: Option<Hash>,
    tree: Hash,
}

/* IMPLEMENTATIONS */

impl Known {
    /// How many checkpoints it knows.
    pub fn len(&self) -> usize {
        self.heads.len()
    }

    /// Whether it knows none.
    pub fn is_empty(&self) -> bool {
        self.heads.is_empty()
    }

    /// Whether it knows checkpoint `head`.
    pub fn knows(&self, head: &Hash) -> bool {
        self.heads.contains_key(head)
    }

    /// Forgets all that `kept` does not hold of.
    pub fn retain(&mut self, kept: impl Fn(&Hash) -> bool) {
        self.trees
            .retain(|tree, _| kept(tree));
        self.heads
            .retain(|head, _| kept(head));
    }

    /// The tree of checkpoint `head`, if `objects` holds that.
    pub fn tree(
        &mut self,
        objects: &Objects,
        head: Hash,
    ) -> Read<Option<Hash>> {
        Ok(self
            .step(objects, head)?
            .map(|step| step.tree))
    }

    /// Checkpoint `head` and those before it, newest first, as far as
    /// `objects` holds them.
    pub fn chain(&mut self, objects: &Objects, head: Hash) -> Read<Vec<Hash>> {
        let mut chain = Vec::new();
        let mut at = Some(head);
        while let Some(head) = at {
            let Some(step) = self.step(objects, head)? else {
                break;
            };
            chain.push(head);
            at = step.parent;
        }
        Ok(chain)
    }

    /// What tree `tree` names, or nothing if `objects` does not hold it.
    pub fn names(
        &mut self,
        objects: &Objects,
        tree: Hash,
    ) -> Read<Vec<Sourced>> {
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

    /// What `from` reaches in `objects`, itself included: following
    /// checkpoints to their trees and trees to what they name, but not on from
    /// the versions of documents that are `gone`. A missing object reaches
    /// nothing.
    pub fn reach(
        &mut self,
        objects: &Objects,
        from: Vec<Sourced>,
        gone: impl Fn(DocID) -> bool,
    ) -> Read<HashSet<Sourced>> {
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
            let Some(tree) = self.tree(objects, head)? else {
                continue;
            };
            seen.insert((None, Named::File(tree)));
            work.extend(self.names(objects, tree)?);
        }
        Ok(seen)
    }

    /// Every object that checkpoints `heads` reach in `objects`, with `files`
    /// themselves.
    pub fn whole(
        &mut self,
        objects: &Objects,
        heads: impl IntoIterator<Item = Hash>,
        files: impl IntoIterator<Item = Hash>,
    ) -> Read<HashSet<Hash>> {
        let heads = heads.into_iter().map(Named::Head);
        let files = files.into_iter().map(Named::File);
        let from = heads
            .chain(files)
            .map(|named| (None, named))
            .collect();
        Ok(self
            .reach(objects, from, |_| false)?
            .into_iter()
            .map(|(_, Named::Head(hash) | Named::File(hash))| hash)
            .collect())
    }

    /// What checkpoint `head` says, if `objects` holds it.
    fn step(&mut self, objects: &Objects, head: Hash) -> Read<Option<Step>> {
        if let Some(step) = self.heads.get(&head) {
            return Ok(Some(*step));
        }
        let step = read::<Head>(objects, &head)?.map(|read| Step {
            parent: read.parent,
            tree: read.tree,
        });
        self.heads
            .extend(step.map(|step| (head, step)));
        Ok(step)
    }
}

/// The object `hash` names, if it is stored.
fn read<T: Object>(objects: &Objects, hash: &Hash) -> Read<Option<T>> {
    let bytes = present(objects.read(hash))?;
    Ok(bytes
        .map(|bytes| open(&bytes))
        .transpose()?)
}
