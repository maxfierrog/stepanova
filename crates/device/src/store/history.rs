//! # History Module
//!
//! The versions of how the tablet is set: a [`Line`] like a document's, each
//! version a checkpoint whose tree is the whole [`Profile`]. One is made once
//! the person has left the settings alone for a minute, and whenever the app
//! asks for one, as before what changes many at once; but none that says what
//! the latest does. The root file `config` is where the line stands: its
//! latest version, and the one the server last took.
//!
//! The server keeps every version. The tablet keeps those the server has yet
//! to take, and the last hundred in any case, so that the recent past is at
//! hand when the server is not.
//!
//! [`Line`]: stepanova_core::version::Line

use std::time::Duration;
use std::time::Instant;

use anyhow::Result;
use stepanova_core::codec::open;
use stepanova_core::glyph::Named;
use stepanova_core::glyph::Sourced;
use stepanova_core::hash::Hash;
use stepanova_core::objects::replace;
use stepanova_core::profile::Profile;
use stepanova_core::version;
use stepanova_core::version::Head;
use stepanova_core::version::Refs;

use crate::os::clock::stamp;
use crate::os::log::say;
use crate::ports::News;
use crate::store::docs::Store;
use crate::store::docs::sealed;

/* CONSTANTS */

/// The root file that holds how the tablet is set.
pub(super) const PROFILE: &str = "profile";
/// The root file that says where its versions stand.
const CONFIG: &str = "config";
/// How long the settings are left alone before what they are is a version.
const QUIET: Duration = Duration::from_secs(60);
/// How many of the latest versions stay on the tablet in any case.
const KEPT: usize = 100;

/* API STRUCTURES */

/// A version of how the tablet was set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Past {
    pub(crate) profile: Profile,
    pub(crate) head: Head,
}

/// How a library is set at first, and the version on its server that this
/// follows, if any does, with the objects it is made of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Setup {
    pub(crate) follows: Option<(Hash, [Vec<u8>; 2])>,
    pub(crate) profile: Profile,
}

/// What a push of the versions carries: the one the server last took, the
/// latest, and the objects of each since, checkpoints and what they hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Parcel {
    pub(crate) base: Option<Hash>,
    pub(crate) hashes: Vec<Hash>,
    pub(crate) head: Hash,
}

/* IMPLEMENTATIONS */

impl Store {
    /// Has a version made once the settings are left alone from now on.
    pub(super) fn unsettled(&mut self) {
        self.settles = Some(Instant::now() + QUIET);
    }

    /// Makes a version of how the tablet is set, following the latest, and
    /// tells the app, unless the latest says the same. Of settings that are
    /// yet to be saved none is made until they are; and one that cannot be
    /// written is tried again.
    pub(super) fn snapshot(&mut self) -> Result<()> {
        self.settles = None;
        if self.unkept.contains_key(PROFILE) {
            self.unsettled();
            return Ok(());
        }
        let made = self.versioned();
        if made.is_err() {
            self.unsettled();
        }
        if made? {
            self.tell(News::Versioned);
        }
        Ok(())
    }

    /// The versions the tablet holds, latest first, each following the next,
    /// up to one it does not hold or that does not read.
    pub(crate) fn past(&self) -> Result<Vec<Past>> {
        let steps = self
            .config()?
            .map(|refs| self.steps(refs.head).collect());
        Ok(steps.unwrap_or_default())
    }

    /// Whether the tablet was set to something no version says yet, one of
    /// which is to be made.
    pub(crate) fn settling(&self) -> bool {
        self.settles.is_some()
            && self.root.join(PROFILE).exists()
            && self.said().is_ok_and(|same| !same)
    }

    /// Makes one at once, if so, for the server to have all there is.
    pub(crate) fn recorded(&mut self) {
        if !self.settling() {
            return;
        }
        if let Err(e) = self.snapshot() {
            say!("store: no version of the settings: {e:#}");
        }
    }

    /// Whether the server has yet to take any of the versions.
    pub(super) fn ahead(&self) -> Result<bool> {
        let refs = self.config()?;
        Ok(refs.is_some_and(|refs| refs.base != Some(refs.head)))
    }

    /// What a push of the versions carries, or nothing if the server has
    /// them all. Where one of them does not read, those since follow the
    /// last the server took instead.
    pub(crate) fn parcel(&mut self) -> Result<Option<Parcel>> {
        let Some(refs) = self.owing()? else {
            return Ok(None);
        };
        let (ahead, _) = version::since(&self.objects, refs.head, refs.base);
        let hashes = ahead
            .into_iter()
            .flat_map(|(hash, head)| [hash, head.tree])
            .collect();
        Ok(Some(Parcel {
            base: refs.base,
            head: refs.head,
            hashes,
        }))
    }

    /// Records that the server took the versions up to `head`.
    pub(crate) fn shifted(&mut self, head: Hash) -> Result<()> {
        let Some(refs) = self.config()? else {
            return Ok(());
        };
        self.untidy = true;
        self.place(&refs.based(Some(head)))
    }

    /// Has the versions the server has yet to take follow `latest`, a
    /// version it holds that they do not know of, whose checkpoint and what
    /// that holds are `objects`; then makes one of how the tablet is set, if
    /// that differs. What the tablet is set to stays: only it writes that.
    pub(crate) fn rejoin(
        &mut self,
        latest: Hash,
        objects: &[Vec<u8>],
    ) -> Result<()> {
        objects
            .iter()
            .try_for_each(|bytes| self.objects.put(bytes).map(drop))?;
        self.chained(Some(latest))?;
        self.snapshot()
    }

    /// Sets the library as `setup` says, its versions following the server's.
    pub(super) fn begin(&mut self, setup: Setup) -> Result<()> {
        let bytes = sealed(&setup.profile)?;
        replace(&self.root.join(PROFILE), &bytes)?;
        match setup.follows {
            Some((latest, objects)) => self.rejoin(latest, &objects),
            None => self.snapshot(),
        }
    }

    /// Believes nothing of which versions the server holds any more.
    pub(super) fn unshifted(&self) -> Result<()> {
        match self.config()? {
            Some(refs) => self.place(&refs.based(None)),
            None => Ok(()),
        }
    }

    /// What sweeps keep of the versions: all the server has yet to take, the
    /// one it last took, and the last hundred.
    pub(super) fn recent(&self) -> Result<Vec<Sourced>> {
        let Some(refs) = self.config()? else {
            return Ok(Vec::new());
        };
        let (steps, _) = version::since(&self.objects, refs.head, None);
        let taken = steps
            .iter()
            .position(|(hash, _)| Some(*hash) == refs.base)
            .map_or(steps.len(), |taken| taken + 1);
        Ok(steps
            .into_iter()
            .take(taken.max(KEPT))
            .flat_map(|(hash, head)| [hash, head.tree])
            .map(|hash| (None, Named::File(hash)))
            .collect())
    }
}

/* Utilities for Store */

impl Store {
    /// Where the versions stand, if there are any.
    fn config(&self) -> Result<Option<Refs>> {
        self.sound(CONFIG)
    }

    /// Has the versions the server has yet to take that read follow `base`,
    /// the first of them first.
    fn chained(&self, base: Option<Hash>) -> Result<()> {
        let unsent = match self.config()? {
            Some(refs) => version::since(&self.objects, refs.head, refs.base).0,
            None => Vec::new(),
        };
        let head = unsent
            .into_iter()
            .rev()
            .filter(|(_, head)| self.says(head).is_ok())
            .try_fold(base, |parent, (_, head)| {
                self.checkpointing(Head { parent, ..head })
                    .map(Some)
            })?;
        head.map_or(Ok(()), |head| {
            self.place(&Refs {
                past: Vec::new(),
                seq: 0,
                base,
                head,
            })
        })
    }

    /// What version `head` says.
    fn says(&self, head: &Head) -> Result<Profile> {
        Ok(open(&self.objects.read(&head.tree)?)?)
    }

    /// Has the versions stand at `refs`, durably.
    fn place(&self, refs: &Refs) -> Result<()> {
        Ok(replace(&self.root.join(CONFIG), &sealed(refs)?)?)
    }

    /// The versions from `from` on, as [`Store::past`] says.
    fn steps(&self, from: Hash) -> impl Iterator<Item = Past> + '_ {
        let read = |(_, head): (Hash, Head)| {
            let profile = self.says(&head)?;
            anyhow::Ok(Past { profile, head })
        };
        version::ancestry(&self.objects, from)
            .map(move |step| read(step?))
            .map_while(|past| {
                past.inspect_err(|e| say!("store: history: {e:#}"))
                    .ok()
            })
    }

    /// Whether the latest version says how the tablet is set: the time zone
    /// too, if a job goes by that for want of its own. One that does not read
    /// says nothing.
    fn said(&self) -> Result<bool> {
        let profile = self.profile()?;
        let latest = self
            .config()?
            .and_then(|refs| self.steps(refs.head).next());
        let timeless = profile
            .routines
            .iter()
            .all(|routine| !routine.zone.is_empty());
        Ok(latest.is_some_and(|Past { profile: past, .. }| {
            past.changes(&profile).is_empty()
                && (timeless || past.zone == profile.zone)
        }))
    }

    /// Writes a version of how the tablet is set, unless the latest says the
    /// same. Returns whether it did.
    fn versioned(&self) -> Result<bool> {
        if self.said()? {
            return Ok(false);
        }
        let (profile, refs) = (self.profile()?, self.config()?);
        let head = self.checkpointing(Head {
            tree: self
                .objects
                .put(&sealed(&profile)?)?,
            parent: refs.as_ref().map(|refs| refs.head),
            device: self.device(),
            time: stamp(),
            next: 0,
        })?;
        self.place(&match refs {
            Some(refs) => Refs { head, ..refs },
            None => Refs {
                past: Vec::new(),
                base: None,
                seq: 0,
                head,
            },
        })?;
        Ok(true)
    }

    /// Stores checkpoint `head`. Returns its hash.
    fn checkpointing(&self, head: Head) -> Result<Hash> {
        Ok(self.objects.put(&sealed(&head)?)?)
    }

    /// Where the versions stand, if the server has yet to take any, each of
    /// those following the one before it from the last it took on.
    fn owing(&mut self) -> Result<Option<Refs>> {
        let owed = |refs: &Refs| refs.base != Some(refs.head);
        let Some(refs) = self.config()?.filter(owed) else {
            return Ok(None);
        };
        let (ahead, whole) =
            version::since(&self.objects, refs.head, refs.base);
        let read = |(_, head): &(Hash, Head)| self.says(head).is_ok();
        if whole && ahead.iter().all(read) {
            return Ok(Some(refs));
        }
        self.chained(refs.base)?;
        self.snapshot()?;
        self.config()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::hash::DocID;
    use stepanova_core::routine::DAILY;
    use stepanova_core::routine::Days;
    use stepanova_core::routine::Hours;
    use stepanova_core::routine::Routine;
    use stepanova_core::session::Params;

    use std::fs;
    use std::fs::Permissions;
    use std::iter;
    use std::os::unix::fs::PermissionsExt;

    use stepanova_core::codec::seal;
    use stepanova_core::hash::DeviceID;
    use stepanova_core::objects::Objects;
    use stepanova_core::portal::Buffer;
    use stepanova_core::version::Stamp;
    use tempfile::TempDir;
    use tempfile::tempdir;

    use crate::store::docs::Task;

    /// A store in a new directory.
    fn store() -> (TempDir, Store) {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        (dir, store)
    }

    /// Has the tablet sleep after `idle` minutes.
    fn idle(store: &mut Store, idle: u16) {
        let mut profile = store.profile().unwrap();
        profile.settings.idle = idle;
        store.task(Task::Profile(profile));
    }

    /// As [`idle`], and makes a version of it. Returns its hash.
    fn made(store: &mut Store, minutes: u16) -> Hash {
        idle(store, minutes);
        store.task(Task::Snapshot);
        store
            .config()
            .unwrap()
            .unwrap()
            .head
    }

    /// After how many minutes each version `store` holds had the tablet
    /// sleep, latest first.
    fn told(store: &Store) -> Vec<u16> {
        let idles = |past: Past| past.profile.settings.idle;
        store
            .past()
            .unwrap()
            .into_iter()
            .map(idles)
            .collect()
    }

    /// Sweeps `store`.
    fn swept(store: &mut Store) {
        store.task(Task::Buffer(Buffer::default()));
        store.untidy = true;
        store.tidy();
    }

    #[test]
    fn a_version_is_made_of_what_changed_once_it_is_left_alone() {
        let (_dir, mut store) = store();
        let first = Profile::default().settings.idle;
        store.settles = Some(Instant::now());
        store.idle();
        assert_eq!(
            told(&store),
            [first],
            "what it is set to at first"
        );
        store.task(Task::Snapshot);
        assert_eq!(told(&store), [first], "nothing changed");
        idle(&mut store, 5);
        idle(&mut store, 30);
        assert!(store.pause().unwrap() <= QUIET);
        assert_eq!(
            told(&store),
            [first],
            "not while it may change on"
        );
        store.settles = Some(Instant::now());
        store.idle();
        assert_eq!(told(&store), [30, first], "one for all of it");
        assert!(store.settles.is_none(), "and then no more");
        idle(&mut store, 5);
        idle(&mut store, 30);
        store.task(Task::Snapshot);
        assert_eq!(told(&store), [30, first], "back as it was");
    }

    #[test]
    fn where_the_tablet_is_makes_a_version_once_something_runs_by_it() {
        let (_dir, mut store) = store();
        let mut profile = Profile::default();
        let mut settle = |zone: &str, routines: &[Routine]| {
            profile.zone = zone.into();
            profile.routines = routines.to_vec();
            store.task(Task::Profile(profile.clone()));
            store.task(Task::Snapshot);
            told(&store).len()
        };
        assert_eq!(settle("Europe/Lisbon", &[]), 1);
        assert_eq!(settle("Asia/Tokyo", &[]), 1, "nothing goes by it");
        let news = Routine {
            on: Some(DeviceID::new([1; 16])),
            session: DocID::new([2; 16]),
            params: Params::default(),
            words: "News?".into(),
            title: "News".into(),
            hours: Hours::At(vec![420]),
            zone: String::new(),
            days: Days::Week(DAILY),
            id: 1,
        };
        let runs = [news];
        assert_eq!(settle("Asia/Tokyo", &runs), 2);
        assert_eq!(settle("Europe/Lisbon", &runs), 3);
        assert_eq!(settle("Europe/Lisbon", &runs), 3, "as it was");
        let runs = runs.map(|news| news.settled("Europe/Lisbon"));
        assert_eq!(settle("Asia/Tokyo", &runs), 3, "it keeps its own");
    }

    #[test]
    fn settings_yet_to_be_saved_make_no_version_until_they_are() {
        let (dir, mut store) = store();
        made(&mut store, 5);
        let mode = |m| {
            fs::set_permissions(dir.path(), Permissions::from_mode(m)).unwrap()
        };
        mode(0o500);
        idle(&mut store, 30);
        store.task(Task::Snapshot);
        assert_eq!(told(&store), [5]);
        assert!(store.settles.is_some(), "it is tried again");
        mode(0o700);
        store.retry();
        store.task(Task::Snapshot);
        assert_eq!(told(&store), [30, 5]);
    }

    #[test]
    fn a_push_carries_all_the_server_has_yet_to_take() {
        let (_dir, mut store) = store();
        let first = made(&mut store, 5);
        let second = made(&mut store, 30);
        let parcel = store.parcel().unwrap().unwrap();
        assert_eq!((parcel.base, parcel.head), (None, second));
        assert!(parcel.hashes.contains(&first));
        assert_eq!(parcel.hashes.len(), 4, "each and what it says");
        store.shifted(first).unwrap();
        let parcel = store.parcel().unwrap().unwrap();
        assert_eq!(
            (parcel.base, parcel.hashes.len()),
            (Some(first), 2)
        );
        store.shifted(second).unwrap();
        assert_eq!(store.parcel().unwrap(), None);
        store.unshifted().unwrap();
        let all = store.parcel().unwrap().unwrap();
        assert_eq!((all.base, all.hashes.len()), (None, 4));
    }

    #[test]
    fn sweeps_keep_the_last_hundred_and_all_the_server_lacks() {
        let (_dir, mut store) = store();
        let many = KEPT as u16 + 5;
        let heads: Vec<Hash> = (1..=many)
            .map(|n| made(&mut store, n))
            .collect();
        swept(&mut store);
        assert_eq!(
            told(&store).len(),
            KEPT + 5,
            "the server has none"
        );
        let last = *heads.last().unwrap();
        store.shifted(last).unwrap();
        swept(&mut store);
        let latest: Vec<u16> = (6..=many).rev().collect();
        assert_eq!(told(&store), latest);
        made(&mut store, 0);
        assert_eq!(told(&store).len(), KEPT + 1, "and on from there");
    }

    #[test]
    fn versions_the_server_lacks_come_to_follow_one_it_has() {
        let (_dir, mut store) = store();
        made(&mut store, 5);
        idle(&mut store, 30);
        let mut profile = Profile::default();
        profile.settings.idle = 45;
        let tree = seal(&profile);
        let theirs = seal(&Head {
            device: DeviceID::new([9; 16]),
            tree: Hash::of(&tree),
            time: Stamp(1),
            parent: None,
            next: 0,
        });
        let latest = Hash::of(&theirs);
        store
            .rejoin(latest, &[tree, theirs])
            .unwrap();
        assert_eq!(
            told(&store),
            [30, 5, 45],
            "nothing is lost of either"
        );
        let parcel = store.parcel().unwrap().unwrap();
        assert_eq!(
            (parcel.base, parcel.hashes.len()),
            (Some(latest), 4)
        );
        let now = store
            .profile()
            .unwrap()
            .settings
            .idle;
        assert_eq!(now, 30, "and the tablet stays as it is set");
    }

    #[test]
    fn settings_that_do_not_read_are_as_their_latest_version_has_them() {
        let (dir, mut store) = store();
        [5, 30]
            .into_iter()
            .for_each(|idle| {
                made(&mut store, idle);
            });
        drop(store);
        fs::write(dir.path().join(PROFILE), b"damaged").unwrap();
        let store = Store::open(dir.path()).unwrap();
        (0..2).for_each(|_| {
            let now = store.profile().unwrap();
            assert_eq!(now.settings.idle, 30, "however often it is asked");
        });
    }

    #[test]
    fn a_version_that_does_not_read_ends_what_is_told_and_nothing_else() {
        let (dir, mut store) = store();
        let hashes: Vec<Hash> = iter::successors(Some(5), |n| Some(n + 5))
            .take(3)
            .map(|n| made(&mut store, n))
            .collect();
        let objects = Objects::beside(&dir.path().join("objects"));
        let path = objects.path(&hashes[1]);
        fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
        fs::write(&path, b"damaged").unwrap();
        assert_eq!(told(&store), [15]);
        made(&mut store, 20);
        assert_eq!(told(&store), [20, 15]);
    }
}
