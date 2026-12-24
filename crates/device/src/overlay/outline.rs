//! # Outline Module
//!
//! The outline overlay: a card centred over the document, opened from the
//! reading panel, listing the PDF's outline with each entry's page. Top-level
//! entries are full rows, and the section being read is marked by a bar and
//! set in medium; nested entries are indented under a dash, in grey. Tapping
//! an entry goes to its page; a drag scrolls the entries by whole rows; the
//! close button or a tap outside closes the card. A thin white margin stops
//! the page beneath short of its border.

use std::hash::Hash;

use stepanova_core::path::Heading;
use stepanova_core::path::under;
use stepanova_ui::geom::Area;
use stepanova_ui::list;
use stepanova_ui::list::Scroll;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::FILL_INVERSE;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;

/* CONSTANTS */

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

/// Adds the overlay for `entries` of the document `title`, read at place
/// `at`, on a `size` screen, `leaf` saying which page a place is on: as many
/// entries as fit, from where `scroll` has it.
pub(crate) fn view(
    scene: &mut Scene<Id>,
    size: (i32, i32),
    title: &str,
    (entries, at, scroll): (&[Heading], u32, Scroll),
    leaf: impl Fn(u32) -> usize,
) {
    let room = room(size);
    let current = under(entries, at);
    let from = scroll.first(full(entries, room));
    let shown: Vec<(usize, &Heading, i32)> = entries
        .iter()
        .enumerate()
        .skip(from)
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
    let card_id = Id::Card;
    widget::modal(scene, size, (Id::Outside, card_id), card);
    let right = x + WIDTH - 30;
    let ids = (card_id, Id::Close);
    widget::header(
        scene,
        ids,
        (x + 58, y + 42),
        right,
        ("Outline", title),
    );
    shown
        .into_iter()
        .for_each(|(n, entry, top)| {
            let page = entry.at.map(&leaf);
            let at = (x, y + HEADER + top);
            row(scene, n, (entry, page), at, current == Some(n));
        });
}

/// Where the card opens, for `entries` read at place `at` on a `size`
/// screen: at the first, or at the section being read if it would not fit
/// otherwise.
pub(crate) fn opened(
    (entries, at): (&[Heading], u32),
    size: (i32, i32),
) -> Scroll {
    Scroll::past(start(entries, under(entries, at), room(size)))
}

/// Scrolls the card, at `scroll`, of `entries` on a `size` screen after a
/// drag of `dy` pixels down.
pub(crate) fn drag(
    scroll: &mut Scroll,
    entries: &[Heading],
    (dy, size): (i32, (i32, i32)),
) {
    scroll.drag((dy, ROW), full(entries, room(size)));
}

/* Utilities for view */

/// The height the entries have on a `size` screen.
fn room(size: (i32, i32)) -> i32 {
    size.1 - 2 * MARGIN - HEADER - FOOT
}

/// The latest first entry that keeps a card of `room` full to the end.
fn full(entries: &[Heading], room: i32) -> usize {
    let heights: Vec<i32> = entries
        .iter()
        .map(height)
        .collect();
    list::last(&heights, room)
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
    centred.min(full(entries, room))
}

fn height(entry: &Heading) -> i32 {
    match entry.depth {
        0 => ROW,
        _ => NESTED,
    }
}

fn row(
    scene: &mut Scene<Id>,
    n: usize,
    (entry, page): (&Heading, Option<usize>),
    at: (i32, i32),
    on: bool,
) {
    let (x, y) = at;
    let id = Id::Entry(n);
    let height = height(entry);
    let middle = y + height / 2;
    let fill = |color| Look::fill(color, 0.0);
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
    widget::text(scene, id, title, &entry.title, kind, color);
    if let Some(page) = page {
        let look = Look::label(
            &(page + 1).to_string(),
            number,
            TEXT_SECONDARY,
            Align::End,
        );
        scene.push(
            id,
            Area::sized(right - 100, middle - 18, 100, 36),
            look,
        );
        scene.target(id, Area::sized(x, y, WIDTH, height));
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_ui::geom::Point;

    const SIZE: (i32, i32) = (1620, 2160);

    /// Sixty chapters of ten pages, `depth` deep.
    fn chapters(depth: u8) -> Vec<Heading> {
        (0..60)
            .map(|n| Heading {
                title: format!("Chapter {n}"),
                at: Some(n * 10),
                depth,
            })
            .collect()
    }

    /// The card of `entries` on a Paper Pro, page `page` being read.
    fn drawn(entries: &[Heading], page: u32) -> Scene<Id> {
        let mut scene = Scene::new();
        let scroll = opened((entries, page), SIZE);
        let shown = (entries, page, scroll);
        view(&mut scene, SIZE, "Book", shown, |at| at as usize);
        scene
    }

    fn shown(scene: &Scene<Id>, entry: usize) -> bool {
        scene
            .find(Id::Entry(entry))
            .is_some()
    }

    /// The first entry shown once `first` was, after a drag of `dy` down.
    fn dragged(first: usize, dy: i32) -> usize {
        let entries = chapters(0);
        let mut scroll = Scroll::past(first);
        drag(&mut scroll, &entries, (dy, SIZE));
        scroll.first(full(&entries, room(SIZE)))
    }

    #[test]
    fn a_drag_scrolls_the_outline_by_rows_within_its_ends() {
        let shown = room(SIZE) / ROW;
        assert_eq!(
            dragged(0, -10 * ROW),
            10,
            "up the list from the top"
        );
        assert_eq!(dragged(10, 5 * ROW), 5);
        assert_eq!(dragged(2, 5 * ROW), 0, "never before the first");
        let last = (60 - shown) as usize;
        assert_eq!(dragged(30, -100 * ROW), last, "never past full");
    }

    #[test]
    fn a_drag_shorter_than_a_row_scrolls_one_as_other_lists_do() {
        assert_eq!(
            dragged(10, -ROW * 3 / 4),
            11,
            "less than a row up the list"
        );
        assert_eq!(
            dragged(10, ROW * 3 / 4),
            9,
            "less than a row down it"
        );
        assert_eq!(dragged(10, -ROW * 2), 12, "the rows it covers");
    }

    #[test]
    fn a_list_scrolled_sideways_scrolls_back_at_once_upright() {
        let (entries, wide) = (chapters(0), (SIZE.1, SIZE.0));
        let mut scroll = Scroll::default();
        drag(&mut scroll, &entries, (-100 * ROW, wide));
        let shown = |scroll: Scroll| scroll.first(full(&entries, room(SIZE)));
        let end = shown(scroll);
        drag(&mut scroll, &entries, (ROW, SIZE));
        assert_eq!(shown(scroll) + 1, end, "one row back");
    }

    fn entries() -> Vec<Heading> {
        let entry = |title: &str, page, depth| Heading {
            title: title.to_owned(),
            at: Some(page),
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
        assert_eq!(under(&entries(), 3), Some(0));
        assert_eq!(under(&entries(), 160), Some(2));
    }

    #[test]
    fn a_section_past_the_first_screenful_is_shown() {
        let scene = drawn(&chapters(0), 455);
        assert!(shown(&scene, 45) && !shown(&scene, 0));
        let scene = drawn(&chapters(0), 5);
        assert!(shown(&scene, 0));
    }

    #[test]
    fn a_chapter_under_a_single_root_is_shown() {
        let root = Heading {
            title: "A Book".to_owned(),
            at: Some(0),
            depth: 0,
        };
        let entries: Vec<Heading> = std::iter::once(root)
            .chain(chapters(1))
            .collect();
        let scene = drawn(&entries, 455);
        let count = (0..entries.len())
            .filter(|n| shown(&scene, *n))
            .count();
        assert!(
            shown(&scene, 46),
            "chapter 45 is in view ({count} entries shown)"
        );
    }

    #[test]
    fn the_last_chapter_of_a_long_outline_fills_the_card() {
        let scene = drawn(&chapters(0), 595);
        let count = (0..60)
            .filter(|n| shown(&scene, *n))
            .count();
        assert!(count > 10, "only {count} entries shown");
    }

    #[test]
    fn entries_answer_taps_and_outside_closes() {
        let scene = drawn(&entries(), 3);
        let card = HEADER + 2 * ROW + 2 * NESTED + FOOT;
        let top = (2160 - card) / 2 + HEADER;
        let hit = |y| scene.hit(Point::new(400, y));
        assert_eq!(hit(top + 40), Some(Id::Entry(0)));
        assert_eq!(hit(top + ROW + 30), Some(Id::Entry(1)));
        assert_eq!(hit(top + ROW + NESTED + 40), Some(Id::Entry(2)));
        assert_eq!(scene.hit(Point::new(100, 100)), Some(Id::Outside));
    }
}
