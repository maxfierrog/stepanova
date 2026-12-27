//! # Server Module
//!
//! The lower part of the Library pane: the library chosen above. First what it
//! is called, typed over in place, and at the other end what removes it from
//! the tablet, if it can go. Under that what it is kept on, side by side: the
//! tablet with how many of its documents are there, and how much is yet to be
//! sent, the server with when it was last synced, and the server's vault with
//! when that last had it all. The way between two is whole while what is kept
//! gets across, broken while it does not, and in dashes until that is known.
//! What is said of the server alone, or done with it, is on the panel it stands
//! on: the field of its address, for a server that moved, which the certificate
//! still tells from any other, and Unpair, which acts at once; why it is not in
//! reach or not all is sent, if it says so; the fingerprint of the certificate
//! the device pinned, and its version; and what syncs it now, if Stepanova is
//! inside the library. While the library is on no server, the three steps of
//! pairing with one are there instead. What was done to the server is undone
//! where it was done.

use derive_more::From;
use stepanova_core::profile::Clock;
use stepanova_core::spaces::LONG;
use stepanova_core::version::Stamp;
use stepanova_core::wire::Address;
use stepanova_ui::chain;
use stepanova_ui::chain::Way;
use stepanova_ui::geom::Area;
use stepanova_ui::keyboard::HEIGHT;
use stepanova_ui::keyboard::Key;
use stepanova_ui::keyboard::Typed;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::TEXT_DISABLED;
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
use crate::settings::pairing::usb;
use crate::settings::panes::LEFT;
use crate::store::backup::Bond;
use crate::store::docs::Form;
use crate::store::libraries::Library;
use crate::store::libraries::Stood;

/* CONSTANTS */

/// How tall what a field is of takes over it.
const HEAD: i32 = 36;
/// How far what is around a part of the pane is from it, and what is beside it.
const REACH: i32 = 32;
const BESIDE: i32 = 16;
const NEXT: i32 = 24;
/// How far down what the library is kept on is drawn, and how far down from
/// there what it is called, and what is said of it.
const DRAWN: i32 = HEAD + widget::BUTTON + REACH + chain::OVER;
const NAMED: i32 = 166;
const TOLD: i32 = 206;
/// How far down from there the panel of the server starts.
const PANEL: i32 = 264;
/// How wide each of them has it at most.
const WIDEST: i32 = 400;
/// How wide a button is.
const WIDE: i32 = 200;
/// How tall a line of why the server is not in reach is, with what parts it
/// from the next.
const LINE: i32 = 38;
/// How long the vault may be without what was synced, in milliseconds: a day.
const DAY: i64 = 24 * 60 * 60 * 1000;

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
    /// Leaves that address as it was.
    Cancel,
    /// Has the library synced.
    Sync,
    /// Removes the library from the tablet.
    Remove,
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
    /// Take the library off the tablet.
    Remove,
}

/* API STRUCTURES */

/// What the pane shows: what the library is called, as it is typed, if it is,
/// the steps that pair, the bond with the server paired
/// with, if any, or as it was before it was put down or changed, with the last
/// sync there was then, whether the
/// server is in reach, or why not, whether a sync asked for is under way, or
/// came to nothing, how much waits to be sent, the last sync, if there was one,
/// and what it left behind, if anything, and how many documents there are, and
/// have their content on the server alone; and, if Stepanova is not inside the
/// library, which build wrote it.
pub(crate) struct Server {
    pub(crate) steps: Steps,
    title: Option<Title>,
    synced: Option<Last>,
    pub(crate) docs: usize,
    pub(crate) away: usize,
    paired: Option<Bond>,
    undo: Option<(Bond, Option<Last>)>,
    waiting: Option<usize>,
    shut: Option<Form>,
    stuck: Option<String>,
    syncing: bool,
    tried: bool,
    reach: Reach,
}

/// The last sync with the server.
#[derive(Clone)]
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
/// told, and whether it can be removed from the tablet.
#[derive(Clone, Copy)]
pub(crate) struct Shown<'a> {
    pub(crate) name: &'a str,
    pub(crate) clock: Clock,
    pub(crate) goes: bool,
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
        Self {
            steps: Steps::new(Door::This, near(set)),
            syncing: false,
            tried: false,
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
        let mut server = Self::new(library.bond.clone());
        server.steps.usual = library.first;
        Self {
            waiting: Some(library.waits),
            shut: Some(library.form),
            reach: Reach::Up,
            ..server
        }
        .since(&library.stood)
    }

    /// The same, the library having `stood` so as it was left.
    pub(crate) fn since(self, stood: &Stood) -> Self {
        let synced = stood.synced.map(|at| Last {
            version: stood.version.clone(),
            vaulted: stood.vaulted,
            print: None,
            at,
        });
        Self {
            docs: stood.docs,
            away: stood.away,
            synced,
            ..self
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

    /// Takes the server as in reach, or not, which is what an attempt to sync
    /// came to if one was under way.
    pub(crate) fn link(&mut self, reach: Reach) {
        let up = reach == Reach::Up;
        self.tried = !up && (self.tried || self.syncing);
        self.syncing &= up;
        self.reach = reach;
    }

    /// Takes that the device begins to sync with the server, or to try to.
    pub(crate) fn sync(&mut self) {
        self.syncing = self.paired.is_some();
    }

    /// Takes that the device is done syncing for now, though not with all.
    pub(crate) fn rested(&mut self) {
        self.syncing = false;
    }

    /// How the device stands with the server, in a word or two.
    pub(crate) fn told(&self) -> &'static str {
        match (&self.reach, &self.stuck) {
            _ if self.paired.is_none() => "No server",
            (Reach::Up, _) if self.syncing => "Syncing…",
            _ if self.syncing => "Trying…",
            (Reach::Unheard(_), _) => "Not usable",
            (Reach::Refused(_), _) => "Refused",
            (Reach::Gated, _) => "Wi-Fi needs sign-in",
            (Reach::Down, _) if self.tried => "No answer",
            (Reach::Down, _) => "Offline",
            (Reach::Up, Some(_)) => "Not all sent",
            (Reach::Up, None) if self.shut.is_some() => "Not synced yet",
            (Reach::Up, None) => "Connected",
        }
    }

    /// The same, with when the device last synced with it, as `clock` has it,
    /// once that is what there is to say, or no more is known since.
    pub(crate) fn stands(&self, clock: Clock) -> String {
        let told = self.told();
        let Some(last) = &self.synced else {
            return told.to_owned();
        };
        let when = when(last.at, clock);
        match told {
            "Connected" | "Not synced yet" => format!("Synced {when}"),
            "Offline" | "No answer" => format!("{told}, synced {when}"),
            _ => told.to_owned(),
        }
    }

    /// How a library Stepanova is not inside stands, in as few words: what its
    /// server has yet to take, if any of it.
    pub(crate) fn brief(&self, clock: Clock) -> String {
        match self.waiting {
            Some(n @ 1..) if self.paired.is_some() => format!("{n} to send"),
            _ => self.stands(clock),
        }
    }

    /// What of the library is lost with it, or kept elsewhere, once it is
    /// removed from the tablet.
    pub(crate) fn left(&self) -> String {
        match (&self.paired, self.waiting) {
            (None, _) if self.docs == 0 => "Removed, was empty".to_owned(),
            (None, _) => "Removed, only copy".to_owned(),
            (_, Some(n @ 1..)) => format!("Removed, {n} unsent"),
            _ if self.synced.is_none() => "Removed, not synced".to_owned(),
            _ => "Removed, on server".to_owned(),
        }
    }

    /// Takes that the device synced with the server, as `last` says: it is
    /// where it was said to be, which there is no more undoing.
    pub(crate) fn synced(&mut self, last: Last) {
        self.synced = Some(last);
        (self.syncing, self.tried) = (false, false);
        (self.stuck, self.undo) = (None, None);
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

    /// Leaves the pane: the keyboard goes down, and nothing done to the server
    /// can be undone any longer.
    pub(crate) fn leave(&mut self) {
        self.undo = None;
        self.rest();
    }

    /// Takes the address being typed over the server's as the one meant, if it
    /// is one, as something else is tapped: what that asks of the app.
    pub(crate) fn settled(&mut self) -> Option<Pairing> {
        let address = self.steps.retyped()?;
        self.steps.rest();
        self.moved(address)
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
                let bond = self.paired.take()?;
                let usual = self.steps.usual;
                let addresses = near(Some(bond.address.clone()));
                self.steps = Steps::new(Door::This, addresses);
                self.steps.usual = usual;
                self.undo = Some((bond, self.synced.clone()));
                Some(Pairing::Unpair)
            },
            Id::Undo => {
                let (bond, last) = self.undo.take()?;
                if self.paired.is_some() {
                    self.afresh();
                }
                self.synced = last;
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
            Id::Remove => Some(Pairing::Remove),
            Id::Cancel => {
                self.steps.rest();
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

    /// Adds what there is to say of the library, and to do, from `y` down to
    /// `right` on a `size` screen, given what is `shown` besides. The steps
    /// that pair are on the panel of the server there is not, unless the keyboard
    /// would be over them there.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        size: (i32, i32),
        shown: Shown,
    ) {
        self.titled(scene, (y, right), shown);
        let drawn = y + DRAWN;
        let foot = drawn + PANEL + REACH;
        let pairs = self.paired.is_none() && !self.fixed();
        let steps = pairs.then(|| self.steps.tall(right - LEFT));
        let typed = if self.steps.typing() { HEIGHT } else { 0 };
        let clear = size.1 - typed;
        if steps.is_some_and(|tall| foot + tall + REACH > clear) {
            return self.stepped(scene, (drawn - chain::OVER, right));
        }
        let why = self.why().unwrap_or_default();
        let why = widget::wrap(why, SMALL, right - LEFT, 2);
        let tall = match &self.paired {
            Some(_) => self.bounds(&why),
            None => steps.unwrap_or_default(),
        };
        if tall > 0 {
            let (left, right) = (LEFT - REACH, right + REACH);
            let area =
                Area::new(left, foot - REACH, right, foot + tall + REACH);
            let top = ((left + right) / 2, drawn);
            chain::panel(scene, Id::Pane, top, area);
        }
        self.kept(scene, (drawn, right), shown.clock);
        match &self.paired {
            Some(bond) => self.bound(scene, (foot, right), bond, &why),
            None if pairs => self.stepped(scene, (foot, right)),
            None => {},
        }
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
        let was = self
            .paired
            .take_if(|bond| bond.address != address)?;
        let bond = Bond {
            address,
            ..was.clone()
        };
        let last = self.synced.take();
        self.afresh();
        self.undo
            .get_or_insert((was, last));
        self.paired = Some(bond.clone());
        Some(Pairing::Keep(bond))
    }

    /// Takes the server as one of which nothing is known yet: it is tried, if
    /// Stepanova is inside the library.
    fn afresh(&mut self) {
        (self.synced, self.stuck) = (None, None);
        (self.syncing, self.tried) = (self.shut.is_none(), false);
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

    /// What is not sent, or how the backup is kept: the way from the tablet to
    /// the server, and from there to the vault.
    fn ways(&self) -> [Way; 2] {
        let Some(last) = self
            .synced
            .as_ref()
            .filter(|_| self.paired.is_some())
        else {
            return [Way::Missing; 2];
        };
        let waits = self.shut.is_some() && self.waiting > Some(0);
        let sent = self.reach == Reach::Up && !waits;
        let saved = |at: Stamp| at.0 + DAY >= last.at.0;
        let way = |whole| if whole { Way::Whole } else { Way::Broken };
        let kept = last.vaulted.map(saved);
        [way(sent), kept.map_or(Way::Missing, way)]
    }

    /// The field of what the library is called, from `y` down, up to `right`,
    /// with the way to remove it at the other end, if it can be.
    fn titled(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        shown: Shown,
    ) {
        let end = match shown.goes {
            true => {
                button(scene, (right, y + HEAD), (Id::Remove, "Remove"));
                right - WIDE - BESIDE
            },
            false => right,
        };
        let (id, words, on) = match &self.title {
            Some(title) => (Id::Key(Key::Board), (&*title.typed, "Home"), true),
            None if self.fixed() => (Id::Pane, (shown.name, ""), false),
            None => (Id::Name, (shown.name, ""), false),
        };
        entry(scene, id, (y, end), ("Name", words), on);
    }

    /// Adds the steps that pair, from `y` down to `right`, with the way to take
    /// back that the library was unpaired across from the first.
    fn stepped(&self, scene: &mut Scene<Id>, (y, right): (i32, i32)) {
        scene.nest(|scene| {
            self.steps.view(scene, (y, right));
        });
        if self.undo.is_some() {
            button(scene, (right, y - BESIDE), (Id::Undo, "Undo"));
        }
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
        let wide = WIDEST.min((right - LEFT) / 3);
        let start = (LEFT + right - 3 * wide) / 2;
        let columns = [0, 1, 2].map(|n| start + wide * n + wide / 2);
        let lit = self
            .paired
            .as_ref()
            .map(|_| self.reach == Reach::Up && self.synced.is_some());
        let ways = self.ways();
        chain::tablet(scene, id, (columns[0], y));
        chain::server(scene, id, (columns[1], y), lit);
        chain::vault(
            scene,
            id,
            (columns[2], y),
            ways[1] != Way::Missing,
        );
        chain::links(scene, id, (columns, y), ways);
        self.captions(scene, (start, y, wide), clock);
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

    /// How much of it is yet to be sent, if there is a server to send it to and
    /// any is, or else how many documents there are.
    fn holds(&self) -> String {
        match self.waiting {
            Some(n @ 1..) if self.paired.is_some() => format!("{n} to send"),
            _ => self.here(),
        }
    }

    /// What there is to call the server and the vault, and to say of them, the
    /// time told as `clock` has it.
    fn beyond(&self, clock: Clock) -> [(&'static str, String); 2] {
        let nothing = String::new;
        if self.paired.is_none() {
            return [("No server", nothing()), ("No backup", nothing())];
        }
        let last = self.synced.as_ref();
        let vault = match last.map(|last| last.vaulted) {
            None => ("Backup", "Not known yet".to_owned()),
            Some(None) => ("No backup", nothing()),
            Some(Some(at)) => ("Backup", format!("Saved {}", when(at, clock))),
        };
        [("Server", self.stands(clock)), vault]
    }

    /// What is under each drawing of `kept`, which has it `wide` from `x` and
    /// starts at `y`: what it is, in grey if there is none, and how it stands.
    fn captions(
        &self,
        scene: &mut Scene<Id>,
        (x, y, wide): (i32, i32, i32),
        clock: Clock,
    ) {
        let [server, vault] = self.beyond(clock);
        let told = [("This tablet", self.holds()), server, vault];
        (x..)
            .step_by(wide as usize)
            .zip(&told)
            .for_each(|(x, (name, says))| {
                let (kind, tone) = match name.starts_with("No ") {
                    true => (BODY, TEXT_SECONDARY),
                    false => (BODY_STRONG, TEXT_PRIMARY),
                };
                let at = Area::sized(x, y + NAMED, wide, 36);
                let look = Look::label(name, kind, tone, Align::Center);
                scene.push(Id::Pane, at, look);
                let at = Area::sized(x, y + TOLD, wide, 32);
                let (kind, tone) = (SMALL, TEXT_SECONDARY);
                let look = Look::label(says, kind, tone, Align::Center);
                scene.push(Id::Pane, at, look);
            });
    }

    /// What tells the server `bond` names from others, as far as it is known.
    fn facts(&self, bond: &Bond) -> [(&'static str, Option<String>); 2] {
        let last = self.synced.as_ref();
        let print = bond
            .pin
            .map(|pin| pin.fingerprint())
            .or(last.and_then(|last| last.print.clone()));
        let version = last
            .map(|last| last.version.clone())
            .filter(|version| !version.is_empty());
        [("Fingerprint", print), ("Version", version)]
    }

    /// How tall what there is to say of the server is, with `why` it is not in
    /// reach.
    fn bounds(&self, why: &[String]) -> i32 {
        let rows = 2 * widget::BUTTON + HEAD + NEXT;
        match why.len() as i32 {
            0 => rows,
            lines => rows + LINE * lines + BESIDE,
        }
    }

    /// What there is to say of the server `bond` names, and to do, from `y`
    /// down to `right`: `why` it is not in reach or not all is sent, too.
    fn bound(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        bond: &Bond,
        why: &[String],
    ) {
        let does = match self.undo {
            _ if self.fixed() => None,
            _ if self.steps.addressing() => Some((Id::Cancel, "Cancel")),
            Some(_) => Some((Id::Undo, "Undo")),
            None => Some((Id::Unpair, "Unpair")),
        };
        let end = does.map_or(right, |does| {
            button(scene, (right, y + HEAD), does);
            right - WIDE - BESIDE
        });
        self.addressed(scene, (y, end), bond);
        let below = y + HEAD + widget::BUTTON + NEXT;
        let y = why.iter().fold(below, |y, line| {
            let at = Area::new(LEFT, y, right, y + 32);
            widget::text(scene, Id::Pane, at, line, SMALL, TEXT_PRIMARY);
            y + LINE
        });
        let y = if why.is_empty() { y } else { y + BESIDE };
        (LEFT..)
            .step_by((right - LEFT) as usize / 3)
            .zip(self.facts(bond))
            .filter_map(|(x, (name, said))| Some((x, name, said?)))
            .for_each(|(x, name, said)| {
                over(scene, (x, y), name);
                let at = Area::sized(x, y + HEAD, 340, 32);
                let kind = SMALL.exact();
                widget::text(scene, Id::Pane, at, &said, kind, TEXT_PRIMARY);
            });
        if self.shut.is_none() {
            self.syncs(scene, (right, y));
        }
    }

    /// Adds the way to sync at once, its right end at `right`, which says so
    /// while that is under way.
    fn syncs(&self, scene: &mut Scene<Id>, (right, y): (i32, i32)) {
        if !self.syncing {
            return button(scene, (right, y), (Id::Sync, "Sync now"));
        }
        let area = Area::sized(right - WIDE, y, WIDE, widget::BUTTON);
        widget::boxed(scene, Id::Pane, area, LINE_DEFAULT);
        let says = self.told();
        let look = Look::label(says, BODY, TEXT_DISABLED, Align::Center);
        scene.push(Id::Pane, area, look);
    }

    /// The field of where the server `bond` names is, from `y` down, up to
    /// `right`: to be typed over if its certificate tells it from any other.
    fn addressed(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        bond: &Bond,
    ) {
        if self.steps.addressing() {
            over(scene, (LEFT, y), "Address");
            scene.nest(|scene| {
                self.steps
                    .field(scene, (y + HEAD, right), LEFT);
            });
            return;
        }
        let id = match bond.pin {
            Some(_) if !self.fixed() => Id::Moved,
            _ => Id::Pane,
        };
        let shown = bond.address.shown();
        let words = ("Address", (&*shown, ""));
        entry(scene, id, (y, right), words, false);
    }
}

/// The servers a library may be of without an address being typed: the one it
/// was of last, at `set`, if it was, and the computer at the end of the USB
/// link.
fn near(set: Option<Address>) -> Vec<Address> {
    let usb = Some(usb()).filter(|usb| set.as_ref() != Some(usb));
    set.into_iter()
        .chain(usb)
        .collect()
}

/// When `at` was: the hour, as `clock` has it, if that was today.
fn when(at: Stamp, clock: Clock) -> String {
    match ago(at) {
        day if day == "today" => hour(at, clock),
        day => day,
    }
}

/// Adds what is written from `at` down is of, `name`.
fn over(scene: &mut Scene<Id>, (x, y): (i32, i32), name: &str) {
    let at = Area::sized(x, y, 320, 32);
    widget::text(scene, Id::Pane, at, name, SMALL, TEXT_SECONDARY);
}

/// Adds the field of `name`, which has `words` in it, from `y` down, up to
/// `right`, as widget `id`, being typed in if it is `on`: the words alone if
/// that only informs.
fn entry(
    scene: &mut Scene<Id>,
    id: Id,
    (y, right): (i32, i32),
    (name, words): (&str, (&str, &str)),
    on: bool,
) {
    over(scene, (LEFT, y), name);
    let area = Area::sized(LEFT, y + HEAD, right - LEFT, widget::BUTTON);
    if id == Id::Pane {
        widget::text(scene, id, area, words.0, BODY, TEXT_PRIMARY);
        return;
    }
    widget::field(scene, id, area, words, (BODY, on));
}

/// Adds the button of widget `id` that `says` so, as wide as all of the pane,
/// its top right at `at`.
fn button(scene: &mut Scene<Id>, at: (i32, i32), (id, says): (Id, &str)) {
    let area = Area::sized(at.0 - WIDE, at.1, WIDE, widget::BUTTON);
    widget::boxed(scene, id, area, LINE_STRONG);
    let look = Look::label(says, BODY, TEXT_PRIMARY, Align::Center);
    scene.push(id, area, look);
    scene.target(id, area);
}

#[cfg(test)]
mod test {
    use super::*;

    use std::time::Duration;

    use stepanova_core::hash::DeviceID;
    use stepanova_core::hash::Hash as Pin;
    use stepanova_ui::keyboard::Key;
    use stepanova_ui::scene::Node;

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
            goes: false,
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
        assert!(server.steps.addressing(), "it is none: typed on");
        let home = Address::parse("home.example:443").unwrap();
        let moved = bond(home, Some("token"), pin);
        assert_eq!(
            typed(&mut server, "home.example:443"),
            Some(Pairing::Keep(moved.clone())),
            "its token and certificate kept"
        );
        assert_eq!(server.paired, Some(moved));
        assert!(!server.steps.addressing());
        assert_eq!(server.told(), "Trying…");
        let back = bond(usb(), Some("token"), pin);
        typed(&mut server, "else.example");
        server.tap(Id::Pane);
        assert!(told(&server, "else.example"));
        assert_eq!(server.tap(Id::Undo), Some(Pairing::Keep(back)));
    }

    #[test]
    fn a_library_unpaired_is_offered_the_server_where_it_was_last() {
        let pin = Some(Pin::of(b"the server's certificate"));
        let mut server = Server::new(Some(bond(usb(), Some("token"), pin)));
        let home = Address::parse("home.example").unwrap();
        server.moved(home.clone());
        server.synced(last(clock::stamp(), None));
        server.tap(Id::Unpair);
        assert!(told(&server, &home.shown()));
        assert!(told(&server, &usb().shown()));
    }

    #[test]
    fn pairing_anew_forgets_the_last_server_and_shows_the_pin() {
        let old = bond(usb(), Some("old"), None);
        let mut server = Server::new(Some(old));
        let at = clock::stamp();
        let today = format!("Saved {}", hour(at, Clock::Full));
        server.synced(last(at, Some(at)));
        assert!(told(&server, &today));
        clock::pass(Duration::from_secs(24 * 60 * 60));
        assert!(
            told(&server, "Saved yesterday"),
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
        assert!(told(&server, &usb().shown()));
        server.sync();
        assert_eq!(server.told(), "Trying…");
        assert!(
            shown(&server)
                .find(Id::Sync)
                .is_none(),
            "under way"
        );
        server.link(Reach::Down);
        assert_eq!(server.told(), "No answer", "it was tried");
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
    fn what_is_done_with_the_server_alone_is_on_the_panel_under_it() {
        let mut server = Server::new(None);
        server.paired(bond(usb(), Some("token"), Some(Pin::of(b"it"))));
        let scene = shown(&server);
        let [moved, unpair] =
            [Id::Moved, Id::Unpair].map(|id| scene.find(id).unwrap());
        assert!(
            moved.y > 153 + DRAWN + PANEL,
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
        assert!(told(&ours, "2 to send"));
        assert!(!told(&ours, "Sync now"));
        let changes = [Id::Name, Id::Moved, Id::Unpair];
        let has = |server: &Server, id| shown(server).find(id).is_some();
        assert!(
            changes
                .iter()
                .all(|id| has(&ours, *id))
        );
        let older = shut(Form::Older);
        assert!(
            !changes
                .iter()
                .any(|id| has(&older, *id))
        );
    }

    #[test]
    fn nothing_is_drawn_as_kept_before_that_is_known() {
        let mut server = Server::new(None);
        server.paired(bond(usb(), Some("token"), None));
        server.link(Reach::Up);
        assert_eq!(server.ways(), [Way::Missing; 2]);
        assert!(told(&server, "Not known yet"));
        let at = clock::stamp();
        server.synced(last(at, Some(at)));
        assert_eq!(server.ways(), [Way::Whole; 2]);
        server.link(Reach::Down);
        assert_eq!(server.ways(), [Way::Broken, Way::Whole]);
        let since = format!("Offline, synced {}", hour(at, Clock::Full));
        assert!(told(&server, &since));
        server.synced(last(at, Some(Stamp(at.0 - DAY - 1))));
        assert_eq!(server.ways()[1], Way::Broken, "an old backup");
    }

    #[test]
    fn the_steps_stay_on_their_panel_and_clear_of_the_keyboard() {
        [
            ((1620, 2160), true),
            ((2160, 1620), true),
            ((2160, 1620), false),
        ]
        .into_iter()
        .for_each(|(size, typing)| {
            let mut server = Server::new(None);
            if typing {
                server.tap(pairing::Id::Address(1).into());
            }
            let mut scene = Scene::new();
            let of = Shown {
                clock: Clock::Full,
                name: "Home",
                goes: false,
            };
            server.view(&mut scene, (359, size.0 - 80), size, of);
            let foot = |node: &Node<Id>| node.area.bounds().unwrap().3;
            let panel = scene
                .nodes()
                .iter()
                .find(|node| matches!(node.look, Look::Path { .. }));
            let last = scene
                .nodes()
                .iter()
                .map(foot)
                .max();
            let drawn = size.0 < size.1 || !typing;
            assert_eq!(panel.map(foot), last.filter(|_| drawn));
            let clear = size.1 - if typing { HEIGHT } else { 0 };
            assert!(last.unwrap() <= clear, "{size:?}");
        });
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
