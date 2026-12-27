//! # Fetch Module
//!
//! What the agent reads of the web: a page or a file, by its address. The agent
//! asks for addresses it found in text nobody vouches for, so only the open
//! internet is reached: a name that leads to this computer, by any address it
//! has, or to the network it is on, is refused, however it is written and
//! wherever a page sends on to. How much is read, and for how long, are
//! bounded, and nothing says who asks. A web page is given as its text, each
//! link with its address.

use std::collections::BTreeSet;
use std::io;
use std::io::ErrorKind;
use std::io::Read;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::Ipv6Addr;
use std::net::SocketAddr;
use std::net::ToSocketAddrs;
use std::net::UdpSocket;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;
use anyhow::bail;
use native_tls::TlsConnector;
use stepanova_epub::letters::decoded;
use stepanova_epub::letters::letter;
use ureq::Agent;
use ureq::AgentBuilder;

use crate::locked;

/* CONSTANTS */

/// The most a file may hold, in bytes.
const LARGEST: u64 = 100 << 20;
/// The most of a page that is read as text, in bytes: it takes many times as
/// much while it is.
const PAGE: usize = 8 << 20;
/// The longest kind a site may say a file is of, and what one is of that
/// says none.
const KIND: usize = 60;
const PLAIN: &str = "application/octet-stream";
const CONNECT: Duration = Duration::from_secs(15);
/// What machines at Azure ask of themselves, at an address like any other.
const KEEPER: Ipv4Addr = Ipv4Addr::new(168, 63, 129, 16);
/// How long a file may take, all told.
const WHOLE: Duration = Duration::from_secs(120);
const REDIRECTS: u32 = 5;
/// What the sites asked are told of who asks.
const NAME: &str = "Mozilla/5.0 (compatible; library-reader)";
/// The tags of a page whose content is not its text.
const UNREAD: [&str; 6] = [
    "script", "style", "noscript", "template", "svg", "head",
];
/// The tags that part lines.
pub(crate) const LINES: [&str; 22] = [
    "blockquote",
    "article",
    "section",
    "header",
    "footer",
    "table",
    "div",
    "pre",
    "nav",
    "br",
    "dd",
    "dl",
    "dt",
    "h1",
    "h2",
    "h3",
    "h4",
    "li",
    "ol",
    "tr",
    "ul",
    "p",
];

/// The ports sites answer on: this computer may have an address on the open
/// internet too, and answer on others what is not for everyone.
const PORTS: [u16; 2] = [80, 443];
/// Held while a file is taken in, so that no more are at once than these.
static TURNS: [Mutex<()>; 3] = [const { Mutex::new(()) }; 3];

/* API STRUCTURES */

/// What an address holds.
pub(crate) struct Fetched {
    /// What it says it is, such as `text/html`.
    pub(crate) kind: String,
    pub(crate) bytes: Vec<u8>,
    /// Where it was found, past any redirects.
    pub(crate) url: String,
}

/// What reads the web.
pub(crate) struct Web {
    agent: Agent,
}

/* IMPLEMENTATIONS */

impl Web {
    /// What reads the open internet alone.
    pub(crate) fn new() -> Result<Self> {
        Self::reaching(|at| PORTS.contains(&at.port()) && open(at.ip()))
    }

    /// What reads the addresses that `may` be reached.
    pub(crate) fn reaching(may: fn(SocketAddr) -> bool) -> Result<Self> {
        let agent = AgentBuilder::new()
            .tls_connector(Arc::new(TlsConnector::new()?))
            .resolver(move |name: &str| resolved(name, may))
            .try_proxy_from_env(false)
            .timeout_connect(CONNECT)
            .redirects(REDIRECTS)
            .user_agent(NAME)
            .timeout(WHOLE)
            .build();
        Ok(Self { agent })
    }

    /// What `url` holds.
    pub(crate) fn get(&self, url: &str) -> Result<Fetched> {
        if !url.starts_with("https://") && !url.starts_with("http://") {
            bail!("Only http and https addresses can be read.");
        }
        let free = TURNS
            .iter()
            .find_map(|turn| turn.try_lock().ok());
        let _turn = free.unwrap_or_else(|| locked(&TURNS[0]));
        let reply = match self.agent.get(url).call() {
            Err(ureq::Error::Status(code, _)) => {
                bail!("The site answered {code}.")
            },
            Err(e) => bail!("The site cannot be reached: {e}"),
            Ok(reply) => reply,
        };
        let kind = Some(reply.content_type())
            .filter(|kind| named(kind))
            .unwrap_or(PLAIN)
            .to_owned();
        let url = reply.get_url().to_owned();
        let bytes = all(reply.into_reader())?;
        Ok(Fetched { kind, bytes, url })
    }
}

/// All that `from` holds, unless that is more than a file may.
pub(crate) fn all(from: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    from.take(LARGEST + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LARGEST {
        bail!("It is larger than {} MB.", LARGEST >> 20);
    }
    Ok(bytes)
}

impl Fetched {
    /// Whether it is longer than its text is read.
    pub(crate) fn cut(&self) -> bool {
        self.bytes.len() > PAGE
    }

    /// Its text, as far as it is read, if it is a web page or plain text.
    pub(crate) fn text(&self) -> Option<String> {
        let kind = self.kind.to_ascii_lowercase();
        let ends = |with: &str| kind.ends_with(with);
        let plainly = kind.starts_with("text/")
            || ["/json", "/xml", "+json", "+xml"]
                .into_iter()
                .any(ends);
        let read = &self.bytes[..self.bytes.len().min(PAGE)];
        match kind.as_str() {
            "text/html" | "application/xhtml+xml" => {
                Some(plain(&decoded(read)))
            },
            _ => plainly.then(|| decoded(read)),
        }
    }
}

/* Utilities for Web */

/// Whether `kind`, which a site says a file is of, looks like one: it is told
/// to the agent, and a site says what it will.
fn named(kind: &str) -> bool {
    let known = |c: char| c.is_ascii_alphanumeric() || "/+-._".contains(c);
    (1..=KIND).contains(&kind.len()) && kind.chars().all(known)
}

/// The addresses of `name`, a host and a port, that `may` be reached; an
/// error if there is none.
fn resolved(
    name: &str,
    may: fn(SocketAddr) -> bool,
) -> io::Result<Vec<SocketAddr>> {
    let found: Vec<SocketAddr> = name
        .to_socket_addrs()?
        .filter(|at| may(*at))
        .collect();
    match found.is_empty() {
        true => Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "it is not on the open internet",
        )),
        false => Ok(found),
    }
}

/// Whether `ip` is on the open internet: not this computer, not the
/// network it is on, which by IPv6 has addresses like any other, and nothing
/// kept for special use. Only an address of this computer's can be bound here.
fn open(ip: IpAddr) -> bool {
    let own = || UdpSocket::bind((ip, 0)).is_ok();
    let apart = match ip {
        IpAddr::V4(ip) => public(ip),
        IpAddr::V6(ip) => match embedded(ip) {
            Some(within) => public(within),
            None => global(ip) && !near(ip),
        },
    };
    apart && !own()
}

/// Whether `ip` is of those given out for use on the open internet, and not
/// of those among them kept for something else.
fn global(ip: Ipv6Addr) -> bool {
    let special = matches!(
        ip.segments(),
        [0x2001, ..0x200, ..] | [0x2001, 0xdb8, ..] | [0x3fff, ..0x1000, ..]
    );
    ip.segments()[0] & 0xe000 == 0x2000 && !special
}

/// Whether `ip` is on the network this computer would reach it from, which
/// has 56 bits of its address for itself. Nothing is sent to find out.
fn near(ip: Ipv6Addr) -> bool {
    let from = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).and_then(|from| {
        from.connect((ip, 9))?;
        from.local_addr()
    });
    match from.map(|from| from.ip()) {
        Ok(IpAddr::V6(own)) => own.octets()[..7] == ip.octets()[..7],
        _ => false,
    }
}

/// The IPv4 address `ip` stands for, if it is one written as IPv6: mapped,
/// translated, or tunnelled.
fn embedded(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    let from = |high: u16, low: u16| {
        let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
        Ipv4Addr::new(a, b, c, d)
    };
    match ip.segments() {
        [0, 0, 0, 0, 0, 0xffff | 0, high, low] => Some(from(high, low)),
        [0x64, 0xff9b, 0, 0, 0, 0, high, low] => Some(from(high, low)),
        [0x2002, high, low, ..] => Some(from(high, low)),
        _ => None,
    }
}

/// Whether `ip` is on the open internet: the last of those that are not is
/// one that a company's machines find their keeper at.
fn public(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let special = matches!(
        (a, b, c),
        (0 | 10 | 127 | 224.., ..)
            | (100, 64..=127, _)
            | (169, 254, _)
            | (172, 16..=31, _)
            | (192, 168, _)
            | (192, 0, 0 | 2)
            | (192, 88, 99)
            | (198, 18 | 19, _)
            | (198, 51, 100)
            | (203, 0, 113)
    );
    !special && ip != KEEPER
}

/// The text of the web page `html`: what its tags hold, but for what is no
/// text, each link followed by its address. A tag found never to be closed
/// is not looked for again.
fn plain(html: &str) -> String {
    let (mut out, mut link) = (String::new(), None);
    let mut open = BTreeSet::new();
    let mut rest = html;
    while let Some((before, after)) = rest.split_once('<') {
        said(&mut out, before);
        if let Some(comment) = after.strip_prefix("!--") {
            rest = comment
                .split_once("-->")
                .map_or("", |(_, rest)| rest);
            continue;
        }
        let (tag, after) = after
            .split_once('>')
            .unwrap_or((after, ""));
        let name = tag
            .split(|c: char| c.is_whitespace() || c == '/')
            .find(|part| !part.is_empty())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let closes = tag.starts_with('/');
        let unread = UNREAD.contains(&name.as_str()) && !closes;
        let holds = unread && !(name == "svg" && tag.ends_with('/'));
        let looked = holds && !open.contains(&name);
        let past = looked
            .then(|| past(after, &name))
            .flatten();
        rest = past.unwrap_or(after);
        mark(&mut out, &mut link, (&name, closes, tag));
        if looked && past.is_none() {
            open.insert(name);
        }
    }
    said(&mut out, rest);
    let words = |line: &str| {
        line.split_whitespace()
            .collect::<Vec<&str>>()
            .join(" ")
    };
    out.lines()
        .map(words)
        .filter(|line| !line.is_empty())
        .collect::<Vec<String>>()
        .join("\n")
}

/// Adds to `out` what `tag`, named `name`, stands for in text: a new line,
/// a gap, or, where a link `closes`, the address it opened with, `link`.
fn mark(
    out: &mut String,
    link: &mut Option<String>,
    (name, closes, tag): (&str, bool, &str),
) {
    match (name, closes) {
        ("a", false) => *link = attribute(tag, "href"),
        ("a", true) => {
            let to = link
                .take()
                .filter(|to| to.contains('/'));
            out.extend(to.map(|to| format!(" ({to})")));
        },
        (name, _) if LINES.contains(&name) => out.push('\n'),
        ("td" | "th", _) => out.push(' '),
        _ => {},
    }
}

/// What of `html` follows what tag `name` holds, if the tag is closed. A
/// page's head ends where its body starts, too.
fn past<'a>(html: &'a str, name: &str) -> Option<&'a str> {
    let close = format!("</{name}");
    let ends: &[&str] = match name {
        "head" => &[&close, "<body"],
        _ => &[&close],
    };
    let starts = |at: usize, end: &str| {
        let whole = !html[at..]
            .chars()
            .nth(end.len())
            .is_some_and(char::is_alphanumeric);
        let found = html.get(at..at + end.len());
        whole && found.is_some_and(|found| found.eq_ignore_ascii_case(end))
    };
    html.match_indices('<')
        .map(|(at, _)| at)
        .find(|at| {
            ends.iter()
                .any(|end| starts(*at, end))
        })
        .map(|at| &html[at..])
}

/// What `tag` gives as its attribute `name`.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let at = tag
        .to_ascii_lowercase()
        .find(&format!("{name}="))?;
    let given = tag.get(at + name.len() + 1..)?;
    let value = match given.chars().next()? {
        quote @ ('"' | '\'') => given[1..].split(quote).next()?,
        _ => given.split_whitespace().next()?,
    };
    let mut out = String::new();
    said(&mut out, value);
    Some(out)
}

/// Adds `text` to `out`, the characters it names written out, its lines
/// run together.
fn said(out: &mut String, text: &str) {
    let mut parts = text.split('&');
    let flat = |text: &str| text.replace(['\n', '\r', '\t'], " ");
    out.extend(parts.next().map(flat));
    parts.for_each(|part| {
        let named = part
            .split_once(';')
            .and_then(|(name, rest)| Some((character(name)?, rest)));
        match named {
            Some((character, rest)) => {
                out.push_str(&character);
                out.push_str(&flat(rest));
            },
            None => {
                out.push('&');
                out.push_str(&flat(part));
            },
        }
    });
}

/// The character `name` names, by a word or a number.
fn character(name: &str) -> Option<String> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code).map(String::from);
    }
    let own = match name {
        "nbsp" => Some(' '),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        _ => letter(name),
    };
    own.map(String::from)
}

#[cfg(test)]
mod test {
    use super::*;

    use std::io::Write;
    use std::net::TcpListener;
    use std::thread;
    use std::time::Instant;

    #[test]
    fn only_the_open_internet_is_reached() {
        let refused = [
            "127.0.0.1",
            "0.0.0.0",
            "10.11.99.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.100.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "ff02::1",
            "::ffff:10.0.0.1",
            "::ffff:127.0.0.1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
            "2001:0:4136:e378:8000:63bf:3fff:fdd2",
            "2001:db8::1",
            "3fff::1",
            "64:ff9b:1::808:808",
            "192.88.99.1",
        ];
        refused.into_iter().for_each(|ip| {
            assert!(!open(ip.parse().unwrap()), "{ip}");
        });
        [
            "1.1.1.1",
            "172.32.0.1",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
        ]
        .into_iter()
        .for_each(|ip| assert!(open(ip.parse().unwrap()), "{ip}"));
        let web = Web::new().unwrap();
        [
            "http://127.0.0.1:80/",
            "http://localhost:80/",
            "http://[::1]:80/",
            "http://2130706433:80/",
            "http://0x7f.1:80/",
            "http://0177.0.0.1:80/",
            "http://127.1:80/",
            "http://1.1.1.1@127.0.0.1:80/",
            "http://[::ffff:a9fe:a9fe]:80/",
            "http://1.1.1.1:22/",
        ]
        .into_iter()
        .for_each(|url| {
            let why = web
                .get(url)
                .err()
                .unwrap()
                .to_string();
            assert!(why.contains("open internet"), "{url}: {why}");
        });
        assert!(
            web.get("file:///etc/passwd")
                .is_err()
        );
    }

    #[test]
    fn a_page_that_sends_on_to_this_computer_is_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener
            .local_addr()
            .unwrap()
            .port();
        let sends = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = [0; 1024];
            let _ = stream.read(&mut asked).unwrap();
            let reply = "HTTP/1.1 302 Found\r\n\
                         Location: http://127.0.0.2:9/\r\n\
                         Content-Length: 0\r\n\r\n";
            stream
                .write_all(reply.as_bytes())
                .unwrap();
        });
        let first = |at: SocketAddr| at.ip() == IpAddr::V4(Ipv4Addr::LOCALHOST);
        let web = Web::reaching(first).unwrap();
        let sent = web.get(&format!("http://127.0.0.1:{port}/"));
        let why = sent.err().unwrap().to_string();
        assert!(why.contains("open internet"), "{why}");
        sends.join().unwrap();
    }

    #[test]
    fn a_web_page_reads_as_its_text() {
        let html = "<html><head><title>T</title></head><body>\n\
            <h1>On&nbsp;Rivers</h1><script>let a = '<p>';</script>\
            <!-- <p>unsaid</p> --><p>A <b>short</b>\nnote &amp; more, \
            in <a class=x href=\"https://a.org/r.pdf?a=1&amp;b=2\">full</a>\
            .</p><ul><li>one<li>two &#8212; &#x41; &bogus;</ul></body>";
        assert_eq!(
            plain(html),
            "On Rivers\nA short note & more, in full \
             (https://a.org/r.pdf?a=1&b=2).\none\ntwo — A &bogus;"
        );
    }

    /// The text of a page of kind `kind` that is `bytes`.
    fn read(kind: &str, bytes: &[u8]) -> Option<String> {
        let page = Fetched {
            bytes: bytes.to_vec(),
            kind: kind.into(),
            url: String::new(),
        };
        page.text()
    }

    #[test]
    fn a_page_no_one_closed_up_is_read_all_the_same() {
        let pages = [
            "<head><title>No<body><p>Rivers",
            "<HEAD>No</HEAD><header>Rivers</header>",
            "<p>Ri<svg width=3 />vers",
            "<svg><text>No</text></svg><script>no</scripts></script>Rivers",
        ];
        pages
            .into_iter()
            .for_each(|page| assert_eq!(plain(page), "Rivers", "{page}"));
        let open = "<svg><script>".repeat(200_000);
        let since = Instant::now();
        assert_eq!(plain(&format!("{open}Rivers")), "Rivers");
        assert!(
            since.elapsed() < Duration::from_secs(10),
            "looked for once"
        );
    }

    #[test]
    fn what_is_text_is_read_whatever_it_is_called() {
        let feed = "<feed><title>é</title></feed>";
        [
            "application/atom+xml",
            "application/ld+json",
            "text/x-tex",
        ]
        .into_iter()
        .for_each(|kind| {
            assert_eq!(read(kind, feed.as_bytes()).unwrap(), feed);
        });
        assert_eq!(read("image/png", b"PNG"), None);
        assert_eq!(
            read("text/html", b"<p>caf\xe9 &pi;").unwrap(),
            "café π"
        );
    }
}
