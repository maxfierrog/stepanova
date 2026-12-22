//! # Wi-Fi Module
//!
//! The Wi-Fi networks in reach and those known, as the system's own network
//! service has them, and joining one: all through its command, `nmcli`. The
//! service keeps what was joined, its password with it, for the stock
//! interface and Stepanova alike, and joins it again by itself, as it does
//! the one it was on when joining another fails. Every call may take
//! seconds, so none is made on the app's thread.

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::process::Command;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use crate::os::log::say;

/* CONSTANTS */

const TOOL: &str = "nmcli";
/// Asks it which network each device is on.
const DEVICES: [&str; 4] = ["-t", "-f", "TYPE,STATE,CONNECTION", "device"];
/// How many seconds joining a network may take.
const LIMIT: &str = "30";
/// What the service's refusal holds when a password is wrong.
const WRONG: [&str; 2] = ["Secrets were required", "wireless-security"];
/// What the service calls a network's password.
const SECRET: &str = "802-11-wireless-security.psk";
/// How often a network being joined is checked on.
const POLL: Duration = Duration::from_millis(100);
/// The number of the join asked for last, which every other makes way for.
static LAST: AtomicU32 = AtomicU32::new(0);
/// Held while a network is being joined or forgotten, one at a time.
static TURN: Mutex<()> = Mutex::new(());

/* ENUMERATIONS */

/// How the tablet stands with the network it is on, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Stand {
    Joining,
    Joined,
    #[default]
    Apart,
}

/// Why a network was not joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// It wants another password.
    Password,
    /// It did not answer in time, or at all.
    Silence,
    /// It wants to know who asks, which it cannot be told here.
    Account,
}

/// What a network asks for before it lets the tablet on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Lock {
    Password,
    /// A user name, and more, as companies' and universities' do.
    Account,
    #[default]
    Open,
}

/// What can be asked of the network service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Errand {
    /// To forget the network of this name, and its password.
    Forget(String),
    Join(Bid),
    /// To say what is in reach.
    Look,
}

/* API STRUCTURES */

/// A network in reach: how strong it is, of 100, what it asks for, and
/// whether the tablet knows it, and so what it asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Network {
    pub(crate) name: String,
    pub(crate) strength: u8,
    pub(crate) known: bool,
    pub(crate) lock: Lock,
}

/// A network to join, with `password` if it is given one, or as it is
/// known. Its number is above those of all asked for before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bid {
    pub(crate) password: Option<String>,
    pub(crate) name: String,
    pub(crate) number: u32,
}

/// The networks in reach, the one the tablet is on or joining first, then
/// those it knows, the strongest first, if they were looked for at all; and
/// that one, and how it stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Air {
    pub(crate) networks: Vec<Network>,
    pub(crate) current: Option<String>,
    pub(crate) stand: Stand,
    pub(crate) looked: bool,
}

/* IMPLEMENTATIONS */

/// The network the tablet is on, at once: what is in reach is not looked
/// for.
pub(crate) fn glance() -> Result<Air> {
    Ok(read("", &ask(&DEVICES)?, None))
}

/// The networks in reach now, looked for again if that was a while ago,
/// which takes some seconds.
pub(crate) fn look() -> Result<Air> {
    let list = [
        "-t",
        "-f",
        "SSID,SIGNAL,SECURITY",
        "device",
        "wifi",
        "list",
    ];
    let seen = ask(&list)?;
    let known = ask(&["-t", "-f", "TYPE,NAME", "connection", "show"])?;
    Ok(read(&known, &ask(&DEVICES)?, Some(&seen)))
}

impl Air {
    /// Puts the network the tablet is on or joining first, then those it
    /// knows, the strongest first.
    pub(crate) fn rank(&mut self) {
        let current = self.current.as_ref();
        self.networks
            .sort_by_key(|network| {
                let on = Some(&network.name) == current;
                Reverse((on, network.known, network.strength))
            });
    }
}

/// Joins the network `bid` names. One joined later cuts this short. A
/// network not known before and not joined is forgotten, rather than tried
/// again and again with a wrong password; one known gets back the password
/// it had.
pub(crate) fn join(bid: &Bid) -> Result<(), Refusal> {
    LAST.fetch_max(bid.number, Ordering::Relaxed);
    let _turn = TURN
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let name = bid.name.as_str();
    let known = ask(&["-t", "-f", "TYPE,NAME", "connection", "show"])
        .is_ok_and(|listed| names(&listed).contains(&bid.name));
    let up = ["-w", LIMIT, "connection", "up", "id", name];
    let connect = ["-w", LIMIT, "device", "wifi", "connect", name];
    let joined = match (known, bid.password.as_deref()) {
        (true, None) => press(&up, bid.number),
        (true, Some(word)) => renew(name, word, || press(&up, bid.number)),
        (false, None) => press(&connect, bid.number),
        (false, Some(word)) => press(
            &[&connect[..], &["password", word]].concat(),
            bid.number,
        ),
    };
    joined.map_err(|e| {
        if !known {
            let _ = ask(&["connection", "delete", "id", name]);
        }
        say!("wifi: {e:#}");
        refused(&format!("{e:#}"))
    })
}

/// Forgets the network `name`, and its password: if the tablet is on it, it
/// leaves it.
pub(crate) fn forget(name: &str) -> Result<()> {
    let _turn = TURN
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    ask(&["connection", "delete", "id", name]).map(drop)
}

/* Utilities for look, join, and forget */

/// Has `nmcli` do `words` for join `number`, unless one asked for later
/// cuts it short.
fn press(words: &[&str], number: u32) -> Result<()> {
    let late = || LAST.load(Ordering::Relaxed) != number;
    if late() {
        bail!("Another network was asked for.");
    }
    let mut child = Command::new(TOOL)
        .env("LC_ALL", "C")
        .args(words)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("The network service cannot be asked.")?;
    while child.try_wait()?.is_none() {
        if late() {
            child.kill()?;
        }
        thread::sleep(POLL);
    }
    let said = child.wait_with_output()?;
    match said.status.success() {
        false => bail!("{}", String::from_utf8_lossy(&said.stderr).trim()),
        true => Ok(()),
    }
}

/// Tries `join` with `word` as the password of the network `name`, which
/// is known: if that fails, it has the one it had.
fn renew(name: &str, word: &str, join: impl Fn() -> Result<()>) -> Result<()> {
    let show = [
        "-s",
        "-e",
        "no",
        "-g",
        SECRET,
        "connection",
        "show",
    ];
    let had = ask(&[&show[..], &["id", name]].concat())?;
    let change = ["connection", "modify", "id", name, SECRET];
    let set = |word: &str| ask(&[&change[..], &[word]].concat());
    set(word)
        .and_then(|_| join())
        .inspect_err(|_| {
            let had = had
                .strip_suffix('\n')
                .unwrap_or(&had);
            let _ = set(had);
        })
}

/// What `nmcli` says to `words`. Its failure never holds them, as they may
/// hold a password.
fn ask(words: &[&str]) -> Result<String> {
    let said = Command::new(TOOL)
        .env("LC_ALL", "C")
        .args(words)
        .output()
        .context("The network service cannot be asked.")?;
    if !said.status.success() {
        bail!("{}", String::from_utf8_lossy(&said.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&said.stdout).into_owned())
}

/// Why joining failed, given what the service said.
fn refused(why: &str) -> Refusal {
    match WRONG
        .iter()
        .any(|part| why.contains(part))
    {
        true => Refusal::Password,
        false => Refusal::Silence,
    }
}

/// What the service lists as `known` connections, says of each `device`,
/// and `seen` of the networks in reach, if they were looked for.
fn read(known: &str, device: &str, seen: Option<&str>) -> Air {
    let known = names(known);
    let (stand, current) = device
        .lines()
        .map(fields)
        .find(|row| {
            row.first()
                .is_some_and(|kind| kind == "wifi")
        })
        .map(|row| {
            let state = row
                .get(1)
                .map_or("", String::as_str);
            let stand = match state {
                "connected" => Stand::Joined,
                _ if state.starts_with("connecting") => Stand::Joining,
                _ => Stand::Apart,
            };
            let name = row
                .get(2)
                .filter(|name| !name.is_empty());
            (stand, name.cloned())
        })
        .unwrap_or_default();
    let mut found: BTreeMap<String, Network> = BTreeMap::new();
    seen.unwrap_or_default()
        .lines()
        .map(fields)
        .filter(|row| {
            row.first()
                .is_some_and(|name| !name.is_empty())
        })
        .for_each(|row| {
            let strength = row
                .get(1)
                .and_then(|signal| signal.parse().ok())
                .unwrap_or_default();
            let lock = row
                .get(2)
                .map_or(Lock::Open, |kinds| locked(kinds));
            let name = row[0].clone();
            let kept = found
                .entry(name.clone())
                .or_insert(Network {
                    known: known.contains(&name),
                    strength,
                    lock,
                    name,
                });
            kept.strength = kept.strength.max(strength);
        });
    let mut air = Air {
        networks: found.into_values().collect(),
        looked: seen.is_some(),
        current,
        stand,
    };
    air.rank();
    air
}

/// What a network of these `kinds` of security asks for.
fn locked(kinds: &str) -> Lock {
    match kinds {
        "" | "--" => Lock::Open,
        kinds if kinds.contains("802.1X") => Lock::Account,
        _ => Lock::Password,
    }
}

/// The names of the Wi-Fi networks among the connections `listed`.
fn names(listed: &str) -> Vec<String> {
    listed
        .lines()
        .map(fields)
        .filter(|row| {
            row.first()
                .is_some_and(|kind| kind.contains("wireless"))
        })
        .filter_map(|mut row| (row.len() > 1).then(|| row.remove(1)))
        .collect()
}

/// The fields of `line`, parted by colons; one in a field comes after a
/// backslash, as a backslash does.
fn fields(line: &str) -> Vec<String> {
    let mut chars = line.chars();
    let mut fields = vec![String::new()];
    while let Some(c) = chars.next() {
        match (c, fields.last_mut()) {
            (':', _) => fields.push(String::new()),
            ('\\', Some(field)) => field.extend(chars.next()),
            (c, Some(field)) => field.push(c),
            (_, None) => {},
        }
    }
    fields
}

#[cfg(test)]
mod test {
    use super::*;

    const KNOWN: &str = "loopback:lo\n802-11-wireless:Home\\: up\n\
        802-11-wireless:Office\n";
    const SEEN: &str = ":70:WPA2\nCafe:80:\nHome\\: up:40:WPA2\n\
        Next door:90:WPA2 WPA3\nHome\\: up:55:WPA2\nOffice:20:WPA2\n\
        Campus:10:WPA2 802.1X\n";

    #[test]
    fn networks_are_listed_once_the_ones_known_first() {
        let device = "wifi:connected:Office\nethernet:unmanaged:\n";
        let air = read(KNOWN, device, Some(SEEN));
        let listed: Vec<(&str, u8, Lock, bool)> = air
            .networks
            .iter()
            .map(|n| (n.name.as_str(), n.strength, n.lock, n.known))
            .collect();
        assert_eq!(
            listed,
            [
                ("Office", 20, Lock::Password, true),
                ("Home: up", 55, Lock::Password, true),
                ("Next door", 90, Lock::Password, false),
                ("Cafe", 80, Lock::Open, false),
                ("Campus", 10, Lock::Account, false),
            ]
        );
        assert_eq!(air.stand, Stand::Joined);
        assert_eq!(air.current.as_deref(), Some("Office"));
    }

    #[test]
    fn joining_is_told_from_joined_and_apart() {
        let stand = |device: &str| read("", device, None).stand;
        let joining = "wifi:connecting (getting IP configuration):Home\n";
        assert_eq!(stand(joining), Stand::Joining);
        assert_eq!(stand("wifi:disconnected:\n"), Stand::Apart);
        assert_eq!(stand("wifi:unavailable:\n"), Stand::Apart);
        assert_eq!(stand(""), Stand::Apart);
    }

    #[test]
    fn a_wrong_password_is_told_from_no_answer() {
        let wrong = "Error: Connection activation failed: (7) Secrets were \
            required, but not provided.";
        assert_eq!(refused(wrong), Refusal::Password);
        let late = "Error: Timeout expired (30 seconds)";
        assert_eq!(refused(late), Refusal::Silence);
    }
}
