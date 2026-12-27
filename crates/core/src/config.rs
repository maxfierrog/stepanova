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
use std::collections::BTreeSet;

use crate::codec::tagged;
use crate::graft::Graft;
use crate::hash::DocID;
use crate::meta::Root;
use crate::panels::Listed;
use crate::panels::RULE;
use crate::panels::standard;
use crate::profile::Clock;
use crate::profile::Docked;
use crate::profile::Hand;
use crate::profile::Layout;
use crate::profile::Open;
use crate::profile::Preset;
use crate::profile::Profile;
use crate::profile::Size;
use crate::routine::Routine;
use crate::session::Effort;
use crate::session::Tier;
use crate::shelves::PAGES;
use crate::shelves::Page;
use crate::spaces::HOME;
use crate::spaces::Spaces;
use crate::version::Change;

/* CONSTANTS */

/// What became of a thing that is not there any more.
pub const LOST: &str = "Removed";

/// The parts every profile has, but for its presets and routines.
pub const PARTS: [Part; 17] = [
    Part::Pages,
    Part::Spaces,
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
    Part::Tier,
    Part::Effort,
    Part::Answers,
];

/// How many minutes left alone the tablet may sleep after; 0 for never.
const SLEEPS: [u16; 4] = [5, 20, 60, 0];
/// How many items of panels are named at most.
const NAMED: usize = 4;
/// What is between the names of several pages, each in quotes.
const PARTED: &str = "\u{201d}, \u{201c}";

/* TYPE ALIASES */

/// What is said of a thing, in a few words: nothing if it is not there, and
/// no words if all there is to say is that it is.
pub type Says = Option<String>;

/* ENUMERATIONS */

/// A part of a configuration, which one piece says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    /// How the panels of all documents of a kind are arranged.
    Layout(Root),
    /// What the agent is asked at set times, with an id.
    Routine(u16),
    /// The preset with an id.
    Preset(u16),
    /// How large the text of answers is.
    Answers,
    /// The way the screen is locked to.
    Locked,
    /// What library thumbnails show.
    Thumbs,
    /// The spaces of the library.
    Spaces,
    /// How the library is divided.
    Pages,
    /// How the clock counts hours.
    Clock,
    /// The time zone.
    Zone,
    /// How hard the model thinks about new questions.
    Effort,
    /// Where documents open.
    Open,
    /// Which model new questions are for.
    Tier,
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
    /// What the agent is asked at set times, with an id, or none if there
    /// is none.
    Routine(u16, Option<Routine>),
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
    /// The library's spaces, their pages, and what is filed in them.
    Spaces(Spaces),
    /// The effort a new question starts with.
    Effort(Effort),
    /// How large the text of answers is.
    Answers(Size),
    /// What library thumbnails show.
    Thumbs(Open),
    /// How the clock counts hours.
    Clock(Clock),
    /// Where documents open.
    Open(Open),
    /// The tier a new question starts with.
    Tier(Tier),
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
            Part::Layout(root) => {
                let panels = self.panels(root);
                Piece::Layout(root, panels.map(<[Docked]>::to_vec))
            },
            Part::Preset(id) => Piece::Preset(id, self.preset(id).cloned()),
            Part::Routine(id) => Piece::Routine(id, self.routine(id).cloned()),
            Part::Zone => {
                Piece::Zone((!settings.roams).then(|| self.zone.clone()))
            },
            Part::Answers => Piece::Answers(settings.answers),
            Part::Locked => Piece::Locked(settings.locked),
            Part::Thumbs => Piece::Thumbs(settings.thumbs),
            Part::Pages => Piece::Pages(self.divided(HOME)),
            Part::Spaces => Piece::Spaces(self.spaces.tidy()),
            Part::Clock => Piece::Clock(settings.clock),
            Part::Uses => Piece::Uses(self.uses.clone()),
            Part::Effort => Piece::Effort(settings.asks.effort),
            Part::Tier => Piece::Tier(settings.asks.tier),
            Part::Open => Piece::Open(settings.open),
            Part::Hand => Piece::Hand(settings.hand),
            Part::Idle => Piece::Idle(settings.idle),
        }
    }

    /// The panels of all documents of kind `root`, if the person arranged
    /// them.
    pub fn panels(&self, root: Root) -> Option<&[Docked]> {
        self.layouts
            .iter()
            .find(|layout| layout.root == root)
            .map(|layout| &layout.panels[..])
    }

    /// The preset `id`, if there is one.
    pub fn preset(&self, id: u16) -> Option<&Preset> {
        self.presets
            .iter()
            .find(|preset| preset.id == id)
    }

    /// The scheduled job `id`, if there is one.
    pub fn routine(&self, id: u16) -> Option<&Routine> {
        self.routines
            .iter()
            .find(|routine| routine.id == id)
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
            Piece::Routine(id, routine) => {
                self.spent = self.spent.max(id);
                let zone = &self.zone;
                let routine = routine
                    .map(|routine| Routine { id, ..routine }.settled(zone));
                seat(&mut self.routines, (id, routine), |routine| {
                    routine.id
                });
            },
            Piece::Preset(id, preset) => {
                self.spent = self.spent.max(id);
                let preset = preset.map(|preset| Preset { id, ..preset });
                seat(&mut self.presets, (id, preset), |preset| {
                    preset.id
                });
            },
            Piece::Zone(zone) => {
                settings.roams = zone.is_none();
                self.zone = zone.unwrap_or_else(|| self.zone.clone());
            },
            Piece::Answers(size) => settings.answers = size,
            Piece::Locked(turns) => settings.locked = turns,
            Piece::Thumbs(open) => settings.thumbs = open,
            Piece::Clock(clock) => settings.clock = clock,
            Piece::Effort(effort) => settings.asks.effort = effort,
            Piece::Tier(tier) => settings.asks.tier = tier,
            Piece::Idle(minutes) => settings.idle = minutes,
            Piece::Spaces(spaces) => {
                self.spent = self.spent.max(spaces.highest());
                self.spaces = spaces.tidy();
            },
            Piece::Pages(pages) => self.divide(HOME, pages),
            Piece::Open(open) => settings.open = open,
            Piece::Hand(hand) => settings.hand = hand,
            Piece::Uses(uses) => self.uses = uses,
        }
    }

    /// The pages the space `id` is divided into, one at least.
    pub fn divided(&self, id: u16) -> Vec<Page> {
        let pages = match id {
            HOME => &self.pages[..],
            id => self.spaces.pages(id),
        };
        match pages {
            [] => vec![Page::default()],
            pages => pages.to_vec(),
        }
    }

    /// Divides the space `id` into `pages`: one, undivided, is none.
    pub fn divide(&mut self, id: u16, mut pages: Vec<Page>) {
        if pages == [Page::default()] {
            pages.clear();
        }
        match id {
            HOME => self.pages = pages,
            id => {
                self.spaces.divide(id, pages);
                self.spaces = self.spaces.tidy();
            },
        }
    }

    /// The changes that make it say what `then` does, every piece of it, the
    /// spaces of the library one by one.
    pub fn changes(&self, then: &Profile) -> Vec<Change<Piece>> {
        let mut known = BTreeSet::new();
        let named = self
            .named()
            .chain(then.named())
            .filter(|part| known.insert(*part));
        let (pages, rest) = PARTS.split_at(2);
        pages
            .iter()
            .copied()
            .chain(named)
            .chain(rest.iter().copied())
            .flat_map(|part| {
                let change = Change {
                    before: self.piece(part),
                    after: then.piece(part),
                };
                change.parts()
            })
            .collect()
    }

    /// An id for a new preset, routine or space of the person's own, if there
    /// is one left: one that none ever had, as versions, bubbles and documents
    /// may still mean one gone by its id. These are odd, and those of what is
    /// offered to them even, so that nothing that waits for a tap has the id of
    /// something they made meanwhile.
    pub fn vacant(&self) -> Option<u16> {
        vacant(self.last())
    }

    /// The same, for one that is offered to the person.
    pub fn offered(&self) -> Option<u16> {
        let next = self.last().checked_add(1)?;
        next.checked_add(next % 2)
    }

    /// Files `doc` in the space that `way` leads to, as [`Spaces::reach`] has
    /// it, making each on it that is not there, unless it is in one already.
    /// Returns whether that changed anything.
    pub fn lodge(&mut self, doc: DocID, way: &str) -> bool {
        if self
            .spaces
            .filed
            .contains_key(&doc)
        {
            return false;
        }
        let (from, rest) = self.spaces.reach(HOME, way);
        let to = rest
            .split('/')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .try_fold(from, |within, name| {
                let id = self.vacant()?;
                let name = self
                    .spaces
                    .called(id, name, within);
                self.spaces.seat(id, &name, within);
                Some(id)
            });
        let to = to.unwrap_or(from);
        self.spaces.file(doc, to);
        to != HOME
    }

    /// The highest id there ever was.
    fn last(&self) -> u16 {
        self.presets
            .iter()
            .map(|preset| preset.id)
            .chain(
                self.routines
                    .iter()
                    .map(|routine| routine.id),
            )
            .chain(self.uses.values().copied())
            .chain([self.spaces.highest()])
            .fold(self.spent, u16::max)
    }

    /// The parts the person made and named: presets, then routines.
    fn named(&self) -> impl Iterator<Item = Part> {
        let routines = self
            .routines
            .iter()
            .map(|routine| Part::Routine(routine.id));
        self.presets
            .iter()
            .map(|preset| Part::Preset(preset.id))
            .chain(routines)
    }
}

impl Change<Piece> {
    /// The change in parts that can each be made alone: none, if it changes
    /// nothing.
    fn parts(self) -> Vec<Self> {
        if let (Piece::Spaces(was), Piece::Spaces(is)) =
            (&self.before, &self.after)
        {
            let change = |(was, is)| Change {
                before: Piece::Spaces(was),
                after: Piece::Spaces(is),
            };
            return was
                .parts(is)
                .into_iter()
                .map(change)
                .collect();
        }
        let changes = self.before != self.after;
        changes
            .then_some(self)
            .into_iter()
            .collect()
    }

    /// Whether it is made, `now` being how things are.
    pub fn made(&self, now: &Profile) -> bool {
        let is = now.piece(self.after.part());
        is.stands(&[&self.before, &self.after])[1]
    }

    /// What makes it, or takes it back, `now` being how things are: the rest
    /// stays as it is.
    pub fn making(&self, made: bool, now: &Profile) -> Piece {
        let is = now.piece(self.after.part());
        is.moved(&[&self.before, &self.after], usize::from(made))
    }

    /// What changes, as Settings names it.
    pub fn name(&self) -> String {
        Piece::apart(&[&self.before, &self.after], Clock::Full).0
    }

    /// From what it changes and to what, each in a few words, the hours as
    /// `clock` tells them: only what it is of something new. The documents
    /// that go to or from a space with another change to it are counted.
    pub fn told(&self, clock: Clock) -> Vec<String> {
        let (_, says) = Piece::apart(&[&self.before, &self.after], clock);
        let words = |says: &str, bare: &str| match says {
            "" => vec![bare.to_owned()],
            says => vec![says.to_owned()],
        };
        match &says[..] {
            [Some(was), None] if !was.is_empty() => {
                vec![was.clone(), LOST.into()]
            },
            [Some(_), None] => words("", LOST),
            [None, Some(is)] => words(is, "Added"),
            [Some(was), Some(is)] => {
                vec![was.clone(), format!("{is}{}", self.along())]
            },
            _ => says
                .into_iter()
                .flatten()
                .collect(),
        }
    }

    /// How many documents go to or from the spaces it changes, if any do.
    fn along(&self) -> String {
        match (&self.before, &self.after) {
            (Piece::Spaces(was), Piece::Spaces(is)) if was.refiled(is) > 0 => {
                let moved = some(was.refiled(is), "document");
                format!(", {moved} moved")
            },
            _ => String::new(),
        }
    }
}

impl Part {
    /// All it may be said to be, in the order Settings has them, if that is
    /// one of a few things.
    pub fn choices(self) -> Vec<Piece> {
        let screens = [Open::First, Open::Last];
        match self {
            Part::Locked => [None, Some(0), Some(1), Some(2), Some(3)]
                .map(Piece::Locked)
                .into(),
            Part::Clock => [Clock::Full, Clock::Half]
                .map(Piece::Clock)
                .into(),
            Part::Hand => [Hand::Right, Hand::Left]
                .map(Piece::Hand)
                .into(),
            Part::Answers => Size::ALL
                .map(Piece::Answers)
                .into(),
            Part::Effort => Effort::ALL
                .map(Piece::Effort)
                .into(),
            Part::Thumbs => screens.map(Piece::Thumbs).into(),
            Part::Tier => Tier::ALL.map(Piece::Tier).into(),
            Part::Open => screens.map(Piece::Open).into(),
            Part::Idle => SLEEPS.map(Piece::Idle).into(),
            Part::Layout(_)
            | Part::Preset(_)
            | Part::Routine(_)
            | Part::Spaces
            | Part::Pages
            | Part::Zone
            | Part::Uses => Vec::new(),
        }
    }

    /// Its name in Settings.
    pub fn name(self) -> &'static str {
        match self {
            Part::Layout(Root::Session) => "AIS panels",
            Part::Layout(Root::Canvas) => "Note panels",
            Part::Layout(Root::Epub) => "EPUB panels",
            Part::Layout(Root::Pdf) => "PDF panels",
            Part::Uses => "Documents with a preset",
            Part::Answers => "Text of answers",
            Part::Pages => "Library pages",
            Part::Spaces => "Spaces",
            Part::Thumbs => "Thumbnails",
            Part::Hand => "Writing hand",
            Part::Preset(_) => "Preset",
            Part::Routine(_) => "Job",
            Part::Locked => "Rotation",
            Part::Zone => "Time zone",
            Part::Effort => "Effort",
            Part::Open => "Open at",
            Part::Clock => "Clock",
            Part::Idle => "Sleep after",
            Part::Tier => "Model",
        }
    }
}

impl Piece {
    /// The part it is of.
    pub fn part(&self) -> Part {
        match self {
            Piece::Layout(root, _) => Part::Layout(*root),
            Piece::Routine(id, _) => Part::Routine(*id),
            Piece::Preset(id, _) => Part::Preset(*id),
            Piece::Answers(_) => Part::Answers,
            Piece::Locked(_) => Part::Locked,
            Piece::Thumbs(_) => Part::Thumbs,
            Piece::Spaces(_) => Part::Spaces,
            Piece::Pages(_) => Part::Pages,
            Piece::Clock(_) => Part::Clock,
            Piece::Zone(_) => Part::Zone,
            Piece::Effort(_) => Part::Effort,
            Piece::Tier(_) => Part::Tier,
            Piece::Open(_) => Part::Open,
            Piece::Hand(_) => Part::Hand,
            Piece::Idle(_) => Part::Idle,
            Piece::Uses(_) => Part::Uses,
        }
    }

    /// Whether it is a preset or a routine there is not, and so not what that
    /// is called.
    pub fn gone(&self) -> bool {
        matches!(
            self,
            Piece::Preset(_, None) | Piece::Routine(_, None)
        )
    }

    /// What the person calls it, if they named it.
    pub fn called(&self) -> Option<&str> {
        match self {
            Piece::Routine(_, Some(routine)) => Some(&routine.title),
            Piece::Preset(_, Some(preset)) => Some(&preset.name),
            _ => None,
        }
    }

    /// What it is of, as Settings names it: what the person named, by that
    /// name.
    pub fn name(&self) -> String {
        match self.called() {
            Some(called) => {
                format!("{} \u{201c}{called}\u{201d}", self.part().name())
            },
            None => self.part().name().to_owned(),
        }
    }

    /// What `pieces`, all of one part, say otherwise than one another: what
    /// that is, and what each says of it, in a few words, the hours as
    /// `clock` tells them; nothing where it is not there, and no words where
    /// all there is to say is that it is. Of two that sound the same, the
    /// second says what became of it.
    pub fn apart(pieces: &[&Piece], clock: Clock) -> (String, Vec<Says>) {
        let (name, says) = Piece::differ(pieces, clock);
        let ([was, is], [one, two]) = (pieces, &says[..]) else {
            return (name, says);
        };
        match (was.called(), is.called()) {
            (Some(old), Some(new)) if old != new => {
                let call = |name: &str, says: &Says| {
                    let says = says
                        .iter()
                        .filter(|_| one != two)
                        .map(|says| format!(", {says}"));
                    format!(
                        "\u{201c}{name}\u{201d}{}",
                        says.collect::<String>()
                    )
                };
                let says = [call(old, one), call(new, two)];
                (is.part().name().to_owned(), says.map(Some).into())
            },
            _ if one == two => (name, vec![None, Some(is.became(was))]),
            _ => (name, says),
        }
    }

    /// What became of `was`, which sounds the same.
    fn became(&self, was: &Piece) -> String {
        match (was, self) {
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
            (Piece::Spaces(was), Piece::Spaces(is)) if was.refiled(is) > 0 => {
                format!("{} moved", some(was.refiled(is), "document"))
            },
            (Piece::Routine(_, Some(was)), Piece::Routine(_, Some(is)))
                if was.words != is.words =>
            {
                "New prompt".into()
            },
            (Piece::Routine(..), _) => "Changed".into(),
            _ => "Rearranged".into(),
        }
    }

    /// As [`Piece::apart`], whether they sound the same or not.
    fn differ(pieces: &[&Piece], clock: Clock) -> (String, Vec<Says>) {
        let named = pieces
            .iter()
            .find(|piece| !piece.gone())
            .or(pieces.first());
        let name = named.map_or(String::new(), |piece| piece.name());
        if let Some(told) = Piece::spaces(pieces).and_then(|ways| housed(&ways))
        {
            return told;
        }
        let own = Piece::own(pieces);
        let of = |own: &str| match named {
            Some(Piece::Pages(_)) if own.contains(PARTED) => {
                format!("{name} {own}")
            },
            Some(Piece::Pages(_)) => {
                format!("Library page \u{201c}{own}\u{201d}")
            },
            Some(Piece::Spaces(_)) if own.contains(", ") => {
                format!("{name} {own}")
            },
            Some(Piece::Spaces(_)) => {
                format!("Space \u{201c}{own}\u{201d}")
            },
            _ => format!("{name} with {own}"),
        };
        let there = |own: &String| !own.is_empty();
        match own.as_deref() {
            Some([one, two]) if there(one) != there(two) => (
                of(&format!("{one}{two}")),
                [one, two]
                    .map(|own| there(own).then(String::new))
                    .into(),
            ),
            Some(own) => {
                let says = own
                    .iter()
                    .map(|own| there(own).then(|| own.clone()));
                (name, says.collect())
            },
            None => {
                let says = pieces
                    .iter()
                    .map(|piece| piece.says(clock));
                (name, says.collect())
            },
        }
    }

    /// Whether it is as each of `ways`, all of its part, in what these do not
    /// say alike.
    pub fn stands(&self, ways: &[&Piece]) -> Vec<bool> {
        let parts = match self {
            Piece::Spaces(now) => {
                Piece::spaces(ways).map(|ways| Spaces::stands(&ways, now))
            },
            Piece::Pages(now) => grafted(ways).map(|graft| graft.stands(now)),
            _ => None,
        };
        parts.unwrap_or_else(|| {
            ways.iter()
                .map(|way| way.same(self))
                .collect()
        })
    }

    /// It as way `to` of `ways` is, in what these do not say alike, and as it
    /// is in the rest.
    pub fn moved(&self, ways: &[&Piece], to: usize) -> Piece {
        let parts = match self {
            Piece::Spaces(now) => Piece::spaces(ways)
                .map(|ways| Piece::Spaces(Spaces::moved(&ways, to, now))),
            Piece::Pages(now) => {
                grafted(ways).map(|graft| Piece::Pages(graft.moved(to, now)))
            },
            _ => None,
        };
        parts.unwrap_or_else(|| ways[to].clone())
    }

    /// Whether it can be had as each of `ways` would have it: the library has
    /// room for its pages, and the spaces that things go into.
    pub fn fits(&self, ways: &[&Piece]) -> bool {
        let fits = match self {
            Piece::Spaces(now) => {
                Piece::spaces(ways).map(|ways| Spaces::open(&ways, now))
            },
            Piece::Pages(now) => grafted(ways).map(|graft| {
                let mut ways = 0..ways.len();
                ways.all(|to| graft.moved(to, now).len() <= PAGES)
            }),
            _ => None,
        };
        fits.unwrap_or(true)
    }

    /// `ways`, for one of which a space is to be made that is there by now
    /// under another number, with that one in its place, if any is.
    pub fn met(&self, ways: &[&Piece]) -> Option<Vec<Piece>> {
        let Piece::Spaces(now) = self else {
            return None;
        };
        let met = Spaces::met(&Piece::spaces(ways)?, now)?;
        Some(
            met.into_iter()
                .map(Piece::Spaces)
                .collect(),
        )
    }

    /// The pages each of `pieces` has that not all of them do, or all it has
    /// if they differ only as wholes; nothing if they are of something else.
    pub fn pages(pieces: &[&Piece]) -> Option<Vec<Vec<Page>>> {
        let own = |graft: Graft<Page>| {
            let own = (0..pieces.len()).map(|n| graft.own(n));
            own.map(|own| own.into_iter().cloned().collect())
                .collect()
        };
        grafted(pieces)
            .map(own)
            .or_else(|| whole(pieces))
    }

    /// The pages by which each of `pieces` is told from the others: those of
    /// its own, or all it has if one of them has none of its own.
    pub fn divided(pieces: &[&Piece]) -> Option<Vec<Vec<Page>>> {
        Piece::pages(pieces)
            .filter(|own| {
                own.iter()
                    .all(|pages| !pages.is_empty())
            })
            .or_else(|| whole(pieces))
    }

    /// The panels each of `pieces` has, none where they are not there; nothing
    /// if they are of something else.
    pub fn docked(pieces: &[&Piece]) -> Option<Vec<Vec<Docked>>> {
        pieces
            .iter()
            .map(|piece| match piece {
                Piece::Preset(_, None) => Some(Vec::new()),
                piece => piece.panels(),
            })
            .collect()
    }

    /// What each of `pieces` has that not all of them do, by name: pages, or
    /// the items of two arrangements of panels; nothing if there is no such
    /// difference, or there are many.
    fn own(pieces: &[&Piece]) -> Option<Vec<String>> {
        if paged(pieces).is_some() {
            let graft = grafted(pieces)?;
            let own = (0..pieces.len()).map(|n| titled(graft.own(n)));
            return Some(own.collect());
        }
        if let Some(ways) = Piece::spaces(pieces) {
            let own = Spaces::own(&ways);
            let told = own
                .iter()
                .any(|own| !own.is_empty());
            let few = |own: &Vec<String>| {
                few(&own
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<&str>>())
            };
            return told.then(|| own.iter().map(few).collect());
        }
        let items: Vec<Vec<&str>> = pieces
            .iter()
            .map(|piece| {
                piece
                    .panels()
                    .map(|panels| items(&panels))
            })
            .collect::<Option<_>>()?;
        let [one, two] = &items[..] else {
            return None;
        };
        let but = |these: &[&'static str], those: &[&str]| {
            let own = these
                .iter()
                .copied()
                .filter(|item| !those.contains(item));
            own.collect::<Vec<&str>>()
        };
        let own = [but(one, two), but(two, one)];
        let most = own.iter().map(Vec::len).max()?;
        (1..=NAMED + 1)
            .contains(&most)
            .then(|| own.map(|own| few(&own)).into())
    }

    /// The library's spaces as each of `pieces` has them, if they are of
    /// those.
    pub fn spaces<'a>(pieces: &[&'a Piece]) -> Option<Vec<&'a Spaces>> {
        pieces
            .iter()
            .map(|piece| match piece {
                Piece::Spaces(spaces) => Some(spaces),
                _ => None,
            })
            .collect()
    }

    /// The panels it arranges, if it does.
    fn panels(&self) -> Option<Vec<Docked>> {
        match self {
            Piece::Preset(_, Some(Preset { panels, .. }))
            | Piece::Layout(_, Some(panels)) => Some(panels.clone()),
            Piece::Layout(root, None) => Some(standard(*root)),
            _ => None,
        }
    }

    /// Whether it and `other` say the same of the same part: a job that does
    /// not say by which clock it goes is as one that does.
    pub fn same(&self, other: &Piece) -> bool {
        match (self, other) {
            (Piece::Routine(one, Some(is)), Piece::Routine(two, Some(was))) => {
                let settled =
                    |job: &Routine, by: &Routine| job.clone().settled(&by.zone);
                one == two && settled(is, was) == settled(was, is)
            },
            _ => self == other,
        }
    }

    /// What it says, in a few words.
    pub fn told(&self) -> String {
        self.timed(Clock::Full)
    }

    /// What it says, as [`Piece::timed`] does: nothing if it is not there.
    pub fn says(&self, clock: Clock) -> Says {
        (!self.gone()).then(|| self.timed(clock))
    }

    /// What it says, in a few words, the hours as `clock` tells them.
    pub fn timed(&self, clock: Clock) -> String {
        match self {
            Piece::Preset(_, Some(Preset { panels, .. }))
            | Piece::Layout(_, Some(panels)) => few(&items(panels)),
            Piece::Layout(_, None) => "Standard".into(),
            Piece::Preset(_, None) | Piece::Routine(_, None) => "None".into(),
            Piece::Routine(_, Some(routine)) => match routine.on {
                Some(_) => routine.when(clock),
                None => "Off".into(),
            },
            Piece::Locked(Some(0)) => "Locked upright".into(),
            Piece::Locked(Some(1)) => "Locked sideways".into(),
            Piece::Locked(Some(2)) => "Locked upside down".into(),
            Piece::Locked(Some(_)) => "Locked sideways, turned over".into(),
            Piece::Locked(None) => "Automatic".into(),
            Piece::Zone(None) => "Automatic".into(),
            Piece::Zone(Some(zone)) => zone.replace('_', " "),
            Piece::Pages(pages) => titled(pages.iter().collect()),
            Piece::Spaces(spaces) => {
                let there = spaces.below(HOME).len() - 1;
                some(there, "space")
            },
            Piece::Effort(effort) => capital(effort.name()),
            Piece::Tier(tier) => capital(tier.name()),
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
    7 => Answers(size),
    8 => Thumbs(open),
    9 => Clock(clock),
    10 => Open(open),
    11 => Hand(hand),
    12 => Idle(minutes),
    13 => Routine(id, routine),
    14 => Effort(effort),
    15 => Tier(tier),
    16 => Spaces(spaces),
});

/// Puts `thing` in the place of the one of `all` with its id, or else where
/// that belongs among them, in the order of `id_of` them; or takes that one
/// away, if there is no thing.
fn seat<T>(
    all: &mut Vec<T>,
    (id, thing): (u16, Option<T>),
    id_of: impl Fn(&T) -> u16,
) {
    let place = all
        .iter()
        .position(|other| id_of(other) >= id)
        .unwrap_or(all.len());
    let taken = all
        .get(place)
        .is_some_and(|other| id_of(other) == id);
    all.splice(place..place + usize::from(taken), thing);
}

/// The first id after `last` that something of the person's own may have, if
/// there is one.
pub fn vacant(last: u16) -> Option<u16> {
    Some(last.checked_add(1)? | 1)
}

/// What `ways` say of the one space that they tell otherwise than one another,
/// if it is one: what it is called, or where it is, or both, or only whether
/// it is there.
fn housed(ways: &[&Spaces]) -> Option<(String, Vec<Says>)> {
    let id = Spaces::lone(ways)?;
    let there: Vec<&Spaces> = ways
        .iter()
        .copied()
        .filter(|way| id == HOME || way.get(id).is_some())
        .collect();
    let name = there.last()?.name(id);
    let called = there
        .iter()
        .all(|way| way.name(id) == name);
    let moved = there
        .windows(2)
        .any(|two| two[0].around(id) != two[1].around(id));
    let kind = "Space";
    let says = |way: &&Spaces| {
        let is = id == HOME || way.get(id).is_some();
        is.then(|| match (called, there.len() == ways.len()) {
            (false, _) if !moved => {
                format!("\u{201c}{}\u{201d}", way.name(id))
            },
            (true, false) => String::new(),
            _ => way.trail(id),
        })
    };
    let title = match called {
        true => format!("{kind} \u{201c}{name}\u{201d}"),
        false => kind.to_owned(),
    };
    Some((title, ways.iter().map(says).collect()))
}

/// What the items of `panels` are called, but for separators.
fn items(panels: &[Docked]) -> Vec<&'static str> {
    panels
        .iter()
        .flat_map(|panel| &panel.items)
        .filter(|code| **code != RULE)
        .filter_map(|code| Listed::of(*code))
        .map(|item| item.name)
        .collect()
}

/// `names` one after another, only the first few if there are many.
fn few(names: &[&str]) -> String {
    match names.len().saturating_sub(NAMED) {
        0 | 1 => names.join(", "),
        more => format!("{} and {more} more", names[..NAMED].join(", ")),
    }
}

/// `name` with its first letter large.
fn capital(name: &str) -> String {
    let (first, rest) = name.split_at(name.len().min(1));
    first.to_uppercase() + rest
}

/// `n` of `what`.
fn some(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

/// The library's pages as each of `pieces` has them, if they are of those.
fn paged<'a>(pieces: &[&'a Piece]) -> Option<Vec<&'a [Page]>> {
    pieces
        .iter()
        .map(|piece| match piece {
            Piece::Pages(pages) => Some(&pages[..]),
            _ => None,
        })
        .collect()
}

/// The same, if they differ by some of them only.
fn grafted<'a>(pieces: &[&'a Piece]) -> Option<Graft<'a, Page>> {
    Graft::new(paged(pieces)?, Page::kin)
}

/// All the pages each of `pieces` has, if they are of those.
fn whole(pieces: &[&Piece]) -> Option<Vec<Vec<Page>>> {
    let pages = paged(pieces)?.into_iter();
    Some(
        pages
            .map(<[Page]>::to_vec)
            .collect(),
    )
}

/// `pages` by their names, or the titles of the sections of one that has none,
/// each in quotes if they are several.
fn titled(pages: Vec<&Page>) -> String {
    let told: Vec<String> = pages
        .into_iter()
        .map(|page| match page.name.as_str() {
            "" => page
                .base(false)
                .titles()
                .join(", "),
            name => name.to_owned(),
        })
        .collect();
    match &told[..] {
        [one] => one.clone(),
        [] => String::new(),
        all => format!("\u{201c}{}\u{201d}", all.join(PARTED)),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::codec::bytes;
    use crate::codec::knows;
    use crate::codec::open;
    use crate::codec::seal;
    use crate::hash::DeviceID;
    use crate::pack::daily;
    use crate::profile::Lamp;
    use crate::profile::Settings;
    use crate::routine::Hours;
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

    fn routine(id: u16, title: &str) -> Routine {
        Routine {
            on: Some(DeviceID::new([3; 16])),
            zone: "America/New_York".into(),
            title: title.into(),
            id,
            ..daily()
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
                Page::upright(Shelves::Section(section)),
            ],
            presets: vec![preset(1, "Reading"), preset(4, "Drawing")],
            routines: vec![routine(2, "News"), routine(3, "Rivers")],
            uses: BTreeMap::from([(DocID::new([1; 16]), 4)]),
            zone: "America/New_York".into(),
            spent: 4,
            ..Profile::default()
        };
        let mut spaces = Spaces::default();
        spaces.seat(3, "Physics", HOME);
        spaces.file(DocID::new([1; 16]), 3);
        [
            Piece::Spaces(spaces),
            Piece::Layout(Root::Pdf, Some(preset(1, "").panels)),
            Piece::Zone(Some("Europe/Rome".into())),
            Piece::Effort(Effort::High),
            Piece::Tier(Tier::Fast),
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
        assert_eq!(changes.len(), 18, "{changes:#?}");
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
    fn every_part_is_kept_and_told_when_it_changes() {
        let full = full();
        let tag = |piece: &Piece| u64::from(bytes(piece)[0]);
        let told: BTreeSet<u64> = Profile::default()
            .changes(&full)
            .iter()
            .map(|change| tag(&change.after))
            .collect();
        let known = (0..64).filter(|tag| knows::<Piece>(*tag));
        assert_eq!(told, known.collect());
        assert_eq!(open::<Profile>(&seal(&full)), Ok(full));
    }

    #[test]
    fn a_preset_or_a_routine_goes_and_comes_back_where_it_was() {
        let before = full();
        let mut after = before.clone();
        after.put(Piece::Preset(1, None));
        after.put(Piece::Preset(4, None));
        after.put(Piece::Routine(3, None));
        after.put(Piece::Routine(2, None));
        assert!(after.presets.is_empty() && after.routines.is_empty());
        before
            .changes(&after)
            .into_iter()
            .rev()
            .for_each(|change| after.put(change.before));
        assert_eq!(after, before);
    }

    #[test]
    fn what_becomes_of_a_routine_is_told_in_a_few_words() {
        let mut profile = full();
        let told = |profile: &mut Profile, to: Option<Routine>| {
            let change = Change {
                before: profile.piece(Part::Routine(2)),
                after: Piece::Routine(2, to),
            };
            profile.put(change.after.clone());
            let told = change
                .told(Clock::Full)
                .join(" → ");
            format!("{}: {told}", change.name())
        };
        let is = routine(2, "News");
        let off = Routine {
            on: None,
            ..is.clone()
        };
        let reworded = Routine {
            words: "What else?".into(),
            ..off.clone()
        };
        let renamed = Routine {
            title: "The news".into(),
            ..reworded.clone()
        };
        let both = Routine {
            title: "Late news".into(),
            hours: Hours::At(vec![1200]),
            ..is.clone()
        };
        [
            (Some(off), "Job “News”: Every day at 07:00, New York time → Off"),
            (Some(reworded), "Job “News”: New prompt"),
            (Some(renamed), "Job: “News” → “The news”"),
            (
                Some(both),
                "Job: “The news”, Off → “Late news”, Every day at 20:00, New York time",
            ),
            (
                None,
                "Job “Late news”: Every day at 20:00, New York time → Removed",
            ),
            (Some(is), "Job “News”: Every day at 07:00, New York time"),
        ]
        .into_iter()
        .for_each(|(to, says)| assert_eq!(told(&mut profile, to), says));
        assert_eq!(profile, full(), "where it was, as it was");
    }

    #[test]
    fn a_document_is_lodged_where_its_way_leads_which_is_made_as_need_be() {
        let mut profile = Profile::default();
        profile
            .spaces
            .seat(1, "Math", HOME);
        profile.spaces.seat(3, "AC/DC", 1);
        let at = |profile: &Profile, n: u8| {
            let id = profile
                .spaces
                .at(&DocID::new([n; 16]));
            profile.spaces.trail(id)
        };
        [
            ("math", "Math"),
            ("Home / Math/ac/dc", "Math / AC/DC"),
            ("math/algebra/ Groups", "Math / algebra / Groups"),
            ("Math/Algebra", "Math / algebra"),
            ("Physics/", "Physics"),
            (" / ", "Home"),
            ("", "Home"),
        ]
        .into_iter()
        .zip(1..)
        .for_each(|((way, trail), n)| {
            let new = profile.lodge(DocID::new([n; 16]), way);
            assert_eq!(new, trail != "Home", "{way}");
            assert_eq!(at(&profile, n), trail, "{way}");
        });
        assert_eq!(profile.spaces.all.len(), 5, "none twice");
        assert!(!profile.lodge(DocID::new([1; 16]), "Physics"));
        assert_eq!(at(&profile, 1), "Math", "it is somewhere already");
    }

    #[test]
    fn a_new_preset_never_has_the_id_of_one_gone() {
        let mut profile = full();
        assert_eq!(profile.vacant(), Some(5));
        profile.put(Piece::Uses(BTreeMap::new()));
        profile.put(Piece::Preset(4, None));
        assert_eq!(profile.vacant(), Some(5), "4 may still be meant");
        assert_eq!(Profile::default().vacant(), Some(1));
        assert_eq!(Profile::default().offered(), Some(2));
        profile.spent = 5;
        let ids = (profile.vacant(), profile.offered());
        assert_eq!(ids, (Some(7), Some(6)), "never the same one");
        profile.spent = u16::MAX;
        assert_eq!(
            (profile.vacant(), profile.offered()),
            (None, None)
        );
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
        let told = |before, after| {
            let told = Change { before, after }.told(Clock::Full);
            told.join(" → ")
        };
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
        assert_eq!(
            told(locked(0), locked(1)),
            "Locked upright → Locked sideways"
        );
    }

    #[test]
    fn what_becomes_of_a_space_is_told_and_done_alone() {
        let doc = |n| DocID::new([n; 16]);
        let mut then = full();
        let mut spaces = Spaces::default();
        spaces.seat(6, "Physics", HOME);
        spaces.seat(7, "Papers", 6);
        spaces.seat(8, "Cooking", HOME);
        spaces.seat(9, "Travel", HOME);
        spaces.seat(10, "Notes", 6);
        spaces.file(doc(1), 8);
        then.put(Piece::Spaces(spaces.clone()));
        spaces.seat(6, "Science", HOME);
        spaces.seat(7, "Papers", HOME);
        spaces.seat(10, "Jottings", 8);
        spaces.file(doc(1), 6);
        spaces.file(doc(2), 8);
        spaces.file(doc(3), 8);
        spaces.remove(9);
        spaces.seat(HOME, "Library", HOME);
        let mut now = then.clone();
        now.put(Piece::Spaces(spaces));
        let changes = then.changes(&now);
        let told: Vec<String> = changes
            .iter()
            .map(|change| {
                let told = change
                    .told(Clock::Full)
                    .join(" → ");
                format!("{}: {told}", change.name())
            })
            .collect();
        assert_eq!(
            told,
            [
                "Space: “Home” → “Library”",
                "Space: “Physics” → “Science”, 1 document moved",
                "Space “Papers”: Science / Papers → Papers",
                "Space “Cooking”: 2 documents moved",
                "Space “Travel”: Removed",
                "Space: Science / Notes → Cooking / Jottings",
            ]
        );
        assert!(
            changes
                .iter()
                .all(|change| change.made(&now))
        );
        now.put(changes[3].making(false, &now));
        assert!(!changes[3].made(&now) && changes[1].made(&now));
        assert_eq!(now.spaces.at(&doc(2)), HOME);
        assert_eq!(now.spaces.name(6), "Science", "the rest stays");
    }

    #[test]
    fn pages_divided_since_stay_when_others_are_put_back() {
        let page = |name: &str| {
            Page::upright(Shelves::Section(Section {
                title: name.into(),
                ..Section::default()
            }))
        };
        let of = |names: &[&str]| Profile {
            pages: names
                .iter()
                .map(|name| page(name))
                .collect(),
            ..Profile::default()
        };
        let (then, mut now) = (of(&["Notes", "Papers"]), of(&["Notes"]));
        let change = now.changes(&then).remove(0);
        now.pages.push(page("Rivers"));
        assert!(!change.made(&now));
        now.put(change.making(true, &now));
        assert_eq!(now, of(&["Notes", "Papers", "Rivers"]));
        assert!(change.made(&now));
        now.put(change.making(false, &now));
        assert_eq!(now, of(&["Notes", "Rivers"]));
    }

    #[test]
    fn a_change_is_told_in_the_words_of_settings() {
        let told: Vec<String> = Profile::default()
            .changes(&full())
            .iter()
            .map(|change| {
                let told = change
                    .told(Clock::Half)
                    .join(" → ");
                format!("{}: {told}", change.name())
            })
            .collect();
        assert_eq!(
            told,
            [
                "Library page “Papers”: Added",
                "Space “Physics”: Added",
                "Preset “Reading”: Pen, Highlighter, Eraser",
                "Preset “Drawing”: Pen, Highlighter, Eraser",
                "Job “News”: Every day at 7:00 AM, New York time",
                "Job “Rivers”: Every day at 7:00 AM, New York time",
                "PDF panels: Standard → Pen, Highlighter, Eraser",
                "Documents with a preset: 0 → 1",
                "Thumbnails: First page → Last screen",
                "Open at: Last screen → First page",
                "Clock: 24 h → 12 h",
                "Time zone: Automatic → Europe/Rome",
                "Writing hand: Right → Left",
                "Rotation: Automatic → Locked sideways",
                "Sleep after: 20 min → Never",
                "Model: Balanced → Fast",
                "Effort: Medium → High",
                "Text of answers: Medium → Large",
            ]
        );
    }
}
