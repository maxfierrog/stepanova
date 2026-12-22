//! # Rotation Module
//!
//! The way the tablet is held, from its accelerometer. On the Paper Pro it
//! is the iio device `lis2dw12_accel`, read from sysfs: a raw x, y and z,
//! and a mount matrix that turns them into the tablet's frame, x to its
//! right, y to its top, z out of the screen, each reading the pull of
//! gravity on the side that is up. A thread reads it twice a second and
//! reports a new way, as a [`Facing`], once two readings agree on it; while
//! the tablet lies nearly flat, or leans about as much one way as the
//! next, the way it was stays. A tablet without an accelerometer keeps its
//! screen upright.

use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use crate::os::input::Event;
use crate::ui::geom::Facing;

/* CONSTANTS */

/// Where the kernel lists iio devices.
const DEVICES: &str = "/sys/bus/iio/devices";
/// What an accelerometer's name holds.
const ACCEL: &str = "accel";
/// How often the accelerometer is read.
const POLL: Duration = Duration::from_millis(500);
/// The least share of gravity in the screen's plane at which the tablet
/// counts as held up, not lying flat.
const UPRIGHT: f64 = 0.45;
/// How much more, as a share of the pull in the screen's plane, the side
/// that is up must lead the next for the screen to turn to it.
const LEAD: f64 = 0.3;

/* TYPE ALIASES */

/// A reading in the tablet's frame: x, y and z.
type Pull = [f64; 3];

/* IMPLEMENTATIONS */

/// Starts reading the accelerometer, if there is one, sending each new
/// way the tablet is held to `keys`.
pub(crate) fn listen<T>(keys: Sender<T>)
where
    T: From<Event> + Send + 'static,
{
    let Some(dir) = accelerometer() else {
        return;
    };
    let matrix = mount(&dir);
    thread::spawn(move || {
        let (mut now, mut last) = (Facing::Up, None);
        loop {
            if let Some(pull) = read(&dir, &matrix) {
                let felt = felt(pull, now);
                if felt != now && last == Some(felt) {
                    now = felt;
                    if keys
                        .send(Event::Turn(now).into())
                        .is_err()
                    {
                        return;
                    }
                }
                last = Some(felt);
            }
            thread::sleep(POLL);
        }
    });
}

/* Utilities for listen */

/// The way a tablet pulled as `pull`, in its frame, is held, from `now`.
fn felt(pull: Pull, now: Facing) -> Facing {
    let [x, y, z] = pull;
    let plane = x.hypot(y);
    let whole = plane.hypot(z);
    if whole == 0.0 || plane < UPRIGHT * whole {
        return now;
    }
    let turn = match (y.abs() >= x.abs(), y > 0.0, x > 0.0) {
        (true, true, _) => Facing::Up,
        (true, false, _) => Facing::Down,
        (false, _, true) => Facing::Right,
        (false, _, false) => Facing::Left,
    };
    let lead = (x.abs() - y.abs()).abs() / plane;
    match turn != now && lead < LEAD {
        true => now,
        false => turn,
    }
}

/// The first iio device that names itself an accelerometer.
fn accelerometer() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(DEVICES)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .collect();
    dirs.sort();
    dirs.into_iter().find(|dir| {
        fs::read_to_string(dir.join("name"))
            .is_ok_and(|name| name.trim().ends_with(ACCEL))
    })
}

/// The mount matrix of the accelerometer `dir`, rows of three, or none.
fn mount(dir: &Path) -> [Pull; 3] {
    let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let text = fs::read_to_string(dir.join("in_accel_mount_matrix"));
    text.ok()
        .and_then(|text| matrix(&text))
        .unwrap_or(identity)
}

/// A mount matrix written as "a, b, c; d, e, f; g, h, i".
fn matrix(text: &str) -> Option<[Pull; 3]> {
    let rows: Vec<Pull> = text
        .trim()
        .split(';')
        .map(|row| {
            let cells: Vec<f64> = row
                .split(',')
                .map(|cell| cell.trim().parse().ok())
                .collect::<Option<Vec<f64>>>()?;
            cells.try_into().ok()
        })
        .collect::<Option<Vec<Pull>>>()?;
    rows.try_into().ok()
}

/// The accelerometer `dir`'s reading, turned into the tablet's frame by
/// `matrix`.
fn read(dir: &Path, matrix: &[Pull; 3]) -> Option<Pull> {
    let axis = |name: &str| -> Option<f64> {
        let path = dir.join(format!("in_accel_{name}_raw"));
        fs::read_to_string(path)
            .ok()?
            .trim()
            .parse()
            .ok()
    };
    let raw = [axis("x")?, axis("y")?, axis("z")?];
    let row = |r: &Pull| {
        r.iter()
            .zip(&raw)
            .map(|(m, v)| m * v)
            .sum()
    };
    Some([row(&matrix[0]), row(&matrix[1]), row(&matrix[2])])
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn the_way_the_tablet_is_held_follows_the_side_that_is_up() {
        let g = 16_500.0;
        assert_eq!(
            felt([0.0, g, 0.0], Facing::Left),
            Facing::Up,
            "upright"
        );
        assert_eq!(
            felt([g, 0.0, 0.0], Facing::Up),
            Facing::Right,
            "right side up"
        );
        assert_eq!(felt([-g, 0.0, 0.0], Facing::Up), Facing::Left);
        assert_eq!(felt([0.0, -g, 0.0], Facing::Up), Facing::Down);
        let flat = [-60.0, -48.0, g];
        assert_eq!(
            felt(flat, Facing::Right),
            Facing::Right,
            "flat: as it was"
        );
        let between = [0.7 * g, 0.6 * g, 0.0];
        assert_eq!(
            felt(between, Facing::Up),
            Facing::Up,
            "no clear lead"
        );
    }

    #[test]
    fn the_paper_pro_mount_matrix_swaps_x_and_y_and_flips_z() {
        let m = matrix("0, 1, 0; 1, 0, 0; 0, 0, -1").unwrap();
        assert_eq!(
            m,
            [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]]
        );
        assert_eq!(matrix("1, 0; 0, 1"), None);
    }
}
