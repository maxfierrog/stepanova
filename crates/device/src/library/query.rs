//! # Query Module
//!
//! A library search: free text and tokens, each a field and a value,
//! matched against catalog entries as they are typed. Matching ignores
//! case and accents and tolerates a typo: every word of the text must
//! match a word of the title, which it does if it begins it, or if it is
//! within one edit of it (two for long words), or a word of its authors or
//! subjects. Tokens narrow by field: title, type (PDF or note), date (when
//! it was made or opened, or the work appeared), location, author, tag
//! (what a work is about), and the space it is in, or one around that. A
//! search begun in a space starts with the token of that very space, whatever
//! others are called. A match reports the title's matched words, as
//! character ranges, to underline, and what it cost, so the closest matches
//! can come first.

use std::ops::Range;

use stepanova_core::hash::DocID;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::spaces::HOME;
use stepanova_core::spaces::Spaces;
use stepanova_core::words::folded;
use stepanova_core::words::words;
use strsim::osa_distance;

use crate::library::about;
use crate::os::clock::spelled;

/* CONSTANTS */

const LONG: usize = 8;
const SHORT: usize = 4;

/* ENUMERATIONS */

/// A field a token searches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Field {
    Location,
    Author,
    Space,
    Title,
    Type,
    Date,
    Tag,
}

/* API STRUCTURES */

/// A field and the value to find in it; or the very space to find in, by its
/// id.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Token {
    pub(crate) space: Option<u16>,
    pub(crate) value: String,
    pub(crate) field: Field,
}

/// What a search is of: every document of the library, and the spaces they
/// are in.
#[derive(Clone, Copy)]
pub(crate) struct Stock<'a> {
    pub(crate) docs: &'a [(DocID, Meta)],
    pub(crate) spaces: &'a Spaces,
}

/// How a document matched: the character ranges of its title to
/// underline, and how far the match was from exact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    pub(crate) marks: Vec<Range<usize>>,
    pub(crate) cost: usize,
}

/// A search: its tokens, then free text. The last token is still being
/// typed while `open`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Query {
    pub(crate) tokens: Vec<Token>,
    pub(crate) text: String,
    pub(crate) open: bool,
}

/* IMPLEMENTATIONS */

impl Field {
    /// Every field, in the order of the facet chips.
    pub(crate) const ALL: [Field; 7] = [
        Field::Space,
        Field::Title,
        Field::Author,
        Field::Tag,
        Field::Type,
        Field::Date,
        Field::Location,
    ];

    /// The field's name, as its chip shows it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Field::Location => "Location",
            Field::Author => "Author",
            Field::Space => "In",
            Field::Title => "Title",
            Field::Type => "Type",
            Field::Date => "Date",
            Field::Tag => "Tag",
        }
    }

    /// The field named `name`, in any case.
    fn named(name: &str) -> Option<Field> {
        Field::ALL
            .into_iter()
            .find(|field| {
                field
                    .label()
                    .eq_ignore_ascii_case(name)
            })
    }
}

impl Token {
    /// The space with id `space`, to find in.
    pub(crate) fn of(space: u16) -> Self {
        Self {
            field: Field::Space,
            value: String::new(),
            space: Some(space),
        }
    }

    /// What it finds, as its chip shows it, in a library with `spaces`.
    pub(crate) fn shown<'a>(&'a self, spaces: &'a Spaces) -> &'a str {
        match self.space {
            Some(id) => spaces.name(spaces.near(id)),
            None => &self.value,
        }
    }

    /// Whether `doc`, that `meta` tells of, in a library with `spaces`, has
    /// its value in its field.
    fn narrows(&self, (doc, meta): (DocID, &Meta), spaces: &Spaces) -> bool {
        let value = folded(self.value.trim());
        let has = |text: &str| folded(text).contains(&value);
        match self.field {
            Field::Type => match meta.root {
                Root::Session => has("AIS") || has("AI session"),
                root => has(root.name()),
            },
            Field::Space => {
                let mut path = spaces
                    .path(spaces.at(&doc))
                    .into_iter();
                match self.space {
                    Some(id) => path.any(|on| on == spaces.near(id)),
                    None => path.any(|on| has(spaces.name(on))),
                }
            },
            Field::Location => has(about::home(meta)),
            Field::Date => {
                has(&about::dates(meta)) || has(&spelled(&meta.work.date))
            },
            Field::Title => has(&meta.title),
            Field::Author => meta.by().into_iter().any(has),
            Field::Tag => meta
                .work
                .tags
                .iter()
                .any(|tag| has(tag)),
        }
    }
}

impl Query {
    /// The query a search begun in the space `id` starts from.
    pub(crate) fn within(id: u16) -> Self {
        let tokens = match id {
            HOME => Vec::new(),
            id => vec![Token::of(id)],
        };
        Self {
            tokens,
            ..Self::default()
        }
    }

    /// Whether it finds nothing yet: it says at most in which space to.
    pub(crate) fn idle(&self) -> bool {
        let given = |token: &Token| token.space.is_some();
        self.tokens.iter().all(given) && self.text.trim().is_empty()
    }

    /// Whether what `asked` finds has all that this does: it is for the same
    /// words, and narrows by nothing this does not.
    pub(crate) fn follows(&self, asked: &Query) -> bool {
        let kept = |token| self.tokens.contains(token);
        !self.text.trim().is_empty()
            && self.text.trim() == asked.text.trim()
            && asked.tokens.iter().all(kept)
    }

    /// Whether it has neither tokens nor text.
    pub(crate) fn is_empty(&self) -> bool {
        self.tokens.is_empty() && self.text.trim().is_empty()
    }

    /// The line being typed: the open token's value, or the free text.
    pub(crate) fn line(&mut self) -> &mut String {
        match (self.open, self.tokens.last_mut()) {
            (true, Some(token)) => &mut token.value,
            _ => &mut self.text,
        }
    }

    /// Starts a token of `field`, closing any open one.
    pub(crate) fn start(&mut self, field: Field) {
        self.close();
        let value = String::new();
        self.tokens.push(Token {
            space: None,
            value,
            field,
        });
        self.open = true;
    }

    /// Takes what was just typed in: a space closes the open token, and
    /// "field:" typed at the end of the free text starts a token.
    pub(crate) fn settle(&mut self) {
        if self.open && self.line().ends_with(' ') {
            self.line().pop();
            self.close();
            return;
        }
        let Some(head) = self.text.strip_suffix(':') else {
            return;
        };
        let word = head
            .rsplit(' ')
            .next()
            .unwrap_or(head);
        let Some(field) = Field::named(word) else {
            return;
        };
        let keep = head.len() - word.len();
        self.text.truncate(keep);
        self.start(field);
    }

    /// Deletes back: from the line being typed, or, when it is empty, the
    /// last token.
    pub(crate) fn back(&mut self) {
        if self.line().pop().is_some() {
            return;
        }
        self.tokens.pop();
        self.open = false;
    }

    /// Closes the open token, dropping it if it has no value.
    pub(crate) fn close(&mut self) {
        if self.open
            && self
                .tokens
                .last()
                .is_some_and(|t| t.value.is_empty())
        {
            self.tokens.pop();
        }
        self.open = false;
    }

    /// The documents of `stock` that all its tokens narrow to.
    pub(crate) fn narrowed<'a>(
        &self,
        stock: Stock<'a>,
    ) -> Vec<(DocID, &'a Meta)> {
        let kept = |about| {
            self.tokens
                .iter()
                .all(|t| t.narrows(about, stock.spaces))
        };
        stock
            .docs
            .iter()
            .map(|(doc, meta)| (*doc, meta))
            .filter(|about| kept(*about))
            .collect()
    }

    /// How `doc`, that `meta` tells of, in a library with `spaces`, matches, if
    /// it does: every token narrows to it, and every word of the title tokens
    /// matches a word of its title, and of the text, one of its title, its
    /// authors or its subjects.
    pub(crate) fn matches(
        &self,
        (doc, meta): (DocID, &Meta),
        spaces: &Spaces,
    ) -> Option<Hit> {
        let narrowed = self
            .tokens
            .iter()
            .filter(|t| t.field != Field::Title)
            .all(|token| token.narrows((doc, meta), spaces));
        if !narrowed {
            return None;
        }
        let title = words(&meta.title);
        let around: Vec<String> = meta
            .by()
            .into_iter()
            .chain(
                meta.work
                    .tags
                    .iter()
                    .map(String::as_str),
            )
            .flat_map(words)
            .map(|(word, _)| word)
            .collect();
        let best = |(word, free): &(String, bool)| {
            let titled = title
                .iter()
                .filter_map(|(candidate, range)| {
                    Some((cost(word, candidate)?, Some(range.clone())))
                });
            let around = around
                .iter()
                .filter(|_| *free)
                .filter_map(|candidate| Some((cost(word, candidate)?, None)));
            titled
                .chain(around)
                .min_by_key(|(cost, _)| *cost)
        };
        let found: Vec<(usize, Option<Range<usize>>)> = self
            .words()
            .iter()
            .map(best)
            .collect::<Option<_>>()?;
        let cost = found
            .iter()
            .map(|(cost, _)| cost)
            .sum();
        let mut marks: Vec<Range<usize>> = found
            .into_iter()
            .filter_map(|(_, range)| range)
            .collect();
        marks.sort_by_key(|range| range.start);
        marks.dedup();
        Some(Hit { marks, cost })
    }
}

/* Utilities for Query */

impl Query {
    /// The folded words to find, title tokens' and the text's, each with
    /// whether it is the text's, and so may be found beside the title.
    fn words(&self) -> Vec<(String, bool)> {
        self.tokens
            .iter()
            .filter(|t| t.field == Field::Title)
            .map(|t| (t.value.as_str(), false))
            .chain([(self.text.as_str(), true)])
            .flat_map(|(text, free)| {
                words(text)
                    .into_iter()
                    .map(move |(word, _)| (word, free))
            })
            .collect()
    }
}

/// What matching query word `word` to title word `candidate`, both
/// folded, costs: nothing if they are the same, one if it begins it, and one
/// more than its edits if it is within an edit of it, two for long words.
fn cost(word: &str, candidate: &str) -> Option<usize> {
    if candidate == word {
        return Some(0);
    }
    if candidate.starts_with(word) {
        return Some(1);
    }
    let allowed = match word.chars().count() {
        n if n >= LONG => 2,
        n if n >= SHORT => 1,
        _ => 0,
    };
    let edits = osa_distance(word, candidate);
    (edits <= allowed).then_some(1 + edits)
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::meta::Work;
    use stepanova_core::version::Stamp;

    fn meta(title: &str, count: Option<u32>) -> Meta {
        Meta {
            root: count.map_or(Root::Canvas, |_| Root::Pdf),
            count,
            ..Meta::new(title.into(), Stamp(0))
        }
    }

    impl Query {
        /// How a document `meta` tells of matches, at home.
        fn hit(&self, meta: &Meta) -> Option<Hit> {
            let doc = DocID::new([1; 16]);
            self.matches((doc, meta), &Spaces::default())
        }
    }

    fn query(text: &str) -> Query {
        Query {
            text: text.into(),
            ..Query::default()
        }
    }

    #[test]
    fn titles_match_ignoring_case_accents_and_a_typo() {
        let book = meta("Probability and Measure", Some(608));
        let marks = |q: &str, meta: &Meta| {
            let hit = query(q).hit(meta)?;
            let ends = hit
                .marks
                .iter()
                .map(|r| (r.start, r.end));
            Some(ends.collect::<Vec<_>>())
        };
        assert_eq!(marks("measure", &book), Some(vec![(16, 23)]));
        assert!(query("MEAS").hit(&book).is_some(), "a prefix");
        assert!(
            query("meausre")
                .hit(&book)
                .is_some(),
            "a swap"
        );
        assert!(
            query("probabilty measure")
                .hit(&book)
                .is_some()
        );
        assert!(
            query("integral")
                .hit(&book)
                .is_none()
        );
        let french = meta("Théorie de la mesure", None);
        assert_eq!(marks("theorie", &french), Some(vec![(0, 7)]));
    }

    #[test]
    fn a_letter_is_found_whatever_its_accents_and_however_written() {
        let found = |q: &str, title: &str| {
            query(q)
                .hit(&meta(title, None))
                .is_some()
        };
        assert!(
            found("theorie", "Th\u{e9}orie de la mesure"),
            "one letter"
        );
        assert!(
            found("theorie", "The\u{301}orie de la mesure"),
            "in two"
        );
        assert!(
            found("nguyen", "Nguy\u{1ec5}n, Collected Works"),
            "twice"
        );
    }

    #[test]
    fn closer_matches_cost_less() {
        let cost = |q: &str, title: &str| {
            query(q)
                .hit(&meta(title, None))
                .map(|hit| hit.cost)
        };
        assert_eq!(cost("measure", "Measure"), Some(0));
        assert_eq!(cost("meas", "Measure"), Some(1));
        assert_eq!(cost("meausre", "Measure"), Some(2));
        assert_eq!(
            cost("mea", "Mae"),
            None,
            "short words need exactness"
        );
    }

    #[test]
    fn tokens_narrow_by_field() {
        let book = meta("Measure Theory", Some(3));
        let note = meta("Measure notes", None);
        let mut pdf = query("measure");
        pdf.start(Field::Type);
        pdf.line().push_str("pdf");
        assert!(pdf.hit(&book).is_some());
        assert!(pdf.hit(&note).is_none());
        let mut date = query("");
        date.start(Field::Date);
        date.line().push_str("pdf");
        assert!(date.hit(&book).is_none(), "dates hold no kinds");
        let mut author = query("");
        author.start(Field::Author);
        author.line().push_str("halmos");
        assert!(author.hit(&book).is_none(), "nothing says who");
        let book = Meta {
            author: Some("Paul R. Halmos".into()),
            ..book
        };
        assert!(author.hit(&book).is_some());
    }

    #[test]
    fn a_work_is_found_by_who_wrote_it_and_what_it_is_about() {
        let mut book = meta("Twilight of the Idols", Some(90));
        assert!(
            query("nietzsche")
                .hit(&book)
                .is_none()
        );
        book.work = Work {
            authors: vec!["Friedrich Nietzsche".into()],
            tags: vec!["Moral philosophy".into()],
            date: "1889-01-24".into(),
            ..Work::default()
        };
        let marks = query("nietzche idols")
            .hit(&book)
            .unwrap()
            .marks;
        assert_eq!(
            (marks.len(), marks[0].start),
            (1, 16),
            "the title's"
        );
        assert!(
            query("philos")
                .hit(&book)
                .is_some()
        );
        let narrowed = |field, value: &str| {
            let mut query = query("");
            query.start(field);
            query.line().push_str(value);
            query.hit(&book).is_some()
        };
        assert!(narrowed(Field::Tag, "moral"));
        assert!(narrowed(Field::Date, "jan 1889"));
        assert!(narrowed(Field::Author, "friedrich"));
        assert!(!narrowed(Field::Title, "nietzsche"));
    }

    #[test]
    fn typing_a_field_and_a_colon_starts_a_token_and_space_ends_it() {
        let mut query = query("measure type:");
        query.settle();
        assert_eq!(query.text, "measure ");
        assert_eq!(query.tokens[0].field, Field::Type);
        query.line().push_str("pdf ");
        query.settle();
        assert!(!query.open);
        assert_eq!(query.tokens[0].value, "pdf");
        query.line().push_str("theory");
        assert_eq!(query.text, "measure theory");
        query.text.clear();
        query.back();
        assert!(
            query.tokens.is_empty(),
            "back on nothing drops a token"
        );
    }
}
