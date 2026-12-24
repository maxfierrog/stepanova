//! # Confine Module
//!
//! The sandbox the program that answers runs in, with every command it
//! runs, which the system holds the whole tree of processes to. What it
//! reads may be written by anyone and may try to give it orders, so it is
//! held to what it needs whatever it is told: it writes in the session's
//! folder and the job's own alone, and can move neither; it reads those and
//! the system's programs, and nothing of the user's or the library's; it
//! reaches the job's gate, and no network; it sees and signals no process
//! but its own; and it opens no terminal, as what is typed in one could be
//! read there, or typed for its user.
//!
//! On macOS the sandbox is the system's own, and the gate a port of this
//! computer. On Linux it is bubblewrap's, which gives the program a system
//! of its own with nothing in it but what is put there: no network at all,
//! so that socat, inside, carries what comes to a port there to the gate's
//! socket. What it asks of the system itself goes through a filter (see the
//! Filter module).

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::process::Stdio;

use anyhow::Result;
#[cfg(target_os = "linux")]
use stepanova_core::objects::replace;

#[cfg(target_os = "linux")]
use crate::filter::filter;

/* CONSTANTS */

/// Whether this system is Linux, and otherwise macOS.
pub(crate) const LINUX: bool = cfg!(target_os = "linux");

/// The program that starts another in a sandbox, by the system.
const SANDBOX: &str = "/usr/bin/sandbox-exec";
const BUBBLE: &str = "bwrap";

/// Where the programs a confined command finds are, first to last.
pub(crate) const PATH: &str = match LINUX {
    true => "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
    false => {
        "/Library/Developer/CommandLineTools/usr/bin:/opt/homebrew/bin:\
         /usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
    },
};

/// The port the gate has inside a sandbox that has a network of its own, and
/// where its socket is there.
pub(crate) const DOOR: u16 = 7831;
const SOCKET: &str = "/run/gate";
/// The socket itself, in the job's own folder.
pub(crate) const GATE: &str = "gate";
/// What starts bubblewrap, given the filter's file and what to tell it.
const FILTERED: &str = r#"exec 9<"$0" && exec bwrap --seccomp 9 "$@""#;
/// The filter's file, in the session's folder, which no sandbox shows.
const FILTER: &str = "filter";
/// What a shell does first in such a sandbox: it has the system end what
/// runs here, before the server, should memory run out, and opens the gate.
const OPENING: &str = "echo 1000 >/proc/self/oom_score_adj; \
    socat TCP-LISTEN:7831,bind=127.0.0.1,fork,reuseaddr \
    UNIX-CONNECT:/run/gate >/dev/null 2>&1 & ";
/// What bubblewrap keeps from what it starts: all of the system it can, and
/// the making of sandboxes within; it ends with the server.
const APART: [&str; 5] = [
    "--unshare-all",
    "--unshare-user",
    "--disable-userns",
    "--die-with-parent",
    "--new-session",
];
/// What it lets it read: the system's programs, and what they need to know
/// of the system, as far as each is there.
const SYSTEM: [&str; 17] = [
    "/usr",
    "/bin",
    "/lib",
    "/lib32",
    "/lib64",
    "/sbin",
    "/etc/ld.so.conf.d",
    "/etc/ld.so.cache",
    "/etc/ld.so.conf",
    "/etc/alternatives",
    "/etc/ca-certificates",
    "/etc/nsswitch.conf",
    "/etc/localtime",
    "/etc/passwd",
    "/etc/fonts",
    "/etc/group",
    "/etc/ssl",
];
/// The rest of what it starts with: processes and devices of its own, and
/// what memory it may use as files, in bytes.
const OWN: [&str; 10] = [
    "--proc",
    "/proc",
    "--dev",
    "/dev",
    "--size",
    "268435456",
    "--tmpfs",
    "/dev/shm",
    "--remount-ro",
    "/dev",
];

/// What macOS allows; all else is refused. The system's own rules let a
/// process read others' arguments and environment, the server's key among
/// them, so they are refused again after them.
const PROFILE: &str = r#"
(version 1)
(deny default)
(import "system.sb")
(deny sysctl-read (sysctl-name-prefix "kern.proc"))
(deny process-info*)
(allow process-info* (target same-sandbox))
(allow signal (target same-sandbox))
(allow process-fork process-exec)
(allow ipc-posix-sem)
(allow file-read-metadata file-test-existence
    (path-ancestors (param "PROGRAM"))
    (path-ancestors (param "WORK"))
    (path-ancestors (param "RUN")))
(allow file-read* file-test-existence file-map-executable
    (literal "/Library")
    (literal "/opt")
    (literal "/private")
    (literal "/private/var")
    (literal "/private/var/db/xcode_select_link")
    (literal (param "PROGRAM"))
    (subpath "/Library/Developer")
    (subpath "/Library/Frameworks")
    (subpath "/bin")
    (subpath "/opt/homebrew")
    (subpath "/private/etc")
    (subpath "/private/var/select")
    (subpath "/sbin")
    (subpath "/usr"))
(deny file-read*
    (subpath "/opt/homebrew/etc")
    (subpath "/opt/homebrew/var")
    (subpath "/usr/local/etc")
    (subpath "/usr/local/var"))
(allow file-read*
    (regex #"^/(opt/homebrew|usr/local)/etc/(openssl@?[0-9.]*|ca-certificates)(/|$)"))
(allow file-read* file-write* file-test-existence file-map-executable
    (subpath (param "WORK"))
    (subpath (param "RUN")))
(deny file-write*
    (literal (param "WORK"))
    (literal (param "RUN")))
(deny file-write-acl)
(allow network-outbound (remote ip (param "GATE")))
"#;

/* API STRUCTURES */

/// What a sandbox lets through.
pub(crate) struct Bounds<'a> {
    /// The program run, which may lie in the user's own folder.
    pub(crate) program: &'a Path,
    /// The session's folder.
    pub(crate) work: &'a Path,
    /// The job's own folder.
    pub(crate) run: &'a Path,
    /// The gate's port, on this computer.
    pub(crate) port: u16,
}

/* IMPLEMENTATIONS */

impl Bounds<'_> {
    /// The shell to run in a sandbox with these bounds, told to run
    /// `script`; what is given to it next is given to the script. Paths must
    /// be whole, with no link in them: macOS compares them as they are.
    pub(crate) fn shell(&self, script: &str) -> Result<Command> {
        let (mut command, line, script) = match LINUX {
            true => (
                self.filtered()?,
                self.bubble(),
                format!("{OPENING}{script}"),
            ),
            false => (
                Command::new(SANDBOX),
                self.rules(),
                script.to_owned(),
            ),
        };
        command
            .args(line)
            .args(["/bin/sh", "-c", &script, "sh"]);
        Ok(command)
    }

    /// Bubblewrap, its filter given, to be told the rest.
    fn filtered(&self) -> Result<Command> {
        let file = self.run.with_file_name(FILTER);
        #[cfg(target_os = "linux")]
        replace(&file, &filter())?;
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", FILTERED])
            .arg(file);
        Ok(command)
    }

    /// What macOS's sandbox is told, before the program it is to start.
    fn rules(&self) -> Vec<OsString> {
        let given = |name: &str, value: &Path| {
            let mut given = OsString::from(format!("{name}="));
            given.push(value);
            ["-D".into(), given]
        };
        let gate = format!("GATE=localhost:{}", self.port);
        let rules = ["-p".into(), PROFILE.into()];
        rules
            .into_iter()
            .chain(given("PROGRAM", self.program))
            .chain(given("WORK", self.work))
            .chain(given("RUN", self.run))
            .chain(["-D".into(), gate.into()])
            .collect()
    }

    /// What bubblewrap is told. What it does is done in turn, so that the
    /// folders it makes on the way to others can then be closed.
    fn bubble(&self) -> Vec<OsString> {
        let bind = |how: &str, from: &Path, to: &Path| {
            [how.into(), from.into(), to.into()]
        };
        let own = |path| bind("--bind", path, path);
        let system = SYSTEM
            .iter()
            .map(Path::new)
            .flat_map(|path| bind("--ro-bind-try", path, path));
        let gate = self.run.join(GATE);
        APART
            .into_iter()
            .map(OsString::from)
            .chain(system)
            .chain(OWN.into_iter().map(OsString::from))
            .chain(bind("--ro-bind", self.program, self.program))
            .chain(bind("--bind", self.run, Path::new("/tmp")))
            .chain(own(self.work))
            .chain(own(self.run))
            .chain(bind("--bind-try", &gate, Path::new(SOCKET)))
            .chain(["--remount-ro", "/", "--chdir"].map(OsString::from))
            .chain([self.work.into(), "--".into()])
            .collect()
    }
}

/// Whether this system has the sandbox, and lets this program use it.
pub fn able() -> bool {
    if !LINUX {
        return Path::new(SANDBOX).is_file();
    }
    Command::new(BUBBLE)
        .args(APART)
        .args([
            "--ro-bind",
            "/",
            "/",
            "--proc",
            "/proc",
            "socat",
            "-V",
        ])
        .env_clear()
        .env("PATH", PATH)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|ended| ended.success())
}
