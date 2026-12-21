//! # Version Module
//!
//! Checkpoints of a document, and its versions. A [`Head`] names the tree
//! of a document's working state at a moment, and the head it followed;
//! sync commits heads. Heads are not history: the versions the author mints
//! are. A [`Mint`] gives a head a semantic version number, raised from the
//! last one as Semantic Versioning 2.0.0 has it, without pre-release or
//! build labels; the first version is 0.1.0. The device and the moment of a
//! mint's checkpoint are in its head.

use std::fmt;
use std::io;
use std::io::ErrorKind;
use std::iter;
use std::result;

use crate::codec::Decode;
use crate::codec::Encode;
use crate::codec::Error;
use crate::codec::Ext;
use crate::codec::Kind;
use crate::codec::Object;
use crate::codec::Reader;
use crate::codec::Result;
use crate::codec::Writer;
use crate::codec::open;
use crate::digest::Print;
use crate::edit::Refusal;
use crate::glyph::Doc;
use crate::glyph::Tree;
use crate::hash::DeviceID;
use crate::hash::Hash;
use crate::objects::Objects;

/* CONSTANTS */

const BASE: u16 = 2;
const PRINT: u16 = 2;

/* TYPE ALIASES */

/// What reading a stored version gives, or why it could not.
pub type Read<T> = result::Result<T, Unread>;

/* ENUMERATIONS */

/// Why a stored version cannot be read.
#[derive(Debug, thiserror::Error)]
pub enum Unread {
    /// An object it needs did not decode.
    #[error(transparent)]
    Codec(#[from] Error),
    /// Its tree is not a document.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// An object it needs could not be read.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// The part of a version number a new version raises.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bump {
    /// Raises the major number, zeroing the others.
    Major,
    /// Raises the minor number, zeroing the patch.
    Minor,
    /// Raises the patch number.
    Patch,
}

/* API STRUCTURES */

/// A semantic version number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Semver {
    /// Raised by changes that break what came before.
    pub major: u32,
    /// Raised by additions.
    pub minor: u32,
    /// Raised by fixes.
    pub patch: u32,
}

/// A version the author minted: a number naming a checkpoint, and the
/// digest of what that checkpoint holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mint {
    /// The digest of the document it names; none for versions minted
    /// before digests.
    pub print: Option<Print>,
    /// What the author said of it, perhaps nothing.
    pub message: String,
    /// Its number.
    pub number: Semver,
    /// When it was minted.
    pub time: Stamp,
    /// The checkpoint it names.
    pub head: Hash,
}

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
    /// The checkpoint the server last acknowledged, if any: the base the
    /// next push commits against, and where the chain still to push starts.
    pub base: Option<Hash>,
    /// The latest checkpoint.
    pub head: Hash,
    /// The last journal record it includes.
    pub seq: u64,
}

/* IMPLEMENTATIONS */

impl Semver {
    /// The number after `last` raised by `bump`, or 0.1.0 for the first.
    pub fn next(last: Option<Semver>, bump: Bump) -> Semver {
        let Some(last) = last else {
            return Semver {
                major: 0,
                minor: 1,
                patch: 0,
            };
        };
        let raise = |n: u32| n.saturating_add(1);
        match bump {
            Bump::Major => Semver {
                major: raise(last.major),
                minor: 0,
                patch: 0,
            },
            Bump::Minor => Semver {
                minor: raise(last.minor),
                patch: 0,
                ..last
            },
            Bump::Patch => Semver {
                patch: raise(last.patch),
                ..last
            },
        }
    }
}

impl fmt::Display for Semver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// The document checkpoint `head` names, as `objects` holds it.
pub fn doc(objects: &Objects, head: &Hash) -> Read<Doc> {
    let head: Head = open(&objects.read(head)?)?;
    let tree: Tree = open(&objects.read(&head.tree)?)?;
    Ok(Doc::from(tree, head.next)?)
}

/// Checkpoint `head` and those before it, newest first, each with what it
/// records, as far as `objects` holds them: a missing one ends the walk,
/// and one that cannot be read, or does not decode, ends it with its
/// error, so that no caller takes a failure for the end of the history.
pub fn ancestry(
    objects: &Objects,
    head: Hash,
) -> impl Iterator<Item = Read<(Hash, Head)>> + '_ {
    let mut at = Some(head);
    iter::from_fn(move || {
        let hash = at.take()?;
        let bytes = match objects.read(&hash) {
            Err(e) if e.kind() == ErrorKind::NotFound => return None,
            Err(e) => return Some(Err(Unread::Io(e))),
            Ok(bytes) => bytes,
        };
        let checkpoint = open::<Head>(&bytes);
        if let Ok(head) = &checkpoint {
            at = head.parent;
        }
        Some(
            checkpoint
                .map(|head| (hash, head))
                .map_err(Unread::Codec),
        )
    })
}

/// Whether a document whose content has digest `print` is what the
/// latest of `mints` holds: nothing to mint.
pub fn fresh(print: &Print, mints: &[Mint]) -> bool {
    mints
        .last()
        .and_then(|mint| mint.print)
        .is_some_and(|last| last == *print)
}

impl Encode for Semver {
    fn encode(&self, w: &mut Writer) {
        w.uint(u64::from(self.major));
        w.uint(u64::from(self.minor));
        w.uint(u64::from(self.patch));
    }
}

impl Decode for Semver {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let mut part = || -> Result<u32> {
            u32::try_from(r.uint()?).map_err(|_| Error::Range)
        };
        let (major, minor, patch) = (part()?, part()?, part()?);
        Ok(Semver {
            major,
            minor,
            patch,
        })
    }
}

impl Encode for Mint {
    fn encode(&self, w: &mut Writer) {
        w.put(&self.number);
        w.hash(&self.head);
        w.str(&self.message);
        w.put(&self.time);
        let ext = match self.print {
            Some(print) => {
                let mut value = Writer::new();
                value.put(&print);
                Ext::default().with(PRINT, value.finish())
            },
            None => Ext::default(),
        };
        w.put(&ext);
    }
}

impl Decode for Mint {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let number: Semver = r.get()?;
        let head = r.hash()?;
        let message = r.str()?;
        let time: Stamp = r.get()?;
        let ext: Ext = r.get()?;
        let print = ext.get(PRINT).and_then(|bytes| {
            let mut tag = Reader::new(bytes);
            let print = tag.get::<Print>().ok()?;
            tag.end().ok()?;
            Some(print)
        });
        Ok(Mint {
            message,
            number,
            print,
            time,
            head,
        })
    }
}

impl Object for Refs {
    const KIND: Kind = Kind::Refs;
    const SCHEMA: u8 = 1;
}

impl Encode for Refs {
    fn encode(&self, w: &mut Writer) {
        w.hash(&self.head);
        w.uint(self.seq);
        let ext = match &self.base {
            Some(base) => Ext::default().with(BASE, base.bytes().to_vec()),
            None => Ext::default(),
        };
        w.put(&ext);
    }
}

impl Decode for Refs {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let head = r.hash()?;
        let seq = r.uint()?;
        let ext: Ext = r.get()?;
        let base = ext
            .get(BASE)
            .and_then(|bytes| Some(Hash::new(bytes.try_into().ok()?)));
        Ok(Refs { base, head, seq })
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

    use std::env;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process;

    use crate::codec::seal;
    use crate::digest::digest;
    use crate::glyph::Body;
    use crate::glyph::GlyphID;

    #[test]
    fn a_walk_goes_back_as_far_as_the_checkpoints_are_held() {
        let dir = env::temp_dir().join(format!("ancestry-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        let objects = Objects::open(&dir).unwrap();
        let tree = objects
            .put(&seal(&Tree::leaf(GlyphID::ROOT, Body::Canvas)))
            .unwrap();
        let head = |parent: Option<Hash>, time: i64| Head {
            device: DeviceID::new([1; 16]),
            time: Stamp(time),
            next: 1,
            parent,
            tree,
        };
        let lost = Hash::of(b"never stored");
        let first = objects
            .put(&seal(&head(Some(lost), 1)))
            .unwrap();
        let second = objects
            .put(&seal(&head(Some(first), 2)))
            .unwrap();
        let walked: Vec<Hash> = ancestry(&objects, second)
            .map(|step| step.unwrap().0)
            .collect();
        assert_eq!(walked, [second, first], "the lost one ends it");
        let shard = dir
            .join(&first.to_string()[..2])
            .join(first.to_string());
        let locked = fs::Permissions::from_mode(0o000);
        fs::set_permissions(&shard, locked).unwrap();
        let steps: Vec<_> = ancestry(&objects, second).collect();
        assert!(
            matches!(steps[..], [Ok(_), Err(Unread::Io(_))]),
            "a checkpoint that cannot be read is no end of the history"
        );
        fs::set_permissions(&shard, fs::Permissions::from_mode(0o444)).unwrap();
        assert!(doc(&objects, &second).is_ok());
        assert!(matches!(doc(&objects, &lost), Err(Unread::Io(_))));
        let bad = objects.put(&seal(&Tree::leaf(GlyphID(1), Body::Canvas)));
        let steps: Vec<_> = ancestry(&objects, bad.unwrap()).collect();
        assert!(
            matches!(steps[..], [Err(_)]),
            "a tree is no checkpoint"
        );
        fs::remove_dir_all(dir).unwrap();
    }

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
            base: Some(Hash::of(b"base")),
            head: Hash::of(b"head"),
            seq: 300,
        };
        assert_eq!(open::<Refs>(&seal(&refs)), Ok(refs));
    }

    #[test]
    fn numbers_follow_semantic_versioning_from_0_1_0() {
        let v = |major, minor, patch| Semver {
            major,
            minor,
            patch,
        };
        assert_eq!(Semver::next(None, Bump::Major), v(0, 1, 0));
        let last = Some(v(0, 3, 1));
        assert_eq!(Semver::next(last, Bump::Patch), v(0, 3, 2));
        assert_eq!(Semver::next(last, Bump::Minor), v(0, 4, 0));
        assert_eq!(Semver::next(last, Bump::Major), v(1, 0, 0));
        assert_eq!(v(1, 10, 0).to_string(), "1.10.0");
        assert!(v(0, 10, 0) > v(0, 9, 9));
    }

    #[test]
    fn a_document_is_fresh_only_when_the_latest_version_holds_it() {
        let doc = |root| Doc::new(root);
        let (old, new) = (doc(Body::Page), doc(Body::Canvas));
        let print = |doc: &Doc| digest(doc, GlyphID::ROOT);
        let mint = |print| Mint {
            message: String::new(),
            number: Semver::default(),
            head: Hash::of(b"head"),
            time: Stamp(0),
            print,
        };
        let (was, now) = (print(&old).unwrap(), print(&new).unwrap());
        assert!(!fresh(&now, &[]));
        assert!(fresh(&now, &[mint(Some(was)), mint(Some(now))]));
        assert!(!fresh(&was, &[mint(Some(was)), mint(Some(now))]));
        assert!(
            !fresh(&now, &[mint(None)]),
            "no digest, not fresh"
        );
        let printed = mint(Some(now));
        let mut sealed = Writer::new();
        sealed.put(&printed);
        let bytes = sealed.finish();
        assert_eq!(Reader::new(&bytes).get::<Mint>(), Ok(printed));
    }
}
