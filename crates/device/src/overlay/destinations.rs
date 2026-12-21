//! # Destinations Module
//!
//! The card a source region's tab opens when several links lead there: one
//! row per destination, newest first, with the title of the document that
//! holds it over where in it and when it was taken, anchored under the tab.
//! Past five rows the card pages, with a pager at its foot. Tapping a row
//! goes there; a tap outside closes the card.

use std::hash::Hash;

use stepanova_core::link::Key;

use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::CAPTION;
use crate::ui::token::ICON_DEFAULT;
use crate::ui::token::ICON_MUTED;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::widget;

/* CONSTANTS */

const PAGER: i32 = 58;
const RIGHT: i32 = 32;
const LEFT: i32 = 20;
const ROW: i32 = 99;
const PAD: i32 = 12;
const GAP: i32 = 16;
const PAGE: usize = 5;
const ARROW: i32 = 34;
const RULE: i32 = 2;

/* ENUMERATIONS */

/// The widgets of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The destination at this place, newest first.
    Row(usize),
    /// The pager's way to the page before.
    Previous,
    /// The pager's way to the page after.
    Next,
    /// Everything outside the card.
    Outside,
    /// The card itself.
    Card,
}

/// What a tap on the card asks of the note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    /// Go to the destination at this place.
    Go(usize),
    /// Close the card.
    Close,
    Nothing,
}

/* API STRUCTURES */

/// The card's own state: the key of the region whose destinations it
/// lists, and the page on view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Destinations {
    pub(crate) key: Key,
    page: usize,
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

    /// Applies a tap on `id`, with `count` destinations listed.
    pub(crate) fn tap(&mut self, id: Id, count: usize) -> Ask {
        let pages = count.div_ceil(PAGE);
        match id {
            Id::Row(n) => Ask::Go(n),
            Id::Previous => {
                self.page = self.page.saturating_sub(1);
                Ask::Nothing
            },
            Id::Next => {
                self.page = (self.page + 1).min(pages.saturating_sub(1));
                Ask::Nothing
            },
            Id::Outside => Ask::Close,
            Id::Card => Ask::Nothing,
        }
    }

    /// Adds the card listing `rows` on a `size` screen, its top right
    /// under the tab whose bottom right is at `tab`, raised as far as it
    /// must be to stay on the screen.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        size: (i32, i32),
        tab: (i32, i32),
        rows: &[Row],
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let pages = rows.len().div_ceil(PAGE);
        let page = self
            .page
            .min(pages.saturating_sub(1));
        let shown: Vec<(usize, &Row)> = rows
            .iter()
            .enumerate()
            .skip(page * PAGE)
            .take(PAGE)
            .collect();
        let paged = pages > 1;
        let wide = shown
            .iter()
            .map(|(_, row)| {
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
        widget::modal(
            scene,
            size,
            (Id::Outside.into(), Id::Card.into()),
            card,
        );
        shown
            .iter()
            .enumerate()
            .for_each(|(k, (n, row))| {
                let top = y + PAD + k as i32 * (ROW + RULE);
                if k > 0 {
                    let rule = Area::sized(x, top - RULE, width, RULE);
                    widget::divider(scene, Id::Card.into(), rule);
                }
                line(scene, Id::Row(*n).into(), (x, top, width), row);
            });
        if paged {
            let top = y + PAD + count * ROW + (count - 1) * RULE;
            let rule = Area::sized(x, top, width, RULE);
            widget::divider(scene, Id::Card.into(), rule);
            let at = (x + width / 2, top + RULE);
            pager(scene, at, (page, pages));
        }
    }
}

/* Utilities for Destinations */

/// Adds `row` as widget `id`, a row `width` wide from `(x, top)`.
fn line<I>(
    scene: &mut Scene<I>,
    id: I,
    (x, top, width): (i32, i32, i32),
    row: &Row,
) where
    I: Copy + Eq + Hash,
{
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

/// Adds the pager for page `page` of `pages`, centred on `at`, the top of
/// its row: the way back, "page / pages", the way on, each greyed at its
/// end.
fn pager<I>(scene: &mut Scene<I>, at: (i32, i32), (page, pages): (usize, usize))
where
    I: Copy + Eq + Hash + From<Id>,
{
    let label = format!("{} / {pages}", page + 1);
    let wide = widget::measure(&label, CAPTION);
    let (cx, top) = at;
    let arrow_y = top + 16;
    let text = Area::sized(cx - wide / 2, top + 16, wide, ARROW);
    let look = Look::label(&label, CAPTION, TEXT_PRIMARY, Align::Start);
    scene.push(Id::Card.into(), text, look);
    let ends = [
        (
            Id::Previous,
            Icon::Left,
            cx - wide / 2 - 40 - ARROW,
            page > 0,
        ),
        (
            Id::Next,
            Icon::Right,
            cx + wide / 2 + 40,
            page + 1 < pages,
        ),
    ];
    ends.into_iter()
        .for_each(|(id, icon, x, live)| {
            let area = Area::sized(x, arrow_y, ARROW, ARROW);
            let color = if live { ICON_DEFAULT } else { ICON_MUTED };
            scene.push(id.into(), area, Look::Icon { color, icon });
            if live {
                scene.target(id.into(), area.grow(12));
            }
        });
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
            scene.find(Id::Previous).is_none(),
            "nothing before"
        );
        assert_eq!(card.tap(Id::Next, rows.len()), Ask::Nothing);
        let scene = view(&card);
        assert!(scene.find(Id::Row(6)).is_some());
        assert!(scene.find(Id::Next).is_none(), "nothing after");
        assert_eq!(card.tap(Id::Row(6), rows.len()), Ask::Go(6));
        assert_eq!(card.tap(Id::Outside, rows.len()), Ask::Close);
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
            .find(Id::Next)
            .expect("the pager");
        assert!(last.y < 2160, "the fifth row is at y {}", last.y);
        assert!(next.y < 2160, "the pager is at y {}", next.y);
    }
}
