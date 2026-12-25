//! # Spaces Module
//!
//! The spaces of a library in the words the agent reads and writes them in:
//! each by the way to it, "Physics / Papers", what the library itself is
//! called being home. Naming one that is not there makes it, and those around
//! it; what else is said of it is what it holds, how it is divided, what it is
//! called, and what it is in.

use std::collections::BTreeMap;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use serde_json::Value;
use serde_json::json;
use stepanova_core::config::Part;
use stepanova_core::config::Piece;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::profile::Profile;
use stepanova_core::shelves::Page;
use stepanova_core::spaces::HOME;
use stepanova_core::spaces::LONG;
use stepanova_core::spaces::Spaces;
use stepanova_core::words::alike;

use crate::Service;
use crate::agent::Part as Said;
use crate::jobs::Job;
use crate::layout::divided;
use crate::layout::paged;
use crate::locked;
use crate::tools::said;
use crate::work::flat;

/* CONSTANTS */

/// What is between a space and one in it, on the way to that.
const BETWEEN: &str = " / ";
/// What the library itself may always be called.
const LIBRARY: &str = "home";
/// The first protocol a device speaks that shows a library's spaces.
const SHOWS: u16 = 10;

/* TYPE ALIASES */

/// The ids given to spaces that are not there yet, by the way to each: one
/// that two options make is the same, and no two others are.
pub(crate) type Founded = BTreeMap<String, u16>;

/* STRUCTURES */

/// Changes the spaces of a library: `next` is the id of the next new one.
struct Builder<'a> {
    founded: &'a mut Founded,
    next: Option<u16>,
    spaces: Spaces,
}

/* Utilities for Service */

impl Service {
    /// The spaces of the library as tablet `device` has them, if it is one
    /// that shows them.
    pub(crate) fn spaces(&self, device: DeviceID) -> Option<Spaces> {
        let spaces = self.profile(device).ok()??.spaces;
        let speaks = locked(&self.speaks)
            .get(&device)
            .copied()
            .unwrap_or_default();
        let shows = speaks >= SHOWS || spaces != Spaces::default();
        shows.then_some(spaces)
    }

    /// Where the session `asking` of the tablet that waits for `job` is, if
    /// that is in a space.
    pub(crate) fn housed(&self, job: &Job, asking: DocID) -> Option<Said> {
        let spaces = self.spaces(job.device()?)?;
        let id = spaces.at(&asking);
        (id != HOME).then(|| {
            Said::Text(format!(
                "The user keeps this session in the space {:?} of the \
                 library.",
                spaces.trail(id)
            ))
        })
    }
}

/* Utilities for Spaces */

/// Has `profile` say what `args` ask of the space at the end of `way`, and
/// hold `docs`: the parts of it that is of. New ones have the ids of `founded`.
pub(crate) fn set(
    profile: &mut Profile,
    founded: &mut Founded,
    (way, args): (&str, &Value),
    docs: &[DocID],
) -> Result<Vec<Part>> {
    let after = founded
        .values()
        .max()
        .and_then(|id| id.checked_add(2));
    let mut builder = Builder {
        spaces: profile.spaces.clone(),
        next: profile.offered().max(after),
        founded,
    };
    if args["remove"] == true {
        let id = named(&builder.spaces, way)?;
        ensure!(
            id != HOME,
            "The library itself cannot be removed."
        );
        builder.spaces.remove(id);
        profile.put(Piece::Spaces(builder.spaces));
        return Ok(vec![Part::Spaces]);
    }
    let id = match (said(args, "name"), said(args, "in")) {
        (None, None) => builder.reach(way)?,
        seat => builder.seat(way, seat)?,
    };
    docs.iter()
        .for_each(|doc| builder.spaces.file(*doc, id));
    let pages = args
        .get("pages")
        .map(divided)
        .transpose()?;
    let mut parts = vec![Part::Spaces];
    match pages {
        Some(pages) if id == HOME => {
            profile.put(Piece::Pages(pages));
            parts.push(Part::Pages);
        },
        Some(pages) => builder.spaces.divide(id, pages),
        None => {},
    }
    profile.put(Piece::Spaces(builder.spaces));
    Ok(parts)
}

/// The spaces of `profile`, each with its pages and how many of `docs` are in
/// it or deeper.
pub(crate) fn told(profile: &Profile, docs: &[DocID]) -> String {
    let spaces = &profile.spaces;
    let counts = spaces.counts(docs.iter().copied());
    let all: String = spaces
        .below(HOME)
        .into_iter()
        .map(|id| {
            let undivided = [Page::default()];
            let pages = match id {
                HOME => &profile.pages,
                id => spaces.pages(id),
            };
            let pages = match pages {
                [] => &undivided,
                pages => pages,
            };
            let pages: Vec<Value> = pages.iter().map(paged).collect();
            let count = counts
                .get(&id)
                .copied()
                .unwrap_or_default();
            let space = json!({ "space": spaces.trail(id), "pages": pages });
            format!("- {count} document(s): {space}\n")
        })
        .collect();
    format!(
        "The spaces of the library, the first being the library itself, each \
         with how many documents are in it or deeper:\n{all}"
    )
}

/// The space at the end of `way`: fails if there is none.
pub(crate) fn named(spaces: &Spaces, way: &str) -> Result<u16> {
    steps(spaces, way)
        .iter()
        .try_fold(HOME, |around, name| within(spaces, around, name))
        .with_context(|| {
            format!("There is no space {way:?}: the settings tool tells them.")
        })
}

/// The names on `way`, from the one in the library itself on.
fn steps(spaces: &Spaces, way: &str) -> Vec<String> {
    let mut names: Vec<String> = way
        .split(BETWEEN)
        .map(flat)
        .filter(|name| !name.is_empty())
        .collect();
    let home = names.first().is_some_and(|name| {
        let home = alike(name, spaces.name(HOME)) || alike(name, LIBRARY);
        home && within(spaces, HOME, name).is_none()
    });
    names.drain(..usize::from(home));
    names
}

/// The space called `name` right within `around`.
fn within(spaces: &Spaces, around: u16, name: &str) -> Option<u16> {
    spaces
        .within(around)
        .into_iter()
        .find(|space| alike(&space.name, name))
        .map(|space| space.id)
}

/* IMPLEMENTATIONS */

impl Builder<'_> {
    /// The space at the end of `way`, made if it is not there, as are those
    /// around it.
    fn reach(&mut self, way: &str) -> Result<u16> {
        let names = steps(&self.spaces, way);
        (0..names.len()).try_fold(HOME, |around, n| {
            let name = &names[n];
            if let Some(id) = within(&self.spaces, around, name) {
                return Ok(id);
            }
            fits(name)?;
            let id = self.id(&names[..=n])?;
            self.spaces.seat(id, name, around);
            Ok(id)
        })
    }

    /// The id of the new space at the end of the way `names` are.
    fn id(&mut self, names: &[String]) -> Result<u16> {
        let way = names.join(BETWEEN).to_lowercase();
        if let Some(id) = self.founded.get(&way) {
            return Ok(*id);
        }
        let id = self
            .next
            .context("There are as many spaces as there may be.")?;
        self.next = id.checked_add(2);
        self.founded.insert(way, id);
        Ok(id)
    }

    /// The space there is at the end of `way`, once it is called `name`, if
    /// that says something, and is in the one at the end of the way `around`.
    fn seat(
        &mut self,
        way: &str,
        (name, around): (Option<&str>, Option<&str>),
    ) -> Result<u16> {
        let id = named(&self.spaces, way)?;
        let name = match name {
            None => self.spaces.name(id).to_owned(),
            Some(name) => flat(name),
        };
        fits(&name)?;
        let around = match around {
            None => self.spaces.around(id),
            Some(_) if id == HOME => bail!("The library itself is in nothing."),
            Some(around) => self.reach(around)?,
        };
        let inside = id != HOME
            && self
                .spaces
                .below(id)
                .contains(&around);
        ensure!(!inside, "{way:?} cannot be in itself.");
        let twin = within(&self.spaces, around, &name)
            .is_some_and(|twin| id != HOME && twin != id);
        ensure!(
            !twin,
            "There is a space called {name:?} there already."
        );
        self.spaces.seat(id, &name, around);
        Ok(id)
    }
}

/// Fails unless a space can be called `name`.
fn fits(name: &str) -> Result<()> {
    let long = name.chars().count();
    ensure!(
        (1..=LONG).contains(&long),
        "{name:?} has {long} letters, and the name of a space {LONG} at most."
    );
    ensure!(
        !name.contains(BETWEEN),
        "{name:?} reads as the way to a space, and cannot be the name of one."
    );
    Ok(())
}

#[cfg(test)]
mod test {
    use super::*;

    fn doc(n: u8) -> DocID {
        DocID::new([n; 16])
    }

    /// Has `profile` be as `args` say, which name a space.
    fn put(
        profile: &mut Profile,
        founded: &mut Founded,
        args: &Value,
    ) -> Result<Vec<Part>, String> {
        let way = args["space"].as_str().unwrap();
        set(profile, founded, (way, args), &[doc(1), doc(2)])
            .map_err(|error| error.to_string())
    }

    #[test]
    fn a_space_is_made_with_those_around_it_and_told_as_it_is_named() {
        let mut profile = Profile::default();
        let mut founded = Founded::new();
        let pages = json!([{ "show": "notes", "title": "Notes",
                             "list": true, "sort": "opened" }]);
        let args = json!({ "space": "Physics / Papers", "pages": pages });
        let parts = put(&mut profile, &mut founded, &args);
        assert_eq!(parts, Ok(vec![Part::Spaces]));
        let spaces = &profile.spaces;
        assert_eq!(
            named(spaces, "home / physics / papers").unwrap(),
            4
        );
        assert_eq!((spaces.at(&doc(1)), spaces.around(4)), (4, 2));
        let told = told(&profile, &[doc(1), doc(2), doc(3)]);
        let row = json!({ "space": "Physics / Papers", "pages": pages });
        assert!(told.contains("- 3 document(s): {"), "{told}");
        assert!(
            told.contains(&format!("- 2 document(s): {row}")),
            "{told}"
        );
        let args = json!({ "space": "Home", "pages": pages });
        let parts = put(&mut profile, &mut founded, &args);
        assert_eq!(parts, Ok(vec![Part::Spaces, Part::Pages]));
        assert!(profile.spaces.filed.is_empty(), "out of any");
        assert_eq!(profile.pages.len(), 1);
    }

    #[test]
    fn a_space_is_renamed_moved_and_taken_away_unless_that_makes_no_sense() {
        let mut profile = Profile::default();
        let mut founded = Founded::new();
        let mut does = |args: Value| put(&mut profile, &mut founded, &args);
        does(json!({ "space": "Science / Physics" })).unwrap();
        does(json!({ "space": "Cooking" })).unwrap();
        [
            json!({ "space": "Science", "in": "Science / Physics" }),
            json!({ "space": "Cooking", "name": "science" }),
            json!({ "space": "Cooking", "name": "a / b" }),
            json!({ "space": "Gone", "remove": true }),
            json!({ "space": "Home", "remove": true }),
            json!({ "space": "Home", "in": "Cooking" }),
            json!({ "space": "x".repeat(LONG + 1) }),
        ]
        .into_iter()
        .for_each(|args| assert!(does(args.clone()).is_err(), "{args}"));
        does(json!({ "space": "Cooking", "in": "Arts", "name": "Food" }))
            .unwrap();
        does(json!({ "space": "Science", "remove": true })).unwrap();
        does(json!({ "space": "Home", "name": "Everything" })).unwrap();
        let spaces = &profile.spaces;
        let ways: Vec<String> = spaces
            .below(HOME)
            .into_iter()
            .map(|id| spaces.trail(id))
            .collect();
        assert_eq!(
            ways,
            ["Everything", "Arts", "Arts / Food", "Physics"]
        );
    }
}
