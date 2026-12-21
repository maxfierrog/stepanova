//! # Server
//!
//! Entry point of the self-hosted Stepanova server: `serve` keeps the
//! library in a directory and answers devices on an address, and, with an
//! Anthropic API key in `ANTHROPIC_API_KEY`, puts sessions' questions to
//! Claude; or, for trying a device without spending API credit, answers
//! each with the same canned Markdown.

use std::env;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use anyhow::bail;
use clap::Parser;
use clap::Subcommand;
use stepanova_core::VERSION;
use stepanova_server::Agent;
use stepanova_server::Service;
use stepanova_server::agent::Prompt;
use stepanova_server::claude::Claude;
use stepanova_server::claude::Completion;
use stepanova_server::claude::Models;
use stepanova_server::http;
use stepanova_server::math::MathJax;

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
        Command::Serve {
            strongest,
            balanced,
            mathjax,
            address,
            canned,
            fast,
            dir,
        } => {
            let models = Models {
                strongest,
                balanced,
                fast,
            };
            let service = Service::open(&dir)?;
            let service = match (canned, env::var(KEY)) {
                (Some(path), _) => {
                    let markdown = fs::read_to_string(path)?;
                    let answerer = move |_: &Prompt, stop: &AtomicBool| {
                        can(&markdown, stop)
                    };
                    let answerer = Arc::new(answerer);
                    let models = Models::all("canned");
                    service.answering(Agent { answerer, models })
                },
                (None, Ok(key)) => {
                    let claude = Claude::new(key, models.clone())?;
                    let answerer = move |prompt: &Prompt, stop: &AtomicBool| {
                        claude.complete(prompt, stop)
                    };
                    let answerer = Arc::new(answerer);
                    service.answering(Agent { answerer, models })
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
            println!("stepanova-server {VERSION} on {address}");
            http::serve(service, listener).await
        },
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
