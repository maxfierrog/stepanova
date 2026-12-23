//! # Markup Module
//!
//! The XML an EPUB's files are written in: read to text whatever encoding
//! they are in, their document type left out, which could define entities
//! that swell, and the names HTML has for characters put as the characters
//! they stand for.

use roxmltree::Document;
use roxmltree::Node;
use roxmltree::ParsingOptions;

use crate::letters::decoded;
use crate::letters::letter;
use crate::mend::mended;

/* CONSTANTS */

const DOCTYPE: &str = "<!DOCTYPE";
/// The most nodes a file may have.
const NODES: u32 = 400_000;
/// The longest name of a character.
const LONGEST: usize = 10;

/* IMPLEMENTATIONS */

/// The XML in `bytes` as text to [`parse`].
pub(crate) fn text(bytes: &[u8]) -> String {
    let text = decoded(bytes);
    named(&typeless(text.trim_start_matches('\u{feff}')))
}

/// The document `text` holds, as [`text`] gave it: as it is, or else as it
/// was meant to be, written in `room`.
pub(crate) fn parse<'a>(
    text: &'a str,
    room: &'a mut String,
) -> Option<Document<'a>> {
    if let Some(doc) = strict(text) {
        return Some(doc);
    }
    *room = mended(text);
    strict(room)
}

/// The page `text` holds, as [`parse`] reads it, but as it was meant to be
/// if it shows nothing as it is; and what of it is shown, all of it if it
/// does not say.
pub(crate) fn page<'a>(
    text: &'a str,
    room: &'a mut String,
) -> Option<Document<'a>> {
    if let Some(doc) = strict(text).filter(|doc| shown(doc).is_some()) {
        return Some(doc);
    }
    *room = mended(text);
    strict(room)
}

/// What `doc`, a page, shows, if it says.
pub(crate) fn shown<'a, 'i>(doc: &'a Document<'i>) -> Option<Node<'a, 'i>> {
    first(doc.root(), "body").or_else(|| first(doc.root(), "svg"))
}

/// The document `text` holds, if it is written as XML has to be.
pub(crate) fn strict(text: &str) -> Option<Document<'_>> {
    let options = ParsingOptions {
        nodes_limit: NODES,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(text, options).ok()
}

/// The first element called `name` within `node`.
pub(crate) fn first<'a, 'i>(
    node: Node<'a, 'i>,
    name: &str,
) -> Option<Node<'a, 'i>> {
    node.descendants()
        .find(|node| node.tag_name().name() == name)
}

/// All the text within `node`, its white space run together.
pub(crate) fn words(node: Node) -> String {
    let all: String = node
        .descendants()
        .filter_map(|node| {
            node.is_text()
                .then(|| node.text())
                .flatten()
        })
        .collect();
    all.split_whitespace()
        .collect::<Vec<&str>>()
        .join(" ")
}

/// `text` without its document type, whatever that defines.
fn typeless(text: &str) -> String {
    let types = |at: &usize| {
        text[*at..]
            .get(..DOCTYPE.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(DOCTYPE))
    };
    let mut starts = text
        .match_indices("<!")
        .map(|(at, _)| at);
    let Some(at) = starts.find(types) else {
        return text.to_owned();
    };
    let mut depth = 0;
    let end = text[at..].find(|c| {
        depth += match c {
            '[' => 1,
            ']' => -1,
            _ => 0,
        };
        c == '>' && depth <= 0
    });
    let rest = end.map_or("", |end| &text[at + end + 1..]);
    format!("{}{rest}", &text[..at])
}

/// `text` with the characters HTML has names for in place of the names, and
/// any other name as it is written.
fn named(text: &str) -> String {
    let mut parts = text.split('&');
    let start = parts
        .next()
        .unwrap_or_default()
        .to_owned();
    parts.fold(start, |mut out, part| {
        let name = part
            .split_once(';')
            .map(|(name, _)| name)
            .filter(|name| name.len() <= LONGEST);
        let kept = |name: &str| {
            let own = ["amp", "lt", "gt", "quot", "apos"];
            own.contains(&name) || name.starts_with('#')
        };
        match name.map(|name| (name, letter(name))) {
            Some((name, Some(letter))) => {
                out.push(letter);
                out.push_str(&part[name.len() + 1..]);
            },
            Some((name, None)) if kept(name) => {
                out.push('&');
                out.push_str(part);
            },
            _ => {
                out.push_str("&amp;");
                out.push_str(part);
            },
        }
        out
    })
}

#[cfg(test)]
mod test {
    use super::*;

    fn read(bytes: &[u8]) -> Option<String> {
        let text = text(bytes);
        let mut room = String::new();
        let doc = parse(&text, &mut room)?;
        Some(words(doc.root()))
    }

    #[test]
    fn html_s_names_for_characters_are_read() {
        let page = "<p>caf&eacute;&nbsp;&mdash; R&amp;D &lt;&#65;&none;</p>";
        assert_eq!(
            read(page.as_bytes()).unwrap(),
            "café — R&D <A&none;",
            "and what is no name is as it is written"
        );
        assert_eq!(
            read(b"<p>AT&T; a & b</p>").unwrap(),
            "AT&T; a & b"
        );
    }

    #[test]
    fn a_document_type_defines_nothing() {
        let swells =
            b"<!DOCTYPE p [<!ENTITY a \"aaaa\"><!ENTITY b \"&a;&a;\">]>\
            <p>&b;</p>";
        assert_eq!(read(swells).unwrap(), "&b;");
        let plain = b"<?xml version='1.0'?>\n<!DOCTYPE html>\n<p>x</p>";
        assert_eq!(read(plain).unwrap(), "x");
        let small = b"<!doctype html [<!ENTITY a \"b\">]>\n<p>x</p>";
        assert_eq!(read(small).unwrap(), "x");
    }

    #[test]
    fn wide_text_and_marks_of_order_are_read() {
        let wide: Vec<u8> = "\u{feff}<p>ж</p>"
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        assert_eq!(read(&wide).unwrap(), "ж");
        assert_eq!(read("\u{feff}<p>ж</p>".as_bytes()).unwrap(), "ж");
        assert_eq!(read(b"<p>not closed").unwrap(), "not closed");
        assert_eq!(read(b"no page"), None);
        assert_eq!(read(b"<p>caf\xe9</p>").unwrap(), "café");
    }

    #[test]
    fn more_nodes_than_a_book_needs_are_refused() {
        let many = format!("<p>{}</p>", "<b/>".repeat(NODES as usize));
        assert_eq!(read(many.as_bytes()), None);
    }
}
