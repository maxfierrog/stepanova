//! # Apart Module
//!
//! Work on what nobody vouches for, such as a file from the web or a drawing
//! an agent wrote, done by a program of its own, which is this one run
//! again: what is made to take all the memory there is, or to go on for
//! ever, ends that program and nothing else.

use std::env;
use std::io::Read;
use std::io::Write;
use std::io::stdin;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::process::Stdio;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;
use std::time::Instant;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use serde_json::Value;

use crate::family::Family;

/* CONSTANTS */

/// How often it is looked at what the program takes.
const STEP: Duration = Duration::from_millis(100);
/// What the line starts with that says what became of the work.
const MARK: &str = "done: ";
/// What a program run so finds in its environment: it runs no other.
const APART: &str = "STEPANOVA_APART";

/* API STRUCTURES */

/// Work of one kind.
#[derive(Clone, Copy)]
pub(crate) struct Chore<'a> {
    /// What the program is to be run with.
    pub(crate) args: [&'a str; 2],
    /// The test that does the same, as the tests have no program to run but
    /// themselves: it finds the second of those in `GIVEN`.
    pub(crate) test: &'static str,
    /// The most memory it may take, in bytes.
    pub(crate) memory: u64,
    /// How long it may take.
    pub(crate) time: Duration,
}

/* IMPLEMENTATIONS */

impl Chore<'_> {
    /// What the program says of `bytes`, given on its standard input;
    /// nothing if it ends without a word.
    pub(crate) fn done(&self, bytes: Vec<u8>) -> Result<Option<Value>> {
        let mut child = self
            .command()?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;
        let pipes = child
            .stdin
            .take()
            .zip(child.stdout.take());
        let (mut input, mut output) = pipes.context("It has no pipes.")?;
        let (told, heard) = channel();
        thread::spawn(move || input.write_all(&bytes));
        thread::spawn(move || {
            let mut said = String::new();
            let _ = output.read_to_string(&mut said);
            told.send(said)
        });
        let (mut family, since) = (Family::of(child.id()), Instant::now());
        let said = loop {
            if since.elapsed() > self.time {
                break Err("time");
            }
            if family.note() > self.memory {
                break Err("memory");
            }
            match heard.recv_timeout(STEP) {
                Err(RecvTimeoutError::Disconnected) => break Ok(String::new()),
                Err(RecvTimeoutError::Timeout) => {},
                Ok(said) => break Ok(said),
            }
        };
        let _ = child.kill();
        let _ = child.wait();
        let said = match said {
            Err(what) => bail!("It takes too much {what}."),
            Ok(said) => said,
        };
        Ok(said
            .lines()
            .find_map(|line| line.split_once(MARK))
            .and_then(|(_, said)| serde_json::from_str(said).ok()))
    }

    /// The program.
    fn command(&self) -> Result<Command> {
        if env::var_os(APART).is_some() {
            bail!("It is apart already.");
        }
        let mut command = Command::new(env::current_exe()?);
        command.env_clear().env(APART, "1");
        match cfg!(test) {
            true => command
                .args([self.test, "--exact", "--ignored", "--nocapture"])
                .env("GIVEN", self.args[1]),
            false => command.args(self.args),
        };
        Ok(command)
    }
}

/// What the program was given on its standard input.
pub(crate) fn given() -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    stdin().read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Says `said` where [`Chore::done`] hears it.
pub(crate) fn say(said: &Value) {
    println!("{MARK}{said}");
}
