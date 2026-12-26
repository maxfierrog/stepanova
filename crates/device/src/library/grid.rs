//! # Grid Module
//!
//! A section of the library under its title: its documents as thumbnails
//! in a grid, or as rows, one below the other, if it says so or has no room
//! for a thumbnail; or, while it has none, words to that effect, with a
//! page peeking in from the right edge, where new documents come from, if
//! it is the whole library. All of it is chrome, so the pen only taps here.

use stepanova_core::hash::DocID;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Picture;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::GROUND;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::PAPER;
use stepanova_ui::token::RADIUS_L;
use stepanova_ui::token::RADIUS_S;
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
use crate::library::select;
use crate::library::select::Thing;

/* CONSTANTS */

/// The least gaps between thumbnails, across and down: across, they are
/// spread from one margin to the other.
const GAP: (i32, i32) = (56, 72);
/// How large a preview is in the thumbnail of a space.
pub(crate) const QUARTER: (i32, i32) = (129, 172);
/// How round the corners of the tray are that a space is shown as.
const TRAY: f32 = 36.0;
/// How far down a section its documents start.
const TOP: i32 = 149;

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

/// What a section shows of a space: how many documents are in it, and those
/// opened last, with their previews.
#[derive(Clone, Debug)]
pub(crate) struct Nest<'a> {
    pub(crate) minis: Vec<Option<Picture>>,
    pub(crate) docs: Vec<DocID>,
    /// In multiselect, whether the space is selected.
    pub(crate) chosen: Option<bool>,
    pub(crate) name: &'a str,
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

/// How the documents of a section are laid out in its room.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    /// How many go side by side, and how many below each other.
    pub(crate) fits: (usize, usize),
    /// How far one is below the last.
    pub(crate) step: i32,
    /// How far one is beside the last.
    along: i32,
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
    /// The layout of `plot`.
    pub(crate) fn of(plot: &Plot<'_>) -> Self {
        Self::within(plot.inner, plot.section.rows)
    }

    /// The layout of documents in `room`, in `rows` if so asked, or if it is
    /// too small for thumbnails.
    pub(crate) fn within(room: Area, rows: bool) -> Self {
        let (wide, tall) = room.size();
        let deep = tall - TOP;
        let rows = rows || deep < THUMB.1 || wide < THUMB.0;
        let (across, down, step) = match rows {
            true => (1, deep / RESULT, RESULT),
            false => (
                (wide + GAP.0) / (THUMB.0 + GAP.0),
                (deep + GAP.1) / (THUMB.1 + GAP.1),
                THUMB.1 + GAP.1,
            ),
        };
        let along = match across {
            0 | 1 => THUMB.0 + GAP.0,
            across => (wide - THUMB.0) / (across - 1),
        };
        Self {
            fits: (across.max(1) as usize, down.max(0) as usize),
            along,
            room,
            step,
            rows,
        }
    }

    /// Where the document at position `n` goes, if it fits.
    pub(crate) fn place(&self, n: usize) -> Option<Area> {
        let (across, down) = self.fits;
        if n >= across * down {
            return None;
        }
        let (x, y, _, _) = self.room.bounds()?;
        let y = y + TOP + (n / across) as i32 * self.step;
        Some(match self.rows {
            true => Area::sized(x, y, self.room.size().0, RESULT),
            false => {
                let x = x + (n % across) as i32 * self.along;
                Area::sized(x, y, THUMB.0, THUMB.1)
            },
        })
    }
}

/// Adds the section of `plot` showing `tiles`, in order, the page peeking
/// in if it is `whole` library.
pub(crate) fn view(
    scene: &mut Scene<Id>,
    plot: &Plot<'_>,
    tiles: &[Tile<'_>],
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
    let grid = Grid::of(plot);
    tiles
        .iter()
        .enumerate()
        .filter_map(|(n, tile)| Some((tile, grid.place(n)?)))
        .for_each(|(tile, area)| match (tile, grid.rows) {
            (Tile::Space(nest), false) => folder(scene, nest, area),
            (Tile::Space(nest), true) => shelved(scene, nest, area),
            (Tile::Doc(card), false) => {
                let id = Id::Doc(card.doc);
                let under = about::credits(card.meta, PREVIEW.0);
                thumbnail(scene, id, (card, &under), area);
                let (x, y, _, _) = area.bounds().unwrap_or_default();
                let at = (x + 2, y + PREVIEW.1 - 50);
                widget::badge(scene, id, at, about::icon(card.meta));
            },
            (Tile::Doc(card), true) => {
                let id = Id::Doc(card.doc);
                row(scene, id, area, card.meta, &[], card.mini.clone());
                tick(scene, id, card.chosen, (area, (1, 21)));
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

/// Adds the space `nest` as a tile at the top left of `area`: a tray with the
/// documents opened last in it, two by two, its name, and how many there are.
fn folder(scene: &mut Scene<Id>, nest: &Nest<'_>, area: Area) {
    let id = Id::Space(nest.id);
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let tray = Area::sized(x, y, PREVIEW.0, PREVIEW.1);
    scene.push(id, tray, Look::fill(GROUND, TRAY));
    let count = [select::counted(nest.count)];
    widget::caption(scene, id, (x, y), (nest.name, None, &count));
    let (wide, tall) = QUARTER;
    let (over, under) = (
        (PREVIEW.0 - 2 * wide) / 3,
        (PREVIEW.1 - 2 * tall) / 3,
    );
    nest.minis
        .iter()
        .zip(0..4)
        .for_each(|(mini, n)| {
            let x = x + over + n % 2 * (wide + over);
            let y = y + under + n / 2 * (tall + under);
            let frame = Area::sized(x, y, wide, tall);
            let face = match mini {
                Some(mini) => Look::Image(mini.clone()),
                None => Look::fill(PAPER, RADIUS_S),
            };
            scene.push(id, frame, face);
        });
    tick(scene, id, nest.chosen, (area, (THUMB.0 - 52, 12)));
}

/// Adds the space `nest` as a row in `area`: a tray with as many pages in it as
/// it has documents, up to four, its name, and how many those are.
fn shelved(scene: &mut Scene<Id>, nest: &Nest<'_>, area: Area) {
    let id = Id::Space(nest.id);
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let (width, _) = area.size();
    let (wide, tall) = MINI;
    let tray = Area::sized(x, y + 20, wide, tall);
    scene.push(id, tray, Look::fill(GROUND, RADIUS_L));
    let (page, gap) = ((24, 32), (8, 11));
    (0..nest.count.min(4) as i32).for_each(|n| {
        let x = x + gap.0 + n % 2 * (page.0 + gap.0);
        let y = y + 20 + gap.1 + n / 2 * (page.1 + gap.1);
        let area = Area::sized(x, y, page.0, page.1);
        scene.push(id, area, Look::fill(PAPER, 3.0));
    });
    let count = select::counted(nest.count);
    let side = widget::measure(&count, SMALL);
    let middle = y + 20 + tall / 2;
    let left = x + wide + 32;
    let name = Area::sized(left, middle - 18, width - wide - 64 - side, 36);
    widget::text(
        scene,
        id,
        name,
        nest.name,
        BODY_STRONG,
        TEXT_PRIMARY,
    );
    let facts = Area::sized(x + width - side, middle - 16, side, 32);
    widget::text(scene, id, facts, &count, SMALL, TEXT_SECONDARY);
    scene.target(id, Area::sized(x, y, width, RESULT - 8));
    tick(scene, id, nest.chosen, (area, (1, 21)));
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

    /// The section at place `n` of `shelves`, showing 14 documents.
    fn shown(shelves: &Shelves, n: usize) -> Scene<Id> {
        let meta = Meta::new("Note".into(), Stamp(1));
        let cards: Vec<Tile> = (0..14)
            .map(|n| Card {
                doc: DocID::new([n; 16]),
                preview: None,
                chosen: None,
                meta: &meta,
                mini: None,
            })
            .map(Tile::Doc)
            .collect();
        let mut scene = Scene::new();
        let (plots, _) = plots(shelves, (1620, 2160));
        view(&mut scene, &plots[n], &cards, false);
        scene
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
            let mut scene = Scene::new();
            let area = Area::sized(0, 0, 1620, 2160);
            let shelves = Shelves::default();
            let (plots, _) = plots(&shelves, area.size());
            view(&mut scene, &plots[0], &[Tile::Doc(card)], false);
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
                    assert_eq!(grid.fits.0, *across);
                    let (left, _, right, _) = plot.area.bounds().unwrap();
                    let place = |n| {
                        grid.place(n)
                            .unwrap()
                            .bounds()
                            .unwrap()
                    };
                    assert_eq!(place(0).0 - left, 60, "a margin");
                    let end = right - place(across - 1).2;
                    assert!((60..64).contains(&end), "the same: {end}");
                    let apart = place(1).0 - place(0).2;
                    assert!(apart >= 58, "nothing crowds: {apart}");
                });
            });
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
