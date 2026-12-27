//! # Select Module
//!
//! Multiselect in the library: the selection, of documents and of spaces, and
//! the bar of what can be done with it, floating at the bottom ("N selected |
//! Hide Lock Tag Unload | Delete Move Space | Done"): toggles, that wait for
//! Done, and what is done at once.
//! A toggle shows the desired end state: it starts on only if every selected
//! document already has that state, selecting more resets the starting state of
//! the toggles left untouched, and an untouched toggle changes nothing. Tag
//! opens the card of tags, where each is such a toggle, too. Unload frees the
//! room a document takes on the tablet, and leaves it in the library and on the
//! server; turned off, it has the document come back. Delete removes it from
//! both, whatever the toggles say; a space goes, and what is in it is in the
//! one around it. Spaces can only be deleted and moved. Move opens the map of
//! spaces, for one to be tapped, and Space puts it all in a new one here. Each
//! of the three ends the multiselect as Done does, which applies the toggles
//! all at once, and the floater that follows offers Undo.

use stepanova_core::hash::DocID;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::widget;
use stepanova_ui::widget::Mode;
use stepanova_ui::widget::Slot;

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::hash::Hash;

use crate::library::catalog::Catalog;

/* CONSTANTS */

const ACTIONS: [Action; 3] = [Action::Hide, Action::Lock, Action::Unload];
const BAR: i32 = 96;
const FLOAT: i32 = 88;
/// How far from the sides of the screen the floater stays.
const ASIDE: i32 = 40;

/* ENUMERATIONS */

/// Something in the library that can be selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Thing {
    /// The space with this id.
    Space(u16),
    Doc(DocID),
}

/// What the bar has a toggle for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Action {
    Unload,
    Hide,
    Lock,
}

/// The widgets of multiselect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    Toggle(Action),
    /// Deletes it all.
    Delete,
    /// Opens the card of tags.
    Tags,
    /// Puts it all in a new space.
    Space,
    /// Opens the map, to move it.
    Move,
    /// Opens the About card, in place of the count for one thing.
    About,
    Count,
    Done,
    Undo,
    Bar,
}

/* API STRUCTURES */

/// What is selected, the tags staged to be put on all of it or taken off, and
/// the toggles staged for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Selection {
    things: BTreeSet<Thing>,
    tags: BTreeMap<String, bool>,
    toggles: [Toggle; 3],
}

/// What Done changes: a flag set or cleared everywhere, or left alone, the
/// tags all are to have or lack, and what the space is called it all goes to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Batch {
    pub(crate) tags: Vec<(String, bool)>,
    pub(crate) space: Option<String>,
    pub(crate) unload: Option<bool>,
    pub(crate) hide: Option<bool>,
    pub(crate) lock: Option<bool>,
    pub(crate) delete: bool,
}

/* STRUCTURES */

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Toggle {
    touched: bool,
    on: bool,
}

/* IMPLEMENTATIONS */

impl Selection {
    /// A selection of `thing`, its toggles starting in its state.
    pub(crate) fn new(thing: Thing, catalog: &Catalog) -> Self {
        let mut selection = Self {
            things: BTreeSet::from([thing]),
            ..Self::default()
        };
        selection.refresh(catalog);
        selection
    }

    /// Whether the toggle for `action` is on.
    #[cfg(test)]
    pub(crate) fn on(&self, action: Action) -> bool {
        self.toggles[slot(action)].on
    }

    /// Whether `thing` is selected.
    pub(crate) fn has(&self, thing: Thing) -> bool {
        self.things.contains(&thing)
    }

    /// The selected documents.
    pub(crate) fn docs(&self) -> impl Iterator<Item = DocID> + '_ {
        self.things
            .iter()
            .filter_map(|thing| match thing {
                Thing::Doc(doc) => Some(*doc),
                Thing::Space(_) => None,
            })
    }

    /// The selected spaces.
    pub(crate) fn spaces(&self) -> impl Iterator<Item = u16> + '_ {
        self.things
            .iter()
            .filter_map(|thing| match thing {
                Thing::Space(id) => Some(*id),
                Thing::Doc(_) => None,
            })
    }

    /// What is selected, if it is one thing.
    pub(crate) fn single(&self) -> Option<Thing> {
        let alone = self.things.len() == 1;
        self.things
            .first()
            .copied()
            .filter(|_| alone)
    }

    /// Whether nothing is selected.
    pub(crate) fn empty(&self) -> bool {
        self.things.is_empty()
    }

    /// Selects `thing`, or deselects it if it was selected.
    pub(crate) fn flip(&mut self, thing: Thing, catalog: &Catalog) {
        if !self.things.remove(&thing) {
            self.things.insert(thing);
        }
        self.refresh(catalog);
    }

    /// Lets go of what is not `there`.
    pub(crate) fn keep(
        &mut self,
        there: impl Fn(Thing) -> bool,
        catalog: &Catalog,
    ) {
        let before = self.things.len();
        self.things
            .retain(|thing| there(*thing));
        if self.things.len() < before {
            self.refresh(catalog);
        }
    }

    /// Turns the toggle of `action` over, unless it is greyed out.
    pub(crate) fn tap(&mut self, action: Action) {
        if !self.live() {
            return;
        }
        let toggle = &mut self.toggles[slot(action)];
        toggle.on ^= true;
        toggle.touched = true;
    }

    /// Stages tag `tag` to be on every document of `catalog` selected, or on
    /// none, unless that is how they are.
    pub(crate) fn tag(&mut self, tag: String, on: bool, catalog: &Catalog) {
        let is = self
            .docs()
            .filter_map(|doc| catalog.get(doc))
            .all(|meta| meta.work.tagged(&tag).is_some() == on);
        match is {
            true => self.tags.remove(&tag),
            false => self.tags.insert(tag, on),
        };
    }

    /// The tags of `catalog`, each with whether all the documents selected
    /// have it, or would once Done is tapped.
    pub(crate) fn tags(&self, catalog: &Catalog) -> Vec<(String, bool)> {
        let known = catalog.tags();
        let new = self
            .tags
            .keys()
            .filter(|tag| !known.contains(tag))
            .cloned()
            .collect::<Vec<String>>();
        let all = |tag: &String| {
            self.docs()
                .filter_map(|doc| catalog.get(doc))
                .all(|meta| meta.work.tagged(tag).is_some())
        };
        new.into_iter()
            .chain(known)
            .map(|tag| {
                let on = self.tags.get(&tag).copied();
                let on = on.unwrap_or_else(|| all(&tag));
                (tag, on)
            })
            .collect()
    }

    /// What Done would change.
    pub(crate) fn batch(&self) -> Batch {
        let change = |action| {
            let toggle = self.toggles[slot(action)];
            toggle.touched.then_some(toggle.on)
        };
        Batch {
            delete: false,
            unload: change(Action::Unload),
            hide: change(Action::Hide),
            lock: change(Action::Lock),
            space: None,
            tags: self
                .tags
                .iter()
                .map(|(tag, on)| (tag.clone(), *on))
                .collect(),
        }
    }
}

impl Batch {
    /// What the batch did to `what`, in words, but for unloading it; nothing
    /// if that is all it did. A document deleted is gone everywhere, which a
    /// space, whose documents are not, is not said to be.
    pub(crate) fn summary(&self, what: &str, spaces: bool) -> Option<String> {
        let deeds: Vec<String> = match self.delete {
            true if spaces => vec!["deleted".into()],
            true => vec!["deleted everywhere".into()],
            false => [
                self.hide
                    .map(|on| if on { "hidden" } else { "unhidden" })
                    .map(str::to_owned),
                self.lock
                    .map(|on| if on { "locked" } else { "unlocked" })
                    .map(str::to_owned),
                self.labelled("tagged", true),
                self.labelled("untagged", false),
                self.space
                    .as_ref()
                    .map(|space| format!("moved to \u{201c}{space}\u{201d}")),
            ]
            .into_iter()
            .flatten()
            .collect(),
        };
        (!deeds.is_empty()).then(|| format!("{what} {}", deeds.join(", ")))
    }
}

/* Utilities for Batch */

impl Batch {
    /// That documents were `done`, as "tagged", with the tags put on them,
    /// if `on`, or taken off: by their names if they are few.
    fn labelled(&self, done: &str, on: bool) -> Option<String> {
        let tags: Vec<&str> = self
            .tags
            .iter()
            .filter(|(_, is)| *is == on)
            .map(|(tag, _)| &**tag)
            .collect();
        match tags[..] {
            [] => None,
            [tag] => Some(format!("{done} \u{201c}{tag}\u{201d}")),
            _ => Some(format!("{done} with {} tags", tags.len())),
        }
    }
}

/// `count` documents, in words.
pub(crate) fn counted(count: usize) -> String {
    match count {
        1 => "1 document".to_owned(),
        n => format!("{n} documents"),
    }
}

/// Adds the multiselect bar on a `size` screen.
pub(crate) fn bar(
    scene: &mut Scene<Id>,
    size: (i32, i32),
    selection: &Selection,
) {
    let count = match selection.things.len() {
        1 => Slot::Word {
            text: "About".into(),
            id: Id::About,
            mode: Mode::Button,
            kind: BODY,
        },
        n => Slot::Word {
            text: format!("{n} selected"),
            id: Id::Count,
            kind: BODY_STRONG,
            mode: Mode::Label,
        },
    };
    let mut toggles = ACTIONS.iter().map(|action| {
        let toggle = selection.toggles[slot(*action)];
        let mode = match selection.live() {
            true => Mode::Toggle(toggle.on),
            false => Mode::Greyed,
        };
        Slot::Word {
            text: action.word().to_owned(),
            id: Id::Toggle(*action),
            kind: BODY,
            mode,
        }
    });
    let tag = Slot::Word {
        text: "Tag".into(),
        id: Id::Tags,
        kind: BODY,
        mode: match selection.live() {
            true => Mode::Toggle(!selection.tags.is_empty()),
            false => Mode::Greyed,
        },
    };
    let deeds = [
        ("Delete", Id::Delete),
        ("Move", Id::Move),
        ("Space", Id::Space),
    ];
    let deeds = deeds.map(|(word, id)| Slot::Word {
        mode: Mode::Button,
        text: word.into(),
        kind: BODY,
        id,
    });
    let done = Slot::Word {
        text: "Done".into(),
        id: Id::Done,
        mode: Mode::Button,
        kind: BODY_STRONG,
    };
    let flags: Vec<Slot<Id>> = toggles.by_ref().take(2).collect();
    let slots: Vec<Slot<Id>> = [count, Slot::Rule]
        .into_iter()
        .chain(flags)
        .chain([tag])
        .chain(toggles)
        .chain([Slot::Rule])
        .chain(deeds)
        .chain([Slot::Rule, done])
        .collect();
    widget::floater(scene, Id::Bar, size, BAR, &slots);
}

/// Adds the floater that reports what Done did, as far as there is room for
/// that, and offers Undo.
pub(crate) fn undo(scene: &mut Scene<Id>, size: (i32, i32), summary: &str) {
    let slots = |text: String| {
        [
            Slot::Word {
                text,
                mode: Mode::Label,
                id: Id::Bar,
                kind: BODY,
            },
            Slot::Rule,
            Slot::Word {
                text: "Undo".into(),
                mode: Mode::Button,
                id: Id::Undo,
                kind: BODY_STRONG,
            },
        ]
    };
    let room = size.0 - 2 * ASIDE - widget::wide(&slots(String::new()));
    let summary = widget::fitted(summary, BODY, room).unwrap_or_default();
    widget::floater(scene, Id::Bar, size, FLOAT, &slots(summary));
}

/* Utilities for Selection */

impl Selection {
    /// Whether its toggles can be turned over.
    fn live(&self) -> bool {
        self.spaces().next().is_none()
    }

    /// Has the toggles left untouched show what the documents selected are.
    pub(crate) fn refresh(&mut self, catalog: &Catalog) {
        let all = |flag: fn(&Meta) -> bool| {
            self.docs()
                .all(|doc| catalog.get(doc).is_some_and(flag))
        };
        let starts = [
            all(|m| m.hidden),
            all(|m| m.locked),
            all(|m| m.home == Home::Server),
        ];
        self.toggles
            .iter_mut()
            .zip(starts)
            .filter(|(toggle, _)| !toggle.touched)
            .for_each(|(toggle, start)| toggle.on = start);
    }
}

impl Action {
    fn word(self) -> &'static str {
        match self {
            Action::Unload => "Unload",
            Action::Hide => "Hide",
            Action::Lock => "Lock",
        }
    }
}

fn slot(action: Action) -> usize {
    match action {
        Action::Unload => 2,
        Action::Hide => 0,
        Action::Lock => 1,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::version::Stamp;
    use stepanova_ui::geom::Point;
    use stepanova_ui::scene::Node;

    fn entry(n: u8, hidden: bool, locked: bool) -> (DocID, Meta) {
        let meta = Meta {
            hidden,
            locked,
            ..Meta::new(format!("Note {n}"), Stamp(0))
        };
        (DocID::new([n; 16]), meta)
    }

    #[test]
    fn toggles_start_in_the_state_every_selected_document_shares() {
        let entries = [entry(1, false, true), entry(2, false, false)];
        let catalog = Catalog::new(entries.to_vec());
        let mut sel = Selection::new(Thing::Doc(entries[0].0), &catalog);
        assert_eq!(
            sel.batch(),
            Batch {
                tags: Vec::new(),
                space: None,
                hide: None,
                lock: None,
                unload: None,
                delete: false
            }
        );
        assert!(sel.toggles[slot(Action::Lock)].on);
        sel.tap(Action::Hide);
        sel.flip(Thing::Doc(entries[1].0), &catalog);
        assert!(!sel.toggles[slot(Action::Lock)].on);
        assert_eq!(sel.batch().hide, Some(true));
        assert_eq!(sel.batch().lock, None);
    }

    #[test]
    fn what_is_deleted_is_said_to_be_so_and_nothing_else() {
        let batch = Batch {
            lock: Some(true),
            delete: true,
            ..Batch::default()
        };
        assert_eq!(
            batch
                .summary("1 document", false)
                .as_deref(),
            Some("1 document deleted everywhere")
        );
    }

    #[test]
    fn summaries_name_what_changed() {
        let batch = Batch {
            hide: Some(true),
            lock: Some(false),
            ..Batch::default()
        };
        let summary = batch.summary("3 documents", false);
        let says = "3 documents hidden, unlocked";
        assert_eq!(summary.as_deref(), Some(says));
    }

    #[test]
    fn a_tag_is_on_only_if_every_document_selected_has_it() {
        let mut entries = [entry(1, false, false), entry(2, false, false)];
        entries[0].1.work.tags = vec!["Rivers".into(), "Seas".into()];
        entries[1].1.work.tags = vec!["seas".into()];
        let catalog = Catalog::new(entries.to_vec());
        let mut sel = Selection::new(Thing::Doc(entries[0].0), &catalog);
        sel.flip(Thing::Doc(entries[1].0), &catalog);
        let tags = |sel: &Selection| {
            let mut tags = sel.tags(&catalog);
            tags.sort();
            tags
        };
        let is = |tag: &str, on| (tag.to_owned(), on);
        assert_eq!(
            tags(&sel),
            [is("Rivers", false), is("Seas", true)]
        );
        sel.tag("Seas".into(), false, &catalog);
        sel.tag("Lakes".into(), true, &catalog);
        sel.tag("Rivers".into(), true, &catalog);
        assert_eq!(
            tags(&sel),
            [
                is("Lakes", true),
                is("Rivers", true),
                is("Seas", false)
            ]
        );
        assert_eq!(
            sel.batch()
                .summary("2 documents", false)
                .as_deref(),
            Some("2 documents tagged with 2 tags, untagged “Seas”")
        );
        sel.tag("Seas".into(), true, &catalog);
        assert_eq!(sel.batch().tags.len(), 2, "as it was");
    }

    #[test]
    fn undo_is_on_the_screen_whatever_was_done() {
        let summary = format!("Tagged “{}”", "reading ".repeat(30));
        [(1620, 2160), (2160, 1620)]
            .into_iter()
            .for_each(|size| {
                let mut scene: Scene<Id> = Scene::new();
                undo(&mut scene, size, &summary);
                let edge = |id| {
                    let mine = |node: &&Node<Id>| node.id == id;
                    let nodes = scene.nodes();
                    let last = nodes.iter().rev().find(mine);
                    last.unwrap()
                        .area
                        .bounds()
                        .unwrap()
                };
                assert!(edge(Id::Bar).0 >= 0);
                assert!(edge(Id::Undo).2 <= size.0);
            });
    }

    #[test]
    fn the_bar_floats_at_the_bottom_centre() {
        let entries = [entry(1, false, false)];
        let catalog = Catalog::new(entries.to_vec());
        let sel = Selection::new(Thing::Doc(entries[0].0), &catalog);
        let mut scene: Scene<Id> = Scene::new();
        bar(&mut scene, (1620, 2160), &sel);
        assert_eq!(scene.hit(Point::new(810, 2050)), Some(Id::Bar));
        let hits: Vec<Id> = (0..1620)
            .step_by(4)
            .filter_map(|x| scene.hit(Point::new(x, 2092)))
            .collect();
        assert!(hits.contains(&Id::Delete));
        assert!(hits.contains(&Id::Done));
        assert!(hits.contains(&Id::Move) && hits.contains(&Id::Space));
        let kept = scene.nodes().iter().all(|node| {
            node.area
                .bounds()
                .is_none_or(|b| b.0 > 0)
        });
        assert!(kept, "all of it is on the screen");
    }
}
