//! # Settings Module
//!
//! How a tablet is set, in the words the agent reads and writes it in: a
//! name for each setting, what it may be, and what it is, besides how its
//! library and panels are arranged, which [`layout`] has. The agent only
//! ever offers a change of these, for the person to make. What is not here
//! it cannot change: the passcode, pairing, the network, the front light, and
//! what may be spent.

use std::path::Path;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use serde_json::Value;
use stepanova_core::config::Part;
use stepanova_core::config::Piece;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Hand;
use stepanova_core::profile::Open;
use stepanova_core::profile::Profile;
use stepanova_core::profile::Size;
use stepanova_core::session::Effort;
use stepanova_core::session::Params;
use stepanova_core::session::Tier;

use crate::agenda;
use crate::layout;
use crate::tools::said;

/* CONSTANTS */

/// Where a computer keeps what it knows of each time zone.
const ZONES: &str = "/usr/share/zoneinfo";

/// Every setting.
const ALL: [Setting; 10] = [
    Setting::Thumbnails,
    Setting::Rotation,
    Setting::Opening,
    Setting::Answers,
    Setting::Effort,
    Setting::Model,
    Setting::Clock,
    Setting::Sleep,
    Setting::Hand,
    Setting::Zone,
];

/* ENUMERATIONS */

/// A setting the agent may offer to change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
    /// What library thumbnails show.
    Thumbnails,
    /// The way the screen is locked to.
    Rotation,
    /// Where documents open.
    Opening,
    /// How large the text of answers is.
    Answers,
    /// How hard the model thinks about new questions.
    Effort,
    /// Which model new questions are for.
    Model,
    /// How the clock counts hours.
    Clock,
    /// When the tablet goes to sleep.
    Sleep,
    /// The hand the person writes with.
    Hand,
    /// The time zone.
    Zone,
}

/* IMPLEMENTATIONS */

/// Has `profile` say what `args` ask of how the tablet is set, by one asking
/// from the tablet and the session of `asker`: the part that is of, or none
/// if they ask nothing of it.
pub(crate) fn set(
    profile: &mut Profile,
    args: &Value,
    asker: (DeviceID, DocID),
) -> Result<Option<Part>> {
    if let Some(title) = said(args, "job") {
        let piece = agenda::set(profile, (title, args), asker)?;
        let part = piece.part();
        profile.put(piece);
        return Ok(Some(part));
    }
    let Some(name) = args["setting"].as_str() else {
        return layout::set(profile, args);
    };
    let setting = ALL
        .into_iter()
        .find(|setting| setting.name() == name)
        .with_context(|| {
            format!(
                "There is no setting {name:?}: the settings tool names them."
            )
        })?;
    let to = match &args["to"] {
        Value::String(to) => to.trim().to_owned(),
        to => to.to_string(),
    };
    let piece = setting
        .read(profile, &to)
        .with_context(|| {
            let may = setting.may().join("\", \"");
            format!("{name} may be \"{may}\", and not \"{to}\".")
        })?;
    let part = piece.part();
    profile.put(piece);
    Ok(Some(part))
}

/// How `profile` has tablet `device` set: a setting on each line, with what
/// else it may be, then its scheduled jobs, and then how the library and
/// panels are arranged.
pub(crate) fn told(profile: &Profile, device: DeviceID) -> String {
    let settings: Vec<String> = ALL
        .iter()
        .map(|setting| {
            let is = setting.is(profile);
            let may = setting.may().join("\", \"");
            let (name, about) = (setting.name(), setting.about());
            format!("- {name}, {about}: \"{is}\" (may be \"{may}\")")
        })
        .collect();
    let settings = settings.join("\n");
    let jobs = agenda::told(profile, device);
    format!(
        "{settings}\n\n{jobs}\n\n{}",
        layout::told(profile)
    )
}

impl Setting {
    fn name(self) -> &'static str {
        match self {
            Setting::Thumbnails => "thumbnails",
            Setting::Rotation => "rotation",
            Setting::Opening => "opening",
            Setting::Answers => "answers",
            Setting::Effort => "effort",
            Setting::Model => "model",
            Setting::Clock => "clock",
            Setting::Sleep => "sleep",
            Setting::Hand => "hand",
            Setting::Zone => "zone",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Setting::Effort => "how hard the model thinks about new questions",
            Setting::Thumbnails => "what the library's previews show",
            Setting::Answers => "how large the text of answers is",
            Setting::Model => "which model new questions are for",
            Setting::Sleep => "how long left alone it goes to sleep",
            Setting::Rotation => "the way the screen is locked to",
            Setting::Opening => "where documents open",
            Setting::Hand => "the hand the user writes with",
            Setting::Clock => "how the clock counts hours",
            Setting::Zone => "the time zone",
        }
    }

    /// What it may be.
    fn may(self) -> Vec<&'static str> {
        match self {
            Setting::Thumbnails | Setting::Opening => {
                vec!["first page", "last screen"]
            },
            Setting::Rotation => {
                vec!["automatic", "0", "90", "180", "270"]
            },
            Setting::Zone => vec!["automatic", "Europe/Paris", "and so on"],
            Setting::Answers => vec!["small", "medium", "large"],
            Setting::Sleep => vec!["5", "20", "60", "never"],
            Setting::Effort => Effort::ALL
                .map(Effort::name)
                .to_vec(),
            Setting::Model => Tier::ALL.map(Tier::name).to_vec(),
            Setting::Hand => vec!["left", "right"],
            Setting::Clock => vec!["12", "24"],
        }
    }

    /// What `profile` says it is.
    fn is(self, profile: &Profile) -> String {
        let settings = &profile.settings;
        let shown = |open| match open {
            Open::First => "first page".to_owned(),
            Open::Last => "last screen".to_owned(),
        };
        match self {
            Setting::Thumbnails => shown(settings.thumbs),
            Setting::Opening => shown(settings.open),
            Setting::Effort => settings.asks.effort.name().into(),
            Setting::Model => settings.asks.tier.name().into(),
            Setting::Rotation => settings
                .locked
                .map_or("automatic".into(), |turns| {
                    (u16::from(turns) * 90).to_string()
                }),
            Setting::Zone => match settings.roams {
                true => "automatic".into(),
                false => profile.zone.clone(),
            },
            Setting::Sleep => match settings.idle {
                0 => "never".into(),
                minutes => minutes.to_string(),
            },
            Setting::Answers => match settings.answers {
                Size::Medium => "medium".into(),
                Size::Small => "small".into(),
                Size::Large => "large".into(),
            },
            Setting::Hand => match settings.hand {
                Hand::Right => "right".into(),
                Hand::Left => "left".into(),
            },
            Setting::Clock => match settings.clock {
                Clock::Full => "24".into(),
                Clock::Half => "12".into(),
            },
        }
    }

    /// What `profile` is to say of it, if it is to be `to`.
    fn read(self, profile: &Profile, to: &str) -> Result<Piece> {
        let asks = profile.settings.asks;
        let shown = || match to {
            "first page" => Ok(Open::First),
            "last screen" => Ok(Open::Last),
            _ => bail!("It is neither."),
        };
        Ok(match (self, to) {
            (Setting::Thumbnails, _) => Piece::Thumbs(shown()?),
            (Setting::Opening, _) => Piece::Open(shown()?),
            (Setting::Rotation, "automatic") => Piece::Locked(None),
            (Setting::Rotation, "0") => Piece::Locked(Some(0)),
            (Setting::Rotation, "90") => Piece::Locked(Some(1)),
            (Setting::Rotation, "180") => Piece::Locked(Some(2)),
            (Setting::Rotation, "270") => Piece::Locked(Some(3)),
            (Setting::Answers, "small") => Piece::Answers(Size::Small),
            (Setting::Answers, "medium") => Piece::Answers(Size::Medium),
            (Setting::Answers, "large") => Piece::Answers(Size::Large),
            (Setting::Clock, "12") => Piece::Clock(Clock::Half),
            (Setting::Clock, "24") => Piece::Clock(Clock::Full),
            (Setting::Sleep, "never") => Piece::Idle(0),
            (Setting::Sleep, "5" | "20" | "60") => Piece::Idle(to.parse()?),
            (Setting::Hand, "left") => Piece::Hand(Hand::Left),
            (Setting::Hand, "right") => Piece::Hand(Hand::Right),
            (Setting::Zone, "automatic") => Piece::Zone(None),
            (Setting::Zone, _) if zoned(to) => Piece::Zone(Some(to.into())),
            (Setting::Effort, _) => Piece::Asks(Params {
                effort: Effort::ALL
                    .into_iter()
                    .find(|effort| effort.name() == to)
                    .context("There is no such effort.")?,
                ..asks
            }),
            (Setting::Model, _) => Piece::Asks(Params {
                tier: Tier::ALL
                    .into_iter()
                    .find(|tier| tier.name() == to)
                    .context("There is no such model.")?,
                ..asks
            }),
            _ => bail!("It may not be that."),
        })
    }
}

/// Whether there is a time zone named `name`, as far as this computer knows.
pub(crate) fn zoned(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/_+-".contains(c);
    let named =
        name.contains('/') && !name.starts_with('/') && name.chars().all(plain);
    named
        && Path::new(ZONES)
            .join(name)
            .is_file()
}

#[cfg(test)]
mod test {
    use super::*;

    use serde_json::json;

    const ASKER: (DeviceID, DocID) =
        (DeviceID::new([1; 16]), DocID::new([2; 16]));

    #[test]
    fn every_setting_reads_back_as_it_is_told() {
        ALL.into_iter()
            .for_each(|setting| {
                setting
                    .may()
                    .into_iter()
                    .filter(|to| *to != "and so on")
                    .for_each(|to| {
                        let mut profile = Profile::default();
                        let args =
                            json!({ "setting": setting.name(), "to": to });
                        let part = set(&mut profile, &args, ASKER)
                            .unwrap()
                            .unwrap();
                        assert_eq!(setting.is(&profile), to, "{setting:?}");
                        let piece = profile.piece(part);
                        assert_eq!(setting.is(&profile), to);
                        let mut other = Profile::default();
                        other.put(piece);
                        assert_eq!(setting.is(&other), to, "as one piece");
                    });
            });
        let told = told(&Profile::default(), ASKER.0);
        assert!(told.contains("- clock, how"), "{told}");
    }

    #[test]
    fn what_a_setting_cannot_be_is_refused_and_told_why() {
        let mut profile = Profile::default();
        let mut refused = |setting: &str, to: Value| {
            let args = json!({ "setting": setting, "to": to });
            format!(
                "{:#}",
                set(&mut profile, &args, ASKER).unwrap_err()
            )
        };
        assert!(refused("passcode", json!("none")).contains("no setting"));
        let why = refused("sleep", json!(7));
        assert!(why.contains("\"20\", \"60\""), "{why}");
        refused("zone", json!("/etc/passwd"));
        refused("zone", json!("../../../etc/passwd"));
        refused("zone", json!("Nowhere/At_All"));
        assert_eq!(profile, Profile::default(), "nothing is changed");
        let args = json!({ "setting": "sleep", "to": 60 });
        set(&mut profile, &args, ASKER).unwrap();
        assert_eq!(profile.settings.idle, 60, "a number will do");
    }
}
