//! # Wi-Fi Pane Module
//!
//! The upper part of the Network pane: Wi-Fi on or off, what it is doing,
//! and the networks in reach, the one the tablet is on first and then those
//! it knows. A tap joins one; one not known that wants a password asks for
//! it, and so does one whose password did not work. Nothing here leaves
//! Stepanova.

use std::hash::Hash;

use crate::os::network::Link;
use crate::os::wifi::Air;
use crate::os::wifi::Network;
use crate::os::wifi::Refusal;
use crate::os::wifi::Stand;
use crate::settings::panes::LEFT;
use crate::settings::panes::rule;
use crate::ui::geom::Area;
use crate::ui::keyboard::Key;
use crate::ui::keyboard::Typed;
use crate::ui::keyboard::Typing;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::widget;

/* CONSTANTS */

/// How many networks show at a time.
const ROWS: usize = 8;
/// How far apart they are.
const ROW: i32 = 68;

/* ENUMERATIONS */

/// The widgets of the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A network to join, by its place in the list.
    Network(usize),
    /// A choice of whether the radio is on.
    Radio(bool),
    /// A key of the keyboard.
    Key(Key),
    /// The password's field: a tap starts typing.
    Password,
    /// Puts the password down, back to the networks.
    Cancel,
    /// The networks after those shown.
    More,
    /// What only informs.
    Air,
}

/// What the pane asks of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Wish {
    /// Join a network, with a password if it was given one.
    Join(String, Option<String>),
    /// Turn the radio on, or off.
    Radio(bool),
}

/* API STRUCTURES */

/// What the pane shows: the networks in reach, once looked for, how many
/// are passed over, the one being joined, the one whose password is typed,
/// and that, and why the last could not be joined.
#[derive(Default)]
pub(crate) struct Wifi {
    refusal: Option<Refusal>,
    joining: Option<String>,
    asking: Option<String>,
    air: Option<Air>,
    typing: Typing,
    typed: String,
    skip: usize,
}

/* IMPLEMENTATIONS */

impl Wifi {
    /// Leaves the pane: the keyboard goes down, and the password with it.
    pub(crate) fn leave(&mut self) {
        self.cancel();
        self.refusal = None;
        self.skip = 0;
    }

    /// Takes what is in reach, if it could be looked for, and why the
    /// network asked for was not joined, if one was asked for and was not.
    pub(crate) fn heard(&mut self, air: Option<Air>, refusal: Option<Refusal>) {
        self.air = air.or(self.air.take());
        let joining = self.joining.take();
        if refusal == Some(Refusal::Password) {
            self.asking = joining;
            self.typing.open(false);
        }
        self.refusal = refusal.or(self.refusal);
    }

    /// Whether the tablet has yet to settle on a network, so that what is
    /// in reach is worth another look soon.
    pub(crate) fn unsettled(&self) -> bool {
        self.air
            .as_ref()
            .is_none_or(|air| air.stand != Stand::Joined)
    }

    /// Applies a tap on widget `id`: what it asks of the app, if anything.
    pub(crate) fn tap(&mut self, id: Id) -> Option<Wish> {
        match id {
            Id::Radio(on) => {
                self.leave();
                self.air = None;
                return Some(Wish::Radio(on));
            },
            Id::Network(n) => {
                let network = self.networks().get(n)?.clone();
                if network.known || !network.secured {
                    return Some(self.join(network.name, None));
                }
                self.asking = Some(network.name);
                self.typing.open(false);
                self.refusal = None;
            },
            Id::Key(key) => {
                let typed = self
                    .typing
                    .press(key, &mut self.typed);
                if typed == Typed::Done && !self.typed.is_empty() {
                    let name = self.asking.take()?;
                    let password = Some(std::mem::take(&mut self.typed));
                    return Some(self.join(name, password));
                }
            },
            Id::More => {
                let next = self.skip + ROWS;
                self.skip = if next < self.networks().len() { next } else { 0 };
            },
            Id::Password => self.typing.open(false),
            Id::Cancel => self.cancel(),
            Id::Air => {},
        }
        None
    }

    /// Adds the pane from `y` down, `right` its right edge, on a `size`
    /// screen, the tablet's link being `link`. Returns where what follows
    /// starts, if there is room for more.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        (y, right): (i32, i32),
        size: (i32, i32),
        link: Link,
    ) -> Option<i32>
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        let id = I::from(Id::Air);
        let on = link != Link::Airplane;
        let at = Area::sized(LEFT, y + 30, 400, 36);
        widget::text(scene, id, at, "Wi-Fi", BODY, TEXT_PRIMARY);
        let radio = [
            (Id::Radio(true).into(), "On", on),
            (Id::Radio(false).into(), "Off", !on),
        ];
        widget::choices(scene, (right, y + 16), &radio);
        let at = Area::sized(LEFT, y + 97, right - LEFT, 36);
        let state = self.state(link);
        widget::text(scene, id, at, &state, BODY, TEXT_SECONDARY);
        let y = rule(scene, id, (y + 97 + 36 + 28, right)) + 20;
        if let Some(name) = &self.asking {
            self.password(scene, (y, right), name);
            let key = |key| I::from(Id::Key(key));
            self.typing
                .view(scene, size, "Join", key);
            return None;
        }
        if !on {
            return Some(y);
        }
        Some(self.list(scene, (y, right)))
    }
}

/* Utilities for Wifi */

impl Wifi {
    fn networks(&self) -> &[Network] {
        self.air
            .as_ref()
            .map_or(&[], |air| &air.networks)
    }

    fn cancel(&mut self) {
        self.typing.rest();
        self.typed.clear();
        self.asking = None;
    }

    fn join(&mut self, name: String, password: Option<String>) -> Wish {
        self.joining = Some(name.clone());
        self.refusal = None;
        self.typing.rest();
        self.skip = 0;
        Wish::Join(name, password)
    }

    /// What Wi-Fi is doing, in a line.
    fn state(&self, link: Link) -> String {
        let current = self
            .air
            .as_ref()
            .and_then(|air| Some((air.stand, air.current.as_ref()?)));
        let name = |name: &String| format!("Joining {name}\u{2026}");
        match (link, &self.joining, self.refusal, current) {
            (Link::Airplane, ..) => "Off, as in airplane mode".to_owned(),
            (_, Some(joining), ..) => name(joining),
            (_, _, Some(Refusal::Password), _) => {
                "That password did not work".to_owned()
            },
            (_, _, Some(Refusal::Silence), _) => {
                "It did not answer. Is it still in reach?".to_owned()
            },
            (_, _, _, Some((Stand::Joining, joining))) => name(joining),
            (_, _, _, Some((Stand::Joined, on))) => {
                format!("Connected to {on}")
            },
            (Link::Online, ..) => "Connected".to_owned(),
            _ => "Looking for a network it knows\u{2026}".to_owned(),
        }
    }

    /// The networks, from `y` down to `right`; where what follows starts.
    fn list<I>(&self, scene: &mut Scene<I>, (y, right): (i32, i32)) -> i32
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        let current = self
            .air
            .as_ref()
            .and_then(|air| air.current.as_ref());
        let shown = self
            .networks()
            .iter()
            .enumerate()
            .skip(self.skip)
            .take(ROWS);
        let y = shown.fold(y, |y, (n, network)| {
            let kind = match (network.known, network.secured) {
                (true, _) => "Saved",
                (false, true) => "Locked",
                (false, false) => "Open",
            };
            let chosen = Some(&network.name) == current;
            let row = (network.name.as_str(), kind, chosen);
            let area = Area::sized(LEFT, y, right - LEFT, 60);
            let id = I::from(Id::Network(n));
            widget::radio(scene, id, (area, 0), row);
            y + ROW
        });
        if self.networks().len() <= ROWS {
            return y + 8;
        }
        let more = I::from(Id::More);
        widget::button(scene, more, (LEFT, y + 8), "More networks");
        y + 96
    }

    /// The field the password of `name` is typed in, from `y` down to
    /// `right`, as it is typed: the person has to get it right.
    fn password<I>(
        &self,
        scene: &mut Scene<I>,
        (y, right): (i32, i32),
        name: &str,
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let id = I::from(Id::Password);
        let at = Area::sized(LEFT, y + 8, right - LEFT, 36);
        let title = format!("Password for {name}");
        widget::text(scene, id, at, &title, BODY, TEXT_PRIMARY);
        let area = Area::sized(LEFT, y + 64, right - LEFT, 71);
        widget::boxed(scene, id, area, LINE_STRONG);
        let at = Area::sized(LEFT + 20, y + 81, right - LEFT - 40, 36);
        let words = (self.typed.as_str(), "");
        widget::line(scene, id, at, words, BODY, self.typing.up());
        scene.target(id, area);
        let cancel = I::from(Id::Cancel);
        widget::button(scene, cancel, (LEFT, y + 159), "Cancel");
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const SIZE: (i32, i32) = (1620, 2160);

    fn network(name: &str, secured: bool, known: bool) -> Network {
        Network {
            name: name.to_owned(),
            strength: 50,
            secured,
            known,
        }
    }

    /// The pane, having found networks and joined the first.
    fn found(more: usize) -> Wifi {
        let mut networks = vec![
            network("Home", true, true),
            network("Next door", true, false),
            network("Cafe", false, false),
        ];
        networks.extend(
            (0..more).map(|n| network(&format!("Far {n}"), true, false)),
        );
        let mut wifi = Wifi::default();
        let air = Air {
            current: Some("Home".into()),
            stand: Stand::Joined,
            networks,
        };
        wifi.heard(Some(air), None);
        wifi
    }

    fn typed(wifi: &mut Wifi, word: &str) -> Option<Wish> {
        word.chars().for_each(|c| {
            assert_eq!(wifi.tap(Id::Key(Key::Char(c))), None);
        });
        wifi.tap(Id::Key(Key::Action))
    }

    fn shows(wifi: &Wifi, id: Id) -> bool {
        let mut scene: Scene<Id> = Scene::new();
        wifi.view(&mut scene, (200, 1560), SIZE, Link::Online);
        scene.find(id).is_some()
    }

    #[test]
    fn a_network_known_or_open_is_joined_by_a_tap_and_another_asks_first() {
        let mut wifi = found(0);
        let join = |name: &str, password: Option<&str>| {
            Some(Wish::Join(
                name.into(),
                password.map(str::to_owned),
            ))
        };
        assert_eq!(wifi.tap(Id::Network(0)), join("Home", None));
        assert!(
            wifi.state(Link::Offline)
                .starts_with("Joining Home")
        );
        assert_eq!(wifi.tap(Id::Network(2)), join("Cafe", None));
        assert_eq!(wifi.tap(Id::Network(1)), None);
        assert!(shows(&wifi, Id::Password) && !shows(&wifi, Id::Network(0)));
        assert_eq!(
            wifi.tap(Id::Key(Key::Action)),
            None,
            "nothing typed"
        );
        assert_eq!(
            typed(&mut wifi, "opensesame"),
            join("Next door", Some("opensesame"))
        );
        assert!(
            shows(&wifi, Id::Network(0)),
            "back at the networks"
        );
    }

    #[test]
    fn a_password_that_did_not_work_is_asked_for_again() {
        let mut wifi = found(0);
        wifi.tap(Id::Network(1));
        typed(&mut wifi, "wrong");
        wifi.heard(None, Some(Refusal::Password));
        assert!(
            shows(&wifi, Id::Password),
            "and what is in reach is kept"
        );
        assert!(
            wifi.state(Link::Offline)
                .contains("did not work")
        );
        wifi.tap(Id::Cancel);
        assert!(shows(&wifi, Id::Network(1)));
        assert!(
            wifi.typed.is_empty(),
            "no password is left behind"
        );
    }

    #[test]
    fn networks_past_the_first_few_come_in_turn() {
        let mut wifi = found(10);
        assert!(shows(&wifi, Id::Network(7)) && !shows(&wifi, Id::Network(8)));
        wifi.tap(Id::More);
        assert!(shows(&wifi, Id::Network(12)) && !shows(&wifi, Id::Network(0)));
        wifi.tap(Id::More);
        assert!(shows(&wifi, Id::Network(0)), "and round again");
        assert!(!shows(&found(0), Id::More));
    }

    #[test]
    fn what_wifi_is_doing_is_told_at_every_moment() {
        let mut wifi = Wifi::default();
        assert!(
            wifi.state(Link::Airplane)
                .starts_with("Off")
        );
        assert!(
            wifi.state(Link::Offline)
                .starts_with("Looking")
        );
        assert!(wifi.unsettled());
        let air = Air {
            current: Some("Home".into()),
            stand: Stand::Joining,
            networks: Vec::new(),
        };
        wifi.heard(Some(air), None);
        assert!(
            wifi.state(Link::Offline)
                .starts_with("Joining Home")
        );
        assert!(wifi.unsettled());
        assert!(
            found(0)
                .state(Link::Online)
                .ends_with("to Home")
        );
        assert!(!found(0).unsettled());
        assert_eq!(
            wifi.tap(Id::Radio(false)),
            Some(Wish::Radio(false))
        );
        assert!(!shows(&wifi, Id::Network(0)));
    }
}
