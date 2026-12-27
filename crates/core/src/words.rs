//! # Words Module
//!
//! How words are compared. What is searched for, in the library by title or in
//! a book by what it says, is found whatever its capitals and accents, however
//! an accent is written, whether letters are joined, as print joins some, and
//! whatever space is between its words; in a book, also where the end of a line
//! parts a word. Names, as of tags, presets and jobs, are the same whatever
//! their capitals, and no more than that: an accent may be all that parts two
//! of them.

use std::ops::Range;
use std::ops::RangeInclusive;

use icu_normalizer::ComposingNormalizerBorrowed;
use icu_normalizer::DecomposingNormalizerBorrowed;

/* CONSTANTS */

/// The accents that letters are written with.
const ACCENTS: RangeInclusive<char> = '\u{300}'..='\u{36f}';
/// What parts a word at the end of a line.
const HYPHENS: [char; 3] = ['-', '\u{ad}', '\u{2010}'];
/// The letters with a stroke through them, each with the one it is without.
const STRUCK: [(char, char); 3] = [('ø', 'o'), ('ł', 'l'), ('đ', 'd')];
/// Where print may part a word, unseen where it does not.
const SOFT: char = '\u{ad}';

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

/// Where `text` says `quote`: each range of its characters, in order. A word
/// the end of a line parts at a hyphen is read as it stands, whole, and with
/// that hyphen, which may be its own.
pub fn found(text: &[char], quote: &str) -> Vec<Range<usize>> {
    let quote: Vec<char> = quote.trim().chars().collect();
    let (quote, _) = flat(&quote);
    if quote.is_empty() {
        return Vec::new();
    }
    let said = |(text, places): (Vec<char>, Vec<usize>)| {
        text.windows(quote.len())
            .enumerate()
            .filter(|(_, held)| *held == quote)
            .map(|(at, _)| places[at]..places[at + quote.len() - 1] + 1)
            .collect::<Vec<Range<usize>>>()
    };
    let ways: [fn(&[char], usize) -> bool; 2] = [split, hyphened];
    let mut all = said(flat(text));
    ways.into_iter()
        .filter(|gone| (0..text.len()).any(|at| gone(text, at)))
        .for_each(|gone| all.extend(said(without(text, gone))));
    all.sort_unstable_by_key(|range| (range.start, range.end));
    all.dedup();
    all
}

/// `text` on one line, with the words that the ends of its lines part whole.
pub fn told(text: &[char]) -> String {
    text.iter()
        .enumerate()
        .filter(|(at, _)| !split(text, *at) && !spare(text, *at))
        .map(|(_, c)| if c.is_whitespace() { ' ' } else { *c })
        .collect()
}

/// `text`, which was on several lines and is on one, as it reads: the letters
/// that print joins apart, and the words that the ends of lines part whole.
pub fn read(text: &str) -> String {
    let nfkc = ComposingNormalizerBorrowed::new_nfkc();
    let lines: Vec<char> = nfkc
        .normalize_iter(text.chars())
        .map(|c| if c.is_whitespace() { '\n' } else { c })
        .collect();
    let mut read = told(&lines);
    read.retain(|c| c != SOFT);
    read
}

/* Utilities */

/// `c` in small letters, those it joins apart, without its accents, and its
/// quotes and dashes as keys have them: nothing if it is an accent, or where
/// a word may be parted.
fn plain(c: char) -> impl Iterator<Item = char> {
    DecomposingNormalizerBorrowed::new_nfkd()
        .normalize_iter(c.to_lowercase())
        .filter(|c| !ACCENTS.contains(c) && *c != SOFT)
        .map(|c| match c {
            '\u{2018}'..='\u{201b}' => '\'',
            '\u{201c}'..='\u{201f}' => '"',
            '\u{2010}'..='\u{2015}' => '-',
            c => STRUCK
                .iter()
                .find(|(struck, _)| *struck == c)
                .map_or(c, |(_, plain)| *plain),
        })
}

/// `text` folded, each run of spaces as one, and which character of `text`
/// each of its characters is of.
fn flat(text: &[char]) -> (Vec<char>, Vec<usize>) {
    text.iter()
        .enumerate()
        .filter(|(at, _)| !spare(text, *at))
        .flat_map(|(at, c)| {
            let c = if c.is_whitespace() { ' ' } else { *c };
            plain(c).map(move |c| (c, at))
        })
        .unzip()
}

/// As [`flat`] has it, without the characters that are `gone`.
fn without(
    text: &[char],
    gone: fn(&[char], usize) -> bool,
) -> (Vec<char>, Vec<usize>) {
    let (places, left): (Vec<usize>, Vec<char>) = text
        .iter()
        .enumerate()
        .filter(|(at, _)| !gone(text, *at))
        .map(|(at, c)| (at, *c))
        .unzip();
    let (flat, at) = flat(&left);
    let places = at
        .into_iter()
        .map(|at| places[at])
        .collect();
    (flat, places)
}

/// Whether character `at` of `text` is space after space.
fn spare(text: &[char], at: usize) -> bool {
    let pair = at
        .checked_sub(1)
        .and_then(|from| text.get(from..=at));
    pair.is_some_and(|pair| {
        pair.iter()
            .all(|c| c.is_whitespace())
    })
}

/// Whether character `at` of `text` is a hyphen at the end of a line, inside
/// a word, or the end of that line.
fn split(text: &[char], at: usize) -> bool {
    let before = at.checked_sub(1);
    parted(text, at) || before.is_some_and(|at| parted(text, at))
}

/// Whether character `at` of `text` is a hyphen at the end of a line, inside
/// a word.
fn parted(text: &[char], at: usize) -> bool {
    broken(text, at).is_some_and(|(before, after)| {
        before.is_alphabetic() && after.is_lowercase()
    })
}

/// Whether character `at` of `text` is the end of a line after a hyphen, with
/// a letter or a digit on either side.
fn hyphened(text: &[char], at: usize) -> bool {
    at.checked_sub(1)
        .and_then(|at| broken(text, at))
        .is_some_and(|(before, after)| {
            before.is_alphanumeric() && after.is_alphanumeric()
        })
}

/// What is before and after character `at` of `text` and the end of a line,
/// if it is a hyphen there.
fn broken(text: &[char], at: usize) -> Option<(char, char)> {
    let from = at.checked_sub(1)?;
    match text.get(from..from + 4)? {
        [before, hyphen, '\n', after] if HYPHENS.contains(hyphen) => {
            Some((*before, *after))
        },
        _ => None,
    }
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

    #[test]
    fn a_text_on_one_line_reads_as_what_was_printed_on_several() {
        assert_eq!(
            read("A \u{fb01}nite mea\u{ad}sure is a con- dition."),
            "A finite measure is a condition."
        );
        assert_eq!(read("Well-known, 2 - 1"), "Well-known, 2 - 1");
    }

    #[test]
    fn what_keys_type_is_found_as_print_sets_it() {
        let text = "Green\u{2019}s theorem, by Cauchy\u{2013}Schwarz: \
                    \u{201c}no more\u{201d} of in\u{ad}ter\u{ad}est";
        let text: Vec<char> = text.chars().collect();
        let typed = [
            "Green's theorem",
            "Green\u{2019}s",
            "cauchy-schwarz",
            "\"no more\"",
            "interest",
        ];
        typed.iter().for_each(|typed| {
            assert_eq!(found(&text, typed).len(), 1, "{typed}");
        });
    }

    #[test]
    fn a_word_is_found_where_print_joins_its_letters_or_a_line_parts_it() {
        let text: Vec<char> = "an e\u{fb03}cient mea-\nsure, well-\nknown"
            .chars()
            .collect();
        let ends = |quote| {
            found(&text, quote)
                .into_iter()
                .map(|range| (range.start, range.end))
                .collect::<Vec<(usize, usize)>>()
        };
        assert_eq!(ends("efficient"), [(3, 10)]);
        assert_eq!(ends("f"), [(4, 5)], "two in one letter");
        assert_eq!(ends("Measure"), [(11, 20)]);
        assert_eq!(ends("known"), [(28, 33)], "once");
        assert_eq!(ends("wellknown"), [(22, 33)]);
        assert_eq!(told(&text[11..]), "measure, wellknown");
        assert_eq!(told(&['a', ' ', '\n', 'b']), "a b");
        assert_eq!(found(&['a', '-', '\n'], "a").len(), 1);
    }

    #[test]
    fn a_word_whose_own_hyphen_ends_a_line_is_found_as_it_is_written() {
        let text = "a state-of-the-\nart net, self-\nattention; R-\nCNN, \
                    Cauchy-\nSchwarz, 1914-\n1918";
        let text: Vec<char> = text.chars().collect();
        [
            ("state-of-the-art", 1),
            ("self-attention", 1),
            ("selfattention", 1),
            ("self- attention", 1),
            ("R-CNN", 1),
            ("cauchy-schwarz", 1),
            ("1914-1918", 1),
            ("19141918", 0),
            ("net", 1),
        ]
        .into_iter()
        .for_each(|(word, times)| {
            assert_eq!(found(&text, word).len(), times, "{word}");
        });
    }
}
