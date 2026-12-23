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

use crate::os::clock::day;

use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::keyboard::Key;
use crate::ui::keyboard::Typed;
use crate::ui::keyboard::Typing;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::ICON_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::SMALL;
use crate::ui::token::TEXT_INVERSE;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::widget;

/* CONSTANTS */

const MARGIN: i32 = 60;
const WIDTH: i32 = 1060;
const HANG: i32 = 24;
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
/// document's title, if anything is, and whether the next key replaces it.
pub(crate) struct Opened {
    naming: Option<String>,
    typing: Typing,
    whole: bool,
    doc: DocID,
}

/// What the card says about a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct About {
    /// Lines of facts, each a few joined by middle dots.
    pub(crate) facts: Vec<String>,
    pub(crate) title: String,
}

/* IMPLEMENTATIONS */

impl Opened {
    /// The card of `doc`, just opened.
    pub(crate) fn new(doc: DocID) -> Self {
        Self {
            typing: Typing::default(),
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

    /// Ends the typing, if any: the title typed, unless it is blank.
    pub(crate) fn named(&mut self) -> Option<String> {
        self.typing.rest();
        let title = self.naming.take()?;
        let title = title.trim();
        (!title.is_empty()).then(|| title.to_owned())
    }
}

/// Adds the card `open` for `about`, hanging from the thumbnail at `thumb`,
/// on a `size` screen, and the keyboard while the title is typed.
pub(crate) fn view<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    thumb: Area,
    (about, open): (&About, &Opened),
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = Id::Card.into();
    let room = (size.0, open.typing.bottom(size, size.1));
    let card = place(room, thumb, about.facts.len());
    let (x, y, _, _) = card.bounds().unwrap_or_default();
    widget::modal(scene, size, (Id::Outside.into(), id), card);
    title(scene, (x, y), (&about.title, open));
    let close = (x + WIDTH - 24 - widget::CLOSE, y + 28);
    widget::close(scene, Id::Close.into(), close);
    let rule = Area::sized(x + 40, y + 116, WIDTH - 64, 2);
    widget::divider(scene, id, rule);
    about
        .facts
        .iter()
        .zip((0..).map(|n| y + 150 + 39 * n))
        .for_each(|(line, top)| {
            let look = Look::label(line, SMALL, TEXT_SECONDARY, Align::Start);
            scene.push(id, Area::sized(x + 40, top, WIDTH - 64, 31), look);
        });
    let key = |key| I::from(Id::Key(key));
    open.typing
        .view(scene, size, "Done", key);
}

/* Utilities for view */

/// The title of the card `open` at (`x`, `y`) with a pencil after it, or,
/// while it is typed, what is typed, in a box: white on black while the next
/// key replaces it.
fn title<I>(
    scene: &mut Scene<I>,
    (x, y): (i32, i32),
    (title, open): (&str, &Opened),
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = Id::Title.into();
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

/// The card's area: below the thumbnail, or above it when there is no
/// room, centred on it within the screen's margins, and never off its top.
fn place(size: (i32, i32), thumb: Area, lines: usize) -> Area {
    let height = 182 + 39 * lines as i32;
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

/// What the card says of a document: its kind and size, then its dates.
pub(crate) fn facts(meta: &Meta) -> Vec<String> {
    let kind = format!("{} · {}", kind(meta), home(meta));
    let by = meta
        .author
        .as_ref()
        .map(|author| format!("By {author}"));
    by.into_iter()
        .chain([kind, dates(meta)])
        .collect()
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

/// A document in one line, for a list: its kind and size, and when it
/// was made, or that its content is elsewhere.
pub(crate) fn summary(meta: &Meta) -> String {
    match meta.home {
        Home::Device => {
            let made = made(meta);
            format!("{} · {made} {}", kind(meta), day(meta.created))
        },
        Home::Server | Home::Wanted => {
            format!("{} · {}", kind(meta), home(meta))
        },
    }
}

/// How a document came to be: added, for a file, or created, for a note
/// or a session.
pub(crate) fn made(meta: &Meta) -> &'static str {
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

    use crate::ui::geom::Point;
    use stepanova_core::version::Stamp;

    fn about() -> About {
        About {
            facts: vec!["Note · On device".into(), "Created 20 Dec".into()],
            title: "Note, 20 Dec 2026".into(),
        }
    }

    #[test]
    fn the_card_hangs_below_its_thumbnail_and_above_near_the_bottom() {
        let thumb = Area::sized(445, 149, 345, 617);
        let card = place((1620, 2160), thumb, 2);
        assert_eq!(card.bounds().map(|b| b.1), Some(790));
        let low = Area::sized(445, 1529, 345, 617);
        let card = place((1620, 2160), low, 2);
        assert!(
            card.bounds()
                .is_some_and(|b| b.3 <= 1529)
        );
    }

    #[test]
    fn a_book_names_its_author_first() {
        let mut meta = Meta::new("It".into(), Stamp(0));
        assert_eq!(facts(&meta).len(), 2);
        meta.author = Some("Friedrich Nietzsche".into());
        assert_eq!(facts(&meta)[0], "By Friedrich Nietzsche");
        assert_eq!(facts(&meta).len(), 3);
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
        let (x, y, _, _) = place((1620, 2160), thumb, 2)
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
