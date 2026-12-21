//! The server over real HTTP on loopback: envelopes and raw objects.

use std::env;
use std::fs;
use std::io::Read;
use std::process;
use std::sync::Arc;
use std::thread;

use stepanova_core::codec::open;
use stepanova_core::codec::seal;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::Hash;
use stepanova_core::wire::MESSAGES;
use stepanova_core::wire::Message;
use stepanova_core::wire::OBJECTS;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;
use stepanova_server::Service;
use stepanova_server::http;
use tokio::runtime::Runtime;

/// A server on a free loopback port, and its address.
fn served(name: &str) -> String {
    let dir = env::temp_dir()
        .join(format!("stepanova-http-{name}-{}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    let service =
        Arc::new(Service::open(&dir, DeviceID::new([9; 16])).unwrap());
    let runtime = Runtime::new().unwrap();
    let listener = runtime
        .block_on(http::bind("127.0.0.1:0".parse().unwrap()))
        .unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || runtime.block_on(http::serve(service, listener)));
    format!("http://{address}")
}

/// Sends `request` to the server at `base` and reads its answer.
fn ask(base: &str, request: Request) -> Response {
    let body = seal(&Message::Request(request));
    let reply = ureq::post(&format!("{base}{MESSAGES}"))
        .send_bytes(&body)
        .unwrap();
    let mut bytes = Vec::new();
    reply
        .into_reader()
        .read_to_end(&mut bytes)
        .unwrap();
    match open::<Message>(&bytes).unwrap() {
        Message::Response(response) => response,
        Message::Request(_) => panic!("a request back"),
    }
}

#[test]
fn objects_and_envelopes_cross_the_link() {
    let base = served("link");
    let bytes = b"an object";
    let hash = Hash::of(bytes);
    assert_eq!(
        ask(&base, Request::Have(vec![hash])),
        Response::Missing(vec![hash])
    );
    let url = format!("{base}{OBJECTS}{hash}");
    ureq::put(&url)
        .send_bytes(bytes)
        .unwrap();
    assert_eq!(
        ask(&base, Request::Have(vec![hash])),
        Response::Missing(Vec::new())
    );
    let mut back = Vec::new();
    ureq::get(&url)
        .call()
        .unwrap()
        .into_reader()
        .read_to_end(&mut back)
        .unwrap();
    assert_eq!(back, bytes);
    let large = vec![7; 8 << 20];
    let url = format!("{base}{OBJECTS}{}", Hash::of(&large));
    ureq::put(&url)
        .send_bytes(&large)
        .expect("a file larger than a request body usually is");
    let wrong = ureq::put(&format!("{base}{OBJECTS}{}", Hash::of(b"else")))
        .send_bytes(bytes);
    assert!(
        wrong.is_err(),
        "bytes that are not the object are refused"
    );
}
