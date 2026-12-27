//! # Chain Module
//!
//! What a library is kept on, drawn side by side: the tablet, its server, and
//! the vault that keeps the server's copies, with a line from each to the
//! next. One there is not is drawn in dashes, and so is a line that leads
//! nowhere for now. The server stands on a panel, for all there is to say of it
//! and to do with it. The greys and lines are those of the folder of a space.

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
const SLATE: i32 = 108;
const WIDTH: i32 = 140;
/// How far a line stays from what it leads to.
const CLEAR: i32 = 28;
/// How tall a unit of the server is, and how far the next one is down.
const UNIT: i32 = 43;
const NEXT: i32 = 50;
/// Where the lid of the vault starts, and how tall it is.
const LID: i32 = 28;
const DEEP: i32 = 32;
/// How wide the part of the panel behind the server is, and how far above it
/// that starts.
const STAND: i32 = 300;
const OVER: i32 = 20;
/// How long a dash is, and how far the next one is.
const DASH: i32 = 10;
const STEP: usize = 20;
/// How far down the lines on the tablet's page are, and how long.
const LINES: [(i32, i32); 4] = [(28, 40), (44, 64), (60, 64), (76, 50)];

/* API STRUCTURES */

/// Adds the tablet as widget `id`, the middle of its top at (`x`, `y`).
pub fn tablet<I>(scene: &mut Scene<I>, id: I, (x, y): (i32, i32))
where
    I: Copy + Eq + Hash,
{
    let left = x - SLATE / 2;
    let body = Area::sized(left, y, SLATE, HEIGHT);
    solid(scene, id, body, (FILL_BEHIND, 10.0));
    let page = Area::sized(left + 8, y + 8, SLATE - 16, 116);
    solid(scene, id, page, (PAPER, 4.0));
    LINES
        .iter()
        .for_each(|(down, long)| {
            let line = Area::sized(left + 22, y + down, *long, 2);
            scene.push(id, line, Look::fill(LINE_DEFAULT, 0.0));
        });
}

/// Adds the server as widget `id`, the middle of its top at (`x`, `y`), or
/// where one would be unless it is `there`.
pub fn server<I>(scene: &mut Scene<I>, id: I, (x, y): (i32, i32), there: bool)
where
    I: Copy + Eq + Hash,
{
    let left = x - WIDTH / 2;
    (0..3).for_each(|n| {
        let top = y + n * NEXT;
        let unit = Area::sized(left, top, WIDTH, UNIT);
        if !there {
            hollow(scene, id, unit);
            return;
        }
        solid(scene, id, unit, (PAPER, 8.0));
        let lamp = Area::sized(left + 17, top + 16, 11, 11);
        scene.push(id, lamp, Look::Disc { color: FILL_LEVEL });
    });
}

/// Adds the vault as widget `id`, the middle of its top at (`x`, `y`), or
/// where one would be unless it is `there`.
pub fn vault<I>(scene: &mut Scene<I>, id: I, (x, y): (i32, i32), there: bool)
where
    I: Copy + Eq + Hash,
{
    let left = x - WIDTH / 2;
    let whole = Area::sized(left, y + LID, WIDTH, HEIGHT - LID);
    let lid = Area::sized(left, y + LID, WIDTH, DEEP);
    if !there {
        hollow(scene, id, whole);
        let right = left + WIDTH;
        link(scene, id, (left, right, y + LID + DEEP), false);
        return;
    }
    let sheet = Area::sized(left + 18, y + 8, WIDTH - 36, 60);
    solid(scene, id, sheet, (PAPER, 6.0));
    solid(scene, id, whole, (GROUND, 8.0));
    solid(scene, id, lid, (FILL_BEHIND, 8.0));
    let grip = Area::sized(x - 21, y + 84, 42, 15);
    solid(scene, id, grip, (PAPER, 7.5));
}

/// Adds the lines between what is in the middle of `columns`, their tops at
/// `y`, as widget `id`: each unbroken if it is `whole`.
pub fn links<I>(
    scene: &mut Scene<I>,
    id: I,
    (columns, y): ([i32; 3], i32),
    whole: [bool; 2],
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
    .zip(whole)
    .for_each(|(ends, whole)| link(scene, id, ends, whole));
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

/// Adds a line from `x` to `end` at `y`, in dashes unless it is `whole`.
fn link<I>(
    scene: &mut Scene<I>,
    id: I,
    (x, end, y): (i32, i32, i32),
    whole: bool,
) where
    I: Copy + Eq + Hash,
{
    let look = || Look::fill(LINE_DEFAULT, 0.0);
    if whole {
        scene.push(id, Area::sized(x, y - 1, end - x, 2), look());
        return;
    }
    (x..end)
        .step_by(STEP)
        .for_each(|x| {
            let long = DASH.min(end - x);
            scene.push(id, Area::sized(x, y - 1, long, 2), look());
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
            |scene, there| server(scene, 0, (400, 0), there),
            |scene, there| vault(scene, 0, (700, 0), there),
            |scene, there| {
                links(scene, 0, ([100, 400, 700], 0), [true, there]);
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
}
