//! # Server Module
//!
//! The Server pane, as in the design (Figma 6e and 6d). While the device
//! is not paired, three steps: choose a server, from the one it is set to
//! and the computer at the end of its USB link; run the pair command shown
//! on that computer; and type the code it prints, in two halves of three
//! letters. Six letters typed pair the device, and a line under the code
//! says how that goes. Once paired: the server's address, whether it is in
//! reach, and Unpair, which acts at once and offers Undo while the pane
//! shows. Wi-Fi servers and other addresses wait for backing up over
//! Wi-Fi, and the keyboard's digits.

use std::hash::Hash;

use stepanova_core::hash::DeviceID;

use crate::ports::Reach;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::keyboard::Key;
use crate::ui::keyboard::Typed;
use crate::ui::keyboard::Typing;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::CAPTION;
use crate::ui::token::DISPLAY;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::widget;

/* CONSTANTS */

/// The computer at the end of the USB link, as the device reaches it.
pub(crate) const USB: &str = "http://10.11.99.2:7830";
/// The port a server answers on unless told otherwise.
const PORT: &str = ":7830";
/// How many letters a code has.
const LENGTH: usize = 6;
/// Where the pane's content starts, across.
const LEFT: i32 = 520;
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
    Unpair,
    Undo,
    Sync,
}

/// What the pane asks of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pairing {
    /// Pair with the server at an address, by a code.
    Pair {
        /// The server's address.
        address: String,
        /// The code, as typed.
        code: String,
    },
    /// Back up to the server at an address again, sending a token, as
    /// before Unpair.
    Undo {
        /// The server's address.
        address: String,
        /// Its token.
        token: String,
    },
    /// Stop backing up, and forget the token.
    Unpair,
    /// Back up, and take in what changed on the server, now.
    Sync,
}

/* API STRUCTURES */

/// What the pane shows: the servers to choose from and the one chosen,
/// the server paired with and its token, if any, or the one Unpair put
/// down, the code typed, a line saying how pairing goes, whether the
/// server is in reach, or why not, and its identity and when the device
/// last synced with it, if it has.
pub(crate) struct Server {
    synced: Option<(DeviceID, String)>,
    paired: Option<(String, String)>,
    undo: Option<(String, String)>,
    addresses: Vec<String>,
    said: Option<String>,
    typing: Typing,
    chosen: usize,
    reach: Reach,
    code: String,
}

/* IMPLEMENTATIONS */

impl Server {
    /// The pane for a device set to back up to `set`, if anywhere, paired
    /// with it by `token`, if it is.
    pub(crate) fn new(set: Option<String>, token: Option<String>) -> Self {
        let paired = set.clone().zip(token);
        let addresses: Vec<String> = set
            .into_iter()
            .chain([USB.to_owned()])
            .fold(Vec::new(), |mut kept, address| {
                if !kept.contains(&address) {
                    kept.push(address);
                }
                kept
            });
        Self {
            typing: Typing::default(),
            code: String::new(),
            synced: None,
            reach: Reach::Down,
            said: None,
            undo: None,
            chosen: 0,
            addresses,
            paired,
        }
    }

    /// Takes the server as in reach, or not.
    pub(crate) fn link(&mut self, reach: Reach) {
        self.reach = reach;
    }

    /// Takes that the device synced with the server whose identity is
    /// `server` at `time`, as the clock reads it.
    pub(crate) fn synced(&mut self, server: DeviceID, time: String) {
        self.synced = Some((server, time));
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
            Id::Address(n) if n < self.addresses.len() => {
                self.chosen = n;
                None
            },
            Id::Code => {
                self.typing.focus();
                None
            },
            Id::Key(key) => self.press(key),
            Id::Unpair => {
                self.undo = self.paired.take();
                self.typing.rest();
                Some(Pairing::Unpair)
            },
            Id::Undo => {
                let (address, token) = self.undo.take()?;
                self.paired = Some((address.clone(), token.clone()));
                Some(Pairing::Undo { address, token })
            },
            Id::Sync => Some(Pairing::Sync),
            Id::Address(_) => None,
        }
    }

    /// Takes how pairing went: the address and the token the server gave,
    /// or why it gave none.
    pub(crate) fn paired(&mut self, paired: Result<(String, String), String>) {
        self.code.clear();
        match paired {
            Ok(paired) => {
                (self.said, self.undo) = (None, None);
                self.paired = Some(paired);
            },
            Err(why) => self.said = Some(why),
        }
    }

    /// Adds the pane from `y` down, `right` its right edge, on a `size`
    /// screen.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        (y, right): (i32, i32),
        size: (i32, i32),
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        match &self.paired {
            Some((address, _)) => self.connected(scene, (y, right), address),
            None => self.pairing(scene, (y, right)),
        }
        let key = |key| I::from(Id::Key(key));
        self.typing
            .view(scene, size, "Done", key);
    }
}

/* Utilities for Server */

impl Server {
    /// Applies `key` to the code: letters only, six at most; the sixth asks
    /// to pair.
    fn press(&mut self, key: Key) -> Option<Pairing> {
        let key = match key {
            Key::Char(c) if !c.is_ascii_alphabetic() => return None,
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
        self.said = Some("Pairing…".to_owned());
        let address = self
            .addresses
            .get(self.chosen)?
            .clone();
        let code = self.code.clone();
        Some(Pairing::Pair { address, code })
    }

    /// The three steps, from `y` down to `right`.
    fn pairing<I>(&self, scene: &mut Scene<I>, (y, right): (i32, i32))
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        let pane = I::from(Id::Code);
        let up = self.reach == Reach::Up;
        let state = (up, "Not paired", said(&self.reach));
        let mut y = status(scene, (y, pane), state);
        if self.undo.is_some() {
            button(scene, I::from(Id::Undo), (LEFT, y + 8), "Undo");
            y += 88;
        }
        y = step(scene, (y, pane), 1, "Choose a server");
        self.addresses
            .iter()
            .enumerate()
            .for_each(|(n, address)| {
                let at = y + 68 * n as i32;
                let kind = if address == USB { "USB" } else { "" };
                let row = (shown(address), kind, n == self.chosen);
                radio(scene, I::from(Id::Address(n)), (at, right), row);
            });
        y += 68 * self.addresses.len() as i32 + 8;
        y = step(scene, (y, pane), 2, "Run on the computer");
        let address = self
            .addresses
            .get(self.chosen)
            .map_or("", |address| shown(address));
        let command = format!("stepanova-server pair {address}");
        let area = Area::sized(LEFT + INDENT, y + 8, right - LEFT - INDENT, 91);
        widget::boxed(scene, pane, area, LINE_DEFAULT);
        let text =
            Area::sized(LEFT + INDENT + 20, y + 27, right - LEFT - 100, 53);
        widget::text(scene, pane, text, &command, BODY, TEXT_PRIMARY);
        y += 115;
        y = step(scene, (y, pane), 3, "Enter the code");
        self.boxes(scene, y + 8, pane);
        let line = Area::sized(LEFT + INDENT, y + 141, right - LEFT, 36);
        let said = self.said.as_deref().unwrap_or("");
        widget::text(scene, pane, line, said, BODY, TEXT_SECONDARY);
    }

    /// The code's two boxes of three letters, from `y` down.
    fn boxes<I>(&self, scene: &mut Scene<I>, y: i32, id: I)
    where
        I: Copy + Eq + Hash,
    {
        let letters: Vec<char> = self.code.chars().collect();
        [0, 1]
            .into_iter()
            .for_each(|half| {
                let x = LEFT + INDENT + half * (167 + 24);
                let area = Area::sized(x, y, 167, 117);
                let ring = match self.typing.up() {
                    true => LINE_STRONG,
                    false => LINE_DEFAULT,
                };
                widget::boxed(scene, id, area, ring);
                let part: String = letters
                    .iter()
                    .skip(half as usize * 3)
                    .take(3)
                    .collect();
                let look =
                    Look::label(&part, DISPLAY, TEXT_PRIMARY, Align::Center);
                scene.push(id, area, look);
                scene.target(id, area);
            });
    }

    /// The server paired with, at `address`, from `y` down to `right`:
    /// when the device last synced with it, Sync now, its address and
    /// fingerprint, and Unpair.
    fn connected<I>(
        &self,
        scene: &mut Scene<I>,
        (y, right): (i32, i32),
        address: &str,
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let pane = I::from(Id::Code);
        let line = match (&self.synced, &self.reach) {
            (Some((_, time)), Reach::Up) => format!("Synced {time}"),
            (_, reach) => said(reach).to_owned(),
        };
        let up = self.reach == Reach::Up;
        let state = (up, shown(address), line.as_str());
        let y = status(scene, (y, pane), state);
        button(
            scene,
            I::from(Id::Sync),
            (LEFT, y + 8),
            "Sync now",
        );
        let top = rule(scene, pane, (y + 103, right));
        let address = address.trim_start_matches("http://");
        let print = self
            .synced
            .as_ref()
            .map(|(server, _)| fingerprint(server));
        let rows = [
            ("Address", Some(address)),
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
        button(
            scene,
            I::from(Id::Unpair),
            (LEFT, low + 8),
            "Unpair",
        );
    }
}

/// A rule across the pane at `y`, up to `right`; where what follows starts.
fn rule<I>(scene: &mut Scene<I>, id: I, (y, right): (i32, i32)) -> i32
where
    I: Copy + Eq + Hash,
{
    let look = Look::fill(LINE_DEFAULT, 0.0);
    scene.push(
        id,
        Area::sized(LEFT, y + 24, right - LEFT, 2),
        look,
    );
    y + 50
}

/// Whether the server is in reach, as the status says it, or why not if
/// it answers.
fn said(reach: &Reach) -> &str {
    match reach {
        Reach::Unheard(why) | Reach::Refused(why) => why,
        Reach::Down => "Offline",
        Reach::Up => "Online",
    }
}

/// The first eight bytes of the server's identity, as four groups of hex
/// digits, for a person to tell servers apart.
fn fingerprint(server: &DeviceID) -> String {
    server
        .bytes()
        .chunks(2)
        .take(4)
        .map(|pair| format!("{:02x}{:02x}", pair[0], pair[1]))
        .collect::<Vec<String>>()
        .join(" ")
}

/// `address` as a person reads it: no scheme, nor the usual port.
fn shown(address: &str) -> &str {
    let host = address.trim_start_matches("http://");
    host.strip_suffix(PORT)
        .unwrap_or(host)
}

/// The server icon, `title` beside it, and under that `line`, saying
/// whether the server is in reach, from `y` down, as widget `id`; where
/// what follows starts.
fn status<I>(
    scene: &mut Scene<I>,
    (y, id): (i32, I),
    (online, title, line): (bool, &str, &str),
) -> i32
where
    I: Copy + Eq + Hash,
{
    let icon = Look::Icon {
        color: TEXT_PRIMARY,
        icon: Icon::Server,
    };
    scene.push(id, Area::sized(LEFT, y + 32, 64, 64), icon);
    let at = Area::sized(LEFT + 92, y + 16, 900, 53);
    widget::text(scene, id, at, title, TITLE, TEXT_PRIMARY);
    let dot = Area::sized(LEFT + 92, y + 87, 16, 16);
    let look = match online {
        true => Look::fill(FILL_INVERSE, 8.0),
        false => Look::ring(LINE_STRONG, STROKE_DEFAULT, 8.0),
    };
    scene.push(id, dot, look);
    let at = Area::sized(LEFT + 120, y + 77, 900, 36);
    widget::text(scene, id, at, line, BODY, TEXT_SECONDARY);
    y + 133
}

/// Step `n` of pairing, named `name`, from `y` down, as widget `id`;
/// where its rows start.
fn step<I>(scene: &mut Scene<I>, (y, id): (i32, I), n: u8, name: &str) -> i32
where
    I: Copy + Eq + Hash,
{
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

/// A radio row at `y`, `right` its right edge: `name`, chosen or not,
/// with `kind` at the right.
fn radio<I>(
    scene: &mut Scene<I>,
    id: I,
    (y, right): (i32, i32),
    (name, kind, chosen): (&str, &str, bool),
) where
    I: Copy + Eq + Hash,
{
    let x = LEFT + INDENT;
    let circle = Area::sized(x, y + 12, 36, 36);
    scene.push(
        id,
        circle,
        Look::ring(LINE_STRONG, STROKE_DEFAULT, 18.0),
    );
    if chosen {
        let dot = Look::fill(FILL_INVERSE, 9.0);
        scene.push(id, Area::sized(x + 9, y + 21, 18, 18), dot);
    }
    let at = Area::sized(x + 60, y + 12, right - x - 160, 36);
    widget::text(scene, id, at, name, BODY, TEXT_PRIMARY);
    let look = Look::label(kind, CAPTION, TEXT_SECONDARY, Align::End);
    scene.push(
        id,
        Area::sized(right - 100, y + 14, 100, 31),
        look,
    );
    scene.target(id, Area::sized(LEFT, y, right - LEFT, 60));
}

/// An outlined button reading `label`, its top left at `at`.
fn button<I>(scene: &mut Scene<I>, id: I, at: (i32, i32), label: &str)
where
    I: Copy + Eq + Hash,
{
    let width = widget::measure(label, BODY) + 50;
    let area = Area::sized(at.0, at.1, width, 71);
    widget::boxed(scene, id, area, LINE_STRONG);
    let look = Look::label(label, BODY, TEXT_PRIMARY, Align::Center);
    scene.push(id, area, look);
    scene.target(id, area);
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn six_letters_typed_pair_with_the_server_chosen() {
        let set = "http://studio.local:7830".to_owned();
        let mut server = Server::new(Some(set.clone()), None);
        assert_eq!(server.addresses, [set.clone(), USB.to_owned()]);
        server.tap(Id::Address(1));
        server.tap(Id::Code);
        assert!(server.typing.up(), "typing");
        let typed: Vec<Option<Pairing>> = "k7qmx-ab"
            .chars()
            .map(|c| server.tap(Id::Key(Key::Char(c))))
            .collect();
        let asked = Pairing::Pair {
            address: USB.to_owned(),
            code: "KQMXAB".to_owned(),
        };
        assert_eq!(typed.last(), Some(&Some(asked)), "letters only");
        assert!(!server.typing.up());
        server.paired(Err("That is not the code.".to_owned()));
        assert_eq!(
            server.said.as_deref(),
            Some("That is not the code.")
        );
        assert!(server.code.is_empty(), "typed again");
        let token = "token".to_owned();
        server.paired(Ok((USB.to_owned(), token.clone())));
        assert_eq!(
            server.paired,
            Some((USB.to_owned(), token.clone()))
        );
        assert_eq!(server.tap(Id::Unpair), Some(Pairing::Unpair));
        let undone = Pairing::Undo {
            address: USB.to_owned(),
            token,
        };
        assert_eq!(server.tap(Id::Undo), Some(undone), "undone");
        server.tap(Id::Unpair);
        server.leave();
        assert_eq!(server.tap(Id::Undo), None, "not once left");
    }

    #[test]
    fn the_pane_shows_the_steps_until_paired_and_unpair_after() {
        let hits = |server: &Server| {
            let mut scene: Scene<Id> = Scene::new();
            server.view(&mut scene, (153, 1540), (1620, 2160));
            scene
        };
        let mut server = Server::new(None, None);
        let steps = hits(&server);
        assert!(
            steps
                .find(Id::Address(0))
                .is_some(),
            "the USB server"
        );
        assert!(steps.find(Id::Unpair).is_none());
        server.paired(Ok((USB.to_owned(), "token".to_owned())));
        let paired = hits(&server);
        assert!(paired.find(Id::Unpair).is_some());
        assert!(paired.find(Id::Sync).is_some());
        assert_eq!(server.tap(Id::Sync), Some(Pairing::Sync));
        assert_eq!(shown(USB), "10.11.99.2");
        let id = DeviceID::new([
            0x3f, 0x9a, 0x71, 0xc0, 0x8e, 0x2d, 0xc2, 0x1e, 0, 0, 0, 0, 0, 0,
            0, 0,
        ]);
        assert_eq!(fingerprint(&id), "3f9a 71c0 8e2d c21e");
    }
}
