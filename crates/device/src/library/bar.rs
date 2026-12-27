//! # Bar Module
//!
//! The bar at the foot of the library, which says which of its screens is on
//! view: search, each page by its name, or its number while it has none, and
//! the empty one after them. The page on view has a line under it and a
//! pencil after it, since a tap there names it. Its name is always whole;
//! those of the others are cut as much as it takes for all to be on the bar.

use std::iter;

use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::FILL_INVERSE;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::PAPER;
use stepanova_ui::token::RADIUS_L;
use stepanova_ui::token::RADIUS_S;
use stepanova_ui::token::STROKE_DEFAULT;
use stepanova_ui::token::TEXT_INVERSE;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::Type;
use stepanova_ui::widget;

use crate::library::pages::Pages;
use crate::library::shelf::Id;

/* CONSTANTS */

/// How tall it is, how far from the foot of the screen, and the least from
/// its sides.
const TALL: i32 = 88;
const FOOT: i32 = 28;
const SIDE: i32 = 40;
/// How far what is on it is from its ends, and from each other.
const PAD: i32 = 40;
const GAP: i32 = 48;
/// How large the icon of a screen that is no page is.
const MARK: i32 = 30;
/// How large the pencil is, and how far after the name.
const PENCIL: i32 = 24;
const AFTER: i32 = 12;
/// The fewest letters a name is cut to: with less room, its number does.
const FEWEST: usize = 3;

/* ENUMERATIONS */

/// How a screen is told.
enum Sign {
    Name(String),
    Icon(Icon),
}

/* API STRUCTURES */

/// The screens there are, the one on view, and the page in hand, if any.
pub(crate) struct Bar<'a> {
    pub(crate) moving: Option<usize>,
    pub(crate) screen: usize,
    pub(crate) pages: &'a Pages,
}

/* STRUCTURES */

/// What stands for a screen, and how wide that is.
struct Mark {
    sign: Sign,
    wide: i32,
}

/* IMPLEMENTATIONS */

impl Bar<'_> {
    /// Adds it to a `size` screen: one name the other way about while that
    /// page is in hand.
    pub(crate) fn view(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        let marks = self.marks(size.0 - 2 * (SIDE + PAD));
        let width = across(&marks);
        let (x, y) = ((size.0 - width) / 2, size.1 - FOOT - TALL);
        let card = Area::sized(x, y, width, TALL);
        let id = Id::Indicator;
        let ring = Look::ring(LINE_STRONG, STROKE_DEFAULT, RADIUS_L);
        scene.push(id, card, Look::fill(PAPER, RADIUS_L));
        scene.push(id, card, ring);
        scene.target(id, card);
        marks
            .iter()
            .enumerate()
            .fold(x + PAD, |left, (n, mark)| {
                let reach =
                    Area::sized(left - GAP / 2, y, mark.wide + GAP, TALL);
                self.mark(scene, (n, mark), (left, y));
                scene.target(Id::Screen(n), reach);
                scene.run(Id::Screen(n));
                left + mark.wide + GAP
            });
    }
}

/* Utilities for Bar */

impl Bar<'_> {
    /// Whether screen `n` is a page.
    fn page(&self, n: usize) -> bool {
        (1..=self.pages.count()).contains(&n)
    }

    /// What stands for each screen, in a room `room` wide if there can be.
    fn marks(&self, room: i32) -> Vec<Mark> {
        let icon = |icon| Mark {
            sign: Sign::Icon(icon),
            wide: MARK,
        };
        let last = self
            .pages
            .grows()
            .then(|| icon(Icon::Plus));
        let count = 1 + self.pages.count() + usize::from(last.is_some());
        let icons = MARK * (1 + i32::from(last.is_some()));
        let own = match self.page(self.screen) {
            true => AFTER + PENCIL,
            false => 0,
        };
        let room = room - GAP * (count as i32 - 1) - icons - own;
        let names = self
            .names(room)
            .into_iter()
            .zip(1..)
            .map(|(name, n)| Mark {
                wide: widget::measure(&name, BODY_STRONG)
                    + if n == self.screen { own } else { 0 },
                sign: Sign::Name(name),
            });
        iter::once(icon(Icon::Search))
            .chain(names)
            .chain(last)
            .collect()
    }

    /// What each page is told by, all of them together `room` wide if they
    /// can be: the longest are cut first, but never that of the page on view.
    fn names(&self, room: i32) -> Vec<String> {
        let names: Vec<(usize, String)> = (1..=self.pages.count())
            .map(|n| (n, self.pages.name(n).to_owned()))
            .map(|(n, name)| match name.trim() {
                "" => (n, n.to_string()),
                name => (n, name.to_owned()),
            })
            .collect();
        let wide = |name: &str| widget::measure(name, BODY_STRONG);
        let whole = |n: usize| n == self.screen;
        let mut left = room;
        let mut shares: Vec<i32> = Vec::new();
        names.iter().for_each(|(n, name)| {
            match whole(*n) {
                true => left -= wide(name),
                false => shares.push(wide(name)),
            };
        });
        let most = share(shares, left);
        names
            .into_iter()
            .map(|(n, name)| match whole(n) {
                true => name,
                false => cut(&name, BODY_STRONG, most)
                    .unwrap_or_else(|| n.to_string()),
            })
            .collect()
    }

    /// Adds `mark`, which stands for screen `n`, with its left end at `x`, on
    /// the bar whose top is at `y`.
    fn mark(
        &self,
        scene: &mut Scene<Id>,
        (n, mark): (usize, &Mark),
        (x, y): (i32, i32),
    ) {
        let id = Id::Screen(n);
        let middle = y + TALL / 2;
        let held = self.moving == Some(n);
        let shown = n == self.screen;
        let pencil = shown && self.page(n);
        let wide = match pencil {
            true => mark.wide - AFTER - PENCIL,
            false => mark.wide,
        };
        if shown {
            let under = Area::sized(x, middle + 24, wide, 4);
            scene.push(id, under, Look::fill(LINE_STRONG, 2.0));
        }
        if held {
            let chip = Area::sized(x - 18, middle - 32, mark.wide + 36, 64);
            scene.push(id, chip, Look::fill(FILL_INVERSE, RADIUS_S));
        }
        let (text, icon) = match held {
            true => (TEXT_INVERSE, TEXT_INVERSE),
            false => (TEXT_PRIMARY, ICON_DEFAULT),
        };
        let kind = if shown || held { BODY_STRONG } else { BODY };
        let (look, tall) = match &mark.sign {
            Sign::Icon(icon) => (
                Look::Icon {
                    color: ICON_DEFAULT,
                    icon: *icon,
                },
                MARK,
            ),
            Sign::Name(name) => {
                (Look::label(name, kind, text, Align::Center), 36)
            },
        };
        scene.push(
            id,
            Area::sized(x, middle - tall / 2, wide, tall),
            look,
        );
        if pencil {
            let look = Look::Icon {
                icon: Icon::Pen,
                color: icon,
            };
            let left = x + wide + AFTER;
            let at = Area::sized(left, middle - PENCIL / 2, PENCIL, PENCIL);
            scene.push(id, at, look);
        }
    }
}

/// How wide the bar is with `marks` on it.
fn across(marks: &[Mark]) -> i32 {
    let inner: i32 = marks
        .iter()
        .map(|mark| mark.wide)
        .sum();
    inner + GAP * (marks.len() as i32 - 1) + 2 * PAD
}

/// The most each of what is `wides` wide may be for all of it to be `room`
/// wide together, if that is less than some of it is.
fn share(mut wides: Vec<i32>, room: i32) -> i32 {
    wides.sort_unstable();
    let mut left = room.max(0);
    let count = wides.len();
    wides
        .into_iter()
        .enumerate()
        .find_map(|(n, wide)| {
            let each = left / (count - n) as i32;
            left -= wide;
            (wide > each).then_some(each)
        })
        .unwrap_or(i32::MAX)
}

/// `name` in `kind`, no wider than `most`: cut, if it takes that, or nothing,
/// if too little would be left of it to tell it by.
fn cut(name: &str, kind: Type, most: i32) -> Option<String> {
    if widget::measure(name, kind) <= most {
        return Some(name.to_owned());
    }
    let count = name.chars().count();
    (FEWEST..count)
        .rev()
        .map(|letters| widget::cut(name, letters))
        .find(|cut| widget::measure(cut, kind) <= most)
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::shelves::PAGES;

    /// How wide the bar of pages called `names` is on a screen 1620 wide, with
    /// screen `screen` on view, and what is told on it.
    fn told(names: &[&str], screen: usize) -> (i32, Vec<String>) {
        let mut pages = Pages::default();
        (1..names.len()).for_each(|_| pages.add());
        (1..)
            .zip(names)
            .for_each(|(n, name)| pages.rename(n, (*name).to_owned()));
        let bar = Bar {
            pages: &pages,
            moving: None,
            screen,
        };
        let marks = bar.marks(1620 - 2 * (SIDE + PAD));
        let wide = across(&marks);
        let told = marks
            .into_iter()
            .filter_map(|mark| match mark.sign {
                Sign::Name(name) => Some(name),
                Sign::Icon(_) => None,
            })
            .collect();
        (wide, told)
    }

    #[test]
    fn a_page_goes_by_its_name_or_else_its_number() {
        let (_, told) = told(&["To read", "", "Letters"], 1);
        assert_eq!(told, ["To read", "2", "Letters"]);
    }

    #[test]
    fn all_pages_are_on_the_bar_however_long_their_names() {
        let long = "Philosophy of the mind".to_owned();
        let names = [long.as_str(); PAGES];
        (0..=PAGES).for_each(|screen| {
            let (wide, told) = told(&names, screen);
            assert!(wide <= 1620 - 2 * SIDE, "{wide}: {told:?}");
            assert!(screen == 0 || told[screen - 1] == long, "whole");
        });
        let (_, told) = told(&["Notes", &long, "Papers"], 3);
        assert_eq!(told[1], long, "there is room for these");
    }
}
