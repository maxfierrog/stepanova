//! # Wi-Fi Module
//!
//! The Wi-Fi networks in reach and those known, as the system's own network
//! service has them, and joining one: all through its command, `nmcli`. The
//! service keeps what was joined, its password with it, for the stock
//! interface and Stepanova alike, and joins it again by itself. Every call
//! may take seconds, so none is made on the app's thread.

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::process::Command;

use crate::os::log::say;

/* CONSTANTS */

const TOOL: &str = "nmcli";
/// How many seconds joining a network may take.
const LIMIT: &str = "30";
/// What the service's refusal holds when a password is wrong.
const WRONG: [&str; 2] = ["Secrets were required", "wireless-security"];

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
}

/* API STRUCTURES */

/// A network in reach: how strong it is, of 100, whether it asks for a
/// password, and whether the tablet knows it, and so its password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Network {
    pub(crate) name: String,
    pub(crate) strength: u8,
    pub(crate) secured: bool,
    pub(crate) known: bool,
}

/// The networks in reach, the one the tablet is on or joining first, then
/// those it knows, the strongest first; and that one, and how it stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Air {
    pub(crate) networks: Vec<Network>,
    pub(crate) current: Option<String>,
    pub(crate) stand: Stand,
}

/* IMPLEMENTATIONS */

/// The networks in reach now, looked for again if that was a while ago.
pub(crate) fn look() -> Result<Air> {
    let known = ask(&["-t", "-f", "TYPE,NAME", "connection", "show"])?;
    let device = ask(&["-t", "-f", "TYPE,STATE,CONNECTION", "device"])?;
    let list = [
        "-t",
        "-f",
        "SSID,SIGNAL,SECURITY",
        "device",
        "wifi",
        "list",
    ];
    Ok(read(&known, &device, &ask(&list)?))
}

/// Joins the network `name`, with `password` if it is given one, or as it
/// is known. A network not known before and not joined is forgotten, rather
/// than tried again and again with a wrong password.
pub(crate) fn join(name: &str, password: Option<&str>) -> Result<(), Refusal> {
    let known = ask(&["-t", "-f", "TYPE,NAME", "connection", "show"])
        .is_ok_and(|listed| names(&listed).contains(&name.to_owned()));
    let up = ["-w", LIMIT, "connection", "up", "id", name];
    let connect = ["-w", LIMIT, "device", "wifi", "connect", name];
    let joined = match (known, password) {
        (true, None) => ask(&up),
        (true, Some(word)) => {
            let change = ["connection", "modify", "id", name];
            ask(&[&change[..], &["wifi-sec.psk", word]].concat())
                .and_then(|_| ask(&up))
        },
        (false, None) => ask(&connect),
        (false, Some(word)) => {
            ask(&[&connect[..], &["password", word]].concat())
        },
    };
    joined.map(drop).map_err(|e| {
        if !known {
            let _ = ask(&["connection", "delete", "id", name]);
        }
        say!("wifi: {e:#}");
        refused(&format!("{e:#}"))
    })
}

/* Utilities for look and join */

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
/// and `seen` of the networks in reach.
fn read(known: &str, device: &str, seen: &str) -> Air {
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
    seen.lines()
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
            let secured = row
                .get(2)
                .is_some_and(|kinds| !kinds.is_empty());
            let name = row[0].clone();
            let kept = found
                .entry(name.clone())
                .or_insert(Network {
                    known: known.contains(&name),
                    strength,
                    secured,
                    name,
                });
            kept.strength = kept.strength.max(strength);
        });
    let mut networks: Vec<Network> = found.into_values().collect();
    networks.sort_by_key(|network| {
        let on = Some(&network.name) == current.as_ref();
        Reverse((on, network.known, network.strength))
    });
    Air {
        networks,
        current,
        stand,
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
        Next door:90:WPA2 WPA3\nHome\\: up:55:WPA2\nOffice:20:WPA2\n";

    #[test]
    fn networks_are_listed_once_the_ones_known_first() {
        let device = "wifi:connected:Office\nethernet:unmanaged:\n";
        let air = read(KNOWN, device, SEEN);
        let listed: Vec<(&str, u8, bool, bool)> = air
            .networks
            .iter()
            .map(|n| (n.name.as_str(), n.strength, n.secured, n.known))
            .collect();
        assert_eq!(
            listed,
            [
                ("Office", 20, true, true),
                ("Home: up", 55, true, true),
                ("Next door", 90, true, false),
                ("Cafe", 80, false, false),
            ]
        );
        assert_eq!(air.stand, Stand::Joined);
        assert_eq!(air.current.as_deref(), Some("Office"));
    }

    #[test]
    fn joining_is_told_from_joined_and_apart() {
        let stand = |device: &str| read("", device, "").stand;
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
