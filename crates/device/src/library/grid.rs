//! # Grid Module
//!
//! The library: the documents on the tablet as thumbnails in a grid under
//! the section's title, or, while there are none, the empty state with a
//! page peeking in from the right edge, where new documents come from. The
//! whole screen is chrome, so the pen only taps here.

use stepanova_core::hash::DocID;

use std::hash::Hash;

use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::scene::Picture;
use crate::ui::scene::Scene;
use crate::ui::token::HEADING;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::widget;
use crate::ui::widget::THUMB;

/* CONSTANTS */

const MARGIN: i32 = 60;
const GAP: (i32, i32) = (40, 73);
const TOP: i32 = 149;

/* ENUMERATIONS */

/// The widgets of the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A document's thumbnail.
    Doc(DocID),
    /// Everything else.
    Grid,
}

/* API STRUCTURES */

/// What a thumbnail shows of a document.
#[derive(Clone, Debug)]
pub(crate) struct Card {
    pub(crate) preview: Option<Picture>,
    /// In multiselect, whether the document is selected.
    pub(crate) chosen: Option<bool>,
    pub(crate) title: String,
    pub(crate) date: String,
    pub(crate) locked: bool,
    pub(crate) doc: DocID,
}

/* IMPLEMENTATIONS */

/// Adds the library showing `cards`, in order, on a `size` screen.
pub(crate) fn view<I>(scene: &mut Scene<I>, size: (i32, i32), cards: &[Card])
where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = Id::Grid.into();
    let heading = Area::sized(MARGIN, 61, size.0 / 2, 41);
    widget::text(
        scene,
        id,
        heading,
        "All documents",
        HEADING,
        TEXT_PRIMARY,
    );
    if cards.is_empty() {
        widget::empty(scene, id, size);
        widget::peek(scene, id, size);
    }
    cards
        .iter()
        .enumerate()
        .filter_map(|(n, card)| Some((card, place(n, size)?)))
        .for_each(|(card, area)| {
            let (x, y, _, _) = area.bounds().unwrap_or_default();
            let lines = (card.title.as_str(), card.date.as_str());
            let preview = card.preview.clone();
            let id = Id::Doc(card.doc).into();
            widget::thumbnail(scene, id, (x, y), preview, lines);
            if card.locked {
                widget::badge(scene, id, (x + 12, y + 12), Icon::Lock);
            }
            if let Some(on) = card.chosen {
                let tick = Area::sized(x + THUMB.0 - 52, y + 12, 40, 40);
                widget::checkbox(scene, id, tick, on);
            }
        });
    scene.hole(Area::sized(0, 0, size.0, size.1));
}

/// How many thumbnails a row holds, and how many rows a `size` screen
/// shows.
pub(crate) fn fits(size: (i32, i32)) -> (usize, usize) {
    let columns = (size.0 - 2 * MARGIN + GAP.0) / (THUMB.0 + GAP.0);
    let rows = (size.1 - TOP - THUMB.1) / (THUMB.1 + GAP.1) + 1;
    let count = |n: i32| usize::try_from(n).unwrap_or(0);
    (count(columns), count(rows))
}

/// The height of a row of thumbnails, gap included.
pub(crate) const ROW: i32 = THUMB.1 + GAP.1;

/// Where the thumbnail at position `n` sits on a `size` screen, if it fits.
pub(crate) fn place(n: usize, size: (i32, i32)) -> Option<Area> {
    let columns = (size.0 - 2 * MARGIN + GAP.0) / (THUMB.0 + GAP.0);
    let rows = (size.1 - TOP - THUMB.1) / (THUMB.1 + GAP.1) + 1;
    let n = i32::try_from(n).ok()?;
    if columns <= 0 || n >= columns * rows {
        return None;
    }
    let (row, column) = (n / columns, n % columns);
    let x = MARGIN + column * (THUMB.0 + GAP.0);
    let y = TOP + row * (THUMB.1 + GAP.1);
    Some(Area::sized(x, y, THUMB.0, THUMB.1))
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::ui::geom::Point;

    fn card(n: u8) -> Card {
        Card {
            date: "Created 20 Dec 2026".into(),
            doc: DocID::new([n; 16]),
            title: n.to_string(),
            preview: None,
            locked: false,
            chosen: None,
        }
    }

    fn doc(n: u8) -> Option<Id> {
        Some(Id::Doc(DocID::new([n; 16])))
    }

    #[test]
    fn thumbnails_fill_a_four_column_grid() {
        let cards: Vec<Card> = (0..14).map(card).collect();
        let mut scene: Scene<Id> = Scene::new();
        view(&mut scene, (1620, 2160), &cards);
        assert_eq!(scene.hit(Point::new(100, 200)), doc(0));
        assert_eq!(scene.hit(Point::new(1300, 200)), doc(3));
        assert_eq!(scene.hit(Point::new(100, 900)), doc(4));
        assert_eq!(scene.hit(Point::new(1300, 1600)), doc(11));
        assert_eq!(scene.hit(Point::new(420, 200)), None);
        assert_eq!(scene.holes(), &[Area::sized(0, 0, 1620, 2160)]);
    }

    #[test]
    fn an_empty_library_says_so() {
        let mut scene: Scene<Id> = Scene::new();
        view(&mut scene, (1620, 2160), &[]);
        assert!(scene.nodes().len() > 3);
        assert_eq!(scene.hit(Point::new(800, 1000)), None);
    }
}
