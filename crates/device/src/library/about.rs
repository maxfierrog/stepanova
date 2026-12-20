//! # About Module
//!
//! The About card: a floating card over the library that hangs from the one
//! selected document's thumbnail, below it or above it when there is no
//! room, centred on it but not aligned to the grid. It shows the title, a
//! close button, and read-only facts. A thin white margin stops the
//! thumbnails beneath short of its border; there are no shadows. Closing it,
//! or tapping outside, returns to multiselect.

use std::hash::Hash;

use stepanova_core::meta::Meta;

use crate::os::clock::day;

use crate::ui::geom::Area;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::SMALL;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::widget;

/* CONSTANTS */

const KNOCKOUT: i32 = 14;
const MARGIN: i32 = 60;
const WIDTH: i32 = 1060;
const HANG: i32 = 24;

/* ENUMERATIONS */

/// The widgets of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// Everything outside the card.
    Outside,
    Close,
    /// The card itself.
    Card,
}

/* API STRUCTURES */

/// What the card says about a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct About {
    /// Lines of facts, each a few joined by middle dots.
    pub(crate) facts: Vec<String>,
    pub(crate) title: String,
}

/* IMPLEMENTATIONS */

/// Adds the card for `about`, hanging from the thumbnail at `thumb`, on a
/// `size` screen.
pub(crate) fn view<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    thumb: Area,
    about: &About,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    scene.target(
        Id::Outside.into(),
        Area::sized(0, 0, size.0, size.1),
    );
    let id = Id::Card.into();
    let card = place(size, thumb, about.facts.len());
    let (x, y, _, _) = card.bounds().unwrap_or_default();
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
    let title = Area::sized(x + 40, y + 30, WIDTH - 136, 53);
    let look = Look::Label {
        text: about.title.clone(),
        color: TEXT_PRIMARY,
        align: Align::Start,
        kind: TITLE,
    };
    scene.push(id, title, look);
    let close = (x + WIDTH - 24 - widget::CLOSE, y + 28);
    widget::close(scene, Id::Close.into(), close);
    let rule = Area::sized(x + 40, y + 116, WIDTH - 64, 2);
    widget::divider(scene, id, rule);
    about
        .facts
        .iter()
        .zip((0..).map(|n| y + 150 + 39 * n))
        .for_each(|(line, top)| {
            let look = Look::Label {
                color: TEXT_SECONDARY,
                text: line.clone(),
                align: Align::Start,
                kind: SMALL,
            };
            scene.push(id, Area::sized(x + 40, top, WIDTH - 64, 31), look);
        });
}

/* Utilities for view */

/// The card's area: below the thumbnail, or above it when there is no
/// room, centred on it within the screen's margins.
fn place(size: (i32, i32), thumb: Area, lines: usize) -> Area {
    let height = 182 + 39 * lines as i32;
    let (x0, y0, x1, y1) = thumb.bounds().unwrap_or_default();
    let centre = (x0 + x1 + 1) / 2;
    let x = (centre - WIDTH / 2).clamp(MARGIN, size.0 - MARGIN - WIDTH);
    let below = y1 + 1 + HANG;
    let y = match below + height + HANG <= size.1 {
        true => below,
        false => y0 - HANG - height,
    };
    Area::sized(x, y, WIDTH, height)
}

/// What the card says of a document: its kind and size, then its dates.
pub(crate) fn facts(meta: &Meta) -> [String; 2] {
    let kind = format!("{} · On device", kind(meta));
    let dates = format!(
        "{} {} · Opened {}",
        made(meta),
        day(meta.created),
        day(meta.opened)
    );
    [kind, dates]
}

/// A document in one line, for a list: its kind and size, and when it
/// was made.
pub(crate) fn summary(meta: &Meta) -> String {
    format!(
        "{} · {} {}",
        kind(meta),
        made(meta),
        day(meta.created)
    )
}

/// How a document came to be: added, for a file, or created, for a note.
pub(crate) fn made(meta: &Meta) -> &'static str {
    match meta.pages {
        Some(_) => "Added",
        None => "Created",
    }
}

/// A document's kind and size.
fn kind(meta: &Meta) -> String {
    match meta.pages {
        Some(1) => "PDF · 1 page".to_owned(),
        Some(n) => format!("PDF · {n} pages"),
        None => "Note".to_owned(),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::ui::geom::Point;

    fn about() -> About {
        About {
            facts: vec!["Note · On device".into(), "Created 20 Dec".into()],
            title: "Note, 20 Dec 2026".into(),
        }
    }

    #[test]
    fn the_card_hangs_below_its_thumbnail_and_above_near_the_bottom() {
        let thumb = Area::sized(445, 149, 345, 617);
        let card = place((1620, 2160), thumb, 2);
        assert_eq!(card.bounds().map(|b| b.1), Some(790));
        let low = Area::sized(445, 1529, 345, 617);
        let card = place((1620, 2160), low, 2);
        assert!(
            card.bounds()
                .is_some_and(|b| b.3 <= 1529)
        );
    }

    #[test]
    fn taps_close_the_card_or_land_on_it() {
        let mut scene: Scene<Id> = Scene::new();
        let thumb = Area::sized(445, 149, 345, 617);
        view(&mut scene, (1620, 2160), thumb, &about());
        let hit = |x, y| scene.hit(Point::new(x, y));
        assert_eq!(hit(100, 100), Some(Id::Outside));
        assert_eq!(hit(600, 900), Some(Id::Card));
        let (x, y, _, _) = place((1620, 2160), thumb, 2)
            .bounds()
            .unwrap();
        assert_eq!(hit(x + WIDTH - 52, y + 56), Some(Id::Close));
    }
}
