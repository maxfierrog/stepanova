//! # Work Module
//!
//! What the agent says of a work the library holds, or is to hold: taken
//! from what it gives a tool, told back to it on a line, and what is still
//! missing named, so that it looks that up.

use std::ops::RangeInclusive;
use std::slice;

use anyhow::Result;
use anyhow::bail;
use icu_normalizer::DecomposingNormalizerBorrowed;
use serde_json::Value;
use stepanova_core::meta::Card;
use stepanova_core::meta::Work;

use crate::shelf::clipped;
use crate::tools::said;

/* CONSTANTS */

/// The most bytes kept of what a work is about, and of any other part.
const LONG: usize = 1_500;
const SHORT: usize = 300;
/// The most authors or subjects kept.
const MANY: usize = 60;
/// How many authors a line names.
const NAMED: usize = 3;
/// The accents that letters are written with.
const ACCENTS: RangeInclusive<char> = '\u{300}'..='\u{36f}';

/* IMPLEMENTATIONS */

/// `known`, with each part that `args` give in place of its own.
pub(crate) fn filled(args: &Value, known: Work) -> Work {
    let text = |name: &str, most: usize, known: String| {
        said(args, name).map_or(known, |text| clipped(text, most))
    };
    let list = |name: &str, known: Vec<String>| {
        let given = each(&args[name]);
        if given.is_empty() { known } else { given }
    };
    Work {
        publisher: text("publisher", SHORT, known.publisher),
        language: text("language", SHORT, known.language),
        edition: text("edition", SHORT, known.edition),
        source: text("source", SHORT, known.source),
        about: text("about", LONG, known.about),
        date: text("date", SHORT, known.date),
        authors: list("authors", known.authors),
        id: text("id", SHORT, known.id),
        tags: list("tags", known.tags),
    }
}

/// `known`, with each part that `args` give and it lacks, and the subjects
/// they give besides its own. Fails if they give something else than it says:
/// that is the user's to choose.
pub(crate) fn added(args: &Value, known: Work) -> Result<Work> {
    let has = |tag: &String| known.tagged(tag).is_some();
    let given = filled(args, Work::default());
    let more: Vec<String> = given
        .tags
        .iter()
        .filter(|tag| !has(tag))
        .cloned()
        .collect();
    let work = filled(args, known.clone());
    let other: Vec<&str> = [
        (
            "authors",
            known.authors.join(", "),
            work.authors.join(", "),
        ),
        (
            "publisher",
            known.publisher.clone(),
            work.publisher.clone(),
        ),
        (
            "language",
            known.language.clone(),
            work.language.clone(),
        ),
        (
            "edition",
            known.edition.clone(),
            work.edition.clone(),
        ),
        (
            "source",
            known.source.clone(),
            work.source.clone(),
        ),
        ("about", known.about.clone(), work.about.clone()),
        ("date", known.date.clone(), work.date.clone()),
        ("id", known.id.clone(), work.id.clone()),
    ]
    .into_iter()
    .filter(|(_, is, to)| !is.is_empty() && is != to)
    .map(|(name, ..)| name)
    .collect();
    if !other.is_empty() {
        bail!(
            "The library says something else of its {} already. Leave that \
             out here, and if it should change, offer that with the bubble \
             tool: then it is the user who changes it, and can take it back.",
            other.join(", ")
        );
    }
    Ok(Work {
        tags: [known.tags, more].concat(),
        ..work
    })
}

/// What is not known of `work` that most have, if anything is not.
pub(crate) fn missing(work: &Work) -> Option<String> {
    let blank: Vec<&str> = [
        ("authors", work.authors.is_empty()),
        ("date", work.date.is_empty()),
        ("publisher", work.publisher.is_empty()),
        ("language", work.language.is_empty()),
        ("id", work.id.is_empty()),
        ("about", work.about.is_empty()),
        ("tags", work.tags.is_empty()),
    ]
    .into_iter()
    .filter(|(_, blank)| *blank)
    .map(|(name, _)| name)
    .collect();
    (!blank.is_empty()).then(|| blank.join(", "))
}

/// Who wrote `work`, when, and where it appeared, after a comma: nothing
/// if nothing says.
pub(crate) fn credit(work: &Work) -> String {
    let named = work
        .authors
        .iter()
        .take(NAMED)
        .cloned()
        .collect::<Vec<String>>()
        .join(", ");
    let by = match work.authors.len() {
        0 => String::new(),
        n if n > NAMED => format!("by {named} and {} more", n - NAMED),
        _ => format!("by {named}"),
    };
    [by, work.date.clone(), work.publisher.clone()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(|part| format!(", {part}"))
        .collect()
}

/// Whether each word of `text` is in the title, the authors or the subjects
/// of `card`, whatever its case and accents.
pub(crate) fn matches(card: &Card, text: &str) -> bool {
    let named: Vec<String> = [&card.title]
        .into_iter()
        .chain(&card.work.authors)
        .chain(&card.work.tags)
        .map(|part| folded(part))
        .collect();
    folded(text)
        .split(|c: char| !c.is_alphanumeric())
        .all(|word| {
            named
                .iter()
                .any(|part| part.contains(word))
        })
}

/// `text` in lower case, without its accents.
fn folded(text: &str) -> String {
    DecomposingNormalizerBorrowed::new_nfd()
        .normalize(text)
        .chars()
        .filter(|c| !ACCENTS.contains(c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Each text that `given` lists, or itself, if it is one; none blank.
fn each(given: &Value) -> Vec<String> {
    given
        .as_array()
        .map_or(slice::from_ref(given), Vec::as_slice)
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| clipped(text, SHORT))
        .take(MANY)
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    use serde_json::json;
    use stepanova_core::meta::Meta;
    use stepanova_core::version::Stamp;

    #[test]
    fn what_is_given_takes_the_place_of_what_was_known_and_no_more() {
        let first = json!({
            "authors": ["Friedrich Nietzsche", " "],
            "tags": "Philosophy",
            "publisher": "",
            "date": "1895",
        });
        let known = filled(&first, Work::default());
        assert_eq!(known.authors, ["Friedrich Nietzsche"]);
        assert_eq!(known.tags, ["Philosophy"], "one, not in a list");
        assert_eq!(
            missing(&known).as_deref(),
            Some("publisher, language, id, about")
        );
        let more = json!({
            "about": "What Christianity did. ".repeat(200),
            "publisher": "C. G. Naumann",
            "language": "English",
            "authors": [],
            "id": "OCLC 1",
        });
        let full = filled(&more, known);
        assert_eq!(full.authors, ["Friedrich Nietzsche"], "kept");
        assert!(full.about.len() < LONG + 20);
        assert_eq!(missing(&full), None);
        assert_eq!(
            credit(&full),
            ", by Friedrich Nietzsche, 1895, C. G. Naumann"
        );
    }

    #[test]
    fn a_work_is_found_by_any_words_of_it() {
        let given = json!({ "authors": ["Karel Čapek"], "tags": "Drama" });
        let card = Meta::new("R.U.R., été 1920".into(), Stamp(1)).card();
        let card = Card {
            work: filled(&given, Work::default()),
            ..card
        };
        [
            "",
            "capek r.u.r.",
            "Čapek, ETE",
            "drama kar",
            "1920",
        ]
        .into_iter()
        .for_each(|text| assert!(matches(&card, text), "{text}"));
        ["capek war", "xčapek", "comedy"]
            .into_iter()
            .for_each(|text| assert!(!matches(&card, text), "{text}"));
    }

    #[test]
    fn a_line_names_a_few_of_many_authors() {
        let given = json!({ "authors": ["A", "B", "C", "D", "E"] });
        let work = filled(&given, Work::default());
        assert_eq!(credit(&work), ", by A, B, C and 2 more");
        assert_eq!(credit(&Work::default()), "");
    }
}
