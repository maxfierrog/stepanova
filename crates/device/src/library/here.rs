//! # Here Module
//!
//! Where in the library's spaces the person is: the space on view, and those
//! around it that they came through. Each of these is kept as it was left,
//! on the screen the next was opened from, and scrolled as it was, to go
//! back to. The way to the space on view stands midway between the top of the
//! screen and the first section's title, each space on it as on the map: its
//! folder, or the library's mark, beside its name, which is bold for the one on
//! view, all on a tile. A tap on one goes there, and on the last shows its
//! card. If there is no room for all of them, those in the middle give way.

use std::borrow::Cow;
use std::collections::HashMap;
use std::mem;

use stepanova_core::hash::DocID;
use stepanova_core::profile::Profile;
use stepanova_core::shelves::Page;
use stepanova_core::spaces::HOME;
use stepanova_core::spaces::Space;
use stepanova_core::spaces::Spaces;
use stepanova_core::version::Stamp;
use stepanova_ui::folder::MOST;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::FILL_QUIET;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::RADIUS_M;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::Type;
use stepanova_ui::widget;

use crate::library::pages::Pages;

/* CONSTANTS */

/// Where the way starts, how far down the middle of it is, how tall its tiles
/// are, and how far in from their sides what is on them.
const LEFT: i32 = 60;
const MIDDLE: i32 = 54;
const TALL: i32 = 56;
const INSET: i32 = 16;
/// How far down a finger still means it.
const REACH: i32 = 96;
/// How large a folder is, and the library's mark, as on the map, and the gap
/// to the name beside it.
const FOLDER: i32 = 42;
const MARK: i32 = 32;
const BESIDE: i32 = 12;
/// How wide what is between two spaces is, and the arrow in the middle of it.
const BETWEEN: i32 = 42;
const ARROW: i32 = 26;
/// How far it stays from the right edge, for the status to be there.
const RIGHT: i32 = 160;
/// What stands for the spaces left out.
const REST: &str = "\u{2026}";

/* ENUMERATIONS */

/// The widgets of the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The space with this id.
    Space(u16),
    /// What is between spaces, which answers no taps.
    Between,
}

/* API STRUCTURES */

/// Where the person is, and the library's spaces.
#[derive(Default)]
pub(crate) struct Here {
    pub(crate) spaces: Spaces,
    /// The spaces around this one that the person came through, the outermost
    /// first.
    left: Vec<Left>,
    /// How home is divided.
    home: Vec<Page>,
    /// For every space deeper in this one, the space right within this one
    /// that leads there.
    under: HashMap<u16, u16>,
    /// The way from home to this space, as it was when the person got here.
    way: Vec<u16>,
    /// The id a new space has, if there can be one.
    pub(crate) vacant: Option<u16>,
    pub(crate) id: u16,
}

/// A space right within the one on view, how many documents are in it, and of
/// these the first ones in the order they came in, the place of the first, and
/// when the last was created.
pub(crate) struct Within<'a> {
    pub(crate) top: Vec<DocID>,
    pub(crate) created: Option<Stamp>,
    pub(crate) first: Option<usize>,
    pub(crate) space: &'a Space,
    pub(crate) count: usize,
}

/// A space as it was left: the screen the next one was opened from, and how
/// far its sections were scrolled.
pub(crate) struct Left {
    pub(crate) screen: usize,
    pub(crate) pages: Pages,
    id: u16,
}

/* STRUCTURES */

/// What is in a space, as it is counted.
struct Held {
    top: Vec<DocID>,
    first: usize,
    count: usize,
    last: Stamp,
}

/* IMPLEMENTATIONS */

impl Here {
    /// How the space `id` is divided.
    fn divided(&self, id: u16) -> Pages {
        Pages::new(match id {
            HOME => self.home.clone(),
            id => self.spaces.pages(id).to_vec(),
        })
    }

    /// Takes in the spaces `profile` has, `screen` being the one on view, and
    /// `pages` how the space there is divided: where the person is now, if
    /// that space is there no more, or is divided otherwise. What was left on
    /// the way and is no longer on it is forgotten.
    pub(crate) fn learn(
        &mut self,
        profile: &Profile,
        (screen, pages): (usize, &Pages),
    ) -> Option<Left> {
        self.home
            .clone_from(&profile.pages);
        self.spaces
            .clone_from(&profile.spaces);
        self.vacant = profile.vacant();
        let id = self.nearest();
        let moved = id != self.id;
        let back = moved
            .then(|| self.back(id))
            .flatten();
        self.go(id);
        let path = self.spaces.path(id);
        let left = mem::take(&mut self.left);
        self.left = left
            .into_iter()
            .filter(|left| left.id != id && path.contains(&left.id))
            .map(|left| self.renewed(left))
            .collect();
        match back {
            Some(left) => Some(self.renewed(left)),
            None => {
                let now = self.divided(id);
                (moved || now.kept() != pages.kept()).then_some(Left {
                    screen: if moved { 1 } else { screen },
                    pages: now,
                    id,
                })
            },
        }
    }

    /// This space, or the nearest around it that is there. Of one that is not,
    /// and that held nothing, the way to it is the only trace there is.
    fn nearest(&self) -> u16 {
        self.way
            .iter()
            .rev()
            .map(|id| self.spaces.near(*id))
            .find(|id| *id != HOME)
            .unwrap_or(HOME)
    }

    /// `left`, divided as it is now, seen from its first documents if that is
    /// otherwise than as it was left.
    fn renewed(&self, left: Left) -> Left {
        let pages = self.divided(left.id);
        match pages.kept() == left.pages.kept() {
            false => Left { pages, ..left },
            true => left,
        }
    }

    /// Goes to the space `id`.
    fn go(&mut self, id: u16) {
        self.under = self
            .spaces
            .within(id)
            .into_iter()
            .flat_map(|space| {
                let deeper = self.spaces.below(space.id);
                deeper
                    .into_iter()
                    .map(|deep| (deep, space.id))
            })
            .collect();
        self.way = self.spaces.path(id);
        self.id = id;
    }

    /// Goes to the space `id`, wherever it is, this one being left on `screen`
    /// and divided as `pages` says: as it was left, if the person came through
    /// it, and else on its first page. What they came through on the way there
    /// stays as they left it, to go back to.
    pub(crate) fn enter(
        &mut self,
        id: u16,
        (screen, pages): (usize, Pages),
    ) -> Left {
        self.left.push(Left {
            id: self.id,
            screen,
            pages,
        });
        let path = self.spaces.path(id);
        self.left
            .retain(|left| path.contains(&left.id));
        let back = self.back(id);
        self.go(id);
        back.unwrap_or_else(|| Left {
            pages: self.divided(id),
            screen: 1,
            id,
        })
    }

    /// Goes to the space `id`, one around this one: as it was left, if the
    /// person came through it, and else how it is divided, and which space
    /// within it leads to where they were.
    pub(crate) fn climb(&mut self, id: u16) -> Result<Left, (Pages, u16)> {
        let path = self.spaces.path(self.id);
        let at = path
            .iter()
            .position(|on| *on == id)
            .unwrap_or_default();
        let next = path.get(at + 1).copied();
        let back = self.back(id);
        self.go(id);
        back.ok_or_else(|| (self.divided(id), next.unwrap_or(id)))
    }

    /// Takes out how the space `id` was left, if the person came through it,
    /// and all they went to from there.
    fn back(&mut self, id: u16) -> Option<Left> {
        let at = self
            .left
            .iter()
            .position(|left| left.id == id)?;
        self.left
            .split_off(at)
            .into_iter()
            .next()
    }

    /// The space around this one, if this is not home.
    pub(crate) fn around(&self) -> Option<u16> {
        (self.id != HOME).then(|| self.spaces.around(self.id))
    }

    /// Whether `doc` is in this space, or in one within it.
    pub(crate) fn holds(&self, doc: DocID) -> bool {
        let at = self.spaces.at(&doc);
        [HOME, at].contains(&self.id) || self.under.contains_key(&at)
    }

    /// The spaces right within this one, by name, and what of `docs`, each with
    /// when it was created, is in them, with the first [`MOST`] of each.
    pub(crate) fn within(
        &self,
        docs: impl Iterator<Item = (DocID, Stamp)>,
    ) -> Vec<Within<'_>> {
        let mut held: HashMap<u16, Held> = HashMap::new();
        docs.enumerate()
            .filter_map(|(n, (doc, created))| {
                let space = self
                    .under
                    .get(&self.spaces.at(&doc))?;
                Some((n, *space, (doc, created)))
            })
            .for_each(|(n, space, (doc, created))| {
                let held = held.entry(space).or_insert(Held {
                    top: Vec::new(),
                    last: created,
                    count: 0,
                    first: n,
                });
                if held.count < MOST {
                    held.top.push(doc);
                }
                held.last = created.max(held.last);
                held.count += 1;
            });
        self.spaces
            .within(self.id)
            .into_iter()
            .map(|space| {
                let held = held.remove(&space.id);
                Within {
                    count: held
                        .as_ref()
                        .map_or(0, |held| held.count),
                    created: held.as_ref().map(|held| held.last),
                    first: held
                        .as_ref()
                        .map(|held| held.first),
                    top: held.map_or(Vec::new(), |held| held.top),
                    space,
                }
            })
            .collect()
    }

    /// Adds the way to the space on view, at the top left of a screen `width`
    /// wide, in grey unless it is `live`, and
    /// answers taps.
    pub(crate) fn view(&self, scene: &mut Scene<Id>, width: i32, live: bool) {
        let path = self.spaces.path(self.id);
        let room = width - LEFT - RIGHT;
        let shown = fitting(&path, room, |id| self.spaces.name(id));
        let last = shown.len().saturating_sub(1);
        shown
            .into_iter()
            .enumerate()
            .fold(LEFT, |x, (n, (id, name))| {
                let x = match n {
                    0 => x,
                    _ => between(scene, x),
                };
                step(scene, x, (id, &name), (n == last, live))
            });
    }
}

/// Adds the space `space`, called `name`, from `x` on, on a tile: in bold if it is the one
/// on view, `here`, and in grey without a tile unless it is `live`, and
/// answers taps. Returns where it ends.
fn step(
    scene: &mut Scene<Id>,
    x: i32,
    (space, name): (u16, &str),
    (here, live): (bool, bool),
) -> i32 {
    let id = Id::Space(space);
    let kind = if here { BODY_STRONG } else { BODY };
    let end = x + broad(space, name, kind);
    let (icon, side) = mark(space);
    let color = if live { ICON_DEFAULT } else { TEXT_SECONDARY };
    if live {
        let tile = Area::sized(x, MIDDLE - TALL / 2, end - x, TALL);
        scene.push(id, tile, Look::fill(FILL_QUIET, RADIUS_M));
    }
    let area = Area::sized(x + INSET, MIDDLE - side / 2, side, side);
    scene.push(id, area, Look::Icon { icon, color });
    let left = x + INSET + side + BESIDE;
    let tone = if live { TEXT_PRIMARY } else { TEXT_SECONDARY };
    let line = Area::new(left, MIDDLE - 18, end, MIDDLE + 18);
    widget::text(scene, id, line, name, kind, tone);
    if live {
        let reach = Area::new(x - BETWEEN / 2, 0, end + BETWEEN / 2, REACH);
        scene.target(id, reach);
        scene.run(id);
    }
    end
}

/// What stands beside the name of the space `id`, and how large.
fn mark(id: u16) -> (Icon, i32) {
    match id {
        HOME => (Icon::Library, MARK),
        _ => (Icon::Folder, FOLDER),
    }
}

/// How wide the tile of the space `id`, called `name` in `kind`, is.
fn broad(id: u16, name: &str, kind: Type) -> i32 {
    let (_, side) = mark(id);
    2 * INSET + side + BESIDE + widget::measure(name, kind)
}

/// Adds what is between two spaces, the first of which ends at `x`: where the
/// second starts.
fn between(scene: &mut Scene<Id>, x: i32) -> i32 {
    let left = x + (BETWEEN - ARROW) / 2;
    let area = Area::sized(left, MIDDLE - ARROW / 2, ARROW, ARROW);
    let arrow = Look::Icon {
        color: TEXT_SECONDARY,
        icon: Icon::Right,
    };
    scene.push(Id::Between, area, arrow);
    x + BETWEEN
}

/// The spaces of `path`, each called as `name` says, as far as there is
/// `room`: in place of those in the middle there is no room for, the last of
/// them, as dots; and if that is not enough, the longest names cut.
fn fitting<'a>(
    path: &[u16],
    room: i32,
    name: impl Fn(u16) -> &'a str,
) -> Vec<(u16, Cow<'a, str>)> {
    let without = |out: usize| -> Vec<(u16, Cow<'a, str>)> {
        path.iter()
            .enumerate()
            .filter(|(n, _)| *n == 0 || *n >= out)
            .map(|(n, id)| match n > 0 && n == out && out > 0 {
                true => (*id, Cow::Borrowed(REST)),
                false => (*id, Cow::Borrowed(name(*id))),
            })
            .collect()
    };
    let wide = |shown: &[(u16, Cow<'a, str>)]| -> i32 {
        shown
            .iter()
            .map(|(id, name)| broad(*id, name, BODY_STRONG) + BETWEEN)
            .sum()
    };
    (0..path.len().saturating_sub(1).max(1))
        .map(without)
        .find(|shown| wide(shown) <= room)
        .unwrap_or_else(|| {
            shortened(without(path.len().saturating_sub(2)), room)
        })
}

/// `shown` in `room`: the names wider than all can be, cut to that.
fn shortened<'a>(
    shown: Vec<(u16, Cow<'a, str>)>,
    room: i32,
) -> Vec<(u16, Cow<'a, str>)> {
    let bare = |id: u16| broad(id, "", BODY_STRONG) + BETWEEN;
    let taken: i32 = shown
        .iter()
        .map(|(id, _)| bare(*id))
        .sum();
    let widths: Vec<i32> = shown
        .iter()
        .map(|(_, name)| widget::measure(name, BODY_STRONG))
        .collect();
    let fits = |most: i32| {
        let wide: i32 = widths
            .iter()
            .map(|wide| most.min(*wide))
            .sum();
        taken + wide <= room
    };
    let most = (0..=room)
        .rev()
        .find(|most| fits(*most))
        .unwrap_or_default();
    shown
        .into_iter()
        .map(|(id, name)| {
            let cut = widget::fitted(&name, BODY_STRONG, most);
            (id, cut.map_or(name, Cow::Owned))
        })
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn the_way_keeps_clear_of_what_is_beside_it_whatever_the_names() {
        let long = "What the reading group is to read this ";
        let mut profile = Profile::default();
        let spaces = &mut profile.spaces;
        spaces.seat(HOME, long, HOME);
        spaces.seat(1, long, HOME);
        spaces.seat(2, "Essays", 1);
        spaces.seat(3, long, 2);
        let room = 1620 - LEFT - RIGHT;
        [1, 2, 3]
            .into_iter()
            .for_each(|id| {
                let shown =
                    fitting(&spaces.path(id), room, |id| spaces.name(id));
                let wide: i32 = shown
                    .iter()
                    .map(|(id, name)| broad(*id, name, BODY_STRONG) + BETWEEN)
                    .sum();
                assert!(wide <= room, "{shown:?}");
                assert!(shown.iter().all(|(id, name)| {
                    name.len() > 9
                        || **name == *spaces.name(*id)
                        || **name == *REST
                }));
            });
    }

    #[test]
    fn a_space_that_goes_leaves_one_in_the_space_around_it() {
        let mut profile = Profile::default();
        profile
            .spaces
            .seat(1, "Science", HOME);
        profile
            .spaces
            .seat(3, "Physics", 1);
        profile
            .spaces
            .seat(5, "New space", 3);
        let mut here = Here::default();
        let pages = Pages::new(Vec::new());
        here.learn(&profile, (1, &pages));
        [1, 3, 5]
            .into_iter()
            .for_each(|id| {
                here.enter(id, (2, Pages::new(Vec::new())));
            });
        let mut gone = |id| {
            profile.spaces.remove(id);
            here.spaces.remove(id);
            let left = here.learn(&profile, (1, &pages));
            (here.id, left.map(|left| left.screen))
        };
        assert_eq!(gone(5), (3, Some(2)), "as it was left");
        assert_eq!(gone(3), (1, Some(2)));
        assert_eq!(gone(1), (HOME, Some(2)));
    }

    #[test]
    fn the_way_leaves_out_the_middle_if_it_is_long() {
        let path = [0, 1, 2, 3, 4];
        let name = |id| ["Home", "Science", "Physics", "Rivers", "Papers"][id];
        let shown = |room| -> Vec<(u16, String)> {
            fitting(&path, room, |id| name(usize::from(id)))
                .into_iter()
                .map(|(id, name)| (id, name.into_owned()))
                .collect()
        };
        let told = |all: Vec<(u16, String)>| {
            all.into_iter()
                .map(|(_, name)| name)
                .collect::<Vec<String>>()
                .join(" ")
        };
        assert_eq!(
            told(shown(1200)),
            "Home Science Physics Rivers Papers"
        );
        let few = shown(820);
        assert_eq!(few[1], (2, REST.into()), "to the last left out");
        assert_eq!(told(few), "Home \u{2026} Rivers Papers");
        assert_eq!(
            told(shown(10)),
            "Home \u{2026} Papers",
            "at least"
        );
        let lone = fitting(&[0], 10, |_| "Home");
        assert_eq!(lone, [(0, Cow::Borrowed("Home"))]);
    }
}
