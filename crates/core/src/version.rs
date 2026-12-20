//! # Version Module
//!
//! Checkpoints of a document. A [`Head`] names the tree of a document's
//! working state at a moment, and the head it followed; sync commits heads.
//! Heads are not history: semantic versions minted by the author are.

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::hash::DeviceID;
use crate::hash::Hash;

/* API STRUCTURES */

/// Milliseconds since the Unix epoch: provenance only, never ordering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp(pub i64);

/// A checkpoint of a document's working state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// The head this one followed, if any.
    pub parent: Option<Hash>,
    /// The device that wrote it.
    pub device: DeviceID,
    /// When it was written.
    pub time: Stamp,
    /// The document's tree.
    pub tree: Hash,
    /// The document's next glyph id.
    pub next: u64,
}

/// Where a document stands on the device: its latest checkpoint, and the
/// sequence number of the last journal record that checkpoint includes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refs {
    /// The latest checkpoint.
    pub head: Hash,
    /// The last journal record it includes.
    pub seq: u64,
}

/* IMPLEMENTATIONS */

impl Object for Refs {
    const KIND: Kind = Kind::Refs;
    const SCHEMA: u8 = 1;
}

impl Encode for Refs {
    fn encode(&self, w: &mut Writer) {
        w.hash(&self.head);
        w.uint(self.seq);
        w.put(&Ext::default());
    }
}

impl Decode for Refs {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let head = r.hash()?;
        let seq = r.uint()?;
        r.get::<Ext>()?;
        Ok(Refs { head, seq })
    }
}

impl Object for Head {
    const KIND: Kind = Kind::Head;
    const SCHEMA: u8 = 1;
}

impl Encode for Stamp {
    fn encode(&self, w: &mut Writer) {
        w.int(self.0);
    }
}

impl Decode for Stamp {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Stamp(r.int()?))
    }
}

impl Encode for Head {
    fn encode(&self, w: &mut Writer) {
        w.bool(self.parent.is_some());
        self.parent
            .iter()
            .for_each(|p| w.hash(p));
        w.hash(&self.tree);
        w.uint(self.next);
        w.raw(self.device.bytes());
        w.put(&self.time);
        w.put(&Ext::default());
    }
}

impl Decode for Head {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let parent = match r.bool()? {
            true => Some(r.hash()?),
            false => None,
        };
        let tree = r.hash()?;
        let next = r.uint()?;
        let raw: [u8; 16] = r
            .raw(16)?
            .try_into()
            .unwrap_or_default();
        let device = DeviceID::new(raw);
        let time: Stamp = r.get()?;
        r.get::<Ext>()?;
        Ok(Head {
            parent,
            device,
            time,
            tree,
            next,
        })
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::open;
    use crate::codec::seal;

    #[test]
    fn heads_round_trip() {
        let head = Head {
            parent: Some(Hash::of(b"before")),
            device: DeviceID::new([3; 16]),
            tree: Hash::of(b"tree"),
            time: Stamp(1_797_000_000_000),
            next: 42,
        };
        assert_eq!(open::<Head>(&seal(&head)), Ok(head));
        let refs = Refs {
            head: Hash::of(b"head"),
            seq: 300,
        };
        assert_eq!(open::<Refs>(&seal(&refs)), Ok(refs));
    }
}
