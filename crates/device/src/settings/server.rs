//! # Server Module
//!
//! The lower part of the Library pane: the library chosen above. First what it
//! is called, typed over in place, and at the other end what syncs it now, or
//! opens it, if Stepanova is not inside it: it is then as it was left. Under
//! that what it is kept on, side by side: the tablet with how many of its
//! documents are there, the server with when it was last synced, and the
//! server's vault with when that last had it all; a line between two is broken
//! while the one does not reach the other. What is said of the server alone is
//! in a box that points at it: its address, typed over too, for a server that
//! moved, which the certificate still tells from any other, and at the other
//! end Unpair, which acts at once; why it is not in reach or not all is sent,
//! if it says so; and, smaller, the fingerprint of the certificate the device
//! pinned, and its version. While the library is on no server, the three steps
//! of pairing with one take the place of all these, and just unpaired it can be
//! undone while the pane shows.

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
use stepanova_ui::token::CAPTION;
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
use crate::store::docs::Form;
use crate::store::libraries::Library;
use crate::store::libraries::Stood;

/* CONSTANTS */

/// How far down what the library is kept on is drawn, and how far down from
/// there what it is called, and what is said of it.
const DRAWN: i32 = 106;
const NAMED: i32 = 166;
const TOLD: i32 = 206;
/// How far down from there the box of the server starts, and the steps that
/// pair.
const BOXED: i32 = 250;
const PAIRED: i32 = 276;
/// How far in from the edge of that box what is in it is.
const INSET: i32 = 28;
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
    /// Opens the library.
    Open,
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
    /// Step into the library.
    Open,
}

/* API STRUCTURES */

/// What the pane shows: what the library is called, as it is typed, if it is,
/// the steps that pair, the bond with the server paired
/// with, if any, or the one Unpair put down, whether the server is in reach, or
/// why not, whether a sync asked for is under way, how much waits to be sent,
/// the last sync, if there was one, and what it left behind, if anything, and
/// how many documents there are, and have their content on the server alone;
/// and, if Stepanova is not inside the library, which build wrote it.
pub(crate) struct Server {
    pub(crate) steps: Steps,
    title: Option<Title>,
    synced: Option<Last>,
    pub(crate) docs: usize,
    pub(crate) away: usize,
    paired: Option<Bond>,
    undo: Option<Bond>,
    waiting: Option<usize>,
    shut: Option<Form>,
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
    /// When it was.
    pub(crate) at: Stamp,
}

/// What the pane goes by besides: what the library is called, how the time is
/// told, and whether it is being opened once what waits is sent.
#[derive(Clone, Copy)]
pub(crate) struct Shown<'a> {
    pub(crate) name: &'a str,
    pub(crate) clock: Clock,
    pub(crate) opens: bool,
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
            shut: None,
            reach: Reach::Down,
            undo: None,
            docs: 0,
            away: 0,
            paired,
        }
    }

    /// The pane for `library`, which Stepanova is not inside, as it was left.
    pub(crate) fn shut(library: &Library) -> Self {
        let Library {
            waits,
            form,
            ref stood,
            ..
        } = *library;
        let synced = stood.synced.map(|at| Last {
            version: stood.version.clone(),
            vaulted: stood.vaulted,
            print: None,
            at,
        });
        Self {
            waiting: Some(waits),
            shut: Some(form),
            reach: Reach::Up,
            docs: stood.docs,
            away: stood.away,
            synced,
            ..Self::new(library.bond.clone())
        }
    }

    /// How the library stands, as it is left.
    pub(crate) fn stood(&self) -> Stood {
        let last = self
            .synced
            .as_ref()
            .filter(|_| self.paired.is_some());
        Stood {
            version: last.map_or(String::new(), |last| last.version.clone()),
            vaulted: last.and_then(|last| last.vaulted),
            synced: last.map(|last| last.at),
            docs: self.docs,
            away: self.away,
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

    /// The same, with when the device last synced with it, as `clock` has it,
    /// and how much waits to be sent: of a library Stepanova is not inside, no
    /// more than there is to say of it.
    fn stands(&self, clock: Clock) -> String {
        let told = match (self.told(), &self.synced) {
            ("Connected", Some(last)) => match ago(last.at) {
                day if day == "today" => {
                    format!("Synced {}", hour(last.at, clock))
                },
                day => format!("Synced {day}"),
            },
            ("Connected", None) if self.shut.is_some() => String::new(),
            (told, _) => told.to_owned(),
        };
        match self.waiting {
            Some(n @ 1..) if self.shut.is_some() => format!("{n} waiting"),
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
            Id::Open => Some(Pairing::Open),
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

    /// Adds what there is to say of the library, and to do, from `y` down to
    /// `right` on a `size` screen, given what is `shown` besides.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        size: (i32, i32),
        shown: Shown,
    ) {
        let clock = shown.clock;
        self.titled(scene, (y, right), shown);
        let drawn = y + DRAWN;
        if let Some(bond) = &self.paired {
            self.kept(scene, (drawn, right), clock);
            self.boxed(scene, (drawn + BOXED, right), bond);
            return;
        }
        let room = drawn + PAIRED + STEPS <= size.1 - HEIGHT;
        if room || self.fixed() {
            self.kept(scene, (drawn, right), clock);
        }
        if self.fixed() {
            return;
        }
        let y = if room { drawn + PAIRED } else { drawn - 16 };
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

    /// Whether another build wrote the library, so that nothing of it can be
    /// changed before it is opened.
    fn fixed(&self) -> bool {
        self.shut
            .is_some_and(|form| form != Form::Ours)
    }

    /// What can be done with the library as a whole, from the right: opening
    /// it, if Stepanova is not inside it, or syncing it, and taking back that
    /// it was unpaired.
    fn does(&self, opens: bool) -> Vec<(Id, Icon, &'static str)> {
        let open = |says| Some((Id::Open, Icon::Forward, says));
        let first = match self.shut {
            Some(Form::Other) => None,
            Some(_) if opens => open("Open now"),
            Some(Form::Older) => open("Update and open"),
            Some(Form::Ours) => open("Open"),
            None if self.paired.is_none() => None,
            None => Some((Id::Sync, Icon::Sync, "Sync now")),
        };
        let undo = self
            .undo
            .as_ref()
            .map(|_| (Id::Undo, Icon::Undo, "Undo"));
        first
            .into_iter()
            .chain(undo)
            .collect()
    }

    /// What the library is called at `y`, up to `right`: a field while it is
    /// typed, and otherwise what can be done at the other end.
    fn titled(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        shown: Shown,
    ) {
        if let Some(title) = &self.title {
            let words = (title.typed.as_str(), "Home");
            typing(scene, (LEFT, y, right), words);
            return;
        }
        let end = self
            .does(shown.opens)
            .into_iter()
            .fold(right, |end, (id, icon, says)| {
                let wide = MARK + BESIDE + widget::measure(says, BODY);
                does(scene, (id, icon), (end - wide, y + 3), says);
                end - wide - 56
            });
        let id = if self.fixed() { Id::Pane } else { Id::Name };
        named(scene, (id, HEADING), (LEFT, y, end), shown.name);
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
        self.captions(scene, (y, right), (vault, clock));
    }

    /// How many documents there are, and how many of them are on the tablet, if
    /// not all.
    fn here(&self) -> String {
        let here = self.docs - self.away.min(self.docs);
        match (self.docs, self.away) {
            (1, 0) => "1 document".to_owned(),
            (docs, 0) => format!("{docs} documents"),
            (docs, _) => format!("{here} of {docs} documents"),
        }
    }

    /// What is under each drawing of `kept`, which starts at `y`: what it is
    /// and how it stands, with whether there is a `vault`.
    fn captions(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        (vault, clock): (bool, Clock),
    ) {
        let paired = self.paired.is_some();
        let last = self.synced.as_ref();
        let vaulted = last.and_then(|last| last.vaulted);
        let stands = match paired {
            true => self.stands(clock),
            false => String::new(),
        };
        let had = vaulted
            .map(|at| format!("{} {}", hour(at, clock), ago(at)))
            .unwrap_or_default();
        let told = [
            ("This tablet", self.here()),
            (
                if paired { "Server" } else { "No server" },
                stands,
            ),
            (if vault { "Backup" } else { "No backup" }, had),
        ];
        let wide = (right - LEFT) / 3;
        (LEFT..)
            .step_by(wide as usize)
            .zip(&told)
            .for_each(|(x, (name, says))| {
                let look = |says: &str, kind, tone| {
                    Look::label(says, kind, tone, Align::Center)
                };
                let at = Area::sized(x, y + NAMED, wide, 36);
                let name = look(name, BODY_STRONG, TEXT_PRIMARY);
                scene.push(Id::Pane, at, name);
                let at = Area::sized(x, y + TOLD, wide, 32);
                let says = look(says, SMALL, TEXT_SECONDARY);
                scene.push(Id::Pane, at, says);
            });
    }

    /// What there is to say of the server `bond` names, and to do, in a box
    /// from `y` down to `right` that points at it.
    fn boxed(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        bond: &Bond,
    ) {
        let (left, end) = (LEFT + INSET, right - INSET);
        let why = self.why().unwrap_or_default();
        let why = widget::wrap(why, SMALL, end - left, 2);
        let tall = 170 + 38 * why.len() as i32;
        let area = Area::sized(LEFT, y, right - LEFT, tall);
        let middle = (LEFT + right) / 2;
        let y = chain::balloon(scene, Id::Pane, area, middle) + INSET;
        self.addressed(scene, (left, y, end), bond);
        let y = why.iter().fold(y + 62, |y, line| {
            let at = Area::sized(left, y, end - left, 32);
            widget::text(scene, Id::Pane, at, line, SMALL, TEXT_PRIMARY);
            y + 38
        });
        let at = Area::sized(left, y, end - left, 28);
        let facts = self.facts(bond);
        widget::text(
            scene,
            Id::Pane,
            at,
            &facts,
            CAPTION,
            TEXT_SECONDARY,
        );
    }

    /// The fingerprint of the certificate of the server `bond` names, and its
    /// version, as far as they are known.
    fn facts(&self, bond: &Bond) -> String {
        let last = self.synced.as_ref();
        let print = bond
            .pin
            .map(|pin| pin.fingerprint())
            .or(last.and_then(|last| last.print.clone()))
            .map(|print| format!("Fingerprint {print}"));
        let version = last
            .map(|last| &last.version)
            .filter(|version| !version.is_empty())
            .map(|version| format!("Version {version}"));
        let facts: Vec<String> = print
            .into_iter()
            .chain(version)
            .collect();
        facts.join(" \u{b7} ")
    }

    /// Where the server `bond` names is, from (`x`, `y`), to be typed over if
    /// its certificate tells it from any other, which takes all the room up to
    /// `right` while it is; and otherwise Unpair at the other end.
    fn addressed(
        &self,
        scene: &mut Scene<Id>,
        (x, y, right): (i32, i32, i32),
        bond: &Bond,
    ) {
        if self.steps.addressing() {
            scene.nest(|scene| {
                self.steps
                    .field(scene, (y - 17, right), x);
            });
            return;
        }
        let shown = bond.address.shown();
        if self.fixed() {
            named(scene, (Id::Pane, BODY), (x, y, right), &shown);
            return;
        }
        let wide = MARK + BESIDE + widget::measure("Unpair", BODY);
        let start = right - wide;
        does(
            scene,
            (Id::Unpair, Icon::Unlink),
            (start, y),
            "Unpair",
        );
        let id = match bond.pin {
            Some(_) => Id::Moved,
            None => Id::Pane,
        };
        named(scene, (id, BODY), (x, y, start - 40), &shown);
    }
}

/// Adds `name`, in `kind`, from (`x`, `y`) up to `right`, with a pencil after
/// it: a tap types over it, as widget `id`, unless that only informs.
fn named(
    scene: &mut Scene<Id>,
    (id, kind): (Id, Type),
    (x, y, right): (i32, i32, i32),
    name: &str,
) {
    let room = right - x - BESIDE - MARK;
    let wide = widget::measure(name, kind).min(room);
    let tall = (kind.size * 1.2) as i32;
    let words = Area::sized(x, y, wide, tall);
    widget::text(scene, id, words, name, kind, TEXT_PRIMARY);
    if id == Id::Pane {
        return;
    }
    let top = y + (tall - MARK) / 2;
    let at = Area::sized(x + wide + BESIDE, top, MARK, MARK);
    scene.push(id, at, icon(Icon::Pen));
    let end = x + wide + BESIDE + MARK;
    scene.target(
        id,
        Area::new(x - 16, y - 24, end + 16, y + tall + 24),
    );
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

/// `icon` as it shows beside words.
fn icon(icon: Icon) -> Look {
    let color = ICON_DEFAULT;
    Look::Icon { icon, color }
}

#[cfg(test)]
mod test {
    use super::*;

    use std::time::Duration;

    use stepanova_core::hash::DeviceID;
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

    /// A sync `at` then with a server whose vault had it all when `vaulted`
    /// says.
    fn last(at: Stamp, vaulted: Option<Stamp>) -> Last {
        Last {
            print: Some("ab12 cd34 ef56 0789".to_owned()),
            vaulted,
            version: "0.1.0".to_owned(),
            at,
        }
    }

    /// The pane as it shows.
    fn shown(server: &Server) -> Scene<Id> {
        let mut scene = Scene::new();
        let of = Shown {
            clock: Clock::Full,
            name: "Home",
            opens: false,
        };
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
        server.synced(last(at, Some(at)));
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
            server
                .facts(server.paired.as_ref().unwrap())
                .contains(&pin.fingerprint()),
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
        server.synced(last(clock::stamp(), None));
        assert!(told(&server, "No backup"), "it has no vault");
        assert_eq!(server.told(), "Connected", "done");
        assert_eq!(usb().shown(), "10.11.99.2");
    }

    #[test]
    fn what_is_said_of_the_server_alone_is_in_a_box_under_it() {
        let mut server = Server::new(None);
        server.paired(bond(usb(), Some("token"), Some(Pin::of(b"it"))));
        let scene = shown(&server);
        let [moved, unpair] =
            [Id::Moved, Id::Unpair].map(|id| scene.find(id).unwrap());
        assert!(
            moved.y > 153 + DRAWN + BOXED,
            "under the drawings"
        );
        assert!(moved.x < unpair.x, "one at each end");
        let apart = (moved.y - unpair.y).abs();
        assert!(apart < 4, "on a line of their own");
    }

    #[test]
    fn a_library_shut_opens_and_changes_unless_another_build_wrote_it() {
        let shut = |form| {
            Server::shut(&Library {
                bond: Some(bond(usb(), Some("token"), Some(Pin::of(b"it")))),
                id: DeviceID::new([1; 16]),
                stood: Stood::default(),
                given: String::new(),
                name: "Lab".into(),
                inside: false,
                first: false,
                blank: false,
                waits: 2,
                form,
            })
        };
        let ours = shut(Form::Ours);
        assert!(told(&ours, "Open") && told(&ours, "2 waiting"));
        assert!(!told(&ours, "Sync now"));
        let changes = [Id::Name, Id::Moved, Id::Unpair];
        let has = |server: &Server, id| shown(server).find(id).is_some();
        assert!(
            changes
                .iter()
                .all(|id| has(&ours, *id))
        );
        let older = shut(Form::Older);
        assert!(told(&older, "Update and open"));
        assert!(
            !changes
                .iter()
                .any(|id| has(&older, *id))
        );
        assert!(
            !has(&shut(Form::Other), Id::Open),
            "it stays shut"
        );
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
