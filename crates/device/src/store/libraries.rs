//! # Libraries Module
//!
//! The libraries the tablet holds, each a store in a folder of its own, and
//! what is the tablet's rather than any one library's: the lock, which lets
//! one Stepanova at a time work on them, and the passcode. The first library
//! is the folder that holds all of this.

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use stepanova_core::objects::replace;

use std::fs;
use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use crate::store::docs::Store;
use crate::store::passcode::Passcode;

/* CONSTANTS */

/// The file holding the passcode.
const PASSCODE: &str = "passcode";
/// The file locked while a Stepanova works on any of the libraries.
const LOCK: &str = "LOCK";
/// How often the lock is tried for, and how long is waited in between.
const TRIES: u32 = 20;
const STEP: Duration = Duration::from_millis(50);

/* API STRUCTURES */

/// The libraries in the folder `home`, no other Stepanova's for as long as
/// this is held.
pub(crate) struct Libraries {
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
        Ok(Self {
            home: home.to_path_buf(),
            _lock: lock,
        })
    }

    /// The store of the library they open in.
    pub(crate) fn store(&self) -> Result<Store> {
        Store::open(&self.home)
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
