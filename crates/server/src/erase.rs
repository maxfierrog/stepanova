//! # Erase Module
//!
//! What the server holds beside the library as it is: the documents deleted,
//! and the old versions of those there are. It keeps them all for ever, unless
//! a person, on a tablet, lets go of some for good; nothing else does, and the
//! agent has no way to.
//!
//! What is let go of is dropped from the tables at once, but for the names of
//! its objects. Each object goes a day later, if nothing needs it then: a
//! version with a number, one a link stamps, or anything any other document
//! ever held. A tablet may be sending something that needs it just then, and
//! was told the server has it, which starts the day anew. Objects no one let
//! go of are never looked for, whether or not anything seems to need them.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::io::ErrorKind;
use std::time::Duration;
use std::time::SystemTime;

use anyhow::Result;
use rustix::fs::statvfs;
use stepanova_core::glyph::Tree;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Root;
use stepanova_core::objects::Objects;
use stepanova_core::objects::present;
use stepanova_core::reach::Known;
use stepanova_core::version::Line;
use stepanova_core::version::Stamp;
use stepanova_core::version::said;
use stepanova_core::wire::Again;
use stepanova_core::wire::Erased;
use stepanova_core::wire::Held;
use stepanova_core::wire::Holdings;
use stepanova_core::wire::Response;

use crate::Service;
use crate::db::Db;
use crate::db::Gone;
use crate::db::Ledger;
use crate::import::stamp;
use crate::locked;
use crate::log;

/* CONSTANTS */

/// How long what was let go of stays, in case something is about to need it.
const WHILE: Duration = Duration::from_secs(24 * 60 * 60);
/// How often it is tried to find the tables as they were when it was worked
/// out what to do to them.
const TRIES: usize = 5;
/// Why nothing is let go of now.
const BUSY: &str = "The library is changing.";

/* API STRUCTURES */

/// What the server read of its objects, which never change.
#[derive(Default)]
pub(crate) struct Seen {
    /// What kind of document each version is of.
    roots: HashMap<Hash, Root>,
    leads: Known,
}

/* STRUCTURES */

/// The objects, and what they are kept for.
struct Tally<'a> {
    objects: &'a Objects,
    ledger: &'a Ledger,
    seen: &'a mut Seen,
}

/* IMPLEMENTATIONS */

impl Service {
    /// What the server holds beside the library as it is.
    pub(crate) fn holdings(&self) -> Result<Holdings> {
        let ledger = self.tables().ledger()?;
        let mut seen = locked(&self.read);
        let mut tally = Tally {
            objects: &self.objects,
            ledger: &ledger,
            seen: &mut seen,
        };
        let disk = statvfs(&self.dir)?;
        let size = disk.f_blocks * disk.f_frsize;
        let free = disk.f_bfree * disk.f_frsize;
        tally.holdings((size.saturating_sub(free), size))
    }

    /// Lets go for good of `what`, unless it is not as that says any more.
    pub(crate) fn erase(&self, what: Erased) -> Result<Response> {
        let done = self.decided(
            |tally| match what.whole {
                false => tally.old(what),
                true => tally.all(what),
            },
            |db, hashes| {
                let whole = what.whole.then_some(what.doc);
                match hashes {
                    Some(hashes) => db.doom(hashes, whole),
                    None => Ok(()),
                }
            },
        )?;
        Ok(match done {
            false => Response::refused(Again::Later, BUSY),
            true => Response::Ack {
                seq: self.tables().tail()?,
            },
        })
    }

    /// Removes what was let go of a day ago and nothing needs. Returns how
    /// many objects that were.
    pub(crate) fn sweep(&self) -> Result<usize> {
        self.swept(WHILE)
    }

    /// As [`Service::sweep`], once `while` has passed.
    fn swept(&self, stays: Duration) -> Result<usize> {
        let stays = i64::try_from(stays.as_millis())?;
        let before = Stamp(stamp().0 - stays);
        let ripe = self.tables().ripe(before)?;
        if ripe.is_empty() {
            return Ok(0);
        }
        let mut gone = Vec::new();
        self.decided(
            |tally| {
                let needed = tally.needed()?;
                Ok(ripe
                    .iter()
                    .filter(|hash| !needed.contains(*hash))
                    .copied()
                    .collect::<Vec<Hash>>())
            },
            |db, hashes| {
                gone = hashes
                    .into_iter()
                    .filter_map(|hash| {
                        removed(&self.objects, hash, before)
                            .map(|gone| gone.then_some(hash))
                            .transpose()
                    })
                    .collect::<io::Result<_>>()?;
                match gone.is_empty() {
                    false => db.swept(&gone),
                    true => Ok(()),
                }
            },
        )?;
        let went: HashSet<Hash> = gone.iter().copied().collect();
        let mut seen = locked(&self.read);
        seen.leads
            .retain(|hash| !went.contains(hash));
        seen.roots
            .retain(|head, _| !went.contains(head));
        Ok(gone.len())
    }

    /// Has the tables take, by `act`, what `work` makes of all they say,
    /// worked out while others go on using them, and only if they still say
    /// that by then; whether they did.
    fn decided<T>(
        &self,
        work: impl Fn(&mut Tally<'_>) -> Result<T>,
        act: impl FnOnce(&mut Db, T) -> Result<()>,
    ) -> Result<bool> {
        for _ in 0..TRIES {
            let ledger = self.tables().ledger()?;
            let made = work(&mut Tally {
                seen: &mut locked(&self.read),
                objects: &self.objects,
                ledger: &ledger,
            })?;
            let mut db = self.tables();
            if db.state()? == ledger.state {
                act(&mut db, made)?;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Tally<'_> {
    /// What there is beside the library, on a disk of which `used` of `size`
    /// is.
    fn holdings(&mut self, (used, size): (u64, u64)) -> Result<Holdings> {
        let kept = self.kept()?;
        let sizes = self.sizes()?;
        let weigh = |hashes: &HashSet<Hash>| -> u64 {
            hashes
                .iter()
                .filter_map(|hash| sizes.get(hash))
                .sum()
        };
        let ledger = self.ledger;
        let (mut past, mut gone) = (HashSet::new(), HashSet::new());
        let mut old = Vec::new();
        for (doc, head) in &ledger.docs {
            let mut heads = self.chain(*head)?;
            heads.retain(|head| !kept.contains(head));
            let goes = self.beside(&kept, &heads, &[])?;
            if !heads.is_empty() {
                old.push(self.held((*doc, *head), &heads, weigh(&goes))?);
            }
            past.extend(goes);
        }
        let mut deleted = Vec::new();
        for was in &ledger.gone {
            let heads = self.rest(was)?;
            let files = self.entry(was.doc)?;
            let goes = self.beside(&kept, &heads, &files)?;
            deleted.push(Held {
                time: was.time,
                ..self.held((was.doc, was.head), &heads, weigh(&goes))?
            });
            gone.extend(goes);
        }
        gone.retain(|hash| !past.contains(hash));
        old.sort_by_key(|held| Reverse(held.bytes));
        let going: HashSet<Hash> = ledger
            .doomed
            .iter()
            .filter(|hash| {
                ![&kept, &past, &gone]
                    .iter()
                    .any(|needed| needed.contains(*hash))
            })
            .copied()
            .collect();
        let (past, gone) = (weigh(&past), weigh(&gone));
        let going = weigh(&going);
        let all: u64 = sizes.values().sum();
        Ok(Holdings {
            library: all.saturating_sub(past + gone + going),
            used: used.saturating_sub(going),
            deleted,
            size,
            past,
            gone,
            old,
        })
    }

    /// What there is to say of the document at `head`, of which `heads` could
    /// go and free `bytes`.
    fn held(
        &mut self,
        (doc, head): (DocID, Hash),
        heads: &[Hash],
        bytes: u64,
    ) -> Result<Held> {
        let titles = &self.ledger.titles;
        Ok(Held {
            title: titles
                .get(&doc)
                .cloned()
                .unwrap_or_default(),
            count: heads.len().try_into()?,
            root: self.root(head),
            time: None,
            bytes,
            head,
            doc,
        })
    }

    /// The objects that go with the old versions `what` says to let go of: of
    /// its document, those before the one it names, but the numbered ones and
    /// any another document came from. Nothing if that is not one of its
    /// versions now.
    fn old(&mut self, what: Erased) -> Result<Option<HashSet<Hash>>> {
        let ledger = self.ledger;
        let docs = ledger.docs.iter();
        let Some((_, now)) = docs
            .clone()
            .find(|(doc, _)| *doc == what.doc)
        else {
            return Ok(None);
        };
        let chain = self.chain(*now)?;
        let Some(at) = chain
            .iter()
            .position(|head| *head == what.head)
        else {
            return Ok(None);
        };
        let mut stays: HashSet<Hash> = ledger
            .mints
            .get(&what.doc)
            .into_iter()
            .flatten()
            .copied()
            .collect();
        for (doc, head) in docs {
            if *doc != what.doc {
                stays.extend(self.chain(*head)?);
            }
        }
        for gone in &ledger.gone {
            stays.extend(self.rest(gone)?);
        }
        let goes = chain
            .into_iter()
            .skip(at + 1)
            .filter(|head| !stays.contains(head))
            .collect::<Vec<Hash>>();
        self.whole(&goes, &[]).map(Some)
    }

    /// The objects that go with the document `what` says to let go of, if it
    /// is deleted still, and was at the version that names.
    fn all(&mut self, what: Erased) -> Result<Option<HashSet<Hash>>> {
        let mut gone = self.ledger.gone.iter();
        let was =
            gone.find(|gone| gone.doc == what.doc && gone.head == what.head);
        let Some(was) = was else {
            return Ok(None);
        };
        let heads = self.rest(was)?;
        let files = self.entry(was.doc)?;
        self.whole(&heads, &files)
            .map(Some)
    }

    /// Every object that anything there is, or was and nobody let go of,
    /// needs.
    fn needed(&mut self) -> Result<HashSet<Hash>> {
        let ledger = self.ledger;
        let mut heads = Vec::new();
        for (_, head) in &ledger.docs {
            heads.extend(self.chain(*head)?);
        }
        let mut files = Vec::new();
        for gone in &ledger.gone {
            heads.extend(self.rest(gone)?);
            files.extend(self.entry(gone.doc)?);
        }
        let mut needed = self.kept()?;
        needed.extend(self.whole(&heads, &files)?);
        Ok(needed)
    }

    /// Every object that the library as it is needs: the latest version of
    /// each document, those with a number, what those link to, all versions
    /// of the entries and of how the devices are set, and what the answers
    /// there are show.
    fn kept(&mut self) -> Result<HashSet<Hash>> {
        let ledger = self.ledger;
        let gone: HashSet<DocID> = ledger
            .gone
            .iter()
            .map(|gone| gone.doc)
            .collect();
        let mut heads: Vec<Hash> = ledger
            .docs
            .iter()
            .map(|(_, head)| *head)
            .collect();
        let mints = ledger
            .mints
            .iter()
            .filter(|(doc, _)| !gone.contains(doc));
        heads.extend(mints.flat_map(|(_, heads)| heads));
        let mut files = ledger.figures.clone();
        for (line, head) in &ledger.lines {
            match line {
                Line::Entry(doc) if gone.contains(doc) => {},
                _ => files.extend(self.plain(*head)?),
            }
        }
        self.whole(&heads, &files)
    }

    /// Every version of the document `gone`.
    fn rest(&mut self, gone: &Gone) -> Result<Vec<Hash>> {
        let ledger = self.ledger;
        let mut heads = self.chain(gone.head)?;
        heads.extend(
            ledger
                .mints
                .get(&gone.doc)
                .into_iter()
                .flatten(),
        );
        Ok(heads)
    }

    /// The objects that the versions of the entry of `doc` are made of.
    fn entry(&mut self, doc: DocID) -> Result<Vec<Hash>> {
        let entry = Line::Entry(doc);
        let mut lines = self.ledger.lines.iter();
        match lines.find(|(line, _)| *line == entry) {
            Some((_, head)) => self.plain(*head),
            None => Ok(Vec::new()),
        }
    }

    /// The objects that the versions from `head` on back are made of, of
    /// what is no document, and so names no others.
    fn plain(&mut self, head: Hash) -> Result<Vec<Hash>> {
        let chain = self.chain(head)?;
        let mut made = chain.clone();
        for step in chain {
            let leads = &mut self.seen.leads;
            made.extend(leads.tree(self.objects, step)?);
        }
        Ok(made)
    }

    /// The versions from `head` on back that nobody let go of, itself
    /// included.
    fn chain(&mut self, head: Hash) -> Result<Vec<Hash>> {
        let doomed = &self.ledger.doomed;
        let mut chain = self
            .seen
            .leads
            .chain(self.objects, head)?;
        chain.retain(|step| *step == head || !doomed.contains(step));
        Ok(chain)
    }

    /// Every object that `heads` need, and `files`.
    fn whole(
        &mut self,
        heads: &[Hash],
        files: &[Hash],
    ) -> Result<HashSet<Hash>> {
        let heads = heads.iter().copied();
        let files = files.iter().copied();
        Ok(self
            .seen
            .leads
            .whole(self.objects, heads, files)?)
    }

    /// Every object that `heads` need, and `files`, that is not `kept`.
    fn beside(
        &mut self,
        kept: &HashSet<Hash>,
        heads: &[Hash],
        files: &[Hash],
    ) -> Result<HashSet<Hash>> {
        let mut goes = self.whole(heads, files)?;
        goes.retain(|hash| !kept.contains(hash));
        Ok(goes)
    }

    /// What kind of document version `head` is of: a note, if it does not
    /// read.
    fn root(&mut self, head: Hash) -> Root {
        let objects = self.objects;
        let read = || {
            let (_, tree) = said::<Tree>(objects, &head).ok()?;
            Root::of(&tree.body)
        };
        *self
            .seen
            .roots
            .entry(head)
            .or_insert_with(|| read().unwrap_or(Root::Canvas))
    }

    /// The bytes each object takes.
    fn sizes(&self) -> Result<HashMap<Hash, u64>> {
        let sizes = self
            .objects
            .list()?
            .into_iter()
            .map(|hash| {
                let file = present(fs::metadata(self.objects.path(&hash)))?;
                Ok((hash, file.map_or(0, |file| file.len())))
            })
            .collect::<io::Result<_>>()?;
        Ok(sizes)
    }
}

/// Removes `hash` from `objects`, unless it was stored anew since `before`;
/// whether it is there no more.
fn removed(objects: &Objects, hash: Hash, before: Stamp) -> io::Result<bool> {
    let path = objects.path(&hash);
    let Some(file) = present(fs::metadata(&path))? else {
        return Ok(true);
    };
    let stored = file
        .modified()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
    let anew = i128::try_from(stored.as_millis())
        .is_ok_and(|stored| stored >= i128::from(before.0));
    if !anew {
        objects.remove(&hash)?;
    }
    Ok(!anew)
}

/// Sweeps for `service`, saying what goes wrong.
pub(crate) fn tidied(service: &Service) {
    match service.sweep() {
        Err(e) => log(format_args!("letting go: {e:#}")),
        Ok(0) => {},
        Ok(n) => log(format_args!("let go of {n} objects for good")),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::sync::Arc;
    use std::thread;

    use stepanova_core::codec::seal;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Raster;
    use stepanova_core::hash::DeviceID;
    use stepanova_core::meta::Meta;
    use stepanova_core::version::Bump;
    use stepanova_core::version::Head;
    use stepanova_core::version::Mint;
    use stepanova_core::version::Semver;
    use stepanova_core::wire::Item;
    use stepanova_core::wire::Request;
    use tempfile::TempDir;
    use tempfile::tempdir;

    const ONE: DocID = DocID::new([1; 16]);
    const TWO: DocID = DocID::new([2; 16]);

    fn served() -> (TempDir, Arc<Service>) {
        let dir = tempdir().unwrap();
        let service = Service::open(dir.path()).unwrap();
        (dir, Arc::new(service))
    }

    /// Stores a version after `parent` that shows `files`, and the two objects
    /// it is made of.
    fn version(
        service: &Service,
        parent: Option<Hash>,
        files: &[&str],
    ) -> [Hash; 2] {
        let put = |bytes: &[u8]| service.objects.put(bytes).unwrap();
        let kids = files
            .iter()
            .zip(1..)
            .map(|(file, n)| {
                let raster = Raster {
                    png: put(file.as_bytes()),
                    height: Sp(1),
                    width: Sp(1),
                    px: (1, 1),
                };
                Tree::leaf(GlyphID(n), Body::Raster(raster))
            })
            .collect();
        let tree = Tree {
            kids,
            ..Tree::leaf(GlyphID::ROOT, Body::Canvas)
        };
        let tree = put(&seal(&tree));
        let head = Head {
            device: DeviceID::new([1; 16]),
            time: Stamp(1),
            next: 9,
            parent,
            tree,
        };
        [put(&seal(&head)), tree]
    }

    /// Document `doc` with a version for each of `versions`, that shows those
    /// files.
    fn written(
        service: &Arc<Service>,
        doc: DocID,
        versions: &[&[&str]],
    ) -> Vec<Hash> {
        let mut heads: Vec<Hash> = Vec::new();
        for files in versions {
            let parent = heads.last().copied();
            heads.push(version(service, parent, files)[0]);
        }
        let card = Meta::new(format!("{doc}"), Stamp(1)).card();
        let mut db = service.tables();
        db.set(doc, *heads.last().unwrap())
            .unwrap();
        service
            .enter(&mut db, doc, card)
            .unwrap();
        heads
    }

    /// Asks `service` to let go of `doc`, at `head`: of all of it, or of its
    /// old versions.
    fn erase(service: &Arc<Service>, doc: DocID, head: Hash, whole: bool) {
        let what = Erased { whole, head, doc };
        let answer = service.handle(Request::Erase(what));
        assert!(
            matches!(answer, Response::Ack { .. }),
            "{answer:?}"
        );
    }

    /// Removes what was let go of, as if a day had gone by.
    fn swept(service: &Service) -> usize {
        thread::sleep(Duration::from_millis(20));
        service
            .swept(Duration::from_millis(5))
            .unwrap()
    }

    fn has(service: &Service, file: &str) -> bool {
        service
            .objects
            .has(&Hash::of(file.as_bytes()))
    }

    fn named(service: &Service, doc: DocID, head: Hash) {
        let mint = Mint {
            number: Semver::next(None, Bump::Minor),
            message: String::new(),
            time: Stamp(1),
            print: None,
            head,
        };
        service
            .tables()
            .minted(doc, mint)
            .unwrap();
    }

    #[test]
    fn old_versions_go_but_those_that_something_needs() {
        let (_dir, service) = served();
        let shown: [&[&str]; 5] = [
            &["all", "first"],
            &["all", "numbered"],
            &["all", "shared"],
            &["all", "linked"],
            &["all", "last"],
        ];
        let heads = written(&service, ONE, &shown);
        named(&service, ONE, heads[1]);
        written(&service, TWO, &[&["shared"], &["other"]]);
        let held = service.holdings().unwrap();
        let one = held
            .old
            .iter()
            .find(|held| held.doc == ONE)
            .unwrap();
        assert_eq!((one.count, one.head), (3, heads[4]));
        assert_eq!(one.root, Root::Canvas);
        let rest = held.library + held.past + held.gone;
        assert!(held.used < held.size && held.past >= one.bytes);
        erase(&service, ONE, heads[4], false);
        let after = service.holdings().unwrap();
        assert!(
            after
                .old
                .iter()
                .all(|held| held.doc == TWO)
        );
        assert!(after.library + after.past + after.gone < rest);
        let files = ["first", "numbered", "shared", "linked", "last"];
        assert!(
            files
                .iter()
                .all(|file| has(&service, file)),
            "a day"
        );
        assert!(swept(&service) > 0);
        let left = files.map(|file| has(&service, file));
        assert_eq!(left, [false, true, true, false, true]);
        assert!(has(&service, "all") && has(&service, "other"));
        let reads = |head: &Hash| said::<Tree>(&service.objects, head).is_ok();
        let there: Vec<bool> = heads.iter().map(reads).collect();
        assert_eq!(there, [false, true, false, false, true]);
        assert_eq!(swept(&service), 0, "once");
    }

    #[test]
    fn a_document_deleted_stays_whole_until_it_is_let_go_of() {
        let (_dir, service) = served();
        let heads = written(&service, ONE, &[&["old"], &["new"]]);
        written(&service, TWO, &[&["other"]]);
        let delete = || {
            service.handle(Request::Move {
                line: Line::Content(ONE),
                from: Some(heads[1]),
                to: None,
            })
        };
        delete();
        let held = service.holdings().unwrap();
        let [gone] = &held.deleted[..] else {
            panic!("one deleted: {held:?}");
        };
        assert_eq!((gone.doc, gone.head), (ONE, heads[1]));
        assert!(gone.time.is_some() && gone.bytes > 0);
        assert_eq!(gone.title, ONE.to_string());
        let back = service.handle(Request::Move {
            line: Line::Content(ONE),
            to: Some(gone.head),
            from: None,
        });
        assert!(matches!(back, Response::Ack { .. }), "it is back");
        assert!(
            service
                .holdings()
                .unwrap()
                .deleted
                .is_empty()
        );
        erase(&service, ONE, heads[1], true);
        assert_eq!(swept(&service), 0, "it is not deleted any more");
        delete();
        erase(&service, ONE, heads[1], true);
        erase(&service, ONE, heads[1], true);
        assert!(
            service
                .holdings()
                .unwrap()
                .deleted
                .is_empty()
        );
        let Response::News { items, .. } = service.handle(Request::News(None))
        else {
            panic!("the news");
        };
        let mut told = items
            .items
            .iter()
            .filter(|item| match item {
                Item::Card { doc, .. } | Item::Head { doc, .. } => *doc == ONE,
                _ => false,
            });
        assert_eq!(told.next(), None, "no word of it is left");
        assert!(
            items
                .items
                .contains(&Item::Deleted(ONE))
        );
        assert!(swept(&service) > 0);
        assert!(!has(&service, "old") && !has(&service, "new"));
        assert!(has(&service, "other"));
    }

    #[test]
    fn what_a_tablet_is_about_to_need_waits_another_day() {
        let (_dir, service) = served();
        let heads = written(&service, ONE, &[&["one", "two"], &["now"]]);
        erase(&service, ONE, heads[1], false);
        thread::sleep(Duration::from_millis(2_100));
        let file = Hash::of(b"one");
        service.handle(Request::Have(vec![file]));
        service
            .objects
            .put(b"two")
            .unwrap();
        let stays = Duration::from_millis(1_500);
        assert!(service.swept(stays).unwrap() > 0, "all the rest");
        assert!(has(&service, "one"), "asked after");
        assert!(has(&service, "two"), "stored anew");
        written(&service, TWO, &[&["one", "two"]]);
        swept(&service);
        assert!(
            has(&service, "one") && has(&service, "two"),
            "needed"
        );
    }

    #[test]
    fn a_document_deleted_before_that_was_noted_is_listed_too() {
        let (dir, service) = served();
        let heads = written(&service, ONE, &[&["old"], &["new"]]);
        service
            .tables()
            .delete(ONE)
            .unwrap();
        service.tables().unnote();
        drop(service);
        let service = Service::open(dir.path()).unwrap();
        let held = service.holdings().unwrap();
        let [gone] = &held.deleted[..] else {
            panic!("one deleted: {held:?}");
        };
        assert_eq!((gone.head, gone.time), (heads[1], None));
    }
}
