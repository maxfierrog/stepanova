//! # Trial Module
//!
//! Machines that take turns at one library, by a vault: one begins it, each
//! of the others starts from the vault or goes on where it was, any may stop,
//! lose power or lose its disk, the place may not be there for a while, and
//! may be written another way. Whatever happens, one server alone keeps the
//! library, that one is never sent away, and who takes over has all that was
//! told to be in the vault.

use std::collections::BTreeSet;
use std::env;

use proptest::collection::vec;
use proptest::prelude::*;

use stepanova_core::hash::Hash;

use super::test::Trial;
use super::test::ready;
use super::*;

/* CONSTANTS */

/// The folder each machine keeps the library in.
const FOLDERS: [&str; 3] = ["one", "two", "three"];

/* ENUMERATIONS */

/// What may happen to a machine, or to the vault's place.
#[derive(Clone, Copy, Debug)]
enum Deed {
    /// A server starts, told of the place with a slash after it or without.
    Start(usize, bool),
    /// It ends, or its machine loses power.
    Stop(usize, bool),
    /// A device pairs with it.
    Pair(usize),
    /// It looks at the vault, some time having gone by.
    Look(usize, Duration),
    /// Its machine is lost, with all it had.
    Lose(usize),
    /// The place is no longer there, or is again.
    Unplug,
}

/* STRUCTURES */

/// The machines, and what is known of them: which keeps the library, the
/// devices the vault is to know of, and how many ever paired.
struct World {
    servers: [Option<(Arc<Service>, Vault)>; 3],
    keeper: Option<usize>,
    safe: BTreeSet<DeviceID>,
    paired: u8,
    trial: Trial,
    key: Option<String>,
}

/* IMPLEMENTATIONS */

impl World {
    fn new() -> Self {
        Self {
            servers: [None, None, None],
            safe: BTreeSet::new(),
            trial: Trial::new(),
            keeper: None,
            key: None,
            paired: 0,
        }
    }

    fn does(&mut self, deed: Deed) {
        match deed {
            Deed::Start(n, slash) => self.start(n, slash),
            Deed::Stop(n, sudden) => self.stop(n, sudden),
            Deed::Look(n, after) => self.look(n, after),
            Deed::Pair(n) => self.pair(n),
            Deed::Lose(n) => {
                self.servers[n] = None;
                let _ = fs::remove_dir_all(self.trial.at(FOLDERS[n]));
            },
            Deed::Unplug => {
                let [from, to] = match self.there() {
                    true => ["place", "away"],
                    false => ["away", "place"],
                };
                let _ = fs::rename(self.trial.at(from), self.trial.at(to));
            },
        }
    }

    /// Whether the vault's place is.
    fn there(&self) -> bool {
        self.trial.at("place").exists()
    }

    /// Whether machine `n` has no library.
    fn fresh(&self, n: usize) -> bool {
        !self
            .trial
            .at(FOLDERS[n])
            .join(TABLES)
            .exists()
    }

    /// Starts the server of machine `n`: it starts if the library is its own
    /// to keep, or, having none, if the vault is there to start from.
    fn start(&mut self, n: usize, slash: bool) {
        let (fresh, there) = (self.fresh(n), self.there());
        let begins = self.keeper.is_none();
        let copied = there && !self.safe.is_empty();
        let may = match fresh {
            true => begins || copied,
            false => there || self.keeper == Some(n),
        };
        if self.servers[n].is_some() || !may {
            return;
        }
        let dir = self.trial.at(FOLDERS[n]);
        let place = self.trial.at("place");
        let place = match slash && (there || begins) {
            true => format!("{}/", place.display()),
            false => place.display().to_string(),
        };
        let key = self.key.clone().filter(|_| fresh);
        let opened = Vault::open(&dir, &place, key);
        if !fresh && self.keeper != Some(n) {
            let why = opened.err().map(|e| e.to_string());
            assert_eq!(why.as_deref(), Some(TAKEN), "sent away");
            return;
        }
        let vault = opened.unwrap();
        let service = Arc::new(Service::open(&dir).unwrap());
        if fresh {
            self.key = recovery(&dir)
                .ok()
                .map(|(_, key)| key);
            self.keeper = Some(n);
            assert_eq!(devices(&service), self.safe, "all there was");
        }
        self.servers[n] = Some((service, vault));
    }

    fn stop(&mut self, n: usize, sudden: bool) {
        if !sudden {
            self.look(n, Duration::ZERO);
        }
        self.servers[n] = None;
    }

    fn pair(&mut self, n: usize) {
        let Some((service, _)) = &self.servers[n] else {
            return;
        };
        self.paired += 1;
        let device = DeviceID::new([self.paired; 16]);
        let token = Hash::of(&[self.paired]);
        service
            .tables()
            .pair(device, token)
            .unwrap();
    }

    /// Has the server of machine `n` look, `after` some time: it finds that
    /// it no longer keeps the library, if it asks the vault.
    fn look(&mut self, n: usize, after: Duration) {
        let there = self.there();
        let Some((service, vault)) = &mut self.servers[n] else {
            return;
        };
        let back = |at: Instant| at.checked_sub(after).unwrap();
        (vault.looked, vault.tidied) = (back(vault.looked), back(vault.tidied));
        let (keeps, asks) = (self.keeper == Some(n), after > HOURLY);
        match vault.look(service) {
            Err(e) => assert!(!there, "{e:#}"),
            Ok(true) if keeps => self.safe = devices(service),
            Ok(true) => assert!(!asks, "two keep the library"),
            Ok(false) => {
                assert!(!keeps, "sent away");
                self.servers[n] = None;
            },
        }
    }

    /// Has each server look once the place is there, and another machine take
    /// over then.
    fn settle(mut self) {
        if !self.there() {
            self.does(Deed::Unplug);
        }
        (0..FOLDERS.len()).for_each(|n| self.look(n, 2 * HOURLY));
        let spare = |n: &usize| self.keeper != Some(*n);
        let next = (0..FOLDERS.len())
            .find(spare)
            .unwrap();
        self.does(Deed::Lose(next));
        self.start(next, false);
    }
}

/// The devices paired with `service`.
fn devices(service: &Service) -> BTreeSet<DeviceID> {
    let paired = service.tables().devices();
    paired
        .unwrap()
        .into_iter()
        .collect()
}

fn deed() -> impl Strategy<Value = Deed> {
    let n = || 0..FOLDERS.len();
    let after = prop_oneof![
        Just(Duration::ZERO),
        Just(2 * HOURLY),
        Just(2 * DAILY)
    ];
    prop_oneof![
        4 => (n(), any::<bool>()).prop_map(|(n, slash)| Deed::Start(n, slash)),
        3 => (n(), after).prop_map(|(n, after)| Deed::Look(n, after)),
        2 => (n(), any::<bool>()).prop_map(|(n, cut)| Deed::Stop(n, cut)),
        3 => n().prop_map(Deed::Pair),
        1 => n().prop_map(Deed::Lose),
        1 => Just(Deed::Unplug),
    ]
}

/// Has a world live through `deeds`, once a server began the library.
fn lived(deeds: Vec<Deed>) {
    let mut world = World::new();
    let first = [
        Deed::Start(0, false),
        Deed::Pair(0),
        Deed::Look(0, Duration::ZERO),
    ];
    first
        .into_iter()
        .chain(deeds)
        .for_each(|deed| world.does(deed));
    world.settle();
}

/// How many worlds to try: a deed takes restic a second or more.
fn cases() -> u32 {
    let given = env::var("WORLDS").ok();
    given
        .and_then(|given| given.parse().ok())
        .unwrap_or(8)
}

proptest! {
    #![proptest_config(ProptestConfig {
        max_shrink_iters: 40,
        cases: cases(),
        ..ProptestConfig::default()
    })]

    #[test]
    #[ignore = "takes minutes: run it after changing how a vault is kept"]
    fn one_server_keeps_the_library_whatever_happens(
        deeds in vec(deed(), 10),
    ) {
        if ready() {
            lived(deeds);
        }
    }
}
