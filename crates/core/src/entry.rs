//! # Entry Module
//!
//! A document's library entry, in facts: each is what its [`Card`] says of
//! one thing, such as its title, who wrote it, or whether it has a tag. What
//! two cards differ by is the changes of the facts that do. So of two copies
//! changed apart, each keeps what it changed: only where both changed the
//! same fact does one have to give way. A tag is the same one whatever its
//! capitals, and their order is no fact.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::mem;

use crate::codec::tagged;
use crate::config::LOST;
use crate::config::Says;
use crate::meta::Card;
use crate::meta::Last;
use crate::meta::Work;
use crate::meta::unnamed;
use crate::version::Change;
use crate::version::Stamp;
use crate::words::alike;

/* CONSTANTS */

/// The tag of a template.
pub const TEMPLATE: &str = "template";

/* ENUMERATIONS */

/// What a library entry says of one thing. Of what is not known, or what such
/// a document does not have, it says nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact {
    /// Who wrote the work, in the order it names them.
    Authors(Vec<String>),
    /// The screen it was last left at.
    Last(Option<Last>),
    /// Who published the work, or what it is in.
    Publisher(String),
    /// A tag as it spells it, and whether it has it.
    Tag(String, bool),
    /// The language it is in.
    Language(String),
    /// Which edition or translation it is.
    Edition(String),
    /// When it was created.
    Created(Stamp),
    /// The address it was had from.
    Source(String),
    /// Its title.
    Title(String),
    /// What the work says, in a few sentences.
    About(String),
    /// When the work first appeared.
    Date(String),
    /// Kept out of the library.
    Hidden(bool),
    /// Its content cannot change.
    Locked(bool),
    /// The number the work is known by.
    Id(String),
}

/* IMPLEMENTATIONS */

impl Fact {
    /// Whether it and `other` are of the same thing.
    pub fn of(&self, other: &Fact) -> bool {
        match (self, other) {
            (Fact::Tag(one, _), Fact::Tag(two, _)) => alike(one, two),
            _ => mem::discriminant(self) == mem::discriminant(other),
        }
    }

    /// Whether it and `other` say the same of the same thing, however either
    /// spells a tag.
    pub fn same(&self, other: &Fact) -> bool {
        match (self, other) {
            (Fact::Tag(_, one), Fact::Tag(_, two)) => {
                one == two && self.of(other)
            },
            _ => self == other,
        }
    }

    /// Whether it says that nothing is known, or no such tag is there; a
    /// title nobody gave says nothing.
    pub fn blank(&self) -> bool {
        match self {
            Fact::Publisher(text)
            | Fact::Language(text)
            | Fact::Edition(text)
            | Fact::Source(text)
            | Fact::About(text)
            | Fact::Date(text)
            | Fact::Id(text) => text.is_empty(),
            Fact::Created(_) | Fact::Hidden(_) | Fact::Locked(_) => false,
            Fact::Authors(authors) => authors.is_empty(),
            Fact::Title(title) => unnamed(title),
            Fact::Last(last) => last.is_none(),
            Fact::Tag(_, has) => !has,
        }
    }

    /// What it is of, as the library names it.
    pub fn name(&self) -> String {
        let name = match self {
            Fact::Tag(tag, _) => {
                return format!("Tag \u{201c}{tag}\u{201d}");
            },
            Fact::Publisher(_) => "Publisher",
            Fact::Language(_) => "Language",
            Fact::Authors(_) => "Authors",
            Fact::Edition(_) => "Edition",
            Fact::Created(_) => "Created",
            Fact::Last(_) => "Last screen",
            Fact::Source(_) => "Source",
            Fact::Hidden(_) => "Hidden",
            Fact::Locked(_) => "Locked",
            Fact::About(_) => "About",
            Fact::Title(_) => "Title",
            Fact::Date(_) => "Date",
            Fact::Id(_) => "Number",
        };
        name.to_owned()
    }

    /// What it says, in a few words, a word also where that is nothing.
    pub fn told(&self) -> String {
        match (self, self.says()) {
            (Fact::Tag(..) | Fact::Hidden(_) | Fact::Locked(_), Some(_)) => {
                "Yes".into()
            },
            (Fact::Tag(..) | Fact::Hidden(_) | Fact::Locked(_), None) => {
                "No".into()
            },
            (_, says) => says.unwrap_or_else(|| "None".into()),
        }
    }

    /// What it says, in a few words: nothing if what it is of is not there,
    /// and no words if all there is to say is that it is.
    pub fn says(&self) -> Says {
        let text = match self {
            Fact::Tag(_, is) | Fact::Hidden(is) | Fact::Locked(is) => {
                return is.then(String::new);
            },
            Fact::Publisher(text)
            | Fact::Language(text)
            | Fact::Edition(text)
            | Fact::Source(text)
            | Fact::About(text)
            | Fact::Title(text)
            | Fact::Date(text)
            | Fact::Id(text) => text.clone(),
            Fact::Authors(authors) => authors.join(", "),
            Fact::Created(created) => created.0.to_string(),
            Fact::Last(Some(_)) => "Elsewhere".into(),
            Fact::Last(None) => String::new(),
        };
        (!text.is_empty()).then_some(text)
    }

    /// What became of what it is of, once that is not there any more.
    pub fn lost(&self) -> &'static str {
        match self {
            Fact::Locked(_) => "Unlocked",
            Fact::Hidden(_) => "Shown",
            _ => LOST,
        }
    }
}

impl Work {
    /// Whether it is a template: tagged as one, it is offered for a new
    /// document to be a copy of.
    pub fn template(&self) -> bool {
        self.tagged(TEMPLATE).is_some()
    }

    /// It as a copy of a template has it, which is none itself.
    pub fn copied(mut self) -> Work {
        self.tags
            .retain(|tag| !alike(tag, TEMPLATE));
        self
    }

    /// Tag `tag`, whatever its capitals, as it spells it, if it has it.
    pub fn tagged(&self, tag: &str) -> Option<&String> {
        self.tags
            .iter()
            .find(|has| alike(has, tag))
    }
}

impl Card {
    /// Whether the agent is told of it: it is in the library, or a template,
    /// which has its place even if it is kept out of that.
    pub fn told(&self) -> bool {
        !self.hidden || self.work.template()
    }

    /// What it says of what `fact` is of.
    pub fn fact(&self, fact: &Fact) -> Fact {
        let work = &self.work;
        match fact {
            Fact::Tag(tag, _) => {
                let has = work.tagged(tag);
                Fact::Tag(has.unwrap_or(tag).clone(), has.is_some())
            },
            Fact::Publisher(_) => Fact::Publisher(work.publisher.clone()),
            Fact::Language(_) => Fact::Language(work.language.clone()),
            Fact::Edition(_) => Fact::Edition(work.edition.clone()),
            Fact::Authors(_) => Fact::Authors(work.authors.clone()),
            Fact::Source(_) => Fact::Source(work.source.clone()),
            Fact::About(_) => Fact::About(work.about.clone()),
            Fact::Title(_) => Fact::Title(self.title.clone()),
            Fact::Date(_) => Fact::Date(work.date.clone()),
            Fact::Created(_) => Fact::Created(self.created),
            Fact::Hidden(_) => Fact::Hidden(self.hidden),
            Fact::Locked(_) => Fact::Locked(self.locked),
            Fact::Id(_) => Fact::Id(work.id.clone()),
            Fact::Last(_) => Fact::Last(self.last),
        }
    }

    /// Whether it says `fact`.
    pub fn says(&self, fact: &Fact) -> bool {
        self.fact(fact) == *fact
    }

    /// Has it say `fact`, and of everything else what it did.
    pub fn put(&mut self, fact: Fact) {
        let work = &mut self.work;
        match fact {
            Fact::Tag(tag, has) => {
                work.tags
                    .retain(|other| !alike(other, &tag));
                work.tags
                    .extend(has.then_some(tag));
                work.tags
                    .sort_by_key(|tag| tag.to_lowercase());
            },
            Fact::Publisher(publisher) => work.publisher = publisher,
            Fact::Language(language) => work.language = language,
            Fact::Edition(edition) => work.edition = edition,
            Fact::Authors(authors) => work.authors = authors,
            Fact::Created(created) => self.created = created,
            Fact::Source(source) => work.source = source,
            Fact::Hidden(hidden) => self.hidden = hidden,
            Fact::Locked(locked) => self.locked = locked,
            Fact::About(about) => work.about = about,
            Fact::Title(title) => self.title = title,
            Fact::Date(date) => work.date = date,
            Fact::Last(last) => self.last = last,
            Fact::Id(id) => work.id = id,
        }
    }

    /// The changes that make it say what `then` does.
    pub fn changes(&self, then: &Card) -> Vec<Change<Fact>> {
        let tag = |tag: &String| Fact::Tag(tag.clone(), true);
        let added = then
            .work
            .tags
            .iter()
            .filter(|tag| self.work.tagged(tag).is_none());
        [
            Fact::Title(String::new()),
            Fact::Authors(Vec::new()),
            Fact::Date(String::new()),
            Fact::Publisher(String::new()),
            Fact::Edition(String::new()),
            Fact::Language(String::new()),
            Fact::Id(String::new()),
            Fact::Source(String::new()),
            Fact::About(String::new()),
            Fact::Created(self.created),
            Fact::Hidden(true),
            Fact::Locked(true),
            Fact::Last(None),
        ]
        .into_iter()
        .chain(
            self.work
                .tags
                .iter()
                .chain(added)
                .map(tag),
        )
        .map(|fact| Change {
            before: self.fact(&fact),
            after: then.fact(&fact),
        })
        .filter(|change| change.before != change.after)
        .collect()
    }

    /// It and `theirs`, both made of `base`, as one: what it changed since,
    /// over what they say. If what both were made of is not known, all it
    /// says stands, and they add only what it does not know of the work.
    pub fn merged(&self, base: Option<&Card>, theirs: &Card) -> Card {
        let blank = Card {
            work: Work::default(),
            ..self.clone()
        };
        let (base, theirs) = match base {
            Some(base) => (base, theirs.clone()),
            None => (
                &blank,
                Card {
                    work: theirs.work.clone(),
                    ..self.clone()
                },
            ),
        };
        base.changes(self)
            .into_iter()
            .fold(theirs, |mut card, change| {
                card.put(change.after);
                card
            })
    }
}

tagged!(Fact {
    0 => Title(title),
    1 => Authors(authors),
    2 => Date(date),
    3 => Publisher(publisher),
    4 => Edition(edition),
    5 => Language(language),
    6 => Id(id),
    7 => Source(source),
    8 => About(about),
    9 => Tag(tag, has),
    10 => Created(created),
    11 => Hidden(hidden),
    12 => Locked(locked),
    13 => Last(last),
});

/// Each of `tags` once, whatever its capitals, spelled as the first is, with
/// how many there are of it: those there are most of first, then in order.
pub fn tally<'a>(
    tags: impl IntoIterator<Item = &'a String>,
) -> Vec<(usize, &'a String)> {
    let all = tags
        .into_iter()
        .fold(BTreeMap::new(), |mut all, tag| {
            let (count, _) = all
                .entry(tag.to_lowercase())
                .or_insert((0, tag));
            *count += 1;
            all
        });
    let mut tags: Vec<(usize, &String)> = all.into_values().collect();
    tags.sort_by_key(|(count, _)| Reverse(*count));
    tags
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::geom::Point;
    use crate::geom::Sp;

    /// The entry of a book tagged `tags`.
    fn book(tags: &[&str]) -> Card {
        Card {
            title: "The Antichrist".into(),
            created: Stamp(1),
            hidden: false,
            locked: false,
            last: None,
            work: Work {
                authors: vec!["Friedrich Nietzsche".into()],
                tags: tags
                    .iter()
                    .map(|tag| (*tag).into())
                    .collect(),
                date: "1895".into(),
                ..Work::default()
            },
        }
    }

    /// One that differs from [`book`] in everything.
    fn other() -> Card {
        let some = |text: &str| text.to_owned();
        Card {
            title: some("Der Antichrist"),
            created: Stamp(2),
            hidden: true,
            locked: true,
            last: Some(Last {
                origin: Point::new(Sp(1), Sp(2)),
                page: Some(3),
                zoom: 100,
            }),
            work: Work {
                authors: vec![some("F. Nietzsche"), some("H. L. Mencken")],
                publisher: some("Knopf"),
                tags: vec![some("Religion"), some("Ethics")],
                language: some("English"),
                edition: some("First"),
                source: some("https://example.org/1"),
                about: some("Against Christianity."),
                date: some("1920"),
                id: some("ISBN 1"),
            },
        }
    }

    #[test]
    fn what_two_entries_differ_by_makes_one_the_other_and_back() {
        let (before, after) = (book(&["Philosophy", "religion"]), other());
        let changes = before.changes(&after);
        assert_eq!(changes.len(), 16, "13 and each tag");
        let made = |mut card: Card, changes: Vec<Change<Fact>>| {
            changes
                .into_iter()
                .for_each(|change| {
                    assert!(card.says(&change.before), "{change:?}");
                    card.put(change.after);
                });
            card
        };
        let there = made(before.clone(), changes.clone());
        assert!(there.changes(&after).is_empty());
        let back = changes
            .into_iter()
            .map(Change::back)
            .collect();
        assert_eq!(made(there, back), before, "and nothing else");
    }

    #[test]
    fn a_tag_is_one_whatever_its_capitals_and_its_place_does_not_matter() {
        let mut card = book(&["religion", "Philosophy"]);
        assert!(
            card.changes(&book(&["Philosophy", "religion"]))
                .is_empty()
        );
        let spelled = card.changes(&book(&["Philosophy", "Religion"]));
        let [Change { before, after }] = &spelled[..] else {
            panic!("{spelled:?}")
        };
        assert_eq!(*before, Fact::Tag("religion".into(), true));
        assert_eq!(*after, Fact::Tag("Religion".into(), true));
        card.put(Fact::Tag("Religion".into(), true));
        assert_eq!(card.work.tags, ["Philosophy", "Religion"], "once");
        card.put(Fact::Tag("PHILOSOPHY".into(), false));
        assert_eq!(card.work.tags, ["Religion"]);
    }

    #[test]
    fn copies_changed_apart_keep_what_each_changed() {
        let base = book(&["Philosophy", "Religion"]);
        let mut ours = base.clone();
        ours.put(Fact::Title("Antichrist".into()));
        ours.put(Fact::Tag("Read".into(), true));
        ours.put(Fact::Tag("Religion".into(), false));
        let mut theirs = base.clone();
        theirs.put(Fact::Title("The Anti-Christ".into()));
        theirs.put(Fact::Tag("Ethics".into(), true));
        theirs.put(Fact::Publisher("Knopf".into()));
        let one = ours.merged(Some(&base), &theirs);
        assert_eq!(one.title, "Antichrist", "both changed it: ours");
        assert_eq!(one.work.tags, ["Ethics", "Philosophy", "Read"]);
        assert_eq!(one.work.publisher, "Knopf");
        assert_eq!(one.work.date, "1895");
    }

    #[test]
    fn of_copies_that_share_no_past_one_adds_only_what_is_not_known() {
        let ours = book(&["Philosophy"]);
        let theirs = other();
        let one = ours.merged(None, &theirs);
        assert_eq!(
            (one.title.as_str(), one.hidden),
            ("The Antichrist", false)
        );
        assert_eq!(one.work.authors, ours.work.authors);
        assert_eq!(one.work.publisher, "Knopf");
        assert_eq!(
            one.work.tags,
            ["Ethics", "Philosophy", "Religion"]
        );
    }
}
