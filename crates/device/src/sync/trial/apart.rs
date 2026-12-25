//! One tablet with several libraries, and several servers, paired with one
//! another in any order, by any door: whatever is asked for, what one library
//! or server holds never comes together with what another does, and nothing
//! written is lost.

use super::*;

use stepanova_core::hash::DeviceID;
use stepanova_server::pair::code;

use crate::os::net::Remote;
use crate::pair::Ask;
use crate::pair::Door;
use crate::pair::Paired;
use crate::store::libraries::Libraries;
use crate::sync::test::fed;
use crate::sync::test::keeping;
use crate::sync::test::listening;
use crate::sync::test::passed;

/* STRUCTURES */

/// A server that answers only those paired with it, and its folder.
struct Host {
    service: Arc<Service>,
    address: Address,
    root: PathBuf,
}

/// The library Stepanova is inside: the line to its store, the id the device
/// has in it, and the store's thread, which ends once the line is let go of.
struct Inside {
    tasks: Sender<Task>,
    id: DeviceID,
    _keeper: Keeper,
}

/// The tablet in the folder `home`, the servers, which documents written
/// belong together, those deleted, which a server left behind may still hold,
/// and what was done, to tell by if anything fails.
struct Travels {
    kin: BTreeMap<DocID, usize>,
    deleted: BTreeSet<DocID>,
    inside: Option<Inside>,
    libraries: Libraries,
    done: Vec<String>,
    hosts: Vec<Host>,
    home: PathBuf,
    _dir: TempDir,
    dice: Dice,
}

/* IMPLEMENTATIONS */

impl Host {
    /// A server in `root`, with nothing.
    fn new(root: PathBuf) -> Self {
        let (service, address) = listening(Service::open(&root).unwrap());
        Self {
            service,
            address,
            root,
        }
    }

    /// The documents it holds.
    fn docs(&self) -> BTreeSet<DocID> {
        latest(fed(&self.service))
            .into_iter()
            .filter(|(_, latest)| !latest.deleted && latest.head.is_some())
            .map(|(doc, _)| doc)
            .collect()
    }

    /// Has another tablet, with its files in `home`, write `title` and send
    /// it here: the document.
    fn visited(&self, home: &Path, title: &str) -> DocID {
        let libraries = Libraries::open(home).unwrap();
        let store = libraries.store(None).unwrap();
        let (_keeper, tasks, id) = keeping(store);
        let there = Inside { tasks, id, _keeper };
        let ask = Ask {
            address: self.address.clone(),
            code: code(&self.root).unwrap(),
            door: Door::This,
        };
        let Ok(Paired::Here(bond, _)) = ask.put(&libraries, id) else {
            panic!("it is empty, and so is the tablet");
        };
        let (doc, _) = written(&there.tasks, title, title.into());
        there
            .tasks
            .send(Task::Pair(bond))
            .unwrap();
        there.sync();
        doc
    }
}

impl Inside {
    /// Inside the library `wanted` of `libraries`, or the last.
    fn new(libraries: &Libraries, wanted: Option<DeviceID>) -> Self {
        let store = libraries.store(wanted).unwrap();
        let (_keeper, tasks, id) = keeping(store);
        assert!(wanted.is_none_or(|wanted| wanted == id));
        libraries.arrive(id).unwrap();
        Self { tasks, id, _keeper }
    }

    /// Sends the server of the library what it lacks, and takes what is new
    /// there, if it is paired with one.
    fn sync(&self) {
        let bond = made(&self.tasks, |store| store.bond()).unwrap();
        let Some(bond) = bond.filter(|bond| bond.token.is_some()) else {
            return;
        };
        let remote = Remote::new(&bond.address).carrying(bond.token);
        let (reports, _heard) = channel();
        let mirror = Mirror::new(remote, self.tasks.clone(), reports, self.id);
        passed(&mirror, Command::Sync).unwrap();
    }
}

impl Travels {
    /// A tablet with nothing and three servers, of which the last already has
    /// another tablet's note, all rolled by `seed`.
    fn new(seed: u64) -> Self {
        let dir = tempdir().unwrap();
        let home = dir.path().join("tablet");
        let hosts: Vec<Host> = (0..3)
            .map(|n| Host::new(dir.path().join(n.to_string())))
            .collect();
        let theirs = hosts[2].visited(&dir.path().join("other"), "Theirs");
        let libraries = Libraries::open(&home).unwrap();
        Self {
            inside: Some(Inside::new(&libraries, None)),
            kin: BTreeMap::from([(theirs, 0)]),
            done: vec![format!("seed {seed}")],
            deleted: BTreeSet::new(),
            dice: Dice::new(seed),
            _dir: dir,
            libraries,
            hosts,
            home,
        }
    }

    /// One thing a person, or a power cut, may do.
    fn turn(&mut self) {
        match self.dice.roll(12) {
            0..3 => self.write(),
            3..6 => self.pair(),
            6..8 => self.sync(),
            8 => self.delete(),
            9 => self.unpair(),
            10 => self.remove(),
            _ => self.step(),
        }
        self.check();
    }
}

/* Utilities for Travels */

impl Travels {
    fn note(&mut self, what: String) {
        let id = self.here().id;
        self.done
            .push(format!("in {id}: {what}"));
    }

    fn here(&self) -> &Inside {
        self.inside.as_ref().unwrap()
    }

    /// The ids of the libraries.
    fn ids(&self) -> Vec<DeviceID> {
        self.libraries
            .list(self.here().id)
            .into_iter()
            .map(|library| library.id)
            .collect()
    }

    /// The documents of the library `id`, once all asked for is done.
    fn docs(&self, id: DeviceID) -> BTreeSet<DocID> {
        ask(&self.here().tasks, Task::Footprint).unwrap();
        let own = self
            .home
            .join("libraries")
            .join(id.to_string());
        let root = [own, self.home.clone()]
            .into_iter()
            .find(|root| root.is_dir())
            .unwrap();
        fs::read_dir(root.join("docs"))
            .into_iter()
            .flatten()
            .map(|folder| folder.unwrap().file_name())
            .map(|name| DocID::parse(name.to_str().unwrap()).unwrap())
            .collect()
    }

    /// Writes a note where Stepanova is: kin to what is there, or on the
    /// server that library is of.
    fn write(&mut self) {
        let here = self.here();
        let bond = made(&here.tasks, |store| store.bond()).unwrap();
        let there = self
            .hosts
            .iter()
            .filter(|host| {
                bond.as_ref()
                    .is_some_and(|bond| bond.address == host.address)
            })
            .flat_map(Host::docs);
        let kin = self
            .docs(here.id)
            .into_iter()
            .chain(there)
            .next()
            .map_or(self.done.len(), |doc| self.kin[&doc]);
        let title = format!("Note {}", self.done.len());
        let (doc, _) = written(&here.tasks, &title, title.clone().into());
        self.kin.insert(doc, kin);
        self.note(format!("writes {doc}, of {kin}"));
    }

    fn delete(&mut self) {
        let docs: Vec<DocID> = self
            .docs(self.here().id)
            .into_iter()
            .collect();
        let Some(doc) = self.dice.pick(&docs) else {
            return;
        };
        self.here()
            .tasks
            .send(Task::Delete { doc })
            .unwrap();
        self.deleted.insert(doc);
        self.note(format!("deletes {doc}"));
        self.here().sync();
    }

    /// Pairs with one of the servers by a door, with a code that holds or
    /// one that does not, and steps into what was founded, or not yet.
    fn pair(&mut self) {
        let n = self.dice.roll(self.hosts.len());
        let doors = [Door::This, Door::New, Door::Moved];
        let door = self.dice.pick(&doors).unwrap();
        let host = &self.hosts[n];
        let code = match self.dice.roll(6) {
            0 => "AAAAAAAA".to_owned(),
            _ => code(&host.root).unwrap(),
        };
        let ask = Ask {
            address: host.address.clone(),
            code,
            door,
        };
        let paired = ask.put(&self.libraries, self.here().id);
        self.note(format!("pairs with {n} by {door:?}: {paired:?}"));
        match paired {
            Ok(Paired::Founded(id)) if self.dice.roll(3) > 0 => self.enter(id),
            Ok(Paired::Here(bond, _)) => self
                .here()
                .tasks
                .send(Task::Pair(bond))
                .unwrap(),
            _ => {},
        }
    }

    fn unpair(&mut self) {
        self.here()
            .tasks
            .send(Task::Unpair)
            .unwrap();
        self.note("unpairs".into());
    }

    fn sync(&mut self) {
        self.here().sync();
        self.note("syncs".into());
    }

    /// Steps into any library, or starts again in the one it is in.
    fn step(&mut self) {
        let ids = self.ids();
        let id = self.dice.pick(&ids).unwrap();
        self.enter(id);
    }

    fn enter(&mut self, id: DeviceID) {
        self.inside = None;
        self.inside = Some(Inside::new(&self.libraries, Some(id)));
        self.note("steps in".into());
    }

    /// Removes a library whose server has all of it, if it may go.
    fn remove(&mut self) {
        let ids = self.ids();
        let id = self.dice.pick(&ids).unwrap();
        let docs = self.docs(id);
        let kept = self
            .hosts
            .iter()
            .any(|host| docs.is_subset(&host.docs()));
        if kept && self.libraries.remove(id).is_ok() {
            self.note(format!("removes {id}"));
        }
        self.libraries.swept().unwrap();
    }

    /// What each of the libraries and servers holds is kin, no two libraries
    /// are of one server, and every note is somewhere.
    fn check(&self) {
        let held: Vec<BTreeSet<DocID>> = self
            .ids()
            .into_iter()
            .map(|id| self.docs(id))
            .chain(self.hosts.iter().map(Host::docs))
            .collect();
        let kin = |docs: &BTreeSet<DocID>| {
            let kin: BTreeSet<usize> = docs
                .iter()
                .filter_map(|doc| self.kin.get(doc).copied())
                .collect();
            kin.len() < 2
        };
        assert!(
            held.iter().all(kin),
            "came together: {:#?}",
            self.done
        );
        let there: BTreeSet<DocID> = held
            .into_iter()
            .flatten()
            .collect();
        let lost = self
            .kin
            .keys()
            .find(|doc| !there.contains(doc) && !self.deleted.contains(doc));
        assert_eq!(lost, None, "{:#?}", self.done);
        let list = self.libraries.list(self.here().id);
        let pins: Vec<Hash> = list
            .iter()
            .filter_map(|library| library.bond.as_ref()?.pin)
            .collect();
        let apart: BTreeSet<Hash> = pins.iter().copied().collect();
        assert_eq!(apart.len(), pins.len(), "{:#?}", self.done);
    }

    /// Every library that has a server holds what that does, once both have
    /// told each other.
    fn agrees(&mut self) {
        self.ids()
            .into_iter()
            .for_each(|id| {
                self.enter(id);
                self.here().sync();
                self.check();
                let bond = made(&self.here().tasks, |store| store.bond());
                let bond = bond
                    .flatten()
                    .filter(|bond| bond.token.is_some());
                let host = bond.and_then(|bond| {
                    self.hosts
                        .iter()
                        .find(|host| host.address == bond.address)
                });
                if let Some(host) = host {
                    assert_eq!(self.docs(id), host.docs(), "{:#?}", self.done);
                }
            });
    }
}

/// Has a tablet travel between servers as `seed` rolls it.
fn travelled(seed: u64) {
    let mut travels = Travels::new(seed);
    (0..40).for_each(|_| travels.turn());
    travels.agrees();
}

#[test]
fn whatever_is_paired_with_no_two_libraries_come_together() {
    (1..=4).for_each(travelled);
}

#[test]
#[ignore = "takes minutes: run it after changing how servers are paired with"]
fn whatever_is_paired_with_many_times_no_two_libraries_come_together() {
    seeds().for_each(travelled);
}
