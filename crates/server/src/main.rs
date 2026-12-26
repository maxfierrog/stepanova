//! # Server
//!
//! Entry point of the self-hosted Stepanova server: `serve` keeps the
//! library in a directory and answers devices on an address, and, with an
//! Anthropic API key in `ANTHROPIC_API_KEY`, puts sessions' questions to
//! Claude: through Claude Code, which can use tools, where that is
//! installed, and otherwise directly; or, for trying a device without
//! spending API credit, answers each with the same canned Markdown. `pair`,
//! run on the server's own computer, asks the running server for a code to
//! pair a device with, `import` files PDFs and EPUBs for the devices to pull,
//! `list` tells what the library holds, and `export` takes it out as files.

#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::future::pending;
use std::io::stdout;
use std::net::IpAddr;
use std::net::SocketAddr;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use anyhow::Context;
use anyhow::Error;
use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use anyhow::ensure;
use clap::Args;
use clap::Parser;
use clap::Subcommand;
use clap::ValueEnum;
use clap::value_parser;
use stepanova_core::VERSION;
use stepanova_core::wire::Reach;
use stepanova_core::wire::Spent;
use stepanova_server::Agent;
use stepanova_server::BUDGET;
use stepanova_server::DAILY;
use stepanova_server::Service;
use stepanova_server::agent::Prompt;
use stepanova_server::apart::Task;
use stepanova_server::apart::settle;
use stepanova_server::catalog::list;
use stepanova_server::catalog::titled;
use stepanova_server::claude::Claude;
use stepanova_server::claude::Completion;
use stepanova_server::claude::Models;
use stepanova_server::confine::able;
use stepanova_server::devices;
use stepanova_server::export::Target;
use stepanova_server::export::Told;
use stepanova_server::export::Wanted;
use stepanova_server::harness::Harness;
use stepanova_server::harness::Limits;
use stepanova_server::http;
use stepanova_server::import::Filed;
use stepanova_server::import::import;
use stepanova_server::math::MathJax;
use stepanova_server::pair::HOLDS;
use stepanova_server::pair::code;
use stepanova_server::revoke;
use stepanova_server::vault;
use stepanova_server::vault::Keeping;
use stepanova_server::vault::PLACE;
use stepanova_server::vault::Taken;
use stepanova_server::vault::Vault;
use stepanova_server::vault::copied;
use stepanova_server::vault::recovery;
use tokio::select;
use tokio::signal::ctrl_c;
use tokio::signal::unix::SignalKind;
use tokio::signal::unix::signal;

/* CONSTANTS */

const KEY: &str = "ANTHROPIC_API_KEY";
/// Where the library is kept, if no option says.
const DIR: &str = "STEPANOVA_DIR";
/// Why a server that answers every device does not start.
const OPEN: &str = "--open answers every device, so give an --address that \
                    only this computer or its own network reaches";
/// How long a canned answer takes.
const CANNED: Duration = Duration::from_secs(4);
const STEP: Duration = Duration::from_millis(100);

/// The least a question may be held to, in dollars.
const LEAST: f64 = 0.01;

/* ENUMERATIONS */

/// What answers questions.
#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Answers {
    /// Claude, asked directly: it answers, and can do nothing else.
    Direct,
    /// Claude Code, which reads the library, runs code and reads the web.
    Code,
}

/// What to do.
#[derive(Subcommand)]
enum Command {
    /// Keeps the library in `dir` and answers devices on `address`.
    Serve(Box<Serve>),
    /// Prints a code to pair a device with the server keeping its library
    /// in `dir`, running or not.
    Pair {
        /// Where the library is kept.
        #[arg(long, env = DIR)]
        dir: PathBuf,
    },
    /// Files PDFs, EPUBs and what another Stepanova exported into the library
    /// in `dir`, each as a new document, for devices to pull: a PDF titled by
    /// its file name, all else as it says itself; whether a server is running
    /// on it or not. A preset, panels, pages or a job wait in a session of
    /// their own for a tap.
    Import {
        /// Where the library is kept.
        #[arg(long, env = DIR)]
        dir: PathBuf,
        /// The space they go into, as "Math" or "Math/algebra"; it is made if
        /// it is not there. Without this they are in the library's home.
        #[arg(long, default_value = "", hide_default_value = true)]
        space: String,
        /// The PDFs, EPUBs and Stepanova files, or "-" for one piped in.
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Takes a document out of the library as a file, or several as a folder,
    /// into the folder this is run in: as it was when it last synced.
    Export(Export),
    /// Lists what the library holds: the start of each document's id, what
    /// it is, its title, the day it was made, and its tags; and what of how
    /// the tablet is set can leave with `--to stepanova`.
    List {
        /// Where the library is kept.
        #[arg(long, env = DIR)]
        dir: PathBuf,
        /// Those kept out of the library on the tablet too.
        #[arg(long)]
        hidden: bool,
        /// Only what has this title, or else all of these words in its
        /// title, its authors or its tags.
        words: Vec<String>,
    },
    /// Does what the server itself runs this program for.
    #[command(hide = true)]
    Apart {
        /// What it does.
        task: String,
    },
    /// Prints what a server on another machine starts from this one's vault
    /// with, as its environment has it: keep it where neither this machine
    /// nor the vault is.
    Recovery {
        /// Where the library is kept.
        #[arg(long, env = DIR)]
        dir: PathBuf,
    },
    /// Makes a library of its own in `dir`, a new folder, of what the one in
    /// the vault was at its last copy, such as to try things on. Nothing is
    /// paired with it, and the server keeping the vault goes on.
    Copy {
        /// Where the copy is to be kept.
        #[arg(long)]
        dir: PathBuf,
        /// Where the vault is.
        #[arg(long, env = PLACE)]
        vault: String,
    },
    /// Lists the devices paired with the server keeping its library in
    /// `dir`, by identity.
    Devices {
        /// Where the library is kept.
        #[arg(long, env = DIR)]
        dir: PathBuf,
    },
    /// Unpairs a device, as for a tablet lost: its token is refused from
    /// now on, even by the server running.
    Revoke {
        /// Where the library is kept.
        #[arg(long, env = DIR)]
        dir: PathBuf,
        /// The start of the device's identity, as `devices` lists it.
        device: String,
    },
}

/* API STRUCTURES */

/// The command line.
#[derive(Parser)]
#[command(version, about)]
struct Line {
    #[command(subcommand)]
    command: Command,
}

/* STRUCTURES */

/// Where the server keeps its library and answers, and what with.
#[derive(Args)]
struct Serve {
    /// Where the library is kept.
    #[arg(long, env = DIR)]
    dir: PathBuf,
    /// Where to keep a second copy of all of it, encrypted, that a server on
    /// any machine starts from: any place restic knows, such as
    /// `s3:https://host/bucket`, `rclone:drive:Stepanova` or a folder. If
    /// `dir` holds no library, the one there is brought to it.
    #[arg(long, env = PLACE)]
    vault: Option<String>,
    /// Where to answer, such as the USB link's address.
    #[arg(long, default_value = "127.0.0.1:7830")]
    address: SocketAddr,
    /// The model behind the strongest tier.
    #[arg(long, default_value = "claude-opus-5-6")]
    strongest: String,
    /// The model behind the balanced tier.
    #[arg(long, default_value = "claude-sonnet-5-6")]
    balanced: String,
    /// About how many tokens of a session a question reads at most: the
    /// earliest turns are left out past it.
    #[arg(long, default_value_t = BUDGET)]
    budget: u64,
    /// Keeps what the model reads cached an hour rather than five
    /// minutes: writing the cache costs more, so this pays only when
    /// questions in a session come minutes apart.
    #[arg(long)]
    long_cache: bool,
    /// Where the models answer, if not at Anthropic's own address: such
    /// as a proxy. The key is sent there.
    #[arg(long)]
    api: Option<String>,
    /// The model behind the fast tier.
    #[arg(long, default_value = "claude-haiku-5-5")]
    fast: String,
    /// Where MathJax is installed (the directory holding
    /// `node_modules/mathjax-full`), to draw the agent's formulas.
    #[arg(long)]
    mathjax: Option<PathBuf>,
    /// Answers every question with the Markdown in this file, a few
    /// seconds after it is asked, instead of asking a model.
    #[arg(long)]
    canned: Option<PathBuf>,
    /// Answers every device, paired or not: for trying a device on a
    /// link no one else is on, so only at an address of such a link.
    #[arg(long)]
    open: bool,
    /// The most tokens the tiers may spend in a day (UTC), all told, ten
    /// read from the cache counting as one; past it, questions fail until
    /// midnight. 0 sets no limit.
    #[arg(long, default_value_t = DAILY)]
    daily_tokens: u64,
    /// What answers questions. Without this, Claude Code does if it is
    /// installed: with a shell only where this system can confine it.
    #[arg(long, value_enum)]
    agent: Option<Answers>,
    #[command(flatten)]
    question: Question,
    /// Runs Claude Code with no sandbox: whatever it is asked to, and
    /// whatever a document or web page tricks it into, it does as you,
    /// with all your files, accounts and network.
    #[arg(long)]
    unconfined: bool,
}

/// What to export, and where to.
#[derive(Args)]
struct Export {
    /// Where the library is kept.
    #[arg(long, env = DIR)]
    dir: PathBuf,
    /// Where to: a file, in place of any there; a folder; or "-", for it to
    /// be redirected or piped, a folder as a tar.
    #[arg(long, short)]
    out: Option<PathBuf>,
    /// What it leaves as.
    #[arg(long, value_enum, default_value = "pdf")]
    to: Target,
    /// What it links to goes along, in the same file.
    #[arg(long)]
    linked: bool,
    /// Those kept out of the library on the tablet too.
    #[arg(long)]
    hidden: bool,
    /// Every document that matches, or all there are.
    #[arg(long)]
    all: bool,
    /// The document's title, words of its title, its authors or its tags,
    /// or the start of its id, as `list` has it.
    #[arg(required_unless_present = "all")]
    words: Vec<String>,
}

/// The most each question may take of Claude Code.
#[derive(Args)]
struct Question {
    /// The most a question may cost Claude Code, in dollars, about:
    /// near it, it is told to answer with what it has.
    #[arg(
        long = "question-dollars",
        default_value_t = Limits::USUAL.micros as f64 / 1e6,
        value_parser = dollars
    )]
    dollars: f64,
    /// The most minutes it may take over a question.
    #[arg(
        long = "question-minutes",
        default_value_t = Limits::USUAL.time.as_secs() / 60,
        value_parser = value_parser!(u64).range(1..)
    )]
    minutes: u64,
    /// The most times it may ask the model for a question.
    #[arg(
        long = "question-turns",
        default_value_t = Limits::USUAL.turns,
        value_parser = value_parser!(u32).range(1..)
    )]
    turns: u32,
}

/* IMPLEMENTATIONS */

impl Question {
    /// What a question is held to.
    fn limits(&self) -> Limits {
        Limits {
            time: Duration::from_secs(60 * self.minutes),
            micros: (self.dollars * 1e6) as u64,
            turns: self.turns,
            ..Limits::USUAL
        }
    }
}

impl Export {
    /// Exports, and says what: beside the pipe, if that is in use.
    fn export(self) -> Result<()> {
        let wanted = Wanted {
            words: self.words.join(" "),
            hidden: self.hidden,
            linked: self.linked,
            target: self.to,
            out: self.out,
            all: self.all,
        };
        let Told { missed, done } =
            wanted.export(&self.dir, &mut stdout().lock())?;
        done.iter()
            .for_each(|line| match wanted.piped() {
                false => println!("{line}"),
                true => eprintln!("{line}"),
            });
        missed
            .iter()
            .for_each(|line| eprintln!("{line}"));
        ensure!(
            missed.is_empty(),
            "{} not exported.",
            missed.len()
        );
        Ok(())
    }
}

impl Serve {
    /// Keeps the library and answers devices, until told to end, or another
    /// server keeps it: that is no failure, for nobody to start it again.
    async fn serve(self) -> Result<()> {
        ensure!(!self.open || near(self.address.ip()), OPEN);
        let vault = match self.vaulted() {
            Err(e) if e.is::<Taken>() => {
                eprintln!("stepanova-server: {e}");
                return Ok(());
            },
            vault => vault?,
        };
        let service = Service::open(&self.dir)?;
        settle(&self.dir.canonicalize()?);
        let service = match self.open {
            true => service.opened(),
            false => service,
        };
        let service = match self.agent()? {
            Some(agent) => service.answering(agent),
            None => service,
        };
        let service = match self.mathjax.map(MathJax::new) {
            Some(math) => {
                service.drawing(Arc::new(move |texs| math.draw(texs)))
            },
            None => service,
        };
        let service = Arc::new(service);
        let listener = http::bind(self.address).await?;
        if vault.is_none() {
            service.attend();
        }
        let print = service.key().fingerprint();
        println!(
            "stepanova-server {VERSION} on {}, key {print}",
            self.address
        );
        if self.open {
            println!("stepanova-server: answers every device, unpaired");
        }
        let mut keeping = vault.map(|vault| vault.attend(&service));
        let serving = http::serve(Arc::clone(&service), listener);
        select! {
            () = serving => {},
            () = taken(keeping.as_mut()) => {},
            ended = ended() => ended?,
        }
        service.halt();
        if let Some(keeping) = keeping {
            keeping.end();
        }
        Ok(())
    }

    /// The library's vault, if it is to have one, which `dir` is filled from
    /// if it holds no library.
    fn vaulted(&self) -> Result<Option<Vault>> {
        let Some(place) = &self.vault else {
            return match vault::place(&self.dir) {
                Some(place) => Err(unkept(&self.dir, &place)),
                None => Ok(None),
            };
        };
        let key = env::var(vault::KEY).ok();
        let vault = Vault::open(&self.dir, place, key)?;
        let dir = self.dir.display();
        let shown = vault::shown(place);
        println!("stepanova-server: vault at {shown}");
        println!("stepanova-server: keep what \"recovery --dir {dir}\" prints");
        Ok(Some(vault))
    }

    /// What answers questions, if anything can: the canned answer, or the
    /// models the key in the environment pays for.
    fn agent(&self) -> Result<Option<Agent>> {
        let agent = match (&self.canned, env::var(KEY)) {
            (Some(path), _) => {
                let markdown = fs::read_to_string(path)?;
                let answerer =
                    move |_: &Prompt, stop: &AtomicBool| can(&markdown, stop);
                Agent::new(Arc::new(answerer), Models::all("canned"))
            },
            (None, Ok(key)) => self.asking(key)?,
            (None, Err(_)) => {
                println!("stepanova-server: {KEY} is not set; no agent");
                return Ok(None);
            },
        };
        Ok(Some(Agent {
            daily: (self.daily_tokens > 0).then_some(self.daily_tokens),
            budget: self.budget,
            ..agent
        }))
    }

    /// The agent that puts questions to Claude, paid for by `key`: through
    /// Claude Code, unless that is not to answer or cannot run here. Says
    /// which.
    fn asking(&self, key: String) -> Result<Agent> {
        let models = Models {
            strongest: self.strongest.clone(),
            balanced: self.balanced.clone(),
            fast: self.fast.clone(),
        };
        let claude = Claude::new(key, models.clone(), self.long_cache)?;
        let claude = Arc::new(match &self.api {
            Some(base) => claude.at(base),
            None => claude,
        });
        let how = (self.question.limits(), self.reach());
        let harness = match self.agent {
            Some(Answers::Direct) => None,
            _ => Harness::find(&self.dir, Arc::clone(&claude), how)
                .inspect_err(told)
                .ok(),
        };
        if self.agent == Some(Answers::Code) && harness.is_none() {
            bail!("Claude Code was asked for, and cannot run.");
        }
        announce(harness.as_ref());
        let asked = Arc::clone(&claude);
        let answerer = move |prompt: &Prompt, stop: &AtomicBool| {
            asked.complete(prompt, stop)
        };
        Ok(Agent {
            claude: Some(claude),
            harness,
            ..Agent::new(Arc::new(answerer), models)
        })
    }

    /// What Claude Code may reach on this system.
    fn reach(&self) -> Reach {
        match (self.unconfined, able()) {
            (false, false) => Reach::Nothing,
            (false, true) => Reach::Confined,
            (true, _) => Reach::Unconfined,
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let Line { command } = Line::parse();
    match command {
        Command::Pair { dir } => {
            let code = code(&dir)?;
            let (first, last) = code.split_at(code.len() / 2);
            let holds = HOLDS.as_secs() / 60;
            println!("{first} {last}");
            println!("Type it on the tablet within {holds} minutes.");
            Ok(())
        },
        Command::Import { dir, space, files } => {
            let missed = files
                .iter()
                .filter_map(|file| filed(&dir, file, &space).err())
                .inspect(|e| eprintln!("{e:#}"))
                .count();
            match missed {
                0 => Ok(()),
                _ => bail!("{missed} of {} not imported.", files.len()),
            }
        },
        Command::Export(export) => export.export(),
        Command::List { dir, hidden, words } => {
            list(&dir, &words.join(" "), hidden)?
                .iter()
                .for_each(|line| println!("{line}"));
            Ok(())
        },
        Command::Recovery { dir } => {
            let (place, key) = recovery(&dir)?;
            println!("{PLACE}={place}");
            println!("{}={key}", vault::KEY);
            Ok(())
        },
        Command::Copy { dir, vault } => {
            let key = env::var(vault::KEY);
            let key = key.with_context(|| {
                format!("{} is not set: it opens the vault.", vault::KEY)
            })?;
            let time = copied(&dir, &vault, &key)?;
            println!("{} holds a copy, as of {time}.", dir.display());
            Ok(())
        },
        Command::Apart { task } => Task::attend(&task),
        Command::Devices { dir } => {
            let devices = devices(&dir)?;
            if devices.is_empty() {
                println!("No device is paired.");
            }
            devices
                .iter()
                .for_each(|device| println!("{device}"));
            Ok(())
        },
        Command::Revoke { dir, device } => {
            let device = revoke(&dir, &device)?;
            println!("Unpaired {device}: it is refused from now on.");
            Ok(())
        },
        Command::Serve(serve) => serve.serve().await,
    }
}

/// Waits until another server takes the library over from `keeping`, if
/// there is a vault to take it from.
async fn taken(keeping: Option<&mut Keeping>) {
    match keeping {
        Some(keeping) => keeping.taken().await,
        None => pending().await,
    }
}

/// Why the library in `dir`, which has a vault at `place`, is not served
/// without it.
fn unkept(dir: &Path, place: &str) -> Error {
    let (dir, place) = (dir.display(), vault::shown(place));
    anyhow!(
        "The library in {dir} has a vault at {place}, from which another \
         server may keep it now. Start with that vault; or, for one to try \
         things on, make a copy (see `copy`); or, to go on here without a \
         vault, remove {dir}/vault/held."
    )
}

/// Whether only what is on a link with this computer reaches `ip`, or this
/// computer itself.
fn near(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            ip.is_loopback() || ip.is_private() || ip.is_link_local()
        },
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
        },
    }
}

/// Files `file` into the library in `dir`, to go into the space `space`, and
/// says as what, and which of it has the title of another there.
fn filed(dir: &Path, file: &Path, space: &str) -> Result<()> {
    let filed = import(dir, file, space)?;
    filed.iter().for_each(
        |Filed {
             offers,
             author,
             title,
             doc,
         }| {
            let by = author.as_ref();
            let by = by.map_or(String::new(), |by| format!(", by {by}"));
            match &offers[..] {
                [] => println!("{doc} {title}{by}"),
                offers => offers.iter().for_each(|name| {
                    println!("{name}: tap it in {title:?}.");
                }),
            }
        },
    );
    filed
        .iter()
        .filter(|filed| filed.offers.is_empty())
        .try_for_each(|Filed { title, .. }| {
            if titled(dir, title)? > 1 {
                println!("You have another {title:?}.");
            }
            Ok(())
        })
}

/// The dollars `text` says, no fewer than [`LEAST`].
fn dollars(text: &str) -> Result<f64> {
    let dollars: f64 = text.parse()?;
    ensure!(dollars >= LEAST, "less than {LEAST}");
    Ok(dollars)
}

/// Waits until the server is told to end: from its terminal, or by the
/// system.
async fn ended() -> Result<()> {
    let mut stop = signal(SignalKind::terminate())?;
    let mut closed = signal(SignalKind::hangup())?;
    select! {
        told = ctrl_c() => told?,
        _ = closed.recv() => {},
        _ = stop.recv() => {},
    }
    Ok(())
}

/// Says why Claude Code cannot answer questions.
fn told(why: &Error) {
    println!("stepanova-server: Claude Code is not used: {why:#}");
}

/// Says what answers questions: `harness`, or Claude alone.
fn announce(harness: Option<&Harness>) {
    let Some(harness) = harness else {
        println!("stepanova-server: questions go to Claude directly");
        return;
    };
    let how = match harness.reach() {
        Reach::Unconfined => "UNCONFINED: it can do anything you can",
        Reach::Nothing => "without a shell, as this system has no sandbox",
        Reach::Confined => "in a sandbox",
    };
    println!(
        "stepanova-server: questions go to {}, {how}",
        harness.name()
    );
}

/// `markdown` as the model's answer, after [`CANNED`], unless `stop` is
/// set meanwhile.
fn can(markdown: &str, stop: &AtomicBool) -> Result<Completion> {
    let steps = CANNED.as_millis() / STEP.as_millis();
    (0..steps).try_for_each(|_| {
        if stop.load(Ordering::Relaxed) {
            bail!("Taken back.");
        }
        thread::sleep(STEP);
        Ok(())
    })?;
    Ok(Completion {
        cut: false,
        spent: Spent::default(),
        markdown: markdown.to_owned(),
        model: "canned".into(),
    })
}

#[cfg(test)]
mod test {
    use super::*;

    /// What `serve` is told with `options`, if they are taken.
    fn serve(options: &[&str]) -> Option<Serve> {
        let line = ["stepanova-server", "serve", "--dir", "library"];
        let line = Line::try_parse_from(line.iter().chain(options)).ok()?;
        match line.command {
            Command::Serve(serve) => Some(*serve),
            _ => None,
        }
    }

    #[test]
    fn a_question_is_held_to_what_is_usual_or_to_what_is_said() {
        let usual = serve(&[]).unwrap();
        assert_eq!(usual.question.limits(), Limits::USUAL);
        let said = [
            "--question-dollars=0.5",
            "--question-minutes=3",
            "--question-turns=7",
        ];
        let limits = Limits {
            time: Duration::from_secs(180),
            micros: 500_000,
            turns: 7,
            ..Limits::USUAL
        };
        assert_eq!(
            serve(&said)
                .unwrap()
                .question
                .limits(),
            limits
        );
        let none = |option: &&str| serve(&[option]).is_none();
        assert!(
            [
                "--question-dollars=0",
                "--question-dollars=NaN",
                "--question-minutes=0",
                "--question-turns=0"
            ]
            .iter()
            .all(none),
            "a question that may take nothing gets no answer"
        );
    }

    #[test]
    fn only_an_address_nearby_may_answer_every_device() {
        let near = |ip: &str| near(ip.parse().unwrap());
        assert!(
            [
                "127.0.0.1",
                "10.11.99.2",
                "192.168.1.7",
                "::1",
                "fe80::1"
            ]
            .into_iter()
            .all(near)
        );
        assert!(
            !["0.0.0.0", "::", "203.0.113.9", "2001:db8::1"]
                .into_iter()
                .any(near)
        );
    }
}
