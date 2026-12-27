//! # Eye Module
//!
//! An interactive bubble as the tablet will show it, for the agent that made
//! it to look at before it leaves it: a picture of it as it stands and one
//! after each tap it can have, laid out and painted by the very code the
//! tablet draws it with. Whether it is any good is the agent's to judge, which
//! has eyes: all that is said here is what no bubble may be, whatever it is
//! for, such as wider than its room.

use std::sync::Arc;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use stepanova_core::applet::Applet;
use stepanova_core::applet::Value;
use stepanova_core::config::Part as Of;
use stepanova_core::config::Piece;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::Hash;
use stepanova_core::profile::Size;
use stepanova_draw::drawing::Drawing;
use stepanova_ui::bubble::applet::VIEWS;
use stepanova_ui::bubble::applet::lay;
use stepanova_ui::bubble::card::ROOM;
use stepanova_ui::bubble::card::picture;
use stepanova_ui::bubble::laid::Laid;
use stepanova_ui::bubble::laid::Piece as Placed;
use stepanova_ui::bubble::things::Things;
use stepanova_ui::bubble::things::tapped;
use stepanova_ui::flow::em;
use tiny_skia::FilterQuality;
use tiny_skia::Pixmap;
use tiny_skia::PixmapPaint;
use tiny_skia::Transform;

use crate::Service;

/* CONSTANTS */

/// How many ways a tap may leave a bubble that are shown.
const TAPS: usize = 2;
/// How much of an upright screen a bubble may take, in pixels.
const SCREEN: f32 = 1_300.0;
/// The most of them it may take, and how tall a picture of it is at most: a
/// model takes no larger one among many.
const LONGEST: f32 = 7_000.0;
/// How narrow, in ems, what a view shows is too small to see.
const SLIGHT: f32 = 1.2;
const SEEN: f32 = 2_500.0;
/// How far, in ems, something may reach out of its room unnoticed.
const SPARE: f32 = 0.5;

/* STRUCTURES */

/// A bubble as it would be shown.
pub(crate) struct Sheet {
    /// What has it be so.
    pub(crate) name: String,
    /// The same, as a picture.
    pub(crate) picture: Vec<u8>,
    laid: Laid,
    /// The size of its text, in pixels.
    em: f32,
}

/* IMPLEMENTATIONS */

impl Service {
    /// How the things are that `applet` is of and is told by, on tablet
    /// `device` and in the library.
    pub(crate) fn things(&self, applet: &Applet, device: DeviceID) -> Things {
        let now = |value: &Value| self.now(value, Some(device));
        let title = |doc| {
            Some(
                self.tables()
                    .card(doc)
                    .ok()??
                    .0
                    .title,
            )
        };
        Things {
            alone: true,
            ..Things::known(&applet.values(), (&now, &title))
        }
    }

    /// `applet` as it would be shown, things being as `things` say, and as a
    /// tap would leave it.
    pub(crate) fn sheets(
        &self,
        applet: &Applet,
        things: &Things,
    ) -> Result<Vec<Sheet>> {
        let now = |value: &Value| things.on(applet, value);
        let controls = applet.controls();
        let control = controls
            .first()
            .context("It has nothing to tap.")?;
        let chosen = control.chosen(&now);
        let picks = control.states.len() > 2;
        let taps = control
            .states
            .iter()
            .enumerate()
            .filter(|(to, _)| Some(*to) != chosen)
            .take(TAPS)
            .map(|(to, state)| {
                let name = match picks {
                    true => format!("Once \"{}\" is tapped", state.label),
                    false => "After the tap".into(),
                };
                let (applet, things) = tapped(applet, things, to);
                self.sheet(name, &applet, &things)
            });
        [self.sheet("As it stands".into(), applet, things)]
            .into_iter()
            .chain(taps)
            .collect()
    }

    /// `applet` as it is shown while things are as `things` say, called
    /// `name`.
    fn sheet(
        &self,
        name: String,
        applet: &Applet,
        things: &Things,
    ) -> Result<Sheet> {
        let em = match things.piece(Of::Answers) {
            Some(Piece::Answers(size)) => em(*size),
            _ => em(Size::Medium),
        };
        let laid = lay(applet, things, (ROOM, em));
        ensure!(
            laid.height < LONGEST,
            "It is too long for a bubble. Say in the answer what need not be \
             hidden, and the rest in fewer words."
        );
        let slight = laid
            .pieces
            .iter()
            .find(|((_, _, wide, tall), name)| {
                VIEWS
                    .iter()
                    .any(|view| name.starts_with(view))
                    && *tall > 0.0
                    && *wide < SLIGHT * em
            });
        if let Some((_, name)) = slight {
            bail!(
                "The user is to see what they agree to, and {name} is too \
                 narrow for that. Give it more of the width."
            );
        }
        let figure = |object: Hash| {
            let bytes = self.objects.read(&object).ok()?;
            Drawing::read(&bytes).map(Arc::new)
        };
        let sheet =
            picture(&laid, figure).context("It is too large to look at.")?;
        Ok(Sheet {
            picture: shrunk(sheet)?.encode_png()?,
            laid,
            name,
            em,
        })
    }
}

impl Sheet {
    /// Its pieces, each with its room in ems.
    fn pieces(&self) -> Vec<Placed> {
        let em = self.em;
        self.laid
            .pieces
            .iter()
            .map(|((x, y, wide, tall), name)| {
                (
                    (x / em, y / em, wide / em, tall / em),
                    name.clone(),
                )
            })
            .collect()
    }
}

/// `sheet`, made smaller if it is too tall to be shown to a model as it is.
fn shrunk(sheet: Pixmap) -> Result<Pixmap> {
    let scale = SEEN / sheet.height() as f32;
    if scale >= 1.0 {
        return Ok(sheet);
    }
    let wide = (sheet.width() as f32 * scale).ceil();
    let mut small = Pixmap::new(wide as u32, SEEN as u32)
        .context("It is too long to look at.")?;
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    let place = Transform::from_scale(scale, scale);
    small.draw_pixmap(0, 0, sheet.as_ref(), &paint, place, None);
    Ok(small)
}

/// What is wrong with a bubble that looks as `sheets` do, whatever it is for:
/// each once.
pub(crate) fn wrong(sheets: &[Sheet]) -> Vec<String> {
    let mut notes = Vec::new();
    sheets
        .iter()
        .flat_map(|sheet| beyond(&sheet.pieces(), ROOM / sheet.em))
        .chain(large(sheets))
        .for_each(|note| {
            if !notes.contains(&note) {
                notes.push(note);
            }
        });
    notes
}

/// Those of `pieces` that reach out of a room `room` ems wide.
fn beyond(pieces: &[Placed], room: f32) -> Vec<String> {
    pieces
        .iter()
        .map(|((x, _, wide, _), name)| (x + wide - room, name))
        .filter(|(over, _)| *over > SPARE)
        .map(|(over, name)| {
            format!("There is no room for {name}: {over:.1} too wide.")
        })
        .collect()
}

/// That a bubble is too tall for a screen, if one of `sheets` is.
fn large(sheets: &[Sheet]) -> Option<String> {
    sheets
        .iter()
        .map(|sheet| sheet.laid.height)
        .filter(|tall| *tall > SCREEN)
        .max_by(f32::total_cmp)
        .map(|tall| {
            format!(
                "It takes {:.0} % of the height of a screen.",
                100.0 * tall / (SCREEN / 0.75)
            )
        })
}

#[cfg(test)]
mod test {
    use super::*;

    use serde_json::json;
    use stepanova_core::applet::Label;
    use stepanova_core::applet::Part;
    use stepanova_core::hash::DocID;
    use stepanova_core::profile::Profile;

    use crate::bubble::test::DEVICE;
    use crate::bubble::test::served;
    use crate::bubble::test::set_so;
    use crate::jobs::Job;
    use crate::jobs::test::nobody;

    /// What is wrong with the bubble `args` describe, and its pictures.
    fn looked(args: &serde_json::Value) -> (Vec<String>, Vec<Vec<u8>>) {
        let (_dir, service, _) = served();
        let asker = (DEVICE, DocID::new([6; 16]));
        let applet = service
            .composed(args, asker, &Job::begun(nobody()))
            .unwrap();
        let things = service.things(&applet, DEVICE);
        let sheets = service
            .sheets(&applet, &things)
            .unwrap();
        let wrong = wrong(&sheets);
        let pictures = sheets
            .into_iter()
            .map(|sheet| sheet.picture);
        (wrong, pictures.collect())
    }

    #[test]
    fn a_bubble_is_seen_before_the_tap_and_after() {
        let zone = json!({ "setting": "time zone", "to": "Europe/Paris" });
        let of = |parts: serde_json::Value| {
            looked(
                &json!({ "title": "On Paris time", "button": "Keep",
                            "set": [zone], "parts": parts }),
            )
        };
        let (wrong, pictures) = of(json!([{ "view": "time zone" }]));
        let [is, then] = &pictures[..] else {
            panic!("two pictures");
        };
        let sizes = [is, then].map(|picture| {
            let sheet = Pixmap::decode_png(picture).unwrap();
            (
                sheet.width(),
                sheet
                    .pixels()
                    .iter()
                    .any(|p| p.red() < 9),
            )
        });
        assert_eq!(
            sizes,
            [(1_420, true); 2],
            "with the ground around it"
        );
        assert_ne!(is, then, "the tap shows");
        assert!(wrong.is_empty(), "{wrong:?}");
        let words = "Words. ".repeat(900);
        let (wrong, _) = of(json!([{ "view": "time zone" },
                                   { "when": { "after": words } }]));
        assert!(wrong[0].contains("of the height of a screen"));
        assert_eq!(wrong.len(), 1, "{wrong:?}");
    }

    #[test]
    fn a_view_too_narrow_to_be_seen_is_refused() {
        let (_dir, service, _) = served();
        ["picture", "words"]
            .into_iter()
            .for_each(|kind| {
                let view = json!({ "view": "time zone", "in": kind });
                let args = json!({
                    "title": "On Paris time", "button": "Keep",
                    "set": [{ "setting": "time zone", "to": "Europe/Paris" }],
                    "parts": [{ "row": [view, "Words."],
                                "widths": [0.1, 20] }],
                });
                let asker = (DEVICE, DocID::new([6; 16]));
                let applet = service
                    .composed(&args, asker, &Job::begun(nobody()))
                    .unwrap();
                let things = service.things(&applet, DEVICE);
                let refused = service
                    .sheets(&applet, &things)
                    .err()
                    .unwrap();
                let why = refused.to_string();
                assert!(why.contains("is too narrow"), "{why}");
            });
    }

    #[test]
    fn a_long_bubble_is_shown_smaller_and_one_too_long_refused() {
        let (_dir, service, _) = served();
        let long = |words: usize| Applet {
            parts: vec![Part::Label(Label {
                words: "word ".repeat(words),
                strong: false,
                quiet: false,
                size: 100,
            })],
            ..Applet::default()
        };
        let sheet = |words| {
            let things = Things::default();
            service.sheet(String::new(), &long(words), &things)
        };
        let tall = |words| {
            let sheet = sheet(words).unwrap();
            Pixmap::decode_png(&sheet.picture)
                .unwrap()
                .height()
        };
        assert!(tall(100) < 600);
        assert_eq!(tall(2_000), SEEN as u32, "made smaller");
        let refused = sheet(20_000).err().unwrap();
        assert!(
            refused
                .to_string()
                .contains("too long"),
            "{refused}"
        );
    }

    #[test]
    fn a_bubble_is_as_large_as_the_answers_it_would_stand_under() {
        let (_dir, service, _) = served();
        let args = json!({
            "title": "Larger", "button": "Enlarge",
            "set": [{ "setting": "text of answers", "to": "large" }],
            "parts": [{ "view": "text" }],
        });
        let asker = (DEVICE, DocID::new([6; 16]));
        let applet = service
            .composed(&args, asker, &Job::begun(nobody()))
            .unwrap();
        let things = service.things(&applet, DEVICE);
        let sheets = service
            .sheets(&applet, &things)
            .unwrap();
        let sizes: Vec<f32> = sheets
            .iter()
            .map(|sheet| sheet.em)
            .collect();
        let answers = Profile::default().settings.answers;
        assert_eq!(sizes, [em(answers), em(Size::Large)]);
    }

    #[test]
    fn a_bubble_that_only_shows_and_hides_is_as_large_as_the_answers() {
        let (_dir, service, _) = served();
        let mut profile = Profile::default();
        profile.settings.answers = Size::Large;
        set_so(&service, &profile);
        let args = json!({
            "title": "A hint", "button": "Show",
            "parts": [{ "when": { "after": "Try 2." } }],
        });
        let asker = (DEVICE, DocID::new([6; 16]));
        let applet = service
            .composed(&args, asker, &Job::begun(nobody()))
            .unwrap();
        let things = service.things(&applet, DEVICE);
        let sheets = service
            .sheets(&applet, &things)
            .unwrap();
        let sizes: Vec<f32> = sheets
            .iter()
            .map(|sheet| sheet.em)
            .collect();
        assert_eq!(sizes, [em(Size::Large); 2]);
    }
}
