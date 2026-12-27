//! # Libraries Pane Module
//!
//! The upper part of the Library pane: the libraries the tablet holds, a row
//! each, with how it stands under its name and what can be done to it at the
//! end, the one Stepanova is inside in bold, and one more row to add another.
//! A tap on one steps into it: first the server of the one Stepanova is inside
//! takes what it has yet to, unless the person will not wait for that. Another
//! tap calls it off. One an older build wrote is asked about first, as it is
//! brought up to this build, and one a newer build wrote stays shut. The bin
//! of one removes it from the tablet, after a second tap; the first has none,
//! nor has the one Stepanova is inside. A new library is one of a server of
//! its own: the steps that pair with it take the pane's place.

use std::hash::Hash;

use derive_more::From;
use stepanova_core::hash::DeviceID;
use stepanova_core::wire::Address;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::list;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::Type;
use stepanova_ui::widget;
use stepanova_ui::widget::Mode;

use crate::pair::Ask;
use crate::pair::Door;
use crate::settings::pairing;
use crate::settings::pairing::Asked;
use crate::settings::pairing::Steps;
use crate::settings::pairing::usb;
use crate::settings::panes::LEFT;
use crate::settings::panes::ROW;
use crate::settings::panes::section;
use crate::store::docs::Form;
use crate::store::libraries::Library;

/* CONSTANTS */

/// How large the icon of a library is, and how far from it its name starts.
const ICON: i32 = 36;
const NAMED: i32 = LEFT + ICON + 24;
/// How many show at a time.
const FITS: usize = 5;
/// How far the middle of their pager is from the right edge.
const PAGER: i32 = 110;
/// How wide the button is that the next tap goes to.
const SURE: i32 = 156;
/// How far past the right edge the tile of a tool reaches, its icon ending
/// there.
const PAST: i32 = 20;

/* ENUMERATIONS */

/// The widgets of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, From)]
pub(crate) enum Id {
    /// A part of the steps that pair with a new library's server.
    #[from]
    Steps(pairing::Id),
    /// A library, by its place in the list.
    Library(usize),
    /// The bin of one.
    Bin(usize),
    /// A page of the list.
    Page(usize),
    /// Steps without waiting for what is still to be sent.
    Now,
    /// Has the one Stepanova is inside synced.
    Sync,
    /// Asks for the server of a new library.
    New,
    /// Asks for none after all.
    Cancel,
    /// What only informs.
    Rack,
}

/// What a tap on the list asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Wish {
    /// To remove a library from the tablet.
    Remove(DeviceID),
    /// To step into a library.
    Step(DeviceID),
    /// To pair with a new library's server.
    Pair(Ask),
    /// To sync the one Stepanova is inside, now.
    Sync,
}

/// What a second tap does to a library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// Removes it.
    Remove,
    /// Brings it up to this build, and steps into it.
    Update,
}

/* API STRUCTURES */

/// The libraries as the pane lists them, in order, the step to another, if one
/// is under way, what a second tap does to one, the page that shows, and the
/// steps that pair with the server of a new one, while one is asked for.
#[derive(Default)]
pub(crate) struct Rack {
    pub(crate) libraries: Vec<Library>,
    pub(crate) steps: Option<Steps>,
    asked: Option<(DeviceID, Act)>,
    step: Option<Step>,
    page: usize,
}

/// The library Stepanova is inside: what it is called, how it stands with its
/// server, and whether it has one to sync with.
#[derive(Clone, Copy)]
pub(crate) struct Here<'a> {
    pub(crate) stands: &'a str,
    pub(crate) name: &'a str,
    pub(crate) syncs: bool,
}

/* STRUCTURES */

/// The step into the library `to`: how often the device has rested since it
/// began to send what waits, and whether it is done with that.
struct Step {
    to: DeviceID,
    rests: u32,
    sent: bool,
}

/* IMPLEMENTATIONS */

impl Rack {
    /// Whether there is more than one.
    pub(crate) fn several(&self) -> bool {
        self.libraries.len() > 1
    }

    /// Applies a tap on widget `id`: what it asks for, if anything.
    pub(crate) fn tap(&mut self, id: Id) -> Option<Wish> {
        let asked = self.asked.take();
        let n = match id {
            Id::Library(n) => n,
            Id::Bin(n) => {
                let library = self.libraries.get(n)?;
                let going = (library.id, Act::Remove);
                if asked == Some(going) {
                    return Some(Wish::Remove(library.id));
                }
                self.asked = library.goes().then_some(going);
                return None;
            },
            Id::Page(page) => {
                self.page = page;
                return None;
            },
            Id::Steps(id) => {
                return match self.steps.as_mut()?.tap(id)? {
                    Asked::Pair(ask) => Some(Wish::Pair(ask)),
                    Asked::Address(_) => None,
                };
            },
            Id::New => {
                self.stay();
                self.steps = Some(Steps::new(Door::New, self.near()));
                return None;
            },
            Id::Cancel => {
                self.steps = None;
                return None;
            },
            Id::Now => {
                self.sent();
                return None;
            },
            Id::Sync => return Some(Wish::Sync),
            Id::Rack => return None,
        };
        let Library {
            inside, form, id, ..
        } = *self.libraries.get(n)?;
        match form {
            _ if inside => {},
            _ if self.goal() == Some(id) => self.stay(),
            Form::Older if asked != Some((id, Act::Update)) => {
                self.asked = Some((id, Act::Update));
            },
            Form::Older | Form::Ours => return Some(Wish::Step(id)),
            Form::Other => {},
        }
        None
    }

    /// Begins the step into `library`, which waits for what is to be sent if
    /// any of it can be, as it `sends`.
    pub(crate) fn begin(&mut self, library: DeviceID, sends: bool) {
        self.steps = None;
        self.step = Some(Step {
            sent: !sends,
            to: library,
            rests: 0,
        });
    }

    /// Takes that nothing more is to be waited for.
    pub(crate) fn sent(&mut self) {
        if let Some(step) = &mut self.step {
            step.sent = true;
        }
    }

    /// Takes that the device did what it can for now: the first time that may
    /// have been of what was asked of it before.
    pub(crate) fn rested(&mut self) {
        if let Some(step) = &mut self.step {
            step.rests += 1;
            step.sent |= step.rests > 1;
        }
    }

    /// Calls off the step, if one is under way, and asks for nothing.
    pub(crate) fn stay(&mut self) {
        (self.step, self.asked) = (None, None);
        self.steps = None;
    }

    /// Whether a step waits for what is sent.
    pub(crate) fn waits(&self) -> bool {
        self.step
            .as_ref()
            .is_some_and(|step| !step.sent)
    }

    /// Adds the keyboard, if it is up, on a `size` screen.
    pub(crate) fn keys(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        if let Some(steps) = &self.steps {
            scene.nest(|scene| steps.keys(scene, size));
        }
    }

    /// The library to step into at once, if any.
    pub(crate) fn ready(&self) -> Option<DeviceID> {
        self.step
            .as_ref()
            .filter(|step| step.sent)
            .map(|step| step.to)
    }

    /// Adds the steps to a new library from `y` down to `right`, if one is
    /// asked for. Returns whether it is.
    pub(crate) fn fresh(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
    ) -> bool {
        let Some(steps) = &self.steps else {
            return false;
        };
        let ids = (Id::Rack, Some((Id::Cancel, "Cancel")));
        let y = section(scene, ids, (y, right), "New library");
        scene.nest(|scene| {
            steps.view(scene, (y, right));
        });
        true
    }

    /// Adds the libraries from `y` down to `right`, and what asks for a new
    /// one, with what is told of the one Stepanova is inside. Returns where that
    /// ends.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        here: Here,
    ) -> i32 {
        let all: Vec<(usize, &Library)> = self
            .libraries
            .iter()
            .enumerate()
            .collect();
        let (shown, at) = list::page(&all, FITS, self.page);
        let y = shown
            .iter()
            .fold(y, |y, (n, library)| {
                self.row(scene, (y, right), (*n, library), here);
                y + ROW
            });
        let new = (Id::New, Icon::Plus);
        scene.target(Id::New, Area::sized(LEFT, y, right - LEFT, ROW));
        named(scene, new, (y, right), ("New library", BODY, ""));
        let id = Id::Rack;
        widget::pager(scene, (id, Id::Page), (right - PAGER, y), at);
        y + ROW
    }
}

/* Utilities for Rack */

impl Rack {
    /// The server a new library may be of without its address being typed:
    /// the computer at the end of the USB link, unless one there is has it.
    fn near(&self) -> Vec<Address> {
        let taken = self
            .libraries
            .iter()
            .filter_map(|library| library.bond.as_ref())
            .any(|bond| bond.address == usb());
        (!taken)
            .then(usb)
            .into_iter()
            .collect()
    }

    /// The library a step under way is to, if one is.
    fn goal(&self) -> Option<DeviceID> {
        self.step
            .as_ref()
            .map(|step| step.to)
    }

    /// Adds what can be done to library `n` at the end of its row, at `y`: to
    /// sync the one Stepanova is inside, if it `syncs`; to remove another, by
    /// its bin; or the button the next tap goes to, if one was asked for.
    /// Returns where what is before it ends.
    fn act(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        (n, library): (usize, &Library),
        syncs: bool,
    ) -> i32 {
        let asked = self
            .asked
            .filter(|(id, _)| *id == library.id);
        let going = self.goal() == Some(library.id);
        let sure = match asked {
            _ if going && self.waits() => Some((Id::Now, "Open now")),
            Some((_, Act::Update)) => Some((Id::Library(n), "Update")),
            Some((_, Act::Remove)) => Some((Id::Bin(n), "Remove")),
            None => None,
        };
        let top = y + (ROW - widget::BUTTON) / 2;
        let area = Area::sized(right - SURE, top, SURE, widget::BUTTON);
        match sure {
            Some((id, says)) => widget::firm(scene, id, area, says),
            None if library.inside && syncs => {
                tool(scene, Id::Sync, (y, right), Icon::Sync);
            },
            None if library.goes() && self.step.is_none() => {
                tool(scene, Id::Bin(n), (y, right), Icon::Bin);
            },
            None => return right,
        }
        right - SURE - 24
    }

    /// Library `n` of the list, at `y`: its name, in bold if Stepanova is
    /// inside it, how it stands, as `here` tells of that one, and what can be
    /// done to it.
    fn row(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        (n, library): (usize, &Library),
        here: Here,
    ) {
        let id = Id::Library(n);
        let (name, kind) = match library.inside {
            false => (&*library.name, BODY),
            true => (among(&library.name, here.name), BODY_STRONG),
        };
        let going = self.goal() == Some(library.id);
        let says = match (going, library.form, library.waits) {
            _ if library.inside => here.stands.to_owned(),
            (true, ..) => "Opening\u{2026}".into(),
            (_, Form::Other, _) => "Needs a newer Stepanova".into(),
            _ if library.bond.is_none() => "Not paired".into(),
            (_, _, 0) => String::new(),
            (_, _, waits) => format!("{waits} waiting"),
        };
        if !library.inside {
            let row = Area::sized(LEFT, y, right - LEFT, ROW);
            scene.target(id, row);
        }
        let end = self.act(scene, (y, right), (n, library), here.syncs);
        named(
            scene,
            (id, Icon::Library),
            (y, end),
            (name, kind, &says),
        );
    }
}

/// Adds the tool `icon` at the end of the row at `y`, which ends at `right`.
fn tool(scene: &mut Scene<Id>, id: Id, (y, right): (i32, i32), icon: Icon) {
    let side = widget::ITEM as i32;
    let top = y + (ROW - side) / 2;
    let area = Area::sized(right + PAST - side, top, side, side);
    widget::item(scene, id, area, icon, Mode::Button);
}

/// Adds what the row at `y` is of, up to `right`: `icon` and `name`, and what
/// it `says` under that, if anything, as widget `id`.
pub(super) fn named<I>(
    scene: &mut Scene<I>,
    (id, icon): (I, Icon),
    (y, right): (i32, i32),
    (name, kind, says): (&str, Type, &str),
) where
    I: Copy + Eq + Hash,
{
    let icon = Look::Icon {
        color: ICON_DEFAULT,
        icon,
    };
    let top = y + (ROW - ICON) / 2;
    scene.push(id, Area::sized(LEFT, top, ICON, ICON), icon);
    let top = match says.is_empty() {
        true => top,
        false => y + 18,
    };
    let at = Area::sized(NAMED, top, right - NAMED, 36);
    widget::text(scene, id, at, name, kind, TEXT_PRIMARY);
    if !says.is_empty() {
        let at = Area::sized(NAMED, y + 58, right - NAMED, 32);
        widget::text(scene, id, at, says, SMALL, TEXT_SECONDARY);
    }
}

/// What the library called `name` is called among the others: as it is
/// `listed`, if that is its name with a number, which another of that name has
/// it have, and `name` itself once it is given another.
fn among<'a>(listed: &'a str, name: &'a str) -> &'a str {
    let number = listed
        .strip_prefix(name)
        .and_then(|rest| rest.strip_prefix(' '))
        .is_some_and(|rest| rest.parse::<usize>().is_ok());
    if number { listed } else { name }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_ui::keyboard::Key;

    use crate::settings::pairing::test::asked;
    use crate::settings::pairing::test::typed;
    use crate::store::backup::Bond;

    fn library(id: u8, form: Form) -> Library {
        Library {
            id: DeviceID::new([id; 16]),
            name: format!("Library {id}"),
            waits: usize::from(id),
            inside: id == 0,
            first: id == 0,
            blank: false,
            bond: None,
            form,
        }
    }

    fn rack() -> Rack {
        let libraries = vec![
            library(0, Form::Ours),
            library(1, Form::Ours),
            library(2, Form::Older),
            library(3, Form::Other),
        ];
        Rack {
            libraries,
            ..Rack::default()
        }
    }

    fn says(rack: &Rack) -> Vec<String> {
        let mut scene = Scene::new();
        if !rack.fresh(&mut scene, (150, 1540)) {
            let here = Here {
                stands: "Synced 14:02",
                name: "Home",
                syncs: true,
            };
            rack.view(&mut scene, (150, 1540), here);
        }
        scene
            .nodes()
            .iter()
            .filter_map(|node| match &node.look {
                Look::Label { text, .. } => Some(text.to_string()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_one_stepanova_is_inside_is_a_row_like_the_others() {
        let mut rack = Rack::default();
        rack.libraries
            .push(library(0, Form::Ours));
        assert_eq!(
            says(&rack),
            ["Home", "Synced 14:02", "New library"]
        );
        assert_eq!(rack.tap(Id::Library(0)), None, "it is there");
        assert_eq!(rack.tap(Id::Sync), Some(Wish::Sync));
    }

    #[test]
    fn a_new_library_is_asked_for_in_place_of_the_list() {
        let mut rack = rack();
        rack.tap(Id::New);
        assert!(!says(&rack).contains(&"Library 1".to_owned()));
        let steps = rack.steps.as_mut().unwrap();
        let sent = typed(steps, "KQMXABC");
        assert!(sent.is_empty());
        let last = pairing::Id::Key(Key::Char('D'));
        let ask = asked(usb(), Door::New);
        assert_eq!(rack.tap(last.into()), Some(Wish::Pair(ask)));
        rack.tap(Id::Cancel);
        assert!(says(&rack).contains(&"Library 1".to_owned()));
        rack.libraries[1].bond = Some(Bond {
            address: usb(),
            token: None,
            pin: None,
        });
        rack.tap(Id::New);
        let shown = says(&rack);
        assert!(
            !shown.contains(&usb().shown()),
            "it has a library"
        );
        assert!(shown.contains(&"Another address".to_owned()));
    }

    #[test]
    fn an_older_library_is_asked_about_and_a_newer_one_stays_shut() {
        let mut rack = rack();
        let to = |n: u8| Some(Wish::Step(DeviceID::new([n; 16])));
        assert_eq!(rack.tap(Id::Library(1)), to(1));
        assert_eq!(rack.tap(Id::Library(3)), None);
        assert_eq!(rack.tap(Id::Library(2)), None);
        assert!(says(&rack).contains(&"Update".to_owned()));
        assert_eq!(rack.tap(Id::Library(1)), to(1));
        assert_eq!(rack.tap(Id::Library(2)), None, "asked anew");
        assert_eq!(rack.tap(Id::Library(2)), to(2));
    }

    #[test]
    fn a_library_is_removed_at_the_second_tap_on_its_bin() {
        let mut rack = rack();
        let gone = Some(Wish::Remove(DeviceID::new([1; 16])));
        assert_eq!(rack.tap(Id::Bin(1)), None);
        assert!(says(&rack).contains(&"Remove".to_owned()));
        assert!(says(&rack).contains(&"Not paired".to_owned()));
        assert_eq!(rack.tap(Id::Bin(2)), None, "that is another");
        assert_eq!(rack.tap(Id::Bin(1)), None);
        assert_eq!(rack.tap(Id::Bin(1)), gone);
        [0, 0]
            .iter()
            .for_each(|n| assert_eq!(rack.tap(Id::Bin(*n)), None));
        assert!(!says(&rack).contains(&"Remove".to_owned()));
        rack.libraries[1].inside = true;
        [1, 1]
            .iter()
            .for_each(|n| assert_eq!(rack.tap(Id::Bin(*n)), None));
    }

    #[test]
    fn a_step_waits_for_what_is_sent_until_it_is_told_not_to() {
        let mut rack = rack();
        let to = DeviceID::new([1; 16]);
        rack.begin(to, false);
        assert_eq!(
            rack.ready(),
            Some(to),
            "there is no server in reach"
        );
        rack.begin(to, true);
        rack.rested();
        assert_eq!(
            rack.ready(),
            None,
            "that was of what it did before"
        );
        let words = says(&rack);
        ["Opening\u{2026}", "Open now"]
            .iter()
            .for_each(|word| {
                assert!(words.contains(&(*word).to_owned()), "{word}");
            });
        rack.rested();
        assert_eq!(rack.ready(), Some(to));
        rack.begin(to, true);
        rack.tap(Id::Now);
        assert_eq!(rack.ready(), Some(to), "the person will not wait");
        rack.begin(to, true);
        assert_eq!(rack.tap(Id::Library(1)), None);
        rack.sent();
        assert_eq!(rack.ready(), None, "another tap calls it off");
    }

    #[test]
    fn one_of_two_of_a_name_keeps_its_number_until_it_has_another() {
        assert_eq!(among("Home 2", "Home"), "Home 2");
        assert_eq!(among("Home", "Home"), "Home");
        assert_eq!(among("Home 2", "Physics"), "Physics");
        assert_eq!(among("Homework", "Home"), "Home", "just named");
    }
}
