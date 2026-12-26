//! # Settings Module
//!
//! How a tablet is set, in the words the agent reads and writes it in: those
//! of Settings itself, besides how its library and panels are arranged, which
//! [`layout`] has. The agent only ever offers a change of these, for the
//! person to make. What is not here it cannot change: the passcode, pairing,
//! the network, the front light, and what may be spent.

use std::fs;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use serde_json::Value;
use serde_json::json;
use stepanova_core::config::Part;
use stepanova_core::config::Piece;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::profile::Profile;

use crate::agenda;
use crate::layout;
use crate::tools::fits;
use crate::tools::said;

/* CONSTANTS */

/// Where a computer keeps what it knows of each time zone.
const ZONES: &str = "/usr/share/zoneinfo";

/// Every setting the agent may offer to change, and what it says.
const ALL: [(Part, &str); 10] = [
    (Part::Thumbs, "what the library's previews show"),
    (Part::Locked, "the way the screen is locked to"),
    (Part::Open, "where documents open"),
    (Part::Answers, "how large the text of answers is"),
    (
        Part::Effort,
        "how hard the model thinks about new questions",
    ),
    (Part::Tier, "which model new questions are for"),
    (Part::Clock, "how the clock counts hours"),
    (Part::Idle, "how long left alone it goes to sleep"),
    (Part::Hand, "the hand the user writes with"),
    (Part::Zone, "the time zone"),
];

/* IMPLEMENTATIONS */

/// Has `profile` say what `args` ask of how the tablet is set, by one asking
/// from the tablet and the session of `asker`, those `gone` being deleted:
/// the part that is of, or none if they ask nothing of it.
pub(crate) fn set(
    profile: &mut Profile,
    args: &Value,
    asker: (DeviceID, DocID),
    gone: &[DocID],
) -> Result<Option<Part>> {
    if let Some(title) = said(args, "job") {
        let piece = agenda::set(profile, (title, args), asker, gone)?;
        let part = piece.part();
        profile.put(piece);
        return Ok(Some(part));
    }
    let Some(name) = args["setting"].as_str() else {
        return layout::set(profile, args);
    };
    let args = &fits(args, &[("setting", &["to"])])?;
    let part = called(name)?;
    let to = match &args["to"] {
        Value::String(to) => to.trim().to_owned(),
        to => to.to_string(),
    };
    put(profile, (part, name), &to)?;
    Ok(Some(part))
}

/// Has `profile` say that `part`, which the agent calls `name`, is `to`, or
/// tells what else it may be.
pub(crate) fn put(
    profile: &mut Profile,
    (part, name): (Part, &str),
    to: &str,
) -> Result<()> {
    let piece = read(part, to).with_context(|| {
        let may = may(part).join("\", \"");
        format!("{name} may be \"{may}\", and not \"{to}\".")
    })?;
    profile.put(piece);
    Ok(())
}

/// The ways to pick from of the setting `args` name, each by what Settings
/// calls it and what sets that: the one they say, or all it has.
pub(crate) fn ways(args: &Value) -> Result<Vec<(String, Value)>> {
    let name = args["setting"]
        .as_str()
        .unwrap_or_default();
    let part = called(name)?;
    let all: Vec<String> = match said(args, "to") {
        Some(to) => vec![to.to_owned()],
        None => part
            .choices()
            .iter()
            .map(Piece::told)
            .collect(),
    };
    if all.is_empty() {
        bail!("{name} may be too many things to pick from: say \"to\" which.");
    }
    let way = |to: String| {
        let set = json!([{ "setting": name, "to": to }]);
        (to, set)
    };
    Ok(all.into_iter().map(way).collect())
}

/// The setting called `name`.
fn called(name: &str) -> Result<Part> {
    ALL.into_iter()
        .map(|(part, _)| part)
        .find(|part| {
            part.name()
                .eq_ignore_ascii_case(name)
        })
        .with_context(|| {
            format!(
                "There is no setting {name:?}: the settings tool names them."
            )
        })
}

/// How `profile` has tablet `device` set: a setting on each line, with what
/// else it may be, then its scheduled jobs, the sessions of some being
/// `gone`, and then how the library is divided, as `library` tells it, and
/// panels are arranged.
pub(crate) fn told(
    profile: &Profile,
    (device, gone): (DeviceID, &[DocID]),
    library: &str,
) -> String {
    let settings: Vec<String> = ALL
        .iter()
        .map(|(part, about)| {
            let is = profile.piece(*part).told();
            let may = may(*part).join("\", \"");
            let name = part.name();
            format!("- {name}, {about}: \"{is}\" (may be \"{may}\")")
        })
        .collect();
    let settings = settings.join("\n");
    let jobs = agenda::told(profile, device, gone);
    format!(
        "{settings}\n\n{jobs}\n\n{library}\n\n{}",
        layout::told(profile)
    )
}

/// What `part` may be, as the agent is told.
fn may(part: Part) -> Vec<String> {
    match part {
        Part::Zone => ["Automatic", "Europe/Paris", "and so on"]
            .map(str::to_owned)
            .into(),
        part => part
            .choices()
            .iter()
            .map(Piece::told)
            .collect(),
    }
}

/// What says that `part` is `to`, if it may be that.
fn read(part: Part, to: &str) -> Option<Piece> {
    let automatic = to.eq_ignore_ascii_case("automatic");
    match part {
        Part::Zone if automatic => Some(Piece::Zone(None)),
        Part::Zone => zoned(to).map(|zone| Piece::Zone(Some(zone))),
        part => part
            .choices()
            .into_iter()
            .find(|piece| {
                piece
                    .told()
                    .eq_ignore_ascii_case(to)
            }),
    }
}

/// The time zone called `name`, as this computer spells it, if it knows one:
/// in any case, and with spaces between words, as Settings shows it.
pub(crate) fn zoned(name: &str) -> Option<String> {
    let zone = name
        .split('/')
        .map(|part| part.trim().replace(' ', "_"))
        .try_fold(PathBuf::new(), |at, part| {
            let known = fs::read_dir(Path::new(ZONES).join(&at)).ok()?;
            let part = known
                .filter_map(|entry| Some(entry.ok()?.file_name()))
                .find(|known| known.eq_ignore_ascii_case(&part))?;
            Some(at.join(part))
        })?;
    let there = zone.components().count() > 1
        && Path::new(ZONES)
            .join(&zone)
            .is_file();
    there
        .then(|| zone.to_str().map(str::to_owned))
        .flatten()
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::config::PARTS;

    const ASKER: (DeviceID, DocID) =
        (DeviceID::new([1; 16]), DocID::new([2; 16]));

    #[test]
    fn the_agent_may_offer_every_setting_with_choices() {
        PARTS
            .iter()
            .filter(|part| !part.choices().is_empty())
            .for_each(|part| {
                assert!(
                    ALL.iter()
                        .any(|(all, _)| all == part),
                    "{part:?}"
                );
            });
    }

    #[test]
    fn every_setting_reads_back_as_it_is_told() {
        ALL.into_iter()
            .flat_map(|(part, _)| {
                may(part)
                    .into_iter()
                    .map(move |to| (part, to))
            })
            .filter(|(_, to)| to != "and so on")
            .chain([(Part::Zone, "America/New York".to_owned())])
            .for_each(|(part, to)| {
                let mut profile = Profile::default();
                let args = json!({ "setting": part.name(), "to": to });
                assert_eq!(
                    set(&mut profile, &args, ASKER, &[]).unwrap(),
                    Some(part)
                );
                assert_eq!(profile.piece(part).told(), to);
            });
        let told = told(&Profile::default(), (ASKER.0, &[]), "");
        assert!(told.contains("- Clock, how"), "{told}");
    }

    #[test]
    fn what_a_setting_cannot_be_is_refused_and_told_why() {
        let mut profile = Profile::default();
        let mut refused = |setting: &str, to: Value| {
            let args = json!({ "setting": setting, "to": to });
            format!(
                "{:#}",
                set(&mut profile, &args, ASKER, &[]).unwrap_err()
            )
        };
        assert!(refused("passcode", json!("none")).contains("no setting"));
        let why = refused("sleep after", json!(7));
        assert!(why.contains("\"20 min\", \"1 h\""), "{why}");
        refused("time zone", json!("/etc/passwd"));
        refused("time zone", json!("../../../etc/passwd"));
        refused("time zone", json!("Nowhere/At_All"));
        assert_eq!(profile, Profile::default(), "nothing is changed");
        let args = json!({ "setting": "sleep after", "to": "1 h" });
        set(&mut profile, &args, ASKER, &[]).unwrap();
        assert_eq!(
            profile.settings.idle, 60,
            "in any case of letters"
        );
        let zone = zoned("america/argentina/buenos aires");
        assert_eq!(
            zone.as_deref(),
            Some("America/Argentina/Buenos_Aires"),
            "as the tablet spells it"
        );
    }
}
