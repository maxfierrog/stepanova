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
use stepanova_core::objects::identity;
use stepanova_core::objects::replace;

use std::fs;
use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use crate::os::log::say;
use crate::store::docs::Form;
use crate::store::docs::Store;
use crate::store::docs::formed;
use crate::store::passcode::Passcode;

/* CONSTANTS */

/// The file holding the passcode.
const PASSCODE: &str = "passcode";
/// The folder of the libraries after the first.
const OTHERS: &str = "libraries";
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
/// this is held.
pub(crate) struct Libraries {
    first: DeviceID,
    home: PathBuf,
    _lock: File,
}

/* IMPLEMENTATIONS */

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
        Ok(Self {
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

#[cfg(test)]
mod test {
    use super::*;

    use tempfile::tempdir;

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
    fn two(home: &Path) -> (Libraries, DeviceID) {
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
