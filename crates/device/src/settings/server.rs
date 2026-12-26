//! # Server Module
//!
//! The upper part of the Library pane: the library Stepanova is inside, by its
//! name, and the server it is on. While it is on none, the three steps of
//! pairing with one. Once paired: whether the server is in reach (or why not)
//! and how much waits to be sent, Sync now, the server's address and version,
//! when its vault last had all it holds, if it has one, the fingerprint of the
//! certificate the device pinned, Change address, for a server that moved,
//! which the certificate still tells from any other, and Unpair, which acts at
//! once and offers Undo while the pane shows.

use derive_more::From;
use stepanova_core::profile::Clock;
use stepanova_core::version::Stamp;
use stepanova_core::wire::Address;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::CAPTION;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::TITLE;
use stepanova_ui::widget;

use crate::os::clock::ago;
use crate::os::clock::hour;
use crate::pair::Ask;
use crate::pair::Door;
use crate::ports::Reach;
use crate::settings::pairing;
use crate::settings::pairing::Asked;
use crate::settings::pairing::Steps;
use crate::settings::pairing::usb;
use crate::settings::panes::LEFT;
use crate::store::backup::Bond;

/* CONSTANTS */

/// Where a library's name starts, right of its icon, and all that is told of
/// it.
pub(super) const NAMED: i32 = LEFT + 92;

/* ENUMERATIONS */

/// The widgets of the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, From)]
pub(crate) enum Id {
    /// A part of the steps that pair.
    #[from]
    Steps(pairing::Id),
    Unpair,
    /// Starts typing the address the server paired with is at now.
    Moved,
    Undo,
    Sync,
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
    /// Stop backing up, and forget the token.
    Unpair,
    /// Back up, and take in what changed on the server, now.
    Sync,
}

/* API STRUCTURES */

/// What the pane shows: the steps that pair, the bond with the server paired
/// with, if any, or the one Unpair put down, whether the server is in reach, or
/// why not, whether a sync asked for is under way, how much waits to be sent,
/// the last sync, if there was one, and what it left behind, if anything, and
/// how many documents have their content on the server alone.
pub(crate) struct Server {
    pub(crate) steps: Steps,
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

    /// Leaves the pane: the keyboard goes down, and Unpair can no longer
    /// be undone.
    pub(crate) fn leave(&mut self) {
        self.steps.rest();
        self.undo = None;
    }

    /// Applies a tap on widget `id`: what it asks of the app, if anything.
    pub(crate) fn tap(&mut self, id: Id) -> Option<Pairing> {
        match id {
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
            Id::Sync => {
                self.sync();
                Some(Pairing::Sync)
            },
            Id::Pane => None,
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

    /// Adds the library called `name`, and its server, from `y` down to
    /// `right`, the time told as `clock` has it. Returns where what follows
    /// starts.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        (name, clock): (&str, Clock),
    ) -> i32 {
        match &self.paired {
            None => self.pairing(scene, (y, right), name),
            Some(bond) => {
                self.connected(scene, (y, right), (name, bond), clock)
            },
        }
    }

    /// Adds the keyboard, if it is up, on a `size` screen.
    pub(crate) fn keys(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        scene.nest(|scene| self.steps.keys(scene, size));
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

    /// That the library called `name` is paired with no server, and how to,
    /// from `y` down to `right`. Returns where that ends.
    fn pairing(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        name: &str,
    ) -> i32 {
        let does = self
            .undo
            .is_some()
            .then_some((Id::Undo, "Undo"));
        let state = (false, name, "Not paired");
        let y = status(scene, (y, right), state, does);
        let mut end = y;
        scene.nest(|scene| end = self.steps.view(scene, (y, right)));
        end
    }

    /// The library called `name` and the server `bond` names, from `y` down
    /// to `right`: when the device last synced with it, Sync now, its address
    /// and fingerprint, and Unpair, with what would be out of reach after.
    /// Returns where that ends.
    fn connected(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        (name, bond): (&str, &Bond),
        clock: Clock,
    ) -> i32 {
        let line = match (&self.reach, &self.stuck, &self.synced) {
            (Reach::Up, ..) if self.syncing => "Syncing…".to_owned(),
            (Reach::Up, Some(why), _) => why.clone(),
            (Reach::Up, None, Some(last)) => format!("Synced {}", last.time),
            (reach, ..) => said(reach).to_owned(),
        };
        let line = match self.waiting {
            Some(1..) if self.stuck.is_some() => line,
            Some(n @ 1..) => format!("{line} · {n} waiting"),
            _ => line,
        };
        let state = (self.reach == Reach::Up, name, line.as_str());
        let does = Some((Id::Sync, "Sync now"));
        let y = status(scene, (y, right), state, does);
        let y = self.facts(scene, (y + 8, right), bond, clock) + 16;
        let x = match bond.pin {
            Some(_) => {
                let label = "Change address";
                NAMED + widget::button(scene, Id::Moved, (NAMED, y), label) + 16
            },
            None => NAMED,
        };
        let x = x + widget::button(scene, Id::Unpair, (x, y), "Unpair") + 24;
        let noun = match self.away {
            0 => String::new(),
            1 => "1 document only on this server".to_owned(),
            n => format!("{n} documents only on this server"),
        };
        let at = Area::sized(x, y + 20, right - x, 31);
        widget::text(
            scene,
            Id::Pane,
            at,
            &noun,
            CAPTION,
            TEXT_SECONDARY,
        );
        let y = y + widget::BUTTON + 24;
        let mut end = y;
        if self.steps.addressing() {
            scene.nest(|scene| {
                end = self
                    .steps
                    .field(scene, (y, right), NAMED);
            });
        }
        end
    }

    /// What is known of the server `bond` names, a line each, from `y` down to
    /// `right`. Returns where that ends.
    fn facts(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        bond: &Bond,
        clock: Clock,
    ) -> i32 {
        let pane = Id::Pane;
        let address = bond.address.authority();
        let last = self.synced.as_ref();
        let pinned = bond
            .pin
            .map(|pin| pin.fingerprint());
        let shown = last.and_then(|last| last.print.clone());
        let print = pinned.or(shown);
        let vaulted = last
            .and_then(|last| last.vaulted)
            .map(|at| format!("{} {}", hour(at, clock), ago(at)));
        let version = last
            .map(|last| last.version.as_str())
            .filter(|version| !version.is_empty());
        let rows = [
            ("Server", Some(address.as_str())),
            ("Version", version),
            ("Backup", vaulted.as_deref()),
            ("Fingerprint", print.as_deref()),
        ];
        let rows = rows
            .into_iter()
            .filter_map(|(name, value)| Some((name, value?)))
            .zip(0..);
        rows.clone()
            .for_each(|((name, value), n)| {
                let at = y + n * 42;
                let label = Area::sized(NAMED, at, 143, 31);
                widget::text(scene, pane, label, name, CAPTION, TEXT_SECONDARY);
                let x = NAMED + 143;
                let field = Area::sized(x, at, right - x, 31);
                widget::text(scene, pane, field, value, CAPTION, TEXT_PRIMARY);
            });
        y + 42 * rows.count() as i32
    }
}

/// Whether the server is in reach, as the status says it, or why not if
/// it answers.
fn said(reach: &Reach) -> &str {
    match reach {
        Reach::Unheard(why) | Reach::Refused(why) => why,
        Reach::Gated => "This network wants a sign-in first.",
        Reach::Down => "Offline",
        Reach::Up => "Online",
    }
}

/// The library called `title`, and under that `line`, saying whether its
/// server is in reach, from `y` down, with the button that `does` the likeliest
/// thing, if any, up to `right`. Returns where what follows starts.
fn status(
    scene: &mut Scene<Id>,
    (y, right): (i32, i32),
    (online, title, line): (bool, &str, &str),
    does: Option<(Id, &str)>,
) -> i32 {
    let id = Id::Pane;
    let icon = Look::Icon {
        color: TEXT_PRIMARY,
        icon: Icon::Library,
    };
    scene.push(id, Area::sized(LEFT, y + 32, 64, 64), icon);
    let end = does.map_or(right, |(id, label)| {
        let x = right - widget::breadth(label);
        widget::button(scene, id, (x, y + 28), label);
        x - 24
    });
    let x = NAMED;
    let at = Area::sized(x, y + 16, end - x, 53);
    widget::text(scene, id, at, title, TITLE, TEXT_PRIMARY);
    widget::dot(scene, id, (x, y + 87), online);
    let lines = widget::wrap(line, BODY, end - x - 28, 2);
    lines
        .iter()
        .zip(0..)
        .for_each(|(line, n)| {
            let at = Area::sized(x + 28, y + 77 + 38 * n, end - x - 28, 36);
            widget::text(scene, id, at, line, BODY, TEXT_SECONDARY);
        });
    y + 95 + 38 * lines.len().max(1) as i32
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
        assert!(paired.find(Id::Sync).is_some());
        assert_eq!(server.told(), "Offline");
        assert_eq!(server.tap(Id::Sync), Some(Pairing::Sync));
        assert_eq!(server.told(), "Offline", "nothing to sync with");
        server.link(Reach::Up);
        assert_eq!(server.told(), "Connected");
        assert_eq!(server.tap(Id::Sync), Some(Pairing::Sync));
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
