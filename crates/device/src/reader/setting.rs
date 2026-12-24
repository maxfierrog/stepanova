//! # Setting Module
//!
//! The scales a book is set on, and what each of their steps is, in the
//! screen's own pixels: how large its type is, how wide its margins are, how
//! far apart its lines, and which typeface it is in. A book keeps only the
//! steps, so a scale may be drawn anew without a word of a book changing.

use stepanova_core::epub::Setting;
use stepanova_ui::text::Face;

/* CONSTANTS */

/// The sizes of type, in pixels to the em: 24 are 7.5 points.
const SIZES: [f32; 8] = [24.0, 27.0, 30.0, 34.0, 38.0, 43.0, 50.0, 58.0];
/// The margins beside the text, all clear of the panels at the sides.
const MARGINS: [f32; 3] = [112.0, 168.0, 248.0];
/// The distances between lines, in ems.
const LEADINGS: [f32; 3] = [1.3, 1.45, 1.65];
/// The typefaces, each upright and in italics, if it has any.
const FACES: [(Face, Option<Face>); 2] = [
    (Face::Serif, Some(Face::Italic)),
    (Face::Inter, None),
];

/* ENUMERATIONS */

/// A scale a book is set on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Dial {
    /// How far apart its lines are.
    Leading,
    /// How wide its margins are.
    Margin,
    /// How large its type is.
    Size,
    /// Which typeface it is in.
    Face,
}

/* API STRUCTURES */

/// A setting, measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Measure {
    pub(crate) faces: (Face, Option<Face>),
    /// The distance between lines, in ems.
    pub(crate) leading: f32,
    /// The room beside the text, in pixels.
    pub(crate) margin: f32,
    /// Pixels to the em.
    pub(crate) size: f32,
}

/* IMPLEMENTATIONS */

impl Measure {
    /// What `setting` comes to.
    pub(crate) fn of(setting: &Setting) -> Self {
        let step = |dial: Dial| usize::from(dial.at(setting));
        Self {
            leading: LEADINGS[step(Dial::Leading)],
            margin: MARGINS[step(Dial::Margin)],
            faces: FACES[step(Dial::Face)],
            size: SIZES[step(Dial::Size)],
        }
    }
}

impl Dial {
    /// How many steps it has.
    pub(crate) fn steps(self) -> u8 {
        let steps = match self {
            Dial::Leading => LEADINGS.len(),
            Dial::Margin => MARGINS.len(),
            Dial::Size => SIZES.len(),
            Dial::Face => FACES.len(),
        };
        steps as u8
    }

    /// The step `setting` has it at: its last, if past that.
    pub(crate) fn at(self, setting: &Setting) -> u8 {
        let step = match self {
            Dial::Leading => setting.leading,
            Dial::Margin => setting.margin,
            Dial::Size => setting.size,
            Dial::Face => setting.face,
        };
        step.min(self.steps() - 1)
    }

    /// `setting` with it at `step`, or its last, if that is past it.
    pub(crate) fn turned(self, setting: &Setting, step: u8) -> Setting {
        let step = step.min(self.steps() - 1);
        let mut setting = *setting;
        match self {
            Dial::Leading => setting.leading = step,
            Dial::Margin => setting.margin = step,
            Dial::Size => setting.size = step,
            Dial::Face => setting.face = step,
        }
        setting
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_step_past_the_end_of_a_scale_is_its_last() {
        let far = Setting {
            leading: 9,
            margin: 9,
            size: 200,
            face: 9,
        };
        let last = Dial::Size.turned(&Setting::default(), 7);
        assert_eq!(Measure::of(&far).size, Measure::of(&last).size);
        let dials = [
            Dial::Leading,
            Dial::Margin,
            Dial::Size,
            Dial::Face,
        ];
        dials.into_iter().for_each(|dial| {
            assert_eq!(dial.at(&far), dial.steps() - 1);
            let least = dial.turned(&far, 0);
            assert_eq!(dial.at(&least), 0);
        });
    }
}
