//! # History Module
//!
//! The History pane of Settings: the versions of how the tablet was set,
//! latest first, each with when it was made and what it changed. A tap on one
//! shows what it has otherwise than the tablet has now, a row for each
//! setting: what it is and what it would be, and a button that has it so,
//! which then takes it back; and one that does so to all of them. The latest
//! is how the tablet is set, so there is nothing to tap in it. Versions the
//! tablet does not hold are asked of the server once the person goes there.

use std::slice;

use stepanova_core::config::Part;
use stepanova_core::config::Piece;
use stepanova_core::hash::Hash;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Profile;
use stepanova_core::version::Change;
use stepanova_core::version::Stamp;
use stepanova_ui::geom::Area;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;

use crate::os::clock;
use crate::settings::panes::LEFT;
use crate::settings::panes::ROW;
use crate::settings::panes::end;
use crate::settings::panes::lines;
use crate::settings::panes::rule;
use crate::settings::panes::underline;
use crate::store::history::Past;

/* CONSTANTS */

/// How much of the pane's bottom its buttons take.
const FOOT: i32 = 60 + widget::BUTTON + 24;
/// How much of its top a version's heading takes.
const HEAD: i32 = widget::BUTTON + 50;

/* ENUMERATIONS */

/// The widgets of the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A version, by its place in the list.
    Version(usize),
    /// Makes a change of the version chosen, by its place, or takes it back.
    Change(usize),
    /// Shows the rows from this place on.
    From(usize),
    /// Leaves a version, back to the list.
    Others,
    /// What only informs.
    Page,
    /// Makes every change of the version chosen, or takes them all back.
    All,
}

/// What the pane asks of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Deed {
    /// To have the tablet set as these say, in this order.
    Set(Vec<Piece>),
    /// To ask the server for the versions from this one on.
    Older(Hash),
}

/* API STRUCTURES */

/// What the pane shows: the versions had so far, and a row for each whose
/// changes are known; the one chosen, if one is; the row it shows from; the
/// version the server is asked to tell from, and why it last told none.
#[derive(Default)]
pub(crate) struct History {
    chosen: Option<Chosen>,
    fault: Option<String>,
    asking: Option<Hash>,
    past: Vec<Past>,
    rows: Vec<Row>,
    skip: usize,
    /// Whether the person still waits for the versions asked for.
    waits: bool,
}

/* STRUCTURES */

/// A version chosen: when it was made, and what makes how the tablet was set
/// as it was chosen into it.
struct Chosen {
    changes: Vec<Change<Piece>>,
    time: Stamp,
}

/// A version in the list: when it was made, and the names of what changed.
struct Row {
    names: String,
    time: Stamp,
}

/* IMPLEMENTATIONS */

impl History {
    /// Shows the list from its top, of `past`, the versions the tablet holds.
    pub(crate) fn open(&mut self, past: Vec<Past>) {
        *self = Self {
            rows: rows(&past),
            past,
            ..Self::default()
        };
    }

    /// Takes `past`, the versions the tablet holds after one more was made,
    /// keeping those had of the server.
    pub(crate) fn renew(&mut self, past: Vec<Past>) {
        let last = past.last().map(|past| &past.head);
        let older = self
            .past
            .iter()
            .skip_while(|past| Some(&past.head) != last)
            .skip(1);
        self.past = [past.clone(), older.cloned().collect()].concat();
        self.rows = rows(&self.past);
    }

    /// Takes what the server told of the versions from `from` on, and shows
    /// them, if they were asked for.
    pub(crate) fn heard(
        &mut self,
        from: Hash,
        told: Result<Vec<Past>, String>,
    ) {
        if self
            .asking
            .take_if(|asked| *asked == from)
            .is_none()
        {
            return;
        }
        match told {
            Err(why) => self.fault = Some(why),
            Ok(older) => {
                let next = self.rows.len();
                self.past.extend(older);
                self.rows = rows(&self.past);
                if self.waits {
                    let last = self.rows.len().saturating_sub(1);
                    self.skip = next.min(last);
                }
            },
        }
    }

    /// Takes a tap on `id`, the tablet being set as `now` says. Returns what
    /// that asks for, if anything.
    pub(crate) fn tap(&mut self, id: Id, now: &Profile) -> Option<Deed> {
        self.fault = None;
        self.waits = false;
        match id {
            Id::Version(n) => {
                let past = self.past.get(n)?;
                self.chosen = Some(Chosen {
                    changes: now.changes(&past.profile),
                    time: past.head.time,
                });
                self.skip = 0;
            },
            Id::Change(n) => {
                let change = self
                    .chosen
                    .as_ref()?
                    .changes
                    .get(n)?;
                return Some(Deed::Set(turned(slice::from_ref(change), now)));
            },
            Id::All => {
                let changes = &self.chosen.as_ref()?.changes;
                return Some(Deed::Set(turned(changes, now)));
            },
            Id::From(n) if self.chosen.is_none() && n >= self.rows.len() => {
                self.asking = self.rest();
                self.waits = true;
                return self.asking.map(Deed::Older);
            },
            Id::From(n) => self.skip = n,
            Id::Others => {
                self.chosen = None;
                self.skip = 0;
            },
            Id::Page => {},
        }
        None
    }

    /// Adds the pane from `y` down to `right`, on a `size` screen, the tablet
    /// being set as `now` says.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        size: (i32, i32),
        now: &Profile,
    ) {
        let floor = size.1 - FOOT;
        let clock = now.settings.clock;
        let Some(chosen) = &self.chosen else {
            let fits = self.fits((y, floor));
            self.rows
                .iter()
                .enumerate()
                .skip(self.skip)
                .take(fits)
                .zip(0..)
                .for_each(|((n, row), at)| {
                    let area =
                        Area::sized(LEFT, y + at * ROW, right - LEFT, ROW);
                    row.view(scene, n, area, clock);
                });
            let more = self.rest().is_some();
            let ends = (self.rows.len(), more);
            let x = feet(scene, floor, (self.skip, fits), ends, LEFT);
            if let Some(fault) = &self.fault {
                let at = Area::sized(x, floor + 24 + 20, right - x, 31);
                let id = Id::Page;
                widget::text(scene, id, at, fault, SMALL, TEXT_SECONDARY);
            }
            return;
        };
        chosen.view(scene, (y, right), now);
        let y = y + HEAD;
        let fits = self.fits((y, floor));
        chosen
            .changes
            .iter()
            .enumerate()
            .skip(self.skip)
            .take(fits)
            .zip(0..)
            .for_each(|((n, change), at)| {
                let area = Area::sized(LEFT, y + at * ROW, right - LEFT, ROW);
                shown(scene, n, area, (change, now));
            });
        let others = Id::Others;
        let at = (LEFT, floor + 24);
        let x = LEFT + widget::button(scene, others, at, "Other versions") + 16;
        let ends = (chosen.changes.len(), false);
        feet(scene, floor, (self.skip, fits), ends, x);
    }
}

impl Chosen {
    /// Adds when it was made, and the button for all its changes, from `y`
    /// up to `right`.
    fn view(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        now: &Profile,
    ) {
        let id = Id::Page;
        let at = Area::sized(LEFT, y + 15, right - LEFT, 41);
        let time = when(self.time, now.settings.clock);
        widget::text(scene, id, at, &time, HEADING, TEXT_PRIMARY);
        if self.changes.is_empty() {
            end(scene, id, (right, y + 18), "Now", SMALL);
        }
        let made = self
            .changes
            .iter()
            .all(|change| change.made(now));
        let label = match made {
            false => "Restore all",
            true => "Undo all",
        };
        if self.changes.len() > 1 {
            let x = right - widget::breadth(label);
            widget::button(scene, Id::All, (x, y), label);
        }
        rule(scene, id, (y + widget::BUTTON, right));
    }
}

impl Row {
    /// Adds the row, version `n`, in `area`.
    fn view(&self, scene: &mut Scene<Id>, n: usize, area: Area, clock: Clock) {
        let id = match n {
            0 => Id::Page,
            n => Id::Version(n),
        };
        let (x, y, _, _) = area.bounds().unwrap_or_default();
        let (wide, _) = area.size();
        let now = widget::measure("Now", SMALL) + 32;
        let room = if n == 0 { now } else { 0 };
        let at = Area::sized(x, y, wide - room, ROW);
        let words = (&*when(self.time, clock), &*self.names);
        lines(scene, id, at, words);
        underline(scene, id, area);
        match n {
            0 => end(scene, id, (x + wide, y + 36), "Now", SMALL),
            _ => scene.target(id, area),
        }
    }
}

/// Adds row `n`, `change`, in `area`: what it is of, what it is and would be,
/// and the button that makes it, or takes it back if that is how the tablet
/// is set `now`.
fn shown(
    scene: &mut Scene<Id>,
    n: usize,
    area: Area,
    (change, now): (&Change<Piece>, &Profile),
) {
    let (x, y, right, _) = area.bounds().unwrap_or_default();
    let told = change.told(now.settings.clock);
    let room = area.size().0 - widget::breadth("Restore") - 32;
    let words = (&*change.name(), &*fitted(&told, room));
    let at = Area::sized(x, y, room, ROW);
    lines(scene, Id::Page, at, words);
    underline(scene, Id::Page, area);
    let label = match change.made(now) {
        false => "Restore",
        true => "Undo",
    };
    let at = (
        right - widget::breadth(label),
        y + (ROW - widget::BUTTON) / 2,
    );
    widget::button(scene, Id::Change(n), at, label);
}

/// What `told` says a change is, from what to what, in a line of `room`
/// pixels, each of the two having half of it at least.
fn fitted(told: &[String], room: i32) -> String {
    let [was, is] = told else {
        return told.concat();
    };
    let is = format!(" → {is}");
    let rest = room - widget::measure(&format!("…{is}"), SMALL);
    let was = widget::wrap(was, SMALL, rest.max(room / 2), 1);
    format!("{}{is}", was.concat())
}

/// Adds the buttons to the rows after and before the `fits` shown from
/// `skip`, of `len`, or of more than those, under `floor` from `x` on.
/// Returns where the next goes.
fn feet(
    scene: &mut Scene<Id>,
    floor: i32,
    (skip, fits): (usize, usize),
    (len, more): (usize, bool),
    x: i32,
) -> i32 {
    let next = skip + fits;
    let older = (next < len || more).then_some((next.min(len), "Older"));
    let newer = (skip > 0).then(|| (skip.saturating_sub(fits), "Newer"));
    older
        .into_iter()
        .chain(newer)
        .fold(x, |x, (from, label)| {
            let id = Id::From(from);
            if from > skip {
                scene.run(id);
            }
            x + widget::button(scene, id, (x, floor + 24), label) + 16
        })
}

/// What has `changes` made, the tablet being set as `now` says; or, if they
/// are, taken back, the last first.
fn turned(changes: &[Change<Piece>], now: &Profile) -> Vec<Piece> {
    let made = changes
        .iter()
        .all(|change| change.made(now));
    let mut changes: Vec<&Change<Piece>> = changes.iter().collect();
    if made {
        changes.reverse();
    }
    changes
        .into_iter()
        .scan(now.clone(), |now, change| {
            let piece = change.making(!made, now);
            now.put(piece.clone());
            Some(piece)
        })
        .collect()
}

/// The row of each of `past`, latest first, as far as the version it followed
/// is known; the first of all followed the settings a tablet begins with. One
/// that changed none was made as the tablet was found in another time zone.
fn rows(past: &[Past]) -> Vec<Row> {
    let first = Profile::default();
    past.iter()
        .enumerate()
        .map_while(|(n, version)| {
            let before = match (past.get(n + 1), version.head.parent) {
                (Some(before), _) => &before.profile,
                (None, Some(_)) => return None,
                (None, None) => &first,
            };
            let changes = before.changes(&version.profile);
            let names: Vec<String> = changes
                .iter()
                .map(Change::name)
                .collect();
            Some(Row {
                names: match (names.is_empty(), version.head.parent) {
                    (false, _) => names.join(" \u{b7} "),
                    (true, Some(_)) => Part::Zone.name().to_owned(),
                    (true, None) => "Standard".to_owned(),
                },
                time: version.head.time,
            })
        })
        .collect()
}

/// When `at` was, as a row says it: "Today, 14:05".
fn when(at: Stamp, clock: Clock) -> String {
    let day = clock::ago(at);
    let (first, rest) = day.split_at(1);
    format!(
        "{}{rest}, {}",
        first.to_uppercase(),
        clock::hour(at, clock)
    )
}

/* Utilities for History */

impl History {
    /// The version the last had follows, which the server is to tell from, if
    /// it follows one.
    fn rest(&self) -> Option<Hash> {
        self.past.last()?.head.parent
    }

    /// How many rows fit between `y.0` and `y.1`.
    fn fits(&self, y: (i32, i32)) -> usize {
        ((y.1 - y.0) / ROW).max(1) as usize
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::hash::DeviceID;
    use stepanova_core::version::Head;
    use stepanova_ui::scene::Look;
    use stepanova_ui::scene::Node;

    const SIZE: (i32, i32) = (1620, 2160);

    /// The versions numbered `numbers`, each having the tablet sleep after as
    /// many minutes and following the one numbered one less, down to 0.
    fn versions(numbers: impl DoubleEndedIterator<Item = u16>) -> Vec<Past> {
        numbers
            .rev()
            .map(|n| Past {
                profile: slept(n),
                head: Head {
                    parent: n.checked_sub(1).map(named),
                    device: DeviceID::new([1; 16]),
                    time: Stamp(n.into()),
                    tree: named(n),
                    next: 0,
                },
            })
            .collect()
    }

    /// The hash of version `n`.
    fn named(n: u16) -> Hash {
        Hash::of(&n.to_le_bytes())
    }

    /// How the tablet is set to sleep after `idle` minutes.
    fn slept(idle: u16) -> Profile {
        let mut profile = Profile::default();
        profile.settings.idle = idle;
        profile
    }

    /// The pane as it is drawn, the tablet being set as `now` says.
    fn drawn(history: &History, now: &Profile) -> Scene<Id> {
        let mut scene = Scene::new();
        history.view(&mut scene, (180, 1540), SIZE, now);
        scene
    }

    /// The words `history` shows.
    fn words(history: &History) -> Vec<String> {
        drawn(history, &slept(0))
            .nodes()
            .iter()
            .filter_map(|node| match &node.look {
                Look::Label { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn older_versions_are_asked_of_the_server_once_gone_to() {
        let now = slept(0);
        let mut history = History::default();
        history.open(versions(5..40));
        assert_eq!(
            history.rows.len(),
            34,
            "the last follows one unknown"
        );
        let fits = history.fits((180, SIZE.1 - FOOT));
        let next = Id::From(fits);
        assert!(
            drawn(&history, &now)
                .find(next)
                .is_some()
        );
        assert_eq!(
            history.tap(next, &now),
            None,
            "there are more here"
        );
        assert!(
            drawn(&history, &now)
                .find(Id::From(34))
                .is_none()
        );
        history.tap(Id::From(2 * fits), &now);
        let last = Id::From(34);
        assert!(
            drawn(&history, &now)
                .find(last)
                .is_some()
        );
        let asked = history.tap(last, &now);
        assert_eq!(asked, Some(Deed::Older(named(4))));
        let why = "The server cannot be reached.".to_owned();
        history.heard(named(4), Err(why.clone()));
        assert!(words(&history).contains(&why));
        assert_eq!(history.tap(last, &now), asked, "and again");
        assert!(!words(&history).contains(&why));
        history.heard(named(9), Ok(versions(0..9)));
        assert_eq!(history.rows.len(), 34, "not what was asked for");
        history.heard(named(4), Ok(versions(0..5)));
        assert_eq!(history.rows.len(), 40, "down to the first");
        assert_eq!(history.rest(), None);
        history.renew(versions(6..42));
        assert_eq!(
            history.rows.len(),
            42,
            "what the server told is kept"
        );
    }

    #[test]
    fn a_version_shows_what_it_has_otherwise_until_all_of_it_is_made() {
        let mut history = History::default();
        history.open(versions(0..3));
        let mut now = slept(2);
        now.settings.clock = Clock::Half;
        assert_eq!(history.tap(Id::Version(2), &now), None);
        let then = slept(0);
        let pieces = then.changes(&now);
        assert_eq!(pieces.len(), 2);
        let label = |now: &Profile, id: Id| {
            let shown = drawn(&history, now);
            let label = shown
                .nodes()
                .iter()
                .filter(|node| node.id == id)
                .find_map(|node| match &node.look {
                    Look::Label { text, .. } => Some(text.clone()),
                    _ => None,
                });
            label.unwrap()
        };
        assert_eq!(label(&now, Id::All), "Restore all");
        assert_eq!(label(&now, Id::Change(0)), "Restore");
        assert_eq!(label(&then, Id::All), "Undo all");
        assert_eq!(label(&then, Id::Change(1)), "Undo");
        let mut half = then.clone();
        half.settings.clock = Clock::Half;
        assert_eq!(
            label(&half, Id::All),
            "Restore all",
            "not all is made"
        );
        let made = |deed: Option<Deed>, now: &Profile| {
            let mut now = now.clone();
            let Some(Deed::Set(pieces)) = deed else {
                panic!("nothing to set: {deed:?}");
            };
            pieces
                .into_iter()
                .for_each(|piece| now.put(piece));
            now
        };
        assert_eq!(made(history.tap(Id::All, &now), &now), then);
        assert_eq!(made(history.tap(Id::All, &then), &then), now);
        assert_eq!(made(history.tap(Id::All, &half), &half), then);
        history.tap(Id::Others, &now);
        assert!(
            drawn(&history, &now)
                .find(Id::Version(2))
                .is_some()
        );
    }

    #[test]
    fn a_version_the_tablet_is_set_as_is_marked_as_that() {
        let mut history = History::default();
        history.open(versions(0..3));
        history.tap(Id::Version(1), &slept(1));
        let marked = |history: &History| {
            words(history)
                .iter()
                .any(|word| word == "Now")
        };
        assert!(marked(&history));
        history.tap(Id::Version(1), &slept(0));
        assert!(!marked(&history), "it has something otherwise");
    }

    #[test]
    fn a_journey_is_told_by_the_time_zone() {
        let mut past = versions(0..2);
        past[0].profile = Profile {
            zone: "Asia/Tokyo".into(),
            ..past[1].profile.clone()
        };
        let names: Vec<String> = rows(&past)
            .into_iter()
            .map(|row| row.names)
            .collect();
        assert_eq!(names[0], "Time zone");
    }

    #[test]
    fn a_long_value_leaves_room_for_the_one_it_would_be() {
        let long = "Neural networks, Philosophy, Attention and more";
        let told = |was: &str, is: &str, room| {
            let told = [was, is].map(str::to_owned);
            let line = fitted(&told, room);
            (widget::measure(&line, SMALL) <= room, line)
        };
        let whole = told("20 min", "1 h", 500);
        assert_eq!(whole, (true, "20 min → 1 h".to_owned()));
        let (fits, line) = told(long, "All documents", 500);
        assert!(
            fits && line.ends_with("… → All documents"),
            "{line}"
        );
        let (_, line) = told(long, long, 500);
        assert!(line.starts_with("Neural networks"), "{line}");
        let only = fitted(&["Changed".to_owned()], 500);
        assert_eq!(only, "Changed", "what became of it");
    }

    #[test]
    fn the_names_of_many_changes_stop_short_of_the_mark_of_the_latest() {
        let now = slept(0);
        let mut history = History::default();
        history.open(versions(0..3));
        let scene = drawn(&history, &now);
        let ends = |row: Id| {
            let names = scene
                .nodes()
                .iter()
                .filter(|node| node.id == row);
            let label = |node: &&Node<Id>| match &node.look {
                Look::Label { text, .. } => text == "Sleep after",
                _ => false,
            };
            names
                .filter(label)
                .filter_map(|node| node.area.bounds())
                .map(|(_, _, right, _)| right)
                .max()
        };
        let mark = 1540 - widget::measure("Now", SMALL);
        assert!(ends(Id::Page).unwrap() < mark);
        assert_eq!(ends(Id::Version(1)), Some(1539), "to the margin");
    }

    #[test]
    fn older_versions_that_come_do_not_move_what_is_read() {
        let now = slept(0);
        let mut history = History::default();
        history.open(versions(5..40));
        let asked = history.tap(Id::From(34), &now);
        assert_eq!(asked, Some(Deed::Older(named(4))));
        history.tap(Id::Version(30), &now);
        let before = words(&history);
        history.heard(named(4), Ok(versions(0..5)));
        assert_eq!(words(&history), before);
    }
}
