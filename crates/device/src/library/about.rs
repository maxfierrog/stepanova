//! # About Module
//!
//! The About card: a floating card over the library that hangs from the one
//! selected document's thumbnail, below it or above it when there is no
//! room, centred on it but not aligned to the grid. It shows the title, a
//! close button, and read-only facts. A thin white margin stops the
//! thumbnails beneath short of its border; there are no shadows. Closing it,
//! or tapping outside, returns to multiselect. The title is chosen whole
//! once tapped, so that the first key replaces it, as a note named by its
//! date needs; tapped again, it is added to. It is kept however the typing
//! ends, unless nothing is left of it.

use std::hash::Hash;

use stepanova_core::hash::DocID;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::keyboard::Key;
use stepanova_ui::keyboard::Typed;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::FILL_INVERSE;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_INVERSE;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::TITLE;
use stepanova_ui::widget;
use stepanova_ui::widget::wrap;

use crate::os::clock::day;
use crate::os::clock::spelled;

/* CONSTANTS */

const MARGIN: i32 = 60;
const WIDTH: i32 = 1060;
const HANG: i32 = 24;
/// How far apart lines are, and how much further those of another matter.
const LINE: i32 = 39;
const GAP: i32 = 20;
/// How many lines what a work is about takes at most.
const ABOUT: usize = 7;
/// How large the pencil after the title is.
const PENCIL: i32 = 36;

/* ENUMERATIONS */

/// The widgets of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A key of the keyboard.
    Key(Key),
    /// Everything outside the card.
    Outside,
    /// The title and its pencil.
    Title,
    Close,
    /// The card itself.
    Card,
}

/* API STRUCTURES */

/// The card while it is open: the document it is of, what is typed over the
/// document's title, if anything is, what that was as typing began, and
/// whether the next key replaces it.
pub(crate) struct Opened {
    naming: Option<String>,
    typing: Typing,
    before: String,
    whole: bool,
    doc: DocID,
}

/// What the card says about a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct About {
    /// Lines of facts, each a few joined by middle dots, by what they tell
    /// of.
    pub(crate) facts: Vec<Vec<String>>,
    pub(crate) title: String,
}

/* IMPLEMENTATIONS */

impl Opened {
    /// The card of `doc`, just opened.
    pub(crate) fn new(doc: DocID) -> Self {
        Self {
            typing: Typing::default(),
            before: String::new(),
            naming: None,
            whole: false,
            doc,
        }
    }

    /// The document it is of.
    pub(crate) fn doc(&self) -> DocID {
        self.doc
    }

    /// Starts typing over `title`, or adding to it if that has begun.
    pub(crate) fn begin(&mut self, title: &str) {
        self.whole = self.naming.is_none();
        if self.whole {
            self.naming = Some(title.to_owned());
            title.clone_into(&mut self.before);
            self.typing.open(false);
        }
    }

    /// Applies `key` to the title. Returns whether it is still being typed.
    pub(crate) fn press(&mut self, key: Key) -> bool {
        let Some(title) = &mut self.naming else {
            return false;
        };
        if self.whole && matches!(key, Key::Char(_) | Key::Space | Key::Back) {
            self.whole = false;
            title.clear();
        }
        self.typing.press(key, title) != Typed::Done
    }

    /// Ends the typing, if any: the title typed, unless it is blank, or as
    /// it was when typing began.
    pub(crate) fn named(&mut self) -> Option<String> {
        self.typing.rest();
        let title = self.naming.take()?;
        let title = title.trim();
        (!title.is_empty() && title != self.before).then(|| title.to_owned())
    }
}

/// Adds the card `open` for `about`, hanging from the thumbnail at `thumb`,
/// on a `size` screen, and the keyboard while the title is typed.
pub(crate) fn view(
    scene: &mut Scene<Id>,
    size: (i32, i32),
    thumb: Area,
    (about, open): (&About, &Opened),
) {
    let id = Id::Card;
    let room = (size.0, open.typing.bottom(size, size.1));
    let card = place(room, thumb, tall(&about.facts));
    let (x, y, _, _) = card.bounds().unwrap_or_default();
    widget::modal(scene, size, (Id::Outside, id), card);
    title(scene, (x, y), (&about.title, open));
    let close = (x + WIDTH - 24 - widget::CLOSE, y + 28);
    widget::close(scene, Id::Close, close);
    let rule = Area::sized(x + 40, y + 116, WIDTH - 64, 2);
    widget::divider(scene, id, rule);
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
            let look = Look::label(line, SMALL, TEXT_SECONDARY, Align::Start);
            scene.push(id, Area::sized(x + 40, top, WIDTH - 64, 31), look);
        });
    let key = |key| Id::Key(key);
    open.typing
        .view(scene, size, "Done", key);
}

/* Utilities for view */

/// The title of the card `open` at (`x`, `y`) with a pencil after it, or,
/// while it is typed, what is typed, in a box: white on black while the next
/// key replaces it.
fn title(
    scene: &mut Scene<Id>,
    (x, y): (i32, i32),
    (title, open): (&str, &Opened),
) {
    let id = Id::Title;
    let field = Area::sized(x + 16, y + 16, WIDTH - 128, 84);
    let wide = widget::measure(title, TITLE).min(WIDTH - 200);
    let words = Area::sized(x + 40, y + 30, wide, 53);
    scene.target(id, field);
    let color = match &open.naming {
        Some(typed) if !open.whole => {
            let line = Area::sized(x + 40, y + 30, WIDTH - 176, 53);
            widget::boxed(scene, id, field, LINE_STRONG);
            widget::line(scene, id, line, (typed, "Title"), TITLE, true);
            return;
        },
        Some(_) => {
            let chosen = Look::fill(FILL_INVERSE, 0.0);
            widget::boxed(scene, id, field, LINE_STRONG);
            scene.push(id, words.grow(4), chosen);
            TEXT_INVERSE
        },
        None => {
            let at = (x + 56 + wide, y + 39);
            let pencil = Look::Icon {
                color: ICON_DEFAULT,
                icon: Icon::Pen,
            };
            scene.push(
                id,
                Area::sized(at.0, at.1, PENCIL, PENCIL),
                pencil,
            );
            TEXT_PRIMARY
        },
    };
    let look = Look::label(title, TITLE, color, Align::Start);
    scene.push(id, words, look);
}

/// How tall the lines of `facts` are, all told.
fn tall(facts: &[Vec<String>]) -> i32 {
    let gaps = facts.len().saturating_sub(1) as i32;
    let lines: usize = facts.iter().map(Vec::len).sum();
    LINE * lines as i32 + GAP * gaps
}

/// The card's area, for facts `tall` pixels tall: below the thumbnail, or
/// above it when there is no room, centred on it within the screen's
/// margins, and never off its top.
fn place(size: (i32, i32), thumb: Area, tall: i32) -> Area {
    let height = 182 + tall;
    let (x0, y0, x1, y1) = thumb.bounds().unwrap_or_default();
    let centre = (x0 + x1 + 1) / 2;
    let x = (centre - WIDTH / 2).clamp(MARGIN, size.0 - MARGIN - WIDTH);
    let below = y1 + 1 + HANG;
    let y = match below + height + HANG <= size.1 {
        true => below,
        false => (y0 - HANG - height).max(HANG),
    };
    Area::sized(x, y, WIDTH, height)
}

/// What the card says of a document, as far as it is known: who wrote it,
/// when it appeared and what it goes by; what it is about; and its kind and
/// size, and its dates.
pub(crate) fn facts(meta: &Meta) -> Vec<Vec<String>> {
    let work = &meta.work;
    let by = match &meta.by()[..] {
        [] => String::new(),
        by => format!("By {}", by.join(", ")),
    };
    let appeared = joined([
        spelled(&work.date),
        work.publisher.clone(),
        work.language.clone(),
    ]);
    let known = vec![
        (by, 2),
        (appeared, 2),
        (work.edition.clone(), 2),
        (joined([work.id.clone(), bare(&work.source)]), 1),
    ];
    let about = vec![
        (work.about.clone(), ABOUT),
        (work.tags.join(", "), 2),
    ];
    let file = format!("{} · {}", kind(meta), home(meta));
    [known, about, vec![(file, 1), (dates(meta), 1)]]
        .into_iter()
        .map(|facts| {
            let lines = |(said, most): (String, usize)| {
                wrap(&said, SMALL, WIDTH - 80, most)
            };
            facts.into_iter().flat_map(lines)
        })
        .map(Iterator::collect)
        .filter(|facts: &Vec<String>| !facts.is_empty())
        .collect()
}

/// What there is of `parts`, parted by middle dots.
fn joined<const N: usize>(parts: [String; N]) -> String {
    let some: Vec<String> = parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    some.join(" · ")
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
        Home::Device => "On device",
        Home::Server => "On server",
    }
}

/// When a document was made and last opened.
pub(crate) fn dates(meta: &Meta) -> String {
    format!(
        "{} {} · Opened {}",
        made(meta),
        day(meta.created),
        day(meta.opened)
    )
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
    format!("{} · Opened {}", kind(meta), day(meta.opened))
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
        Some(1) => format!("{name} · 1 {part}"),
        Some(n) => format!("{name} · {} {part}s", grouped(n)),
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

    fn about() -> About {
        About {
            facts: vec![vec!["Note · On device".into(), "Created".into()]],
            title: "Note, 20 Dec 2026".into(),
        }
    }

    #[test]
    fn the_card_hangs_below_its_thumbnail_and_above_near_the_bottom() {
        let thumb = Area::sized(445, 149, 345, 617);
        let card = place((1620, 2160), thumb, 78);
        assert_eq!(card.bounds().map(|b| b.1), Some(790));
        let low = Area::sized(445, 1529, 345, 617);
        let card = place((1620, 2160), low, 78);
        assert!(
            card.bounds()
                .is_some_and(|b| b.3 <= 1529)
        );
    }

    #[test]
    fn a_book_names_its_author_first() {
        let mut meta = Meta::new("It".into(), Stamp(0));
        assert_eq!(facts(&meta).len(), 1, "nothing else is known");
        meta.author = Some("Friedrich Nietzsche".into());
        assert_eq!(facts(&meta)[0], ["By Friedrich Nietzsche"]);
        assert_eq!(facts(&meta).len(), 2);
        assert!(
            summary(&meta, (900, 0)).starts_with("Friedrich Nietzsche · Note")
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
        let told = facts(&meta);
        let lines: Vec<usize> = told.iter().map(Vec::len).collect();
        assert_eq!(lines, [2 + 1 + 1, ABOUT + 1, 2], "{told:?}");
        assert!(
            told[0][1].ends_with('…'),
            "as many authors as fit"
        );
        assert_eq!(
            told[0][2..],
            [
                "12 Jun 2017 · NeurIPS · English",
                "arXiv 1706.03762 · arxiv.org/pdf/1706.03762",
            ]
        );
        assert_eq!(told[1][ABOUT], "Attention, Translation");
        assert!(
            told.iter()
                .flatten()
                .all(|line| widget::measure(line, SMALL) < WIDTH - 64)
        );
        assert_eq!(
            summary(&meta, (900, 0)),
            "Ashish Vaswani et al. · Note · 12 Jun 2017"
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
            "Friedrich Nietzsche · 1895"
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
                "Friedrich Nietzsche · 2 Nov 2022",
                "Friedrich Nietzsche · 2022",
                "Friedrich Nietzsche · 2022"
            ],
            "the year at least, though the title gives way"
        );
        let away = Meta {
            home: Home::Server,
            ..book
        };
        assert_eq!(
            summary(&away, (900, 0)),
            "Friedrich Nietzsche · EPUB · 1895 · On server"
        );
        let answered = Meta {
            news: true,
            count: Some(4),
            ..of(Root::Session, &[], "")
        };
        let when = day(added);
        assert_eq!(
            summary(&answered, (900, 0)),
            format!("New answer · AIS · 4 turns · {when}")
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
        assert_eq!(of(Root::Pdf, Some(15)), "PDF · 15 pages");
        assert_eq!(of(Root::Session, Some(4)), "AIS · 4 turns");
        assert_eq!(of(Root::Session, Some(1)), "AIS · 1 turn");
        assert_eq!(of(Root::Session, None), "AIS");
        assert_eq!(of(Root::Canvas, None), "Note");
        assert_eq!(
            of(Root::Epub, Some(114_280)),
            "EPUB · 114,280 words"
        );
        assert_eq!(of(Root::Epub, Some(999)), "EPUB · 999 words");
    }

    #[test]
    fn taps_close_the_card_or_land_on_it() {
        let mut scene: Scene<Id> = Scene::new();
        let thumb = Area::sized(445, 149, 345, 617);
        let opened = Opened::new(DocID::new([7; 16]));
        view(
            &mut scene,
            (1620, 2160),
            thumb,
            (&about(), &opened),
        );
        let hit = |x, y| scene.hit(Point::new(x, y));
        assert_eq!(hit(100, 100), Some(Id::Outside));
        assert_eq!(hit(600, 900), Some(Id::Card));
        let (x, y, _, _) = place((1620, 2160), thumb, 78)
            .bounds()
            .unwrap();
        assert_eq!(hit(x + WIDTH - 52, y + 56), Some(Id::Close));
    }

    #[test]
    fn a_card_typed_in_stays_clear_of_the_keyboard() {
        let mut opened = Opened::new(DocID::new([7; 16]));
        let thumb = Area::sized(445, 1229, 345, 617);
        opened.begin("Note");
        let mut scene: Scene<Id> = Scene::new();
        view(
            &mut scene,
            (1620, 2160),
            thumb,
            (&about(), &opened),
        );
        assert!(
            scene.find(Id::Title).is_some(),
            "a tap there does nothing"
        );
        let close = scene.find(Id::Close).unwrap();
        assert!(close.y < 1229, "the card is above its thumbnail");
        assert!(
            scene
                .find(Id::Key(Key::Action))
                .is_some()
        );
    }
}
