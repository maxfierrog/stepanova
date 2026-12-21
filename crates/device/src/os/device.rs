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

/* CONSTANTS */

const MODELS: [(&str, &str); 2] = [
    ("Chiappa", "Paper Pro Move"),
    ("Ferrari", "Paper Pro"),
];
const RELEASE: &str = "/etc/os-release";
const MODEL: &str = "/proc/device-tree/model";
const SHELLS: [&str; 2] = ["dropbear", "sshd"];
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

/// The space on the disk holding `path`.
pub(crate) fn disk(path: &Path) -> Option<Disk> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stats: statvfs = unsafe { mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stats) } != 0 {
        return None;
    }
    let block = stats.f_frsize;
    let size = u64::from(stats.f_blocks) * block;
    let free = u64::from(stats.f_bfree) * block;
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

/// Whether an SSH server is running.
pub(crate) fn ssh() -> bool {
    let Ok(entries) = fs::read_dir("/proc") else {
        return false;
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| fs::read_to_string(entry.path().join("comm")).ok())
        .any(|name| SHELLS.contains(&name.trim()))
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

/* Utilities for address */

fn wireless() -> Option<String> {
    fs::read_dir(NETS)
        .ok()?
        .filter_map(|entry| entry.ok())
        .find(|entry| {
            entry
                .path()
                .join("wireless")
                .exists()
        })
        .and_then(|entry| {
            entry
                .file_name()
                .into_string()
                .ok()
        })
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
}
