//! # Server
//!
//! Entry point of the self-hosted Stepanova server: `serve` keeps the
//! library in a directory and answers devices on an address, and, with an
//! Anthropic API key in `ANTHROPIC_API_KEY`, puts sessions' questions to
//! Claude; or, for trying a device without spending API credit, answers
//! each with the same canned Markdown. `pair`, run on the server's own
//! computer, asks the running server for a code to pair a device with.

#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::io::Read;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use anyhow::bail;
use clap::Parser;
use clap::Subcommand;
use stepanova_core::VERSION;
use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::wire::Address;
use stepanova_core::wire::MESSAGES;
use stepanova_core::wire::Message;
use stepanova_core::wire::PORT;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;
use stepanova_server::Agent;
use stepanova_server::BUDGET;
use stepanova_server::DAILY;
use stepanova_server::Service;
use stepanova_server::agent::Prompt;
use stepanova_server::claude::Claude;
use stepanova_server::claude::Completion;
use stepanova_server::claude::Models;
use stepanova_server::devices;
use stepanova_server::http;
use stepanova_server::math::MathJax;
use stepanova_server::revoke;
use stepanova_server::tls;

/* CONSTANTS */

const KEY: &str = "ANTHROPIC_API_KEY";
/// How long a canned answer takes.
const CANNED: Duration = Duration::from_secs(4);
const STEP: Duration = Duration::from_millis(100);

/* ENUMERATIONS */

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
        #[arg(long, default_value = "claude-opus-5-5")]
        strongest: String,
        /// The model behind the balanced tier.
        #[arg(long, default_value = "claude-sonnet-5-5")]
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
        /// link no one else is on.
        #[arg(long)]
        open: bool,
        /// The most tokens the tiers may spend in a day (UTC), all told;
        /// past it, questions fail until midnight. 0 sets no limit.
        #[arg(long, default_value_t = DAILY)]
        daily_tokens: u64,
    },
    /// Asks the server at `address`, running on this computer, for a code
    /// to pair a device with, and prints it.
    Pair {
        /// The server's address, as the device shows it, the port 7830 if
        /// none is given.
        address: String,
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
        Command::Pair { address } => pair(&address),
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
            daily_tokens,
            long_cache,
            strongest,
            balanced,
            mathjax,
            address,
            canned,
            budget,
            fast,
            open,
            dir,
        } => {
            let daily = (daily_tokens > 0).then_some(daily_tokens);
            let models = Models {
                strongest,
                balanced,
                fast,
            };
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
                    let answerer = Arc::new(answerer);
                    let models = Models::all("canned");
                    service.answering(Agent {
                        answerer,
                        models,
                        budget,
                        daily,
                    })
                },
                (None, Ok(key)) => {
                    let claude = Claude::new(key, models.clone(), long_cache)?;
                    let answerer = move |prompt: &Prompt, stop: &AtomicBool| {
                        claude.complete(prompt, stop)
                    };
                    let answerer = Arc::new(answerer);
                    service.answering(Agent {
                        answerer,
                        models,
                        budget,
                        daily,
                    })
                },
                (None, Err(_)) => {
                    println!("stepanova-server: {KEY} is not set; no agent");
                    service
                },
            };
            let service = match mathjax.map(MathJax::new) {
                Some(math) => {
                    let draw =
                        move |tex: &str, display| math.draw(tex, display);
                    service.drawing(Arc::new(draw))
                },
                None => service,
            };
            let service = Arc::new(service);
            let listener = http::bind(address).await?;
            let print = service.key().fingerprint();
            println!("stepanova-server {VERSION} on {address}, key {print}");
            http::serve(service, listener).await
        },
    }
}

/// Asks the server at `address` for a code to pair a device with, and
/// prints it in two halves, as the device takes it.
fn pair(address: &str) -> Result<()> {
    let Some(address) = Address::parse(address) else {
        bail!(
            "Not an address: {address}. Give a host, and a port if not {PORT}."
        );
    };
    let body = seal(&Message::Request(Request::Pairing));
    let (agent, shown) = tls::client()?;
    let reply = agent
        .post(&format!("{address}{MESSAGES}"))
        .send_bytes(&body)?;
    let key = *shown
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let mut bytes = Vec::new();
    reply
        .into_reader()
        .read_to_end(&mut bytes)?;
    match open::<Message>(&bytes)? {
        Message::Response(Response::Code { code, holds }) => {
            let (first, last) = code.split_at(code.len() / 2);
            println!("{first} {last}");
            println!(
                "Enter it on the device within {} minutes.",
                holds / 60
            );
            if let Some(key) = key {
                let print = key.fingerprint();
                println!("The server's key is {print}: Settings, Server, on");
                println!("the device, shows the same once it is paired.");
            }
            Ok(())
        },
        Message::Response(Response::Refused { why, .. }) => bail!("{why}"),
        _ => bail!("The server did not give a code."),
    }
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
        tokens: 0,
        markdown: markdown.to_owned(),
        model: "canned".into(),
    })
}
