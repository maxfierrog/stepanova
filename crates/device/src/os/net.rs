//! # Net Module
//!
//! The device's line to the server: sealed envelopes on one route and raw
//! objects on another, over TLS. No authority signs a server's certificate:
//! the device pins the first it is shown, and refuses any other after, as
//! a server it is not paired with. A connection in the clear is made only
//! to an address typed so, and to one nothing is at, to tell a network that
//! answers in the server's place. One agent keeps one connection alive
//! across a sync pass.

use std::cell::Cell;
use std::cell::RefCell;
use std::io;
use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::SystemTime;

use anyhow::Result;
use anyhow::bail;
use rustls::ClientConfig;
use rustls::DigitallySignedStruct;
use rustls::Error as Handshake;
use rustls::SignatureScheme;
use rustls::client::danger::HandshakeSignatureValid;
use rustls::client::danger::ServerCertVerified;
use rustls::client::danger::ServerCertVerifier;
use rustls::crypto::CryptoProvider;
use rustls::crypto::ring;
use rustls::crypto::verify_tls12_signature;
use rustls::crypto::verify_tls13_signature;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::ServerName;
use rustls::pki_types::UnixTime;
use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::hash::Hash;
use stepanova_core::hash::NewsID;
use stepanova_core::wire::Address;
use stepanova_core::wire::Again;
use stepanova_core::wire::MESSAGES;
use stepanova_core::wire::Message;
use stepanova_core::wire::NOT_PAIRED;
use stepanova_core::wire::OBJECTS;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;
use thiserror::Error as Failure;
use ureq::Agent;
use ureq::AgentBuilder;
use ureq::Error;
use ureq::Response as Reply;

/* CONSTANTS */

/// Why an object the server does not hold is not had.
pub(crate) const PARTED: &str = "The server does not hold all of it.";
/// Why an object cannot be had whose bytes on the server are not its own.
const DAMAGED: &str = "The server's copy of it is damaged.";
/// Why the server answered nothing, when it could not be reached.
const UNREACHED: &str = "The server cannot be reached.";
/// Why a server is refused: it showed a certificate other than the one
/// pinned.
pub(crate) const UNTRUSTED: &str =
    "The server's key is not the one paired with; pair again if it changed.";
/// Why a request was not sent: the server does not speak a protocol that
/// has it.
pub(crate) const ELDER: &str = "The server is too old for this.";
/// The status a server out of room answers with.
pub(crate) const FULL: u16 = 507;
const CONNECT: Duration = Duration::from_secs(5);
const READ: Duration = Duration::from_secs(30);
/// How long one write of a request may wait on a link that stopped
/// taking bytes, before the request fails as lost.
const WRITE: Duration = Duration::from_secs(30);
/// How long a message and its answer may take in all: one that drips in
/// would keep every read in time, and never end.
const ANSWER: Duration = Duration::from_secs(120);
/// The largest object, in bytes, sent over a kept connection, and so whole
/// in the time of a message.
const LIGHT: usize = 1 << 20;
/// An address no machine is ever at (RFC 5737): what answers there is the
/// network itself, as one does that wants a sign-in first.
const NOWHERE: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 80);
/// How long each step of asking there may take.
const GLANCE: Duration = Duration::from_secs(3);
/// How long a connection may lie unused and still be used again: less
/// than a server keeps one open.
const IDLE: Duration = Duration::from_secs(30);
/// The largest answer to a message, in bytes, as a server takes.
const ENVELOPE: u64 = 16 << 20;
/// The largest from one that has not shown yet whether it is the server.
const STRANGE: u64 = 64 << 10;
/// The largest checkpoint or tree, in bytes: files are streamed instead.
const OBJECT: u64 = 256 << 20;
/// The status of an answer that is the rest of an object.
const PARTIAL: u16 = 206;

/* TYPE ALIASES */

/// The certificate a server is trusted by, by fingerprint: pinned the
/// first time one is shown, shared by every line to that server.
pub(crate) type Key = Arc<Mutex<Option<Hash>>>;

/* API STRUCTURES */

/// The server, at an address such as `https://10.11.99.2:7830`.
pub(crate) struct Remote {
    line: RefCell<(Agent, SystemTime)>,
    heard: Cell<Option<NewsID>>,
    agreed: Cell<Option<u16>>,
    untrusted: Arc<AtomicBool>,
    tls: Option<Arc<ClientConfig>>,
    patience: Duration,
    token: Option<String>,
    base: String,
    near: bool,
    key: Key,
}

/// An object's bytes as the server sends them, read as they arrive: the
/// byte they begin at, how many there are from there on, if it says so, and
/// whether reading them failed, the server lost, not
/// the device.
pub(crate) struct Stream {
    reader: Box<dyn Read + Send>,
    size: Option<u64>,
    from: u64,
    cut: bool,
}

/// Why the server refused a request, and when it is worth sending again.
#[derive(Debug, Failure)]
#[error("Refused: {why}")]
pub(crate) struct Refused {
    pub(crate) again: Again,
    pub(crate) why: String,
}

/// Why a request failed though the server answered: it failed itself,
/// with this status. Worth sending again later, as it is.
#[derive(Debug, Failure)]
#[error("{}", failing(*.0))]
pub(crate) struct Failing(pub(crate) u16);

/* STRUCTURES */

/// A check of a server's certificate against the one pinned, pinning the
/// first shown; one other is refused, and said so.
#[derive(Debug)]
struct Pin {
    provider: Arc<CryptoProvider>,
    untrusted: Arc<AtomicBool>,
    key: Key,
}

/* IMPLEMENTATIONS */

impl Remote {
    /// The server at `address`, trusted by the first certificate it shows.
    pub(crate) fn new(address: &Address) -> Self {
        Self::keyed(address, Key::default())
    }

    /// The server at `address`, trusted by `key`: the certificate pinned
    /// there, or else the first it shows, pinned there.
    pub(crate) fn keyed(address: &Address, key: Key) -> Self {
        let untrusted = Arc::new(AtomicBool::new(false));
        let provider = Arc::new(ring::default_provider());
        let pin = Pin {
            provider: Arc::clone(&provider),
            untrusted: Arc::clone(&untrusted),
            key: Arc::clone(&key),
        };
        let tls = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map(|tls| {
                tls.dangerous()
                    .with_custom_certificate_verifier(Arc::new(pin))
                    .with_no_client_auth()
            })
            .ok()
            .map(Arc::new);
        Self {
            heard: Cell::new(None),
            agreed: Cell::new(None),
            line: RefCell::new((agent(tls.clone()), SystemTime::now())),
            base: address.to_string(),
            near: near(&address.host),
            patience: ANSWER,
            token: None,
            untrusted,
            tls,
            key,
        }
    }

    /// The fingerprint of the certificate the server is trusted by, once
    /// it has shown one.
    pub(crate) fn key(&self) -> Option<Hash> {
        *self
            .key
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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

    /// Whether the server speaks a protocol that has `request`, as the hellos
    /// agreed, or none has been said.
    pub(crate) fn speaks(&self, request: &Request) -> bool {
        let agreed = self
            .agreed
            .get()
            .unwrap_or(u16::MAX);
        request.since() <= agreed
    }

    /// The last item of the server's news, as its latest answer named it: a
    /// server whose news holds it did all it answered so far.
    pub(crate) fn heard(&self) -> Option<NewsID> {
        self.heard.get()
    }

    /// Sends `request` and reads the answer, failing with [`Refused`] if the
    /// server refuses it.
    pub(crate) fn ask(&self, request: Request) -> Result<Response> {
        if !self.speaks(&request) {
            let why = ELDER.to_owned();
            return Err(Refused {
                again: Again::Never,
                why,
            }
            .into());
        }
        let most = match &request {
            Request::Hello(..) | Request::Pair { .. } => STRANGE,
            _ => ENVELOPE,
        };
        let body = seal(&Message::Request(request));
        let url = format!("{}{MESSAGES}", self.base);
        let reply = self
            .bearing(self.agent().post(&url))
            .timeout(self.patience)
            .send_bytes(&body)
            .map_err(|e| self.failed(denied(e)))?;
        let answer = open::<Message>(&read(reply, most)?)?;
        let Message::Response(response, heard) = answer else {
            bail!("The server sent a request.");
        };
        self.heard.set(heard);
        match response {
            Response::Refused { why, again } => {
                Err(Refused { again, why }.into())
            },
            response => Ok(response),
        }
    }

    /// Object `hash`, as the server sends it, to read as it arrives, from
    /// byte `from` on, or whole, if the server sends no less: the reader
    /// checks nothing (see `Objects::stage`). It comes over a connection of
    /// its own, as one kept bounds no step (see [`agent`]).
    pub(crate) fn stream(&self, hash: Hash, from: u64) -> Result<Stream> {
        let url = format!("{}{OBJECTS}{hash}", self.base);
        let request = match from {
            0 => self.fresh().get(&url),
            _ => self
                .fresh()
                .get(&url)
                .set("range", &format!("bytes={from}-")),
        };
        let reply = self
            .bearing(request)
            .call()
            .map_err(|e| self.failed(absent(e)))?;
        Ok(Stream {
            from: if reply.status() == PARTIAL { from } else { 0 },
            size: reply
                .header("content-length")
                .and_then(|size| size.parse().ok()),
            reader: reply.into_reader(),
            cut: false,
        })
    }

    /// Object `hash`, refused unless its bytes are that object. One that
    /// does not come whole in the time of a message is asked for again over a
    /// connection of its own, where it may take as long as it keeps coming.
    pub(crate) fn get(&self, hash: Hash) -> Result<Vec<u8>> {
        let url = format!("{}{OBJECTS}{hash}", self.base);
        let whole = |request| {
            let reply = self.bearing(request).call();
            let reply = reply.map_err(|e| self.failed(absent(e)))?;
            read(reply, OBJECT)
        };
        let kept = self
            .agent()
            .get(&url)
            .timeout(self.patience);
        let bytes = match whole(kept) {
            Err(e) if late(&e) => whole(self.fresh().get(&url)),
            kept => kept,
        }?;
        if Hash::of(&bytes) != hash {
            let refused = Refused {
                why: DAMAGED.into(),
                again: Again::Never,
            };
            return Err(refused.into());
        }
        Ok(bytes)
    }

    /// Sends object `hash`, whose bytes are `bytes`.
    pub(crate) fn put(&self, hash: Hash, bytes: &[u8]) -> Result<()> {
        let url = format!("{}{OBJECTS}{hash}", self.base);
        let request = match bytes.len() <= LIGHT {
            true => self
                .agent()
                .put(&url)
                .timeout(self.patience),
            false => self.fresh().put(&url),
        };
        self.bearing(request)
            .send_bytes(bytes)
            .map_err(|e| self.failed(denied(e)))?;
        Ok(())
    }

    /// Whether the network stands in the server's way until someone signs in
    /// to it, as hotels' and airports' do. One that is on the tablet's own
    /// network has none in its way.
    pub(crate) fn gated(&self) -> bool {
        !self.near && caught(NOWHERE)
    }

    /// What sends requests, over connections kept from the last ones only
    /// if they were not long ago: what lies between forgets a quiet
    /// connection without a word, and a request sent on it would be lost. By
    /// the clock of the day, which goes on while the tablet sleeps.
    fn agent(&self) -> Agent {
        let mut line = self.line.borrow_mut();
        let quiet = line.1.elapsed();
        if quiet.map_or(true, |quiet| quiet > IDLE) {
            line.0 = self.fresh();
        }
        line.1 = SystemTime::now();
        line.0.clone()
    }

    /// What sends one request over a connection of its own.
    fn fresh(&self) -> Agent {
        agent(self.tls.clone())
    }

    /// `e`, a request's failure, as a refusal if the server showed a
    /// certificate other than the one pinned.
    fn failed(&self, e: anyhow::Error) -> anyhow::Error {
        match self
            .untrusted
            .swap(false, Ordering::SeqCst)
        {
            true => Refused {
                why: UNTRUSTED.into(),
                again: Again::Allowed,
            }
            .into(),
            false => e,
        }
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

impl Stream {
    /// The byte of the object these begin at.
    pub(crate) fn from(&self) -> u64 {
        self.from
    }

    /// How large the object is, if the server says so.
    pub(crate) fn whole(&self) -> Option<u64> {
        Some(self.from + self.size?)
    }

    /// Whether reading the bytes failed.
    pub(crate) fn cut(&self) -> bool {
        self.cut
    }
}

impl Read for Stream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let read = self.reader.read(bytes);
        self.cut |= read
            .as_ref()
            .is_err_and(|e| e.kind() != ErrorKind::Interrupted);
        read
    }
}

impl ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Handshake> {
        let shown = Hash::of(end_entity.as_ref());
        let mut key = self
            .key
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match *key {
            Some(pinned) if pinned != shown => {
                self.untrusted
                    .store(true, Ordering::SeqCst);
                Err(Handshake::General(UNTRUSTED.into()))
            },
            _ => {
                *key = Some(shown);
                Ok(ServerCertVerified::assertion())
            },
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Handshake> {
        let algorithms = &self
            .provider
            .signature_verification_algorithms;
        verify_tls12_signature(message, cert, signed, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Handshake> {
        let algorithms = &self
            .provider
            .signature_verification_algorithms;
        verify_tls13_signature(message, cert, signed, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// `e`, what asking for an object failed with, as [`denied`], or as a
/// refusal for good if the server does not hold it.
fn absent(e: Error) -> anyhow::Error {
    match e {
        Error::Status(404, _) => Refused {
            why: PARTED.into(),
            again: Again::Never,
        }
        .into(),
        e => denied(e),
    }
}

/// What a server that failed with status `code` says.
fn failing(code: u16) -> String {
    match code {
        FULL => "The server has no room left.".into(),
        _ => format!("The server failed ({code})."),
    }
}

/// `e`, as a refusal until the device is allowed again if the server
/// answered 401: it does not answer the device.
fn denied(e: Error) -> anyhow::Error {
    match e {
        Error::Status(401, _) => Refused {
            why: NOT_PAIRED.into(),
            again: Again::Allowed,
        }
        .into(),
        Error::Status(code @ 500..=599, _) => Failing(code).into(),
        e => e.into(),
    }
}

/// Whether `host` is an address on the tablet's own network, or the tablet.
fn near(host: &str) -> bool {
    match host.parse() {
        Ok(IpAddr::V4(ip)) => {
            ip.is_loopback() || ip.is_private() || ip.is_link_local()
        },
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
        },
        Err(_) => false,
    }
}

/// Whether something answers as a web server at `nowhere`.
fn caught(nowhere: SocketAddr) -> bool {
    let asked = || {
        let mut stream = TcpStream::connect_timeout(&nowhere, GLANCE)?;
        stream.set_read_timeout(Some(GLANCE))?;
        stream.write_all(b"GET / HTTP/1.0\r\n\r\n")?;
        let mut head = [0; 5];
        stream.read_exact(&mut head)?;
        io::Result::Ok(head)
    };
    asked().is_ok_and(|head| head == *b"HTTP/")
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

/// Whether `e` is time running out.
fn late(e: &anyhow::Error) -> bool {
    e.chain().any(|e| {
        e.downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == ErrorKind::TimedOut)
    })
}

/// When the request `e` failed is worth sending again, if the server
/// refused it.
pub(crate) fn again(e: &anyhow::Error) -> Option<Again> {
    e.downcast_ref::<Refused>()
        .map(|refused| refused.again)
}

/// The body of `reply`, if it is at most `most` bytes.
fn read(reply: Reply, most: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reply
        .into_reader()
        .take(most + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        bail!("The server's answer has no end.");
    }
    Ok(bytes)
}

/// What sends requests over connections of its own, trusting servers as `tls`
/// says. Each step of the first request over one is bounded in time; ureq
/// lifts that as it keeps the connection, so whatever is sent over one kept
/// needs a time of its own.
fn agent(tls: Option<Arc<ClientConfig>>) -> Agent {
    let agent = AgentBuilder::new()
        .timeout_connect(CONNECT)
        .timeout_write(WRITE)
        .timeout_read(READ);
    match tls {
        Some(tls) => agent.tls_config(tls).build(),
        None => agent.build(),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::net::TcpListener;
    use std::thread;

    const HELLO: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello";

    #[test]
    fn a_network_that_answers_for_nowhere_wants_a_sign_in() {
        let answering = |answer: &'static [u8]| {
            let nowhere = TcpListener::bind("127.0.0.1:0").unwrap();
            let at = nowhere.local_addr().unwrap();
            thread::spawn(move || {
                let mut stream = nowhere.accept().unwrap().0;
                let _ = stream.read(&mut [0; 99]);
                stream.write_all(answer).unwrap();
            });
            at
        };
        assert!(caught(answering(b"HTTP/1.1 302 Found\r\n\r\n")));
        assert!(
            !caught(answering(b"")),
            "a connection, and no more"
        );
        let near = |text| near(&Address::parse(text).unwrap().host);
        assert!(
            ["10.11.99.2", "192.168.1.9:443", "[fd00::1]"].map(near)
                == [true; 3]
        );
        assert!(["203.0.113.7", "home.example"].map(near) == [false; 2]);
    }

    #[test]
    fn a_connection_gone_quiet_ends_what_is_sent_over_it() {
        let hash = Hash::of(b"hello");
        let put = |remote: &Remote| remote.put(hash, b"hello");
        let get = |remote: &Remote| remote.get(hash).map(drop);
        let stream = |remote: &Remote| -> Result<()> {
            let mut body = remote.stream(hash, 0)?;
            Ok(body
                .read_to_end(&mut Vec::new())
                .map(drop)?)
        };
        let used = || {
            let mut remote = Remote::new(&quiet());
            remote.patience = Duration::from_millis(300);
            remote.get(hash).unwrap();
            remote
        };
        assert!(put(&used()).is_err_and(|e| lost(&e)));
        get(&used()).unwrap();
        stream(&used()).unwrap();
    }

    /// The address of a server whose first connection answers one request
    /// and goes quiet; the others answer all.
    fn quiet() -> Address {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
        thread::spawn(move || {
            server
                .incoming()
                .enumerate()
                .for_each(|(nth, stream)| {
                    let most = if nth == 0 { 1 } else { usize::MAX };
                    let mut stream = stream.unwrap();
                    thread::spawn(move || {
                        let mut asked = [0; 4096];
                        let mut answered = 0;
                        while stream
                            .read(&mut asked)
                            .is_ok_and(|n| n > 0)
                        {
                            let answer: &[u8] = match answered < most {
                                true => HELLO,
                                false => b"",
                            };
                            stream.write_all(answer).unwrap();
                            answered += 1;
                        }
                    });
                });
        });
        Address::parse(&format!("http://{at}")).unwrap()
    }

    #[test]
    fn a_server_failing_itself_is_no_refusal_but_a_failure() {
        let response = ureq::Response::new(503, "Unavailable", "").unwrap();
        let e = denied(Error::Status(503, response));
        assert!(e.is::<Failing>(), "{e:#}");
        assert_eq!(again(&e), None, "not refused");
        assert!(!lost(&e), "the server answered");
        assert_eq!(told(&e), "The server failed (503).");
        assert_eq!(
            told(&Failing(FULL).into()),
            "The server has no room left."
        );
    }
}
