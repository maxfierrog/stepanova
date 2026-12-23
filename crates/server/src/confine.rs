//! # Confine Module
//!
//! The sandbox the program that answers runs in, with every command it
//! runs: macOS's own, which the system holds the whole tree of processes
//! to. What it reads may be written by anyone and may try to give it
//! orders, so it is held to what it needs whatever it is told: it writes in
//! the session's folder and the job's own alone, and can move neither; it
//! reads those and the system's programs, and nothing of the user's or the
//! library's; it reaches one port of this computer, the job's gate, and no
//! network; and it sees and signals no process but its own.

use std::ffi::OsString;
use std::path::Path;

/* CONSTANTS */

/// The program that starts another in a sandbox.
pub(crate) const SANDBOX: &str = "/usr/bin/sandbox-exec";

/// Where the programs a confined command finds are, first to last.
pub(crate) const PATH: &str = "/Library/Developer/CommandLineTools/usr/bin:\
    /opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

/// What is allowed; all else is refused. The system's own rules let a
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
(allow pseudo-tty)
(allow file-ioctl file-read* file-write-data
    (literal "/dev/ptmx")
    (literal "/dev/tty")
    (regex #"^/dev/ttys[0-9]+$"))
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
    /// The gate's port.
    pub(crate) port: u16,
}

/* IMPLEMENTATIONS */

impl Bounds<'_> {
    /// What [`SANDBOX`] is told, before the program it is to start. Paths
    /// must be whole, with no link in them: the system compares them as
    /// they are.
    pub(crate) fn arguments(&self) -> Vec<OsString> {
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
}

/// Whether this system has the sandbox.
pub fn able() -> bool {
    cfg!(target_os = "macos") && Path::new(SANDBOX).is_file()
}
