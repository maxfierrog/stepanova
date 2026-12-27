//! # Gate Module
//!
//! All that the program answering a question reaches: a door on this
//! computer's own address, open for one job, to those who hold the job's
//! secret. Through it the program asks the model, with the job's secret in
//! place of the API key, which never leaves the server: the gate puts the
//! key in, lets only the job's own model be asked, and offered only the
//! tools the program is given, counts what each answer costs as it passes,
//! and holds the question to its limits. Near one of them the model is told
//! to answer with what it has, with no more tools, so that a question that
//! takes too long still gets an answer. Through it too the program uses the
//! library's tools, with a second secret that the commands it runs are not
//! told: what they were tricked into cannot use the tools unseen.

use std::convert::Infallible;
use std::fs;
use std::fs::File;
use std::io;
use std::io::BufRead;
use std::io::BufReader;
use std::io::ErrorKind;
use std::net;
use std::net::Ipv4Addr;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use anyhow::Error;
use anyhow::Result;
use anyhow::ensure;
use http_body_util::BodyExt;
use http_body_util::Channel;
use http_body_util::Either;
use http_body_util::Full;
use http_body_util::Limited;
use http_body_util::channel::Sender;
use hyper::Method;
use hyper::Request;
use hyper::Response;
use hyper::StatusCode;
use hyper::body::Bytes;
use hyper::body::Incoming;
use hyper::header::AUTHORIZATION;
use hyper::header::CONTENT_TYPE;
use hyper::header::HeaderMap;
use hyper::header::HeaderName;
use hyper::header::HeaderValue;
use hyper::header::ORIGIN;
use hyper::server::conn::http1::Builder;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde_json::Value;
use serde_json::json;
use stepanova_core::hash::Hash;
use stepanova_core::objects::random;
use stepanova_core::session::Tier;
use stepanova_core::wire::Spent;
use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::net::TcpListener;
use tokio::net::UnixListener;
use tokio::runtime;
use tokio::runtime::Handle;
use tokio::runtime::Runtime;
use tokio::sync::OwnedSemaphorePermit;
use tokio::sync::Semaphore;
use tokio::sync::oneshot;
use tokio::task::spawn_blocking;

use crate::claude::Claude;
use crate::confine::DOOR;
use crate::harness::Limits;
use crate::jobs::COSTLY;
use crate::jobs::SPENT;
use crate::jobs::STEPS;
use crate::locked;
use crate::log;
use crate::prices::Usage;
use crate::tools::Tools;

/* CONSTANTS */

/// Where the model is asked, and its tokens counted, as the API has it.
const MESSAGES: &str = "/v1/messages";
const COUNT: &str = "/v1/messages/count_tokens";
/// Where the library's tools are.
pub(crate) const TOOLS: &str = "/mcp";
/// What the names of the library's tools start with, as the program calls
/// them.
const LIBRARY: &str = "mcp__library__";
/// What the kind of the API's own search of the web starts with.
const SEARCH: &str = "web_search_";
/// What a reply sent as it comes says when the API breaks it off, before why.
const BROKEN: &[u8] = b"event: error";
/// What of a request goes on to the API. The rest is left out: what the API
/// may come to offer, and what it does that costs more or reaches further,
/// as servers of tools, a machine to run code on, or a dearer model.
const SENT: [&str; 16] = [
    "context_management",
    "stop_sequences",
    "cache_control",
    "output_config",
    "temperature",
    "tool_choice",
    "max_tokens",
    "metadata",
    "messages",
    "thinking",
    "stream",
    "system",
    "model",
    "tools",
    "top_k",
    "top_p",
];
/// What a picture or a document in a request may come as: with it, never
/// from an address that the API would read, nor from a file it keeps.
const HELD: [&str; 3] = ["base64", "content", "text"];
/// How many requests may be under way at once: what each costs is known
/// only as it is answered, and each takes room.
const ABREAST: usize = 3;
/// How many values a request may be of: each takes far more room once read
/// than it does written.
const VALUES: usize = 200_000;
/// How many searches of the web one request may lead to.
const SEARCHES: u64 = 20;
/// What the library's tools answer to a use the model did not ask for.
const UNASKED: &str = "The model did not ask for this.";
/// The largest a request may be, in bytes: the API's own limit.
const LARGEST: usize = 32 << 20;
/// The largest the use of a tool of the library may be, in bytes.
const USED: usize = 4 << 20;
/// How much of a limit is used, in hundredths, when the model is told to
/// answer.
const NEAR: u64 = 80;
/// The same of the day's tokens, which other questions share.
const DAYS: u64 = 95;
/// How many requests more than its turns a question may make, to answer.
const SPARE: u32 = 3;
/// The headers of a request that go on to the API.
const PASSED: [&str; 2] = ["anthropic-version", "anthropic-beta"];
/// The headers of the API's reply that go on to the program.
const RETURNED: [&str; 2] = ["content-type", "retry-after"];
/// The status of a reply of the API that is overloaded, for a while.
const OVERLOADED: u16 = 529;
/// Why a question fails that the API never answered.
const UNREACHED: &str = "The model's API cannot be reached.";
/// What a model near a limit is told.
const CLOSE: &str = "(From the server, not the user: this question has used \
    nearly all it may of time, turns or money. Use no more tools. Answer \
    now, with what you have, and say what you did not get to.)";

/* TYPE ALIASES */

/// A reply: whole, or as it comes.
type Reply = Response<Either<Full<Bytes>, Channel<Bytes, io::Error>>>;

/// The status of the API's reply, and its headers that are passed on.
type Head = (u16, Vec<(&'static str, HeaderValue)>);

/* ENUMERATIONS */

/// Where a gate is come to.
enum Door {
    Socket(UnixListener),
    Port(TcpListener),
}

/* API STRUCTURES */

/// A gate, open until dropped.
pub(crate) struct Gate {
    runtime: Option<Runtime>,
    keeper: Arc<Keeper>,
    port: u16,
}

/// What a gate lets through.
pub(crate) struct Pass {
    /// What the question may take.
    pub(crate) limits: Limits,
    pub(crate) claude: Arc<Claude>,
    /// The library's tools.
    pub(crate) tools: Tools,
    /// The file that tells the program where they are and what opens them:
    /// gone at its first request, before it can run a command.
    pub(crate) told: PathBuf,
    /// The program's own tools that the model may be offered.
    pub(crate) given: &'static str,
    /// The model that may be asked.
    pub(crate) model: String,
    /// The tier that pays.
    pub(crate) tier: Tier,
}

/* STRUCTURES */

/// What keeps a gate.
struct Keeper {
    /// The requests that may still come beside those under way.
    abreast: Arc<Semaphore>,
    toll: Mutex<Toll>,
    since: Instant,
    secret: String,
    /// What opens the library's tools.
    key: String,
    /// Whether the question is over.
    shut: AtomicBool,
    pass: Pass,
}

/// What a question has taken so far.
#[derive(Default)]
struct Toll {
    /// Why the last request was refused, by the gate or the API.
    refused: Option<String>,
    /// How often the model was asked.
    asked: u32,
    /// The library's tools it asked for and has not been given yet.
    due: Vec<String>,
    spent: Spent,
    /// Whether the model was told to answer.
    told: bool,
}

/// What the stream of an answer has cost, as far as it was heard.
#[derive(Default)]
struct Meter {
    counted: Spent,
    usage: Usage,
    model: String,
}

/* IMPLEMENTATIONS */

impl Gate {
    /// A gate letting `pass` through, under a secret of its own: at a port
    /// of this computer, or, for a program with a network to itself, at
    /// `socket`, which that finds behind the port [`DOOR`].
    pub(crate) fn open(pass: Pass, socket: Option<&Path>) -> Result<Gate> {
        let runtime = runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        let entered = runtime.enter();
        let (door, port) = match socket {
            Some(socket) => (Door::Socket(bound(socket)?), DOOR),
            None => {
                let address = (Ipv4Addr::LOCALHOST, 0);
                let listener = net::TcpListener::bind(address)?;
                listener.set_nonblocking(true)?;
                let port = listener.local_addr()?.port();
                (Door::Port(TcpListener::from_std(listener)?), port)
            },
        };
        drop(entered);
        let keeper = Arc::new(Keeper {
            secret: Hash::new(random()?).to_string(),
            key: Hash::new(random()?).to_string(),
            abreast: Arc::new(Semaphore::new(ABREAST)),
            shut: AtomicBool::new(false),
            toll: Mutex::default(),
            since: Instant::now(),
            pass,
        });
        runtime.spawn(answering(Arc::clone(&keeper), door));
        Ok(Gate {
            runtime: Some(runtime),
            keeper,
            port,
        })
    }

    /// The secret that opens it, but for the library's tools.
    pub(crate) fn secret(&self) -> &str {
        &self.keeper.secret
    }

    /// The secret that opens the library's tools, which the program is told
    /// and the commands it runs are not.
    pub(crate) fn key(&self) -> &str {
        &self.keeper.key
    }

    /// Its port, on this computer's own address.
    pub(crate) fn port(&self) -> u16 {
        self.port
    }

    /// Why it, or the API, refused the last request, if it did.
    pub(crate) fn refused(&self) -> Option<String> {
        locked(&self.keeper.toll)
            .refused
            .clone()
    }

    /// What the question took, in words, for the server's own log.
    pub(crate) fn took(&self) -> String {
        let toll = locked(&self.keeper.toll);
        let (asked, spent) = (toll.asked, toll.spent);
        let dollars = spent.micros as f64 / 1e6;
        let time = self
            .keeper
            .since
            .elapsed()
            .as_secs();
        format!(
            "asked {asked} time(s) in {time} s, {} tokens, ${dollars:.4}",
            spent.tokens
        )
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.keeper
            .shut
            .store(true, Ordering::Relaxed);
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/* Utilities for Gate */

/// Answers whoever comes to `door`, for as long as the gate is open.
async fn answering(keeper: Arc<Keeper>, door: Door) {
    match door {
        Door::Socket(listener) => {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(converse(Arc::clone(&keeper), stream));
            }
        },
        Door::Port(listener) => {
            while let Ok((stream, _)) = listener.accept().await {
                let _ = stream.set_nodelay(true);
                tokio::spawn(converse(Arc::clone(&keeper), stream));
            }
        },
    }
}

/// Answers the requests that come over `stream`.
async fn converse(
    keeper: Arc<Keeper>,
    stream: impl AsyncRead + AsyncWrite + Unpin,
) {
    let service = service_fn(|request| {
        let keeper = Arc::clone(&keeper);
        async move { Ok::<_, Infallible>(answer(keeper, request).await) }
    });
    let _ = Builder::new()
        .serve_connection(TokioIo::new(stream), service)
        .await;
}

/// A socket made at `path`, however long that is: the system takes only a
/// short one, so the folder is opened and named by that.
fn bound(path: &Path) -> Result<UnixListener> {
    let folder = File::open(path.parent().unwrap_or(path))?;
    let name = path
        .file_name()
        .unwrap_or_default();
    let short = Path::new("/proc/self/fd")
        .join(folder.as_raw_fd().to_string())
        .join(name);
    Ok(UnixListener::bind(short)?)
}

/// The reply to `request`: refused without the secret, or from a page in a
/// browser.
async fn answer(keeper: Arc<Keeper>, request: Request<Incoming>) -> Reply {
    let (head, body) = request.into_parts();
    let foreign = head.headers.contains_key(ORIGIN);
    let path = head.uri.path().to_owned();
    let asks = [MESSAGES, COUNT].contains(&path.as_str());
    let refused = match head.method {
        _ if foreign || !keeper.knows(&head.headers, &path) => {
            Some(StatusCode::UNAUTHORIZED)
        },
        _ if !asks && path != TOOLS => Some(StatusCode::NOT_FOUND),
        Method::POST => None,
        _ => Some(StatusCode::METHOD_NOT_ALLOWED),
    };
    if let Some(status) = refused {
        passed_over(body).await;
        return barred(status);
    }
    let (turn, most) = match asks {
        true => {
            let abreast = Arc::clone(&keeper.abreast);
            (abreast.acquire_owned().await.ok(), LARGEST)
        },
        false => (None, USED),
    };
    let Ok(body) = Limited::new(body, most)
        .collect()
        .await
    else {
        return barred(StatusCode::PAYLOAD_TOO_LARGE);
    };
    let body = body.to_bytes();
    if values(&body) > VALUES {
        return barred(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let Ok(body) = serde_json::from_slice::<Value>(&body) else {
        return barred(StatusCode::BAD_REQUEST);
    };
    match asks {
        true => asked(keeper, (path, head.headers), (body, turn)).await,
        false => {
            let used = move || match keeper.due(&body) {
                true => keeper.pass.tools.answer(&body),
                false => Some(unasked(&body)),
            };
            match spawn_blocking(used).await {
                Ok(Some(reply)) => whole(StatusCode::OK, &reply),
                Ok(None) => empty(StatusCode::ACCEPTED),
                Err(_) => barred(StatusCode::INTERNAL_SERVER_ERROR),
            }
        },
    }
}

/// The API's reply to `body`, asked at `path` with `headers`, if the
/// question may still ask, as it comes; its `turn` lasts until it has.
async fn asked(
    keeper: Arc<Keeper>,
    (path, headers): (String, HeaderMap),
    (body, turn): (Value, Option<OwnedSemaphorePermit>),
) -> Reply {
    let (told, heard) = oneshot::channel::<Result<Head, Reply>>();
    let (sender, channel) = Channel::new(16);
    let door = Handle::current();
    spawn_blocking(move || {
        let _turn = turn;
        let reply = keeper
            .let_through(&path, body)
            .map_err(|e| refusal(&format!("{e:#}")))
            .and_then(|body| {
                keeper
                    .carried(&path, &headers, &body.to_string())
                    .map_err(|e| delay(&keeper.lost(&e)))
            });
        match reply {
            Err(refused) => drop(told.send(Err(refused))),
            Ok(reply) => {
                let passed = RETURNED
                    .into_iter()
                    .filter_map(|name| {
                        let value = HeaderValue::from_str(reply.header(name)?);
                        Some((name, value.ok()?))
                    })
                    .collect();
                let _ = told.send(Ok((reply.status(), passed)));
                let from = BufReader::new(reply.into_reader());
                keeper.pour(from, (sender, &door));
            },
        }
    });
    match heard.await {
        Ok(Ok((status, headers))) => {
            let mut reply = Response::new(Either::Right(channel));
            *reply.status_mut() =
                StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
            let headers = headers
                .into_iter()
                .map(|(name, value)| (HeaderName::from_static(name), value));
            reply.headers_mut().extend(headers);
            reply
        },
        Ok(Err(refused)) => refused,
        Err(_) => refusal("The server failed."),
    }
}

/* Utilities for Keeper */

impl Keeper {
    /// Whether `headers` hold the secret that opens `path`, as the API or
    /// the protocol of the tools has it.
    fn knows(&self, headers: &HeaderMap, path: &str) -> bool {
        let due = match path {
            TOOLS => &self.key,
            _ => &self.secret,
        };
        let given = headers
            .get(AUTHORIZATION)
            .and_then(|held| held.to_str().ok())
            .and_then(|held| held.strip_prefix("Bearer "))
            .or_else(|| {
                headers
                    .get("x-api-key")?
                    .to_str()
                    .ok()
            });
        given.is_some_and(|given| {
            Hash::of(given.as_bytes()) == Hash::of(due.as_bytes())
        })
    }

    /// `body`, to be asked at `path`, if the question may still ask it;
    /// near a limit, with word to answer.
    fn let_through(&self, path: &str, body: Value) -> Result<Value> {
        self.passed(path, body)
            .inspect_err(|e| self.refuses(format!("{e:#}")))
    }

    /// Notes `why` a request got no answer, until one does.
    fn refuses(&self, why: String) {
        locked(&self.toll).refused = Some(why);
    }

    /// Notes that the API did not answer, for `e`; and why, in words.
    fn lost(&self, e: &Error) -> String {
        log(format_args!("the API: {e:#}"));
        self.refuses(UNREACHED.into());
        UNREACHED.into()
    }

    fn passed(&self, path: &str, mut body: Value) -> Result<Value> {
        let model = self.pass.model.as_str();
        ensure!(
            body["model"] == model,
            "Only {model} answers this question."
        );
        ensure!(
            carried(&body["messages"]) && carried(&body["system"]),
            "The program asked the API to read what is elsewhere."
        );
        if let Some(asked) = body.as_object_mut() {
            asked.retain(|name, _| SENT.contains(&name.as_str()));
        }
        body.get_mut("tools")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
            .try_for_each(|tool| offered(self.pass.given, tool))?;
        let day = {
            let service = &self.pass.tools.service;
            service.day(&service.tables())?
        };
        ensure!(day < 100, SPENT);
        if path != MESSAGES {
            return Ok(body);
        }
        let limits = &self.pass.limits;
        let mut toll = locked(&self.toll);
        toll.asked += 1;
        if toll.asked == 1 {
            fs::remove_file(&self.pass.told)?;
        }
        ensure!(toll.spent.micros <= 2 * limits.micros, "{COSTLY}");
        ensure!(toll.asked <= limits.turns + SPARE, "{STEPS}");
        let time = part(self.since.elapsed(), limits.time);
        let money = 100 * toll.spent.micros / limits.micros.max(1);
        let near = time.max(money) >= NEAR || day >= DAYS;
        toll.told |= near || toll.asked >= limits.turns;
        if toll.told {
            self.pass
                .tools
                .job
                .takes("Writing the answer");
            close(&mut body);
        }
        Ok(body)
    }

    /// The API's reply to `body`, asked at `path` with the headers of
    /// `headers` that go on to it.
    fn carried(
        &self,
        path: &str,
        headers: &HeaderMap,
        body: &str,
    ) -> Result<ureq::Response> {
        let said: Vec<(&str, &str)> = PASSED
            .into_iter()
            .filter_map(|name| Some((name, headers.get(name)?.to_str().ok()?)))
            .collect();
        self.pass
            .claude
            .carry(path, &said, body)
    }

    /// Passes the reply `from` on to `sender` as it comes, counting what it
    /// says it costs before it is passed on. One who hangs up pays all the
    /// same: it says that last, so it is heard to its end, for as long as
    /// the question is not over. One the API breaks off is lost, as with its
    /// connection: told why, the program would ask for it whole, and that is
    /// silent for longer than a reply may be.
    fn pour(
        &self,
        from: impl BufRead,
        (mut sender, door): (Sender<Bytes, io::Error>, &Handle),
    ) {
        let mut meter = Meter::default();
        let (mut gone, mut broken) = (false, false);
        for line in from.split(b'\n') {
            let mut line = match line {
                Err(e) => {
                    self.lost(&Error::msg(e.to_string()));
                    return sender.abort(e);
                },
                Ok(line) => line,
            };
            self.hear(&mut meter, &line);
            if broken {
                return sender.abort(ErrorKind::ConnectionAborted.into());
            }
            broken = line.starts_with(BROKEN);
            line.push(b'\n');
            gone = gone
                || door
                    .block_on(sender.send_data(line.into()))
                    .is_err();
            if gone && self.shut.load(Ordering::Relaxed) {
                return;
            }
        }
    }

    /// Whether the model asked for what `body` asks of the library's tools,
    /// if it asks for the use of one: each time it asked is good for one.
    /// What opens the tools may be read out of the program by a command.
    fn due(&self, body: &Value) -> bool {
        if body["method"] != "tools/call" {
            return true;
        }
        let name = body["params"]["name"]
            .as_str()
            .unwrap_or_default();
        let mut toll = locked(&self.toll);
        let at = toll
            .due
            .iter()
            .position(|due| due == name);
        at.map(|at| toll.due.swap_remove(at))
            .is_some()
    }

    /// Notes what use of the library's tools `event`, of a reply or a whole
    /// one, asks for.
    fn asks(&self, event: &Value) {
        let whole = event["content"].as_array();
        let named = whole
            .into_iter()
            .flatten()
            .chain([&event["content_block"]])
            .filter(|block| block["type"] == "tool_use")
            .filter_map(|block| block["name"].as_str())
            .filter_map(|name| name.strip_prefix(LIBRARY))
            .map(str::to_owned);
        locked(&self.toll)
            .due
            .extend(named);
    }

    /// Counts what `line` of a reply adds to its cost, as `meter` has it;
    /// or notes why the API refused.
    fn hear(&self, meter: &mut Meter, line: &[u8]) {
        let data = line
            .strip_prefix(b"data: ")
            .unwrap_or(line);
        let Ok(event) = serde_json::from_slice::<Value>(data) else {
            return;
        };
        if let Some(why) = event["error"]["message"].as_str() {
            self.refuses(why.to_owned());
        }
        self.asks(&event);
        let message = match event["message"].is_object() {
            true => &event["message"],
            false => &event,
        };
        if let Some(model) = message["model"].as_str() {
            locked(&self.toll).refused = None;
            meter.model = model.to_owned();
        }
        if !message["usage"].is_object() {
            return;
        }
        meter.usage.hear(&message["usage"]);
        let all = meter.usage.spent(&meter.model);
        let spent = Spent {
            micros: all
                .micros
                .saturating_sub(meter.counted.micros),
            tokens: all
                .tokens
                .saturating_sub(meter.counted.tokens),
        };
        meter.counted = all;
        let mut toll = locked(&self.toll);
        toll.spent.micros += spent.micros;
        toll.spent.tokens += spent.tokens;
        drop(toll);
        let (service, tier) = (&self.pass.tools.service, self.pass.tier);
        service.count(tier, spent);
    }
}

/// Holds `tool`, which the program offers the model, to what it was given:
/// one of `own`, its own, or of the library's, or some searches of the web,
/// the only one that runs at the API. An error if it is another.
fn offered(own: &str, tool: &mut Value) -> Result<()> {
    let name = tool["name"]
        .as_str()
        .unwrap_or_default();
    let searches = match tool["type"].as_str() {
        Some(kind) if kind != "custom" => kind.starts_with(SEARCH),
        _ if named(own, name) => return Ok(()),
        _ => false,
    };
    ensure!(
        searches,
        "The program offered a tool it was not given: {tool:.200}"
    );
    let uses = tool["max_uses"].as_u64();
    tool["max_uses"] = uses
        .map_or(SEARCHES, |uses| uses.min(SEARCHES))
        .into();
    Ok(())
}

/// Whether all that `said` shows the model comes with it.
fn carried(said: &Value) -> bool {
    match said {
        Value::Object(part) => {
            let kind = part
                .get("source")
                .and_then(|source| source["type"].as_str());
            kind.is_none_or(|kind| HELD.contains(&kind))
                && part
                    .iter()
                    .filter(|(name, _)| *name != "input")
                    .all(|(_, held)| carried(held))
        },
        Value::Array(parts) => parts.iter().all(carried),
        _ => true,
    }
}

/// How many values `body`, a text of JSON, is of, about: how often one ends
/// or begins outside its strings.
fn values(body: &[u8]) -> usize {
    let (mut quoted, mut escaped) = (false, false);
    body.iter()
        .filter(|&&byte| {
            let quote = byte == b'"' && !escaped;
            escaped = quoted && byte == b'\\' && !escaped;
            quoted ^= quote;
            !quoted && matches!(byte, b',' | b'[' | b'{')
        })
        .count()
}

/// What the library's tools reply to `body`, the use of one that the model
/// did not ask for.
fn unasked(body: &Value) -> Value {
    let error = json!({ "code": -32_600, "message": UNASKED });
    json!({ "jsonrpc": "2.0", "id": body["id"], "error": error })
}

/// Whether `name` is that of a tool of the library, or among `own`, the
/// program's own that it is given.
pub(crate) fn named(own: &str, name: &str) -> bool {
    name.starts_with(LIBRARY) || own.split(',').any(|n| n == name)
}

/// Tells the model that `body` asks to answer now, and to use no tool.
fn close(body: &mut Value) {
    let tooled = body["tools"]
        .as_array()
        .is_some_and(|tools| !tools.is_empty());
    if tooled {
        body["tool_choice"] = json!({ "type": "none" });
    }
    let last = body["messages"]
        .as_array_mut()
        .and_then(|messages| {
            messages
                .iter_mut()
                .rfind(|message| message["role"] == "user")
        });
    let Some(last) = last else {
        return;
    };
    let word = json!({ "type": "text", "text": CLOSE });
    match &mut last["content"] {
        Value::Array(blocks) => blocks.push(word),
        content => {
            let text = json!({ "type": "text", "text": content.take() });
            *content = json!([text, word]);
        },
    }
}

/// How much of `limit` is `used`, in hundredths.
fn part(used: Duration, limit: Duration) -> u64 {
    let hundredths = 100 * used.as_millis() / limit.as_millis().max(1);
    hundredths as u64
}

/// A reply refusing for good, as the API writes one, so that the program
/// does not ask again.
fn refusal(why: &str) -> Reply {
    let error = json!({ "type": "invalid_request_error", "message": why });
    let body = json!({ "type": "error", "error": error });
    whole(StatusCode::BAD_REQUEST, &body)
}

/// A reply putting off, as the API writes one, so that the program asks
/// again after a while.
fn delay(why: &str) -> Reply {
    let error = json!({ "type": "overloaded_error", "message": why });
    let body = json!({ "type": "error", "error": error });
    let status = StatusCode::from_u16(OVERLOADED);
    whole(
        status.unwrap_or(StatusCode::SERVICE_UNAVAILABLE),
        &body,
    )
}

/// A reply with `status` and `body`.
fn whole(status: StatusCode, body: &Value) -> Reply {
    let body = Full::new(Bytes::from(body.to_string()));
    let mut reply = Response::new(Either::Left(body));
    let json = HeaderValue::from_static("application/json");
    reply
        .headers_mut()
        .insert(CONTENT_TYPE, json);
    *reply.status_mut() = status;
    reply
}

/// Reads `body` to its end, or [`LARGEST`] bytes of it, and keeps none: a
/// client whose request is not read may never read the reply.
async fn passed_over(body: Incoming) {
    let mut body = pin!(Limited::new(body, LARGEST));
    while let Some(Ok(_)) = body.frame().await {}
}

/// A refusal with `status`, saying its name.
fn barred(status: StatusCode) -> Reply {
    let why = status
        .canonical_reason()
        .unwrap_or_default();
    let mut reply = Response::new(Either::Left(Full::from(why)));
    *reply.status_mut() = status;
    reply
}

/// A reply with `status` and nothing else.
fn empty(status: StatusCode) -> Reply {
    let mut reply = Response::new(Either::Left(Full::default()));
    *reply.status_mut() = status;
    reply
}

#[cfg(test)]
mod test {
    use super::*;

    use std::io::Read;
    use std::io::Write;
    use std::net::TcpStream;
    use std::thread;

    use stepanova_core::glyph::GlyphID;
    use stepanova_core::hash::DocID;
    use stepanova_core::session::Asked;
    use tempfile::TempDir;
    use tempfile::tempdir;
    use ureq::post;

    use crate::Service;
    use crate::allowance::Allowance;
    use crate::claude::Models;
    use crate::fetch::Web;
    use crate::jobs::Job;
    use crate::jobs::test::nobody;
    use crate::jobs::today;
    use crate::trial::Api;
    use crate::trial::KEY;
    use crate::trial::MODEL;

    /// A gate to `api`, for a question held to `limits`, of a library in a
    /// new folder.
    fn gate(api: &Api, limits: Limits) -> (TempDir, Arc<Service>, Gate) {
        let dir = tempdir().unwrap();
        let service = Arc::new(Service::open(dir.path()).unwrap());
        let claude = Claude::new(KEY.into(), Models::all(MODEL));
        let told = dir.path().join("tools.json");
        fs::write(&told, "").unwrap();
        let tools = Tools {
            allowance: Allowance::default(),
            work: dir.path().to_owned(),
            ask: Asked {
                ticket: Hash::of(b"asked"),
                version: Hash::of(b"sent"),
                doc: DocID::new([5; 16]),
                turn: GlyphID(1),
            },
            job: Arc::new(Job::begun(nobody())),
            service: Arc::clone(&service),
            web: Web::new().unwrap(),
        };
        let pass = Pass {
            claude: Arc::new(claude.unwrap().at(&api.base)),
            tier: Tier::Balanced,
            model: MODEL.into(),
            given: "Bash",
            limits,
            tools,
            told,
        };
        let gate = Gate::open(pass, None).unwrap();
        (dir, service, gate)
    }

    /// The status and body `gate` answers `body` with at `path`, asked with
    /// `secret` and the header `extra`.
    fn sent(
        gate: &Gate,
        (path, secret): (&str, &str),
        extra: (&str, &str),
        body: &Value,
    ) -> (u16, String) {
        let sent = post(&format!("http://127.0.0.1:{}{path}", gate.port()))
            .set("authorization", &format!("Bearer {secret}"))
            .set(extra.0, extra.1)
            .send_string(&body.to_string());
        match sent {
            Ok(reply) | Err(ureq::Error::Status(_, reply)) => (
                reply.status(),
                reply
                    .into_string()
                    .unwrap_or_default(),
            ),
            Err(e) => panic!("{e}"),
        }
    }

    fn asking(model: &str) -> Value {
        json!({
            "messages": [{ "role": "user", "content": "Why?" }],
            "tools": [{ "name": "Bash" }],
            "model": model,
        })
    }

    #[test]
    fn only_who_holds_the_secret_comes_through() {
        let api = Api::playing(Vec::new(), "Done.");
        let (_dir, _, gate) = gate(&api, Limits::USUAL);
        let none = ("accept", "*/*");
        let secret = gate.secret().to_owned();
        let body = asking(MODEL);
        [MESSAGES, COUNT, TOOLS]
            .into_iter()
            .for_each(|path| {
                let at = (path, "guessed");
                assert_eq!(sent(&gate, at, none, &body).0, 401, "{path}");
                let page = ("origin", "https://example.org");
                let at = (path, secret.as_str());
                assert_eq!(sent(&gate, at, page, &body).0, 401, "a page");
            });
        let other = ("/v1/files", secret.as_str());
        assert_eq!(sent(&gate, other, none, &body).0, 404);
        assert!(api.heard().is_empty(), "nothing went on");
        let port = gate.port();
        drop(gate);
        let shut = post(&format!("http://127.0.0.1:{port}{TOOLS}")).call();
        assert!(matches!(shut, Err(ureq::Error::Transport(_))));
    }

    #[test]
    fn each_secret_opens_its_own_and_the_file_with_one_is_soon_gone() {
        let api = Api::playing(Vec::new(), "Done.");
        let (dir, _, gate) = gate(&api, Limits::USUAL);
        let none = ("accept", "*/*");
        let body = asking(MODEL);
        let asks = (MESSAGES, gate.key());
        assert_eq!(sent(&gate, asks, none, &body).0, 401);
        let tools = (TOOLS, gate.secret());
        assert_eq!(sent(&gate, tools, none, &body).0, 401);
        let told = dir.path().join("tools.json");
        assert!(told.exists(), "until the model is asked");
        let asks = (MESSAGES, gate.secret());
        assert_eq!(sent(&gate, asks, none, &body).0, 200);
        assert!(!told.exists());
    }

    #[test]
    fn a_request_for_what_the_program_was_not_given_goes_no_further() {
        let api = Api::playing(Vec::new(), "Done.");
        let (_dir, _, gate) = gate(&api, Limits::USUAL);
        let at = (MESSAGES, gate.secret());
        let asked = |name: &str, with: Value| {
            let mut body = asking(MODEL);
            body[name] = with;
            sent(&gate, at, ("accept", "*/*"), &body).0
        };
        let fetch = json!([{ "type": "web_fetch_1", "name": "web_fetch" }]);
        let shown = |source: Value| {
            let shown = json!([{ "type": "image", "source": source }]);
            asked(
                "messages",
                json!([{ "role": "user", "content": shown }]),
            )
        };
        let away = json!({ "type": "url", "url": "https://example.org/a" });
        assert_eq!(shown(away), 400);
        assert_eq!(
            shown(json!({ "type": "file", "file_id": "a" })),
            400
        );
        let many = json!(vec![0; VALUES + 1]);
        assert_eq!(asked("messages", many), 413, "too many values");
        assert_eq!(asked("tools", fetch), 400);
        assert_eq!(asked("tools", json!([{ "name": "Task" }])), 400);
        assert!(api.heard().is_empty(), "nothing went on");
        let given = json!([
            { "type": "web_search_1", "name": "a", "max_uses": 1_000_000 },
            { "name": "mcp__library__list" },
            { "name": "Bash" },
        ]);
        assert_eq!(asked("tools", given), 200);
        let held = json!({ "type": "base64", "data": "" });
        assert_eq!(shown(held), 200);
        assert_eq!(
            asked("mcp_servers", json!([{ "name": "x" }])),
            200
        );
        assert_eq!(asked("fallbacks", json!([{ "model": "x" }])), 200);
        let heard = api.heard();
        assert_eq!(heard[0].1["tools"][0]["max_uses"], SEARCHES);
        assert_eq!(heard[2].1, asking(MODEL), "without the rest");
        assert_eq!(heard[3].1, asking(MODEL), "without the rest");
    }

    #[test]
    fn the_model_is_asked_with_the_servers_key_and_its_cost_counted() {
        let api = Api::playing(Vec::new(), "Done.");
        let (_dir, service, gate) = gate(&api, Limits::USUAL);
        let secret = gate.secret().to_owned();
        let at = (MESSAGES, secret.as_str());
        let beta = ("anthropic-beta", "some-beta");
        let (status, said) = sent(&gate, at, beta, &asking(MODEL));
        assert_eq!(status, 200);
        assert!(said.contains("\"text\":\"Done.\""), "{said}");
        let heard = api.heard();
        assert_eq!(heard[0], (KEY.into(), asking(MODEL)), "as it was");
        let spent = service.total(today()).unwrap();
        assert_eq!(spent.tokens, 10 + 200 + 3_000 / 10 + 50);
        let (status, why) = sent(&gate, at, beta, &asking("claude-fable-5-2"));
        assert_eq!(status, 400, "{why}");
        assert!(
            gate.refused()
                .unwrap()
                .contains("Only claude-sonnet")
        );
        assert_eq!(api.heard().len(), 1, "no other model is asked");
    }

    #[test]
    fn a_question_that_has_cost_enough_is_told_to_answer_then_refused() {
        let api = Api::playing(Vec::new(), "Done.");
        let limits = Limits {
            micros: 1_600,
            ..Limits::USUAL
        };
        let (_dir, _, gate) = gate(&api, limits);
        let secret = gate.secret().to_owned();
        let ask = || {
            let at = (MESSAGES, secret.as_str());
            sent(&gate, at, ("accept", "*/*"), &asking(MODEL)).0
        };
        assert_eq!([ask(), ask(), ask(), ask()], [200, 200, 200, 400]);
        let told: Vec<bool> = api
            .heard()
            .iter()
            .map(|(_, body)| body["tool_choice"]["type"] == "none")
            .collect();
        assert_eq!(told, [false, true, true]);
        let (_, last) = &api.heard()[1];
        let content = &last["messages"][0]["content"];
        assert_eq!(content[0]["text"], "Why?");
        assert_eq!(content[1]["text"], CLOSE);
    }

    #[test]
    fn many_at_once_pass_no_limit_and_hanging_up_hides_nothing() {
        let api = Api::playing(Vec::new(), "Done.");
        let limits = Limits {
            micros: 1_600,
            ..Limits::USUAL
        };
        let (_dir, service, gate) = gate(&api, limits);
        let body = asking(MODEL).to_string();
        let mut one = TcpStream::connect(("127.0.0.1", gate.port())).unwrap();
        write!(
            one,
            "POST {MESSAGES} HTTP/1.1\r\nHost: a\r\nX-Api-Key: {}\r\n\
             Content-Length: {}\r\n\r\n{body}",
            gate.secret(),
            body.len()
        )
        .unwrap();
        one.read_exact(&mut [0]).unwrap();
        drop(one);
        let counted = || {
            service
                .total(today())
                .unwrap()
                .tokens
        };
        let since = Instant::now();
        while counted() < 560 && since.elapsed() < limits.time / 100 {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(counted(), 560);
        let at = (MESSAGES, gate.secret());
        let none = ("accept", "*/*");
        let through = thread::scope(|scope| {
            let asked: Vec<_> = (0..12)
                .map(|_| {
                    scope.spawn(|| sent(&gate, at, none, &asking(MODEL)).0)
                })
                .collect();
            asked
                .into_iter()
                .map(|asked| asked.join().unwrap())
                .filter(|status| *status == 200)
                .count()
        });
        assert!(through < 2 + ABREAST, "{through}");
    }

    #[test]
    fn the_librarys_tools_speak_the_protocol_and_wait_for_the_model() {
        let uses = vec![("mcp__library__delete", json!({}))];
        let api = Api::playing(uses, "Done.");
        let (_dir, _, gate) = gate(&api, Limits::USUAL);
        let call = |body: Value| {
            let at = (TOOLS, gate.key());
            let (status, reply) = sent(&gate, at, ("accept", "*/*"), &body);
            (status, serde_json::from_str::<Value>(&reply).ok())
        };
        let (status, hello) = call(json!({
            "params": { "protocolVersion": "2025-06-18" },
            "method": "initialize",
            "jsonrpc": "2.0",
            "id": 0,
        }));
        assert_eq!(status, 200);
        let result = &hello.unwrap()["result"];
        assert_eq!(result["protocolVersion"], "2025-06-18");
        let noted = json!({
            "method": "notifications/initialized",
            "jsonrpc": "2.0",
        });
        assert_eq!(call(noted), (202, None), "a notice gets no reply");
        let unknown = json!({ "jsonrpc": "2.0", "id": 1, "method": "x" });
        let (_, unknown) = call(unknown);
        assert_eq!(unknown.unwrap()["error"]["code"], -32_601);
        let list = json!({ "id": "a", "method": "tools/list" });
        let (_, tools) = call(list);
        let tools = &tools.unwrap()["result"]["tools"];
        assert_eq!(tools.as_array().unwrap().len(), 14);
        let delete = json!({
            "params": { "name": "delete", "arguments": {} },
            "method": "tools/call",
            "id": 2,
        });
        let (_, done) = call(delete.clone());
        assert_eq!(done.unwrap()["error"]["message"], UNASKED);
        let asks = (MESSAGES, gate.secret());
        sent(&gate, asks, ("accept", "*/*"), &asking(MODEL));
        let (_, done) = call(delete.clone());
        assert_eq!(done.unwrap()["result"]["isError"], true);
        let (_, done) = call(delete);
        assert_eq!(
            done.unwrap()["error"]["message"],
            UNASKED,
            "once each"
        );
    }
}
