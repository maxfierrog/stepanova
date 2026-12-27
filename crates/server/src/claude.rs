//! # Claude Module
//!
//! The model behind the agent: Claude, through the Messages API over HTTPS.
//! Each tier names a model the server is configured with. The program that
//! answers questions asks Claude for itself, and has its requests carried
//! here, so that the key stays with the server.

use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use anyhow::Result;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use native_tls::TlsConnector;
use serde_json::Value;
use serde_json::json;
use stepanova_core::session::Tier;
use stepanova_core::wire::Spent;
use ureq::Agent;
use ureq::AgentBuilder;
use ureq::Response;

use crate::agent::Part;
use crate::locked;

/* CONSTANTS */

const API: &str = "https://api.anthropic.com";
const VERSION: &str = "2026-10-21";
/// How long to wait for the API to take the connection.
const CONNECT: Duration = Duration::from_secs(30);
/// How long the stream may go quiet before the answer is given up.
const QUIET: Duration = Duration::from_secs(120);
/// How long to wait for the list of the models the key may use.
const LISTING: Duration = Duration::from_secs(10);
/// How long that list is taken to hold.
const HOLDS: Duration = Duration::from_secs(3600);

/* TYPE ALIASES */

/// The models the key may use, and when the API listed them.
type Listed = Option<(Instant, Vec<String>)>;

/* API STRUCTURES */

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
    listed: Mutex<Listed>,
    models: Models,
    agent: Agent,
    base: String,
    key: String,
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
    /// Claude through `key`, `models` behind the tiers. Each request has a
    /// connection of its own: one that is kept is no longer limited in how
    /// long it may go quiet.
    pub fn new(key: String, models: Models) -> Result<Self> {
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

#[cfg(test)]
mod test {
    use super::*;

    use std::io::BufRead;
    use std::io::BufReader;
    use std::io::Write;
    use std::net::TcpListener;
    use std::net::TcpStream;
    use std::sync::mpsc::channel;
    use std::thread;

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
        let claude = Claude::new("key".into(), Models::all("one"));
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
}
