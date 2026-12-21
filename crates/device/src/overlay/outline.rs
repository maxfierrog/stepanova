//! # Outline Module
//!
//! The outline overlay: a card centred over the document, opened from the
//! reading panel, listing the PDF's outline with each entry's page. Top-level
//! entries are full rows, and the section being read is marked by a bar and
//! set in medium; nested entries are indented under a dash, in grey. Tapping
//! an entry goes to its page; the close button or a tap outside closes the
//! card. A thin white margin stops the page beneath short of its border.

use std::hash::Hash;

use crate::reader::outline::Heading;
use crate::ui::geom::Area;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::SMALL;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::token::Type;
use crate::ui::widget;

/* CONSTANTS */

const KNOCKOUT: i32 = 14;
const HEADER: i32 = 160;
const MARGIN: i32 = 120;
const WIDTH: i32 = 1100;
const NESTED: i32 = 64;
const FOOT: i32 = 40;
const ROW: i32 = 80;

/* ENUMERATIONS */

/// The widgets of the overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The entry at this place in the outline.
    Entry(usize),
    /// Everything outside the card.
    Outside,
    Close,
    /// The card itself.
    Card,
}

/* IMPLEMENTATIONS */

/// Adds the overlay for `entries` of the document `title`, read at page
/// `page`, on a `size` screen. As many entries as fit are shown, from the
/// first, or from the section being read if it would not fit otherwise.
pub(crate) fn view<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    title: &str,
    entries: &[Heading],
    page: usize,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let screen = Area::sized(0, 0, size.0, size.1);
    scene.hole(screen);
    scene.target(Id::Outside.into(), screen);
    let room = size.1 - 2 * MARGIN - HEADER - FOOT;
    let current = section(entries, page);
    let shown: Vec<(usize, &Heading, i32)> = entries
        .iter()
        .enumerate()
        .skip(start(entries, current, room))
        .scan(0, |top, (n, entry)| {
            let at = *top;
            *top += height(entry);
            (*top <= room).then_some((n, entry, at))
        })
        .collect();
    let rows: i32 = shown
        .iter()
        .map(|(_, e, _)| height(e))
        .sum();
    let card_height = HEADER + rows + FOOT;
    let x = (size.0 - WIDTH) / 2;
    let y = (size.1 - card_height) / 2;
    let card = Area::sized(x, y, WIDTH, card_height);
    frame(scene, card);
    header(scene, (x, y), title);
    shown
        .into_iter()
        .for_each(|(n, entry, top)| {
            let at = (x, y + HEADER + top);
            row(scene, n, entry, at, current == Some(n));
        });
}

/* Utilities for view */

/// The top-level entry of the section that page `page` is in.
fn section(entries: &[Heading], page: usize) -> Option<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.page.is_some_and(|p| p <= page))
        .map(|(n, _)| n)
        .next_back()
}

/// The first entry to show: as early as keeps the entry being read in the
/// top half of `room`, and no later than keeps the card full to the end.
fn start(entries: &[Heading], current: Option<usize>, room: i32) -> usize {
    let span = |from: usize, to: usize| -> i32 {
        entries[from..to]
            .iter()
            .map(height)
            .sum()
    };
    let Some(current) = current else {
        return 0;
    };
    let centred = (0..=current)
        .find(|s| span(*s, current + 1) <= room / 2)
        .unwrap_or(current);
    let full = (0..entries.len())
        .find(|s| span(*s, entries.len()) <= room)
        .unwrap_or(0);
    centred.min(full)
}

fn height(entry: &Heading) -> i32 {
    match entry.depth {
        0 => ROW,
        _ => NESTED,
    }
}

fn frame<I>(scene: &mut Scene<I>, card: Area)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = Id::Card.into();
    let knockout = Look::Fill {
        radius: RADIUS_L + KNOCKOUT as f32,
        color: PAPER,
    };
    scene.push(id, card.grow(KNOCKOUT), knockout);
    let ring = Look::Ring {
        width: STROKE_DEFAULT,
        color: LINE_STRONG,
        radius: RADIUS_L,
    };
    scene.push(id, card, ring);
    scene.target(id, card);
}

fn header<I>(scene: &mut Scene<I>, at: (i32, i32), title: &str)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let (x, y) = at;
    let id = Id::Card.into();
    let heading = Area::sized(x + 58, y + 42, WIDTH - 200, 53);
    text(scene, id, heading, "Outline", TITLE, TEXT_PRIMARY);
    let name = Area::sized(x + 58, y + 103, WIDTH - 200, 31);
    text(scene, id, name, title, SMALL, TEXT_SECONDARY);
    let close = (x + WIDTH - 2 - 28 - widget::CLOSE, y + 42);
    widget::close(scene, Id::Close.into(), close);
}

fn row<I>(
    scene: &mut Scene<I>,
    n: usize,
    entry: &Heading,
    at: (i32, i32),
    on: bool,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let (x, y) = at;
    let id = Id::Entry(n).into();
    let height = height(entry);
    let middle = y + height / 2;
    let fill = |color| Look::Fill { radius: 0.0, color };
    if on {
        let bar = Area::sized(x + 2, middle - 20, 5, 40);
        scene.push(id, bar, fill(FILL_INVERSE));
    }
    let (left, kind, color, number) = match (entry.depth, on) {
        (0, true) => (58, BODY_STRONG, TEXT_PRIMARY, BODY),
        (0, false) => (58, BODY, TEXT_PRIMARY, BODY),
        _ => (142, BODY, TEXT_SECONDARY, SMALL),
    };
    if entry.depth > 0 {
        let dash = Area::sized(x + 102, middle - 1, 22, 3);
        scene.push(id, dash, fill(FILL_INVERSE));
    }
    let right = x + WIDTH - 58;
    let title = Area::sized(x + left, middle - 18, right - x - left - 100, 36);
    text(scene, id, title, &entry.title, kind, color);
    if let Some(page) = entry.page {
        let look = Look::Label {
            text: (page + 1).to_string(),
            color: TEXT_SECONDARY,
            align: Align::End,
            kind: number,
        };
        scene.push(
            id,
            Area::sized(right - 100, middle - 18, 100, 36),
            look,
        );
        scene.target(id, Area::sized(x, y, WIDTH, height));
    }
}

fn text<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    text: &str,
    kind: Type,
    color: u8,
) where
    I: Copy + Eq + Hash,
{
    let look = Look::Label {
        text: text.to_owned(),
        align: Align::Start,
        color,
        kind,
    };
    scene.push(id, area, look);
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::ui::geom::Point;

    fn entries() -> Vec<Heading> {
        let entry = |title: &str, page, depth| Heading {
            title: title.to_owned(),
            page: Some(page),
            depth,
        };
        vec![
            entry("1  Probability", 0, 0),
            entry("Borel", 6, 1),
            entry("2  Measure", 157, 0),
            entry("Outer measure", 162, 1),
        ]
    }

    #[test]
    fn the_section_being_read_is_the_last_one_begun() {
        assert_eq!(section(&entries(), 3), Some(0));
        assert_eq!(section(&entries(), 160), Some(2));
    }

    #[test]
    fn a_section_past_the_first_screenful_is_shown() {
        let chapters: Vec<Heading> = (0..60)
            .map(|n| Heading {
                title: format!("Chapter {n}"),
                page: Some(n * 10),
                depth: 0,
            })
            .collect();
        let mut scene: Scene<Id> = Scene::new();
        view(&mut scene, (1620, 2160), "Long", &chapters, 455);
        let shown = |n| {
            scene
                .nodes()
                .iter()
                .any(|node| node.id == Id::Entry(n))
        };
        assert!(shown(45) && !shown(0));
        let mut scene: Scene<Id> = Scene::new();
        view(&mut scene, (1620, 2160), "Long", &chapters, 5);
        assert!(
            scene
                .nodes()
                .iter()
                .any(|node| node.id == Id::Entry(0))
        );
    }

    #[test]
    fn a_chapter_under_a_single_root_is_shown() {
        let root = Heading {
            title: "A Book".to_owned(),
            page: Some(0),
            depth: 0,
        };
        let chapters = (0..60).map(|n| Heading {
            title: format!("Chapter {n}"),
            page: Some(n * 10),
            depth: 1,
        });
        let entries: Vec<Heading> = std::iter::once(root)
            .chain(chapters)
            .collect();
        let mut scene: Scene<Id> = Scene::new();
        view(&mut scene, (1620, 2160), "Book", &entries, 455);
        let shown = |n| {
            scene
                .nodes()
                .iter()
                .any(|node| node.id == Id::Entry(n))
        };
        let count = (0..entries.len())
            .filter(|n| shown(*n))
            .count();
        assert!(
            shown(46),
            "chapter 45 is in view ({count} entries shown)"
        );
    }

    #[test]
    fn the_last_chapter_of_a_long_outline_fills_the_card() {
        let chapters: Vec<Heading> = (0..60)
            .map(|n| Heading {
                title: format!("Chapter {n}"),
                page: Some(n * 10),
                depth: 0,
            })
            .collect();
        let mut scene: Scene<Id> = Scene::new();
        view(&mut scene, (1620, 2160), "Long", &chapters, 595);
        let count = (0..60)
            .filter(|n| {
                scene
                    .nodes()
                    .iter()
                    .any(|node| node.id == Id::Entry(*n))
            })
            .count();
        assert!(count > 10, "only {count} entries shown");
    }

    #[test]
    fn entries_answer_taps_and_outside_closes() {
        let mut scene: Scene<Id> = Scene::new();
        view(&mut scene, (1620, 2160), "Measure", &entries(), 3);
        let card = HEADER + 2 * ROW + 2 * NESTED + FOOT;
        let top = (2160 - card) / 2 + HEADER;
        let hit = |y| scene.hit(Point::new(400, y));
        assert_eq!(hit(top + 40), Some(Id::Entry(0)));
        assert_eq!(hit(top + ROW + 30), Some(Id::Entry(1)));
        assert_eq!(hit(top + ROW + NESTED + 40), Some(Id::Entry(2)));
        assert_eq!(scene.hit(Point::new(100, 100)), Some(Id::Outside));
    }
}
