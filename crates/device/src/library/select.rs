//! # Select Module
//!
//! Multiselect in the library: the selection, and the bar of staged toggles
//! floating at the bottom ("N selected | Hide Lock Tag Space Unload Delete |
//! Done").
//! A toggle shows the desired end state: it starts on only if every selected
//! document already has that state, selecting more resets the starting state of
//! the toggles left untouched, and an untouched toggle changes nothing. Tag
//! opens the card of tags, where each is such a toggle, too, and Space the one
//! of spaces, for one to be chosen that they go to. Unload frees the
//! room a document takes on the tablet, and leaves it in the library and on the
//! server; turned off, it has the document come back. Delete removes it from
//! both, and greys out the other toggles while on. Done applies them all at
//! once, and the floater that follows offers Undo.

use stepanova_core::hash::DocID;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_core::spaces::Spaces;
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

const ACTIONS: [Action; 4] = [
    Action::Hide,
    Action::Lock,
    Action::Unload,
    Action::Delete,
];
const BAR: i32 = 96;
const FLOAT: i32 = 88;

/* ENUMERATIONS */

/// What the bar can do to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Action {
    Delete,
    Unload,
    Hide,
    Lock,
}

/// The widgets of multiselect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    Toggle(Action),
    /// Opens the card of tags.
    Tags,
    /// Opens the card of spaces.
    Space,
    /// Opens the About card, in place of the count for one document.
    About,
    Count,
    Done,
    Undo,
    Bar,
}

/* API STRUCTURES */

/// The documents selected, the tags staged to be put on them all or taken
/// off, the space staged for them to go to, and the toggles staged for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    /// Where they are to go, and the spaces there are to be.
    pub(crate) space: Option<(u16, Spaces)>,
    tags: BTreeMap<String, bool>,
    docs: BTreeSet<DocID>,
    toggles: [Toggle; 4],
}

/// What Done changes: a flag set or cleared everywhere, or left alone, the
/// tags all are to have or lack, and the space they go to.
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
    /// A selection of `doc`, its toggles starting in its state.
    pub(crate) fn new(doc: DocID, catalog: &Catalog) -> Self {
        let mut selection = Self {
            toggles: [Toggle::default(); 4],
            docs: BTreeSet::from([doc]),
            tags: BTreeMap::new(),
            space: None,
        };
        selection.refresh(catalog);
        selection
    }

    /// Whether the toggle for `action` is on.
    #[cfg(test)]
    pub(crate) fn on(&self, action: Action) -> bool {
        self.toggles[slot(action)].on
    }

    /// Whether `doc` is selected.
    pub(crate) fn has(&self, doc: DocID) -> bool {
        self.docs.contains(&doc)
    }

    /// The selected documents.
    pub(crate) fn docs(&self) -> impl Iterator<Item = DocID> + '_ {
        self.docs.iter().copied()
    }

    /// Whether nothing is selected.
    pub(crate) fn empty(&self) -> bool {
        self.docs.is_empty()
    }

    /// Selects `doc`, or deselects it if it was selected.
    pub(crate) fn flip(&mut self, doc: DocID, catalog: &Catalog) {
        if !self.docs.remove(&doc) {
            self.docs.insert(doc);
        }
        self.refresh(catalog);
    }

    /// Lets go of `doc`, which is gone.
    pub(crate) fn lose(&mut self, doc: DocID, catalog: &Catalog) {
        if self.docs.remove(&doc) {
            self.refresh(catalog);
        }
    }

    /// Turns a toggle over, unless Delete greys it out.
    pub(crate) fn tap(&mut self, action: Action) {
        if !self.live(action) {
            return;
        }
        let toggle = &mut self.toggles[slot(action)];
        toggle.on ^= true;
        toggle.touched = true;
    }

    /// Stages tag `tag` to be on every document selected, or on none.
    pub(crate) fn tag(&mut self, tag: String, on: bool) {
        self.tags.insert(tag, on);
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
            self.docs
                .iter()
                .filter_map(|doc| catalog.get(*doc))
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
            delete: change(Action::Delete).unwrap_or(false),
            unload: change(Action::Unload),
            hide: change(Action::Hide),
            lock: change(Action::Lock),
            space: self
                .space
                .as_ref()
                .map(|(id, spaces)| spaces.name(*id).to_owned()),
            tags: self
                .tags
                .iter()
                .map(|(tag, on)| (tag.clone(), *on))
                .collect(),
        }
    }
}

impl Batch {
    /// What the batch did to `count` documents, in words, but for unloading
    /// them; nothing if that is all it did.
    pub(crate) fn summary(&self, count: usize) -> Option<String> {
        let deeds: Vec<String> = match self.delete {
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
        let noun = counted(count);
        (!deeds.is_empty()).then(|| format!("{noun} {}", deeds.join(", ")))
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
    let count = match selection.docs.len() {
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
        let mode = match selection.live(*action) {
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
        mode: match selection.live(Action::Hide) {
            true => Mode::Toggle(!selection.tags.is_empty()),
            false => Mode::Greyed,
        },
    };
    let space = Slot::Word {
        text: "Space".into(),
        id: Id::Space,
        kind: BODY,
        mode: match selection.live(Action::Hide) {
            true => Mode::Toggle(selection.space.is_some()),
            false => Mode::Greyed,
        },
    };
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
        .chain([tag, space])
        .chain(toggles)
        .chain([Slot::Rule, done])
        .collect();
    widget::floater(scene, Id::Bar, size, BAR, &slots);
}

/// Adds the floater that reports what Done did and offers Undo.
pub(crate) fn undo(scene: &mut Scene<Id>, size: (i32, i32), summary: &str) {
    let slots = [
        Slot::Word {
            text: summary.to_owned(),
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
    ];
    widget::floater(scene, Id::Bar, size, FLOAT, &slots);
}

/* Utilities for Selection */

impl Selection {
    fn live(&self, action: Action) -> bool {
        action == Action::Delete || !self.toggles[slot(Action::Delete)].on
    }

    /// Has the toggles left untouched show what the documents selected are.
    pub(crate) fn refresh(&mut self, catalog: &Catalog) {
        let all = |flag: fn(&Meta) -> bool| {
            self.docs
                .iter()
                .all(|doc| catalog.get(*doc).is_some_and(flag))
        };
        let starts = [
            all(|m| m.hidden),
            all(|m| m.locked),
            all(|m| m.home == Home::Server),
            false,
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
            Action::Delete => "Delete",
            Action::Unload => "Unload",
            Action::Hide => "Hide",
            Action::Lock => "Lock",
        }
    }
}

fn slot(action: Action) -> usize {
    match action {
        Action::Delete => 3,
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
        let mut sel = Selection::new(entries[0].0, &catalog);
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
        sel.flip(entries[1].0, &catalog);
        assert!(!sel.toggles[slot(Action::Lock)].on);
        assert_eq!(sel.batch().hide, Some(true));
        assert_eq!(sel.batch().lock, None);
    }

    #[test]
    fn delete_greys_out_the_rest() {
        let entries = [entry(1, false, false)];
        let catalog = Catalog::new(entries.to_vec());
        let mut sel = Selection::new(entries[0].0, &catalog);
        sel.tap(Action::Delete);
        sel.tap(Action::Lock);
        let batch = sel.batch();
        assert!(batch.delete && batch.lock.is_none());
        assert_eq!(
            batch.summary(1).as_deref(),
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
        let summary = batch.summary(3);
        let says = "3 documents hidden, unlocked";
        assert_eq!(summary.as_deref(), Some(says));
    }

    #[test]
    fn a_tag_is_on_only_if_every_document_selected_has_it() {
        let mut entries = [entry(1, false, false), entry(2, false, false)];
        entries[0].1.work.tags = vec!["Rivers".into(), "Seas".into()];
        entries[1].1.work.tags = vec!["seas".into()];
        let catalog = Catalog::new(entries.to_vec());
        let mut sel = Selection::new(entries[0].0, &catalog);
        sel.flip(entries[1].0, &catalog);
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
        sel.tag("Seas".into(), false);
        sel.tag("Lakes".into(), true);
        sel.tag("Rivers".into(), true);
        assert_eq!(
            tags(&sel),
            [
                is("Lakes", true),
                is("Rivers", true),
                is("Seas", false)
            ]
        );
        assert_eq!(
            sel.batch().summary(2).as_deref(),
            Some("2 documents tagged with 2 tags, untagged “Seas”")
        );
    }

    #[test]
    fn the_bar_floats_at_the_bottom_centre() {
        let entries = [entry(1, false, false)];
        let catalog = Catalog::new(entries.to_vec());
        let sel = Selection::new(entries[0].0, &catalog);
        let mut scene: Scene<Id> = Scene::new();
        bar(&mut scene, (1620, 2160), &sel);
        assert_eq!(scene.hit(Point::new(810, 2050)), Some(Id::Bar));
        let hits: Vec<Id> = (0..1620)
            .step_by(4)
            .filter_map(|x| scene.hit(Point::new(x, 2092)))
            .collect();
        assert!(hits.contains(&Id::Toggle(Action::Delete)));
        assert!(hits.contains(&Id::Done));
    }
}
