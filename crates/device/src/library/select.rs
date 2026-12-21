//! # Select Module
//!
//! Multiselect in the library: the selection, and the bar of staged toggles
//! floating at the bottom ("N selected | Hide Lock Delete | Done"). A toggle
//! shows the desired end state: it starts on only if every selected document
//! already has that state, selecting more resets the starting state of the
//! toggles left untouched, and an untouched toggle changes nothing. Delete
//! greys out the other toggles while on. Done applies them all at once, and
//! the floater that follows offers Undo.

use stepanova_core::hash::DocID;
use stepanova_core::meta::Meta;

use std::collections::BTreeSet;
use std::hash::Hash;

use crate::library::catalog::Catalog;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::widget;
use crate::ui::widget::Mode;
use crate::ui::widget::Slot;

/* CONSTANTS */

const ACTIONS: [Action; 3] = [Action::Hide, Action::Lock, Action::Delete];
const BAR: i32 = 96;
const FLOAT: i32 = 88;

/* ENUMERATIONS */

/// What the bar can do to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Action {
    Delete,
    Hide,
    Lock,
}

/// The widgets of multiselect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    Toggle(Action),
    /// Opens the About card, in place of the count for one document.
    About,
    Count,
    Done,
    Undo,
    Bar,
}

/* API STRUCTURES */

/// The documents selected, and the toggles staged for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    docs: BTreeSet<DocID>,
    toggles: [Toggle; 3],
}

/// What Done changes: a flag set or cleared everywhere, or left alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Batch {
    pub(crate) hide: Option<bool>,
    pub(crate) lock: Option<bool>,
    pub(crate) delete: bool,
}

/* STRUCTURES */

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Toggle {
    touched: bool,
    start: bool,
    on: bool,
}

/* IMPLEMENTATIONS */

impl Selection {
    /// A selection of `doc`, its toggles starting in its state.
    pub(crate) fn new(doc: DocID, catalog: &Catalog) -> Self {
        let mut selection = Self {
            toggles: [Toggle::default(); 3],
            docs: BTreeSet::from([doc]),
        };
        selection.refresh(catalog);
        selection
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

    /// Turns a toggle over, unless Delete greys it out.
    pub(crate) fn tap(&mut self, action: Action) {
        if !self.live(action) {
            return;
        }
        let toggle = &mut self.toggles[slot(action)];
        toggle.on ^= true;
        toggle.touched = true;
    }

    /// What Done would change.
    pub(crate) fn batch(&self) -> Batch {
        let change = |action| {
            let toggle = self.toggles[slot(action)];
            toggle.touched.then_some(toggle.on)
        };
        Batch {
            delete: change(Action::Delete).unwrap_or(false),
            hide: change(Action::Hide),
            lock: change(Action::Lock),
        }
    }
}

impl Batch {
    /// What the batch did to `count` documents, in words.
    pub(crate) fn summary(&self, count: usize) -> String {
        let noun = match count {
            1 => "1 document".to_owned(),
            n => format!("{n} documents"),
        };
        let deeds: Vec<&str> = match self.delete {
            true => vec!["deleted"],
            false => [
                self.hide
                    .map(|on| if on { "hidden" } else { "unhidden" }),
                self.lock
                    .map(|on| if on { "locked" } else { "unlocked" }),
            ]
            .into_iter()
            .flatten()
            .collect(),
        };
        match deeds.is_empty() {
            true => format!("{noun} unchanged"),
            false => format!("{noun} {}", deeds.join(", ")),
        }
    }
}

/// Adds the multiselect bar on a `size` screen.
pub(crate) fn bar<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    selection: &Selection,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let count = match selection.docs.len() {
        1 => Slot::Word {
            text: "About".into(),
            id: Id::About.into(),
            mode: Mode::Button,
            kind: BODY,
        },
        n => Slot::Word {
            text: format!("{n} selected"),
            id: Id::Count.into(),
            kind: BODY_STRONG,
            mode: Mode::Label,
        },
    };
    let toggles = ACTIONS.iter().map(|action| {
        let toggle = selection.toggles[slot(*action)];
        let mode = match selection.live(*action) {
            true => Mode::Toggle(toggle.on),
            false => Mode::Greyed,
        };
        Slot::Word {
            text: action.word().to_owned(),
            id: Id::Toggle(*action).into(),
            kind: BODY,
            mode,
        }
    });
    let done = Slot::Word {
        text: "Done".into(),
        id: Id::Done.into(),
        mode: Mode::Button,
        kind: BODY_STRONG,
    };
    let slots: Vec<Slot<I>> = [count, Slot::Rule]
        .into_iter()
        .chain(toggles)
        .chain([Slot::Rule, done])
        .collect();
    widget::floater(scene, Id::Bar.into(), size, BAR, &slots);
}

/// Adds the floater that reports what Done did and offers Undo.
pub(crate) fn undo<I>(scene: &mut Scene<I>, size: (i32, i32), summary: &str)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let slots = [
        Slot::Word {
            text: summary.to_owned(),
            mode: Mode::Label,
            id: Id::Bar.into(),
            kind: BODY,
        },
        Slot::Rule,
        Slot::Word {
            text: "Undo".into(),
            mode: Mode::Button,
            id: Id::Undo.into(),
            kind: BODY_STRONG,
        },
    ];
    widget::floater(scene, Id::Bar.into(), size, FLOAT, &slots);
}

/* Utilities for Selection */

impl Selection {
    fn live(&self, action: Action) -> bool {
        action == Action::Delete || !self.toggles[slot(Action::Delete)].on
    }

    fn refresh(&mut self, catalog: &Catalog) {
        let all = |flag: fn(&Meta) -> bool| {
            self.docs
                .iter()
                .all(|doc| catalog.get(*doc).is_some_and(flag))
        };
        let starts = [all(|m| m.hidden), all(|m| m.locked), false];
        self.toggles
            .iter_mut()
            .zip(starts)
            .filter(|(toggle, _)| !toggle.touched)
            .for_each(|(toggle, start)| {
                toggle.start = start;
                toggle.on = start;
            });
    }
}

impl Action {
    fn word(self) -> &'static str {
        match self {
            Action::Delete => "Delete",
            Action::Hide => "Hide",
            Action::Lock => "Lock",
        }
    }
}

fn slot(action: Action) -> usize {
    match action {
        Action::Delete => 2,
        Action::Hide => 0,
        Action::Lock => 1,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::meta::Root;

    use stepanova_core::codec::Ext;

    use stepanova_core::version::Stamp;

    use crate::ui::geom::Point;

    fn entry(n: u8, hidden: bool, locked: bool) -> (DocID, Meta) {
        let meta = Meta {
            title: format!("Note {n}"),
            ext: Ext::default(),
            synced: None,
            root: Root::Canvas,
            links: Vec::new(),
            mints: Vec::new(),
            created: Stamp(0),
            opened: Stamp(0),
            pages: None,
            last: None,
            hidden,
            locked,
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
                hide: None,
                lock: None,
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
        assert_eq!(batch.summary(1), "1 document deleted");
    }

    #[test]
    fn summaries_name_what_changed() {
        let batch = Batch {
            hide: Some(true),
            lock: Some(false),
            delete: false,
        };
        assert_eq!(batch.summary(3), "3 documents hidden, unlocked");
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
