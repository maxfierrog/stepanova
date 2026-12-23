//! # Picker Module
//!
//! The document picker: a full screen headed "New", with one band per kind
//! of document, notes then AI sessions, a line between: one above the other,
//! or side by side on a screen wider than it is high. Each band starts with
//! its Blank tile, and goes on with the templates of its kind, by title: a
//! tap begins a copy of one, and holding one opens it itself. What a band
//! has no room for is on its next pages. A swipe in from the left edge
//! leaves the picker.

use std::hash::Hash;

use stepanova_core::hash::DocID;

use crate::library::grid::Card;
use crate::library::grid::Grid;
use crate::library::grid::thumbnail;
use crate::ui::geom::Area;
use crate::ui::scene::Scene;
use crate::ui::token::HEADING;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TITLE;
use crate::ui::widget;

/* CONSTANTS */

const MARGIN: i32 = 60;
/// How far down a band its room starts, and how far down that its heading.
const TOP: i32 = 124;
const HEAD: i32 = 61;
/// Half the width a band's pager takes.
const PAGER: i32 = 130;

/* ENUMERATIONS */

/// The widgets of the picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// Another page of a band.
    Turn(Band, Way),
    /// A copy of a template.
    Template(DocID),
    /// Something new and blank.
    Blank(Band),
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

/// Which way to turn a band's pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Way {
    /// To the page after.
    Next,
    /// To the page before.
    Back,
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
    /// Turns to another page of `band`, `way` from the one on view.
    pub(crate) fn turn(&mut self, band: Band, way: Way) {
        let page = match band {
            Band::Session => &mut self.sessions,
            Band::Note => &mut self.notes,
        };
        *page = match way {
            Way::Back => page.saturating_sub(1),
            Way::Next => *page + 1,
        };
    }

    /// Adds the picker, offering `templates`, on a `size` screen.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        size: (i32, i32),
        templates: &Templates<'_>,
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let (w, h) = size;
        let id = Id::Page.into();
        let title = Area::sized(MARGIN, 60, w / 2, 53);
        widget::text(scene, id, title, "New", TITLE, TEXT_PRIMARY);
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
        scene.hole(Area::sized(0, 0, w, h));
    }
}

/// Adds `band` in `area` under its `name`: its Blank tile, page `page` of
/// `templates`, or the last there is, and a pager if there are more.
fn shelve<I>(
    scene: &mut Scene<I>,
    area: Area,
    (band, name): (Band, &str),
    (templates, page): (&[Card<'_>], usize),
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let (left, top, _, _) = area.bounds().unwrap_or_default();
    let (wide, tall) = area.size();
    let (x, y) = (left + MARGIN, top + TOP);
    let room = Area::sized(x, y, wide - 2 * MARGIN, tall - TOP);
    let grid = Grid::within(room, false);
    let heading = Area::sized(x, y + HEAD, room.size().0 / 2, 41);
    let id = Id::Page.into();
    widget::text(scene, id, heading, name, HEADING, TEXT_PRIMARY);
    if let Some((x, y, _, _)) = grid
        .place(0)
        .and_then(|at| at.bounds())
    {
        widget::tile(scene, Id::Blank(band).into(), (x, y), "Blank");
    }
    let (across, down) = grid.fits;
    let some = (across * down).max(2) - 1;
    let pages = templates
        .len()
        .div_ceil(some)
        .max(1);
    let page = page.min(pages - 1);
    templates
        .iter()
        .skip(page * some)
        .zip(1..=some)
        .filter_map(|(card, n)| Some((card, grid.place(n)?)))
        .for_each(|(card, area)| {
            let id = Id::Template(card.doc).into();
            thumbnail(scene, id, (card, &[]), area);
        });
    if pages > 1 {
        let ways = [Way::Back, Way::Next].map(|way| Id::Turn(band, way));
        let at = (x + room.size().0 - PAGER, y + HEAD - 14);
        let ids = (id, ways.map(I::from));
        widget::pager(scene, ids, at, (page, pages));
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::meta::Meta;
    use stepanova_core::version::Stamp;

    use crate::ui::geom::Point;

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
        assert_eq!(hit(1552, 84), None, "no close");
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
            let found = (1300..1600).find_map(|x| {
                let id = hit(x, 205)?;
                matches!(id, Id::Turn(_, Way::Next)).then_some(id)
            });
            (found, hit(600, 500), hit(1000, 500))
        };
        let (turn, first, _) = next(picker);
        assert_eq!(turn, Some(Id::Turn(Band::Note, Way::Next)));
        assert_eq!(first, Some(Id::Template(doc(1))));
        picker.turn(Band::Note, Way::Next);
        assert_eq!(next(picker).1, Some(Id::Template(doc(4))));
        picker.turn(Band::Note, Way::Next);
        let (turn, first, second) = next(picker);
        assert_eq!(first, Some(Id::Template(doc(7))));
        assert_eq!((turn, second), (None, None), "the last");
        picker.turn(Band::Note, Way::Back);
        assert_eq!(next(picker).1, Some(Id::Template(doc(4))));
        let gone = shown(picker, screen, 2);
        assert_eq!(gone(600, 500), Some(Id::Template(doc(1))));
    }
}
