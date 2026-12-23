//! # Settings Module
//!
//! How a tablet is set, in the words the agent reads and writes it in: those
//! of Settings itself, besides how its library and panels are arranged, which
//! [`layout`] has. The agent only ever offers a change of these, for the
//! person to make. What is not here it cannot change: the passcode, pairing,
//! the network, the front light, and what may be spent.

use std::path::Path;

use anyhow::Context;
use anyhow::Result;
use serde_json::Value;
use stepanova_core::config::Part;
use stepanova_core::config::Piece;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::profile::Profile;

use crate::agenda;
use crate::layout;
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
    let (part, _) = ALL
        .into_iter()
        .find(|(part, _)| {
            part.name()
                .eq_ignore_ascii_case(name)
        })
        .with_context(|| {
            format!(
                "There is no setting {name:?}: the settings tool names them."
            )
        })?;
    let to = match &args["to"] {
        Value::String(to) => to.trim().to_owned(),
        to => to.to_string(),
    };
    let piece = read(part, &to).with_context(|| {
        let may = may(part).join("\", \"");
        format!("{name} may be \"{may}\", and not \"{to}\".")
    })?;
    profile.put(piece);
    Ok(Some(part))
}

/// How `profile` has tablet `device` set: a setting on each line, with what
/// else it may be, then its scheduled jobs, and then how the library and
/// panels are arranged.
pub(crate) fn told(profile: &Profile, device: DeviceID) -> String {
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
    let jobs = agenda::told(profile, device);
    format!(
        "{settings}\n\n{jobs}\n\n{}",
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
        Part::Zone => zoned(to).then(|| Piece::Zone(Some(to.into()))),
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
            .flat_map(|(part, _)| {
                may(part)
                    .into_iter()
                    .map(move |to| (part, to))
            })
            .filter(|(_, to)| to != "and so on")
            .for_each(|(part, to)| {
                let mut profile = Profile::default();
                let args = json!({ "setting": part.name(), "to": to });
                assert_eq!(
                    set(&mut profile, &args, ASKER).unwrap(),
                    Some(part)
                );
                assert_eq!(profile.piece(part).told(), to);
            });
        let told = told(&Profile::default(), ASKER.0);
        assert!(told.contains("- Clock, how"), "{told}");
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
        let why = refused("sleep after", json!(7));
        assert!(why.contains("\"20 min\", \"1 h\""), "{why}");
        refused("time zone", json!("/etc/passwd"));
        refused("time zone", json!("../../../etc/passwd"));
        refused("time zone", json!("Nowhere/At_All"));
        assert_eq!(profile, Profile::default(), "nothing is changed");
        let args = json!({ "setting": "sleep after", "to": "1 h" });
        set(&mut profile, &args, ASKER).unwrap();
        assert_eq!(
            profile.settings.idle, 60,
            "in any case of letters"
        );
    }
}
