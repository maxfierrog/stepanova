//! # Wi-Fi Pane Module
//!
//! The upper part of the Network pane: Wi-Fi on or off, what it is doing, in
//! one line, and the networks in reach, those the tablet knows first. A tap
//! joins one, which is ringed in dashes until the tablet is on it, and then
//! in a line. One that wants a password asks for it on a page of its own,
//! and keeps what was typed until it works; the one the tablet is on has a
//! page too, to forget it. While the pane shows, no network changes places,
//! so none slips under a finger meant for another; and the last tap wins.
//! Nothing here leaves Stepanova.

use std::hash::Hash;
use std::mem;

use crate::os::network::Link;
use crate::os::wifi::Air;
use crate::os::wifi::Bid;
use crate::os::wifi::Errand;
use crate::os::wifi::Lock;
use crate::os::wifi::Network;
use crate::os::wifi::Refusal;
use crate::os::wifi::Stand;
use crate::settings::panes::LEFT;
use crate::settings::panes::rule;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::keyboard::Key;
use crate::ui::keyboard::Typed;
use crate::ui::keyboard::Typing;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::FILL_LEVEL;
use crate::ui::token::ICON_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::RADIUS_M;
use crate::ui::token::SMALL;
use crate::ui::token::SMALL_STRONG;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::token::Type;
use crate::ui::widget;

/* CONSTANTS */

/// A password as it is typed: large, and no two characters alike.
const PASSWORD: Type = Type::new(40.0, 400.0).exact();
/// How far below the foot of the pane the networks end.
pub(super) const FOOT: i32 = 144;
/// How far a network's ring reaches past its row on each side.
const REACH: i32 = 24;
/// How far a rule is from the row above it and the one below: a ring in a
/// row is as far from it as the switch is.
const EDGE: i32 = 32;
/// How much further apart those known and the others are: a rule parts them.
const PART: i32 = EDGE + 2 + EDGE;
/// How far apart networks are.
const ROW: i32 = 80;
/// How wide the bars of a signal are together.
const BARS: i32 = 42;

/* ENUMERATIONS */

/// The widgets of the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A network, by its place in the list.
    Network(usize),
    /// A choice of whether the radio is on.
    Radio(bool),
    /// The networks from this place on.
    More(usize),
    /// A key of the keyboard.
    Key(Key),
    /// The password's field: a tap starts typing.
    Password,
    /// Forgets the network whose page shows, once it is left.
    Forget,
    /// Leaves a network's page, back to the list.
    Others,
    /// Keeps the network after all.
    Undo,
    /// What only informs.
    Air,
}

/// What the pane asks of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Wish {
    /// Something of the network service.
    Ask(Errand),
    /// To turn the radio on, or off.
    Radio(bool),
}

/// What shows under the first line.
#[derive(Debug, Default, PartialEq, Eq)]
enum Page {
    /// The network the tablet is on, by name, and whether it is to be
    /// forgotten.
    Known(String, bool),
    /// The password of the network of this name.
    Password(String),
    #[default]
    List,
}

/// What Wi-Fi is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Now<'a> {
    /// It is on a network, by name once that is known.
    Joined(Option<&'a str>),
    Joining(&'a str),
    Looking,
    Apart,
    Off,
}

/* API STRUCTURES */

/// What the pane shows: the networks in reach, once looked for, how many of
/// them came first as known, and how many are passed over; the one being
/// joined, and the last that was not, and why; and what is typed.
#[derive(Default)]
pub(crate) struct Wifi {
    fault: Option<(String, Refusal)>,
    joining: Option<Bid>,
    air: Option<Air>,
    typing: Typing,
    typed: String,
    number: u32,
    head: usize,
    skip: usize,
    page: Page,
}

/* IMPLEMENTATIONS */

impl Wifi {
    /// Leaves the pane: the keyboard goes down, and the password with it.
    /// Returns what that asks for, if anything.
    pub(crate) fn leave(&mut self) -> Option<Wish> {
        let wish = self.close();
        self.fault = None;
        self.skip = 0;
        if let Some(mut air) = self.air.take() {
            air.networks
                .retain(|network| network.strength > 0);
            air.rank();
            self.take(air);
        }
        wish
    }

    /// Takes what is in reach, if it could be looked for, and what came of
    /// the join of a number, if there was one: of the last only. While the
    /// pane is `shown`, every network keeps its place.
    pub(crate) fn heard(
        &mut self,
        air: Option<Air>,
        joined: Option<(u32, Result<(), Refusal>)>,
        shown: bool,
    ) {
        let last = self
            .joining
            .as_ref()
            .map(|bid| bid.number);
        let joined = joined.filter(|(number, _)| last == Some(*number));
        if let Some((_, outcome)) = joined {
            self.settle(outcome);
        }
        match (air, &mut self.air) {
            (Some(new), Some(old)) if !new.looked => {
                (old.current, old.stand) = (new.current, new.stand);
            },
            (Some(new), Some(old)) if shown && !old.networks.is_empty() => {
                merge(old, new);
            },
            (Some(new), _) => self.take(new),
            (None, _) => {},
        }
    }

    /// Forgets which network the tablet was on, as its link is down: the
    /// next look tells.
    pub(crate) fn doubt(&mut self) {
        if let Some(air) = &mut self.air {
            (air.stand, air.current) = (Stand::Apart, None);
        }
    }

    /// Whether the tablet has yet to settle on a network, so that what is
    /// in reach is worth another look soon.
    pub(crate) fn unsettled(&self) -> bool {
        self.joining.is_some()
            || self
                .air
                .as_ref()
                .is_none_or(|air| air.stand != Stand::Joined)
    }

    /// Whether a password is being typed.
    pub(crate) fn types(&self) -> bool {
        self.typing.up()
    }

    /// The network the tablet is on or joining, or Wi-Fi itself, and how it
    /// stands: in two lines, the tablet's link being `link`, and having
    /// just begun to look for a network if it `seeks`.
    pub(crate) fn told(
        &self,
        link: Link,
        seeks: bool,
    ) -> (String, &'static str) {
        let (name, says) = match self.now(link, seeks) {
            Now::Joined(name) => (name, "Connected"),
            Now::Joining(name) => (Some(name), "Joining\u{2026}"),
            Now::Looking => (None, "Looking\u{2026}"),
            Now::Apart => (None, "Not connected"),
            Now::Off => (None, "Off"),
        };
        (name.unwrap_or("Wi-Fi").to_owned(), says)
    }

    /// Applies a tap on widget `id`: what it asks of the app, if anything.
    pub(crate) fn tap(&mut self, id: Id) -> Option<Wish> {
        match id {
            Id::Radio(on) => {
                (self.joining, self.fault) = (None, None);
                (self.air, self.skip) = (None, 0);
                if matches!(self.page, Page::Password(_)) {
                    self.close();
                }
                return Some(Wish::Radio(on));
            },
            Id::Network(n) => {
                let network = self.networks().get(n)?.clone();
                return self.choose(network);
            },
            Id::Key(key) => return self.key(key),
            Id::Password => self.typing.focus(),
            Id::Others => return self.close(),
            Id::More(next) => self.skip = next,
            Id::Forget => {
                let name = self.page.name()?.to_owned();
                self.close();
                self.page = Page::Known(name, true);
            },
            Id::Undo => {
                let name = self.page.name()?.to_owned();
                self.page = Page::Known(name, false);
            },
            Id::Air => {},
        }
        None
    }

    /// Adds the pane from `y` down, `right` its right edge, on a `size`
    /// screen, the tablet's link being `link`, and having just begun to
    /// look for a network if it `seeks`.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        (y, right): (i32, i32),
        size: (i32, i32),
        (link, seeks): (Link, bool),
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let id = I::from(Id::Air);
        let on = link != Link::Airplane;
        let at = Area::sized(LEFT, y + 30, 100, 36);
        widget::text(scene, id, at, "Wi-Fi", BODY, TEXT_PRIMARY);
        let radio = [
            (Id::Radio(true).into(), "On", on),
            (Id::Radio(false).into(), "Off", !on),
        ];
        widget::choices(scene, (right, y + 16), &radio);
        let at = Area::sized(LEFT + 120, y + 30, right - LEFT - 340, 36);
        let (state, news) = self.state(link, seeks);
        let color = if news { TEXT_PRIMARY } else { TEXT_SECONDARY };
        widget::text(scene, id, at, &state, BODY, color);
        rule(scene, id, (y + 90, right));
        let now = self.now(link, seeks);
        match &self.page {
            Page::Known(name, gone) => {
                self.known(scene, (y + 156, right), name, *gone);
            },
            Page::Password(name) => {
                self.password(scene, (y + 156, right), name);
                let key = |key| I::from(Id::Key(key));
                self.typing
                    .view(scene, size, "Join", key);
            },
            Page::List if on => {
                let floor = size.1 - FOOT - 16;
                self.list(scene, (y + 116 + EDGE, right, floor), now);
            },
            Page::List => {},
        }
    }
}

/* Utilities for Wifi: what it knows */

impl Page {
    /// The name of the network whose page it is.
    fn name(&self) -> Option<&str> {
        match self {
            Page::Known(name, _) | Page::Password(name) => Some(name),
            Page::List => None,
        }
    }
}

impl Wifi {
    fn networks(&self) -> &[Network] {
        self.air
            .as_ref()
            .map_or(&[], |air| &air.networks)
    }

    /// Whether the networks in reach have been looked for.
    fn looked(&self) -> bool {
        self.air
            .as_ref()
            .is_some_and(|air| air.looked)
    }

    /// Takes `air` as it is ranked.
    fn take(&mut self, air: Air) {
        let known = air.networks.iter();
        self.head = known
            .take_while(|network| network.known)
            .count();
        self.air = Some(air);
    }

    /// Takes what came of the join under way: its page closes once the
    /// password has worked, and not before.
    fn settle(&mut self, outcome: Result<(), Refusal>) {
        let Some(bid) = self.joining.take() else {
            return;
        };
        let asked = matches!(
            &self.page,
            Page::Password(name) if *name == bid.name
        );
        self.fault = outcome
            .err()
            .map(|refusal| (bid.name, refusal));
        if asked && self.fault.is_none() {
            self.close();
        }
    }

    /// Why the network `name` was the last not joined, if it was.
    fn failed(&self, name: &str) -> Option<Refusal> {
        self.fault
            .as_ref()
            .filter(|(failed, _)| failed == name)
            .map(|(_, refusal)| *refusal)
    }

    /// Whether the network `name` is being joined.
    fn joins(&self, name: &str) -> bool {
        self.joining
            .as_ref()
            .is_some_and(|bid| bid.name == name)
    }

    /// What Wi-Fi is doing: what was asked of it, or else what the service
    /// last said.
    fn now(&self, link: Link, seeks: bool) -> Now<'_> {
        let current = self
            .air
            .as_ref()
            .and_then(|air| Some((air.stand, air.current.as_deref()?)));
        let hopes = self
            .air
            .as_ref()
            .is_none_or(|air| {
                air.networks
                    .iter()
                    .any(|n| n.known)
            });
        match (link, &self.joining, current) {
            (Link::Airplane, ..) => Now::Off,
            (_, Some(bid), _) => Now::Joining(&bid.name),
            (_, _, Some((Stand::Joined, on))) => Now::Joined(Some(on)),
            (_, _, Some((Stand::Joining, to))) => Now::Joining(to),
            (Link::Online, ..) => Now::Joined(None),
            _ if !self.looked() || (seeks && hopes) => Now::Looking,
            _ => Now::Apart,
        }
    }

    /// What Wi-Fi is doing, in a line, and whether it is news: first what
    /// was not joined, unless its own page says it.
    fn state(&self, link: Link, seeks: bool) -> (String, bool) {
        let now = self.now(link, seeks);
        let fault = self
            .fault
            .as_ref()
            .filter(|_| self.page == Page::List && now != Now::Off);
        let failed = fault.map(|(name, refusal)| match refusal {
            Refusal::Account => format!("{name} asks for a user name."),
            Refusal::Password => format!("{name} refused its password."),
            Refusal::Silence => format!("{name} did not answer."),
        });
        let tried = fault.is_some_and(|(_, why)| *why != Refusal::Account);
        let says = match (now, failed) {
            (Now::Joined(Some(on)), Some(failed)) if tried => {
                format!("{failed} Back on {on}.")
            },
            (_, Some(failed)) => failed,
            (Now::Joining(name), _) => format!("Joining {name}\u{2026}"),
            (Now::Joined(Some(on)), _) => format!("Connected to {on}"),
            (Now::Joined(None), _) => "Connected".to_owned(),
            (Now::Looking, _) => "Looking\u{2026}".to_owned(),
            (Now::Off, _) => "Off, in airplane mode".to_owned(),
            (Now::Apart, _) if self.networks().is_empty() => {
                "Nothing in reach".to_owned()
            },
            (Now::Apart, _) => "Not connected. Choose one.".to_owned(),
        };
        let news = fault.is_some() || matches!(now, Now::Joining(_));
        (says, news)
    }
}

/// Takes `new` into `old` with every network in its place: one out of reach
/// has no signal, and one new comes last.
fn merge(old: &mut Air, mut new: Air) {
    old.networks
        .iter_mut()
        .for_each(|network| {
            let found = new
                .networks
                .iter()
                .position(|found| found.name == network.name);
            match found.map(|at| new.networks.remove(at)) {
                Some(found) => *network = found,
                None => network.strength = 0,
            }
        });
    old.networks
        .append(&mut new.networks);
    (old.current, old.stand) = (new.current, new.stand);
}

/* Utilities for Wifi: taps */

impl Wifi {
    /// Leaves a network's page, and what was typed on it. Returns the wish
    /// to forget it, if that was asked for.
    fn close(&mut self) -> Option<Wish> {
        self.typing.rest();
        self.typed.clear();
        match mem::take(&mut self.page) {
            Page::Known(name, true) => Some(Wish::Ask(Errand::Forget(name))),
            _ => None,
        }
    }

    /// A tap on `network` in the list: joins it, or shows its page.
    fn choose(&mut self, network: Network) -> Option<Wish> {
        let Network {
            name, known, lock, ..
        } = network;
        let on = self
            .air
            .as_ref()
            .is_some_and(|air| {
                air.stand == Stand::Joined
                    && air.current.as_ref() == Some(&name)
            });
        let refused = self.failed(&name) == Some(Refusal::Password);
        match (known, lock) {
            _ if self.joins(&name) => None,
            _ if on && self.joining.is_none() => {
                self.page = Page::Known(name, false);
                None
            },
            (true, _) if !refused => Some(self.join(name, None)),
            (false, Lock::Open) => Some(self.join(name, None)),
            (false, Lock::Account) => {
                self.fault = Some((name, Refusal::Account));
                None
            },
            _ => {
                self.fault = self
                    .fault
                    .take()
                    .filter(|_| refused);
                self.page = Page::Password(name);
                self.typing.open(false);
                None
            },
        }
    }

    /// A press on `key` of the keyboard, which stays up until the password
    /// has worked.
    fn key(&mut self, key: Key) -> Option<Wish> {
        let typed = self
            .typing
            .press(key, &mut self.typed);
        if typed != Typed::Done {
            return None;
        }
        self.typing.focus();
        let name = self.page.name()?.to_owned();
        let password = Some(self.typed.clone()).filter(|p| !p.is_empty())?;
        let again = self
            .joining
            .as_ref()
            .is_some_and(|bid| {
                bid.name == name && bid.password.as_ref() == Some(&password)
            });
        (!again).then(|| self.join(name, Some(password)))
    }

    fn join(&mut self, name: String, password: Option<String>) -> Wish {
        self.number += 1;
        self.fault = None;
        let bid = Bid {
            number: self.number,
            password,
            name,
        };
        self.joining = Some(bid.clone());
        Wish::Ask(Errand::Join(bid))
    }
}

/* Utilities for Wifi: view */

impl Wifi {
    /// The networks, from `y` down to `floor`, as many as fit, and the way
    /// to the rest.
    fn list<I>(
        &self,
        scene: &mut Scene<I>,
        (y, right, floor): (i32, i32, i32),
        now: Now,
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        if !self.looked() {
            let at = Area::sized(LEFT, y + 22, right - LEFT, 36);
            let says = "Looking for networks, about 8 seconds";
            let id = Id::Air.into();
            widget::text(scene, id, at, says, BODY, TEXT_SECONDARY);
            return;
        }
        let count = self.networks().len();
        let whole = y + PART + ROW * count as i32 <= floor;
        let room = floor - y - PART - if whole { 0 } else { 87 };
        let last = (self.skip + (room / ROW).max(1) as usize).min(count);
        let parts = self.skip < self.head && self.head < last;
        self.networks()
            .iter()
            .enumerate()
            .take(last)
            .skip(self.skip)
            .for_each(|(n, network)| {
                let past = if parts && n >= self.head { PART } else { 0 };
                let y = y + ROW * (n - self.skip) as i32 + past;
                self.row(scene, (y, right), (n, network), now);
            });
        if parts {
            let y = y + ROW * (self.head - self.skip) as i32 + EDGE;
            let area = Area::sized(LEFT, y, right - LEFT, 2);
            widget::divider(scene, Id::Air.into(), area);
        }
        if whole {
            return;
        }
        let (next, label) = match count - last {
            0 => (0, "First networks".to_owned()),
            1 => (last, "1 more network".to_owned()),
            left => (last, format!("{left} more networks")),
        };
        let more = I::from(Id::More(next));
        widget::button(scene, more, (LEFT, floor - 71), &label);
    }

    /// Network `n` of the list, at `y`: its name, what it wants or what
    /// came of it, and its signal; ringed if the tablet is on it, or is
    /// joining it.
    fn row<I>(
        &self,
        scene: &mut Scene<I>,
        (y, right): (i32, i32),
        (n, network): (usize, &Network),
        now: Now,
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let id = I::from(Id::Network(n));
        let name = network.name.as_str();
        let x = LEFT - REACH;
        let area = Area::sized(x, y, right + REACH - x, ROW);
        let on = now == Now::Joined(Some(name));
        let ring = match now {
            Now::Joining(to) if to == name => Some(Look::Dashes {
                width: STROKE_CHOSEN,
                color: LINE_STRONG,
                radius: RADIUS_M,
            }),
            _ if on => Some(Look::ring(LINE_STRONG, STROKE_CHOSEN, RADIUS_M)),
            _ => None,
        };
        if let Some(ring) = ring {
            let ringed = Area::sized(x, y + 4, right + REACH - x, ROW - 8);
            scene.push(id, ringed, ring);
        }
        let end = right - BARS - 24;
        let end = self.remark(scene, id, (y, end), network);
        let kind = if on { BODY_STRONG } else { BODY };
        let at = Area::sized(LEFT, y + 22, end - 24 - LEFT, 36);
        widget::text(scene, id, at, name, kind, TEXT_PRIMARY);
        let level = i32::from(
            network
                .strength
                .div_ceil(25)
                .min(4),
        );
        (0..4).for_each(|bar| {
            let tall = if bar < level { 6 * (bar + 1) } else { 2 };
            let x = right - BARS + 12 * bar;
            let at = Area::sized(x, y + 52 - tall, 6, tall);
            scene.push(id, at, Look::fill(FILL_LEVEL, 0.0));
        });
        scene.target(id, area);
    }

    /// What `network` wants, or what came of joining it, ending at `end`.
    /// Returns where it starts.
    fn remark<I>(
        &self,
        scene: &mut Scene<I>,
        id: I,
        (y, end): (i32, i32),
        network: &Network,
    ) -> i32
    where
        I: Copy + Eq + Hash,
    {
        let failed = self.failed(&network.name);
        let (words, kind, color) = match (failed, network.lock) {
            (Some(Refusal::Password), _) => {
                ("Password refused", SMALL_STRONG, TEXT_PRIMARY)
            },
            (Some(Refusal::Silence), _) => {
                ("No answer", SMALL_STRONG, TEXT_PRIMARY)
            },
            _ if network.known => return end,
            (_, Lock::Account) => ("User name", SMALL, TEXT_SECONDARY),
            (_, Lock::Open) => ("Open", SMALL, TEXT_SECONDARY),
            (_, Lock::Password) => {
                let look = Look::Icon {
                    color: ICON_DEFAULT,
                    icon: Icon::Lock,
                };
                let at = Area::sized(end - 28, y + 26, 28, 28);
                scene.push(id, at, look);
                return end - 28;
            },
        };
        let wide = widget::measure(words, kind);
        let at = Area::sized(end - wide, y + 24, wide, 31);
        let look = Look::label(words, kind, color, Align::End);
        scene.push(id, at, look);
        end - wide
    }

    /// The page of the network the tablet is on, from `y` down.
    fn known<I>(
        &self,
        scene: &mut Scene<I>,
        (y, right): (i32, i32),
        name: &str,
        gone: bool,
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let says = match gone {
            false => "The tablet joins it by itself.",
            true => "It is forgotten once you leave this page.",
        };
        let x = page(scene, (y, right), name, (y + 80, says));
        let (id, label) = match gone {
            false => (Id::Forget, "Forget"),
            true => (Id::Undo, "Undo"),
        };
        widget::button(scene, id.into(), (x, y + 148), label);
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
        let area = Area::sized(LEFT, y + 80, right - LEFT, 88);
        widget::boxed(scene, id, area, LINE_STRONG);
        let at = Area::sized(LEFT + 24, y + 100, right - LEFT - 48, 48);
        let words = (self.typed.as_str(), "Password");
        let caret = self.typing.up();
        widget::line(scene, id, at, words, PASSWORD, caret);
        scene.target(id, area);
        let says = match self.failed(name) {
            _ if self.joins(name) => "Joining\u{2026}",
            Some(Refusal::Password) if self.typed.is_empty() => {
                "The password it had did not work."
            },
            Some(Refusal::Password) if self.typed.chars().count() < 8 => {
                "That did not work. Most have 8 characters or more."
            },
            Some(Refusal::Password) => {
                "That password did not work. It is kept, to correct."
            },
            Some(_) => "It did not answer. It may be too far away.",
            None => "",
        };
        let x = page(scene, (y, right), name, (y + 192, says));
        let known = self
            .networks()
            .iter()
            .any(|network| network.known && network.name == name);
        if known {
            let forget = I::from(Id::Forget);
            widget::button(scene, forget, (x, y + 260), "Forget");
        }
    }
}

/// What every network's page has, from `y` down to `right`: its `name`,
/// what it `says` at its height, and under that the way back. Returns where
/// the next button goes.
fn page<I>(
    scene: &mut Scene<I>,
    (y, right): (i32, i32),
    name: &str,
    (at, says): (i32, &str),
) -> i32
where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = I::from(Id::Air);
    let title = Area::sized(LEFT, y, right - LEFT, 53);
    widget::text(scene, id, title, name, TITLE, TEXT_PRIMARY);
    let line = Area::sized(LEFT, at, right - LEFT, 36);
    widget::text(scene, id, line, says, BODY, TEXT_PRIMARY);
    let others = I::from(Id::Others);
    LEFT + widget::button(scene, others, (LEFT, at + 68), "Other networks") + 16
}

#[cfg(test)]
mod test {
    use super::*;

    const SIZE: (i32, i32) = (1620, 2160);

    fn network(name: &str, lock: Lock, known: bool) -> Network {
        Network {
            name: name.to_owned(),
            strength: 50,
            known,
            lock,
        }
    }

    fn air(on: &str, networks: Vec<Network>) -> Air {
        Air {
            current: Some(on.to_owned()),
            stand: Stand::Joined,
            looked: true,
            networks,
        }
    }

    /// What is in reach, and so many more, the tablet being on the first.
    fn near(more: usize) -> Air {
        let far = (0..more).map(|n| format!("Far {n}"));
        let networks = [
            network("Home", Lock::Password, true),
            network("Office", Lock::Password, true),
            network("Next door", Lock::Password, false),
            network("Cafe", Lock::Open, false),
            network("Campus", Lock::Account, false),
        ]
        .into_iter()
        .chain(far.map(|name| network(&name, Lock::Password, false)));
        air("Home", networks.collect())
    }

    fn found(more: usize) -> Wifi {
        let mut wifi = Wifi::default();
        wifi.heard(Some(near(more)), None, true);
        wifi
    }

    fn typed(wifi: &mut Wifi, word: &str) -> Option<Wish> {
        word.chars().for_each(|c| {
            assert_eq!(wifi.tap(Id::Key(Key::Char(c))), None);
        });
        wifi.tap(Id::Key(Key::Action))
    }

    fn scene(wifi: &Wifi, size: (i32, i32)) -> Scene<Id> {
        let mut scene = Scene::new();
        let right = size.0 - 80;
        wifi.view(
            &mut scene,
            (153, right),
            size,
            (Link::Online, false),
        );
        scene
    }

    fn shows(wifi: &Wifi, id: Id) -> bool {
        scene(wifi, SIZE)
            .find(id)
            .is_some()
    }

    fn state(wifi: &Wifi) -> String {
        wifi.state(Link::Online, false).0
    }

    /// The network joined, and with what, if that is what is asked for.
    fn joins(wish: Option<Wish>) -> Option<(String, Option<String>)> {
        match wish? {
            Wish::Ask(Errand::Join(bid)) => Some((bid.name, bid.password)),
            _ => None,
        }
    }

    #[test]
    fn a_network_known_or_open_is_joined_by_a_tap_and_another_asks_first() {
        let mut wifi = found(0);
        let join = |name: &str, word: Option<&str>| {
            Some((name.to_owned(), word.map(str::to_owned)))
        };
        assert_eq!(
            joins(wifi.tap(Id::Network(1))),
            join("Office", None)
        );
        assert!(state(&wifi).starts_with("Joining Office"));
        assert_eq!(wifi.tap(Id::Network(1)), None, "it is at it");
        assert_eq!(
            joins(wifi.tap(Id::Network(3))),
            join("Cafe", None)
        );
        assert_eq!(wifi.tap(Id::Network(2)), None);
        assert!(shows(&wifi, Id::Password) && !shows(&wifi, Id::Network(0)));
        assert_eq!(
            wifi.tap(Id::Key(Key::Action)),
            None,
            "nothing typed"
        );
        let asked = typed(&mut wifi, "opensesame");
        assert_eq!(
            joins(asked),
            join("Next door", Some("opensesame"))
        );
        let again = wifi.tap(Id::Key(Key::Action));
        assert_eq!(
            again, None,
            "one tap too many starts nothing over"
        );
        assert!(shows(&wifi, Id::Password), "until it has worked");
        wifi.heard(None, Some((3, Ok(()))), true);
        assert!(
            shows(&wifi, Id::Network(0)),
            "back at the networks"
        );
        assert!(
            wifi.typed.is_empty(),
            "no password is left behind"
        );
    }

    #[test]
    fn the_last_tap_wins_whatever_is_heard_of_those_before() {
        let mut wifi = found(0);
        wifi.tap(Id::Network(1));
        wifi.tap(Id::Network(3));
        wifi.heard(None, Some((1, Err(Refusal::Silence))), true);
        assert!(
            state(&wifi).starts_with("Joining Cafe"),
            "not Office's"
        );
        wifi.heard(Some(near(0)), None, true);
        assert!(
            state(&wifi).starts_with("Joining Cafe"),
            "a look is none"
        );
        wifi.heard(None, Some((2, Err(Refusal::Silence))), true);
        assert_eq!(state(&wifi), "Cafe did not answer. Back on Home.");
        wifi.tap(Id::Network(1));
        assert!(state(&wifi).starts_with("Joining Office"));
    }

    #[test]
    fn a_password_that_did_not_work_stays_to_be_corrected() {
        let mut wifi = found(0);
        wifi.tap(Id::Network(2));
        typed(&mut wifi, "opensesane");
        wifi.heard(None, Some((1, Err(Refusal::Password))), true);
        assert!(shows(&wifi, Id::Password));
        assert_eq!(
            state(&wifi),
            "Connected to Home",
            "its page says it"
        );
        wifi.tap(Id::Key(Key::Back));
        wifi.tap(Id::Key(Key::Back));
        let asked = typed(&mut wifi, "me");
        let word = joins(asked).and_then(|(_, word)| word);
        assert_eq!(word.as_deref(), Some("opensesame"));
        wifi.tap(Id::Others);
        assert!(shows(&wifi, Id::Network(2)) && wifi.typed.is_empty());
    }

    #[test]
    fn a_known_network_that_refuses_its_password_asks_at_the_next_tap() {
        let mut wifi = found(0);
        wifi.tap(Id::Network(1));
        wifi.heard(None, Some((1, Err(Refusal::Password))), true);
        assert!(
            !shows(&wifi, Id::Password),
            "nothing opens by itself"
        );
        assert!(state(&wifi).starts_with("Office refused"));
        assert_eq!(wifi.tap(Id::Network(1)), None);
        assert!(shows(&wifi, Id::Password) && shows(&wifi, Id::Forget));
    }

    #[test]
    fn no_network_changes_places_while_the_pane_shows() {
        let mut wifi = found(0);
        let networks = vec![
            network("Office", Lock::Password, true),
            network("New", Lock::Open, false),
            network("Cafe", Lock::Open, false),
        ];
        let names = |wifi: &Wifi| -> Vec<String> {
            let networks = wifi.networks().iter();
            networks
                .map(|n| n.name.clone())
                .collect()
        };
        let before = names(&wifi);
        wifi.heard(Some(air("Office", networks)), None, true);
        assert_eq!(names(&wifi)[..5], before[..], "each where it was");
        assert_eq!(
            names(&wifi)[5],
            "New",
            "and what is new comes last"
        );
        assert_eq!(wifi.networks()[0].strength, 0, "out of reach");
        wifi.leave();
        assert_eq!(
            names(&wifi),
            ["Office", "Cafe", "New"],
            "ranked anew"
        );
    }

    #[test]
    fn which_network_it_is_on_is_told_before_what_is_in_reach() {
        let glance = |on: &str| Air {
            looked: false,
            ..air(on, Vec::new())
        };
        let mut wifi = Wifi::default();
        wifi.heard(Some(glance("Home")), None, true);
        assert_eq!(state(&wifi), "Connected to Home");
        assert!(!shows(&wifi, Id::Network(0)));
        wifi.heard(Some(near(0)), None, true);
        wifi.heard(Some(glance("Office")), None, true);
        assert_eq!(state(&wifi), "Connected to Office");
        assert_eq!(wifi.networks().len(), 5, "what was found is kept");
    }

    #[test]
    fn a_network_is_forgotten_once_its_page_is_left_unless_undone() {
        let mut wifi = found(0);
        assert_eq!(wifi.tap(Id::Network(0)), None, "it is on it");
        assert_eq!(wifi.tap(Id::Forget), None);
        assert!(shows(&wifi, Id::Undo));
        wifi.tap(Id::Undo);
        assert_eq!(wifi.tap(Id::Others), None, "it was undone");
        wifi.tap(Id::Network(0));
        wifi.tap(Id::Forget);
        let forget = Wish::Ask(Errand::Forget("Home".into()));
        assert_eq!(wifi.leave(), Some(forget));
        assert_eq!(wifi.leave(), None, "once");
    }

    #[test]
    fn one_that_wants_a_user_name_says_so() {
        let mut wifi = found(0);
        assert_eq!(wifi.tap(Id::Network(4)), None);
        assert_eq!(state(&wifi), "Campus asks for a user name.");
        assert!(shows(&wifi, Id::Network(4)), "and nothing opens");
    }

    #[test]
    fn networks_past_those_that_fit_come_in_turn() {
        let fits = found(14);
        assert!(
            shows(&fits, Id::Network(18)),
            "a whole screen of them"
        );
        let mut wifi = found(30);
        let more = scene(&wifi, SIZE)
            .nodes()
            .iter()
            .find_map(|node| match node.id {
                Id::More(next) => Some(next),
                _ => None,
            })
            .expect("there are more");
        assert!(shows(&wifi, Id::Network(more - 1)));
        assert!(!shows(&wifi, Id::Network(more)));
        wifi.tap(Id::More(more));
        assert!(shows(&wifi, Id::Network(34)));
        assert!(!shows(&wifi, Id::Network(0)));
        assert!(shows(&wifi, Id::More(0)), "and round again");
    }

    #[test]
    fn nothing_lies_over_anything_else_on_either_screen() {
        [SIZE, (2160, 1620)]
            .into_iter()
            .for_each(|size| {
                let scene = scene(&found(30), size);
                let floor = size.1 - FOOT;
                let ends = scene
                    .nodes()
                    .iter()
                    .filter_map(|node| {
                        node.area
                            .bounds()
                            .map(|(_, _, _, y)| y)
                    });
                assert!(ends.max() < Some(floor), "above the foot");
            });
    }

    #[test]
    fn what_wifi_is_doing_is_told_at_every_moment() {
        let mut wifi = Wifi::default();
        let told = |wifi: &Wifi, link, seeks| {
            let (name, says) = wifi.told(link, seeks);
            (
                wifi.state(link, seeks).0,
                format!("{name}: {says}"),
            )
        };
        let (state, tile) = told(&wifi, Link::Airplane, false);
        assert_eq!(state, "Off, in airplane mode");
        assert_eq!(tile, "Wi-Fi: Off");
        let (state, tile) = told(&wifi, Link::Offline, true);
        assert_eq!(state, "Looking\u{2026}");
        assert_eq!(tile, "Wi-Fi: Looking\u{2026}");
        assert!(wifi.unsettled());
        let joining = Air {
            stand: Stand::Joining,
            ..air("Home", Vec::new())
        };
        wifi.heard(Some(joining), None, false);
        let (state, tile) = told(&wifi, Link::Offline, true);
        assert_eq!(state, "Joining Home\u{2026}");
        assert_eq!(tile, "Home: Joining\u{2026}");
        assert!(wifi.unsettled());
        let none = Air {
            looked: true,
            ..Air::default()
        };
        wifi.heard(Some(none), None, false);
        let (state, tile) = told(&wifi, Link::Offline, false);
        assert_eq!(state, "Nothing in reach");
        assert_eq!(tile, "Wi-Fi: Not connected");
        wifi.heard(Some(near(0)), None, false);
        let (state, tile) = told(&wifi, Link::Online, false);
        assert_eq!(state, "Connected to Home");
        assert_eq!(tile, "Home: Connected");
        assert!(!wifi.unsettled());
        assert_eq!(
            wifi.tap(Id::Radio(false)),
            Some(Wish::Radio(false))
        );
        assert!(!shows(&wifi, Id::Network(0)));
    }
}
