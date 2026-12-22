//! # Arrange Module
//!
//! Arranging the library, once blank space or a section's title is held:
//! in place of its documents, each section shows what it shows and how, a
//! choice of each, ways to put another section beside or below it, and to
//! remove it; its title is typed over once tapped; and each separator has
//! a grip at its middle, to drag it by. Every change is made at once. Done,
//! at the bottom, shows the documents again.

use std::hash::Hash;

use stepanova_core::meta::Root;
use stepanova_core::shelves::Order;
use stepanova_core::shelves::Shelves;

use crate::library::plots::Bar;
use crate::library::plots::Plot;
use crate::library::plots::plots;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
use crate::ui::keyboard::Key;
use crate::ui::keyboard::Typing;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::HEADING;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::SMALL;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::widget;

/* CONSTANTS */

/// The kinds of document a section may show.
const KINDS: [(Option<Root>, &str); 4] = [
    (None, "All"),
    (Some(Root::Canvas), "Notes"),
    (Some(Root::Pdf), "PDFs"),
    (Some(Root::Session), "AI sessions"),
];
/// What its documents may be ordered by.
const ORDERS: [(Order, &str); 3] = [
    (Order::Opened, "Opened"),
    (Order::Created, "Created"),
    (Order::Title, "Title"),
];
/// How they may show.
const FACES: [(bool, &str); 2] = [(false, "Thumbnails"), (true, "List")];
/// How far down a section its choices start, and how far apart they are.
const TOP: (i32, i32) = (170, 92);
/// How wide the names of the choices are.
const CAPTION: i32 = 116;
/// How far from the screen's foot Done is.
const FOOT: i32 = 28;

/* ENUMERATIONS */

/// The widgets of the library while it is arranged; a section and a
/// separator go by their spots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    Kind(u32, Option<Root>),
    Divide(u32, bool),
    Order(u32, Order),
    Rows(u32, bool),
    Remove(u32),
    Title(u32),
    /// All else.
    Blank,
    Key(Key),
    Done,
}

/// What came of a tap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Upshot {
    /// The library is divided otherwise.
    Changed,
    /// Only how it looks while arranged changed.
    Drawn,
    Done,
}

/* API STRUCTURES */

/// The library being arranged: the section whose title is typed, if one is,
/// and the keyboard.
#[derive(Default)]
pub(crate) struct Arranging {
    naming: Option<u32>,
    typing: Typing,
}

/* IMPLEMENTATIONS */

impl Arranging {
    /// Applies a tap on widget `id` to `shelves`.
    pub(crate) fn tap(&mut self, id: Id, shelves: &mut Shelves) -> Upshot {
        if !matches!(id, Id::Key(_)) {
            self.rest();
        }
        let changed = match id {
            Id::Divide(spot, below) => shelves.divide(spot, below),
            Id::Remove(spot) => shelves.remove(spot),
            Id::Key(key) => return self.press(key, shelves),
            Id::Title(spot) => {
                self.naming = Some(spot);
                self.typing.open(false);
                false
            },
            Id::Kind(spot, kind) => {
                let section = shelves.section(spot);
                section
                    .filter(|section| section.kind != kind)
                    .map(|section| {
                        if section.title == titled(section.kind) {
                            section.title = titled(kind).to_owned();
                        }
                        section.kind = kind;
                    })
                    .is_some()
            },
            Id::Order(spot, order) => {
                let section = shelves.section(spot);
                section
                    .filter(|section| section.order != order)
                    .map(|section| section.order = order)
                    .is_some()
            },
            Id::Rows(spot, rows) => {
                let section = shelves.section(spot);
                section
                    .filter(|section| section.rows != rows)
                    .map(|section| section.rows = rows)
                    .is_some()
            },
            Id::Done => return Upshot::Done,
            Id::Blank => false,
        };
        match changed {
            true => Upshot::Changed,
            false => Upshot::Drawn,
        }
    }

    /// Moves the separator of `shelves` a drag from `from` to `to` took hold
    /// of on a `size` screen. Returns whether one moved.
    pub(crate) fn drag(
        &mut self,
        (from, to): (Point, Point),
        shelves: &mut Shelves,
        size: (i32, i32),
    ) -> bool {
        self.rest();
        let (_, bars) = plots(shelves, size);
        let Some(bar) = bars
            .iter()
            .find(|bar| bar.held(from))
        else {
            return false;
        };
        shelves.share(bar.spot, bar.share(to))
    }

    /// Adds the library `shelves` divides, being arranged, on a `size`
    /// screen.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        shelves: &Shelves,
        size: (i32, i32),
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let (plots, bars) = plots(shelves, size);
        let alone = plots.len() == 1;
        plots
            .iter()
            .for_each(|plot| section(scene, plot, alone));
        bars.iter()
            .for_each(|bar| separator(scene, bar));
        let blank = I::from(Id::Blank);
        let naming = plots
            .iter()
            .find(|plot| Some(plot.spot) == self.naming);
        match naming.filter(|_| self.typing.up()) {
            Some(plot) => {
                let foot = self.typing.bottom(size, size.1);
                let field = Area::sized(60, foot - 131, size.0 - 120, 91);
                let around = field.grow(20);
                scene.push(blank, around, Look::fill(255, 0.0));
                widget::boxed(scene, blank, field, LINE_STRONG);
                let at = Area::sized(84, foot - 104, size.0 - 168, 36);
                let words = (plot.section.title.as_str(), "Title");
                widget::line(scene, blank, at, words, BODY, true);
                let key = |key| I::from(Id::Key(key));
                self.typing
                    .view(scene, size, "Done", key);
            },
            None => {
                let x = (size.0 - widget::breadth("Done")) / 2;
                let at = (x, size.1 - FOOT - widget::BUTTON);
                widget::button(scene, I::from(Id::Done), at, "Done");
            },
        }
        scene.hole(Area::sized(0, 0, size.0, size.1));
    }
}

/* Utilities for Arranging */

impl Arranging {
    /// Puts the keyboard away.
    fn rest(&mut self) {
        self.typing.rest();
        self.naming = None;
    }

    /// Applies `key` to the title being typed.
    fn press(&mut self, key: Key, shelves: &mut Shelves) -> Upshot {
        let naming = self.naming;
        let section = naming.and_then(|spot| shelves.section(spot));
        let Some(section) = section else {
            return Upshot::Drawn;
        };
        let before = section.title.clone();
        self.typing
            .press(key, &mut section.title);
        match section.title == before {
            false => Upshot::Changed,
            true => Upshot::Drawn,
        }
    }
}

/// What a section showing `kind` is titled until the person titles it.
fn titled(kind: Option<Root>) -> &'static str {
    KINDS
        .iter()
        .find(|(shown, _)| kind.is_some() && *shown == kind)
        .map_or("All documents", |(_, name)| name)
}

/// The section of `plot`, to arrange, its remover left out if it is
/// `alone`.
fn section<I>(scene: &mut Scene<I>, plot: &Plot<'_>, alone: bool)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let Plot {
        section,
        inner,
        spot,
        ..
    } = *plot;
    let (x, y, _, _) = inner.bounds().unwrap_or_default();
    let (wide, _) = inner.size();
    let id = I::from(Id::Title(spot));
    let field = Area::sized(x, y + 49, wide.min(700), 71);
    widget::boxed(scene, id, field, LINE_DEFAULT);
    let at = Area::sized(x + 20, y + 65, wide.min(700) - 40, 41);
    widget::text(
        scene,
        id,
        at,
        &section.title,
        HEADING,
        TEXT_PRIMARY,
    );
    scene.target(id, field);
    let kinds = KINDS.map(|(kind, name)| {
        (
            Id::Kind(spot, kind).into(),
            name,
            section.kind == kind,
        )
    });
    let orders = ORDERS.map(|(order, name)| {
        (
            Id::Order(spot, order).into(),
            name,
            section.order == order,
        )
    });
    let faces = FACES.map(|(rows, name)| {
        (
            Id::Rows(spot, rows).into(),
            name,
            section.rows == rows,
        )
    });
    let (top, step) = (y + TOP.0, TOP.1);
    chips(scene, (x, top), "Show", &kinds);
    chips(scene, (x, top + step), "Sort by", &orders);
    chips(scene, (x, top + 2 * step), "As", &faces);
    let ways = [
        (
            Id::Divide(spot, false),
            "Add beside",
            plot.divides(false),
        ),
        (
            Id::Divide(spot, true),
            "Add below",
            plot.divides(true),
        ),
        (Id::Remove(spot), "Remove", !alone),
    ];
    ways.into_iter()
        .filter(|(_, _, live)| *live)
        .fold(x, |x, (id, name, _)| {
            let at = (x, top + 3 * step + 12);
            x + widget::button(scene, I::from(id), at, name) + 16
        });
}

/// Choice chips from the left, after what they choose, `name`, their row's
/// top left at `at`.
fn chips<I>(
    scene: &mut Scene<I>,
    (x, y): (i32, i32),
    name: &str,
    options: &[(I, &str, bool)],
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = I::from(Id::Blank);
    let at = Area::sized(x, y + 17, CAPTION, 31);
    widget::text(scene, id, at, name, SMALL, TEXT_SECONDARY);
    let kind = |chosen| if chosen { BODY_STRONG } else { BODY };
    let wide: i32 = options
        .iter()
        .map(|(_, name, chosen)| widget::measure(name, kind(*chosen)) + 64)
        .sum();
    let end = x + CAPTION + wide - 12;
    widget::choices(scene, (end, y), options);
}

/// The separator `bar`, with its grip.
fn separator<I>(scene: &mut Scene<I>, bar: &Bar)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = I::from(Id::Blank);
    scene.push(id, bar.area, Look::fill(LINE_STRONG, 0.0));
    scene.push(id, bar.grip(), Look::fill(FILL_INVERSE, 6.0));
}

#[cfg(test)]
mod test {
    use super::*;

    const SIZE: (i32, i32) = (1620, 2160);

    #[test]
    fn a_library_is_arranged_by_taps_and_a_drag() {
        let mut shelves = Shelves::default();
        let mut arranging = Arranging::default();
        let mut tap = |id, shelves: &mut Shelves| arranging.tap(id, shelves);
        let changed = Upshot::Changed;
        assert_eq!(tap(Id::Divide(1, true), &mut shelves), changed);
        assert_eq!(
            tap(Id::Kind(3, Some(Root::Pdf)), &mut shelves),
            changed
        );
        assert_eq!(
            shelves.section(3).unwrap().title,
            "PDFs",
            "by itself"
        );
        assert_eq!(tap(Id::Rows(3, true), &mut shelves), changed);
        assert_eq!(
            tap(Id::Rows(3, true), &mut shelves),
            Upshot::Drawn
        );
        assert_eq!(tap(Id::Title(3), &mut shelves), Upshot::Drawn);
        tap(Id::Key(Key::Char('!')), &mut shelves);
        tap(Id::Kind(3, None), &mut shelves);
        tap(Id::Kind(3, Some(Root::Pdf)), &mut shelves);
        let section = shelves.section(3).unwrap();
        assert_eq!(section.title, "PDFs!", "the person's own stays");
        assert_eq!(
            (section.kind, section.rows),
            (Some(Root::Pdf), true)
        );
        let (from, to) = (Point::new(800, 1080), Point::new(800, 1400));
        assert!(arranging.drag((from, to), &mut shelves, SIZE));
        let (_, bars) = plots(&shelves, SIZE);
        assert!(bars[0].held(to), "the separator went along");
        assert!(
            !arranging.drag((from, to), &mut shelves, SIZE),
            "gone"
        );
        assert_eq!(
            arranging.tap(Id::Done, &mut shelves),
            Upshot::Done
        );
    }

    #[test]
    fn only_what_there_is_room_for_is_offered() {
        let shown = |shelves: &Shelves, id: Id| {
            let mut scene: Scene<Id> = Scene::new();
            Arranging::default().view(&mut scene, shelves, SIZE);
            scene.find(id).is_some()
        };
        let mut shelves = Shelves::default();
        assert!(shown(&shelves, Id::Divide(1, false)));
        assert!(
            !shown(&shelves, Id::Remove(1)),
            "the only one stays"
        );
        shelves.divide(1, false);
        assert!(shown(&shelves, Id::Remove(2)));
        assert!(
            !shown(&shelves, Id::Divide(2, false)),
            "too narrow"
        );
        assert!(shown(&shelves, Id::Divide(2, true)));
        KINDS
            .iter()
            .for_each(|(kind, name)| {
                assert!(shown(&shelves, Id::Kind(3, *kind)), "{name}");
            });
    }
}
