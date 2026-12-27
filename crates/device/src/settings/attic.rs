//! # Attic Module
//!
//! The other half of Settings' Storage: what the server keeps beside the
//! library as it is. The bar has its disk; then come the documents deleted,
//! the last one first, each with the way to have it back, and the documents
//! with old versions, those that take the most first. A bin lets go of one for
//! good, which nothing but a tap here ever does; it can be undone until the
//! pane is left, and only then does the server hear of it.

use std::collections::HashMap;

use stepanova_core::wire::Erased;
use stepanova_core::wire::Held;
use stepanova_core::wire::Holdings;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::list;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::FILL_BEHIND;
use stepanova_ui::token::FILL_DEEP;
use stepanova_ui::token::FILL_EMPTY;
use stepanova_ui::token::FILL_LEVEL;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::widget;
use stepanova_ui::widget::Mode;

use crate::os::clock::day;
use crate::os::device::Disk;
use crate::os::device::volume;
use crate::settings::panes::LEFT;
use crate::settings::panes::ROW;
use crate::settings::panes::disk;
use crate::settings::panes::lines;
use crate::settings::panes::rule;

/* CONSTANTS */

/// How tall the heading of a list is.
const HEAD: i32 = 80;
/// How far a rule and the air around it reach.
const RULE: i32 = 50;
/// How much of a row the bin takes at its end.
const BIN: i32 = 74;
/// How far from the end of a heading its pager's middle is.
const PAGER: i32 = 110;

/* TYPE ALIASES */

/// The way to a page of a list.
type Turn = fn(usize) -> Id;

/* ENUMERATIONS */

/// The widgets of the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// Takes back that something goes for good.
    Undo(Erased),
    /// Lets go of something for good.
    Erase(Erased),
    /// Has a document deleted, which was at this version, come back.
    Restore(Erased),
    /// A page of the documents deleted.
    Gone(usize),
    /// A page of the documents with old versions.
    Old(usize),
    /// A choice of whether Storage shows the server, not the tablet.
    Side(bool),
    /// What only informs.
    Pane,
}

/// What became of something listed since the pane was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Fate {
    /// It could not come back: why.
    Failed(String),
    /// The server was asked to have it back.
    Returning,
    Returned,
    /// It goes for good once the pane is left.
    Erased,
}

/* API STRUCTURES */

/// What the pane shows: what the server told, and what the person did since.
#[derive(Default)]
pub(crate) struct Attic {
    fates: HashMap<Erased, Fate>,
    /// What goes for good, whether or not the server heard yet.
    going: Vec<Erased>,
    told: Option<Holdings>,
    /// The pages of the documents deleted, and of those with old versions.
    pages: (usize, usize),
    /// Whether Storage shows this, and not the tablet.
    shown: bool,
}

/* IMPLEMENTATIONS */

impl Attic {
    /// Takes that the server holds `told`, or that it does not say: then only
    /// a person already here still sees what it told before.
    pub(crate) fn hear(&mut self, told: Option<Holdings>) {
        if told.is_some() || !self.shown {
            self.told = told;
        }
    }

    /// Takes that `going` goes for good, though the server may not have heard.
    pub(crate) fn expect(&mut self, going: Vec<Erased>) {
        let fresh = going
            .into_iter()
            .filter(|what| !self.going.contains(what))
            .collect::<Vec<Erased>>();
        self.going.extend(fresh);
    }

    /// Takes what became of asking to have back `what`: why not, if not.
    pub(crate) fn returned(
        &mut self,
        what: Erased,
        outcome: Result<(), String>,
    ) {
        let fate = match outcome {
            Err(why) => Fate::Failed(why),
            Ok(()) => Fate::Returned,
        };
        if self.fates.contains_key(&what) {
            self.fates.insert(what, fate);
        }
    }

    /// Does what a tap on `id` asks here; what is asked of the server to have
    /// back, if that is it.
    pub(crate) fn tap(&mut self, id: Id) -> Option<Erased> {
        match id {
            Id::Side(server) => self.shown = server,
            Id::Gone(page) => self.pages.0 = page,
            Id::Old(page) => self.pages.1 = page,
            Id::Erase(what) => {
                self.fates
                    .insert(what, Fate::Erased);
            },
            Id::Undo(what) => {
                self.fates.remove(&what);
            },
            Id::Restore(what) => {
                self.fates
                    .insert(what, Fate::Returning);
                return Some(what);
            },
            Id::Pane => {},
        }
        None
    }

    /// Leaves the pane. Returns what goes for good now.
    pub(crate) fn leave(&mut self) -> Vec<Erased> {
        (self.shown, self.pages) = (false, (0, 0));
        let gone: Vec<Erased> = self
            .fates
            .drain()
            .filter(|(_, fate)| *fate == Fate::Erased)
            .map(|(what, _)| what)
            .collect();
        self.expect(gone.clone());
        gone
    }

    /// Whether Storage shows the server, and not the tablet.
    pub(super) fn shows(&self) -> bool {
        self.shown && self.told.is_some()
    }

    /// Adds the choice between the tablet and the server, in a row that ends
    /// at the top right corner `at`, once the server told what it holds.
    pub(super) fn sides(&self, scene: &mut Scene<Id>, at: (i32, i32)) {
        if self.told.is_some() {
            let options = [
                (Id::Side(false), "This tablet", !self.shown),
                (Id::Side(true), "Server", self.shown),
            ];
            widget::choices(scene, at, &options);
        }
    }

    /// Adds the pane from `y` down to `floor`, up to `right`.
    pub(super) fn view(
        &self,
        scene: &mut Scene<Id>,
        ((y, floor), right): ((i32, i32), i32),
    ) {
        let Some(told) = &self.told else {
            return;
        };
        let gone = self.left(&told.deleted, true);
        let old = self.left(&told.old, false);
        let less = |all: u64, held: &[Held], left: &[&Held]| {
            let bytes = |held: &Held| held.bytes;
            let was: u64 = held.iter().map(bytes).sum();
            let is: u64 = left
                .iter()
                .map(|held| held.bytes)
                .sum();
            all.saturating_sub(was.saturating_sub(is))
        };
        let past = less(told.past, &told.old, &old);
        let deleted = less(told.gone, &told.deleted, &gone);
        let went = told.past + told.gone - past - deleted;
        let used = told.used.saturating_sub(went);
        let ours = told.library + past + deleted;
        let space = Disk {
            size: told.size,
            used,
        };
        let parts = [
            ("Library", told.library, FILL_LEVEL),
            ("Old versions", past, FILL_DEEP),
            ("Deleted", deleted, FILL_EMPTY),
            ("Other", used.saturating_sub(ours), FILL_BEHIND),
        ];
        let y = disk(scene, Id::Pane, (y, right), space, &parts);
        let both = !gone.is_empty() && !old.is_empty();
        let heads = (RULE + HEAD) * if both { 2 } else { 1 };
        let room = usize::try_from((floor - y - heads) / ROW).unwrap_or(0);
        let (above, below) = shared(room, (gone.len(), old.len()));
        let lists = [
            (true, gone, above, self.pages.0),
            (false, old, below, self.pages.1),
        ];
        lists
            .into_iter()
            .filter(|(_, held, ..)| !held.is_empty())
            .fold(y, |y, (whole, held, fits, page)| {
                let y = rule(scene, Id::Pane, (y, right));
                let (shown, at) = list::page(&held, fits, page);
                heading(scene, (y, right), whole, at);
                shown
                    .iter()
                    .fold(y + HEAD, |y, held| {
                        self.row(scene, (y, right), held, whole);
                        y + ROW
                    })
            });
    }

    /// Those of `held` that did not go for good before the pane was opened:
    /// all of each, or its old versions alone, as `whole` says.
    fn left<'a>(&self, held: &'a [Held], whole: bool) -> Vec<&'a Held> {
        held.iter()
            .filter(|held| {
                !self
                    .going
                    .contains(&what(held, whole))
            })
            .collect()
    }

    /// The row of `held` at `y`, up to `right`: a document deleted, if it goes
    /// `whole`, or one with old versions.
    fn row(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        held: &Held,
        whole: bool,
    ) {
        let what = what(held, whole);
        let fate = self.fates.get(&what);
        let kind = held.root.name();
        let many = match held.count {
            1 => "1 old version".to_owned(),
            n => format!("{n} old versions"),
        };
        let facts = match (fate, whole, held.time) {
            (Some(Fate::Failed(why)), ..) => why.clone(),
            (Some(Fate::Returning), ..) => "Restoring…".to_owned(),
            (Some(Fate::Returned), ..) => "Restored".to_owned(),
            (Some(Fate::Erased), true, _) => "Deleted for good".to_owned(),
            (Some(Fate::Erased), false, _) => {
                format!("{many} deleted for good")
            },
            (None, true, Some(at)) => format!("{kind}, deleted {}", day(at)),
            (None, true, None) => kind.to_owned(),
            (None, false, _) => format!("{kind}, {many}"),
        };
        let mut end = right;
        let middle = y + (ROW - widget::BUTTON) / 2;
        let button = |scene: &mut Scene<Id>, end: i32, id, says| {
            let x = end - widget::breadth(says);
            widget::button(scene, id, (x, middle), says);
            x - 24
        };
        match fate {
            Some(Fate::Erased) => {
                end = button(scene, end, Id::Undo(what), "Undo");
            },
            Some(Fate::Returning | Fate::Returned) => {},
            Some(Fate::Failed(_)) | None => {
                let side = widget::ITEM as i32;
                let at = y + (ROW - side) / 2;
                let area = Area::sized(right - side, at, side, side);
                let bin = Id::Erase(what);
                widget::item(scene, bin, area, Icon::Bin, Mode::Button);
                end -= BIN;
                if whole {
                    end = button(scene, end, Id::Restore(what), "Restore");
                }
                let size = volume(held.bytes);
                let wide = widget::measure(&size, BODY) + 2;
                let area = Area::sized(end - wide, y + 36, wide, 36);
                let look = Look::label(&size, BODY, TEXT_PRIMARY, Align::End);
                scene.push(Id::Pane, area, look);
                end -= wide + 32;
            },
        }
        let area = Area::sized(LEFT, y, end - LEFT, ROW);
        lines(scene, Id::Pane, area, (&held.title, &facts));
    }
}

/// What goes of `held`: all of it, or its old versions alone.
fn what(held: &Held, whole: bool) -> Erased {
    Erased {
        head: held.head,
        doc: held.doc,
        whole,
    }
}

/// How many rows each of two lists of `lens` has, of `room`: half each, and
/// what one has no use for goes to the other; one at the least.
fn shared(room: usize, lens: (usize, usize)) -> (usize, usize) {
    let half = room / 2;
    let above = lens
        .0
        .min(half.max(room.saturating_sub(lens.1)));
    (above.max(1), room.saturating_sub(above).max(1))
}

/// The heading at `y` of the documents deleted, if they go `whole`, or of
/// those with old versions, with its pager at its end.
fn heading(
    scene: &mut Scene<Id>,
    (y, right): (i32, i32),
    whole: bool,
    at: (usize, usize),
) {
    let (name, turn): (_, Turn) = match whole {
        false => ("Old versions", Id::Old),
        true => ("Deleted", Id::Gone),
    };
    let area = Area::sized(LEFT, y + 15, 500, 41);
    widget::text(scene, Id::Pane, area, name, HEADING, TEXT_PRIMARY);
    widget::pager(scene, (Id::Pane, turn), (right - PAGER, y), at);
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::hash::DocID;
    use stepanova_core::hash::Hash;
    use stepanova_core::meta::Root;
    use stepanova_core::version::Stamp;

    const RIGHT: i32 = 1540;
    /// Where the pane starts and ends, on a screen that stands.
    const UPRIGHT: (i32, i32) = (153, 2080);
    /// The same on one that lies.
    const LYING: (i32, i32) = (153, 1540);

    fn held(n: u8, time: Option<Stamp>) -> Held {
        Held {
            title: format!("Document {n}"),
            doc: DocID::new([n; 16]),
            head: Hash::of(&[n]),
            root: Root::Pdf,
            bytes: 10_000_000,
            count: n.into(),
            time,
        }
    }

    /// The pane once a server told of `gone` documents deleted, and of `old`
    /// with old versions.
    fn told(gone: u8, old: u8) -> Attic {
        let mut attic = Attic::default();
        let deleted = (1..=gone).map(|n| held(n, Some(Stamp(1))));
        let past = (101..=100 + old).map(|n| held(n, None));
        attic.hear(Some(Holdings {
            deleted: deleted.collect(),
            old: past.collect(),
            size: 25_000_000_000,
            library: 900_000_000,
            used: 4_100_000_000,
            past: 10_000_000 * u64::from(old),
            gone: 10_000_000 * u64::from(gone),
        }));
        attic.tap(Id::Side(true));
        attic
    }

    fn drawn(attic: &Attic, of: (i32, i32)) -> Scene<Id> {
        let mut scene = Scene::new();
        attic.view(&mut scene, (of, RIGHT));
        scene
    }

    fn words(attic: &Attic) -> Vec<String> {
        drawn(attic, UPRIGHT)
            .nodes()
            .iter()
            .filter_map(|node| match &node.look {
                Look::Label { text, .. } => Some(text.to_string()),
                _ => None,
            })
            .collect()
    }

    fn says(attic: &Attic, what: &str) -> bool {
        words(attic)
            .iter()
            .any(|word| word == what)
    }

    #[test]
    fn both_lists_fit_however_long_they_are_and_the_screen_is_held() {
        for of in [UPRIGHT, LYING] {
            for lens in [
                (0, 0),
                (1, 0),
                (0, 40),
                (3, 40),
                (40, 40),
                (40, 2),
            ] {
                let scene = drawn(&told(lens.0, lens.1), of);
                let mut ends: Vec<(i32, i32)> = scene
                    .nodes()
                    .iter()
                    .filter_map(|node| node.area.bounds())
                    .map(|(.., x, y)| (x, y))
                    .collect();
                ends.retain(|(x, y)| *x > RIGHT + 2 || *y > of.1);
                assert_eq!(ends, [], "{lens:?} in {of:?}");
            }
        }
        assert_eq!(shared(13, (40, 40)), (6, 7));
        assert_eq!(shared(13, (3, 40)), (3, 10));
        assert_eq!(shared(13, (40, 2)), (11, 2));
    }

    #[test]
    fn what_the_legend_names_stays_apart() {
        let mut attic = told(1, 1);
        let before = attic.told.take().unwrap();
        attic.hear(Some(Holdings {
            size: 994_700_000_000,
            library: 111_100_000_000,
            used: 888_800_000_000,
            past: 222_200_000_000,
            gone: 222_200_000_000,
            ..before
        }));
        let scene = drawn(&attic, UPRIGHT);
        let ends: Vec<(i32, i32)> = scene
            .nodes()
            .iter()
            .filter_map(|node| node.area.bounds())
            .filter(|(_, top, ..)| *top == UPRIGHT.0 + 138)
            .map(|(left, _, right, _)| (left, right))
            .collect();
        assert_eq!(ends.len(), 8, "four names, each with its size");
        assert!(
            ends.chunks(2)
                .zip(ends.chunks(2).skip(1))
                .all(|(one, next)| next[0].0 - one[1].1 >= 32 + 24),
            "{ends:?}"
        );
    }

    #[test]
    fn what_is_let_go_of_can_be_undone_until_the_pane_is_left() {
        let mut attic = told(2, 2);
        let [one, two] = [1, 2].map(|n| what(&held(n, None), true));
        let old = what(&held(101, None), false);
        [one, two, old]
            .into_iter()
            .for_each(|what| assert_eq!(attic.tap(Id::Erase(what)), None));
        assert!(says(&attic, "Deleted for good"));
        assert!(says(&attic, "101 old versions deleted for good"));
        let scene = drawn(&attic, UPRIGHT);
        assert!(
            scene
                .find(Id::Erase(one))
                .is_none()
        );
        assert!(
            scene
                .find(Id::Restore(one))
                .is_none()
        );
        attic.tap(Id::Undo(two));
        assert!(
            drawn(&attic, UPRIGHT)
                .find(Id::Erase(two))
                .is_some()
        );
        let gone = attic.leave();
        assert_eq!(gone.len(), 2);
        assert!(gone.contains(&one) && gone.contains(&old));
        assert!(!attic.shows(), "the tablet, the next time");
        assert_eq!(attic.leave(), [], "once");
        attic.tap(Id::Side(true));
        assert!(
            !says(&attic, "Document 1"),
            "though the server lags"
        );
        assert!(says(&attic, "Document 2"));
        assert!(!says(&attic, "Document 101"));
        assert!(says(&attic, "Document 102"));
        assert!(says(&attic, "4.1 GB"));
    }

    #[test]
    fn a_document_restored_says_so_or_why_not() {
        let mut attic = told(2, 0);
        let one = what(&held(1, None), true);
        assert_eq!(attic.tap(Id::Restore(one)), Some(one));
        assert!(says(&attic, "Restoring…"));
        attic.returned(one, Err("Offline".into()));
        assert!(says(&attic, "Offline"));
        assert_eq!(attic.tap(Id::Restore(one)), Some(one), "again");
        attic.returned(one, Ok(()));
        assert!(says(&attic, "Restored"));
        assert_eq!(attic.leave(), []);
        attic.returned(one, Err("Late".into()));
        assert!(!says(&attic, "Late"));
    }

    #[test]
    fn the_server_is_offered_once_it_told_what_it_holds() {
        let offered = |attic: &Attic| {
            let mut scene = Scene::new();
            attic.sides(&mut scene, (RIGHT, 74));
            scene
                .find(Id::Side(true))
                .is_some()
        };
        let mut attic = Attic::default();
        assert!(!offered(&attic));
        attic.hear(None);
        assert!(!offered(&attic));
        let mut attic = told(1, 1);
        attic.hear(None);
        assert!(
            offered(&attic) && attic.shows(),
            "not under a finger"
        );
        attic.leave();
        attic.hear(None);
        assert!(!offered(&attic));
    }
}
