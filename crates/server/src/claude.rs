//! # Claude Module
//!
//! The model behind the agent: Claude, through the Messages API over HTTPS.
//! Each tier names a model the server is configured with, and the effort
//! the question asks with is the model's effort. The answer is streamed, so
//! a job taken back stops reading at once and drops the connection. Where
//! the API offers it, a question a model declines on safety grounds is
//! answered by the fallback the API picks, server-side. A program that asks
//! Claude for itself has its requests carried here, so that the key stays
//! with the server.

use std::io::BufRead;
use std::io::BufReader;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;
use std::time::Instant;

use anyhow::Result;
use anyhow::bail;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use native_tls::TlsConnector;
use serde_json::Value;
use serde_json::json;
use stepanova_core::session::Tier;
use stepanova_core::wire::Spent;
use thiserror::Error;
use ureq::Agent;
use ureq::AgentBuilder;
use ureq::Response;

use crate::agent::Part;
use crate::agent::Prompt;
use crate::agent::SYSTEM;
use crate::agent::Speaker;
use crate::jobs::DECLINED;
use crate::locked;
use crate::prices::Usage;

/* CONSTANTS */

const FALLBACK: &str = "server-side-fallback-2026-07-01";
const API: &str = "https://api.anthropic.com";
const VERSION: &str = "2026-10-21";
const MAXIMUM: u32 = 64_000;
/// How long to wait for the API to take the connection.
const CONNECT: Duration = Duration::from_secs(30);
/// How long the stream may go quiet before the answer is given up.
const QUIET: Duration = Duration::from_secs(120);
/// How many times a request the API turned away for now is made again.
const RETRIES: u32 = 2;
/// The longest wait before trying again, whatever the API asks.
const LONGEST: Duration = Duration::from_secs(60);
const STEP: Duration = Duration::from_millis(100);
/// How long to wait for the list of the models the key may use.
const LISTING: Duration = Duration::from_secs(10);
/// How long that list is taken to hold.
const HOLDS: Duration = Duration::from_secs(3600);

/* TYPE ALIASES */

/// The models the key may use, and when the API listed them.
type Listed = Option<(Instant, Vec<String>)>;

/* API STRUCTURES */

/// An answer that did not come, as `why` says, and what it had cost by
/// then, which is paid for all the same.
#[derive(Debug, Error)]
#[error("{why}")]
pub struct Unanswered {
    /// Why it did not come.
    pub why: String,
    /// What it cost, if that is not counted yet.
    pub spent: Spent,
}

/// The model behind each tier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Models {
    /// The strongest tier's.
    pub strongest: String,
    /// The balanced tier's.
    pub balanced: String,
    /// The fast tier's.
    pub fast: String,
}

/// What the model answered: its Markdown, the model that wrote it, and
/// whether it was cut short.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    /// The answer.
    pub markdown: String,
    /// The model.
    pub model: String,
    /// What it cost, if that is not counted yet.
    pub spent: Spent,
    /// Whether it stopped at its length limit, rather than where the model
    /// ended it.
    pub cut: bool,
}

/// Claude, reached with an API key.
pub struct Claude {
    /// Whether what it reads is cached an hour, rather than five minutes.
    hour: bool,
    listed: Mutex<Listed>,
    models: Models,
    agent: Agent,
    base: String,
    key: String,
}

/* STRUCTURES */

/// What a stream of events has said so far: the answer's Markdown, the
/// model, whether the message stopped and why it ended, and what it read
/// and wrote.
#[derive(Default)]
struct Said {
    ended: Option<String>,
    markdown: String,
    model: String,
    stopped: bool,
    usage: Usage,
}

/* IMPLEMENTATIONS */

impl Models {
    /// Every tier backed by `model`.
    pub fn all(model: &str) -> Self {
        Self {
            strongest: model.into(),
            balanced: model.into(),
            fast: model.into(),
        }
    }

    /// The model behind `tier`.
    pub fn of(&self, tier: Tier) -> &str {
        match tier {
            Tier::Strongest => &self.strongest,
            Tier::Balanced => &self.balanced,
            Tier::Fast => &self.fast,
        }
    }
}

impl Claude {
    /// Claude through `key`, `models` behind the tiers, what it reads
    /// cached an hour if `hour`, and else five minutes. Each request has a
    /// connection of its own: one that is kept is no longer limited in how
    /// long it may go quiet.
    pub fn new(key: String, models: Models, hour: bool) -> Result<Self> {
        let tls = TlsConnector::new()?;
        let agent = AgentBuilder::new()
            .tls_connector(Arc::new(tls))
            .max_idle_connections(0)
            .timeout_connect(CONNECT)
            .timeout_read(QUIET)
            .build();
        Ok(Self {
            listed: Mutex::default(),
            base: API.into(),
            models,
            agent,
            hour,
            key,
        })
    }

    /// The same, reached at `base` instead of Anthropic's address, as a
    /// test's own server is.
    pub fn at(self, base: &str) -> Self {
        let base = base.to_owned();
        Self { base, ..self }
    }

    /// The model behind each tier.
    pub fn models(&self) -> &Models {
        &self.models
    }

    /// Whether the key may use `model`, by the API's list of those it may;
    /// nothing if the list cannot be had. Asking costs nothing, and the
    /// list is asked for again only once an hour.
    pub fn allows(&self, model: &str) -> Option<bool> {
        let mut listed = locked(&self.listed);
        let holds = listed
            .as_ref()
            .is_some_and(|(when, _)| when.elapsed() < HOLDS);
        if !holds {
            *listed = Some((Instant::now(), self.list().ok()?));
        }
        let dated = |id: &str| {
            id.strip_prefix(model)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with("-20"))
        };
        listed
            .as_ref()
            .map(|(_, ids)| ids.iter().any(|id| dated(id)))
    }

    /// The models the API lists for the key.
    fn list(&self) -> Result<Vec<String>> {
        let text = self
            .agent
            .get(&format!("{}/v1/models?limit=1000", self.base))
            .set("anthropic-version", VERSION)
            .set("x-api-key", &self.key)
            .timeout(LISTING)
            .call()?
            .into_string()?;
        let list: Value = serde_json::from_str(&text)?;
        let ids = list["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|model| model["id"].as_str())
            .map(str::to_owned)
            .collect();
        Ok(ids)
    }

    /// Carries a request another program wrote to `path` of the API, with
    /// the headers `said` and the server's key: the API's reply, whatever
    /// its status.
    pub(crate) fn carry(
        &self,
        path: &str,
        said: &[(&str, &str)],
        body: &str,
    ) -> Result<Response> {
        let request = self
            .agent
            .post(&format!("{}{path}", self.base))
            .set("content-type", "application/json")
            .set("x-api-key", &self.key);
        let request = said
            .iter()
            .fold(request, |request, (name, value)| {
                request.set(name, value)
            });
        match request.send_string(body) {
            Ok(reply) | Err(ureq::Error::Status(_, reply)) => Ok(reply),
            Err(other) => Err(other.into()),
        }
    }

    /// The model's answer to `prompt`, read until it ends or `stop` is set.
    /// A request the API turns away for now (overloaded, rate limited, or
    /// failing) is made again, up to [`RETRIES`] times, after the wait the
    /// API asks for, or a growing one.
    pub fn complete(
        &self,
        prompt: &Prompt,
        stop: &AtomicBool,
    ) -> Result<Completion> {
        let model = self.models.of(prompt.params.tier);
        let fallbacks = !model.contains("haiku");
        let body = body(prompt, model, (fallbacks, self.hour)).to_string();
        let mut tries = 0;
        let reply = loop {
            let request = self
                .agent
                .post(&format!("{}/v1/messages", self.base))
                .set("x-api-key", &self.key)
                .set("anthropic-version", VERSION)
                .set("content-type", "application/json");
            let request = match fallbacks {
                true => request.set("anthropic-beta", FALLBACK),
                false => request,
            };
            match request.send_string(&body) {
                Ok(reply) => break reply,
                Err(ureq::Error::Status(code, reply))
                    if tries < RETRIES && passing(code) =>
                {
                    tries += 1;
                    let asked = reply
                        .header("retry-after")
                        .and_then(|secs| secs.parse().ok())
                        .map(Duration::from_secs);
                    let wait = asked.unwrap_or(Duration::from_secs(1 << tries));
                    pause(wait.min(LONGEST), stop)?;
                },
                Err(ureq::Error::Status(code, reply)) => {
                    let text = reply
                        .into_string()
                        .unwrap_or_default();
                    bail!(complaint(code, &text))
                },
                Err(other) => return Err(other.into()),
            }
        };
        read(BufReader::new(reply.into_reader()), stop)
    }
}

/// The request for `prompt` to `model`, streamed, with the API's fallback
/// for a declined question if `fallbacks`, and what it reads cached an hour
/// if `hour`.
fn body(
    prompt: &Prompt,
    model: &str,
    (fallbacks, hour): (bool, bool),
) -> Value {
    let effort = prompt.params.effort.name();
    let mut body = json!({
        "output_config": { "effort": effort },
        "messages": messages(prompt, hour),
        "max_tokens": MAXIMUM,
        "system": SYSTEM,
        "stream": true,
        "model": model,
    });
    if fallbacks {
        body["fallbacks"] = json!("default");
    }
    body
}

/// The conversation as the API takes it: each speaker's turns in a row
/// merged into one message, so the roles alternate; the last block marked
/// as a cache breakpoint, so the next question in the session, which
/// starts with all of this, reads it from the cache, kept an hour if
/// `hour`, and else five minutes.
fn messages(prompt: &Prompt, hour: bool) -> Vec<Value> {
    let mut said: Vec<(Speaker, Vec<Value>)> = Vec::new();
    prompt
        .turns
        .iter()
        .for_each(|turn| {
            let parts = turn.parts.iter().map(content);
            match said.last_mut() {
                Some((speaker, blocks)) if *speaker == turn.speaker => {
                    blocks.extend(parts)
                },
                _ => said.push((turn.speaker, parts.collect())),
            }
        });
    if let Some((_, blocks)) = said.last_mut()
        && let Some(last) = blocks.last_mut()
    {
        last["cache_control"] = match hour {
            true => json!({ "type": "ephemeral", "ttl": "1h" }),
            false => json!({ "type": "ephemeral" }),
        };
    }
    said.into_iter()
        .map(|(speaker, content)| {
            let role = match speaker {
                Speaker::Agent => "assistant",
                Speaker::User | Speaker::Other => "user",
            };
            json!({ "role": role, "content": content })
        })
        .collect()
}

/// `part` as a content block.
pub(crate) fn content(part: &Part) -> Value {
    match part {
        Part::Image(png) => json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": "image/png",
                "data": STANDARD.encode(png),
            },
        }),
        Part::Text(text) => json!({ "type": "text", "text": text }),
    }
}

/// Whether a request the API answered with status `code` may pass if made
/// again: a timeout, a conflict, a rate limit, or a failure on its side.
fn passing(code: u16) -> bool {
    matches!(code, 408 | 409 | 429) || code >= 500
}

/// Why the API answered a request with status `code` and `body`, in its own
/// words if it gives any.
fn complaint(code: u16, body: &str) -> String {
    let error = serde_json::from_str::<Value>(body).unwrap_or_default();
    let why = error["error"]["message"]
        .as_str()
        .unwrap_or(body);
    match code {
        401 => format!("The server's API key was refused: {why}"),
        _ => format!("The model's API answered {code}: {why}"),
    }
}

/// Waits `wait`, failing at once if `stop` is set meanwhile.
fn pause(wait: Duration, stop: &AtomicBool) -> Result<()> {
    let steps = (wait.as_millis() / STEP.as_millis()).max(1);
    (0..steps).try_for_each(|_| {
        if stop.load(Ordering::Relaxed) {
            bail!("Stopped.");
        }
        thread::sleep(STEP);
        Ok(())
    })
}

/// The answer the event stream `events` carries, read until it ends, or
/// until `stop` is set. It is an answer only if the stream ends where the
/// model ended its turn, or, cut short, at its length limit or at as much
/// as the model can take in: a stream that breaks off, a declined question
/// and an error event all fail.
fn read(events: impl BufRead, stop: &AtomicBool) -> Result<Completion> {
    let mut said = Said::default();
    let heard = events
        .lines()
        .try_for_each(|line| said.hear(&line?, stop));
    let spent = said.usage.spent(&said.model);
    let unanswered = |why: &str| -> Result<Completion> {
        let why = why.to_owned();
        Err(Unanswered { spent, why }.into())
    };
    if let Err(e) = heard {
        return unanswered(&format!("{e:#}"));
    }
    match (said.stopped, said.ended.as_deref()) {
        (false, _) => unanswered("The answer broke off."),
        (
            true,
            Some(
                end @ ("end_turn"
                | "max_tokens"
                | "model_context_window_exceeded"),
            ),
        ) => Ok(Completion {
            cut: end != "end_turn",
            markdown: said.markdown,
            model: said.model,
            spent,
        }),
        (true, Some("refusal")) => unanswered(DECLINED),
        (true, other) => {
            unanswered(&format!("The answer ended early: {other:?}."))
        },
    }
}

impl Said {
    /// Takes in `line` of the stream. Fails if the model says it failed,
    /// the line is not an event, or `stop` is set.
    fn hear(&mut self, line: &str, stop: &AtomicBool) -> Result<()> {
        if stop.load(Ordering::Relaxed) {
            bail!("Stopped.");
        }
        let Some(data) = line.strip_prefix("data: ") else {
            return Ok(());
        };
        let event: Value = serde_json::from_str(data)?;
        match event["type"].as_str() {
            Some("message_start") => {
                let message = &event["message"];
                self.model = message["model"]
                    .as_str()
                    .unwrap_or_default()
                    .into();
                self.usage.hear(&message["usage"]);
            },
            Some("content_block_delta") => {
                let delta = &event["delta"];
                if delta["type"] == "text_delta" {
                    let text = delta["text"]
                        .as_str()
                        .unwrap_or_default();
                    self.markdown.push_str(text);
                }
            },
            Some("message_delta") => {
                self.ended = event["delta"]["stop_reason"]
                    .as_str()
                    .map(str::to_owned);
                self.usage.hear(&event["usage"]);
            },
            Some("message_stop") => self.stopped = true,
            Some("error") => {
                let why = event["error"]["message"]
                    .as_str()
                    .unwrap_or("it does not say why");
                bail!("The model failed: {why}")
            },
            _ => {},
        }
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use stepanova_core::session::Effort;

    use std::io::Cursor;
    use std::io::Write;
    use std::net::TcpListener;
    use std::net::TcpStream;
    use std::sync::mpsc::channel;

    use stepanova_core::session::Params;

    use crate::agent::Said;

    fn prompt() -> Prompt {
        let said = |speaker, part| Said {
            parts: vec![part],
            speaker,
        };
        Prompt {
            above: String::new(),
            left: 0,
            turns: vec![
                said(Speaker::User, Part::Image(b"png".to_vec())),
                said(Speaker::Agent, Part::Text("Four.".into())),
                said(
                    Speaker::User,
                    Part::Text("(The page is blank.)".into()),
                ),
                said(Speaker::User, Part::Image(b"more".to_vec())),
            ],
            params: Params {
                effort: Effort::High,
                tier: Tier::Strongest,
            },
        }
    }

    #[test]
    fn each_request_has_a_connection_of_its_own() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (came, comes) = channel();
        thread::spawn(move || {
            listener
                .incoming()
                .flatten()
                .for_each(|stream| {
                    came.send(()).unwrap();
                    thread::spawn(move || listing(stream));
                });
        });
        let claude = Claude::new("key".into(), Models::all("one"), false);
        let claude = claude.unwrap().at(&base);
        (0..2).for_each(|_| assert_eq!(claude.list().unwrap(), ["one"]));
        assert_eq!(comes.try_iter().count(), 2);
    }

    /// Answers every request that comes over `stream`, as one that is kept.
    fn listing(mut stream: TcpStream) {
        let body = r#"{"data":[{"id":"one"}]}"#;
        let size = body.len();
        let reply =
            format!("HTTP/1.1 200 OK\r\ncontent-length: {size}\r\n\r\n{body}");
        BufReader::new(stream.try_clone().unwrap())
            .lines()
            .map_while(Result::ok)
            .filter(String::is_empty)
            .for_each(|_| {
                stream
                    .write_all(reply.as_bytes())
                    .unwrap()
            });
    }

    #[test]
    fn what_the_api_refuses_is_told_in_its_own_words() {
        let body = r#"{"type":"error","error":{"type":"authentication_error",
            "message":"invalid x-api-key"},"request_id":"req_1"}"#;
        assert_eq!(
            complaint(401, body),
            "The server's API key was refused: invalid x-api-key"
        );
        assert_eq!(
            complaint(502, "Bad gateway"),
            "The model's API answered 502: Bad gateway"
        );
    }

    #[test]
    fn a_question_becomes_alternating_messages_with_its_effort() {
        let sent = body(&prompt(), "claude-opus-5-5", (true, false));
        assert_eq!(sent["model"], "claude-opus-5-5");
        assert_eq!(sent["output_config"]["effort"], "high");
        assert_eq!(sent["fallbacks"], "default");
        assert_eq!(sent["stream"], true);
        let messages = sent["messages"]
            .as_array()
            .unwrap();
        let roles: Vec<&str> = messages
            .iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect();
        assert_eq!(
            roles,
            ["user", "assistant", "user"],
            "the last two merged"
        );
        let image = &messages[0]["content"][0];
        assert_eq!(image["type"], "image");
        assert_eq!(image["source"]["media_type"], "image/png");
        assert_eq!(image["source"]["data"], STANDARD.encode(b"png"));
        assert_eq!(
            messages[2]["content"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let marked: Vec<bool> = messages
            .iter()
            .flat_map(|m| m["content"].as_array().unwrap())
            .map(|block| block["cache_control"]["type"] == "ephemeral")
            .collect();
        assert_eq!(
            marked,
            [false, false, false, true],
            "one breakpoint, at the end"
        );
        assert!(
            body(&prompt(), "claude-haiku-5-5", (false, false))["fallbacks"]
                .is_null()
        );
        let long = body(&prompt(), "claude-haiku-5-5", (false, true));
        let blocks = long["messages"][2]["content"]
            .as_array()
            .unwrap();
        let ttl = &blocks[blocks.len() - 1]["cache_control"]["ttl"];
        assert_eq!(ttl, "1h", "cached an hour");
    }

    #[test]
    fn only_what_may_pass_later_is_tried_again() {
        assert!(
            [408, 409, 429, 500, 529]
                .into_iter()
                .all(passing)
        );
        assert!(
            ![400, 401, 403, 404, 413]
                .into_iter()
                .any(passing)
        );
        let stop = AtomicBool::new(true);
        assert!(
            pause(Duration::from_secs(60), &stop).is_err(),
            "at once"
        );
    }

    #[test]
    fn the_answer_is_read_from_the_stream() {
        let stream = "event: message_start\n\
            data: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-opus-5-5\",\"usage\":{\"input_tokens\":10,\"cache_read_input_tokens\":20,\"output_tokens\":1}}}\n\n\
            event: content_block_delta\n\
            data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"\"}}\n\n\
            data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"It is \"}}\n\n\
            data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"$4$.\"}}\n\n\
            data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":7}}\n\n\
            data: {\"type\":\"message_stop\"}\n\n";
        let running = AtomicBool::new(false);
        let answer = read(Cursor::new(stream), &running).unwrap();
        assert_eq!(answer.markdown, "It is $4$.");
        assert_eq!(answer.model, "claude-opus-5-5");
        let spent = Spent {
            micros: 10 * 4 + 4 + 7 * 20,
            tokens: 10 + 2 + 7,
        };
        assert_eq!(answer.spent, spent, "read, cached, written");
        let refused = stream.replace("end_turn", "refusal");
        assert!(read(Cursor::new(refused), &running).is_err());
        assert!(!answer.cut);
        let long = stream.replace("end_turn", "max_tokens");
        let cut = read(Cursor::new(long), &running).unwrap();
        assert!(
            cut.cut && cut.markdown == answer.markdown,
            "cut short"
        );
        let (broken, _) = stream.split_at(
            stream
                .find("data: {\"type\":\"message_stop")
                .unwrap(),
        );
        assert!(
            read(Cursor::new(broken), &running).is_err(),
            "broke off"
        );
        let stopped = AtomicBool::new(true);
        assert!(read(Cursor::new(stream), &stopped).is_err());
    }
}
