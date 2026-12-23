//! # Arrange Module
//!
//! Arranging a page of the library, once blank space or a section's title
//! is held: in place of its documents, each section shows what it shows and
//! how, a choice of each, ways to put another section beside or below it,
//! and to remove it, or, if it is alone, the page; its title is typed over
//! once tapped; and each separator has a grip at its middle, to drag it by.
//! Every change is made at once, for the way round the screen is. Done, at
//! the bottom, shows the documents again, beside word of the other way.

use std::hash::Hash;
use std::iter;

use stepanova_core::meta::Root;
use stepanova_core::shelves::Filter;
use stepanova_core::shelves::Order;
use stepanova_core::shelves::Shelves;
use stepanova_core::shelves::WHOLE;

use crate::library::plots::Bar;
use crate::library::plots::Plot;
use crate::library::plots::fit;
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
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::SMALL;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::widget;

/* CONSTANTS */

/// The documents a section may show.
const FILTERS: [(Filter, &str); 6] = [
    (Filter::All, "All"),
    (Filter::Kind(Root::Canvas), "Notes"),
    (Filter::Kind(Root::Pdf), "PDFs"),
    (Filter::Kind(Root::Epub), "EPUBs"),
    (Filter::Kind(Root::Session), "AIS"),
    (Filter::Hidden, "Hidden"),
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
/// How far apart buttons are.
const APART: i32 = 16;
/// How far inside its room a section is outlined while it is resized.
const GHOST: i32 = 14;

/* ENUMERATIONS */

/// The widgets of the library while it is arranged; a section and a
/// separator go by their spots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    Filter(u32, Filter),
    Divide(u32, bool),
    Order(u32, Order),
    Rows(u32, bool),
    Remove(u32),
    Title(u32),
    /// Removes the page.
    Discard,
    /// Has the page follow how it is divided the other way round.
    Follow,
    /// All else.
    Blank,
    Key(Key),
    Done,
}

/// What came of a tap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Upshot {
    /// The page is divided otherwise.
    Changed,
    /// The page goes.
    Discarded,
    /// The page follows how it is divided the other way round.
    Followed,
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

/// How the page being arranged stands to the rest of the library.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Stand {
    /// What to say of how it is divided the other way round, if anything.
    pub(crate) says: Option<&'static str>,
    /// What the button is called that has it follow that, if it can.
    pub(crate) follows: Option<&'static str>,
    /// Whether it can be removed.
    pub(crate) goes: bool,
}

/* IMPLEMENTATIONS */

impl Stand {
    /// How a page stands that the person divided the way round the screen
    /// is or not, `here`, and the other or not, `there`, on a `wide` screen
    /// or an upright one; it can be removed if `goes`.
    pub(crate) fn of(
        (here, there): (bool, bool),
        wide: bool,
        goes: bool,
    ) -> Self {
        let (says, follows) = match (here, there, wide) {
            (false, true, false) => (Some("Sideways stays as it is"), None),
            (false, true, true) => (Some("Upright stays as it is"), None),
            (true, true, false) => {
                (Some("Only while upright"), Some("Match sideways"))
            },
            (true, true, true) => {
                (Some("Only while sideways"), Some("Match upright"))
            },
            _ => (None, None),
        };
        Self {
            goes: goes && !(here && there),
            follows,
            says,
        }
    }
}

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
            Id::Filter(spot, filter) => {
                let section = shelves.section(spot);
                section
                    .filter(|section| section.filter != filter)
                    .map(|section| {
                        if section.title == titled(section.filter) {
                            section.title = titled(filter).to_owned();
                        }
                        section.filter = filter;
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
            Id::Discard => return Upshot::Discarded,
            Id::Follow => return Upshot::Followed,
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
        let moved = shelves.share(bar.spot, bar.share(to));
        fit(shelves, size);
        moved
    }

    /// Where the sections of `shelves` that a finger going from `from`,
    /// now at `to`, resizes on a `size` screen would be, were it let go of
    /// there, a little inside their rooms; none if it holds no separator.
    pub(crate) fn landing(
        &self,
        (from, to): (Point, Point),
        shelves: &Shelves,
        size: (i32, i32),
    ) -> Vec<Area> {
        let (_, bars) = plots(shelves, size);
        let Some(bar) = bars
            .iter()
            .find(|bar| bar.held(from))
        else {
            return Vec::new();
        };
        let mut moved = shelves.clone();
        moved.share(bar.spot, bar.share(to));
        fit(&mut moved, size);
        let (plots, _) = plots(&moved, size);
        plots
            .iter()
            .filter(|plot| within(plot.spot, bar.spot))
            .map(|plot| plot.area.grow(-GHOST))
            .collect()
    }

    /// Adds the page `shelves` divides, being arranged, on a `size` screen;
    /// it stands to the rest of the library as `stand` says.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        (shelves, stand): (&Shelves, Stand),
        size: (i32, i32),
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let (plots, bars) = plots(shelves, size);
        let remover = |spot| match (plots.len(), stand.goes) {
            (1, true) => Some((Id::Discard, "Remove page")),
            (1, false) => None,
            _ => Some((Id::Remove(spot), "Remove")),
        };
        plots
            .iter()
            .for_each(|plot| section(scene, plot, remover(plot.spot)));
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
            None => foot(scene, stand, size),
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

/// What a section showing `filter` is titled until the person titles it.
fn titled(filter: Filter) -> &'static str {
    FILTERS
        .iter()
        .find(|(shown, _)| filter != Filter::All && *shown == filter)
        .map_or("All documents", |(_, name)| name)
}

/// Done, at the foot of a `size` screen, after what `stand` says of the
/// other way round, and the button to follow that.
fn foot<I>(scene: &mut Scene<I>, stand: Stand, size: (i32, i32))
where
    I: Copy + Eq + Hash + From<Id>,
{
    let buttons = [
        (Id::Follow, stand.follows),
        (Id::Done, Some("Done")),
    ];
    let buttons = buttons
        .into_iter()
        .filter_map(|(id, name)| Some((id, name?)));
    let across: i32 = buttons
        .clone()
        .map(|(_, name)| widget::breadth(name) + APART)
        .sum();
    let y = size.1 - FOOT - widget::BUTTON;
    let said = stand
        .says
        .map(|says| (says, widget::measure(says, BODY) + 2 * APART));
    let words = said.map_or(0, |(_, wide)| wide);
    let x = (size.0 - words - across + APART) / 2;
    if let Some((says, wide)) = said {
        let id = I::from(Id::Blank);
        let card = Area::sized(x, y, wide + across - APART, widget::BUTTON)
            .grow(APART);
        scene.push(id, card, Look::fill(PAPER, RADIUS_L));
        let ring = Look::ring(LINE_STRONG, STROKE_DEFAULT, RADIUS_L);
        scene.push(id, card, ring);
        let at = Area::sized(x + APART, y + 17, wide, 36);
        widget::text(scene, id, at, says, BODY, TEXT_PRIMARY);
    }
    buttons.fold(x + words, |x, (id, name)| {
        x + widget::button(scene, I::from(id), (x, y), name) + APART
    });
}

/// The section of `plot`, to arrange, with the button `remover`, if there is
/// one.
fn section<I>(
    scene: &mut Scene<I>,
    plot: &Plot<'_>,
    remover: Option<(Id, &str)>,
) where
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
    let filters = FILTERS.map(|(filter, name)| {
        (
            Id::Filter(spot, filter).into(),
            name,
            section.filter == filter,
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
    let y = chips(scene, (x, y + TOP.0), wide, ("Show", &filters));
    let y = chips(scene, (x, y), wide, ("Sort by", &orders));
    let y = chips(scene, (x, y), wide, ("As", &faces));
    let add = |below, name| {
        plot.divides(below)
            .then_some((Id::Divide(spot, below), name))
    };
    [
        add(false, "Add beside"),
        add(true, "Add below"),
        remover,
    ]
    .into_iter()
    .flatten()
    .fold(x, |x, (id, name)| {
        let at = (x, y + 12);
        x + widget::button(scene, I::from(id), at, name) + APART
    });
}

/// Choice chips from the left, after what they choose, `name`, their row's
/// top left at `x` and `y`, in as many rows as it takes to keep them within
/// `wide`. Returns where the next row starts.
fn chips<I>(
    scene: &mut Scene<I>,
    (x, y): (i32, i32),
    wide: i32,
    (name, options): (&str, &[(I, &str, bool)]),
) -> i32
where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = I::from(Id::Blank);
    let at = Area::sized(x, y + 17, CAPTION, 31);
    widget::text(scene, id, at, name, SMALL, TEXT_SECONDARY);
    let width = |(_, name, chosen): &(I, &str, bool)| {
        let kind = if *chosen { BODY_STRONG } else { BODY };
        widget::measure(name, kind) + 64
    };
    let mut used = options.first().map_or(0, width);
    options
        .chunk_by(|_, next| {
            used += width(next);
            let fits = CAPTION + used - 12 <= wide;
            if !fits {
                used = width(next);
            }
            fits
        })
        .fold(y, |y, row| {
            let end = x + CAPTION + row.iter().map(width).sum::<i32>() - 12;
            widget::choices(scene, (end, y), row);
            y + TOP.1
        })
}

/// Whether spot `at` is `spot`, or part of what it was divided into.
fn within(at: u32, spot: u32) -> bool {
    let up = |at: &u32| (*at > WHOLE).then_some(*at / 2);
    iter::successors(Some(at), up).any(|at| at == spot)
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
            tap(
                Id::Filter(3, Filter::Kind(Root::Pdf)),
                &mut shelves
            ),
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
        tap(Id::Filter(3, Filter::All), &mut shelves);
        tap(
            Id::Filter(3, Filter::Kind(Root::Pdf)),
            &mut shelves,
        );
        let section = shelves.section(3).unwrap();
        assert_eq!(section.title, "PDFs!", "the person's own stays");
        assert_eq!(
            (section.filter, section.rows),
            (Filter::Kind(Root::Pdf), true)
        );
        let (from, to) = (Point::new(800, 1080), Point::new(800, 1400));
        let ghosts = arranging.landing((from, to), &shelves, SIZE);
        assert!(arranging.drag((from, to), &mut shelves, SIZE));
        let (_, bars) = plots(&shelves, SIZE);
        assert!(bars[0].held(to), "the separator went along");
        let (after, _) = plots(&shelves, SIZE);
        let rooms: Vec<Area> = after
            .iter()
            .map(|plot| plot.area.grow(-GHOST))
            .collect();
        assert_eq!(ghosts, rooms, "where their ghosts were");
        let off = (from, Point::new(800, 1500));
        assert!(
            arranging
                .landing(off, &shelves, SIZE)
                .is_empty(),
            "no separator there any more"
        );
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
    fn a_separator_dragged_far_leaves_room_for_all_beside_it() {
        let size = (2160, 1620);
        let mut shelves = Shelves::default();
        assert!(shelves.divide(1, false) && shelves.divide(3, false));
        let mut arranging = Arranging::default();
        let least = |shelves: &Shelves| {
            let (plots, _) = plots(shelves, size);
            let across = plots
                .iter()
                .map(|plot| plot.area.size().0);
            across.min().unwrap()
        };
        let (_, bars) = plots(&shelves, size);
        let bar = bars
            .iter()
            .find(|bar| bar.spot == 1)
            .unwrap();
        let at = bar.area.bounds().unwrap().0;
        let (from, to) = (Point::new(at, 800), Point::new(2100, 800));
        arranging.drag((from, to), &mut shelves, size);
        assert!(least(&shelves) >= 695, "{}", least(&shelves));
    }

    #[test]
    fn only_what_there_is_room_for_is_offered() {
        let shown = |shelves: &Shelves, id: Id| {
            let mut scene: Scene<Id> = Scene::new();
            Arranging::default().view(
                &mut scene,
                (shelves, Stand::default()),
                SIZE,
            );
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
        FILTERS
            .iter()
            .for_each(|(filter, name)| {
                assert!(shown(&shelves, Id::Filter(3, *filter)), "{name}");
            });
    }

    #[test]
    fn the_choices_keep_within_the_least_a_section_may_be() {
        let mut shelves = Shelves::default();
        shelves.divide(1, false);
        shelves.share(1, 433);
        shelves.divide(2, true);
        shelves.share(2, 338);
        let mut scene: Scene<Id> = Scene::new();
        Arranging::default().view(
            &mut scene,
            (&shelves, Stand::default()),
            SIZE,
        );
        let (plots, _) = plots(&shelves, SIZE);
        let first = plots
            .iter()
            .find(|plot| plot.spot == 4)
            .unwrap();
        let ids: Vec<Id> = FILTERS
            .iter()
            .map(|(filter, _)| Id::Filter(4, *filter))
            .chain([Id::Rows(4, true), Id::Remove(4)])
            .collect();
        ids.iter()
            .for_each(|id| assert!(scene.find(*id).is_some(), "{id:?}"));
        scene
            .nodes()
            .iter()
            .filter(|node| ids.contains(&node.id))
            .for_each(|node| {
                let kept = node.area.clip(first.inner);
                assert_eq!(kept, node.area, "{:?}", node.id);
            });
    }
}
