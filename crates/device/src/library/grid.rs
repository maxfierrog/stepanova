//! # Grid Module
//!
//! A section of the library under its title: its spaces, each a folder with
//! its name, in a band of low rows; then its documents, as thumbnails in a
//! grid, or as rows, one below the other, if it says so or has no room for a
//! thumbnail; or, while it has none, words to that effect, with a page peeking
//! in from the right edge, where new documents come from, if it is the whole
//! library. All of it is chrome, so the pen only taps here.

use stepanova_core::hash::DocID;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::list;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Picture;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::SMALL_STRONG;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::widget;
use stepanova_ui::widget::PREVIEW;
use stepanova_ui::widget::THUMB;
use stepanova_ui::widget::wrap;

use std::hash::Hash;
use std::iter;

use crate::library::about;
use crate::library::plots::Plot;
use crate::library::search::RESULT;
use crate::library::search::row;
use crate::library::select::Thing;

/* CONSTANTS */

/// The least gap between thumbnails side by side, which are spread from one
/// margin to the other, and the one between two rows, which is as small as the
/// other where one more fits so.
const GAP: (i32, i32) = (56, 72);
const CLOSE: i32 = 12;
/// How much room the name of a space has with its folder, how tall both are,
/// and the gap below them.
const SPACE: (i32, i32) = (THUMB.0 + 40, 72);
const BELOW: i32 = 28;
/// The gap from the folder of a space to its name, how tall a line of that
/// is, and how far below the middle of the folder its front has its own.
const BESIDE: i32 = 16;
const LINE: i32 = 34;
const FRONT: i32 = 5;
/// How large the checkbox on a folder is.
const TICK: i32 = 30;
/// How far down a section its tiles start, and the gap between its spaces and
/// its documents; and both where one more row of those fits so.
const TOP: (i32, i32) = (149, 56);
const HIGH: (i32, i32) = (130, 32);
/// How far up the tiles end, for the card of the pages to be below them.
const FOOT: i32 = 116;

/* ENUMERATIONS */

/// The widgets of the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A document.
    Doc(DocID),
    /// The space with this id.
    Space(u16),
    /// Everything else.
    Blank,
}

/* API STRUCTURES */

/// What a section shows: spaces before documents.
#[derive(Clone, Debug)]
pub(crate) enum Tile<'a> {
    Space(Nest<'a>),
    Doc(Card<'a>),
}

/// What a section shows of a space.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Nest<'a> {
    /// In multiselect, whether the space is selected.
    pub(crate) chosen: Option<bool>,
    pub(crate) name: &'a str,
    /// How many documents are in it.
    pub(crate) count: usize,
    pub(crate) id: u16,
}

/// What a section shows of a document.
#[derive(Clone, Debug)]
pub(crate) struct Card<'a> {
    pub(crate) preview: Option<Picture>,
    pub(crate) mini: Option<Picture>,
    /// In multiselect, whether the document is selected.
    pub(crate) chosen: Option<bool>,
    pub(crate) meta: &'a Meta,
    pub(crate) doc: DocID,
}

/// How the spaces and documents of a section are laid out in its room.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    /// How many documents go side by side, and how many below each other
    /// where there are no spaces.
    pub(crate) fits: (usize, usize),
    /// How many spaces go side by side, and how many there are.
    nested: (usize, usize),
    /// How far a document is below the last.
    step: i32,
    /// How far one is beside the last.
    along: i32,
    /// How far down the section the first of all is, and the gap between the
    /// spaces and the documents.
    ends: (i32, i32),
    rows: bool,
    room: Area,
}

/* IMPLEMENTATIONS */

impl Id {
    /// What it is of, if that can be selected.
    pub(crate) fn thing(self) -> Option<Thing> {
        match self {
            Id::Space(id) => Some(Thing::Space(id)),
            Id::Doc(doc) => Some(Thing::Doc(doc)),
            Id::Blank => None,
        }
    }
}

impl Grid {
    /// The layout of `plot`, with `nested` spaces before its documents.
    pub(crate) fn of(plot: &Plot<'_>, nested: usize) -> Self {
        let room = plot.inner;
        let (wide, tall) = room.size();
        let short = tall < TOP.0 + THUMB.1 || wide < THUMB.0;
        let rows = plot.section.rows || short;
        let (x, y, right, foot) = room.bounds().unwrap_or_default();
        let least = if rows { RESULT } else { THUMB.1 };
        let under = plot.lowest && tall >= TOP.0 + least + FOOT;
        let room = match under {
            true => Area::new(x, y, right, foot - FOOT),
            false => room,
        };
        Self::within(room, rows, nested)
    }

    /// The layout of `nested` spaces and then documents in `room`, in `rows`
    /// or as thumbnails.
    pub(crate) fn within(room: Area, rows: bool, nested: usize) -> Self {
        let (wide, tall) = room.size();
        let columns = ((wide + GAP.0) / (THUMB.0 + GAP.0)).max(1);
        let band = (nested as i32 + columns - 1) / columns;
        let deep = |(top, after): (i32, i32)| match band {
            0 => tall - TOP.0,
            _ => tall - top - band * (SPACE.1 + BELOW) + BELOW - after,
        };
        let down = |deep: i32| (deep + CLOSE) / (THUMB.1 + CLOSE);
        let close = !rows && down(deep(HIGH)) > down(deep(TOP));
        let ends = if close { HIGH } else { TOP };
        let deep = deep(ends);
        let (across, down, step) = match rows {
            true => (1, deep / RESULT, RESULT),
            false => {
                let down = down(deep);
                let gap = (deep - down * THUMB.1) / (down - 1).max(1);
                (columns, down, THUMB.1 + gap.clamp(CLOSE, GAP.1))
            },
        };
        let along = match columns {
            1 => THUMB.0 + GAP.0,
            columns => (wide - THUMB.0) / (columns - 1),
        };
        Self {
            fits: (across as usize, down.max(0) as usize),
            nested: (columns as usize, nested),
            along,
            room,
            ends,
            step,
            rows,
        }
    }

    /// The row tile `n` is in.
    pub(crate) fn row(&self, n: usize) -> usize {
        let (columns, nested) = self.nested;
        match n.checked_sub(nested) {
            Some(doc) => self.spaces() + doc / self.fits.0,
            None => n / columns,
        }
    }

    /// The first tile of `row`.
    pub(crate) fn start(&self, row: usize) -> usize {
        let (columns, nested) = self.nested;
        match row.checked_sub(self.spaces()) {
            Some(row) => nested + row * self.fits.0,
            None => row * columns,
        }
    }

    /// How many rows of spaces there are.
    fn spaces(&self) -> usize {
        let (columns, nested) = self.nested;
        nested.div_ceil(columns)
    }

    /// How tall each row of `count` tiles is, with the gap below it.
    fn heights(&self, count: usize) -> Vec<i32> {
        let docs = (count - self.nested.1).div_ceil(self.fits.0);
        let spaces = self.spaces();
        (1..=spaces)
            .map(|n| if n == spaces { self.ends.1 } else { BELOW })
            .map(|gap| SPACE.1 + gap)
            .chain(iter::repeat_n(self.step, docs))
            .collect()
    }

    /// The first row of the last screenful of `count` tiles.
    pub(crate) fn last(&self, count: usize) -> usize {
        let (_, tall) = self.room.size();
        let gap = match (self.rows, count == self.nested.1) {
            (_, true) => self.ends.1,
            (true, false) => 0,
            (false, false) => self.step - THUMB.1,
        };
        list::last(&self.heights(count), tall - self.ends.0 + gap)
    }

    /// The row a drag of `dy` pixels down from row `first` of `count` tiles
    /// leads to.
    pub(crate) fn dragged(&self, first: usize, dy: i32, count: usize) -> usize {
        let row = list::past(&self.heights(count), first, dy);
        row.min(self.last(count))
    }

    /// Which of `count` tiles show from row `first` on, and where each goes.
    pub(crate) fn shown(
        &self,
        first: usize,
        count: usize,
    ) -> Vec<(usize, Area)> {
        let (x, y, _, foot) = self
            .room
            .bounds()
            .unwrap_or_default();
        let (columns, nested) = self.nested;
        self.heights(count)
            .into_iter()
            .enumerate()
            .skip(first)
            .scan(y + self.ends.0, |y, (row, height)| {
                let at = *y;
                *y += height;
                Some((row, at))
            })
            .flat_map(|(row, y)| {
                let (to, across, size) = match row < self.spaces() {
                    false => (count, self.fits.0, self.size()),
                    true => (nested, columns, SPACE),
                };
                let from = self.start(row);
                (from..to.min(from + across))
                    .zip(0..)
                    .map(move |(n, column)| {
                        let x = x + column * self.along;
                        (n, Area::sized(x, y, size.0, size.1))
                    })
            })
            .take_while(|(_, area)| {
                area.bounds()
                    .is_some_and(|(.., end)| end <= foot)
            })
            .collect()
    }

    /// How large a document is.
    fn size(&self) -> (i32, i32) {
        match self.rows {
            true => (self.room.size().0, RESULT),
            false => THUMB,
        }
    }
}

/// Adds the section of `plot` showing `tiles`, each where it goes, the page
/// peeking in if it is the `whole` library.
pub(crate) fn view(
    scene: &mut Scene<Id>,
    plot: &Plot<'_>,
    tiles: &[(Tile<'_>, Area)],
    whole: bool,
) {
    let id = Id::Blank;
    let (x, y, _, _) = plot
        .inner
        .bounds()
        .unwrap_or_default();
    let heading = Area::sized(x, y + 61, plot.inner.size().0, 41);
    let title = &plot.section.title;
    widget::text(scene, id, heading, title, HEADING, TEXT_PRIMARY);
    if tiles.is_empty() {
        widget::empty(scene, id, plot.area);
    }
    if tiles.is_empty() && whole {
        widget::peek(scene, id, plot.area.size());
    }
    let rows = Grid::of(plot, 0).rows;
    tiles
        .iter()
        .for_each(|(tile, area)| match (tile, rows) {
            (Tile::Space(nest), _) => folder(scene, nest, *area),
            (Tile::Doc(card), false) => {
                let id = Id::Doc(card.doc);
                let under = about::credits(card.meta, PREVIEW.0);
                thumbnail(scene, id, (card, &under), *area);
                let (x, y, _, _) = area.bounds().unwrap_or_default();
                let at = (x + 2, y + PREVIEW.1 - 50);
                widget::badge(scene, id, at, about::icon(card.meta));
            },
            (Tile::Doc(card), true) => {
                let id = Id::Doc(card.doc);
                row(
                    scene,
                    id,
                    *area,
                    card.meta,
                    &[],
                    card.mini.clone(),
                );
                tick(scene, id, card.chosen, (*area, (1, 21)));
            },
        });
}

/* Utilities for view */

/// Adds the checkbox of widget `id`, selected or not as `chosen` says, if it
/// says so, as far right and down in `area` as given.
fn tick<I>(
    scene: &mut Scene<I>,
    id: I,
    chosen: Option<bool>,
    (area, (right, down)): (Area, (i32, i32)),
) where
    I: Copy + Eq + Hash,
{
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    if let Some(on) = chosen {
        let at = Area::sized(x + right, y + down, 40, 40);
        widget::checkbox(scene, id, at, on);
    }
}

/// Adds the space `nest` in `area`: a folder with how many documents are in
/// it, or, in multiselect, whether it is selected, and beside that its name,
/// on two lines at most.
fn folder(scene: &mut Scene<Id>, nest: &Nest<'_>, area: Area) {
    let id = Id::Space(nest.id);
    let (x, y, right, _) = area.bounds().unwrap_or_default();
    let tall = SPACE.1;
    let icon = Look::Icon {
        icon: Icon::Folder,
        color: ICON_DEFAULT,
    };
    let front = Area::sized(x, y + FRONT, tall, tall);
    scene.push(id, Area::sized(x, y, tall, tall), icon);
    if nest.chosen.is_none() && nest.count > 0 {
        let count = nest.count.to_string();
        let count =
            Look::label(&count, SMALL_STRONG, TEXT_PRIMARY, Align::Center);
        scene.push(id, front, count);
    }
    let left = x + tall + BESIDE;
    let named = wrap(nest.name, BODY_STRONG, right - left, 2);
    let top = y + (tall - LINE * named.len() as i32) / 2;
    named
        .iter()
        .zip(0..)
        .for_each(|(line, n)| {
            let at = Area::sized(left, top + LINE * n, right - left, LINE);
            widget::text(scene, id, at, line, BODY_STRONG, TEXT_PRIMARY);
        });
    scene.target(id, area);
    if let Some(on) = nest.chosen {
        let front = front.grow((TICK - tall) / 2);
        widget::checkbox(scene, id, front, on);
    }
}

/// Adds the thumbnail of `card` as widget `id` at the top left of `area`, with
/// the lines `under` under its title.
pub(crate) fn thumbnail<I>(
    scene: &mut Scene<I>,
    id: I,
    (card, under): (&Card<'_>, &[String]),
    area: Area,
) where
    I: Copy + Eq + Hash,
{
    let meta = card.meta;
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let told = meta.news.then_some("New answer");
    let words = (meta.title.as_str(), told, under);
    widget::thumbnail(scene, id, (x, y), card.preview.clone(), words);
    let away = match meta.home {
        Home::Wanted => Some(Icon::Sync),
        Home::Server => Some(Icon::Server),
        Home::Device => None,
    };
    [meta.locked.then_some(Icon::Lock), away]
        .into_iter()
        .flatten()
        .zip(0..)
        .for_each(|(icon, n)| {
            widget::badge(scene, id, (x + 2 + 48 * n, y + 2), icon);
        });
    tick(scene, id, card.chosen, (area, (THUMB.0 - 52, 12)));
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::meta::Root;
    use stepanova_core::shelves::Shelves;
    use stepanova_core::version::Stamp;
    use stepanova_ui::geom::Point;

    use crate::library::plots::plots;

    fn doc(n: u8) -> Option<Id> {
        Some(Id::Doc(DocID::new([n; 16])))
    }

    /// The section at place `n` of `shelves`, showing `tiles`, `nested` of
    /// which are spaces.
    fn drawn(
        shelves: &Shelves,
        n: usize,
        (nested, tiles): (usize, Vec<Tile<'_>>),
    ) -> Scene<Id> {
        let mut scene = Scene::new();
        let (plots, _) = plots(shelves, (1620, 2160));
        let grid = Grid::of(&plots[n], nested);
        let placed: Vec<(Tile<'_>, Area)> = grid
            .shown(0, tiles.len())
            .into_iter()
            .map(|(n, area)| (tiles[n].clone(), area))
            .collect();
        view(&mut scene, &plots[n], &placed, false);
        scene
    }

    /// The same, showing 14 documents.
    fn shown(shelves: &Shelves, n: usize) -> Scene<Id> {
        let meta = Meta::new("Note".into(), Stamp(1));
        let cards = (0..14).map(|n| Card {
            doc: DocID::new([n; 16]),
            preview: None,
            chosen: None,
            meta: &meta,
            mini: None,
        });
        drawn(shelves, n, (0, cards.map(Tile::Doc).collect()))
    }

    #[test]
    fn thumbnails_fill_a_four_column_grid() {
        let scene = shown(&Shelves::default(), 0);
        assert_eq!(scene.hit(Point::new(100, 200)), doc(0));
        assert_eq!(scene.hit(Point::new(1300, 200)), doc(3));
        assert_eq!(scene.hit(Point::new(100, 900)), doc(4));
        assert_eq!(scene.hit(Point::new(1300, 1600)), doc(11));
        assert_eq!(scene.hit(Point::new(420, 200)), None);
    }

    #[test]
    fn however_many_spaces_there_are_no_tile_is_below_the_card_of_the_pages() {
        let shelves = Shelves::default();
        let sizes = [(1620, 2160), (2160, 1620)];
        let below = sizes
            .into_iter()
            .flat_map(|size| (0..30).map(move |nested| (size, nested)))
            .find(|(size, nested)| {
                let (plots, _) = plots(&shelves, *size);
                let grid = Grid::of(&plots[0], *nested);
                let shown = grid.shown(0, nested + 50);
                let feet = shown
                    .into_iter()
                    .filter_map(|(_, area)| Some(area.bounds()?.3));
                feet.max() > Some(size.1 - 116)
            });
        assert_eq!(below, None);
    }

    #[test]
    fn a_tile_says_what_it_is_and_tells_of_a_new_answer_in_words() {
        let shown = |root, news| {
            let meta = Meta {
                news,
                root,
                ..Meta::new("Note".into(), Stamp(1))
            };
            let card = Card {
                doc: DocID::new([1; 16]),
                preview: None,
                chosen: None,
                meta: &meta,
                mini: None,
            };
            let tiles = (0, vec![Tile::Doc(card)]);
            let scene = drawn(&Shelves::default(), 0, tiles);
            let looks = scene.nodes().iter();
            let icons: Vec<Icon> = looks
                .clone()
                .filter_map(|node| match node.look {
                    Look::Icon { icon, .. } => Some(icon),
                    _ => None,
                })
                .collect();
            let told = looks
                .clone()
                .any(|node| match &node.look {
                    Look::Label { text, .. } => text == "New answer",
                    _ => false,
                });
            (icons, told)
        };
        assert_eq!(
            shown(Root::Session, true),
            (vec![Icon::Agent], true)
        );
        assert_eq!(
            shown(Root::Canvas, false),
            (vec![Icon::Note], false)
        );
        assert_eq!(
            shown(Root::Epub, false),
            (vec![Icon::Book], false)
        );
        assert_eq!(shown(Root::Pdf, false), (vec![Icon::File], false));
    }

    #[test]
    fn columns_run_from_margin_to_margin_and_never_crowd() {
        let size = (1620, 2160);
        let mut half = Shelves::default();
        half.divide(1, false);
        [(Shelves::default(), 4), (half, 2)]
            .iter()
            .for_each(|(shelves, across)| {
                let (plots, _) = plots(shelves, size);
                plots.iter().for_each(|plot| {
                    let grid = Grid::of(plot, 0);
                    let shown = grid.shown(0, 14);
                    assert_eq!(grid.fits.0, *across);
                    let (left, _, right, _) = plot.area.bounds().unwrap();
                    let place = |n: usize| shown[n].1.bounds().unwrap();
                    assert_eq!(place(0).0 - left, 60, "a margin");
                    let end = right - place(across - 1).2;
                    assert!((60..64).contains(&end), "the same: {end}");
                    let apart = place(1).0 - place(0).2;
                    assert!(apart >= 58, "nothing crowds: {apart}");
                });
            });
    }

    #[test]
    fn spaces_go_in_low_rows_before_the_documents_which_all_can_be_come_to() {
        let shelves = Shelves::default();
        let (plots, _) = plots(&shelves, (1620, 2160));
        let grid = Grid::of(&plots[0], 6);
        let tall = |first| -> Vec<(usize, i32)> {
            grid.shown(first, 40)
                .into_iter()
                .map(|(n, area)| (n, area.size().1))
                .collect()
        };
        assert_eq!(tall(0).len(), 6 + 8, "two rows of each");
        assert_eq!(tall(0)[5..7], [(5, SPACE.1), (6, THUMB.1)]);
        assert_eq!(
            [grid.row(5), grid.row(6), grid.row(10)],
            [1, 2, 3]
        );
        let last = grid.last(40);
        assert_eq!(tall(last).last(), Some(&(39, THUMB.1)));
        assert_eq!(grid.start(last) % 4, 2, "six spaces before");
        assert_eq!(grid.dragged(0, -240, 40), 2, "past the spaces");
        assert_eq!(grid.dragged(2, 240, 40), 0);
        assert_eq!(grid.dragged(0, -9000, 40), last);
    }

    #[test]
    fn a_list_ends_above_the_card_of_the_pages() {
        let mut shelves = Shelves::default();
        shelves.section(1).unwrap().rows = true;
        let foot = |shelves: &Shelves, nested| {
            let (plots, _) = plots(shelves, (1620, 2160));
            plots
                .iter()
                .map(|plot| {
                    let shown = Grid::of(plot, nested).shown(0, 40);
                    let (_, area) = shown.last().unwrap();
                    area.bounds().unwrap().3
                })
                .collect::<Vec<_>>()
        };
        assert!(foot(&shelves, 0)[0] < 2160 - FOOT);
        assert!(foot(&shelves, 7)[0] < 2160 - FOOT);
        shelves.divide(1, true);
        [2, 3]
            .into_iter()
            .for_each(|spot| shelves.section(spot).unwrap().rows = true);
        let halves = foot(&shelves, 0);
        assert!(halves[1] < 2160 - FOOT, "{halves:?}");
        assert!(
            halves[0] > 1080 - FOOT,
            "nothing is over the first"
        );
    }

    #[test]
    fn half_the_screen_holds_two_columns_or_rows() {
        let mut shelves = Shelves::default();
        shelves.divide(1, false);
        let beside = shown(&shelves, 1);
        assert_eq!(beside.hit(Point::new(900, 200)), doc(0));
        assert_eq!(beside.hit(Point::new(1300, 200)), doc(1));
        assert_eq!(beside.hit(Point::new(900, 900)), doc(2));
        if let Some(section) = shelves.section(3) {
            section.rows = true;
        }
        let rows = shown(&shelves, 1);
        assert_eq!(rows.hit(Point::new(900, 200)), doc(0));
        assert_eq!(rows.hit(Point::new(900, 200 + RESULT)), doc(1));
    }
}
