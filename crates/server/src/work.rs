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
use stepanova_core::entry::Fact;
use stepanova_core::meta::Card;
use stepanova_core::meta::Work;

use crate::shelf::clipped;
use crate::tools::said;

/* CONSTANTS */

/// The most bytes kept of what a work is about, and of any other part.
const LONG: usize = 1_500;
pub(crate) const SHORT: usize = 300;
/// The most authors or subjects kept.
const MANY: usize = 60;
/// How many authors a line names.
const NAMED: usize = 3;
/// The accents that letters are written with.
const ACCENTS: RangeInclusive<char> = '\u{300}'..='\u{36f}';

/// What may be said of a document in a few words, by what the agent calls
/// each.
const SAYS: [(&str, Said); 8] = [
    ("publisher", Fact::Publisher),
    ("language", Fact::Language),
    ("edition", Fact::Edition),
    ("source", Fact::Source),
    ("title", Fact::Title),
    ("about", Fact::About),
    ("date", Fact::Date),
    ("id", Fact::Id),
];

/// All that may be said of documents, and whether a tag is put on them or
/// taken off.
pub(crate) const TAKES: [&str; 13] = [
    "publisher",
    "language",
    "edition",
    "authors",
    "hidden",
    "locked",
    "source",
    "title",
    "about",
    "date",
    "tag",
    "id",
    "to",
];

/* TYPE ALIASES */

/// Makes what is said of a document of a few words.
type Said = fn(String) -> Fact;

/* IMPLEMENTATIONS */

/// What `args` say of a document, each in a fact.
pub(crate) fn facts(args: &Value) -> Vec<Fact> {
    let has = args["to"] != false && args["to"] != "false";
    let texts = SAYS
        .iter()
        .filter_map(|(name, fact)| {
            let text = args.get(name)?.as_str()?.trim();
            let most = if *name == "about" { LONG } else { SHORT };
            Some(fact(clipped(text, most)))
        });
    let tags = each(&args["tags"]);
    let tag = said(args, "tag").map(|tag| clipped(tag, SHORT));
    let authors = args
        .get("authors")
        .filter(|given| given.is_array() || given.is_string());
    texts
        .chain(authors.map(|given| Fact::Authors(each(given))))
        .chain(
            tags.into_iter()
                .chain(tag)
                .map(|tag| Fact::Tag(tag, has)),
        )
        .chain(
            args["hidden"]
                .as_bool()
                .map(Fact::Hidden),
        )
        .chain(
            args["locked"]
                .as_bool()
                .map(Fact::Locked),
        )
        .collect()
}

/// `card`, with what `args` say that it does not. Fails if they say
/// something else than it does: that is the user's to choose.
pub(crate) fn added(args: &Value, card: &Card) -> Result<Card> {
    let given = facts(args);
    let given = given
        .iter()
        .filter(|fact| !fact.blank());
    let (new, known): (Vec<&Fact>, Vec<&Fact>) =
        given.partition(|fact| card.fact(fact).blank());
    let other: Vec<String> = known
        .into_iter()
        .filter(|fact| !card.fact(fact).same(fact))
        .map(|fact| match fact {
            Fact::Id(_) => "id".into(),
            fact => fact.name().to_lowercase(),
        })
        .collect();
    if !other.is_empty() {
        bail!(
            "The library says something else of its {} already. Leave that \
             out here, and if it should change, offer that with the bubble \
             tool: then it is the user who changes it, and can take it back.",
            other.join(", ")
        );
    }
    let mut card = card.clone();
    new.into_iter()
        .for_each(|fact| card.put(fact.clone()));
    Ok(card)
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

    use crate::tools::test::spells;
    use crate::tools::test::tells;

    /// `work`, once it says what `args` do.
    fn filled(args: &Value, work: Work) -> Work {
        let card = Meta::new(String::new(), Stamp(1)).card();
        added(args, &Card { work, ..card })
            .unwrap()
            .work
    }

    #[test]
    fn the_agent_is_told_all_it_may_say_of_a_document() {
        assert!(tells("bubble", &SAYS));
        assert!(spells(
            "bubble",
            &[("doc", &TAKES), ("docs", &TAKES)]
        ));
        let known = |(word, _): &(&str, Said)| TAKES.contains(word);
        assert!(SAYS.iter().all(known));
    }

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
