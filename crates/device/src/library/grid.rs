//! # Grid Module
//!
//! A section of the library under its title: what it shows, spaces among the
//! documents, as thumbnails in a grid, or as rows, one below the other, if it
//! says so or has no room for a thumbnail; or, while it has nothing, words to
//! that effect, with a page peeking in from the right edge, where new documents
//! come from, if it is the whole library. A space has as much room as a
//! document and goes where one would; only it is a folder, with the tops of the
//! documents opened last in it showing above its front, and says how many it
//! has where a document says whose it is. All of it is chrome, so the pen only
//! taps here.

use stepanova_core::hash::DocID;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_core::shelves::Filter;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::list;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Picture;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::GROUND;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;
use stepanova_ui::widget::PREVIEW;
use stepanova_ui::widget::THUMB;

use std::hash::Hash;

use crate::library::about;
use crate::library::plots::Plot;
use crate::library::search::MINI;
use crate::library::search::RESULT;
use crate::library::search::row;
use crate::library::select::Thing;
use crate::library::select::counted;

/* CONSTANTS */

/// The least gap between thumbnails side by side, which are spread from one
/// margin to the other, and the one between two rows, which is as small as the
/// other where one more fits so.
const GAP: (i32, i32) = (56, 72);
const CLOSE: i32 = 12;
/// How wide the back of the folder of a space is in place of a thumbnail with
/// the bare edge around it, which is as much wider, and how far above it the
/// square it is drawn in starts.
const FOLDER: i32 = PREVIEW.0 + 2 * EDGE;
const EDGE: i32 = 10;
const BARE: i32 = 43;
/// How tall the folder is, how tall its front, and how round that is
/// and how heavy its line, as those of the back are.
const DEEP: i32 = 270;
const FRONT: i32 = 92;
const ROUND: f32 = 32.0;
const LINE: f32 = 2.7;
/// How large the top of a document is that shows above the front, how far down
/// the folder that of the first starts, and how far up that of each behind it.
pub(crate) const SHEET: (u32, u32) = (278, 134);
const FIRST: i32 = 68;
const BEHIND: i32 = 8;
/// How large a tile is where there are only folders: with room for two lines
/// of a name, and one of how many documents there are.
const LOW: (i32, i32) = (THUMB.0, DEEP + 124);
/// How large the checkbox on the folder of a row is, and how far below its
/// middle the middle of its front is.
const TICK: i32 = 30;
const MIDDLE: i32 = 5;
/// The folder of a space.
const FOLDED: Look = Look::Icon {
    icon: Icon::Folder,
    color: ICON_DEFAULT,
};
/// How far down a section its tiles start.
const TOP: i32 = 149;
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

/// What a section shows.
#[derive(Clone, Debug)]
pub(crate) enum Tile<'a> {
    Space(Nest<'a>),
    Doc(Card<'a>),
}

/// What a section shows of a space.
#[derive(Clone, Debug)]
pub(crate) struct Nest<'a> {
    /// The documents opened last in it, each with its top, if that is drawn.
    pub(crate) sheets: Vec<(DocID, Option<Picture>)>,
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

/// How the tiles of a section are laid out in its room.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    /// How many tiles go side by side, and how many below each other.
    pub(crate) fits: (usize, usize),
    /// How far a tile is beside the last.
    along: i32,
    /// How large one is.
    tile: (i32, i32),
    /// How far one is below the last.
    step: i32,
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

impl Nest<'_> {
    /// How many documents are in it, in words.
    fn says(&self) -> String {
        match self.count {
            0 => "Empty".to_owned(),
            count => counted(count),
        }
    }
}

impl Grid {
    /// The layout of `plot`.
    pub(crate) fn of(plot: &Plot<'_>) -> Self {
        let room = plot.inner;
        let (wide, tall) = room.size();
        let tile = match plot.section.filter {
            Filter::Spaces => LOW,
            _ => THUMB,
        };
        let short = tall < TOP + tile.1 || wide < tile.0;
        let rows = plot.section.rows || short;
        let (x, y, right, foot) = room.bounds().unwrap_or_default();
        let tile = if rows { (wide, RESULT) } else { tile };
        let under = plot.lowest && tall >= TOP + tile.1 + FOOT;
        let room = match under {
            true => Area::new(x, y, right, foot - FOOT),
            false => room,
        };
        Self::laid(room, tile, rows)
    }

    /// The layout of thumbnails in `room`.
    pub(crate) fn within(room: Area) -> Self {
        Self::laid(room, THUMB, false)
    }

    /// The layout in `room` of tiles as large as `tile`, in `rows` or as many
    /// side by side as go there.
    fn laid(room: Area, tile: (i32, i32), rows: bool) -> Self {
        let (wide, tall) = room.size();
        let deep = tall - TOP;
        let columns = ((wide + GAP.0) / (THUMB.0 + GAP.0)).max(1);
        let (across, down, step) = match rows {
            true => (1, deep / tile.1, tile.1),
            false => {
                let down = (deep + CLOSE) / (tile.1 + CLOSE);
                let gap = (deep - down * tile.1) / (down - 1).max(1);
                (columns, down, tile.1 + gap.clamp(CLOSE, GAP.1))
            },
        };
        let along = match columns {
            1 => THUMB.0 + GAP.0,
            columns => (wide - THUMB.0) / (columns - 1),
        };
        Self {
            fits: (across as usize, down.max(0) as usize),
            along,
            room,
            step,
            tile,
            rows,
        }
    }

    /// The row tile `n` is in.
    pub(crate) fn row(&self, n: usize) -> usize {
        n / self.fits.0
    }

    /// The first tile of `row`.
    pub(crate) fn start(&self, row: usize) -> usize {
        row * self.fits.0
    }

    /// How tall each row of `count` tiles is, with the gap below it.
    fn heights(&self, count: usize) -> Vec<i32> {
        vec![self.step; count.div_ceil(self.fits.0)]
    }

    /// The first row of the last screenful of `count` tiles.
    pub(crate) fn last(&self, count: usize) -> usize {
        let (_, tall) = self.room.size();
        let gap = self.step - self.tile.1;
        list::last(&self.heights(count), tall - TOP + gap)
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
        let (wide, tall) = self.tile;
        let across = self.fits.0;
        (self.start(first)..count)
            .zip(0..)
            .map(|(n, place)| {
                let (row, column) = (place / across, place % across);
                let x = x + column as i32 * self.along;
                let y = y + TOP + row as i32 * self.step;
                (n, Area::sized(x, y, wide, tall))
            })
            .take_while(|(_, area)| {
                area.bounds()
                    .is_some_and(|(.., end)| end <= foot)
            })
            .collect()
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
    let rows = Grid::of(plot).rows;
    tiles
        .iter()
        .for_each(|(tile, area)| match (tile, rows) {
            (Tile::Space(nest), false) => folder(scene, nest, *area),
            (Tile::Space(nest), true) => named(scene, nest, *area),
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

/// Adds the space `nest` in `area`, where a thumbnail would be: a folder with
/// the documents opened last in it, and under it what is under a thumbnail.
fn folder(scene: &mut Scene<Id>, nest: &Nest<'_>, area: Area) {
    let id = Id::Space(nest.id);
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let y = match area.size() {
        LOW => y,
        _ => y + PREVIEW.1 - DEEP,
    };
    let back = Area::sized(x - EDGE, y - BARE, FOLDER, FOLDER);
    scene.push(id, back, FOLDED);
    let (wide, tall) = (SHEET.0 as i32, SHEET.1 as i32);
    let left = x + (PREVIEW.0 - wide) / 2;
    nest.sheets
        .iter()
        .enumerate()
        .rev()
        .for_each(|(n, (_, top))| {
            let at =
                Area::sized(left, y + FIRST - n as i32 * BEHIND, wide, tall);
            widget::sheet(scene, id, at, top.clone());
        });
    let front = Area::sized(x, y + DEEP - FRONT, PREVIEW.0, FRONT);
    scene.push(id, front, Look::fill(GROUND, ROUND));
    scene.push(id, front, Look::ring(LINE_STRONG, LINE, ROUND));
    let words = (nest.name, None, &[nest.says()][..]);
    widget::caption(scene, id, (x, y + DEEP - PREVIEW.1), words);
    scene.target(id, area);
    let place = (front, (PREVIEW.0 - 60, (FRONT - 40) / 2));
    tick(scene, id, nest.chosen, place);
}

/// Adds the space `nest` in `area` as a row: a folder where the preview of a
/// document is, its name, and how many documents are in it.
fn named(scene: &mut Scene<Id>, nest: &Nest<'_>, area: Area) {
    let id = Id::Space(nest.id);
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let (width, _) = area.size();
    let middle = y + 20 + MINI.1 / 2;
    let square = Area::sized(x, middle - MINI.0 / 2, MINI.0, MINI.0);
    scene.push(id, square, FOLDED);
    let says = nest.says();
    let side = widget::measure(&says, SMALL);
    let left = x + MINI.0 + 32;
    let title = Area::sized(left, middle - 18, x + width - left - side, 36);
    widget::text(
        scene,
        id,
        title,
        nest.name,
        BODY_STRONG,
        TEXT_PRIMARY,
    );
    let facts = Area::sized(x + width - side, middle - 16, side, 32);
    widget::text(scene, id, facts, &says, SMALL, TEXT_SECONDARY);
    scene.target(id, Area::sized(x, y, width, RESULT - 8));
    if let Some(on) = nest.chosen {
        let front =
            Area::sized(x, middle - MINI.0 / 2 + MIDDLE, MINI.0, MINI.0);
        widget::checkbox(scene, id, front.grow((TICK - MINI.0) / 2), on);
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

    /// The section at place `n` of `shelves`, showing `tiles`.
    fn drawn(shelves: &Shelves, n: usize, tiles: Vec<Tile<'_>>) -> Scene<Id> {
        let mut scene = Scene::new();
        let (plots, _) = plots(shelves, (1620, 2160));
        let grid = Grid::of(&plots[n]);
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
        drawn(shelves, n, cards.map(Tile::Doc).collect())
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
    fn a_section_of_spaces_alone_has_no_room_for_covers_above_them() {
        let mut shelves = Shelves::default();
        let area = |shelves: &Shelves| {
            let (plots, _) = plots(shelves, (1620, 2160));
            let grid = Grid::of(&plots[0]);
            (grid.shown(0, 9)[4].1, grid.fits.1)
        };
        let (among, rows) = area(&shelves);
        shelves.section(1).unwrap().filter = Filter::Spaces;
        let (alone, more) = area(&shelves);
        assert_eq!(
            among.size().0,
            alone.size().0,
            "in line with covers"
        );
        assert!(alone.size().1 < among.size().1 && more > rows);
    }

    #[test]
    fn the_name_of_a_folder_is_of_that_and_not_of_the_one_below() {
        let mut shelves = Shelves::default();
        shelves.section(1).unwrap().filter = Filter::Spaces;
        let nest = |id| Nest {
            sheets: Vec::new(),
            name: "Physics",
            chosen: None,
            count: 7,
            id,
        };
        let tiles = (0..8).map(|id| Tile::Space(nest(id)));
        let scene = drawn(&shelves, 0, tiles.collect());
        let (plots, _) = plots(&shelves, (1620, 2160));
        Grid::of(&plots[0])
            .shown(0, 8)
            .into_iter()
            .for_each(|(n, area)| {
                let (x, y, _, foot) = area.bounds().unwrap();
                [y + 1, y + DEEP, foot - 1]
                    .into_iter()
                    .for_each(|y| {
                        let hit = scene.hit(Point::new(x + 50, y));
                        assert_eq!(hit, Some(Id::Space(n as u16)));
                    });
            });
    }

    #[test]
    fn a_space_has_the_place_of_a_document_and_looks_like_none() {
        let meta = Meta::new("Note".into(), Stamp(1));
        let tiles = |rows| {
            let mut shelves = Shelves::default();
            shelves.section(1).unwrap().rows = rows;
            let card = Card {
                doc: DocID::new([1; 16]),
                preview: None,
                chosen: None,
                meta: &meta,
                mini: None,
            };
            let nest = Nest {
                sheets: vec![(DocID::new([1; 16]), None)],
                name: "Physics",
                chosen: None,
                count: 7,
                id: 3,
            };
            drawn(
                &shelves,
                0,
                vec![Tile::Doc(card), Tile::Space(nest)],
            )
        };
        [false, true]
            .into_iter()
            .for_each(|rows| {
                let scene = tiles(rows);
                let [doc, space] = [doc(1).unwrap(), Id::Space(3)]
                    .map(|id| scene.find(id).unwrap());
                let apart = match rows {
                    false => doc.y - space.y,
                    true => doc.x - space.x,
                };
                assert!(apart.abs() <= EDGE, "{doc:?} {space:?}");
                let of_space = |look: &dyn Fn(&Look) -> bool| {
                    scene
                        .nodes()
                        .iter()
                        .any(|node| node.id == Id::Space(3) && look(&node.look))
                };
                assert!(of_space(&|look| *look == FOLDED));
                assert!(of_space(&|look| match look {
                    Look::Label { text, .. } => text == "7 documents",
                    _ => false,
                }));
            });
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
            let tiles = vec![Tile::Doc(card)];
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
                    let grid = Grid::of(plot);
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
    fn all_there_is_can_be_come_to() {
        let shelves = Shelves::default();
        let (plots, _) = plots(&shelves, (1620, 2160));
        let grid = Grid::of(&plots[0]);
        let last = grid.last(42);
        assert_eq!(grid.start(last) % 4, 0);
        let end = grid.shown(last, 42);
        assert_eq!(end.last().map(|(n, _)| *n), Some(41));
        assert_eq!(grid.dragged(0, -240, 42), 1);
        assert_eq!(grid.dragged(1, 240, 42), 0);
        assert_eq!(grid.dragged(0, -9000, 42), last);
    }

    #[test]
    fn a_list_ends_above_the_card_of_the_pages() {
        let mut shelves = Shelves::default();
        shelves.section(1).unwrap().rows = true;
        let foot = |shelves: &Shelves| {
            let (plots, _) = plots(shelves, (1620, 2160));
            plots
                .iter()
                .map(|plot| {
                    let shown = Grid::of(plot).shown(0, 40);
                    let (_, area) = shown.last().unwrap();
                    area.bounds().unwrap().3
                })
                .collect::<Vec<_>>()
        };
        assert!(foot(&shelves)[0] < 2160 - FOOT);
        shelves.divide(1, true);
        [2, 3]
            .into_iter()
            .for_each(|spot| shelves.section(spot).unwrap().rows = true);
        let halves = foot(&shelves);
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
