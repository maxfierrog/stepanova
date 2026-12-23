//! # Server
//!
//! Entry point of the self-hosted Stepanova server: `serve` keeps the
//! library in a directory and answers devices on an address, and, with an
//! Anthropic API key in `ANTHROPIC_API_KEY`, puts sessions' questions to
//! Claude: through Claude Code, which can use tools, where that is
//! installed, and otherwise directly; or, for trying a device without
//! spending API credit, answers each with the same canned Markdown. `pair`,
//! run on the server's own computer, asks the running server for a code to
//! pair a device with, and `import` files PDFs and EPUBs for the devices to
//! pull.

#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::net::IpAddr;
use std::net::SocketAddr;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use anyhow::Error;
use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use clap::Parser;
use clap::Subcommand;
use clap::ValueEnum;
use stepanova_core::VERSION;
use stepanova_core::wire::Reach;
use stepanova_core::wire::Spent;
use stepanova_server::Agent;
use stepanova_server::BUDGET;
use stepanova_server::DAILY;
use stepanova_server::Service;
use stepanova_server::agent::Prompt;
use stepanova_server::claude::Claude;
use stepanova_server::claude::Completion;
use stepanova_server::claude::Models;
use stepanova_server::confine::able;
use stepanova_server::devices;
use stepanova_server::harness::Harness;
use stepanova_server::harness::Limits;
use stepanova_server::http;
use stepanova_server::import::import;
use stepanova_server::math::MathJax;
use stepanova_server::opener::answer;
use stepanova_server::pair::HOLDS;
use stepanova_server::pair::code;
use stepanova_server::revoke;
use stepanova_server::sketch::Script;
use stepanova_server::sketch::draw;
use tokio::select;
use tokio::signal::ctrl_c;
use tokio::signal::unix::SignalKind;
use tokio::signal::unix::signal;

/* CONSTANTS */

const KEY: &str = "ANTHROPIC_API_KEY";
/// Why a server that answers every device does not start.
const OPEN: &str = "--open answers every device, so give an --address that \
                    only this computer or its own network reaches";
/// How long a canned answer takes.
const CANNED: Duration = Duration::from_secs(4);
const STEP: Duration = Duration::from_millis(100);

/// The least each limit of a question is, in dollars, minutes and turns.
const LEAST: (f64, u64, u32) = (0.01, 1, 1);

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
    Serve {
        /// Where the library is kept.
        #[arg(long)]
        dir: PathBuf,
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
        /// The most tokens the tiers may spend in a day (UTC), all told;
        /// past it, questions fail until midnight. 0 sets no limit.
        #[arg(long, default_value_t = DAILY)]
        daily_tokens: u64,
        /// What answers questions. Without this, Claude Code does if it is
        /// installed: with a shell only where this system can confine it.
        #[arg(long, value_enum)]
        agent: Option<Answers>,
        /// The most a question may cost Claude Code, in dollars, about:
        /// near it, it is told to answer with what it has.
        #[arg(long, default_value_t = 1.0)]
        question_dollars: f64,
        /// The most minutes it may take over a question.
        #[arg(long, default_value_t = 10)]
        question_minutes: u64,
        /// The most times it may ask the model for a question.
        #[arg(long, default_value_t = 40)]
        question_turns: u32,
        /// Runs Claude Code with no sandbox: whatever it is asked to, and
        /// whatever a document or web page tricks it into, it does as you,
        /// with all your files, accounts and network.
        #[arg(long)]
        unconfined: bool,
    },
    /// Prints a code to pair a device with the server keeping its library
    /// in `dir`, running or not.
    Pair {
        /// Where the library is kept.
        #[arg(long)]
        dir: PathBuf,
    },
    /// Files PDFs and EPUBs into the library in `dir`, each as a new
    /// document, for devices to pull: a PDF titled by its file name, an EPUB
    /// as it says itself; whether a server is running on it or not.
    Import {
        /// Where the library is kept.
        #[arg(long)]
        dir: PathBuf,
        /// The PDFs and EPUBs.
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Says what the file on the standard input holds, for the server
    /// itself.
    #[command(hide = true)]
    Open {
        /// The part to start from, from 1.
        from: usize,
    },
    /// Says what the drawing on the standard input shows, for the server
    /// itself.
    #[command(hide = true)]
    Draw {
        /// What it is written in: `svg` or `mermaid`.
        script: String,
    },
    /// Lists the devices paired with the server keeping its library in
    /// `dir`, by identity.
    Devices {
        /// Where the library is kept.
        #[arg(long)]
        dir: PathBuf,
    },
    /// Unpairs a device, as for a tablet lost: its token is refused from
    /// now on, even by the server running.
    Revoke {
        /// Where the library is kept.
        #[arg(long)]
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

/* IMPLEMENTATIONS */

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
        Command::Import { dir, files } => {
            let missed = files
                .iter()
                .filter_map(|file| filed(&dir, file).err())
                .inspect(|e| eprintln!("{e:#}"))
                .count();
            match missed {
                0 => Ok(()),
                _ => bail!("{missed} of {} not imported.", files.len()),
            }
        },
        Command::Open { from } => answer(from),
        Command::Draw { script } => match Script::named(&script) {
            None => bail!("It draws SVG or Mermaid, not {script}."),
            Some(script) => draw(script),
        },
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
        Command::Serve {
            question_dollars,
            question_minutes,
            question_turns,
            daily_tokens,
            long_cache,
            unconfined,
            strongest,
            balanced,
            mathjax,
            address,
            canned,
            budget,
            agent,
            fast,
            open,
            api,
            dir,
        } => {
            let daily = (daily_tokens > 0).then_some(daily_tokens);
            let models = Models {
                strongest,
                balanced,
                fast,
            };
            ensure!(!open || near(address.ip()), OPEN);
            let service = Service::open(&dir)?;
            let service = match open {
                true => service.opened(),
                false => service,
            };
            let service = match (canned, env::var(KEY)) {
                (Some(path), _) => {
                    let markdown = fs::read_to_string(path)?;
                    let answerer = move |_: &Prompt, stop: &AtomicBool| {
                        can(&markdown, stop)
                    };
                    let models = Models::all("canned");
                    service.answering(Agent {
                        budget,
                        daily,
                        ..Agent::new(Arc::new(answerer), models)
                    })
                },
                (None, Ok(key)) => {
                    let (dollars, minutes, turns) = LEAST;
                    let minutes = question_minutes.max(minutes);
                    let limits = Limits {
                        micros: (question_dollars.max(dollars) * 1e6) as u64,
                        time: Duration::from_secs(60 * minutes),
                        turns: question_turns.max(turns),
                        ..Limits::default()
                    };
                    let claude = Claude::new(key, models, long_cache)?;
                    let claude = match api {
                        Some(base) => claude.at(&base),
                        None => claude,
                    };
                    let how = (agent, limits, unconfined);
                    service.answering(Agent {
                        budget,
                        daily,
                        ..asking(&dir, Arc::new(claude), how)?
                    })
                },
                (None, Err(_)) => {
                    println!("stepanova-server: {KEY} is not set; no agent");
                    service
                },
            };
            let service = match mathjax.map(MathJax::new) {
                Some(math) => {
                    service.drawing(Arc::new(move |texs| math.draw(texs)))
                },
                None => service,
            };
            let service = Arc::new(service);
            let listener = http::bind(address).await?;
            service.attend();
            let print = service.key().fingerprint();
            println!("stepanova-server {VERSION} on {address}, key {print}");
            if open {
                println!("stepanova-server: answers every device, unpaired");
            }
            let serving = http::serve(Arc::clone(&service), listener);
            select! {
                () = serving => {},
                ended = ended() => ended?,
            }
            service.halt();
            Ok(())
        },
    }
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

/// Files `file` into the library in `dir`, and says as what.
fn filed(dir: &Path, file: &Path) -> Result<()> {
    let (doc, title, author) = import(dir, file)?;
    let by = author.map_or(String::new(), |by| format!(", by {by}"));
    println!("{doc} {title}{by}");
    Ok(())
}

/// The agent that puts questions to `claude`, for the library in `dir`:
/// through Claude Code, each question held to `limits`, unless `agent` says
/// otherwise or it cannot run here. Says which.
fn asking(
    dir: &Path,
    claude: Arc<Claude>,
    (agent, limits, unconfined): (Option<Answers>, Limits, bool),
) -> Result<Agent> {
    let reach = match (unconfined, able()) {
        (false, false) => Reach::Nothing,
        (false, true) => Reach::Confined,
        (true, _) => Reach::Unconfined,
    };
    let harness = match agent {
        Some(Answers::Direct) => None,
        _ => Harness::find(dir, Arc::clone(&claude), (limits, reach))
            .inspect_err(told)
            .ok(),
    };
    if agent == Some(Answers::Code) && harness.is_none() {
        bail!("Claude Code was asked for, and cannot run.");
    }
    announce(harness.as_ref());
    let models = claude.models().clone();
    let asked = Arc::clone(&claude);
    let answerer =
        move |prompt: &Prompt, stop: &AtomicBool| asked.complete(prompt, stop);
    Ok(Agent {
        claude: Some(claude),
        harness,
        ..Agent::new(Arc::new(answerer), models)
    })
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
