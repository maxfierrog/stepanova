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
//! Nothing waits for ever: a handshake, a request's head, every read of
//! its body and every piece of an answer taken are bounded in time, which
//! also ends what a pulled cable left half sent; so are the connections open,
//! in all and from one place; and a stranger's lasts no longer than pairing
//! takes. The service's work runs off the network's threads.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::io::ErrorKind;
use std::net::IpAddr;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::task::Context;
use std::task::Poll;
use std::time::Duration;
use std::time::Instant;

use anyhow::Result;
use http_body_util::BodyExt;
use http_body_util::Limited;
use hyper::Method;
use hyper::Request;
use hyper::Response as Reply;
use hyper::StatusCode;
use hyper::body::Body;
use hyper::body::Bytes;
use hyper::body::Frame;
use hyper::body::Incoming;
use hyper::body::SizeHint;
use hyper::header::AUTHORIZATION;
use hyper::header::HeaderMap;
use hyper::header::ORIGIN;
use hyper::header::RANGE;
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
use stepanova_core::wire::Request as Asked;
use tokio::net::TcpListener;
use tokio::net::TcpStream;
use tokio::select;
use tokio::sync::Mutex as Knocks;
use tokio::sync::Notify;
use tokio::task;
use tokio::time;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;

use crate::Service;
use crate::locked;

/* CONSTANTS */

/// The largest an envelope may be, in bytes: objects travel apart.
const ENVELOPE: usize = 16 << 20;
/// The largest an object may be: it is held whole, to see that it is itself.
const OBJECT: usize = 1 << 30;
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
/// How long a stranger's pairing waits, one after another: those who try
/// one code after another try few while one holds.
const KNOCK: Duration = Duration::from_millis(50);
static KNOCKS: Knocks<()> = Knocks::const_new(());
/// How much of an answer is given at once.
const PIECE: usize = 64 << 10;

/* TYPE ALIASES */

/// The connections that are open, in the order they came.
type Crowd = Arc<Mutex<BTreeMap<u64, Guest>>>;

/* STRUCTURES */

/// How a connection fares: when anything last moved on it, whether a device
/// paired has asked for something on it, and whether it is to go, as another
/// needs its place.
struct Pulse {
    beat: Mutex<Instant>,
    known: AtomicBool,
    goes: Notify,
}

/// An answer's bytes, of which every piece taken is a beat of `pulse`.
struct Given {
    pulse: Arc<Pulse>,
    rest: Bytes,
}

/// A connection that is open: where it is from, and how it fares.
struct Guest {
    pulse: Arc<Pulse>,
    peer: IpAddr,
}

/// A connection's place among those open, given up when dropped.
struct Seat {
    pulse: Arc<Pulse>,
    crowd: Crowd,
    number: u64,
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
            let pulse = Arc::clone(&seat.pulse);
            select! {
                () = converse(service, tls, tcp, &pulse) => {},
                () = pulse.goes.notified() => {},
            }
            drop(seat);
        });
    }
}

/* Utilities for serve */

impl Seat {
    /// A seat among `crowd` for a connection from `peer`. If there is no
    /// room, there or for its place, the stranger who came first has to go,
    /// so that none keeps a device out by staying; if all are devices, there
    /// is no seat.
    fn among(crowd: &Crowd, peer: IpAddr) -> Option<Self> {
        let peer = place(peer);
        let mut seats = locked(crowd);
        let near = |guest: &Guest| guest.peer == peer;
        let own = seats
            .values()
            .filter(|guest| near(guest))
            .count();
        if own >= EACH || seats.len() >= ROOM {
            let first = seats
                .iter()
                .filter(|(_, guest)| own < EACH || near(guest))
                .find(|(_, guest)| {
                    !guest
                        .pulse
                        .known
                        .load(Ordering::Relaxed)
                })
                .map(|(number, _)| *number)?;
            let gone = seats.remove(&first)?;
            gone.pulse.goes.notify_one();
        }
        let number = seats
            .last_key_value()
            .map_or(0, |(last, _)| last + 1);
        let pulse = Arc::new(Pulse::default());
        let guest = Guest {
            pulse: Arc::clone(&pulse),
            peer,
        };
        seats.insert(number, guest);
        let crowd = Arc::clone(crowd);
        Some(Self {
            number,
            crowd,
            pulse,
        })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut seats = locked(&self.crowd);
        let own = seats
            .get(&self.number)
            .is_some_and(|guest| Arc::ptr_eq(&guest.pulse, &self.pulse));
        if own {
            seats.remove(&self.number);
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
/// has stayed for long; `pulse` is told how it fares.
async fn converse(
    service: Arc<Service>,
    tls: TlsAcceptor,
    tcp: TcpStream,
    pulse: &Arc<Pulse>,
) {
    let _ = tcp.set_nodelay(true);
    let Ok(Ok(stream)) = timeout(BRIEF, tls.accept(tcp)).await else {
        return;
    };
    let answering = service_fn(|request| {
        let (service, pulse) = (Arc::clone(&service), Arc::clone(pulse));
        async move {
            let answer = answer(service, request, &pulse).await;
            let (code, bytes) = answer.unwrap_or_else(|code| (code, vec![]));
            let rest = Bytes::from(bytes);
            let mut reply = Reply::new(Given { pulse, rest });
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
        () = pulse.stops(STAY, QUIET) => {},
    }
}

impl Default for Pulse {
    fn default() -> Self {
        Self {
            beat: Mutex::new(Instant::now()),
            known: AtomicBool::default(),
            goes: Notify::new(),
        }
    }
}

impl Pulse {
    /// Notes that something moved.
    fn beats(&self) {
        *locked(&self.beat) = Instant::now();
    }

    /// Waits until the connection has lasted for `stay` and is a stranger's,
    /// or nothing has moved on it for `still`.
    async fn stops(&self, stay: Duration, still: Duration) {
        time::sleep(stay).await;
        let lasts = || {
            self.known.load(Ordering::Relaxed)
                && locked(&self.beat).elapsed() < still
        };
        while lasts() {
            time::sleep(stay).await;
        }
    }
}

impl Body for Given {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.pulse.beats();
        let most = self.rest.len().min(PIECE);
        let piece = self.rest.split_to(most);
        Poll::Ready((most > 0).then(|| Ok(Frame::data(piece))))
    }

    fn is_end_stream(&self) -> bool {
        self.rest.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.rest.len() as u64)
    }
}

/// The status and body `service` answers `request` with, or the status it
/// refuses it with, its connection's `pulse` told of what moves, and of a
/// device paired. What fails on the server's side is a 500, which a device
/// tries again. A device is asked for anew once all it sent has come, which
/// may take long: it may have been revoked.
async fn answer(
    service: Arc<Service>,
    request: Request<Incoming>,
    pulse: &Pulse,
) -> Result<(StatusCode, Vec<u8>), StatusCode> {
    pulse.beats();
    let (head, body) = request.into_parts();
    if head.headers.contains_key(ORIGIN) || head.headers.contains_key(FETCH) {
        return Err(StatusCode::FORBIDDEN);
    }
    let token = token(&head.headers);
    let asked = Arc::clone(&service);
    let allowed = move || {
        asked
            .allows(token.as_deref())
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
    };
    let known = working(allowed.clone()).await??;
    pulse
        .known
        .fetch_or(known, Ordering::Relaxed);
    let path = head.uri.path();
    let named = path
        .strip_prefix(OBJECTS)
        .map(|name| Hash::parse(name).ok_or(StatusCode::BAD_REQUEST));
    match (head.method, named) {
        (Method::POST, None) if path == MESSAGES => {
            let body = match known {
                true => taken(body, ENVELOPE, pulse).await?,
                false => timeout(BRIEF, taken(body, STRANGE, pulse))
                    .await
                    .map_err(|_| StatusCode::REQUEST_TIMEOUT)??,
            };
            let Ok(Message::Request(request)) = open::<Message>(&body) else {
                return Err(StatusCode::BAD_REQUEST);
            };
            if !known && matches!(request, Asked::Pair { .. }) {
                let _one = KNOCKS.lock().await;
                time::sleep(KNOCK).await;
            }
            let reply = move || {
                let known = allowed()?;
                Ok::<_, StatusCode>(service.reply(request, known))
            };
            Ok((StatusCode::OK, seal(&working(reply).await??)))
        },
        (_, Some(_)) if !known => Err(StatusCode::UNAUTHORIZED),
        (Method::GET, Some(hash)) => {
            let hash = hash?;
            let mut bytes = working(move || service.get(hash))
                .await?
                .map_err(|e| failed(e.kind()))?;
            Ok(match rest(&head.headers) {
                Some(from @ 1..) if from < bytes.len() => {
                    (StatusCode::PARTIAL_CONTENT, bytes.split_off(from))
                },
                _ => (StatusCode::OK, bytes),
            })
        },
        (Method::PUT, Some(hash)) => {
            let hash = hash?;
            let body = taken(body, OBJECT, pulse).await?;
            let stored = move || match allowed()? {
                true => service
                    .put(hash, &body)
                    .map_err(|e| failed(e.kind())),
                false => Err(StatusCode::UNAUTHORIZED),
            };
            match working(stored).await?? {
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
/// comes within [`QUIET`], each a beat of `pulse`.
async fn taken(
    body: Incoming,
    most: usize,
    pulse: &Pulse,
) -> Result<Vec<u8>, StatusCode> {
    let mut body = Limited::new(body, most);
    let mut bytes = Vec::new();
    loop {
        let frame = timeout(QUIET, body.frame())
            .await
            .map_err(|_| StatusCode::REQUEST_TIMEOUT)?;
        let Some(frame) = frame else {
            return Ok(bytes);
        };
        pulse.beats();
        let frame = frame.map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
        if let Ok(data) = frame.into_data() {
            bytes.extend_from_slice(&data);
        }
    }
}

/// The byte from which on `headers` ask for the rest of an object, if they do.
fn rest(headers: &HeaderMap) -> Option<usize> {
    let value = headers.get(RANGE)?.to_str().ok()?;
    let from = value.strip_prefix("bytes=")?;
    from.strip_suffix('-')?
        .parse()
        .ok()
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
        let paired = |seat: Seat| {
            seat.pulse
                .known
                .store(true, Ordering::Relaxed);
            seat
        };
        let seats: Vec<Seat> = (0..EACH)
            .filter_map(|_| Seat::among(&crowd, peer(1)))
            .map(paired)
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
            .map(paired)
            .collect();
        assert_eq!(seats.len() + full.len(), ROOM);
        drop((seats, full));
        assert!(locked(&crowd).is_empty());
        let near = |n: u16| IpAddr::from([0x2001, 0xdb8, 0, 1, n, 0, 0, n]);
        let seats: Vec<Seat> = (0..99)
            .filter_map(|n| Seat::among(&crowd, near(n)))
            .map(paired)
            .collect();
        assert_eq!(seats.len(), EACH, "one network is one place");
    }

    #[test]
    fn a_stranger_goes_when_another_needs_the_seat_and_a_device_stays() {
        let crowd = Crowd::default();
        let peer = |n: usize| IpAddr::from([10, 0, 0, (n / EACH) as u8]);
        let seats: Vec<Seat> = (0..ROOM)
            .filter_map(|n| Seat::among(&crowd, peer(n)))
            .collect();
        seats[0]
            .pulse
            .known
            .store(true, Ordering::Relaxed);
        let there = |n: usize| {
            let number = seats[n].number;
            locked(&crowd).contains_key(&number)
        };
        let _near = Seat::among(&crowd, peer(EACH)).unwrap();
        assert!(!there(EACH), "the first from the same place");
        let _far = Seat::among(&crowd, [10, 9, 9, 9].into()).unwrap();
        assert!(
            there(0) && !there(1),
            "the first who is a stranger"
        );
        assert_eq!(locked(&crowd).len(), ROOM);
        drop(seats);
        assert_eq!(locked(&crowd).len(), 2, "only the last two stay");
    }

    #[test]
    fn a_stranger_does_not_stay_and_a_device_may() {
        let runtime = runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let brief = Duration::from_millis(20);
        let left = |known: bool, still: Duration| {
            let pulse = Pulse {
                known: known.into(),
                ..Pulse::default()
            };
            let stay =
                async { timeout(brief * 10, pulse.stops(brief, still)).await };
            runtime.block_on(stay).is_ok()
        };
        assert!(left(false, QUIET) && !left(true, QUIET));
        assert!(
            left(true, brief * 3),
            "but not once nothing moves"
        );
    }
}
