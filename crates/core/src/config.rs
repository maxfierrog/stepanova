//! # Config Module
//!
//! The configuration of a device, in pieces: each is what one part of its
//! [`Profile`] says, such as how the library's pages are divided, one
//! preset, or how the clock counts hours. What two profiles differ by is
//! the changes of the pieces that do, so one is brought back whole by
//! making them all, or a part at a time by making some. A piece is named,
//! and told, in the words Settings uses. The front light, the time zone a
//! device follows, and what a build does not know, belong to no piece:
//! where the tablet is, not how the person wants it.

use std::collections::BTreeMap;

use crate::codec::tagged;
use crate::hash::DocID;
use crate::meta::Root;
use crate::profile::Clock;
use crate::profile::Docked;
use crate::profile::Hand;
use crate::profile::Layout;
use crate::profile::Open;
use crate::profile::Preset;
use crate::profile::Profile;
use crate::profile::Size;
use crate::session::Params;
use crate::shelves::Page;
use crate::version::Change;

/* CONSTANTS */

/// The parts every profile has, but for its presets.
const PARTS: [Part; 15] = [
    Part::Pages,
    Part::Layout(Root::Canvas),
    Part::Layout(Root::Pdf),
    Part::Layout(Root::Epub),
    Part::Layout(Root::Session),
    Part::Uses,
    Part::Thumbs,
    Part::Open,
    Part::Clock,
    Part::Zone,
    Part::Hand,
    Part::Locked,
    Part::Idle,
    Part::Asks,
    Part::Answers,
];

/* ENUMERATIONS */

/// A part of a configuration, which one piece says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// How the panels of all documents of a kind are arranged.
    Layout(Root),
    /// The preset with an id.
    Preset(u16),
    /// How large the text of answers is.
    Answers,
    /// The way the screen is locked to.
    Locked,
    /// What library thumbnails show.
    Thumbs,
    /// How the library is divided.
    Pages,
    /// How the clock counts hours.
    Clock,
    /// The time zone.
    Zone,
    /// What new questions start with.
    Asks,
    /// Where documents open.
    Open,
    /// The hand the person writes with.
    Hand,
    /// When the tablet goes to sleep.
    Idle,
    /// Which documents use a preset.
    Uses,
}

/// What a configuration says of one part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// The panels of all documents of a kind, or none if they are as the
    /// device has them.
    Layout(Root, Option<Vec<Docked>>),
    /// The preset with an id, or none if there is none.
    Preset(u16, Option<Preset>),
    /// The preset each document uses, by its id.
    Uses(BTreeMap<DocID, u16>),
    /// How many quarter turns to the left the screen is locked at, or none
    /// if it follows how the tablet is held.
    Locked(Option<u8>),
    /// The time zone, or none if it follows where the tablet is.
    Zone(Option<String>),
    /// The library's pages.
    Pages(Vec<Page>),
    /// The parameters a new question starts with.
    Asks(Params),
    /// How large the text of answers is.
    Answers(Size),
    /// What library thumbnails show.
    Thumbs(Open),
    /// How the clock counts hours.
    Clock(Clock),
    /// Where documents open.
    Open(Open),
    /// The hand the person writes with.
    Hand(Hand),
    /// How many minutes left alone the tablet sleeps after; 0 for never.
    Idle(u16),
}

/* IMPLEMENTATIONS */

impl Profile {
    /// What it says of `part`.
    pub fn piece(&self, part: Part) -> Piece {
        let settings = &self.settings;
        match part {
            Part::Layout(root) => Piece::Layout(
                root,
                self.layouts
                    .iter()
                    .find(|layout| layout.root == root)
                    .map(|layout| layout.panels.clone()),
            ),
            Part::Preset(id) => Piece::Preset(
                id,
                self.presets
                    .iter()
                    .find(|preset| preset.id == id)
                    .cloned(),
            ),
            Part::Zone => {
                Piece::Zone((!settings.roams).then(|| self.zone.clone()))
            },
            Part::Answers => Piece::Answers(settings.answers),
            Part::Locked => Piece::Locked(settings.locked),
            Part::Thumbs => Piece::Thumbs(settings.thumbs),
            Part::Pages => Piece::Pages(match self.pages.is_empty() {
                true => vec![Page::default()],
                false => self.pages.clone(),
            }),
            Part::Clock => Piece::Clock(settings.clock),
            Part::Uses => Piece::Uses(self.uses.clone()),
            Part::Asks => Piece::Asks(settings.asks),
            Part::Open => Piece::Open(settings.open),
            Part::Hand => Piece::Hand(settings.hand),
            Part::Idle => Piece::Idle(settings.idle),
        }
    }

    /// Whether it says `piece` of its part.
    pub fn says(&self, piece: &Piece) -> bool {
        self.piece(piece.part()) == *piece
    }

    /// Has it say `piece` of its part, and the rest as it did. A document
    /// that uses a preset taken away has what all of its kind have, until
    /// the preset is back.
    pub fn put(&mut self, piece: Piece) {
        let settings = &mut self.settings;
        match piece {
            Piece::Layout(root, panels) => {
                self.layouts
                    .retain(|layout| layout.root != root);
                self.layouts
                    .extend(panels.map(|panels| Layout { panels, root }));
            },
            Piece::Preset(id, Some(preset)) => self.seat(id, preset),
            Piece::Preset(id, None) => {
                self.spent = self.spent.max(id);
                self.presets
                    .retain(|preset| preset.id != id);
            },
            Piece::Zone(zone) => {
                settings.roams = zone.is_none();
                self.zone = zone.unwrap_or_else(|| self.zone.clone());
            },
            Piece::Answers(size) => settings.answers = size,
            Piece::Locked(turns) => settings.locked = turns,
            Piece::Thumbs(open) => settings.thumbs = open,
            Piece::Clock(clock) => settings.clock = clock,
            Piece::Asks(params) => settings.asks = params,
            Piece::Idle(minutes) => settings.idle = minutes,
            Piece::Pages(pages) => self.pages = pages,
            Piece::Open(open) => settings.open = open,
            Piece::Hand(hand) => settings.hand = hand,
            Piece::Uses(uses) => self.uses = uses,
        }
    }

    /// The changes that make it say what `then` does, every piece of it.
    pub fn changes(&self, then: &Profile) -> Vec<Change<Piece>> {
        let theirs = then
            .presets
            .iter()
            .filter(|preset| {
                self.presets
                    .iter()
                    .all(|mine| mine.id != preset.id)
            });
        let presets = self
            .presets
            .iter()
            .chain(theirs)
            .map(|preset| Part::Preset(preset.id));
        let (pages, rest) = PARTS.split_at(1);
        pages
            .iter()
            .copied()
            .chain(presets)
            .chain(rest.iter().copied())
            .map(|part| Change {
                before: self.piece(part),
                after: then.piece(part),
            })
            .filter(|change| change.before != change.after)
            .collect()
    }

    /// An id for a new preset, if there is one left: one that none ever
    /// had, as versions, bubbles and documents may still mean one gone by
    /// its id.
    pub fn vacant(&self) -> Option<u16> {
        self.presets
            .iter()
            .map(|preset| preset.id)
            .chain(self.uses.values().copied())
            .fold(self.spent, u16::max)
            .checked_add(1)
    }

    /// Puts `preset` in place of the one with `id`, or else where that
    /// belongs among them, in the order of their ids.
    fn seat(&mut self, id: u16, preset: Preset) {
        self.spent = self.spent.max(id);
        let preset = Preset { id, ..preset };
        let place = self
            .presets
            .iter()
            .position(|other| other.id >= id)
            .unwrap_or(self.presets.len());
        match self.presets.get_mut(place) {
            Some(other) if other.id == id => *other = preset,
            _ => self.presets.insert(place, preset),
        }
    }
}

impl Change<Piece> {
    /// What makes the change, `now` being how things are, or takes it back
    /// if it is made.
    pub fn turned(&self, now: &Profile) -> Piece {
        match now.says(&self.after) {
            false => self.after.clone(),
            true => self.before.clone(),
        }
    }

    /// What changes, as Settings names it.
    pub fn name(&self) -> String {
        match self.after.gone() {
            true => self.before.name(),
            false => self.after.name(),
        }
    }

    /// From what it changes to what, in a few words: how a preset was
    /// renamed; or, where both sound the same, what became of it.
    pub fn told(&self) -> String {
        let (from, to) = (self.before.told(), self.after.told());
        match (&self.before, &self.after) {
            (Piece::Preset(_, Some(was)), Piece::Preset(_, Some(is)))
                if was.name != is.name =>
            {
                let (was, is) = (&was.name, &is.name);
                format!("\u{201c}{was}\u{201d} → \u{201c}{is}\u{201d}")
            },
            _ if from != to => format!("{from} → {to}"),
            (Piece::Uses(was), Piece::Uses(is)) => {
                let moved = |(doc, id)| was.get(doc) != Some(id);
                let gone = was
                    .keys()
                    .filter(|doc| !is.contains_key(doc));
                let n = is
                    .iter()
                    .filter(|used| moved(*used))
                    .count();
                format!(
                    "{} changed",
                    some(n.max(gone.count()), "document")
                )
            },
            (Piece::Locked(_), _) => "Turned around".into(),
            _ => "Rearranged".into(),
        }
    }
}

impl Piece {
    /// The part it is of.
    pub fn part(&self) -> Part {
        match self {
            Piece::Layout(root, _) => Part::Layout(*root),
            Piece::Preset(id, _) => Part::Preset(*id),
            Piece::Answers(_) => Part::Answers,
            Piece::Locked(_) => Part::Locked,
            Piece::Thumbs(_) => Part::Thumbs,
            Piece::Pages(_) => Part::Pages,
            Piece::Clock(_) => Part::Clock,
            Piece::Zone(_) => Part::Zone,
            Piece::Asks(_) => Part::Asks,
            Piece::Open(_) => Part::Open,
            Piece::Hand(_) => Part::Hand,
            Piece::Idle(_) => Part::Idle,
            Piece::Uses(_) => Part::Uses,
        }
    }

    /// Whether it is a preset there is not, and so not what that is called.
    pub fn gone(&self) -> bool {
        matches!(self, Piece::Preset(_, None))
    }

    /// What it is of, as Settings names it: a preset by its own name.
    pub fn name(&self) -> String {
        let name = match self {
            Piece::Preset(_, Some(preset)) => {
                return format!("Preset \u{201c}{}\u{201d}", preset.name);
            },
            Piece::Layout(Root::Session, _) => "AIS panels",
            Piece::Layout(Root::Canvas, _) => "Note panels",
            Piece::Layout(Root::Epub, _) => "EPUB panels",
            Piece::Layout(Root::Pdf, _) => "PDF panels",
            Piece::Uses(_) => "Documents with a preset",
            Piece::Answers(_) => "Text of answers",
            Piece::Pages(_) => "Library pages",
            Piece::Asks(_) => "New questions",
            Piece::Hand(_) => "Writing hand",
            Piece::Thumbs(_) => "Thumbnails",
            Piece::Preset(_, None) => "Preset",
            Piece::Locked(_) => "Rotation",
            Piece::Zone(_) => "Time zone",
            Piece::Open(_) => "Open at",
            Piece::Clock(_) => "Clock",
            Piece::Idle(_) => "Sleep",
        };
        name.to_owned()
    }

    /// What it says, in a few words.
    pub fn told(&self) -> String {
        match self {
            Piece::Preset(_, Some(Preset { panels, .. }))
            | Piece::Layout(_, Some(panels)) => arranged(panels),
            Piece::Layout(_, None) => "Standard".into(),
            Piece::Preset(_, None) => "None".into(),
            Piece::Locked(Some(turns)) if turns % 2 == 0 => {
                "Locked upright".into()
            },
            Piece::Locked(Some(_)) => "Locked sideways".into(),
            Piece::Locked(None) => "Automatic".into(),
            Piece::Zone(None) => "Automatic".into(),
            Piece::Zone(Some(zone)) => zone.replace('_', " "),
            Piece::Pages(pages) => titled(pages),
            Piece::Asks(params) => params.label(),
            Piece::Uses(uses) => uses.len().to_string(),
            Piece::Answers(Size::Medium) => "Medium".into(),
            Piece::Answers(Size::Small) => "Small".into(),
            Piece::Answers(Size::Large) => "Large".into(),
            Piece::Thumbs(Open::First) | Piece::Open(Open::First) => {
                "First page".into()
            },
            Piece::Thumbs(Open::Last) | Piece::Open(Open::Last) => {
                "Last screen".into()
            },
            Piece::Clock(Clock::Full) => "24 h".into(),
            Piece::Clock(Clock::Half) => "12 h".into(),
            Piece::Hand(Hand::Right) => "Right".into(),
            Piece::Hand(Hand::Left) => "Left".into(),
            Piece::Idle(0) => "Never".into(),
            Piece::Idle(minutes) if minutes % 60 == 0 => {
                format!("{} h", minutes / 60)
            },
            Piece::Idle(minutes) => format!("{minutes} min"),
        }
    }
}

tagged!(Piece {
    0 => Layout(root, panels),
    1 => Preset(id, preset),
    2 => Uses(uses),
    3 => Locked(turns),
    4 => Zone(zone),
    5 => Pages(pages),
    6 => Asks(params),
    7 => Answers(size),
    8 => Thumbs(open),
    9 => Clock(clock),
    10 => Open(open),
    11 => Hand(hand),
    12 => Idle(minutes),
});

/// `panels` by how many there are, and items in all.
fn arranged(panels: &[Docked]) -> String {
    let items: usize = panels
        .iter()
        .map(|panel| panel.items.len())
        .sum();
    let panels = some(panels.len(), "panel");
    format!("{panels}, {}", some(items, "item"))
}

/// `n` of `what`.
fn some(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

/// `pages` by the titles of their sections, a middle dot between pages.
fn titled(pages: &[Page]) -> String {
    let told: Vec<String> = pages
        .iter()
        .map(|page| {
            page.base(false)
                .titles()
                .join(", ")
        })
        .collect();
    told.join(" · ")
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::profile::Lamp;
    use crate::profile::Settings;
    use crate::session::Effort;
    use crate::session::Tier;
    use crate::shelves::Section;
    use crate::shelves::Shelves;

    fn preset(id: u16, name: &str) -> Preset {
        let panels = vec![Docked {
            items: vec![1, 2, 3],
            place: None,
            edge: 0,
        }];
        Preset {
            name: name.into(),
            panels,
            id,
        }
    }

    /// A profile that says something of its own of every part.
    fn full() -> Profile {
        let section = Section {
            title: "Papers".into(),
            ..Section::default()
        };
        let mut profile = Profile {
            pages: vec![
                Page::default(),
                Page::Upright(Shelves::Section(section)),
            ],
            presets: vec![preset(1, "Reading"), preset(4, "Drawing")],
            uses: BTreeMap::from([(DocID::new([1; 16]), 4)]),
            zone: "America/New_York".into(),
            spent: 4,
            ..Profile::default()
        };
        [
            Piece::Layout(Root::Pdf, Some(preset(1, "").panels)),
            Piece::Zone(Some("Europe/Rome".into())),
            Piece::Asks(Params {
                effort: Effort::High,
                tier: Tier::Fast,
            }),
            Piece::Answers(Size::Large),
            Piece::Thumbs(Open::Last),
            Piece::Clock(Clock::Half),
            Piece::Open(Open::First),
            Piece::Locked(Some(1)),
            Piece::Hand(Hand::Left),
            Piece::Idle(0),
        ]
        .into_iter()
        .for_each(|piece| profile.put(piece));
        profile
    }

    #[test]
    fn making_the_changes_makes_it_the_other_and_back_again() {
        let (bare, full) = (Profile::default(), full());
        let changes = bare.changes(&full);
        assert_eq!(changes.len(), 14, "{changes:#?}");
        let made = |mut profile: Profile, changes: &[Change<Piece>]| {
            changes
                .iter()
                .for_each(|change| profile.put(change.after.clone()));
            profile
        };
        let there = made(bare.clone(), &changes);
        assert_eq!(there, full, "exactly");
        assert!(there.changes(&full).is_empty());
        let back: Vec<Change<Piece>> = changes
            .into_iter()
            .map(Change::back)
            .collect();
        let again = made(there, &back);
        assert!(again.changes(&bare).is_empty());
        assert_eq!(again.zone, full.zone, "where it is, not a wish");
    }

    #[test]
    fn a_preset_goes_and_comes_back_where_it_was() {
        let before = full();
        let mut after = before.clone();
        after.put(Piece::Preset(1, None));
        after.put(Piece::Preset(4, None));
        assert!(after.presets.is_empty());
        before
            .changes(&after)
            .into_iter()
            .rev()
            .for_each(|change| after.put(change.before));
        assert_eq!(after, before);
    }

    #[test]
    fn a_new_preset_never_has_the_id_of_one_gone() {
        let mut profile = full();
        assert_eq!(profile.vacant(), Some(5));
        profile.put(Piece::Uses(BTreeMap::new()));
        profile.put(Piece::Preset(4, None));
        assert_eq!(profile.vacant(), Some(5), "4 may still be meant");
        assert_eq!(Profile::default().vacant(), Some(1));
        profile.spent = u16::MAX;
        assert_eq!(profile.vacant(), None);
    }

    #[test]
    fn the_front_light_and_the_place_are_no_piece_of_it() {
        let before = Profile::default();
        let after = Profile {
            zone: "Europe/Rome".into(),
            knows: 21,
            settings: Settings {
                lamp: Lamp {
                    boost: true,
                    ..Lamp::default()
                },
                ..before.settings
            },
            ..before.clone()
        };
        assert!(before.changes(&after).is_empty());
    }

    #[test]
    fn a_change_between_what_sounds_the_same_says_what_became_of_it() {
        let told = |before, after| Change { before, after }.told();
        let slid = Preset {
            panels: vec![Docked {
                place: Some(250),
                ..preset(1, "").panels.remove(0)
            }],
            ..preset(1, "Reading")
        };
        let had = |preset: &Preset| Piece::Preset(1, Some(preset.clone()));
        let was = had(&preset(1, "Reading"));
        assert_eq!(told(was.clone(), had(&slid)), "Rearranged");
        let named = had(&preset(1, "Sketching"));
        assert_eq!(told(was, named), "“Reading” → “Sketching”");
        let uses = |n: u8, id| {
            Piece::Uses(BTreeMap::from([(DocID::new([n; 16]), id)]))
        };
        assert_eq!(told(uses(1, 1), uses(1, 2)), "1 document changed");
        assert_eq!(told(uses(1, 1), uses(2, 1)), "1 document changed");
        let locked = |turns| Piece::Locked(Some(turns));
        assert_eq!(told(locked(1), locked(3)), "Turned around");
        assert_eq!(
            told(locked(0), locked(1)),
            "Locked upright → Locked sideways"
        );
    }

    #[test]
    fn a_change_is_told_in_the_words_of_settings() {
        let told: Vec<String> = Profile::default()
            .changes(&full())
            .iter()
            .map(|change| format!("{}: {}", change.name(), change.told()))
            .collect();
        assert_eq!(
            told,
            [
                "Library pages: All documents → All documents · Papers",
                "Preset “Reading”: None → 1 panel, 3 items",
                "Preset “Drawing”: None → 1 panel, 3 items",
                "PDF panels: Standard → 1 panel, 3 items",
                "Documents with a preset: 0 → 1",
                "Thumbnails: First page → Last screen",
                "Open at: Last screen → First page",
                "Clock: 24 h → 12 h",
                "Time zone: Automatic → Europe/Rome",
                "Writing hand: Right → Left",
                "Rotation: Automatic → Locked sideways",
                "Sleep: 20 min → Never",
                "New questions: balanced · medium → fast · high",
                "Text of answers: Medium → Large",
            ]
        );
    }
}
