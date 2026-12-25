//! # Folder Module
//!
//! What a server keeps in its folder: what each thing there is called, and
//! how the vault keeps it. What is not listed here is lost with the server,
//! so a test looks for that, and the vault says what else is there.

use std::fs;
use std::io;
use std::path::Path;

/* CONSTANTS */

/// The certificate the devices trust.
pub(crate) const CERTIFICATE: &str = "tls.der";
/// The tables.
pub(crate) const TABLES: &str = "server.db";
/// Every object.
pub(crate) const OBJECTS: &str = "objects";
/// The certificate's private key.
pub(crate) const SECRET: &str = "tls.key";
/// The folders of the agent's sessions.
pub(crate) const AGENT: &str = "agent";
/// What the vault is known by.
pub(crate) const VAULT: &str = "vault";
/// The copy of the program that is run apart.
pub(crate) const APART: &str = "apart";
/// What the one server running holds.
pub(crate) const LOCK: &str = "LOCK";
/// The identity devices know the server by.
pub(crate) const ID: &str = "id";

/// What of it says who the server is: another library's has its own.
pub(crate) const OWN: [&str; 3] = [CERTIFICATE, SECRET, ID];

/// All of it, and how the vault keeps each: what it copies, in this order.
pub(crate) const LISTED: [(&str, Keep); 9] = [
    (TABLES, Keep::Moment),
    (OBJECTS, Keep::Whole),
    (SECRET, Keep::Whole),
    (CERTIFICATE, Keep::Whole),
    (ID, Keep::Whole),
    (AGENT, Keep::Alone),
    (VAULT, Keep::Never),
    (APART, Keep::Never),
    (LOCK, Keep::Never),
];

/* ENUMERATIONS */

/// How the vault keeps something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keep {
    /// With the library, as it was at one moment, as the server writes to it
    /// all the time.
    Moment,
    /// With the library, as it is.
    Whole,
    /// By itself, as much of it as can be read.
    Alone,
    /// Not at all: a server elsewhere makes its own.
    Never,
}

/* IMPLEMENTATIONS */

/// What the vault keeps so.
pub(crate) fn kept(keep: Keep) -> impl Iterator<Item = &'static str> {
    LISTED
        .into_iter()
        .filter(move |(_, how)| *how == keep)
        .map(|(name, _)| name)
}

/// What is in `dir` that is not listed, nor made beside what is, as its
/// journal and what is yet to replace it are.
pub(crate) fn strays(dir: &Path) -> io::Result<Vec<String>> {
    let listed = |name: &String| {
        LISTED.iter().any(|(held, _)| {
            name.strip_prefix(held)
                .is_some_and(|rest| {
                    rest.is_empty() || rest.starts_with(['-', '.'])
                })
        })
    };
    let there = fs::read_dir(dir)?
        .map(|entry| Ok(entry?.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    Ok(there
        .into_iter()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !listed(name))
        .collect())
}

#[cfg(test)]
mod test {
    use super::*;

    use tempfile::tempdir;

    use crate::Service;
    use crate::apart::copied;
    use crate::harness::test::seated;
    use crate::vault::Vault;

    #[test]
    fn a_server_keeps_nothing_that_is_not_listed() {
        let dir = tempdir().unwrap();
        let dir = dir.path();
        let service = Service::open(dir).unwrap();
        let _seated = seated(dir);
        let place = dir.with_extension("vault");
        drop(Vault::open(dir, &place.to_string_lossy(), None));
        let _ = fs::remove_dir_all(place);
        copied(dir).unwrap();
        assert_eq!(strays(dir).unwrap(), [""; 0]);
        LISTED
            .iter()
            .for_each(|(name, _)| {
                assert!(dir.join(name).exists(), "{name}");
            });
        fs::write(dir.join("books.db"), "").unwrap();
        assert_eq!(strays(dir).unwrap(), ["books.db"]);
        drop(service);
    }
}
