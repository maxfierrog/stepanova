//! # Outline Module
//!
//! The outline overlay: a card centred over the document, opened from the
//! reading panel, listing the book's outline with each entry's page.
//! Top-level entries are full rows, and the section being read is marked by a
//! bar and set in medium; nested entries are indented under a dash, in grey.
//! Tapping an entry goes to its page; a drag scrolls the entries by whole
//! rows; the close button or a tap outside closes the card. A thin white
//! margin stops the page beneath short of its border.
//!
//! What is typed in the box over the entries is searched for in the book,
//! once the keyboard's Search is tapped. The places that say it are then
//! listed instead, each a line of the text with its page, under the entry it
//! comes under; the one last gone to is marked by the bar. While it is typed
//! into, or holds anything, the card is at the top of the screen, for what it
//! lists to change without moving it.

use std::hash::Hash;
use std::slice;

use stepanova_core::path::Heading;
use stepanova_core::path::under;
use stepanova_ui::geom::Area;
use stepanova_ui::keyboard::Key;
use stepanova_ui::list;
use stepanova_ui::list::Scroll;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::snippet::underlined;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::FILL_INVERSE;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;

use crate::overlay::finder::Finder;
use crate::reader::volume::Said;

/* CONSTANTS */

/// How far apart the box and the rows are.
const APART: i32 = 24;
const HEADER: i32 = 160;
const MARGIN: i32 = 120;
/// How far in from either side of the card what it lists is.
const INSET: i32 = 58;
const WIDTH: i32 = 1100;
const NESTED: i32 = 64;
/// The height of the search box.
const QUERY: i32 = 88;
const FOOT: i32 = 40;
/// How far in nested entries are.
const DEEP: i32 = 142;
const ROW: i32 = 80;

/* ENUMERATIONS */

/// The widgets of the overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The entry at this place in the outline.
    Entry(usize),
    /// The place numbered so of those that say what is searched for.
    Place(usize),
    Key(Key),
    /// The box what is searched for is typed in.
    Query,
    /// The cross that empties it.
    Clear,
    /// Everything outside the card.
    Outside,
    Close,
    /// The card itself.
    Card,
}

/// A row of the card.
#[derive(Clone, Copy)]
enum Row<'a> {
    /// The entry of the outline that places are listed under, by its number.
    Head(usize, &'a Heading),
    /// An entry of the outline, by its number.
    Entry(usize, &'a Heading),
    /// A place that says what is searched for, by its number.
    Place(usize, &'a Said),
}

/* API STRUCTURES */

/// What the card lists: the outline of a book, which is read at place `at`,
/// or what is looked for in it.
#[derive(Clone, Copy)]
pub(crate) struct Listing<'a> {
    pub(crate) entries: &'a [Heading],
    pub(crate) finder: &'a Finder,
    pub(crate) title: &'a str,
    pub(crate) at: u32,
}

/* IMPLEMENTATIONS */

impl Listing<'_> {
    /// Adds the overlay on a `size` screen, `leaf` saying which page a place
    /// is on: as many rows as fit, from where `scroll` has them.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        size: (i32, i32),
        scroll: Scroll,
        leaf: impl Fn(u32) -> usize,
    ) {
        let (rows, room) = (self.rows(), self.room(size));
        let current = self.current(&rows);
        let from = scroll.first(full(&rows, room));
        let shown: Vec<(usize, &Row, i32)> = rows
            .iter()
            .enumerate()
            .skip(from)
            .scan(0, |top, (n, row)| {
                let at = *top;
                *top += row.height();
                (*top <= room).then_some((n, row, at))
            })
            .collect();
        let tall: i32 = shown
            .iter()
            .map(|(_, row, _)| row.height())
            .sum();
        let card = self.card(size, tall);
        let (x, y, _, _) = card.bounds().unwrap_or_default();
        widget::modal(scene, size, (Id::Outside, Id::Card), card);
        let name = match self.entries.is_empty() {
            false => "Outline",
            true => "Search",
        };
        let ids = (Id::Card, Id::Close);
        let right = x + WIDTH - 30;
        let words = (name, self.title);
        widget::header(scene, ids, (x + INSET, y + 42), right, words);
        self.query(scene, (x, y + HEADER));
        shown
            .into_iter()
            .for_each(|(n, row, top)| {
                let at = (x, y + HEADER + QUERY + APART + top);
                row.view(scene, at, current == Some(n), &leaf);
            });
        self.finder
            .typing()
            .view(scene, size, "Search", Id::Key);
    }

    /// Where the card opens on a `size` screen: at the first row, or at the
    /// section being read, or the place last gone to, if it would not fit
    /// otherwise.
    pub(crate) fn opened(&self, size: (i32, i32)) -> Scroll {
        let rows = self.rows();
        Scroll::past(start(&rows, self.current(&rows), self.room(size)))
    }

    /// Scrolls the card, at `scroll`, on a `size` screen after a drag of
    /// `dy` pixels down.
    pub(crate) fn drag(&self, scroll: &mut Scroll, dy: i32, size: (i32, i32)) {
        scroll.drag((dy, ROW), full(&self.rows(), self.room(size)));
    }
}

/* Utilities for Listing */

impl Listing<'_> {
    /// The rows: the entries of the outline; or, once something was searched
    /// for, the places that say it, each under the entry it comes under.
    fn rows(&self) -> Vec<Row<'_>> {
        let numbered = self.entries.iter().enumerate();
        let Some(places) = self.finder.places() else {
            return numbered
                .map(|(n, entry)| Row::Entry(n, entry))
                .collect();
        };
        let places: Vec<(Option<usize>, Row<'_>)> = places
            .iter()
            .enumerate()
            .map(|(n, said)| (said.under, Row::Place(n, said)))
            .collect();
        places
            .chunk_by(|(one, _), (next, _)| one == next)
            .flat_map(|chunk| {
                let head = chunk[0]
                    .0
                    .and_then(|n| Some(Row::Head(n, self.entries.get(n)?)));
                head.into_iter()
                    .chain(chunk.iter().map(|(_, row)| *row))
            })
            .collect()
    }

    /// Which of `rows` is of the section being read, or the place last gone
    /// to.
    fn current(&self, rows: &[Row<'_>]) -> Option<usize> {
        let read = under(self.entries, self.at);
        rows.iter()
            .position(|row| match row {
                Row::Place(n, _) => self.finder.at() == Some(*n),
                Row::Entry(n, _) => read == Some(*n),
                Row::Head(..) => false,
            })
    }

    /// How far down a `size` screen the card may reach: a margin above the
    /// keyboard while it is up, else above the screen's foot.
    fn bottom(&self, size: (i32, i32)) -> i32 {
        self.finder
            .typing()
            .bottom(size, size.1 - MARGIN / 2)
            - MARGIN / 2
    }

    /// The height the rows have on a `size` screen.
    fn room(&self, size: (i32, i32)) -> i32 {
        self.bottom(size) - MARGIN - HEADER - QUERY - APART - FOOT
    }

    /// Where the card of rows `tall` together is on a `size` screen.
    fn card(&self, size: (i32, i32), tall: i32) -> Area {
        let height = HEADER + QUERY + APART + tall + FOOT;
        let searched =
            self.finder.typing().up() || !self.finder.line().is_empty();
        let y = match searched {
            false => (size.1 - height) / 2,
            true => MARGIN,
        };
        Area::sized((size.0 - WIDTH) / 2, y, WIDTH, height)
    }

    /// Adds the search box from `at`, the side of the card, with what came
    /// of the search at its end.
    fn query(&self, scene: &mut Scene<Id>, (x, y): (i32, i32)) {
        let (id, line) = (Id::Query, self.finder.line());
        let area = Area::sized(x + INSET, y, WIDTH - 2 * INSET, QUERY);
        let clear = (!line.is_empty()).then_some(Id::Clear);
        let room = widget::search(scene, id, area, clear);
        let (left, top, right, _) = room.bounds().unwrap_or_default();
        let told = self
            .finder
            .told()
            .unwrap_or_default();
        let wide = widget::measure(&told, BODY);
        let end = Area::sized(right - wide, top, wide + 1, 42);
        let look = Look::label(&told, BODY, TEXT_SECONDARY, Align::End);
        scene.push(id, end, look);
        let words = Area::sized(left, top, right - wide - 24 - left, 42);
        let up = self.finder.typing().up();
        widget::line(scene, id, words, (line, "Search"), BODY, up);
    }
}

/// The latest first row that keeps a card of `room` full to the end.
fn full(rows: &[Row<'_>], room: i32) -> usize {
    let heights: Vec<i32> = rows
        .iter()
        .map(Row::height)
        .collect();
    list::last(&heights, room)
}

/// The first row to show: as early as keeps the `current` one in the top
/// half of `room`, and no later than keeps the card full to the end.
fn start(rows: &[Row<'_>], current: Option<usize>, room: i32) -> usize {
    let span = |from: usize, to: usize| -> i32 {
        rows[from..to]
            .iter()
            .map(Row::height)
            .sum()
    };
    let Some(current) = current else {
        return 0;
    };
    let centred = (0..=current)
        .find(|s| span(*s, current + 1) <= room / 2)
        .unwrap_or(current);
    centred.min(full(rows, room))
}

impl Row<'_> {
    fn height(&self) -> i32 {
        match self {
            Row::Entry(_, entry) if entry.depth > 0 => NESTED,
            Row::Entry(..) | Row::Head(..) => ROW,
            Row::Place(..) => NESTED,
        }
    }

    /// Adds it from `at`, the side of the card, marked if it is `on`, `leaf`
    /// saying which page a place is on.
    fn view(
        &self,
        scene: &mut Scene<Id>,
        at: (i32, i32),
        on: bool,
        leaf: impl Fn(u32) -> usize,
    ) {
        let strong = |bold| if bold { BODY_STRONG } else { BODY };
        let (id, place, left, kind, color, number) = match self {
            Row::Entry(n, entry) if entry.depth > 0 => (
                Id::Entry(*n),
                entry.at,
                DEEP,
                BODY,
                TEXT_SECONDARY,
                SMALL,
            ),
            Row::Entry(n, entry) => (
                Id::Entry(*n),
                entry.at,
                INSET,
                strong(on),
                TEXT_PRIMARY,
                BODY,
            ),
            Row::Head(n, entry) => (
                Id::Entry(*n),
                entry.at,
                INSET,
                BODY_STRONG,
                TEXT_PRIMARY,
                BODY,
            ),
            Row::Place(n, said) => (
                Id::Place(*n),
                Some(said.at),
                INSET,
                BODY,
                TEXT_PRIMARY,
                BODY,
            ),
        };
        let (x, y) = at;
        let middle = y + self.height() / 2;
        let fill = Look::fill(FILL_INVERSE, 0.0);
        if on {
            let bar = Area::sized(x + 2, middle - 20, 5, 40);
            scene.push(id, bar, fill.clone());
        }
        if left > INSET {
            let dash = Area::sized(x + 102, middle - 1, 22, 3);
            scene.push(id, dash, fill);
        }
        let right = x + WIDTH - INSET;
        let words =
            Area::sized(x + left, middle - 18, right - x - left - 100, 36);
        match self {
            Row::Entry(_, entry) | Row::Head(_, entry) => {
                widget::text(scene, id, words, &entry.title, kind, color);
            },
            Row::Place(_, said) => {
                let marks = slice::from_ref(&said.mark);
                let told = (said.told.as_str(), marks);
                underlined(scene, id, words, told, (kind, color));
            },
        }
        if place.is_some() {
            scene.target(id, Area::sized(x, y, WIDTH, self.height()));
        }
        let page = place
            .filter(|_| !matches!(self, Row::Head(..)))
            .map(leaf);
        page.into_iter().for_each(|page| {
            let label = (page + 1).to_string();
            let look = Look::label(&label, number, TEXT_SECONDARY, Align::End);
            let end = Area::sized(right - 100, middle - 18, 100, 36);
            scene.push(id, end, look);
        });
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::path::Extractor;
    use stepanova_core::path::Span;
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

    /// What the card lists of `entries`, page `at` being read, and of what
    /// `finder` found.
    fn listing<'a>(
        entries: &'a [Heading],
        finder: &'a Finder,
        at: u32,
    ) -> Listing<'a> {
        Listing {
            title: "Book",
            entries,
            finder,
            at,
        }
    }

    /// The card as it opens on a Paper Pro.
    fn opened(listing: &Listing) -> Scene<Id> {
        let mut scene = Scene::new();
        let scroll = listing.opened(SIZE);
        listing.view(&mut scene, SIZE, scroll, |at| at as usize);
        scene
    }

    /// The card of `entries`, page `page` being read.
    fn drawn(entries: &[Heading], page: u32) -> Scene<Id> {
        opened(&listing(entries, &Finder::default(), page))
    }

    fn shown(scene: &Scene<Id>, entry: usize) -> bool {
        scene
            .find(Id::Entry(entry))
            .is_some()
    }

    /// The first entry shown once `first` was, after a drag of `dy` down.
    fn dragged(first: usize, dy: i32) -> usize {
        let (entries, finder) = (chapters(0), Finder::default());
        let listing = listing(&entries, &finder, 0);
        let mut scroll = Scroll::past(first);
        listing.drag(&mut scroll, dy, SIZE);
        scroll.first(full(&listing.rows(), listing.room(SIZE)))
    }

    #[test]
    fn a_drag_scrolls_the_outline_by_rows_within_its_ends() {
        let finder = Finder::default();
        let shown = listing(&[], &finder, 0).room(SIZE) / ROW;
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
        let (entries, finder) = (chapters(0), Finder::default());
        let listing = listing(&entries, &finder, 0);
        let mut scroll = Scroll::default();
        listing.drag(&mut scroll, -100 * ROW, (SIZE.1, SIZE.0));
        let last = full(&listing.rows(), listing.room(SIZE));
        let shown = |scroll: Scroll| scroll.first(last);
        let end = shown(scroll);
        listing.drag(&mut scroll, ROW, SIZE);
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
        let above = HEADER + QUERY + APART;
        let card = above + 2 * ROW + 2 * NESTED + FOOT;
        let top = (2160 - card) / 2 + above;
        let hit = |y| scene.hit(Point::new(400, y));
        assert_eq!(hit(top + 40), Some(Id::Entry(0)));
        assert_eq!(hit(top + ROW + 30), Some(Id::Entry(1)));
        assert_eq!(hit(top + ROW + NESTED + 40), Some(Id::Entry(2)));
        assert_eq!(scene.hit(Point::new(100, 100)), Some(Id::Outside));
    }

    /// A search for "x" that found it at places `at`.
    fn sought(at: &[u32]) -> Finder {
        let mut finder = Finder::default();
        finder.focus();
        finder.press(Key::Char('x'));
        assert_eq!(finder.press(Key::Action), Some("x".into()));
        assert_eq!(finder.told().as_deref(), Some("Searching…"));
        let said = |at: &u32| Said {
            under: Some(*at as usize / 10),
            span: Span::of(&['x'], 0..1, Extractor::default()),
            told: "x".into(),
            mark: 0..1,
            at: *at,
        };
        assert!(!finder.hear("y", Vec::new()), "asked for before");
        assert!(finder.hear("x", at.iter().map(said).collect()));
        finder
    }

    #[test]
    fn what_is_found_is_listed_under_the_entries_it_comes_under() {
        let (entries, mut finder) = (chapters(1), sought(&[3, 455, 455, 471]));
        let shown = |finder: &Finder| {
            opened(&listing(&entries, finder, 3))
                .ids()
                .into_iter()
                .filter(|id| matches!(id, Id::Entry(_) | Id::Place(_)))
                .collect::<Vec<Id>>()
        };
        let [first, second, third] = [0, 45, 47].map(Id::Entry);
        let found = [0, 1, 2, 3].map(Id::Place);
        let [a, b, c, d] = found;
        assert_eq!(shown(&finder), [first, a, second, b, c, third, d]);
        assert_eq!(finder.told().as_deref(), Some("4 matches"));
        assert_eq!(finder.beside(true), None, "none gone to yet");
        finder.visit(3);
        assert_eq!(finder.beside(true), Some(0), "round to the first");
        assert_eq!(finder.beside(false), Some(2));
        finder.press(Key::Back);
        assert_eq!(finder.at(), None, "ended");
        let again = shown(&finder);
        assert_eq!(
            again[..2],
            [first, Id::Entry(1)],
            "the outline again"
        );
    }

    #[test]
    fn a_long_list_opens_at_the_place_last_gone_to() {
        let mut finder = sought(&[7; 200]);
        finder.visit(150);
        let scene = opened(&listing(&[], &finder, 0));
        assert!(
            scene
                .find(Id::Place(150))
                .is_some()
        );
        assert!(scene.find(Id::Place(0)).is_none());
    }
}
