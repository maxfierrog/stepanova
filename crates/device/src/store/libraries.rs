//! # Libraries Module
//!
//! The libraries the tablet holds, each a store in a folder of its own, and
//! what is the tablet's rather than any one library's: the lock, which lets one
//! Stepanova at a time work on them, and the passcode. The first library is the
//! folder that holds all of this; each of the others is one of `libraries` in
//! it, by the id the device has in it. A running Stepanova is inside one of
//! them, and `inside` names the one it was last in. A library is called what
//! its home is, and a new one's home what its server's address is, until it is
//! renamed. How it is set and its server can be changed while Stepanova is
//! inside another, unless another build wrote it. One removed is put aside at
//! once, and its files are deleted when there is time.

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::Hash;
use stepanova_core::objects::identity;
use stepanova_core::objects::lay;
use stepanova_core::objects::present;
use stepanova_core::objects::replace;
use stepanova_core::objects::settled;
use stepanova_core::profile::Profile;
use stepanova_core::spaces::HOME;
use stepanova_core::version::Stamp;
use stepanova_core::wire::Address;

use std::ffi::OsStr;
use std::fs;
use std::fs::File;
use std::iter;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::thread;
use std::time::Duration;

use crate::os::log::say;
use crate::os::sysfs::listed;
use crate::store::backup::BOND;
use crate::store::backup::Bond;
use crate::store::backup::DELETING;
use crate::store::docs::Form;
use crate::store::docs::Store;
use crate::store::docs::formed;
use crate::store::docs::sealed;
use crate::store::docs::stored;
use crate::store::history::PROFILE;
use crate::store::history::Setup;
use crate::store::passcode::Passcode;

/* CONSTANTS */

/// The file holding the passcode.
const PASSCODE: &str = "passcode";
/// The folder of the libraries after the first.
const OTHERS: &str = "libraries";
/// The folder of one that is being made, among those.
const DRAFT: &str = "new";
/// What the name of one that is being deleted begins with there.
const GONE: &str = "gone-";
/// The file of a library with how much its server had yet to take as it was
/// left, if anything.
const WAITS: &str = "waits";
/// The file of a library with how it stood as it was left.
const STOOD: &str = "stood";
/// What a library is called that cannot be read, and has no server either.
const NAMELESS: &str = "Library";
/// The file naming the library Stepanova was last inside: the first, if
/// there is none.
const INSIDE: &str = "inside";
/// The file locked while a Stepanova works on any of the libraries.
const LOCK: &str = "LOCK";
/// How often the lock is tried for, and how long is waited in between.
const TRIES: u32 = 20;
const STEP: Duration = Duration::from_millis(50);

/* API STRUCTURES */

/// The libraries in the folder `home`, no other Stepanova's for as long as
/// this is held. One is made at a time.
pub(crate) struct Libraries {
    drafts: Mutex<()>,
    first: DeviceID,
    home: PathBuf,
    _lock: File,
}

/// A library, as its folder tells without its store being opened: the server
/// it is backed up to, or was, its name, how much that server had yet to take
/// as it was left, the id the device has in it, which build wrote it last,
/// whether Stepanova is inside it, whether it is the first, which stays,
/// whether it holds nothing, nor has anything deleted from it to tell of, what
/// it was named, if it was, and how it stood as it was left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Library {
    pub(crate) bond: Option<Bond>,
    pub(crate) given: String,
    pub(crate) name: String,
    pub(crate) waits: usize,
    pub(crate) stood: Stood,
    pub(crate) id: DeviceID,
    pub(crate) inside: bool,
    pub(crate) first: bool,
    pub(crate) blank: bool,
    pub(crate) form: Form,
}

/// How a library stood as it was left: how many documents it held, and how
/// many of those had their content on its server alone, when it last synced
/// with that, when that server's vault last had all of it, and its version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stood {
    pub(crate) vaulted: Option<Stamp>,
    pub(crate) synced: Option<Stamp>,
    pub(crate) version: String,
    pub(crate) docs: usize,
    pub(crate) away: usize,
}

/// A library being made, one of none until it is [`Draft::found`].
pub(crate) struct Draft<'a> {
    libraries: &'a Libraries,
    _alone: MutexGuard<'a, ()>,
    store: Store,
}

/* IMPLEMENTATIONS */

impl Library {
    /// Whether it can be removed.
    pub(crate) fn goes(&self) -> bool {
        !self.first && !self.inside
    }

    /// Whether the server that shows certificate `key` at `address` is the
    /// one the library was backed up to last.
    pub(crate) fn knows(&self, key: Hash, address: &Address) -> bool {
        self.bond
            .as_ref()
            .is_some_and(|bond| match bond.pin {
                None => bond.address == *address,
                Some(pin) => pin == key,
            })
    }
}

impl Stood {
    /// What `text` says, a line for each part, if it is that.
    fn read(text: &str) -> Option<Self> {
        let mut lines = text.lines().map(str::trim);
        let mut number = || lines.next()?.parse().ok();
        let (docs, away) = (number()?, number()?);
        let mut stamp = || Some(Stamp(lines.next()?.parse().ok()?));
        Some(Self {
            synced: stamp(),
            vaulted: stamp(),
            version: lines
                .next()
                .unwrap_or_default()
                .to_owned(),
            docs,
            away,
        })
    }

    /// The text that says it.
    fn text(&self) -> String {
        let stamp = |at: Option<Stamp>| {
            at.map(|at| at.0.to_string())
                .unwrap_or_default()
        };
        let Self {
            docs,
            away,
            version,
            ..
        } = self;
        let (synced, vaulted) = (stamp(self.synced), stamp(self.vaulted));
        format!("{docs}\n{away}\n{synced}\n{vaulted}\n{version}\n")
    }
}

impl Draft<'_> {
    /// The id the device has in it.
    pub(crate) fn device(&self) -> DeviceID {
        self.store.device()
    }

    /// Has it be a library from now on, backed up to the server `bond` names,
    /// and set as `setup` says, if it says anything: called as that server is
    /// reached, if nothing else. Returns its id.
    pub(crate) fn found(
        self,
        bond: &Bond,
        setup: Option<Setup>,
    ) -> Result<DeviceID> {
        let Self {
            libraries,
            mut store,
            _alone,
        } = self;
        let id = store.device();
        let mut setup = setup.unwrap_or_default();
        let spaces = &mut setup.profile.spaces;
        if spaces.home.is_empty() {
            spaces.seat(HOME, &bond.address.shown(), HOME);
        }
        store.bind(bond)?;
        store.begin(setup)?;
        drop(store);
        let root = libraries.root(id);
        fs::rename(
            libraries
                .home
                .join(OTHERS)
                .join(DRAFT),
            &root,
        )?;
        settled(&root)?;
        Ok(id)
    }
}

impl Libraries {
    /// The libraries in `home`, made if needed, once no other holds them: a
    /// Stepanova that is just ending does until it has.
    pub(crate) fn open(home: &Path) -> Result<Self> {
        fs::create_dir_all(home)?;
        let lock = File::create(home.join(LOCK))?;
        let free = (0..TRIES).any(|n| {
            thread::sleep(STEP * n.min(1));
            lock.try_lock().is_ok()
        });
        if !free {
            bail!("Another Stepanova is using {}.", home.display());
        }
        let path = home.join("device");
        let first = identity(&path)
            .with_context(|| format!("No identity in {}.", path.display()))?;
        present(fs::remove_dir_all(home.join(OTHERS).join(DRAFT)))?;
        Ok(Self {
            drafts: Mutex::default(),
            first,
            home: home.to_path_buf(),
            _lock: lock,
        })
    }

    /// The store of the library `wanted`, or of the one last inside; if that
    /// cannot be opened, of the one last inside, or else of the first, unless
    /// that has an older build's marks: only the one asked for is brought up
    /// to this build.
    pub(crate) fn store(&self, wanted: Option<DeviceID>) -> Result<Store> {
        let inside = self.inside();
        let wanted = wanted.unwrap_or(inside);
        [inside, self.first]
            .into_iter()
            .filter(|other| *other != wanted)
            .fold(self.enter(wanted), |opened, other| {
                let e = match opened {
                    Err(e) => e,
                    opened => return opened,
                };
                say!("store: {e:#}");
                match formed(&self.root(other)) {
                    Ok(Form::Ours) => self.enter(other),
                    _ => Err(e),
                }
            })
    }

    /// The libraries there are, the first of them first and the others by
    /// name: `inside`, and all that have a server or a document. Those of one
    /// name are numbered.
    pub(crate) fn list(&self, inside: DeviceID) -> Vec<Library> {
        let there = |id: &DeviceID| {
            let root = self.root(*id);
            *id == inside || holds(&root) || root.join(BOND).exists()
        };
        let mut others: Vec<Library> = self
            .others()
            .filter(there)
            .map(|id| self.library(id, inside))
            .collect();
        others.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
        Some(self.first)
            .filter(there)
            .map(|id| self.library(id, inside))
            .into_iter()
            .chain(others)
            .fold(Vec::new(), |mut named, library| {
                let name = numbered(&library.name, &named);
                named.push(Library { name, ..library });
                named
            })
    }

    /// A library to be, empty and set as none is yet, in place of any that
    /// came to nothing: once no other is being made.
    pub(crate) fn draft(&self) -> Result<Draft<'_>> {
        let alone = self
            .drafts
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let root = self.home.join(OTHERS).join(DRAFT);
        present(fs::remove_dir_all(&root))?;
        fs::create_dir_all(&root)?;
        Ok(Draft {
            store: Store::open(&root)?,
            libraries: self,
            _alone: alone,
        })
    }

    /// Removes the library `id`, which is neither the first nor the one
    /// Stepanova is inside. Its files stay until they are next
    /// [`Libraries::swept`].
    pub(crate) fn remove(&self, id: DeviceID) -> Result<()> {
        if [self.first, self.inside()].contains(&id) {
            bail!("The library {id} stays.");
        }
        let gone = format!("{GONE}{id}");
        let gone = self.home.join(OTHERS).join(gone);
        fs::rename(self.root(id), &gone)?;
        Ok(settled(&gone)?)
    }

    /// Deletes the files of the libraries removed.
    pub(crate) fn swept(&self) -> Result<()> {
        listed(self.home.join(OTHERS))
            .into_iter()
            .filter(|dir| {
                let name = dir
                    .file_name()
                    .and_then(OsStr::to_str);
                name.is_some_and(|name| name.starts_with(GONE))
            })
            .try_for_each(|dir| Ok(present(fs::remove_dir_all(dir)).map(drop)?))
    }

    /// `profile`, that of the library `id`, on the tablet as it was set when
    /// it was last inside another, if it was.
    pub(crate) fn dressed(&self, profile: Profile, id: DeviceID) -> Profile {
        let left = self.inside();
        let tablet = (left != id)
            .then(|| stored::<Profile>(&self.root(left).join(PROFILE)))
            .and_then(Result::ok)
            .flatten();
        match tablet {
            Some(tablet) => profile.on(&tablet),
            None => profile,
        }
    }

    /// Records that Stepanova is inside the library `id` from now on, of
    /// which nothing waits that it does not itself know of.
    pub(crate) fn arrive(&self, id: DeviceID) -> Result<()> {
        let _ = fs::remove_file(self.root(id).join(WAITS));
        if self.inside() == id {
            return Ok(());
        }
        let name = id.to_string();
        Ok(replace(&self.home.join(INSIDE), name.as_bytes())?)
    }

    /// Records how the library `id` stands.
    pub(crate) fn stand(&self, id: DeviceID, stood: &Stood) -> Result<()> {
        let path = self.root(id).join(STOOD);
        Ok(replace(&path, stood.text().as_bytes())?)
    }

    /// How the library `id` stood as it was left: all that is known if nobody
    /// noted that is how many documents it holds.
    pub(crate) fn stood(&self, id: DeviceID) -> Stood {
        let root = self.root(id);
        fs::read_to_string(root.join(STOOD))
            .ok()
            .and_then(|text| Stood::read(&text))
            .unwrap_or_else(|| Stood {
                docs: listed(root.join("docs")).len(),
                ..Stood::default()
            })
    }

    /// Records how the library `id` stands as Stepanova leaves it, and that
    /// its server has yet to take so much of it, as it `waits`.
    pub(crate) fn part(
        &self,
        id: DeviceID,
        waits: usize,
        stood: &Stood,
    ) -> Result<()> {
        let root = self.root(id);
        self.stand(id, stood)?;
        Ok(replace(
            &root.join(WAITS),
            waits.to_string().as_bytes(),
        )?)
    }

    /// Has the library `id`, which Stepanova is not inside, be set as `work`
    /// makes of how it is set, which its server has yet to take.
    pub(crate) fn change(
        &self,
        id: DeviceID,
        work: impl FnOnce(&mut Profile),
    ) -> Result<()> {
        let root = self.shut(id)?;
        let path = root.join(PROFILE);
        let mut profile = stored::<Profile>(&path)?.unwrap_or_default();
        work(&mut profile);
        replace(&path, &sealed(&profile)?)?;
        let waits = waiting(&root).max(1);
        Ok(replace(
            &root.join(WAITS),
            waits.to_string().as_bytes(),
        )?)
    }

    /// Has the library `id`, which Stepanova is not inside, be backed up to
    /// the server `bond` names from now on. What it knew of a server that was
    /// elsewhere is forgotten: whether this is that one is yet to be seen.
    pub(crate) fn bind(&self, id: DeviceID, bond: &Bond) -> Result<()> {
        let root = self.shut(id)?;
        let was = bonded(&root).map(|was| was.address);
        bond.keep(&root)?;
        if was.as_ref() == Some(&bond.address) {
            return Ok(());
        }
        let Stood { docs, away, .. } = self.stood(id);
        self.stand(
            id,
            &Stood {
                docs,
                away,
                ..Stood::default()
            },
        )
    }

    /// The passcode the tablet asks for, if one is set. A file that cannot
    /// be read, or is none, fails: it is never taken for no passcode.
    pub(crate) fn passcode(&self) -> Result<Option<Passcode>> {
        let path = self.home.join(PASSCODE);
        let Some(text) = present(fs::read_to_string(&path))
            .with_context(|| format!("{} cannot be read", path.display()))?
        else {
            return Ok(None);
        };
        Passcode::read(&text)
            .map(Some)
            .with_context(|| format!("{} is damaged", path.display()))
    }

    /// Has the tablet ask for `code` from now on, or for none, durably.
    pub(crate) fn guard(&self, code: Option<Passcode>) -> Result<()> {
        let text = code.map(|code| code.text());
        let bytes = text.as_deref().map(str::as_bytes);
        Ok(lay(&self.home.join(PASSCODE), bytes)?)
    }
}

/* Utilities for Libraries */

impl Libraries {
    /// The library Stepanova was last inside: the first, if none is named.
    fn inside(&self) -> DeviceID {
        fs::read_to_string(self.home.join(INSIDE))
            .ok()
            .and_then(|text| DeviceID::parse(text.trim()))
            .unwrap_or(self.first)
    }

    /// The store of `library`, which is one of these.
    fn enter(&self, library: DeviceID) -> Result<Store> {
        let root = self.root(library);
        if !root.is_dir() {
            bail!("There is no library {library}.");
        }
        Store::open(&root)
    }

    /// The folder of the library `id`, if this build wrote it and Stepanova is
    /// not inside it.
    fn shut(&self, id: DeviceID) -> Result<PathBuf> {
        let root = self.root(id);
        if self.inside() == id || !root.is_dir() {
            bail!("The library {id} is open, or gone.");
        }
        match formed(&root)? {
            Form::Ours => Ok(root),
            _ => bail!("Another build wrote the library {id}."),
        }
    }

    /// The library `id`, as its folder has it, Stepanova being `inside` one.
    fn library(&self, id: DeviceID, inside: DeviceID) -> Library {
        let root = self.root(id);
        let bond = bonded(&root);
        let (name, given) = match stored::<Profile>(&root.join(PROFILE)) {
            Ok(profile) => {
                let spaces = profile.unwrap_or_default().spaces;
                (spaces.name(HOME).to_owned(), spaces.home)
            },
            Err(_) => {
                let shown = bond
                    .as_ref()
                    .map_or(NAMELESS.into(), |bond| bond.address.shown());
                (shown, String::new())
            },
        };
        Library {
            waits: waiting(&root),
            form: formed(&root).unwrap_or(Form::Other),
            blank: !holds(&root) && !owes(&root),
            first: id == self.first,
            inside: id == inside,
            stood: self.stood(id),
            given,
            bond,
            name,
            id,
        }
    }

    /// The libraries after the first.
    fn others(&self) -> impl Iterator<Item = DeviceID> {
        listed(self.home.join(OTHERS))
            .into_iter()
            .filter_map(|dir| DeviceID::parse(dir.file_name()?.to_str()?))
    }

    /// The folder of `library`.
    fn root(&self, library: DeviceID) -> PathBuf {
        if library == self.first {
            return self.home.clone();
        }
        self.home
            .join(OTHERS)
            .join(library.to_string())
    }
}

/// Whether the library in `root` holds a document.
fn holds(root: &Path) -> bool {
    fs::read_dir(root.join("docs")).is_ok_and(|mut docs| docs.next().is_some())
}

/// How much its server has yet to take of it.
fn waiting(root: &Path) -> usize {
    fs::read_to_string(root.join(WAITS))
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or_default()
}

/// Whether its server has yet to hear of what was deleted from it.
fn owes(root: &Path) -> bool {
    present(fs::read(root.join(DELETING))).map_or(true, |deleted| {
        deleted.is_some_and(|all| !all.is_empty())
    })
}

/// The server the library in `root` is backed up to, or was, if any.
fn bonded(root: &Path) -> Option<Bond> {
    fs::read_to_string(root.join(BOND))
        .ok()
        .and_then(|text| Bond::read(&text))
}

/// `name`, or the first number after it that none of `others` is called by.
fn numbered(name: &str, others: &[Library]) -> String {
    iter::once(name.to_owned())
        .chain((2..).map(|n| format!("{name} {n}")))
        .find(|name| {
            others
                .iter()
                .all(|other| other.name != *name)
        })
        .unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    use stepanova_core::profile::Clock;
    use stepanova_core::profile::Size;
    use tempfile::tempdir;

    use crate::store::docs::Task;

    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn one_whose_server_moved_no_longer_says_when_it_was_synced() {
        let dir = tempdir().unwrap();
        let (libraries, other) = two(dir.path());
        let bond = |host: &str| Bond {
            address: Address::parse(host).unwrap(),
            token: Some("token".into()),
            pin: None,
        };
        libraries
            .bind(other, &bond("old.example"))
            .unwrap();
        let stood = Stood {
            synced: Some(Stamp(7000)),
            docs: 3,
            ..Stood::default()
        };
        libraries
            .stand(other, &stood)
            .unwrap();
        let unpaired = Bond {
            token: None,
            ..bond("old.example")
        };
        libraries
            .bind(other, &unpaired)
            .unwrap();
        assert_eq!(libraries.stood(other), stood, "it can be undone");
        libraries
            .bind(other, &bond("new.example"))
            .unwrap();
        let known = libraries.stood(other);
        assert_eq!((known.synced, known.docs), (None, 3));
    }

    #[test]
    fn one_is_changed_only_while_shut_and_tells_how_it_was_left() {
        let dir = tempdir().unwrap();
        let (libraries, other) = two(dir.path());
        let first = libraries.first;
        let call = |id| {
            libraries.change(id, |profile| {
                profile
                    .spaces
                    .seat(HOME, "Lab", HOME);
            })
        };
        assert!(call(first).is_err(), "Stepanova is inside it");
        call(other).unwrap();
        let stood = Stood {
            synced: Some(Stamp(7000)),
            version: "0.1.0".into(),
            vaulted: None,
            docs: 3,
            away: 1,
        };
        libraries
            .part(other, 2, &stood)
            .unwrap();
        call(other).unwrap();
        let kept = libraries.library(other, first);
        assert_eq!((&*kept.name, &*kept.given), ("Lab", "Lab"));
        assert_eq!((kept.stood, kept.waits), (stood, 2));
        let mut store = libraries
            .store(Some(other))
            .unwrap();
        store.resettled();
        assert!(store.settling(), "a version of it is due");
        fs::write(
            libraries
                .root(other)
                .join("FORMAT"),
            "0",
        )
        .unwrap();
        assert!(call(other).is_err(), "another build wrote it");
    }

    #[test]
    fn one_stepanova_at_a_time_holds_them() {
        let dir = tempdir().unwrap();
        let first = Libraries::open(dir.path()).unwrap();
        assert!(
            Libraries::open(dir.path()).is_err(),
            "it still runs"
        );
        let ending = thread::spawn(move || {
            thread::sleep(STEP * 3);
            drop(first);
        });
        assert!(Libraries::open(dir.path()).is_ok(), "waited for");
        ending.join().unwrap();
    }

    /// The libraries in `home`, the first and one more, each opened once.
    pub(crate) fn two(home: &Path) -> (Libraries, DeviceID) {
        let libraries = Libraries::open(home).unwrap();
        let other = DeviceID::new([7; 16]);
        let root = libraries.root(other);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("device"), other.bytes()).unwrap();
        Store::open(home).unwrap();
        Store::open(&root).unwrap();
        (libraries, other)
    }

    #[test]
    fn it_opens_in_the_library_last_inside_or_one_that_opens() {
        let dir = tempdir().unwrap();
        let (libraries, other) = two(dir.path());
        let first = libraries.first;
        let opens = |wanted| {
            libraries
                .store(wanted)
                .map(|store| store.device())
                .ok()
        };
        assert_eq!(opens(None), Some(first));
        assert_eq!(opens(Some(other)), Some(other));
        assert_eq!(opens(None), Some(first), "only asked for");
        let inside = dir.path().join(INSIDE);
        fs::write(&inside, other.to_string()).unwrap();
        assert_eq!(opens(None), Some(other));
        assert_eq!(opens(Some(first)), Some(first));
        let gone = DeviceID::new([8; 16]);
        assert_eq!(opens(Some(gone)), Some(other), "there is none");
        assert!(!libraries.root(gone).exists(), "nor is one made");
        let form = libraries
            .root(other)
            .join("FORMAT");
        fs::write(&form, "another's").unwrap();
        assert_eq!(opens(None), Some(first), "it is another's");
        let form = dir.path().join("FORMAT");
        let older = "stepanova-store 1 31 blake3\n";
        fs::write(&form, older).unwrap();
        assert_eq!(opens(None), None, "none is asked to come along");
        assert_eq!(fs::read_to_string(&form).unwrap(), older);
        assert_eq!(
            opens(Some(first)),
            Some(first),
            "but when asked for"
        );
    }

    #[test]
    fn the_libraries_are_listed_as_they_were_left() {
        let dir = tempdir().unwrap();
        let (libraries, other) = two(dir.path());
        let first = libraries.first;
        let names = |inside| -> Vec<(String, usize)> {
            libraries
                .list(inside)
                .into_iter()
                .map(|library| (library.name, library.waits))
                .collect()
        };
        let named = |name: &str, waits| (name.to_owned(), waits);
        assert_eq!(names(first), [named("Home", 0)], "no empty one");
        assert_eq!(names(other).len(), 1);
        [first, other]
            .iter()
            .for_each(|id| {
                let bond = libraries.root(*id).join(BOND);
                fs::write(bond, "https://home.example:7830\n\n\n").unwrap();
            });
        libraries
            .part(first, 3, &Stood::default())
            .unwrap();
        let second = "Home 2";
        assert_eq!(names(other), [named("Home", 3), named(second, 0)]);
        libraries.arrive(first).unwrap();
        assert_eq!(names(other), [named("Home", 0), named(second, 0)]);
        let unread = libraries.root(other).join(PROFILE);
        fs::write(unread, "of another build").unwrap();
        let second = "home.example";
        assert_eq!(names(other), [named("Home", 0), named(second, 0)]);
    }

    #[test]
    fn a_library_removed_is_gone_though_its_deleting_is_cut_short() {
        let dir = tempdir().unwrap();
        let (libraries, other) = two(dir.path());
        let first = libraries.first;
        let left = || listed(dir.path().join(OTHERS)).len();
        assert!(libraries.remove(first).is_err());
        libraries.arrive(other).unwrap();
        assert!(libraries.remove(other).is_err(), "it is inside");
        libraries.arrive(first).unwrap();
        libraries.remove(other).unwrap();
        assert_eq!(libraries.others().count(), 0);
        assert_eq!(left(), 1);
        drop(libraries);
        let libraries = Libraries::open(dir.path()).unwrap();
        assert_eq!(libraries.others().count(), 0);
        libraries.swept().unwrap();
        assert_eq!(left(), 0);
    }

    #[test]
    fn a_library_is_set_as_the_tablet_was_when_it_is_stepped_into() {
        let dir = tempdir().unwrap();
        let (libraries, other) = two(dir.path());
        let mut tablet = Profile::default();
        tablet.settings.clock = Clock::Half;
        tablet.settings.answers = Size::Large;
        let mut store = libraries.store(None).unwrap();
        store.task(Task::Profile(tablet.clone()));
        let dressed = |id| libraries.dressed(Profile::default(), id);
        let settings = dressed(other).settings;
        assert_eq!(settings.clock, Clock::Half, "the tablet's");
        assert_eq!(settings.answers, Size::Medium, "the library's");
        let first = libraries.first;
        assert_eq!(dressed(first), Profile::default(), "it stayed");
        libraries.arrive(other).unwrap();
        assert_eq!(dressed(other), Profile::default(), "it is there");
        let store = libraries.store(None).unwrap();
        assert_eq!(store.device(), other);
    }

    #[test]
    fn the_passcode_persists_and_is_never_taken_for_none() {
        let dir = tempdir().unwrap();
        let libraries = Libraries::open(dir.path()).unwrap();
        assert_eq!(libraries.passcode().unwrap(), None);
        libraries.guard(None).unwrap();
        let code = Some(Passcode::new("0417"));
        libraries.guard(code).unwrap();
        assert_eq!(libraries.passcode().unwrap(), code);
        let mode = |mode| {
            let mode = Permissions::from_mode(mode);
            fs::set_permissions(dir.path(), mode).unwrap();
        };
        mode(0o500);
        let refused = libraries.guard(None);
        mode(0o700);
        assert!(refused.is_err(), "it cannot be written");
        assert_eq!(libraries.passcode().unwrap(), code, "so it stays");
        fs::write(dir.path().join(PASSCODE), "junk").unwrap();
        assert!(libraries.passcode().is_err(), "damaged, not gone");
        libraries.guard(None).unwrap();
        assert_eq!(libraries.passcode().unwrap(), None);
    }
}
