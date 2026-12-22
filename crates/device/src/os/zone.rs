//! # Zone Module
//!
//! Which time zone the tablet is in, as a service on the internet tells
//! from the address the question comes from. The question carries nothing
//! else: no account, no name, nothing of what is on the tablet.

use std::io::Read;
use std::time::Duration;

use anyhow::Result;
use ureq::AgentBuilder;

/* CONSTANTS */

/// What answers with the name of the time zone alone.
const SERVICE: &str = "https://ipinfo.io/timezone";
/// How long it may take to.
const PATIENCE: Duration = Duration::from_secs(15);
/// More than any time zone's name takes, in bytes.
const NAME: u64 = 64;

/* IMPLEMENTATIONS */

/// The name of the time zone the tablet is in, such as "America/New_York",
/// as the service gives it.
pub(crate) fn locate() -> Result<String> {
    let reply = AgentBuilder::new()
        .timeout(PATIENCE)
        .build()
        .get(SERVICE)
        .call()?;
    let mut name = String::new();
    reply
        .into_reader()
        .take(NAME)
        .read_to_string(&mut name)?;
    Ok(name.trim().to_owned())
}
