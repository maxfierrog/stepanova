//! # Pairing Steps Module
//!
//! The three steps that pair with a server, as in the design (Figma 6e):
//! choose it, from the addresses they begin with, or by one typed; run
//! the pair command shown on its computer; and type the code that prints, in
//! two halves. The last letter typed asks to pair, and a line under the code
//! says how that goes. The Library pane shows them for the library the tablet
//! is inside, while that is on no server, and for a new one.

use std::hash::Hash;

use stepanova_core::pairing::LENGTH;
use stepanova_core::wire::Address;
use stepanova_core::wire::PORT;
use stepanova_ui::geom::Area;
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
use stepanova_ui::widget;

use crate::pair::Ask;
use crate::pair::Door;
use crate::settings::panes::LEFT;

/* CONSTANTS */

/// The computer at the end of the USB link, as the device reaches it.
const USB: &str = "10.11.99.2";
/// What prints a code to pair by, on the server's computer.
const COMMAND: &str = "stepanova-server pair --dir ~/Stepanova";
/// What does for a library of its own, whose folder is another.
const ANOTHER: &str = "stepanova-server pair --dir FOLDER";
/// How far rows under a step are set in.
const INDENT: i32 = 60;

/* ENUMERATIONS */

/// The widgets of the steps.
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
    /// Has the library backed up to the empty server found, though another
    /// had it before.
    Move,
    /// What only informs.
    Steps,
}

/// What a tap on them asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    /// The address typed is the one meant.
    Address(Address),
    Pair(Ask),
}

/* API STRUCTURES */

/// What the steps show: the servers to choose from and the one chosen, the
/// address typed for another and whether the keyboard types it rather than the
/// code, the code typed, a line saying how pairing goes, and whether they offer
/// to move the library to the server last asked.
pub(crate) struct Steps {
    addresses: Vec<Address>,
    said: Option<String>,
    sent: Option<Ask>,
    addressing: bool,
    typing: Typing,
    typed: String,
    chosen: usize,
    offers: bool,
    code: String,
    door: Door,
}

/* IMPLEMENTATIONS */

impl Steps {
    /// The steps that pair by `door` with one of `addresses`, or another.
    pub(crate) fn new(door: Door, addresses: Vec<Address>) -> Self {
        Self {
            typing: Typing::default(),
            typed: String::new(),
            code: String::new(),
            addressing: false,
            offers: false,
            said: None,
            sent: None,
            chosen: 0,
            addresses,
            door,
        }
    }

    /// Applies a tap on widget `id`: what it asks for, if anything.
    pub(crate) fn tap(&mut self, id: Id) -> Option<Asked> {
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
            Id::Move => {
                let ask = self.sent.clone()?;
                let door = Door::Moved;
                self.send(Ask { door, ..ask })
            },
            Id::Address(_) | Id::Steps => None,
        }
    }

    /// Starts typing in place of `address`.
    pub(crate) fn retype(&mut self, address: &Address) {
        self.typed = address.shown();
        self.addressing = true;
        self.typing.open(true);
    }

    /// Whether the address is being typed.
    pub(crate) fn addressing(&self) -> bool {
        self.addressing && self.typing.up()
    }

    /// Puts the keyboard down.
    pub(crate) fn rest(&mut self) {
        self.typing.rest();
    }

    /// Takes that pairing worked: it says no more of how it went.
    pub(crate) fn done(&mut self) {
        self.failed(String::new());
        self.typing.rest();
        self.said = None;
    }

    /// Takes that pairing came to nothing, and `why`. The code it went by is
    /// of no more use, unlike one typed since.
    pub(crate) fn failed(&mut self, why: String) {
        let sent = self.sent.as_ref();
        if sent.is_some_and(|sent| sent.code == self.code) {
            self.code.clear();
        }
        self.said = Some(why);
    }

    /// Takes that the server asked holds nothing: the library can be moved
    /// there, by the same code.
    pub(crate) fn bare(&mut self) {
        self.said = Some("That server is empty.".to_owned());
        self.offers = true;
    }

    /// Adds the three steps from `y` down to `right`. Returns where what
    /// follows starts.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
    ) -> i32 {
        let id = Id::Steps;
        let y = step(scene, y, 1, "Choose a server");
        let y = self.servers(scene, (y, right));
        let y = step(scene, y, 2, "Run on the server");
        let wide = right - LEFT - INDENT;
        let area = Area::sized(LEFT + INDENT, y + 8, wide, 91);
        widget::boxed(scene, id, area, LINE_DEFAULT);
        let text = Area::sized(LEFT + INDENT + 20, y + 27, wide - 40, 53);
        let command = match self.door {
            Door::Moved | Door::This => COMMAND,
            Door::New => ANOTHER,
        };
        widget::text(scene, id, text, command, BODY, TEXT_PRIMARY);
        let y = step(scene, y + 115, 3, "Enter the code");
        self.boxes(scene, y + 8);
        let line = Area::sized(LEFT + INDENT, y + 141, wide, 36);
        let said = self.said.as_deref().unwrap_or("");
        widget::text(scene, id, line, said, BODY, TEXT_SECONDARY);
        if self.offers {
            let at = (LEFT + INDENT, y + 193);
            widget::button(scene, Id::Move, at, "Move this library there");
            return y + 193 + widget::BUTTON + 24;
        }
        y + 193
    }

    /// Adds the field the address is typed in, from `y` down and `x` to
    /// `right`, its hint shown until something is typed. Returns where what
    /// follows starts.
    pub(crate) fn field(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        x: i32,
    ) -> i32 {
        let words = (self.typed.as_str(), "Address");
        field(
            scene,
            Id::Typed,
            (x, y, right),
            words,
            self.addressing(),
        );
        y + widget::BUTTON + 24
    }

    /// Adds the keyboard, if it is up, on a `size` screen.
    pub(crate) fn keys(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        self.typing
            .view(scene, size, "Done", Id::Key);
    }
}

/* Utilities for Steps */

impl Steps {
    /// Applies `key` to what is being typed: to the code letters only, as many
    /// as one has, the last of which asks to pair.
    fn press(&mut self, key: Key) -> Option<Asked> {
        if self.addressing {
            let typed = self
                .typing
                .press(key, &mut self.typed);
            return match typed {
                Typed::Done => self.typed().map(Asked::Address),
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
        let (code, door) = (self.code.clone(), self.door);
        self.send(Ask {
            address,
            code,
            door,
        })
    }

    /// Asks for what `ask` says.
    fn send(&mut self, ask: Ask) -> Option<Asked> {
        self.said = Some("Pairing…".to_owned());
        self.sent = Some(ask.clone());
        self.offers = false;
        Some(Asked::Pair(ask))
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

    /// Adds the servers to choose from, from `y` down to `right`. Returns
    /// where what follows starts.
    fn servers(&self, scene: &mut Scene<Id>, (y, right): (i32, i32)) -> i32 {
        let top = |n: usize| y + 68 * n as i32;
        let row = |n: usize| Area::sized(LEFT, top(n), right - LEFT, 60);
        let count = self.addresses.len();
        self.addresses
            .iter()
            .enumerate()
            .for_each(|(n, address)| {
                let kind = if *address == usb() { "USB" } else { "" };
                let shown = address.shown();
                let says = (shown.as_str(), kind, n == self.chosen);
                let area = (row(n), INDENT);
                widget::radio(scene, Id::Address(n), area, says);
            });
        let another = self.chosen >= count;
        let says = ("Another address", "", another);
        let area = (row(count), INDENT);
        widget::radio(scene, Id::Address(count), area, says);
        let y = top(count + 1) + 8;
        match another {
            true => self.field(scene, (y, right), LEFT + INDENT),
            false => y,
        }
    }

    /// The code's two boxes of four letters, from `y` down.
    fn boxes(&self, scene: &mut Scene<Id>, y: i32) {
        let id = Id::Code;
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
}

/// The computer at the end of the USB link, as the device reaches it.
pub(crate) fn usb() -> Address {
    Address {
        host: USB.to_owned(),
        secure: true,
        port: PORT,
    }
}

/// Adds a field as tall as a button from (`x`, `y`) to `right`, as widget
/// `id`: the text in it, or its hint while there is none, on a line, and the
/// caret while it is `on`.
pub(super) fn field<I>(
    scene: &mut Scene<I>,
    id: I,
    (x, y, right): (i32, i32, i32),
    words: (&str, &str),
    on: bool,
) where
    I: Copy + Eq + Hash,
{
    let area = Area::sized(x, y, right - x, widget::BUTTON);
    let at = Area::sized(x, y + 17, right - x, 36);
    widget::line(scene, id, at, words, BODY, on);
    let (color, thick) = match on {
        true => (LINE_STRONG, 3),
        false => (LINE_DEFAULT, 2),
    };
    let foot = Area::sized(x, y + widget::BUTTON - 8, right - x, thick);
    scene.push(id, foot, Look::fill(color, 0.0));
    scene.target(id, area);
}

/// Step `n` of pairing, named `name`, from `y` down; where its rows start.
fn step(scene: &mut Scene<Id>, y: i32, n: u8, name: &str) -> i32 {
    let id = Id::Steps;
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
pub(crate) mod test {
    use super::*;

    /// What is asked as `text` is typed on `steps`.
    pub(crate) fn typed(steps: &mut Steps, text: &str) -> Vec<Asked> {
        text.chars()
            .map(|c| match c {
                ' ' => Key::Space,
                c => Key::Char(c),
            })
            .filter_map(|key| steps.tap(Id::Key(key)))
            .collect()
    }

    /// Pairing with `address` by the code KQMXABCD.
    pub(crate) fn asked(address: Address, door: Door) -> Ask {
        let code = "KQMXABCD".to_owned();
        Ask {
            address,
            code,
            door,
        }
    }

    fn steps() -> Steps {
        Steps::new(Door::This, vec![usb()])
    }

    #[test]
    fn the_letters_typed_pair_with_the_server_chosen() {
        let set = Address::parse("studio.local").unwrap();
        let mut steps = Steps::new(Door::This, vec![set, usb()]);
        steps.tap(Id::Address(1));
        steps.tap(Id::Code);
        assert!(steps.typing.up(), "typing");
        let sent = Asked::Pair(asked(usb(), Door::This));
        assert_eq!(
            typed(&mut steps, "k7qmx- abcd"),
            [sent],
            "letters only"
        );
        assert!(!steps.typing.up());
        steps.failed("That code does not hold.".to_owned());
        assert_eq!(
            steps.said.as_deref(),
            Some("That code does not hold.")
        );
        assert!(steps.code.is_empty(), "typed again");
    }

    #[test]
    fn a_code_before_its_address_waits_for_it_and_any_address_is_tls() {
        let mut steps = steps();
        steps.tap(Id::Address(1));
        assert!(steps.addressing(), "typing the address");
        steps.tap(Id::Code);
        assert_eq!(
            typed(&mut steps, "KQMXABCD"),
            [],
            "nowhere to send"
        );
        assert_eq!(steps.code, "KQMXABC", "the last letter waits");
        steps.tap(Id::Typed);
        typed(&mut steps, "http://192.168.1.20");
        steps.tap(Id::Code);
        let address = Address::parse("192.168.1.20").unwrap();
        assert!(address.secure);
        let sent = Asked::Pair(asked(address, Door::This));
        assert_eq!(typed(&mut steps, "D"), [sent]);
    }

    #[test]
    fn a_pairing_that_fails_late_leaves_the_code_typed_since() {
        let mut steps = steps();
        typed(&mut steps, "kqmxabcd");
        steps.tap(Id::Key(Key::Back));
        steps.tap(Id::Key(Key::Back));
        steps.failed("That code does not hold.".into());
        assert_eq!(steps.code, "KQMXAB");
    }

    #[test]
    fn an_empty_server_is_offered_the_library_by_the_same_code() {
        let offers = |steps: &Steps| {
            let mut scene = Scene::new();
            steps.view(&mut scene, (153, 1540));
            steps.keys(&mut scene, (1620, 2160));
            scene.find(Id::Move).is_some()
        };
        let mut steps = steps();
        assert_eq!(steps.tap(Id::Move), None, "nothing is offered");
        typed(&mut steps, "kqmxabcd");
        assert!(!offers(&steps));
        steps.bare();
        assert!(offers(&steps));
        let moved = Asked::Pair(asked(usb(), Door::Moved));
        assert_eq!(steps.tap(Id::Move), Some(moved));
        assert!(!offers(&steps), "it is on its way");
    }
}
