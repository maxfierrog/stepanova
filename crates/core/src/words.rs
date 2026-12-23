//! # Words Module
//!
//! How words are compared. What is searched for, in the library by title or
//! in a book by what it says, is found whatever its capitals and accents,
//! however an accent is written, and whatever space is between its words.
//! Names, as of tags, presets and jobs, are the same whatever their capitals,
//! and no more than that: an accent may be all that parts two of them.

use std::ops::Range;
use std::ops::RangeInclusive;

use icu_normalizer::DecomposingNormalizerBorrowed;

/* CONSTANTS */

/// The accents that letters are written with.
const ACCENTS: RangeInclusive<char> = '\u{300}'..='\u{36f}';
/// The letters with a stroke through them, each with the one it is without.
const STRUCK: [(char, char); 3] = [('ø', 'o'), ('ł', 'l'), ('đ', 'd')];

/* API FUNCTIONS */

/// Whether `one` and `other` name the same, whatever their capitals.
pub fn alike(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

/// `text` in small letters, without its accents.
pub fn folded(text: &str) -> String {
    text.chars()
        .flat_map(plain)
        .collect()
}

/// The words of `text`, folded, each with its range of characters.
pub fn words(text: &str) -> Vec<(String, Range<usize>)> {
    let within = |c: char| c.is_alphanumeric() || ACCENTS.contains(&c);
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunk_by(|one, next| within(*one) == within(*next))
        .scan(0, |at, run| {
            let from = *at;
            *at += run.len();
            Some((run, from..*at))
        })
        .filter(|(run, _)| {
            run.iter()
                .any(|c| c.is_alphanumeric())
        })
        .map(|(run, range)| {
            let word = run.iter().copied().flat_map(plain);
            (word.collect(), range)
        })
        .collect()
}

/// Where `text` says `quote`: each range of its characters.
pub fn found(text: &[char], quote: &str) -> Vec<Range<usize>> {
    let quote: Vec<char> = quote.trim().chars().collect();
    let (quote, _) = flat(&quote);
    let (text, places) = flat(text);
    if quote.is_empty() {
        return Vec::new();
    }
    text.windows(quote.len())
        .enumerate()
        .filter(|(_, held)| *held == quote)
        .map(|(at, _)| places[at]..places[at + quote.len() - 1] + 1)
        .collect()
}

/* Utilities */

/// `c` in small letters, without its accents: nothing if it is one.
fn plain(c: char) -> impl Iterator<Item = char> {
    DecomposingNormalizerBorrowed::new_nfd()
        .normalize_iter(c.to_lowercase())
        .filter(|c| !ACCENTS.contains(c))
        .map(|c| {
            let struck = STRUCK
                .iter()
                .find(|(struck, _)| *struck == c);
            struck.map_or(c, |(_, plain)| *plain)
        })
}

/// `text` folded, each run of spaces as one, and which character of `text`
/// each of its characters is of.
fn flat(text: &[char]) -> (Vec<char>, Vec<usize>) {
    text.iter()
        .enumerate()
        .filter(|(at, c)| {
            let after = at
                .checked_sub(1)
                .map(|at| text[at]);
            !c.is_whitespace() || !after.is_some_and(char::is_whitespace)
        })
        .flat_map(|(at, c)| {
            let c = if c.is_whitespace() { ' ' } else { *c };
            plain(c).map(move |c| (c, at))
        })
        .unzip()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_letter_is_the_same_whatever_its_accents_and_however_written() {
        let named = ["Théorie", "The\u{301}orie", "THEORIE"].map(words);
        let plain = |found: &Vec<(String, Range<usize>)>| found[0].0.clone();
        assert_eq!(named.each_ref().map(plain), ["theorie"; 3]);
        assert_eq!(named.map(|found| found[0].1.end), [7, 8, 7]);
        assert_eq!(
            folded("Nguyễn, Łódź, Ørsted"),
            "nguyen, lodz, orsted"
        );
    }

    #[test]
    fn an_accent_that_stands_alone_is_no_word() {
        assert_eq!(words("a \u{301} b").len(), 2);
    }

    #[test]
    fn names_are_the_same_whatever_their_capitals_but_not_their_accents() {
        assert!(alike("MÉMOIRE", "mémoire"));
        assert!(!alike("Mémoire", "Memoire"));
    }

    #[test]
    fn what_a_text_says_is_found_where_it_says_it() {
        let text: Vec<char> = "Une the\u{301}orie\n  de la\tThéorie."
            .chars()
            .collect();
        assert_eq!(found(&text, " theorie "), [4..12, 21..28]);
        let whole = Range { start: 4, end: 20 };
        assert_eq!(found(&text, "THÉORIE DE LA"), [whole]);
        assert_eq!(found(&text, "mesure"), []);
        assert_eq!(found(&text, "  "), []);
    }
}
