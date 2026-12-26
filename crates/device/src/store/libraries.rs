//! # Libraries Module
//!
//! The libraries the tablet holds, each a store in a folder of its own, and
//! what is the tablet's rather than any one library's: the lock, which lets
//! one Stepanova at a time work on them, and the passcode. The first library
//! is the folder that holds all of this; each of the others is one of
//! `libraries` in it, by the id the device has in it. A running Stepanova is
//! inside one of them, and `inside` names the one it was last in.

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::Hash;
use stepanova_core::objects::identity;
use stepanova_core::objects::replace;
use stepanova_core::profile::Profile;
use stepanova_core::wire::Address;

use std::fs;
use std::fs::File;
use std::io::ErrorKind;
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
/// The file of a library with how much its server had yet to take as it was
/// left, if anything.
const WAITS: &str = "waits";
/// What a library is called whose server has no name either.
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

/// A library, as its folder tells without its store being opened: the id the
/// device has in it, its name, its server's address, if it has one, how much
/// that had yet to take as it was left, and which build wrote it last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Library {
    pub(crate) address: Option<Address>,
    pub(crate) name: String,
    pub(crate) waits: usize,
    pub(crate) id: DeviceID,
    pub(crate) form: Form,
}

/// How a library stands with servers: the id the device has in it, the one
/// it is backed up to, or was, and whether it holds nothing, nor has anything
/// deleted from it to tell of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stand {
    pub(crate) bond: Option<Bond>,
    pub(crate) blank: bool,
    pub(crate) id: DeviceID,
}

/// A library being made, one of none until it is [`Draft::found`].
pub(crate) struct Draft<'a> {
    libraries: &'a Libraries,
    _alone: MutexGuard<'a, ()>,
    store: Store,
}

/* IMPLEMENTATIONS */

impl Stand {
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

impl Draft<'_> {
    /// The id the device has in it.
    pub(crate) fn device(&self) -> DeviceID {
        self.store.device()
    }

    /// Has it be a library from now on, backed up to the server `bond` names,
    /// and set as `setup` says, if it says anything. Returns its id.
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
        store.bind(bond)?;
        setup.map_or(Ok(()), |setup| store.begin(setup))?;
        drop(store);
        let others = libraries.home.join(OTHERS);
        fs::rename(others.join(DRAFT), libraries.root(id))?;
        File::open(others)?.sync_all()?;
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
        cleared(&home.join(OTHERS).join(DRAFT))?;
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
            .map(|id| self.library(id))
            .collect();
        others.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
        Some(self.first)
            .filter(there)
            .map(|id| self.library(id))
            .into_iter()
            .chain(others)
            .fold(Vec::new(), |mut named, library| {
                let name = numbered(&library.name, &named);
                named.push(Library { name, ..library });
                named
            })
    }

    /// What the library `id` is called where Stepanova is `inside`.
    pub(crate) fn name(&self, id: DeviceID, inside: DeviceID) -> String {
        self.list(inside)
            .into_iter()
            .find(|library| library.id == id)
            .map_or(NAMELESS.into(), |library| library.name)
    }

    /// How each library there is stands with servers.
    pub(crate) fn stands(&self) -> Vec<Stand> {
        iter::once(self.first)
            .chain(self.others())
            .map(|id| {
                let root = self.root(id);
                Stand {
                    blank: !holds(&root) && !owes(&root),
                    bond: bonded(&root),
                    id,
                }
            })
            .collect()
    }

    /// A library to be, empty and set as none is yet, in place of any that
    /// came to nothing: once no other is being made.
    pub(crate) fn draft(&self) -> Result<Draft<'_>> {
        let alone = self
            .drafts
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let root = self.home.join(OTHERS).join(DRAFT);
        cleared(&root)?;
        fs::create_dir_all(&root)?;
        Ok(Draft {
            store: Store::open(&root)?,
            libraries: self,
            _alone: alone,
        })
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

    /// Records that the server of the library `id` has yet to take so much of
    /// it, as it `waits` when Stepanova leaves it.
    pub(crate) fn part(&self, id: DeviceID, waits: usize) -> Result<()> {
        let path = self.root(id).join(WAITS);
        Ok(replace(&path, waits.to_string().as_bytes())?)
    }

    /// The passcode the tablet asks for, if one is set. A file that cannot
    /// be read, or is none, fails: it is never taken for no passcode.
    pub(crate) fn passcode(&self) -> Result<Option<Passcode>> {
        let path = self.home.join(PASSCODE);
        match fs::read_to_string(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => bail!("{} cannot be read: {e}", path.display()),
            Ok(text) => Passcode::read(&text)
                .map(Some)
                .with_context(|| format!("{} is damaged", path.display())),
        }
    }

    /// Has the tablet ask for `code` from now on, or for none, durably.
    pub(crate) fn guard(&self, code: Option<Passcode>) -> Result<()> {
        let path = self.home.join(PASSCODE);
        if let Some(code) = code {
            return Ok(replace(&path, code.text().as_bytes())?);
        }
        match fs::remove_file(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            gone => Ok(gone.and_then(|()| File::open(&self.home)?.sync_all())?),
        }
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

    /// The library `id`, as its folder has it.
    fn library(&self, id: DeviceID) -> Library {
        let root = self.root(id);
        let address = bonded(&root).map(|bond| bond.address);
        let host = address
            .as_ref()
            .map(|address| address.host.clone());
        Library {
            waits: fs::read_to_string(root.join(WAITS))
                .ok()
                .and_then(|text| text.trim().parse().ok())
                .unwrap_or_default(),
            form: formed(&root).unwrap_or(Form::Other),
            name: host.unwrap_or(NAMELESS.into()),
            address,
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

/// Removes the folder at `path`, if there is one.
fn cleared(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        gone => Ok(gone?),
    }
}

/// Whether the library in `root` holds a document.
fn holds(root: &Path) -> bool {
    fs::read_dir(root.join("docs")).is_ok_and(|mut docs| docs.next().is_some())
}

/// Whether its server has yet to hear of what was deleted from it.
fn owes(root: &Path) -> bool {
    fs::read(root.join(DELETING)).map_or_else(
        |e| e.kind() != ErrorKind::NotFound,
        |deleted| !deleted.is_empty(),
    )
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
        assert_eq!(
            names(first),
            [named("Library", 0)],
            "no empty one"
        );
        assert_eq!(names(other).len(), 1);
        [first, other]
            .iter()
            .for_each(|id| {
                let bond = libraries.root(*id).join(BOND);
                fs::write(bond, "https://home.example:7830\n\n\n").unwrap();
            });
        libraries.part(first, 3).unwrap();
        let (home, second) = ("home.example", "home.example 2");
        assert_eq!(names(other), [named(home, 3), named(second, 0)]);
        libraries.arrive(first).unwrap();
        assert_eq!(names(other), [named(home, 0), named(second, 0)]);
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
