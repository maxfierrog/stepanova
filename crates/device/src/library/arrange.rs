//! # Arrange Module
//!
//! Arranging a page of the library, once blank space or a section's title is
//! held: in place of its documents, each section shows what it shows and how, a
//! choice of each, a tag among them, from a card of all there are, ways to put
//! another section beside or below it, and to remove it, or, if it is alone,
//! the page; its title is typed over once tapped; and each separator has a grip
//! at its middle, to drag it by. Every change is made at once, for the way
//! round the screen is. At the bottom are what the page is called, to be typed
//! over too, and Done, which shows the documents again, beside word of the
//! other way.

use std::hash::Hash;
use std::iter;
use std::ops::Range;

use derive_more::From;
use stepanova_core::meta::Root;
use stepanova_core::shelves::Filter;
use stepanova_core::shelves::Order;
use stepanova_core::shelves::Shelves;
use stepanova_core::shelves::WHOLE;
use stepanova_core::words::alike;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::Point;
use stepanova_ui::keyboard::Key;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::FILL_INVERSE;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::PAPER;
use stepanova_ui::token::RADIUS_L;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::STROKE_DEFAULT;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;

use crate::library::naming::field;
use crate::library::plots::Bar;
use crate::library::plots::Plot;
use crate::library::plots::plots;
use crate::library::tags;
use crate::library::tags::Tags;

/* CONSTANTS */

/// What a section may show.
const FILTERS: [(Filter, &str); 7] = [
    (Filter::All, "All"),
    (Filter::Kind(Root::Canvas), "Notes"),
    (Filter::Kind(Root::Pdf), "PDFs"),
    (Filter::Kind(Root::Epub), "EPUBs"),
    (Filter::Kind(Root::Session), "AIS"),
    (Filter::Spaces, "Spaces"),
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
/// How far down a section its choices start, and how far apart their rows
/// are, unless that leaves no room for the buttons.
const TOP: (i32, i32) = (170, 92);
/// How far under the choices the buttons are.
const UNDER: i32 = 12;
/// How wide the names of the choices are.
const CAPTION: i32 = 116;
/// How far from the screen's foot Done is.
const FOOT: i32 = 28;
/// How far apart buttons are.
const APART: i32 = 16;
/// How wide the name of the page is, at the foot.
const NAMED: i32 = 440;
/// How far inside its room a section is outlined while it is resized.
const GHOST: i32 = 14;

/* ENUMERATIONS */

/// The widgets of the library while it is arranged; a section and a
/// separator go by their spots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, From)]
pub(crate) enum Id {
    /// Shows what [`FILTERS`] has at a place.
    Filter(u32, usize),
    Divide(u32, bool),
    Order(u32, Order),
    Rows(u32, bool),
    Remove(u32),
    Title(u32),
    /// Opens the card of tags for it to show one of.
    Tags(u32),
    #[from]
    Tag(tags::Id),
    /// Has the name of the page typed.
    Name,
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
/// the keyboard, the library's tags, and the card of them while it is open,
/// with the section it is for.
#[derive(Default)]
pub(crate) struct Arranging {
    card: Option<(u32, Tags)>,
    naming: Option<u32>,
    tags: Vec<String>,
    typing: Typing,
}

/// How the page being arranged stands to the rest of the library.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Stand<'a> {
    /// What it is called, and what it goes by while that is blank.
    pub(crate) name: (&'a str, &'a str),
    /// What to say of how it is divided the other way round, if anything.
    pub(crate) says: Option<&'static str>,
    /// What the button is called that has it follow that, if it can.
    pub(crate) follows: Option<&'static str>,
    /// Whether it can be removed.
    pub(crate) goes: bool,
}

/* IMPLEMENTATIONS */

impl Stand<'_> {
    /// How a page stands that the person divided the way round the screen
    /// is or not, `here`, and the other or not, `there`, on a `wide` screen
    /// or an upright one; it can be removed if `goes`.
    pub(crate) fn of(
        (here, there): (bool, bool),
        wide: bool,
        goes: bool,
    ) -> Self {
        let (says, follows) = match (here, there, wide) {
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
            name: ("", ""),
        }
    }
}

impl Arranging {
    /// A library with `tags` about to be arranged.
    pub(crate) fn new(tags: Vec<String>) -> Self {
        Self {
            tags,
            ..Self::default()
        }
    }

    /// Applies a tap on widget `id` to `shelves`, on a `size` screen.
    pub(crate) fn tap(
        &mut self,
        id: Id,
        shelves: &mut Shelves,
        size: (i32, i32),
    ) -> Upshot {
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
            Id::Filter(spot, n) => FILTERS
                .into_iter()
                .nth(n)
                .is_some_and(|(filter, _)| show(shelves, spot, filter)),
            Id::Tags(spot) => {
                let section = shelves.section(spot);
                self.choose(spot, section.map(|section| &section.filter));
                false
            },
            Id::Tag(id) => {
                let Some((spot, card)) = &mut self.card else {
                    return Upshot::Drawn;
                };
                let (spot, upshot) = (*spot, card.tap(id, size));
                if upshot != tags::Upshot::Drawn {
                    self.card = None;
                }
                match upshot {
                    tags::Upshot::Tag(tag, _) => {
                        show(shelves, spot, Filter::Tag(tag))
                    },
                    _ => false,
                }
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
            Id::Name | Id::Blank => false,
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
        if let Some((_, card)) = &mut self.card {
            card.turn(to.x < from.x || to.y < from.y, size);
            return false;
        }
        let (_, bars) = plots(shelves, size);
        let Some(bar) = bars
            .iter()
            .find(|bar| bar.held(from))
        else {
            return false;
        };
        let moved = shelves.share(bar.spot, bar.share(to));
        shelves.fit(size);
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
        if self.card.is_some() {
            return Vec::new();
        }
        let (_, bars) = plots(shelves, size);
        let Some(bar) = bars
            .iter()
            .find(|bar| bar.held(from))
        else {
            return Vec::new();
        };
        let mut moved = shelves.clone();
        moved.share(bar.spot, bar.share(to));
        moved.fit(size);
        let (plots, _) = plots(&moved, size);
        plots
            .iter()
            .filter(|plot| within(plot.spot, bar.spot))
            .map(|plot| plot.area.grow(-GHOST))
            .collect()
    }

    /// Adds the page `shelves` divides, being arranged, on a `size` screen;
    /// it stands to the rest of the library as `stand` says.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        (shelves, stand): (&Shelves, Stand<'_>),
        size: (i32, i32),
    ) {
        let (plots, bars) = plots(shelves, size);
        let remover = |spot| match (plots.len(), stand.goes) {
            (1, true) => Some((Id::Discard, "Remove page")),
            (1, false) => None,
            _ => Some((Id::Remove(spot), "Remove")),
        };
        plots.iter().for_each(|plot| {
            let tags = !self.tags.is_empty();
            section(scene, plot, (tags, remover(plot.spot)));
        });
        bars.iter()
            .for_each(|bar| separator(scene, bar));
        let naming = plots
            .iter()
            .find(|plot| Some(plot.spot) == self.naming);
        match naming.filter(|_| self.typing.up()) {
            Some(plot) => {
                let words = (plot.section.title.as_str(), "Title");
                let typed = (&self.typing, size);
                field(
                    scene,
                    typed,
                    words,
                    (Id::Blank, |key| Id::Key(key)),
                );
            },
            None => foot(scene, stand, size),
        }
        if let Some((_, card)) = &self.card {
            scene.nest(|scene| card.view(scene, size));
        }
    }
}

/* Utilities for Arranging */

impl Arranging {
    /// Puts the keyboard away.
    fn rest(&mut self) {
        self.typing.rest();
        self.naming = None;
    }

    /// Opens the card of tags for the section at `spot`, which shows
    /// `filter`: a tag no document has any more is on it, too.
    fn choose(&mut self, spot: u32, filter: Option<&Filter>) {
        let shown = match filter {
            Some(Filter::Tag(tag)) => Some(tag),
            _ => None,
        };
        let on = |tag: &String| shown.is_some_and(|shown| alike(shown, tag));
        let gone = shown.filter(|_| !self.tags.iter().any(on));
        let tags = gone
            .into_iter()
            .chain(&self.tags)
            .map(|tag| (tag.clone(), on(tag)))
            .collect();
        self.card = Some((spot, Tags::new(tags, false)));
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

/// Has the section of `shelves` at `spot` show `filter`, and be titled so,
/// unless the person titled it. Returns whether that changed it.
fn show(shelves: &mut Shelves, spot: u32, filter: Filter) -> bool {
    let section = shelves.section(spot);
    section
        .filter(|section| section.filter != filter)
        .map(|section| {
            if section.title == section.filter.title() {
                section.title = filter.title().to_owned();
            }
            section.filter = filter;
        })
        .is_some()
}

/// What the page is called and Done, at the foot of a `size` screen, after
/// what `stand` says of the other way round, and the button to follow that.
fn foot(scene: &mut Scene<Id>, stand: Stand<'_>, size: (i32, i32)) {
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
    let named = NAMED + APART;
    let x = (size.0 - words - named - across + APART) / 2;
    if let Some((says, wide)) = said {
        let id = Id::Blank;
        let wide = wide + named + across - APART;
        let card = Area::sized(x, y, wide, widget::BUTTON).grow(APART);
        scene.push(id, card, Look::fill(PAPER, RADIUS_L));
        let ring = Look::ring(LINE_STRONG, STROKE_DEFAULT, RADIUS_L);
        scene.push(id, card, ring);
        let at = Area::sized(x + APART, y + 17, wide, 36);
        widget::text(scene, id, at, says, BODY, TEXT_PRIMARY);
    }
    let field = Area::sized(x + words, y, NAMED, widget::BUTTON);
    let (id, (name, number)) = (Id::Name, stand.name);
    widget::boxed(scene, id, field, LINE_DEFAULT);
    let at = Area::sized(x + words + 20, y + 17, NAMED - 40, 36);
    widget::line(scene, id, at, (name, number), BODY, false);
    scene.target(id, field);
    scene.run(id);
    buttons.fold(x + words + named, |x, (id, name)| {
        x + widget::button(scene, id, (x, y), name) + APART
    });
}

/// The section of `plot`, to arrange: with the choice of a tag, if there are
/// any `tags`, and the button `remover`, if there is one.
fn section(
    scene: &mut Scene<Id>,
    plot: &Plot<'_>,
    (tags, remover): (bool, Option<(Id, &str)>),
) {
    let Plot {
        section,
        inner,
        spot,
        ..
    } = *plot;
    let (x, y, _, _) = inner.bounds().unwrap_or_default();
    let (wide, tall) = inner.size();
    let id = Id::Title(spot);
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
    let tag = match &section.filter {
        Filter::Tag(tag) => Some(format!("Tagged {tag}")),
        _ => None,
    };
    let tagged = (tags || tag.is_some()).then(|| {
        let name = tag.as_deref().unwrap_or("Tag");
        (Id::Tags(spot), name, tag.is_some())
    });
    let filters: Vec<(Id, &str, bool)> = FILTERS
        .iter()
        .enumerate()
        .map(|(n, (filter, name))| {
            let chosen = section.filter == *filter;
            (Id::Filter(spot, n), *name, chosen)
        })
        .chain(tagged)
        .collect();
    let orders = ORDERS.map(|(order, name)| {
        (
            Id::Order(spot, order),
            name,
            section.order == order,
        )
    });
    let faces = FACES
        .map(|(rows, name)| (Id::Rows(spot, rows), name, section.rows == rows));
    let choices = [
        ("Show", &filters[..]),
        ("Sort by", &orders[..]),
        ("As", &faces[..]),
    ];
    let count: usize = choices
        .iter()
        .map(|(_, options)| rows(options, wide).1.len())
        .sum();
    let room = tall - TOP.0 - UNDER - widget::BUTTON;
    let apart = TOP.1.min(room / count as i32);
    let y = choices
        .into_iter()
        .fold(y + TOP.0, |y, choice| {
            chips(scene, (x, y), (wide, apart), choice)
        });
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
        let at = (x, y + UNDER);
        x + widget::button(scene, id, at, name) + APART
    });
}

/// How wide the chip of each of `options` is, and the rows it takes to keep
/// them within `wide`, after what they choose.
fn rows(
    options: &[(Id, &str, bool)],
    wide: i32,
) -> (Vec<i32>, Vec<Range<usize>>) {
    let widths: Vec<i32> = options
        .iter()
        .map(|(_, name, chosen)| {
            let kind = if *chosen { BODY_STRONG } else { BODY };
            (widget::measure(name, kind) + 52).min(wide - CAPTION)
        })
        .collect();
    let rows = widget::flow(&widths, wide - CAPTION);
    (widths, rows)
}

/// Choice chips from the left, after what they choose, `name`, their first
/// row's top left at `x` and `y`, in as many rows, `apart` from each other,
/// as it takes to keep them within `wide`. Returns where the next row
/// starts.
fn chips(
    scene: &mut Scene<Id>,
    (x, y): (i32, i32),
    (wide, apart): (i32, i32),
    (name, options): (&str, &[(Id, &str, bool)]),
) -> i32 {
    let id = Id::Blank;
    let at = Area::sized(x, y + 17, CAPTION, 31);
    widget::text(scene, id, at, name, SMALL, TEXT_SECONDARY);
    let (widths, rows) = rows(options, wide);
    rows.into_iter().fold(y, |y, row| {
        row.fold(x + CAPTION, |x, n| {
            let (id, name, chosen) = options[n];
            let chip = Area::sized(x, y, widths[n], widget::CHIP);
            widget::chip(scene, id, chip, (name, chosen));
            x + widths[n] + widget::APART
        });
        y + apart
    })
}

/// Whether spot `at` is `spot`, or part of what it was divided into.
fn within(at: u32, spot: u32) -> bool {
    let up = |at: &u32| (*at > WHOLE).then_some(*at / 2);
    iter::successors(Some(at), up).any(|at| at == spot)
}

/// The separator `bar`, with its grip.
fn separator(scene: &mut Scene<Id>, bar: &Bar) {
    let id = Id::Blank;
    scene.push(id, bar.area, Look::fill(LINE_STRONG, 0.0));
    scene.push(id, bar.grip(), Look::fill(FILL_INVERSE, 6.0));
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::codec::knows;

    const SIZE: (i32, i32) = (1620, 2160);

    #[test]
    fn every_order_there_is_can_be_chosen() {
        let known = (0..64).filter(|tag| knows::<Order>(*tag));
        assert_eq!(known.count(), ORDERS.len());
    }

    #[test]
    fn a_library_is_arranged_by_taps_and_a_drag() {
        let mut shelves = Shelves::default();
        let mut arranging = Arranging::default();
        let mut tap =
            |id, shelves: &mut Shelves| arranging.tap(id, shelves, SIZE);
        let changed = Upshot::Changed;
        assert_eq!(tap(Id::Divide(1, true), &mut shelves), changed);
        assert_eq!(tap(Id::Filter(3, 2), &mut shelves), changed);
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
        tap(Id::Filter(3, 0), &mut shelves);
        tap(Id::Filter(3, 2), &mut shelves);
        let section = shelves.section(3).unwrap();
        assert_eq!(section.title, "PDFs!", "the person's own stays");
        assert_eq!(
            (&section.filter, section.rows),
            (&Filter::Kind(Root::Pdf), true)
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
            arranging.tap(Id::Done, &mut shelves, SIZE),
            Upshot::Done
        );
    }

    #[test]
    fn a_section_shows_the_tag_chosen_from_the_card() {
        let mut shelves = Shelves::default();
        let mut arranging =
            Arranging::new(vec!["Rivers".into(), "Lakes".into()]);
        let mut tap = |id, shelves: &mut Shelves| {
            arranging.tap(id, shelves, SIZE);
            let section = shelves.section(WHOLE).unwrap();
            (section.filter.clone(), section.title.clone())
        };
        tap(Id::Tags(WHOLE), &mut shelves);
        let is = tap(Id::Tag(tags::Id::Outside), &mut shelves);
        assert_eq!(is.0, Filter::All, "closed, and as it was");
        let tag = Id::Tag(tags::Id::Tag(1));
        assert_eq!(tap(tag, &mut shelves).0, Filter::All, "no card");
        tap(Id::Tags(WHOLE), &mut shelves);
        let is = tap(tag, &mut shelves);
        assert_eq!(is, (Filter::Tag("Lakes".into()), "Lakes".into()));
        tap(Id::Tags(WHOLE), &mut shelves);
        let first = tap(Id::Tag(tags::Id::Tag(0)), &mut shelves);
        assert_eq!(first, is, "the one it shows is first, and stays");
        assert_eq!(
            tap(Id::Filter(WHOLE, 0), &mut shelves).1,
            "All documents"
        );
        shelves
            .section(WHOLE)
            .unwrap()
            .filter = Filter::Tag("Seas".into());
        tap(Id::Tags(WHOLE), &mut shelves);
        let kept = tap(Id::Tag(tags::Id::Tag(0)), &mut shelves);
        assert_eq!(
            kept.0,
            Filter::Tag("Seas".into()),
            "though none has it"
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
            .enumerate()
            .for_each(|(n, (_, name))| {
                assert!(shown(&shelves, Id::Filter(3, n)), "{name}");
            });
        assert!(!shown(&shelves, Id::Tags(3)), "no tags yet");
    }

    #[test]
    fn the_choices_keep_within_the_least_a_section_may_be() {
        let mut shelves = Shelves::default();
        shelves.divide(1, false);
        shelves.share(1, 433);
        shelves.divide(2, true);
        shelves.share(2, 338);
        let long = "Everything there is to know of rivers and lakes";
        shelves.section(4).unwrap().filter = Filter::Tag(long.into());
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
        let ids: Vec<Id> = (0..FILTERS.len())
            .map(|n| Id::Filter(4, n))
            .chain([Id::Tags(4), Id::Rows(4, true), Id::Remove(4)])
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
