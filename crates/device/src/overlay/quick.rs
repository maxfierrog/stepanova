//! # Quick Module
//!
//! Quick settings: the card that opens over any screen from the status
//! indicator, centred, like every overlay. It shows the battery and the time,
//! the light row (the lamp switch, ten equal steps, and boost), and six tiles:
//! Wi-Fi, Airplane, Rotation, Refresh, Sync, and Settings. Filled means on.
//! While it is open the whole screen is chrome; a tap outside closes it.

use std::hash::Hash;

use crate::os::battery::Charge;
use crate::os::clock::Now;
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
use crate::ui::token::LINE_DEFAULT;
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

/* CONSTANTS */

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct",
    "Nov", "Dec",
];
const TILES: [Tile; 6] = [
    Tile::Wifi,
    Tile::Airplane,
    Tile::Rotation,
    Tile::Refresh,
    Tile::Sync,
    Tile::Settings,
];
const CARD: (i32, i32) = (640, 637);
const STEPS: u8 = 10;
const NORMAL: f32 = 0.8;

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

/// The front light as the light row sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lamp {
    pub(crate) boost: bool,
    pub(crate) step: u8,
    pub(crate) on: bool,
}

/// What quick settings shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) battery: Option<u8>,
    pub(crate) charge: Option<Charge>,
    pub(crate) wifi: bool,
    pub(crate) lamp: Lamp,
    pub(crate) now: Now,
}

/* IMPLEMENTATIONS */

impl Lamp {
    /// The lamp at a brightness, given as a fraction of the maximum.
    pub(crate) fn at(level: Option<f32>) -> Self {
        let level = level.unwrap_or(0.0);
        let steps = (level / NORMAL * f32::from(STEPS)).round() as u8;
        Self {
            step: steps.clamp(1, STEPS),
            on: level > 0.0,
            boost: false,
        }
    }

    /// The brightness, as a fraction of the maximum. Boost raises the whole
    /// step table to full brightness at the top step.
    pub(crate) fn level(&self) -> f32 {
        if !self.on {
            return 0.0;
        }
        let top = if self.boost { 1.0 } else { NORMAL };
        top * f32::from(self.step) / f32::from(STEPS)
    }

    /// Applies a tap on the light row.
    pub(crate) fn tap(&mut self, id: Id) {
        match id {
            Id::Step(step) => {
                self.step = step;
                self.on = true;
            },
            Id::Boost => self.boost ^= true,
            Id::Lamp => self.on ^= true,
            _ => {},
        }
    }
}

/// Adds quick settings over everything else on a `size` screen.
pub(crate) fn view<I>(scene: &mut Scene<I>, size: (i32, i32), facts: &Facts)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let screen = Area::sized(0, 0, size.0, size.1);
    scene.target(Id::Outside.into(), screen);
    scene.hole(screen);
    let x = (size.0 - CARD.0) / 2;
    let y = (size.1 - CARD.1) / 2;
    let card = Area::sized(x, y, CARD.0, CARD.1);
    let id = Id::Card.into();
    fill(scene, id, card, PAPER, RADIUS_L);
    ring(scene, id, card, LINE_STRONG, STROKE_DEFAULT);
    scene.target(id, card);
    let at =
        |dx: i32, dy: i32, w: i32, h: i32| Area::sized(x + dx, y + dy, w, h);
    battery(scene, facts, &at);
    clock(scene, facts.now, &at);
    fill(scene, id, at(30, 157, 580, 2), LINE_SUBTLE, 0.0);
    light(scene, facts.lamp, &at);
    TILES
        .iter()
        .enumerate()
        .for_each(|(n, tile)| {
            let (col, row) = (n as i32 % 3, n as i32 / 3);
            let area = at(30 + col * 196, 267 + row * 176, 180, 160);
            let on = *tile == Tile::Wifi && facts.wifi;
            self::tile(scene, *tile, area, on);
        });
}

/* Utilities for view */

impl Tile {
    fn icon(self) -> Icon {
        match self {
            Tile::Settings => Icon::Parameters,
            Tile::Airplane => Icon::Airplane,
            Tile::Rotation => Icon::Rotation,
            Tile::Refresh => Icon::Refresh,
            Tile::Wifi => Icon::Network,
            Tile::Sync => Icon::Sync,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tile::Settings => "Settings",
            Tile::Airplane => "Airplane",
            Tile::Rotation => "Rotation",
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

fn clock<I, F>(scene: &mut Scene<I>, now: Now, at: &F)
where
    I: Copy + Eq + Hash + From<Id>,
    F: Fn(i32, i32, i32, i32) -> Area,
{
    let id = Id::Card.into();
    let time = format!("{:02}:{:02}", now.hour, now.minute);
    let weekday = WEEKDAYS[usize::from(now.weekday % 7)];
    let month = MONTHS[usize::from(now.month % 12)];
    let date = format!("{weekday} {} {month}", now.day);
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
    let (lit, dark) = (Icon::LampOn, Icon::LampOff);
    switch(
        scene,
        Id::Lamp,
        at(30, 183, 60, 60),
        lamp.on,
        (lit, dark),
    );
    (1..=STEPS).for_each(|step| {
        let x = 114 + (f32::from(step - 1) * 42.44).round() as i32;
        let area = at(x, 191, 30, 44);
        let shade = match lamp.on && step <= lamp.step {
            true => FILL_LEVEL,
            false => FILL_EMPTY,
        };
        let id = Id::Step(step).into();
        fill(scene, id, area, shade, RADIUS_S);
        scene.target(id, area.grow(6));
    });
    let (lit, dark) = (Icon::BoostOn, Icon::Boost);
    switch(
        scene,
        Id::Boost,
        at(550, 183, 60, 60),
        lamp.boost,
        (lit, dark),
    );
}

fn switch<I>(
    scene: &mut Scene<I>,
    id: Id,
    area: Area,
    on: bool,
    icons: (Icon, Icon),
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = id.into();
    let (icon, color) = match on {
        true => (icons.0, ICON_INVERSE),
        false => (icons.1, ICON_DEFAULT),
    };
    match on {
        true => fill(scene, id, area, FILL_INVERSE, RADIUS_L),
        false => {
            fill(scene, id, area, PAPER, RADIUS_L);
            ring(scene, id, area, LINE_DEFAULT, STROKE_DEFAULT);
        },
    }
    scene.push(id, area.grow(-10), Look::Icon { icon, color });
    scene.target(id, area);
}

fn tile<I>(scene: &mut Scene<I>, tile: Tile, area: Area, on: bool)
where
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
    let name = Area::sized(x + inset, y + 111, 140, 31);
    label(
        scene,
        id,
        name,
        tile.label(),
        kind,
        color,
        Align::Start,
    );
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
    let look = Look::Label {
        text: text.to_owned(),
        align,
        kind,
        color,
    };
    scene.push(id, area, look);
}

fn fill<I>(scene: &mut Scene<I>, id: I, area: Area, color: u8, radius: f32)
where
    I: Copy + Eq + Hash,
{
    scene.push(id, area, Look::Fill { radius, color });
}

fn ring<I>(scene: &mut Scene<I>, id: I, area: Area, color: u8, width: f32)
where
    I: Copy + Eq + Hash,
{
    let look = Look::Ring {
        radius: RADIUS_L,
        width,
        color,
    };
    scene.push(id, area, look);
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::ui::geom::Point;

    fn facts() -> Facts {
        Facts {
            lamp: Lamp::at(Some(0.48)),
            charge: Some(Charge::Charging),
            now: Now::default(),
            battery: Some(82),
            wifi: true,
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
    fn the_lamp_steps_and_boosts() {
        let mut lamp = Lamp::at(Some(0.48));
        assert_eq!((lamp.on, lamp.step), (true, 6));
        lamp.tap(Id::Step(10));
        assert!((lamp.level() - 0.8).abs() < 1e-6);
        lamp.tap(Id::Boost);
        assert!((lamp.level() - 1.0).abs() < 1e-6);
        lamp.tap(Id::Lamp);
        assert_eq!(lamp.level(), 0.0);
        assert!(!Lamp::at(None).on);
    }
}
