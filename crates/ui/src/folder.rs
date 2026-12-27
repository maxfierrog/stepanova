//! # Folder Module
//!
//! The folder that stands for a space, as large as a page: a back with a tab,
//! what is in it one behind the other, each a little narrower and higher than
//! the one before it, and a front that they show above; or shut, with nothing
//! in it. Its lines and corners are those of the pages beside it.

use std::hash::Hash;
use std::sync::Arc;

use tiny_skia::LineJoin;
use tiny_skia::Path;
use tiny_skia::PathBuilder;
use tiny_skia::Stroke;

use crate::geom::Area;
use crate::scene::Look;
use crate::scene::Picture;
use crate::scene::Scene;
use crate::token::FILL_BEHIND;
use crate::token::GROUND;
use crate::token::LINE_DEFAULT;
use crate::token::STROKE_DEFAULT;
use crate::widget;
use crate::widget::PREVIEW;

/* CONSTANTS */

/// How many sheets show in it at most.
pub const MOST: usize = 3;
/// How far down its front starts, and how far while there is nothing in it, for
/// it to be shut.
const FRONT: i32 = 300;
const SHUT: i32 = 42;
/// How far down the first sheet starts, how wide it is, how far up each next
/// one starts, and how much narrower it is on either side: the back shows
/// above them all.
const FIRST: i32 = 52;
const SHEET: i32 = 280;
const UP: i32 = 9;
const NARROW: i32 = 7;
/// How much of a sheet is drawn behind what is before it.
const UNDER: i32 = 14;
/// The corners of its back.
const BACK: [Corner; 6] = [
    (1.0, 1.0, 10.0),
    (100.0, 1.0, 14.0),
    (124.0, 21.0, 14.0),
    (313.0, 21.0, 10.0),
    (313.0, 418.0, 10.0),
    (1.0, 418.0, 10.0),
];

/* TYPE ALIASES */

/// Where a corner is, and how far from it the sides turn into each other.
pub(crate) type Corner = (f32, f32, f32);

/* API STRUCTURES */

/// Adds a folder as widget `id`, its corner at `at`, with `sheets` in it: the
/// picture of each, as large as [`sheet`] says, if there is one.
pub fn folder<I>(
    scene: &mut Scene<I>,
    id: I,
    at: (i32, i32),
    sheets: &[Option<Picture>],
) where
    I: Copy + Eq + Hash,
{
    let area = Area::sized(at.0, at.1, PREVIEW.0, PREVIEW.1);
    let sheets = &sheets[..sheets.len().min(MOST)];
    shape(scene, id, area, (&BACK, FILL_BEHIND));
    sheets
        .iter()
        .enumerate()
        .rev()
        .for_each(|(n, picture)| {
            let (wide, high) = sheet(n);
            let left = at.0 + (PREVIEW.0 - wide as i32) / 2;
            let top = at.1 + FIRST - n as i32 * UP;
            let frame = Area::sized(left, top, wide as i32, high as i32);
            widget::sheet(scene, id, frame, picture.clone());
        });
    let top = if sheets.is_empty() { SHUT } else { FRONT } as f32;
    let front = [
        (1.0, top, 10.0),
        (313.0, top, 10.0),
        (313.0, 418.0, 10.0),
        (1.0, 418.0, 10.0),
    ];
    shape(scene, id, area, (&front, GROUND));
}

/// How large the picture of sheet `n` in a folder is, the first being 0: of
/// those behind it only the edge shows.
pub fn sheet(n: usize) -> (u32, u32) {
    let wide = SHEET - 2 * NARROW * n as i32;
    let high = if n == 0 { FRONT - FIRST } else { UP };
    (wide as u32, (high + UNDER) as u32)
}

/* Utilities for folder */

/// Adds what has `corners`, from that of `area`, in grey `color`, with a line
/// around it.
fn shape<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    (corners, color): (&[Corner], u8),
) where
    I: Copy + Eq + Hash,
{
    let path = turned(corners);
    let line = Stroke {
        line_join: LineJoin::Round,
        width: STROKE_DEFAULT,
        ..Stroke::default()
    };
    let edge = path
        .as_ref()
        .and_then(|path| path.stroke(&line, 1.0));
    [(path, color), (edge, LINE_DEFAULT)]
        .into_iter()
        .filter_map(|(path, color)| Some((Arc::new(path?), color)))
        .for_each(|(path, color)| {
            let scale = 1.0;
            scene.push(id, area, Look::Path { path, scale, color });
        });
}

/// The way around `corners`, each turned as round as it says.
pub(crate) fn turned(corners: &[Corner]) -> Option<Path> {
    let towards = |(x, y, round): Corner, (to_x, to_y, _): Corner| {
        let (dx, dy) = (to_x - x, to_y - y);
        let share = (round / dx.hypot(dy)).min(0.5);
        (x + dx * share, y + dy * share)
    };
    let mut path = PathBuilder::new();
    let count = corners.len();
    corners
        .iter()
        .enumerate()
        .for_each(|(n, corner)| {
            let before = corners[(n + count - 1) % count];
            let after = corners[(n + 1) % count];
            let (from, to) =
                (towards(*corner, before), towards(*corner, after));
            match n {
                0 => path.move_to(from.0, from.1),
                _ => path.line_to(from.0, from.1),
            }
            path.quad_to(corner.0, corner.1, to.0, to.1);
        });
    path.close();
    path.finish()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_folder_shows_what_is_in_it_and_keeps_to_its_room() {
        let drawn = |count: usize| {
            let mut scene: Scene<u8> = Scene::new();
            folder(&mut scene, 1, (10, 20), &vec![None; count]);
            scene.nodes().to_vec()
        };
        let [shut, one, three, five] = [0, 1, 3, 5].map(drawn);
        let page = one.len() - shut.len();
        assert_eq!(three.len(), shut.len() + 3 * page);
        assert_eq!(five.len(), three.len(), "three at most");
        three.iter().for_each(|node| {
            let (left, top, right, foot) = node.area.bounds().unwrap();
            assert!(left >= 10 && right <= 10 + PREVIEW.0);
            assert!(top >= 20 && foot <= 20 + PREVIEW.1);
        });
    }
}
