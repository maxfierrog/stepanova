//! # Server Module
//!
//! The lower part of the Library pane: the library Stepanova is inside. First
//! what it is called, typed over in place, and at the other end what syncs it
//! now. Under that what it is kept on, side by side: the tablet with how many
//! of its documents are there, the server with when it was last synced, and
//! the server's vault with when that last had it all; a line between two is
//! broken while the one does not reach the other. Under those why the server
//! is not in reach or not all is sent, if it says so; its address, typed over
//! too, for a server that moved, which the certificate still tells from any
//! other; the fingerprint of the certificate the device pinned; its version;
//! and Unpair, which acts at once, with what would be out of reach after.
//! While the library is on no server, the three steps of pairing with one take
//! the place of all these, and just unpaired it can be undone while the pane
//! shows.

use derive_more::From;
use stepanova_core::profile::Clock;
use stepanova_core::spaces::LONG;
use stepanova_core::version::Stamp;
use stepanova_core::wire::Address;
use stepanova_ui::chain;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::keyboard::HEIGHT;
use stepanova_ui::keyboard::Key;
use stepanova_ui::keyboard::Typed;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::ICON_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::Type;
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

/// How far down what the library is kept on is drawn, and how far down from
/// there what it is called, and what is said of it.
const DRAWN: i32 = 106;
const NAMED: i32 = 166;
const TOLD: i32 = 206;
/// How far down from there what follows starts.
const UNDER: i32 = 292;
/// How far down from what is said of the server Unpair is.
const PART: i32 = 122;
/// How far apart what is said of the server is.
const APART: i32 = 56;
/// How tall the steps that pair are, down to what they say of how it goes.
const STEPS: i32 = 710;
/// How large an icon beside words is, and how far it is from them.
const MARK: i32 = 32;
const BESIDE: i32 = 14;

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
    /// Has the library synced.
    Sync,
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
    /// Sync now.
    Sync,
}

/* API STRUCTURES */

/// What the pane shows: what the library is called, as it is typed, if it is,
/// the steps that pair, the bond with the server paired
/// with, if any, or the one Unpair put down, whether the server is in reach, or
/// why not, whether a sync asked for is under way, how much waits to be sent,
/// the last sync, if there was one, and what it left behind, if anything, and
/// how many documents there are, and have their content on the server alone.
pub(crate) struct Server {
    pub(crate) steps: Steps,
    title: Option<Title>,
    synced: Option<Last>,
    pub(crate) docs: usize,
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
            docs: 0,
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
    fn stands(&self) -> String {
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

    /// Where the server is that the library is backed up to, if one is.
    pub(crate) fn address(&self) -> Option<String> {
        let bond = self.paired.as_ref()?;
        Some(bond.address.shown())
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
            Id::Sync => {
                self.sync();
                Some(Pairing::Sync)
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
    /// do, from `y` down to `right` on a `size` screen, the time told as
    /// `clock` has it.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        size: (i32, i32),
        (name, clock): (&str, Clock),
    ) {
        self.titled(scene, (y, right), name);
        let drawn = y + DRAWN;
        if let Some(bond) = &self.paired {
            self.kept(scene, (drawn, right), clock);
            let y = self.reason(scene, (drawn + UNDER, right));
            self.facts(scene, (y, right), bond);
            self.parting(scene, y + PART, right);
            return;
        }
        let room = drawn + UNDER + STEPS <= size.1 - HEIGHT;
        if room {
            self.kept(scene, (drawn, right), clock);
        }
        let y = if room { drawn + UNDER - 16 } else { drawn - 16 };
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

    /// What the library is called, `name`, at `y`, up to `right`: a field while
    /// it is typed, and otherwise what can be done now at the other end.
    fn titled(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        name: &str,
    ) {
        if let Some(title) = &self.title {
            let words = (title.typed.as_str(), "Home");
            typing(scene, (LEFT, y, right), words);
            return;
        }
        let now = match (&self.paired, &self.undo) {
            (Some(_), _) => Some((Id::Sync, Icon::Sync, "Sync now")),
            (None, Some(_)) => Some((Id::Undo, Icon::Undo, "Undo")),
            (None, None) => None,
        };
        let end = now.map_or(right, |(id, icon, says)| {
            let wide = MARK + BESIDE + widget::measure(says, BODY);
            does(scene, (id, icon), (right - wide, y + 3), says);
            right - wide - 40
        });
        named(scene, (Id::Name, HEADING), (LEFT, y, end), name);
    }

    /// What the library is kept on, drawn at `y`, up to `right`, and what
    /// there is to say of each, the time told as `clock` has it.
    fn kept(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        clock: Clock,
    ) {
        let id = Id::Pane;
        let wide = (right - LEFT) / 3;
        let columns = [0, 1, 2].map(|n| LEFT + wide * n + wide / 2);
        let paired = self.paired.is_some();
        let last = self.synced.as_ref();
        let vaulted = last.and_then(|last| last.vaulted);
        let vault = paired && (last.is_none() || vaulted.is_some());
        chain::tablet(scene, id, (columns[0], y));
        chain::server(scene, id, (columns[1], y), paired);
        chain::vault(scene, id, (columns[2], y), vault);
        let whole = [
            paired && self.reach == Reach::Up,
            paired && vaulted.is_some(),
        ];
        chain::links(scene, id, (columns, y), whole);
        let here = self.docs - self.away.min(self.docs);
        let docs = match (self.docs, self.away) {
            (1, 0) => "1 document".to_owned(),
            (docs, 0) => format!("{docs} documents"),
            (docs, _) => format!("{here} of {docs} documents"),
        };
        let stands = if paired { self.stands() } else { String::new() };
        let had = vaulted
            .map(|at| format!("{} {}", hour(at, clock), ago(at)))
            .unwrap_or_default();
        let told = [
            ("This tablet", docs),
            (
                if paired { "Server" } else { "No server" },
                stands,
            ),
            (if vault { "Backup" } else { "No backup" }, had),
        ];
        told.iter()
            .zip(columns)
            .for_each(|((name, says), x)| {
                let line = |down, tall| {
                    Area::sized(x - wide / 2, y + down, wide, tall)
                };
                let look = |says, kind, tone| {
                    Look::label(says, kind, tone, Align::Center)
                };
                let name = look(name, BODY_STRONG, TEXT_PRIMARY);
                scene.push(id, line(NAMED, 36), name);
                let says = look(says, SMALL, TEXT_SECONDARY);
                scene.push(id, line(TOLD, 32), says);
            });
    }

    /// Why the server is not in reach, or not all is sent, from `y` down to
    /// `right`, on two lines at most, if it says so. Returns where that ends.
    fn reason(&self, scene: &mut Scene<Id>, (y, right): (i32, i32)) -> i32 {
        let wide = right - LEFT;
        let lines =
            widget::wrap(self.why().unwrap_or_default(), SMALL, wide, 2);
        let end = lines.iter().fold(y, |y, line| {
            let at = Area::sized(LEFT, y, wide, 32);
            let look = Look::label(line, SMALL, TEXT_SECONDARY, Align::Center);
            scene.push(Id::Pane, at, look);
            y + 38
        });
        if end > y { end + 28 } else { y }
    }

    /// What there is to say of the server `bond` names, at `y`, side by side
    /// up to `right`: its address, to be typed over if its certificate tells
    /// it from any other, which takes all the room while it is; that; and its
    /// version.
    fn facts(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        bond: &Bond,
    ) {
        let below = y + 38;
        heads(scene, (LEFT, y), "Address");
        if self.steps.addressing() {
            scene.nest(|scene| {
                self.steps
                    .field(scene, (below - 17, right), LEFT);
            });
            return;
        }
        let last = self.synced.as_ref();
        let print = bond
            .pin
            .map(|pin| pin.fingerprint())
            .or(last.and_then(|last| last.print.clone()));
        let version = last
            .map(|last| last.version.clone())
            .filter(|version| !version.is_empty());
        let rest: Vec<(&str, String, i32)> =
            [("Fingerprint", print), ("Version", version)]
                .into_iter()
                .filter_map(|(name, said)| Some((name, said?)))
                .map(|(name, said)| {
                    let wide = widget::measure(name, SMALL)
                        .max(widget::measure(&said, BODY));
                    (name, said, wide)
                })
                .collect();
        let taken: i32 = rest
            .iter()
            .map(|(_, _, wide)| wide + APART)
            .sum();
        let shown = bond.address.shown();
        let room = (LEFT, below, right - taken);
        let end = match bond.pin {
            Some(_) => named(scene, (Id::Moved, BODY), room, &shown),
            None => value(scene, room, &shown),
        };
        rest.iter()
            .fold(end + APART, |x, (name, said, _)| {
                heads(scene, (x, y), name);
                value(scene, (x, below, right), said) + APART
            });
    }

    /// Unpair, at `y`, up to `right`, and what would be out of reach after.
    fn parting(&self, scene: &mut Scene<Id>, y: i32, right: i32) {
        does(
            scene,
            (Id::Unpair, Icon::Unlink),
            (LEFT, y),
            "Unpair",
        );
        let only = match self.away {
            0 => return,
            1 => "1 document only on this server".to_owned(),
            n => format!("{n} documents only on this server"),
        };
        let taken = MARK + BESIDE + widget::measure("Unpair", BODY) + 24;
        let at = Area::new(LEFT + taken, y + 2, right, y + 34);
        widget::text(scene, Id::Pane, at, &only, SMALL, TEXT_SECONDARY);
    }
}

/// Adds `name`, in `kind`, from (`x`, `y`) up to `right`, with a pencil after
/// it: a tap types over it, as widget `id`. Returns where that ends.
fn named(
    scene: &mut Scene<Id>,
    (id, kind): (Id, Type),
    (x, y, right): (i32, i32, i32),
    name: &str,
) -> i32 {
    let room = right - x - BESIDE - MARK;
    let wide = widget::measure(name, kind).min(room);
    let tall = (kind.size * 1.2) as i32;
    let words = Area::sized(x, y, wide, tall);
    widget::text(scene, id, words, name, kind, TEXT_PRIMARY);
    let top = y + (tall - MARK) / 2;
    let at = Area::sized(x + wide + BESIDE, top, MARK, MARK);
    scene.push(id, at, icon(Icon::Pen));
    let end = x + wide + BESIDE + MARK;
    scene.target(
        id,
        Area::new(x - 16, y - 24, end + 16, y + tall + 24),
    );
    end
}

/// Adds the field what the library is called is typed in, from (`x`, `y`) up
/// to `right`: what is typed, or the hint after it, on a line.
fn typing(
    scene: &mut Scene<Id>,
    (x, y, right): (i32, i32, i32),
    words: (&str, &str),
) {
    let id = Id::Key(Key::Board);
    let at = Area::sized(x, y, right - x, 41);
    widget::line(scene, id, at, words, HEADING, true);
    let foot = Area::sized(x, y + 53, right - x, 3);
    scene.push(id, foot, Look::fill(LINE_STRONG, 0.0));
    scene.target(id, at.grow(16));
}

/// Adds what a tap does, `says`, with its mark before it, at `x` and `y`, as
/// widget `id`.
fn does(
    scene: &mut Scene<Id>,
    (id, mark): (Id, Icon),
    (x, y): (i32, i32),
    says: &str,
) {
    scene.push(id, Area::sized(x, y + 2, MARK, MARK), icon(mark));
    let wide = widget::measure(says, BODY);
    let words = Area::sized(x + MARK + BESIDE, y, wide, 36);
    widget::text(scene, id, words, says, BODY, TEXT_PRIMARY);
    let reach = Area::sized(x, y, MARK + BESIDE + wide, 36);
    scene.target(id, reach.grow(24));
}

/// Adds what something is, `name`, over it, from (`x`, `y`).
fn heads(scene: &mut Scene<Id>, (x, y): (i32, i32), name: &str) {
    let wide = widget::measure(name, SMALL);
    let at = Area::sized(x, y, wide, 32);
    widget::text(scene, Id::Pane, at, name, SMALL, TEXT_SECONDARY);
}

/// Adds what something is `said` to be, from (`x`, `y`), up to `right` at most.
/// Returns where it ends.
fn value(
    scene: &mut Scene<Id>,
    (x, y, right): (i32, i32, i32),
    said: &str,
) -> i32 {
    let end = right.min(x + widget::measure(said, BODY));
    let at = Area::new(x, y, end, y + 36);
    widget::text(scene, Id::Pane, at, said, BODY, TEXT_PRIMARY);
    end
}

/// `icon` as it shows beside words.
fn icon(icon: Icon) -> Look {
    let color = ICON_DEFAULT;
    Look::Icon { icon, color }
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
        let of = ("Home", Clock::Full);
        server.view(&mut scene, (153, 1540), (1620, 2160), of);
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
        assert_eq!(server.address(), Some(usb().shown()));
        server.sync();
        assert_eq!(server.told(), "Offline", "nothing to sync with");
        server.link(Reach::Up);
        assert_eq!(server.told(), "Connected");
        server.sync();
        assert_eq!(server.told(), "Syncing…", "under way");
        server.synced(last("14:03", None));
        assert!(told(&server, "No backup"), "it has no vault");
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
