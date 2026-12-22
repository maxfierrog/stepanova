//! # App Module
//!
//! The app thread. It routes what the screen and the input readers report to
//! the product area on screen (the library, the picker, or the open note),
//! keeps the status indicator and quick settings, and answers with frames:
//! strips for every area that changed, found by comparing a fresh scene with
//! the one on the panel and adding the content the areas say they touched.
//! Views are pure: device facts are read into the app's state when they may
//! have changed (a minute's poll, an overlay opening, the clock turning
//! while it is shown), and the app sleeps until the earliest deadline.
//! It never touches the panel itself, and the areas reach the screen and the
//! store only through its ports.

use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Change;
use stepanova_core::meta::Meta;
use stepanova_core::portal::Buffer;
use stepanova_core::portal::Origin;
use stepanova_core::profile::Open;
use stepanova_core::profile::Profile;
use stepanova_core::session::Asked;
use stepanova_core::session::Params;
use stepanova_core::wire::JobState;
use stepanova_core::wire::Response;

use std::collections::HashSet;
use std::iter;
use std::mem;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;
use std::time::Instant;

use crate::canvas::desk;
use crate::canvas::desk::Desk;
use crate::canvas::panels;
use crate::canvas::paper::Paper;
use crate::canvas::selection::Act;
use crate::canvas::session::Told;
use crate::canvas::sheet;
use crate::library::about;
use crate::library::arrange;
use crate::library::grid;
use crate::library::picker;
use crate::library::search;
use crate::library::select;
use crate::library::shelf;
use crate::library::shelf::Shelf;
use crate::os::battery;
use crate::os::battery::Charge;
use crate::os::clock;
use crate::os::clock::Now;
use crate::os::input::Event;
use crate::os::input::Side;
use crate::os::light;
use crate::os::network;
use crate::os::network::Link;
use crate::os::takeover;
use crate::overlay::asleep;
use crate::overlay::destinations;
use crate::overlay::editor;
use crate::overlay::editor::Rearrangement;
use crate::overlay::lock;
use crate::overlay::lock::Aim;
use crate::overlay::lock::Lock;
use crate::overlay::lock::Upshot;
use crate::overlay::outline;
use crate::overlay::quick;
use crate::overlay::quick::Facts;
use crate::overlay::versions;
use crate::ports::Cmd;
use crate::ports::Location;
use crate::ports::Outcome;
use crate::ports::Outline;
use crate::ports::Ports;
use crate::ports::Query;
use crate::ports::Reach;
use crate::ports::Report;
use crate::settings::panes;
use crate::settings::panes::Settings;
use crate::settings::server;
use crate::settings::server::Pairing;
use crate::settings::server::Server;
use crate::settings::sidebar;
use crate::store::backup::Bond;
use crate::store::passcode::Guard;
use crate::store::passcode::Passcode;
use crate::ui::geom::Area;
use crate::ui::geom::Facing;
use crate::ui::geom::Point;
use crate::ui::icon::Icon;
use crate::ui::ink::Nib;
use crate::ui::paint;
use crate::ui::paint::Class;
use crate::ui::paint::Strip;
use crate::ui::scene::Scene;
use crate::ui::widget;
use crate::ui::widget::Edge;

/* CONSTANTS */

/// Why the server's answer is of no use: not one this build expects.
const UNEXPECTED: &str =
    "The server gave an answer this build does not expect.";
const TICK: Duration = Duration::from_secs(60);
/// The same while the tablet looks for Wi-Fi.
const TOCK: Duration = Duration::from_secs(10);
/// How long after finding out which time zone the tablet is in to ask
/// again, unless Wi-Fi comes up sooner.
const SEEK: Duration = Duration::from_secs(6 * 60 * 60);
/// How long after it could not be found out.
const SOON: Duration = Duration::from_secs(5 * 60);
const FINGERS: usize = 5;

/* TYPE ALIASES */

type Damage = Option<(Area, Class)>;

/* ENUMERATIONS */

/// The widgets of every screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Id {
    Sidebar(sidebar::Id),
    Picker(picker::Id),
    Quick(quick::Id),
    /// A widget of the lock.
    Lock(lock::Id),
    Library(shelf::Id),
    Canvas(desk::Id),
    Pane(panes::Id),
    Server(server::Id),
    Status,
    Asleep,
}

/// What happens once the app has stopped and given the screen back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum After {
    /// Return to the stock interface.
    Return,
    Shutdown,
    Restart,
}

/// What fills the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Settings,
    Library,
    Picker,
    Note,
}

/* API STRUCTURES */

/// The app's state.
pub(crate) struct App {
    grip: Option<Grip>,
    worn: Option<u16>,
    outlined: bool,
    after: Option<After>,
    asleep: Option<Arc<AtomicBool>>,
    lock: Option<Lock>,
    guard: Guard,
    readings: Readings,
    seek: Instant,
    used: Instant,
    settings: Settings,
    scene: Scene<Id>,
    size: (i32, i32),
    ports: Ports,
    shelf: Shelf,
    quick: bool,
    under: View,
    panel: (i32, i32),
    felt: Facing,
    turn: Facing,
    view: View,
    desk: Desk,
}

/// A panel a finger holds by its grip, by its edge, and whether the finger
/// has moved.
#[derive(Clone, Copy)]
struct Grip {
    edge: Edge,
    moved: bool,
}

/// The device facts the interface shows, as last read.
struct Readings {
    charge: Option<Charge>,
    battery: Option<u8>,
    stale: Instant,
    link: Link,
    now: Now,
}

/* IMPLEMENTATIONS */

impl From<panels::Id> for Id {
    fn from(id: panels::Id) -> Self {
        Id::Canvas(desk::Id::Panel(id))
    }
}

impl From<arrange::Id> for Id {
    fn from(id: arrange::Id) -> Self {
        Id::Library(id.into())
    }
}

impl From<grid::Id> for Id {
    fn from(id: grid::Id) -> Self {
        Id::Library(id.into())
    }
}

impl From<select::Id> for Id {
    fn from(id: select::Id) -> Self {
        Id::Library(id.into())
    }
}

impl From<lock::Id> for Id {
    fn from(id: lock::Id) -> Self {
        Id::Lock(id)
    }
}

impl From<quick::Id> for Id {
    fn from(id: quick::Id) -> Self {
        Id::Quick(id)
    }
}

impl From<sidebar::Id> for Id {
    fn from(id: sidebar::Id) -> Self {
        Id::Sidebar(id)
    }
}

impl From<panes::Id> for Id {
    fn from(id: panes::Id) -> Self {
        Id::Pane(id)
    }
}

impl From<server::Id> for Id {
    fn from(id: server::Id) -> Self {
        Id::Server(id)
    }
}

impl From<destinations::Id> for Id {
    fn from(id: destinations::Id) -> Self {
        Id::Canvas(desk::Id::Destinations(id))
    }
}

impl From<desk::Id> for Id {
    fn from(id: desk::Id) -> Self {
        Id::Canvas(id)
    }
}

impl From<editor::Id> for Id {
    fn from(id: editor::Id) -> Self {
        Id::Canvas(desk::Id::Editor(id))
    }
}

impl From<Act> for Id {
    fn from(act: Act) -> Self {
        Id::Canvas(desk::Id::Menu(act))
    }
}

impl From<outline::Id> for Id {
    fn from(id: outline::Id) -> Self {
        Id::Canvas(desk::Id::Outline(id))
    }
}

impl From<versions::Id> for Id {
    fn from(id: versions::Id) -> Self {
        Id::Canvas(desk::Id::Versions(id))
    }
}

impl From<search::Id> for Id {
    fn from(id: search::Id) -> Self {
        Id::Library(id.into())
    }
}

impl From<shelf::Id> for Id {
    fn from(id: shelf::Id) -> Self {
        Id::Library(id)
    }
}

impl From<about::Id> for Id {
    fn from(id: about::Id) -> Self {
        Id::Library(id.into())
    }
}

impl From<picker::Id> for Id {
    fn from(id: picker::Id) -> Self {
        Id::Picker(id)
    }
}

impl App {
    /// The app, never drawing the previews of `docs`.
    pub(crate) fn spare(mut self, docs: HashSet<DocID>) -> Self {
        self.shelf.spare(docs);
        self
    }

    /// The same app, with `kept` as the selection buffer.
    pub(crate) fn keeping(mut self, kept: Buffer) -> Self {
        self.desk
            .restore(kept, &self.ports);
        self
    }

    /// The library of `catalog` on a `size` panel, reaching the screen, the
    /// store, and the page worker through `ports`, with the device as
    /// `profile` left it.
    pub(crate) fn new(
        ports: Ports,
        size: (i32, i32),
        catalog: Vec<(DocID, Meta)>,
        profile: Profile,
    ) -> Self {
        let shelf = Shelf::new(catalog).divided(profile.shelves.clone());
        Self {
            ports,
            felt: Facing::Up,
            turn: Facing::Up,
            panel: size,
            desk: Desk::new(profile.settings.asks)
                .holding(profile.settings.hand),
            settings: Settings::new(profile),
            shelf,
            readings: Readings::take(),
            seek: Instant::now(),
            used: Instant::now(),
            asleep: None,
            guard: Guard::default(),
            lock: None,
            under: View::Library,
            scene: Scene::new(),
            view: View::Library,
            outlined: false,
            worn: None,
            grip: None,
            quick: false,
            after: None,
            size,
        }
    }

    /// The same app, its Server pane as `server` has it.
    pub(crate) fn serving(mut self, server: Server) -> Self {
        self.settings.serving(server);
        self
    }

    /// The same app, asking for `code`, if there is one, before it shows
    /// anything.
    pub(crate) fn guarded(mut self, code: Option<Passcode>) -> Self {
        self.guard.code = code;
        self.shut();
        self
    }

    /// Paints the first frame, then handles reports until an exit gesture or
    /// Settings ends the app. Leaves the store durable and tells the screen
    /// to quit. Returns what should happen next, and how many strokes the
    /// open note held.
    pub(crate) fn run(mut self, reports: Receiver<Report>) -> (After, usize) {
        light::set(self.settings.lamp().level());
        self.desk.arm(&self.ports);
        self.turned(self.felt);
        self.seek();
        self.frame(vec![(self.area(), Class::Page)]);
        let thumbs = self.settings.thumbs();
        self.shelf
            .fill(&self.ports, self.size, thumbs);
        self.frame(Vec::new());
        while !self.ports.broken()
            && let Some(first) = self.wait(&reports)
        {
            let batch: Vec<Report> = iter::once(first)
                .chain(reports.try_iter())
                .collect();
            let stop = batch
                .iter()
                .position(|report| self.exits(report));
            let taken = batch
                .into_iter()
                .take(stop.unwrap_or(usize::MAX));
            self.step(taken);
            self.due();
            if stop.is_some() {
                self.after
                    .get_or_insert(After::Return);
            }
            if self.after.is_some() {
                break;
            }
        }
        self.forget();
        let strokes = self.desk.len();
        self.leave(None);
        self.ports.flush();
        self.ports.show(Cmd::Quit);
        let after = self.after.unwrap_or(After::Return);
        (after, strokes)
    }
}

/* Utilities for App: reports */

impl App {
    fn wait(&mut self, reports: &Receiver<Report>) -> Option<Report> {
        let mut next = self.receive(reports);
        while let Err(RecvTimeoutError::Timeout) = next {
            self.due();
            next = self.receive(reports);
        }
        next.ok()
    }

    /// The next report, waiting no later than the earliest deadline.
    fn receive(
        &self,
        reports: &Receiver<Report>,
    ) -> Result<Report, RecvTimeoutError> {
        let poll = self.readings.stale;
        let minute = self
            .quick
            .then(|| Instant::now() + clock::turn());
        let deadline = [Some(poll), minute, self.desk.due()]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(poll);
        reports.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    }

    /// Does what is due: fresh readings once they are stale, or once the
    /// shown clock has turned, and a checkpoint after a quiet minute.
    fn due(&mut self) {
        let stale = Instant::now() >= self.readings.stale;
        let turned = self.quick && clock::now() != self.readings.now;
        if stale || turned {
            let before = self.readings.link;
            self.readings = Readings::take();
            let online = self.readings.link == Link::Online;
            if online && before != Link::Online {
                self.seek = Instant::now();
                self.ports.sync(self.shelf.docs());
            }
            self.frame(Vec::new());
        }
        self.seek();
        self.desk.idle(&self.ports);
        let alone = self
            .settings
            .idles()
            .is_some_and(|idles| self.used.elapsed() >= idles);
        if alone && self.asleep.is_none() {
            let damage = self.sleep();
            self.frame(damage.into_iter().collect());
        }
    }

    /// Puts the tablet to sleep: what is open is kept, the light goes out,
    /// and a screen saying so covers it all until it wakes.
    fn sleep(&mut self) -> Damage {
        self.clear();
        self.quick = false;
        self.grip = None;
        self.desk.save(&self.ports);
        self.ports.flush();
        light::set(0.0);
        self.ports
            .show(Cmd::Nib(Nib::Rest));
        let asleep = Arc::new(AtomicBool::new(true));
        self.ports
            .sleep(Arc::clone(&asleep));
        self.asleep = Some(asleep);
        self.shut();
        Some((self.area(), Class::Page))
    }

    /// Locks the screen, if there is a passcode to open it with.
    fn shut(&mut self) {
        if self.guard.code.is_some() {
            self.lock = Some(Lock::new(Aim::Unlock, false));
            takeover::seal(true);
        }
    }

    /// Asks for the passcode, or for a new one, for `aim`.
    fn ask(&mut self, aim: Aim) -> Damage {
        let none = self.guard.code.is_none();
        self.lock = Some(Lock::new(aim, none));
        Some((self.area(), Class::Page))
    }

    /// Takes `report`, of the person's, while the passcode is asked for:
    /// nothing but its pad answers, but for the button and the cover, which
    /// put the tablet to sleep, and the way it is held.
    fn locked(&mut self, report: &Report) -> Damage {
        let at = match report {
            Report::Input(Event::Power | Event::Cover(true)) => {
                return self.sleep();
            },
            Report::Input(Event::Turn(turn)) => return self.turned(*turn),
            Report::Input(Event::Tap(at) | Event::Press(at))
            | Report::Tap(at) => *at,
            _ => return None,
        };
        let Some(Id::Lock(id)) = self.hit(at) else {
            return None;
        };
        let upshot = self
            .lock
            .as_mut()?
            .tap(id, &mut self.guard)?;
        if let Upshot::Set(code) = upshot {
            self.guard.code = code;
            self.ports.passcode(code);
        }
        self.lock = None;
        takeover::seal(false);
        self.desk.arm(&self.ports);
        Some((self.area(), Class::Page))
    }

    /// Whether something covers all that is open: the sleep screen, or the
    /// pad of the passcode.
    fn covered(&self) -> bool {
        self.asleep.is_some() || self.lock.is_some()
    }

    /// Whether `report` ends the app: a hand laid on a covered screen, as
    /// in a bag, does not.
    fn exits(&self, report: &Report) -> bool {
        let hand = matches!(report, Report::Input(Event::Fingers(_)));
        exit(report) && !(hand && self.covered())
    }

    /// Takes `report`, of the person's, while asleep: the button, the cover
    /// opened, or the tablet itself waking wakes it, and nothing else does.
    fn stir(&mut self, report: &Report) -> Damage {
        let wakes = matches!(
            report,
            Report::Input(Event::Power | Event::Wake | Event::Cover(false))
        );
        let asleep = self.asleep.take_if(|_| wakes)?;
        asleep.store(false, Ordering::SeqCst);
        light::set(self.settings.lamp().level());
        if self.lock.is_none() {
            self.desk.arm(&self.ports);
        }
        self.readings = Readings::take();
        self.seek = Instant::now();
        Some((self.area(), Class::Page))
    }

    /// Finds out which time zone the tablet is in, if the clock is to
    /// follow it and it is time to: at first, once Wi-Fi comes up, and
    /// every while, since a tablet travels.
    fn seek(&mut self) {
        if self.settings.roams() && Instant::now() >= self.seek {
            self.seek = Instant::now() + SEEK;
            self.ports.locate();
        }
    }

    /// Tells the time of `zone` from now on, if there is such a zone and
    /// the clock still follows where the tablet is; asks again before long
    /// if there is none, as while the network is still coming up.
    fn zoned(&mut self, zone: Option<String>) -> Damage {
        if !self.settings.roams() {
            return None;
        }
        let Some(zone) = zone.filter(|zone| clock::settle(zone)) else {
            self.seek = Instant::now() + SOON;
            return None;
        };
        if let Some(profile) = self.settings.zoned(zone) {
            self.ports.profile(profile);
        }
        self.readings.now = clock::now();
        None
    }

    fn report(&mut self, report: Report) -> Damage {
        let report = match report {
            Report::Input(event) => {
                Report::Input(event.seen(self.turn, self.panel))
            },
            report => report,
        };
        let person = matches!(report, Report::Input(_) | Report::Tap(_));
        if person || self.moves(&report) {
            self.used = Instant::now();
        }
        if self.asleep.is_some() && person {
            return self.stir(&report);
        }
        if self.lock.is_some() && person {
            return self.locked(&report);
        }
        if self.shelf.undoable() && self.moves(&report) {
            self.forget();
        }
        match report {
            Report::Stroke(seq, stroke) => Some(self.desk.retire(
                seq,
                stroke,
                &self.ports,
            )),
            Report::Snap { shape, wet, seq } => Some(self.desk.snap(
                seq,
                (wet, shape),
                &self.ports,
            )),
            Report::Input(Event::Tap(at)) | Report::Tap(at) => self.tap(at),
            Report::Input(Event::Pinch { from, to }) => self.pinch(from, to),
            Report::Input(Event::Pinching { from, to }) => {
                self.landing(from, to)
            },
            Report::Input(Event::Dragging { from, to }) => {
                self.dragging(from, to)
            },
            Report::Input(Event::Fingers(0)) => self.release(),
            Report::Input(Event::Dab(at)) => self.dab(at),
            Report::Input(Event::Turn(turn)) => self.turned(turn),
            Report::Input(Event::Power | Event::Cover(true)) => self.sleep(),
            Report::Input(Event::Palm) => {
                self.grip = None;
                self.clear();
                None
            },
            Report::Input(Event::Drag { from, to }) => self.drag(from, to),
            Report::Input(Event::Swipe(side, [from, to])) => {
                self.swipe(side, from, to)
            },
            Report::Input(Event::Press(at)) => self.press(at),
            Report::Erase(at) => Some(self.desk.erase(at)),
            Report::Erased => {
                self.desk.lift();
                None
            },
            Report::Rendered(done) => {
                let shown = self.desk.accept(done);
                let quiet = |(area, _)| (area, Class::Ui);
                let shown = if self.quick { shown.map(quiet) } else { shown };
                shown.filter(|_| self.view == View::Note)
            },
            Report::Filed(doc, meta) => {
                self.desk.filed(doc, &meta);
                if self.view == View::Note {
                    self.desk.arm(&self.ports);
                }
                self.shelf.file(doc, *meta, None);
                self.refile(doc)
            },
            Report::Answered(asked, state) => self.answered(&asked, state),
            Report::Backing(asked, waits) => {
                let told = waits.then_some(Told::Unbacked(asked.ticket));
                self.desk
                    .hear((asked.doc, asked.turn), told);
                None
            },
            Report::Link(reach) => {
                self.reach(reach);
                None
            },
            Report::Synced(key, version) => {
                let time = clock::now().time(self.settings.clock());
                let print = key.as_ref().map(Hash::fingerprint);
                self.settings
                    .server()
                    .synced((print, version), time);
                if self.view == View::Settings {
                    self.count();
                }
                None
            },
            Report::Stuck(doc, why) => {
                let entry = doc.and_then(|doc| self.shelf.filed(doc));
                let what = match entry {
                    Some(entry) => format!("“{}” waits", entry.title),
                    None => "Something waits".to_owned(),
                };
                self.settings
                    .server()
                    .stuck(format!("{what}: {why}"));
                if self.view == View::Settings {
                    self.count();
                }
                None
            },
            Report::Queried(query, answer, key) => {
                self.heard(query, answer, key)
            },
            Report::Saving(doc, why) => {
                self.desk.saving(doc, why);
                None
            },
            Report::Zoned(zone) => self.zoned(zone),
            Report::Input(_) | Report::Quit => None,
        }
    }

    /// Ends question `asked` as `state` says its job ended: on the desk if
    /// its session is open, or else in the store, the session loaded,
    /// changed, journaled and checkpointed, and the desk told why it
    /// failed, if it did.
    fn answered(&mut self, asked: &Asked, state: JobState) -> Damage {
        if self.desk.holds(asked.doc) {
            let damage = self
                .desk
                .answered(asked, state, &self.ports);
            return damage.filter(|_| self.view == View::Note);
        }
        let meta = self.shelf.filed(asked.doc)?;
        let why = match &state {
            JobState::Failed(why) => Some(why.clone()),
            JobState::Done(_) | JobState::Cancelled | JobState::Running => None,
        };
        let settled = sheet::closed(asked, state.ended()?, meta, &self.ports)?;
        let told = why.and_then(|why| Told::failed(why, &settled, asked.turn));
        self.desk
            .hear((asked.doc, asked.turn), told);
        self.refile(asked.doc)
    }

    /// Draws `doc`'s preview again, its content changed away from the
    /// desk: at once if the library shows, else when it next does. The
    /// frame repaints only its tile, which the scene's diff finds.
    fn refile(&mut self, doc: DocID) -> Damage {
        self.shelf.stale(doc);
        if self.view == View::Library {
            let thumbs = self.settings.thumbs();
            self.shelf
                .fill(&self.ports, self.size, thumbs);
        }
        None
    }

    fn tap(&mut self, at: Point) -> Damage {
        match self.hit(at)? {
            Id::Status => {
                self.quick ^= true;
                self.readings = Readings::take();
                None
            },
            Id::Sidebar(sidebar::Id::Group(group)) => {
                self.settings.choose(group);
                self.fill();
                None
            },
            Id::Sidebar(sidebar::Id::Exit) => self.end(After::Return),
            Id::Pane(id) => self.adjust(id),
            Id::Server(id) => self.serve(id),
            Id::Picker(picker::Id::Session) => self.session(),
            Id::Picker(picker::Id::Blank) => self.blank(),
            Id::Canvas(id) => {
                let outcome = self
                    .desk
                    .tap(id, &self.ports, self.size);
                self.follow(outcome)
            },
            Id::Library(id) => {
                let outcome = self
                    .shelf
                    .tap(id, &self.ports, self.size);
                self.follow(outcome)
            },
            Id::Quick(id) => self.settle(id),
            _ => None,
        }
    }

    /// A finger held at `at`: on a panel's grip it takes hold of the
    /// panel, to drag it or, let go there, to edit the panels, as holding
    /// any other of their items does; in the library it chooses; and
    /// elsewhere it is a tap.
    fn press(&mut self, at: Point) -> Damage {
        match self.hit(at) {
            Some(Id::Canvas(desk::Id::Panel(id))) if !self.desk.editing() => {
                match id {
                    panels::Id::Grip(edge) => self.hold(edge, at, false),
                    _ => self.edit(),
                }
            },
            Some(Id::Library(id)) => {
                let outcome = self
                    .shelf
                    .hold(id, &self.ports, self.size);
                self.follow(outcome)
            },
            _ => self.tap(at),
        }
    }

    /// A quick touch at `at` while the pen was near: likely the other
    /// hand's if it lands on an instrument, Undo or Redo, which it then
    /// taps, and otherwise a palm's, which does nothing: least of all send
    /// a question.
    fn dab(&mut self, at: Point) -> Damage {
        let Some(Id::Canvas(desk::Id::Panel(
            panels::Id::Tool(_) | panels::Id::Undo | panels::Id::Redo,
        ))) = self.hit(at)
        else {
            return None;
        };
        self.tap(at)
    }

    /// A finger moving from `from`, now at `to`: it drags the panel it
    /// holds, or whose grip it started on.
    fn dragging(&mut self, from: Point, to: Point) -> Damage {
        let held = self.grip.map(|grip| grip.edge);
        let edge = held.or_else(|| self.gripped(from))?;
        self.hold(edge, to, true)
    }

    /// Holds the panel on `edge` at `at`, outlined where it would dock.
    fn hold(&mut self, edge: Edge, at: Point, moved: bool) -> Damage {
        self.grip = Some(Grip { edge, moved });
        let area = match moved {
            true => self.desk.dock(edge, at, self.size),
            false => self.desk.framed(edge, self.size),
        };
        self.outline(area?);
        None
    }

    /// The fingers lifted without a gesture: a panel held and never moved
    /// is let go of to edit the panels.
    fn release(&mut self) -> Damage {
        self.clear();
        let grip = self.grip.take()?;
        (!grip.moved).then(|| self.edit())?
    }

    /// The edge of the panel whose grip is at `at`, in an open note.
    fn gripped(&self, at: Point) -> Option<Edge> {
        match (self.view, self.hit(at)) {
            (
                View::Note,
                Some(Id::Canvas(desk::Id::Panel(panels::Id::Grip(edge)))),
            ) => Some(edge),
            _ => None,
        }
    }

    /// Docks the panel a drag from `from` to `to` moved by its grip, if it
    /// did; whether it did, and what to repaint.
    fn dock(&mut self, from: Point, to: Point) -> Option<Damage> {
        self.clear();
        let held = self
            .grip
            .take()
            .map(|grip| grip.edge);
        let edge = held.or_else(|| self.gripped(from))?;
        let Some(panels) = self
            .desk
            .docked(edge, to, self.size)
        else {
            return Some(None);
        };
        self.desk
            .unshut(edge, to, self.size);
        Some(self.arrange(Rearrangement::Keep(panels)))
    }

    /// A swipe in from the edge on `side`, from `from` to `to`: between
    /// screens, unless it starts on a panel's grip, which it docks.
    fn swipe(&mut self, side: Side, from: Point, to: Point) -> Damage {
        if let Some(damage) = self.dock(from, to) {
            return damage;
        }
        match (self.view, side) {
            (View::Library | View::Note, Side::Right) => {
                self.under = self.view;
                self.go(View::Picker)
            },
            (View::Note, Side::Left) => self.go(View::Library),
            (View::Settings, Side::Right) => self.go(View::Library),
            (View::Library, Side::Left) => self.go(View::Settings),
            (View::Picker, Side::Left) => self.go(self.under),
            _ => None,
        }
    }

    /// A drag scrolls a list by whole rows: at least one, more for a
    /// longer drag, against the finger's direction. Quick settings take
    /// none.
    fn drag(&mut self, from: Point, to: Point) -> Damage {
        if let Some(damage) = self.dock(from, to) {
            return damage;
        }
        match (self.view, self.quick) {
            (_, true) => None,
            (View::Library, _) => {
                let outcome =
                    self.shelf
                        .drag((from, to), &self.ports, self.size);
                self.follow(outcome)
            },
            (View::Note, _) if self.desk.editing() => None,
            (View::Note, _) => {
                self.desk
                    .drag(to.y - from.y, self.size);
                None
            },
            _ => None,
        }
    }

    /// Does what an area asked after a tap.
    fn follow(&mut self, outcome: Outcome) -> Damage {
        match outcome {
            Outcome::Open(to, entry) => {
                if let Some(meta) = entry {
                    self.shelf
                        .file(to.doc, *meta, None);
                }
                self.open(to)
            },
            Outcome::Back(origin) => {
                let to = Location::from(&*origin);
                self.open(to)
                    .or_else(|| self.ghost(&origin))
            },
            Outcome::Arrange(change) => self.arrange(change),
            Outcome::Shelve(damage) => {
                let shelves = self.shelf.shelves().clone();
                self.ports
                    .profile(self.settings.shelve(shelves));
                let thumbs = self.settings.thumbs();
                self.shelf
                    .fill(&self.ports, self.size, thumbs);
                damage
            },
            Outcome::Drawn(damage) => damage,
        }
    }

    /// Lets the person arrange the panels of the note on view.
    fn edit(&mut self) -> Damage {
        let root = self.desk.root();
        self.desk.edit(
            self.settings
                .wardrobe(self.worn, root),
        );
        Some((self.area(), Class::Page))
    }

    /// Makes `change` to the arrangements, and has the note on view wear
    /// what it wears then.
    fn arrange(&mut self, change: Rearrangement) -> Damage {
        let root = self.desk.root();
        let (worn, profile) = self
            .settings
            .arrange(self.worn, root, change);
        self.ports.profile(profile);
        self.worn = worn;
        self.dress();
        let class = match self.desk.editing() {
            false => Class::Page,
            true => Class::Ui,
        };
        Some((self.area(), class))
    }

    /// Has the note on view wear its arrangement, and its document, once
    /// it has one, keep it.
    fn dress(&mut self) {
        let root = self.desk.root();
        let wardrobe = self
            .settings
            .wardrobe(self.worn, root);
        let panels = self
            .settings
            .panels(self.worn, root);
        self.desk.wear(wardrobe, panels);
        self.wear();
    }

    /// Keeps what the note on view wears for its document, if it has one
    /// and that is news.
    fn wear(&mut self) {
        let doc = self.desk.doc();
        let news = doc.and_then(|doc| self.settings.dress(doc, self.worn));
        news.into_iter()
            .for_each(|profile| self.ports.profile(profile));
    }

    /// Whether two fingers move the page on view: not under quick settings
    /// or the editor of the panels.
    fn pages(&self) -> bool {
        self.view == View::Note && !self.quick && !self.desk.editing()
    }

    fn pinch(&mut self, from: [Point; 2], to: [Point; 2]) -> Damage {
        self.grip = None;
        let moved = self.pages()
            && self
                .desk
                .pinch(from, to, &self.ports);
        if !moved {
            self.clear();
            return None;
        }
        if mem::take(&mut self.outlined) {
            self.ports
                .show(Cmd::Outline(Outline::Drop));
        }
        Some((self.area(), Class::Page))
    }

    /// Outlines what the pinch from `from` to `to` would do, were it to end
    /// now, over the page as it is.
    fn landing(&mut self, from: [Point; 2], to: [Point; 2]) -> Damage {
        let area = self
            .desk
            .landing(from, to, self.size)
            .filter(|_| self.pages())?;
        self.outline(area);
        None
    }

    fn outline(&mut self, area: Area) {
        self.outlined = true;
        self.ports
            .show(Cmd::Outline(Outline::Round(area)));
    }

    /// Takes away the outline a gesture shows, if one does.
    fn clear(&mut self) {
        if mem::take(&mut self.outlined) {
            self.ports
                .show(Cmd::Outline(Outline::Clear));
        }
    }

    fn adjust(&mut self, id: panes::Id) -> Damage {
        match id {
            panes::Id::Light(part) => {
                self.light(part);
            },
            panes::Id::Shutdown => self.after = Some(After::Shutdown),
            panes::Id::Restart => self.after = Some(After::Restart),
            panes::Id::Clock(clock) => {
                let profile = self.settings.count(clock);
                self.ports.profile(profile);
            },
            panes::Id::Guard(guards) => {
                return match (guards, self.guard.code) {
                    (false, Some(_)) => self.ask(Aim::Remove),
                    (true, None) => self.ask(Aim::Change),
                    _ => None,
                };
            },
            panes::Id::Recode => return self.ask(Aim::Change),
            panes::Id::Idle(minutes) => {
                let profile = self.settings.idle(minutes);
                self.ports.profile(profile);
            },
            panes::Id::Roams(roams) => {
                let profile = self.settings.roam(roams);
                self.ports.profile(profile);
                self.seek = Instant::now();
            },
            panes::Id::Thumbs(thumbs) => {
                let profile = self.settings.show(thumbs);
                self.ports.profile(profile);
                self.shelf.redraw();
            },
            panes::Id::Open(open) => {
                let profile = self.settings.start(open);
                self.ports.profile(profile);
            },
            panes::Id::Hand(hand) => {
                let profile = self.settings.write(hand);
                self.ports.profile(profile);
                self.desk.hand(hand);
            },
            panes::Id::Tier(tier) => {
                let asks = Params {
                    tier,
                    ..self.settings.asks()
                };
                self.ports
                    .profile(self.settings.ask(asks));
                self.desk.ask(asks);
            },
            panes::Id::Effort(effort) => {
                let asks = Params {
                    effort,
                    ..self.settings.asks()
                };
                self.ports
                    .profile(self.settings.ask(asks));
                self.desk.ask(asks);
            },
            panes::Id::Period(period) => {
                self.settings.over(period);
                self.fill();
            },
            panes::Id::Leave => return self.end(After::Return),
            panes::Id::Pane => {},
        }
        None
    }

    /// Applies a tap on the Server pane's widget `id`, pairing, unpairing
    /// or pairing again as it asks.
    fn serve(&mut self, id: server::Id) -> Damage {
        match self.settings.server().tap(id)? {
            Pairing::Pair { address, code } => {
                self.ports
                    .query(Query::Pair(address, code));
            },
            Pairing::Undo(bond) => self.bond(&bond),
            Pairing::Unpair => {
                self.ports.unpaired();
                self.ports.disconnect();
                self.reach(Reach::Down);
            },
            Pairing::Sync => self.ports.sync(self.shelf.docs()),
        }
        None
    }

    /// Takes the server's `answer` to `query`, or why there is none: to the
    /// search, the Server pane, or the Agent pane, as it asked.
    fn heard(
        &mut self,
        query: Query,
        answer: Result<Response, String>,
        key: Option<Hash>,
    ) -> Damage {
        let unexpected = |_| UNEXPECTED.to_owned();
        match (query, answer) {
            (Query::Search(query), answer) => {
                let hits = match answer {
                    Ok(Response::Hits(hits)) => Ok(hits),
                    Ok(other) => Err(unexpected(other)),
                    Err(why) => Err(why),
                };
                let shown = self.shelf.found(&query, hits);
                let library = self.view == View::Library;
                (shown && library).then(|| (self.area(), Class::Ui))
            },
            (Query::Pair(address, _), answer) => {
                let paired = match answer {
                    Ok(Response::Grant { token, .. }) => Ok(Bond {
                        token: Some(token),
                        pin: key,
                        address,
                    }),
                    Ok(other) => Err(unexpected(other)),
                    Err(why) => Err(why),
                };
                if let Ok(bond) = &paired {
                    self.bond(bond);
                }
                self.settings
                    .server()
                    .paired(paired);
                None
            },
            (Query::Tiers(since), Ok(Response::Tiers(tiers))) => {
                self.settings.tiers(since, tiers);
                None
            },
            (Query::Tiers(_), _) => None,
        }
    }

    /// Takes whether the server can be reached, as everything that asks
    /// it shows: Send and content search only while it is up.
    fn reach(&mut self, reach: Reach) {
        let up = reach == Reach::Up;
        self.desk.link(up, &self.ports);
        self.settings.server().link(reach);
        self.shelf.link(up);
    }

    /// Backs up to the server `bond` names from now on: keeps that it does,
    /// and starts with every document.
    fn bond(&mut self, bond: &Bond) {
        self.ports.paired(bond);
        let docs = self.shelf.docs();
        self.ports.connect(bond, docs);
    }

    fn end(&mut self, after: After) -> Damage {
        self.after = Some(after);
        None
    }

    /// Sets the front light as a tap on `id` of the light row has it.
    fn light(&mut self, id: quick::Id) {
        let lamp = quick::lit(self.settings.lamp(), id);
        light::set(lamp.level());
        self.ports
            .profile(self.settings.light(lamp));
    }

    /// Locks the screen as it is turned, or lets it follow the way the
    /// tablet is held again, which turns it at once.
    fn lock(&mut self) -> Damage {
        let turn = match self.settings.locked() {
            None => Some(self.turn),
            Some(_) => None,
        };
        self.ports
            .profile(self.settings.lock(turn));
        self.turned(self.felt)
    }

    /// Takes `turn` as the way the tablet is held, and turns the screen to
    /// it unless it is locked: everything is laid out anew at the size it
    /// has now.
    fn turned(&mut self, turn: Facing) -> Damage {
        self.felt = turn;
        let turn = self
            .settings
            .locked()
            .unwrap_or(turn);
        if turn == self.turn {
            return None;
        }
        let wide = (self.size.0, turn.size(self.panel).0);
        self.turn = turn;
        self.size = turn.size(self.panel);
        self.outlined = false;
        self.grip = None;
        self.ports.show(Cmd::Turn(turn));
        self.desk.widen(wide, &self.ports);
        let thumbs = self.settings.thumbs();
        self.shelf
            .fill(&self.ports, self.size, thumbs);
        Some((self.area(), Class::Page))
    }

    fn settle(&mut self, id: quick::Id) -> Damage {
        match id {
            quick::Id::Tile(quick::Tile::Settings) => {
                self.quick = false;
                return self.go(View::Settings);
            },
            quick::Id::Step(_) | quick::Id::Boost | quick::Id::Lamp => {
                self.light(id);
            },
            quick::Id::Tile(quick::Tile::Refresh) => {
                self.quick = false;
                self.frame(Vec::new());
                self.ports.show(Cmd::Clean);
            },
            quick::Id::Tile(quick::Tile::Airplane | quick::Tile::Wifi) => {
                network::fly(self.readings.link != Link::Airplane);
                self.readings = Readings::take();
            },
            quick::Id::Tile(quick::Tile::Sync) => {
                self.ports.sync(self.shelf.docs());
            },
            quick::Id::Tile(quick::Tile::Rotation) => return self.lock(),
            quick::Id::Card => {},
            quick::Id::Outside => self.quick = false,
        }
        None
    }

    /// What a tap at `at` lands on, as things stand after the reports
    /// before it in the batch, not as the last frame showed them.
    fn hit(&self, at: Point) -> Option<Id> {
        self.view().hit(at)
    }

    /// Whether `report` is a move of the person's, which ends what Undo
    /// can still restore in the library: a tap or a press anywhere but on
    /// the undo floater, ink, erasing, or a swipe. Nothing the other
    /// threads report is.
    fn moves(&self, report: &Report) -> bool {
        let floater = [select::Id::Undo, select::Id::Bar].map(Id::from);
        match report {
            Report::Input(
                Event::Tap(at) | Event::Press(at) | Event::Dab(at),
            )
            | Report::Tap(at) => !self
                .hit(*at)
                .is_some_and(|id| floater.contains(&id)),
            Report::Input(
                Event::Fingers(_)
                | Event::Turn(_)
                | Event::Cover(_)
                | Event::Leave
                | Event::Power
                | Event::Wake
                | Event::Drag { .. }
                | Event::Pinch { .. }
                | Event::Palm
                | Event::Pinching { .. }
                | Event::Dragging { .. },
            ) => false,
            Report::Stroke(..)
            | Report::Snap { .. }
            | Report::Erase(_)
            | Report::Erased => true,
            Report::Input(Event::Swipe(..)) => true,
            Report::Rendered(_)
            | Report::Filed(..)
            | Report::Answered(..)
            | Report::Backing(..)
            | Report::Queried(..)
            | Report::Saving(..)
            | Report::Zoned(_)
            | Report::Synced(..)
            | Report::Stuck(..)
            | Report::Link(_)
            | Report::Quit => false,
        }
    }
}

impl Readings {
    /// The facts now, to be read again after a while, and sooner while the
    /// tablet looks for Wi-Fi.
    fn take() -> Self {
        let link = network::link();
        let tick = match link {
            Link::Airplane | Link::Online => TICK,
            Link::Offline => TOCK,
        };
        Self {
            battery: battery::level(),
            charge: battery::charge(),
            stale: Instant::now() + tick,
            now: clock::now(),
            link,
        }
    }
}

/* Utilities for App: navigation */

impl App {
    /// Fills the shown settings pane with what it shows from elsewhere:
    /// the server's tiers for Agent, the store's footprint for Storage.
    fn fill(&mut self) {
        if let Some(since) = self.settings.asking() {
            self.ports
                .query(Query::Tiers(since));
        }
        if self.settings.measuring() {
            let footprint = self.ports.footprint();
            self.settings.measured(footprint);
        }
        self.count();
    }

    /// Counts again what waits to be sent, if the Server pane is the one
    /// chosen: the count has the store read every entry, so it is asked
    /// for only as the pane shows.
    fn count(&mut self) {
        if self.settings.counting() {
            let waiting = self.ports.waiting();
            self.settings
                .server()
                .waiting(waiting);
        }
    }

    fn go(&mut self, view: View) -> Damage {
        if matches!(view, View::Library | View::Settings) {
            self.leave(Some(self.settings.thumbs()));
        }
        self.settings.server().leave();
        self.desk.settle();
        self.shelf.settle();
        self.quick = false;
        match view {
            View::Library => {
                let thumbs = self.settings.thumbs();
                self.shelf
                    .fill(&self.ports, self.size, thumbs);
            },
            View::Settings => {
                self.readings = Readings::take();
                self.settings.open();
                self.fill();
            },
            View::Note => {
                let doc = self.desk.doc();
                self.worn = doc.and_then(|doc| self.settings.worn(doc));
                self.dress();
                self.desk.show(&self.ports);
            },
            View::Picker => {},
        }
        self.view = view;
        Some((self.area(), Class::Page))
    }

    fn blank(&mut self) -> Damage {
        self.leave(Some(self.settings.thumbs()));
        self.desk.blank();
        self.go(View::Note)
    }

    fn session(&mut self) -> Damage {
        self.leave(Some(self.settings.thumbs()));
        self.desk
            .session(self.size.0, &self.ports);
        self.go(View::Note)
    }

    /// Goes to `to`: opens its document unless it is open, shows the
    /// version it names, if any, read-only, and brings its region into
    /// view. What it needs is gathered first: if the version cannot be
    /// read, the reader stays where they are.
    fn open(&mut self, to: Location) -> Damage {
        let version = match to.version {
            Some(head) => Some((head, self.ports.version(head)?)),
            None => None,
        };
        let here = self.view == View::Note && self.desk.doc() == Some(to.doc);
        let damage = match here {
            true => (self.area(), Class::Page),
            false => self.load(to.doc)?,
        };
        self.desk
            .recall(version, &self.ports, self.size);
        if let Some(region) = to.region {
            self.desk
                .bring(region, &self.ports, self.size);
        }
        Some(damage)
    }

    /// Shows the version `origin` names of a document that is gone, at the
    /// region it names; nothing if the document is still there or the
    /// version cannot be read.
    fn ghost(&mut self, origin: &Origin) -> Damage {
        if self
            .shelf
            .filed(origin.path.doc)
            .is_some()
        {
            return None;
        }
        let version = self
            .ports
            .version(origin.version.head)?;
        let paper = Paper::of(&version, &self.ports)?;
        self.leave(Some(self.settings.thumbs()));
        let pages = (paper, self.size.0);
        self.desk
            .ghost(origin, version, pages);
        let damage = self.go(View::Note);
        if let Some(region) = Location::from(origin).region {
            self.desk
                .bring(region, &self.ports, self.size);
        }
        damage
    }

    /// Leaves the open note and opens `doc`, hidden or not, as links lead
    /// to hidden documents too.
    fn load(&mut self, doc: DocID) -> Damage {
        self.shelf.filed(doc)?;
        let loaded = self.ports.load(doc)?;
        let paper = Paper::of(&loaded.doc, &self.ports)?;
        self.leave(Some(self.settings.thumbs()));
        let meta = self.shelf.filed(doc)?;
        let (width, open) = (self.size.0, self.settings.opens());
        let meta = self
            .desk
            .open(doc, meta, loaded, paper, width, open);
        self.desk
            .arrive(self.shelf.arrivals(doc));
        let changes = vec![
            Change::Opened(meta.opened),
            Change::Links(meta.links.clone()),
        ];
        self.shelf.file(doc, meta, None);
        self.ports.change(doc, changes);
        self.go(View::Note)
    }

    /// Deletes for good what the library deleted, and lets go of what the
    /// buffer took from it.
    fn forget(&mut self) {
        let gone = self.shelf.forget(&self.ports);
        self.desk
            .forget(&gone, &self.ports);
        let undressed = self.settings.undress(&gone);
        undressed
            .into_iter()
            .for_each(|profile| self.ports.profile(profile));
    }

    /// Leaves the open note, if any, filing it with a preview showing what
    /// `thumbs` says, or none.
    fn leave(&mut self, thumbs: Option<Open>) {
        let doc = self.desk.doc();
        let spared = doc.is_some_and(|doc| self.shelf.spares(doc));
        let thumbs = thumbs.filter(|_| !spared);
        self.ports
            .covering(doc.filter(|_| thumbs.is_some()));
        let left = self
            .desk
            .leave(&self.ports, self.size, thumbs);
        self.ports.covering(None);
        if let Some((doc, meta, picture)) = left {
            let changes = meta
                .last
                .map(Change::Left)
                .into_iter()
                .chain([Change::Links(meta.links.clone())])
                .collect();
            self.shelf.file(doc, meta, picture);
            self.ports.change(doc, changes);
        }
    }
}

/* Utilities for App: steps */

impl App {
    /// Takes in `reports`, one batch: what each changes, then the session's
    /// turns arranged anew, the note's edits journaled, and the frame
    /// shown.
    fn step(&mut self, reports: impl IntoIterator<Item = Report>) {
        let mut damage: Vec<(Area, Class)> = reports
            .into_iter()
            .filter_map(|report| self.report(report))
            .collect();
        damage.extend(self.desk.arrange());
        self.desk.save(&self.ports);
        if self.view == View::Note {
            self.wear();
        }
        self.frame(damage);
    }
}

/* Utilities for App: frames */

impl App {
    fn frame(&mut self, content: Vec<(Area, Class)>) {
        if self.view == View::Note {
            self.desk
                .prepare(self.area(), &self.ports);
        }
        let scene = self.view();
        let chrome = scene
            .diff(&self.scene)
            .into_iter()
            .map(|area| (area, Class::Ui));
        let screen = self.area();
        let damage = content
            .into_iter()
            .chain(chrome)
            .filter(|(_, class)| !self.covered() || *class != Class::Mark)
            .map(|(area, class)| (area.clip(screen), class))
            .collect();
        self.scene = scene;
        let strips: Vec<Strip> = paint::merge(damage)
            .into_iter()
            .map(|(area, class)| self.strip(area, class))
            .collect();
        if strips.is_empty() {
            return;
        }
        let holes = self.scene.holes().to_vec();
        self.ports
            .show(Cmd::Frame { strips, holes });
    }

    fn view(&self) -> Scene<Id> {
        let mut scene = Scene::new();
        let size = self.size;
        if self.asleep.is_some() {
            asleep::view(&mut scene, Id::Asleep, size);
            return scene;
        }
        if let Some(lock) = &self.lock {
            lock.view(&mut scene, size);
            return scene;
        }
        match self.view {
            View::Settings => {
                let facts = self.facts();
                self.settings
                    .view(&mut scene, size, &facts);
            },
            View::Library => self.shelf.view(&mut scene, size),
            View::Picker => picker::view(&mut scene, size),
            View::Note => self.desk.view(&mut scene, size),
        }
        let icon = match self.readings.link {
            Link::Airplane => Icon::Airplane,
            Link::Offline => Icon::Offline,
            Link::Online => Icon::Network,
        };
        let status = (icon, self.readings.battery);
        widget::status(&mut scene, Id::Status, size.0, status);
        if self.quick {
            quick::view(&mut scene, size, &self.facts());
        }
        scene
    }

    fn facts(&self) -> Facts {
        Facts {
            clock: self.settings.clock(),
            battery: self.readings.battery,
            charge: self.readings.charge,
            link: self.readings.link,
            now: self.readings.now,
            locked: self.settings.locked().is_some(),
            guarded: self.guard.code.is_some(),
            lamp: self.settings.lamp(),
        }
    }

    fn strip(&self, area: Area, class: Class) -> Strip {
        let mut strip = Strip::new(area, class);
        if self.view == View::Note && !self.covered() {
            self.desk.paint(&mut strip);
        }
        strip.draw(&self.scene);
        strip
    }

    fn area(&self) -> Area {
        Area::sized(0, 0, self.size.0, self.size.1)
    }
}

fn exit(report: &Report) -> bool {
    match report {
        Report::Input(Event::Fingers(n)) => *n >= FINGERS,
        Report::Input(Event::Leave) | Report::Quit => true,
        _ => false,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::meta::Root;
    use stepanova_core::shelves::Filter;

    use crate::canvas::reading::Reading;
    use stepanova_core::session;
    use stepanova_core::session::Answer;
    use stepanova_core::session::Stage;
    use stepanova_core::session::Turn;

    use crate::store::docs::Task;

    use stepanova_core::path::Path;
    use stepanova_core::path::Selector;
    use stepanova_core::portal::Stamped;

    use stepanova_core::glyph::Stroke;

    use crate::reader::worker::Done;

    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::Pdf;

    use crate::reader::pdf::Book;
    use crate::reader::pdf::Bytes;
    use crate::reader::pdf::test::letter;
    use crate::reader::worker::Job;
    use crate::store::docs::Loaded;

    use stepanova_core::codec::Ext;

    use stepanova_core::version::Stamp;

    use crate::os::clock::stamp;
    use crate::store::docs::Store;

    use crate::ports::Input;

    use crate::canvas::desk::test::commands;

    use std::env;
    use std::fs;
    use std::path::PathBuf;
    use std::process;
    use std::sync::Arc;
    use std::sync::mpsc::channel;
    use std::thread;

    use stepanova_core::version::Bump;

    use crate::canvas::panels::Item;
    use crate::canvas::panels::Tool;
    use crate::ui::ink::Ink;
    use crate::ui::ink::Mark;
    use crate::ui::ink::Nib;
    use crate::ui::ink::Width;
    use crate::ui::keyboard::Key;
    use crate::ui::scene::Look;
    use crate::ui::scene::Node;
    use crate::ui::viewport::Viewport;
    use crate::ui::widget::Edge;
    use stepanova_core::color::Color;

    use stepanova_core::digest::digest;
    use stepanova_core::glyph::GlyphID;

    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    const THUMB: Point = Point { x: 200, y: 300 };
    const BLANK: Point = Point { x: 200, y: 500 };
    const UNDO: Point = Point { x: 1191, y: 33 };
    const PEN: Point = Point { x: 33, y: 1002 };

    fn app() -> (App, Receiver<Input>, Receiver<Task>) {
        let (tx, rx) = channel();
        let (store, tasks) = channel();
        let mut app = App::new(
            Ports::new(tx, store, channel().0),
            (1620, 2160),
            Vec::new(),
            Profile::default(),
        );
        app.readings.battery = Some(82);
        app.frame(vec![(app.area(), Class::Page)]);
        (app, rx, tasks)
    }

    fn find(app: &App, id: Id) -> Option<Point> {
        app.scene.find(id)
    }

    /// The first forward tab on view.
    fn forward(app: &App) -> Id {
        app.scene
            .nodes()
            .iter()
            .find(|node| matches!(node.id, Id::Canvas(desk::Id::Forward(_))))
            .map(|node| node.id)
            .expect("a forward tab")
    }

    /// An app on a real store, in a fresh directory named for `name`.
    fn stored(name: &str) -> (App, PathBuf) {
        let dir = env::temp_dir().join(format!("app-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let (tasks, inbox) = channel();
        thread::spawn(move || store.run(inbox));
        let ports = Ports::new(channel().0, tasks, channel().0);
        let mut app = App::new(
            ports,
            (1620, 2160),
            Vec::new(),
            Profile::default(),
        );
        app.frame(vec![(app.area(), Class::Page)]);
        (app, dir)
    }

    fn stroke() -> Stroke {
        let mark = Mark::ink(Width::Medium, Color::Black);
        let mut ink = Ink::new(mark, Viewport::default());
        ink.push(Point::new(500, 500), 100);
        ink.push(Point::new(700, 520), 100);
        ink.glyph().unwrap()
    }

    fn act(app: &mut App, report: Report) {
        app.step([report]);
    }

    /// A swipe in from the edge on `side`, across the screen's middle.
    fn swiped(side: Side) -> Report {
        let path = match side {
            Side::Left => [Point::new(10, 1000), Point::new(600, 1000)],
            Side::Right => [Point::new(1610, 1000), Point::new(1000, 1000)],
        };
        Event::Swipe(side, path).into()
    }

    fn note() -> (App, Receiver<Input>, Receiver<Task>) {
        let (mut app, rx, tasks) = app();
        act(&mut app, swiped(Side::Right));
        act(&mut app, Report::Tap(BLANK));
        while rx.try_recv().is_ok() {}
        (app, rx, tasks)
    }

    fn library() -> (App, Receiver<Task>) {
        let (mut app, _rx, tasks) = note();
        act(&mut app, Report::Stroke(1, stroke()));
        act(&mut app, swiped(Side::Left));
        while tasks.try_recv().is_ok() {}
        (app, tasks)
    }

    /// Taps widget `id`, which must show.
    fn touch(app: &mut App, id: impl Into<Id>) {
        let id = id.into();
        let at = app.scene.find(id);
        let at = at.unwrap_or_else(|| panic!("{id:?} does not show"));
        act(app, Report::Tap(at));
    }

    /// What became of the outline over the panel since this was last asked.
    fn outlines(rx: &Receiver<Input>) -> Vec<Outline> {
        rx.try_iter()
            .filter_map(|input| match input {
                Input::Cmd(Cmd::Outline(outline)) => Some(outline),
                _ => None,
            })
            .collect()
    }

    /// Whether the panels of the note on view are being edited.
    fn arranging(app: &App) -> bool {
        app.scene
            .find(Id::from(editor::Id::Card))
            .is_some()
    }

    /// The item first on the left of the note on view, once it is drawn.
    fn first(app: &App) -> Option<Id> {
        let nodes = app.scene.nodes();
        let on = |node: &&Node<Id>| {
            let at = node.area.bounds();
            at.is_some_and(|(x, y, ..)| (0..20).contains(&x) && y > 900)
        };
        nodes
            .iter()
            .filter(on)
            .map(|node| node.id)
            .find(|id| {
                matches!(
                    id,
                    Id::Canvas(desk::Id::Panel(panels::Id::Tool(_)))
                )
            })
    }

    #[test]
    fn a_held_touch_is_a_tap_but_on_a_panel_where_it_edits_them() {
        let (mut app, _rx, _tasks) = app();
        act(&mut app, swiped(Side::Right));
        assert_eq!(app.view, View::Picker);
        act(&mut app, Event::Press(BLANK).into());
        assert_eq!(app.view, View::Note, "a held Blank opens a note");
        act(&mut app, Event::Press(UNDO).into());
        assert!(arranging(&app), "even with nothing written");
        touch(&mut app, editor::Id::Close);
        assert!(!arranging(&app));
    }

    #[test]
    fn what_is_arranged_in_a_note_is_worn_by_every_note_at_once() {
        let (mut app, _rx, tasks) = note();
        act(&mut app, Event::Press(UNDO).into());
        let lasso = Tool::Lasso;
        touch(&mut app, editor::Id::Item(Item::Tool(lasso)));
        touch(&mut app, panels::Id::Place(Edge::Left, 0));
        let kept = tasks
            .try_iter()
            .any(|task| matches!(task, Task::Profile(_)));
        assert!(kept, "kept as it is made");
        act(&mut app, swiped(Side::Left));
        act(&mut app, swiped(Side::Right));
        act(&mut app, Report::Tap(BLANK));
        assert!(!arranging(&app), "the editor stays with its note");
        let lasso = Some(Id::from(panels::Id::Tool(lasso)));
        assert_eq!(first(&app), lasso, "another note wears it");
    }

    #[test]
    fn a_preset_is_for_the_note_that_wears_it_even_before_it_is_written_in() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Event::Press(UNDO).into());
        touch(&mut app, editor::Id::New);
        let pen = editor::Id::Item(Item::Tool(Tool::Pen));
        touch(&mut app, pen);
        touch(&mut app, pen);
        touch(&mut app, editor::Id::Close);
        act(&mut app, Report::Stroke(1, stroke()));
        let doc = app.desk.doc().expect("written in");
        assert_eq!(app.settings.worn(doc), Some(1));
        let pen = Some(Id::from(panels::Id::Tool(Tool::Pen)));
        assert_ne!(first(&app), pen, "without its pen");
        act(&mut app, swiped(Side::Left));
        act(&mut app, swiped(Side::Right));
        act(&mut app, Report::Tap(BLANK));
        assert_eq!(first(&app), pen, "others have theirs");
    }

    #[test]
    fn a_panel_held_by_its_grip_is_dragged_or_let_go_of_to_be_edited() {
        let (mut app, rx, _tasks) = note();
        let grip = Id::from(panels::Id::Grip(Edge::Left));
        let from = app
            .scene
            .find(grip)
            .expect("the markup grip");
        let to = Point::new(1600, 1000);
        act(&mut app, Event::Press(from).into());
        act(&mut app, Event::Dragging { from, to }.into());
        let shown = outlines(&rx);
        let [Outline::Round(held), Outline::Round(over)] = shown[..] else {
            panic!("where it is, then where it would dock: {shown:?}");
        };
        assert!(held.bounds().unwrap().0 < 0, "on the left");
        assert!(over.bounds().unwrap().2 >= 1619, "on the right");
        act(
            &mut app,
            Event::Swipe(Side::Left, [from, to]).into(),
        );
        assert_eq!(outlines(&rx), [Outline::Clear]);
        assert_eq!(app.view, View::Note, "no swipe to the library");
        assert!(!arranging(&app));
        let grip = Id::from(panels::Id::Grip(Edge::Right));
        let at = app
            .scene
            .find(grip)
            .expect("docked on the right");
        act(&mut app, Event::Press(at).into());
        act(&mut app, Event::Fingers(0).into());
        assert!(arranging(&app), "let go of where it was");
        act(
            &mut app,
            Event::Drag { from: at, to: from }.into(),
        );
        let grip = Id::from(panels::Id::Grip(Edge::Left));
        assert!(
            app.scene.find(grip).is_some(),
            "docks while edited too"
        );
        assert!(arranging(&app));
    }

    #[test]
    fn holding_blank_space_arranges_the_library_for_good() {
        let (mut app, tasks) = library();
        let blank = Point::new(1200, 1900);
        act(&mut app, Event::Press(blank).into());
        let add = arrange::Id::Divide(1, true);
        touch(&mut app, add);
        touch(
            &mut app,
            arrange::Id::Filter(3, Filter::Kind(Root::Pdf)),
        );
        let kept = tasks
            .try_iter()
            .filter_map(|task| match task {
                Task::Profile(mut profile) => {
                    let section = profile.shelves.section(3)?;
                    Some(section.filter)
                },
                _ => None,
            })
            .last();
        assert_eq!(
            kept,
            Some(Filter::Kind(Root::Pdf)),
            "as it is made"
        );
        touch(&mut app, arrange::Id::Done);
        let find = |app: &App, id: arrange::Id| app.scene.find(id.into());
        assert!(find(&app, arrange::Id::Done).is_none());
        let titled = Point::new(200, 80);
        act(&mut app, Event::Press(titled).into());
        assert!(
            find(&app, arrange::Id::Done).is_some(),
            "or its title"
        );
        act(&mut app, swiped(Side::Left));
        act(&mut app, swiped(Side::Right));
        assert_eq!(app.view, View::Library);
        assert!(
            find(&app, arrange::Id::Done).is_none(),
            "left with it"
        );
        let note = Point::new(200, 400);
        let there = app.hit(note);
        let doc = Id::Library(shelf::Id::Grid(grid::Id::Blank));
        assert!(
            there.is_some() && there != Some(doc),
            "a document"
        );
    }

    #[test]
    fn the_screen_turns_as_the_tablet_is_held_unless_it_is_locked() {
        let (mut app, rx, tasks) = note();
        act(&mut app, Report::Stroke(1, stroke()));
        while rx.try_recv().is_ok() {}
        act(&mut app, Event::Turn(Facing::Right).into());
        assert_eq!(app.size, (2160, 1620), "laid out wide");
        let told = rx
            .try_iter()
            .find_map(|input| match input {
                Input::Cmd(Cmd::Turn(turn)) => Some(turn),
                _ => None,
            });
        assert_eq!(told, Some(Facing::Right));
        let undo = Id::from(panels::Id::Undo);
        let at = app.scene.find(undo).expect("Undo");
        let on = Facing::Right.panel(at, app.panel);
        act(&mut app, Event::Tap(on).into());
        assert_eq!(app.desk.len(), 0, "taps land where they are seen");
        let lock = quick::Id::Tile(quick::Tile::Rotation);
        app.settle(lock);
        act(&mut app, Event::Turn(Facing::Up).into());
        assert_eq!(app.size, (2160, 1620), "locked as it was");
        let kept = tasks
            .try_iter()
            .find_map(|task| match task {
                Task::Profile(profile) => profile.settings.locked,
                _ => None,
            });
        assert_eq!(kept, Some(1), "for the next time too");
        app.settle(lock);
        assert_eq!(
            app.size,
            (1620, 2160),
            "unlocked, it follows at once"
        );
    }

    #[test]
    fn left_alone_the_tablet_sleeps_unless_it_never_does() {
        let (mut app, _rx, _tasks) = note();
        let long = Duration::from_secs(21 * 60);
        let Some(then) = Instant::now().checked_sub(long) else {
            return;
        };
        app.used = then;
        app.settings.idle(0);
        app.due();
        assert!(app.asleep.is_none(), "never");
        app.settings.idle(20);
        act(&mut app, Report::Stroke(1, stroke()));
        app.due();
        assert!(app.asleep.is_none(), "written in just now");
        app.used = then;
        app.due();
        assert!(app.asleep.is_some());
        act(&mut app, Event::Wake.into());
        app.due();
        assert!(app.asleep.is_none(), "awake, it is not alone");
    }

    #[test]
    fn with_a_passcode_waking_asks_for_it_and_nothing_goes_round_it() {
        let (mut app, _rx, tasks) = note();
        act(&mut app, Report::Stroke(1, stroke()));
        app.ask(Aim::Change);
        app.frame(Vec::new());
        let typed = |app: &mut App, code: &str| {
            code.bytes().for_each(|byte| {
                let digit = Id::Lock(lock::Id::Digit(byte - b'0'));
                let at = app
                    .scene
                    .find(digit)
                    .expect("the pad");
                act(app, Report::Tap(at));
            });
        };
        typed(&mut app, "0417");
        typed(&mut app, "0417");
        let undo = Id::from(panels::Id::Undo);
        assert!(app.scene.find(undo).is_some(), "set, and back");
        let kept = tasks
            .try_iter()
            .any(|task| matches!(task, Task::Passcode(Some(_))));
        assert!(kept);
        act(&mut app, Event::Power.into());
        act(&mut app, Event::Wake.into());
        assert!(
            app.scene.find(undo).is_none(),
            "awake, and locked"
        );
        typed(&mut app, "0000");
        act(&mut app, swiped(Side::Left));
        act(&mut app, Event::Tap(UNDO).into());
        assert_eq!((app.view, app.desk.len()), (View::Note, 1));
        assert!(app.scene.find(undo).is_none());
        let hand = Report::Input(Event::Fingers(FINGERS));
        assert!(
            exit(&hand) && !app.exits(&hand),
            "nor a hand on it"
        );
        act(&mut app, Event::Power.into());
        act(&mut app, Event::Power.into());
        typed(&mut app, "0417");
        assert!(app.scene.find(undo).is_some(), "let in");
        takeover::seal(false);
    }

    #[test]
    fn asleep_the_tablet_hides_all_and_wakes_where_it_was() {
        let (mut app, rx, _tasks) = note();
        act(&mut app, Report::Stroke(1, stroke()));
        let undo = Id::from(panels::Id::Undo);
        assert!(app.scene.find(undo).is_some());
        act(&mut app, Event::Power.into());
        assert!(
            app.scene.find(undo).is_none(),
            "a screen of its own"
        );
        while rx.try_recv().is_ok() {}
        act(&mut app, Event::Tap(UNDO).into());
        act(&mut app, Report::Tap(UNDO));
        act(&mut app, swiped(Side::Left));
        assert_eq!(app.desk.len(), 1, "nothing is worked");
        assert!(rx.try_recv().is_err(), "nor drawn");
        act(&mut app, Event::Power.into());
        assert!(app.scene.find(undo).is_some());
        assert_eq!((app.view, app.desk.len()), (View::Note, 1));
        [Event::Cover(false), Event::Wake]
            .into_iter()
            .for_each(|wakes| {
                act(&mut app, Event::Cover(true).into());
                assert!(app.asleep.is_some());
                act(&mut app, wakes.into());
                assert!(app.asleep.is_none(), "{wakes:?}");
            });
    }

    #[test]
    fn a_dab_beside_the_pen_works_buttons_and_never_the_page() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Report::Stroke(1, stroke()));
        act(&mut app, Event::Dab(Point::new(800, 1500)).into());
        assert_eq!(app.desk.len(), 1);
        act(&mut app, Event::Dab(UNDO).into());
        assert_eq!(app.desk.len(), 0, "undone by the other hand");
        let grip = Id::from(panels::Id::Grip(Edge::Left));
        let grip = app
            .scene
            .find(grip)
            .expect("a grip");
        act(&mut app, Event::Dab(grip).into());
        let still = Id::from(panels::Id::Tool(Tool::Pen));
        assert!(
            app.scene.find(still).is_some(),
            "nothing else answers"
        );
    }

    #[test]
    fn a_blank_note_comes_from_the_picker() {
        let (mut app, _rx, _tasks) = app();
        assert_eq!(app.view, View::Library);
        act(&mut app, swiped(Side::Right));
        assert_eq!(app.view, View::Picker);
        act(&mut app, Report::Tap(BLANK));
        assert_eq!(app.view, View::Note);
        assert_eq!(app.desk.len(), 0);
    }

    #[test]
    fn an_untouched_note_never_reaches_the_library() {
        let (mut app, _rx, tasks) = note();
        act(&mut app, swiped(Side::Left));
        assert_eq!(app.view, View::Library);
        assert!(app.shelf.shown() == 0);
        assert!(tasks.try_recv().is_err());
    }

    #[test]
    fn a_left_note_joins_the_library() {
        let (app, _tasks) = library();
        assert_eq!(app.view, View::Library);
        assert!(app.shelf.shown() == 1);
    }

    #[test]
    fn a_left_note_hidden_in_the_library_stays_hidden() {
        let (mut app, _tasks) = library();
        act(&mut app, Event::Press(THUMB).into());
        let hide = select::Id::Toggle(select::Action::Hide);
        app.shelf.choose(hide, &app.ports);
        app.shelf
            .choose(select::Id::Done, &app.ports);
        act(&mut app, swiped(Side::Right));
        act(&mut app, Report::Tap(BLANK));
        assert!(app.shelf.shown() == 0);
    }

    #[test]
    fn ink_that_lands_after_leaving_a_note_is_refused() {
        let (mut app, _tasks) = library();
        let (_, tasks) = {
            let (store, tasks) = channel();
            app.ports = Ports::new(channel().0, store, channel().0);
            ((), tasks)
        };
        act(&mut app, Report::Stroke(2, stroke()));
        act(&mut app, Report::Erase(Point::new(600, 510)));
        act(&mut app, swiped(Side::Right));
        assert!(
            tasks
                .try_iter()
                .all(|t| !matches!(t, Task::Create { .. }))
        );
    }

    #[test]
    fn leaving_a_note_through_settings_files_it() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Report::Stroke(1, stroke()));
        act(&mut app, Report::Tap(Point::new(1575, 31)));
        act(&mut app, Report::Tap(Point::new(1000, 1280)));
        assert_eq!(app.view, View::Settings);
        act(&mut app, Report::Tap(Point::new(1552, 84)));
        assert_eq!(app.view, View::Settings, "no close button");
        act(&mut app, swiped(Side::Right));
        assert_eq!(app.view, View::Library);
        assert!(app.shelf.shown() == 1);
    }

    #[test]
    fn leaving_a_note_through_the_picker_and_settings_files_it() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Report::Stroke(1, stroke()));
        act(&mut app, swiped(Side::Right));
        assert_eq!(app.view, View::Picker);
        act(&mut app, Report::Tap(Point::new(1575, 31)));
        act(&mut app, Report::Tap(Point::new(1000, 1280)));
        assert_eq!(app.view, View::Settings);
        assert_eq!(app.shelf.shown(), 1);
    }

    /// The library of `count` notes, "Note 0" opened last, framed once.
    fn shelved(count: u8) -> App {
        let now = stamp();
        let catalog: Vec<(DocID, Meta)> = (0..count)
            .map(|n| {
                let meta = Meta {
                    opened: Stamp(now.0 - i64::from(n)),
                    title: format!("Note {n}"),
                    ext: Ext::default(),
                    synced: None,
                    root: Root::Canvas,
                    links: Vec::new(),
                    mints: Vec::new(),
                    hidden: false,
                    locked: false,
                    created: now,
                    pages: None,
                    last: None,
                };
                (DocID::new([n; 16]), meta)
            })
            .collect();
        let (tx, _rx) = channel();
        let ports = Ports::new(tx, channel().0, channel().0);
        let mut app =
            App::new(ports, (1620, 2160), catalog, Profile::default());
        app.frame(vec![(app.area(), Class::Page)]);
        app
    }

    #[test]
    fn versions_mint_show_past_ones_read_only_and_fork_them() {
        let (mut app, dir) = stored("versions");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        let note = app.desk.doc().unwrap();
        let tap = |app: &mut App, id: Id| {
            let at = find(app, id).unwrap_or_else(|| panic!("{id:?}"));
            act(app, Report::Tap(at));
        };
        let version = |id: versions::Id| Id::from(id);
        tap(&mut app, Id::from(panels::Id::Version));
        assert!(find(&app, version(versions::Id::Working)).is_some());
        tap(&mut app, version(versions::Id::Bump(Bump::Minor)));
        assert!(
            find(&app, version(versions::Id::Working)).is_none(),
            "nothing changed since 0.1.0"
        );
        tap(&mut app, version(versions::Id::Close));
        act(&mut app, Report::Stroke(2, stroke()));
        tap(&mut app, Id::from(panels::Id::Undo));
        tap(&mut app, Id::from(panels::Id::Version));
        assert!(
            find(&app, version(versions::Id::Working)).is_none(),
            "an edit undone changes nothing"
        );
        tap(&mut app, version(versions::Id::Close));
        act(&mut app, Report::Stroke(3, stroke()));
        assert_eq!(app.desk.len(), 2);
        tap(&mut app, Id::from(panels::Id::Version));
        tap(&mut app, version(versions::Id::Version(0)));
        tap(&mut app, version(versions::Id::Close));
        act(&mut app, Report::Stroke(4, stroke()));
        assert_eq!(app.desk.len(), 2, "a past version takes no ink");
        assert!(find(&app, Id::from(panels::Id::Undo)).is_none());
        tap(&mut app, Id::from(panels::Id::Version));
        tap(&mut app, version(versions::Id::Fork));
        let fork = app.desk.doc().unwrap();
        assert_ne!(fork, note);
        assert_eq!(app.desk.len(), 1, "the fork holds version 0.1.0");
        let entry = app.shelf.filed(note).unwrap();
        assert_eq!(
            entry.mints.len(),
            1,
            "the version is in the catalog"
        );
        assert_eq!(entry.mints[0].number.to_string(), "0.1.0");
        drop(app);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn turning_screens_lets_go_of_undo() {
        let mut app = shelved(3);
        let tap = |app: &mut App, id: Id, held: bool| {
            let at = find(app, id).unwrap_or_else(|| panic!("{id:?}"));
            let report = match held {
                true => Event::Press(at).into(),
                false => Report::Tap(at),
            };
            act(app, report);
        };
        let first = Id::from(grid::Id::Doc(DocID::new([0; 16])));
        tap(&mut app, first, true);
        let hide = select::Id::Toggle(select::Action::Hide);
        tap(&mut app, Id::from(hide), false);
        tap(&mut app, Id::from(select::Id::Done), false);
        assert!(app.shelf.undoable());
        let right = Event::Drag {
            from: Point::new(400, 1000),
            to: Point::new(1200, 1080),
        };
        act(&mut app, right.into());
        assert!(!app.shelf.undoable(), "Undo is let go");
        let undo = Id::from(select::Id::Undo);
        assert!(
            find(&app, undo).is_none(),
            "and nothing covers the keys"
        );
        let left = Event::Drag {
            from: Point::new(1200, 1000),
            to: Point::new(400, 1080),
        };
        act(&mut app, left.into());
        let second = Id::from(grid::Id::Doc(DocID::new([1; 16])));
        assert!(find(&app, second).is_some(), "back on the grid");
    }

    #[test]
    fn a_lasso_chooses_strokes_and_delete_removes_them() {
        let (mut app, _rx, _tasks) = app();
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        let tap = |app: &mut App, id: Id| {
            let at = find(app, id).unwrap_or_else(|| panic!("{id:?}"));
            act(app, Report::Tap(at));
        };
        tap(
            &mut app,
            Id::from(panels::Id::Tool(panels::Tool::Lasso)),
        );
        let mark = Mark::ink(Width::Thin, Color::Black);
        let mut lasso = Ink::new(mark, Viewport::default());
        [
            (450, 450),
            (760, 450),
            (760, 580),
            (450, 580),
            (450, 460),
        ]
        .into_iter()
        .for_each(|(x, y)| {
            lasso.push(Point::new(x, y), 100);
        });
        act(
            &mut app,
            Report::Stroke(2, lasso.glyph().unwrap()),
        );
        assert_eq!(app.desk.len(), 1, "a lasso writes nothing");
        tap(&mut app, Id::from(Act::Delete));
        assert_eq!(app.desk.len(), 0, "what it chose is deleted");
        assert!(find(&app, Id::from(Act::Delete)).is_none());
        tap(&mut app, Id::from(panels::Id::Undo));
        assert_eq!(app.desk.len(), 1, "and undone in one step");
    }

    #[test]
    fn a_copy_pastes_as_a_portal_and_the_pen_goes_back() {
        let (mut app, dir) = stored("paste");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        let tap = |app: &mut App, id: Id| {
            let at = find(app, id).unwrap_or_else(|| panic!("{id:?}"));
            act(app, Report::Tap(at));
        };
        tap(
            &mut app,
            Id::from(panels::Id::Tool(panels::Tool::Lasso)),
        );
        let mark = Mark::ink(Width::Thin, Color::Black);
        let mut lasso = Ink::new(mark, Viewport::default());
        [
            (450, 450),
            (760, 450),
            (760, 580),
            (450, 580),
            (450, 460),
        ]
        .into_iter()
        .for_each(|(x, y)| {
            lasso.push(Point::new(x, y), 100);
        });
        act(
            &mut app,
            Report::Stroke(2, lasso.glyph().unwrap()),
        );
        tap(&mut app, Id::from(Act::Copy));
        assert!(
            app.desk.due().is_none(),
            "a copy leaves nothing to wait for"
        );
        tap(
            &mut app,
            Id::from(panels::Id::Tool(panels::Tool::Paste)),
        );
        let entry = Id::from(panels::Id::Entry(0));
        assert!(
            find(&app, entry).is_some(),
            "the paste tool lists the copy"
        );
        let mut touch = Ink::new(mark, Viewport::default());
        touch.push(Point::new(500, 1200), 100);
        act(
            &mut app,
            Report::Stroke(3, touch.glyph().unwrap()),
        );
        assert_eq!(
            app.desk.len(),
            2,
            "the stroke and its copy, unframed"
        );
        let lasso = Id::from(panels::Id::Tool(panels::Tool::Lasso));
        let held = app
            .scene
            .nodes()
            .iter()
            .any(|node| {
                node.id == lasso && matches!(node.look, Look::Fill { .. })
            });
        assert!(held, "the pen goes back to the lasso");
        drop(app);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_link_leads_back_to_its_version_and_the_source_on_to_it() {
        let (mut app, dir) = stored("follow");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        let tap = |app: &mut App, id: Id| {
            let at = find(app, id).unwrap_or_else(|| panic!("{id:?}"));
            act(app, Report::Tap(at));
        };
        tap(
            &mut app,
            Id::from(panels::Id::Tool(panels::Tool::Lasso)),
        );
        let mark = Mark::ink(Width::Thin, Color::Black);
        let mut lasso = Ink::new(mark, Viewport::default());
        [
            (450, 450),
            (760, 450),
            (760, 580),
            (450, 580),
            (450, 460),
        ]
        .into_iter()
        .for_each(|(x, y)| {
            lasso.push(Point::new(x, y), 100);
        });
        act(
            &mut app,
            Report::Stroke(2, lasso.glyph().unwrap()),
        );
        tap(&mut app, Id::from(Act::Link));
        tap(
            &mut app,
            Id::from(panels::Id::Tool(panels::Tool::Paste)),
        );
        let mut touch = Ink::new(mark, Viewport::default());
        touch.push(Point::new(500, 1200), 100);
        act(
            &mut app,
            Report::Stroke(3, touch.glyph().unwrap()),
        );
        let back = app
            .scene
            .nodes()
            .iter()
            .find(|node| matches!(node.id, Id::Canvas(desk::Id::Back(_))))
            .map(|node| node.id)
            .expect("a link shows its tab");
        assert!(find(&app, Id::from(panels::Id::Undo)).is_some());
        tap(&mut app, back);
        assert_eq!(app.view, View::Note);
        assert!(
            find(&app, Id::from(panels::Id::Undo)).is_none(),
            "the source opens as it was linked, read-only"
        );
        let on = forward(&app);
        assert!(
            find(&app, on).is_some(),
            "the source leads on to its link"
        );
        tap(&mut app, on);
        assert!(
            find(&app, Id::from(panels::Id::Undo)).is_some(),
            "back to the working copy, where the link sits"
        );
        drop(app);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_region_linked_twice_lists_both_and_goes_to_either() {
        let (mut app, dir) = stored("relinked");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        let tap = |app: &mut App, id: Id| {
            let at = find(app, id).unwrap_or_else(|| panic!("{id:?}"));
            act(app, Report::Tap(at));
        };
        let lasso = Id::from(panels::Id::Tool(panels::Tool::Lasso));
        let paste = Id::from(panels::Id::Tool(panels::Tool::Paste));
        tap(&mut app, lasso);
        let mark = Mark::ink(Width::Thin, Color::Black);
        let mut loop_ = Ink::new(mark, Viewport::default());
        [
            (450, 450),
            (760, 450),
            (760, 580),
            (450, 580),
            (450, 460),
        ]
        .into_iter()
        .for_each(|(x, y)| {
            loop_.push(Point::new(x, y), 100);
        });
        act(
            &mut app,
            Report::Stroke(2, loop_.glyph().unwrap()),
        );
        tap(&mut app, Id::from(Act::Link));
        [(3, 1200), (4, 1600)]
            .into_iter()
            .for_each(|(seq, y)| {
                tap(&mut app, paste);
                let mut touch = Ink::new(mark, Viewport::default());
                touch.push(Point::new(500, y), 100);
                act(
                    &mut app,
                    Report::Stroke(seq, touch.glyph().unwrap()),
                );
            });
        let on = forward(&app);
        tap(&mut app, on);
        let row = |n| Id::from(destinations::Id::Row(n));
        assert!(find(&app, row(0)).is_some(), "the newest");
        assert!(find(&app, row(1)).is_some(), "and the other");
        tap(&mut app, row(1));
        assert!(
            find(&app, row(0)).is_none(),
            "the card closes on going"
        );
        drop(app);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_link_to_a_document_that_is_gone_opens_its_version() {
        let (mut app, dir) = stored("gone");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        let tap = |app: &mut App, id: Id| {
            let at = find(app, id).unwrap_or_else(|| panic!("{id:?}"));
            act(app, Report::Tap(at));
        };
        tap(&mut app, Id::from(panels::Id::Version));
        tap(
            &mut app,
            Id::from(versions::Id::Bump(Bump::Minor)),
        );
        tap(&mut app, Id::from(versions::Id::Close));
        let mint = app.desk.mints()[0].clone();
        let origin = Origin {
            version: Stamped {
                number: mint.number,
                head: mint.head,
            },
            path: Path {
                sel: Selector::Whole,
                chain: Vec::new(),
                doc: DocID::new([9; 16]),
            },
            cite: "Lecture notes".into(),
            when: Stamp(0),
        };
        app.follow(Outcome::Back(Box::new(origin)));
        assert_eq!(app.view, View::Note);
        app.scene = app.view();
        assert!(
            find(&app, Id::from(panels::Id::Undo)).is_none(),
            "read-only"
        );
        tap(&mut app, Id::from(panels::Id::Version));
        tap(&mut app, Id::from(versions::Id::Version(0)));
        assert!(
            find(&app, Id::from(panels::Id::Undo)).is_none(),
            "no working copy to go back to"
        );
        assert_eq!(app.desk.len(), 0, "no ink of its own");
        drop(app);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn leaving_a_note_keeps_the_entry_a_pull_filed_while_it_was_open() {
        let (mut app, dir) = stored("filedopen");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        let doc = app.desk.doc().unwrap();
        act(&mut app, swiped(Side::Left));
        app.follow(Outcome::Open(doc.into(), None));
        let theirs = Meta {
            title: "Renamed elsewhere".into(),
            locked: true,
            ..app.shelf.filed(doc).unwrap()
        };
        act(&mut app, Report::Filed(doc, Box::new(theirs)));
        act(&mut app, swiped(Side::Left));
        assert_eq!(app.view, View::Library);
        let after = app.shelf.filed(doc).unwrap();
        drop(app);
        let _ = fs::remove_dir_all(dir);
        assert_eq!(
            (after.title.as_str(), after.locked),
            ("Renamed elsewhere", true)
        );
    }

    #[test]
    fn a_note_a_pull_locks_while_open_takes_no_more_ink() {
        let (mut app, dir) = stored("lockedopen");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        let doc = app.desk.doc().unwrap();
        let theirs = Meta {
            locked: true,
            ..Meta::new("Note".into(), stamp())
        };
        act(&mut app, Report::Filed(doc, Box::new(theirs)));
        act(&mut app, Report::Stroke(2, stroke()));
        let strokes = app.desk.len();
        drop(app);
        let _ = fs::remove_dir_all(dir);
        assert_eq!(strokes, 1);
    }

    #[test]
    fn a_hidden_document_still_opens_by_link() {
        let (mut app, dir) = stored("hidden");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        let doc = app.desk.doc().unwrap();
        act(&mut app, swiped(Side::Left));
        assert_eq!(app.view, View::Library);
        let mut meta = app.shelf.filed(doc).unwrap();
        meta.hidden = true;
        app.shelf.file(doc, meta, None);
        assert!(app.shelf.shown() == 0, "off the grid");
        app.follow(Outcome::Open(doc.into(), None));
        assert_eq!(app.view, View::Note);
        assert_eq!(app.desk.doc(), Some(doc));
        drop(app);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_version_that_cannot_be_read_leaves_the_reader_where_they_are() {
        let (mut app, dir) = stored("unread");
        let write = |app: &mut App| {
            act(app, swiped(Side::Right));
            act(app, Event::Tap(BLANK).into());
            act(app, Report::Stroke(1, stroke()));
            app.desk.doc().unwrap()
        };
        let first = write(&mut app);
        act(&mut app, swiped(Side::Left));
        let second = write(&mut app);
        let to = Location {
            version: Some(Hash::of(b"missing")),
            region: None,
            doc: first,
        };
        app.follow(Outcome::Open(to, None));
        assert_eq!(
            app.desk.doc(),
            Some(second),
            "still on the second note"
        );
        assert_eq!(app.view, View::Note);
        drop(app);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn search_is_the_screen_left_of_the_grid() {
        let mut app = shelved(14);
        let cell = Point::new(600, 1700);
        let grid = app.scene.hit(cell);
        let right = Event::Drag {
            from: Point::new(400, 1000),
            to: Point::new(1200, 1080),
        };
        act(&mut app, right.into());
        let key = |c| Id::from(search::Id::Key(Key::Char(c)));
        assert!(
            find(&app, key('q')).is_some(),
            "the keyboard rises"
        );
        let typed = |app: &mut App, text: &str| {
            text.chars().for_each(|c| {
                let at = find(app, key(c)).unwrap();
                act(app, Report::Tap(at));
            });
        };
        let row = |app: &App, n| {
            let found = search::Id::Result(DocID::new([n; 16]));
            find(app, Id::from(found)).map(|p| p.y)
        };
        typed(&mut app, "nite");
        assert!(
            row(&app, 0) < row(&app, 1),
            "a typo still finds them"
        );
        typed(&mut app, "zz");
        assert!(row(&app, 0).is_none(), "nothing matches nitezz");
        let done = Id::from(search::Id::Key(Key::Action));
        let at = find(&app, done).unwrap();
        act(&mut app, Report::Tap(at));
        let one = find(&app, Id::Library(shelf::Id::Screen(1))).unwrap();
        act(&mut app, Report::Tap(one));
        assert_eq!(app.scene.hit(cell), grid, "back on the grid");
        let left = Event::Drag {
            from: Point::new(1200, 1000),
            to: Point::new(400, 1080),
        };
        act(&mut app, left.into());
        assert_eq!(
            app.scene.hit(cell),
            grid,
            "no screen past the last"
        );
    }

    #[test]
    fn dragging_up_scrolls_the_library_to_older_documents() {
        let mut app = shelved(14);
        let doc = |n| Some(Id::from(grid::Id::Doc(DocID::new([n; 16]))));
        let cell = Point::new(600, 1700);
        assert_eq!(app.scene.hit(cell), doc(9));
        let up = Event::Drag {
            from: Point::new(800, 1500),
            to: Point::new(800, 700),
        };
        act(&mut app, up.into());
        assert_eq!(app.scene.hit(cell), doc(13));
        act(&mut app, up.into());
        assert_eq!(
            app.scene.hit(cell),
            doc(13),
            "no further than the end"
        );
    }

    #[test]
    fn taps_in_one_batch_hit_what_the_one_before_left() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Event::Press(UNDO).into());
        let close = app
            .scene
            .find(Id::from(editor::Id::Close))
            .unwrap();
        app.report(Report::Tap(close));
        app.report(Report::Stroke(1, stroke()));
        app.report(Report::Tap(UNDO));
        assert_eq!(
            app.desk.len(),
            0,
            "the last tap hit Undo, not the card"
        );
    }

    #[test]
    fn the_clock_follows_the_tablet_only_where_there_is_a_zone() {
        let (mut app, _rx, tasks) = app();
        let kept = |tasks: &Receiver<Task>| {
            tasks
                .try_iter()
                .filter_map(|task| match task {
                    Task::Profile(profile) => Some(profile.zone),
                    _ => None,
                })
                .last()
        };
        act(&mut app, Report::Zoned(None));
        act(&mut app, Report::Zoned(Some("Not/A_Zone".into())));
        assert_eq!(kept(&tasks), None);
        let zone = "Etc/UTC".to_owned();
        act(&mut app, Report::Zoned(Some(zone.clone())));
        assert_eq!(
            kept(&tasks),
            Some(zone),
            "remembered while offline"
        );
        app.settings.roam(false);
        act(&mut app, Report::Zoned(Some("Asia/Tokyo".into())));
        assert_eq!(kept(&tasks), None, "fixed: it stays");
    }

    #[test]
    fn a_locked_note_takes_no_undo() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Report::Stroke(1, stroke()));
        app.desk.lock();
        act(&mut app, Report::Tap(UNDO));
        assert_eq!(app.desk.len(), 1);
    }

    #[test]
    fn pages_rendered_off_the_note_repaint_nothing() {
        let (jobs, queue) = channel();
        let ports = Ports::new(channel().0, channel().0, jobs);
        let size = (1620, 2160);
        let mut app = App::new(ports, size, Vec::new(), Profile::default());
        let bytes = Bytes::new(letter(1));
        let book = Book::open(bytes, Hash::of(b"off")).unwrap();
        let (media, arrange) = (book.media(), Arrange::Column);
        let doc = Doc::new(Body::Pdf(Pdf { media, arrange }));
        let meta = Meta {
            synced: None,
            root: Root::Canvas,
            links: Vec::new(),
            title: "Off".into(),
            ext: Ext::default(),
            mints: Vec::new(),
            created: Stamp(0),
            opened: Stamp(0),
            hidden: false,
            locked: false,
            pages: Some(1),
            last: None,
        };
        let loaded = Loaded {
            doc,
            kept: 0,
            seq: 0,
        };
        let id = DocID::new([5; 16]);
        let paper = Paper::Book(Box::new(Reading::new(book)));
        app.desk
            .open(id, meta, loaded, paper, 1620, Open::First);
        app.desk
            .prepare(app.area(), &app.ports);
        let job: Job = queue.recv().unwrap();
        let rendered = || {
            let book = Book::open(Arc::clone(&job.bytes), job.media).unwrap();
            let raster = book
                .render(job.page, job.scale, job.window, job.shift)
                .unwrap();
            let (media, page, zoom) = (job.media, job.page, job.zoom);
            Report::Rendered(Done {
                raster,
                media,
                page,
                zoom,
            })
        };
        app.view = View::Picker;
        assert!(
            app.report(rendered()).is_none(),
            "the picker stays put"
        );
        app.view = View::Note;
        assert!(app.report(rendered()).is_some());
    }

    #[test]
    fn scrolling_or_pinching_the_library_keeps_undo() {
        let (mut app, tasks) = library();
        act(&mut app, Event::Press(THUMB).into());
        let delete = select::Id::Toggle(select::Action::Delete);
        app.shelf
            .choose(delete, &app.ports);
        app.shelf
            .choose(select::Id::Done, &app.ports);
        let (from, to) = (Point::new(800, 1500), Point::new(800, 700));
        act(&mut app, Event::Drag { from, to }.into());
        let pill = app
            .scene
            .nodes()
            .iter()
            .find(|node| node.id == Id::from(select::Id::Undo))
            .and_then(|node| node.area.bounds())
            .map(|(x, y, _, _)| Point::new(x + 10, y + 10))
            .unwrap();
        let bar = app
            .scene
            .nodes()
            .iter()
            .find(|node| node.id == Id::from(select::Id::Bar))
            .and_then(|node| node.area.bounds())
            .map(|(x, y, _, _)| Point::new(x + 4, y + 4))
            .unwrap();
        act(&mut app, Report::Tap(bar));
        assert!(
            app.shelf.undoable(),
            "a tap on the summary keeps Undo"
        );
        act(&mut app, Event::Press(pill).into());
        assert!(!app.shelf.undoable(), "a press on Undo undoes");
        let spread = [Point::new(700, 1000), Point::new(900, 1000)];
        let wider = [Point::new(600, 1000), Point::new(1000, 1000)];
        act(
            &mut app,
            Event::Pinch {
                from: spread,
                to: wider,
            }
            .into(),
        );
        assert!(tasks.try_recv().is_err(), "nothing deleted yet");
    }

    #[test]
    fn a_pinch_outlines_what_it_would_do_until_the_fingers_lift() {
        let (mut app, rx, _tasks) = note();
        let near = [Point::new(700, 1000), Point::new(900, 1000)];
        let far = [Point::new(600, 1000), Point::new(1000, 1000)];
        let half = 805..=815;
        [(near, far), (far, near)]
            .into_iter()
            .for_each(|(from, to)| {
                act(&mut app, Event::Pinching { from, to }.into());
                let shown = outlines(&rx);
                let [Outline::Round(area)] = shown[..] else {
                    panic!("an outline: {shown:?}");
                };
                let (w, _) = area.size();
                assert!(half.contains(&w), "half the screen: {w}");
            });
        act(&mut app, Event::Fingers(0).into());
        assert_eq!(outlines(&rx), [Outline::Clear], "at the lift");
        let (from, to) = (near, far);
        act(&mut app, Event::Pinching { from, to }.into());
        act(&mut app, Event::Pinch { from, to }.into());
        assert_eq!(
            outlines(&rx)[1..],
            [Outline::Drop],
            "a page follows"
        );
    }

    #[test]
    fn a_note_that_cannot_be_saved_says_so_while_it_cannot() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Report::Stroke(1, stroke()));
        let doc = app.desk.doc().unwrap();
        let shown = |app: &App| {
            app.scene
                .nodes()
                .iter()
                .any(|node| node.id == Id::Canvas(desk::Id::Unsaved))
        };
        assert!(!shown(&app));
        let full = Some("the device is full".to_owned());
        act(
            &mut app,
            Report::Saving(DocID::new([7; 16]), full.clone()),
        );
        assert!(!shown(&app), "another note's");
        act(&mut app, Report::Saving(doc, full));
        assert!(shown(&app), "its own");
        act(&mut app, Report::Saving(doc, None));
        assert!(!shown(&app), "saved again");
    }

    #[test]
    fn a_sync_done_counts_what_waits_only_while_the_server_pane_shows() {
        let (mut app, _rx, tasks) = note();
        app.settings
            .choose(sidebar::Group::Server);
        while tasks.try_recv().is_ok() {}
        act(&mut app, Report::Synced(None, String::new()));
        let asked = tasks
            .try_iter()
            .any(|task| matches!(task, Task::Waiting(_)));
        assert!(!asked, "a note shows: the store is not asked");
    }

    #[test]
    fn what_other_threads_report_keeps_undo() {
        let (mut app, tasks) = library();
        act(&mut app, Event::Press(THUMB).into());
        let delete = select::Id::Toggle(select::Action::Delete);
        app.shelf
            .choose(delete, &app.ports);
        app.shelf
            .choose(select::Id::Done, &app.ports);
        let reports = [
            Report::Link(Reach::Up),
            Report::Synced(None, String::new()),
            Report::Queried(Query::Tiers(0), Err("Offline".into()), None),
            Report::Queried(
                Query::Search("outer".into()),
                Ok(Response::Hits(Vec::new())),
                None,
            ),
        ];
        reports
            .into_iter()
            .for_each(|report| act(&mut app, report));
        assert!(app.shelf.undoable(), "still undoable");
        assert!(tasks.try_recv().is_err(), "nothing deleted");
    }

    #[test]
    fn deleting_happens_once_the_next_gesture_lets_go_of_undo() {
        let (mut app, tasks) = library();
        act(&mut app, Event::Press(THUMB).into());
        let delete = select::Id::Toggle(select::Action::Delete);
        app.shelf
            .choose(delete, &app.ports);
        app.shelf
            .choose(select::Id::Done, &app.ports);
        assert!(tasks.try_recv().is_err());
        act(&mut app, swiped(Side::Right));
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Delete { .. })
        ));
    }

    #[test]
    fn tools_and_undo_work_in_a_note() {
        let (mut app, rx, _tasks) = note();
        let highlighter = Point::new(PEN.x, PEN.y + 62);
        act(&mut app, Report::Tap(highlighter));
        let cmds: Vec<Cmd> = commands(&rx);
        let mark = Mark::highlight(Color::Yellow);
        assert!(matches!(cmds[0], Cmd::Nib(Nib::Mark(m)) if m == mark));
        app.report(Report::Stroke(1, stroke()));
        let undone = app.tap(UNDO);
        let inside =
            |(area, _): (Area, Class)| area.contains(Point::new(600, 510));
        assert!(undone.is_some_and(inside));
        assert_eq!(app.desk.len(), 0);
    }

    #[test]
    fn an_exit_keeps_the_strokes_before_it_in_its_batch() {
        let (tx, _rx) = channel();
        let (store, tasks) = channel();
        let keeper = thread::spawn(move || {
            tasks
                .iter()
                .map(|task| match task {
                    Task::Create { .. } => "create",
                    Task::Journal { .. } => "journal",
                    Task::Checkpoint { .. } => "checkpoint",
                    Task::Entry { .. } => "entry",
                    Task::Flush(done) => {
                        let _ = done.send(());
                        "flush"
                    },
                    _ => "other",
                })
                .collect::<Vec<_>>()
        });
        let mut app = App::new(
            Ports::new(tx, store, channel().0),
            (1620, 2160),
            Vec::new(),
            Profile::default(),
        );
        app.desk.blank();
        app.view = View::Note;
        let (reports, inbox) = channel();
        reports
            .send(Report::Stroke(1, stroke()))
            .unwrap();
        reports
            .send(Event::Leave.into())
            .unwrap();
        assert_eq!(app.run(inbox), (After::Return, 1));
        let kept = [
            "create",
            "journal",
            "checkpoint",
            "entry",
            "flush",
        ];
        assert_eq!(keeper.join().unwrap(), kept);
    }

    /// A stroke across from `(500, y)`.
    fn line(y: i32) -> Stroke {
        let mark = Mark::ink(Width::Medium, Color::Black);
        let mut ink = Ink::new(mark, Viewport::default());
        ink.push(Point::new(500, y), 100);
        ink.push(Point::new(700, y + 20), 100);
        ink.glyph().unwrap()
    }

    /// Lassoes what lies between rows 450 and 700, as stroke `seq`.
    fn lasso(app: &mut App, seq: u32) {
        let mark = Mark::ink(Width::Thin, Color::Black);
        let mut lasso = Ink::new(mark, Viewport::default());
        [
            (450, 450),
            (760, 450),
            (760, 700),
            (450, 700),
            (450, 460),
        ]
        .into_iter()
        .for_each(|(x, y)| {
            lasso.push(Point::new(x, y), 100);
        });
        act(app, Report::Stroke(seq, lasso.glyph().unwrap()));
    }

    fn tap(app: &mut App, id: Id) {
        let at = find(app, id).unwrap_or_else(|| panic!("{id:?}"));
        act(app, Report::Tap(at));
    }

    #[test]
    fn other_networks_are_joined_in_remarkable() {
        let (mut app, dir) = stored("network");
        act(&mut app, swiped(Side::Left));
        let network = sidebar::Id::Group(sidebar::Group::Network);
        tap(&mut app, Id::Sidebar(network));
        assert_eq!(app.after, None);
        tap(&mut app, Id::Pane(panes::Id::Leave));
        assert_eq!(app.after, Some(After::Return));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn in_a_session_a_copy_pastes_into_the_open_turn() {
        let (mut app, dir) = stored("session-copy");
        app.session();
        act(&mut app, Report::Link(Reach::Up));
        act(&mut app, Report::Stroke(1, line(500)));
        tap(
            &mut app,
            Id::from(panels::Id::Tool(panels::Tool::Lasso)),
        );
        lasso(&mut app, 2);
        tap(&mut app, Id::from(Act::Copy));
        tap(
            &mut app,
            Id::from(panels::Id::Tool(panels::Tool::Paste)),
        );
        act(&mut app, Report::Stroke(3, line(1200)));
        let doc = app.desk.doc().unwrap();
        let content = app.ports.load(doc).unwrap().doc;
        let held = content.kids(GlyphID(1));
        assert_eq!(
            held.len(),
            2,
            "the stroke, and the copy pasted beside it"
        );
        assert!(matches!(
            content.body(held[1]),
            Some(Body::Portal(_))
        ));
        assert_eq!(
            content.kids(GlyphID::ROOT).len(),
            1,
            "no stray turn"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_question_sent_is_answered_into_its_session_once_left() {
        let (mut app, dir) = stored("ask");
        app.session();
        act(&mut app, Report::Link(Reach::Up));
        act(&mut app, Report::Stroke(1, line(500)));
        tap(
            &mut app,
            Id::from(panels::Id::Tool(panels::Tool::Cutoff)),
        );
        let mark = Mark::ink(Width::Medium, Color::Black);
        let mut ink = Ink::new(mark, Viewport::default());
        ink.push(Point::new(150, 900), 100);
        ink.push(Point::new(1440, 905), 100);
        act(&mut app, Report::Stroke(2, ink.glyph().unwrap()));
        tap(&mut app, Id::from(panels::Id::Prompt));
        let doc = app.desk.doc().unwrap();
        app.ports.load(doc).unwrap();
        let listed = fs::read_to_string(dir.join("asking")).unwrap();
        let words: Vec<&str> = listed.trim().split(' ').collect();
        assert_eq!(words.len(), 4, "one question awaits: {listed}");
        let asked = Asked::parse(listed.trim()).unwrap();
        assert_eq!(asked.doc, doc);
        assert_eq!(words[0], doc.to_string());
        app.leave(None);
        app.go(View::Library);
        let waiting = app
            .shelf
            .preview(doc)
            .expect("the tile, waiting");
        let answer = Answer {
            reply: session::Reply {
                blocks: Vec::new(),
                source: "Yes.".into(),
            },
            label: "balanced · medium".into(),
            context: Hash::of(b"context"),
        };
        let answered = Report::Answered(asked, JobState::Done(answer));
        let damage = app.report(answered);
        assert!(
            damage.is_none(),
            "only its tile, which the diff finds"
        );
        let content = app.ports.load(doc).unwrap().doc;
        let turns = content.kids(GlyphID::ROOT);
        assert_eq!(turns.len(), 3, "the turn, its answer, a new turn");
        assert!(matches!(
            content.turn(asked.turn),
            Some(Turn::Ask(Stage::Answered { .. }))
        ));
        let listed = fs::read_to_string(dir.join("asking")).unwrap();
        assert!(
            listed.trim().is_empty(),
            "nothing awaits: {listed}"
        );
        let answered = app
            .shelf
            .preview(doc)
            .expect("the tile, answered");
        assert_ne!(answered, waiting, "drawn again");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn undo_lets_go_of_what_is_chosen() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Report::Stroke(1, line(500)));
        act(&mut app, Report::Stroke(2, line(600)));
        tap(
            &mut app,
            Id::from(panels::Id::Tool(panels::Tool::Lasso)),
        );
        lasso(&mut app, 3);
        assert!(find(&app, Id::from(Act::Delete)).is_some());
        tap(&mut app, Id::from(panels::Id::Undo));
        assert_eq!(app.desk.len(), 1, "undo takes the second stroke");
        assert!(
            find(&app, Id::from(Act::Delete)).is_none(),
            "nothing stays chosen that undo took"
        );
    }

    #[test]
    fn a_selection_on_a_past_version_never_deletes_from_the_working_copy() {
        let (mut app, dir) = stored("pastchosen");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, line(500)));
        tap(&mut app, Id::from(panels::Id::Version));
        tap(
            &mut app,
            Id::from(versions::Id::Bump(Bump::Minor)),
        );
        tap(&mut app, Id::from(versions::Id::Close));
        act(&mut app, Report::Stroke(2, line(900)));
        tap(&mut app, Id::from(panels::Id::Version));
        tap(&mut app, Id::from(versions::Id::Version(0)));
        tap(&mut app, Id::from(versions::Id::Close));
        tap(
            &mut app,
            Id::from(panels::Id::Tool(panels::Tool::Lasso)),
        );
        lasso(&mut app, 3);
        assert!(find(&app, Id::from(Act::Copy)).is_some());
        tap(&mut app, Id::from(panels::Id::Version));
        let over = find(&app, Id::from(Act::Copy)).is_some();
        tap(&mut app, Id::from(versions::Id::Working));
        tap(&mut app, Id::from(versions::Id::Close));
        if let Some(at) = find(&app, Id::from(Act::Delete)) {
            act(&mut app, Report::Tap(at));
        }
        let len = app.desk.len();
        drop(app);
        let _ = fs::remove_dir_all(dir);
        assert_eq!(
            len, 2,
            "what was chosen on 0.1.0 stays in the working copy"
        );
        assert!(!over, "the menu never answers over a card");
    }

    #[test]
    fn a_tap_between_keys_keeps_the_versions_card_and_its_message() {
        let (mut app, dir) = stored("keygap");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        tap(&mut app, Id::from(panels::Id::Version));
        tap(&mut app, Id::from(versions::Id::Message));
        tap(
            &mut app,
            Id::from(versions::Id::Key(Key::Char('d'))),
        );
        let q = Id::from(versions::Id::Key(Key::Char('q')));
        let gap = Point::new(176, find(&app, q).unwrap().y);
        act(&mut app, Report::Tap(gap));
        let open = find(&app, Id::from(versions::Id::Working)).is_some();
        let typing = find(&app, q).is_some();
        tap(
            &mut app,
            Id::from(versions::Id::Bump(Bump::Minor)),
        );
        let doc = app.desk.doc().unwrap();
        tap(&mut app, Id::from(versions::Id::Close));
        act(&mut app, swiped(Side::Left));
        let mints = app.shelf.filed(doc).unwrap().mints;
        drop(app);
        let _ = fs::remove_dir_all(dir);
        assert!(
            open && typing,
            "a tap between two keys does nothing"
        );
        assert_eq!(mints[0].message, "d");
    }

    #[test]
    fn choosing_a_version_puts_the_keyboard_away() {
        let (mut app, dir) = stored("keyrest");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        tap(&mut app, Id::from(panels::Id::Version));
        tap(
            &mut app,
            Id::from(versions::Id::Bump(Bump::Minor)),
        );
        tap(&mut app, Id::from(versions::Id::Close));
        act(&mut app, Report::Stroke(2, stroke()));
        tap(&mut app, Id::from(panels::Id::Version));
        tap(&mut app, Id::from(versions::Id::Message));
        tap(&mut app, Id::from(versions::Id::Version(0)));
        let q = Id::from(versions::Id::Key(Key::Char('q')));
        let keys = find(&app, q).is_some();
        drop(app);
        let _ = fs::remove_dir_all(dir);
        assert!(!keys, "no keyboard types into a field not shown");
    }

    #[test]
    fn a_version_holds_the_content_its_digest_names() {
        let (mut app, dir) = stored("mintprint");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, line(500)));
        tap(&mut app, Id::from(panels::Id::Version));
        act(&mut app, Report::Stroke(2, line(900)));
        tap(
            &mut app,
            Id::from(versions::Id::Bump(Bump::Minor)),
        );
        let doc = app.desk.doc().unwrap();
        tap(&mut app, Id::from(versions::Id::Close));
        act(&mut app, swiped(Side::Left));
        let mint = app.shelf.filed(doc).unwrap().mints[0].clone();
        let version = app
            .ports
            .version(mint.head)
            .unwrap();
        drop(app);
        let _ = fs::remove_dir_all(dir);
        assert_eq!(mint.print, digest(&version, GlyphID::ROOT));
    }

    #[test]
    fn a_fork_the_store_refuses_files_nothing() {
        let (mut app, dir) = stored("forkfail");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        let note = app.desk.doc().unwrap();
        tap(&mut app, Id::from(panels::Id::Version));
        app.ports.flush();
        let docs = dir.join("docs");
        fs::set_permissions(&docs, Permissions::from_mode(0o555)).unwrap();
        tap(&mut app, Id::from(versions::Id::Fork));
        let shelved = app.shelf.shown();
        let still = app.desk.doc();
        fs::set_permissions(&docs, Permissions::from_mode(0o755)).unwrap();
        drop(app);
        let _ = fs::remove_dir_all(dir);
        assert_eq!(shelved, 0, "no entry without a document");
        assert_eq!(still, Some(note), "the note stays open");
    }

    #[test]
    fn a_drag_under_the_about_card_moves_nothing() {
        let mut app = shelved(14);
        let doc = |n| Id::from(grid::Id::Doc(DocID::new([n; 16])));
        let at = find(&app, doc(0)).unwrap();
        act(&mut app, Event::Press(at).into());
        let about = find(&app, Id::from(select::Id::About)).unwrap();
        act(&mut app, Report::Tap(about));
        let close = Id::from(about::Id::Close);
        assert!(
            find(&app, close).is_some(),
            "the About card is up"
        );
        let up = Event::Drag {
            from: Point::new(800, 1500),
            to: Point::new(800, 700),
        };
        act(&mut app, up.into());
        assert!(find(&app, close).is_some(), "the card stays");
        let shut = find(&app, close).unwrap();
        act(&mut app, Report::Tap(shut));
        assert_eq!(find(&app, doc(0)), Some(at), "the grid stays");
    }

    #[test]
    fn a_second_tap_on_a_bump_button_shows_no_past_version() {
        let (mut app, dir) = stored("twice");
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        let tap = |app: &mut App, id: Id| {
            let at = find(app, id).unwrap_or_else(|| panic!("{id:?}"));
            act(app, Report::Tap(at));
            at
        };
        (1..=3).for_each(|n| {
            act(&mut app, Report::Stroke(n, stroke()));
            tap(&mut app, Id::from(panels::Id::Version));
            tap(
                &mut app,
                Id::from(versions::Id::Bump(Bump::Minor)),
            );
            tap(&mut app, Id::from(versions::Id::Close));
        });
        act(&mut app, Report::Stroke(4, stroke()));
        tap(&mut app, Id::from(panels::Id::Version));
        let at = tap(
            &mut app,
            Id::from(versions::Id::Bump(Bump::Minor)),
        );
        act(&mut app, Report::Tap(at));
        tap(&mut app, Id::from(versions::Id::Close));
        let writable = find(&app, Id::from(panels::Id::Undo)).is_some();
        drop(app);
        let _ = fs::remove_dir_all(dir);
        assert!(
            writable,
            "the second tap put a past version on view"
        );
    }

    #[test]
    fn five_fingers_or_power_exit() {
        assert!(exit(&Report::Input(Event::Fingers(5))));
        assert!(exit(&Report::Input(Event::Leave)));
        assert!(
            !exit(&Report::Input(Event::Power)),
            "that is sleep"
        );
        assert!(exit(&Report::Quit));
        assert!(!exit(&Report::Input(Event::Fingers(2))));
    }
}
