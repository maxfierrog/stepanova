//! # Edit Module
//!
//! Changes to a document. Every edit applied to a [`crate::glyph::Doc`]
//! yields its inverse, so undo is applying inverses and a journal of edits
//! replays a document exactly. An edit is also a journal record.

use thiserror::Error;

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error as Malformed;
use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::glyph::Body;
use crate::glyph::GlyphID;
use crate::glyph::Tree;

/* CONSTANTS */

const INSERT: u64 = 0;
const REMOVE: u64 = 1;
const BATCH: u64 = 2;
const SET: u64 = 3;

/* TYPE ALIASES */

/// The result of applying an edit.
pub type Outcome<T> = std::result::Result<T, Refusal>;

/* ENUMERATIONS */

/// A change to a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// Puts `tree` as kid number `at` of `parent`. The tree's ids must be
    /// new to the document.
    Insert {
        /// The glyph that receives the tree.
        parent: GlyphID,
        /// The tree, with its ids chosen.
        tree: Tree,
        /// Its position among the parent's kids.
        at: u32,
    },
    /// Removes a glyph and its subtree.
    Remove {
        /// The glyph removed.
        id: GlyphID,
    },
    /// Several edits applied as one, in order, never nested.
    Batch(Vec<Edit>),
    /// Gives a glyph a new body of the same kind, keeping its kids and its
    /// place: a session's turn changing state.
    Set {
        /// The new body.
        body: Body,
        /// The glyph.
        id: GlyphID,
    },
}

/// Why a document refused an edit.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Refusal {
    /// The parent cannot hold a glyph of that kind there.
    #[error("glyph {0:?} cannot hold that kind of glyph")]
    Rejects(GlyphID),
    /// No glyph has this id.
    #[error("no glyph {0:?}")]
    Missing(GlyphID),
    /// A new glyph reuses an id, or uses one outside the counted range.
    #[error("id {0:?} is taken or out of range")]
    Taken(GlyphID),
    /// A batch inside a batch.
    #[error("nested batch")]
    Nested,
    /// The glyph is in a linked portal's snap, which nothing changes.
    #[error("glyph {0:?} is frozen")]
    Frozen(GlyphID),
}

/* IMPLEMENTATIONS */

impl Object for Edit {
    const KIND: Kind = Kind::Record;
    const SCHEMA: u8 = 1;
}

impl Encode for Edit {
    fn encode(&self, w: &mut Writer) {
        match self {
            Edit::Insert { parent, tree, at } => {
                w.uint(INSERT);
                w.uint(parent.0);
                w.uint(u64::from(*at));
                w.put(tree);
            },
            Edit::Remove { id } => {
                w.uint(REMOVE);
                w.uint(id.0);
            },
            Edit::Batch(edits) => {
                w.uint(BATCH);
                w.uint(edits.len() as u64);
                edits.iter().for_each(|e| w.put(e));
            },
            Edit::Set { body, id } => {
                w.uint(SET);
                w.uint(id.0);
                w.put(body);
            },
        }
        w.put(&Ext::default());
    }
}

impl Decode for Edit {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        edit(r, false)
    }
}

/// An edit; a batch's own edits are `nested`, and may not be batches, so a
/// crafted record cannot nest batches deep enough to overflow the stack.
fn edit(r: &mut Reader<'_>, nested: bool) -> Result<Edit> {
    let edit = match r.uint()? {
        INSERT => {
            let parent = GlyphID(r.uint()?);
            let at = u32::try_from(r.uint()?).map_err(|_| Malformed::Range)?;
            let tree = r.get()?;
            Edit::Insert { parent, tree, at }
        },
        REMOVE => Edit::Remove {
            id: GlyphID(r.uint()?),
        },
        SET => Edit::Set {
            id: GlyphID(r.uint()?),
            body: r.get()?,
        },
        BATCH if !nested => {
            let count = r.count()?;
            let edits = (0..count)
                .map(|_| edit(r, true))
                .collect::<Result<Vec<Edit>>>()?;
            Edit::Batch(edits)
        },
        _ => return Err(Malformed::Range),
    };
    r.get::<Ext>()?;
    Ok(edit)
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::open;
    use crate::codec::seal;

    #[test]
    fn a_batch_inside_a_batch_is_refused_when_decoding() {
        let inner = Edit::Batch(vec![Edit::Remove { id: GlyphID(1) }]);
        let outer = Edit::Batch(vec![inner]);
        assert_eq!(open::<Edit>(&seal(&outer)), Err(Malformed::Range));
    }
}
