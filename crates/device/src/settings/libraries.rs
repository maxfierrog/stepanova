//! # Libraries Pane Module
//!
//! The upper part of the Library pane: the libraries the tablet holds, a box
//! each, two abreast, with its name and the server it is on, and one more box
//! to add another. A tap on one chooses it: its box has a black edge, and the
//! lower part of the pane is of it. The one Stepanova is inside, which is
//! chosen at first, is in bold, with a check. Another is opened from the lower
//! part: first the server of the one Stepanova is inside takes what it has yet
//! to, unless the person will not wait for that, or calls it off by choosing
//! again. The bin of one removes it from the tablet; its box offers to undo
//! that until something else is tapped, which is when it goes. The first
//! library has no bin, nor has the one Stepanova is inside. A new library is
//! one of a server of its own: the steps that pair with it take the pane's
//! place.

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
use stepanova_ui::token::ICON_MUTED;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::RADIUS_M;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::STROKE_CHOSEN;
use stepanova_ui::token::STROKE_DEFAULT;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;

use crate::pair::Ask;
use crate::pair::Door;
use crate::settings::pairing;
use crate::settings::pairing::Asked;
use crate::settings::pairing::Steps;
use crate::settings::pairing::usb;
use crate::settings::panes::LEFT;
use crate::settings::panes::section;
use crate::settings::server::Server;
use crate::store::docs::Form;
use crate::store::libraries::Library;

/* CONSTANTS */

/// How tall the box of a library is, and how far it is from the next.
const TALL: i32 = 112;
const GAP: i32 = 24;
/// How large the icon in it is, how far in from its sides what is in it, and
/// how far in its name starts.
const ICON: i32 = 36;
const INSET: i32 = 28;
const NAMED: i32 = 88;
/// How wide what can be done to it is, at its end.
const ACT: i32 = 150;
/// How many show at a time.
const FITS: usize = 7;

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
    /// Keeps the one removed after all.
    Undo,
    /// Asks for the server of a new library.
    New,
    /// Asks for none after all.
    Cancel,
    /// What only informs.
    Rack,
}

/* API STRUCTURES */

/// The libraries as the pane lists them, in order, the step to another, if one
/// is under way, the one that is removed unless that is undone, the one chosen,
/// with what there is to say of it, unless that is the one Stepanova is inside,
/// the page that shows, and the steps that pair with the server of a new one,
/// while one is asked for.
#[derive(Default)]
pub(crate) struct Rack {
    pub(crate) libraries: Vec<Library>,
    pub(crate) steps: Option<Steps>,
    chosen: Option<(DeviceID, Server)>,
    gone: Option<DeviceID>,
    step: Option<Step>,
    page: usize,
}

/// The library Stepanova is inside: what it is called among the others, and
/// the server it is paired with, if it is.
#[derive(Clone, Copy)]
pub(crate) struct Here<'a> {
    pub(crate) server: Option<&'a str>,
    pub(crate) name: &'a str,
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

    /// Applies a tap on widget `id`. Returns the server of a new library to
    /// pair with, if that is what it asks for.
    pub(crate) fn tap(&mut self, id: Id) -> Option<Ask> {
        match id {
            Id::Library(n) => {
                self.stay();
                self.choose(self.libraries.get(n)?.id);
            },
            Id::Bin(n) => {
                let library = self.libraries.get(n)?;
                self.gone = library
                    .goes()
                    .then_some(library.id);
                let gone = self.gone;
                self.chosen
                    .take_if(|(id, _)| Some(*id) == gone);
            },
            Id::Steps(id) => {
                return match self.steps.as_mut()?.tap(id)? {
                    Asked::Pair(ask) => Some(ask),
                    Asked::Address(_) => None,
                };
            },
            Id::New => {
                self.stay();
                self.steps = Some(Steps::new(Door::New, self.near()));
            },
            Id::Page(page) => self.page = page,
            Id::Cancel => self.steps = None,
            Id::Undo => self.gone = None,
            Id::Rack => {},
        }
        None
    }

    /// The library chosen and what there is to say of it, unless that is the
    /// one Stepanova is inside.
    pub(crate) fn chosen(&mut self) -> Option<(DeviceID, &mut Server)> {
        self.chosen
            .as_mut()
            .map(|(id, server)| (*id, server))
    }

    /// The library chosen, as it is listed, and what there is to say of it,
    /// unless that is the one Stepanova is inside.
    pub(crate) fn shown(&self) -> Option<(&Library, &Server)> {
        let (id, server) = self.chosen.as_ref()?;
        self.libraries
            .iter()
            .find(|library| library.id == *id)
            .map(|library| (library, server))
    }

    /// Whether `library` is one of them that Stepanova is not inside.
    pub(crate) fn lists(&self, library: DeviceID) -> bool {
        self.libraries
            .iter()
            .any(|other| other.id == library && !other.inside)
    }

    /// The library chosen as it is listed, to change that, unless it is the one
    /// Stepanova is inside.
    pub(crate) fn listed(&mut self) -> Option<&mut Library> {
        let (id, _) = self.chosen.as_ref()?;
        self.libraries
            .iter_mut()
            .find(|library| library.id == *id)
    }

    /// Begins the step into `library`, which waits for what is to be sent if
    /// any of it can be, as it `sends`.
    pub(crate) fn begin(&mut self, library: DeviceID, sends: bool) {
        if self
            .chosen
            .as_ref()
            .is_none_or(|(id, _)| *id != library)
        {
            self.choose(library);
        }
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
        (self.step, self.steps) = (None, None);
    }

    /// Leaves the pane: nothing is asked for, and the library Stepanova is
    /// inside is the one chosen.
    pub(crate) fn leave(&mut self) {
        self.chosen = None;
        self.stay();
    }

    /// What the library Stepanova is inside, whose name is `name`, is called
    /// among the others.
    pub(crate) fn called<'a>(&'a self, name: &'a str) -> &'a str {
        self.libraries
            .iter()
            .find(|library| library.inside)
            .map_or(name, |library| among(&library.name, name))
    }

    /// The library removed, if one is, which can be undone no longer.
    pub(crate) fn parted(&mut self) -> Option<DeviceID> {
        self.gone.take()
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
    /// one, with what is told of the one Stepanova is inside. Returns where
    /// that ends.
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
        let place = |n: usize| {
            let wide = (right - LEFT - GAP) / 2;
            let across = n as i32 % 2 * (wide + GAP);
            let down = n as i32 / 2 * (TALL + GAP);
            Area::sized(LEFT + across, y + down, wide, TALL)
        };
        shown
            .iter()
            .enumerate()
            .for_each(|(at, (n, library))| {
                self.tile(scene, place(at), (*n, library), here);
            });
        let new = place(shown.len());
        empty(scene, Id::New, new, (Icon::Plus, "New library"));
        scene.target(Id::New, new);
        let (_, _, _, end) = new.bounds().unwrap_or_default();
        let middle = (LEFT + right) / 2;
        widget::pager(scene, (Id::Rack, Id::Page), (middle, end + 8), at);
        if at.1 > 1 { end + 72 } else { end }
    }
}

/* Utilities for Rack */

impl Rack {
    /// Has the library `id` be the one the lower part of the pane is of.
    fn choose(&mut self, id: DeviceID) {
        self.chosen = self
            .libraries
            .iter()
            .find(|library| library.id == id && !library.inside)
            .map(|library| (id, Server::shut(library)));
    }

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

    /// Adds the check of the library Stepanova is inside, or the bin of one
    /// that can go, at the end of the box of library `n`, in `area`. Returns
    /// how much room that takes.
    fn mark(
        &self,
        scene: &mut Scene<Id>,
        area: Area,
        (n, library): (usize, &Library),
    ) -> i32 {
        let (_, y, right, end) = area.bounds().unwrap_or_default();
        let top = y + (TALL - ICON) / 2;
        let at = Area::sized(right - INSET - ICON, top, ICON, ICON);
        match () {
            () if library.inside => {
                scene.push(Id::Library(n), at, shown(Icon::Check, true));
            },
            () if library.goes() && self.step.is_none() => {
                let side = Area::new(right - 2 * INSET - ICON, y, right, end);
                scene.push(Id::Bin(n), at, shown(Icon::Bin, true));
                scene.target(Id::Bin(n), side);
            },
            () => return 0,
        }
        INSET + ICON
    }

    /// Library `n` of the list, in `area`: its name, in bold if Stepanova is
    /// inside it, as `here` tells of that one, the server it is on, or what
    /// keeps it shut, and its mark, with a black edge if it is chosen.
    fn tile(
        &self,
        scene: &mut Scene<Id>,
        area: Area,
        (n, library): (usize, &Library),
        here: Here,
    ) {
        if self.gone == Some(library.id) {
            let says = format!("{} removed", library.name);
            empty(scene, Id::Rack, area, (Icon::Library, &says));
            does(scene, (Id::Undo, "Undo"), area);
            return;
        }
        let id = Id::Library(n);
        let chosen = match &self.chosen {
            Some((id, _)) => *id == library.id,
            None => library.inside,
        };
        let (color, wide) = match chosen {
            true => (LINE_STRONG, STROKE_CHOSEN),
            false => (LINE_DEFAULT, STROKE_DEFAULT),
        };
        let (name, kind) = match library.inside {
            true => (here.name, BODY_STRONG),
            false => (&*library.name, BODY),
        };
        scene.push(id, area, Look::ring(color, wide, RADIUS_M));
        scene.target(id, area);
        let taken = self.mark(scene, area, (n, library));
        let (x, y, right, _) = area.bounds().unwrap_or_default();
        let top = y + (TALL - ICON) / 2;
        let icon = Area::sized(x + INSET, top, ICON, ICON);
        scene.push(id, icon, shown(Icon::Library, true));
        let end = right - taken - INSET;
        let line =
            |down, tall| Area::new(x + NAMED, y + down, end, y + down + tall);
        widget::text(scene, id, line(18, 36), name, kind, TEXT_PRIMARY);
        let says = self.says(library, here);
        let at = line(58, 32);
        widget::text(scene, id, at, &says, SMALL, TEXT_SECONDARY);
    }

    /// What is said of `library` under its name: the server it is on and what
    /// that has yet to take, or what keeps it shut.
    fn says(&self, library: &Library, here: Here) -> String {
        let bond = library
            .bond
            .as_ref()
            .filter(|bond| bond.token.is_some())
            .map(|bond| bond.address.shown());
        let server = match library.inside {
            true => here.server.map(str::to_owned),
            false => bond,
        };
        match (server, library.form, library.waits) {
            _ if self.goal() == Some(library.id) => "Opening\u{2026}".into(),
            (_, Form::Other, _) => "Needs a newer Stepanova".into(),
            (None, ..) => "Not paired".into(),
            (Some(server), _, waits) if waits == 0 || library.inside => server,
            (Some(server), _, waits) => {
                format!("{server} \u{b7} {waits} waiting")
            },
        }
    }
}

/// `icon`, in grey unless it is `live`.
fn shown(icon: Icon, live: bool) -> Look {
    let color = if live { ICON_DEFAULT } else { ICON_MUTED };
    Look::Icon { color, icon }
}

/// Adds the box in `area` of what is not there, as widget `id`: `icon`, and
/// what it `says`.
fn empty(
    scene: &mut Scene<Id>,
    id: Id,
    area: Area,
    (icon, says): (Icon, &str),
) {
    let live = id == Id::New;
    let dashes = Look::Dashes {
        color: LINE_DEFAULT,
        width: STROKE_DEFAULT,
        radius: RADIUS_M,
    };
    scene.push(id, area, dashes);
    let (x, y, right, _) = area.bounds().unwrap_or_default();
    let top = y + (TALL - ICON) / 2;
    let at = Area::sized(x + INSET, top, ICON, ICON);
    scene.push(id, at, shown(icon, live));
    let room = if live { INSET } else { ACT };
    let words = Area::new(x + NAMED, top, right - room, top + 36);
    let tone = if live { TEXT_PRIMARY } else { TEXT_SECONDARY };
    widget::text(scene, id, words, says, BODY, tone);
}

/// Adds what the next tap does, `says`, at the end of the box in `area`, as
/// widget `id`.
fn does(scene: &mut Scene<Id>, (id, says): (Id, &str), area: Area) {
    let (_, y, right, end) = area.bounds().unwrap_or_default();
    let top = y + (TALL - 36) / 2;
    let words = Area::new(right - ACT, top, right - INSET, top + 36);
    let look = Look::label(says, BODY_STRONG, TEXT_PRIMARY, Align::End);
    scene.push(id, words, look);
    scene.target(id, Area::new(right - ACT - 12, y, right, end));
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
    use crate::store::libraries::Stood;

    fn library(id: u8, form: Form) -> Library {
        Library {
            id: DeviceID::new([id; 16]),
            name: format!("Library {id}"),
            waits: usize::from(id),
            inside: id == 0,
            stood: Stood::default(),
            given: String::new(),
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
                server: Some("home.example"),
                name: "Home",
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
    fn the_one_stepanova_is_inside_is_a_box_like_the_others() {
        let mut rack = Rack::default();
        rack.libraries
            .push(library(0, Form::Ours));
        assert_eq!(
            says(&rack),
            ["Home", "home.example", "New library"]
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
        assert_eq!(rack.tap(last.into()), Some(ask));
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
    fn a_library_chosen_is_the_one_told_of_until_the_pane_is_left() {
        let mut rack = rack();
        let told = |rack: &Rack| {
            rack.shown()
                .map(|(it, _)| it.name.clone())
        };
        assert_eq!(told(&rack), None, "the one it is inside");
        rack.tap(Id::Library(3));
        assert_eq!(told(&rack).as_deref(), Some("Library 3"));
        rack.tap(Id::Library(0));
        assert_eq!(told(&rack), None);
        rack.tap(Id::Library(1));
        rack.tap(Id::Bin(1));
        assert_eq!(told(&rack), None, "it is gone");
        rack.tap(Id::Undo);
        rack.tap(Id::Library(1));
        rack.leave();
        assert_eq!(told(&rack), None, "left");
    }

    #[test]
    fn a_library_is_removed_at_once_until_that_is_undone() {
        let mut rack = rack();
        let removed = "Library 1 removed".to_owned();
        assert_eq!(rack.tap(Id::Bin(1)), None);
        assert!(says(&rack).contains(&removed));
        rack.tap(Id::Undo);
        assert!(!says(&rack).contains(&removed));
        assert_eq!(rack.parted(), None, "undone");
        rack.tap(Id::Bin(1));
        assert_eq!(rack.parted(), Some(DeviceID::new([1; 16])));
        rack.tap(Id::Bin(0));
        assert_eq!(rack.parted(), None, "the first stays");
        rack.libraries[1].inside = true;
        rack.tap(Id::Bin(1));
        assert_eq!(rack.parted(), None, "Stepanova is inside it");
    }

    #[test]
    fn a_library_tells_its_server_and_what_that_has_yet_to_take() {
        let mut rack = rack();
        let bond = |token: Option<&str>| {
            Some(Bond {
                token: token.map(str::to_owned),
                address: usb(),
                pin: None,
            })
        };
        rack.libraries[1].bond = bond(Some("token"));
        rack.libraries[2].bond = bond(None);
        let shown = says(&rack);
        let waits = "10.11.99.2 \u{b7} 1 waiting".to_owned();
        assert!(shown.contains(&waits), "{shown:?}");
        assert!(shown.contains(&"Not paired".to_owned()));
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
        assert!(rack.waits());
        assert!(says(&rack).contains(&"Opening\u{2026}".to_owned()));
        rack.rested();
        assert_eq!(rack.ready(), Some(to));
        rack.begin(to, true);
        rack.sent();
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
