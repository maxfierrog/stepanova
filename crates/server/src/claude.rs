//! # Claude Module
//!
//! The model behind the agent: Claude, through the Messages API over HTTPS.
//! Each tier names a model the server is configured with, and the effort
//! the question asks with is the model's effort. The answer is streamed, so
//! a job taken back stops reading at once and drops the connection. Where
//! the API offers it, a question a model declines on safety grounds is
//! answered by the fallback the API picks, server-side.

use std::io::BufRead;
use std::io::BufReader;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use native_tls::TlsConnector;
use serde_json::Value;
use serde_json::json;
use stepanova_core::session::Effort;
use stepanova_core::session::Tier;
use ureq::Agent;
use ureq::AgentBuilder;

use crate::agent::Part;
use crate::agent::Prompt;
use crate::agent::SYSTEM;
use crate::agent::Speaker;

/* CONSTANTS */

const FALLBACK: &str = "server-side-fallback-2026-07-01";
const URL: &str = "https://api.anthropic.com/v1/messages";
const VERSION: &str = "2026-10-21";
const MAXIMUM: u32 = 64_000;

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

/// What the model answered: its Markdown, and the model that wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    /// The answer.
    pub markdown: String,
    /// The model.
    pub model: String,
}

/// Claude, reached with an API key.
pub struct Claude {
    models: Models,
    agent: Agent,
    key: String,
}

/* IMPLEMENTATIONS */

impl Default for Models {
    fn default() -> Self {
        Self {
            strongest: "claude-opus-5-5".into(),
            balanced: "claude-sonnet-5-5".into(),
            fast: "claude-haiku-5-5".into(),
        }
    }
}

impl Models {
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
    /// Claude through API key `key`, its tiers backed by `models`.
    pub fn new(key: String, models: Models) -> Result<Self> {
        let tls = TlsConnector::new()?;
        let agent = AgentBuilder::new()
            .tls_connector(Arc::new(tls))
            .build();
        Ok(Self { models, agent, key })
    }

    /// The model's answer to `prompt`, read until it ends or `stop` is set.
    pub fn complete(
        &self,
        prompt: &Prompt,
        stop: &AtomicBool,
    ) -> Result<Completion> {
        let model = self.models.of(prompt.params.tier);
        let fallbacks = !model.contains("haiku");
        let request = self
            .agent
            .post(URL)
            .set("x-api-key", &self.key)
            .set("anthropic-version", VERSION)
            .set("content-type", "application/json");
        let request = match fallbacks {
            true => request.set("anthropic-beta", FALLBACK),
            false => request,
        };
        let body = body(prompt, model, fallbacks).to_string();
        let reply = request
            .send_string(&body)
            .map_err(|e| match e {
                ureq::Error::Status(code, reply) => {
                    let text = reply
                        .into_string()
                        .unwrap_or_default();
                    anyhow!("The model's API answered {code}: {text}")
                },
                other => other.into(),
            })?;
        read(BufReader::new(reply.into_reader()), stop)
    }
}

/// The request for `prompt` to `model`, streamed, with the API's fallback
/// for a declined question if `fallbacks`.
fn body(prompt: &Prompt, model: &str, fallbacks: bool) -> Value {
    let effort = match prompt.params.effort {
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Low => "low",
    };
    let mut body = json!({
        "output_config": { "effort": effort },
        "messages": messages(prompt),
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
/// merged into one message, so the roles alternate.
fn messages(prompt: &Prompt) -> Vec<Value> {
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
    said.into_iter()
        .map(|(speaker, content)| {
            let role = match speaker {
                Speaker::Agent => "assistant",
                Speaker::User => "user",
            };
            json!({ "role": role, "content": content })
        })
        .collect()
}

/// `part` as a content block.
fn content(part: &Part) -> Value {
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

/// The answer the event stream `events` carries, read until it ends, or
/// until `stop` is set; a declined question or an error event fails.
fn read(events: impl BufRead, stop: &AtomicBool) -> Result<Completion> {
    let mut markdown = String::new();
    let mut model = String::new();
    let mut ended = None;
    for line in events.lines() {
        if stop.load(Ordering::Relaxed) {
            bail!("Stopped.");
        }
        let line = line?;
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        let event: Value = serde_json::from_str(data)?;
        match event["type"].as_str() {
            Some("message_start") => {
                model = event["message"]["model"]
                    .as_str()
                    .unwrap_or_default()
                    .into();
            },
            Some("content_block_delta") => {
                let delta = &event["delta"];
                if delta["type"] == "text_delta" {
                    markdown.push_str(
                        delta["text"]
                            .as_str()
                            .unwrap_or_default(),
                    );
                }
            },
            Some("message_delta") => {
                ended = event["delta"]["stop_reason"]
                    .as_str()
                    .map(str::to_owned);
            },
            Some("error") => {
                bail!("The model failed: {}", event["error"]["message"])
            },
            _ => {},
        }
    }
    if ended.as_deref() == Some("refusal") {
        bail!("The model declined the question.");
    }
    Ok(Completion { markdown, model })
}

#[cfg(test)]
mod test {
    use super::*;

    use std::io::Cursor;

    use stepanova_core::session::Params;

    use crate::agent::Said;

    fn prompt() -> Prompt {
        let said = |speaker, part| Said {
            parts: vec![part],
            speaker,
        };
        Prompt {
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
    fn a_question_becomes_alternating_messages_with_its_effort() {
        let sent = body(&prompt(), "claude-opus-5-5", true);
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
        assert!(
            body(&prompt(), "claude-haiku-5-5", false)["fallbacks"].is_null()
        );
    }

    #[test]
    fn the_answer_is_read_from_the_stream() {
        let stream = "event: message_start\n\
            data: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-opus-5-5\"}}\n\n\
            event: content_block_delta\n\
            data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"\"}}\n\n\
            data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"It is \"}}\n\n\
            data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"$4$.\"}}\n\n\
            data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n";
        let running = AtomicBool::new(false);
        let answer = read(Cursor::new(stream), &running).unwrap();
        assert_eq!(answer.markdown, "It is $4$.");
        assert_eq!(answer.model, "claude-opus-5-5");
        let refused = stream.replace("end_turn", "refusal");
        assert!(read(Cursor::new(refused), &running).is_err());
        let stopped = AtomicBool::new(true);
        assert!(read(Cursor::new(stream), &stopped).is_err());
    }
}
