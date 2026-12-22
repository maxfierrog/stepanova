//! # Net Module
//!
//! The device's line to the server: plain HTTP on the USB link, sealed
//! envelopes on one route and raw objects on another. One agent keeps one
//! connection alive across a sync pass.

use std::cell::Cell;
use std::error;
use std::fmt;
use std::io;
use std::io::Read;
use std::time::Duration;

use anyhow::Result;
use anyhow::bail;
use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::hash::Hash;
use stepanova_core::wire::Address;
use stepanova_core::wire::Again;
use stepanova_core::wire::MESSAGES;
use stepanova_core::wire::Message;
use stepanova_core::wire::OBJECTS;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;
use ureq::Agent;
use ureq::AgentBuilder;
use ureq::Error;
use ureq::Response as Reply;

/* CONSTANTS */

/// Why the server takes nothing from a device it does not know.
pub(crate) const NOT_PAIRED: &str =
    "This device is not paired with the server.";
/// Why the server answered nothing, when it could not be reached.
const UNREACHED: &str = "The server cannot be reached.";
/// Why a request was not sent: the server does not speak a protocol that
/// has it.
pub(crate) const ELDER: &str = "The server is too old for this.";
const CONNECT: Duration = Duration::from_secs(5);
const READ: Duration = Duration::from_secs(30);

/* API STRUCTURES */

/// The server, at an address such as `http://10.11.99.2:7830`.
pub(crate) struct Remote {
    agreed: Cell<Option<u16>>,
    token: Option<String>,
    agent: Agent,
    base: String,
}

/// Why the server refused a request, and when it is worth sending again.
#[derive(Debug)]
pub(crate) struct Refused {
    pub(crate) again: Again,
    pub(crate) why: String,
}

/* IMPLEMENTATIONS */

impl Remote {
    /// The server at `address`.
    pub(crate) fn new(address: &Address) -> Self {
        Self {
            agreed: Cell::new(None),
            token: None,
            base: address.to_string(),
            agent: AgentBuilder::new()
                .timeout_connect(CONNECT)
                .timeout_read(READ)
                .build(),
        }
    }

    /// The same server, sending `token`, if any, with every request.
    pub(crate) fn carrying(self, token: Option<String>) -> Self {
        Self { token, ..self }
    }

    /// The server's answer to `request`, or why there is none, as a person
    /// reads it: the server's reason, if it refused.
    pub(crate) fn answer(&self, request: Request) -> Result<Response, String> {
        self.ask(request)
            .map_err(|e| told(&e))
    }

    /// Keeps `protocol` as the one both sides speak, as their hellos
    /// agreed: no request newer is sent from now on.
    pub(crate) fn agree(&self, protocol: u16) {
        self.agreed.set(Some(protocol));
    }

    /// Sends `request` and reads the answer, failing with [`Refused`] if the
    /// server refuses it.
    pub(crate) fn ask(&self, request: Request) -> Result<Response> {
        let agreed = self
            .agreed
            .get()
            .unwrap_or(u16::MAX);
        if request.since() > agreed {
            let why = ELDER.to_owned();
            return Err(Refused {
                again: Again::Never,
                why,
            }
            .into());
        }
        let body = seal(&Message::Request(request));
        let url = format!("{}{MESSAGES}", self.base);
        let reply = self
            .bearing(self.agent.post(&url))
            .send_bytes(&body)?;
        match open::<Message>(&read(reply)?)? {
            Message::Response(Response::Refused { why, again }) => {
                Err(Refused { again, why }.into())
            },
            Message::Response(response) => Ok(response),
            Message::Request(_) => bail!("The server sent a request."),
        }
    }

    /// Object `hash`, as the server sends it, to read as it arrives: the
    /// reader checks nothing (see `Objects::stage`).
    pub(crate) fn stream(&self, hash: Hash) -> Result<impl Read + use<>> {
        let url = format!("{}{OBJECTS}{hash}", self.base);
        let reply = self
            .bearing(self.agent.get(&url))
            .call();
        Ok(reply
            .map_err(denied)?
            .into_reader())
    }

    /// Object `hash`, refused unless its bytes are that object.
    pub(crate) fn get(&self, hash: Hash) -> Result<Vec<u8>> {
        let url = format!("{}{OBJECTS}{hash}", self.base);
        let reply = self
            .bearing(self.agent.get(&url))
            .call();
        let bytes = read(reply.map_err(denied)?)?;
        if Hash::of(&bytes) != hash {
            bail!("The server sent other bytes for {hash}.");
        }
        Ok(bytes)
    }

    /// Sends object `hash`, whose bytes are `bytes`.
    pub(crate) fn put(&self, hash: Hash, bytes: &[u8]) -> Result<()> {
        let url = format!("{}{OBJECTS}{hash}", self.base);
        self.bearing(self.agent.put(&url))
            .send_bytes(bytes)
            .map_err(denied)?;
        Ok(())
    }

    /// `request` carrying the device's token, if it has one.
    fn bearing(&self, request: ureq::Request) -> ureq::Request {
        match &self.token {
            Some(token) => {
                request.set("Authorization", &format!("Bearer {token}"))
            },
            None => request,
        }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Refused: {}", self.why)
    }
}

impl error::Error for Refused {}

/// `e`, as a refusal until the device is allowed again if the server
/// answered 401: it does not answer the device.
fn denied(e: Error) -> anyhow::Error {
    match e {
        Error::Status(401, _) => Refused {
            why: NOT_PAIRED.into(),
            again: Again::Allowed,
        }
        .into(),
        e => e.into(),
    }
}

/// Why a request failed with `e`, as a person reads it: the server's
/// reason, if it refused.
pub(crate) fn told(e: &anyhow::Error) -> String {
    match e.downcast_ref::<Refused>() {
        Some(refused) => refused.why.clone(),
        None if lost(e) => UNREACHED.to_owned(),
        None => format!("{e:#}"),
    }
}

/// Whether `e` is the server not answering, rather than its answer: a
/// connection that could not be made, or that broke.
pub(crate) fn lost(e: &anyhow::Error) -> bool {
    let cut = matches!(e.downcast_ref(), Some(Error::Transport(_)));
    cut || e.is::<io::Error>()
}

/// When the request `e` failed is worth sending again, if the server
/// refused it.
pub(crate) fn again(e: &anyhow::Error) -> Option<Again> {
    e.downcast_ref::<Refused>()
        .map(|refused| refused.again)
}

/// The body of `reply`.
fn read(reply: Reply) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reply
        .into_reader()
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}
