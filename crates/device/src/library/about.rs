//! # About Module
//!
//! The About card, of a document or of a space: in the middle of the screen,
//! over the library. It shows the title, a close button, and read-only facts.
//! A thin white margin stops the thumbnails beneath short of its border; there
//! are no shadows. Closing it, or tapping outside, returns to what was there.
//! The title is chosen whole once tapped, so that the first key replaces it,
//! as a note named by its date needs; tapped again, it is added to. It is kept
//! however the typing ends, unless nothing is left of it.

use std::hash::Hash;
use std::iter;

use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::spaces::LONG;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::keyboard::Key;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;
use stepanova_ui::widget::wrap;

use crate::library::foot::middle;
use crate::library::foot::room;
use crate::library::naming::Naming;
use crate::library::naming::SIDE;
use crate::library::select::Thing;
use crate::os::clock::day;
use crate::os::clock::spelled;

/* CONSTANTS */

const WIDTH: i32 = 1060;
/// How far apart lines are, and how much further those of another matter.
const LINE: i32 = 39;
const GAP: i32 = 20;
/// How many lines what a work is about takes at most.
const ABOUT: usize = 6;

/// How wide the names of the facts are, at the left of them.
const NAMES: i32 = 190;

/* TYPE ALIASES */

/// A line of a fact: what it is of, or nothing where the one before goes on,
/// and what it says.
pub(crate) type Line = (&'static str, String);

/* ENUMERATIONS */

/// The widgets of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A key of the keyboard.
    Key(Key),
    /// Everything outside the card.
    Outside,
    /// The field of the title.
    Title,
    Close,
    /// The card itself.
    Card,
}

/* API STRUCTURES */

/// The card while it is open: what it is of, and what is typed over its title.
pub(crate) struct Opened {
    pub(crate) naming: Naming,
    pub(crate) of: Thing,
}

/// What the card says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct About {
    /// Lines of facts, the first of each fact named, by what they tell of.
    pub(crate) facts: Vec<Vec<Line>>,
    pub(crate) title: String,
}

/* IMPLEMENTATIONS */

impl Opened {
    /// The card of `of`, just opened.
    pub(crate) fn new(of: Thing) -> Self {
        let naming = match of {
            Thing::Space(_) => Naming::within(LONG),
            Thing::Doc(_) => Naming::default(),
        };
        Self { naming, of }
    }
}

/// Adds the card `open` for `about` on a `size` screen, and the keyboard while
/// the title is typed.
pub(crate) fn view(
    scene: &mut Scene<Id>,
    size: (i32, i32),
    (about, open): (&About, &Opened),
) {
    let id = Id::Card;
    let typing = &open.naming.typing;
    let height = 182 + tall(&about.facts);
    let x = (size.0 - WIDTH) / 2;
    let y = middle(height, room(typing, size));
    let card = Area::sized(x, y, WIDTH, height);
    widget::modal(scene, size, (Id::Outside, id), card);
    open.naming
        .view(scene, Id::Title, (x, y, WIDTH), &about.title);
    let close = (
        x + WIDTH - 24 - widget::CLOSE,
        y + 66 - widget::CLOSE / 2,
    );
    widget::close(scene, Id::Close, close);
    let lines = about
        .facts
        .iter()
        .enumerate()
        .flat_map(|(n, facts)| {
            facts
                .iter()
                .map(move |line| (n, line))
        });
    lines
        .enumerate()
        .for_each(|(at, (n, line))| {
            let top = y + 150 + LINE * at as i32 + GAP * n as i32;
            let wide = WIDTH - 2 * SIDE - NAMES;
            let (name, said) = line;
            let at = Area::sized(x + SIDE, top, NAMES, 31);
            widget::text(scene, id, at, name, SMALL, TEXT_SECONDARY);
            let at = Area::sized(x + SIDE + NAMES, top, wide, 31);
            widget::text(scene, id, at, said, SMALL, TEXT_PRIMARY);
        });
    let key = |key| Id::Key(key);
    typing.view(scene, size, "Done", key);
}

/* Utilities for view */

/// How tall the lines of `facts` are, all told.
fn tall(facts: &[Vec<Line>]) -> i32 {
    let gaps = facts.len().saturating_sub(1) as i32;
    let lines: usize = facts.iter().map(Vec::len).sum();
    LINE * lines as i32 + GAP * gaps
}

/// What the card says of a document, as far as it is known: who wrote it,
/// when it appeared and what it goes by; what it is about; and its kind and
/// size, where it is, in which space, as `at` says, and its dates.
pub(crate) fn facts(meta: &Meta, at: Option<String>) -> Vec<Vec<Line>> {
    let work = &meta.work;
    let by = meta.by();
    let author = if by.len() > 1 { "Authors" } else { "Author" };
    let appeared = joined([spelled(&work.date), work.publisher.clone()]);
    let known = vec![
        (author, by.join(", "), 2),
        ("Published", appeared, 1),
        ("Edition", work.edition.clone(), 1),
        ("Language", work.language.clone(), 1),
        ("Identifier", work.id.clone(), 1),
        ("Link", bare(&work.source), 1),
    ];
    let about = vec![
        ("About", work.about.clone(), ABOUT),
        ("Tags", work.tags.join(", "), 2),
    ];
    let own = vec![
        ("Type", kind(meta), 1),
        ("Location", home(meta).to_owned(), 1),
        ("In", at.unwrap_or_default(), 1),
        (made(meta), day(meta.created), 1),
        ("Opened", day(meta.opened), 1),
    ];
    [known, about, own]
        .into_iter()
        .map(|facts| {
            facts
                .into_iter()
                .flat_map(|(name, said, most)| lines((name, &said), most))
                .collect()
        })
        .filter(|facts: &Vec<Line>| !facts.is_empty())
        .collect()
}

/// The lines, `most` of them, of the fact `said` of what is `name`d so; none
/// if nothing is.
fn lines((name, said): (&'static str, &str), most: usize) -> Vec<Line> {
    let names = iter::once(name).chain(iter::repeat(""));
    let said = wrap(said, SMALL, WIDTH - 2 * SIDE - NAMES, most);
    names.zip(said).collect()
}

/// What there is of `parts`, with a comma between.
fn joined<const N: usize>(parts: [String; N]) -> String {
    let some: Vec<String> = parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    some.join(", ")
}

/// The web address `source` without what every one has.
fn bare(source: &str) -> String {
    let rest = source
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.");
    rest.trim_end_matches('/')
        .to_owned()
}

/// Where a document's content is.
pub(crate) fn home(meta: &Meta) -> &'static str {
    match meta.home {
        Home::Wanted => "Coming from the server",
        Home::Device => "On this tablet",
        Home::Server => "On server",
    }
}

/// When a document was made and last opened.
pub(crate) fn dates(meta: &Meta) -> String {
    format!(
        "{} {}, opened {}",
        made(meta),
        day(meta.created),
        day(meta.opened)
    )
}

/// The icon that says what a document is.
pub(crate) const fn icon(meta: &Meta) -> Icon {
    match meta.root {
        Root::Session => Icon::Agent,
        Root::Canvas => Icon::Note,
        Root::Epub => Icon::Book,
        Root::Pdf => Icon::File,
    }
}

/// What goes under a document's title, in lines for `width` pixels: who
/// wrote it, and when it was written or appeared, as far as is known.
pub(crate) fn credits(meta: &Meta, width: i32) -> Vec<String> {
    [by(meta, width), dated(meta)]
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect()
}

/// A document in one line, for a list whose titles leave it `free` pixels:
/// that it holds an answer not seen yet, if it does, who wrote it, its kind
/// and size, when it was written or appeared, and where its content is if
/// that is elsewhere. Where that is too long, who and when; or who and the
/// year it appeared, for which a title gives way to `most` pixels; or
/// nothing.
pub(crate) fn summary(meta: &Meta, (free, most): (i32, i32)) -> String {
    let away = match meta.home {
        Home::Server | Home::Wanted => home(meta).to_owned(),
        Home::Device => String::new(),
    };
    let news = match meta.news {
        true => "New answer".to_owned(),
        false => String::new(),
    };
    let (by, dated) = (by(meta, free), dated(meta));
    let year = match meta.work.date.is_empty() {
        true => Some(&*dated),
        false => dated.split(' ').next_back(),
    };
    let year = year.unwrap_or_default().to_owned();
    let least = joined([news.clone(), by.clone(), year]);
    let few = joined([news.clone(), by.clone(), dated.clone()]);
    let all = joined([news, by, kind(meta), dated, away]);
    let fits =
        |(line, room): &(String, i32)| widget::measure(line, SMALL) <= *room;
    [
        (all, free),
        (few, free),
        (least.clone(), free),
        (least, most),
    ]
    .into_iter()
    .find(fits)
    .map_or_else(String::new, |(line, _)| line)
}

/// Who wrote a document, if anything says: both of two if `width` pixels
/// hold them, and the first of more.
fn by(meta: &Meta, width: i32) -> String {
    let names = meta.by();
    let both = names.join(" and ");
    match names[..] {
        [] | [_] => both,
        [_, _] if widget::measure(&both, SMALL) <= width => both,
        [first, ..] => format!("{first} et al."),
    }
}

/// When a document was written or appeared, if that is known: a note or a
/// session, when it was created. When a file was added says nothing of it.
fn dated(meta: &Meta) -> String {
    let date = &meta.work.date;
    match meta.root {
        Root::Session | Root::Canvas if date.is_empty() => day(meta.created),
        _ => spelled(date),
    }
}

/// How a document came to be: added, for a file, or created, for a note
/// or a session.
fn made(meta: &Meta) -> &'static str {
    match meta.root {
        Root::Session | Root::Canvas => "Created",
        Root::Epub | Root::Pdf => "Added",
    }
}

/// A document's kind and size, and when it was last opened.
pub(crate) fn idle(meta: &Meta) -> String {
    format!("{}, opened {}", kind(meta), day(meta.opened))
}

/// A document's kind, and how many pages, turns or words it has.
fn kind(meta: &Meta) -> String {
    let name = meta.root.name();
    let part = match meta.root {
        Root::Session => "turn",
        Root::Canvas => return name.to_owned(),
        Root::Epub => "word",
        Root::Pdf => "page",
    };
    match meta.count {
        Some(1) => format!("{name}, 1 {part}"),
        Some(n) => format!("{name}, {} {part}s", grouped(n)),
        None => name.to_owned(),
    }
}

/// `n` with its thousands apart, as "114,280".
fn grouped(n: u32) -> String {
    let digits = n.to_string();
    digits
        .chars()
        .enumerate()
        .flat_map(|(at, digit)| {
            let left = digits.len() - at;
            let comma = at > 0 && left.is_multiple_of(3);
            comma
                .then_some(',')
                .into_iter()
                .chain([digit])
        })
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::meta::Work;
    use stepanova_core::version::Stamp;
    use stepanova_ui::geom::Point;
    use stepanova_ui::scene::Look;
    use stepanova_ui::scene::Node;

    fn about() -> About {
        About {
            facts: vec![vec![("Type", "Note".into())]],
            title: "Note, 20 Dec 2026".into(),
        }
    }

    #[test]
    fn a_book_names_its_author_first() {
        let mut meta = Meta::new("It".into(), Stamp(0));
        assert_eq!(
            facts(&meta, None).len(),
            1,
            "nothing else is known"
        );
        meta.author = Some("Friedrich Nietzsche".into());
        let author = [("Author", "Friedrich Nietzsche".to_owned())];
        assert_eq!(facts(&meta, None)[0], author);
        assert_eq!(facts(&meta, None).len(), 2);
        assert!(
            summary(&meta, (900, 0)).starts_with("Friedrich Nietzsche, Note")
        );
    }

    #[test]
    fn all_that_is_known_of_a_work_is_told_in_lines_that_fit() {
        let known = Work {
            source: "https://arxiv.org/pdf/1706.03762".into(),
            authors: vec!["Ashish Vaswani".into(); 30],
            tags: vec!["Attention".into(), "Translation".into()],
            about: "A network of attention alone. ".repeat(60),
            id: "arXiv 1706.03762".into(),
            publisher: "NeurIPS".into(),
            language: "English".into(),
            date: "2017-06-12".into(),
            edition: String::new(),
        };
        let mut meta = Meta::new("Attention".into(), Stamp(0));
        meta.work = known;
        let told = facts(&meta, None);
        let lines: Vec<usize> = told.iter().map(Vec::len).collect();
        assert_eq!(
            lines,
            [2 + 1 + 1 + 1 + 1, ABOUT + 1, 4],
            "{told:?}"
        );
        assert!(
            told[0][1].1.ends_with('…'),
            "as many authors as fit"
        );
        let said = |(name, said): &Line| format!("{name}: {said}");
        let rest: Vec<String> = told[0][2..]
            .iter()
            .map(said)
            .collect();
        assert_eq!(
            rest,
            [
                "Published: 12 Jun 2017, NeurIPS",
                "Language: English",
                "Identifier: arXiv 1706.03762",
                "Link: arxiv.org/pdf/1706.03762",
            ]
        );
        assert_eq!(
            said(&told[1][ABOUT]),
            "Tags: Attention, Translation"
        );
        assert!(
            told.iter()
                .flatten()
                .all(|(_, line)| {
                    widget::measure(line, SMALL) <= WIDTH - 2 * SIDE - NAMES
                })
        );
        assert_eq!(
            summary(&meta, (900, 0)),
            "Ashish Vaswani et al., Note, 12 Jun 2017"
        );
        let written = ["1895", "2017-06", "2017-13-01", "c. 380 BC", ""];
        assert_eq!(
            written.map(spelled),
            ["1895", "Jun 2017", "2017-13-01", "c. 380 BC", ""]
        );
    }

    #[test]
    fn under_a_title_are_authors_and_when_it_appeared_never_when_added() {
        let added = Stamp(1_700_000_000_000);
        let of = |root, authors: &[&str], date: &str| Meta {
            work: Work {
                authors: authors
                    .iter()
                    .map(|name| (*name).into())
                    .collect(),
                date: date.into(),
                ..Work::default()
            },
            root,
            ..Meta::new("It".into(), added)
        };
        let under = |meta: &Meta| credits(meta, 314).join(" / ");
        let paper = ["Ashish Vaswani", "Noam Shazeer", "Niki Parmar"];
        let paper = of(Root::Pdf, &paper, "2017-06-12");
        assert_eq!(
            under(&paper),
            "Ashish Vaswani et al. / 12 Jun 2017"
        );
        let book = of(Root::Epub, &["Friedrich Nietzsche"], "1895");
        assert_eq!(under(&book), "Friedrich Nietzsche / 1895");
        let two = of(Root::Pdf, &["Ann Lee", "Bo Chen"], "2020-03");
        assert_eq!(under(&two), "Ann Lee and Bo Chen / Mar 2020");
        let long = [
            "Bartholomew Featherstone",
            "Wilhelmina Vandenberg",
        ];
        let long = of(Root::Pdf, &long, "");
        assert_eq!(under(&long), "Bartholomew Featherstone et al.");
        assert_eq!(
            under(&of(Root::Pdf, &[], "")),
            "",
            "nothing known"
        );
        let note = of(Root::Canvas, &[], "");
        assert_eq!(under(&note), day(added), "a note, when created");
        assert_eq!(under(&of(Root::Session, &[], "")), day(added));
        assert_eq!(
            summary(&book, (330, 0)),
            "Friedrich Nietzsche, 1895"
        );
        assert_eq!(summary(&book, (100, 100)), "", "no room");
        let paper = Meta {
            work: Work {
                date: "2022-11-02".into(),
                ..book.work.clone()
            },
            ..book.clone()
        };
        let said =
            [(440, 0), (330, 0), (100, 330)].map(|room| summary(&paper, room));
        assert_eq!(
            said,
            [
                "Friedrich Nietzsche, 2 Nov 2022",
                "Friedrich Nietzsche, 2022",
                "Friedrich Nietzsche, 2022"
            ],
            "the year at least, though the title gives way"
        );
        let away = Meta {
            home: Home::Server,
            ..book
        };
        assert_eq!(
            summary(&away, (900, 0)),
            "Friedrich Nietzsche, EPUB, 1895, On server"
        );
        let answered = Meta {
            news: true,
            count: Some(4),
            ..of(Root::Session, &[], "")
        };
        let when = day(added);
        assert_eq!(
            summary(&answered, (900, 0)),
            format!("New answer, AIS, 4 turns, {when}")
        );
    }

    #[test]
    fn a_session_counts_its_turns_as_a_pdf_its_pages() {
        let of = |root, count| {
            kind(&Meta {
                root,
                count,
                ..Meta::new("It".into(), Stamp(0))
            })
        };
        assert_eq!(of(Root::Pdf, Some(15)), "PDF, 15 pages");
        assert_eq!(of(Root::Session, Some(4)), "AIS, 4 turns");
        assert_eq!(of(Root::Session, Some(1)), "AIS, 1 turn");
        assert_eq!(of(Root::Session, None), "AIS");
        assert_eq!(of(Root::Canvas, None), "Note");
        assert_eq!(
            of(Root::Epub, Some(114_280)),
            "EPUB, 114,280 words"
        );
        assert_eq!(of(Root::Epub, Some(999)), "EPUB, 999 words");
    }

    #[test]
    fn taps_close_the_card_or_land_on_it() {
        let mut scene: Scene<Id> = Scene::new();
        let opened = Opened::new(Thing::Space(7));
        view(&mut scene, (1620, 2160), (&about(), &opened));
        let hit = |x, y| scene.hit(Point::new(x, y));
        assert_eq!(hit(100, 100), Some(Id::Outside));
        assert_eq!(hit(810, 1080), Some(Id::Card), "in the middle");
        let close = scene.find(Id::Close).unwrap();
        assert!((900..1080).contains(&close.y));
    }

    #[test]
    fn a_title_typed_over_stays_where_it_is_and_within_the_margins() {
        let seen = |keys: Option<&[Key]>| {
            let mut opened = Opened::new(Thing::Space(7));
            if let Some(keys) = keys {
                opened
                    .naming
                    .begin("Note, 20 Dec 2026");
                keys.iter().for_each(|key| {
                    opened.naming.press(*key);
                });
            }
            let mut scene: Scene<Id> = Scene::new();
            view(&mut scene, (1620, 2160), (&about(), &opened));
            let bounds = |node: &Node<Id>| node.area.bounds().unwrap();
            let nodes = scene.nodes().iter();
            let title = nodes.filter(|node| node.id == Id::Title);
            let card = scene
                .nodes()
                .iter()
                .find(|node| matches!(node.look, Look::Ring { .. }));
            let (left, top, right, _) = bounds(card.unwrap());
            let words = title
                .clone()
                .find(|node| matches!(node.look, Look::Label { .. }))
                .map(bounds)
                .map(|(x, y, ..)| (x - left, y - top));
            title
                .map(bounds)
                .for_each(|(from, _, to, _)| {
                    assert!(from >= left + SIDE - 4 && to <= right - SIDE);
                });
            words.unwrap()
        };
        let still = seen(None);
        assert_eq!(still.0, SIDE + 20);
        assert_eq!(seen(Some(&[])), still, "chosen whole");
        assert_eq!(seen(Some(&[Key::Char('N')])), still, "typed");
    }

    #[test]
    fn a_card_typed_in_stays_clear_of_the_keyboard() {
        let mut opened = Opened::new(Thing::Space(7));
        opened.naming.begin("Note");
        let mut scene: Scene<Id> = Scene::new();
        view(&mut scene, (1620, 2160), (&about(), &opened));
        assert!(
            scene.find(Id::Title).is_some(),
            "a tap there does nothing"
        );
        let close = scene.find(Id::Close).unwrap();
        let keyboard = opened
            .naming
            .typing
            .bottom((1620, 2160), 2160);
        assert!(
            close.y < keyboard / 2,
            "in the middle of the rest"
        );
        assert!(
            scene
                .find(Id::Key(Key::Action))
                .is_some()
        );
    }
}
