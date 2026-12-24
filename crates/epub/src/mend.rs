//! # Mend Module
//!
//! Pages that are not quite XML, as many books hold, made XML as a browser
//! would take them: what is left open is closed, what closes nothing is left
//! out, and tags, attributes and characters are written as XML has them. A
//! page is only mended once it did not read as it is.

use std::collections::BTreeSet;
use std::collections::HashMap;
use std::iter;

/* CONSTANTS */

/// The elements that hold nothing, and so are never closed.
const EMPTY: [&str; 13] = [
    "source", "track", "embed", "input", "area", "base", "link", "meta", "col",
    "img", "wbr", "br", "hr",
];
/// The elements whose text is not markup.
pub(crate) const RAW: [&str; 2] = ["script", "style"];
/// The elements that end a paragraph left open.
pub(crate) const BLOCKS: [&str; 21] = [
    "blockquote",
    "section",
    "article",
    "figure",
    "table",
    "aside",
    "div",
    "pre",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "ul",
    "ol",
    "dl",
    "p",
    "li",
    "tr",
];
/// How much of a tag may stand in one pair of quotes: a quote with no end in
/// so much was never closed.
const QUOTED: usize = 65_536;
/// The prefix XML itself gives a meaning.
const OWN: &str = "xml";

/* STRUCTURES */

/// A page as far as it is mended.
#[derive(Default)]
struct Mend {
    /// The prefixes its names use, none of them given a meaning.
    prefixes: BTreeSet<String>,
    /// Where the name of its first element ends.
    root: Option<usize>,
    /// How many elements of each name are open, but for the first of all.
    within: HashMap<String, usize>,
    /// The elements that are open, outermost first.
    open: Vec<String>,
    out: String,
}

/* IMPLEMENTATIONS */

/// The XML that `text`, a page, was meant to be; blank if it has no
/// element.
pub(crate) fn mended(text: &str) -> String {
    let mut mend = Mend::default();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('<') {
        mend.say(before);
        rest = mend.markup(after);
    }
    mend.say(rest);
    mend.done()
}

impl Mend {
    /// Takes the markup `text` starts with, after its `<`. Returns the
    /// rest.
    fn markup<'a>(&mut self, text: &'a str) -> &'a str {
        let past = |end: &str| {
            text.split_once(end)
                .map_or("", |(_, rest)| rest)
        };
        if text.starts_with("!--") {
            return past("-->");
        }
        if let Some(data) = text.strip_prefix("![CDATA[") {
            let (data, rest) = data
                .split_once("]]>")
                .unwrap_or((data, ""));
            self.say(data);
            return rest;
        }
        match text.chars().next() {
            Some('!' | '?') => past(">"),
            Some('/') => {
                let (name, rest) = text[1..]
                    .split_once('>')
                    .unwrap_or((&text[1..], ""));
                self.close(&called(name));
                rest
            },
            Some(c) if c.is_alphabetic() || c == '_' => self.start(text),
            _ => {
                self.say("<");
                text
            },
        }
    }

    /// Takes the tag `text` starts with, and what it holds if that is no
    /// markup. Returns the rest.
    fn start<'a>(&mut self, text: &'a str) -> &'a str {
        let end = ending(text);
        let (tag, rest) = text.split_at(end);
        let rest = rest.get(1..).unwrap_or_default();
        let (tag, closed) = match tag.strip_suffix('/') {
            Some(tag) => (tag, true),
            None => (tag, false),
        };
        let name = called(tag);
        let within = tag
            .find(|c: char| c.is_whitespace() || c == '/')
            .map_or("", |at| &tag[at..]);
        while self.ends(&name) {
            self.pop();
        }
        self.noted(&name);
        self.out.push('<');
        self.out.push_str(&name);
        self.root
            .get_or_insert(self.out.len());
        self.attributes(within);
        if closed || EMPTY.contains(&name.as_str()) {
            let first = self.open.is_empty();
            self.out
                .push_str(if first { ">" } else { "/>" });
            if first {
                self.opened(name);
            }
            return rest;
        }
        self.out.push('>');
        let raw = RAW.contains(&name.as_str());
        let close = format!("</{name}");
        self.opened(name);
        if !raw {
            return rest;
        }
        let end = rest
            .match_indices("</")
            .map(|(at, _)| at)
            .find(|at| {
                rest[*at..]
                    .get(..close.len())
                    .is_some_and(|end| end.eq_ignore_ascii_case(&close))
            })
            .unwrap_or(rest.len());
        self.say(&rest[..end]);
        &rest[end..]
    }

    /// Adds the attributes `text` gives, each once.
    fn attributes(&mut self, text: &str) {
        let mut seen = BTreeSet::new();
        let mut rest = text;
        while let Some((name, value, after)) = attribute(rest) {
            rest = after;
            let name = proper(name).to_ascii_lowercase();
            let declares = name.starts_with("xmlns");
            if name.is_empty() || declares || !seen.insert(name.clone()) {
                continue;
            }
            self.noted(&name);
            let value = legal(value).replace('"', "&quot;");
            self.out
                .push_str(&format!(" {name}=\"{value}\""));
        }
    }

    /// Whether an element called `name` ends the one last opened, which was
    /// left open.
    fn ends(&self, name: &str) -> bool {
        let last = self
            .open
            .get(1..)
            .and_then(<[String]>::last);
        match last.map(String::as_str) {
            Some("p") => BLOCKS.contains(&name),
            Some("td" | "th") => matches!(name, "td" | "th" | "tr"),
            Some("dt" | "dd") => matches!(name, "dt" | "dd"),
            Some(last @ ("a" | "li" | "tr" | "option")) => last == name,
            _ => false,
        }
    }

    /// Closes the element called `name` last opened, and what is open
    /// within; the first of all is closed at the end.
    fn close(&mut self, name: &str) {
        let count = self
            .within
            .get(name)
            .copied()
            .unwrap_or_default();
        while count > 0 && self.within.get(name) == Some(&count) {
            self.pop();
        }
    }

    /// Notes that the element called `name` is open.
    fn opened(&mut self, name: String) {
        if !self.open.is_empty() {
            *self
                .within
                .entry(name.clone())
                .or_default() += 1;
        }
        self.open.push(name);
    }

    fn pop(&mut self) {
        let Some(name) = self.open.pop() else {
            return;
        };
        if let Some(count) = self.within.get_mut(&name) {
            *count = count.saturating_sub(1);
        }
        self.out
            .push_str(&format!("</{name}>"));
    }

    /// Adds `text`, which stands in an element.
    fn say(&mut self, text: &str) {
        if !self.open.is_empty() {
            self.out.push_str(&legal(text));
        }
    }

    /// Notes the prefix of `name`, if it has one.
    fn noted(&mut self, name: &str) {
        let prefix = name
            .split_once(':')
            .map(|(prefix, _)| prefix)
            .filter(|prefix| *prefix != OWN);
        self.prefixes
            .extend(prefix.map(str::to_owned));
    }

    /// The page, all of it closed, each prefix given a meaning.
    fn done(mut self) -> String {
        while !self.open.is_empty() {
            self.pop();
        }
        let given: String = self
            .prefixes
            .iter()
            .map(|prefix| format!(" xmlns:{prefix}=\"urn:{prefix}\""))
            .collect();
        if let Some(at) = self.root {
            self.out.insert_str(at, &given);
        }
        self.out
    }
}

/* Utilities for mend */

/// Where the tag that `text` starts with ends: at the first `>` outside
/// quotes, or, if a quote is never closed, at the first of all.
fn ending(text: &str) -> usize {
    let mut quote = None;
    let end = text
        .char_indices()
        .find(|(at, c)| {
            match (quote, *c) {
                (Some((open, _)), c) if open == c => quote = None,
                (None, c @ ('"' | '\'')) => quote = Some((c, *at)),
                _ => {},
            }
            match quote {
                Some((_, from)) => at - from > QUOTED,
                None => *c == '>',
            }
        });
    end.filter(|(_, c)| *c == '>' && quote.is_none())
        .map(|(at, _)| at)
        .or_else(|| text.find('>'))
        .unwrap_or(text.len())
}

/// The name that `tag` starts with, as XML has it.
fn called(tag: &str) -> String {
    let name = tag
        .split(|c: char| c.is_whitespace() || c == '/')
        .next()
        .unwrap_or_default();
    let name = proper(name);
    match name.starts_with(|c: char| c.is_ascii_uppercase()) {
        true => name.to_ascii_lowercase(),
        false => name,
    }
}

/// `name` without what no name has, and with one prefix at most; blank if
/// nothing is left.
fn proper(name: &str) -> String {
    let named = |part: &str| -> String {
        part.chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .skip_while(|c| !c.is_alphabetic() && *c != '_')
            .collect()
    };
    let parts: Vec<String> = name
        .splitn(2, ':')
        .map(named)
        .filter(|part| !part.is_empty())
        .collect();
    parts.join(":")
}

/// The first attribute in `text`: its name, its value, which is the name
/// where none is given, and what follows it.
fn attribute(text: &str) -> Option<(&str, &str, &str)> {
    let text = text.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '/' | '=' | '"' | '\'')
    });
    let end = text
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(text.len());
    let (name, rest) = text.split_at(end);
    if name.is_empty() {
        return None;
    }
    let Some(given) = rest
        .trim_start()
        .strip_prefix('=')
        .map(str::trim_start)
    else {
        return Some((name, name, rest));
    };
    let quoted = given
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\''))
        .and_then(|quote| given[1..].split_once(quote));
    let (value, rest) = quoted.unwrap_or_else(|| {
        let end = given.find(char::is_whitespace);
        given.split_at(end.unwrap_or(given.len()))
    });
    Some((name, value, rest))
}

/// `text`, in which every `&` starts a character's name or number, with only
/// characters XML has.
fn legal(text: &str) -> String {
    let mut parts = text.split('&');
    let plain = |part: &str| -> String {
        part.chars()
            .filter(|c| lawful(*c))
            .flat_map(|c| match c {
                '<' => "&lt;".chars().collect(),
                '>' => "&gt;".chars().collect(),
                c => vec![c],
            })
            .collect()
    };
    let first = plain(parts.next().unwrap_or_default());
    let rest = parts.map(|part| match numbered(part) {
        Some((None, rest)) => plain(rest),
        _ => format!("&{}", plain(part)),
    });
    iter::once(first)
        .chain(rest)
        .collect()
}

/// The character that `part` numbers, if XML has it, and what follows; or
/// nothing, if it starts with no number.
fn numbered(part: &str) -> Option<(Option<char>, &str)> {
    let (number, rest) = part
        .strip_prefix('#')?
        .split_once(';')?;
    let code = match number.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => number.parse(),
    };
    let named = code
        .ok()
        .and_then(char::from_u32)
        .filter(|c| lawful(*c));
    Some((named, rest))
}

/// Whether XML has `c`.
fn lawful(c: char) -> bool {
    let odd = c.is_control() && !matches!(c, '\t' | '\n' | '\r');
    !odd && !matches!(c, '\u{fffe}' | '\u{ffff}')
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::markup::strict;

    /// What `text` is mended to, which reads.
    fn fixed(text: &str) -> String {
        let out = mended(text);
        assert!(strict(&out).is_some(), "{text}: {out}");
        out
    }

    #[test]
    fn what_is_left_open_is_closed_and_what_closes_nothing_left_out() {
        let page = "<html><body><p>One<br>two<p>three</i></b>\
                    <ul><li>a<li>b</ul><b><i>x</b></i>";
        assert_eq!(
            fixed(page),
            "<html><body><p>One<br/>two</p><p>three</p>\
             <ul><li>a</li><li>b</li></ul><b><i>x</i></b></body></html>"
        );
        assert_eq!(fixed("<p>a</p><p>b"), "<p>a<p>b</p></p>");
        assert_eq!(fixed("<br>a"), "<br>a</br>");
        assert_eq!(mended("no page"), "");
    }

    #[test]
    fn tags_and_attributes_are_written_as_xml_has_them() {
        let page = "<HTML><P Class=x id='a\"b' hidden id=c title=\"1<2\">A</p>\
                    <img src=a/b.png alt = 'x>y'>";
        assert_eq!(
            fixed(page),
            "<html><p class=\"x\" id=\"a&quot;b\" hidden=\"hidden\" \
             title=\"1&lt;2\">A</p>\
             <img src=\"a/b.png\" alt=\"x&gt;y\"/></html>"
        );
        let prefixed = "<html xmlns='h'><p epub:type='note'><o:p/></p></html>";
        assert_eq!(
            fixed(prefixed),
            "<html xmlns:epub=\"urn:epub\" xmlns:o=\"urn:o\">\
             <p epub:type=\"note\"><o:p/></p></html>"
        );
    }

    #[test]
    fn only_characters_xml_has_are_left() {
        let page = "<?xml?><!doctype html><p>a\u{1}b&#0;c&#65; 1 < 2\
                    <!-- a -- b --><![CDATA[<x>]]></p>";
        assert_eq!(fixed(page), "<p>abc&#65; 1 &lt; 2&lt;x&gt;</p>");
        let raw = "<html><style>a > b { }</style><script>if (a<b) {}</script>\
                   <p>x</p></html>";
        assert!(fixed(raw).ends_with("&lt;b) {}</script><p>x</p></html>"));
    }

    #[test]
    fn whatever_a_page_holds_it_reads_once_mended() {
        let pieces = [
            "<p",
            ">",
            "</",
            "<",
            "'",
            "\"",
            "=",
            "&amp;",
            "&#1;",
            "x",
            " ",
            "<br>",
            "</p>",
            "<A b=c",
            "<!--",
            "-->",
            "/",
            ":",
            "<b:c:d e:f>",
            "<style>",
            "é",
            "<1",
            "\u{ffff}",
            "<![CDATA[",
            "]]>",
            "-",
        ];
        let mut state = 7_u64;
        let mut next = || {
            state = state.wrapping_mul(6_364_136_223_846_793_005) + 1;
            (state >> 33) as usize % pieces.len()
        };
        (0..4_000).for_each(|_| {
            let page: String = (0..12)
                .map(|_| pieces[next()])
                .collect();
            fixed(&format!("<html>{page}"));
        });
    }
}
