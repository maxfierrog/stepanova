//! # Picker Module
//!
//! The document picker: a full screen headed "New", with one band per kind
//! of document, notes then AI sessions, a line between: one above the other,
//! or side by side on a screen wider than it is high. Each band starts with
//! its Blank tile, and goes on with the templates of its kind, by title: a
//! tap begins a copy of one, and holding one opens it itself. What a band
//! has no room for is on its next pages. A button at the top makes a space in
//! the one the library is at. A swipe in from the left edge leaves the picker.

use std::hash::Hash;

use stepanova_core::hash::DocID;
use stepanova_ui::geom::Area;
use stepanova_ui::list;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TITLE;
use stepanova_ui::widget;

use crate::library::grid::Card;
use crate::library::grid::Grid;
use crate::library::grid::thumbnail;

/* CONSTANTS */

const MARGIN: i32 = 60;
/// How far down a band its room starts, and how far down that its heading.
const TOP: i32 = 124;
const HEAD: i32 = 61;
/// What the button that makes a space says, and how far down it is.
const SPACE: &str = "Space";
const ASIDE: i32 = 72;
/// Half the width a band's pager takes.
const PAGER: i32 = 130;

/* ENUMERATIONS */

/// The widgets of the picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A page of a band, to turn to.
    Turn(Band, usize),
    /// A copy of a template.
    Template(DocID),
    /// Something new and blank.
    Blank(Band),
    /// A new space.
    Space,
    /// Everything else.
    Page,
}

/// A kind of document to begin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Band {
    /// AI sessions.
    Session,
    /// Everything else, to write on.
    Note,
}

/* API STRUCTURES */

/// Which page of each band is on view, from 0.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Picker {
    sessions: usize,
    notes: usize,
}

/// The templates each band shows.
pub(crate) struct Templates<'a> {
    pub(crate) sessions: Vec<Card<'a>>,
    pub(crate) notes: Vec<Card<'a>>,
}

/* IMPLEMENTATIONS */

impl Picker {
    /// Turns to page `page` of `band`.
    pub(crate) fn turn(&mut self, band: Band, page: usize) {
        match band {
            Band::Session => self.sessions = page,
            Band::Note => self.notes = page,
        }
    }

    /// Adds the picker, offering `templates`, on a `size` screen.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        size: (i32, i32),
        templates: &Templates<'_>,
    ) {
        let (w, h) = size;
        let id = Id::Page;
        let title = Area::sized(MARGIN, 60, w / 2, 53);
        widget::text(scene, id, title, "New", TITLE, TEXT_PRIMARY);
        let at = (w - MARGIN - widget::breadth(SPACE), ASIDE);
        widget::button(scene, Id::Space, at, SPACE);
        let (line, notes, sessions) = match w > h {
            true => (
                Area::sized(w / 2, 185, 2, h - 185),
                Area::sized(0, 0, w / 2, h),
                Area::sized(w / 2, 0, w / 2, h),
            ),
            false => (
                Area::sized(0, 1147, w, 2),
                Area::sized(0, 0, w, 1147),
                Area::sized(0, 1016, w, h - 1016),
            ),
        };
        widget::divider(scene, id, line);
        let (note, ais) = ((Band::Note, "Note"), (Band::Session, "AIS"));
        shelve(scene, notes, note, (&templates.notes, self.notes));
        let shown = (&templates.sessions[..], self.sessions);
        shelve(scene, sessions, ais, shown);
    }
}

/// Adds `band` in `area` under its `name`: its Blank tile, page `page` of
/// `templates`, or the last there is, and a pager if there are more.
fn shelve(
    scene: &mut Scene<Id>,
    area: Area,
    (band, name): (Band, &str),
    (templates, page): (&[Card<'_>], usize),
) {
    let (left, top, _, _) = area.bounds().unwrap_or_default();
    let (wide, tall) = area.size();
    let (x, y) = (left + MARGIN, top + TOP);
    let room = Area::sized(x, y, wide - 2 * MARGIN, tall - TOP);
    let grid = Grid::within(room, false, 0);
    let heading = Area::sized(x, y + HEAD, room.size().0 / 2, 41);
    let id = Id::Page;
    widget::text(scene, id, heading, name, HEADING, TEXT_PRIMARY);
    let (across, down) = grid.fits;
    let some = (across * down).max(2) - 1;
    let (shown, turned) = list::page(templates, some, page);
    let mut places = grid
        .shown(0, shown.len() + 1)
        .into_iter()
        .map(|(_, area)| area);
    if let Some((x, y, _, _)) = places
        .next()
        .and_then(|at| at.bounds())
    {
        widget::tile(scene, Id::Blank(band), (x, y), "Blank");
    }
    shown
        .iter()
        .zip(places)
        .for_each(|(card, area)| {
            let id = Id::Template(card.doc);
            thumbnail(scene, id, (card, &[]), area);
        });
    let at = (x + room.size().0 - PAGER, y + HEAD - 14);
    let turn = |page| Id::Turn(band, page);
    widget::pager(scene, (id, turn), at, turned);
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::meta::Meta;
    use stepanova_core::version::Stamp;
    use stepanova_ui::geom::Point;

    fn doc(n: u8) -> DocID {
        DocID::new([n; 16])
    }

    /// The picker showing `picker` on a `size` screen, with `count`
    /// templates of notes and one of a session.
    fn shown(
        picker: Picker,
        size: (i32, i32),
        count: u8,
    ) -> impl Fn(i32, i32) -> Option<Id> {
        let meta = Meta::new("Weekly".into(), Stamp(1));
        let card = |n| Card {
            doc: doc(n),
            preview: None,
            chosen: None,
            meta: &meta,
            mini: None,
        };
        let templates = Templates {
            notes: (1..=count).map(card).collect(),
            sessions: vec![card(99)],
        };
        let mut scene: Scene<Id> = Scene::new();
        picker.view(&mut scene, size, &templates);
        move |x, y| scene.hit(Point::new(x, y))
    }

    #[test]
    fn each_band_starts_with_its_blank_tile() {
        let hit = shown(Picker::default(), (1620, 2160), 0);
        assert_eq!(hit(200, 500), Some(Id::Blank(Band::Note)));
        assert_eq!(hit(200, 1500), Some(Id::Blank(Band::Session)));
        assert_eq!(hit(1500, 94), Some(Id::Space), "and no close");
        assert_eq!(hit(800, 500), None, "and nothing more");
        let wide = shown(Picker::default(), (2160, 1620), 0);
        assert_eq!(wide(200, 500), Some(Id::Blank(Band::Note)));
        let session = wide(1280, 500);
        assert_eq!(
            session,
            Some(Id::Blank(Band::Session)),
            "beside it"
        );
    }

    #[test]
    fn templates_go_on_from_it_in_the_band_of_their_kind() {
        let hit = shown(Picker::default(), (1620, 2160), 3);
        assert_eq!(hit(600, 500), Some(Id::Template(doc(1))));
        assert_eq!(hit(1400, 500), Some(Id::Template(doc(3))));
        assert_eq!(hit(600, 1500), Some(Id::Template(doc(99))));
        assert_eq!(hit(1490, 200), None, "no pager for one page");
        let wide = shown(Picker::default(), (2160, 1620), 3);
        assert_eq!(wide(800, 500), Some(Id::Template(doc(1))));
        assert_eq!(wide(200, 1200), Some(Id::Template(doc(2))));
        assert_eq!(wide(1900, 500), Some(Id::Template(doc(99))));
    }

    #[test]
    fn a_band_too_full_for_its_room_has_pages() {
        let mut picker = Picker::default();
        let screen = (1620, 2160);
        let next = |picker| {
            let hit = shown(picker, screen, 7);
            let found = (1300..1600).rev().find_map(|x| {
                let id = hit(x, 205)?;
                matches!(id, Id::Turn(..)).then_some(id)
            });
            (found, hit(600, 500), hit(1000, 500))
        };
        let (turn, first, _) = next(picker);
        assert_eq!(turn, Some(Id::Turn(Band::Note, 1)));
        assert_eq!(first, Some(Id::Template(doc(1))));
        picker.turn(Band::Note, 1);
        assert_eq!(next(picker).1, Some(Id::Template(doc(4))));
        picker.turn(Band::Note, 2);
        let (turn, first, second) = next(picker);
        assert_eq!(first, Some(Id::Template(doc(7))));
        assert_eq!(second, None, "the last");
        assert_eq!(
            turn,
            Some(Id::Turn(Band::Note, 1)),
            "and back only"
        );
        let gone = shown(picker, screen, 2);
        assert_eq!(gone(600, 500), Some(Id::Template(doc(1))));
    }
}
