//! # Layout Module
//!
//! How the library is divided and how panels are arranged, in the words the
//! agent reads and writes them in: JSON in which a page is a section, or
//! columns or rows of others, and a panel is an edge with the names of its
//! items. It is told in the words it takes, so that what the agent does not
//! mean to change it gives back as it was. What the tablet could not show is
//! refused, and told why.

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use serde_json::Value;
use serde_json::json;
use stepanova_core::config::Part;
use stepanova_core::config::Piece;
use stepanova_core::meta::Root;
use stepanova_core::panels::EDGES;
use stepanova_core::panels::ITEMS;
use stepanova_core::panels::Listed;
use stepanova_core::panels::check;
use stepanova_core::panels::standard;
use stepanova_core::profile::Docked;
use stepanova_core::profile::Preset;
use stepanova_core::profile::Profile;
use stepanova_core::shelves;
use stepanova_core::shelves::Division;
use stepanova_core::shelves::Filter;
use stepanova_core::shelves::Order;
use stepanova_core::shelves::PAGES;
use stepanova_core::shelves::Page;
use stepanova_core::shelves::SCREEN;
use stepanova_core::shelves::SHARES;
use stepanova_core::shelves::Section;
use stepanova_core::shelves::Shelves;
use stepanova_core::shelves::Split;
use stepanova_core::words::alike;

use crate::shelf::clipped;
use crate::tools::Kind;
use crate::tools::fits;
use crate::tools::meant;
use crate::tools::said;
use crate::tools::word;
use crate::work::SHORT;
use crate::work::flat;
use crate::work::free;

/* CONSTANTS */

/// The most bytes of the name of a preset.
const NAME: usize = 60;
/// What a panel item is called without which a session cannot be asked
/// anything.
const SEND: &str = "Send";

/// The kinds of document, by what the agent calls those of each.
const KINDS: [(&str, Root); 4] = [
    ("notes", Root::Canvas),
    ("ais", Root::Session),
    ("epubs", Root::Epub),
    ("pdfs", Root::Pdf),
];
/// What a section's documents may be ordered by.
const ORDERS: [(&str, Order); 3] = [
    ("created", Order::Created),
    ("opened", Order::Opened),
    ("title", Order::Title),
];
/// The ways a part is divided, and whether that puts one below the other.
const WAYS: [(&str, bool); 2] = [("columns", false), ("rows", true)];
/// What a page, a part of one and a section say, and what is said of the
/// panels of a kind of document or of a preset.
const SAYS: [Kind; 9] = [
    ("pages", &[]),
    ("preset", &["panels"]),
    ("panels_of", &["panels"]),
    ("upright", &["sideways"]),
    ("sideways", &["upright"]),
    ("columns", &["share"]),
    ("rows", &["share"]),
    ("show", &["title", "sort", "list"]),
    ("tag", &["title", "sort", "list"]),
];
/// What a panel says.
const PANEL: [Kind; 1] = [("edge", &["items"])];

/* IMPLEMENTATIONS */

/// Has `profile` say what `args` ask of the library's pages, of the panels
/// of a kind of document, or of a preset: the part that is of, or none if
/// they ask nothing of these.
pub(crate) fn set(profile: &mut Profile, args: &Value) -> Result<Option<Part>> {
    let args = &fits(args, &SAYS)?;
    let piece = if let Some(pages) = args.get("pages") {
        Piece::Pages(divided(pages)?)
    } else if let Some(name) = said(args, "preset") {
        preset(profile, name, &args["panels"])?
    } else if let Some(kind) = said(args, "panels_of") {
        let root = meant(&KINDS, kind).context("panels_of")?;
        let before = profile
            .panels(root)
            .unwrap_or_default();
        let panels = arranged(&args["panels"], Some(root), before)?;
        Piece::Layout(root, panels)
    } else {
        return Ok(None);
    };
    let part = piece.part();
    profile.put(piece);
    Ok(Some(part))
}

/// `piece`, a preset, panels or pages of a file from elsewhere, as `profile`
/// can have it beside its own: none that would take the place of another, but
/// for panels, if it is like those the agent may offer.
pub(crate) fn taken(profile: &Profile, piece: &Piece) -> Result<Piece> {
    Ok(match piece {
        Piece::Layout(root, Some(panels)) => {
            sound(panels, Some(*root))?;
            piece.clone()
        },
        Piece::Preset(_, Some(preset)) => {
            let panels = preset.panels.clone();
            sound(&panels, None)?;
            let known = |name: &str| {
                profile
                    .presets
                    .iter()
                    .any(|preset| alike(&preset.name, name))
            };
            let id = profile
                .offered()
                .context("There are as many presets as there may be.")?;
            let name = clipped(&flat(&preset.name), NAME);
            if name.is_empty() {
                bail!("The preset has no name.");
            }
            let name = free(&name, "", |name| !known(name));
            Piece::Preset(id, Some(Preset { panels, name, id }))
        },
        Piece::Pages(pages) => {
            let pages: Vec<Value> = pages.iter().map(paged).collect();
            let pages = divided(&json!(pages))?;
            let Piece::Pages(own) = profile.piece(Part::Pages) else {
                return Ok(piece.clone());
            };
            let new: Vec<Page> = pages
                .into_iter()
                .filter(|page| !own.contains(page))
                .collect();
            let all = [own, new].concat();
            if all.len() > PAGES {
                bail!("The library can have {PAGES} pages, and no more.");
            }
            Piece::Pages(all)
        },
        _ => bail!("It is no part of a library that can be taken in."),
    })
}

/// How `profile` has panels arranged, and what a panel may have.
pub(crate) fn told(profile: &Profile) -> String {
    let panels: String = KINDS
        .into_iter()
        .map(|(name, root)| match profile.panels(root) {
            Some(panels) => {
                format!("- {name}: {}\n", docked(panels))
            },
            None => format!(
                "- {name}, standard: {}\n",
                docked(&standard(root))
            ),
        })
        .collect();
    let presets: String = profile
        .presets
        .iter()
        .map(|preset| {
            format!(
                "- {:?}: {}\n",
                preset.name,
                docked(&preset.panels)
            )
        })
        .collect();
    let presets = match presets.is_empty() {
        true => "none\n".into(),
        false => format!("\n{presets}"),
    };
    let items: Vec<String> = ITEMS.iter().map(suited).collect();
    format!(
        "The panels of each kind of document:\n{panels}\nPresets, \
         arrangements the user can choose for a document: {presets}\nWhat a \
         panel may have: {}.",
        items.join(", ")
    )
}

/* Utilities for pages */

/// The pages of the library as `profile` has them.
pub(crate) fn pages(profile: &Profile) -> String {
    let Piece::Pages(pages) = profile.piece(Part::Pages) else {
        return String::new();
    };
    let pages: Vec<Value> = pages.iter().map(paged).collect();
    format!("The pages of the library: {}", json!(pages))
}

/// The pages `given` lists.
pub(crate) fn divided(given: &Value) -> Result<Vec<Page>> {
    let pages = given
        .as_array()
        .filter(|pages| (1..=PAGES).contains(&pages.len()))
        .with_context(|| {
            format!("pages lists all the library is to have, 1 to {PAGES}.")
        })?;
    pages
        .iter()
        .enumerate()
        .map(|(n, page)| {
            page_of(page).with_context(|| format!("Page {}", n + 1))
        })
        .collect()
}

/// The page `given` describes: called what it says, if anything, and divided
/// one way for both ways the screen can be held, or for each its own.
fn page_of(given: &Value) -> Result<Page> {
    let mut given = given.clone();
    let name = given
        .as_object_mut()
        .and_then(|given| given.remove("name"));
    let name = flat(
        name.as_ref()
            .and_then(Value::as_str)
            .unwrap_or_default(),
    );
    if name.chars().count() > shelves::NAME {
        bail!(
            "has a name of more than {} letters.",
            shelves::NAME
        );
    }
    let given = &fits(&given, &SAYS)?;
    let wide = (SCREEN.1, SCREEN.0);
    let way = |name: &str, size| {
        given
            .get(name)
            .map(|part| roomy(part, size))
            .transpose()
    };
    let (upright, sideways) = (way("upright", SCREEN)?, way("sideways", wide)?);
    let division = match (upright, sideways) {
        (Some(upright), Some(sideways)) => Division::Each(upright, sideways),
        (Some(upright), None) => Division::Upright(upright),
        (None, Some(sideways)) => Division::Sideways(sideways),
        (None, None) => Division::Upright(roomy(given, SCREEN)?),
    };
    Ok(Page::from(division).called(&name))
}

/// The part `given` describes, each of its sections with the room it needs
/// on a `size` screen.
fn roomy(given: &Value, size: (i32, i32)) -> Result<Shelves> {
    let mut shelves = part(given)?;
    if !shelves.fit(size) {
        bail!(
            "has more sections than there is room for: with the screen \
             upright, two side by side and two below each other; sideways, \
             three side by side and two below each other."
        );
    }
    Ok(shelves)
}

fn part(given: &Value) -> Result<Shelves> {
    let given = &fits(given, &SAYS)?;
    let way = WAYS
        .into_iter()
        .find_map(|(name, below)| Some((given.get(name)?, below)));
    let Some((parts, below)) = way else {
        return Ok(Shelves::Section(section(given)?));
    };
    let parts = parts
        .as_array()
        .context("columns and rows list the parts, two at least.")?
        .iter()
        .map(part)
        .collect::<Result<Vec<Shelves>>>()?;
    let share = given["share"].as_f64();
    split(parts, below, share)
        .context("columns and rows list two parts at least.")
}

/// `parts` beside each other, or `below` each other: the first has `share`
/// of the room, in hundredths, or else as much as each of the others.
fn split(
    parts: Vec<Shelves>,
    below: bool,
    share: Option<f64>,
) -> Option<Shelves> {
    let count = parts.len();
    let mut parts = parts.into_iter().rev().enumerate();
    let (_, last) = parts
        .next()
        .filter(|_| count > 1)?;
    let whole = parts.fold(last, |second, (n, first)| {
        let even = 1000 / (n as u16 + 1);
        let asked = share
            .filter(|_| n + 1 == count)
            .map(|share| (share * 10.0).round() as u16);
        let share = asked.unwrap_or(even);
        Shelves::Split(Box::new(Split {
            share: share.clamp(SHARES.0, SHARES.1),
            second,
            first,
            below,
        }))
    });
    Some(whole)
}

fn section(given: &Value) -> Result<Section> {
    let filter = match (said(given, "tag"), said(given, "show")) {
        (Some(tag), None) => Filter::Tag(clipped(tag, SHORT)),
        (None, Some("all")) => Filter::All,
        (None, Some("hidden")) => Filter::Hidden,
        (None, Some("spaces")) => Filter::Spaces,
        (None, Some(kind)) => Filter::Kind(
            meant(&KINDS, kind)
                .context("show is all, spaces, hidden or a kind")?,
        ),
        _ => bail!(
            "is neither columns, nor rows, nor a section, which shows \
             documents with one tag or, with show, of one kind: {}",
            clipped(&given.to_string(), 2 * NAME)
        ),
    };
    let sort = said(given, "sort").unwrap_or("opened");
    let order = meant(&ORDERS, sort).context("sort")?;
    let title = given["title"]
        .as_str()
        .unwrap_or(filter.title());
    Ok(Section {
        title: clipped(title, SHORT),
        rows: given["list"] == true,
        filter,
        order,
    })
}

/// `page`, as the agent writes one.
pub(crate) fn paged(page: &Page) -> Value {
    let mut told = match &page.division {
        Division::Each(upright, sideways) => {
            json!({ "upright": told_of(upright), "sideways": told_of(sideways) })
        },
        Division::Sideways(shelves) => json!({ "sideways": told_of(shelves) }),
        Division::Upright(shelves) => told_of(shelves),
    };
    if !page.name.is_empty() {
        told["name"] = json!(page.name);
    }
    told
}

/// `shelves`, as the agent writes them.
fn told_of(shelves: &Shelves) -> Value {
    match shelves {
        Shelves::Split(split) => {
            let (way, _) = WAYS[usize::from(split.below)];
            json!({
                way: [told_of(&split.first), told_of(&split.second)],
                "share": f64::from(split.share) / 10.0,
            })
        },
        Shelves::Section(section) => {
            let (shows, what) = match &section.filter {
                Filter::Tag(tag) => ("tag", &**tag),
                Filter::Hidden => ("show", "hidden"),
                Filter::Spaces => ("show", "spaces"),
                Filter::All => ("show", "all"),
                Filter::Kind(root) => ("show", word(&KINDS, root)),
            };
            json!({
                shows: what,
                "title": section.title,
                "list": section.rows,
                "sort": word(&ORDERS, &section.order),
            })
        },
    }
}

/* Utilities for panels */

/// The preset of `profile` called `name` with the panels `given`, a new one
/// if none is called so, or without it, if they are "none".
fn preset(profile: &Profile, name: &str, given: &Value) -> Result<Piece> {
    let known = profile
        .presets
        .iter()
        .find(|preset| alike(&preset.name, name));
    if *given == "none" {
        let id = known.map(|preset| preset.id);
        let id = id.with_context(|| format!("There is no preset {name:?}."))?;
        return Ok(Piece::Preset(id, None));
    }
    let before = known.map_or(&[][..], |preset| &preset.panels);
    let panels = arranged(given, None, before)?
        .context("A preset has panels of its own, or \"none\" to remove it.")?;
    let id = known
        .map(|preset| preset.id)
        .or_else(|| profile.offered())
        .context("There are as many presets as there may be.")?;
    let name = known.map_or(clipped(name, NAME), |preset| preset.name.clone());
    Ok(Piece::Preset(
        id,
        Some(Preset { panels, name, id }),
    ))
}

/// The panels `given`, for documents of kind `root`, or of any, each as far
/// along its edge as the one `before` there; none if they are "standard".
fn arranged(
    given: &Value,
    root: Option<Root>,
    before: &[Docked],
) -> Result<Option<Vec<Docked>>> {
    if *given == "standard" {
        return Ok(None);
    }
    let panels = given
        .as_array()
        .context("panels lists each with its edge and items.")?
        .iter()
        .map(|given| panel(given, before))
        .collect::<Result<Vec<Docked>>>()?;
    sound(&panels, root)?;
    Ok(Some(panels))
}

/// Fails unless documents of kind `root`, or of any, can have `panels`.
fn sound(panels: &[Docked], root: Option<Root>) -> Result<()> {
    check(panels, root)
        .map_err(|flaw| anyhow::anyhow!("The panels: {flaw}."))?;
    let sends = panels
        .iter()
        .flat_map(|panel| &panel.items)
        .any(|code| Listed::of(*code).is_some_and(|item| item.name == SEND));
    if root == Some(Root::Session) && !sends {
        bail!("Without Send, no question could be asked.");
    }
    Ok(())
}

/// The panel `given`, as far along its edge as the one `before` there.
fn panel(given: &Value, before: &[Docked]) -> Result<Docked> {
    let given = &fits(given, &PANEL)?;
    let edge = EDGES
        .iter()
        .position(|edge| given["edge"] == *edge)
        .context("A panel's edge is left, right or top.")?;
    let items = given["items"]
        .as_array()
        .context("A panel lists its items by their names.")?
        .iter()
        .map(|item| {
            let name = item.as_str().unwrap_or_default();
            let at = ITEMS
                .iter()
                .position(|item| {
                    item.name
                        .eq_ignore_ascii_case(name)
                })
                .with_context(|| format!("No panel item is called {item}."))?;
            Ok(u16::try_from(at + 1)?)
        })
        .collect::<Result<Vec<u16>>>()?;
    let edge = u8::try_from(edge)?;
    let place = before
        .iter()
        .find(|panel| panel.edge == edge)
        .and_then(|panel| panel.place);
    Ok(Docked { items, place, edge })
}

/// `panels`, as the agent writes them.
fn docked(panels: &[Docked]) -> Value {
    let named = |panel: &Docked| {
        let items: Vec<&str> = panel
            .items
            .iter()
            .filter_map(|code| Some(Listed::of(*code)?.name))
            .collect();
        let edge = EDGES.get(usize::from(panel.edge));
        json!({ "edge": edge, "items": items })
    };
    panels.iter().map(named).collect()
}

/// `item`, with the kinds of document that can use it, unless all can.
fn suited(item: &Listed) -> String {
    let kinds: Vec<&str> = item
        .kinds
        .iter()
        .map(|root| word(&KINDS, root))
        .collect();
    match kinds.len() == KINDS.len() {
        true => item.name.into(),
        false => format!("{} ({})", item.name, kinds.join(", ")),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::collections::BTreeMap;

    use proptest::collection::vec;
    use proptest::prelude::*;
    use proptest::sample::select;
    use proptest::sample::subsequence;
    use stepanova_core::entry::Fact;

    use crate::tools::test::names;
    use crate::tools::test::spells;
    use crate::tools::test::tells;
    use crate::work::facts;

    #[test]
    fn the_agent_is_told_every_word_a_library_is_arranged_in() {
        assert!(names("bubble", &KINDS));
        assert!(names("bubble", &ORDERS));
        assert!(tells("bubble", &WAYS));
        assert!(spells("bubble", &SAYS) && spells("bubble", &PANEL));
    }

    /// `profile` once it says `args`, or why it does not.
    fn so(profile: &Profile, args: &Value) -> Result<Profile, String> {
        let mut profile = profile.clone();
        set(&mut profile, args)
            .map(|part| {
                assert!(part.is_some());
                profile
            })
            .map_err(|error| format!("{error:#}"))
    }

    #[test]
    fn a_library_is_divided_as_written_and_told_the_same_way() {
        let tagged = json!({
            "tag": "Rivers", "title": "On rivers",
            "sort": "title", "list": true,
        });
        let all = json!({
            "show": "all", "title": "All documents",
            "sort": "opened", "list": false,
        });
        let pages = json!([
            { "rows": [tagged, all], "share": 40.5, "name": "To read" },
            {
                "upright": all,
                "sideways": { "columns": [tagged, all], "share": 33.3 },
            },
        ]);
        let args = json!({ "pages": pages });
        let profile = so(&Profile::default(), &args).unwrap();
        let written: Vec<Value> = profile
            .pages
            .iter()
            .map(paged)
            .collect();
        assert_eq!(json!(written), pages);
        let listed = super::pages(&profile);
        assert!(listed.contains(&pages.to_string()));
        let short = json!({ "pages": [{ "tag": "Rivers" }] });
        let profile = so(&profile, &short).unwrap();
        let [page] = &profile.pages[..] else {
            panic!("one page");
        };
        let Shelves::Section(section) = page.base(false) else {
            panic!("one section");
        };
        assert_eq!(section.title, "Rivers", "by its tag");
        assert_eq!(section.order, Order::Opened);
    }

    #[test]
    fn a_long_tag_or_title_is_given_back_as_it_was() {
        let tag = "Гидрология рек и озёр Северной Европы";
        let given = json!({
            "tag": tag, "title": format!("{tag}, по годам"),
            "sort": "title", "list": true,
        });
        let bare = json!({
            "show": "all", "title": "", "sort": "opened", "list": false,
        });
        let args = json!({ "pages": [given, bare] });
        let profile = so(&Profile::default(), &args).unwrap();
        let told: Vec<Value> = profile
            .pages
            .iter()
            .map(paged)
            .collect();
        assert_eq!(told, [given, bare]);
        let tagged = facts(&json!({ "tag": tag }));
        assert_eq!(tagged, [Fact::Tag(tag.into(), true)]);
    }

    #[test]
    fn three_parts_share_alike_and_only_what_fits_is_taken() {
        let notes = json!({ "show": "notes" });
        let three = json!({ "columns": [notes, notes, notes] });
        let sideways = json!({ "pages": [{ "sideways": three }] });
        let profile = so(&Profile::default(), &sideways).unwrap();
        let Shelves::Split(split) = profile.pages[0].base(true) else {
            panic!("columns");
        };
        assert_eq!(split.share, 333);
        let refused = |pages: Value| {
            let args = json!({ "pages": pages });
            so(&Profile::default(), &args).unwrap_err()
        };
        let why = refused(json!([{ "show": "all" }, three]));
        assert!(
            why.starts_with("Page 2: has more sections"),
            "{why}"
        );
        refused(json!([]));
        refused(json!([{ "columns": [notes] }]));
        refused(json!([{ "show": "papers" }]));
        refused(json!([{ "title": "What?" }]));
        refused(json!([{ "show": "all", "name": "Letters".repeat(4) }]));
        refused(json!([{ "rows": [notes, { "name": "A", "show": "all" }] }]));
        refused(json!([{ "show": "all", "tag": "Rivers" }]));
        refused(json!([{ "show": "all", "sort": "size" }]));
        refused(json!(vec![notes; PAGES + 1]));
    }

    #[test]
    fn panels_are_arranged_by_the_names_of_their_items() {
        let start = Profile::default();
        let panels = json!([
            { "edge": "left", "items": ["Pen", "Separator", "Eraser"] },
            { "edge": "right", "items": ["previous", "Page", "next"] },
        ]);
        let args = json!({ "panels_of": "pdfs", "panels": panels });
        let profile = so(&start, &args).unwrap();
        assert_eq!(profile.layouts[0].panels[0].items, [1, 14, 3]);
        let names = json!({ "edge": "right", "items": [
            "Previous", "Page", "Next",
        ] });
        assert!(told(&profile).contains(&names.to_string()));
        let mut moved = profile.clone();
        moved.layouts[0].panels[1].place = Some(200);
        let again = so(&moved, &args).unwrap();
        assert_eq!(
            again, moved,
            "a panel stays where it was moved to"
        );
        let back = json!({ "panels_of": "pdfs", "panels": "standard" });
        assert_eq!(so(&profile, &back).unwrap(), start);
        let refused = |kind: &str, panels: &Value| {
            let args = json!({ "panels_of": kind, "panels": panels });
            so(&start, &args).unwrap_err()
        };
        let why = refused("ais", &panels);
        assert!(why.contains("Send"), "{why}");
        let why = refused("epubs", &panels);
        assert!(why.contains("cannot use Pen"), "{why}");
        refused("books", &panels);
        let wrong = json!([{ "edge": "foot", "items": ["Pen"] }]);
        refused("pdfs", &wrong);
        let wrong = json!([{ "edge": "left", "items": ["Hammer"] }]);
        refused("pdfs", &wrong);
    }

    #[test]
    fn a_preset_is_made_changed_and_removed_by_its_name() {
        let given = |items: &[&str]| {
            json!({
                "panels": [{ "edge": "left", "items": items }],
                "preset": "Reading",
            })
        };
        let gone = json!({ "preset": "reading", "panels": "none" });
        let start = Profile::default();
        assert!(so(&start, &gone).is_err(), "there is none");
        let made = so(&start, &given(&["Pen"])).unwrap();
        let other = so(&made, &given(&["Undo"])).unwrap();
        assert_eq!(other.presets.len(), 1, "the same one");
        assert_eq!(other.presets[0].panels[0].items, [8]);
        assert!(told(&other).contains("- \"Reading\": [{"));
        let after = so(&other, &gone).unwrap();
        assert_eq!(after.presets, []);
        let again = so(&after, &given(&["Pen"])).unwrap();
        assert_eq!(
            again.presets[0].id, 4,
            "the first may still be meant"
        );
    }

    /// Any words, but none that begin or end with a space.
    fn words(least: usize) -> impl Strategy<Value = String> {
        vec(any::<char>(), least..40).prop_filter_map("words", move |all| {
            let words: String = all.into_iter().collect();
            let words = words.trim();
            (words.chars().count() >= least).then(|| words.to_owned())
        })
    }

    fn sections() -> impl Strategy<Value = Section> {
        let filter = prop_oneof![
            select(KINDS.to_vec()).prop_map(|(_, root)| Filter::Kind(root)),
            words(1).prop_map(Filter::Tag),
            Just(Filter::Hidden),
            Just(Filter::Spaces),
            Just(Filter::All),
        ];
        let order = select(ORDERS.to_vec());
        (filter, words(0), order, any::<bool>()).prop_map(
            |(filter, title, (_, order), rows)| Section {
                filter,
                title,
                order,
                rows,
            },
        )
    }

    /// Whatever a `size` screen may be divided in.
    fn shelves(size: (i32, i32)) -> impl Strategy<Value = Shelves> {
        let whole = sections().prop_map(Shelves::Section);
        whole
            .prop_recursive(3, 6, 2, |part| {
                let share = SHARES.0..=SHARES.1;
                (part.clone(), part, any::<bool>(), share).prop_map(
                    |(first, second, below, share)| {
                        Shelves::Split(Box::new(Split {
                            second,
                            first,
                            below,
                            share,
                        }))
                    },
                )
            })
            .prop_filter_map("no room", move |mut shelves| {
                shelves
                    .fit(size)
                    .then_some(shelves)
            })
    }

    fn pages() -> impl Strategy<Value = Page> {
        let wide = (SCREEN.1, SCREEN.0);
        let divisions = prop_oneof![
            (shelves(SCREEN), shelves(wide))
                .prop_map(|(up, side)| { Division::Each(up, side) }),
            shelves(wide).prop_map(Division::Sideways),
            shelves(SCREEN).prop_map(Division::Upright),
        ];
        let named = prop_oneof![Just(""), Just("To read")];
        (divisions, named)
            .prop_map(|(division, name)| Page::from(division).called(name))
    }

    /// Panels that hold some of all that documents of kind `root` can use.
    fn panels(root: Root) -> impl Strategy<Value = Vec<Docked>> {
        let items: Vec<u16> = (1..=ITEMS.len() as u16)
            .filter(|code| {
                Listed::of(*code).is_some_and(|item| item.kinds.contains(&root))
            })
            .collect();
        let edges = 0..EDGES.len() as u8;
        let many = 1..items.len();
        let held = subsequence(items, many).prop_shuffle();
        (held, vec(edges, ITEMS.len())).prop_filter_map(
            "not sound",
            move |(items, edges)| {
                let all: BTreeMap<u8, Vec<u16>> = items
                    .into_iter()
                    .zip(edges)
                    .fold(BTreeMap::new(), |mut all, (item, edge)| {
                        all.entry(edge)
                            .or_default()
                            .push(item);
                        all
                    });
                let panels: Vec<Docked> = all
                    .into_iter()
                    .map(|(edge, items)| Docked {
                        place: None,
                        items,
                        edge,
                    })
                    .collect();
                let sends = panels
                    .iter()
                    .flat_map(|panel| &panel.items)
                    .any(|code| ITEMS[usize::from(*code) - 1].name == SEND);
                let sound = check(&panels, Some(root)).is_ok();
                (sound && (sends || root != Root::Session)).then_some(panels)
            },
        )
    }

    proptest! {
        #[test]
        fn a_library_however_divided_is_taken_back_as_it_is_told(
            pages in vec(pages(), 1..=PAGES),
        ) {
            let told: Vec<Value> = pages.iter().map(paged).collect();
            let args = json!({ "pages": told });
            let profile = so(&Profile::default(), &args).unwrap();
            prop_assert_eq!(profile.pages, pages);
        }

        #[test]
        fn panels_however_arranged_are_taken_back_as_they_are_told(
            ((name, root), panels) in select(KINDS.to_vec())
                .prop_flat_map(|kind| (Just(kind), panels(kind.1))),
            preset in words(1),
        ) {
            let told = docked(&panels);
            let args = json!({ "panels_of": name, "panels": told });
            let profile = so(&Profile::default(), &args).unwrap();
            let Piece::Layout(_, held) = profile.piece(Part::Layout(root))
            else {
                panic!("panels");
            };
            prop_assert_eq!(held.as_ref(), Some(&panels));
            let args = json!({ "preset": preset, "panels": told });
            let profile = so(&profile, &args).unwrap();
            prop_assert_eq!(&profile.presets[0].panels, &panels);
        }
    }

    #[test]
    fn what_is_told_of_the_standard_panels_is_taken_back() {
        KINDS
            .into_iter()
            .for_each(|(name, root)| {
                let panels = docked(&standard(root));
                let args = json!({ "panels_of": name, "panels": panels });
                let profile = so(&Profile::default(), &args).unwrap();
                assert_eq!(profile.layouts[0].panels, standard(root));
            });
    }
}
