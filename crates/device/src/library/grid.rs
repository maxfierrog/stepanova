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

use std::hash::Hash;

use crate::library::about;
use crate::library::plots::Plot;
use crate::library::search::RESULT;
use crate::library::search::row;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::scene::Picture;
use crate::ui::scene::Scene;
use crate::ui::token::HEADING;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::widget;
use crate::ui::widget::PREVIEW;
use crate::ui::widget::THUMB;

/* CONSTANTS */

/// The least gaps between thumbnails, across and down: across, they are
/// spread from one margin to the other.
const GAP: (i32, i32) = (56, 72);
/// How far down a section its documents start.
const TOP: i32 = 149;

/* ENUMERATIONS */

/// The widgets of the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A document.
    Doc(DocID),
    /// Everything else.
    Blank,
}

/* API STRUCTURES */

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

/// Adds the section of `plot` showing `cards`, in order, the page peeking
/// in if it is `whole` library.
pub(crate) fn view<I>(
    scene: &mut Scene<I>,
    plot: &Plot<'_>,
    cards: &[Card<'_>],
    whole: bool,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = Id::Blank.into();
    let (x, y, _, _) = plot
        .inner
        .bounds()
        .unwrap_or_default();
    let heading = Area::sized(x, y + 61, plot.inner.size().0, 41);
    let title = &plot.section.title;
    widget::text(scene, id, heading, title, HEADING, TEXT_PRIMARY);
    if cards.is_empty() {
        widget::empty(scene, id, plot.area);
    }
    if cards.is_empty() && whole {
        widget::peek(scene, id, plot.area.size());
    }
    let grid = Grid::of(plot);
    cards
        .iter()
        .enumerate()
        .filter_map(|(n, card)| Some((card, grid.place(n)?)))
        .for_each(|(card, area)| match grid.rows {
            false => {
                let id = Id::Doc(card.doc).into();
                let under = about::credits(card.meta, PREVIEW.0);
                thumbnail(scene, id, (card, &under), area);
            },
            true => {
                let id = Id::Doc(card.doc).into();
                row(scene, id, area, card.meta, &[], card.mini.clone());
                let (x, y, _, _) = area.bounds().unwrap_or_default();
                if let Some(on) = card.chosen {
                    let tick = Area::sized(x + 1, y + 21, 40, 40);
                    widget::checkbox(scene, id, tick, on);
                }
            },
        });
}

/* Utilities for view */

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
    let words = (meta.title.as_str(), under);
    widget::thumbnail(scene, id, (x, y), card.preview.clone(), words);
    let away = match meta.home {
        Home::Wanted => Some(Icon::Sync),
        Home::Server => Some(Icon::Server),
        Home::Device => None,
    };
    [
        meta.news.then_some(Icon::Agent),
        meta.locked.then_some(Icon::Lock),
        away,
    ]
    .into_iter()
    .flatten()
    .zip(0..)
    .for_each(|(icon, n)| {
        let told = icon == Icon::Agent;
        widget::badge(scene, id, (x + 12 + 56 * n, y + 12), (icon, told));
    });
    if let Some(on) = card.chosen {
        let tick = Area::sized(x + THUMB.0 - 52, y + 12, 40, 40);
        widget::checkbox(scene, id, tick, on);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::shelves::Shelves;
    use stepanova_core::version::Stamp;

    use crate::library::plots::plots;
    use crate::ui::geom::Point;

    fn doc(n: u8) -> Option<Id> {
        Some(Id::Doc(DocID::new([n; 16])))
    }

    /// The section at place `n` of `shelves`, showing 14 documents.
    fn shown(shelves: &Shelves, n: usize) -> Scene<Id> {
        let meta = Meta::new("Note".into(), Stamp(1));
        let cards: Vec<Card> = (0..14)
            .map(|n| Card {
                doc: DocID::new([n; 16]),
                preview: None,
                chosen: None,
                meta: &meta,
                mini: None,
            })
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
