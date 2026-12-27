//! # Vault Module
//!
//! A second copy of all the server keeps, in a place apart from it, which a
//! new server on any machine starts from: the tables, the objects, who the
//! server is, the devices paired with it, and what the agent worked on.
//!
//! The program restic makes it. It sends only what is new, though each copy
//! is whole, and encrypts all of it before it leaves, so that whoever keeps
//! the place reads nothing. A place is any that restic knows: a folder, a
//! bucket, another machine, or, through rclone, a drive with a company.
//!
//! What the agent left is copied by itself, after all else, and may fail at
//! that: a command it ran can leave what no other system takes, and the
//! library waits for none of it.
//!
//! One server keeps a library at a time. Each that starts from the vault
//! takes the turn after the last one's, and a copy says in whose turn it was
//! made: a server that finds a copy of a later turn than its own ends, and
//! copies nothing over what the later one does.

use std::error;
use std::fmt;
use std::fmt::Display;
use std::fmt::Formatter;
use std::fs;
use std::fs::DirBuilder;
use std::fs::Permissions;
use std::future::pending;
use std::io::ErrorKind;
use std::io::Read;
use std::iter;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::Instant;

use anyhow::Context;
use anyhow::Error;
use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use anyhow::ensure;
use rustix::process::Pid;
use rustix::process::Signal;
use rustix::process::kill_process;
use serde_json::Value;
use serde_json::json;
use stepanova_core::hash::DeviceID;
use stepanova_core::objects::identity;
use stepanova_core::objects::random;
use stepanova_core::objects::replace;
use tokio::sync::oneshot;

use crate::Service;
use crate::db::Db;
use crate::db::Watch;
use crate::folder::ID;
use crate::folder::Keep;
use crate::folder::OWN;
use crate::folder::TABLES;
use crate::folder::VAULT;
use crate::folder::kept;
use crate::folder::strays;
use crate::log;
use crate::routines::now;

/* CONSTANTS */

/// What the server finds the vault's place under in its environment, if the
/// command line says none.
pub const PLACE: &str = "STEPANOVA_VAULT";
/// What it finds the vault's key under there, if it is given one.
pub const KEY: &str = "STEPANOVA_VAULT_KEY";
/// What it finds the key to the model under, which restic has no use for.
const MODEL: &str = "ANTHROPIC_API_KEY";
const PROGRAM: &str = "restic";
/// The oldest restic that says apart what went wrong, and leaves out what
/// one system says of a file that another does not know.
const LEAST: (u64, u64) = (0, 18);

/// The tables as they are copied: at one moment, unlike those in use.
const COPY: &str = "vault/server.db";
/// The tags of the two kinds of copies, with whose library they are of.
const LIBRARY: &str = "library";
const WORK: &str = "work";
/// Which copies are kept, and built, each on the last of its own: those of
/// one server's turn that hold the same things.
const GROUP: &str = "--group-by=host,paths";
/// The folders of the agent's jobs under way, which end with them.
const RUNS: &str = "agent/*/run-*";

/// How restic ends: well, having passed over a file, finding no vault in the
/// place, finding it locked by another program, and by another key.
const WELL: i32 = 0;
const PARTLY: i32 = 3;
const NOWHERE: i32 = 10;
const BUSY: i32 = 11;
const REFUSED: i32 = 12;

/// How often it is looked whether anything changed, whether another server
/// took over, though nothing did, and how often old copies are thinned out.
const OFTEN: Duration = Duration::from_secs(5 * 60);
const HOURLY: Duration = Duration::from_secs(60 * 60);
const DAILY: Duration = Duration::from_secs(24 * 60 * 60);
/// How soon it is looked again until the vault first says whose turn it is.
const AGAIN: Duration = Duration::from_secs(20);
/// How long a look may take; the first of a new machine, which has nothing of
/// the vault at hand yet, or a copy of what the agent left, which goes on from
/// there the next time; and anything else.
const SOON: Duration = Duration::from_secs(30);
const SPELL: Duration = Duration::from_secs(4 * 60);
const LONG: Duration = Duration::from_secs(6 * 60 * 60);
/// How long restic has to end once told to.
const GRACE: Duration = Duration::from_secs(10);

/// Why the server does not start, or ends.
const TAKEN: &str = "Another server started from the vault and keeps this \
                     library now. To keep it here again, end that one, and \
                     start this one with --dir a new folder.";

/* API STRUCTURES */

/// The vault of a library.
pub struct Vault {
    /// The server that asks what is to be asked at set times once the vault
    /// says that it is its turn: until then another may be asking it.
    waits: Option<Arc<Service>>,
    watch: Option<Watch>,
    /// The tables' state that was last copied.
    seen: Option<i64>,
    /// How many times something was let go of for good by then.
    erased: u64,
    /// The last copy that was seen in the vault.
    known: Option<Copy>,
    looked: Instant,
    tidied: Instant,
    library: DeviceID,
    dir: PathBuf,
    key: String,
    held: Held,
    /// Whether another server keeps it, and nothing is written there.
    lent: bool,
}

/// The keeping of a vault up to date, beside the server.
pub struct Keeping {
    taken: oneshot::Receiver<()>,
    thread: JoinHandle<()>,
    stop: Sender<()>,
}

/// Why a server does not start, or ends: another took its library over.
#[derive(Debug)]
pub struct Taken;

/* STRUCTURES */

/// What a server knows the vault by: where it is, whose turn it is there,
/// the server's own, and when it last had all of the library, by the clock of
/// the day, or 0.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    place: String,
    whole: i64,
    turn: Turn,
    /// Whether another server took the library over.
    taken: bool,
}

/// A server's turn at keeping the library: the later one keeps it, and of
/// two that began at once, the one so named.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Turn {
    number: u64,
    keeper: String,
}

/// A copy in the vault, the one made last ordered last: by its number, as a
/// clock may have been wrong.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Copy {
    turn: Turn,
    number: u64,
    time: String,
    library: String,
    id: String,
    /// How many times something was let go of for good before it was made.
    erased: u64,
}

/// How a run of restic went.
struct Ran {
    code: i32,
    said: String,
    complaint: String,
}

/* IMPLEMENTATIONS */

impl Vault {
    /// The vault at `place` of the library in `dir`, locked by `key`, if one
    /// is given, or by the one it was last. Where `dir` holds no library, the
    /// one in the vault is brought there, and this server takes its turn; if
    /// there is none in the vault either, one begins in both. An error if
    /// another server took the library over since. A vault that was there
    /// and is gone is not begun anew: a disk may not be there yet.
    pub fn open(dir: &Path, place: &str, key: Option<String>) -> Result<Self> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir.join(VAULT))?;
        let dir = dir.canonicalize()?;
        [dir.clone(), dir.join(VAULT)]
            .iter()
            .try_for_each(|own| {
                fs::set_permissions(own, Permissions::from_mode(0o700))
            })?;
        let strays = strays(&dir)?;
        if !strays.is_empty() {
            log(format_args!(
                "the vault keeps no {}",
                strays.join(", ")
            ));
        }
        let held = Held::read(&dir);
        let kept = fs::read_to_string(dir.join(VAULT).join("key")).ok();
        let fresh = !dir.join(TABLES).is_file();
        let given = key.is_some();
        let same = held
            .as_ref()
            .filter(|held| held.at(place));
        let known = same.is_some();
        let (whole, taken) =
            same.map_or((0, false), |held| (held.whole, held.taken));
        let key = match key.or(kept) {
            Some(key) => key,
            None => made()?,
        };
        let held = Held {
            turn: held.map_or_else(Turn::first, |held| Ok(held.turn))?,
            place: place.to_owned(),
            whole,
            taken,
        };
        let mut vault = Self::of(dir, &key, held);
        ensure!(fresh || !vault.held.taken, Taken);
        vault.usable()?;
        let there = match vault.copies(LIBRARY) {
            Ok(None) if known && !fresh => Err(vault.gone()),
            Ok(None) if given => bail!(
                "There is no vault at {}. Leave out {KEY} to begin one.",
                shown(place)
            ),
            copies => copies,
        };
        let last = match there {
            Err(e) if known && !fresh => {
                log(format_args!("the vault: {e:#}"));
                vault.library = identity(&vault.dir.join(ID))?;
                return Ok(vault);
            },
            copies => copies?.map(|mut copies| copies.pop()),
        };
        match &last {
            Some(None) if given && fresh => bail!(
                "The vault at {} holds no library that this server can read.",
                shown(place)
            ),
            Some(Some(last)) if fresh => vault.bring(last)?,
            None => vault
                .run(&["init"], SOON)?
                .well()?,
            Some(_) => {},
        }
        vault.library = identity(&vault.dir.join(ID))?;
        ensure!(
            vault.leads(last.flatten().as_ref())?,
            vault.over()?
        );
        vault.kept()?;
        Ok(vault)
    }

    /// Copies what the server keeping the library changes, soon after it
    /// does, until that ends, or another took the library over. Until the
    /// first copy, `service` tells of the last that was made. It asks what is
    /// to be asked at set times once the vault says that it is its turn, or
    /// said nothing for an hour.
    pub fn attend(mut self, service: &Arc<Service>) -> Keeping {
        let service = Arc::clone(service);
        self.waits = Some(Arc::clone(&service));
        service.vaulted(self.held.whole);
        let (stop, stopped) = channel();
        let (told, taken) = oneshot::channel();
        let thread = thread::spawn(move || {
            if !self.keep(&service, &stopped) {
                let _ = told.send(());
            }
        });
        Keeping {
            thread,
            taken,
            stop,
        }
    }
}

impl Keeping {
    /// Waits until another server takes the library over: for ever, if none
    /// does.
    pub async fn taken(&mut self) {
        if (&mut self.taken).await.is_err() {
            pending::<()>().await;
        }
    }

    /// Copies what has changed since the last copy, and ends.
    pub fn end(self) {
        let _ = self.stop.send(());
        let _ = self.thread.join();
    }
}

impl Display for Taken {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(TAKEN)
    }
}

impl error::Error for Taken {}

/// The vault's `place` as it may be told: without the password that one can
/// be written with.
pub fn shown(place: &str) -> String {
    let parts = place
        .split_once("//")
        .and_then(|(kind, rest)| Some((kind, rest.split_once('@')?)));
    match parts {
        Some((kind, (who, rest))) if !who.contains('/') => {
            format!("{kind}//***@{rest}")
        },
        _ => place.to_owned(),
    }
}

/// Fills `dir`, which holds no library, with what the one in the vault at
/// `place`, locked by `key`, was at its last copy: when that was. It is a
/// library of its own from then on, with nothing paired. The vault is only
/// read, and whoever keeps it goes on.
pub fn copied(dir: &Path, place: &str, key: &str) -> Result<String> {
    ensure!(
        !dir.join(TABLES).exists(),
        "{} holds a library already.",
        dir.display()
    );
    let own = dir.join(VAULT);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&own)?;
    let dir = dir.canonicalize()?;
    fs::set_permissions(&dir, Permissions::from_mode(0o700))?;
    let vault = Vault::lent(&dir, place, key)?;
    vault.usable()?;
    let last = vault
        .last()?
        .context("There is no library in the vault that reads.")?;
    vault.restore(&last)?;
    if let Some(Err(e)) = vault.work()? {
        log(format_args!(
            "not all the agent left is there: {e:#}"
        ));
    }
    let tables = dir.join(COPY);
    Db::open(&tables)?.part()?;
    fs::rename(tables, dir.join(TABLES))?;
    fs::remove_dir_all(own)?;
    Ok(last.time)
}

/// Where the vault of the library in `dir` is, if it ever had one.
pub fn place(dir: &Path) -> Option<String> {
    Held::read(dir).map(|held| held.place)
}

/// What a server elsewhere starts from the vault of the library in `dir`
/// with: the place, and the key.
pub fn recovery(dir: &Path) -> Result<(String, String)> {
    let held = Held::read(dir);
    let key = fs::read_to_string(dir.join(VAULT).join("key"));
    held.zip(key.ok())
        .map(|(held, key)| (held.place, key))
        .with_context(|| format!("{} has no vault.", dir.display()))
}

/* Utilities for Vault */

impl Vault {
    /// The vault at `place`, locked by `key`, which another server keeps,
    /// for `dir` to be filled from.
    fn lent(dir: &Path, place: &str, key: &str) -> Result<Self> {
        let held = Held {
            turn: Turn::first()?,
            place: place.to_owned(),
            taken: false,
            whole: 0,
        };
        Ok(Self {
            lent: true,
            ..Self::of(dir.to_owned(), key, held)
        })
    }

    /// The vault of the library in `dir` that `held` tells of, locked by
    /// `key`, before anything in it was looked at.
    fn of(dir: PathBuf, key: &str, held: Held) -> Self {
        Self {
            library: DeviceID::new([0; 16]),
            key: key.trim().to_owned(),
            looked: Instant::now(),
            tidied: Instant::now(),
            waits: None,
            watch: None,
            known: None,
            erased: 0,
            seen: None,
            lent: false,
            held,
            dir,
        }
    }

    /// Copies what changes until told to end, by `stopped`; whether the
    /// library is still this server's then. What goes wrong is said once.
    fn keep(&mut self, service: &Service, stopped: &Receiver<()>) -> bool {
        let mut wrong = String::new();
        let mut wait = Duration::ZERO;
        let began = Instant::now();
        while stopped.recv_timeout(wait) == Err(RecvTimeoutError::Timeout) {
            let said = match self.look(service) {
                Err(e) => format!("{e:#}"),
                Ok(true) => String::new(),
                Ok(false) => {
                    let _ = self.over();
                    log(Taken);
                    return false;
                },
            };
            if said != wrong && !said.is_empty() {
                log(format_args!("the vault: {said}"));
            }
            wrong = said;
            if began.elapsed() > HOURLY {
                self.start();
            }
            wait = match self.waits {
                Some(_) => AGAIN,
                None => OFTEN,
            };
        }
        if let Err(e) = self.look(service) {
            log(format_args!("the vault, at the end: {e:#}"));
        }
        true
    }

    /// Has the server that waits for its turn, if it still does, begin.
    fn start(&mut self) {
        if let Some(service) = self.waits.take() {
            service.attend();
        }
    }

    /// Copies what changed since the last copy, if anything did, or if that
    /// copy is lost, and tells `service` that the vault has all it holds;
    /// whether the library is still this server's.
    fn look(&mut self, service: &Service) -> Result<bool> {
        let watch = match self.watch.take() {
            None => Watch::over(&self.dir.join(TABLES))?,
            Some(watch) => watch,
        };
        let watch = self.watch.insert(watch);
        let state = watch.state()?;
        let mut due = self.seen != Some(state);
        if due {
            self.erased = watch.erased()?;
            watch.copy(&self.dir.join(COPY))?;
        }
        if due || self.looked.elapsed() > HOURLY {
            let last = self.last()?;
            if !self.leads(last.as_ref())? {
                return Ok(false);
            }
            self.start();
            if last < self.known {
                log("the vault lost copies it had: making another");
                due = true;
            }
            self.known = last.max(self.known.take());
            self.looked = Instant::now();
        }
        if due {
            self.save()?;
            self.known = self.last()?;
            self.seen = Some(state);
        }
        self.held.whole = now();
        service.vaulted(self.held.whole);
        self.kept()?;
        if due {
            self.spare()?;
        }
        if self.tidied.elapsed() > DAILY {
            self.tidied = Instant::now();
            self.tidy()?;
        }
        Ok(true)
    }

    /// Whether the library is this server's to keep, the last copy in the
    /// vault being `last`: an error if that is of another library.
    fn leads(&self, last: Option<&Copy>) -> Result<bool> {
        let Some(last) = last else {
            return Ok(true);
        };
        ensure!(
            last.library == self.library.to_string(),
            "The vault at {} is another library's.",
            shown(&self.held.place)
        );
        Ok(last.turn <= self.held.turn)
    }

    /// Makes a copy of the library, the tables' own being in place.
    fn save(&self) -> Result<()> {
        let number = self
            .known
            .as_ref()
            .map_or(0, |copy| copy.number);
        let names: Vec<&str> = iter::once(COPY)
            .chain(self.there(Keep::Whole))
            .collect();
        self.copy(LIBRARY, number + 1, &names, LONG)?
            .well()
    }

    /// Makes a copy of what the agent's sessions left, if they did. A file
    /// that cannot be read is passed over.
    fn spare(&self) -> Result<()> {
        let names: Vec<&str> = self.there(Keep::Alone).collect();
        if names.is_empty() {
            return Ok(());
        }
        let ran = self
            .copy(WORK, 0, &names, SPELL)
            .inspect_err(|_| self.named())
            .context("What the agent left is not all copied")?;
        match ran.code {
            PARTLY => Ok(()),
            _ => ran.well(),
        }
    }

    /// Has the vault name what it was sent by a copy that was cut short, for
    /// the next to go on from there.
    fn named(&self) {
        let ran = self.run(&["repair", "index"], SPELL);
        if let Err(e) = ran.and_then(|ran| ran.well()) {
            log(format_args!("the vault: {e:#}"));
        }
    }

    /// Notes that another server took the library over, for this one to know
    /// it even when it cannot ask the vault.
    fn over(&mut self) -> Result<Taken> {
        self.held.taken = true;
        self.kept()?;
        Ok(Taken)
    }

    /// What is there of what is kept so.
    fn there(&self, keep: Keep) -> impl Iterator<Item = &'static str> {
        kept(keep).filter(|name| self.dir.join(name).exists())
    }

    /// Makes copy `number` of a `kind`, of all that has one of `names`, in
    /// no longer than `limit`.
    fn copy(
        &self,
        kind: &str,
        number: u64,
        names: &[&str],
        limit: Duration,
    ) -> Result<Ran> {
        let tags = format!(
            "{kind}={},turn={},number={number},erased={}",
            self.library, self.held.turn.number, self.erased
        );
        let head = [
            "backup",
            "--json",
            "--skip-if-unchanged",
            GROUP,
            "--exclude",
            RUNS,
            "--host",
            &self.held.turn.keeper,
            "--tag",
            &tags,
        ];
        self.run(&[&head, names].concat(), limit)
    }

    /// Brings the library in `copy` here, for this server to keep, with as
    /// much of what the agent left as can be: the tables come to their place
    /// last, once the vault has the copy that says so, so that a server that
    /// gets no further starts over.
    fn bring(&mut self, copy: &Copy) -> Result<()> {
        log(format_args!(
            "starting from the vault, as of {}",
            copy.time
        ));
        self.restore(copy)?;
        self.held.turn.number = copy.turn.number + 1;
        self.library = identity(&self.dir.join(ID))?;
        if let Some(Err(e)) = self.work()? {
            log(format_args!(
                "not all the agent left is back: {e:#}"
            ));
        }
        self.known = Some(copy.clone());
        self.erased = copy.erased;
        self.save()?;
        self.kept()?;
        fs::rename(self.dir.join(COPY), self.dir.join(TABLES))?;
        Ok(())
    }

    /// Brings what the agent's sessions left here: how that went, if the
    /// vault has any of it.
    fn work(&self) -> Result<Option<Result<()>>> {
        let work = self
            .copies(WORK)?
            .and_then(|mut copies| copies.pop());
        Ok(work.map(|work| self.restore(&work)))
    }

    /// Writes all that `copy` holds here, but who the server is if the vault
    /// is another's.
    fn restore(&self, copy: &Copy) -> Result<()> {
        let dir = self.dir.to_string_lossy();
        let line = [
            "restore",
            &copy.id,
            "--exclude-xattr=*",
            "--sparse",
            "--target",
            &dir,
        ];
        let left = OWN.map(|name| format!("--exclude=/{name}"));
        let left = left.iter().filter(|_| self.lent);
        let line: Vec<&str> = line
            .into_iter()
            .chain(left.map(String::as_str))
            .collect();
        self.run(&line, LONG)?.well()
    }

    /// Why nothing is copied to a vault that was there.
    fn gone(&self) -> Error {
        anyhow!(
            "There is no vault at {} any more.",
            shown(&self.held.place)
        )
    }

    /// The copies of a `kind` made before something was let go of for good
    /// that the last one is without.
    fn stale(&self, kind: &str) -> Result<Vec<String>> {
        let copies = self
            .copies(kind)?
            .unwrap_or_default();
        let erased = copies
            .last()
            .map_or(0, |last| last.erased);
        Ok(copies
            .into_iter()
            .filter(|copy| copy.erased < erased)
            .map(|copy| copy.id)
            .collect())
    }

    /// Removes what no copy worth keeping needs, and looks whether some of
    /// the rest still reads. No copy is worth keeping that has what was let
    /// go of for good since. Both need the vault to themselves, so a lock
    /// left by a copy that was cut short is lifted first.
    fn tidy(&self) -> Result<()> {
        self.run(&["unlock"], SOON)?
            .well()?;
        let stale = [LIBRARY, WORK]
            .into_iter()
            .map(|kind| self.stale(kind))
            .collect::<Result<Vec<_>>>()?
            .concat();
        if !stale.is_empty() {
            let line: Vec<&str> = iter::once("forget")
                .chain(stale.iter().map(String::as_str))
                .collect();
            self.run(&line, LONG)?.well()?;
        }
        let thin = [
            "forget",
            "--prune",
            GROUP,
            "--keep-last=3",
            "--keep-within-hourly=2d",
            "--keep-within-daily=2m",
            "--keep-within-monthly=2y",
        ];
        self.run(&thin, LONG)?.well()?;
        self.run(&["check", "--read-data-subset=3%"], LONG)?
            .well()
    }

    /// The last copy of the library in the vault, if it has one.
    fn last(&self) -> Result<Option<Copy>> {
        let copies = self.copies(LIBRARY)?;
        copies
            .map(|mut copies| copies.pop())
            .ok_or_else(|| self.gone())
    }

    /// The copies of a `kind` in the vault, the last one last; nothing if
    /// there is no vault. A lock left by a restic that was cut short is lifted.
    fn copies(&self, kind: &str) -> Result<Option<Vec<Copy>>> {
        let line = ["snapshots", "--json"];
        let most = patience(&self.dir);
        let mut ran = self.run(&line, most)?;
        if ran.code == BUSY {
            self.run(&["unlock"], SOON)?
                .well()?;
            ran = self.run(&line, most)?;
        }
        if ran.code == NOWHERE {
            return Ok(None);
        }
        ran.well()?;
        let listed: Value = serde_json::from_str(&ran.said)?;
        let mut copies: Vec<Copy> = listed
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|told| Copy::read(told, kind))
            .collect();
        copies.sort();
        Ok(Some(copies))
    }

    /// Remembers the vault, for the next start.
    fn kept(&self) -> Result<()> {
        let dir = self.dir.join(VAULT);
        replace(&dir.join("key"), self.key.as_bytes())?;
        replace(&dir.join("held"), self.held.line().as_bytes())?;
        Ok(())
    }

    /// An error unless restic is here, and new enough.
    fn usable(&self) -> Result<()> {
        let ran = self.run(&["version"], SOON)?;
        let mut parts = ran
            .said
            .split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .split('.')
            .map_while(|part| part.parse().ok());
        let found = parts.next().zip(parts.next());
        ensure!(
            found.is_some_and(|found| found >= LEAST),
            "restic {}.{} or newer is needed for a vault, not {}",
            LEAST.0,
            LEAST.1,
            ran.said.trim()
        );
        Ok(())
    }

    /// Restic, given `line`, in the library's folder. What it needs to reach
    /// the place it finds in the server's own environment.
    fn command(&self, line: &[&str]) -> Command {
        let mut command = Command::new(PROGRAM);
        command
            .args(line)
            .args(self.lent.then_some("--no-lock"))
            .env(
                "RESTIC_CACHE_DIR",
                self.dir.join(VAULT).join("cache"),
            )
            .env("RESTIC_REPOSITORY", &self.held.place)
            .env("RESTIC_PASSWORD", &self.key)
            .env_remove("RESTIC_PASSWORD_COMMAND")
            .env_remove("RESTIC_REPOSITORY_FILE")
            .env_remove("RESTIC_PASSWORD_FILE")
            .env_remove(MODEL)
            .env_remove(KEY)
            .env("TZ", "UTC")
            .current_dir(&self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        command
    }

    /// How restic went, given `line`, in the library's folder, ended if it
    /// takes longer than `limit`.
    fn run(&self, line: &[&str], limit: Duration) -> Result<Ran> {
        let mut child = self
            .command(line)
            .spawn()
            .map_err(|e| match e.kind() {
                ErrorKind::NotFound => {
                    anyhow!("a vault needs restic, which is not here")
                },
                _ => e.into(),
            })?;
        let pid = Pid::from_child(&child);
        let (said, complaint) = child
            .stdout
            .take()
            .zip(child.stderr.take())
            .map(|(out, err)| (heard(out), heard(err)))
            .context("restic has no pipes")?;
        let over = |limit| match said.recv_timeout(limit) {
            Err(RecvTimeoutError::Timeout) => None,
            said => Some(said.unwrap_or_default()),
        };
        let done = over(limit);
        if done.is_none() {
            let _ = kill_process(pid, Signal::TERM);
            if over(GRACE).is_none() {
                let _ = kill_process(pid, Signal::KILL);
            }
        }
        let code = child.wait()?.code();
        let what = line.first().unwrap_or(&"");
        Ok(Ran {
            said: done.with_context(|| {
                let place = shown(&self.held.place);
                format!("{place} did not answer in time ({what})")
            })?,
            complaint: complaint
                .recv_timeout(GRACE)
                .unwrap_or_default(),
            code: code.unwrap_or(-1),
        })
    }
}

impl Held {
    /// Whether the vault is at `place`, however that is written.
    fn at(&self, place: &str) -> bool {
        let [own, given] =
            [&self.place, place].map(|place| place.trim_end_matches('/'));
        own == given
    }

    /// What the server of the library in `dir` knows its vault by, if it has
    /// one.
    fn read(dir: &Path) -> Option<Self> {
        let raw = fs::read(dir.join(VAULT).join("held")).ok()?;
        let held: Value = serde_json::from_slice(&raw).ok()?;
        Some(Self {
            place: held["place"].as_str()?.to_owned(),
            whole: held["whole"]
                .as_i64()
                .unwrap_or_default(),
            turn: Turn {
                keeper: held["keeper"].as_str()?.to_owned(),
                number: held["turn"].as_u64()?,
            },
            taken: held["taken"] == true,
        })
    }

    /// As it is kept.
    fn line(&self) -> String {
        json!({
            "keeper": self.turn.keeper,
            "turn": self.turn.number,
            "place": self.place,
            "whole": self.whole,
            "taken": self.taken,
        })
        .to_string()
    }
}

impl Turn {
    /// What a server that never had a vault begins with.
    fn first() -> Result<Self> {
        let keeper = DeviceID::new(random()?).to_string();
        Ok(Self { number: 1, keeper })
    }
}

impl Copy {
    /// The copy restic lists as `told`, if a server made it, of a `kind`.
    fn read(told: &Value, kind: &str) -> Option<Self> {
        let tag = |name: &str| {
            told["tags"]
                .as_array()?
                .iter()
                .filter_map(|tag| tag.as_str()?.split_once('='))
                .find_map(|(tag, value)| (tag == name).then_some(value))
        };
        Some(Self {
            time: told["time"].as_str()?.to_owned(),
            number: tag("number")?.parse().ok()?,
            library: tag(kind)?.to_owned(),
            id: told["id"].as_str()?.to_owned(),
            erased: tag("erased")
                .and_then(|times| times.parse().ok())
                .unwrap_or_default(),
            turn: Turn {
                keeper: told["hostname"]
                    .as_str()?
                    .to_owned(),
                number: tag("turn")?.parse().ok()?,
            },
        })
    }
}

impl Ran {
    /// An error, saying why, unless it went well.
    fn well(&self) -> Result<()> {
        let told = |line: &str| {
            let said: Value = serde_json::from_str(line).ok()?;
            let why = said["message"]
                .as_str()
                .or(said["error"]["message"].as_str())?;
            Some(
                why.trim_start_matches("Fatal: ")
                    .to_owned(),
            )
        };
        let lines = || self.complaint.lines().rev();
        match self.code {
            WELL => Ok(()),
            REFUSED => bail!(
                "Another key locks the vault: start with its own in {KEY}."
            ),
            code => {
                let why = lines()
                    .find_map(told)
                    .or(lines().next().map(str::to_owned));
                bail!(
                    "{}",
                    why.unwrap_or(format!("restic ended ({code})"))
                )
            },
        }
    }
}

/// All that comes through `pipe`, once it is closed.
fn heard(mut pipe: impl Read + Send + 'static) -> Receiver<String> {
    let (told, said) = channel();
    thread::spawn(move || {
        let mut raw = Vec::new();
        let _ = pipe.read_to_end(&mut raw);
        told.send(String::from_utf8_lossy(&raw).into_owned())
    });
    said
}

/// How long the vault may take to say what copies it has, asked by a server
/// that keeps its library in `dir`.
fn patience(dir: &Path) -> Duration {
    match dir.join(TABLES).is_file() {
        true => SOON,
        false => SPELL,
    }
}

/// A key made at random, in letters and digits that read apart.
fn made() -> Result<String> {
    let raw: [u8; 16] = random()?;
    let parts: Vec<String> = raw
        .chunks(2)
        .map(|two| {
            two.iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        })
        .collect();
    Ok(parts.join("-"))
}

#[cfg(test)]
mod trial;

#[cfg(test)]
mod test {
    use super::*;

    use std::env;
    use std::fs::File;
    use std::os::unix::fs::MetadataExt;

    use stepanova_core::hash::Hash;
    use tempfile::TempDir;
    use tempfile::tempdir;

    use crate::db::Db;

    const DEVICE: DeviceID = DeviceID::new([7; 16]);

    /// Whether restic is here to be tried, as it must be where the tests are
    /// to leave nothing out.
    pub(super) fn ready() -> bool {
        let ready = Command::new(PROGRAM)
            .arg("version")
            .stdout(Stdio::null())
            .status()
            .is_ok();
        let due = env::var_os("STEPANOVA_TRIED").is_some();
        assert!(ready || !due, "restic is not installed");
        if !ready {
            eprintln!("Not tried: no restic");
        }
        ready
    }

    /// Folders for servers, and the place of a vault, all under one.
    pub(super) struct Trial(TempDir);

    impl Trial {
        pub(super) fn new() -> Self {
            Trial(tempdir().unwrap())
        }

        pub(super) fn at(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }

        /// The vault, opened by the server keeping its library in the folder
        /// `name`, given `key`.
        fn open(&self, name: &str, key: Option<&str>) -> Result<Vault> {
            let place = self.at("place");
            let key = key.map(str::to_owned);
            Vault::open(&self.at(name), place.to_str().unwrap(), key)
        }

        /// That server, with its vault.
        fn server(
            &self,
            name: &str,
            key: Option<&str>,
        ) -> (Arc<Service>, Vault) {
            let vault = self.open(name, key).unwrap();
            let service = Service::open(&self.at(name)).unwrap();
            (Arc::new(service), vault)
        }

        fn key(&self, name: &str) -> String {
            recovery(&self.at(name)).unwrap().1
        }
    }

    /// The files under `dir`, with how long each is.
    fn files(dir: &Path) -> Vec<(PathBuf, u64)> {
        let mut found: Vec<(PathBuf, u64)> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .flat_map(|path| match path.is_dir() {
                false => vec![(path.clone(), path.metadata().unwrap().len())],
                true => files(&path),
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn a_server_elsewhere_goes_on_from_the_vault_and_the_first_ends() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (first, mut vault) = trial.server("first", None);
        let bytes = b"what a page holds";
        let hash = Hash::of(bytes);
        first.put(hash, bytes).unwrap();
        first
            .tables()
            .pair(DEVICE, Hash::of(b"token"))
            .unwrap();
        let work = trial.at("first/agent/session/work");
        fs::create_dir_all(&work).unwrap();
        fs::write(work.join("plan"), "a plan").unwrap();
        assert!(vault.look(&first).unwrap(), "its own to keep");
        assert!(first.hello().vaulted.is_some());

        let key = trial.key("first");
        let (second, mut next) = trial.server("second", Some(&key));
        assert_eq!(second.get(hash).unwrap(), bytes);
        assert_eq!(second.hello().device, first.hello().device);
        assert_eq!(
            second.key(),
            first.key(),
            "devices trust it as before"
        );
        let token = Hash::of(b"token");
        assert!(
            second
                .tables()
                .paired(token)
                .unwrap(),
            "and are known"
        );
        let plan = trial.at("second/agent/session/work/plan");
        assert_eq!(fs::read_to_string(plan).unwrap(), "a plan");

        first
            .tables()
            .pair(DEVICE, Hash::of(b"another"))
            .unwrap();
        assert!(!vault.look(&first).unwrap(), "no longer its own");
        assert!(next.look(&second).unwrap());
        drop((first, vault));
        let taken = trial.open("first", None);
        assert!(taken.is_err_and(|e| e.is::<Taken>()));
        fs::rename(trial.at("place"), trial.at("away")).unwrap();
        let taken = trial.open("first", None);
        assert!(
            taken.is_err_and(|e| e.is::<Taken>()),
            "and out of reach"
        );
    }

    #[test]
    fn nothing_is_asked_at_a_set_time_until_the_vault_says_whose_turn_it_is() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (first, mut vault) = trial.server("first", None);
        assert!(vault.look(&first).unwrap());
        let key = trial.key("first");
        drop((first, vault));
        let (second, mut next) = trial.server("second", Some(&key));
        next.waits = Some(Arc::clone(&second));
        let (place, away) = (trial.at("place"), trial.at("away"));
        fs::rename(&place, &away).unwrap();
        let (first, mut vault) = trial.server("first", None);
        vault.waits = Some(Arc::clone(&first));
        assert!(vault.look(&first).is_err() && vault.waits.is_some());
        fs::rename(&away, &place).unwrap();
        assert!(!vault.look(&first).unwrap() && vault.waits.is_some());
        assert!(next.look(&second).unwrap() && next.waits.is_none());
        second.halt();
    }

    #[test]
    fn a_copy_is_a_library_of_its_own_and_leaves_the_vault_as_it_was() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (first, mut vault) = trial.server("first", None);
        let bytes = b"what a page holds";
        let hash = Hash::of(bytes);
        first.put(hash, bytes).unwrap();
        first
            .tables()
            .pair(DEVICE, Hash::of(b"token"))
            .unwrap();
        let work = "agent/session/work";
        let theirs = trial.at("first").join(work);
        fs::create_dir_all(&theirs).unwrap();
        fs::write(theirs.join("plan"), "a plan").unwrap();
        assert!(vault.look(&first).unwrap());
        let kept = files(&trial.at("place"));

        let (dir, place) = (trial.at("copy"), trial.at("place"));
        let place = place.to_str().unwrap();
        assert!(copied(&dir, place, "another").is_err());
        assert!(
            !dir.join(TABLES).exists(),
            "nothing is taken for one"
        );
        copied(&dir, place, &trial.key("first")).unwrap();
        assert_eq!(
            files(&trial.at("place")),
            kept,
            "nothing written there"
        );
        assert!(copied(&dir, place, &trial.key("first")).is_err());
        assert_eq!(super::place(&dir), None, "it has no vault");

        let copy = Service::open(&dir).unwrap();
        assert_eq!(copy.get(hash).unwrap(), bytes);
        assert!(
            dir.join(work)
                .join("plan")
                .is_file()
        );
        assert_ne!(copy.hello().device, first.hello().device);
        assert_ne!(
            copy.key(),
            first.key(),
            "no tablet takes it for that"
        );
        let token = Hash::of(b"token");
        let paired = copy.tables().paired(token);
        assert!(!paired.unwrap(), "nor does it know one");
        assert!(vault.look(&first).unwrap(), "the first goes on");
    }

    #[test]
    fn a_vault_is_copied_to_only_when_something_changed() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (service, mut vault) = trial.server("server", None);
        vault.look(&service).unwrap();
        vault.look(&service).unwrap();
        let count = |vault: &Vault| {
            let copies = vault.copies(LIBRARY).unwrap();
            copies.unwrap().len()
        };
        assert_eq!(count(&vault), 1);
        let mut db = Db::held(&trial.at("server")).unwrap();
        db.pair(DEVICE, Hash::of(b"token"))
            .unwrap();
        vault.look(&service).unwrap();
        assert_eq!(count(&vault), 2, "as another program changed it");
        vault.tidy().unwrap();
        assert!(count(&vault) > 0);
    }

    #[test]
    fn no_copy_from_before_something_was_let_go_of_is_kept() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (service, mut vault) = trial.server("server", None);
        let mut change = |n: u8| {
            let token = Hash::of(&[n]);
            service
                .tables()
                .pair(DEVICE, token)
                .unwrap();
            vault.look(&service).unwrap();
            vault.tidy().unwrap();
            let copies = vault.copies(LIBRARY).unwrap();
            copies.unwrap().len()
        };
        assert_eq!([change(1), change(2)], [1, 2]);
        service
            .tables()
            .swept(&[])
            .unwrap();
        assert_eq!(change(3), 1, "the one from after");
        assert_eq!(change(4), 2);
    }

    #[test]
    fn a_vault_is_tidied_after_a_copy_that_was_cut_short() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (service, mut vault) = trial.server("server", None);
        vault.look(&service).unwrap();
        let stream: Vec<u8> = (0..60_000_000_u32)
            .map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        fs::write(trial.at("server/objects/large"), stream).unwrap();
        let mut cut = vault
            .command(&["backup", "--json", "objects"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let locks = || {
            fs::read_dir(trial.at("place/locks"))
                .unwrap()
                .map(|lock| lock.unwrap().file_name())
                .filter(|name| {
                    !name
                        .to_string_lossy()
                        .contains("tmp")
                })
                .count()
        };
        while locks() == 0 {
            thread::sleep(Duration::from_millis(1));
        }
        cut.kill().unwrap();
        cut.wait().unwrap();
        assert_eq!(locks(), 1, "left behind");
        vault.tidy().unwrap();
        assert_eq!(locks(), 0);
    }

    #[test]
    fn a_vault_whose_copies_do_not_say_which_they_are_is_told() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (first, mut vault) = trial.server("first", None);
        vault.look(&first).unwrap();
        let last = vault.last().unwrap().unwrap();
        let tagged = |tags: &str| {
            let ran = vault.run(&["tag", "--set", tags], SOON);
            ran.unwrap().well().unwrap();
        };
        let key = trial.key("first");
        let old = format!("library={},turn=1", last.library);
        [old.as_str(), "other=1"]
            .into_iter()
            .for_each(|tags| {
                tagged(tags);
                let opened = trial.open("second", Some(&key));
                let why = opened.err().unwrap().to_string();
                assert!(why.contains("no library"), "{tags}: {why}");
            });
    }

    #[test]
    fn a_vault_that_is_not_there_or_not_opened_is_never_begun_anew() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let none = trial.open("server", Some("a key"));
        assert!(none.is_err(), "no vault to start from");
        assert!(!trial.at("place").exists());
        let (service, mut vault) = trial.server("server", None);
        vault.look(&service).unwrap();
        drop(Service::open(&trial.at("old")).unwrap());
        let wrong = trial.open("other", Some("a wrong key"));
        assert!(wrong.is_err_and(|e| e.to_string().contains(KEY)));
        assert!(
            !trial
                .at("other")
                .join(TABLES)
                .exists()
        );

        fs::rename(trial.at("place"), trial.at("away")).unwrap();
        service
            .tables()
            .pair(DEVICE, Hash::of(b"token"))
            .unwrap();
        assert!(vault.look(&service).is_err());
        drop(vault);
        let mut vault = trial.open("server", None).unwrap();
        assert!(vault.look(&service).is_err());
        assert!(
            trial
                .open("old", Some("..."))
                .is_err(),
            "no key to guess"
        );
        assert!(
            !trial.at("place").exists(),
            "as when a disk is unplugged, or not there yet"
        );
        fs::rename(trial.at("away"), trial.at("place")).unwrap();
        assert!(
            vault.look(&service).unwrap(),
            "it goes on from there"
        );
    }

    #[test]
    fn a_vault_that_lost_its_copies_is_given_another() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (service, mut vault) = trial.server("server", None);
        vault.look(&service).unwrap();
        fs::read_dir(trial.at("place/snapshots"))
            .unwrap()
            .flatten()
            .for_each(|copy| fs::remove_file(copy.path()).unwrap());
        vault.looked = Instant::now()
            .checked_sub(2 * HOURLY)
            .unwrap();
        assert!(vault.look(&service).unwrap());
        assert!(vault.last().unwrap().is_some());
    }

    #[test]
    fn the_last_copy_is_the_one_made_last_whatever_the_clock_said() {
        let copy = |number: u64, time: &str| {
            let tags = ["library=l", "turn=2", &format!("number={number}")];
            let told = json!({
                "hostname": "a",
                "id": time,
                "tags": tags,
                "time": time,
            });
            Copy::read(&told, LIBRARY).unwrap()
        };
        assert!(copy(7, "2030-01-01T00:00:00Z") < copy(8, "2026-12-23T00:00Z"));
    }

    #[test]
    fn a_vault_named_another_way_knows_whose_turn_it_is() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (service, mut vault) = trial.server("first", None);
        vault.look(&service).unwrap();
        let key = trial.key("first");
        drop(trial.server("second", Some(&key)));
        let place = format!("{}/", trial.at("place").display());
        let again = Vault::open(&trial.at("second"), &place, None);
        assert_eq!(
            again.unwrap().held.turn.number,
            2,
            "its own still"
        );
        fs::rename(trial.at("place"), trial.at("away")).unwrap();
        let gone = Vault::open(&trial.at("second"), &place, None);
        assert!(gone.is_ok(), "to go on once it is back");
        assert!(
            !trial.at("place").exists(),
            "nor is another begun"
        );
    }

    #[test]
    fn a_place_is_told_without_its_password() {
        let told = [
            (
                "rest:https://me:secret@host/x",
                "rest:https://***@host/x",
            ),
            ("s3:https://host/a@b", "s3:https://host/a@b"),
            ("sftp:me@host:/x", "sftp:me@host:/x"),
            ("/mnt/x", "/mnt/x"),
        ];
        told.into_iter()
            .for_each(|(place, says)| assert_eq!(shown(place), says));
    }

    #[test]
    fn nothing_the_agent_left_keeps_a_server_from_starting() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (first, mut vault) = trial.server("first", None);
        let bytes = b"what a page holds";
        let hash = Hash::of(bytes);
        first.put(hash, bytes).unwrap();
        let work = trial
            .at("first")
            .canonicalize()
            .unwrap()
            .join("agent/session/work");
        let long = 960 - work.as_os_str().len();
        let deep = iter::repeat_n("d".repeat(40), long / 41)
            .fold(work.clone(), |path, name| path.join(name));
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("f"), "x").unwrap();
        let claims = File::create(work.join("claims")).unwrap();
        claims.set_len(64 << 20).unwrap();
        let held = claims.metadata().unwrap().blocks();
        vault.look(&first).unwrap();

        let key = trial.key("first");
        let name = "second".repeat(20);
        fs::create_dir(trial.at(&name)).unwrap();
        let open = Permissions::from_mode(0o755);
        fs::set_permissions(trial.at(&name), open).unwrap();
        let (second, _) = trial.server(&name, Some(&key));
        assert_eq!(second.get(hash).unwrap(), bytes);
        let found = |path: &str| {
            let path = trial.at(&name).join(path);
            fs::metadata(path).unwrap()
        };
        let holds = found("agent/session/work/claims").blocks();
        assert!(
            holds <= held,
            "no more than before: {holds}, {held}"
        );
        assert_eq!(
            found("").mode() & 0o777,
            0o700,
            "its owner's alone"
        );
    }

    #[test]
    fn a_library_has_a_vault_of_its_own() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (service, mut vault) = trial.server("server", None);
        vault.look(&service).unwrap();
        let key = trial.key("server");
        drop(Service::open(&trial.at("other")).unwrap());
        let other = trial.open("other", Some(&key));
        assert!(
            other.is_err(),
            "or one would take the other's place"
        );
    }

    #[test]
    fn a_new_machine_is_given_longer_to_list_the_copies() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let new = patience(&trial.at("new"));
        trial.server("server", None);
        assert!(new > patience(&trial.at("server")));
    }

    #[test]
    fn a_vault_out_of_reach_is_told_of_by_its_last_copy() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (service, mut vault) = trial.server("server", None);
        assert!(vault.look(&service).unwrap());
        let whole = service.hello().vaulted;
        assert!(whole.is_some());
        drop((service, vault));
        fs::rename(trial.at("place"), trial.at("away")).unwrap();
        let (service, vault) = trial.server("server", None);
        vault.attend(&service).end();
        assert_eq!(service.hello().vaulted, whole);
    }

    #[test]
    fn only_what_the_agent_left_may_be_passed_over() {
        if !ready() {
            return;
        }
        let trial = Trial::new();
        let (service, mut vault) = trial.server("server", None);
        let work = trial.at("server/agent/session/work");
        fs::create_dir_all(&work).unwrap();
        let shut = |path: &Path| {
            fs::write(path, "shut").unwrap();
            fs::set_permissions(path, Permissions::from_mode(0o000)).unwrap();
        };
        shut(&work.join("shut"));
        assert!(vault.look(&service).unwrap());
        shut(&trial.at("server/objects/shut"));
        vault.seen = None;
        assert!(vault.look(&service).is_err());
    }
}
