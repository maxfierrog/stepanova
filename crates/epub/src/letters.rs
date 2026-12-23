//! # Letters Module
//!
//! What a page's bytes say, and its names for characters: the text of files
//! that say nothing of how they are written, or say it wrong.

use std::char::REPLACEMENT_CHARACTER;
use std::collections::HashMap;
use std::sync::OnceLock;

/* CONSTANTS */

/// The names HTML has for characters, each with its code point: XML's own
/// five left out.
const NAMES: &str = include_str!("entities.txt");
/// What bytes 0x80 to 0x9f stand for in Windows-1252; the other bytes are
/// as Latin-1 has them.
const WESTERN: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ',
    '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜',
    '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

/* IMPLEMENTATIONS */

/// The text in `bytes`: UTF-16 if they start with its mark, or else UTF-8;
/// or Windows-1252, where more of what lies past ASCII is not UTF-8 than is.
pub fn decoded(bytes: &[u8]) -> String {
    let wide = |of: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| of(*unit))
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xfe, 0xff, ..] => return wide(u16::from_be_bytes),
        [0xff, 0xfe, ..] => return wide(u16::from_le_bytes),
        _ => {},
    }
    let text = String::from_utf8_lossy(bytes);
    let (bad, good): (Vec<char>, Vec<char>) = text
        .chars()
        .filter(|c| !c.is_ascii())
        .partition(|c| *c == REPLACEMENT_CHARACTER);
    match bad.len() > good.len() {
        true => bytes.iter().map(western).collect(),
        false => text.into_owned(),
    }
}

/// The character HTML calls `name`, XML's own five left out; and, as every
/// browser has it, the one Windows-1252 has where `name` is a number that
/// Unicode has no letter for.
pub fn letter(name: &str) -> Option<char> {
    static LETTERS: OnceLock<HashMap<&str, char>> = OnceLock::new();
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u8::from_str_radix(hex, 16),
            None => number.parse(),
        };
        return code
            .ok()
            .filter(|code| (0x80..=0x9f).contains(code))
            .map(|code| western(&code));
    }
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

/// The character `byte` stands for in Windows-1252.
fn western(byte: &u8) -> char {
    match byte {
        0x80..=0x9f => WESTERN[usize::from(byte - 0x80)],
        _ => char::from(*byte),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_western_page_is_read_as_one_and_a_damaged_one_as_it_is() {
        assert_eq!(
            decoded(b"caf\xe9 \x97 \x93ici\x94"),
            "café — “ici”"
        );
        assert_eq!(decoded("café".as_bytes()), "café");
        let cut = &"déjà vu, été, ж".as_bytes()[..18];
        assert!(decoded(cut).starts_with("déjà vu, été"));
        assert_eq!(decoded(b""), "");
    }

    #[test]
    fn a_character_has_the_name_html_gives_it() {
        assert_eq!(letter("eacute"), Some('é'));
        assert_eq!(letter("none"), None);
    }
}
