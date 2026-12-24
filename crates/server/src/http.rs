//! # HTTP Module
//!
//! The server on the network, fit for the open internet: envelopes on one
//! route, each a sealed request answered by a sealed response, and raw
//! objects on another, read by hash and written to their hash, refused if
//! their bytes are not that object; all over TLS (see the TLS module). A
//! device carries its token as a bearer token. Who sent a request is told
//! before its body is read: one a browser sent, as a page could, is
//! refused, since devices never send the headers browsers do; objects are
//! read and written only for a device the server answers (401 otherwise);
//! and a stranger may send only the few bytes that pairing takes, at once.
//! Nothing waits for ever: a handshake, a request's head and every read of
//! its body are bounded in time, which also ends what a pulled cable left
//! half sent; so are the connections open, in all and from one place; and
//! a stranger's lasts no longer than pairing takes. The service's work runs
//! off the network's threads.

use std::collections::HashMap;
use std::convert::Infallible;
use std::future::pending;
use std::io::ErrorKind;
use std::net::IpAddr;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::Result;
use http_body_util::BodyExt;
use http_body_util::Full;
use http_body_util::Limited;
use hyper::Method;
use hyper::Request;
use hyper::Response as Reply;
use hyper::StatusCode;
use hyper::body::Bytes;
use hyper::body::Incoming;
use hyper::header::AUTHORIZATION;
use hyper::header::HeaderMap;
use hyper::header::ORIGIN;
use hyper::server::conn::http1::Builder;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use hyper_util::rt::TokioTimer;
use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::hash::Hash;
use stepanova_core::wire::MESSAGES;
use stepanova_core::wire::Message;
use stepanova_core::wire::OBJECTS;
use tokio::net::TcpListener;
use tokio::net::TcpStream;
use tokio::select;
use tokio::task;
use tokio::time;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;

use crate::Service;
use crate::locked;

/* CONSTANTS */

/// The largest an envelope may be, in bytes: objects travel apart.
const ENVELOPE: usize = 16 << 20;
/// The largest a stranger's envelope may be: a hello, or a pairing.
const STRANGE: usize = 16 << 10;
/// The header a browser sends with every request a page makes.
const FETCH: &str = "sec-fetch-site";
/// How long a handshake may take, and a stranger's whole envelope.
const BRIEF: Duration = Duration::from_secs(10);
/// How long a connection may go without a request's head arriving, or
/// without more of its body: devices keep none open unused for as long.
const QUIET: Duration = Duration::from_secs(60);
/// How long to wait after the system fails to accept a connection.
const PAUSE: Duration = Duration::from_millis(50);
/// How many connections may be open at once.
const ROOM: usize = 128;
/// How many of them from one place.
const EACH: usize = 16;
/// How long one may last on which no device paired has asked for anything.
const STAY: Duration = Duration::from_secs(30);

/* TYPE ALIASES */

/// How many connections are open from each place.
type Crowd = Arc<Mutex<HashMap<IpAddr, usize>>>;

/// Whether a device paired has asked for something on a connection.
type Known = Arc<AtomicBool>;

/* STRUCTURES */

/// A connection's place among those open, given up when dropped.
struct Seat {
    crowd: Crowd,
    peer: IpAddr,
}

/* IMPLEMENTATIONS */

/// Binds `address` for [`serve`].
pub async fn bind(address: SocketAddr) -> Result<TcpListener> {
    Ok(TcpListener::bind(address).await?)
}

/// Serves `service` on `listener` until the process ends.
pub async fn serve(service: Arc<Service>, listener: TcpListener) {
    let tls = TlsAcceptor::from(service.tls());
    let crowd = Crowd::default();
    loop {
        let Ok((tcp, peer)) = listener.accept().await else {
            time::sleep(PAUSE).await;
            continue;
        };
        let Some(seat) = Seat::among(&crowd, peer.ip()) else {
            continue;
        };
        let (service, tls) = (Arc::clone(&service), tls.clone());
        tokio::spawn(async move {
            converse(service, tls, tcp).await;
            drop(seat);
        });
    }
}

/* Utilities for serve */

impl Seat {
    /// A seat among `crowd` for a connection from `peer`, if there is room.
    fn among(crowd: &Crowd, peer: IpAddr) -> Option<Self> {
        let peer = place(peer);
        let mut seats = locked(crowd);
        let own = seats
            .get(&peer)
            .copied()
            .unwrap_or_default();
        if own >= EACH || seats.values().sum::<usize>() >= ROOM {
            return None;
        }
        seats.insert(peer, own + 1);
        let crowd = Arc::clone(crowd);
        Some(Self { crowd, peer })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut seats = locked(&self.crowd);
        let left = seats
            .remove(&self.peer)
            .unwrap_or_default();
        if left > 1 {
            seats.insert(self.peer, left - 1);
        }
    }
}

/// Where `peer` is: its address, but of an IPv6 one only the half that
/// tells networks apart, as the rest is anyone's there to choose.
fn place(peer: IpAddr) -> IpAddr {
    match peer.to_canonical() {
        IpAddr::V6(ip) => {
            let [a, b, c, d, ..] = ip.segments();
            [a, b, c, d, 0, 0, 0, 0].into()
        },
        ip => ip,
    }
}

/// Answers the requests that come over `tcp`, once through a handshake as
/// `tls` describes, until either side ends the connection, or a stranger
/// has stayed for long.
async fn converse(service: Arc<Service>, tls: TlsAcceptor, tcp: TcpStream) {
    let _ = tcp.set_nodelay(true);
    let Ok(Ok(stream)) = timeout(BRIEF, tls.accept(tcp)).await else {
        return;
    };
    let known = Known::default();
    let answering = service_fn(|request| {
        let (service, known) = (Arc::clone(&service), Arc::clone(&known));
        async move {
            let answer = answer(service, request, known).await;
            let (code, bytes) = answer.unwrap_or_else(|code| (code, vec![]));
            let mut reply = Reply::new(Full::new(Bytes::from(bytes)));
            *reply.status_mut() = code;
            Ok::<_, Infallible>(reply)
        }
    });
    let serving = Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(QUIET)
        .serve_connection(TokioIo::new(stream), answering);
    select! {
        _ = serving => {},
        () = outstayed(&known, STAY) => {},
    }
}

/// Waits until a connection has lasted for `stay` and is a stranger's; one
/// that is `known` then may last.
async fn outstayed(known: &Known, stay: Duration) {
    time::sleep(stay).await;
    if known.load(Ordering::Relaxed) {
        pending::<()>().await;
    }
}

/// The status and body `service` answers `request` with, or the status it
/// refuses it with, its connection `familiar` once a device paired sent one.
/// What fails on the server's side is a 500, which a device tries again.
async fn answer(
    service: Arc<Service>,
    request: Request<Incoming>,
    familiar: Known,
) -> Result<(StatusCode, Vec<u8>), StatusCode> {
    let (head, body) = request.into_parts();
    if head.headers.contains_key(ORIGIN) || head.headers.contains_key(FETCH) {
        return Err(StatusCode::FORBIDDEN);
    }
    let token = token(&head.headers);
    let asked = Arc::clone(&service);
    let known = working(move || asked.allows(token.as_deref()))
        .await?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    familiar.fetch_or(known, Ordering::Relaxed);
    let path = head.uri.path();
    let named = path
        .strip_prefix(OBJECTS)
        .map(|name| Hash::parse(name).ok_or(StatusCode::BAD_REQUEST));
    match (head.method, named) {
        (Method::POST, None) if path == MESSAGES => {
            let body = match known {
                true => taken(body, ENVELOPE).await?,
                false => timeout(BRIEF, taken(body, STRANGE))
                    .await
                    .map_err(|_| StatusCode::REQUEST_TIMEOUT)??,
            };
            let Ok(Message::Request(request)) = open::<Message>(&body) else {
                return Err(StatusCode::BAD_REQUEST);
            };
            let answer = working(move || service.reply(request, known)).await?;
            Ok((StatusCode::OK, seal(&answer)))
        },
        (_, Some(_)) if !known => Err(StatusCode::UNAUTHORIZED),
        (Method::GET, Some(hash)) => {
            let hash = hash?;
            let bytes = working(move || service.get(hash))
                .await?
                .map_err(|e| failed(e.kind()))?;
            Ok((StatusCode::OK, bytes))
        },
        (Method::PUT, Some(hash)) => {
            let (hash, body) = (hash?, taken(body, usize::MAX).await?);
            let stored = working(move || service.put(hash, &body))
                .await?
                .map_err(|e| failed(e.kind()))?;
            match stored {
                false => Err(StatusCode::UNPROCESSABLE_ENTITY),
                true => Ok((StatusCode::NO_CONTENT, Vec::new())),
            }
        },
        _ => Err(StatusCode::NOT_FOUND),
    }
}

/// What `work` returns, done off the network's threads.
async fn working<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, StatusCode> {
    task::spawn_blocking(work)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

/// The status telling that reading or writing an object failed as `kind`:
/// 404 only if the server does not hold it.
fn failed(kind: ErrorKind) -> StatusCode {
    match kind {
        ErrorKind::StorageFull => StatusCode::INSUFFICIENT_STORAGE,
        ErrorKind::NotFound => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

/// All of `body`, if it is at most `most` bytes, and more of it always
/// comes within [`QUIET`].
async fn taken(body: Incoming, most: usize) -> Result<Vec<u8>, StatusCode> {
    let mut body = Limited::new(body, most);
    let mut bytes = Vec::new();
    loop {
        let frame = timeout(QUIET, body.frame())
            .await
            .map_err(|_| StatusCode::REQUEST_TIMEOUT)?;
        let Some(frame) = frame else {
            return Ok(bytes);
        };
        let frame = frame.map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
        if let Ok(data) = frame.into_data() {
            bytes.extend_from_slice(&data);
        }
    }
}

/// The bearer token `headers` carry, if any.
fn token(headers: &HeaderMap) -> Option<String> {
    let value = headers
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?;
    value
        .strip_prefix("Bearer ")
        .map(str::to_owned)
}

#[cfg(test)]
mod test {
    use super::*;

    use tokio::runtime;

    #[test]
    fn one_address_cannot_take_every_seat_and_seats_are_given_up() {
        let crowd = Crowd::default();
        let peer = |n: u8| IpAddr::from([10, 0, 0, n]);
        let seats: Vec<Seat> = (0..EACH)
            .filter_map(|_| Seat::among(&crowd, peer(1)))
            .collect();
        assert_eq!(seats.len(), EACH);
        assert!(Seat::among(&crowd, peer(1)).is_none(), "no more");
        assert!(
            Seat::among(&crowd, peer(2)).is_some(),
            "others may"
        );
        let full: Vec<Seat> = (3..100)
            .flat_map(|n| (0..EACH).map(move |_| n))
            .filter_map(|n| Seat::among(&crowd, peer(n)))
            .collect();
        assert_eq!(seats.len() + full.len(), ROOM);
        drop((seats, full));
        assert!(locked(&crowd).is_empty());
        let near = |n: u16| IpAddr::from([0x2001, 0xdb8, 0, 1, n, 0, 0, n]);
        let seats: Vec<Seat> = (0..99)
            .filter_map(|n| Seat::among(&crowd, near(n)))
            .collect();
        assert_eq!(seats.len(), EACH, "one network is one place");
    }

    #[test]
    fn a_stranger_does_not_stay_and_a_device_may() {
        let runtime = runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let brief = Duration::from_millis(20);
        let left = |known: bool| {
            let known = Known::new(known.into());
            let stay =
                async { timeout(brief * 5, outstayed(&known, brief)).await };
            runtime.block_on(stay).is_ok()
        };
        assert!(left(false) && !left(true));
    }
}
