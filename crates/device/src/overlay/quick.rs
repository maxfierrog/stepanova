//! # Quick Module
//!
//! Quick settings: the card that opens over any screen from the status
//! indicator, centred, like every overlay. It shows the battery and the time,
//! the light row (the lamp switch, ten equal steps, and boost), and six tiles:
//! Wi-Fi, Airplane, Rotation lock, Refresh, Sync, and Settings. Filled means
//! on: for the rotation lock, that the screen keeps its orientation.
//! While it is open the whole screen is chrome; a tap outside closes it.

use std::hash::Hash;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Lamp;
use stepanova_core::profile::STEPS;

use crate::os::battery::Charge;
use crate::os::clock::Now;
use crate::os::network::Link;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::CAPTION;
use crate::ui::token::DISPLAY;
use crate::ui::token::FILL_EMPTY;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::FILL_LEVEL;
use crate::ui::token::ICON_DEFAULT;
use crate::ui::token::ICON_INVERSE;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::LINE_SUBTLE;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::RADIUS_S;
use crate::ui::token::SMALL;
use crate::ui::token::SMALL_STRONG;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_INVERSE;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::token::Type;
use crate::ui::widget;

/* CONSTANTS */

const TILES: [Tile; 6] = [
    Tile::Wifi,
    Tile::Airplane,
    Tile::Rotation,
    Tile::Refresh,
    Tile::Sync,
    Tile::Settings,
];
const CARD: (i32, i32) = (640, 637);
/// The light row's steps.
/// How wide a tile's name may be.
const NAME: i32 = 152;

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
    Wifi,
    Sync,
}

/* API STRUCTURES */

/// What quick settings shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) battery: Option<u8>,
    pub(crate) charge: Option<Charge>,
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

/// Adds quick settings over everything else on a `size` screen.
pub(crate) fn view<I>(scene: &mut Scene<I>, size: (i32, i32), facts: &Facts)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let x = (size.0 - CARD.0) / 2;
    let y = (size.1 - CARD.1) / 2;
    let card = Area::sized(x, y, CARD.0, CARD.1);
    let id = Id::Card.into();
    widget::modal(scene, size, (Id::Outside.into(), id), card);
    let at =
        |dx: i32, dy: i32, w: i32, h: i32| Area::sized(x + dx, y + dy, w, h);
    battery(scene, facts, &at);
    clock(scene, facts.now, facts.clock, &at);
    fill(scene, id, at(30, 157, 580, 2), LINE_SUBTLE, 0.0);
    light(scene, facts.lamp, &at);
    TILES
        .iter()
        .enumerate()
        .for_each(|(n, tile)| {
            let (col, row) = (n as i32 % 3, n as i32 / 3);
            let area = at(30 + col * 196, 267 + row * 176, 180, 160);
            let on = match tile {
                Tile::Airplane => facts.link == Link::Airplane,
                Tile::Wifi => facts.link != Link::Airplane,
                Tile::Rotation => facts.locked,
                _ => false,
            };
            let name = match tile {
                Tile::Wifi if facts.seeks => "Joining\u{2026}",
                tile => tile.label(),
            };
            self::tile(scene, (*tile, name), area, on);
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
            Tile::Wifi => "Wi-Fi",
            Tile::Sync => "Sync",
        }
    }
}

fn battery<I, F>(scene: &mut Scene<I>, facts: &Facts, at: &F)
where
    I: Copy + Eq + Hash + From<Id>,
    F: Fn(i32, i32, i32, i32) -> Area,
{
    let id = Id::Card.into();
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
}

fn clock<I, F>(scene: &mut Scene<I>, now: Now, clock: Clock, at: &F)
where
    I: Copy + Eq + Hash + From<Id>,
    F: Fn(i32, i32, i32, i32) -> Area,
{
    let id = Id::Card.into();
    let time = now.time(clock);
    let date = now.date();
    let text = TEXT_PRIMARY;
    label(
        scene,
        id,
        at(380, 42, 230, 53),
        &time,
        TITLE,
        text,
        Align::End,
    );
    let text = TEXT_SECONDARY;
    label(
        scene,
        id,
        at(380, 99, 230, 27),
        &date,
        CAPTION,
        text,
        Align::End,
    );
}

fn light<I, F>(scene: &mut Scene<I>, lamp: Lamp, at: &F)
where
    I: Copy + Eq + Hash + From<Id>,
    F: Fn(i32, i32, i32, i32) -> Area,
{
    let (x, y, _, _) = at(30, 183, 60, 60)
        .bounds()
        .unwrap_or_default();
    let lamps = (Icon::LampOn, Icon::LampOff);
    widget::switch(
        scene,
        Id::Lamp.into(),
        (x, y),
        lamp.shines(),
        lamps,
    );
    (1..=STEPS).for_each(|step| {
        let x = 114 + (f32::from(step - 1) * 42.44).round() as i32;
        let area = at(x, 191, 30, 44);
        let shade = match lamp.lights(step) {
            true => FILL_LEVEL,
            false => FILL_EMPTY,
        };
        let id = Id::Step(step).into();
        fill(scene, id, area, shade, RADIUS_S);
        scene.target(id, area.grow(6));
    });
    let (x, y, _, _) = at(550, 183, 60, 60)
        .bounds()
        .unwrap_or_default();
    let boosts = (Icon::BoostOn, Icon::Boost);
    widget::switch(
        scene,
        Id::Boost.into(),
        (x, y),
        lamp.boost,
        boosts,
    );
}

fn tile<I>(
    scene: &mut Scene<I>,
    (tile, name): (Tile, &str),
    area: Area,
    on: bool,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = Id::Tile(tile).into();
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
    let lines = widget::wrap(name, kind, NAME, 2);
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

fn label<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    text: &str,
    kind: Type,
    color: u8,
    align: Align,
) where
    I: Copy + Eq + Hash,
{
    if text.is_empty() {
        return;
    }
    let look = Look::label(text, kind, color, align);
    scene.push(id, area, look);
}

fn fill<I>(scene: &mut Scene<I>, id: I, area: Area, color: u8, radius: f32)
where
    I: Copy + Eq + Hash,
{
    scene.push(id, area, Look::fill(color, radius));
}

fn ring<I>(scene: &mut Scene<I>, id: I, area: Area, color: u8, width: f32)
where
    I: Copy + Eq + Hash,
{
    let look = Look::ring(color, width, RADIUS_L);
    scene.push(id, area, look);
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::ui::geom::Point;

    fn facts() -> Facts {
        Facts {
            lamp: Lamp::default(),
            guarded: false,
            locked: false,
            charge: Some(Charge::Charging),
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
        view(&mut scene, (1620, 2160), &facts());
        assert_eq!(scene.hit(Point::new(100, 100)), Some(Id::Outside));
        assert_eq!(scene.hit(Point::new(800, 900)), Some(Id::Card));
        assert_eq!(scene.hit(Point::new(550, 975)), Some(Id::Lamp));
        assert_eq!(scene.hit(Point::new(619, 975)), Some(Id::Step(1)));
        assert_eq!(scene.hit(Point::new(1067, 975)), Some(Id::Boost));
        let refresh = scene.hit(Point::new(610, 1286));
        assert_eq!(refresh, Some(Id::Tile(Tile::Refresh)));
        assert_eq!(scene.holes(), &[Area::sized(0, 0, 1620, 2160)]);
    }

    #[test]
    fn every_tiles_name_fits_it() {
        TILES.iter().for_each(|tile| {
            let lines = widget::wrap(tile.label(), SMALL_STRONG, NAME, 2);
            assert_eq!(
                lines.join(" "),
                tile.label(),
                "whole, in two lines"
            );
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
