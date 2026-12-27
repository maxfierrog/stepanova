//! # Pairing Module
//!
//! Pairing with a server by the code it printed, off the app's thread. Which
//! of the tablet's libraries a server backs up is decided by the certificate
//! it shows and by whether it holds anything, before the code is used, so
//! that what comes to nothing spends none. No library is ever backed up to a
//! server that holds another: a server with a library of its own has one made
//! for it on the tablet.

use anyhow::Result;
use stepanova_core::codec::open;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::Hash;
use stepanova_core::pairing::Secret;
use stepanova_core::pairing::proves;
use stepanova_core::profile::Profile;
use stepanova_core::version::Line;
use stepanova_core::wire::Address;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;

use crate::os::log::say;
use crate::os::net::Remote;
use crate::os::net::lost;
use crate::os::net::told;
use crate::store::backup::Bond;
use crate::store::history::Setup;
use crate::store::libraries::Libraries;
use crate::store::libraries::Library;
use crate::sync::UNKEPT;
use crate::sync::greet;
use crate::sync::versions;

/* CONSTANTS */

/// Why a device does not pair with a server that cannot show it knows the
/// code.
const IMPOSTOR: &str = "Wrong server for this code.";
/// Why one does not whose answer is to something else.
const UNEXPECTED: &str = "The server gave an unexpected answer.";

/* ENUMERATIONS */

/// What a person asks to have backed up by a server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Door {
    /// The library Stepanova is inside, though another server had it before.
    Moved,
    /// That one, or whichever goes with the server.
    This,
    /// One the tablet does not hold yet.
    New,
}

/// What pairing came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Paired {
    /// The library Stepanova is inside is backed up to the server the bond
    /// names, and the server knows this of how a tablet was set, if anything.
    Here(Bond, Option<Box<Profile>>),
    /// A library was made for the one the server holds, by the id the device
    /// has in it.
    Founded(DeviceID),
    /// Another library of the tablet's is the server's already: its name.
    There(String),
    /// No server took what was asked, and why: the code is still good.
    Unmet(String),
    /// The server holds nothing, and another had the library before.
    Bare,
}

/// Which library a server goes with: one there is, by its name; one to be
/// made; the one Stepanova is inside; or that one, if the person says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule<'a> {
    There(&'a str),
    Found,
    Here,
    Bare,
}

/* API STRUCTURES */

/// Pairing as a person asks for it: with the server at an address, by a code,
/// as typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) address: Address,
    pub(crate) code: String,
    pub(crate) door: Door,
}

/* IMPLEMENTATIONS */

impl Ask {
    /// Pairs as is asked, Stepanova being `inside` one of `libraries`: what
    /// that came to, or why it came to nothing, as a person reads it.
    pub(crate) fn put(
        &self,
        libraries: &Libraries,
        inside: DeviceID,
    ) -> Result<Paired, String> {
        let remote = Remote::new(&self.address);
        let hello = match greet(&remote, inside, None) {
            Err(e) if lost(&e) => return Ok(Paired::Unmet(told(&e))),
            hello => hello.map_err(|e| told(&e))?.0,
        };
        let key = remote.key().ok_or(IMPOSTOR)?;
        let list = libraries.list(inside);
        match self.rule(&list, (key, hello.bare)) {
            Rule::There(name) => Ok(Paired::There(name.to_owned())),
            Rule::Found => self.found(libraries, remote, key),
            Rule::Bare => Ok(Paired::Bare),
            Rule::Here => {
                let (bond, setup) = self.bound(remote, key, inside)?;
                let setup = setup.map(|setup| Box::new(setup.profile));
                Ok(Paired::Here(bond, setup))
            },
        }
    }
}

/* Utilities for Ask */

impl Ask {
    /// Which library goes with the server that shows certificate `key`, and
    /// holds nothing if it is `bare`: the one it had before, if that is among
    /// `libraries`; the one Stepanova is inside, if one of the two is empty;
    /// or else one of its own.
    fn rule<'a>(
        &self,
        libraries: &'a [Library],
        (key, bare): (Hash, bool),
    ) -> Rule<'a> {
        let ours = libraries
            .iter()
            .find(|library| library.inside);
        let known = ours
            .into_iter()
            .chain(libraries)
            .find(|library| library.knows(key, &self.address));
        match known {
            Some(ours) if ours.inside && self.door != Door::New => {
                return Rule::Here;
            },
            Some(library) => return Rule::There(&library.name),
            None if self.door == Door::New => return Rule::Found,
            None => {},
        }
        let had = ours.is_some_and(|ours| ours.bond.is_some());
        let blank = ours.is_none_or(|ours| ours.blank);
        match bare {
            _ if blank => Rule::Here,
            true if had && self.door == Door::This => Rule::Bare,
            true => Rule::Here,
            false => Rule::Found,
        }
    }

    /// Makes a library for the one the server at `remote` holds, which shows
    /// certificate `key`, set as a tablet of its was.
    fn found(
        &self,
        libraries: &Libraries,
        remote: Remote,
        key: Hash,
    ) -> Result<Paired, String> {
        let unkept = |e| {
            say!("libraries: {e:#}");
            UNKEPT.to_owned()
        };
        let draft = libraries.draft().map_err(unkept)?;
        let (bond, setup) = self.bound(remote, key, draft.device())?;
        draft
            .found(&bond, setup)
            .map(Paired::Founded)
            .map_err(unkept)
    }

    /// The bond of `device` with the server at `remote`, which shows
    /// certificate `key`, and how a tablet of its was set, if that can be
    /// told.
    fn bound(
        &self,
        remote: Remote,
        key: Hash,
        device: DeviceID,
    ) -> Result<(Bond, Option<Setup>), String> {
        let token = Some(granted(&remote, key, (device, &self.code))?);
        let remote = remote.carrying(token.clone());
        let setup = setup(&remote, device)
            .inspect_err(|e| say!("pair: no set-up: {e:#}"))
            .ok()
            .flatten();
        let bond = Bond {
            address: self.address.clone(),
            pin: Some(key),
            token,
        };
        Ok((bond, setup))
    }
}

/// The token the server at `remote` grants a device for a code, once it
/// proves that it knows the code too, under the very certificate `key` it
/// showed.
fn granted(
    remote: &Remote,
    key: Hash,
    (device, code): (DeviceID, &str),
) -> Result<String, String> {
    let secret = Secret::new(code, key);
    let proof = secret.asks(device);
    let answer = remote.answer(Request::Pair { device, proof })?;
    let Response::Grant { token, proof } = answer else {
        return Err(UNEXPECTED.to_owned());
    };
    match proves(proof, secret.grants(device, &token)) {
        false => Err(IMPOSTOR.to_owned()),
        true => Ok(token),
    }
}

/// How the tablet was set whose set-up moved last on the server at `remote`,
/// for `device`, which is new there. The jobs in it are off, or they would run
/// for both.
fn setup(remote: &Remote, device: DeviceID) -> Result<Option<Setup>> {
    let held = versions(remote, Line::Config(device), None)?;
    let Some((latest, head)) = held.into_iter().next() else {
        return Ok(None);
    };
    let objects = [remote.get(head.tree)?, remote.get(latest)?];
    let mut profile: Profile = open(&objects[0])?;
    profile
        .routines
        .iter_mut()
        .for_each(|routine| routine.on = None);
    Ok(Some(Setup {
        follows: Some((latest, objects)),
        profile,
    }))
}

#[cfg(test)]
mod test {
    use super::*;

    use std::fs;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::mpsc::Sender;
    use std::sync::mpsc::channel;

    use stepanova_core::pack::daily;
    use stepanova_core::routine::Routine;
    use stepanova_server::Service;
    use stepanova_server::pair::code;
    use tempfile::tempdir;

    use crate::store::docs::Form;
    use crate::store::docs::Task;
    use crate::store::libraries::Stood;
    use crate::sync::Command;
    use crate::sync::Mirror;
    use crate::sync::test::greeting;
    use crate::sync::test::held;
    use crate::sync::test::keeping;
    use crate::sync::test::listening;
    use crate::sync::test::passed;
    use crate::sync::test::written;

    const HOME: DeviceID = DeviceID::new([1; 16]);

    fn address(host: &str) -> Address {
        Address::parse(host).unwrap()
    }

    fn key(name: &str) -> Hash {
        Hash::of(name.as_bytes())
    }

    /// The library `named`, whose server `had` it, if one did: Stepanova is
    /// inside the one named home.
    fn library(named: &str, had: Option<&str>, blank: bool) -> Library {
        let bond = had.map(|name| Bond {
            address: address(name),
            pin: Some(key(name)),
            token: None,
        });
        Library {
            inside: named == "home",
            name: named.to_owned(),
            stood: Stood::default(),
            given: String::new(),
            form: Form::Ours,
            first: false,
            id: HOME,
            waits: 0,
            blank,
            bond,
        }
    }

    /// Which of `libraries` goes with the server `named`, asked for by `door`.
    fn goes<'a>(
        libraries: &'a [Library],
        door: Door,
        named: &str,
        bare: bool,
    ) -> Rule<'a> {
        let ask = Ask {
            address: address("typed.example"),
            code: String::new(),
            door,
        };
        ask.rule(libraries, (key(named), bare))
    }

    #[test]
    fn a_server_goes_with_the_library_it_had_or_one_of_its_own() {
        use Door::Moved;
        use Door::New;
        use Door::This;
        let there = Rule::There("trial");
        let trial = || library("trial", Some("trial"), false);
        let home = [library("home", Some("home"), false), trial()];
        let never = [library("home", None, false), trial()];
        let blank = [library("home", None, true), trial()];
        let left = [library("home", Some("home"), true), trial()];
        [
            (&home, This, "home", false, Rule::Here),
            (&home, This, "home", true, Rule::Here),
            (&home, This, "trial", false, there),
            (&home, This, "other", false, Rule::Found),
            (&home, This, "other", true, Rule::Bare),
            (&home, Moved, "other", true, Rule::Here),
            (&home, Moved, "other", false, Rule::Found),
            (&home, New, "home", false, Rule::There("home")),
            (&home, New, "trial", true, there),
            (&home, New, "other", true, Rule::Found),
            (&home, New, "other", false, Rule::Found),
            (&never, This, "other", true, Rule::Here),
            (&never, This, "other", false, Rule::Found),
            (&blank, This, "other", false, Rule::Here),
            (&blank, This, "trial", false, there),
            (&blank, New, "other", false, Rule::Found),
            (&left, This, "other", false, Rule::Here),
            (&left, This, "other", true, Rule::Here),
        ]
        .into_iter()
        .enumerate()
        .for_each(|(n, (libraries, door, named, bare, rule))| {
            assert_eq!(goes(libraries, door, named, bare), rule, "{n}");
        });
    }

    #[test]
    fn a_server_never_pinned_is_known_by_its_address() {
        let goes = |had: &str| {
            let mut home = library("home", Some(had), false);
            home.bond.as_mut().unwrap().pin = None;
            goes(&[home], Door::This, "any", false) == Rule::Here
        };
        assert!(goes("typed.example"));
        assert!(!goes("other.example"));
    }

    /// A server on the folder `dir` that answers only the devices paired with
    /// it, its address, and pairing with it by `door`, by a new code.
    fn asking(dir: &Path, door: Door) -> (Arc<Service>, Ask) {
        let (service, address) = listening(Service::open(dir).unwrap());
        let code = code(dir).unwrap();
        let ask = Ask {
            address,
            code,
            door,
        };
        (service, ask)
    }

    /// Waits until all that `tasks` was told is done.
    fn flushed(tasks: &Sender<Task>) {
        let (done, heard) = channel();
        tasks
            .send(Task::Flush(done))
            .unwrap();
        heard.recv().unwrap();
    }

    /// Has the library `device`, whose store hears `tasks`, backed up to the
    /// server `bond` names.
    fn sent(bond: &Bond, tasks: &Sender<Task>, device: DeviceID) {
        let remote = Remote::new(&bond.address).carrying(bond.token.clone());
        let (reports, _) = channel();
        let mirror = Mirror::new(remote, tasks.clone(), reports, device);
        passed(&mirror, Command::Sync).unwrap();
    }

    #[test]
    fn a_server_with_a_library_has_one_of_its_own_on_the_tablet() {
        let dir = tempdir().unwrap();
        let home = dir.path().join("tablet");
        let libraries = Libraries::open(&home).unwrap();
        let (_keeper, tasks, first) = keeping(libraries.store(None).unwrap());
        let mut profile = Profile {
            routines: vec![Routine {
                on: Some(first),
                ..daily()
            }],
            ..Profile::default()
        };
        let (service, ask) = asking(&dir.path().join("one"), Door::This);
        let paired = ask.put(&libraries, first).unwrap();
        let Paired::Here(bond, None) = paired else {
            panic!("an empty one goes with it: {paired:?}");
        };
        assert_eq!(bond.pin, Some(service.key()), "the server's own");
        let (doc, _) = written(&tasks, "Kept", b"%PDF-1.4".to_vec());
        tasks
            .send(Task::Profile(profile.clone()))
            .unwrap();
        tasks.send(Task::Snapshot).unwrap();
        tasks
            .send(Task::Pair(bond.clone()))
            .unwrap();
        sent(&bond, &tasks, first);
        assert!(held(&service, doc).is_some(), "backed up");
        let other = dir.path().join("two");
        let (_far, there) = asking(&other, Door::This);
        let tablet = dir.path().join("another");
        let elsewhere = Libraries::open(&tablet).unwrap();
        let store = elsewhere.store(None).unwrap();
        let (_other, notes, second) = keeping(store);
        written(&notes, "Other", b"%PDF-1.5".to_vec());
        let paired = there
            .put(&elsewhere, second)
            .unwrap();
        assert!(
            matches!(paired, Paired::Here(_, None)),
            "it is empty"
        );
        let again = Ask {
            code: code(&dir.path().join("one")).unwrap(),
            ..ask
        };
        let paired = again
            .put(&elsewhere, second)
            .unwrap();
        let Paired::Founded(made) = paired else {
            panic!("neither is empty: {paired:?}");
        };
        let store = elsewhere
            .store(Some(made))
            .unwrap();
        assert_eq!(store.device(), made);
        assert_eq!(store.bond().unwrap().unwrap().pin, bond.pin);
        profile.routines[0].on = None;
        profile.spaces.home = again.address.shown();
        assert_eq!(store.profile().unwrap(), profile, "jobs off");
        assert!(store.catalog().is_empty(), "nothing merges");
    }

    #[test]
    fn a_server_that_does_not_know_the_code_is_never_paired_with() {
        let dir = tempdir().unwrap();
        let home = dir.path().join("server");
        let (_service, ask) = asking(&home, Door::This);
        let device = DeviceID::new([4; 16]);
        let remote = Remote::new(&ask.address);
        greet(&remote, device, None).unwrap();
        let elsewhere = key("the certificate of a machine between");
        let held = Err("Wrong or expired code.".to_owned());
        let relayed = granted(&remote, elsewhere, (device, &ask.code));
        assert_eq!(relayed, held);
        let own = remote.key().unwrap();
        let wrong = granted(&remote, own, (device, "AAAAAAAA"));
        assert_eq!(wrong, held);
        let granting = greeting(vec![Response::Grant {
            token: "token".into(),
            proof: elsewhere,
        }]);
        let key = Arc::new(Mutex::new(Some(elsewhere)));
        let remote = Remote::keyed(&granting, key);
        greet(&remote, device, None).unwrap();
        let paired = granted(&remote, elsewhere, (device, &ask.code));
        assert_eq!(paired, Err(IMPOSTOR.to_owned()));
    }

    #[test]
    fn what_comes_to_nothing_spends_no_code_and_leaves_no_library() {
        let dir = tempdir().unwrap();
        let home = dir.path().join("tablet");
        let libraries = Libraries::open(&home).unwrap();
        let (_keeper, tasks, first) = keeping(libraries.store(None).unwrap());
        written(&tasks, "Kept", b"%PDF-1.4".to_vec());
        let bond = Bond {
            address: address("gone.example"),
            token: Some("token".into()),
            pin: Some(key("gone")),
        };
        tasks
            .send(Task::Pair(bond))
            .unwrap();
        tasks.send(Task::Unpair).unwrap();
        flushed(&tasks);
        let (_service, ask) = asking(&dir.path().join("one"), Door::This);
        assert_eq!(ask.put(&libraries, first), Ok(Paired::Bare));
        let wrong = Ask {
            code: "AAAAAAAA".into(),
            door: Door::New,
            ..ask.clone()
        };
        assert!(
            wrong
                .put(&libraries, first)
                .is_err()
        );
        let nowhere = Ask {
            address: address("127.0.0.1:1"),
            ..ask.clone()
        };
        let paired = nowhere.put(&libraries, first);
        assert!(
            matches!(paired, Ok(Paired::Unmet(_))),
            "{paired:?}"
        );
        let others = home.join("libraries");
        let left = || {
            fs::read_dir(&others)
                .unwrap()
                .count()
        };
        assert_eq!(left(), 1, "what was begun");
        drop(libraries);
        let libraries = Libraries::open(&home).unwrap();
        assert_eq!(left(), 0, "goes at the next start");
        let door = Door::Moved;
        let paired = Ask { door, ..ask }.put(&libraries, first);
        assert!(
            matches!(paired, Ok(Paired::Here(..))),
            "{paired:?}"
        );
    }
}
