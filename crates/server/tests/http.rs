//! The server over real HTTP on loopback: pairing, envelopes and raw
//! objects.

use std::fs;
use std::fs::Permissions;
use std::io::Read;
use std::io::Write;
use std::io::pipe;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use native_tls::TlsConnector;
use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::Hash;
use stepanova_core::pairing::Secret;
use stepanova_core::wire::Again;
use stepanova_core::wire::Hello;
use stepanova_core::wire::MESSAGES;
use stepanova_core::wire::Message;
use stepanova_core::wire::OBJECTS;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;
use stepanova_server::Service;
use stepanova_server::http;
use stepanova_server::pair::code;
use stepanova_server::revoke;
use tempfile::TempDir;
use tempfile::tempdir;
use tokio::runtime::Runtime;
use ureq::AgentBuilder;

/// A server on a free loopback port, in a fresh directory: both.
fn served() -> (TempDir, String) {
    let dir = tempdir().unwrap();
    let service = Arc::new(Service::open(dir.path()).unwrap());
    let runtime = Runtime::new().unwrap();
    let listener = runtime
        .block_on(http::bind("127.0.0.1:0".parse().unwrap()))
        .unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || runtime.block_on(http::serve(service, listener)));
    (dir, format!("https://{address}"))
}

/// A client taking any server's certificate, as the server's is its own.
fn client() -> ureq::Agent {
    let tls = TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .danger_accept_invalid_hostnames(true)
        .build()
        .unwrap();
    AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .build()
}

/// Who asks: a device paired by a code made in the server's folder.
const DEVICE: DeviceID = DeviceID::new([3; 16]);

/// A request any stranger may send.
fn hello() -> Request {
    Request::Hello(Hello::ours(DEVICE))
}

/// Sends `request` to the server at `base`, carrying `token` if any, and
/// reads its answer.
fn ask(base: &str, token: Option<&str>, request: Request) -> Response {
    let body = seal(&Message::Request(request));
    let reply = bearing(client().post(&format!("{base}{MESSAGES}")), token)
        .send_bytes(&body)
        .unwrap();
    read(reply)
}

/// The answer `reply` holds.
fn read(reply: ureq::Response) -> Response {
    let mut bytes = Vec::new();
    reply
        .into_reader()
        .read_to_end(&mut bytes)
        .unwrap();
    match open::<Message>(&bytes).unwrap() {
        Message::Response(response, _) => response,
        Message::Request(_) => panic!("a request back"),
    }
}

/// The token [`DEVICE`] has once paired with the server at `base`, whose
/// folder is `dir`.
fn paired(dir: &Path, base: &str) -> String {
    let code = code(dir).unwrap();
    let der = fs::read(dir.join("tls.der")).unwrap();
    let proof = Secret::new(&code, Hash::of(&der)).asks(DEVICE);
    let pair = Request::Pair {
        device: DEVICE,
        proof,
    };
    match ask(base, None, pair) {
        Response::Grant { token, .. } => token,
        refused => panic!("{refused:?}"),
    }
}

/// `request`, carrying `token` as a bearer token if there is one.
fn bearing(request: ureq::Request, token: Option<&str>) -> ureq::Request {
    match token {
        Some(token) => request.set("Authorization", &format!("Bearer {token}")),
        None => request,
    }
}

#[test]
fn what_a_browser_sends_and_envelopes_too_large_are_refused() {
    let (_dir, base) = served();
    let hello = seal(&Message::Request(hello()));
    let post = || client().post(&format!("{base}{MESSAGES}"));
    let headers = [
        ("Origin", "http://example.org"),
        ("Sec-Fetch-Site", "cross-site"),
    ];
    headers
        .into_iter()
        .for_each(|(name, value)| {
            let sent = post()
                .set(name, value)
                .send_bytes(&hello);
            assert!(
                matches!(sent, Err(ureq::Error::Status(403, _))),
                "{name}"
            );
        });
    assert!(
        post().send_bytes(&hello).is_ok(),
        "a device is answered"
    );
    let large = vec![0; 17 << 10];
    let sent = post().send_bytes(&large);
    let refused = matches!(
        sent,
        Err(ureq::Error::Status(413, _) | ureq::Error::Transport(_))
    );
    assert!(refused, "a stranger's, larger than pairing takes");
}

#[test]
fn a_device_revoked_while_it_sends_is_refused() {
    let (dir, base) = served();
    let token = paired(dir.path(), &base);
    let url = format!("{base}{MESSAGES}");
    let said = seal(&Message::Request(Request::Feed(0, false)));
    let (last, first) = said.split_last().unwrap();
    let (rest, mut sent) = pipe().unwrap();
    sent.write_all(first).unwrap();
    let asking = thread::spawn(move || {
        let reply = bearing(client().post(&url), Some(&token)).send(rest);
        read(reply.unwrap())
    });
    thread::sleep(Duration::from_millis(300));
    revoke(dir.path(), "03").unwrap();
    sent.write_all(&[*last]).unwrap();
    drop(sent);
    let refused = asking.join().unwrap();
    assert!(
        matches!(refused, Response::Refused { .. }),
        "{refused:?}"
    );
}

#[test]
fn objects_and_envelopes_cross_the_link_once_paired() {
    let (dir, base) = served();
    let bytes = b"an object";
    let hash = Hash::of(bytes);
    let url = format!("{base}{OBJECTS}{hash}");
    let refused = ask(&base, None, Request::Have(vec![hash]));
    assert!(
        matches!(
            refused,
            Response::Refused {
                again: Again::Allowed,
                ..
            }
        ),
        "not paired: {refused:?}"
    );
    let unpaired = client()
        .put(&url)
        .send_bytes(bytes);
    assert!(matches!(
        unpaired,
        Err(ureq::Error::Status(401, _))
    ));
    let token = paired(dir.path(), &base);
    let token = Some(token.as_str());
    assert_eq!(
        ask(&base, token, Request::Have(vec![hash])),
        Response::Missing(vec![hash])
    );
    bearing(client().put(&url), token)
        .send_bytes(bytes)
        .unwrap();
    assert_eq!(
        ask(&base, token, Request::Have(vec![hash])),
        Response::Missing(Vec::new())
    );
    [None, Some("made up")]
        .into_iter()
        .for_each(|stranger| {
            let read = bearing(client().get(&url), stranger).call();
            assert!(
                matches!(read, Err(ureq::Error::Status(401, _))),
                "nobody else reads a note: {stranger:?}"
            );
        });
    let mut back = Vec::new();
    bearing(client().get(&url), token)
        .call()
        .unwrap()
        .into_reader()
        .read_to_end(&mut back)
        .unwrap();
    assert_eq!(back, bytes);
    let name = hash.to_string();
    let file = dir
        .path()
        .join("objects")
        .join(&name[..2])
        .join(&name);
    let mode = |m| fs::set_permissions(&file, Permissions::from_mode(m));
    mode(0o000).unwrap();
    let unread = bearing(client().get(&url), token).call();
    mode(0o400).unwrap();
    assert!(
        matches!(unread, Err(ureq::Error::Status(500, _))),
        "a read that fails is no absence: {unread:?}"
    );
    let absent = format!("{base}{OBJECTS}{}", Hash::of(b"absent"));
    let missing = bearing(client().get(&absent), token).call();
    assert!(matches!(
        missing,
        Err(ureq::Error::Status(404, _))
    ));
    let large = vec![7; 8 << 20];
    let url = format!("{base}{OBJECTS}{}", Hash::of(&large));
    bearing(client().put(&url), token)
        .send_bytes(&large)
        .expect("a file larger than a request body usually is");
    let other = format!("{base}{OBJECTS}{}", Hash::of(b"else"));
    let wrong = bearing(client().put(&other), token).send_bytes(bytes);
    assert!(
        matches!(wrong, Err(ureq::Error::Status(422, _))),
        "bytes that are not the object are refused"
    );
}
