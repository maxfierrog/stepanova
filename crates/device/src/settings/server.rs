//! # Server Module
//!
//! The lower part of the Library pane: the library Stepanova is inside, a row
//! for each thing there is to say of it, all of one height: what it is, then
//! how it is, and at the right edge a mark if a tap does something: an arrow
//! where that is typed over, which the row turns into a field for. First what
//! it is called. Then its server. While it is on none, the three steps of
//! pairing with one. Once paired: its address, for a server that moved, which
//! the certificate still tells from any other, and why it is not in reach or
//! not all is sent, if it says so; the fingerprint of the certificate the
//! device pinned; when its vault last had all it holds, if it has one; its
//! version; and Unpair, which acts at once and offers to pair again while the
//! pane shows.

use derive_more::From;
use stepanova_core::profile::Clock;
use stepanova_core::spaces::LONG;
use stepanova_core::version::Stamp;
use stepanova_core::wire::Address;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::keyboard::Key;
use stepanova_ui::keyboard::Typed;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;

use crate::os::clock::ago;
use crate::os::clock::hour;
use crate::pair::Ask;
use crate::pair::Door;
use crate::ports::Reach;
use crate::settings::pairing;
use crate::settings::pairing::Asked;
use crate::settings::pairing::Steps;
use crate::settings::pairing::field;
use crate::settings::pairing::usb;
use crate::settings::panes::LEFT;
use crate::settings::panes::label;
use crate::settings::panes::section;
use crate::store::backup::Bond;

/* CONSTANTS */

/// Where what the rows say of the library starts.
const SAID: i32 = LEFT + 240;
/// How tall a row is, and the gap to what is of something else.
const HIGH: i32 = 76;
const APART: i32 = 24;
/// How large the mark at the end of a row is, and how far in from the right
/// edge its middle, as that of the marks on the rows of the libraries.
const MARK: i32 = 30;
const EDGE: i32 = 9;

/* ENUMERATIONS */

/// The widgets of the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, From)]
pub(crate) enum Id {
    /// A part of the steps that pair.
    #[from]
    Steps(pairing::Id),
    /// A key, as the name is typed.
    Key(Key),
    Unpair,
    /// Starts typing what the library is called.
    Name,
    /// Starts typing the address the server paired with is at now.
    Moved,
    Undo,
    /// What only informs.
    Pane,
}

/// What the pane asks of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pairing {
    /// Pair with a server.
    Pair(Ask),
    /// Back up to the server a bond names, its token and pinned certificate
    /// kept: again, as before Unpair, or at another address.
    Keep(Bond),
    /// Have the library be called this.
    Call(String),
    /// Stop backing up, and forget the token.
    Unpair,
}

/* API STRUCTURES */

/// What the pane shows: what the library is called, as it is typed, if it is,
/// the steps that pair, the bond with the server paired
/// with, if any, or the one Unpair put down, whether the server is in reach, or
/// why not, whether a sync asked for is under way, how much waits to be sent,
/// the last sync, if there was one, and what it left behind, if anything, and
/// how many documents have their content on the server alone.
pub(crate) struct Server {
    pub(crate) steps: Steps,
    title: Option<Title>,
    synced: Option<Last>,
    pub(crate) away: usize,
    paired: Option<Bond>,
    undo: Option<Bond>,
    waiting: Option<usize>,
    stuck: Option<String>,
    syncing: bool,
    reach: Reach,
}

/// The last sync with the server.
pub(crate) struct Last {
    /// The fingerprint of the certificate the server is trusted by, over
    /// TLS.
    pub(crate) print: Option<String>,
    /// When the server's vault last had all it holds, if it has one.
    pub(crate) vaulted: Option<Stamp>,
    /// The server's version, if it said.
    pub(crate) version: String,
    /// When it was, as the clock reads it.
    pub(crate) time: String,
}

/* STRUCTURES */

/// The typing of a name, and what is typed of it.
struct Title {
    typing: Typing,
    typed: String,
}

/* IMPLEMENTATIONS */

impl Server {
    /// The pane for a device set to back up to the server `bond` names, if
    /// any, paired with it if the bond holds a token.
    pub(crate) fn new(bond: Option<Bond>) -> Self {
        let set = bond
            .as_ref()
            .map(|bond| bond.address.clone());
        let paired = bond.filter(|bond| bond.token.is_some());
        let addresses: Vec<Address> = set
            .into_iter()
            .chain([usb()])
            .fold(Vec::new(), |mut kept, address| {
                if !kept.contains(&address) {
                    kept.push(address);
                }
                kept
            });
        Self {
            steps: Steps::new(Door::This, addresses),
            syncing: false,
            waiting: None,
            stuck: None,
            synced: None,
            title: None,
            reach: Reach::Down,
            undo: None,
            away: 0,
            paired,
        }
    }

    /// Takes the server as in reach, or not.
    pub(crate) fn link(&mut self, reach: Reach) {
        self.syncing &= reach == Reach::Up;
        self.reach = reach;
    }

    /// Takes that the device begins to sync with the server.
    pub(crate) fn sync(&mut self) {
        self.syncing = self.reach == Reach::Up;
    }

    /// Takes that the device is done syncing for now, though not with all.
    pub(crate) fn rested(&mut self) {
        self.syncing = false;
    }

    /// How the device stands with the server, in a word or two.
    pub(crate) fn told(&self) -> &'static str {
        match (&self.reach, &self.stuck) {
            _ if self.paired.is_none() => "Not paired",
            (Reach::Unheard(_), _) => "Not usable",
            (Reach::Refused(_), _) => "Refused",
            (Reach::Gated, _) => "Sign in first",
            (Reach::Down, _) => "Offline",
            _ if self.syncing => "Syncing…",
            (Reach::Up, Some(_)) => "Not all sent",
            (Reach::Up, None) => "Connected",
        }
    }

    /// The same, with when the device last synced with it, and how much waits
    /// to be sent.
    pub(crate) fn stands(&self) -> String {
        let told = match (self.told(), &self.synced) {
            ("Connected", Some(last)) => format!("Synced {}", last.time),
            (told, _) => told.to_owned(),
        };
        match self.waiting {
            Some(n @ 1..) if self.paired.is_some() => {
                format!("{told} \u{b7} {n} waiting")
            },
            _ => told,
        }
    }

    /// Takes that the device synced with the server, as `last` says.
    pub(crate) fn synced(&mut self, last: Last) {
        self.synced = Some(last);
        self.syncing = false;
        self.stuck = None;
    }

    /// Takes that the last sync left something behind, and what: `why`.
    pub(crate) fn stuck(&mut self, why: String) {
        self.syncing = false;
        self.stuck = Some(why);
    }

    /// Takes how much the server has yet to take, if the store could tell.
    pub(crate) fn waiting(&mut self, waiting: Option<usize>) {
        self.waiting = waiting;
    }

    /// Whether the library is backed up to a server.
    pub(crate) fn pairs(&self) -> bool {
        self.paired.is_some()
    }

    /// Has a name typed for the library, which is called `name`: over that, if
    /// it was given one.
    pub(crate) fn call(&mut self, name: &str) {
        self.steps.rest();
        let mut typing = Typing::within(LONG);
        typing.open(false);
        self.title = Some(Title {
            typed: name.to_owned(),
            typing,
        });
    }

    /// Puts the keyboard down.
    pub(crate) fn rest(&mut self) {
        self.steps.rest();
        self.title = None;
    }

    /// Leaves the pane: the keyboard goes down, and Unpair can no longer
    /// be undone.
    pub(crate) fn leave(&mut self) {
        self.undo = None;
        self.rest();
    }

    /// Applies a tap on widget `id`: what it asks of the app, if anything.
    pub(crate) fn tap(&mut self, id: Id) -> Option<Pairing> {
        if !matches!(id, Id::Key(_)) {
            self.title = None;
        }
        match id {
            Id::Key(key) => {
                let title = self.title.as_mut()?;
                let typed = title
                    .typing
                    .press(key, &mut title.typed);
                let name = title.typed.clone();
                self.title
                    .take_if(|_| typed == Typed::Done);
                (typed == Typed::Changed).then_some(Pairing::Call(name))
            },
            Id::Steps(id) => match self.steps.tap(id)? {
                Asked::Address(address) => self.moved(address),
                Asked::Pair(ask) => Some(Pairing::Pair(ask)),
            },
            Id::Unpair => {
                self.undo = self.paired.take();
                self.steps.rest();
                Some(Pairing::Unpair)
            },
            Id::Undo => {
                let bond = self.undo.take()?;
                self.paired = Some(bond.clone());
                self.steps.rest();
                Some(Pairing::Keep(bond))
            },
            Id::Moved => {
                let bond = self.paired.as_ref()?;
                self.steps.retype(&bond.address);
                None
            },
            Id::Name | Id::Pane => None,
        }
    }

    /// Takes that the library is backed up to the server `bond` names from now
    /// on. What was synced before was another pairing's, and is forgotten.
    pub(crate) fn paired(&mut self, bond: Bond) {
        (self.stuck, self.synced) = (None, None);
        self.paired = Some(bond);
        self.steps.done();
        self.undo = None;
    }

    /// Adds what there is to say of the library, which is called `name`, and to
    /// do, from `y` down to `right`, the time told as `clock` has it.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        (name, clock): (&str, Clock),
    ) {
        let y = self.titled(scene, (y, right), name) + APART;
        let y = section(scene, (Id::Pane, None), (y, right), "Server") - 12;
        if let Some(bond) = &self.paired {
            self.connected(scene, (y, right), bond, clock);
            return;
        }
        let y = match &self.undo {
            Some(bond) => {
                let shown = bond.address.shown();
                let undo = (Id::Undo, Some(Icon::Undo));
                let words = ("Pair again", shown.as_str());
                says(scene, undo, (y, right), words) + APART
            },
            None => y + 12,
        };
        scene.nest(|scene| {
            self.steps.view(scene, (y, right));
        });
    }

    /// Adds the keyboard, if it is up, on a `size` screen.
    pub(crate) fn keys(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        scene.nest(|scene| self.steps.keys(scene, size));
        if let Some(title) = &self.title {
            title
                .typing
                .view(scene, size, "Done", Id::Key);
        }
    }
}

/* Utilities for Server */

impl Server {
    /// Has the server paired with, if any, backed up to at the address
    /// typed, if that is another.
    fn moved(&mut self, address: Address) -> Option<Pairing> {
        let bond = self
            .paired
            .take_if(|bond| bond.address != address)?;
        let bond = Bond { address, ..bond };
        self.paired = Some(bond.clone());
        Some(Pairing::Keep(bond))
    }

    /// Why the server is not in reach, or not all is sent, if it says so.
    fn why(&self) -> Option<&str> {
        match (&self.reach, &self.stuck) {
            (Reach::Unheard(why) | Reach::Refused(why), _) => Some(why),
            (Reach::Up, Some(why)) if !self.syncing => Some(why),
            _ => None,
        }
    }

    /// What the library is called, `name`, in the row at `y`, up to `right`: a
    /// field while it is typed. Returns where it ends.
    fn titled(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        name: &str,
    ) -> i32 {
        let Some(title) = &self.title else {
            let more = (Id::Name, Some(Icon::Right));
            return says(scene, more, (y, right), ("Name", name));
        };
        let id = Id::Key(Key::Board);
        label(scene, id, y, HIGH, "Name");
        let at = (SAID, y + (HIGH - widget::BUTTON) / 2, right);
        field(scene, id, at, (&title.typed, "Home"), true);
        y + HIGH
    }

    /// The server `bond` names, from `y` down to `right`: what is known of
    /// it, and Unpair, with what would be out of reach after.
    fn connected(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        bond: &Bond,
        clock: Clock,
    ) {
        let y = self.addressed(scene, (y, right), bond);
        let last = self.synced.as_ref();
        let print = bond
            .pin
            .map(|pin| pin.fingerprint())
            .or(last.and_then(|last| last.print.clone()));
        let vaulted = last
            .and_then(|last| last.vaulted)
            .map(|at| format!("{} {}", hour(at, clock), ago(at)));
        let version = last
            .map(|last| last.version.clone())
            .filter(|version| !version.is_empty());
        let facts = [
            ("Fingerprint", print),
            ("Backup", vaulted),
            ("Version", version),
        ];
        let y = facts
            .into_iter()
            .filter_map(|(name, value)| Some((name, value?)))
            .fold(y, |y, (name, value)| {
                says(
                    scene,
                    (Id::Pane, None),
                    (y, right),
                    (name, &value),
                )
            });
        let only = match self.away {
            0 => String::new(),
            1 => "1 document only on this server".to_owned(),
            n => format!("{n} documents only on this server"),
        };
        let unpair = (Id::Unpair, Some(Icon::Unlink));
        says(scene, unpair, (y, right), ("Unpair", &only));
    }

    /// Where the server `bond` names is, to be typed over if its certificate
    /// tells it from any other, in the row at `y`, up to `right`, and why it is
    /// not in reach. Returns where that ends.
    fn addressed(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        bond: &Bond,
    ) -> i32 {
        if self.steps.addressing() {
            label(scene, Id::Pane, y, HIGH, "Address");
            let top = y + (HIGH - widget::BUTTON) / 2;
            scene.nest(|scene| {
                self.steps
                    .field(scene, (top, right), SAID);
            });
            return y + HIGH;
        }
        let more = match bond.pin {
            Some(_) => (Id::Moved, Some(Icon::Right)),
            None => (Id::Pane, None),
        };
        let words = ("Address", bond.address.shown());
        let y = says(scene, more, (y, right), (words.0, &words.1));
        under(scene, (y, right), self.why().unwrap_or_default())
    }
}

/// Adds the row at `y`, up to `right`, that says that `name` is `value`: with
/// the mark of what a tap does as widget `id`, if one does something, and in
/// grey otherwise. Returns where it ends.
fn says(
    scene: &mut Scene<Id>,
    (id, mark): (Id, Option<Icon>),
    (y, right): (i32, i32),
    (name, value): (&str, &str),
) -> i32 {
    label(scene, id, y, HIGH, name);
    let end = right - EDGE - MARK;
    let at = Area::new(
        SAID,
        y + (HIGH - 36) / 2,
        end,
        y + (HIGH + 36) / 2,
    );
    let types = matches!(id, Id::Name | Id::Moved);
    let tone = if types { TEXT_PRIMARY } else { TEXT_SECONDARY };
    widget::text(scene, id, at, value, BODY, tone);
    if let Some(icon) = mark {
        let color = ICON_DEFAULT;
        let corner = (right - EDGE - MARK / 2, y + (HIGH - MARK) / 2);
        let area = Area::sized(corner.0, corner.1, MARK, MARK);
        scene.push(id, area, Look::Icon { icon, color });
        scene.target(id, Area::sized(LEFT, y, right - LEFT, HIGH));
    }
    y + HIGH
}

/// Adds more on what the row that ends at `y` says, `says`, on two lines at
/// most, if there is any. Returns where that ends.
fn under(scene: &mut Scene<Id>, (y, right): (i32, i32), says: &str) -> i32 {
    let wide = right - SAID;
    widget::wrap(says, SMALL, wide, 2)
        .iter()
        .fold(y, |y, line| {
            let at = Area::sized(SAID, y, wide, 31);
            widget::text(scene, Id::Pane, at, line, SMALL, TEXT_SECONDARY);
            y + 40
        })
}

#[cfg(test)]
mod test {
    use super::*;

    use std::time::Duration;

    use stepanova_core::hash::Hash as Pin;
    use stepanova_ui::keyboard::Key;

    use crate::os::clock;

    /// The bond with the server at `address`, holding `token`, if any, and
    /// trusting the certificate `pin` names, if any.
    fn bond(address: Address, token: Option<&str>, pin: Option<Pin>) -> Bond {
        Bond {
            token: token.map(str::to_owned),
            address,
            pin,
        }
    }

    /// A sync at `time` with a server whose vault had it all when `vaulted`
    /// says.
    fn last(time: &str, vaulted: Option<Stamp>) -> Last {
        Last {
            print: Some("ab12 cd34 ef56 0789".to_owned()),
            vaulted,
            version: "0.1.0".to_owned(),
            time: time.to_owned(),
        }
    }

    /// The pane as it shows.
    fn shown(server: &Server) -> Scene<Id> {
        let mut scene = Scene::new();
        server.view(&mut scene, (153, 1540), ("Home", Clock::Full));
        server.keys(&mut scene, (1620, 2160));
        scene
    }

    /// Whether the pane says `text`.
    fn told(server: &Server, text: &str) -> bool {
        shown(server)
            .nodes()
            .iter()
            .any(|node| match &node.look {
                Look::Label { text: said, .. } => said == text,
                _ => false,
            })
    }

    #[test]
    fn unpair_is_undone_until_the_pane_is_left() {
        let set = Address::parse("studio.local").unwrap();
        let mut server = Server::new(Some(bond(set, None, None)));
        let pin = Some(Pin::of(b"the server's certificate"));
        let paired = bond(usb(), Some("token"), pin);
        server.paired(paired.clone());
        assert_eq!(server.paired, Some(paired.clone()));
        assert_eq!(server.tap(Id::Unpair), Some(Pairing::Unpair));
        let code = Id::Steps(pairing::Id::Code);
        server.tap(code);
        let undone = Pairing::Keep(paired);
        assert_eq!(server.tap(Id::Undo), Some(undone), "undone");
        let key = Id::Steps(pairing::Id::Key(Key::Back));
        assert!(
            shown(&server).find(key).is_none(),
            "keys put away"
        );
        server.tap(Id::Unpair);
        server.leave();
        assert_eq!(server.tap(Id::Undo), None, "not once left");
    }

    #[test]
    fn a_server_that_moved_is_kept_at_its_new_address() {
        let pin = Some(Pin::of(b"the server's certificate"));
        let mut server = Server::new(Some(bond(usb(), Some("token"), pin)));
        let key = |key| Id::Steps(pairing::Id::Key(key));
        let typed = |server: &mut Server, text: &str| {
            server.tap(Id::Moved);
            (0..40).for_each(|_| drop(server.tap(key(Key::Back))));
            text.chars().for_each(|c| {
                server.tap(key(Key::Char(c)));
            });
            server.tap(key(Key::Action))
        };
        assert_eq!(
            typed(&mut server, "10.11.99.2"),
            None,
            "where it was"
        );
        assert_eq!(typed(&mut server, "no server"), None);
        let home = Address::parse("home.example:443").unwrap();
        let moved = bond(home, Some("token"), pin);
        assert_eq!(
            typed(&mut server, "home.example:443"),
            Some(Pairing::Keep(moved.clone())),
            "its token and certificate kept"
        );
        assert_eq!(server.paired, Some(moved));
        assert!(!server.steps.addressing());
    }

    #[test]
    fn pairing_anew_forgets_the_last_server_and_shows_the_pin() {
        let old = bond(usb(), Some("old"), None);
        let mut server = Server::new(Some(old));
        let at = clock::stamp();
        let backup = |day| format!("{} {day}", hour(at, Clock::Full));
        server.synced(last("14:02", Some(at)));
        assert!(told(&server, &backup("today")));
        clock::pass(Duration::from_secs(24 * 60 * 60));
        assert!(
            told(&server, &backup("yesterday")),
            "with none since, a day later"
        );
        server.tap(Id::Unpair);
        let other = Address::parse("192.168.1.20").unwrap();
        let pin = Pin::of(b"the other server's certificate");
        server.paired(bond(other, Some("new"), Some(pin)));
        assert!(server.synced.is_none(), "another server's sync");
        assert!(
            told(&server, &pin.fingerprint()),
            "before any sync"
        );
    }

    #[test]
    fn the_pane_shows_the_steps_until_paired_and_unpair_after() {
        let mut server = Server::new(None);
        let steps = shown(&server);
        let usual = Id::Steps(pairing::Id::Address(0));
        assert!(steps.find(usual).is_some(), "the USB server");
        assert!(steps.find(Id::Unpair).is_none());
        server.paired(bond(usb(), Some("token"), None));
        let paired = shown(&server);
        assert!(paired.find(Id::Unpair).is_some());
        assert!(server.pairs());
        server.sync();
        assert_eq!(server.told(), "Offline", "nothing to sync with");
        server.link(Reach::Up);
        assert_eq!(server.told(), "Connected");
        server.sync();
        assert_eq!(server.told(), "Syncing…", "under way");
        server.synced(last("14:03", None));
        assert!(!told(&server, "Backup"), "it has no vault");
        assert_eq!(server.told(), "Connected", "done");
        assert_eq!(usb().shown(), "10.11.99.2");
    }

    #[test]
    fn a_pass_that_ends_with_something_waiting_is_over() {
        let mut server = Server::new(None);
        server.paired(bond(usb(), Some("token"), None));
        server.link(Reach::Up);
        server.sync();
        assert_eq!(server.told(), "Syncing…");
        server.rested();
        assert_eq!(server.told(), "Connected");
    }
}
