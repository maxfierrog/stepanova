//! # Server Module
//!
//! The Server pane, as in the design (Figma 6e and 6d). While the device is
//! not paired, a hint to start the server first, then three steps: choose a
//! server, from the one it is set to, the computer at the end of its USB link,
//! or an address typed; run the pair command shown on that computer; and type
//! the code it prints, in two halves. Its last letter typed pairs the device,
//! and a line under the code says how that goes. Once paired: the server's
//! address, whether it is in reach (or why not), its version, when its vault
//! last had all it holds, if it has one, the fingerprint of the certificate
//! the device pinned, how many documents wait to be sent, Sync now, Change
//! address, for a server that moved, which the certificate still tells from
//! any other, and Unpair, which acts at once and offers Undo while the pane
//! shows.

use std::hash::Hash;

use stepanova_core::pairing::LENGTH;
use stepanova_core::wire::Address;
use stepanova_core::wire::PORT;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::keyboard::Key;
use stepanova_ui::keyboard::Typed;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::CAPTION;
use stepanova_ui::token::DISPLAY;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::STROKE_DEFAULT;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::TITLE;
use stepanova_ui::widget;

use crate::ports::Reach;
use crate::settings::panes::LEFT;
use crate::settings::panes::rule;
use crate::store::backup::Bond;

/* CONSTANTS */

/// The computer at the end of the USB link, as the device reaches it.
const USB: &str = "10.11.99.2";
/// What prints a code to pair by, on the server's computer.
const COMMAND: &str = "stepanova-server pair --dir ~/Stepanova";
/// How far rows under a step are set in.
const INDENT: i32 = 60;

/* ENUMERATIONS */

/// The widgets of the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A server to choose, by its place in the list.
    Address(usize),
    /// A key of the keyboard.
    Key(Key),
    /// The code's boxes: a tap starts typing.
    Code,
    /// The address typed, once "Another address" is chosen: a tap starts
    /// typing it.
    Typed,
    Unpair,
    /// Starts typing the address the server paired with is at now.
    Moved,
    Undo,
    Sync,
    /// How many documents wait to be sent: their list is to come.
    Waiting,
}

/// What the pane asks of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pairing {
    /// Pair with the server at an address, by a code.
    Pair {
        /// The server's address.
        address: Address,
        /// The code, as typed.
        code: String,
    },
    /// Back up to the server a bond names, its token and pinned certificate
    /// kept: again, as before Unpair, or at another address.
    Keep(Bond),
    /// Stop backing up, and forget the token.
    Unpair,
    /// Back up, and take in what changed on the server, now.
    Sync,
}

/* API STRUCTURES */

/// What the pane shows: the servers to choose from and the one chosen,
/// the bond with the server paired with, if any, or the one Unpair put
/// down, the address typed for another server and whether the keyboard
/// types it rather than the code, the code typed, a line saying how
/// pairing goes, whether the server is in reach, or why not, whether a
/// sync asked for is under way, how many documents wait to be sent, the
/// last sync, if there was one, and what it left behind, if anything, and
/// how many documents have their content on the server alone.
pub(crate) struct Server {
    synced: Option<Last>,
    pub(crate) away: usize,
    paired: Option<Bond>,
    undo: Option<Bond>,
    addresses: Vec<Address>,
    said: Option<String>,
    waiting: Option<usize>,
    stuck: Option<String>,
    addressing: bool,
    syncing: bool,
    typing: Typing,
    chosen: usize,
    typed: String,
    reach: Reach,
    code: String,
    /// The code last sent to pair by.
    sent: String,
}

/// The last sync with the server.
pub(crate) struct Last {
    /// The fingerprint of the certificate the server is trusted by, over
    /// TLS.
    pub(crate) print: Option<String>,
    /// When the server's vault last had all it holds, if it has one.
    pub(crate) vaulted: Option<String>,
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
            typing: Typing::default(),
            typed: String::new(),
            code: String::new(),
            sent: String::new(),
            addressing: false,
            syncing: false,
            waiting: None,
            stuck: None,
            synced: None,
            reach: Reach::Down,
            said: None,
            undo: None,
            chosen: 0,
            away: 0,
            addresses,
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

    /// Takes how many documents have something the server has yet to
    /// take, if the store could tell.
    pub(crate) fn waiting(&mut self, waiting: Option<usize>) {
        self.waiting = waiting;
    }

    /// Leaves the pane: the keyboard goes down, and Unpair can no longer
    /// be undone.
    pub(crate) fn leave(&mut self) {
        self.typing.rest();
        self.undo = None;
    }

    /// Applies a tap on widget `id`: what it asks of the app, if anything.
    pub(crate) fn tap(&mut self, id: Id) -> Option<Pairing> {
        match id {
            Id::Address(n) if n <= self.addresses.len() => {
                self.chosen = n;
                self.addressing = n == self.addresses.len();
                match self.addressing {
                    true => self.typing.open(true),
                    false => self.typing.rest(),
                }
                None
            },
            Id::Typed | Id::Code => {
                self.addressing = id == Id::Typed;
                self.typing.open(self.addressing);
                None
            },
            Id::Key(key) => self.press(key),
            Id::Unpair => {
                self.undo = self.paired.take();
                self.typing.rest();
                Some(Pairing::Unpair)
            },
            Id::Undo => {
                let bond = self.undo.take()?;
                self.paired = Some(bond.clone());
                self.typing.rest();
                Some(Pairing::Keep(bond))
            },
            Id::Moved => {
                let bond = self.paired.as_ref()?;
                self.typed = bond.address.shown();
                self.addressing = true;
                self.typing.open(true);
                None
            },
            Id::Sync => {
                self.sync();
                Some(Pairing::Sync)
            },
            Id::Address(_) | Id::Waiting => None,
        }
    }

    /// Takes how pairing went: the bond with the server, holding the token
    /// it gave and the certificate it showed, or why it gave none. The code
    /// it went by is of no more use, unlike one typed since. What was
    /// synced before was another pairing's, and is forgotten.
    pub(crate) fn paired(&mut self, paired: Result<Bond, String>) {
        if self.code == self.sent {
            self.code.clear();
        }
        match paired {
            Ok(paired) => {
                (self.said, self.undo) = (None, None);
                (self.stuck, self.synced) = (None, None);
                self.paired = Some(paired);
                self.typing.rest();
            },
            Err(why) => self.said = Some(why),
        }
    }

    /// Adds the pane from `y` down, `right` its right edge, on a `size`
    /// screen.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        size: (i32, i32),
    ) {
        match &self.paired {
            Some(bond) => self.connected(scene, (y, right), bond),
            None => self.pairing(scene, (y, right)),
        }
        let key = |key| Id::Key(key);
        self.typing
            .view(scene, size, "Done", key);
    }
}

/* Utilities for Server */

impl Server {
    /// Applies `key` to the code: letters only, as many as one has; the last
    /// asks to pair.
    fn press(&mut self, key: Key) -> Option<Pairing> {
        if self.addressing {
            let typed = self
                .typing
                .press(key, &mut self.typed);
            return match typed {
                Typed::Done => self.moved(),
                _ => None,
            };
        }
        let key = match key {
            Key::Char(c) if !c.is_ascii_alphabetic() => return None,
            Key::Space => return None,
            Key::Char(_) if self.code.len() >= LENGTH => return None,
            key => key,
        };
        let typed = self
            .typing
            .press(key, &mut self.code);
        self.code = self.code.to_ascii_uppercase();
        let full = self.code.len() == LENGTH;
        if typed != Typed::Changed || !full {
            return None;
        }
        self.typing.rest();
        let Some(address) = self.address() else {
            self.said = Some("Choose a server, or type its address.".into());
            self.code.pop();
            return None;
        };
        self.said = Some("Pairing…".to_owned());
        let code = self.code.clone();
        self.sent.clone_from(&code);
        Some(Pairing::Pair { address, code })
    }

    /// Has the server paired with, if any, backed up to at the address
    /// typed, if that is another.
    fn moved(&mut self) -> Option<Pairing> {
        let address = self.typed()?;
        let bond = self
            .paired
            .take_if(|bond| bond.address != address)?;
        let bond = Bond { address, ..bond };
        self.paired = Some(bond.clone());
        Some(Pairing::Keep(bond))
    }

    /// The three steps, from `y` down to `right`.
    fn pairing(&self, scene: &mut Scene<Id>, (y, right): (i32, i32)) {
        let pane = Id::Code;
        let up = self.reach == Reach::Up;
        let state = (up, "Not paired", said(&self.reach));
        let mut y = status(scene, (y, pane), state);
        if self.undo.is_some() {
            let undo = Id::Undo;
            widget::button(scene, undo, (LEFT, y + 8), "Undo");
            y += 88;
        }
        y = step(scene, (y, pane), 1, "Choose a server");
        self.addresses
            .iter()
            .enumerate()
            .for_each(|(n, address)| {
                let at = y + 68 * n as i32;
                let kind = if *address == usb() { "USB" } else { "" };
                let shown = address.shown();
                let row = (shown.as_str(), kind, n == self.chosen);
                let area = Area::sized(LEFT, at, right - LEFT, 60);
                let id = Id::Address(n);
                widget::radio(scene, id, (area, INDENT), row);
            });
        let another = self.addresses.len();
        let at = y + 68 * another as i32;
        let area = Area::sized(LEFT, at, right - LEFT, 60);
        let row = ("Another address", "", self.chosen == another);
        let id = Id::Address(another);
        widget::radio(scene, id, (area, INDENT), row);
        y = at + 68 + 8;
        if self.chosen == another {
            y = self.field(scene, (y, right), LEFT + INDENT);
        }
        y = step(scene, (y, pane), 2, "Run on the server");
        let wide = right - LEFT - INDENT;
        let area = Area::sized(LEFT + INDENT, y + 8, wide, 91);
        widget::boxed(scene, pane, area, LINE_DEFAULT);
        let text = Area::sized(LEFT + INDENT + 20, y + 27, wide - 40, 53);
        widget::text(scene, pane, text, COMMAND, BODY, TEXT_PRIMARY);
        y += 115;
        y = step(scene, (y, pane), 3, "Enter the code");
        self.boxes(scene, y + 8, pane);
        let line =
            Area::sized(LEFT + INDENT, y + 141, right - LEFT - INDENT, 36);
        let said = self.said.as_deref().unwrap_or("");
        widget::text(scene, pane, line, said, BODY, TEXT_SECONDARY);
    }

    /// The server chosen: one listed, or the address typed, if it parses.
    fn address(&self) -> Option<Address> {
        match self.addresses.get(self.chosen) {
            Some(address) => Some(address.clone()),
            None => self.typed(),
        }
    }

    /// The address typed, if it parses, reached over TLS however it was
    /// typed.
    fn typed(&self) -> Option<Address> {
        let address = Address::parse(&self.typed)?;
        Some(Address {
            secure: true,
            ..address
        })
    }

    /// The field the address is typed in, from `y` down and `x` to `right`,
    /// its hint shown until something is typed; where what follows starts.
    fn field(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        x: i32,
    ) -> i32 {
        let id = Id::Typed;
        let area = Area::sized(x, y, right - x, 71);
        let ring = match self.addressing && self.typing.up() {
            true => LINE_STRONG,
            false => LINE_DEFAULT,
        };
        widget::boxed(scene, id, area, ring);
        let at = Area::sized(x + 20, y + 17, right - x - 40, 36);
        let typing = self.addressing && self.typing.up();
        let words = (self.typed.as_str(), "Address");
        widget::line(scene, id, at, words, BODY, typing);
        scene.target(id, area);
        y + 71 + 24
    }

    /// The code's two boxes of four letters, from `y` down.
    fn boxes(&self, scene: &mut Scene<Id>, y: i32, id: Id) {
        let letters: Vec<char> = self.code.chars().collect();
        [0, 1]
            .into_iter()
            .for_each(|half| {
                let x = LEFT + INDENT + half * (220 + 24);
                let area = Area::sized(x, y, 220, 117);
                let ring = match self.typing.up() && !self.addressing {
                    true => LINE_STRONG,
                    false => LINE_DEFAULT,
                };
                widget::boxed(scene, id, area, ring);
                let part: String = letters
                    .iter()
                    .skip(half as usize * LENGTH / 2)
                    .take(LENGTH / 2)
                    .collect();
                let look =
                    Look::label(&part, DISPLAY, TEXT_PRIMARY, Align::Center);
                scene.push(id, area, look);
                scene.target(id, area);
            });
    }

    /// The server paired with, at `address`, from `y` down to `right`:
    /// when the device last synced with it, Sync now, its address and
    /// fingerprint, and Unpair, with what would be out of reach after.
    fn connected(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        bond: &Bond,
    ) {
        let pane = Id::Code;
        let address = &bond.address;
        let line = match (&self.reach, &self.stuck, &self.synced) {
            (Reach::Up, ..) if self.syncing => "Syncing…".to_owned(),
            (Reach::Up, Some(why), _) => why.clone(),
            (Reach::Up, None, Some(last)) => format!("Synced {}", last.time),
            (reach, ..) => said(reach).to_owned(),
        };
        let up = self.reach == Reach::Up;
        let shown = address.shown();
        let state = (up, shown.as_str(), line.as_str());
        let y = status(scene, (y, pane), state);
        let waiting = self
            .waiting
            .filter(|waiting| *waiting > 0)
            .map(|waiting| format!("{waiting} waiting"));
        let x = match &waiting {
            Some(label) => {
                let id = Id::Waiting;
                LEFT + widget::button(scene, id, (LEFT, y + 8), label) + 16
            },
            None => LEFT,
        };
        widget::button(scene, Id::Sync, (x, y + 8), "Sync now");
        let top = rule(scene, pane, (y + 103, right));
        let address = address.authority();
        let last = self.synced.as_ref();
        let pinned = bond
            .pin
            .map(|pin| pin.fingerprint());
        let shown = last.and_then(|last| last.print.clone());
        let print = pinned.or(shown);
        let version = last
            .map(|last| last.version.as_str())
            .filter(|version| !version.is_empty());
        let rows = [
            ("Address", Some(address.as_str())),
            ("Version", version),
            (
                "Backup",
                last.and_then(|last| last.vaulted.as_deref()),
            ),
            ("Fingerprint", print.as_deref()),
        ];
        let rows = rows
            .into_iter()
            .filter_map(|(name, value)| Some((name, value?)))
            .zip(0..);
        rows.clone()
            .for_each(|((name, value), n)| {
                let at = top + 6 + n * 42;
                let label = Area::sized(LEFT, at, 143, 31);
                widget::text(scene, pane, label, name, CAPTION, TEXT_SECONDARY);
                let field = Area::sized(LEFT + 143, at, right - LEFT - 143, 31);
                widget::text(scene, pane, field, value, CAPTION, TEXT_PRIMARY);
            });
        let low = rule(
            scene,
            pane,
            (top + 6 + 42 * rows.count() as i32, right),
        );
        let x = match bond.pin {
            Some(_) => {
                let at = (LEFT, low + 8);
                let label = "Change address";
                LEFT + widget::button(scene, Id::Moved, at, label) + 16
            },
            None => LEFT,
        };
        widget::button(scene, Id::Unpair, (x, low + 8), "Unpair");
        if self.addressing && self.typing.up() {
            self.field(scene, (low + 103, right), LEFT);
            return;
        }
        let noun = match self.away {
            0 => return,
            1 => "1 document".to_owned(),
            n => format!("{n} documents"),
        };
        let told = format!("{noun} only on this server");
        let at = Area::sized(LEFT, low + 95, right - LEFT, 31);
        widget::text(scene, pane, at, &told, CAPTION, TEXT_SECONDARY);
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

/// The computer at the end of the USB link, as the device reaches it.
fn usb() -> Address {
    Address {
        host: USB.to_owned(),
        secure: true,
        port: PORT,
    }
}

/// The server icon, `title` beside it, and under that `line`, saying
/// whether the server is in reach, from `y` down, as widget `id`; where
/// what follows starts.
fn status(
    scene: &mut Scene<Id>,
    (y, id): (i32, Id),
    (online, title, line): (bool, &str, &str),
) -> i32 {
    let icon = Look::Icon {
        color: TEXT_PRIMARY,
        icon: Icon::Server,
    };
    scene.push(id, Area::sized(LEFT, y + 32, 64, 64), icon);
    let at = Area::sized(LEFT + 92, y + 16, 900, 53);
    widget::text(scene, id, at, title, TITLE, TEXT_PRIMARY);
    widget::dot(scene, id, (LEFT + 92, y + 87), online);
    let lines = widget::wrap(line, BODY, 900, 2);
    lines
        .iter()
        .zip(0..)
        .for_each(|(line, n)| {
            let at = Area::sized(LEFT + 120, y + 77 + 38 * n, 900, 36);
            widget::text(scene, id, at, line, BODY, TEXT_SECONDARY);
        });
    y + 95 + 38 * lines.len().max(1) as i32
}

/// Step `n` of pairing, named `name`, from `y` down, as widget `id`;
/// where its rows start.
fn step(scene: &mut Scene<Id>, (y, id): (i32, Id), n: u8, name: &str) -> i32 {
    let circle = Area::sized(LEFT, y + 16, 40, 40);
    let ring = Look::ring(LINE_STRONG, STROKE_DEFAULT, 20.0);
    scene.push(id, circle, ring);
    let number = n.to_string();
    let look = Look::label(&number, CAPTION, TEXT_PRIMARY, Align::Center);
    scene.push(id, circle, look);
    let at = Area::sized(LEFT + 60, y + 18, 600, 36);
    widget::text(scene, id, at, name, BODY, TEXT_PRIMARY);
    y + 76
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::hash::Hash as Pin;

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
    fn last(time: &str, vaulted: Option<&str>) -> Last {
        Last {
            print: Some("ab12 cd34 ef56 0789".to_owned()),
            vaulted: vaulted.map(str::to_owned),
            version: "0.1.0".to_owned(),
            time: time.to_owned(),
        }
    }

    /// Whether the pane says `text`.
    fn told(server: &Server, text: &str) -> bool {
        let mut scene: Scene<Id> = Scene::new();
        server.view(&mut scene, (153, 1540), (1620, 2160));
        scene
            .nodes()
            .iter()
            .any(|node| match &node.look {
                Look::Label { text: said, .. } => said == text,
                _ => false,
            })
    }

    #[test]
    fn the_letters_typed_pair_with_the_server_chosen() {
        let set = Address::parse("studio.local").unwrap();
        let mut server = Server::new(Some(bond(set.clone(), None, None)));
        assert_eq!(server.addresses, [set.clone(), usb()]);
        server.tap(Id::Address(1));
        server.tap(Id::Code);
        assert!(server.typing.up(), "typing");
        let typed: Vec<Option<Pairing>> = "k7qmx-abcd"
            .chars()
            .map(|c| server.tap(Id::Key(Key::Char(c))))
            .collect();
        let asked = Pairing::Pair {
            address: usb(),
            code: "KQMXABCD".to_owned(),
        };
        assert_eq!(typed.last(), Some(&Some(asked)), "letters only");
        assert!(!server.typing.up());
        server.paired(Err("That code does not hold.".to_owned()));
        assert_eq!(
            server.said.as_deref(),
            Some("That code does not hold.")
        );
        assert!(server.code.is_empty(), "typed again");
        let pin = Some(Pin::of(b"the server's certificate"));
        let paired = bond(usb(), Some("token"), pin);
        server.paired(Ok(paired.clone()));
        assert_eq!(server.paired, Some(paired.clone()));
        assert_eq!(server.tap(Id::Unpair), Some(Pairing::Unpair));
        let undone = Pairing::Keep(paired);
        assert_eq!(server.tap(Id::Undo), Some(undone), "undone");
        server.tap(Id::Unpair);
        server.leave();
        assert_eq!(server.tap(Id::Undo), None, "not once left");
    }

    #[test]
    fn a_server_that_moved_is_kept_at_its_new_address() {
        let pin = Some(Pin::of(b"the server's certificate"));
        let mut server = Server::new(Some(bond(usb(), Some("token"), pin)));
        let typed = |server: &mut Server, text: &str| {
            server.tap(Id::Moved);
            while !server.typed.is_empty() {
                server.tap(Id::Key(Key::Back));
            }
            text.chars().for_each(|c| {
                server.tap(Id::Key(Key::Char(c)));
            });
            server.tap(Id::Key(Key::Action))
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
        assert!(!server.typing.up());
    }

    #[test]
    fn a_code_typed_as_printed_is_sent_whole() {
        let mut server = Server::new(None);
        server.tap(Id::Address(0));
        server.tap(Id::Code);
        let keys = "KQMX ABCD"
            .chars()
            .map(|c| match c {
                ' ' => Key::Space,
                c => Key::Char(c),
            });
        let asked: Vec<Pairing> = keys
            .filter_map(|key| server.tap(Id::Key(key)))
            .collect();
        let code = "KQMXABCD".to_owned();
        let address = usb();
        assert_eq!(asked, [Pairing::Pair { address, code }]);
    }

    #[test]
    fn pairing_anew_forgets_the_last_server_and_shows_the_pin() {
        let old = bond(usb(), Some("old"), None);
        let mut server = Server::new(Some(old));
        server.synced(last("14:02", Some("14:01 today")));
        assert!(told(&server, "14:01 today"), "the backup");
        server.tap(Id::Unpair);
        let other = Address::parse("192.168.1.20").unwrap();
        let pin = Pin::of(b"the other server's certificate");
        server.paired(Ok(bond(other, Some("new"), Some(pin))));
        assert!(server.synced.is_none(), "another server's sync");
        assert!(
            told(&server, &pin.fingerprint()),
            "before any sync"
        );
    }

    #[test]
    fn a_code_before_its_address_waits_for_it_and_any_address_is_tls() {
        let mut server = Server::new(None);
        let type_in = |server: &mut Server, text: &str| {
            text.chars()
                .filter_map(|c| server.tap(Id::Key(Key::Char(c))))
                .last()
        };
        server.tap(Id::Address(1));
        server.tap(Id::Code);
        assert_eq!(
            type_in(&mut server, "KQMXABCD"),
            None,
            "nowhere to send"
        );
        assert_eq!(server.code, "KQMXABC", "the last letter waits");
        server.tap(Id::Typed);
        type_in(&mut server, "http://192.168.1.20");
        server.tap(Id::Code);
        let asked = type_in(&mut server, "D");
        let address = Address::parse("192.168.1.20").unwrap();
        assert!(address.secure);
        let code = "KQMXABCD".to_owned();
        assert_eq!(asked, Some(Pairing::Pair { address, code }));
    }

    #[test]
    fn undo_puts_the_keyboard_away() {
        let mut server = Server::new(Some(bond(usb(), Some("old"), None)));
        server.tap(Id::Unpair);
        server.tap(Id::Code);
        server.tap(Id::Undo);
        assert!(
            !server.typing.up(),
            "the keyboard over the connected view"
        );
    }

    #[test]
    fn another_server_is_paired_with_at_the_address_typed() {
        let mut server = Server::new(None);
        let type_in = |server: &mut Server, text: &str| {
            text.chars().for_each(|c| {
                server.tap(Id::Key(Key::Char(c)));
            });
        };
        server.tap(Id::Address(1));
        assert!(server.typing.up(), "typing the address");
        type_in(&mut server, "192.168.1.20");
        assert_eq!(server.typed, "192.168.1.20");
        server.tap(Id::Code);
        type_in(&mut server, "kqmxabc");
        let asked = server.tap(Id::Key(Key::Char('d')));
        let address = Address::parse("192.168.1.20").unwrap();
        let code = "KQMXABCD".to_owned();
        assert_eq!(asked, Some(Pairing::Pair { address, code }));
    }

    #[test]
    fn the_pane_shows_the_steps_until_paired_and_unpair_after() {
        let hits = |server: &Server| {
            let mut scene: Scene<Id> = Scene::new();
            server.view(&mut scene, (153, 1540), (1620, 2160));
            scene
        };
        let mut server = Server::new(None);
        let steps = hits(&server);
        assert!(
            steps
                .find(Id::Address(0))
                .is_some(),
            "the USB server"
        );
        assert!(steps.find(Id::Unpair).is_none());
        server.paired(Ok(bond(usb(), Some("token"), None)));
        let paired = hits(&server);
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
    fn a_pairing_that_fails_late_leaves_the_code_typed_since() {
        let mut server = Server::new(None);
        let mut key = |key| server.tap(Id::Key(key));
        "kqmxabcd".chars().for_each(|c| {
            key(Key::Char(c));
        });
        key(Key::Back);
        key(Key::Back);
        server.paired(Err("That code does not hold.".into()));
        assert_eq!(server.code, "KQMXAB");
    }

    #[test]
    fn a_pass_that_ends_with_something_waiting_is_over() {
        let mut server = Server::new(None);
        server.paired(Ok(bond(usb(), Some("token"), None)));
        server.link(Reach::Up);
        server.sync();
        assert_eq!(server.told(), "Syncing…");
        server.rested();
        assert_eq!(server.told(), "Connected");
    }
}
