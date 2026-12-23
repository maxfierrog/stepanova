//! # Markup Module
//!
//! The XML an EPUB's files are written in: read to text whatever encoding
//! they are in, their document type left out, which could define entities
//! that swell, and the names HTML has for characters put as the characters
//! they stand for.

use std::collections::HashMap;
use std::sync::OnceLock;

use roxmltree::Document;
use roxmltree::Node;
use roxmltree::ParsingOptions;

/* CONSTANTS */

/// The names HTML has for characters, each with its code point: XML's own
/// five left out.
const NAMES: &str = include_str!("entities.txt");
const DOCTYPE: &str = "<!DOCTYPE";
/// The most nodes a file may have.
const NODES: u32 = 400_000;
/// The longest name of a character.
const LONGEST: usize = 10;

/* IMPLEMENTATIONS */

/// The XML in `bytes` as text to [`parse`].
pub(crate) fn text(bytes: &[u8]) -> String {
    let wide = |of: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| of(*unit))
            .collect();
        String::from_utf16_lossy(&units)
    };
    let text = match bytes {
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    let text = text.trim_start_matches('\u{feff}');
    named(&typeless(text))
}

/// The document `text` holds, as [`text`] gave it.
pub(crate) fn parse(text: &str) -> Option<Document<'_>> {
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
    let Some(at) = text.find(DOCTYPE) else {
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

/// The character HTML calls `name`.
fn letter(name: &str) -> Option<char> {
    static LETTERS: OnceLock<HashMap<&str, char>> = OnceLock::new();
    LETTERS
        .get_or_init(|| {
            NAMES
                .lines()
                .filter_map(|line| line.split_once(' '))
                .filter_map(|(name, code)| {
                    let code = u32::from_str_radix(code, 16).ok()?;
                    Some((name, char::from_u32(code)?))
                })
                .collect()
        })
        .get(name)
        .copied()
}

#[cfg(test)]
mod test {
    use super::*;

    fn read(bytes: &[u8]) -> Option<String> {
        let text = text(bytes);
        let doc = parse(&text)?;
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
    }

    #[test]
    fn wide_text_and_marks_of_order_are_read() {
        let wide: Vec<u8> = "\u{feff}<p>ж</p>"
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        assert_eq!(read(&wide).unwrap(), "ж");
        assert_eq!(read("\u{feff}<p>ж</p>".as_bytes()).unwrap(), "ж");
        assert_eq!(read(b"<p>not closed"), None);
    }

    #[test]
    fn more_nodes_than_a_book_needs_are_refused() {
        let many = format!("<p>{}</p>", "<b/>".repeat(NODES as usize));
        assert_eq!(read(many.as_bytes()), None);
    }
}
