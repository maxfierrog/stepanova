//! # Server
//!
//! Entry point of the self-hosted Stepanova server: `serve` keeps the
//! library in a directory and answers devices on an address, and, with an
//! Anthropic API key in `ANTHROPIC_API_KEY`, puts sessions' questions to
//! Claude.

use std::env;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::Result;
use clap::Parser;
use clap::Subcommand;
use stepanova_core::VERSION;
use stepanova_core::hash::DeviceID;
use stepanova_server::Service;
use stepanova_server::agent::Prompt;
use stepanova_server::claude::Claude;
use stepanova_server::claude::Models;
use stepanova_server::http;
use stepanova_server::math::MathJax;

/* CONSTANTS */

const KEY: &str = "ANTHROPIC_API_KEY";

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
            fast,
            dir,
        } => {
            let models = Models {
                strongest,
                balanced,
                fast,
            };
            let service = Service::open(&dir, DeviceID::new([0; 16]))?;
            let service = match env::var(KEY) {
                Ok(key) => {
                    let claude = Claude::new(key, models)?;
                    let answerer = move |prompt: &Prompt, stop: &AtomicBool| {
                        claude.complete(prompt, stop)
                    };
                    service.answering(Arc::new(answerer))
                },
                Err(_) => {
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
