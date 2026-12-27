//! # Pairing Steps Module
//!
//! The three steps that pair with a server, as in the design (Figma 6e):
//! choose it, from the addresses they begin with, or by one typed; run
//! the pair command shown on its computer; and type the code that prints, in
//! two halves. The last letter typed asks to pair, and beside the code is how
//! that goes. The Library pane shows them for the library the tablet is inside,
//! while that is on no server, and for a new one: under each other, or in two
//! columns where there is the room.

use std::hash::Hash;

use stepanova_core::pairing::LENGTH;
use stepanova_core::pairing::LETTERS;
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
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::DISPLAY;
use stepanova_ui::token::FILL_INVERSE;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::PAPER;
use stepanova_ui::token::RADIUS_M;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::STROKE_CHOSEN;
use stepanova_ui::token::STROKE_DEFAULT;
use stepanova_ui::token::TEXT_PRIMARY;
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
/// How far what is under a step is set in, how tall its name is, and how far
/// that is from what is under it, and the next step from that.
const INDENT: i32 = 48;
const NAMED: i32 = 36;
const NEAR: i32 = 24;
const APART: i32 = 48;
/// How tall the row of a server is, and how much of that is above and under it.
const ROW: i32 = 68;
const SPARE: i32 = 12;
/// How large the box of half a code is, and how far from what is beside it.
const BOX: (i32, i32) = (220, 117);
const BESIDE: i32 = 24;
/// How wide the pane is for the steps to be in two columns, and how wide the
/// first is then.
const BROAD: i32 = 1200;
const FIRST: i32 = 560;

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
    /// Asks once more by the same code, which no server took.
    Again,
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
/// address typed for another, whether the keyboard types it rather than the
/// code, whether it is typed over that of a server paired with, and whether it
/// was found to be none, the code typed, how pairing goes, and what that leaves
/// to do, if anything; and whether the server's folder is the usual one.
pub(crate) struct Steps {
    pub(crate) usual: bool,
    addresses: Vec<Address>,
    said: Option<String>,
    sent: Option<Ask>,
    offers: Option<Offer>,
    addressing: bool,
    moving: bool,
    wrong: bool,
    typing: Typing,
    typed: String,
    chosen: usize,
    code: String,
    door: Door,
}

/* STRUCTURES */

/// What there is to do about a pairing that came to nothing: widget `id`, and
/// what that `says`.
#[derive(Clone, Copy)]
struct Offer {
    says: &'static str,
    id: Id,
}

/* IMPLEMENTATIONS */

impl Steps {
    /// The steps that pair by `door` with one of `addresses`, or another.
    pub(crate) fn new(door: Door, addresses: Vec<Address>) -> Self {
        Self {
            typing: Typing::default(),
            typed: String::new(),
            code: String::new(),
            usual: door != Door::New,
            addressing: false,
            moving: false,
            wrong: false,
            offers: None,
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
                (self.moving, self.wrong) = (false, false);
                self.said = None;
                self.offers
                    .take_if(|offer| offer.id == Id::Move);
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
            Id::Again => self.ask(),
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
        (self.addressing, self.moving) = (true, true);
        self.wrong = false;
        self.typing.open(true);
    }

    /// Whether the address is being typed.
    pub(crate) fn addressing(&self) -> bool {
        self.addressing && self.typing.up()
    }

    /// The address typed over that of the server paired with, while it is
    /// being typed, if it is one.
    pub(crate) fn retyped(&self) -> Option<Address> {
        self.typed()
            .filter(|_| self.moving && self.addressing())
    }

    /// Whether the keyboard is up.
    pub(crate) fn typing(&self) -> bool {
        self.typing.up()
    }

    /// Puts the keyboard down.
    pub(crate) fn rest(&mut self) {
        self.typing.rest();
        self.wrong = false;
    }

    /// Takes that pairing worked: it says no more of how it went.
    pub(crate) fn done(&mut self) {
        self.failed(String::new());
        self.typing.rest();
        self.said = None;
    }

    /// Takes that no server took what was asked, and `why`: the code is still
    /// good, and can be asked by again.
    pub(crate) fn unmet(&mut self, why: String) {
        self.said = Some(why);
        self.offers = Some(Offer {
            says: "Try again",
            id: Id::Again,
        });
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
        self.offers = Some(Offer {
            says: "Move this library there",
            id: Id::Move,
        });
    }

    /// Adds the three steps from `y` down to `right`. Returns where they end.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
    ) -> i32 {
        let broad = right - LEFT >= BROAD;
        let (x, end) = match broad {
            true => (LEFT + FIRST + APART, LEFT + FIRST),
            false => (LEFT, right),
        };
        let under = step(scene, (LEFT, y), 1, "Choose a server");
        let first = self.servers(scene, (under, end));
        let top = if broad { y } else { first + APART };
        let under = step(scene, (x, top), 2, "Run on the server");
        let command = if self.usual { COMMAND } else { ANOTHER };
        let at = Area::new(x + INDENT, under, right, under + NAMED);
        let (id, kind) = (Id::Steps, BODY.exact());
        widget::text(scene, id, at, command, kind, TEXT_PRIMARY);
        let top = under + NAMED + APART;
        let under = step(scene, (x, top), 3, "Enter the code");
        self.boxes(scene, (x + INDENT, under));
        let beside = x + INDENT + 2 * (BOX.0 + BESIDE);
        self.goes(scene, (beside, under, right));
        first.max(under + BOX.1)
    }

    /// How tall they are, `wide` across.
    pub(crate) fn tall(&self, wide: i32) -> i32 {
        self.view(&mut Scene::new(), (0, LEFT + wide))
    }

    /// Adds the field the address is typed in, from `y` down and `x` to
    /// `right`, its hint shown until something is typed, and over its end
    /// that it is no address, if so. Returns where it ends.
    pub(crate) fn field(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        x: i32,
    ) -> i32 {
        let words = (self.typed.as_str(), "Address");
        let area = Area::sized(x, y, right - x, widget::BUTTON);
        let kind = (BODY, self.addressing());
        widget::field(scene, Id::Typed, area, words, kind);
        if self.wrong {
            let over = y - if self.moving { NAMED } else { NAMED + 16 };
            let at = Area::new(x, over, right, over + 32);
            let says = "Not an address";
            let look = Look::label(says, SMALL, TEXT_PRIMARY, Align::End);
            scene.push(Id::Typed, at, look);
        }
        y + widget::BUTTON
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
    /// as one has, the last of which asks to pair, and one more of which begins
    /// another.
    fn press(&mut self, key: Key) -> Option<Asked> {
        if self.addressing {
            let typed = self
                .typing
                .press(key, &mut self.typed);
            self.wrong &= typed != Typed::Changed;
            return self.addressed(typed == Typed::Done);
        }
        let key = match key {
            Key::Char(c) if !LETTERS.contains(&coded(c)) => return None,
            Key::Space => return None,
            key => key,
        };
        if matches!(key, Key::Char(_)) && self.code.len() >= LENGTH {
            self.code.clear();
        }
        let typed = self
            .typing
            .press(key, &mut self.code);
        self.code = self.code.to_ascii_uppercase();
        let full = self.code.len() == LENGTH;
        if typed != Typed::Changed || !full {
            return None;
        }
        self.typing.rest();
        self.ask()
    }

    /// Asks to pair with the server chosen by the code typed.
    fn ask(&mut self) -> Option<Asked> {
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

    /// Takes that the address typed is the one meant, if it is `done`: the
    /// code is typed next, unless a server moved there. What is none is left
    /// to be typed on.
    fn addressed(&mut self, done: bool) -> Option<Asked> {
        if !done || self.typed.is_empty() {
            return None;
        }
        let Some(address) = self.typed() else {
            self.typing.focus();
            self.wrong = true;
            return None;
        };
        if self.moving {
            return Some(Asked::Address(address));
        }
        self.addressing = false;
        self.typing.open(false);
        None
    }

    /// Asks for what `ask` says.
    fn send(&mut self, ask: Ask) -> Option<Asked> {
        self.said = Some("Pairing…".to_owned());
        self.sent = Some(ask.clone());
        self.offers = None;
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
    /// where they end.
    fn servers(&self, scene: &mut Scene<Id>, (y, right): (i32, i32)) -> i32 {
        let top = |n: usize| y - SPARE + ROW * n as i32;
        let row = |n: usize| Area::sized(LEFT, top(n), right - LEFT, ROW);
        let inset = INDENT;
        let count = self.addresses.len();
        self.addresses
            .iter()
            .enumerate()
            .for_each(|(n, address)| {
                let kind = if *address == usb() { "USB" } else { "" };
                let shown = address.shown();
                let says = (shown.as_str(), kind, n == self.chosen);
                widget::radio(scene, Id::Address(n), (row(n), inset), says);
            });
        let another = self.chosen >= count;
        let says = ("Another address", "", another);
        widget::radio(
            scene,
            Id::Address(count),
            (row(count), inset),
            says,
        );
        let end = top(count) + SPARE + NAMED;
        match another {
            true => self.field(scene, (end + 16, right), LEFT + INDENT),
            false => end,
        }
    }

    /// The code's two boxes of four letters, the top left of the first at
    /// `at`: the one being typed in has a black edge, and a caret.
    fn boxes(&self, scene: &mut Scene<Id>, at: (i32, i32)) {
        let id = Id::Code;
        let typing = self.typing.up() && !self.addressing;
        let next = self.code.len() * 2 / LENGTH;
        [0, 1]
            .into_iter()
            .for_each(|half| {
                let x = at.0 + half as i32 * (BOX.0 + BESIDE);
                let area = Area::sized(x, at.1, BOX.0, BOX.1);
                let on = typing && next == half;
                let (color, wide) = match on {
                    true => (LINE_STRONG, STROKE_CHOSEN),
                    false => (LINE_DEFAULT, STROKE_DEFAULT),
                };
                scene.push(id, area, Look::fill(PAPER, RADIUS_M));
                scene.push(id, area, Look::ring(color, wide, RADIUS_M));
                let part: String = self
                    .code
                    .chars()
                    .skip(half * LENGTH / 2)
                    .take(LENGTH / 2)
                    .collect();
                if on {
                    let end = x + (BOX.0 + widget::measure(&part, DISPLAY)) / 2;
                    let caret = Area::sized(end + 4, at.1 + 28, 3, BOX.1 - 56);
                    scene.push(id, caret, Look::fill(FILL_INVERSE, 0.0));
                }
                let look =
                    Look::label(&part, DISPLAY, TEXT_PRIMARY, Align::Center);
                scene.push(id, area, look);
                scene.target(id, area);
            });
    }

    /// Adds how pairing goes, from `x` to `right` beside the code's boxes,
    /// which start at `y`, with what there is to do about it under that.
    fn goes(&self, scene: &mut Scene<Id>, (x, y, right): (i32, i32, i32)) {
        let said = self
            .said
            .as_deref()
            .unwrap_or_default();
        let most = if self.offers.is_some() { 1 } else { 3 };
        let lines = widget::wrap(said, SMALL, right - x, most);
        lines
            .iter()
            .zip(0..)
            .for_each(|(line, n)| {
                let at = Area::new(x, y + 38 * n, right, y + 38 * n + 32);
                let tone = TEXT_PRIMARY;
                widget::text(scene, Id::Steps, at, line, SMALL, tone);
            });
        if let Some(Offer { id, says }) = self.offers {
            let at = (x, y + BOX.1 - widget::BUTTON);
            widget::button(scene, id, at, says);
        }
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

/// `c` as a code has it.
fn coded(c: char) -> u8 {
    u8::try_from(c)
        .unwrap_or_default()
        .to_ascii_uppercase()
}

/// Step `n` of pairing, named `name`, its top left at `at`; where what is
/// under it starts.
fn step(scene: &mut Scene<Id>, (x, y): (i32, i32), n: u8, name: &str) -> i32 {
    let id = Id::Steps;
    let (kind, tone) = (BODY_STRONG, TEXT_PRIMARY);
    let at = Area::sized(x, y, INDENT, NAMED);
    widget::text(scene, id, at, &n.to_string(), kind, tone);
    let at = Area::sized(x + INDENT, y, 400, NAMED);
    widget::text(scene, id, at, name, kind, tone);
    y + NAMED + NEAR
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
        steps.failed("Wrong or expired code.".to_owned());
        assert_eq!(
            steps.said.as_deref(),
            Some("Wrong or expired code.")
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
    fn what_is_no_address_is_said_to_be_none_and_the_code_comes_after() {
        let mut steps = steps();
        steps.tap(Id::Address(1));
        typed(&mut steps, "no server");
        assert_eq!(steps.tap(Id::Key(Key::Action)), None);
        assert!(steps.wrong && steps.addressing(), "typed on");
        steps.tap(Id::Key(Key::Back));
        assert!(!steps.wrong);
        steps.typed = "192.168.1.20".into();
        assert_eq!(steps.tap(Id::Key(Key::Action)), None);
        assert!(!steps.addressing() && steps.typing.up());
        let sent = Address::parse("192.168.1.20").unwrap();
        let sent = Asked::Pair(asked(sent, Door::This));
        let made = typed(&mut steps, "lkioqmxabcd");
        assert_eq!(
            made,
            vec![sent.clone()],
            "no code has an L, an I or an O"
        );
        steps.unmet("The server cannot be reached.".into());
        assert_eq!(steps.code, "KQMXABCD", "still good");
        assert_eq!(steps.tap(Id::Again), Some(sent));
        assert!(steps.offers.is_none(), "it is on its way");
        steps.unmet("The server cannot be reached.".into());
        steps.tap(Id::Address(0));
        let other = Asked::Pair(asked(usb(), Door::This));
        assert_eq!(
            steps.tap(Id::Again),
            Some(other),
            "the one chosen"
        );
        steps.tap(Id::Code);
        typed(&mut steps, "x");
        assert_eq!(steps.code, "X", "another code");
    }

    #[test]
    fn a_pairing_that_fails_late_leaves_the_code_typed_since() {
        let mut steps = steps();
        typed(&mut steps, "kqmxabcd");
        steps.tap(Id::Key(Key::Back));
        steps.tap(Id::Key(Key::Back));
        steps.failed("Wrong or expired code.".into());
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
