//! # Device Module
//!
//! Facts about the tablet for Settings: the reMarkable software release,
//! the model, the Wi-Fi and USB addresses, whether SSH is served, and the
//! space on a disk.

use libc::AF_INET;
use libc::freeifaddrs;
use libc::getifaddrs;
use libc::ifaddrs;
use libc::sockaddr_in;
use libc::statvfs;

use std::ffi::CStr;
use std::ffi::CString;
use std::fs;
use std::iter;
use std::mem;
use std::net::Ipv4Addr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use crate::os::sysfs::listed;
use crate::os::sysfs::read;

/* CONSTANTS */

const MODELS: [(&str, &str); 2] = [
    ("Chiappa", "Paper Pro Move"),
    ("Ferrari", "Paper Pro"),
];
const RELEASE: &str = "/etc/os-release";
const MODEL: &str = "/proc/device-tree/model";
/// Where the kernel lists the connections, over either kind of address, what
/// it writes for the state of one that listens, and the port of SSH.
const TABLES: &str = "/proc/net";
const KINDS: [&str; 2] = ["tcp", "tcp6"];
const LISTENS: &str = "0A";
const SHELL: u16 = 22;
const NETS: &str = "/sys/class/net";
const USB: &str = "usb0";

/* API STRUCTURES */

/// The space on a disk, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Disk {
    /// What it holds in all.
    pub(crate) size: u64,
    /// What is used.
    pub(crate) used: u64,
}

/* IMPLEMENTATIONS */

/// `bytes` as a person reads them: "781 GB", "8.4 GB", "340 MB", "12 kB", or
/// "900 B".
pub(crate) fn volume(bytes: u64) -> String {
    match bytes {
        100_000_000_000.. => format!("{} GB", bytes / 1_000_000_000),
        1_000_000_000.. => format!("{:.1} GB", bytes as f64 / 1e9),
        1_000_000.. => format!("{} MB", bytes / 1_000_000),
        1_000.. => format!("{} kB", bytes / 1_000),
        _ => format!("{bytes} B"),
    }
}

/// The space on the disk holding `path`.
pub(crate) fn disk(path: &Path) -> Option<Disk> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stats: statvfs = unsafe { mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stats) } != 0 {
        return None;
    }
    let block = stats.f_frsize;
    #[allow(clippy::useless_conversion, reason = "narrower on a Mac")]
    let [size, free] =
        [stats.f_blocks, stats.f_bfree].map(|n| u64::from(n) * block);
    Some(Disk {
        used: size.saturating_sub(free),
        size,
    })
}

/// The reMarkable software release, as "3.27.1".
pub(crate) fn release() -> Option<String> {
    let text = fs::read_to_string(RELEASE).ok()?;
    let line = text
        .lines()
        .find_map(|line| line.strip_prefix("IMG_VERSION="))?;
    let version = line.trim_matches('"');
    let parts: Vec<&str> = version
        .split('.')
        .take(3)
        .collect();
    Some(parts.join("."))
}

/// The tablet's model, as reMarkable names it.
pub(crate) fn model() -> Option<&'static str> {
    let text = fs::read_to_string(MODEL).ok()?;
    MODELS
        .iter()
        .find(|(code, _)| text.contains(code))
        .map(|(_, name)| *name)
}

/// Whether SSH is served. A server is started for each connection and gone
/// again after it, so what tells is that its port is listened on.
pub(crate) fn ssh() -> bool {
    KINDS
        .iter()
        .filter_map(|kind| read(Path::new(TABLES), kind))
        .any(|table| serves(&table, SHELL))
}

/// The IPv4 address of the wireless interface, if it has one.
pub(crate) fn address() -> Option<Ipv4Addr> {
    ipv4(&wireless()?)
}

/// The IPv4 address of the USB interface, if it has one.
pub(crate) fn usb() -> Option<Ipv4Addr> {
    ipv4(USB)
}

/// The IPv4 address of interface `name`, if it has one.
fn ipv4(name: &str) -> Option<Ipv4Addr> {
    let mut list: *mut ifaddrs = ptr::null_mut();
    if unsafe { getifaddrs(&mut list) } != 0 {
        return None;
    }
    let found = iter::successors(unsafe { list.as_ref() }, |entry| unsafe {
        entry.ifa_next.as_ref()
    })
    .filter(|entry| {
        unsafe { CStr::from_ptr(entry.ifa_name) }.to_bytes() == name.as_bytes()
    })
    .find_map(inet);
    unsafe { freeifaddrs(list) };
    found
}

/* Utilities for ssh */

/// Whether `port` is listened on, as a `table` of the kernel's connections
/// has it.
fn serves(table: &str, port: u16) -> bool {
    table.lines().any(|line| {
        let mut words = line.split_whitespace().skip(1);
        let here = words
            .next()
            .and_then(|at| at.rsplit_once(':'));
        let on =
            here.is_some_and(|(_, at)| u16::from_str_radix(at, 16) == Ok(port));
        on && words.nth(1) == Some(LISTENS)
    })
}

/* Utilities for address */

fn wireless() -> Option<String> {
    let dir = listed(NETS)
        .into_iter()
        .find(|dir| dir.join("wireless").exists())?;
    Some(
        dir.file_name()?
            .to_str()?
            .to_owned(),
    )
}

/// The IPv4 address `entry` holds, if it holds one.
fn inet(entry: &ifaddrs) -> Option<Ipv4Addr> {
    let addr = unsafe { entry.ifa_addr.as_ref() }?;
    if i32::from(addr.sa_family) != AF_INET {
        return None;
    }
    let addr = unsafe { &*(entry.ifa_addr as *const sockaddr_in) };
    Some(Ipv4Addr::from(u32::from_be(addr.sin_addr.s_addr)))
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn facts_do_not_fail_off_the_tablet() {
        let _ = (release(), model(), ssh(), address());
    }

    #[test]
    fn ssh_is_served_whether_or_not_anyone_is_connected() {
        let head = "  sl  local_address  remote_address  st tx_queue\n";
        let any = "00000000000000000000000000000000";
        let row = |port: &str, state: &str| {
            format!("{head}   1: {any}:{port} {any}:0000 {state} 00000000\n")
        };
        assert!(serves(&row("0016", "0A"), 22), "listened on");
        assert!(!serves(&row("0016", "01"), 22), "only connected");
        assert!(!serves(&row("0035", "0A"), 22), "something else");
        assert!(!serves(head, 22));
    }
}
