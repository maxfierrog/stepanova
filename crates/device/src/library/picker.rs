//! # Picker Module
//!
//! The document picker: a full screen headed "New", with one band per kind
//! of document, notes then AI sessions, a line between. Each band starts
//! with its Blank tile. A swipe in from the left edge leaves it.

use std::hash::Hash;

use crate::ui::geom::Area;
use crate::ui::scene::Scene;
use crate::ui::token::HEADING;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TITLE;
use crate::ui::widget;

/* CONSTANTS */

const MARGIN: i32 = 60;

/* ENUMERATIONS */

/// The widgets of the picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A new AI session.
    Session,
    /// A new blank note.
    Blank,
    /// Everything else.
    Page,
}

/* IMPLEMENTATIONS */

/// Adds the picker on a `size` screen.
pub(crate) fn view<I>(scene: &mut Scene<I>, size: (i32, i32))
where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = Id::Page.into();
    let title = Area::sized(MARGIN, 60, size.0 / 2, 53);
    widget::text(scene, id, title, "New", TITLE, TEXT_PRIMARY);
    let band = Area::sized(MARGIN, 185, size.0 / 2, 41);
    widget::text(scene, id, band, "Note", HEADING, TEXT_PRIMARY);
    widget::tile(scene, Id::Blank.into(), (MARGIN, 269), "Blank");
    widget::divider(scene, id, Area::sized(0, 1147, size.0, 2));
    let band = Area::sized(MARGIN, 1201, size.0 / 2, 41);
    widget::text(
        scene,
        id,
        band,
        "AI session",
        HEADING,
        TEXT_PRIMARY,
    );
    widget::tile(scene, Id::Session.into(), (MARGIN, 1285), "Blank");
    scene.hole(Area::sized(0, 0, size.0, size.1));
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::ui::geom::Point;

    #[test]
    fn each_band_starts_with_its_blank_tile() {
        let mut scene: Scene<Id> = Scene::new();
        view(&mut scene, (1620, 2160));
        assert_eq!(scene.hit(Point::new(200, 500)), Some(Id::Blank));
        assert_eq!(
            scene.hit(Point::new(200, 1500)),
            Some(Id::Session)
        );
        assert_eq!(scene.hit(Point::new(1552, 84)), None, "no close");
        assert_eq!(scene.hit(Point::new(800, 900)), None);
    }
}
