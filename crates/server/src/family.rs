//! # Family Module
//!
//! The processes a program starts, however they part from it: a command may
//! leave its group, or outlive what started it, so they are noted while
//! they can still be traced to it, and ended together. One left behind
//! before it was noted, its parent gone, is known by the folder it works
//! in, which only the program's commands are started in. Nothing else is
//! ever signalled: each is known by its id and by when it started, since
//! ids are used again.
//!
//! On Linux the last is not looked for: there, all that a sandbox holds ends
//! with the program it was made for, and that with the server.

use std::collections::HashMap;
use std::io;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use rustix::process::Pid;
use rustix::process::Signal;
use rustix::process::kill_process;

/* CONSTANTS */

const LISTER: &str = "/bin/ps";
/// What lists the folder each process works in, and how it is asked: by
/// lines, of the process, its parent and the folder.
const FINDER: &str = "/usr/sbin/lsof";
const FOLDERS: [&str; 5] = ["-w", "-d", "cwd", "-F", "pRn"];
/// What is asked of each process: its id, its parent's, its group's, the
/// memory it uses, in KB, and when it started.
const FIELDS: &str = "pid=,ppid=,pgid=,rss=,lstart=";

/* API STRUCTURES */

/// A program and the processes that came of it, by id, each with when it
/// started.
pub(crate) struct Family {
    members: HashMap<i32, String>,
    first: i32,
}

/* STRUCTURES */

/// A process, as the system lists it.
struct Process {
    started: String,
    memory: u64,
    parent: i32,
    group: i32,
    id: i32,
}

/* IMPLEMENTATIONS */

impl Family {
    /// The family of the program that runs as process `first`, a group of
    /// its own.
    pub(crate) fn of(first: u32) -> Self {
        Self {
            members: HashMap::new(),
            first: first as i32,
        }
    }

    /// No family yet.
    pub(crate) fn none() -> Self {
        Self {
            members: HashMap::new(),
            first: -1,
        }
    }

    /// How many processes of it were noted.
    pub(crate) fn count(&self) -> usize {
        self.members.len()
    }

    /// Notes the processes that have come of it, and forgets those that
    /// ended: the memory it uses, in bytes. An error, and none forgotten, if
    /// the system does not say what runs, as when it can start no more.
    pub(crate) fn note(&mut self) -> io::Result<u64> {
        let running = running()?;
        self.members.retain(|id, started| {
            let same = |p: &Process| p.id == *id && p.started == *started;
            running.iter().any(same)
        });
        loop {
            let born: Vec<(i32, String)> = running
                .iter()
                .filter(|p| !self.holds(p.id) && self.bore(p))
                .map(|p| (p.id, p.started.clone()))
                .collect();
            if born.is_empty() {
                break;
            }
            self.members.extend(born);
        }
        Ok(running
            .iter()
            .filter(|p| self.holds(p.id))
            .map(|p| p.memory)
            .sum())
    }

    /// Notes too the processes left behind that work in `folder`, those
    /// whose parent is gone, and what came of them.
    pub(crate) fn gather(&mut self, folder: &Path) {
        let found = Command::new(FINDER)
            .args(FOLDERS)
            .env_clear()
            .output();
        let found = found.map(|found| found.stdout);
        let found =
            String::from_utf8_lossy(&found.unwrap_or_default()).into_owned();
        let left = strays(&found, folder);
        let running = running()
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.parent == 1 && left.contains(&p.id))
            .map(|p| (p.id, p.started));
        self.members.extend(running);
        let _ = self.note();
    }

    /// Tells every process of it `signal`: how many there were.
    pub(crate) fn tell(&mut self, signal: Signal) -> usize {
        let _ = self.note();
        self.members
            .keys()
            .filter_map(|id| Pid::from_raw(*id))
            .filter(|id| kill_process(*id, signal).is_ok())
            .count()
    }

    fn holds(&self, id: i32) -> bool {
        self.members.contains_key(&id)
    }

    /// Whether `process` came of one of it: started by one, or in the
    /// group of one.
    fn bore(&self, process: &Process) -> bool {
        process.group == self.first
            || self.holds(process.parent)
            || self.holds(process.group)
    }
}

/* Utilities for Family */

/// The processes that `found`, a list of the folders processes work in,
/// says work in `folder`, their parent gone.
fn strays(found: &str, folder: &Path) -> Vec<i32> {
    let mut at = (0, 0);
    let mut left = Vec::new();
    found.lines().for_each(|line| {
        let (field, value) = line.split_at(line.len().min(1));
        match field {
            "p" => at = (value.parse().unwrap_or(0), 0),
            "R" => at.1 = value.parse().unwrap_or(0),
            "n" if at.1 == 1 && Path::new(value).starts_with(folder) => {
                left.push(at.0);
            },
            _ => {},
        }
    });
    left
}

/// Every process of the system.
fn running() -> io::Result<Vec<Process>> {
    let listed = Command::new(LISTER)
        .args(["-axo", FIELDS])
        .env_clear()
        .output()?;
    if !listed.status.success() {
        return Err(ErrorKind::Other.into());
    }
    Ok(String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter_map(read)
        .collect())
}

/// The process `line` of the list tells of.
fn read(line: &str) -> Option<Process> {
    let mut words = line.split_whitespace();
    let mut number = || words.next()?.parse::<i64>().ok();
    let (id, parent, group) = (number()?, number()?, number()?);
    let memory = number()?;
    Some(Process {
        started: words
            .collect::<Vec<&str>>()
            .join(" "),
        memory: memory.unsigned_abs() << 10,
        parent: parent as i32,
        group: group as i32,
        id: id as i32,
    })
}

#[cfg(test)]
mod test {
    use super::*;

    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    use std::thread;
    use std::time::Duration;
    use std::time::Instant;

    use tempfile::tempdir;

    #[test]
    fn a_process_left_behind_is_known_by_its_folder() {
        if !Path::new(FINDER).exists() {
            return;
        }
        let dir = tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let left = Command::new("/bin/sh")
            .args(["-c", "(sleep 300 >/dev/null 2>&1 &)"])
            .current_dir(&folder)
            .process_group(0)
            .status();
        assert!(left.unwrap().success());
        let mut family = Family::none();
        assert_eq!(
            family.note().unwrap(),
            0,
            "nothing traces it to the program"
        );
        family.gather(&folder.join("elsewhere"));
        assert!(family.members.is_empty());
        family.gather(&folder);
        assert_eq!(family.tell(Signal::KILL), 1);
    }

    #[test]
    fn a_process_that_leaves_its_group_ends_with_its_family() {
        let script = "set -m; sleep 300 & sleep 301 & wait";
        let mut child = Command::new("/bin/bash")
            .args(["-c", script])
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .unwrap();
        let mut family = Family::of(child.id());
        let since = Instant::now();
        while family.members.len() < 3 {
            family.note().unwrap();
            assert!(since.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(50));
        }
        assert!(family.note().unwrap() > 0, "they use some memory");
        let groups = running()
            .unwrap()
            .into_iter()
            .filter(|p| family.holds(p.id) && p.id == p.group);
        assert_eq!(groups.count(), 3, "each in a group of its own");
        assert_eq!(family.tell(Signal::KILL), 3);
        child.wait().unwrap();
        thread::sleep(Duration::from_millis(200));
        assert_eq!(family.tell(Signal::KILL), 0, "all ended");
    }
}
