//! # Trial Module
//!
//! A stand-in for the model's API, for tests: it asks for the use of one
//! tool after another, as a script says, and then answers; and it keeps
//! what it was asked. So the program behind the answers is run for real,
//! and nothing is spent.

use std::io::BufRead;
use std::io::BufReader;
use std::io::Read;
use std::io::Write;
use std::net::TcpListener;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serde_json::Value;
use serde_json::json;

use crate::locked;

/* CONSTANTS */

/// The key the server holds in a test.
pub(crate) const KEY: &str = "trial-key-the-server-holds";

/// The model behind every tier in a test.
pub(crate) const MODEL: &str = "claude-sonnet-5-5";

/// How long the stand-in takes to answer.
const DELAY: Duration = Duration::from_millis(20);

/* TYPE ALIASES */

/// The use of a tool: its name, and what it is given.
pub(crate) type Use = (&'static str, Value);

/// A request, by its number from 1, and how it is not answered as the script
/// has it.
pub(crate) type Odd = (usize, Slip);

/* ENUMERATIONS */

/// How the stand-in fails to answer.
#[derive(Clone, Copy)]
pub(crate) enum Slip {
    /// With this text, cut off as too long.
    Long(&'static str),
    /// By breaking off, half way, as overloaded.
    Broken,
    /// Not at all.
    Silent,
}

/* API STRUCTURES */

/// The stand-in, answering at `base` until the test ends.
pub(crate) struct Api {
    pub(crate) base: String,
    heard: Arc<Mutex<Vec<(String, Value)>>>,
}

/* IMPLEMENTATIONS */

impl Api {
    /// One asking for each of `uses` in turn, and then answering `last`.
    pub(crate) fn playing(uses: Vec<Use>, last: &'static str) -> Api {
        Self::scripted(uses, last, None)
    }

    /// As [`Api::playing`], but for the one request `odd`.
    pub(crate) fn faltering(
        uses: Vec<Use>,
        last: &'static str,
        odd: Odd,
    ) -> Api {
        Self::scripted(uses, last, Some(odd))
    }

    fn scripted(uses: Vec<Use>, last: &'static str, odd: Option<Odd>) -> Api {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let heard: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let (kept, uses) = (Arc::clone(&heard), Arc::new(uses));
        thread::spawn(move || {
            listener
                .incoming()
                .flatten()
                .for_each(|stream| {
                    let (kept, uses) = (Arc::clone(&kept), Arc::clone(&uses));
                    thread::spawn(move || {
                        reply(stream, &kept, (&uses, last, odd));
                    });
                });
        });
        Api { base, heard }
    }

    /// The bodies it was sent, each with the key it came with.
    pub(crate) fn heard(&self) -> Vec<(String, Value)> {
        locked(&self.heard).clone()
    }

    /// What each use of a tool gave, in order, as text.
    pub(crate) fn results(&self) -> Vec<String> {
        let heard = self.heard();
        let longest = heard
            .iter()
            .map(|(_, body)| results(body))
            .max_by_key(Vec::len);
        longest.unwrap_or_default()
    }
}

/* Utilities for Api */

/// Answers the one request `stream` brings, keeping it in `kept`.
fn reply(
    mut stream: TcpStream,
    kept: &Mutex<Vec<(String, Value)>>,
    (uses, last, odd): (&[Use], &str, Option<Odd>),
) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let head: Vec<String> = reader
        .by_ref()
        .lines()
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty())
        .collect();
    let field = |name: &str| {
        head.iter().find_map(|line| {
            let (key, value) = line.split_once(": ")?;
            key.eq_ignore_ascii_case(name)
                .then(|| value.to_owned())
        })
    };
    let size = field("content-length").and_then(|size| size.parse().ok());
    let mut body = vec![0; size.unwrap_or(0)];
    reader
        .read_exact(&mut body)
        .unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let key = field("x-api-key").unwrap_or_default();
    let done = results(&body).len();
    locked(kept).push((key, body.clone()));
    let asked = locked(kept).len();
    let odd = odd.filter(|(at, _)| *at == asked);
    if matches!(odd, Some((_, Slip::Silent))) {
        return;
    }
    let bare = body["tool_choice"]["type"] == "none"
        || body["tools"][0]["type"]
            .as_str()
            .is_some_and(|kind| kind.starts_with("web_search"));
    let next = uses.get(done).filter(|_| !bare);
    let (next, last, ends) = match (odd, next) {
        (Some((_, Slip::Long(text))), _) => (None, text, "max_tokens"),
        (_, Some(next)) => (Some(next), last, "tool_use"),
        (_, None) => (None, last, "end_turn"),
    };
    thread::sleep(DELAY);
    let mut events = events(&body["model"], asked, (next, last, ends));
    if matches!(odd, Some((_, Slip::Broken))) {
        let error = json!({ "type": "overloaded_error", "message": "Busy" });
        let error = json!({ "type": "error", "error": error });
        let half = events.find("event: content_block_stop");
        events.truncate(half.unwrap_or_default());
        events.push_str(&format!("event: error\ndata: {error}\n\n"));
    }
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
         Connection: close\r\nContent-Length: {}\r\n\r\n{events}",
        events.len()
    );
}

/// What each use of a tool gave, by the conversation in `body`.
fn results(body: &Value) -> Vec<String> {
    let blocks = |value: &Value| {
        value
            .as_array()
            .cloned()
            .unwrap_or_default()
    };
    blocks(&body["messages"])
        .iter()
        .flat_map(|message| blocks(&message["content"]))
        .filter(|block| block["type"] == "tool_result")
        .map(|block| match &block["content"] {
            Value::String(text) => text.clone(),
            parts => blocks(parts)
                .iter()
                .map(|part| match part["type"].as_str() {
                    Some("text") => part["text"]
                        .as_str()
                        .unwrap()
                        .into(),
                    kind => format!("({kind:?})"),
                })
                .collect::<Vec<String>>()
                .join("\n"),
        })
        .collect()
}

/// The stream of an answer from `model`, its `n`th: the use of a tool, or,
/// without one, the text `last`; and why it `ends`.
fn events(
    model: &Value,
    n: usize,
    (next, last, ends): (Option<&Use>, &str, &str),
) -> String {
    let (block, delta) = match next {
        Some((name, input)) => (
            json!({
                "type": "tool_use",
                "id": format!("toolu_{n}"),
                "name": name,
                "input": {},
            }),
            json!({
                "partial_json": input.to_string(),
                "type": "input_json_delta",
            }),
        ),
        None => (
            json!({ "type": "text", "text": "" }),
            json!({ "type": "text_delta", "text": last }),
        ),
    };
    let usage = json!({
        "cache_creation_input_tokens": 200,
        "cache_read_input_tokens": 3_000,
        "input_tokens": 10,
        "output_tokens": 1,
    });
    let message = json!({
        "id": format!("msg_{n}"),
        "type": "message",
        "role": "assistant",
        "content": [],
        "model": model,
        "stop_reason": null,
        "stop_sequence": null,
        "usage": usage,
    });
    let ended = json!({ "stop_reason": ends, "stop_sequence": null });
    [
        json!({ "type": "message_start", "message": message }),
        json!({
            "type": "content_block_start",
            "content_block": block,
            "index": 0,
        }),
        json!({ "type": "content_block_delta", "delta": delta, "index": 0 }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({
            "type": "message_delta",
            "delta": ended,
            "usage": { "output_tokens": 50 },
        }),
        json!({ "type": "message_stop" }),
    ]
    .iter()
    .map(|event| {
        let kind = event["type"]
            .as_str()
            .unwrap_or_default();
        format!("event: {kind}\ndata: {event}\n\n")
    })
    .collect()
}
