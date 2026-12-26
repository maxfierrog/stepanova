//! # Quick Module
//!
//! Quick settings: the card that opens over any screen from the status
//! indicator, centred, like every overlay. It shows the battery, with the
//! pen's small beside what the tablet's is doing, and the time, the light row
//! (the lamp switch, ten equal steps, and boost), and six tiles: Wi-Fi,
//! Airplane, Rotation lock, Refresh, Sync, and Settings. Filled means on: for
//! the rotation lock, that the screen keeps its orientation. Wi-Fi's is wide,
//! as it says which network the tablet is on and how it stands, and it leads
//! to the others; Sync's says how the tablet stands with the server. If the
//! tablet holds several libraries, a row of its own says which this is, and
//! leads to the others too.
//! While it is open the whole screen is chrome; a tap outside closes it.

use std::hash::Hash;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Lamp;
use stepanova_core::profile::STEPS;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::CAPTION;
use stepanova_ui::token::DISPLAY;
use stepanova_ui::token::FILL_EMPTY;
use stepanova_ui::token::FILL_INVERSE;
use stepanova_ui::token::FILL_LEVEL;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::ICON_INVERSE;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::LINE_SUBTLE;
use stepanova_ui::token::PAPER;
use stepanova_ui::token::RADIUS_L;
use stepanova_ui::token::RADIUS_S;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::SMALL_STRONG;
use stepanova_ui::token::STROKE_CHOSEN;
use stepanova_ui::token::STROKE_DEFAULT;
use stepanova_ui::token::TEXT_INVERSE;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::TITLE;
use stepanova_ui::token::Type;
use stepanova_ui::widget;

use crate::os::battery::Charge;
use crate::os::clock::Now;
use crate::os::network::Link;

/* CONSTANTS */

/// The tiles but Wi-Fi's, each with its column and row.
const TILES: [(Tile, i32, i32); 5] = [
    (Tile::Airplane, 3, 0),
    (Tile::Rotation, 0, 1),
    (Tile::Refresh, 1, 1),
    (Tile::Sync, 2, 1),
    (Tile::Settings, 3, 1),
];
const CARD: (i32, i32) = (800, 637);
/// How big a tile is, and how far apart the columns and the rows are.
const TILE: (i32, i32) = (173, 160);
const COLUMN: i32 = 189;
const ROW: i32 = 176;
/// How far apart the light row's steps are.
const STRIDE: f32 = 58.4;
/// How wide a tile's name may be.
const NAME: i32 = 140;

/* ENUMERATIONS */

/// The widgets of quick settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// Everything outside the card.
    Outside,
    /// A light step, from 1.
    Step(u8),
    Tile(Tile),
    /// The card itself.
    Card,
    Boost,
    Lamp,
}

/// The tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Tile {
    Settings,
    Airplane,
    Rotation,
    Refresh,
    Library,
    Wifi,
    Sync,
}

/* API STRUCTURES */

/// What quick settings shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) battery: Option<u8>,
    pub(crate) charge: Option<Charge>,
    /// How the tablet stands with the server.
    pub(crate) server: &'static str,
    /// The pen's charge, if it has told it.
    pub(crate) pen: Option<u8>,
    pub(crate) clock: Clock,
    pub(crate) link: Link,
    pub(crate) guarded: bool,
    pub(crate) locked: bool,
    pub(crate) seeks: bool,
    pub(crate) lamp: Lamp,
    pub(crate) now: Now,
}

/* IMPLEMENTATIONS */

/// `lamp` after a tap on widget `id` of the light row.
pub(crate) fn lit(lamp: Lamp, id: Id) -> Lamp {
    match id {
        Id::Boost => Lamp {
            boost: !lamp.boost,
            ..lamp
        },
        Id::Lamp => Lamp {
            on: !lamp.shines(),
            boost: false,
            ..lamp
        },
        Id::Step(step) => Lamp {
            boost: false,
            on: true,
            step,
        },
        _ => lamp,
    }
}

/// Adds quick settings over everything else on a `size` screen, `wifi` the
/// network the tablet is on, or Wi-Fi itself, and how it stands, and `library`
/// the one Stepanova is inside, if the tablet holds others.
pub(crate) fn view(
    scene: &mut Scene<Id>,
    size: (i32, i32),
    facts: &Facts,
    (wifi, library): ((&str, &str), Option<&str>),
) {
    let tall = CARD.1 + library.map_or(0, |_| ROW);
    let x = (size.0 - CARD.0) / 2;
    let y = (size.1 - tall) / 2;
    let card = Area::sized(x, y, CARD.0, tall);
    let id = Id::Card;
    widget::modal(scene, size, (Id::Outside, id), card);
    let at =
        |dx: i32, dy: i32, w: i32, h: i32| Area::sized(x + dx, y + dy, w, h);
    battery(scene, facts, &at);
    clock(scene, facts.now, facts.clock, &at);
    fill(scene, id, at(30, 157, 740, 2), LINE_SUBTLE, 0.0);
    light(scene, facts.lamp, &at);
    let place = |col, row| (30 + col * COLUMN, 267 + row * ROW);
    let (x, y) = place(0, 0);
    let area = at(x, y, 2 * COLUMN + TILE.0, TILE.1);
    wide(scene, Tile::Wifi, area, wifi);
    if let Some(library) = library {
        let (x, y) = place(0, 2);
        let area = at(x, y, 3 * COLUMN + TILE.0, TILE.1);
        let says = (library, Tile::Library.label());
        wide(scene, Tile::Library, area, says);
    }
    TILES
        .iter()
        .for_each(|(tile, col, row)| {
            let (x, y) = place(*col, *row);
            let on = match tile {
                Tile::Airplane => facts.link == Link::Airplane,
                Tile::Rotation => facts.locked,
                _ => false,
            };
            let says = match tile {
                Tile::Sync => facts.server,
                _ => "",
            };
            let area = at(x, y, TILE.0, TILE.1);
            self::tile(scene, *tile, area, (on, says));
        });
}

/* Utilities for view */

impl Tile {
    fn icon(self) -> Icon {
        match self {
            Tile::Settings => Icon::Parameters,
            Tile::Airplane => Icon::Airplane,
            Tile::Rotation => Icon::Lock,
            Tile::Refresh => Icon::Refresh,
            Tile::Library => Icon::Library,
            Tile::Wifi => Icon::Network,
            Tile::Sync => Icon::Sync,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tile::Settings => "Settings",
            Tile::Airplane => "Airplane",
            Tile::Rotation => "Rotation lock",
            Tile::Refresh => "Refresh",
            Tile::Library => "Library",
            Tile::Wifi => "Wi-Fi",
            Tile::Sync => "Sync",
        }
    }
}

fn battery<F>(scene: &mut Scene<Id>, facts: &Facts, at: &F)
where
    F: Fn(i32, i32, i32, i32) -> Area,
{
    let id = Id::Card;
    let level = facts.battery.unwrap_or(0);
    fill(scene, id, at(30, 56, 108, 56), PAPER, RADIUS_L);
    ring(
        scene,
        id,
        at(30, 56, 108, 56),
        LINE_STRONG,
        STROKE_CHOSEN,
    );
    let width = (90 * i32::from(level) / 100).max(1);
    fill(
        scene,
        id,
        at(39, 65, width, 38),
        FILL_LEVEL,
        RADIUS_S,
    );
    fill(scene, id, at(140, 74, 6, 20), FILL_INVERSE, 3.0);
    let percent = facts
        .battery
        .map_or(String::new(), |l| format!("{l}%"));
    let state = match facts.charge {
        Some(Charge::Charging) => "Charging",
        Some(Charge::Full) => "Charged",
        _ => "",
    };
    let text = TEXT_PRIMARY;
    label(
        scene,
        id,
        at(170, 34, 300, 68),
        &percent,
        DISPLAY,
        text,
        Align::Start,
    );
    let text = TEXT_SECONDARY;
    label(
        scene,
        id,
        at(170, 106, 300, 27),
        state,
        CAPTION,
        text,
        Align::Start,
    );
    let Some(pen) = facts.pen else {
        return;
    };
    let after = match state {
        "" => 0,
        state => widget::measure(state, CAPTION) + 20,
    };
    let icon = Look::Icon {
        color: TEXT_SECONDARY,
        icon: Icon::Pen,
    };
    scene.push(id, at(168 + after, 104, 30, 30), icon);
    label(
        scene,
        id,
        at(202 + after, 106, 100, 27),
        &format!("{pen}%"),
        CAPTION,
        text,
        Align::Start,
    );
}

fn clock<F>(scene: &mut Scene<Id>, now: Now, clock: Clock, at: &F)
where
    F: Fn(i32, i32, i32, i32) -> Area,
{
    let id = Id::Card;
    let time = now.time(clock);
    let date = now.date();
    let text = TEXT_PRIMARY;
    label(
        scene,
        id,
        at(540, 42, 230, 53),
        &time,
        TITLE,
        text,
        Align::End,
    );
    let text = TEXT_SECONDARY;
    label(
        scene,
        id,
        at(540, 99, 230, 27),
        &date,
        CAPTION,
        text,
        Align::End,
    );
}

fn light<F>(scene: &mut Scene<Id>, lamp: Lamp, at: &F)
where
    F: Fn(i32, i32, i32, i32) -> Area,
{
    let (x, y, _, _) = at(30, 183, 60, 60)
        .bounds()
        .unwrap_or_default();
    let lamps = (Icon::LampOn, Icon::LampOff);
    widget::switch(scene, Id::Lamp, (x, y), lamp.shines(), lamps);
    (1..=STEPS).for_each(|step| {
        let x = 114 + (f32::from(step - 1) * STRIDE).round() as i32;
        let area = at(x, 191, 46, 44);
        let shade = match lamp.lights(step) {
            true => FILL_LEVEL,
            false => FILL_EMPTY,
        };
        let id = Id::Step(step);
        fill(scene, id, area, shade, RADIUS_S);
        scene.target(id, area.grow(6));
    });
    let (x, y, _, _) = at(710, 183, 60, 60)
        .bounds()
        .unwrap_or_default();
    let boosts = (Icon::BoostOn, Icon::Boost);
    widget::switch(scene, Id::Boost, (x, y), lamp.boost, boosts);
}

/// A wide tile filling `area`: the `name` of what the tablet is on, or in, and
/// what is said of that.
fn wide(
    scene: &mut Scene<Id>,
    tile: Tile,
    area: Area,
    (name, says): (&str, &str),
) {
    let id = Id::Tile(tile);
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let wide = area.size().0 - 44;
    fill(scene, id, area, PAPER, RADIUS_L);
    ring(scene, id, area, LINE_SUBTLE, STROKE_DEFAULT);
    let icon = Look::Icon {
        color: ICON_DEFAULT,
        icon: tile.icon(),
    };
    scene.push(id, Area::sized(x + 22, y + 22, 40, 40), icon);
    let at = Area::sized(x + 22, y + 70, wide, 41);
    widget::text(scene, id, at, name, HEADING, TEXT_PRIMARY);
    let at = Area::sized(x + 22, y + 113, wide, 31);
    widget::text(scene, id, at, says, SMALL, TEXT_SECONDARY);
    scene.target(id, area);
}

/// A tile filling `area`: filled if it is `on`, its name on the last lines,
/// or, if it `says` anything, above that, as Wi-Fi's is.
fn tile(
    scene: &mut Scene<Id>,
    tile: Tile,
    area: Area,
    (on, says): (bool, &str),
) {
    let id = Id::Tile(tile);
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let (inset, color, kind) = match on {
        true => (20, TEXT_INVERSE, SMALL_STRONG),
        false => (22, TEXT_SECONDARY, SMALL),
    };
    match on {
        true => fill(scene, id, area, FILL_INVERSE, RADIUS_L),
        false => {
            fill(scene, id, area, PAPER, RADIUS_L);
            ring(scene, id, area, LINE_SUBTLE, STROKE_DEFAULT);
        },
    }
    let icon = Look::Icon {
        color: if on { ICON_INVERSE } else { ICON_DEFAULT },
        icon: tile.icon(),
    };
    scene.push(
        id,
        Area::sized(x + inset, y + inset, 40, 40),
        icon,
    );
    if !says.is_empty() {
        let at = Area::sized(x + inset, y + 84, NAME, 31);
        widget::text(
            scene,
            id,
            at,
            tile.label(),
            SMALL_STRONG,
            TEXT_PRIMARY,
        );
        let at = Area::sized(x + inset, y + 114, NAME, 27);
        widget::text(scene, id, at, says, CAPTION, TEXT_SECONDARY);
        return scene.target(id, area);
    }
    let lines = widget::wrap(tile.label(), kind, NAME, 2);
    lines
        .iter()
        .rev()
        .zip(0..)
        .for_each(|(line, n)| {
            let at = Area::sized(x + inset, y + 111 - 27 * n, NAME, 31);
            label(scene, id, at, line, kind, color, Align::Start);
        });
    scene.target(id, area);
}

fn label(
    scene: &mut Scene<Id>,
    id: Id,
    area: Area,
    text: &str,
    kind: Type,
    color: u8,
    align: Align,
) {
    if text.is_empty() {
        return;
    }
    let look = Look::label(text, kind, color, align);
    scene.push(id, area, look);
}

fn fill(scene: &mut Scene<Id>, id: Id, area: Area, color: u8, radius: f32) {
    scene.push(id, area, Look::fill(color, radius));
}

fn ring(scene: &mut Scene<Id>, id: Id, area: Area, color: u8, width: f32) {
    let look = Look::ring(color, width, RADIUS_L);
    scene.push(id, area, look);
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_ui::geom::Point;

    fn facts() -> Facts {
        Facts {
            lamp: Lamp::default(),
            guarded: false,
            locked: false,
            charge: Some(Charge::Charging),
            server: "Connected",
            pen: Some(95),
            clock: Clock::Full,
            now: Now::default(),
            battery: Some(82),
            link: Link::Online,
            seeks: false,
        }
    }

    #[test]
    fn the_card_floats_centred_and_closes_from_outside() {
        let mut scene: Scene<Id> = Scene::new();
        let named = (("Home", "Connected"), None);
        view(&mut scene, (1620, 2160), &facts(), named);
        assert_eq!(scene.hit(Point::new(100, 100)), Some(Id::Outside));
        assert_eq!(scene.hit(Point::new(800, 900)), Some(Id::Card));
        assert_eq!(scene.hit(Point::new(470, 975)), Some(Id::Lamp));
        assert_eq!(scene.hit(Point::new(545, 975)), Some(Id::Step(1)));
        assert_eq!(scene.hit(Point::new(1150, 975)), Some(Id::Boost));
        let tile = |x, y| scene.hit(Point::new(x, y));
        assert_eq!(tile(720, 1286), Some(Id::Tile(Tile::Refresh)));
        assert_eq!(
            tile(980, 1110),
            Some(Id::Tile(Tile::Wifi)),
            "it is wide"
        );
        assert_eq!(tile(1020, 1110), Some(Id::Tile(Tile::Airplane)));
        assert_eq!(scene.holes(), &[Area::sized(0, 0, 1620, 2160)]);
        assert_eq!(tile(800, 1420), Some(Id::Outside));
        let mut scene: Scene<Id> = Scene::new();
        let named = (("Home", "Connected"), Some("Work"));
        view(&mut scene, (1620, 2160), &facts(), named);
        let library = scene.hit(Point::new(800, 1380));
        assert_eq!(library, Some(Id::Tile(Tile::Library)));
    }

    #[test]
    fn every_tiles_name_fits_it() {
        TILES
            .iter()
            .for_each(|(tile, ..)| {
                let lines = widget::wrap(tile.label(), SMALL_STRONG, NAME, 2);
                assert_eq!(
                    lines.join(" "),
                    tile.label(),
                    "whole, in two lines"
                );
            });
        [
            "Not all sent",
            "Not paired",
            "Not usable",
            "Connected",
        ]
        .iter()
        .for_each(|says| {
            let wide = widget::measure(says, CAPTION);
            assert!(wide <= NAME, "{says}: {wide}");
        });
    }

    #[test]
    fn the_lamp_steps_and_boosts() {
        let dark = Lamp::default();
        assert_eq!(dark.level(), 0.0);
        let bright = lit(dark, Id::Step(10));
        assert!((bright.level() - 0.8).abs() < 1e-6);
        let low = lit(bright, Id::Step(3));
        let boosted = lit(low, Id::Boost);
        assert_eq!(boosted.level(), 1.0, "past every step");
        assert!((1..=STEPS).all(|step| boosted.lights(step)));
        assert_eq!(lit(boosted, Id::Boost), low, "as it was before");
        assert_eq!(lit(boosted, Id::Step(4)), lit(low, Id::Step(4)));
        assert_eq!(lit(lit(dark, Id::Boost), Id::Boost), dark);
        let out = lit(boosted, Id::Lamp);
        assert_eq!(out.level(), 0.0);
        assert_eq!(lit(out, Id::Lamp), low);
    }
}
