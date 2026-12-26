//! # Backup Module
//!
//! What the store keeps of the library's backup on the server: what a push
//! of a document carries and what the server took of it, what the server
//! holds that the device lacks or changed, and the device-root files that
//! track the backup: the documents deleting, the feed's cursor, the server
//! served, and its address.

use anyhow::Result;
use anyhow::bail;
use stepanova_core::codec::open;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::GlyphID;
use stepanova_core::glyph::Named;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::hash::NewsID;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::meta::Synced;
use stepanova_core::objects::Staged;
use stepanova_core::objects::replace;
use stepanova_core::version;
use stepanova_core::version::Head;
use stepanova_core::version::Mint;
use stepanova_core::version::Refs;
use stepanova_core::version::Semver;
use stepanova_core::wire::Address;
use stepanova_core::wire::PROTOCOL;

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io;
use std::io::ErrorKind;
use std::iter;

use crate::import::Facts;
use crate::os::clock::stamp;
use crate::os::log::say;
use crate::store::docs::Store;
use crate::store::docs::Why;
use crate::store::elsewhere::described;
use crate::store::entries::Theirs;
use crate::store::entries::held;
use crate::store::entries::merged;
use crate::store::entries::unsent;

/* CONSTANTS */

pub(super) const UNTITLED: &str = "Untitled";
pub(super) const DELETING: &str = "deleting";
const CURSOR: &str = "cursor";
/// The file naming the server backed up to, and the token it gave.
pub(super) const BOND: &str = "bond";

/* ENUMERATIONS */

/// Something the server has yet to take of what is on the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owed {
    /// What a document holds, its entry, or its versions.
    Doc(DocID),
    /// That a document is deleted.
    Deletion(DocID),
    /// The versions of how the tablet is set.
    Config,
}

/* API STRUCTURES */

/// What a push of a document carries besides its entry: the base the server
/// last acknowledged and the latest checkpoint to commit, the versions to add
/// after the ones it was sent before, and the objects the server may need, by
/// hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Outbox {
    pub(crate) base: Option<Hash>,
    pub(crate) hashes: Vec<Hash>,
    pub(crate) mints: Vec<Mint>,
    pub(crate) head: Hash,
    pub(crate) sent: u32,
}

/// How far the device follows the server's news: the last item it took in,
/// and the last it was told of. All it believes the server holds rests on
/// that one: a server whose news holds it holds all of that, and one whose
/// news does not, being another, or put back to an earlier state, is
/// believed to hold nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Trail {
    pub(crate) heard: Option<NewsID>,
    pub(crate) read: Option<NewsID>,
}

/// What the server took of a push: its new head, and how many of the
/// document's versions it now holds, in all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Acked {
    pub(crate) head: Option<Hash>,
    pub(crate) mints: u32,
}

/// What the server holds of a document, as a pull brings it: its latest
/// checkpoint, entry and versions, each if it changed; the checkpoint of the
/// device's that one is to replace, if it is; the objects the device lacked
/// for them, by name; for a book the device lacked, what its file says of it;
/// and, where its content stays on the server, what that now is.
#[derive(Debug, Default)]
pub(crate) struct Pulled {
    pub(crate) objects: Vec<(Hash, Kept)>,
    pub(crate) mints: Option<Vec<Mint>>,
    pub(crate) entry: Option<Theirs>,
    pub(crate) over: Option<Hash>,
    pub(crate) content: Option<Doc>,
    pub(crate) head: Option<Hash>,
    pub(crate) facts: Facts,
}

/// An object pulled: its bytes, held, if it is small; or, if it is a
/// file, staged ([`Objects::stage`]), to adopt.
#[derive(Debug)]
pub(crate) enum Kept {
    Staged(Staged),
    Held(Vec<u8>),
}

/// The server the library backs up to: its address, and the token it
/// gave the device when they were paired, while they are. Unpair keeps
/// the address, to pair with again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bond {
    pub(crate) token: Option<String>,
    pub(crate) pin: Option<Hash>,
    pub(crate) address: Address,
}

/// A document deleted on the device that the server has yet to take as such,
/// and the versions of what it held that were the device's to delete, if
/// they are known: the last the server acknowledged first, then those since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Deletion {
    held: Vec<Hash>,
    doc: DocID,
}

/* IMPLEMENTATIONS */

impl Deletion {
    /// The deletion `line` holds, if it holds one.
    fn read(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let doc = DocID::parse(words.next()?)?;
        let held = words
            .filter_map(Hash::parse)
            .collect();
        Some(Self { held, doc })
    }
}

impl fmt::Display for Deletion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.doc)?;
        self.held
            .iter()
            .try_for_each(|version| write!(f, " {version}"))
    }
}

impl Bond {
    /// The bond `text` holds, a line for each part, if it names a server.
    pub(super) fn read(text: &str) -> Option<Self> {
        let mut lines = text.lines().map(str::trim);
        let address = Address::parse(lines.next()?)?;
        let token = lines
            .next()
            .filter(|token| !token.is_empty())
            .map(str::to_owned);
        let pin = lines.next().and_then(Hash::parse);
        Some(Self {
            address,
            token,
            pin,
        })
    }
}

impl Owed {
    /// The document it is of, unless it is of none.
    pub(crate) fn doc(self) -> Option<DocID> {
        match self {
            Owed::Deletion(doc) | Owed::Doc(doc) => Some(doc),
            Owed::Config => None,
        }
    }
}

impl Store {
    /// Records that the server's news was taken in up to item `last`.
    pub(crate) fn read(&self, last: NewsID) -> Result<()> {
        self.trace(Trail {
            read: Some(last),
            ..self.trail()
        })
    }

    /// Records that the server told of item `heard` of its news, if of any,
    /// before anything it said by then is believed.
    pub(crate) fn hear(&self, heard: Option<NewsID>) -> Result<()> {
        let trail = self.trail();
        if heard.is_none() || trail.heard == heard {
            return Ok(());
        }
        self.trace(Trail { heard, ..trail })
    }

    /// Records `trail`, as a build that speaks up to the newest protocol of
    /// this one.
    fn trace(&self, trail: Trail) -> Result<()> {
        let [read, heard] = [trail.read, trail.heard].map(|item| {
            item.map(|item| item.to_string())
                .unwrap_or_default()
        });
        let text = format!("{read}\n{heard}\n{}\n", PROTOCOL.1);
        Ok(replace(&self.root.join(CURSOR), text.as_bytes())?)
    }

    /// The documents deleted on the device that the server has yet to take
    /// as deleted.
    pub(crate) fn pending(&self) -> Vec<DocID> {
        self.told(DELETING, Deletion::read)
            .into_iter()
            .map(|deletion| deletion.doc)
            .collect()
    }

    /// The versions the deletion of `doc` names, if it is listed.
    pub(crate) fn deletion(&self, doc: DocID) -> Result<Option<Vec<Hash>>> {
        Ok(self
            .listed(DELETING, Deletion::read)?
            .into_iter()
            .find(|deletion| deletion.doc == doc)
            .map(|deletion| deletion.held))
    }

    /// How far the device follows the server's news: from the start again if
    /// a build that spoke only older protocols read it, which passed over
    /// the items newer ones brought.
    pub(crate) fn trail(&self) -> Trail {
        let text =
            fs::read_to_string(self.root.join(CURSOR)).unwrap_or_default();
        let mut lines = text.lines().map(str::trim);
        let [read, heard] =
            [lines.next(), lines.next()].map(|line| NewsID::parse(line?));
        let spoken = lines
            .next()
            .and_then(|line| line.parse().ok());
        Trail {
            read: read.filter(|_| spoken >= Some(PROTOCOL.1)),
            heard,
        }
    }

    /// The server the library backs up to, if one is set. A bond that cannot be
    /// read fails, rather than read as never paired.
    pub(crate) fn bond(&self) -> Result<Option<Bond>> {
        let path = self.root.join(BOND);
        match fs::read_to_string(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => bail!("{} cannot be read: {e}", path.display()),
            Ok(text) => Ok(Bond::read(&text)),
        }
    }

    /// Forgets the token the server gave, keeping its address.
    pub(super) fn unpair(&self) -> Result<()> {
        match self.bond()? {
            Some(bond) => self.bind(&Bond {
                token: None,
                ..bond
            }),
            None => Ok(()),
        }
    }

    /// Pins `key`, the fingerprint of the certificate the server showed
    /// first, as the one it is trusted by from now on.
    pub(crate) fn pin(&self, key: Hash) -> Result<()> {
        match self.bond()? {
            Some(bond) => self.bind(&Bond {
                pin: Some(key),
                ..bond
            }),
            None => Ok(()),
        }
    }

    /// All that the server has yet to take: it has what the device has once
    /// there is nothing. How the tablet is set is among it if where that
    /// stands does not read, as nothing says the server has it.
    pub(crate) fn owed(&self) -> Vec<Owed> {
        let docs = self.pushes().into_iter();
        let gone = self.pending().into_iter();
        let config = self
            .ahead()
            .unwrap_or(true)
            .then_some(Owed::Config);
        docs.map(Owed::Doc)
            .chain(config)
            .chain(gone.map(Owed::Deletion))
            .collect()
    }

    /// The documents that have something the server has yet to take, those
    /// whose refs do not read among them, as nothing says it has them, and
    /// those with something yet to be saved, or journaled as the tablet
    /// stopped.
    pub(crate) fn pushes(&self) -> Vec<DocID> {
        let unsaved: HashSet<DocID> = self
            .unsaved
            .keys()
            .chain(self.behind.difference(&self.shown))
            .copied()
            .collect();
        self.catalog()
            .into_iter()
            .filter(|(doc, _)| !unsaved.contains(doc))
            .filter(|(doc, meta)| {
                let here = meta.home == Home::Device;
                self.refs(*doc)
                    .map_or(here, |refs| {
                        let held = refs
                            .base
                            .is_none_or(|base| base == refs.head);
                        (here || held) && owes(&refs, meta)
                    })
            })
            .map(|(doc, _)| doc)
            .chain(unsaved.iter().copied())
            .collect()
    }

    /// Keeps `bond` as the server backed up to, in place of any before.
    pub(super) fn bind(&self, bond: &Bond) -> Result<()> {
        let token = bond
            .token
            .as_deref()
            .unwrap_or_default();
        let pin = bond
            .pin
            .map(|pin| pin.to_string())
            .unwrap_or_default();
        let text = format!("{}\n{token}\n{pin}\n", bond.address);
        Ok(replace(&self.root.join(BOND), text.as_bytes())?)
    }

    /// Takes what the server holds of `doc`: stores the objects pulled for
    /// it, then restores the document if the device lacks it, whether those
    /// could be stored or not, or else takes what the server holds of its
    /// entry, as `merged` says. Returns the entry if it changed.
    pub(crate) fn pull(
        &mut self,
        doc: DocID,
        pulled: &Pulled,
    ) -> Result<Option<Meta>> {
        if self.deletion(doc)?.is_some() {
            return Ok(None);
        }
        let adopted = self.adopt(&pulled.objects);
        if self.exists(doc) {
            adopted?;
            return self.roomy(|store| store.accept(doc, pulled));
        }
        if let Err(e) = adopted {
            say!("store: {doc}: {e:#}");
        }
        self.roomy(|store| store.restore(doc, pulled))
    }

    /// Takes what the server holds of `doc`, which the device has, as
    /// `pulled` says, its objects stored. Returns the entry if it changed.
    fn accept(&mut self, doc: DocID, pulled: &Pulled) -> Result<Option<Meta>> {
        let meta = self.entry(doc)?;
        let newer = match pulled.head {
            Some(head) if meta.home == Home::Device => self
                .newer(doc, (pulled.over, head))?
                .map(|content| (head, content)),
            Some(head) => {
                self.follow(doc, head)?;
                None
            },
            None => None,
        };
        let content = newer
            .as_ref()
            .map(|(_, content)| content)
            .or(pulled.content.as_ref());
        let now = match content {
            Some(content) => {
                described(meta.clone(), content, pulled.facts.clone())
            },
            None => meta.clone(),
        };
        let merged = merged(now, pulled.entry.clone(), pulled.mints.clone());
        if merged != meta {
            self.file(doc, &merged)?;
        }
        if let Some((head, content)) = &newer {
            self.advance(doc, *head, content)?;
        }
        Ok((merged != meta || newer.is_some()).then_some(merged))
    }

    /// Stores `objects`, pulled, in their order, which has a checkpoint
    /// after all it names: one cut short leaves none that lacks something.
    /// Making room for one sweeps none of those before it.
    pub(crate) fn adopt(&mut self, objects: &[(Hash, Kept)]) -> Result<()> {
        objects
            .iter()
            .try_for_each(|(hash, kept)| {
                self.guard(Why::Synced, [(None, Named::File(*hash))]);
                self.roomy(|store| match kept {
                    Kept::Staged(staged) => {
                        Ok(store.objects.adopt(hash, staged)?)
                    },
                    Kept::Held(bytes) => Ok(store
                        .objects
                        .put(bytes)
                        .map(drop)?),
                })?;
                self.known.files.remove(hash);
                Ok(())
            })
    }

    /// Writes document `doc`, which the device lacks, as the server holds
    /// it: its latest checkpoint, stored already, as both its head and its
    /// base, and an entry made of its card and versions, all acknowledged;
    /// a question it waits on is listed. It counts as last opened when that
    /// checkpoint was made. If the server has no entry of it, as where one
    /// was cut off before that was sent, it is given one to send. If that
    /// checkpoint does not read, not having come whole, or at all, or being a
    /// newer build's, the document is entered as one whose content is on the
    /// server alone: so it is seen, and comes once wanted, when that can be
    /// had.
    fn restore(&mut self, doc: DocID, pulled: &Pulled) -> Result<Option<Meta>> {
        let Some(head) = pulled.head else {
            return Ok(None);
        };
        let content = self
            .version(head)
            .inspect_err(|e| say!("store: {doc} left on the server: {e:#}"))
            .ok();
        let mints = pulled
            .mints
            .clone()
            .unwrap_or_default();
        let synced = pulled
            .entry
            .clone()
            .map(|entry| Synced {
                mints: mints.len() as u32,
                head: Some(entry.latest),
                card: entry.card,
            });
        let card = match &synced {
            Some(synced) => synced.card.clone(),
            None => Meta::new(UNTITLED.into(), stamp()).card(),
        };
        let left: Option<Head> = self
            .objects
            .read(&head)
            .ok()
            .and_then(|bytes| open(&bytes).ok());
        let blank = Meta {
            opened: left.map_or(card.created, |left| left.time),
            ..Meta::new(String::new(), card.created)
        };
        let told = content
            .as_ref()
            .or(pulled.content.as_ref());
        let entry = match told {
            Some(told) => described(blank, told, pulled.facts.clone()),
            None => blank,
        };
        let entry = Meta {
            home: match content {
                Some(_) => Home::Device,
                None => Home::Server,
            },
            ..entry
        };
        let meta = Meta {
            synced,
            mints,
            ..entry.carded(card)
        };
        self.settle(doc, &meta, |_| {
            Ok(Refs {
                base: Some(head),
                past: Vec::new(),
                seq: 0,
                head,
            })
        })?;
        if let Some(content) = &content {
            self.reconciled(doc, content);
        }
        Ok(Some(meta))
    }

    /// Records that the server took the deletion of `doc`.
    pub(crate) fn forget(&self, doc: DocID) -> Result<()> {
        self.deleting(doc, None)
    }

    /// Has `doc`, deleted here, come back as the server holds it, which is
    /// not what was deleted: something was written elsewhere since. The news
    /// is read from the start for it.
    pub(crate) fn regret(&self, doc: DocID) -> Result<()> {
        self.reread()?;
        self.deleting(doc, None)
    }

    /// Has the server's news be read from the start.
    pub(super) fn reread(&self) -> Result<()> {
        self.trace(Trail {
            read: None,
            ..self.trail()
        })
    }

    /// Lists `doc` as deleting, naming what of it is deleted, durably.
    pub(super) fn condemn(&self, doc: DocID) -> Result<()> {
        let held = self
            .refs(doc)
            .map_or_else(|_| Vec::new(), |refs| self.since(&refs));
        self.deleting(doc, Some(held))
    }

    /// The versions of what a document at `refs` holds from the last the
    /// server acknowledged on, as far as they are kept, that one first; and
    /// then those it had before, one of which it may be put back to.
    fn since(&self, refs: &Refs) -> Vec<Hash> {
        let head = iter::once(refs.head);
        let mut held: Vec<Hash> = refs
            .base
            .into_iter()
            .chain(head)
            .chain(self.chain(refs))
            .chain(refs.past.iter().rev().copied())
            .collect();
        let mut seen = HashSet::new();
        held.retain(|version| seen.insert(*version));
        held
    }

    /// Lists `doc` as deleting with the versions `held`, or not, durably.
    fn deleting(&self, doc: DocID, held: Option<Vec<Hash>>) -> Result<()> {
        let mut deletions = self.listed(DELETING, Deletion::read)?;
        deletions.retain(|kept| kept.doc != doc);
        deletions.extend(held.map(|held| Deletion { held, doc }));
        self.list(DELETING, &deletions)
    }

    /// Starts over with the server, each document being settled already:
    /// what was parting stays on the tablet, no version of how that is set
    /// counts as acknowledged, and the news is to be read from the start.
    pub(crate) fn doubt(&mut self) -> Result<()> {
        self.stay();
        self.unshifted()?;
        self.trace(Trail::default())
    }

    /// Makes nothing of `doc` count as acknowledged by the server, but for
    /// the version of its entry both last had, if that is `still` one the
    /// server has. A document whose refs hold nothing that reads is passed
    /// over, as nothing in them counts as acknowledged either.
    pub(crate) fn unsynced(&self, doc: DocID, still: bool) -> Result<()> {
        let refs = match self.refs(doc) {
            Err(e) if !e.is::<io::Error>() => return Ok(()),
            refs => refs?,
        };
        let meta = self.entry(doc)?;
        let unnamed = meta.synced.is_none() && meta.sent.is_none();
        if refs.base.is_none() && unnamed {
            return Ok(());
        }
        self.point(doc, &refs.based(None))?;
        let synced = meta.synced.filter(|_| still);
        let meta = Meta {
            synced: synced.map(|synced| Synced { mints: 0, ..synced }),
            sent: meta.sent.filter(|_| still),
            ..meta
        };
        self.file(doc, &meta)
    }

    /// Forgets the version of `doc` that `number` names, unless the server
    /// took it.
    pub(crate) fn unname(&self, doc: DocID, number: Semver) -> Result<()> {
        let mut meta = self.entry(doc)?;
        let mut rest = meta
            .mints
            .split_off(held(&meta) as usize);
        rest.retain(|mint| mint.number != number);
        meta.mints.extend(rest);
        self.file(doc, &meta)
    }

    /// What a push of `doc` carries besides its entry: the base the server last
    /// acknowledged and the latest checkpoint, the versions it has yet to take,
    /// and every object the server may need for them: the checkpoints back to
    /// the base, as far as they are kept, and the latest and every unsent
    /// version's checkpoint, tree, and the files that tree names, but for a
    /// version whose checkpoint is not here. Of a document whose content is on
    /// the server alone, only the entry, and the checkpoint it took, in case it
    /// no longer lists it. Nothing if the server has everything, or if it is
    /// not known to hold that content, as after it changed; nor if there is no
    /// such document, as once it is deleted. Sweeps leave all of it alone until
    /// that is recorded, or another document seen to.
    pub(crate) fn outbox(&mut self, doc: DocID) -> Result<Option<Outbox>> {
        if !self.exists(doc) {
            return Ok(None);
        }
        self.absorb(doc)?;
        let refs = self.connected(doc)?;
        let meta = self.entry(doc)?;
        let away = meta.home != Home::Device;
        let lost = away
            && refs
                .base
                .is_some_and(|base| base != refs.head);
        if !owes(&refs, &meta) || lost {
            return Ok(None);
        }
        let sent = held(&meta) as usize;
        let mints = match meta.unread() {
            false => meta
                .mints
                .get(sent..)
                .unwrap_or_default()
                .to_vec(),
            true => Vec::new(),
        };
        let mut hashes = match away {
            false => self.chain(&refs),
            true => Vec::new(),
        };
        if !away {
            if refs.base.is_none() {
                self.point(doc, &refs.clone().sent())?;
            }
            hashes.extend(self.shown(refs.head)?);
            let named = mints
                .iter()
                .filter_map(|mint| self.shown(mint.head).ok());
            hashes.extend(named.flatten());
        }
        hashes.sort();
        hashes.dedup();
        self.guards.remove(&Why::Synced);
        self.guard(
            Why::Synced,
            hashes
                .iter()
                .map(|hash| (None, Named::File(*hash))),
        );
        Ok(Some(Outbox {
            base: refs.base,
            sent: sent as u32,
            head: refs.head,
            hashes,
            mints,
        }))
    }

    /// The checkpoints from the latest back to the base, as far as they
    /// are kept.
    fn chain(&self, refs: &Refs) -> Vec<Hash> {
        let (steps, _) = version::since(&self.objects, refs.head, refs.base);
        steps
            .into_iter()
            .map(|(hash, _)| hash)
            .collect()
    }

    /// Where `doc` stands, its latest checkpoint descending from its base:
    /// where one between them does not read, it is made to follow that.
    fn connected(&mut self, doc: DocID) -> Result<Refs> {
        let refs = self.refs(doc)?;
        let (_, whole) = version::since(&self.objects, refs.head, refs.base);
        match refs.base.filter(|_| !whole) {
            Some(base) if self.here(doc).is_ok() => self.join(doc, base)?,
            _ => return Ok(refs),
        }
        self.refs(doc)
    }

    /// Checkpoint `head`, its tree, the files the tree names, and the same
    /// of every version its links stamp, and theirs in turn, as far as the
    /// store holds them.
    pub(super) fn shown(&self, head: Hash) -> Result<Vec<Hash>> {
        let mut seen = HashSet::new();
        let mut work = vec![head];
        let mut shown = Vec::new();
        while let Some(head) = work.pop() {
            if !seen.insert(head) {
                continue;
            }
            let Some((name, tree)) = self.checkpointed(head) else {
                continue;
            };
            shown.extend(
                [head, name]
                    .into_iter()
                    .chain(tree.files()),
            );
            work.extend(tree.heads());
        }
        if !seen.is_empty() && shown.is_empty() {
            bail!("Checkpoint {head} cannot be read.");
        }
        Ok(shown)
    }

    /// The name of checkpoint `head`'s tree, and the tree, if the store
    /// holds them and they read.
    fn checkpointed(&self, head: Hash) -> Option<(Hash, Tree)> {
        let checkpoint: Head = open(&self.objects.read(&head).ok()?).ok()?;
        let tree = open(
            &self
                .objects
                .read(&checkpoint.tree)
                .ok()?,
        )
        .ok()?;
        Some((checkpoint.tree, tree))
    }

    /// Records what the server took of a push of `doc`: its new base, and
    /// the versions it now holds, once it has its entry.
    pub(crate) fn pushed(&mut self, doc: DocID, acked: Acked) -> Result<()> {
        self.guards.remove(&Why::Synced);
        if let Some(head) = acked.head {
            let refs = self.refs(doc)?;
            self.point(doc, &refs.based(Some(head)))?;
        }
        let mut meta = self.entry(doc)?;
        match &mut meta.synced {
            Some(synced) if synced.mints < acked.mints => {
                synced.mints = acked.mints;
                self.file(doc, &meta)
            },
            _ => Ok(()),
        }
    }
}

/// What kind of document `content` is, if its root says.
pub(super) fn rooted(content: &Doc) -> Option<Root> {
    content
        .body(GlyphID::ROOT)
        .and_then(Root::of)
}

/// Whether the document `meta` describes, at `refs`, has something the
/// server has yet to take: a head it does not hold, an entry changed since
/// it took that, or versions it has not taken.
pub(super) fn owes(refs: &Refs, meta: &Meta) -> bool {
    let more = !meta.unread() && meta.mints.len() > held(meta) as usize;
    refs.base != Some(refs.head) || unsent(meta) || more
}
