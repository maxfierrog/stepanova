//! # Light Module
//!
//! The front light, through the kernel's backlight class. On the Paper Pro
//! it is `rm_frontlight` (brightness 0 to 2047), beside a keyboard
//! backlight; its brightness shows only while its power, `bl_power`, is 0,
//! and the stock interface leaves it at 4, powered down, when it stops. A
//! brightness above zero powers the light up; zero powers it down. A device
//! without a front light simply stays dark.

use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use crate::os::log::say;

/* CONSTANTS */

/// Where the kernel lists backlights.
const LIGHTS: &str = "/sys/class/backlight";
/// What the front light's name holds.
const FRONT: &str = "frontlight";
/// The power a backlight shows its brightness at.
const ON: u32 = 0;
/// The power a backlight is dark at, whatever its brightness.
const OFF: u32 = 4;

/* IMPLEMENTATIONS */

/// The current brightness as a fraction of the maximum, if there is a
/// light: none while it is powered down.
pub(crate) fn level() -> Option<f32> {
    shown(&light(Path::new(LIGHTS))?)
}

/// Sets the brightness to `fraction` of the maximum, if there is a light,
/// powering it up for any brightness and down for none.
pub(crate) fn set(fraction: f32) {
    let Some(dir) = light(Path::new(LIGHTS)) else {
        return;
    };
    if let Err(e) = put(&dir, fraction) {
        say(format_args!("stepanova: light: {e}"));
    }
}

/* Utilities for set */

/// The front light among the backlights in `root`, or else the first.
fn light(root: &Path) -> Option<PathBuf> {
    let mut lights: Vec<PathBuf> = fs::read_dir(root)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .collect();
    lights.sort();
    let front = lights.iter().position(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains(FRONT))
    });
    let at = front.unwrap_or_default();
    (at < lights.len()).then(|| lights.swap_remove(at))
}

/// The brightness of the backlight `dir` as a fraction of its maximum,
/// none while it is powered down.
fn shown(dir: &Path) -> Option<f32> {
    let max = read(dir, "max_brightness")?;
    let now = read(dir, "brightness")?;
    let powered = read(dir, "bl_power").is_none_or(|power| power == ON);
    Some(if powered { now as f32 / max.max(1) as f32 } else { 0.0 })
}

/// Sets the backlight `dir` to `fraction` of its maximum: the brightness
/// first, then the power, so it never shows the brightness before.
fn put(dir: &Path, fraction: f32) -> io::Result<()> {
    let max = read(dir, "max_brightness").unwrap_or_default();
    let value = (fraction.clamp(0.0, 1.0) * max as f32).round() as u32;
    let power = if value > 0 { ON } else { OFF };
    fs::write(dir.join("brightness"), value.to_string())?;
    fs::write(dir.join("bl_power"), power.to_string())
}

fn read(dir: &Path, name: &str) -> Option<u32> {
    fs::read_to_string(dir.join(name))
        .ok()?
        .trim()
        .parse()
        .ok()
}

#[cfg(test)]
mod test {
    use super::*;

    use std::env;
    use std::process;

    #[test]
    fn the_front_light_is_powered_up_with_its_brightness_and_down_at_none() {
        let root = env::temp_dir().join(format!("lights-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let light = |name: &str, max: u32, power: u32| {
            let dir = root.join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("max_brightness"), max.to_string()).unwrap();
            fs::write(dir.join("brightness"), "0").unwrap();
            fs::write(dir.join("bl_power"), power.to_string()).unwrap();
            dir
        };
        light("rm_keyboard_backlight", 255, ON);
        let front = light("rm_frontlight", 2047, OFF);
        let dir = super::light(&root).unwrap();
        assert_eq!(dir, front, "the front light, not the keyboard's");
        assert_eq!(shown(&dir), Some(0.0), "dark while powered down");
        put(&dir, 0.5).unwrap();
        assert_eq!(read(&dir, "brightness"), Some(1024));
        assert_eq!(read(&dir, "bl_power"), Some(ON), "powered up");
        let half = shown(&dir).unwrap();
        assert!((half - 0.5).abs() < 0.01, "{half}");
        put(&dir, 0.0).unwrap();
        assert_eq!(read(&dir, "bl_power"), Some(OFF), "powered down");
        fs::remove_dir_all(root).unwrap();
    }
}
