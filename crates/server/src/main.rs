//! # Server
//!
//! Entry point of the self-hosted Stepanova server: `serve` keeps the
//! library in a directory and answers devices on an address.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use clap::Parser;
use clap::Subcommand;
use stepanova_core::VERSION;
use stepanova_core::hash::DeviceID;
use stepanova_server::Service;
use stepanova_server::http;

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
        Command::Serve { dir, address } => {
            let service =
                Arc::new(Service::open(&dir, DeviceID::new([0; 16]))?);
            let listener = http::bind(address).await?;
            println!("stepanova-server {VERSION} on {address}");
            http::serve(service, listener).await
        },
    }
}
