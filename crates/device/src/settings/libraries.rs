//! # Libraries Pane Module
//!
//! The upper part of the Library pane: the libraries the tablet holds, a box
//! each, with its name and how it stands, and beside the pane's title what adds
//! another. A tap on one chooses it: its box has a black edge and its name is
//! in bold, and the lower part of the pane is of it. The one Stepanova is
//! inside, which is chosen at first, has a check. Another is opened from its
//! box: first the server of the one Stepanova is inside takes what it has yet
//! to, unless the person will not wait for that, or calls it off by choosing
//! again. One removed says what is left of it and offers to undo that, until
//! the pane is left, another is removed or one is added, which is when it goes.
//! The first library stays, and so does the one Stepanova is inside. A new
//! library is one of a server of its own: the steps that pair with it take the
//! pane's place.

use derive_more::From;
use stepanova_core::hash::DeviceID;
use stepanova_core::profile::Clock;
use stepanova_core::wire::Address;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::list;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::FILL_QUIET;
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
use stepanova_ui::token::Type;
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
/// How large the icon in it is, and the check, how far in from its sides what
/// is in it, and how far in its name starts.
const ICON: i32 = 36;
const CHECK: i32 = 52;
const INSET: i32 = 28;
const NAMED: i32 = 88;
/// How tall what can be done to it is, and how much wider than what it says.
const ACT: i32 = 60;
const ROOM: i32 = 48;
/// How much wider still it is with a plus before that.
const PLUS: i32 = 34;
/// How wide the pane is for three to be abreast, not two.
const BROAD: i32 = 1200;
/// How many rows of them show at a time.
const ROWS: usize = 3;

/* ENUMERATIONS */

/// The widgets of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, From)]
pub(crate) enum Id {
    /// A part of the steps that pair with a new library's server.
    #[from]
    Steps(pairing::Id),
    /// A library, by its place in the list.
    Library(usize),
    /// Opens one, or does so without waiting any longer.
    Open(usize),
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
/// how it stands with its server; and how the time is told.
#[derive(Clone, Copy)]
pub(crate) struct Here<'a> {
    pub(crate) stands: &'a str,
    pub(crate) name: &'a str,
    pub(crate) clock: Clock,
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
            Id::Open(_) | Id::Rack => {},
        }
        None
    }

    /// Removes the library chosen, if it can go, until that is undone.
    pub(crate) fn drop(&mut self) {
        let chosen = self
            .chosen
            .take()
            .map(|(id, _)| id);
        self.gone = self
            .libraries
            .iter()
            .filter(|library| library.goes())
            .map(|library| library.id)
            .find(|id| Some(*id) == chosen);
    }

    /// Library `n` of the list, if it can be opened.
    pub(crate) fn opens(&self, n: usize) -> Option<DeviceID> {
        self.libraries
            .get(n)
            .filter(|library| !library.inside)
            .filter(|library| library.form != Form::Other)
            .map(|library| library.id)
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

    /// Has the libraries be called as they are in `named`, in the order they
    /// are in.
    pub(crate) fn rename(&mut self, named: &[Library]) {
        self.libraries
            .iter_mut()
            .for_each(|library| {
                let is = named
                    .iter()
                    .find(|is| is.id == library.id);
                if let Some(is) = is {
                    library.name.clone_from(&is.name);
                }
            });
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

    /// Whether the step under way, if there is one, is into `library`.
    pub(crate) fn nears(&self, library: DeviceID) -> bool {
        self.goal() == Some(library)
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
            steps.view(scene, (y + 16, right));
        });
        true
    }

    /// Adds what asks for a new library, in the middle of the line at `y`, up
    /// to `right`.
    pub(crate) fn adds(&self, scene: &mut Scene<Id>, (y, right): (i32, i32)) {
        let says = "New library";
        let wide = widget::measure(says, BODY_STRONG) + ROOM + PLUS;
        let area = Area::sized(right - wide, y - ACT / 2, wide, ACT);
        let words = Area::new(right - wide + PLUS, y - ACT / 2, right, y + 30);
        scene.push(Id::New, area, Look::fill(FILL_QUIET, RADIUS_M));
        let plus = Area::sized(right - wide + 20, y - 15, 30, 30);
        scene.push(Id::New, plus, shown(Icon::Plus, true));
        let look = Look::label(says, BODY_STRONG, TEXT_PRIMARY, Align::Center);
        scene.push(Id::New, words, look);
        scene.target(Id::New, area.grow(8));
    }

    /// Adds the libraries from `y` down to `right`, with what is told of the
    /// one Stepanova is inside. Returns where that ends.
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
        let most = if right - LEFT >= BROAD { 3 } else { 2 };
        let across = all.len().clamp(2, most);
        let (shown, at) = list::page(&all, across * ROWS, self.page);
        let abreast = across as i32;
        let wide = (right - LEFT - GAP * (abreast - 1)) / abreast;
        let place = |n: i32| {
            let x = LEFT + n % abreast * (wide + GAP);
            let y = y + n / abreast * (TALL + GAP);
            Area::sized(x, y, wide, TALL)
        };
        shown
            .iter()
            .zip(0..)
            .for_each(|((n, library), at)| {
                self.tile(scene, place(at), (*n, library), here);
            });
        let rows = shown.len().div_ceil(across).max(1) as i32;
        let end = y + rows * (TALL + GAP) - GAP;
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

    /// Adds the check of the library Stepanova is inside, or what opens one
    /// that can be opened, at the end of the box of library `n`, in `area`.
    /// Returns how much room that takes.
    fn mark(
        &self,
        scene: &mut Scene<Id>,
        area: Area,
        (n, library): (usize, &Library),
    ) -> i32 {
        let (_, y, right, _) = area.bounds().unwrap_or_default();
        if library.inside {
            let top = y + (TALL - CHECK) / 2;
            let at = Area::sized(right - 20 - CHECK, top, CHECK, CHECK);
            scene.push(Id::Library(n), at, shown(Icon::Check, true));
            return 20 + CHECK;
        }
        if self.opens(n).is_none() {
            return 0;
        }
        let under_way = self.goal() == Some(library.id);
        let says = if under_way { "Open now" } else { "Open" };
        does(scene, (Id::Open(n), says), area)
    }

    /// Library `n` of the list, in `area`: its name, how it stands, or what
    /// keeps it shut, and its mark, with a black edge and in bold if it is
    /// chosen.
    fn tile(
        &self,
        scene: &mut Scene<Id>,
        area: Area,
        (n, library): (usize, &Library),
        here: Here,
    ) {
        if self.gone == Some(library.id) {
            return removed(scene, area, library);
        }
        let id = Id::Library(n);
        let chosen = match &self.chosen {
            Some((id, _)) => *id == library.id,
            None => library.inside,
        };
        let (kind, color, wide) = match chosen {
            true => (BODY_STRONG, LINE_STRONG, STROKE_CHOSEN),
            false => (BODY, LINE_DEFAULT, STROKE_DEFAULT),
        };
        let name = match library.inside {
            true => here.name,
            false => &library.name,
        };
        scene.push(id, area, Look::ring(color, wide, RADIUS_M));
        scene.target(id, area);
        let taken = self.mark(scene, area, (n, library));
        let says = self.says(library, here);
        let lines = [(name, kind), (&says, SMALL)];
        written(scene, (id, area), lines, taken);
    }

    /// What is said of `library` under its name: how it stands with its
    /// server, or what keeps it shut.
    fn says(&self, library: &Library, here: Here) -> String {
        match library.form {
            _ if self.goal() == Some(library.id) => "Opening\u{2026}".into(),
            _ if library.inside => here.stands.to_owned(),
            Form::Other => "Needs a newer Stepanova".into(),
            Form::Older => "Updated as it opens".into(),
            Form::Ours => Server::shut(library).brief(here.clock),
        }
    }
}

/// `icon`, in grey unless it is `live`.
fn shown(icon: Icon, live: bool) -> Look {
    let color = if live { ICON_DEFAULT } else { ICON_MUTED };
    Look::Icon { color, icon }
}

/// Adds the box in `area` of `library`, which is removed: what is left of it,
/// and what undoes that.
fn removed(scene: &mut Scene<Id>, area: Area, library: &Library) {
    let dashes = Look::Dashes {
        color: LINE_DEFAULT,
        width: STROKE_DEFAULT,
        radius: RADIUS_M,
    };
    scene.push(Id::Rack, area, dashes);
    let taken = does(scene, (Id::Undo, "Undo"), area);
    let left = Server::shut(library).left();
    let lines = [(&*library.name, BODY), (&*left, SMALL)];
    written(scene, (Id::Rack, area), lines, taken);
}

/// Adds the icon of a library and two `lines` to the box in `area`, as widget
/// `id`, `taken` being the room there is not at its end.
fn written(
    scene: &mut Scene<Id>,
    (id, area): (Id, Area),
    lines: [(&str, Type); 2],
    taken: i32,
) {
    let (x, y, right, _) = area.bounds().unwrap_or_default();
    let top = y + (TALL - ICON) / 2;
    let icon = Area::sized(x + INSET, top, ICON, ICON);
    scene.push(id, icon, shown(Icon::Library, id != Id::Rack));
    let end = right - taken - 16;
    let line =
        |down, tall| Area::new(x + NAMED, y + down, end, y + down + tall);
    let [(name, kind), (says, small)] = lines;
    let tone = match id {
        Id::Rack => TEXT_SECONDARY,
        _ => TEXT_PRIMARY,
    };
    widget::text(scene, id, line(18, 36), name, kind, tone);
    widget::text(
        scene,
        id,
        line(58, 32),
        says,
        small,
        TEXT_SECONDARY,
    );
}

/// Adds what the next tap does, `says`, at the end of the box in `area`, as
/// widget `id`. Returns how much room that takes.
fn does(scene: &mut Scene<Id>, (id, says): (Id, &str), area: Area) -> i32 {
    let (_, y, right, end) = area.bounds().unwrap_or_default();
    let wide = widget::measure(says, BODY_STRONG) + ROOM;
    let inset = (TALL - ACT) / 2;
    let at = Area::sized(right - inset - wide, y + inset, wide, ACT);
    scene.push(id, at, Look::fill(FILL_QUIET, RADIUS_M));
    let look = Look::label(says, BODY_STRONG, TEXT_PRIMARY, Align::Center);
    scene.push(id, at, look);
    scene.target(
        id,
        Area::new(right - 2 * inset - wide, y, right, end),
    );
    inset + wide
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

    use stepanova_core::version::Stamp;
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
                stands: "Synced 14:02",
                clock: Clock::Full,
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
        assert_eq!(says(&rack), ["Home", "Synced 14:02"]);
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
        rack.drop();
        assert_eq!(told(&rack), None, "it is gone");
        rack.tap(Id::Undo);
        rack.tap(Id::Library(1));
        rack.leave();
        assert_eq!(told(&rack), None, "left");
    }

    #[test]
    fn a_library_is_removed_at_once_until_that_is_undone() {
        let mut rack = rack();
        let removed = "Removed, only copy".to_owned();
        rack.libraries[1].stood.docs = 1;
        let drop = |rack: &mut Rack, n| {
            rack.tap(Id::Library(n));
            rack.drop();
        };
        drop(&mut rack, 1);
        assert!(says(&rack).contains(&removed));
        rack.tap(Id::Undo);
        assert!(!says(&rack).contains(&removed));
        assert_eq!(rack.parted(), None, "undone");
        drop(&mut rack, 1);
        rack.tap(Id::Library(2));
        assert_eq!(rack.parted(), Some(DeviceID::new([1; 16])));
        rack.libraries[1].inside = true;
        drop(&mut rack, 1);
        assert_eq!(rack.parted(), None, "Stepanova is inside it");
        rack.libraries[1].inside = false;
        rack.libraries[1].first = true;
        drop(&mut rack, 1);
        assert_eq!(rack.parted(), None, "the first stays");
    }

    #[test]
    fn a_library_says_how_it_stands_and_what_is_left_of_it_removed() {
        let mut rack = rack();
        rack.libraries[1].bond = Some(Bond {
            token: Some("token".into()),
            address: usb(),
            pin: None,
        });
        let has = |rack: &Rack, text: &str| {
            let said = says(rack);
            assert!(
                said.contains(&text.to_owned()),
                "{text}: {said:?}"
            );
        };
        has(&rack, "1 to send");
        has(&rack, "Updated as it opens");
        has(&rack, "Needs a newer Stepanova");
        let gone = |rack: &mut Rack| {
            rack.tap(Id::Library(1));
            rack.drop();
        };
        gone(&mut rack);
        has(&rack, "Removed, 1 unsent");
        rack.libraries[1].waits = 0;
        rack.libraries[1].stood.synced = Some(Stamp(1));
        has(&rack, "Removed, on server");
        rack.libraries[1].bond = None;
        rack.libraries[1].stood.docs = 4;
        has(&rack, "Removed, only copy");
        rack.tap(Id::Undo);
        has(&rack, "No server");
    }

    #[test]
    fn libraries_are_opened_from_their_boxes_if_they_can_be() {
        let rack = rack();
        let opens = |n| rack.opens(n).is_some();
        assert_eq!(
            [0, 1, 2, 3, 4].map(opens),
            [false, true, true, false, false]
        );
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
