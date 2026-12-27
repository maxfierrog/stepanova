//! # Libraries Pane Module
//!
//! The upper part of the Library pane: the libraries the tablet holds, a row
//! each, the one Stepanova is inside in bold, and one more row to add another.
//! A tap on one steps into it: first the server of the one Stepanova is inside
//! takes what it has yet to, unless the person will not wait for that. Another
//! tap calls it off. One an older build wrote is asked about first, as it is
//! brought up to this build, and one a newer build wrote stays shut. The bin
//! of one removes it from the tablet, after a second tap; the first has none,
//! nor has the one Stepanova is inside. A new library is one of a server of
//! its own: the steps that pair with it take the pane's place.

use derive_more::From;
use stepanova_core::hash::DeviceID;
use stepanova_core::wire::Address;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::list;
use stepanova_ui::scene::Align;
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
use crate::settings::panes::section;
use crate::store::docs::Form;
use crate::store::libraries::Library;

/* CONSTANTS */

/// How large the icon of a library is, and how far from it its name starts.
const ICON: i32 = 36;
const NAMED: i32 = LEFT + ICON + 24;
/// How far apart libraries are.
const ROW: i32 = 80;
/// How many show at a time.
const FITS: usize = 8;
/// How far the middle of their pager is from the right edge.
const PAGER: i32 = 110;
/// How wide the button is that the next tap goes to.
const SURE: i32 = 156;
/// How much room the bins have at the right edge, and how far past it the
/// tile of one reaches, its icon ending there.
const BIN: i32 = 58;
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
    /// one: `here` is what the one Stepanova is inside is called, and how it
    /// stands with its server. Returns where that ends.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        here: (&str, &str),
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
        named(scene, new, (y, right), ("New library", BODY));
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

    /// Adds the bin of library `n` at the right of its row, at `y`, or the
    /// button that removes it, if the next tap does; none while a step is
    /// under way. Returns where what is before it ends, in line with that of
    /// the others.
    fn bin(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        (n, library): (usize, &Library),
    ) -> i32 {
        if self.asked == Some((library.id, Act::Remove)) {
            sure(scene, Id::Bin(n), (y, right), "Remove");
            return right - SURE - 24;
        }
        if !self
            .libraries
            .iter()
            .any(Library::goes)
        {
            return right;
        }
        if library.goes() && self.step.is_none() {
            let side = widget::ITEM as i32;
            let y = y + (ROW - side) / 2;
            let area = Area::sized(right + PAST - side, y, side, side);
            widget::item(scene, Id::Bin(n), area, Icon::Bin, Mode::Button);
        }
        right - BIN
    }

    /// Library `n` of the list, at `y`: its name, in bold if Stepanova is
    /// inside it, and how it stands, as `here` tells of that one.
    fn row(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        (n, library): (usize, &Library),
        here: (&str, &str),
    ) {
        let id = Id::Library(n);
        let (name, kind) = match library.inside {
            false => (&*library.name, BODY),
            true => (here.0, BODY_STRONG),
        };
        let going = self.goal() == Some(library.id);
        let says = match (going, library.form, library.waits) {
            _ if library.inside => here.1.to_owned(),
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
        let right = self.bin(scene, (y, right), (n, library));
        let does = match self.asked == Some((library.id, Act::Update)) {
            _ if going && self.waits() => Some((Id::Now, "Open now")),
            false => None,
            true => Some((id, "Update")),
        };
        let right = does.map_or(right, |(id, says)| {
            sure(scene, id, (y, right), says);
            right - SURE - 24
        });
        let wide = widget::measure(&says, SMALL);
        let at = Area::sized(right - wide, y + 24, wide, 31);
        let look = Look::label(&says, SMALL, TEXT_SECONDARY, Align::End);
        scene.push(id, at, look);
        let end = right - wide - 24;
        named(scene, (id, Icon::Library), (y, end), (name, kind));
    }
}

/// Adds what the row at `y` is of, up to `right`: `icon` and `name`, as widget
/// `id`.
fn named(
    scene: &mut Scene<Id>,
    (id, icon): (Id, Icon),
    (y, right): (i32, i32),
    (name, kind): (&str, Type),
) {
    let icon = Look::Icon {
        color: ICON_DEFAULT,
        icon,
    };
    let top = y + (ROW - ICON) / 2;
    scene.push(id, Area::sized(LEFT, top, ICON, ICON), icon);
    let at = Area::sized(NAMED, top, right - NAMED, 36);
    widget::text(scene, id, at, name, kind, TEXT_PRIMARY);
}

/// Adds the button of the row at `y` that the next tap goes to, up to `right`:
/// widget `id`, which `says` what it does.
fn sure(
    scene: &mut Scene<Id>,
    id: Id,
    (y, right): (i32, i32),
    says: &'static str,
) {
    let top = y + (ROW - widget::CHIP) / 2;
    let at = Area::sized(right - SURE, top, SURE, widget::CHIP);
    widget::firm(scene, id, at, says);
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
            let here = ("Home", "Synced 14:02");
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
            ["Synced 14:02", "Home", "New library"]
        );
        assert_eq!(rack.tap(Id::Library(0)), None, "it is there");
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
}
