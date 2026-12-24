//! # Panels Module
//!
//! What a document's panels may hold: every item, by the code presets and
//! layouts keep it as, with what it is called and the kinds of document
//! that can use it. The device draws them, and the server tells the agent
//! of them. An arrangement the person did not make on the device is
//! checked before it is shown or used; one that is kept already never is,
//! as a newer build may have written it.

use thiserror::Error;

use crate::meta::Root;
use crate::profile::Docked;

/* CONSTANTS */

/// The edges a panel docks to, each at its code.
pub const EDGES: [&str; 3] = ["left", "right", "top"];
/// Every item, in the order of their codes, which begin at 1. A code never
/// changes, and is never another's, so new ones go last.
pub const ITEMS: [Listed; 21] = [
    Listed::new("Pen", &[Root::Canvas, Root::Session, Root::Pdf]),
    Listed::new("Highlighter", &ALL),
    Listed::new("Eraser", &ALL),
    Listed::new("Paste", &[Root::Canvas, Root::Session, Root::Pdf]),
    Listed::new("Lasso", &ALL),
    Listed::new("Rectangle", &ALL),
    Listed::new("Cutoff", &[Root::Session]),
    Listed::new("Undo", &ALL),
    Listed::new("Redo", &ALL),
    Listed::new("Versions", &ALL),
    Listed::new("Send", &[Root::Session]),
    Listed::new("Outline", &[Root::Epub, Root::Pdf]),
    Listed::new("Page", &PAGED),
    Listed::new("Separator", &ALL),
    Listed::new("First", &PAGED),
    Listed::new("Previous", &PAGED),
    Listed::new("Next", &PAGED),
    Listed::new("Last", &PAGED),
    Listed::new("Previous document", &ALL),
    Listed::new("Recent documents", &ALL),
    Listed::new("Typography", &[Root::Epub]),
];
/// The code of the separator, the only item there may be several of.
pub const RULE: u16 = 14;
/// The most items a panel may have, so that it stays on the screen,
/// however that is turned, and off the status indicator, with a tool's
/// parameters open, or a place between every two items.
pub const LONGEST: usize = 11;
/// How finely a panel's place along its edge is kept.
pub const PARTS: u16 = 1000;
/// The code of the left edge.
pub const LEFT: u8 = 0;
/// The code of the right edge.
pub const RIGHT: u8 = 1;
/// The code of the top edge.
pub const TOP: u8 = 2;

const ALL: [Root; 4] = [Root::Session, Root::Canvas, Root::Epub, Root::Pdf];
/// The kinds with pages, or turns, to go through.
const PAGED: [Root; 3] = [Root::Session, Root::Epub, Root::Pdf];

/* ENUMERATIONS */

/// Why an arrangement of panels cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum Flaw {
    /// Documents of its kind cannot use the item of this name.
    #[error("documents of this kind cannot use {0}")]
    Unsuited(&'static str),
    /// It has the item of this name twice.
    #[error("{0} is there twice")]
    Twice(&'static str),
    /// Two of its panels dock to the edge of this name.
    #[error("two panels are on the {0} edge")]
    Shared(&'static str),
    /// The panel on the edge of this name has more than [`LONGEST`] items.
    #[error("the {0} panel has over {LONGEST} items")]
    Long(&'static str),
    /// The panel on the edge of this name has none.
    #[error("the {0} panel has no items")]
    Bare(&'static str),
    /// No item has this code.
    #[error("there is no item {0}")]
    Unknown(u16),
    /// No edge has this code.
    #[error("there is no edge {0}")]
    Edge(u8),
    /// A panel is placed past the end of its edge.
    #[error("a panel is placed past the end of its edge")]
    Place,
    /// It has no panel.
    #[error("there is no panel")]
    Empty,
}

/* API STRUCTURES */

/// An item a panel may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The kinds of document that can use it.
    pub kinds: &'static [Root],
    /// What it is called.
    pub name: &'static str,
}

/* IMPLEMENTATIONS */

impl Listed {
    const fn new(name: &'static str, kinds: &'static [Root]) -> Self {
        Self { kinds, name }
    }

    /// The item with code `code`, if there is one.
    pub fn of(code: u16) -> Option<&'static Listed> {
        let at = usize::from(code).checked_sub(1)?;
        ITEMS.get(at)
    }
}

/* Utilities for arrangements */

/// The panels documents of kind `root` have until the person arranges them
/// otherwise: the tools on the left, what changes a document at the top,
/// and what goes through it on the right.
pub fn standard(root: Root) -> Vec<Docked> {
    let tools: &[u16] = match root {
        Root::Session | Root::Canvas | Root::Pdf => &[1, 2, 3, 4],
        Root::Epub => &[2, 3],
    };
    let own: &[u16] = match root {
        Root::Epub => &[15, 16, 13, 17, 18, RULE, 12, 21],
        Root::Session => &[7, 11, RULE, 15, 16, 13, 17, 18],
        Root::Pdf => &[15, 16, 13, 17, 18, RULE, 12],
        Root::Canvas => &[],
    };
    [
        (LEFT, tools),
        (TOP, &[19, RULE, 8, 9, 5, 6, 10]),
        (RIGHT, own),
    ]
    .into_iter()
    .filter(|(_, items)| !items.is_empty())
    .map(|(edge, items)| Docked {
        items: items.to_vec(),
        place: None,
        edge,
    })
    .collect()
}

/// Checks `panels`, arranged for documents of kind `root`, or, if none, of
/// any: the first thing that is wrong with them, if anything is.
pub fn check(panels: &[Docked], root: Option<Root>) -> Result<(), Flaw> {
    if panels.is_empty() {
        return Err(Flaw::Empty);
    }
    panels
        .iter()
        .enumerate()
        .try_for_each(|(n, panel)| sound(panel, &panels[..n]))?;
    let items: Vec<u16> = panels
        .iter()
        .flat_map(|panel| panel.items.iter().copied())
        .collect();
    items
        .iter()
        .enumerate()
        .try_for_each(|(n, code)| {
            let item = Listed::of(*code).ok_or(Flaw::Unknown(*code))?;
            let suits = root.is_none_or(|root| item.kinds.contains(&root));
            if !suits {
                return Err(Flaw::Unsuited(item.name));
            }
            match *code != RULE && items[..n].contains(code) {
                true => Err(Flaw::Twice(item.name)),
                false => Ok(()),
            }
        })
}

/// Checks where `panel` is, after those `before` it, and how much it holds.
fn sound(panel: &Docked, before: &[Docked]) -> Result<(), Flaw> {
    let edge = EDGES
        .get(usize::from(panel.edge))
        .copied()
        .ok_or(Flaw::Edge(panel.edge))?;
    let shared = before
        .iter()
        .any(|there| there.edge == panel.edge);
    match panel.items.len() {
        _ if shared => Err(Flaw::Shared(edge)),
        0 => Err(Flaw::Bare(edge)),
        long if long > LONGEST => Err(Flaw::Long(edge)),
        _ if panel.place > Some(PARTS) => Err(Flaw::Place),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn panel(edge: u8, items: &[u16]) -> Docked {
        Docked {
            items: items.to_vec(),
            place: None,
            edge,
        }
    }

    #[test]
    fn an_arrangement_is_held_to_what_the_screen_can_show() {
        let good = [
            panel(0, &[1, 2, RULE, 3, RULE, 4]),
            panel(2, &[8, 9]),
        ];
        assert_eq!(check(&good, None), Ok(()));
        assert_eq!(check(&good, Some(Root::Canvas)), Ok(()));
        let long = vec![RULE; LONGEST + 1];
        let past = Docked {
            place: Some(PARTS + 1),
            ..panel(1, &[8])
        };
        let wrong = [
            (vec![], Flaw::Empty),
            (vec![panel(3, &[1])], Flaw::Edge(3)),
            (vec![panel(1, &[])], Flaw::Bare("right")),
            (vec![panel(2, &long)], Flaw::Long("top")),
            (vec![past], Flaw::Place),
            (vec![panel(0, &[0])], Flaw::Unknown(0)),
            (vec![panel(0, &[22])], Flaw::Unknown(22)),
            (vec![panel(0, &[8, 9, 8])], Flaw::Twice("Undo")),
            (
                vec![panel(0, &[8]), panel(0, &[9])],
                Flaw::Shared("left"),
            ),
            (
                vec![panel(0, &[8]), panel(1, &[8])],
                Flaw::Twice("Undo"),
            ),
        ];
        wrong
            .into_iter()
            .for_each(|(panels, flaw)| {
                assert_eq!(check(&panels, None), Err(flaw));
            });
    }

    #[test]
    fn the_standard_panels_are_sound() {
        ALL.into_iter().for_each(|root| {
            assert_eq!(check(&standard(root), Some(root)), Ok(()));
        });
    }

    #[test]
    fn an_item_goes_only_where_its_kind_of_document_can_use_it() {
        let send = [panel(1, &[11])];
        assert_eq!(
            check(&send, None),
            Ok(()),
            "for documents of any kind"
        );
        assert_eq!(check(&send, Some(Root::Session)), Ok(()));
        let flaw = check(&send, Some(Root::Pdf)).unwrap_err();
        assert_eq!(flaw, Flaw::Unsuited("Send"));
        assert_eq!(
            flaw.to_string(),
            "documents of this kind cannot use Send"
        );
    }
}
