//! # Destinations Module
//!
//! The card a source region's tab opens when several links lead there: one
//! row per destination, newest first, with the title of the document that
//! holds it over where in it and when it was taken, anchored under the tab.
//! Past five rows the card pages, with a pager at its foot. Tapping a row
//! goes there; a tap outside closes the card.

use std::hash::Hash;

use stepanova_core::link::Key;
use stepanova_ui::geom::Area;
use stepanova_ui::list;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::CAPTION;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;

/* CONSTANTS */

const PAGER: i32 = 58;
const RIGHT: i32 = 32;
const LEFT: i32 = 20;
const ROW: i32 = 99;
const PAD: i32 = 12;
const GAP: i32 = 16;
const PAGE: usize = 5;
const RULE: i32 = 2;

/* ENUMERATIONS */

/// The widgets of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The destination at this place, newest first.
    Row(usize),
    /// A page, to turn to.
    Turn(usize),
    /// Everything outside the card.
    Outside,
    /// The card itself.
    Card,
}

/* API STRUCTURES */

/// The card's own state: the key of the region whose destinations it
/// lists, and the page on view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Destinations {
    pub(crate) page: usize,
    pub(crate) key: Key,
}

/// A destination as the card shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    /// The title of the document holding it.
    pub(crate) title: String,
    /// Where in it and when, as one line.
    pub(crate) line: String,
}

/* IMPLEMENTATIONS */

impl Destinations {
    /// The card for the region under `key`, on its first page.
    pub(crate) fn new(key: Key) -> Self {
        Self { key, page: 0 }
    }

    /// Adds the card listing `rows` on a `size` screen, its top right
    /// under the tab whose bottom right is at `tab`, raised as far as it
    /// must be to stay on the screen.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        size: (i32, i32),
        tab: (i32, i32),
        rows: &[Row],
    ) {
        let (shown, (page, pages)) = list::page(rows, PAGE, self.page);
        let paged = pages > 1;
        let wide = shown
            .iter()
            .map(|row| {
                let title = widget::measure(&row.title, BODY_STRONG);
                title.max(widget::measure(&row.line, CAPTION))
            })
            .max()
            .unwrap_or(0);
        let width = (LEFT + wide + RIGHT).min(size.0 - 2 * GAP);
        let foot = if paged { RULE + PAGER } else { 0 };
        let count = shown.len() as i32;
        let height = 2 * PAD + count * ROW + (count - 1).max(0) * RULE + foot;
        let x = (tab.0 - width).clamp(GAP, (size.0 - width - GAP).max(GAP));
        let y = (tab.1 + GAP)
            .min(size.1 - height - GAP)
            .max(GAP);
        let card = Area::sized(x, y, width, height);
        widget::modal(scene, size, (Id::Outside, Id::Card), card);
        shown
            .iter()
            .enumerate()
            .for_each(|(n, row)| {
                let top = y + PAD + n as i32 * (ROW + RULE);
                if n > 0 {
                    let rule = Area::sized(x, top - RULE, width, RULE);
                    widget::divider(scene, Id::Card, rule);
                }
                let id = Id::Row(page * PAGE + n);
                line(scene, id, (x, top, width), row);
            });
        if paged {
            let top = y + PAD + count * ROW + (count - 1) * RULE;
            let rule = Area::sized(x, top, width, RULE);
            widget::divider(scene, Id::Card, rule);
            let at = (x + width / 2, top + RULE);
            let ids = (Id::Card, Id::Turn);
            widget::pager(scene, ids, at, (page, pages));
        }
    }
}

/* Utilities for Destinations */

/// Adds `row` as widget `id`, a row `width` wide from `(x, top)`.
fn line(
    scene: &mut Scene<Id>,
    id: Id,
    (x, top, width): (i32, i32, i32),
    row: &Row,
) {
    let title = Area::sized(x + LEFT, top + 16, width - LEFT - RIGHT, 36);
    let below = Area::sized(x + LEFT, top + 56, width - LEFT - RIGHT, 27);
    widget::text(
        scene,
        id,
        title,
        &row.title,
        BODY_STRONG,
        TEXT_PRIMARY,
    );
    widget::text(
        scene,
        id,
        below,
        &row.line,
        CAPTION,
        TEXT_SECONDARY,
    );
    scene.target(id, Area::sized(x, top, width, ROW));
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::glyph::GlyphID;
    use stepanova_core::hash::DocID;
    use stepanova_core::hash::Hash;

    fn rows(count: usize) -> Vec<Row> {
        (0..count)
            .map(|n| Row {
                title: format!("Note {n}"),
                line: "Note · today".into(),
            })
            .collect()
    }

    #[test]
    fn five_rows_a_page_and_the_pager_turns() {
        let key = Key {
            sel: Hash::of(b"sel"),
            doc: DocID::new([1; 16]),
            leaf: GlyphID::ROOT,
        };
        let mut card = Destinations::new(key);
        let rows = rows(7);
        let view = |card: &Destinations| {
            let mut scene: Scene<Id> = Scene::new();
            card.view(&mut scene, (1620, 2160), (1200, 600), &rows);
            scene
        };
        let scene = view(&card);
        assert!(scene.find(Id::Row(4)).is_some());
        assert!(scene.find(Id::Row(5)).is_none(), "five a page");
        assert!(
            scene.find(Id::Turn(0)).is_none(),
            "nothing before"
        );
        card.page = 1;
        let scene = view(&card);
        assert!(scene.find(Id::Row(6)).is_some());
        assert!(scene.find(Id::Turn(2)).is_none(), "nothing after");
    }

    #[test]
    fn the_card_of_a_tab_low_on_the_screen_stays_on_it() {
        let key = Key {
            sel: Hash::of(b"sel"),
            doc: DocID::new([1; 16]),
            leaf: GlyphID::ROOT,
        };
        let card = Destinations::new(key);
        let rows = rows(7);
        let mut scene: Scene<Id> = Scene::new();
        card.view(&mut scene, (1620, 2160), (1200, 1900), &rows);
        let last = scene
            .find(Id::Row(4))
            .expect("the fifth row");
        let next = scene
            .find(Id::Turn(1))
            .expect("the pager");
        assert!(last.y < 2160, "the fifth row is at y {}", last.y);
        assert!(next.y < 2160, "the pager is at y {}", next.y);
    }

    #[test]
    fn the_way_back_is_from_the_page_shown_once_destinations_went() {
        let mut card = Destinations::new(Key {
            sel: Hash::of(b"sel"),
            doc: DocID::new([1; 16]),
            leaf: GlyphID::ROOT,
        });
        card.page = 2;
        let mut scene: Scene<Id> = Scene::new();
        card.view(&mut scene, (1620, 2160), (1200, 600), &rows(6));
        assert!(
            scene.find(Id::Row(5)).is_some(),
            "the last there is"
        );
        assert!(
            scene.find(Id::Turn(0)).is_some(),
            "and the way back"
        );
    }
}
