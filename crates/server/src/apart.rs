//! # Apart Module
//!
//! Work on what nobody vouches for, such as a book, a file from the web or a
//! drawing an agent wrote, done by a program of its own: what is made to
//! take all the memory there is, or to go on for ever, ends that program and
//! nothing else. It is given what to work on, then asked one thing after
//! another, and answers each, in a line of JSON. Most are this program, run
//! again for one [`Task`].

use std::env;
use std::fs;
use std::io;
use std::io::BufRead;
use std::io::BufReader;
use std::io::Read;
use std::io::Write;
use std::io::stdin;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::process::exit;
use std::sync::OnceLock;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;
use std::time::Instant;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use rustix::process::Pid;
use rustix::process::Signal;
use rustix::process::kill_process_group;
use serde_json::Value;
use serde_json::json;

use crate::confine::sealed;
use crate::copier;
use crate::family::Family;
use crate::folder;
use crate::log;
use crate::opener;
use crate::sketch;
use crate::sketch::Script;

/* CONSTANTS */

/// How often it is looked at what the program takes.
const STEP: Duration = Duration::from_millis(100);
/// What a line starts with that is an answer, and what an answer that says
/// why there is none has that under.
const MARK: &str = "done: ";
const FAULT: &str = "fault";
/// What a program run so finds in its environment: it runs no other.
const APART: &str = "STEPANOVA_APART";
/// The test that does what this program does, as the tests have no program
/// to run but themselves: it finds its task under the name after it.
const TEST: &str = "apart::test::does_what_it_is_given";
const GIVEN: &str = "GIVEN";
const BOOK: &str = "book";
const COPIES: &str = "copy";
/// Where a program tells Linux how soon to end it when memory runs out.
const YIELDS: &str = "/proc/self/oom_score_adj";
/// The copy of this program, once [`settle`] has made it.
static COPY: OnceLock<PathBuf> = OnceLock::new();

/* TYPE ALIASES */

/// The most memory a program may take, in bytes, and how long an answer.
pub(crate) type Limits = (u64, Duration);

/* ENUMERATIONS */

/// What this program does apart.
#[derive(Clone, Copy)]
pub enum Task {
    /// Draws what is written so.
    Draw(Script),
    /// Reads a PDF or an EPUB.
    Book,
    /// Draws a document as a file.
    Copy,
}

/* API STRUCTURES */

/// A program that works apart: started when it is first asked something, and
/// again after it was ended for taking too much.
pub(crate) struct Aide {
    running: Option<Running>,
    command: Command,
    given: Vec<u8>,
    limits: Limits,
}

/* STRUCTURES */

/// The program as it runs, with what it is told as it reads it, and the
/// lines it answers as they come; and when it was looked at last.
struct Running {
    answers: Receiver<String>,
    input: Sender<Vec<u8>>,
    looked: Instant,
    family: Family,
    child: Child,
}

/* IMPLEMENTATIONS */

impl Task {
    /// What it is called.
    fn name(self) -> &'static str {
        match self {
            Task::Draw(script) => script.name(),
            Task::Copy => COPIES,
            Task::Book => BOOK,
        }
    }

    /// Does the task called `name`, for the server that asks.
    pub fn attend(name: &str) -> Result<()> {
        yielding();
        match Script::named(name) {
            Some(script) => sketch::attend(script),
            None if name == COPIES => copier::attend(),
            None if name == BOOK => opener::attend(),
            None => bail!("There is no such task: {name}."),
        }
    }
}

/// Has what is run apart from now on be a copy of this program in `dir`:
/// another installed in its place may answer otherwise.
pub fn settle(dir: &Path) {
    match copied(dir) {
        Err(e) => log(format_args!("no copy of the program: {e}")),
        Ok(path) => drop(COPY.set(path)),
    }
}

/// A copy of this program in `dir`.
pub(crate) fn copied(dir: &Path) -> io::Result<PathBuf> {
    let path = dir.join(folder::APART);
    let new = path.with_extension("new");
    fs::copy(env::current_exe()?, &new)?;
    fs::rename(new, &path)?;
    Ok(path)
}

impl Aide {
    /// The program `command` runs, given `given` before it is asked.
    pub(crate) fn new(
        mut command: Command,
        given: Vec<u8>,
        limits: Limits,
    ) -> Self {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0);
        Self {
            running: None,
            command,
            limits,
            given,
        }
    }

    /// This program, at `task` on `bytes`.
    pub(crate) fn at(task: Task, bytes: &[u8], limits: Limits) -> Result<Self> {
        if env::var_os(APART).is_some() {
            bail!("It is apart already.");
        }
        let program = match COPY.get() {
            None => env::current_exe()?.canonicalize()?,
            Some(copy) => copy.clone(),
        };
        let mut command = sealed(&program, &program)
            .unwrap_or_else(|| Command::new(&program));
        command.env_clear().env(APART, "1");
        match cfg!(test) {
            true => command
                .args([TEST, "--exact", "--ignored", "--nocapture"])
                .env(GIVEN, task.name()),
            false => command.args(["apart", task.name()]),
        };
        let size = (bytes.len() as u64).to_le_bytes();
        Ok(Self::new(
            command,
            [&size, bytes].concat(),
            limits,
        ))
    }

    /// What it answers to `question`; an error if it says why it cannot, or
    /// ends, or takes more than it may and is ended.
    pub(crate) fn ask(&mut self, question: &Value) -> Result<Value> {
        let mut running = match self.running.take() {
            None => Running::of(&mut self.command, &self.given)
                .inspect_err(|e| log(format_args!("not started: {e:#}")))?,
            Some(running) => running,
        };
        let answer = running.ask(question, self.limits)?;
        self.running = Some(running);
        match answer[FAULT].as_str() {
            Some(why) => bail!("{why}"),
            None => Ok(answer),
        }
    }

    /// Whether it was ended, or never started.
    pub(crate) fn ended(&self) -> bool {
        self.running.is_none()
    }
}

impl Running {
    fn of(command: &mut Command, given: &[u8]) -> Result<Self> {
        let mut child = command.spawn()?;
        let pipes = child
            .stdin
            .take()
            .zip(child.stdout.take());
        let (mut into, output) = pipes.context("It has no pipes.")?;
        let family = Family::of(child.id());
        let (told, answers) = channel();
        thread::spawn(move || {
            BufReader::new(output)
                .lines()
                .map_while(Result::ok)
                .filter_map(|line| Some(line.split_once(MARK)?.1.to_owned()))
                .try_for_each(|answer| told.send(answer))
        });
        let (input, words) = channel::<Vec<u8>>();
        thread::spawn(move || {
            words
                .iter()
                .try_for_each(|words| into.write_all(&words))
        });
        input.send(given.to_vec())?;
        Ok(Self {
            looked: Instant::now(),
            answers,
            family,
            input,
            child,
        })
    }

    /// What it answers to `question`. However soon that comes, what it takes
    /// is looked at every [`STEP`], as many small answers add up.
    fn ask(
        &mut self,
        question: &Value,
        (memory, time): Limits,
    ) -> Result<Value> {
        let _ = self
            .input
            .send(format!("{question}\n").into());
        let since = Instant::now();
        loop {
            let answer = self.answers.recv_timeout(STEP);
            if answer == Err(RecvTimeoutError::Disconnected) {
                bail!("It ended without a word.");
            }
            if answer.is_err() && since.elapsed() > time {
                bail!("It takes too much time.");
            }
            if self.looked.elapsed() >= STEP {
                if self.family.note()? > memory {
                    bail!("It takes too much memory.");
                }
                self.looked = Instant::now();
            }
            if let Ok(answer) = answer {
                return Ok(serde_json::from_str(&answer)?);
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let group = Pid::from_child(&self.child);
        let _ = kill_process_group(group, Signal::KILL);
        let _ = self.child.wait();
    }
}

/* Utilities for Task */

/// Has the system end this program before the server, should memory run out.
fn yielding() {
    if cfg!(target_os = "linux") {
        let _ = fs::write(YIELDS, "1000");
    }
}

/// What the program was given to work on.
pub(crate) fn given() -> Result<Vec<u8>> {
    let mut size = [0; 8];
    stdin().read_exact(&mut size)?;
    let mut bytes = Vec::new();
    stdin()
        .take(u64::from_le_bytes(size))
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Answers whatever the program is asked as `answer` does. Once it can be
/// asked no more it ends, even in the middle of an answer, as whoever asked is
/// gone.
pub(crate) fn answer(answer: impl Fn(&Value) -> Result<Value>) -> Result<()> {
    let (asked, questions) = channel();
    thread::spawn(move || {
        let _ = stdin()
            .lines()
            .map_while(Result::ok)
            .try_for_each(|line| asked.send(line));
        exit(0);
    });
    questions
        .iter()
        .try_for_each(|line: String| {
            let question = serde_json::from_str(&line)?;
            let said = answer(&question)
                .unwrap_or_else(|why| json!({ FAULT: format!("{why:#}") }));
            println!("{MARK}{said}");
            Ok(())
        })
}

#[cfg(test)]
mod test {
    use super::*;

    use std::convert::identity;
    use std::iter;

    use stepanova_pdf::pack::swelling;

    #[test]
    #[ignore = "it is run by the others, as a program of its own"]
    fn does_what_it_is_given() {
        Task::attend(&env::var(GIVEN).unwrap()).unwrap();
    }

    #[test]
    fn a_program_that_takes_too_much_is_ended_and_started_again() {
        let ask = |script: &str, limits| {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            let mut aide = Aide::new(command, Vec::new(), limits);
            let first = aide.ask(&Value::Null);
            let why = first.map_err(|why| why.to_string());
            (why, aide.ended(), aide.ask(&Value::Null).is_ok())
        };
        let (much, wait) = (u64::MAX, Duration::from_secs(5));
        let (why, ended, _) = ask("sleep 30", (much, Duration::ZERO));
        assert_eq!(
            (why.unwrap_err().as_str(), ended),
            ("It takes too much time.", true)
        );
        let (why, ended, _) = ask("sleep 30", (0, wait));
        assert_eq!(
            (why.unwrap_err().as_str(), ended),
            ("It takes too much memory.", true)
        );
        let (why, ..) = ask("true", (much, wait));
        assert!(why.is_err(), "it said nothing");
        let once = "read x; echo noise; echo 'done: 1'; read x; echo 'done: 2'";
        let (said, ended, again) = ask(once, (much, wait));
        assert_eq!((said, ended, again), (Ok(json!(1)), false, true));
    }

    #[test]
    fn a_program_that_answers_at_once_is_held_to_its_memory_too() {
        let mut command = Command::new("sh");
        command.args(["-c", "while read x; do echo 'done: 1'; done"]);
        let limits = (0, Duration::from_secs(5));
        let mut aide = Aide::new(command, Vec::new(), limits);
        assert!(
            aide.ask(&Value::Null).is_ok(),
            "not looked at yet"
        );
        thread::sleep(STEP);
        let why = aide.ask(&Value::Null).unwrap_err();
        assert_eq!(why.to_string(), "It takes too much memory.");
    }

    #[test]
    fn a_program_nobody_can_ask_any_more_ends_though_it_works() {
        let limits = (u64::MAX, Duration::from_secs(5));
        let book = swelling("Rivers end.");
        let mut aide = Aide::at(Task::Book, &book, limits).unwrap();
        let mut child = aide.command.spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        input
            .write_all(&aide.given)
            .unwrap();
        writeln!(input, "{}", json!({ "ask": "text", "part": 1 })).unwrap();
        thread::sleep(STEP);
        assert!(child.try_wait().unwrap().is_none(), "it works");
        drop(input);
        let since = Instant::now();
        let ended = iter::repeat_with(|| {
            thread::sleep(STEP);
            child.try_wait().unwrap().is_some()
        })
        .take_while(|_| since.elapsed() < Duration::from_secs(5))
        .any(identity);
        let _ = child.kill();
        let _ = child.wait();
        assert!(ended);
    }

    #[test]
    fn a_program_that_reads_nothing_is_ended_in_time() {
        let mut command = Command::new("/bin/sleep");
        command.arg("8");
        let limits = (u64::MAX, Duration::from_millis(500));
        let mut aide = Aide::new(command, vec![0; 1 << 20], limits);
        let since = Instant::now();
        assert!(aide.ask(&json!("what?")).is_err());
        assert!(since.elapsed() < Duration::from_secs(4));
    }
}
