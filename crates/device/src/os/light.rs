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
use crate::os::sysfs::listed;
use crate::os::sysfs::number;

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

/// Sets the brightness to `fraction` of the maximum, if there is a light,
/// powering it up for any brightness and down for none.
pub(crate) fn set(fraction: f32) {
    let Some(dir) = light(Path::new(LIGHTS)) else {
        return;
    };
    if let Err(e) = put(&dir, fraction) {
        say!("light: {e}");
    }
}

/* Utilities for set */

/// The front light among the backlights in `root`, or else the first.
fn light(root: &Path) -> Option<PathBuf> {
    let lights = listed(root);
    let front = lights.iter().find(|dir| {
        dir.file_name()
            .is_some_and(|name| {
                name.to_string_lossy()
                    .contains(FRONT)
            })
    });
    front.or(lights.first()).cloned()
}

/// Sets the backlight `dir` to `fraction` of its maximum: the brightness
/// first, then the power, so it never shows the brightness before.
fn put(dir: &Path, fraction: f32) -> io::Result<()> {
    let max = number(dir, "max_brightness").unwrap_or_default();
    let value = (fraction.clamp(0.0, 1.0) * max as f32).round() as u32;
    let power = if value > 0 { ON } else { OFF };
    fs::write(dir.join("brightness"), value.to_string())?;
    fs::write(dir.join("bl_power"), power.to_string())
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
        put(&dir, 0.5).unwrap();
        assert_eq!(number(&dir, "brightness"), Some(1024));
        assert_eq!(
            number(&dir, "bl_power"),
            Some(ON.into()),
            "powered up"
        );
        put(&dir, 0.0).unwrap();
        assert_eq!(
            number(&dir, "bl_power"),
            Some(OFF.into()),
            "powered down"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
