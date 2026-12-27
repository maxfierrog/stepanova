//! # Chain Module
//!
//! What a library is kept on, drawn side by side: the tablet, its server, and
//! the vault that keeps the server's copies, with a line from each to the
//! next. One there is not is drawn in dashes, and so is the way to it; a line
//! what is kept does not get across for now is broken in the middle. The lamps
//! of a server in reach are lit. The server stands on a panel, for all there is
//! to say of it and to do with it. The greys and lines are those of the folder
//! of a space.

use std::hash::Hash;
use std::sync::Arc;

use crate::folder::turned;
use crate::geom::Area;
use crate::scene::Look;
use crate::scene::Scene;
use crate::token::FILL_BEHIND;
use crate::token::FILL_LEVEL;
use crate::token::GROUND;
use crate::token::LINE_DEFAULT;
use crate::token::PAPER;
use crate::token::RADIUS_L;
use crate::token::STROKE_DEFAULT;

/* CONSTANTS */

/// How tall each of them is, and how wide: the tablet, and the others.
pub const HEIGHT: i32 = 144;
const SLATE: i32 = 104;
const WIDTH: i32 = 140;
/// How far above the server the panel behind it starts.
pub const OVER: i32 = 32;
/// How far a line stays from what it leads to.
const CLEAR: i32 = 28;
/// Where the units of the server start, how tall one is, and where a line
/// parts them if there is none.
const UNITS: [i32; 3] = [8, 53, 98];
const PARTS: [i32; 2] = [49, 94];
const UNIT: i32 = 38;
/// Where the slits at the end of a unit are.
const SLITS: [i32; 5] = [84, 92, 100, 108, 116];
/// Where the lid of the vault starts, and how tall it is.
const LID: i32 = 12;
const DEEP: i32 = 34;
/// How wide the part of the panel behind the server is.
const STAND: i32 = 340;
/// How long a dash is, and how far about the next one is.
const DASH: i32 = 10;
const STEP: i32 = 20;
/// How wide the gap in a broken line is, and how tall what ends it there.
const GAP: i32 = 40;
const STOP: i32 = 16;
/// How far down the lines on the tablet's page are, and how long.
const LINES: [(i32, i32); 5] =
    [(28, 36), (44, 60), (60, 60), (76, 60), (92, 42)];

/* ENUMERATIONS */

/// The way from one of them to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// There is none yet, or none is known.
    Missing,
    /// What is kept does not get across for now.
    Broken,
    /// It does.
    Whole,
}

/* API STRUCTURES */

/// Adds the tablet as widget `id`, the middle of its top at (`x`, `y`), with
/// its marker at its side.
pub fn tablet<I>(scene: &mut Scene<I>, id: I, (x, y): (i32, i32))
where
    I: Copy + Eq + Hash,
{
    let left = x - SLATE / 2;
    let marker = Area::sized(left + SLATE - 2, y + 26, 9, 86);
    solid(scene, id, marker, (PAPER, 4.5));
    let body = Area::sized(left, y, SLATE, HEIGHT);
    solid(scene, id, body, (FILL_BEHIND, 10.0));
    let page = Area::sized(left + 6, y + 6, SLATE - 12, 123);
    solid(scene, id, page, (PAPER, 4.0));
    LINES
        .iter()
        .for_each(|(down, long)| {
            let line = Area::sized(left + 22, y + down, *long, 2);
            scene.push(id, line, Look::fill(LINE_DEFAULT, 0.0));
        });
}

/// Adds the server as widget `id`, the middle of its top at (`x`, `y`), its
/// lamps as `lit` has them, or where one would be if that has nothing.
pub fn server<I>(
    scene: &mut Scene<I>,
    id: I,
    (x, y): (i32, i32),
    lit: Option<bool>,
) where
    I: Copy + Eq + Hash,
{
    let left = x - WIDTH / 2;
    let body = Area::sized(left, y, WIDTH, HEIGHT);
    let Some(lit) = lit else {
        hollow(scene, id, body);
        PARTS.iter().for_each(|down| {
            dashes(scene, id, (left + 4, left + WIDTH - 4, y + down));
        });
        return;
    };
    solid(scene, id, body, (FILL_BEHIND, 10.0));
    UNITS.iter().for_each(|down| {
        let unit = Area::sized(left + 8, y + down, WIDTH - 16, UNIT);
        solid(scene, id, unit, (PAPER, 4.0));
        let lamp = Area::sized(left + 20, y + down + 13, 12, 12);
        let look = match lit {
            true => Look::Disc { color: FILL_LEVEL },
            false => Look::ring(LINE_DEFAULT, STROKE_DEFAULT, 6.0),
        };
        scene.push(id, lamp, look);
        SLITS.iter().for_each(|across| {
            let slit = Area::sized(left + across, y + down + 12, 2, 14);
            scene.push(id, slit, Look::fill(LINE_DEFAULT, 0.0));
        });
    });
}

/// Adds the vault as widget `id`, the middle of its top at (`x`, `y`), or
/// where one would be unless it is `there`: a box with a lid.
pub fn vault<I>(scene: &mut Scene<I>, id: I, (x, y): (i32, i32), there: bool)
where
    I: Copy + Eq + Hash,
{
    let left = x - WIDTH / 2;
    let lid = Area::sized(left, y + LID, WIDTH, DEEP);
    if !there {
        let whole = Area::sized(left, y + LID, WIDTH, HEIGHT - LID);
        hollow(scene, id, whole);
        let y = y + LID + DEEP;
        dashes(scene, id, (left + 4, left + WIDTH - 4, y));
        return;
    }
    let body = Area::sized(left + 6, y + 38, WIDTH - 12, HEIGHT - 38);
    solid(scene, id, body, (GROUND, 8.0));
    solid(scene, id, lid, (FILL_BEHIND, 8.0));
    let grip = Area::sized(x - 21, y + 78, 42, 15);
    solid(scene, id, grip, (PAPER, 7.5));
}

/// Adds the `ways` between what is in the middle of `columns`, their tops at
/// `y`, as widget `id`.
pub fn links<I>(
    scene: &mut Scene<I>,
    id: I,
    (columns, y): ([i32; 3], i32),
    ways: [Way; 2],
) where
    I: Copy + Eq + Hash,
{
    let [first, second, third] = columns;
    let (near, far) = (SLATE / 2 + CLEAR, WIDTH / 2 + CLEAR);
    let y = y + HEIGHT / 2;
    [
        (first + near, second - far, y),
        (second + far, third - far, y),
    ]
    .into_iter()
    .zip(ways)
    .for_each(|(ends, way)| match way {
        Way::Missing => dashes(scene, id, ends),
        Way::Broken => broken(scene, id, ends),
        Way::Whole => line(scene, id, ends),
    });
}

/// Adds the panel the server stands on, whose top is in the middle at (`x`,
/// `y`), as widget `id`: behind the server, and from there on all of `area`.
pub fn panel<I>(scene: &mut Scene<I>, id: I, (x, y): (i32, i32), area: Area)
where
    I: Copy + Eq + Hash,
{
    let (left, top, right, foot) = area.bounds().unwrap_or_default();
    let whole = Area::new(left, y - OVER, right, foot);
    let at = |across, down| {
        let (across, down) = (across - left, down - y + OVER);
        (across as f32, down as f32, RADIUS_L)
    };
    let (start, end) = (x - STAND / 2, x + STAND / 2);
    let corners = [
        at(start, y - OVER),
        at(end, y - OVER),
        at(end, top),
        at(right, top),
        at(right, foot),
        at(left, foot),
        at(left, top),
        at(start, top),
    ];
    if let Some(path) = turned(&corners).map(Arc::new) {
        let (color, scale) = (GROUND, 1.0);
        scene.push(id, whole, Look::Path { path, scale, color });
    }
}

/* Utilities for the drawings */

/// Adds a line from `x` to `end` at `y`.
fn line<I>(scene: &mut Scene<I>, id: I, (x, end, y): (i32, i32, i32))
where
    I: Copy + Eq + Hash,
{
    let area = Area::sized(x, y - 1, end - x, 2);
    scene.push(id, area, Look::fill(LINE_DEFAULT, 0.0));
}

/// Adds a line from `x` to `end` at `y` that stops short in the middle.
fn broken<I>(scene: &mut Scene<I>, id: I, (x, end, y): (i32, i32, i32))
where
    I: Copy + Eq + Hash,
{
    let middle = (x + end) / 2;
    let (stop, start) = (middle - GAP / 2, middle + GAP / 2);
    line(scene, id, (x, stop, y));
    line(scene, id, (start, end, y));
    [stop - 2, start]
        .iter()
        .for_each(|x| {
            let stop = Area::sized(*x, y - STOP / 2, 2, STOP);
            scene.push(id, stop, Look::fill(LINE_DEFAULT, 0.0));
        });
}

/// Adds dashes from `x` to `end` at `y`, whole ones all along.
fn dashes<I>(scene: &mut Scene<I>, id: I, (x, end, y): (i32, i32, i32))
where
    I: Copy + Eq + Hash,
{
    let room = end - x - DASH;
    let steps = (room / STEP).max(1);
    (0..=steps).for_each(|n| {
        let x = x + room * n / steps;
        line(scene, id, (x, x + DASH, y));
    });
}

/// Adds a part of a drawing: `area`, in grey `color` with corners as round as
/// it says, and a line around it.
fn solid<I>(scene: &mut Scene<I>, id: I, area: Area, (color, round): (u8, f32))
where
    I: Copy + Eq + Hash,
{
    scene.push(id, area, Look::fill(color, round));
    let edge = Look::ring(LINE_DEFAULT, STROKE_DEFAULT, round);
    scene.push(id, area, edge);
}

/// Adds where a part would be, at `area`.
fn hollow<I>(scene: &mut Scene<I>, id: I, area: Area)
where
    I: Copy + Eq + Hash,
{
    let dashes = Look::Dashes {
        color: LINE_DEFAULT,
        width: STROKE_DEFAULT,
        radius: 8.0,
    };
    scene.push(id, area, dashes);
}

#[cfg(test)]
mod test {
    use super::*;

    /// Whether the drawings are in dashes: the server, the vault, and the
    /// line to the vault from the server.
    fn dashed(there: bool) -> [bool; 3] {
        let parts: [fn(&mut Scene<u8>, bool); 3] = [
            |scene, there| {
                server(scene, 0, (400, 0), there.then_some(true));
            },
            |scene, there| vault(scene, 0, (700, 0), there),
            |scene, there| {
                let way = if there { Way::Whole } else { Way::Missing };
                links(scene, 0, ([100, 400, 700], 0), [Way::Whole, way]);
            },
        ];
        parts.map(|part| {
            let mut scene = Scene::new();
            part(&mut scene, there);
            scene.nodes().iter().any(|node| {
                let (wide, _) = node.area.size();
                matches!(node.look, Look::Dashes { .. }) || wide == DASH
            })
        })
    }

    #[test]
    fn what_is_not_there_is_drawn_in_dashes_and_so_is_the_way_to_it() {
        assert_eq!(dashed(true), [false; 3]);
        assert_eq!(dashed(false), [true; 3]);
    }

    #[test]
    fn a_way_reaches_as_far_however_it_is_drawn() {
        let ends = |way| {
            let mut scene: Scene<u8> = Scene::new();
            let columns = ([100, 407, 700], 0);
            links(&mut scene, 0, columns, [way, Way::Whole]);
            let all = scene
                .nodes()
                .split_last()
                .unwrap()
                .1;
            let bounds = |n: usize| all[n].area.bounds().unwrap();
            let last = (0..all.len())
                .map(|n| bounds(n).2)
                .max();
            (bounds(0).0, last.unwrap())
        };
        let whole = ends(Way::Whole);
        assert_eq!(ends(Way::Broken), whole);
        assert_eq!(ends(Way::Missing), whole);
    }
}
