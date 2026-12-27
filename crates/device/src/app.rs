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

use derive_more::From;
use stepanova_core::applet::Value;
use stepanova_core::config::Piece;
use stepanova_core::entry::Fact;
use stepanova_core::geom;
use stepanova_core::glyph::Stroke;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Change;
use stepanova_core::meta::Home;
use stepanova_core::meta::Meta;
use stepanova_core::portal::Buffer;
use stepanova_core::portal::Origin;
use stepanova_core::profile::Profile;
use stepanova_core::profile::Settings as Chosen;
use stepanova_core::session;
use stepanova_core::session::Asked;
use stepanova_core::spaces::HOME;
use stepanova_core::spaces::Spaces;
use stepanova_core::version::Stamp;
use stepanova_core::wire::Erased;
use stepanova_core::wire::JobState;
use stepanova_core::wire::Response;
use stepanova_ui::bubble::things::Things;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::Facing;
use stepanova_ui::geom::Point;
use stepanova_ui::icon::Icon;
use stepanova_ui::ink::Nib;
use stepanova_ui::ink::Shape;
use stepanova_ui::keyboard::HEIGHT;
use stepanova_ui::paint;
use stepanova_ui::paint::Class;
use stepanova_ui::paint::Strip;
use stepanova_ui::scene::Scene;
use stepanova_ui::viewport::Viewport;
use stepanova_ui::widget;
use stepanova_ui::widget::Edge;

use std::collections::BTreeMap;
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
use crate::canvas::desk::Held;
use crate::canvas::panels;
use crate::canvas::paper::Paper;
use crate::canvas::selection::Act;
use crate::canvas::session::Progress;
use crate::canvas::session::Told;
use crate::canvas::sheet;
use crate::library::about;
use crate::library::arrange;
use crate::library::grid;
use crate::library::picker;
use crate::library::picker::Band;
use crate::library::picker::Picker;
use crate::library::search;
use crate::library::select;
use crate::library::shelf;
use crate::library::shelf::Shelf;
use crate::library::tags;
use crate::os::battery;
use crate::os::battery::Charge;
use crate::os::clock;
use crate::os::clock::Now;
use crate::os::clock::stamp;
use crate::os::input::EDGE;
use crate::os::input::Event;
use crate::os::input::SLIP;
use crate::os::input::Side;
use crate::os::input::across;
use crate::os::light;
use crate::os::log::say;
use crate::os::network;
use crate::os::network::Link;
use crate::os::takeover;
use crate::os::wifi::Errand;
use crate::overlay::asleep;
use crate::overlay::awaited;
use crate::overlay::awaited::Awaited;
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
use crate::overlay::typography;
use crate::overlay::versions;
use crate::pair::Door;
use crate::pair::Paired;
use crate::ports::Cmd;
use crate::ports::Cue;
use crate::ports::Landed;
use crate::ports::Leaf;
use crate::ports::Location;
use crate::ports::News;
use crate::ports::Outcome;
use crate::ports::Outline;
use crate::ports::Pen;
use crate::ports::Ports;
use crate::ports::Query;
use crate::ports::Reach;
use crate::ports::Report;
use crate::settings::history;
use crate::settings::history::Deed;
use crate::settings::libraries;
use crate::settings::panes;
use crate::settings::panes::Settings;
use crate::settings::panes::Wish;
use crate::settings::server;
use crate::settings::server::Last;
use crate::settings::server::Pairing;
use crate::settings::server::Server;
use crate::settings::sidebar;
use crate::settings::sidebar::Group;
use crate::settings::wifi;
use crate::store::backup::Bond;
use crate::store::libraries::Stood;
use crate::store::passcode::Guard;
use crate::store::passcode::Passcode;

/* CONSTANTS */

/// Why the server's answer is of no use: not one this build expects.
const UNEXPECTED: &str =
    "The server gave an answer this build does not expect.";
/// Why what is on the server does not come while none is paired.
const UNPAIRED: &str = "No server is paired.";
const TICK: Duration = Duration::from_secs(60);
/// The same while the tablet looks for Wi-Fi.
const TOCK: Duration = Duration::from_secs(10);
/// The same just after its radio went on, or a network was asked for, for
/// as long as joining one may take.
const PULSE: Duration = Duration::from_secs(1);
const JOINS: Duration = Duration::from_secs(40);
/// How soon to look again what is in reach, until the tablet is on one.
const AGAIN: Duration = Duration::from_secs(3);
/// How long after finding out which time zone the tablet is in to ask
/// again, unless Wi-Fi comes up sooner.
const SEEK: Duration = Duration::from_secs(6 * 60 * 60);
/// How long after it could not be found out.
const SOON: Duration = Duration::from_secs(5 * 60);
const FINGERS: usize = 5;
/// How many documents opened lately the panels lead to.
const RECENT: usize = 6;
/// How long the pen is off the screen before it is taken to have stopped
/// writing, as long as touches are ignored for after it.
const REST: Duration = Duration::from_millis(800);
/// The longest the pen is taken to be down with no word of its lift.
const HOLD: Duration = Duration::from_secs(30);
/// How long after a finger last did something it is taken to rest, and to be
/// done, though it is on the screen still.
const HAND: Duration = Duration::from_secs(2);
/// How soon after a tap another at its place, and how close to it, is taken
/// for the same one made twice.
const TWICE: (Duration, f64) = (Duration::from_millis(700), 40.0);

/* TYPE ALIASES */

type Damage = Option<(Area, Class)>;

/* ENUMERATIONS */

/// The widgets of every screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, From)]
pub(crate) enum Id {
    #[from]
    Picker(picker::Id),
    #[from]
    Quick(quick::Id),
    /// A widget of the lock.
    #[from]
    Lock(lock::Id),
    #[from(shelf::Id, about::Id, arrange::Id, grid::Id, search::Id, tags::Id)]
    #[from(select::Id)]
    Library(shelf::Id),
    #[from(desk::Id, panels::Id, outline::Id, versions::Id)]
    #[from(destinations::Id, typography::Id, editor::Id, Act)]
    Canvas(desk::Id),
    #[from(panes::Id, server::Id, sidebar::Id, wifi::Id, history::Id)]
    #[from(libraries::Id)]
    Pane(panes::Id),
    #[from]
    Awaited(awaited::Id),
    Status,
    Asleep,
}

/// What happens once the app has stopped and given the screen back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum After {
    /// Go on in another library.
    Step(DeviceID),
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
    worn: Option<u16>,
    /// The space the note on view was begun in, while it has no document yet.
    begun: Option<u16>,
    outlined: bool,
    flash: bool,
    after: Option<After>,
    asleep: Option<Arc<AtomicBool>>,
    awaited: Option<Awaited>,
    /// What moves the page on view, until nothing touches it.
    late: Vec<News>,
    /// Whether a bubble on it shows how things were, until then too.
    behind: bool,
    /// Where and when a tap last did something, and what was there then.
    tapped: Option<(Point, Instant, Scene<Id>)>,
    picker: Picker,
    /// Until when a finger on the screen is taken to be doing something.
    touched: Option<Instant>,
    /// When the pen is at rest from.
    rests: Instant,
    lock: Option<Lock>,
    guard: Guard,
    readings: Readings,
    seek: Instant,
    used: Instant,
    look: Option<Instant>,
    tuned: Option<Instant>,
    settings: Settings,
    scene: Scene<Id>,
    size: (i32, i32),
    ports: Ports,
    shelf: Shelf,
    quick: bool,
    online: bool,
    down: Option<Viewport>,
    strays: bool,
    told: (Leaf, Nib),
    under: View,
    warned: Vec<DocID>,
    leaf: u32,
    panel: (i32, i32),
    felt: Facing,
    turn: Facing,
    view: View,
    desk: Desk,
}

/// The device facts the interface shows, as last read.
struct Readings {
    charge: Option<Charge>,
    battery: Option<u8>,
    pen: Option<u8>,
    stale: Instant,
    seeks: bool,
    link: Link,
    now: Now,
}

/* IMPLEMENTATIONS */

impl App {
    /// The library of `catalog` on a `size` panel, reaching the screen, the
    /// store, and the page worker through `ports`, with the device as
    /// `profile` left it.
    pub(crate) fn new(
        ports: Ports,
        size: (i32, i32),
        catalog: Vec<(DocID, Meta)>,
        profile: Profile,
    ) -> Self {
        let mut shelf = Shelf::new(catalog);
        shelf.learn(&profile);
        let mut desk = Desk::new(profile.settings.asks);
        desk.suit(&profile.settings);
        Self {
            ports,
            felt: Facing::Up,
            strays: false,
            down: None,
            warned: Vec::new(),
            told: (Leaf::default(), Nib::Rest),
            leaf: 0,
            turn: Facing::Up,
            panel: size,
            settings: Settings::new(profile),
            shelf,
            readings: Readings::take(false),
            tuned: None,
            look: None,
            seek: clock::instant(),
            used: clock::instant(),
            rests: clock::instant(),
            picker: Picker::default(),
            late: Vec::new(),
            behind: false,
            tapped: None,
            touched: None,
            asleep: None,
            awaited: None,
            guard: Guard::default(),
            lock: None,
            under: View::Library,
            scene: Scene::new(),
            view: View::Library,
            outlined: false,
            flash: false,
            worn: None,
            begun: None,
            quick: false,
            online: false,
            after: None,
            desk,
            size,
        }
    }

    /// The same app, its server as `server` has it, and with `kept` as the
    /// selection buffer.
    pub(crate) fn resuming(mut self, server: Server, kept: Buffer) -> Self {
        self.settings.server = server;
        self.desk
            .restore(kept, &self.ports);
        self
    }

    /// The same app, asking for `code`, if there is one, when the tablet
    /// wakes, and before it shows anything unless it is `open` already.
    pub(crate) fn guarded(
        mut self,
        code: Option<Passcode>,
        open: bool,
    ) -> Self {
        self.guard.code = code;
        if !open {
            self.shut();
        }
        self
    }

    /// The same app, on a tablet `held` this way.
    pub(crate) fn held(self, held: Facing) -> Self {
        Self { felt: held, ..self }
    }

    /// Paints the first frame, then handles reports until an exit gesture or
    /// Settings ends the app. Leaves the store durable and, unless it goes on
    /// in another library, tells the screen to quit. Returns what should happen
    /// next, and how many strokes the open note held.
    pub(crate) fn run(mut self, reports: &Receiver<Report>) -> (After, usize) {
        light::set(self.chosen().lamp.level());
        self.turned(self.felt);
        self.seek();
        self.frame(vec![(self.area(), Class::Page)]);
        self.fill();
        self.frame(Vec::new());
        self.ports.show(Cmd::Tell);
        self.stock();
        while !self.ports.broken()
            && let Some(first) = self.wait(reports)
        {
            let batch: Vec<Report> = iter::once(first)
                .chain(reports.try_iter())
                .collect();
            let stop = batch
                .iter()
                .position(|report| self.exits(report));
            let last = stop.and_then(|n| batch.get(n));
            let ended = matches!(
                last,
                Some(Report::Quit | Report::Input(Event::Leave))
            );
            if let Some(Report::Input(event)) = last {
                say!("leaving: {event:?}");
            }
            let taken = batch
                .into_iter()
                .take(stop.unwrap_or(usize::MAX));
            self.step(taken);
            self.due();
            if stop.is_some() {
                self.after = self
                    .after
                    .filter(|after| !matches!(after, After::Step(_)))
                    .or(Some(After::Return));
            }
            if self.after.is_some() && (ended || !self.stays()) {
                break;
            }
        }
        if self.shelf.name(&self.ports) {
            self.shelve();
        }
        (self.rests, self.touched) = (clock::instant(), None);
        let late = mem::take(&mut self.late);
        late.into_iter().for_each(|news| {
            self.news(news);
        });
        self.forget();
        match self.settings.leave() {
            Some(Wish::Ask(Errand::Forget(name))) => self.ports.forget(&name),
            Some(Wish::Erase(gone)) => self.ports.erase(gone),
            _ => {},
        }
        let gone = self.settings.rack.parted();
        self.part(gone);
        let strokes = self.desk.len();
        self.leave(false);
        self.ports.flush();
        let after = self.after.unwrap_or(After::Return);
        match after {
            After::Step(_) => self.ports.part(&self.stood()),
            _ => {
                self.ports
                    .stand(None, &self.stood());
                self.ports.show(Cmd::Quit);
            },
        }
        (after, strokes)
    }
}

/* Utilities for App: reports */

impl App {
    fn wait(&mut self, reports: &Receiver<Report>) -> Option<Report> {
        let mut next = self.receive(reports);
        while let Err(RecvTimeoutError::Timeout) = next {
            self.develop();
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
            .then(|| clock::instant() + clock::turn());
        let owed = self
            .owed()
            .map(|_| clock::instant());
        let late = self.waits().then(|| self.stills());
        let deadline = [
            Some(poll),
            late,
            minute,
            self.look,
            self.desk.due(),
            self.ticks(),
            owed,
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(poll);
        reports
            .recv_timeout(deadline.saturating_duration_since(clock::instant()))
    }

    /// Whether the desk shows.
    fn shown(&self) -> bool {
        self.view == View::Note && !self.covered()
    }

    /// When what the open session says of a question it waits on is next to
    /// change, if it shows.
    fn ticks(&self) -> Option<Instant> {
        self.shown()
            .then(|| self.desk.ticks(self.area()))
            .flatten()
    }

    /// Does what is due: what moves the page once nothing touches it, fresh
    /// readings once they are stale, or once the shown clock has turned, how
    /// long a question has waited, and a checkpoint of the note.
    fn due(&mut self) {
        if self.waits() && self.still() {
            let late = mem::take(&mut self.late);
            self.step(late.into_iter().map(Report::News));
        }
        if self
            .ticks()
            .is_some_and(|tick| tick <= clock::instant())
        {
            self.step(Vec::new());
        }
        let stale = clock::instant() >= self.readings.stale;
        let turned = self.quick && clock::now() != self.readings.now;
        if stale || turned {
            self.read();
            self.frame(Vec::new());
        }
        self.seek();
        if self
            .look
            .is_some_and(|look| clock::instant() >= look)
        {
            self.look = None;
            self.ports.wifi(Errand::Look);
        }
        self.desk.idle(&self.ports);
        if let Some(library) = self.settings.rack.ready()
            && self.after.is_none()
            && !self.covered()
        {
            self.warned.clear();
            self.after = Some(After::Step(library));
        }
        let alone = self
            .settings
            .idles()
            .is_some_and(|idles| clock::instant() >= self.used + idles);
        if alone && self.asleep.is_none() {
            let damage = self.sleep();
            self.frame(damage.into_iter().collect());
        }
    }

    /// Puts the tablet to sleep: what is open is kept, and backed up, the
    /// light goes out, and a screen saying so covers it all until it wakes.
    fn sleep(&mut self) -> Damage {
        self.clear();
        self.quick = false;
        self.loosen();
        self.settings.rack.stay();
        self.desk.sheet.rest(&self.ports);
        self.ports.snapshot();
        self.ports.flush();
        light::set(0.0);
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
            | Report::Pen(Pen::Tap(at)) => *at,
            _ => return None,
        };
        let Some(Id::Lock(id)) = self.hit(at) else {
            return None;
        };
        let upshot = self
            .lock
            .as_mut()?
            .tap(id, &mut self.guard)?;
        if let Upshot::Set(code) = upshot
            && self.ports.guard(code)
        {
            self.guard.code = code;
        }
        self.tapped = Some((at, clock::instant(), self.view()));
        self.lock = None;
        takeover::seal(false);
        Some((self.area(), Class::Page))
    }

    /// Whether quick settings or the map of the spaces are over what is on
    /// view.
    fn over(&self) -> bool {
        self.quick || self.shelf.charted()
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
    /// Turned meanwhile, it wakes the way it is held.
    fn stir(&mut self, report: &Report) -> Damage {
        if let Report::Input(Event::Turn(turn)) = report {
            self.felt = *turn;
        }
        let wakes = matches!(
            report,
            Report::Input(Event::Power | Event::Wake | Event::Cover(false))
        );
        let asleep = self.asleep.take_if(|_| wakes)?;
        asleep.store(false, Ordering::SeqCst);
        light::set(self.chosen().lamp.level());
        self.tuned = Some(clock::instant());
        self.read();
        self.ports.sync();
        self.seek = clock::instant();
        self.turned(self.felt);
        Some((self.area(), Class::Page))
    }

    /// Finds out which time zone the tablet is in, if the clock is to
    /// follow it and it is time to: at first, once Wi-Fi comes up, and
    /// every while, since a tablet travels.
    fn seek(&mut self) {
        if self.chosen().roams && clock::instant() >= self.seek {
            self.seek = clock::instant() + SEEK;
            self.ports.locate();
        }
    }

    /// Tells the time of `zone` from now on, if there is such a zone and
    /// the clock still follows where the tablet is; asks again before long
    /// if there is none, as while the network is still coming up.
    fn zoned(&mut self, zone: Option<String>) -> Damage {
        if !self.chosen().roams {
            return None;
        }
        let Some(zone) = zone.filter(|zone| clock::settle(zone)) else {
            self.seek = clock::instant() + SOON;
            return None;
        };
        if self.settings.profile.zone != zone {
            self.settings.profile.zone = zone;
            self.keep();
        }
        self.readings.now = clock::now();
        None
    }

    fn report(&mut self, report: Report) -> Damage {
        let report = match report {
            Report::Input(event) => {
                Report::Input(event.seen(self.turn, self.panel))
            },
            Report::News(news) => return self.news(news),
            report => report,
        };
        let person = matches!(
            report,
            Report::Input(_) | Report::Pen(Pen::Tap(_))
        );
        if person || self.moves(&report) {
            self.used = clock::instant();
        }
        self.feel(&report);
        if self.asleep.is_some() && person {
            return self.stir(&report);
        }
        if self.lock.is_some() && person {
            return self.locked(&report);
        }
        if let Report::Input(Event::Tap(at)) | Report::Pen(Pen::Tap(at)) =
            &report
            && self.twice(*at)
        {
            return None;
        }
        if self.shelf.undoable() && self.moves(&report) {
            self.forget();
        }
        match report {
            Report::Input(event) => self.input(event),
            Report::Pen(pen) => self.pen(pen),
            Report::News(_) | Report::Quit => None,
        }
    }

    /// Does what the fingers did, or a button, is for.
    fn input(&mut self, event: Event) -> Damage {
        match event {
            Event::Swipe(side, [from, to]) => self.swipe(side, from, to),
            Event::Dragging { from, to } => self.dragging(from, to),
            Event::Pinching { from, to } => self.landing(from, to),
            Event::Power | Event::Cover(true) => self.sleep(),
            Event::Pinch { from, to } => self.pinch(from, to),
            Event::Drag { from, to } => self.drag(from, to),
            Event::Turn(turn) => self.turned(turn),
            Event::Fingers(0) => self.release(),
            Event::Press(at) => self.press(at),
            Event::Tap(at) => self.tap(at),
            Event::Dab(at) => self.dab(at),
            Event::Palm => {
                self.loosen();
                self.clear();
                self.flash = false;
                None
            },
            _ => None,
        }
    }

    /// Does what the pen did.
    fn pen(&mut self, pen: Pen) -> Damage {
        match pen {
            Pen::Down(leaf) => {
                self.strays = leaf.number != self.leaf;
                self.down = Some(leaf.view);
                self.awaited = None;
                None
            },
            Pen::Stroke(seq, _) | Pen::Snap { seq, .. } if self.strays => {
                self.ports.show(Cmd::Retire(seq));
                Some((self.area(), Class::Page))
            },
            Pen::Erase(..) | Pen::Erased | Pen::Place(_) | Pen::Placed
                if self.strays =>
            {
                None
            },
            Pen::Snap { shape, wet, seq } => {
                Some(self.write(seq, (wet, Some(shape))))
            },
            Pen::Stroke(seq, wet) => Some(self.write(seq, (wet, None))),
            Pen::Erase(at, seen) => Some(self.desk.erase(at, seen)),
            Pen::Place(at) => self.placing(at),
            Pen::Tap(at) => self.tap(at),
            Pen::Placed => {
                self.cover();
                self.desk.put(self.size)
            },
            Pen::Erased => Some(self.desk.lift()),
        }
    }

    /// Takes stroke `seq`, and the shape it was meant as. If the page moved
    /// after the pen saw it, the stroke stays with what it was written on,
    /// or, where that is out of view, as after a page turn, goes on what is
    /// in view now, where the pen was; and all is shown anew.
    fn write(
        &mut self,
        seq: u32,
        (wet, shape): (Stroke, Option<Stroke>),
    ) -> (Area, Class) {
        let seen = self.desk.seen();
        let then = self.down.take().unwrap_or(seen);
        let first = wet
            .spots()
            .next()
            .map(|spot| spot.at);
        let away = !Shape::of(&wet, &seen)
            .bounds
            .meets(self.area());
        let by = first
            .filter(|_| then != seen && away)
            .map(|at| seen.sp(then.px(at)) - at)
            .unwrap_or_default();
        let shape = shape.map(|shape| shape.moved(by));
        let stroke = (wet.moved(by), shape);
        let damage = self
            .desk
            .retire(seq, stroke, &self.ports, self.size);
        match then == seen {
            false => (self.area(), Class::Page),
            true => damage,
        }
    }

    /// Takes `news`, once nothing touches the page if it would move that.
    fn news(&mut self, news: News) -> Damage {
        if self.shifts(&news) && !self.still() {
            self.late.push(news);
            return None;
        }
        match news {
            News::Rendered(done) => {
                let shown = self.desk.sheet.accept(done);
                let quiet = |(area, _)| (area, Class::Ui);
                let shown = if self.over() { shown.map(quiet) } else { shown };
                shown.filter(|_| self.view == View::Note)
            },
            News::Set(edition) => {
                let shown = self
                    .desk
                    .sheet
                    .bind(edition, self.size);
                shown.filter(|_| self.view == View::Note)
            },
            News::Found(doc, words, places) => {
                let shown = self
                    .desk
                    .sheet
                    .hear(doc, &words, places);
                shown.filter(|_| self.view == View::Note)
            },
            News::Filed(doc, told) => {
                let known = self.entry(doc).is_some();
                let meta = match known {
                    true => Meta {
                        home: told.home,
                        ..self.ports.entry(doc)?
                    },
                    false => *told,
                };
                if !known {
                    self.house(doc, &meta);
                }
                self.desk.filed(doc, &meta);
                if meta.home == Home::Wanted {
                    self.awaited
                        .iter_mut()
                        .filter(|awaited| awaited.to.path.doc == doc)
                        .for_each(Awaited::again);
                }
                self.shelf.file(doc, meta, None);
                let cited = |awaited: &Awaited| awaited.waits(doc);
                let waits = self
                    .awaited
                    .as_ref()
                    .is_some_and(cited);
                match waits && !self.shelf.away(doc) {
                    true => self.news(News::Landed(doc, Ok(()))),
                    false => self.refile(doc),
                }
            },
            News::Landed(doc, landed) => self.landed(doc, landed),
            News::Coming(doc, far) => {
                self.awaited
                    .iter_mut()
                    .filter(|awaited| awaited.waits(doc))
                    .for_each(|awaited| awaited.far = Some(far));
                None
            },
            News::Gone(doc) => self.gone(doc),
            News::Answered(asked, state) => self.answered(&asked, state),
            News::Backing(Asked { doc, turn, .. }, false) => {
                self.desk.backed((doc, turn));
                None
            },
            News::Backing(asked, true) => {
                let told = Told::Unbacked(asked.ticket);
                self.desk
                    .hear((asked.doc, asked.turn), Some(told));
                None
            },
            News::Doing(asked, far) => {
                let progress = Progress::new(asked.ticket, far);
                self.desk.hear(
                    (asked.doc, asked.turn),
                    Some(Told::Doing(progress)),
                );
                None
            },
            News::Link(reach) => {
                self.reach(reach);
                None
            },
            News::Synced(key, theirs) => {
                self.settings.server.synced(Last {
                    print: key.as_ref().map(Hash::fingerprint),
                    vaulted: theirs
                        .vaulted
                        .map(|seconds| Stamp(1000 * seconds)),
                    version: theirs.version,
                    at: clock::stamp(),
                });
                if self.settings.rack.waits() && self.ports.waiting() == Some(0)
                {
                    self.settings.rack.sent();
                }
                if self.view == View::Settings {
                    self.measure();
                    self.count();
                }
                None
            },
            News::Rested => {
                self.settings.server.rested();
                self.settings.rack.rested();
                None
            },
            News::Stuck(doc, why) => {
                let entry = doc.and_then(|doc| self.entry(doc));
                let what = match entry {
                    Some(entry) => format!("“{}” is not sent", entry.title),
                    None => "Not all is sent".to_owned(),
                };
                self.settings
                    .server
                    .stuck(format!("{what}: {why}"));
                self.settings.rack.sent();
                if self.view == View::Settings {
                    self.count();
                }
                None
            },
            News::Queried(query, answer) => self.heard(query, answer),
            News::Paired(door, library, paired) => {
                self.paired((door, library), paired)
            },
            News::Saving(doc, why) => {
                self.desk
                    .saving(doc, why, &self.ports);
                None
            },
            News::Zoned(zone) => self.zoned(zone),
            News::Shown => {
                self.ports.arrive();
                self.ports.sweep();
                None
            },
            News::Versioned => {
                self.ports.sync();
                if self.settings.group == Group::History {
                    let past = self.ports.past();
                    self.settings.history.renew(past);
                }
                None
            },
            News::Read => {
                let shown = self.view == View::Settings;
                if shown && self.settings.group == Group::Storage {
                    self.pane();
                }
                None
            },
            News::Older(from, told) => {
                self.settings
                    .history
                    .heard(from, told);
                None
            },
            News::Wifi(air, joined) => {
                let shown = self.airing();
                self.settings
                    .wifi
                    .heard(air, joined, shown);
                if shown {
                    self.settings.open();
                }
                self.read();
                self.relook();
                None
            },
        }
    }

    /// Whether `news` moves the page on view, or puts another there, which
    /// nothing may under a pen or a finger: the rest only fills in what is on
    /// view, or says how things stand.
    fn shifts(&self, news: &News) -> bool {
        match news {
            News::Landed(doc, Ok(())) => self
                .awaited
                .as_ref()
                .is_some_and(|awaited| awaited.waits(*doc)),
            News::Answered(asked, _) => self.desk.sheet.holds(asked.doc),
            News::Set(_) => self.view == View::Note,
            News::Landed(_, Err(_))
            | News::Rendered(_)
            | News::Backing(..)
            | News::Coming(..)
            | News::Queried(..)
            | News::Paired(..)
            | News::Synced(..)
            | News::Saving(..)
            | News::Versioned
            | News::Shown
            | News::Read
            | News::Doing(..)
            | News::Stuck(..)
            | News::Filed(..)
            | News::Older(..)
            | News::Found(..)
            | News::Zoned(_)
            | News::Wifi(..)
            | News::Link(_)
            | News::Gone(_)
            | News::Rested => false,
        }
    }

    /// Whether anything waits until nothing touches the page.
    fn waits(&self) -> bool {
        self.behind || !self.late.is_empty()
    }

    /// Whether nothing touches the page: no pen, and no finger.
    fn still(&self) -> bool {
        clock::instant() >= self.stills()
    }

    /// From when nothing does, unless something touches it again.
    fn stills(&self) -> Instant {
        self.touched
            .map_or(self.rests, |until| until.max(self.rests))
    }

    /// Takes from `report` whether a finger is doing something on the page,
    /// or the pen is writing, erasing or placing, or did a moment ago. A tap
    /// says it is done.
    fn feel(&mut self, report: &Report) {
        match report {
            Report::Input(
                Event::Dragging { .. }
                | Event::Pinching { .. }
                | Event::Fingers(1..)
                | Event::Press(_),
            ) => self.touched = Some(clock::instant() + HAND),
            Report::Input(
                Event::Fingers(0)
                | Event::Pinch { .. }
                | Event::Drag { .. }
                | Event::Swipe(..)
                | Event::Tap(_)
                | Event::Dab(_)
                | Event::Palm,
            ) => self.touched = None,
            _ => {},
        }
        let more = match report {
            Report::Pen(
                Pen::Stroke(..) | Pen::Snap { .. } | Pen::Placed | Pen::Erased,
            ) => REST,
            Report::Input(Event::Tap(_)) | Report::Pen(Pen::Tap(_)) => {
                Duration::ZERO
            },
            Report::Pen(Pen::Down(_)) => HOLD,
            _ => return,
        };
        self.rests = clock::instant() + more;
    }

    /// Ends question `asked` as `state` says its job ended: on the desk if
    /// its session is open, or else in the store, the session loaded,
    /// changed, journaled and checkpointed, and the desk told why it
    /// failed, if it did.
    fn answered(&mut self, asked: &Asked, state: JobState) -> Damage {
        if self.desk.sheet.holds(asked.doc) {
            let damage =
                self.desk
                    .answered(asked, state, &self.ports, self.size);
            self.taken(asked);
            return damage.filter(|_| self.view == View::Note);
        }
        let meta = self.shelf.filed(asked.doc)?;
        let loaded = self.ports.load(asked.doc)?;
        let why = match &state {
            JobState::Failed(why) => Some(why.clone()),
            JobState::Done(_) | JobState::Cancelled | JobState::Running => None,
        };
        let params = session::asking(&loaded.doc).unwrap_or_default();
        let entry = (loaded, meta);
        let closed = sheet::closed(asked, state.ended()?, entry, &self.ports);
        self.ports.shut(asked.doc);
        self.taken(asked);
        let (settled, meta) = closed?;
        self.shelf
            .file(asked.doc, meta, None);
        let told = why
            .and_then(|why| Told::failed((why, params), &settled, asked.turn));
        self.desk
            .hear((asked.doc, asked.turn), told);
        self.refile(asked.doc)
    }

    /// Has the store let go of `asked`, if a routine asked it: its answer is
    /// in the session, or there is none to come.
    fn taken(&self, asked: &Asked) {
        if asked.routine() {
            self.ports
                .taken(asked.doc, asked.ticket);
        }
    }

    /// Draws `doc`'s preview again when it next shows, its content changed
    /// away from the desk. The frame repaints only its tile, which the
    /// scene's diff finds.
    fn refile(&mut self, doc: DocID) -> Damage {
        self.shelf.stale(doc);
        None
    }

    /// A finger tapping at `at`.
    fn tap(&mut self, at: Point) -> Damage {
        let scene = self.view();
        let id = scene.hit(at)?;
        let damage = self.touch(id);
        self.tapped = Some((at, clock::instant(), scene));
        damage
    }

    /// Whether a tap at `at` is the second of one made twice, by a finger
    /// that could not mean it, as the screen has yet to show what the first
    /// did: it is on the same widget, or on what the first put there, and
    /// not every tap on that counts.
    fn twice(&self, at: Point) -> bool {
        let Some((then, since, seen)) = &self.tapped else {
            return false;
        };
        if clock::instant() >= *since + TWICE.0 || at.gap(*then) > TWICE.1 {
            return false;
        }
        let scene = self.view();
        let (is, was) = (scene.hit(at), seen.hit(at));
        let runs = is.is_some_and(|id| scene.runs(id))
            && was.is_some_and(|id| seen.runs(id));
        !runs && (is != was || was == seen.hit(*then))
    }

    /// Does what `id`, tapped, is for.
    fn touch(&mut self, id: Id) -> Damage {
        match id {
            Id::Status => {
                self.quick ^= true;
                if self.shelf.charted() {
                    self.shelf.chart(None, self.size);
                }
                self.read();
                self.air();
                if self.quick {
                    self.ports.sync();
                }
                None
            },
            Id::Pane(id) => self.adjust(id),
            Id::Picker(picker::Id::Blank(Band::Session)) => self.session(),
            Id::Picker(picker::Id::Blank(Band::Note)) => self.blank(),
            Id::Picker(picker::Id::Template(doc)) => self.copied(doc),
            Id::Picker(picker::Id::Space) => {
                if self.shelf.make(self.size) {
                    self.shelve();
                }
                self.go(View::Library)
            },
            Id::Picker(picker::Id::Turn(band, page)) => {
                self.picker.turn(band, page);
                None
            },
            Id::Canvas(id) => {
                if let desk::Id::State(..) = id {
                    let things = self.things_of(&self.desk.asks_of());
                    self.desk.learn(things);
                    self.desk.arrange();
                }
                let trace = self.desk.trace(self.size.0);
                let outcome = self
                    .desk
                    .tap(id, &self.ports, self.size);
                let went = !matches!(outcome, Outcome::Drawn(_));
                let trace = trace.filter(|_| id.leads() && went);
                let damage = self.follow(outcome);
                match (trace, damage, &mut self.awaited) {
                    (trace, None, Some(awaited)) if trace.is_some() => {
                        awaited.trace = trace;
                    },
                    (Some(trace), Some(_), _) => self.desk.mark(trace),
                    _ => {},
                }
                damage
            },
            Id::Library(id) => {
                let outcome = self
                    .shelf
                    .tap(id, &self.ports, self.size);
                self.follow(outcome)
            },
            Id::Quick(id) => self.settle(id),
            Id::Awaited(awaited::Id::Stop) => {
                self.stop();
                None
            },
            _ => None,
        }
    }

    /// A finger held at `at`: anywhere on a panel it takes hold of it, to
    /// drag it or, let go there, to edit the panels; in the library it
    /// chooses, a template it opens, and elsewhere it is a tap.
    fn press(&mut self, at: Point) -> Damage {
        if let Some(edge) = self.paneled(at) {
            return self.hold(edge, (at, at), false);
        }
        match self.hit(at) {
            Some(Id::Library(id)) => {
                self.awaited = None;
                let outcome = self
                    .shelf
                    .hold(id, &self.ports, self.size);
                self.follow(outcome)
            },
            Some(Id::Picker(picker::Id::Template(doc))) => {
                self.open(doc.into())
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
    /// holds, or whose grip it started on, or the separator of the library's
    /// sections, or else the page on view, unless it is coming in from an edge
    /// of the screen.
    fn dragging(&mut self, from: Point, to: Point) -> Damage {
        let held = self
            .desk
            .held
            .map(|held| held.edge);
        if let Some(edge) = held.or_else(|| self.gripped(from)) {
            return self.hold(edge, (from, to), true);
        }
        if self.enters(from, to) {
            self.clear();
            return None;
        }
        if self.view == View::Library {
            return self.sizing(from, to);
        }
        self.landing([from; 2], [to; 2])
    }

    /// Outlines the sections of the library a finger moving from `from`,
    /// now at `to`, resizes, as they would be, were it lifted now.
    fn sizing(&mut self, from: Point, to: Point) -> Damage {
        let ghosts = self
            .shelf
            .landing((from, to), self.size);
        if !self.over() && !ghosts.is_empty() {
            self.outline(ghosts, Cue::Sheet);
        }
        None
    }

    /// Whether a finger moving from `from` to `to` comes in from an edge of
    /// the screen, to go somewhere else.
    fn enters(&self, from: Point, to: Point) -> bool {
        let beside = from.x < EDGE || from.x >= self.size.0 - EDGE;
        match across(from, to) {
            false => from.y < EDGE && to.y > from.y,
            true => beside,
        }
    }

    /// Holds the panel on `edge`, which the finger, now at `at`, took hold
    /// of at `from`: every panel shows its place alone, and once it moved,
    /// an outline of the one in hand goes with the finger.
    fn hold(
        &mut self,
        edge: Edge,
        (from, at): (Point, Point),
        moved: bool,
    ) -> Damage {
        self.desk.held = Some(Held {
            edge,
            moved,
            from,
            at,
        });
        let frame = self.desk.framed(edge, self.size)?;
        if moved {
            let area = frame.shift(at.x - from.x, at.y - from.y);
            self.outline(vec![area], Cue::Sheet);
        }
        None
    }

    /// Lets go of the panel in hand, if there is one: which, and all shows
    /// again as it is, without a trace of what moved.
    fn loosen(&mut self) -> Option<Held> {
        let held = self.desk.held.take()?;
        self.flash = true;
        Some(held)
    }

    /// The fingers lifted without a gesture: a panel held and never moved
    /// is let go of to edit the panels, or, if they are being edited, is
    /// tapped.
    fn release(&mut self) -> Damage {
        self.clear();
        let held = self.loosen()?;
        match (held.moved, self.desk.editing()) {
            (true, _) => None,
            (false, true) => {
                self.scene = self.view();
                self.tap(held.at)
            },
            (false, false) => self.edit(),
        }
    }

    /// The edge of the panel at `at`, in an open note.
    fn paneled(&self, at: Point) -> Option<Edge> {
        match (self.view, self.hit(at)) {
            (View::Note, Some(Id::Canvas(desk::Id::Panel(id)))) => match id {
                panels::Id::Grip(edge) => Some(edge),
                _ => self.desk.paneled(at, self.size),
            },
            _ => None,
        }
    }

    /// The edge of the panel a finger moving from `at` takes hold of at
    /// once: by its grip, or, while panels are edited, anywhere.
    fn gripped(&self, at: Point) -> Option<Edge> {
        let grip = matches!(
            self.hit(at),
            Some(Id::Canvas(desk::Id::Panel(panels::Id::Grip(_))))
        );
        self.paneled(at)
            .filter(|_| grip || self.desk.editing())
    }

    /// Moves the panel a drag from `from` to `to` moved by its grip along
    /// its edge, or docks it to another, if it did; whether it did, and what
    /// to repaint.
    fn dock(&mut self, from: Point, to: Point) -> Option<Damage> {
        self.clear();
        let held = self.loosen().map(|held| held.edge);
        let edge = held.or_else(|| self.gripped(from))?;
        let Some(panels) = self
            .desk
            .docked(edge, (from, to), self.size)
        else {
            return Some(None);
        };
        self.desk
            .unshut(edge, to, self.size);
        Some(self.arrange(Rearrangement::Keep(panels)))
    }

    /// A swipe in from the edge on `side`, from `from` to `to`: between
    /// screens, or, from the top, to the map of the spaces, unless it starts on
    /// a panel's grip, which it docks.
    fn swipe(&mut self, side: Side, from: Point, to: Point) -> Damage {
        if let Some(damage) = self.dock(from, to) {
            return damage;
        }
        match (self.view, side) {
            (_, Side::Top) => self.chart(),
            (View::Library | View::Note, Side::Right) => {
                self.under = self.view;
                self.go(View::Picker)
            },
            (View::Note, Side::Left) => self.go(View::Library),
            (View::Settings, Side::Right) => self.go(self.under),
            (View::Library, Side::Left) => self.out(),
            (View::Picker, Side::Left) => self.go(self.under),
            _ => None,
        }
    }

    /// Opens the map of the spaces over what is on view, or closes it: the
    /// document on view shows where it is on it.
    fn chart(&mut self) -> Damage {
        self.quick = false;
        let spaces = &self.settings.profile.spaces;
        let here = self.shelf.here();
        let elsewhere = match self.view {
            View::Note => {
                let doc = self.desk.doc();
                let at = doc.map(|doc| spaces.at(&doc));
                Some(self.begun.or(at).unwrap_or(here))
            },
            View::Settings | View::Picker => Some(here),
            View::Library => None,
        };
        self.shelf
            .chart(elsewhere, self.size);
        None
    }

    /// Goes to the space `id` of the library, from wherever the person is.
    fn alight(&mut self, id: u16) -> Damage {
        if self.view != View::Library {
            self.go(View::Library);
        }
        self.shelf.enter(id);
        Some((self.area(), Class::Page))
    }

    /// Goes from the library's space on view to the one around it, or, from
    /// home, to the settings.
    fn out(&mut self) -> Damage {
        if self.shelf.here() == HOME {
            return self.go(View::Settings);
        }
        self.quick = false;
        self.shelf
            .up(self.size)
            .then(|| (self.area(), Class::Page))
    }

    /// A drag moves the page on view, unless it is hardly one. It scrolls a
    /// list by whole rows: at least one, more for a longer drag, against
    /// the finger's direction. Quick settings take none.
    fn drag(&mut self, from: Point, to: Point) -> Damage {
        let charted = self.shelf.charted();
        if (self.view == View::Library || charted) && !self.quick {
            let screen = self.shelf.screen();
            let outcome = self
                .shelf
                .drag((from, to), self.size);
            if screen != self.shelf.screen() {
                self.forget();
            }
            match &outcome {
                Outcome::Shelve(Some(_)) => self.cover(),
                _ => self.clear(),
            }
            return self.follow(outcome);
        }
        if let Some(damage) = self.dock(from, to) {
            return damage;
        }
        match (self.view, self.quick) {
            (_, true) => None,
            (View::Note, _) if self.desk.editing() => None,
            (View::Note, _) if !self.desk.carded() => {
                let still = from.gap(to) < SLIP || self.enters(from, to);
                let to = if still { from } else { to };
                self.pinch([from; 2], [to; 2])
            },
            (View::Note, _) => {
                self.desk
                    .sheet
                    .drag(to.y - from.y, self.size);
                None
            },
            _ => None,
        }
    }

    /// Does what an area asked after a tap.
    fn follow(&mut self, outcome: Outcome) -> Damage {
        match outcome {
            Outcome::Open(to, None) => self.open(to),
            Outcome::Open(to, Some(meta)) => {
                self.forked(to.path.doc, *meta);
                self.open(to)
            },
            Outcome::Cited(doc, title) => self.cited(doc, &title),
            Outcome::Back(origin) => {
                let to = Location::from(&*origin);
                self.open(to)
                    .or_else(|| self.ghost(&origin))
                    .or_else(|| self.lost(&origin))
            },
            Outcome::Return(trace) => {
                let damage = self.open(trace.to.clone())?;
                self.desk
                    .retrace(&trace, self.size.0);
                Some(damage)
            },
            Outcome::Arrange(change) => self.arrange(change),
            Outcome::Shelve(damage) => {
                self.shelve();
                damage
            },
            Outcome::Drawn(damage) => damage,
            Outcome::Enter(id) => self.alight(id),
            Outcome::Change(values) => self.change(&values),
        }
    }

    /// Files `doc`, forked from the document on view, beside it.
    fn forked(&mut self, doc: DocID, meta: Meta) {
        self.shelf.file(doc, meta, None);
        let of = self.desk.doc();
        let spaces = &self.settings.profile.spaces;
        self.begun = of.map(|of| spaces.at(&of));
        self.lodge(doc);
    }

    /// Has things be as `values` say, as a control of an interactive bubble
    /// does: how the tablet is set, as one version of it, and what the
    /// library says of documents.
    fn change(&mut self, values: &[Value]) -> Damage {
        self.ports.promise(values.to_vec());
        self.ports.snapshot();
        let pieces: Vec<Piece> = values
            .iter()
            .filter_map(|value| match value {
                Value::Config(piece) => Some(piece.clone()),
                Value::Entry(..) | Value::Own(..) => None,
            })
            .collect();
        values
            .iter()
            .filter_map(|value| match value {
                Value::Entry(doc, fact) => Some((*doc, fact.clone())),
                Value::Config(_) | Value::Own(..) => None,
            })
            .fold(BTreeMap::new(), |mut all, (doc, fact)| {
                let facts: &mut Vec<Fact> = all.entry(doc).or_default();
                facts.push(fact);
                all
            })
            .into_iter()
            .for_each(|(doc, facts)| self.amend(doc, facts));
        let damage = match pieces.is_empty() {
            false => self.reset(pieces),
            true => None,
        };
        self.ports.snapshot();
        self.ports.promise(Vec::new());
        damage
    }

    /// Has the library say `facts` of `doc`, if it is one of its documents.
    fn amend(&mut self, doc: DocID, facts: Vec<Fact>) {
        let Some(mut meta) = self.entry(doc) else {
            return;
        };
        let changes: Vec<Change> = facts
            .into_iter()
            .map(Change::Fact)
            .collect();
        changes
            .iter()
            .for_each(|change| meta.apply(change));
        self.shelf.amend(doc, &changes);
        self.desk.filed(doc, &meta);
        self.ports.change(doc, changes);
    }

    /// The entry of `doc`, also if it is on view and new, and so to be in
    /// the library only once it is left.
    fn entry(&self, doc: DocID) -> Option<Meta> {
        self.desk
            .entry(doc)
            .or_else(|| self.shelf.filed(doc))
    }

    /// How what `asked` are of is, and, if there is any, what it is told by.
    fn things_of(&self, asked: &[&Value]) -> Things {
        if asked.is_empty() {
            return Things::default();
        }
        let profile = &self.settings.profile;
        let now = |value: &Value| {
            let card = |doc| Some(self.entry(doc)?.card());
            value.now(card, |part| Some(profile.piece(part)))
        };
        let title = |doc| Some(self.entry(doc)?.title);
        Things::known(asked, (&now, &title))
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
        self.worn = self
            .settings
            .arrange(self.worn, root, change);
        self.keep();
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
        if doc.is_some_and(|doc| self.settings.dress(doc, self.worn)) {
            self.keep();
        }
        if let Some(doc) = doc {
            self.lodge(doc);
        }
    }

    /// Files `doc`, on view, in the space it was begun in, if it is new.
    fn lodge(&mut self, doc: DocID) {
        if let Some(space) = self.begun.take()
            && space != HOME
        {
            self.shelf.lodge(doc, space);
            self.shelve();
        }
    }

    /// Puts `doc`, which is new here, and of which the library says `meta`, in
    /// the space that whoever filed it on the server said, if they did.
    fn house(&mut self, doc: DocID, meta: &Meta) {
        let Some(synced) = &meta.synced else {
            return;
        };
        let was = self.settings.profile.clone();
        if self
            .settings
            .profile
            .lodge(doc, &synced.card.place)
        {
            self.keep();
            self.obey(&was);
        }
    }

    /// Keeps how the library is divided, and into which spaces.
    fn shelve(&mut self) {
        self.shelf
            .keep(&mut self.settings.profile);
        self.keep();
    }

    /// Whether two fingers move the page on view: not under quick settings
    /// or the editor of the panels.
    fn pages(&self) -> bool {
        self.view == View::Note && !self.over() && !self.desk.editing()
    }

    fn pinch(&mut self, from: [Point; 2], to: [Point; 2]) -> Damage {
        self.loosen();
        let moved = self.pages()
            && self
                .desk
                .sheet
                .pinch(from, to, self.size);
        if !moved {
            self.clear();
            return None;
        }
        self.cover();
        Some((self.area(), Class::Page))
    }

    /// Outlines what the pinch from `from` to `to` would do, were it to end
    /// now, over the page as it is.
    fn landing(&mut self, from: [Point; 2], to: [Point; 2]) -> Damage {
        let (area, cue) = self
            .desk
            .sheet
            .landing(from, to, self.size)
            .filter(|_| self.pages())?;
        self.outline(vec![area], cue);
        None
    }

    /// Outlines what the pen, now at `at`, is putting on the page, where it
    /// would land.
    fn placing(&mut self, at: geom::Point) -> Damage {
        let area = self.desk.place(at, self.size)?;
        self.outline(vec![area], Cue::Sheet);
        None
    }

    fn outline(&mut self, areas: Vec<Area>, cue: Cue) {
        self.outlined = true;
        self.ports
            .show(Cmd::Outline(Outline::Round(areas, cue)));
    }

    /// Lets the outline a gesture shows, if one does, go with the whole
    /// frame that follows.
    fn cover(&mut self) {
        if mem::take(&mut self.outlined) {
            self.ports
                .show(Cmd::Outline(Outline::Drop));
        }
    }

    /// Takes away the outline a gesture shows, if one does, and any trace
    /// of it.
    fn clear(&mut self) {
        if mem::take(&mut self.outlined) {
            self.flash = true;
            self.ports
                .show(Cmd::Outline(Outline::Clear));
        }
    }

    /// Applies a tap on widget `id` of Settings. A library removed goes as the
    /// pane is left, another is removed, or one is added. An address being
    /// typed is the one meant as anything else is tapped.
    fn adjust(&mut self, id: panes::Id) -> Damage {
        let gone = match id {
            panes::Id::Rack(libraries::Id::New)
            | panes::Id::Server(server::Id::Remove)
            | panes::Id::Sidebar(_) => self.settings.rack.parted(),
            _ => None,
        };
        if !matches!(
            id,
            panes::Id::Server(
                server::Id::Steps(_) | server::Id::Cancel | server::Id::Moved
            )
        ) {
            self.moor();
        }
        let damage = self.alter(id);
        self.part(gone);
        damage
    }

    /// Has the library chosen be backed up to its server at the address being
    /// typed, if one is.
    fn moor(&mut self) {
        if let Some((library, server)) = self.settings.rack.chosen() {
            if let Some(Pairing::Keep(bond)) = server.settled() {
                self.bind(library, bond);
            }
        } else if let Some(Pairing::Keep(bond)) = self.settings.server.settled()
        {
            self.bond(&bond);
        }
    }

    /// Removes the library `gone` from the tablet, if there is one.
    fn part(&mut self, gone: Option<DeviceID>) {
        if let Some(library) = gone {
            self.ports.remove(library);
            self.stock();
        }
    }

    /// Does what a tap on widget `id` of Settings asks.
    fn alter(&mut self, id: panes::Id) -> Damage {
        match id {
            panes::Id::Sidebar(sidebar::Id::Group(group)) => {
                let wish = self.settings.choose(group);
                self.grant(wish);
                self.pane();
            },
            panes::Id::Sidebar(sidebar::Id::Exit) => {
                return self.end(After::Return);
            },
            panes::Id::History(id) => return self.recall(id),
            panes::Id::Server(id) => return self.serve(id),
            panes::Id::Wifi(id) => return self.tune(id),
            panes::Id::Rack(id) => self.visit(id),
            panes::Id::Attic(id) => {
                if let Some(what) = self.settings.attic.tap(id) {
                    self.ports
                        .query(Query::Restore(what));
                }
            },
            panes::Id::Light(part) => {
                self.light(part);
            },
            panes::Id::Shutdown => self.after = Some(After::Shutdown),
            panes::Id::Restart => self.after = Some(After::Restart),
            panes::Id::Guard(guards) => {
                return match (guards, self.guard.code) {
                    (false, Some(_)) => self.ask(Aim::Remove),
                    (true, None) => self.ask(Aim::Change),
                    _ => None,
                };
            },
            panes::Id::Recode => return self.ask(Aim::Change),
            panes::Id::Set(part, n) => {
                let piece = part
                    .choices()
                    .into_iter()
                    .nth(n.into())?;
                return self.reset(vec![piece]);
            },
            panes::Id::Roams(roams) => {
                let zone = &self.settings.profile.zone;
                let zone = (!roams).then(|| zone.clone());
                return self.reset(vec![Piece::Zone(zone)]);
            },
            panes::Id::Period(period) => self.settings.period = period,
            panes::Id::Jobs(page) => self.settings.spot.page = page,
            panes::Id::Job(id) => {
                self.settings.spot.shown = Some((id, 0));
            },
            panes::Id::Asks(page) => {
                let shown = &mut self.settings.spot.shown;
                *shown = shown.map(|(id, _)| (id, page));
            },
            panes::Id::Whole => self.settings.spot.shown = None,
            panes::Id::Session(id) => {
                let job = self.settings.profile.routine(id)?;
                return self.open(job.session.into());
            },
            panes::Id::Runs(id, on) => {
                let on = on
                    .then(|| self.ports.device())
                    .flatten();
                self.settings.run(id, on);
                self.keep();
                self.ports.snapshot();
            },
            panes::Id::Bin(id) => {
                let gone = self
                    .settings
                    .profile
                    .routine(id)
                    .cloned();
                (self.settings.spot.gone, self.settings.spot.shown) =
                    (gone, None);
                let damage = self.reset(vec![Piece::Routine(id, None)]);
                self.ports.snapshot();
                return damage;
            },
            panes::Id::Undo => {
                let job = self.settings.spot.gone.take()?;
                let piece = Piece::Routine(job.id, Some(job));
                let damage = self.reset(vec![piece]);
                self.ports.snapshot();
                return damage;
            },
            panes::Id::Unload(doc) => {
                let chosen = *self.chosen();
                self.shelf
                    .develop(doc, &self.ports, self.size.0, &chosen);
                match self.shelf.away(doc) {
                    true => self
                        .shelf
                        .want(&[doc], false, &self.ports),
                    false
                        if self
                            .shelf
                            .unload(&[doc], &self.ports)
                            == [doc] =>
                    {
                        self.desk
                            .forget(&[doc], &self.ports);
                    },
                    false => {},
                }
                self.measure();
            },
            panes::Id::Recall(doc) => {
                self.shelf
                    .want(&[doc], true, &self.ports);
            },
            panes::Id::Sidebar(sidebar::Id::Title) | panes::Id::Pane => {},
        }
        None
    }

    /// Applies a tap on widget `id` of the libraries, which may choose one, or
    /// begin to pair with the server of a new one.
    fn visit(&mut self, id: libraries::Id) {
        self.settings.server.rest();
        if let libraries::Id::Open(n) = id {
            let rack = &mut self.settings.rack;
            match rack.opens(n) {
                Some(library) if rack.nears(library) => rack.sent(),
                Some(library) => self.enter(library),
                None => {},
            }
            return;
        }
        if let Some(ask) = self.settings.rack.tap(id) {
            self.ports.join(ask, None);
        }
    }

    /// Begins to step into `library`: what was written here is kept first,
    /// and sent if the server is in reach.
    fn enter(&mut self, library: DeviceID) {
        self.forget();
        self.desk
            .sheet
            .checkpoint(&self.ports);
        self.ports.snapshot();
        self.settings
            .rack
            .begin(library, self.online);
    }

    /// Applies a tap on the History pane's widget `id`. How the tablet is set
    /// as a version is chosen is a version too, to go back to, and so is how
    /// it was left once back at the list, which begins with it.
    fn recall(&mut self, id: history::Id) -> Damage {
        if let history::Id::Version(_) | history::Id::Others = id {
            self.ports.snapshot();
        }
        if let history::Id::Others = id {
            let past = self.ports.past();
            self.settings.history.renew(past);
        }
        let now = &self.settings.profile;
        match self
            .settings
            .history
            .tap(id, now)?
        {
            Deed::Older(from) => self.ports.older(from),
            Deed::Set(pieces) => return self.reset(pieces),
        }
        None
    }

    /// Has the tablet be set as `pieces` say from now on.
    fn reset(&mut self, pieces: Vec<Piece>) -> Damage {
        let was = self.settings.profile.clone();
        pieces
            .into_iter()
            .for_each(|piece| self.settings.profile.put(piece));
        self.keep();
        self.obey(&was)
    }

    /// Has all that follows the settings follow them as they now are, `was`
    /// being how it was set: all a control of one does as it is tapped. The
    /// note on view, if there is one, is dressed as it shows.
    fn obey(&mut self, was: &Profile) -> Damage {
        let is = &self.settings.profile;
        let (then, now) = (was.settings, is.settings);
        if (&is.pages, &is.spaces) != (&was.pages, &was.spaces) {
            self.shelf.learn(is);
        }
        if (now.roams, &is.zone) != (then.roams, &was.zone) {
            clock::settle(&is.zone);
            self.seek = clock::instant();
        }
        self.readings.now = clock::now();
        self.desk.suit(&now);
        if (now.thumbs, now.answers) != (then.thumbs, then.answers) {
            self.shelf.redraw();
        }
        if self.view == View::Note {
            self.worn = match self.desk.doc() {
                None => self
                    .worn
                    .filter(|preset| self.settings.has(*preset)),
                Some(doc) => self.settings.worn(doc),
            };
            self.dress();
        }
        self.turned(self.felt)
    }

    /// Applies a tap on the widget `id` of the library Stepanova is inside,
    /// naming it, pairing, unpairing or pairing again as it asks.
    fn serve(&mut self, id: server::Id) -> Damage {
        if let Some((library, server)) = self.settings.rack.chosen() {
            let asked = server.tap(id);
            self.lend(library, id, asked);
            return None;
        }
        if id == server::Id::Name {
            let name = &self.settings.profile.spaces.home;
            self.settings.server.call(name);
            return None;
        }
        match self.settings.server.tap(id)? {
            Pairing::Pair(ask) => self.ports.join(ask, None),
            Pairing::Remove => {},
            Pairing::Keep(bond) => self.bond(&bond),
            Pairing::Sync => self.ports.sync(),
            Pairing::Unpair => {
                self.ports.unpair();
                self.reach(Reach::Down);
            },
            Pairing::Call(name) => {
                let mut spaces = self
                    .settings
                    .profile
                    .spaces
                    .clone();
                spaces.seat(HOME, &name, HOME);
                return self.reset(vec![Piece::Spaces(spaces)]);
            },
        }
        None
    }

    /// Does what a tap on widget `id` `asked` for `library`, which is chosen
    /// and Stepanova is not inside.
    fn lend(
        &mut self,
        library: DeviceID,
        id: server::Id,
        asked: Option<Pairing>,
    ) {
        let rack = &mut self.settings.rack;
        if id == server::Id::Name {
            let given = rack
                .listed()
                .map(|listed| listed.given.clone());
            if let Some((given, (_, server))) = given.zip(rack.chosen()) {
                server.call(&given);
            }
            return;
        }
        match asked {
            Some(Pairing::Remove) => rack.drop(),
            Some(Pairing::Pair(ask)) => self.ports.join(ask, Some(library)),
            Some(Pairing::Keep(bond)) => self.bind(library, bond),
            Some(Pairing::Unpair) => {
                let bond = rack
                    .listed()
                    .and_then(|listed| listed.bond.clone());
                if let Some(bond) = bond {
                    self.bind(
                        library,
                        Bond {
                            token: None,
                            ..bond
                        },
                    );
                }
            },
            Some(Pairing::Call(name)) => self.call(library, &name),
            Some(Pairing::Sync) | None => {},
        }
    }

    /// Has `library`, which is chosen and Stepanova is not inside, be called
    /// `name` from now on.
    fn call(&mut self, library: DeviceID, name: &str) {
        let mut spaces = Spaces::default();
        spaces.seat(HOME, name, HOME);
        if let Some(listed) = self.settings.rack.listed() {
            spaces
                .name(HOME)
                .clone_into(&mut listed.name);
            listed
                .given
                .clone_from(&spaces.home);
        }
        self.ports
            .dress(library, |profile| {
                profile
                    .spaces
                    .seat(HOME, name, HOME);
            });
        let named = self.ports.libraries();
        self.settings.rack.rename(&named);
    }

    /// Has `library`, which is chosen and Stepanova is not inside, be backed
    /// up to the server `bond` names from now on.
    fn bind(&mut self, library: DeviceID, bond: Bond) {
        self.ports.bind(library, &bond);
        let Some((_, server)) = self.settings.rack.chosen() else {
            return;
        };
        let stood = server.stood();
        self.ports
            .stand(Some(library), &stood);
        if let Some(listed) = self.settings.rack.listed() {
            (listed.bond, listed.stood) = (Some(bond), stood);
        }
    }

    /// Takes that `library`, which Stepanova is not inside, is backed up to the
    /// server `bond` names from now on, which knows of a `setup`, if of any.
    fn lent(
        &mut self,
        library: DeviceID,
        bond: Bond,
        setup: Option<Box<Profile>>,
    ) {
        self.ports.bind(library, &bond);
        if let Some(setup) = setup {
            self.ports
                .dress(library, |profile| {
                    if let Some(set) = outfitted(profile, *setup) {
                        *profile = set;
                    }
                });
        }
        self.stock();
        if let Some((id, server)) = self.settings.rack.chosen()
            && id == library
        {
            server.paired(bond);
        }
    }

    /// How the library Stepanova is inside stands, as it is left.
    fn stood(&self) -> Stood {
        Stood {
            docs: self.shelf.docs().len(),
            away: self.shelf.unloaded(),
            ..self.settings.server.stood()
        }
    }

    /// Takes what pairing came to, as asked for by `door` in `library`, or why
    /// to nothing: the library is backed up from now on, or another is stepped
    /// into, or what was asked by says why neither is so.
    fn paired(
        &mut self,
        (door, library): (Door, DeviceID),
        paired: Result<Paired, String>,
    ) -> Damage {
        let other = self.settings.rack.lists(library);
        let steps = self.settings.steps(door, library);
        match paired {
            Ok(Paired::Founded(library)) => self.founded(library, door),
            Ok(Paired::Here(bond, setup)) if other => {
                self.lent(library, bond, setup);
            },
            Ok(Paired::Here(bond, setup)) => {
                self.bond(&bond);
                self.settings.server.paired(bond);
                return setup.and_then(|setup| self.outfit(*setup));
            },
            Ok(Paired::There(name)) => {
                steps?.failed(format!("Already here: {name}."))
            },
            Ok(Paired::Unmet(why)) => steps?.unmet(why),
            Ok(Paired::Bare) => steps?.bare(),
            Err(why) => steps?.failed(why),
        }
        None
    }

    /// Takes that `library` was made for a server just paired with, as asked
    /// for by `door`, and steps into it if that is still being waited for.
    fn founded(&mut self, library: DeviceID, door: Door) {
        let asks = match door {
            Door::Moved | Door::This => self.settings.group == Group::Library,
            Door::New => self.settings.rack.steps.is_some(),
        };
        if !asks || self.view != View::Settings || self.covered() {
            return;
        }
        self.settings.server.leave();
        self.pane();
        self.enter(library);
    }

    /// Sets a library nobody set yet as `setup` says, what is the tablet's own
    /// aside.
    fn outfit(&mut self, setup: Profile) -> Damage {
        let was = self.settings.profile.clone();
        self.settings.profile = outfitted(&was, setup)?;
        self.keep();
        self.obey(&was)
    }

    /// Takes the server's `answer` to `query`, or why there is none: to the
    /// search or the Agent pane, as it asked.
    fn heard(
        &mut self,
        query: Query,
        answer: Result<Response, String>,
    ) -> Damage {
        let unexpected = |_| UNEXPECTED.to_owned();
        match (query, answer) {
            (Query::Search(sought), answer) => {
                let hits = match answer {
                    Ok(Response::Hits(hits)) => Ok(hits),
                    Ok(other) => Err(unexpected(other)),
                    Err(why) => Err(why),
                };
                let shown = self.shelf.found(&sought, hits);
                let library = self.view == View::Library;
                (shown && library).then(|| (self.area(), Class::Ui))
            },
            (Query::Agent, Ok(Response::Agent(state))) => {
                self.settings.agent = state;
                None
            },
            (Query::Holdings, Ok(Response::Holdings(told))) => {
                self.settings
                    .attic
                    .hear(Some(told));
                None
            },
            (Query::Holdings, _) => {
                self.settings.attic.hear(None);
                None
            },
            (Query::Restore(what), answer) => {
                self.returned(what, answer);
                None
            },
            (Query::Agent, _) => None,
        }
    }

    /// Takes the server's `answer` to having `what` back, and has it come to
    /// the tablet if it is.
    fn returned(&mut self, what: Erased, answer: Result<Response, String>) {
        let outcome = match answer {
            Ok(Response::Ack { .. } | Response::Conflict { head: Some(_) }) => {
                Ok(())
            },
            Err(why) => Err(why),
            Ok(_) => Err(UNEXPECTED.to_owned()),
        };
        if outcome.is_ok() {
            self.ports.sync();
        }
        self.settings
            .attic
            .returned(what, outcome);
    }

    /// Takes whether the server can be reached, as everything that asks
    /// it shows: Send and content search only while it is up.
    fn reach(&mut self, reach: Reach) {
        let up = reach == Reach::Up;
        self.online = up;
        self.desk.link(up);
        self.settings.server.link(reach);
        self.shelf.link(up);
        if !up {
            self.settings.rack.sent();
        }
    }

    /// Reads the tablet's facts afresh.
    fn read(&mut self) {
        let joins = self
            .tuned
            .is_some_and(|at| clock::instant() < at + JOINS);
        self.hear(Readings::take(joins));
        if self.view == View::Settings && self.settings.group == Group::Power {
            let soon = clock::instant() + TOCK;
            self.readings.stale = self.readings.stale.min(soon);
        }
    }

    /// Takes the tablet's facts as they are now, whoever asked for them: on
    /// coming online it syncs, and on going offline it no longer knows
    /// which network it is on.
    fn hear(&mut self, readings: Readings) {
        let before = self.readings.link;
        self.readings = readings;
        match (before, self.readings.link) {
            (Link::Online, Link::Online) => {},
            (_, Link::Online) => {
                self.seek = clock::instant();
                self.ports.sync();
            },
            (Link::Online, _) => self.settings.wifi.doubt(),
            _ => {},
        }
    }

    /// Whether the pane that lists the networks shows.
    fn airing(&self) -> bool {
        self.view == View::Settings && self.settings.group == Group::Network
    }

    /// Has the network service look for networks, if quick settings are
    /// open, which say which the tablet is on.
    fn air(&mut self) {
        let link = self.readings.link;
        if !self.quick || link == Link::Airplane {
            return;
        }
        if link == Link::Offline {
            self.settings.wifi.doubt();
        }
        self.ports.wifi(Errand::Look);
    }

    /// Looks for networks again soon, while something shows how the tablet
    /// stands with them and it is on none.
    fn relook(&mut self) {
        let shows = self.quick || self.airing();
        let on = self.readings.link != Link::Airplane;
        let again = shows && on && self.settings.wifi.unsettled();
        self.look = again.then(|| clock::instant() + AGAIN);
    }

    /// Turns the radios on, or off: once on, the tablet joins a network it
    /// knows by itself, which takes it some seconds.
    fn radio(&mut self, on: bool) {
        network::fly(!on);
        self.tuned = on.then(clock::instant);
        self.read();
        self.relook();
    }

    /// Applies a tap on widget `id` of the Wi-Fi pane.
    fn tune(&mut self, id: wifi::Id) -> Damage {
        let on = self.readings.link != Link::Airplane;
        if id != wifi::Id::Radio(on) {
            let wish = self.settings.wifi.tap(id);
            self.grant(wish);
        }
        None
    }

    /// Does what the Wi-Fi pane asks, if it asks anything.
    fn grant(&mut self, wish: Option<Wish>) {
        match wish {
            Some(Wish::Ask(errand)) => {
                if matches!(errand, Errand::Join(_)) {
                    self.tuned = Some(clock::instant());
                }
                self.read();
                self.ports.wifi(errand);
            },
            Some(Wish::Erase(gone)) => self.ports.erase(gone),
            Some(Wish::Radio(on)) => self.radio(on),
            None => {},
        }
    }

    /// Backs up to the server `bond` names from now on, and keeps that it
    /// does.
    fn bond(&mut self, bond: &Bond) {
        self.ports.pair(bond);
    }

    /// Whether the app stays, though the person ends it: once for each note
    /// with writing that is not saved yet. It then shows that note, whose
    /// line says why.
    fn stays(&mut self) -> bool {
        let unsaved: Vec<DocID> = self
            .desk
            .unkept()
            .filter(|doc| {
                self.desk.doc() == Some(*doc)
                    || self.shelf.filed(*doc).is_some()
            })
            .collect();
        self.warned
            .retain(|doc| unsaved.contains(doc));
        let first = unsaved
            .into_iter()
            .find(|doc| !self.warned.contains(doc));
        let Some(doc) = first else {
            return false;
        };
        self.warned.push(doc);
        self.after = None;
        let damage = self.open(doc.into());
        self.frame(damage.into_iter().collect());
        true
    }

    fn end(&mut self, after: After) -> Damage {
        say!("leaving: tapped {after:?}");
        self.after = Some(after);
        None
    }

    /// Sets the front light as a tap on `id` of the light row has it.
    fn light(&mut self, id: quick::Id) {
        let lamp = quick::lit(self.chosen().lamp, id);
        light::set(lamp.level());
        self.set(|s| s.lamp = lamp);
    }

    /// What the person chose in Settings.
    fn chosen(&self) -> &Chosen {
        &self.settings.profile.settings
    }

    /// Changes what the person chose as `change` does, and keeps it.
    fn set(&mut self, change: impl FnOnce(&mut Chosen)) {
        change(&mut self.settings.profile.settings);
        self.keep();
    }

    /// Has the store keep the profile as it now is.
    fn keep(&self) {
        self.ports
            .profile(self.settings.profile.clone());
    }

    /// The document whose preview is to be drawn while nothing else is to
    /// be done, if the library shows, or the picker.
    fn owed(&self) -> Option<DocID> {
        match self.view {
            _ if self.covered() => None,
            View::Library => self.shelf.owed(),
            View::Picker => self.shelf.wanting(),
            View::Settings | View::Note => None,
        }
    }

    /// Draws one preview the library will want: no more at a time, so that
    /// a tap meanwhile is answered at once.
    fn develop(&mut self) {
        let Some(doc) = self.owed() else {
            return;
        };
        let chosen = *self.chosen();
        self.shelf
            .develop(doc, &self.ports, self.size.0, &chosen);
        if self.view == View::Library {
            self.fill();
        }
        self.frame(Vec::new());
    }

    /// Draws the previews missing of what the library shows.
    fn fill(&mut self) {
        let chosen = *self.chosen();
        self.shelf
            .fill(&self.ports, self.size, &chosen);
    }

    /// Locks the screen as it is turned, or lets it follow the way the
    /// tablet is held again, which turns it at once.
    fn lock(&mut self) -> Damage {
        let turn = match self.settings.locked() {
            None => Some(self.turn as u8),
            Some(_) => None,
        };
        self.set(|s| s.locked = turn);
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
        let wide = turn.size(self.panel).0;
        self.turn = turn;
        self.size = turn.size(self.panel);
        self.outlined = false;
        self.loosen();
        self.ports.show(Cmd::Turn(turn));
        self.desk.sheet.widen(wide);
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
            quick::Id::Tile(quick::Tile::Airplane) => {
                self.radio(self.readings.link == Link::Airplane);
            },
            quick::Id::Tile(quick::Tile::Wifi) => {
                if self.readings.link == Link::Airplane {
                    self.radio(true);
                }
                let wish = self
                    .settings
                    .choose(sidebar::Group::Network);
                self.grant(wish);
                return self.go(View::Settings);
            },
            quick::Id::Tile(quick::Tile::Library) => {
                let wish = self
                    .settings
                    .choose(Group::Library);
                self.grant(wish);
                return self.go(View::Settings);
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
            Report::Input(Event::Tap(at) | Event::Press(at))
            | Report::Pen(Pen::Tap(at)) => !self
                .hit(*at)
                .is_some_and(|id| floater.contains(&id)),
            Report::Input(Event::Swipe(..)) => true,
            Report::Pen(pen) => !matches!(pen, Pen::Down(_)),
            _ => false,
        }
    }
}

impl Readings {
    /// The facts now, to be read again after a while, and sooner while the
    /// tablet looks for Wi-Fi.
    fn take(joins: bool) -> Self {
        let link = network::link();
        let seeks = joins && link == Link::Offline;
        let tick = match link {
            Link::Airplane | Link::Online => TICK,
            Link::Offline if seeks => PULSE,
            Link::Offline => TOCK,
        };
        Self {
            seeks,
            battery: battery::level(),
            charge: battery::charge(),
            pen: battery::pen(),
            stale: clock::instant() + tick,
            now: clock::now(),
            link,
        }
    }
}

/* Utilities for App: navigation */

impl App {
    /// Fills the shown settings pane with what it shows from elsewhere:
    /// what answers on the server for Agent, the store's footprint and what
    /// the server holds for Storage, the versions of the settings for History. Library says how
    /// its server is reached, which only trying tells.
    fn pane(&mut self) {
        if self.settings.group == Group::Agent {
            self.ports.query(Query::Agent);
        }
        if self.settings.group == Group::Network {
            self.ports.wifi(Errand::Look);
        }
        if self.settings.group == Group::Power {
            self.read();
        }
        if self.settings.group == Group::History {
            self.ports.snapshot();
            let past = self.ports.past();
            self.settings.history.open(past);
        }
        if self.settings.group == Group::Library {
            self.ports.sync();
            self.stock();
        }
        if self.settings.group == Group::Storage {
            let (spare, now) = (self.ports.spare(None), stamp());
            let open = self.desk.doc();
            let spare = spare.unwrap_or_default();
            self.settings.spare = self.shelf.idle(&spare, open, now);
            let going = self.ports.erasing();
            self.settings.attic.expect(going);
            self.ports.query(Query::Holdings);
        }
        self.measure();
        self.count();
    }

    /// Takes in which libraries the tablet holds.
    fn stock(&mut self) {
        self.settings.rack.libraries = self.ports.libraries();
        self.settings.server.steps.usual = self
            .settings
            .rack
            .libraries
            .iter()
            .all(|library| library.first || !library.inside);
    }

    /// What the library Stepanova is inside is called, if the tablet holds
    /// others.
    fn library(&self) -> Option<&str> {
        let spaces = &self.settings.profile.spaces;
        self.settings
            .rack
            .several()
            .then(|| {
                self.settings
                    .rack
                    .called(spaces.name(HOME))
            })
    }

    /// Measures the disk again, if Storage is the pane chosen.
    fn measure(&mut self) {
        if self.settings.group == Group::Storage {
            self.settings.footprint = self.ports.footprint();
        }
    }

    /// Counts again what waits to be sent, if the Library pane is the one
    /// chosen: the count has the store read every entry, so it is asked
    /// for only as the pane shows.
    fn count(&mut self) {
        if self.settings.group == Group::Library {
            let waiting = self.ports.waiting();
            let server = &mut self.settings.server;
            server.waiting(waiting);
            server.docs = self.shelf.docs().len();
            server.away = self.shelf.unloaded();
        }
    }

    /// Shows `view`. A note left for Settings stays open under them, to come
    /// back to.
    fn go(&mut self, view: View) -> Damage {
        match (self.view, view) {
            (_, View::Library) => {
                self.leave(true);
                self.desk.stray(self.size);
            },
            (View::Library | View::Note, View::Settings) => {
                self.under = self.view;
            },
            _ => {},
        }
        if self.view == View::Settings {
            self.moor();
            let wish = self.settings.leave();
            self.grant(wish);
            let gone = self.settings.rack.parted();
            self.part(gone);
        }
        self.awaited = None;
        self.clear();
        self.loosen();
        self.desk.settle();
        self.shelf.settle();
        self.quick = false;
        match view {
            View::Settings => {
                self.read();
                self.settings.open();
                self.pane();
            },
            View::Note => {
                let doc = self.desk.doc();
                if let Some(doc) = doc {
                    self.worn = self.settings.worn(doc);
                }
                self.desk
                    .met(self.shelf.recent(doc, RECENT));
                self.dress();
                self.leaf += 1;
            },
            View::Library | View::Picker => {},
        }
        self.view = view;
        Some((self.area(), Class::Page))
    }

    fn blank(&mut self) -> Damage {
        self.leave(true);
        self.desk.blank();
        self.worn = None;
        self.begun = Some(self.shelf.here());
        self.go(View::Note)
    }

    fn session(&mut self) -> Damage {
        self.leave(true);
        self.desk
            .session(self.size.0, &self.ports);
        self.worn = None;
        self.begun = Some(self.shelf.here());
        self.go(View::Note)
    }

    /// Begins a new document as a copy of template `doc`, once its content
    /// is here; or says that it does not read.
    fn copied(&mut self, doc: DocID) -> Damage {
        self.awaited = None;
        if self.shelf.away(doc) {
            self.fetch(doc.into());
            if let Some(awaited) = &mut self.awaited {
                awaited.copied = true;
            }
            return None;
        }
        let source = self.shelf.filed(doc)?;
        let Some(template) = self.ports.look(doc) else {
            return self.unread(doc.into());
        };
        self.leave(true);
        self.under = View::Library;
        let look = (self.chosen().answers, self.size.0);
        let begun = self
            .desk
            .copy((&source, &template.doc), look, &self.ports);
        if begun.is_none() {
            return self.unread(doc.into());
        }
        self.worn = None;
        self.begun = Some(self.shelf.here());
        self.go(View::Note)
    }

    /// Goes to `to`: opens its document unless it is open, shows the version it
    /// names, if any, read-only, and brings its region into view; or says that
    /// it does not read. If that version is no longer there to read, it is the
    /// working copy that shows; and if the document's content is on the server
    /// alone, the reader stays where they are until it has come back.
    fn open(&mut self, to: Location) -> Damage {
        self.awaited = None;
        if self.shelf.away(to.path.doc) {
            self.fetch(to);
            return None;
        }
        let here = self.desk.doc() == Some(to.path.doc);
        let damage = match (here, self.view) {
            (true, View::Note) => (self.area(), Class::Page),
            (true, _) => self.go(View::Note)?,
            (false, _) => match self.load(to.path.doc) {
                Some(damage) => damage,
                None => return self.unread(to),
            },
        };
        let head = to.version.filter(|head| {
            self.desk.sheet.shows(Some(*head))
                || !self
                    .desk
                    .stands(*head, &to, &self.ports)
        });
        let version =
            head.and_then(|head| Some((head, self.ports.version(head)?)));
        let late = head.is_some() && version.is_none();
        self.desk
            .recall(version, self.size);
        self.desk
            .sheet
            .bring(&to.path, self.size);
        if late && let Some(meta) = self.shelf.filed(to.path.doc) {
            self.awaited = Some(Awaited::late(to, &meta.title));
        }
        Some(damage)
    }

    /// Says that the document of `to` does not read, if there is one: the
    /// reader stays where they are.
    fn unread(&mut self, to: Location) -> Damage {
        let meta = self.shelf.filed(to.path.doc)?;
        self.awaited = Some(Awaited::unread(to, &meta.title));
        None
    }

    /// Goes to `doc`, which an answer calls `title`: if the tablet has not
    /// heard of it, once it has come from the server, which is asked now.
    fn cited(&mut self, doc: DocID, title: &str) -> Damage {
        if self.shelf.filed(doc).is_some() {
            return self.open(doc.into());
        }
        self.awaited = Some(Awaited::new(doc.into(), title));
        self.ports.sync();
        None
    }

    /// Has the document of `to` come back from the server, to go to `to`
    /// once it has.
    fn fetch(&mut self, to: Location) {
        let Some(meta) = self.shelf.filed(to.path.doc) else {
            return;
        };
        let doc = to.path.doc;
        let mut awaited = Awaited::new(to, &meta.title);
        let alone = self.ports.alone();
        awaited.why = alone.then(|| UNPAIRED.to_owned());
        self.awaited = Some(awaited);
        self.shelf
            .want(&[doc], true, &self.ports);
    }

    /// Stops waiting for a document, which stays on the server if it has
    /// not come yet.
    fn stop(&mut self) {
        let doc = self
            .awaited
            .take()
            .map(|awaited| awaited.to.path.doc)
            .filter(|doc| self.shelf.away(*doc));
        if let Some(doc) = doc {
            self.shelf
                .want(&[doc], false, &self.ports);
        }
    }

    /// Takes `doc` as having come back from the server, and opens it if the
    /// person still waits for it; or as staying there, as `landed` says.
    fn landed(&mut self, doc: DocID, landed: Landed) -> Damage {
        let home = match &landed {
            Err((_, true)) => return None,
            Err((_, false)) => Home::Server,
            Ok(()) => Home::Device,
        };
        self.shelf.house(&[doc], home);
        if self.view == View::Settings {
            self.measure();
        }
        let waits = |awaited: &mut Awaited| awaited.waits(doc);
        if let Err((why, _)) = landed {
            let awaited = self.awaited.as_mut();
            if let Some(awaited) = awaited.filter(|a| a.waits(doc)) {
                awaited.why = Some(why);
            }
            return None;
        }
        let Some(awaited) = self.awaited.take_if(waits) else {
            return self.refile(doc);
        };
        if awaited.copied {
            return self.copied(doc);
        }
        let damage = self.open(awaited.to)?;
        if let Some(trace) = awaited.trace {
            self.desk.mark(trace);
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
        let paper = Paper::of(&version, self.chosen().answers, &self.ports)?;
        self.leave(true);
        let pages = (paper, self.size.0);
        self.desk
            .ghost(origin, version, pages);
        let damage = self.go(View::Note);
        self.desk
            .sheet
            .bring(&origin.path, self.size);
        damage
    }

    /// Says that neither the document `origin` names nor the version of it
    /// is there to go to, unless the document is on its way.
    fn lost(&mut self, origin: &Origin) -> Damage {
        if self.awaited.is_none() {
            let to = Location::from(origin);
            self.awaited = Some(Awaited::lost(to, &origin.cite));
        }
        None
    }

    /// Leaves the open note and opens `doc`, hidden or not, as links lead
    /// to hidden documents too.
    fn load(&mut self, doc: DocID) -> Damage {
        self.shelf.filed(doc)?;
        let loaded = self.ports.load(doc)?;
        let paper = Paper::of(&loaded.doc, self.chosen().answers, &self.ports);
        let Some(paper) = paper else {
            self.ports.shut(doc);
            return None;
        };
        self.leave(true);
        let meta = Meta {
            news: false,
            ..self.shelf.filed(doc)?
        };
        let (width, open) = (self.size.0, self.chosen().open);
        let meta = self
            .desk
            .open(doc, meta, loaded, paper, width, open);
        self.desk
            .sheet
            .arrive(self.shelf.arrivals(doc));
        let changes = vec![
            Change::Opened(meta.opened),
            Change::Links(meta.links.clone()),
            Change::Count(meta.count),
            Change::News(false),
        ];
        self.shelf.file(doc, meta, None);
        self.ports.change(doc, changes);
        self.go(View::Note)
    }

    /// Deletes for good what the library deleted, and lets go of what the
    /// buffer took from it.
    fn forget(&mut self) {
        let (gone, unloaded) = self.shelf.forget(&self.ports);
        self.desk
            .forget(&unloaded, &self.ports);
        self.lose(&gone);
    }

    /// Lets go of what the buffer and the settings have of `gone`, which
    /// are deleted.
    fn lose(&mut self, gone: &[DocID]) {
        self.desk.forget(gone, &self.ports);
        if self.settings.undress(gone) {
            self.keep();
        }
    }

    /// Takes `doc`, deleted elsewhere, out of the library.
    fn gone(&mut self, doc: DocID) -> Damage {
        self.awaited
            .take_if(|awaited| awaited.waits(doc));
        self.shelf.lose(doc);
        self.lose(&[doc]);
        let here = self.desk.doc();
        self.desk
            .met(self.shelf.recent(here, RECENT));
        if self.view == View::Settings {
            self.measure();
        }
        None
    }

    /// Leaves the open note, if any, filing it, with a preview if `drawn`:
    /// one that was begun and has nothing in it is nowhere.
    fn leave(&mut self, drawn: bool) {
        let covering = self
            .desk
            .doc()
            .filter(|doc| drawn && self.ports.covering(*doc));
        let thumbs = covering.map(|_| self.chosen().thumbs);
        let drew = covering.is_some_and(|doc| self.shelf.drew(doc));
        let left = self
            .desk
            .leave(&self.ports, self.size, (thumbs, drew));
        if let Some(doc) = covering {
            self.ports.covered(doc);
        }
        if let Some((doc, meta, picture)) = left {
            self.lodge(doc);
            let changes = meta
                .last
                .map(|last| Change::Fact(Fact::Last(Some(last))))
                .into_iter()
                .chain([
                    Change::Links(meta.links.clone()),
                    Change::Count(meta.count),
                ])
                .collect();
            self.shelf.file(doc, meta, picture);
            self.ports.shut(doc);
            self.ports.change(doc, changes);
        }
        self.begun = None;
    }
}

/* Utilities for App: steps */

impl App {
    /// Takes in `reports`, one batch: what each changes, then the session's
    /// turns arranged anew, the note's edits journaled, and the frame
    /// shown. How soon another tap comes is counted from then: a hand is not
    /// slower as the app is.
    fn step(&mut self, reports: impl IntoIterator<Item = Report>) {
        let begun = clock::instant();
        let mut damage: Vec<(Area, Class)> = reports
            .into_iter()
            .filter_map(|report| self.report(report))
            .collect();
        let things = self.things_of(&self.desk.asks_of());
        self.behind = !self.desk.knows(&things) && !self.still();
        if !self.behind {
            self.desk.learn(things);
        }
        damage.extend(self.desk.arrange());
        if self.shown() {
            damage.extend(self.desk.sheet.beat(self.area()));
        }
        self.desk.sheet.save(&self.ports);
        if self.view == View::Note {
            self.wear();
        }
        self.shelf.awaits = self.awaited.is_some();
        if self.view == View::Library {
            self.fill();
        }
        self.frame(damage);
        if mem::take(&mut self.flash) {
            self.ports.show(Cmd::Clean);
        }
        self.tapped
            .iter_mut()
            .filter(|(_, since, _)| *since >= begun)
            .for_each(|(_, since, _)| *since = clock::instant());
    }
}

/* Utilities for App: frames */

impl App {
    fn frame(&mut self, content: Vec<(Area, Class)>) {
        if self.view == View::Note {
            self.desk
                .sheet
                .prepare(self.area(), &self.ports);
        }
        self.arm();
        let leaf = Leaf {
            view: self.desk.seen(),
            number: self.leaf,
        };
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
        if strips.is_empty() && leaf == self.told.0 {
            return;
        }
        self.told.0 = leaf;
        let holes = self.scene.holes().to_vec();
        self.ports.show(Cmd::Frame {
            pads: self.scene.pads().to_vec(),
            strips,
            holes,
            leaf,
        });
    }

    /// Tells the screen what the pen does, if that is news: nothing on a
    /// covered screen. It is told ahead of the frame that shows it, which
    /// may take a while to paint.
    fn arm(&mut self) {
        let nib = match self.covered() {
            false => self.desk.nib(),
            true => Nib::Rest,
        };
        if nib != self.told.1 {
            self.told.1 = nib;
            self.ports.show(Cmd::Nib(nib));
        }
    }

    fn view(&self) -> Scene<Id> {
        let mut scene = Scene::new();
        let size = self.size;
        if self.asleep.is_some() {
            asleep::view(&mut scene, Id::Asleep, size, self.library());
            return scene;
        }
        if let Some(lock) = &self.lock {
            scene.nest(|scene| lock.view(scene, size));
            return scene;
        }
        if self.view != View::Note {
            scene.hole(self.area());
        }
        match self.view {
            View::Settings => {
                let jobs = self
                    .settings
                    .jobs(self.ports.device(), |doc| {
                        Some(self.entry(doc)?.title)
                    });
                let idle = self
                    .shelf
                    .freeing(&self.settings.spare);
                let facts = self.facts();
                scene.nest(|scene| {
                    self.settings
                        .view(scene, size, (&facts, &jobs, &idle));
                });
            },
            View::Library => scene.nest(|scene| self.shelf.view(scene, size)),
            View::Picker => {
                let templates = self.shelf.templates();
                scene.nest(|scene| {
                    self.picker
                        .view(scene, size, &templates)
                });
            },
            View::Note => scene.nest(|scene| self.desk.view(scene, size)),
        }
        if let Some(awaited) = &self.awaited {
            let returns = self.view == View::Note && self.desk.returns();
            let lift = if returns { awaited::LIFT } else { 0 };
            let types = self.view == View::Library && self.shelf.typing();
            let lift = if types { HEIGHT } else { lift };
            let above = (size.0, size.1 - lift);
            scene.nest(|scene| awaited.view(scene, above, self.online));
        }
        scene.nest(|scene| self.shelf.overlay(scene, size));
        let icon = match self.readings.link {
            Link::Airplane => Icon::Airplane,
            Link::Offline => Icon::Offline,
            Link::Online => Icon::Network,
        };
        let status = (icon, self.readings.battery);
        widget::status(&mut scene, Id::Status, size.0, status);
        if self.quick {
            let facts = self.facts();
            let wifi = self.settings.told(&facts);
            let name = self
                .settings
                .profile
                .spaces
                .name(HOME);
            let name = self.settings.rack.called(name);
            let stands = self
                .settings
                .server
                .stands(facts.clock);
            let named = ((wifi.0.as_str(), wifi.1), (name, &*stands));
            scene.nest(|scene| quick::view(scene, size, &facts, named));
        }
        scene
    }

    fn facts(&self) -> Facts {
        Facts {
            clock: self.chosen().clock,
            battery: self.readings.battery,
            charge: self.readings.charge,
            link: self.readings.link,
            pen: self.readings.pen,
            seeks: self.readings.seeks,
            now: self.readings.now,
            locked: self.settings.locked().is_some(),
            guarded: self.guard.code.is_some(),
            lamp: self.chosen().lamp,
        }
    }

    fn strip(&self, area: Area, class: Class) -> Strip {
        let mut strip = Strip::new(area, class);
        if self.view == View::Note && !self.covered() {
            self.desk.sheet.paint(&mut strip);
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

/// A library set as `was`, if nobody set it yet, set as `setup` says, what is
/// the tablet's own aside.
fn outfitted(was: &Profile, setup: Profile) -> Option<Profile> {
    let bare = Profile::default().on(was);
    bare.changes(was)
        .is_empty()
        .then(|| {
            Settings::known(Profile {
                spent: setup.spent.max(was.spent),
                ..setup.on(was)
            })
        })
}

#[cfg(test)]
mod test {
    mod leads;
    mod pages;
    mod person;
    mod places;
    mod rests;
    mod steps;
    mod twice;

    use super::*;

    use std::fs;
    use std::fs::Permissions;
    use std::hint::black_box;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::mpsc::Sender;
    use std::sync::mpsc::channel;
    use std::thread;

    use stepanova_core::applet;
    use stepanova_core::applet::Applet;
    use stepanova_core::applet::Control;
    use stepanova_core::applet::Part;
    use stepanova_core::applet::State;
    use stepanova_core::backdrop::Again;
    use stepanova_core::backdrop::Backdrop;
    use stepanova_core::color::Color;
    use stepanova_core::config;
    use stepanova_core::digest::digest;
    use stepanova_core::edit::Edit;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Pdf;
    use stepanova_core::glyph::Stroke;
    use stepanova_core::glyph::Tree;
    use stepanova_core::meta::Root;
    use stepanova_core::pack::daily;
    use stepanova_core::pack::saying;
    use stepanova_core::panels::LONGEST;
    use stepanova_core::path::Path;
    use stepanova_core::path::Selector;
    use stepanova_core::portal::Stamped;
    use stepanova_core::profile::Clock;
    use stepanova_core::profile::Docked;
    use stepanova_core::profile::Hand;
    use stepanova_core::profile::Open;
    use stepanova_core::profile::Size;
    use stepanova_core::richtext::Block;
    use stepanova_core::richtext::Inline;
    use stepanova_core::routine::Routine;
    use stepanova_core::session;
    use stepanova_core::session::Answer;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Stage;
    use stepanova_core::session::Tier;
    use stepanova_core::session::Turn;
    use stepanova_core::shelves::Filter;
    use stepanova_core::shelves::Page;
    use stepanova_core::shelves::Section;
    use stepanova_core::shelves::Shelves;
    use stepanova_core::spaces::Spaces;
    use stepanova_core::version::Bump;
    use stepanova_core::wire::Address;
    use stepanova_core::wire::Held;
    use stepanova_core::wire::Hello;
    use stepanova_core::wire::Holdings;
    use stepanova_epub::pack;
    use stepanova_pdf::book::Book;
    use stepanova_pdf::book::Bytes;
    use stepanova_pdf::pack::letter;
    use stepanova_ui::book::pack::counted;
    use stepanova_ui::book::setting::Dial;
    use stepanova_ui::ink::Ink;
    use stepanova_ui::ink::Mark;
    use stepanova_ui::ink::Nib;
    use stepanova_ui::ink::Width;
    use stepanova_ui::keyboard::Key;
    use stepanova_ui::scene::Look;
    use stepanova_ui::scene::Node;
    use stepanova_ui::viewport::Viewport;
    use stepanova_ui::widget::Edge;
    use tempfile::TempDir;
    use tempfile::tempdir;
    use tiny_skia::Pixmap;

    use crate::canvas::desk::test::commands;
    use crate::canvas::panels::Item;
    use crate::canvas::panels::Paging;
    use crate::canvas::panels::Param;
    use crate::canvas::panels::Tool;
    use crate::canvas::reading::Reading;
    use crate::library::content::Sought;
    use crate::library::select::Action;
    use crate::os::clock::stamp;
    use crate::os::wifi::Air;
    use crate::os::wifi::Lock;
    use crate::os::wifi::Network;
    use crate::ports::Goal;
    use crate::ports::Input;
    use crate::reader::worker::Job;
    use crate::settings::attic;
    use crate::settings::pairing::Id as Typing;
    use crate::settings::sidebar::Group;
    use crate::store::docs::Loaded;
    use crate::store::docs::Store;
    use crate::store::docs::Task;
    use crate::store::docs::test::Stocked;
    use crate::store::elsewhere::Fate;
    use crate::store::libraries::Libraries;
    use crate::store::libraries::test::two;
    use crate::sync::Command;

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

    fn find(app: &App, id: impl Into<Id>) -> Option<Point> {
        app.scene.find(id.into())
    }

    /// The first tab that leads back to where what is under it is from.
    fn back(app: &App) -> Id {
        app.scene
            .ids()
            .into_iter()
            .find(|id| matches!(id, Id::Canvas(desk::Id::Back(_))))
            .expect("a tab at the source")
    }

    /// The first forward tab on view.
    fn forward(app: &App) -> Id {
        app.scene
            .ids()
            .into_iter()
            .find(|id| matches!(id, Id::Canvas(desk::Id::Forward(_))))
            .expect("a forward tab")
    }

    /// An app on a real store, and the fresh directory it is in.
    fn stored() -> (Stocked, App) {
        let (dir, app, _) = shown();
        (dir, app)
    }

    /// As [`stored`], with what the screen is told.
    fn shown() -> (Stocked, App, Receiver<Input>) {
        let (dir, tasks) = Stocked::new();
        let (tx, rx) = channel();
        let ports = Ports::new(tx, tasks, channel().0);
        let mut app = App::new(
            ports,
            (1620, 2160),
            Vec::new(),
            Profile::default(),
        );
        app.frame(vec![(app.area(), Class::Page)]);
        (dir, app, rx)
    }

    /// As [`stored`], a new note on view with one stroke in it.
    fn written() -> (Stocked, App) {
        let (dir, mut app) = stored();
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        (dir, app)
    }

    /// A stroke of `width` through `points`.
    fn drawn(width: Width, points: &[(i32, i32)]) -> Stroke {
        inked(Viewport::default(), width, points)
    }

    /// The same, where the page shows as `view` has it.
    fn inked(view: Viewport, width: Width, points: &[(i32, i32)]) -> Stroke {
        let mark = Mark::ink(width, Color::Black);
        let mut ink = Ink::new(mark, view);
        points.iter().for_each(|&(x, y)| {
            ink.push(Point::new(x, y), 100);
        });
        ink.glyph().unwrap()
    }

    /// A stroke across from `(500, y)`.
    fn line(y: i32) -> Stroke {
        drawn(Width::Medium, &[(500, y), (700, y + 20)])
    }

    fn stroke() -> Stroke {
        line(500)
    }

    /// Takes up the lasso, and lassoes what lies between rows 450 and 700,
    /// as stroke `seq`.
    fn lasso(app: &mut App, seq: u32) {
        tap(app, panels::Id::Tool(Tool::Lasso));
        let around = [
            (450, 450),
            (760, 450),
            (760, 700),
            (450, 700),
            (450, 460),
        ];
        act(
            app,
            Report::Pen(Pen::Stroke(seq, drawn(Width::Thin, &around))),
        );
    }

    /// Takes up the paste tool, and touches row `y` with it.
    fn paste(app: &mut App, y: i32) {
        tap(app, panels::Id::Tool(Tool::Paste));
        let at = spot(app, (500, y));
        act(app, Report::Pen(Pen::Place(at)));
        act(app, Report::Pen(Pen::Placed));
    }

    fn act(app: &mut App, report: Report) {
        app.step([report]);
    }

    /// Where on the page `at`, a pixel, is.
    fn spot(app: &App, at: (i32, i32)) -> geom::Point {
        app.desk
            .seen()
            .sp(Point::new(at.0, at.1))
    }

    /// A swipe in from the edge on `side`, across the screen's middle.
    fn swiped(side: Side) -> Report {
        let path = match side {
            Side::Left => [Point::new(10, 1000), Point::new(600, 1000)],
            Side::Right => [Point::new(1610, 1000), Point::new(1000, 1000)],
            Side::Top => [Point::new(800, 10), Point::new(800, 600)],
        };
        Event::Swipe(side, path).into()
    }

    fn note() -> (App, Receiver<Input>, Receiver<Task>) {
        let (mut app, rx, tasks) = app();
        act(&mut app, swiped(Side::Right));
        act(&mut app, Report::Pen(Pen::Tap(BLANK)));
        while rx.try_recv().is_ok() {}
        (app, rx, tasks)
    }

    /// Answers from now on, as the store does, that all is durable: the
    /// app waits to hear it before the tablet sleeps.
    fn durable(tasks: Receiver<Task>) {
        thread::spawn(move || {
            tasks.iter().for_each(|task| {
                if let Task::Flush(done) = task {
                    let _ = done.send(());
                }
            });
        });
    }

    fn library() -> (App, Receiver<Task>) {
        let (mut app, _rx, tasks) = note();
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        act(&mut app, swiped(Side::Left));
        while tasks.try_recv().is_ok() {}
        (app, tasks)
    }

    /// Holds a finger at `at`, and lets go there.
    fn held(app: &mut App, at: Point) {
        act(app, Event::Press(at).into());
        act(app, Event::Fingers(0).into());
    }

    /// Taps widget `id`, which must show, and tells where.
    fn tap(app: &mut App, id: impl Into<Id>) -> Point {
        let id = id.into();
        let at = find(app, id).unwrap_or_else(|| panic!("{id:?}"));
        app.tapped = None;
        act(app, Report::Pen(Pen::Tap(at)));
        at
    }

    fn shows(app: &App, id: impl Into<Id>) -> bool {
        find(app, id).is_some()
    }

    /// Where the screen, told what is in `rx`, shows the note from.
    fn seen(rx: &Receiver<Input>) -> Viewport {
        rx.try_iter()
            .filter_map(|input| match input {
                Input::Cmd(Cmd::Frame { leaf, .. }) => Some(leaf.view),
                _ => None,
            })
            .last()
            .expect("the screen was told")
    }

    /// Mints the next minor version of the note on view.
    fn mint(app: &mut App) {
        tap(app, panels::Id::Version);
        tap(app, versions::Id::Bump(Bump::Minor));
        tap(app, versions::Id::Close);
    }

    /// The library, its one note deleted, and that not yet final.
    fn deleted() -> (App, Receiver<Task>) {
        let (mut app, tasks) = library();
        act(&mut app, Event::Press(THUMB).into());
        app.shelf
            .choose(select::Id::Delete, &app.ports);
        (app, tasks)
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
        held(&mut app, UNDO);
        assert!(arranging(&app), "even with nothing written");
        tap(&mut app, editor::Id::Close);
        assert!(!arranging(&app));
    }

    #[test]
    fn what_is_arranged_in_a_note_is_worn_by_every_note_at_once() {
        let (mut app, _rx, tasks) = note();
        held(&mut app, UNDO);
        let lasso = Tool::Lasso;
        tap(&mut app, editor::Id::Item(Item::Tool(lasso)));
        tap(&mut app, panels::Id::Place(Edge::Left, 0));
        let kept = tasks
            .try_iter()
            .any(|task| matches!(task, Task::Profile(_)));
        assert!(kept, "kept as it is made");
        act(&mut app, swiped(Side::Left));
        act(&mut app, swiped(Side::Right));
        act(&mut app, Report::Pen(Pen::Tap(BLANK)));
        assert!(!arranging(&app), "the editor stays with its note");
        let lasso = Some(Id::from(panels::Id::Tool(lasso)));
        assert_eq!(first(&app), lasso, "another note wears it");
    }

    #[test]
    fn a_preset_is_for_the_note_that_wears_it_even_before_it_is_written_in() {
        let (mut app, _rx, _tasks) = note();
        held(&mut app, UNDO);
        tap(&mut app, editor::Id::New);
        let pen = editor::Id::Item(Item::Tool(Tool::Pen));
        tap(&mut app, pen);
        tap(&mut app, pen);
        tap(&mut app, editor::Id::Close);
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        let doc = app.desk.doc().expect("written in");
        assert_eq!(app.settings.worn(doc), Some(1));
        let pen = Some(Id::from(panels::Id::Tool(Tool::Pen)));
        assert_ne!(first(&app), pen, "without its pen");
        act(&mut app, swiped(Side::Left));
        act(&mut app, swiped(Side::Right));
        act(&mut app, Report::Pen(Pen::Tap(BLANK)));
        assert_eq!(first(&app), pen, "others have theirs");
    }

    #[test]
    fn a_panel_held_anywhere_is_dragged_or_let_go_of_to_be_edited() {
        let (mut app, rx, _tasks) = note();
        let tool = panels::Id::Tool(Tool::Highlighter);
        let from = find(&app, tool).expect("a tool, not the grip");
        let to = Point::new(1500, 1000);
        act(&mut app, Event::Press(from).into());
        assert!(outlines(&rx).is_empty(), "no outline yet");
        let places = |app: &App| -> Vec<Area> {
            app.scene
                .nodes()
                .iter()
                .filter(|node| matches!(node.look, Look::Dashes { .. }))
                .map(|node| node.area)
                .collect()
        };
        let still = places(&app);
        assert_eq!(still.len(), 2, "every panel is a place");
        assert!(!shows(&app, tool), "with nothing in it");
        act(&mut app, Event::Dragging { from, to }.into());
        let shown = outlines(&rx);
        let [Outline::Round(held, Cue::Sheet)] = &shown[..] else {
            panic!("the panel, under the finger: {shown:?}");
        };
        assert!(held[0].contains(to));
        assert_ne!(places(&app), still, "and where it would dock");
        act(
            &mut app,
            Event::Swipe(Side::Left, [from, to]).into(),
        );
        assert_eq!(app.view, View::Note, "no swipe to the library");
        let ended: Vec<Cmd> = commands(&rx);
        assert!(matches!(
            ended[..],
            [Cmd::Outline(Outline::Clear), .., Cmd::Clean]
        ));
        assert!(places(&app).is_empty() && shows(&app, tool));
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
        tap(&mut app, add);
        tap(&mut app, arrange::Id::Filter(3, 2));
        let kept = tasks
            .try_iter()
            .filter_map(|task| match task {
                Task::Profile(profile) => {
                    let mut page = profile
                        .pages
                        .first()?
                        .base(false)
                        .clone();
                    Some(page.section(3)?.filter.clone())
                },
                _ => None,
            })
            .last();
        assert_eq!(
            kept,
            Some(Filter::Kind(Root::Pdf)),
            "as it is made"
        );
        tap(&mut app, arrange::Id::Done);
        let find = |app: &App, id: arrange::Id| app.scene.find(id.into());
        assert!(find(&app, arrange::Id::Done).is_none());
        let titled = Point::new(100, 122);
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
    fn sections_are_outlined_where_they_will_be_while_they_are_resized() {
        let (mut app, rx, _tasks) = note();
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        act(&mut app, swiped(Side::Left));
        let blank = Point::new(1200, 1900);
        act(&mut app, Event::Press(blank).into());
        tap(&mut app, arrange::Id::Divide(1, true));
        let (from, to) = (Point::new(800, 1080), Point::new(800, 1300));
        act(&mut app, Event::Dragging { from, to }.into());
        let shown = outlines(&rx);
        let [Outline::Round(ghosts, Cue::Sheet)] = &shown[..] else {
            panic!("an outline: {shown:?}");
        };
        assert_eq!(ghosts.len(), 2, "both sections");
        let foot = ghosts[0].bounds().unwrap().3;
        let top = ghosts[1].bounds().unwrap().1;
        assert!(
            foot < to.y && to.y < top,
            "either side of the finger"
        );
        act(&mut app, Event::Drag { from, to }.into());
        assert_eq!(outlines(&rx), [Outline::Drop], "the page follows");
        act(
            &mut app,
            Event::Dragging { from: to, to: from }.into(),
        );
        act(&mut app, Event::Fingers(0).into());
        assert_eq!(outlines(&rx).last(), Some(&Outline::Clear));
        tap(&mut app, arrange::Id::Done);
        act(&mut app, Event::Dragging { from, to }.into());
        assert!(outlines(&rx).is_empty(), "only while arranged");
    }

    #[test]
    fn the_screen_turns_as_the_tablet_is_held_unless_it_is_locked() {
        let (mut app, rx, tasks) = note();
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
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
    fn wifi_coming_back_is_told_and_networks_are_joined_from_settings() {
        let (mut app, _rx, _tasks) = app();
        app.readings.link = Link::Offline;
        app.radio(true);
        assert!(
            app.readings.seeks,
            "it says so while it takes seconds"
        );
        clock::pass(JOINS);
        app.read();
        assert!(!app.readings.seeks, "but not for ever");
        app.go(View::Settings);
        app.settings.choose(Group::Network);
        let network = Network {
            name: "Home".into(),
            strength: 60,
            lock: Lock::Password,
            known: false,
        };
        let air = Air {
            networks: vec![network],
            looked: true,
            ..Air::default()
        };
        act(
            &mut app,
            Report::News(News::Wifi(Some(air), None)),
        );
        assert!(app.look.is_some(), "on none, it looks again");
        tap(&mut app, wifi::Id::Network(0));
        assert!(shows(&app, wifi::Id::Password), "without leaving");
        app.go(View::Library);
        app.go(View::Settings);
        app.scene = app.view();
        assert!(
            !shows(&app, wifi::Id::Password),
            "nor left behind"
        );
    }

    #[test]
    fn what_shows_how_the_server_is_reached_has_it_tried_first() {
        let (mut app, _rx, _) = app();
        let (sync, commands) = channel();
        app.ports = app.ports.syncing(sync);
        let asked = || commands.try_iter().count();
        app.go(View::Library);
        app.frame(Vec::new());
        asked();
        tap(&mut app, Id::Status);
        assert_eq!(asked(), 1, "quick settings");
        tap(&mut app, quick::Id::Outside);
        assert_eq!(asked(), 0, "nothing once they close");
        app.go(View::Settings);
        app.frame(Vec::new());
        tap(&mut app, sidebar::Id::Group(Group::About));
        assert_eq!(asked(), 0, "nor for what does not say");
        tap(&mut app, sidebar::Id::Group(Group::Library));
        assert_eq!(asked(), 1, "the server's own page");
    }

    #[test]
    fn the_wifi_tile_leads_to_the_networks_and_a_swipe_back_to_the_note() {
        let (mut app, _rx, _tasks) = note();
        app.readings.link = Link::Airplane;
        tap(&mut app, Id::Status);
        assert!(app.quick);
        tap(&mut app, quick::Id::Tile(quick::Tile::Wifi));
        assert!(app.view == View::Settings && !app.quick);
        assert!(
            app.airing(),
            "the networks, whatever showed before"
        );
        let from = Point::new(1610, 1000);
        let back = Event::Swipe(Side::Right, [from, Point::new(900, 1000)]);
        act(&mut app, Report::Input(back));
        assert_eq!(app.view, View::Note, "not the library");
        app.go(View::Library);
        app.go(View::Settings);
        act(&mut app, Report::Input(back));
        assert_eq!(app.view, View::Library);
    }

    #[test]
    fn left_alone_the_tablet_sleeps_unless_it_never_does() {
        let (mut app, _rx, tasks) = note();
        durable(tasks);
        let long = Duration::from_secs(21 * 60);
        clock::pass(long);
        app.settings.profile.settings.idle = 0;
        app.due();
        assert!(app.asleep.is_none(), "never");
        app.settings.profile.settings.idle = 20;
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        app.due();
        assert!(app.asleep.is_none(), "written in just now");
        clock::pass(long);
        app.due();
        assert!(app.asleep.is_some());
        act(&mut app, Event::Wake.into());
        app.due();
        assert!(app.asleep.is_none(), "awake, it is not alone");
    }

    #[test]
    fn with_a_passcode_waking_asks_for_it_and_nothing_goes_round_it() {
        let (mut app, _rx, tasks) = note();
        let dir = tempdir().unwrap();
        let libraries = Arc::new(Libraries::open(dir.path()).unwrap());
        app.ports = app
            .ports
            .reporting(channel().0, DeviceID::new([1; 16]))
            .within(Arc::clone(&libraries));
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        app.ask(Aim::Change);
        app.frame(Vec::new());
        let typed = |app: &mut App, code: &str| {
            code.bytes().for_each(|byte| {
                let digit = Id::Lock(lock::Id::Digit(byte - b'0'));
                let at = app
                    .scene
                    .find(digit)
                    .expect("the pad");
                act(app, Report::Pen(Pen::Tap(at)));
            });
        };
        typed(&mut app, "0417");
        typed(&mut app, "0417");
        let undo = Id::from(panels::Id::Undo);
        assert!(app.scene.find(undo).is_some(), "set, and back");
        assert!(
            libraries
                .passcode()
                .unwrap()
                .is_some(),
            "kept"
        );
        durable(tasks);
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
    fn what_was_just_written_is_backed_up_before_sleep() {
        let (_dir, mut app) = written();
        let (sync, commands) = channel();
        app.ports = app.ports.syncing(sync);
        let doc = app.desk.doc().unwrap();
        act(&mut app, Event::Power.into());
        let sent: Vec<Command> = commands.try_iter().collect();
        let both = [Command::Sync; 2];
        assert_eq!(sent, both, "and how the tablet is set");
        let loaded = app.ports.load(doc).unwrap();
        assert_eq!((loaded.kept, loaded.seq), (1, 1), "checkpointed");
        act(&mut app, Event::Power.into());
        act(&mut app, Report::Pen(Pen::Stroke(2, line(800))));
        act(&mut app, swiped(Side::Left));
        let loaded = app.ports.load(doc).unwrap();
        assert_eq!(
            (loaded.kept, loaded.seq),
            (2, 2),
            "and written on"
        );
    }

    #[test]
    fn asleep_the_tablet_hides_all_and_wakes_where_it_was() {
        let (mut app, rx, _) = note();
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        let undo = Id::from(panels::Id::Undo);
        assert!(app.scene.find(undo).is_some());
        act(&mut app, Event::Power.into());
        assert!(
            app.scene.find(undo).is_none(),
            "a screen of its own"
        );
        while rx.try_recv().is_ok() {}
        act(&mut app, Event::Tap(UNDO).into());
        act(&mut app, Report::Pen(Pen::Tap(UNDO)));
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
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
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
    fn an_untouched_note_never_reaches_the_library() {
        let (mut app, _rx, tasks) = note();
        act(&mut app, swiped(Side::Left));
        assert_eq!(app.view, View::Library);
        assert!(app.shelf.shown() == 0);
        assert!(tasks.try_recv().is_err());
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
        act(&mut app, Report::Pen(Pen::Tap(BLANK)));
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
        act(&mut app, Report::Pen(Pen::Stroke(2, stroke())));
        let erase = Pen::Erase(Point::new(600, 510), app.desk.seen());
        act(&mut app, Report::Pen(erase));
        act(&mut app, swiped(Side::Right));
        assert!(
            tasks
                .try_iter()
                .all(|t| !matches!(t, Task::Create { .. }))
        );
    }

    #[test]
    fn a_note_left_for_settings_is_come_back_to_and_then_filed() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        act(
            &mut app,
            Report::Pen(Pen::Tap(Point::new(1575, 31))),
        );
        tap(&mut app, quick::Id::Tile(quick::Tile::Settings));
        assert_eq!(app.view, View::Settings);
        act(
            &mut app,
            Report::Pen(Pen::Tap(Point::new(1552, 84))),
        );
        assert_eq!(app.view, View::Settings, "no close button");
        act(&mut app, swiped(Side::Right));
        assert_eq!(app.view, View::Note);
        assert_eq!(app.desk.len(), 1, "with what was written");
        act(&mut app, swiped(Side::Left));
        assert_eq!(app.view, View::Library);
        assert_eq!(app.shelf.shown(), 1);
    }

    #[test]
    fn a_note_left_for_the_picker_and_settings_is_come_back_to() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        act(&mut app, swiped(Side::Right));
        assert_eq!(app.view, View::Picker);
        act(
            &mut app,
            Report::Pen(Pen::Tap(Point::new(1575, 31))),
        );
        tap(&mut app, quick::Id::Tile(quick::Tile::Settings));
        assert_eq!(app.view, View::Settings);
        act(&mut app, swiped(Side::Right));
        assert_eq!(app.view, View::Note);
        act(&mut app, swiped(Side::Left));
        assert_eq!(app.shelf.shown(), 1);
    }

    #[test]
    fn back_from_a_link_the_pen_writes_where_the_note_shows() {
        let (_dir, mut app, rx) = shown();
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        lasso(&mut app, 2);
        tap(&mut app, Act::Link);
        paste(&mut app, 1200);
        let look = app
            .desk
            .trace(1620)
            .unwrap()
            .view
            .shift(0, 300);
        act(
            &mut app,
            Event::Drag {
                from: Point::new(800, 1300),
                to: Point::new(800, 1000),
            }
            .into(),
        );
        assert_eq!(seen(&rx), look, "scrolled");
        let back = back(&app);
        tap(&mut app, back);
        assert_ne!(seen(&rx), look, "at the other end");
        tap(&mut app, desk::Id::Return);
        assert_eq!(app.desk.trace(1620).unwrap().view, look);
        assert_eq!(seen(&rx), look, "and the screen knows");
    }

    #[test]
    fn ink_begun_on_one_note_never_lands_on_another() {
        let (_dir, mut app, rx) = shown();
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        let first = app.desk.doc().unwrap();
        act(&mut app, swiped(Side::Left));
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Pen(Pen::Stroke(2, line(800))));
        let here = app.told.0;
        app.shelf
            .house(&[first], Home::Server);
        app.follow(Outcome::Open(first.into(), None));
        assert!(app.awaited.is_some());
        clock::pass(REST);
        act(
            &mut app,
            Report::News(News::Landed(first, Ok(()))),
        );
        assert_eq!(app.desk.doc(), Some(first));
        let strokes = app.desk.len();
        let _ = rx.try_iter().count();
        act(&mut app, Report::Pen(Pen::Down(here)));
        let erase = Pen::Erase(Point::new(550, 500), app.desk.seen());
        act(&mut app, Report::Pen(erase));
        act(&mut app, Report::Pen(Pen::Erased));
        act(&mut app, Report::Pen(Pen::Stroke(3, line(1200))));
        assert_eq!(app.desk.len(), strokes, "nothing came or went");
        let retired = rx
            .try_iter()
            .any(|input| matches!(input, Input::Cmd(Cmd::Retire(3))));
        assert!(retired, "the screen lets go of it");
        let leaf = app.told.0;
        act(&mut app, Report::Pen(Pen::Down(leaf)));
        act(&mut app, Report::Pen(Pen::Stroke(4, line(1200))));
        assert_eq!(app.desk.len(), strokes + 1);
    }

    #[test]
    fn writing_on_ends_the_wait_for_another_document() {
        let (_dir, mut app) = written();
        let first = app.desk.doc().unwrap();
        act(&mut app, swiped(Side::Left));
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Pen(Pen::Stroke(2, line(800))));
        let here = app.desk.doc();
        app.shelf
            .house(&[first], Home::Server);
        app.follow(Outcome::Open(first.into(), None));
        let leaf = app.told.0;
        act(&mut app, Report::Pen(Pen::Down(leaf)));
        act(
            &mut app,
            Report::News(News::Landed(first, Ok(()))),
        );
        assert_eq!(app.desk.doc(), here, "before the pen has lifted");
    }

    #[test]
    fn turned_while_asleep_it_wakes_the_way_it_is_held() {
        let (mut app, _rx, tasks) = note();
        durable(tasks);
        act(&mut app, Event::Power.into());
        act(&mut app, Event::Turn(Facing::Right).into());
        assert_eq!(app.size, (1620, 2160), "not while it sleeps");
        act(&mut app, Event::Power.into());
        assert_eq!(app.size, (2160, 1620));
    }

    #[test]
    fn previews_out_of_sight_are_drawn_one_at_a_time_when_nothing_else_is() {
        let mut app = shelved(40);
        app.fill();
        let left = |app: &App| {
            let owed = (0..40)
                .map(|n| DocID::new([n; 16]))
                .filter(|doc| app.shelf.lacks(*doc));
            owed.count()
        };
        let before = left(&app);
        assert!(
            (1..40).contains(&before),
            "those on view: {before}"
        );
        app.develop();
        assert_eq!(left(&app), before - 1);
        act(&mut app, swiped(Side::Right));
        assert_eq!(app.view, View::Picker);
        assert_eq!(app.owed(), None, "not while something else shows");
    }

    #[test]
    fn it_syncs_on_coming_online_whoever_saw_it_first() {
        let (tx, _rx) = channel();
        let (commands, heard) = channel();
        let ports = Ports::new(tx, channel().0, channel().0).syncing(commands);
        let mut app = App::new(
            ports,
            (1620, 2160),
            Vec::new(),
            Profile::default(),
        );
        let linked = |link| Readings {
            link,
            ..Readings::take(false)
        };
        app.hear(linked(Link::Offline));
        let _ = heard.try_iter().count();
        app.hear(linked(Link::Online));
        assert_eq!(heard.try_iter().count(), 1);
        app.hear(linked(Link::Online));
        assert_eq!(heard.try_iter().count(), 0, "once");
    }

    #[test]
    fn a_page_dragged_out_and_back_leaves_no_outline() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        let (from, to) = (Point::new(800, 1000), Point::new(800, 1300));
        act(&mut app, Event::Fingers(1).into());
        act(&mut app, Event::Dragging { from, to }.into());
        assert!(app.outlined);
        act(
            &mut app,
            Event::Dragging { from, to: from }.into(),
        );
        act(&mut app, Event::Fingers(0).into());
        assert!(!app.outlined);
    }

    #[test]
    fn a_panel_brought_back_to_its_place_is_let_go_of() {
        let (mut app, _rx, _tasks) = note();
        let from = find(&app, panels::Id::Grip(Edge::Left)).unwrap();
        let to = Point::new(700, 1000);
        act(&mut app, Event::Fingers(1).into());
        act(&mut app, Event::Dragging { from, to }.into());
        assert!(
            !shows(&app, panels::Id::Tool(Tool::Pen)),
            "in hand"
        );
        act(
            &mut app,
            Event::Dragging { from, to: from }.into(),
        );
        act(&mut app, Event::Fingers(0).into());
        assert!(app.desk.held.is_none());
        assert!(shows(&app, panels::Id::Tool(Tool::Pen)));
    }

    #[test]
    fn a_slip_of_a_tap_does_not_turn_the_library() {
        let mut app = shelved(3);
        let from = Point::new(800, 1000);
        let drag = |x| {
            Event::Drag {
                from,
                to: Point::new(x, 1003),
            }
            .into()
        };
        let shown = app.shelf.screen();
        act(&mut app, drag(775));
        assert_eq!(app.shelf.screen(), shown);
        act(&mut app, drag(500));
        assert_ne!(app.shelf.screen(), shown);
    }

    #[test]
    fn a_dab_leaves_undo_and_a_turned_screen_lets_go_of_it() {
        let (mut app, _tasks) = deleted();
        act(&mut app, Event::Dab(Point::new(800, 1500)).into());
        assert!(app.shelf.undoable(), "a palm changes nothing");
        let from = Point::new(1200, 1000);
        let to = Point::new(400, 1080);
        act(&mut app, Event::Drag { from, to }.into());
        assert!(!app.shelf.undoable());
    }

    /// The library of `count` notes, "Note 0" opened last, framed once.
    fn shelved(count: u8) -> App {
        listed(count, channel().0)
    }

    /// As [`shelved`], over the store that takes `tasks`.
    fn listed(count: u8, tasks: Sender<Task>) -> App {
        let now = stamp();
        let catalog: Vec<(DocID, Meta)> = (0..count)
            .map(|n| {
                let opened = Stamp(now.0 - i64::from(n));
                let meta = Meta {
                    opened,
                    ..Meta::new(format!("Note {n}"), now)
                };
                (DocID::new([n; 16]), meta)
            })
            .collect();
        let (tx, _rx) = channel();
        let ports = Ports::new(tx, tasks, channel().0);
        let mut app =
            App::new(ports, (1620, 2160), catalog, Profile::default());
        app.frame(vec![(app.area(), Class::Page)]);
        app
    }

    /// The news that `doc` is `meta` on the server, once the store has it so.
    fn theirs(app: &App, doc: DocID, meta: Meta) -> Report {
        let entry = meta.clone();
        let act = move |store: &mut Store| {
            fs::create_dir_all(store.dir(doc))?;
            store.file(doc, &entry)
        };
        app.ports
            .hand(Task::Sync(Box::new(act)));
        Report::News(News::Filed(doc, Box::new(meta)))
    }

    #[test]
    fn versions_mint_show_past_ones_read_only_and_fork_them() {
        let (_dir, mut app) = written();
        let note = app.desk.doc().unwrap();
        let version = |id: versions::Id| Id::from(id);
        tap(&mut app, panels::Id::Version);
        assert!(shows(&app, version(versions::Id::Working)));
        tap(&mut app, version(versions::Id::Bump(Bump::Minor)));
        assert!(
            !shows(&app, version(versions::Id::Working)),
            "nothing changed since 0.1.0"
        );
        tap(&mut app, version(versions::Id::Close));
        act(&mut app, Report::Pen(Pen::Stroke(2, stroke())));
        tap(&mut app, panels::Id::Undo);
        tap(&mut app, panels::Id::Version);
        assert!(
            !shows(&app, version(versions::Id::Working)),
            "an edit undone changes nothing"
        );
        tap(&mut app, version(versions::Id::Close));
        act(&mut app, Report::Pen(Pen::Stroke(3, stroke())));
        assert_eq!(app.desk.len(), 2);
        tap(&mut app, panels::Id::Version);
        tap(&mut app, version(versions::Id::Version(0)));
        tap(&mut app, version(versions::Id::Close));
        act(&mut app, Report::Pen(Pen::Stroke(4, stroke())));
        assert_eq!(app.desk.len(), 2, "a past version takes no ink");
        assert!(!shows(&app, panels::Id::Undo));
        tap(&mut app, panels::Id::Version);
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
    }

    #[test]
    fn turning_screens_lets_go_of_undo() {
        let mut app = shelved(3);
        let tap = |app: &mut App, id: Id, held: bool| {
            let at = find(app, id).unwrap_or_else(|| panic!("{id:?}"));
            let report = match held {
                true => Event::Press(at).into(),
                false => Report::Pen(Pen::Tap(at)),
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
        assert!(!shows(&app, undo), "and nothing covers the keys");
        let left = Event::Drag {
            from: Point::new(1200, 1000),
            to: Point::new(400, 1080),
        };
        act(&mut app, left.into());
        let second = Id::from(grid::Id::Doc(DocID::new([1; 16])));
        assert!(shows(&app, second), "back on the grid");
    }

    #[test]
    fn a_lasso_chooses_strokes_and_delete_removes_them() {
        let (mut app, _rx, _tasks) = app();
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        lasso(&mut app, 2);
        assert_eq!(app.desk.len(), 1, "a lasso writes nothing");
        tap(&mut app, Act::Delete);
        assert_eq!(app.desk.len(), 0, "what it chose is deleted");
        assert!(!shows(&app, Act::Delete));
        tap(&mut app, panels::Id::Undo);
        assert_eq!(app.desk.len(), 1, "and undone in one step");
    }

    #[test]
    fn a_copy_pastes_as_a_portal_and_the_pen_goes_back() {
        let (_dir, mut app) = written();
        lasso(&mut app, 2);
        tap(&mut app, Act::Copy);
        assert!(
            app.desk.due().is_none(),
            "a copy leaves nothing to wait for"
        );
        tap(&mut app, panels::Id::Tool(Tool::Paste));
        assert!(
            shows(&app, panels::Id::Entry(0)),
            "the paste tool lists the copy"
        );
        paste(&mut app, 1200);
        assert_eq!(
            app.desk.len(),
            2,
            "the stroke and its copy, unframed"
        );
        let lasso = Id::from(panels::Id::Tool(Tool::Lasso));
        let held = app
            .scene
            .nodes()
            .iter()
            .any(|node| {
                node.id == lasso && matches!(node.look, Look::Fill { .. })
            });
        assert!(held, "the pen goes back to the lasso");
    }

    #[test]
    fn what_is_pasted_is_outlined_until_the_pen_lifts() {
        let (_dir, mut app, rx) = shown();
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        lasso(&mut app, 2);
        tap(&mut app, Act::Copy);
        tap(&mut app, panels::Id::Tool(Tool::Paste));
        outlines(&rx);
        [(500, 900), (600, 1000)]
            .map(|at| spot(&app, at))
            .into_iter()
            .for_each(|at| act(&mut app, Report::Pen(Pen::Place(at))));
        let shown = outlines(&rx);
        assert!(
            matches!(
                shown[..],
                [Outline::Round(_, Cue::Sheet), Outline::Round(..)]
            ),
            "{shown:?}"
        );
        act(&mut app, Report::Pen(Pen::Placed));
        assert_eq!(
            outlines(&rx),
            [Outline::Drop],
            "what follows covers it"
        );
    }

    #[test]
    fn a_link_leads_back_to_its_version_and_the_source_on_to_it() {
        let (_dir, mut app) = written();
        lasso(&mut app, 2);
        tap(&mut app, Act::Link);
        paste(&mut app, 1200);
        let back = back(&app);
        assert!(shows(&app, panels::Id::Undo));
        tap(&mut app, back);
        assert_eq!(app.view, View::Note);
        assert!(
            !shows(&app, panels::Id::Undo),
            "the source opens as it was linked, read-only"
        );
        let returns = Id::from(desk::Id::Return);
        tap(&mut app, returns);
        assert!(
            shows(&app, panels::Id::Undo),
            "and leads back to the working copy the tab was on"
        );
        assert!(!shows(&app, returns), "with nowhere further back");
        tap(&mut app, back);
        let on = forward(&app);
        assert!(shows(&app, on), "the source leads on to its link");
        tap(&mut app, on);
        assert!(
            shows(&app, panels::Id::Undo),
            "back to the working copy, where the link sits"
        );
        assert!(shows(&app, returns), "from there back too");
        act(&mut app, Report::Pen(Pen::Stroke(4, line(1700))));
        act(&mut app, Report::Pen(Pen::Stroke(5, line(1800))));
        tap(&mut app, panels::Id::Tool(Tool::Pen));
        act(&mut app, Report::Pen(Pen::Stroke(6, line(1900))));
        assert!(
            !shows(&app, returns),
            "until something is written"
        );
    }

    #[test]
    fn a_link_to_a_note_unchanged_since_opens_it_to_write_on() {
        let (_dir, mut app) = written();
        let source = app.desk.doc();
        lasso(&mut app, 2);
        tap(&mut app, Act::Link);
        act(&mut app, swiped(Side::Left));
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        paste(&mut app, 1200);
        let holder = app.desk.doc().unwrap();
        let follow = |app: &mut App| {
            tap(app, back(app));
            assert_eq!(app.desk.doc(), source);
            shows(app, panels::Id::Undo)
        };
        assert!(
            follow(&mut app),
            "the note itself, as it was linked"
        );
        tap(&mut app, panels::Id::Tool(Tool::Pen));
        act(&mut app, Report::Pen(Pen::Stroke(7, line(1700))));
        act(&mut app, swiped(Side::Left));
        act(&mut app, Event::Tap(Point::new(560, 300)).into());
        assert_eq!(app.desk.doc(), Some(holder));
        assert!(!follow(&mut app), "as it was linked, read-only");
    }

    #[test]
    fn a_region_linked_twice_lists_both_and_goes_to_either() {
        let (_dir, mut app) = written();
        lasso(&mut app, 2);
        tap(&mut app, Act::Link);
        [1200, 1600]
            .into_iter()
            .for_each(|y| paste(&mut app, y));
        let on = forward(&app);
        tap(&mut app, on);
        let row = |n| Id::from(destinations::Id::Row(n));
        assert!(shows(&app, row(0)), "the newest");
        assert!(shows(&app, row(1)), "and the other");
        tap(&mut app, row(1));
        assert!(!shows(&app, row(0)), "the card closes on going");
    }

    #[test]
    fn a_link_to_a_document_that_is_gone_opens_its_version() {
        let (_dir, mut app) = written();
        mint(&mut app);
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
        app.follow(Outcome::Back(Box::new(origin.clone())));
        assert_eq!(app.view, View::Note);
        app.scene = app.view();
        assert!(!shows(&app, panels::Id::Undo), "read-only");
        tap(&mut app, panels::Id::Version);
        tap(&mut app, versions::Id::Version(0));
        assert!(
            !shows(&app, panels::Id::Undo),
            "no working copy to go back to"
        );
        assert_eq!(app.desk.len(), 0, "no ink of its own");
        act(&mut app, swiped(Side::Left));
        app.follow(Outcome::Back(Box::new(Origin {
            version: Stamped {
                head: Hash::of(b"gone"),
                ..origin.version
            },
            ..origin
        })));
        assert_eq!(app.view, View::Library, "nowhere to go");
        app.scene = app.view();
        tap(&mut app, awaited::Id::Stop);
        assert!(app.awaited.is_none(), "it said so");
    }

    #[test]
    fn a_note_that_does_not_read_says_so_and_stays_shut() {
        let (dir, mut app) = written();
        let doc = app.desk.doc().unwrap();
        act(&mut app, swiped(Side::Left));
        assert!(app.ports.load(doc).is_some(), "saved");
        app.ports.shut(doc);
        fs::remove_dir_all(dir.path().join("objects")).unwrap();
        app.follow(Outcome::Open(doc.into(), None));
        assert_eq!(app.view, View::Library);
        app.scene = app.view();
        tap(&mut app, awaited::Id::Stop);
        assert!(app.awaited.is_none(), "it said so");
    }

    #[test]
    fn a_link_to_a_version_that_is_gone_opens_the_note_as_it_is() {
        let (_dir, mut app) = written();
        let doc = app.desk.doc().unwrap();
        act(&mut app, swiped(Side::Left));
        let to = Location {
            version: Some(Hash::of(b"gone")),
            path: doc.into(),
        };
        app.follow(Outcome::Open(to, None));
        assert_eq!(
            (app.view, app.desk.doc()),
            (View::Note, Some(doc))
        );
        assert!(app.awaited.is_some(), "it says so");
        let down = Pen::Down(Leaf {
            view: app.desk.seen(),
            number: app.leaf,
        });
        act(&mut app, Report::Pen(down));
        assert!(app.awaited.is_none(), "until one goes on");
        act(&mut app, Report::Pen(Pen::Stroke(2, line(900))));
        assert_eq!(app.desk.len(), 2, "and it can be written on");
    }

    #[test]
    fn leaving_a_note_keeps_the_entry_a_pull_filed_while_it_was_open() {
        let (_dir, mut app) = written();
        let doc = app.desk.doc().unwrap();
        act(&mut app, swiped(Side::Left));
        app.follow(Outcome::Open(doc.into(), None));
        let other = Meta {
            title: "Renamed elsewhere".into(),
            locked: true,
            ..app.shelf.filed(doc).unwrap()
        };
        let news = theirs(&app, doc, other);
        act(&mut app, news);
        act(&mut app, swiped(Side::Left));
        assert_eq!(app.view, View::Library);
        let after = app.shelf.filed(doc).unwrap();
        assert_eq!(
            (after.title.as_str(), after.locked),
            ("Renamed elsewhere", true)
        );
    }

    #[test]
    fn a_note_a_pull_locks_while_open_takes_no_more_ink() {
        let (_dir, mut app) = written();
        let doc = app.desk.doc().unwrap();
        let other = Meta {
            locked: true,
            ..Meta::new("Note".into(), stamp())
        };
        let news = theirs(&app, doc, other);
        act(&mut app, news);
        act(&mut app, Report::Pen(Pen::Stroke(2, stroke())));
        let strokes = app.desk.len();
        assert_eq!(strokes, 1);
    }

    /// The library of a real store, its one note marked as on the server
    /// alone, and that note tapped.
    fn sought() -> (Stocked, App, DocID) {
        let (dir, mut app) = written();
        act(&mut app, swiped(Side::Left));
        let doc = app.shelf.docs()[0];
        app.shelf
            .house(&[doc], Home::Server);
        act(&mut app, Report::Pen(Pen::Tap(THUMB)));
        assert_eq!(app.view, View::Library, "nothing to open yet");
        assert!(shows(&app, awaited::Id::Stop));
        (dir, app, doc)
    }

    #[test]
    fn a_document_on_the_server_opens_once_it_has_come_back() {
        let (_dir, mut app, doc) = sought();
        let later = Err(("The server is busy.".to_owned(), true));
        act(&mut app, Report::News(News::Landed(doc, later)));
        assert!(
            app.awaited
                .as_ref()
                .unwrap()
                .why
                .is_none()
        );
        act(&mut app, Report::News(News::Landed(doc, Ok(()))));
        assert_eq!(app.view, View::Note);
        assert_eq!(app.desk.doc(), Some(doc));
        assert!(!shows(&app, awaited::Id::Stop));
        assert!(!app.shelf.away(doc));
    }

    #[test]
    fn a_document_that_comes_back_shows_how_far_it_is() {
        let (_dir, mut app, doc) = sought();
        let drawn = |app: &App| app.view().nodes().len();
        app.online = true;
        let before = drawn(&app);
        let other = News::Coming(DocID::new([9; 16]), (1, 3));
        act(&mut app, Report::News(other));
        assert_eq!(drawn(&app), before, "another");
        act(&mut app, Report::News(News::Coming(doc, (1, 3))));
        assert!(drawn(&app) > before);
        app.online = false;
        assert_eq!(drawn(&app), before, "it does not come now");
    }

    #[test]
    fn what_no_server_has_stays_and_what_one_has_waits_for_it() {
        let (_dir, mut app) = written();
        act(&mut app, swiped(Side::Left));
        let doc = app.shelf.docs()[0];
        app.ports = app
            .ports
            .reporting(channel().0, DeviceID::new([1; 16]));
        assert!(app.ports.alone());
        assert!(
            app.ports
                .spare(None)
                .unwrap()
                .is_empty()
        );
        app.shelf
            .house(&[doc], Home::Server);
        act(&mut app, Report::Pen(Pen::Tap(THUMB)));
        let why = app
            .awaited
            .as_ref()
            .unwrap()
            .why
            .clone();
        assert_eq!(why.as_deref(), Some(UNPAIRED));
    }

    #[test]
    fn a_document_waited_for_no_longer_does_not_open_by_itself() {
        let (_dir, mut app, doc) = sought();
        tap(&mut app, awaited::Id::Stop);
        assert!(!shows(&app, awaited::Id::Stop));
        act(&mut app, Report::News(News::Landed(doc, Ok(()))));
        assert_eq!(app.view, View::Library);
    }

    #[test]
    fn a_document_the_server_refuses_says_why_and_stays_away() {
        let (_dir, mut app, doc) = sought();
        let gone = Err(("It is not there.".to_owned(), false));
        act(&mut app, Report::News(News::Landed(doc, gone)));
        let why = app
            .awaited
            .as_ref()
            .unwrap()
            .why
            .clone();
        assert_eq!(why.as_deref(), Some("It is not there."));
        assert_eq!(app.view, View::Library);
        tap(&mut app, awaited::Id::Stop);
        assert!(app.awaited.is_none() && app.shelf.away(doc));
    }

    /// The picker of a real store, which has a template, kept out of the
    /// library: "Weekly", a note with a stroke on lines printed in grey.
    fn offering() -> (Stocked, App, DocID) {
        printed("0 0 600 100", "M0 40H600V60H0Z")
    }

    /// The same, a grey `path` printed again and again in place of the
    /// lines, each time in a box of `size`.
    fn printed(size: &str, path: &str) -> (Stocked, App, DocID) {
        let (dir, mut app) = stored();
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{size}\">\
             <path d=\"{path}\" fill=\"#808080\"/></svg>"
        );
        let drawing = app.ports.put(svg.into()).unwrap();
        let backdrop = Backdrop {
            again: Again::Below,
            source: drawing,
            drawing,
        };
        let mut content = Doc::new(Body::Canvas);
        [Body::Backdrop(backdrop), Body::Stroke(line(1000))]
            .into_iter()
            .zip(0..)
            .for_each(|(body, at)| {
                let tree = Tree::leaf(GlyphID(content.next()), body);
                let parent = GlyphID::ROOT;
                let edit = Edit::insert(parent, at, tree);
                content.apply(&edit).unwrap();
            });
        let doc = DocID::new([7; 16]);
        let mut meta = Meta::new("Weekly".into(), Stamp(0));
        meta.work.tags = vec!["Plans".into(), "Template".into()];
        meta.hidden = true;
        app.ports
            .fork(doc, meta.clone(), &content)
            .unwrap();
        app.shelf.file(doc, meta, None);
        act(&mut app, swiped(Side::Right));
        assert_eq!(app.view, View::Picker);
        (dir, app, doc)
    }

    /// The colour of the pixel the open document shows at `(x, y)`.
    fn pixel(app: &App, x: i32, y: i32) -> u32 {
        let area = Area::sized(x, y, 1, 1);
        app.strip(area, Class::Page).pixels[0] & 0xff_ffff
    }

    #[test]
    #[ignore = "a measure, not a test: run it in a release build"]
    fn how_long_a_frame_takes() {
        let mean = |most: u32, act: &mut dyn FnMut()| {
            let since = Instant::now();
            (0..most).for_each(|_| act());
            since.elapsed() / most
        };
        let measure = |name: &str, app: &App| {
            let scene = app.view();
            let seen = mean(200, &mut || {
                black_box(app.view());
            });
            let told = mean(200, &mut || {
                black_box(scene.diff(&app.scene));
            });
            let page = mean(10, &mut || {
                black_box(app.strip(app.area(), Class::Page));
            });
            println!("{name}: scene {seen:?}, diff {told:?}, page {page:?}");
        };
        let dots: String = (0..40)
            .map(|n| format!("M{} 7h1v1h-1z", 15 * n + 7))
            .collect();
        let rings: String = (0..400)
            .map(|n| {
                format!(
                    "M{} {}q9 -20 18 0z",
                    n % 20 * 30,
                    n / 20 * 40 + 20
                )
            })
            .collect();
        [
            ("dots", "0 0 600 15", &dots),
            ("rings", "0 0 600 800", &rings),
        ]
        .into_iter()
        .for_each(|(name, size, path)| {
            let (_dir, mut app, template) = printed(size, path);
            measure("picker", &app);
            tap(&mut app, picker::Id::Template(template));
            measure(name, &app);
        });
        let (_dir, mut app) = written();
        measure("a note", &app);
        app.go(View::Library);
        measure("library", &app);
        app.go(View::Settings);
        measure("settings", &app);
        app.step([]);
        tap(&mut app, sidebar::Id::Group(Group::Agent));
        measure("agent", &app);
    }

    #[test]
    fn a_template_begins_a_copy_kept_only_once_it_is_written_in() {
        let (_dir, mut app, template) = offering();
        tap(&mut app, picker::Id::Template(template));
        assert_eq!(app.view, View::Note);
        assert!(app.desk.doc().is_none(), "not in the store yet");
        assert_eq!(app.desk.len(), 1, "with its stroke");
        assert_eq!(pixel(&app, 800, 160), 0x80_8080, "on its paper");
        assert_eq!(
            pixel(&app, 800, 478),
            0x80_8080,
            "and again below"
        );
        assert_ne!(pixel(&app, 800, 300), 0x80_8080);
        act(&mut app, swiped(Side::Left));
        assert_eq!(app.shelf.docs(), [template], "left as it was");
        act(&mut app, swiped(Side::Right));
        tap(&mut app, picker::Id::Template(template));
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        let doc = app
            .desk
            .doc()
            .expect("in the store now");
        act(&mut app, swiped(Side::Left));
        let meta = app.shelf.filed(doc).unwrap();
        assert!(
            meta.title.starts_with("Weekly, "),
            "{}",
            meta.title
        );
        assert_eq!(meta.work.tags, ["Plans"], "no template itself");
        assert!(!meta.hidden && doc != template);
        let kept = app.ports.look(doc).unwrap().doc;
        assert_eq!(kept.kids(GlyphID::ROOT).len(), 3);
        let still = app
            .ports
            .look(template)
            .unwrap()
            .doc;
        assert_eq!(still.kids(GlyphID::ROOT).len(), 2);
    }

    #[test]
    fn a_held_template_opens_itself_and_its_preview_is_drawn() {
        let (_dir, mut app, template) = offering();
        assert_eq!(app.owed(), Some(template));
        app.develop();
        let preview = app
            .shelf
            .preview(template)
            .unwrap();
        let grey = preview
            .pixmap()
            .pixel(155, 31)
            .unwrap();
        assert_eq!(grey.red(), 0x80, "with its paper");
        assert!(app.owed().is_none());
        let at = find(&app, picker::Id::Template(template)).unwrap();
        held(&mut app, at);
        assert_eq!(app.view, View::Note);
        assert_eq!(app.desk.doc(), Some(template));
    }

    #[test]
    fn a_template_on_the_server_is_fetched_and_then_copied() {
        let (_dir, mut app, template) = offering();
        app.shelf
            .house(&[template], Home::Server);
        tap(&mut app, picker::Id::Template(template));
        assert_eq!(app.view, View::Picker, "until it has come");
        assert!(shows(&app, awaited::Id::Stop));
        act(
            &mut app,
            Report::News(News::Landed(template, Ok(()))),
        );
        assert_eq!(app.view, View::Note);
        assert!(app.desk.doc().is_none() && app.desk.len() == 1);
    }

    #[test]
    fn a_hidden_document_still_opens_by_link() {
        let (_dir, mut app) = written();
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
        assert!(shows(&app, key('q')), "the keyboard rises");
        let typed = |app: &mut App, text: &str| {
            text.chars().for_each(|c| {
                let at = find(app, key(c)).unwrap();
                act(app, Report::Pen(Pen::Tap(at)));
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
        act(&mut app, Report::Pen(Pen::Tap(at)));
        let one = find(&app, Id::Library(shelf::Id::Screen(1))).unwrap();
        act(&mut app, Report::Pen(Pen::Tap(one)));
        assert_eq!(app.scene.hit(cell), grid, "back on the grid");
        let left = Event::Drag {
            from: Point::new(1200, 1000),
            to: Point::new(400, 1080),
        };
        act(&mut app, left.into());
        let add = Id::Library(shelf::Id::Add);
        assert!(
            find(&app, add).is_some(),
            "an empty one past the last"
        );
        act(&mut app, left.into());
        assert!(find(&app, add).is_some(), "and none past that");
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
        held(&mut app, UNDO);
        let close = app
            .scene
            .find(Id::from(editor::Id::Close))
            .unwrap();
        app.report(Report::Pen(Pen::Tap(close)));
        app.report(Report::Pen(Pen::Stroke(1, stroke())));
        app.report(Report::Pen(Pen::Tap(UNDO)));
        assert_eq!(
            app.desk.len(),
            0,
            "the last tap hit Undo, not the card"
        );
    }

    #[test]
    fn every_choice_in_settings_is_kept_as_it_is_made() {
        let (mut app, tasks) = library();
        app.go(View::Settings);
        app.frame(Vec::new());
        let mut chosen = Chosen::default();
        let mut choose =
            |group: Group, id: panes::Id, change: fn(&mut Chosen)| {
                tap(&mut app, sidebar::Id::Group(group));
                tap(&mut app, id);
                change(&mut chosen);
                let kept = tasks
                    .try_iter()
                    .filter_map(|task| match task {
                        Task::Profile(profile) => Some(profile.settings),
                        _ => None,
                    })
                    .last();
                assert_eq!(kept, Some(chosen), "{id:?}");
            };
        let on = panes::Id::Light(quick::Id::Lamp);
        choose(Group::Display, on, |s| s.lamp.on = true);
        let half = panes::Id::Set(config::Part::Clock, 1);
        choose(Group::Display, half, |s| s.clock = Clock::Half);
        let fixed = panes::Id::Roams(false);
        choose(Group::Display, fixed, |s| s.roams = false);
        let left = panes::Id::Set(config::Part::Hand, 1);
        choose(Group::Input, left, |s| s.hand = Hand::Left);
        let thumbs = panes::Id::Set(config::Part::Thumbs, 1);
        choose(Group::Display, thumbs, |s| s.thumbs = Open::Last);
        let opens = panes::Id::Set(config::Part::Open, 0);
        choose(Group::Display, opens, |s| s.open = Open::First);
        let tier = panes::Id::Set(config::Part::Tier, 0);
        choose(Group::Agent, tier, |s| s.asks.tier = Tier::Fast);
        let letter = panes::Id::Set(config::Part::Answers, 2);
        choose(Group::Agent, letter, |s| s.answers = Size::Large);
        let effort = panes::Id::Set(config::Part::Effort, 2);
        choose(Group::Agent, effort, |s| {
            s.asks.effort = Effort::High
        });
        choose(
            Group::Power,
            panes::Id::Set(config::Part::Idle, 3),
            |s| s.idle = 0,
        );
    }

    #[test]
    fn a_setting_tapped_does_not_ask_where_the_tablet_is() {
        let (mut app, _tasks) = library();
        app.go(View::Settings);
        app.frame(Vec::new());
        let later = clock::instant() + SEEK;
        app.seek = later;
        tap(&mut app, sidebar::Id::Group(Group::Input));
        tap(&mut app, panes::Id::Set(config::Part::Hand, 1));
        assert_eq!(app.chosen().hand, Hand::Left);
        assert_eq!(app.seek, later);
    }

    /// The words History shows, in Settings.
    fn recounted(app: &App) -> Vec<String> {
        app.scene
            .nodes()
            .iter()
            .filter(|node| matches!(node.id, Id::Pane(panes::Id::History(_))))
            .filter_map(|node| match &node.look {
                Look::Label { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_setting_comes_back_from_history_and_goes_again() {
        let (_dir, mut app) = stored();
        app.go(View::Settings);
        app.frame(Vec::new());
        app.ports.snapshot();
        let history = sidebar::Id::Group(Group::History);
        tap(&mut app, sidebar::Id::Group(Group::Input));
        tap(&mut app, panes::Id::Set(config::Part::Hand, 1));
        tap(&mut app, sidebar::Id::Group(Group::Display));
        tap(&mut app, panes::Id::Set(config::Part::Thumbs, 1));
        tap(&mut app, history);
        let shown = recounted(&app);
        assert!(
            shown.contains(&"Thumbnails, Writing hand".to_owned()),
            "{shown:?}"
        );
        let set = |app: &App| (app.chosen().hand, app.chosen().thumbs);
        let now = (Hand::Left, Open::Last);
        let first = (Hand::Right, Open::First);
        tap(&mut app, history::Id::Version(1));
        tap(&mut app, history::Id::Change(0));
        assert_eq!(
            set(&app),
            (Hand::Left, Open::First),
            "one by itself"
        );
        tap(&mut app, history::Id::Change(0));
        assert_eq!(set(&app), now, "and taken back");
        tap(&mut app, history::Id::All);
        assert_eq!(set(&app), first);
        assert!(recounted(&app).contains(&"Undo all".to_owned()));
        tap(&mut app, history::Id::All);
        assert_eq!(set(&app), now);
        tap(&mut app, history::Id::All);
        tap(&mut app, history::Id::Others);
        let latest = &recounted(&app)[1..3];
        assert_eq!(latest, ["Thumbnails, Writing hand", "Now"]);
        let kept = app.ports.past();
        let hands: Vec<Hand> = kept
            .iter()
            .map(|past| past.profile.settings.hand)
            .collect();
        let was = [Hand::Right, Hand::Left, Hand::Right];
        assert_eq!(hands, was, "going back is a version too");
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
        act(&mut app, Report::News(News::Zoned(None)));
        act(
            &mut app,
            Report::News(News::Zoned(Some("Not/A_Zone".into()))),
        );
        assert_eq!(kept(&tasks), None);
        let zone = "Etc/UTC".to_owned();
        act(
            &mut app,
            Report::News(News::Zoned(Some(zone.clone()))),
        );
        assert_eq!(
            kept(&tasks),
            Some(zone),
            "remembered while offline"
        );
        app.settings.profile.settings.roams = false;
        act(
            &mut app,
            Report::News(News::Zoned(Some("Asia/Tokyo".into()))),
        );
        assert_eq!(kept(&tasks), None, "fixed: it stays");
    }

    #[test]
    fn a_locked_note_takes_no_undo() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        app.desk.lock();
        act(&mut app, Report::Pen(Pen::Tap(UNDO)));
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
            count: Some(1),
            ..Meta::new("Off".into(), Stamp(0))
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
            .sheet
            .prepare(app.area(), &app.ports);
        let job: Job = queue.recv().unwrap();
        let rendered = || {
            let book = job.source.open().unwrap();
            Report::News(News::Rendered(job.done(&book.press()).unwrap()))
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
    fn the_eraser_takes_what_it_was_seen_on_as_the_page_moves() {
        let (_dir, mut app) = written();
        act(&mut app, Report::Pen(Pen::Stroke(2, line(900))));
        let before = app.told.0;
        let (from, to) = (Point::new(800, 1200), Point::new(800, 800));
        app.step([
            Event::Drag { from, to }.into(),
            Report::Pen(Pen::Down(before)),
            Report::Pen(Pen::Erase(Point::new(600, 510), before.view)),
            Report::Pen(Pen::Erased),
        ]);
        assert_ne!(app.told.0.view, before.view, "the page has moved");
        let doc = app.desk.doc().unwrap();
        let note = app.ports.load(doc).unwrap().doc;
        let left: Vec<i32> = note
            .kids(GlyphID::ROOT)
            .iter()
            .filter_map(|id| match note.body(*id) {
                Some(Body::Stroke(stroke)) => stroke.spots().next(),
                _ => None,
            })
            .map(|spot| before.view.px(spot.at).y)
            .collect();
        assert_eq!(left, [900], "the other stroke is still there");
    }

    #[test]
    fn scrolling_or_pinching_the_library_keeps_undo() {
        let (mut app, tasks) = deleted();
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
        act(&mut app, Report::Pen(Pen::Tap(bar)));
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
        [(near, far, Cue::Closer), (far, near, Cue::Sheet)]
            .into_iter()
            .for_each(|(from, to, cue)| {
                act(&mut app, Event::Pinching { from, to }.into());
                let shown = outlines(&rx);
                let [Outline::Round(areas, drawn)] = &shown[..] else {
                    panic!("an outline: {shown:?}");
                };
                let (w, _) = areas[0].size();
                assert!(half.contains(&w), "half the screen: {w}");
                assert_eq!(*drawn, cue, "which way it goes");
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
    fn one_finger_moves_the_page_and_a_slip_does_not() {
        let (mut app, rx, _tasks) = note();
        let from = Point::new(800, 1000);
        let drag = |app: &mut App, to: Point| {
            act(app, Event::Dragging { from, to }.into());
            act(app, Event::Drag { from, to }.into());
        };
        let views = |rx: &Receiver<Input>| -> Vec<Viewport> {
            commands(rx)
                .into_iter()
                .filter_map(|cmd| match cmd {
                    Cmd::Frame { leaf, .. } => Some(leaf.view),
                    _ => None,
                })
                .collect()
        };
        drag(&mut app, Point::new(830, 1000));
        assert!(views(&rx).is_empty(), "a tap that slipped");
        drag(&mut app, Point::new(840, 400));
        let moved = views(&rx);
        assert_eq!(moved.len(), 1);
        let top = Viewport::default().sp(Point::new(0, 600));
        assert_eq!(moved[0].px(top), Point::new(0, 0), "straight up");
        let edge = Point::new(10, 1000);
        let to = Point::new(120, 1000);
        act(
            &mut app,
            Event::Dragging { from: edge, to }.into(),
        );
        act(&mut app, Event::Drag { from: edge, to }.into());
        let shown = outlines(&rx);
        assert!(
            shown.is_empty(),
            "coming in from a side: {shown:?}"
        );
    }

    #[test]
    fn a_note_that_cannot_be_saved_says_so_while_it_cannot() {
        let (mut app, _rx, tasks) = note();
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        let doc = app.desk.doc().unwrap();
        let held = || {
            tasks
                .try_iter()
                .filter(|task| matches!(task, Task::Checkpoint { .. }))
                .count()
        };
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
            Report::News(News::Saving(DocID::new([7; 16]), full.clone())),
        );
        assert!(!shown(&app), "another note's");
        assert_eq!(held(), 0);
        act(&mut app, Report::News(News::Saving(doc, full)));
        assert!(shown(&app), "its own");
        assert_eq!(held(), 1, "the store has it at once");
        act(&mut app, Report::Pen(Pen::Stroke(2, stroke())));
        let soon = clock::instant() + Duration::from_secs(5);
        let due = app.desk.due();
        assert!(due.is_some_and(|due| due <= soon), "and again");
        act(&mut app, Report::News(News::Saving(doc, None)));
        assert!(!shown(&app), "saved again");
    }

    #[test]
    fn a_sync_done_counts_what_waits_only_while_the_server_pane_shows() {
        let (mut app, _rx, tasks) = note();
        app.settings
            .choose(sidebar::Group::Library);
        while tasks.try_recv().is_ok() {}
        act(
            &mut app,
            Report::News(News::Synced(
                None,
                Box::new(Hello::ours(DeviceID::new([1; 16]))),
            )),
        );
        let asked = tasks
            .try_iter()
            .any(|task| matches!(task, Task::Tell(_)));
        assert!(!asked, "a note shows: the store is not asked");
    }

    #[test]
    fn storage_has_the_server_let_go_only_once_it_is_left() {
        let (_dir, mut app) = written();
        app.go(View::Settings);
        app.frame(Vec::new());
        tap(&mut app, sidebar::Id::Group(Group::Storage));
        assert!(!shows(
            &app,
            panes::Id::Attic(attic::Id::Side(true))
        ));
        let held = Held {
            title: "On Rivers".into(),
            doc: DocID::new([3; 16]),
            head: Hash::of(b"head"),
            time: Some(Stamp(1)),
            root: Root::Pdf,
            bytes: 9,
            count: 1,
        };
        let what = Erased {
            head: held.head,
            doc: held.doc,
            whole: true,
        };
        let told = Response::Holdings(Holdings {
            deleted: vec![held],
            ..Holdings::default()
        });
        let news = News::Queried(Query::Holdings, Ok(told));
        act(&mut app, Report::News(news));
        tap(&mut app, panes::Id::Attic(attic::Id::Side(true)));
        tap(&mut app, panes::Id::Attic(attic::Id::Erase(what)));
        assert!(shows(
            &app,
            panes::Id::Attic(attic::Id::Undo(what))
        ));
        app.frame(Vec::new());
        assert_eq!(app.ports.erasing(), [], "not yet");
        tap(&mut app, sidebar::Id::Group(Group::About));
        assert_eq!(
            app.ports.erasing(),
            [what],
            "the server is to hear"
        );
    }

    #[test]
    fn what_other_threads_report_keeps_undo() {
        let (mut app, tasks) = deleted();
        let reports = [
            Report::News(News::Link(Reach::Up)),
            Report::News(News::Synced(
                None,
                Box::new(Hello::ours(DeviceID::new([1; 16]))),
            )),
            Report::News(News::Queried(Query::Agent, Err("Offline".into()))),
            Report::News(News::Queried(
                Query::Search(Sought::default()),
                Ok(Response::Hits(Vec::new())),
            )),
        ];
        reports
            .into_iter()
            .for_each(|report| act(&mut app, report));
        assert!(app.shelf.undoable(), "still undoable");
        assert!(tasks.try_recv().is_err(), "nothing deleted");
    }

    #[test]
    fn a_note_deleted_elsewhere_leaves_the_library_and_what_is_chosen() {
        let (mut app, tasks) = deleted();
        let doc = app.shelf.docs();
        assert_eq!(doc, [], "taken out, until undone");
        act(&mut app, swiped(Side::Right));
        let Ok(Task::Delete { doc, .. }) = tasks.try_recv() else {
            panic!("nothing deleted");
        };
        act(&mut app, Report::News(News::Gone(doc)));
        let (mut app, tasks) = library();
        let doc = app.shelf.docs()[0];
        act(&mut app, Event::Press(THUMB).into());
        act(&mut app, Report::News(News::Gone(doc)));
        assert_eq!(app.shelf.shown(), 0);
        assert!(app.shelf.filed(doc).is_none());
        app.shelf
            .choose(select::Id::Delete, &app.ports);
        act(&mut app, swiped(Side::Right));
        let deletes = |task: Task| matches!(task, Task::Delete { .. });
        assert!(
            !tasks.try_iter().any(deletes),
            "not deleted twice"
        );
    }

    #[test]
    fn deleting_happens_once_the_next_gesture_lets_go_of_undo() {
        let (mut app, tasks) = deleted();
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
        act(&mut app, Report::Pen(Pen::Tap(highlighter)));
        let cmds: Vec<Cmd> = commands(&rx);
        let mark = Mark::highlight(Width::Medium, Color::Yellow);
        assert!(matches!(cmds[0], Cmd::Nib(Nib::Mark(m)) if m == mark));
        app.report(Report::Pen(Pen::Stroke(1, stroke())));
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
                    Task::Shut(_) => "shut",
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
            .send(Report::Pen(Pen::Stroke(1, stroke())))
            .unwrap();
        reports
            .send(Event::Leave.into())
            .unwrap();
        assert_eq!(app.run(&inbox), (After::Return, 1));
        let kept = [
            "create",
            "journal",
            "checkpoint",
            "shut",
            "entry",
            "flush",
        ];
        assert_eq!(keeper.join().unwrap(), kept);
    }

    /// The app of [`stored`] inside the first of two libraries in `home`, and
    /// the id of the other.
    fn housed(home: &TempDir) -> (Stocked, App, DeviceID) {
        let (libraries, other) = two(home.path());
        let first = libraries
            .store(None)
            .unwrap()
            .device();
        let (dir, app) = stored();
        let ports = app
            .ports
            .reporting(channel().0, first)
            .within(Arc::new(libraries));
        (dir, App { ports, ..app }, other)
    }

    #[test]
    fn a_library_is_stepped_into_once_what_waits_is_sent_or_not_waited_for() {
        let home = tempdir().unwrap();
        let (_dir, mut app, other) = housed(&home);
        act(&mut app, swiped(Side::Left));
        let bond = home
            .path()
            .join(format!("libraries/{other}/bond"));
        fs::write(bond, "https://other.example:7830\n\n\n").unwrap();
        tap(&mut app, sidebar::Id::Group(Group::Library));
        app.online = true;
        tap(&mut app, libraries::Id::Open(1));
        app.due();
        assert_eq!(app.after, None, "it sends");
        act(&mut app, Event::Power.into());
        app.settings.rack.sent();
        assert_eq!(
            app.settings.rack.ready(),
            None,
            "sleep calls it off"
        );
        act(&mut app, Event::Power.into());
        tap(&mut app, libraries::Id::Open(1));
        tap(&mut app, sidebar::Id::Group(Group::Agent));
        app.due();
        assert_eq!(app.after, None, "so does leaving the page");
        tap(&mut app, sidebar::Id::Group(Group::Library));
        tap(&mut app, libraries::Id::Open(1));
        act(&mut app, Report::News(News::Link(Reach::Down)));
        app.due();
        assert_eq!(app.after, Some(After::Step(other)));
    }

    #[test]
    fn which_library_it_is_shows_while_there_are_several() {
        let home = tempdir().unwrap();
        let (_dir, mut app, other) = housed(&home);
        app.stock();
        assert_eq!(app.library(), None, "the other is empty");
        let root = home
            .path()
            .join(format!("libraries/{other}"));
        let bond = "https://other.example:7830\n\n\n";
        fs::write(root.join("bond"), bond).unwrap();
        app.stock();
        app.settings
            .profile
            .spaces
            .seat(HOME, "Mine", HOME);
        tap(&mut app, Id::Status);
        let library = quick::Id::Tile(quick::Tile::Library);
        tap(&mut app, library);
        assert_eq!(app.settings.group, Group::Library);
        act(&mut app, Event::Power.into());
        let says = |node: &Node<Id>| match &node.look {
            Look::Label { text, .. } => **text == *"Mine",
            _ => false,
        };
        assert!(app.view().nodes().iter().any(says));
        act(&mut app, Event::Power.into());
        tap(&mut app, libraries::Id::Library(1));
        tap(&mut app, server::Id::Remove);
        tap(&mut app, server::Id::Name);
        tap(&mut app, server::Id::Key(Key::Action));
        tap(&mut app, libraries::Id::Undo);
        tap(&mut app, sidebar::Id::Group(Group::Agent));
        assert!(root.exists(), "undone, though others were tapped");
        tap(&mut app, sidebar::Id::Group(Group::Library));
        tap(&mut app, libraries::Id::Library(1));
        tap(&mut app, server::Id::Remove);
        assert!(root.exists(), "it can be undone");
        tap(&mut app, sidebar::Id::Group(Group::Agent));
        assert!(!root.exists());
        assert_eq!(app.library(), None);
    }

    #[test]
    fn a_library_is_renamed_where_the_libraries_are_listed() {
        let (_dir, mut app) = stored();
        act(&mut app, swiped(Side::Left));
        tap(&mut app, sidebar::Id::Group(Group::Library));
        tap(&mut app, server::Id::Name);
        "lab".chars().for_each(|c| {
            tap(&mut app, server::Id::Key(Key::Char(c)));
        });
        tap(&mut app, server::Id::Key(Key::Action));
        assert!(shows(&app, server::Id::Name), "it is done");
        assert_eq!(
            app.settings
                .profile
                .spaces
                .name(HOME),
            "lab"
        );
        app.go(View::Library);
        let says = |node: &Node<Id>| match &node.look {
            Look::Label { text, .. } => text == "lab",
            _ => false,
        };
        assert!(app.view().nodes().iter().any(says));
        app.settings.server.call("lab");
        app.serve(server::Id::Key(Key::Back));
        app.settings.leave();
        assert_eq!(
            app.settings
                .profile
                .spaces
                .name(HOME),
            "la",
            "kept"
        );
    }

    #[test]
    fn a_library_is_listed_as_it_is_said_to_be() {
        let home = tempdir().unwrap();
        let (_dir, mut app, other) = housed(&home);
        let bond = Bond {
            address: Address::parse("other.example").unwrap(),
            pin: Some(Hash::of(b"its certificate")),
            token: Some("token".into()),
        };
        app.ports.bind(other, &bond);
        let stood = Stood {
            synced: Some(Stamp(7)),
            ..Stood::default()
        };
        app.ports
            .stand(Some(other), &stood);
        act(&mut app, swiped(Side::Left));
        tap(&mut app, sidebar::Id::Group(Group::Library));
        tap(&mut app, libraries::Id::Library(1));
        let synced = |app: &App| {
            app.settings.rack.libraries[1]
                .stood
                .synced
        };
        let (_, server) = app.settings.rack.chosen().unwrap();
        assert_eq!(server.stood().synced, Some(Stamp(7)));
        tap(&mut app, server::Id::Moved);
        let key = Typing::Key(Key::Char('1'));
        tap(&mut app, server::Id::Steps(key));
        let key = Typing::Key(Key::Action);
        tap(&mut app, server::Id::Steps(key));
        assert_eq!(synced(&app), None, "not with this one");
        tap(&mut app, server::Id::Undo);
        assert_eq!(synced(&app), Some(Stamp(7)), "as it was");
        app.stock();
        assert_eq!(synced(&app), Some(Stamp(7)), "and stays");
        let name = app.settings.rack.libraries[0]
            .name
            .clone();
        app.call(other, &name);
        let called = &app.settings.rack.libraries[1].name;
        assert_eq!(*called, format!("{name} 2"), "told apart at once");
    }

    #[test]
    fn a_library_is_changed_while_stepanova_is_inside_another() {
        let home = tempdir().unwrap();
        let (_dir, mut app, other) = housed(&home);
        let root = home
            .path()
            .join(format!("libraries/{other}"));
        let bond = "https://other.example:7830\ntoken\n\n";
        fs::write(root.join("bond"), bond).unwrap();
        act(&mut app, swiped(Side::Left));
        tap(&mut app, sidebar::Id::Group(Group::Library));
        tap(&mut app, libraries::Id::Library(1));
        assert_eq!(app.after, None, "it is only looked at");
        tap(&mut app, server::Id::Name);
        "lab".chars().for_each(|c| {
            tap(&mut app, server::Id::Key(Key::Char(c)));
        });
        tap(&mut app, server::Id::Key(Key::Action));
        tap(&mut app, server::Id::Unpair);
        app.stock();
        let listed = |app: &App| app.settings.rack.libraries[1].clone();
        let kept = listed(&app);
        assert_eq!((&*kept.name, kept.waits), ("lab", 1));
        assert_eq!(kept.stood.synced, None);
        assert_eq!(kept.bond.unwrap().token, None);
        tap(&mut app, server::Id::Undo);
        app.stock();
        assert!(
            listed(&app)
                .bond
                .unwrap()
                .token
                .is_some()
        );
        let ours = &app.settings.profile.spaces;
        assert_eq!(ours.home, "", "this one is as it was");
        let bond = Bond {
            address: Address::parse("new.example").unwrap(),
            token: Some("new".into()),
            pin: None,
        };
        let paired = Ok(Paired::Here(bond.clone(), None));
        let news = News::Paired(Door::This, other, paired);
        act(&mut app, Report::News(news));
        assert_eq!(listed(&app).bond, Some(bond));
        assert_eq!(app.settings.server.told(), "No server");
    }

    #[test]
    fn an_address_typed_is_meant_as_anything_else_is_tapped() {
        let home = tempdir().unwrap();
        let (_dir, mut app, other) = housed(&home);
        let pin = Hash::of(b"its certificate");
        let bond = format!("https://old.example:7830\ntoken\n{pin}\n");
        let root = home
            .path()
            .join(format!("libraries/{other}"));
        fs::write(root.join("bond"), bond).unwrap();
        act(&mut app, swiped(Side::Left));
        tap(&mut app, sidebar::Id::Group(Group::Library));
        tap(&mut app, libraries::Id::Library(1));
        let key = |key| server::Id::Steps(Typing::Key(key));
        let there = |app: &mut App| {
            app.stock();
            let listed = &app.settings.rack.libraries[1];
            listed
                .bond
                .clone()
                .unwrap()
                .address
                .host
        };
        tap(&mut app, server::Id::Moved);
        tap(&mut app, key(Key::Char('1')));
        tap(&mut app, server::Id::Cancel);
        assert_eq!(there(&mut app), "old.example");
        tap(&mut app, server::Id::Moved);
        (0..40).for_each(|_| {
            tap(&mut app, key(Key::Back));
        });
        "10.0.0.7".chars().for_each(|c| {
            tap(&mut app, key(Key::Char(c)));
        });
        tap(&mut app, libraries::Id::Library(0));
        assert_eq!(there(&mut app), "10.0.0.7");
    }

    #[test]
    fn a_library_made_for_a_server_is_stepped_into_if_still_waited_for() {
        let home = tempdir().unwrap();
        let (_dir, mut app, other) = housed(&home);
        let made = |door| {
            let paired = Ok(Paired::Founded(other));
            Report::News(News::Paired(door, other, paired))
        };
        act(&mut app, swiped(Side::Left));
        tap(&mut app, sidebar::Id::Group(Group::Library));
        tap(&mut app, libraries::Id::New);
        tap(&mut app, libraries::Id::Cancel);
        act(&mut app, made(Door::New));
        assert_eq!(app.settings.rack.ready(), None, "called off");
        tap(&mut app, libraries::Id::New);
        act(&mut app, made(Door::New));
        assert_eq!(app.settings.rack.ready(), Some(other));
        tap(&mut app, sidebar::Id::Group(Group::Agent));
        assert_eq!(
            app.settings.rack.ready(),
            None,
            "the pane is left"
        );
        act(&mut app, made(Door::This));
        assert_eq!(
            app.settings.rack.ready(),
            None,
            "nor from elsewhere"
        );
        tap(&mut app, sidebar::Id::Group(Group::Library));
        act(&mut app, made(Door::This));
        assert_eq!(app.settings.group, Group::Library);
        app.due();
        assert_eq!(app.after, Some(After::Step(other)));
    }

    #[test]
    fn a_library_nobody_set_is_set_as_its_server_knows() {
        let (_dir, mut app) = stored();
        let mut setup = Profile::default();
        setup.settings.answers = Size::Large;
        setup.settings.clock = Clock::Half;
        let bond = Bond {
            address: Address::parse("home.example").unwrap(),
            token: Some("token".into()),
            pin: None,
        };
        let here = |setup: &Profile| {
            let setup = Some(Box::new(setup.clone()));
            let paired = Ok(Paired::Here(bond.clone(), setup));
            let here = DeviceID::new([0; 16]);
            Report::News(News::Paired(Door::This, here, paired))
        };
        let left = Event::Drag {
            from: Point::new(1200, 1000),
            to: Point::new(400, 1080),
        };
        act(&mut app, left.into());
        tap(&mut app, shelf::Id::Add);
        assert_eq!(app.settings.profile.pages.len(), 2);
        tap(&mut app, arrange::Id::Discard);
        let mut spaces = Spaces::default();
        spaces.seat(1, "Physics", HOME);
        app.reset(vec![Piece::Spaces(spaces)]);
        app.reset(vec![Piece::Spaces(Spaces::default())]);
        act(&mut app, here(&setup));
        assert_eq!(app.chosen().answers, Size::Large);
        assert_eq!(
            app.chosen().clock,
            Clock::Full,
            "the tablet's own"
        );
        setup.settings.answers = Size::Small;
        act(&mut app, here(&setup));
        assert_eq!(app.chosen().answers, Size::Large, "it was set");
    }

    #[test]
    fn other_networks_are_joined_in_remarkable() {
        let (_dir, mut app) = stored();
        act(&mut app, swiped(Side::Left));
        let network = sidebar::Id::Group(sidebar::Group::Network);
        tap(&mut app, network);
        assert_eq!(app.after, None);
        tap(&mut app, sidebar::Id::Exit);
        assert_eq!(app.after, Some(After::Return));
    }

    #[test]
    fn in_a_session_a_copy_pastes_into_the_open_turn() {
        let (_dir, mut app) = stored();
        app.session();
        act(&mut app, Report::News(News::Link(Reach::Up)));
        act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
        lasso(&mut app, 2);
        tap(&mut app, Act::Copy);
        paste(&mut app, 1200);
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
    }

    /// An app on a real store, a session on view whose answer leads to a
    /// note, and that note.
    fn answered() -> (Stocked, App, DocID) {
        let (dir, mut app, note, done) = asked();
        act(&mut app, done);
        (dir, app, note)
    }

    /// The same, before its answer, which is to come.
    fn asked() -> (Stocked, App, DocID, Report) {
        let (dir, mut app) = written();
        let note = app.desk.doc().unwrap();
        app.session();
        act(&mut app, Report::News(News::Link(Reach::Up)));
        act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
        tap(&mut app, panels::Id::Prompt);
        app.ports.flush();
        let listed = fs::read_to_string(dir.path().join("asking")).unwrap();
        let asked = Asked::parse(listed.trim()).unwrap();
        let link = Inline::link(note, "On Rivers".into());
        let said = [Inline::Text("See ".into()), link];
        let answer = Answer {
            reply: session::Reply {
                blocks: vec![Block::Para(said.into())],
                source: "See On Rivers.".into(),
            },
            ..saying("")
        };
        let done = Report::News(News::Answered(asked, JobState::Done(answer)));
        (dir, app, note, done)
    }

    /// As [`answered`], with a bubble of `parts` under the answer, its own
    /// value 0: the bubble's glyph.
    fn bubbled(
        parts: impl FnOnce(DocID) -> Vec<Part>,
    ) -> (Stocked, App, DocID, GlyphID) {
        let (dir, mut app, note, done) = asked();
        let Report::News(News::Answered(asked, JobState::Done(answer))) = done
        else {
            panic!("an answer");
        };
        let applet = Applet {
            parts: parts(note),
            own: vec![0],
        };
        let done = JobState::Done(Answer {
            applets: vec![applet],
            ..answer
        });
        act(
            &mut app,
            Report::News(News::Answered(asked, done)),
        );
        app.ports.flush();
        let doc = app.desk.doc().unwrap();
        let content = app.ports.load(doc).unwrap().doc;
        let bubble = content
            .kids(GlyphID::ROOT)
            .iter()
            .flat_map(|turn| content.kids(*turn))
            .find(|id| matches!(content.body(**id), Some(Body::Applet(_))));
        let bubble = *bubble.expect("the bubble, in the answer's turn");
        (dir, app, note, bubble)
    }

    /// Taps control 0 of `bubble` to go to state `to`.
    fn choose(app: &mut App, bubble: GlyphID, to: u16) {
        tap(app, desk::Id::State(bubble, (0, to)));
    }

    /// A control with a state for each of `states`.
    fn control(look: applet::Look, states: Vec<Vec<Value>>) -> Part {
        Part::Control(Control {
            states: states
                .into_iter()
                .map(|says| State {
                    label: "Do".into(),
                    says,
                })
                .collect(),
            label: "Control".into(),
            look,
        })
    }

    /// A button that sets the clock to 12 hours and tags `note` "New".
    fn both(note: DocID) -> Vec<Part> {
        let states = [(Clock::Full, false), (Clock::Half, true)];
        let states = states.map(|(clock, has)| {
            let tag = Fact::Tag("New".into(), has);
            vec![
                Value::Config(Piece::Clock(clock)),
                Value::Entry(note, tag),
            ]
        });
        vec![control(applet::Look::Button, states.into())]
    }

    #[test]
    fn a_bubble_makes_a_change_and_takes_it_back_exactly() {
        let (dir, mut app, note, bubble) = bubbled(both);
        let state = |app: &App| {
            let card = app
                .shelf
                .filed(note)
                .unwrap()
                .card();
            (app.settings.profile.clone(), card)
        };
        let before = state(&app);
        (0..3).for_each(|n| {
            choose(&mut app, bubble, 1);
            let (profile, card) = state(&app);
            assert_eq!(profile.settings.clock, Clock::Half);
            assert_eq!(card.work.tags, ["New"]);
            assert!(
                !shows(&app, desk::Id::State(bubble, (0, 1))),
                "made already"
            );
            choose(&mut app, bubble, 0);
            assert_eq!(state(&app), before, "time {n}");
        });
        let past = app.ports.past();
        assert_eq!(past.len(), 7, "a version a tap");
        assert_eq!(past[0].profile, before.0, "and on the disk");
        assert!(!dir.path().join("promise").exists());
    }

    #[test]
    fn a_note_begun_in_a_space_is_in_it_and_a_swipe_leads_out_of_it() {
        let (_dir, mut app) = stored();
        let mut spaces = Spaces::default();
        spaces.seat(1, "Physics", HOME);
        app.change(&[Value::Config(Piece::Spaces(spaces))]);
        app.view = View::Library;
        app.frame(Vec::new());
        tap(&mut app, grid::Id::Space(1));
        assert_eq!(app.shelf.here(), 1);
        app.blank();
        assert!(
            app.settings
                .profile
                .spaces
                .filed
                .is_empty()
        );
        act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
        let doc = app.desk.doc().unwrap();
        assert_eq!(
            app.settings
                .profile
                .spaces
                .at(&doc),
            1
        );
        assert_eq!(
            app.ports.past()[0]
                .profile
                .spaces
                .at(&doc),
            0
        );
        act(&mut app, swiped(Side::Left));
        assert!(app.view == View::Library && shows(&app, grid::Id::Doc(doc)));
        act(&mut app, swiped(Side::Left));
        assert_eq!(
            (app.view, app.shelf.here()),
            (View::Library, HOME)
        );
        app.blank();
        act(&mut app, Report::Pen(Pen::Stroke(2, line(700))));
        act(&mut app, swiped(Side::Left));
        assert_eq!(
            app.settings
                .profile
                .spaces
                .filed
                .len(),
            1,
            "at home"
        );
        act(&mut app, swiped(Side::Left));
        assert_eq!(app.view, View::Settings, "from home as ever");
    }

    #[test]
    fn a_bubble_tags_a_document_and_gives_the_tag_a_page_and_takes_it_back() {
        let (_dir, mut app) = stored();
        app.session();
        act(&mut app, Report::News(News::Link(Reach::Up)));
        act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
        let here = app.desk.doc().unwrap();
        let rivers = Shelves::Section(Section {
            filter: Filter::Tag("Rivers".into()),
            title: "On rivers".into(),
            ..Section::default()
        });
        let pages = vec![Page::default(), Page::upright(rivers)];
        let after = [
            Value::Entry(here, Fact::Tag("rivers".into(), true)),
            Value::Config(Piece::Pages(pages.clone())),
        ];
        let before = app.things_of(&after.each_ref());
        app.change(&after);
        app.leave(false);
        app.view = View::Library;
        assert_eq!(app.shelf.pages(), pages);
        let shown = |app: &mut App| {
            app.shelf
                .tap(shelf::Id::Screen(2), &app.ports, app.size);
            app.frame(Vec::new());
            app.scene
                .find(Id::from(grid::Id::Doc(here)))
                .is_some()
        };
        assert!(
            shown(&mut app),
            "under its tag, whatever its capitals"
        );
        app.change(&before.values);
        assert_eq!(app.shelf.pages(), [Page::default()]);
        assert_eq!(
            app.shelf.screen(),
            1,
            "the page that went is left"
        );
        let meta = app.shelf.filed(here).unwrap();
        assert!(meta.work.tags.is_empty(), "and the tag is gone");
    }

    #[test]
    fn a_bubble_names_the_session_it_is_in_before_that_is_left() {
        let (_dir, mut app) = stored();
        app.session();
        act(&mut app, Report::News(News::Link(Reach::Up)));
        act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
        let here = app.desk.doc().unwrap();
        assert!(
            app.shelf.filed(here).is_none(),
            "new, and on view"
        );
        let titled = Value::Entry(here, Fact::Title("Rivers".into()));
        let before = app.things_of(&[&titled]);
        app.change(&[titled]);
        app.leave(false);
        assert_eq!(
            app.shelf
                .filed(here)
                .unwrap()
                .title,
            "Rivers"
        );
        app.change(&before.values);
        let title = app
            .shelf
            .filed(here)
            .unwrap()
            .title;
        assert_eq!(title, before.titles[&here], "and back");
    }

    #[test]
    fn a_bubble_does_nothing_while_what_it_changed_is_otherwise() {
        let (_dir, mut app, note, bubble) = bubbled(both);
        let states = [0, 1].map(|to| desk::Id::State(bubble, (0, to)));
        let still = |app: &App| {
            !states
                .iter()
                .any(|id| shows(app, *id))
        };
        choose(&mut app, bubble, 1);
        app.settings.profile.settings.clock = Clock::Full;
        app.step([]);
        assert!(
            still(&app),
            "the clock was set back, the tag was not"
        );
        app.settings.profile.settings.clock = Clock::Half;
        let titled = Fact::Title("Mine".into());
        app.amend(note, vec![titled]);
        app.step([]);
        choose(&mut app, bubble, 0);
        let meta = app.shelf.filed(note).unwrap();
        assert_eq!(meta.title, "Mine", "not of the bubble");
        assert!(meta.work.tags.is_empty());
        app.shelf = Shelf::new(Vec::new());
        app.step([]);
        assert!(still(&app), "the note is gone");
    }

    #[test]
    fn what_a_bubble_shows_is_kept_with_its_session() {
        let own = |is| vec![Value::Own(0, is)];
        let hint = Block::Para(vec![Inline::Text("A hint.".into())]);
        let (_dir, mut app, _, bubble) = bubbled(|_| {
            let switch = control(applet::Look::Switch, vec![own(0), own(1)]);
            vec![
                switch,
                Part::While(own(1), vec![Part::Text(vec![hint])]),
            ]
        });
        let doc = app.desk.doc().unwrap();
        let before = app.settings.profile.clone();
        choose(&mut app, bubble, 1);
        assert!(shows(&app, desk::Id::State(bubble, (0, 0))));
        app.ports.flush();
        let content = app.ports.load(doc).unwrap().doc;
        let Some(Body::Applet(applet)) = content.body(bubble) else {
            panic!("the bubble");
        };
        assert_eq!(applet.own, [1], "as it was left");
        assert_eq!(app.settings.profile, before);
        tap(&mut app, panels::Id::Undo);
        assert!(
            shows(&app, desk::Id::State(bubble, (0, 0))),
            "the bubble undoes it, and nothing else"
        );
        choose(&mut app, bubble, 0);
        assert!(shows(&app, desk::Id::State(bubble, (0, 1))));
    }

    #[test]
    fn an_answer_moves_the_page_once_the_pen_rests() {
        let (_dir, mut app, _, done) = asked();
        let before = app.told.0.view;
        let leaf = app.told.0;
        act(&mut app, Report::Pen(Pen::Down(leaf)));
        act(&mut app, done);
        app.due();
        assert_eq!(app.told.0.view, before, "not under the pen");
        act(&mut app, Report::Pen(Pen::Erased));
        app.due();
        assert_eq!(app.told.0.view, before, "nor just after it");
        clock::pass(REST);
        app.due();
        let corner = |view: Viewport| view.sp(Point::new(0, 0)).y;
        assert!(
            corner(app.told.0.view) > corner(before),
            "at the answer"
        );
        assert!(app.late.is_empty());
    }

    /// Goes to the last turn of the session on view.
    fn last(app: &mut App) {
        tap(app, panels::Id::Paging(Paging::Last));
        clock::pass(REST);
    }

    /// Writes a line `y` pixels down the screen, as stroke `seq`.
    fn write(app: &mut App, seq: u32, y: i32) {
        let corner = app
            .told
            .0
            .view
            .sp(Point::new(0, 0));
        act(
            app,
            Report::Pen(Pen::Stroke(seq, line(y).moved(corner))),
        );
    }

    /// How the questions waiting in the session on view are asked.
    fn waiting(app: &App) -> Vec<(Tier, Effort)> {
        app.ports.flush();
        let content = app
            .ports
            .load(app.desk.doc().unwrap())
            .unwrap()
            .doc;
        let asked = |turn: &GlyphID| match content.turn(*turn) {
            Some(Turn::Ask(Stage::Pending { cut, .. })) => {
                Some((cut.params.tier, cut.params.effort))
            },
            _ => None,
        };
        content
            .kids(GlyphID::ROOT)
            .iter()
            .filter_map(asked)
            .collect()
    }

    #[test]
    fn a_question_that_failed_is_asked_again_of_the_model_set_since() {
        let (_dir, mut app, _, done) = asked();
        let Report::News(News::Answered(asked, _)) = done else {
            panic!("an answer");
        };
        let doc = asked.doc;
        let why = JobState::Failed("The tokens are spent.".into());
        clock::pass(REST);
        act(&mut app, Report::News(News::Answered(asked, why)));
        app.go(View::Library);
        app.blank();
        app.go(View::Settings);
        app.reset(vec![Piece::Tier(Tier::Strongest)]);
        app.go(View::Library);
        app.open(doc.into());
        app.step([]);
        let whole = app.area();
        app.frame(vec![(whole, Class::Page)]);
        tap(&mut app, desk::Id::Again);
        assert_eq!(waiting(&app)[0].0, Tier::Strongest);
    }

    #[test]
    fn a_question_that_failed_is_asked_of_the_same_model_again() {
        let again = |left: bool| {
            let (dir, mut app) = stored();
            app.session();
            act(&mut app, Report::News(News::Link(Reach::Up)));
            act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
            let strongest = panels::Id::Param(Param::Tier(Tier::Strongest));
            app.touch(Id::Canvas(strongest.into()));
            tap(&mut app, panels::Id::Prompt);
            app.ports.flush();
            let listed = fs::read_to_string(dir.path().join("asking"));
            let asked = Asked::parse(listed.unwrap().trim()).unwrap();
            let doc = asked.doc;
            let failed = JobState::Failed("The tokens are spent.".into());
            let failed = Report::News(News::Answered(asked, failed));
            let away = |app: &mut App| {
                app.go(View::Library);
                app.blank();
            };
            if left {
                away(&mut app);
            }
            clock::pass(REST);
            act(&mut app, failed);
            app.step([]);
            if !left {
                away(&mut app);
                app.step([]);
            }
            app.go(View::Library);
            app.open(doc.into());
            app.step([]);
            let whole = app.area();
            app.frame(vec![(whole, Class::Page)]);
            assert!(waiting(&app).is_empty(), "it failed");
            tap(&mut app, desk::Id::Again);
            waiting(&app)[0].0
        };
        assert_eq!(again(true), Tier::Strongest, "failed while away");
        assert_eq!(
            again(false),
            Tier::Strongest,
            "failed, and then left"
        );
    }

    #[test]
    fn a_model_chosen_while_an_answer_is_awaited_is_asked_next() {
        let sent = |away: bool| {
            let (_dir, mut app, _, done) = asked();
            let doc = app.desk.doc().unwrap();
            if away {
                app.go(View::Library);
            }
            app.go(View::Settings);
            app.reset(vec![Piece::Tier(Tier::Strongest)]);
            app.go(View::Note);
            if away {
                app.open(doc.into());
            }
            clock::pass(REST);
            act(&mut app, done);
            last(&mut app);
            write(&mut app, 9, 200);
            tap(&mut app, panels::Id::Prompt);
            waiting(&app)[0].0
        };
        assert_eq!(sent(false), Tier::Strongest);
        assert_eq!(
            sent(true),
            Tier::Strongest,
            "though it was closed"
        );
    }

    #[test]
    fn what_a_routine_asked_leaves_what_was_written_to_undo() {
        let (_dir, mut app, _) = answered();
        let doc = app.desk.doc().unwrap();
        last(&mut app);
        write(&mut app, 9, 200);
        write(&mut app, 10, 400);
        let count = |app: &App| {
            let content = app.ports.load(doc).unwrap().doc;
            let turns = content.kids(GlyphID::ROOT);
            content
                .kids(turns[turns.len() - 1])
                .len()
        };
        clock::pass(REST);
        let report = ran(&app, doc, b"monday");
        act(&mut app, report);
        assert_eq!(count(&app), 2);
        tap(&mut app, panels::Id::Undo);
        assert_eq!(count(&app), 1);
        tap(&mut app, panels::Id::Undo);
        assert_eq!(count(&app), 0);
    }

    #[test]
    fn a_choice_stays_with_its_ink_as_an_answer_comes_above_it() {
        let (_dir, mut app, _) = answered();
        let doc = app.desk.doc().unwrap();
        last(&mut app);
        write(&mut app, 9, 500);
        tap(&mut app, panels::Id::Tool(Tool::Lasso));
        let around = [
            (450, 450),
            (760, 450),
            (760, 700),
            (450, 700),
            (450, 460),
        ];
        let corner = app
            .told
            .0
            .view
            .sp(Point::new(0, 0));
        let shape = drawn(Width::Thin, &around).moved(corner);
        act(&mut app, Report::Pen(Pen::Stroke(10, shape)));
        let before = find(&app, Act::Copy).expect("a menu");
        clock::pass(REST);
        let report = ran(&app, doc, b"monday");
        act(&mut app, report);
        assert_eq!(find(&app, Act::Copy), Some(before));
    }

    #[test]
    fn what_a_bubble_puts_on_the_panels_shows_and_lasts() {
        let (_dir, mut app, _) = answered();
        let root = app.desk.root();
        let few = Docked {
            items: vec![1, 2],
            place: None,
            edge: 0,
        };
        assert!(shows(&app, panels::Id::Tool(Tool::Lasso)));
        app.change(&[Value::Config(Piece::Layout(
            root,
            Some(vec![few]),
        ))]);
        app.step([]);
        assert!(
            !shows(&app, panels::Id::Tool(Tool::Lasso)),
            "at once"
        );
        let area = app
            .desk
            .framed(Edge::Left, app.size);
        let (x, y, _, y1) = area
            .and_then(|area| area.bounds())
            .unwrap();
        let from = Point::new(x + 20, (y + y1) / 2);
        let to = Point::new(from.x, from.y + 200);
        act(&mut app, Event::Press(from).into());
        act(&mut app, Event::Dragging { from, to }.into());
        act(&mut app, Event::Drag { from, to }.into());
        let kept: usize = app
            .settings
            .profile
            .layouts
            .iter()
            .filter(|layout| layout.root == root)
            .flat_map(|layout| &layout.panels)
            .map(|panel| panel.items.len())
            .sum();
        assert_eq!(kept, 2, "sliding one keeps what the bubble chose");
    }

    #[test]
    fn a_hand_left_on_the_screen_holds_nothing_back_for_long() {
        let (_dir, mut app, _, done) = asked();
        act(&mut app, Event::Fingers(1).into());
        act(&mut app, done);
        app.due();
        assert_eq!(app.late.len(), 1);
        assert!(app.stills() <= clock::instant() + HAND);
        clock::pass(HAND);
        app.due();
        assert!(app.late.is_empty(), "it rests, and moves nothing");
    }

    #[test]
    fn an_answer_is_put_in_its_session_though_the_eraser_is_down() {
        let (_dir, mut app, _) = answered();
        let doc = app.desk.doc().unwrap();
        tap(&mut app, panels::Id::Paging(Paging::Last));
        let view = app.told.0.view;
        let ink = line(200).moved(view.sp(Point::new(0, 0)));
        act(&mut app, Report::Pen(Pen::Stroke(9, ink)));
        let eraser = panels::Id::Tool(Tool::Eraser);
        [
            eraser,
            eraser,
            panels::Id::Param(Param::Free(true)),
        ]
        .into_iter()
        .for_each(|id| {
            tap(&mut app, id);
        });
        let down = Pen::Down(app.told.0);
        act(&mut app, Report::Pen(down));
        [150, 260]
            .into_iter()
            .for_each(|y| {
                let erase = Pen::Erase(Point::new(600, y), view);
                act(&mut app, Report::Pen(erase));
            });
        let report = ran(&app, doc, b"sunday");
        act(&mut app, report);
        clock::pass(HOLD);
        app.due();
        act(&mut app, Report::Pen(Pen::Erased));
        let held = app.ports.load(doc).unwrap().doc;
        assert_eq!(
            held.kids(GlyphID::ROOT).len(),
            4,
            "with the answer"
        );
    }

    /// How many rows of what was last taken are inked in the image of what
    /// lay under it, 40 across, if there is one.
    fn printed_rows(app: &App) -> Option<usize> {
        let entry = app.desk.taken()?;
        let png = entry.files().first().copied()?;
        let map = app.ports.media(png)?;
        let image = Pixmap::decode_png(map.as_ref()).unwrap();
        let inked = |y: &u32| {
            image
                .pixel(40, *y)
                .is_some_and(|pixel| pixel.red() < 0xf0)
        };
        Some(
            (0..image.height())
                .filter(inked)
                .count(),
        )
    }

    #[test]
    fn printed_paper_goes_with_a_link_and_not_under_copied_ink() {
        let (_dir, mut app, template) = offering();
        tap(&mut app, picker::Id::Template(template));
        act(&mut app, Report::Pen(Pen::Stroke(1, line(600))));
        tap(&mut app, panels::Id::Tool(Tool::Lasso));
        let around = |low| {
            let at = [
                (400, 60),
                (900, 60),
                (900, low),
                (400, low),
                (400, 70),
            ];
            drawn(Width::Thin, &at)
        };
        act(&mut app, Report::Pen(Pen::Stroke(2, around(700))));
        tap(&mut app, Act::Copy);
        assert_eq!(printed_rows(&app), None, "just the ink");
        act(&mut app, Report::Pen(Pen::Stroke(3, around(700))));
        tap(&mut app, Act::Link);
        assert!(printed_rows(&app).is_some_and(|rows| rows > 100));
        act(&mut app, Report::Pen(Pen::Stroke(4, around(500))));
        assert!(!shows(&app, Act::Delete), "it is not written");
        tap(&mut app, Act::Copy);
        assert!(printed_rows(&app).is_some_and(|rows| rows > 60));
    }

    #[test]
    fn a_template_that_does_not_read_leaves_what_is_open() {
        let (dir, mut app, template) = offering();
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        let doc = app.desk.doc().unwrap();
        app.ports.flush();
        act(&mut app, swiped(Side::Right));
        let docs = dir.path().join("docs");
        fs::read_dir(docs.join(template.to_string()))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_file() && !path.ends_with("meta"))
            .for_each(|path| fs::write(path, b"x").unwrap());
        tap(&mut app, picker::Id::Template(template));
        act(&mut app, swiped(Side::Left));
        assert_eq!(
            (app.view, app.desk.doc()),
            (View::Note, Some(doc))
        );
    }

    /// Taps at `at`, where a tap just did something, as soon after it as a
    /// finger does.
    fn again(app: &mut App, at: Point) {
        act(app, Report::Pen(Pen::Tap(at)));
    }

    #[test]
    fn a_question_sent_with_two_taps_is_not_called_back() {
        let (_dir, mut app) = stored();
        app.session();
        act(&mut app, Report::News(News::Link(Reach::Up)));
        act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
        let at = tap(&mut app, panels::Id::Prompt);
        again(&mut app, at);
        assert_eq!(waiting(&app).len(), 1);
        clock::pass(TWICE.0);
        act(&mut app, Report::Pen(Pen::Tap(at)));
        assert!(
            waiting(&app).is_empty(),
            "a tap made later is meant"
        );
    }

    #[test]
    fn a_bubble_tapped_twice_stays_changed() {
        let (_dir, mut app, _, bubble) = bubbled(both);
        let clock = |app: &App| app.settings.profile.settings.clock;
        let before = clock(&app);
        let at = tap(&mut app, desk::Id::State(bubble, (0, 1)));
        assert_ne!(clock(&app), before);
        again(&mut app, at);
        assert_ne!(clock(&app), before);
    }

    #[test]
    fn a_bubble_grows_only_once_the_pen_rests() {
        let (_dir, mut app, note, _) = bubbled(|note| {
            let tag = Fact::Tag("New".into(), true);
            let hint = Block::Para(vec![Inline::Text("A hint.".into())]);
            vec![
                control(
                    applet::Look::Switch,
                    vec![vec![Value::Own(0, 0)], vec![Value::Own(0, 1)]],
                ),
                Part::While(
                    vec![Value::Entry(note, tag)],
                    vec![Part::Text(vec![hint; 4])],
                ),
            ]
        });
        last(&mut app);
        write(&mut app, 9, 300);
        let at = |app: &App| {
            let foot = app.desk.foot().unwrap();
            (foot, app.told.0.view)
        };
        let before = at(&app);
        let mut meta = app.shelf.filed(note).unwrap();
        meta.work.tags.push("New".into());
        let news = theirs(&app, note, meta);
        act(&mut app, news);
        assert!(app.waits());
        assert_eq!(at(&app), before, "not while writing");
        clock::pass(REST);
        app.due();
        assert!(!app.waits());
        let after = at(&app);
        assert_eq!(after.0, before.0, "the ink stays where it is");
        assert_ne!(after.1, before.1, "though more is above it");
    }

    /// What a routine asked of session `doc` under `ticket`, answered.
    fn ran(app: &App, doc: DocID, ticket: &[u8]) -> Report {
        let asked = Asked {
            version: Hash::of(b"version"),
            ticket: Hash::of(ticket),
            turn: GlyphID::ROOT,
            doc,
        };
        let act = move |store: &mut Store| store.ran(asked);
        app.ports
            .hand(Task::Sync(Box::new(act)));
        let answer = Answer {
            context: Hash::of(&[ticket, b"context"].concat()),
            ..saying("It rose.")
        };
        Report::News(News::Answered(asked, JobState::Done(answer)))
    }

    /// What is listed as awaiting its answer by the store in `dir`, once it
    /// did all that `app` told it to.
    fn awaits(app: &App, dir: &Stocked) -> String {
        app.ports.flush();
        fs::read_to_string(dir.path().join("asking")).unwrap_or_default()
    }

    #[test]
    fn what_a_routine_asked_is_answered_above_what_is_being_written() {
        let (dir, mut app, _) = answered();
        let doc = app.desk.doc().unwrap();
        let turns = |app: &App| {
            let content = app.ports.load(doc).unwrap().doc;
            content
                .kids(GlyphID::ROOT)
                .to_vec()
        };
        let page = |app: &App| app.desk.sheet.last().page.unwrap();
        let report = ran(&app, doc, b"sunday");
        assert!(awaits(&app, &dir).contains(&doc.to_string()));
        let Report::News(News::Answered(asked, state)) = report else {
            panic!("an answer");
        };
        let (area, _) = app
            .answered(&asked, state)
            .unwrap();
        let (_, top, _, foot) = area.bounds().unwrap();
        assert!(
            top < foot && foot >= app.size.1,
            "all below: {area:?}"
        );
        assert_eq!(page(&app), 1, "the answer being read");
        assert_eq!(awaits(&app, &dir), "", "it is in the session");
        tap(&mut app, panels::Id::Paging(Paging::Last));
        assert_eq!(page(&app), 3, "where to write");
        let report = ran(&app, doc, b"monday");
        act(&mut app, report);
        assert_eq!(page(&app), 3, "at the answer");
        let [.., monday, open] = turns(&app)[..] else {
            panic!("an answer, and the turn to write in");
        };
        tap(&mut app, panels::Id::Paging(Paging::Next));
        assert_eq!(page(&app), 4);
        let corner = app
            .told
            .0
            .view
            .sp(Point::new(0, 0));
        let ink = line(200).moved(corner);
        act(&mut app, Report::Pen(Pen::Stroke(9, ink)));
        let before = app.desk.sheet.last();
        let report = ran(&app, doc, b"tuesday");
        act(&mut app, report);
        assert_eq!(turns(&app).len(), 5, "not under the pen");
        clock::pass(REST);
        app.due();
        let [.., was, _, is] = turns(&app)[..] else {
            panic!("one answer more, above it");
        };
        assert_eq!((was, is), (monday, open));
        let after = app.desk.sheet.last();
        assert_eq!(
            after.origin, before.origin,
            "the ink did not move"
        );
        assert_eq!(after.page, Some(5));
        let again = ran(&app, doc, b"tuesday");
        act(&mut app, again);
        assert_eq!(
            turns(&app).len(),
            6,
            "told twice, it is there once"
        );
        assert_eq!(awaits(&app, &dir), "");
        tap(&mut app, panels::Id::Paging(Paging::Previous));
        assert_eq!(page(&app), 4, "at the answer, the ink in sight");
        let before = app.desk.foot().unwrap();
        assert!((0..app.size.1).contains(&before.y), "{before:?}");
        let report = ran(&app, doc, b"wednesday");
        clock::pass(REST);
        act(&mut app, report);
        clock::pass(REST);
        app.due();
        assert_eq!(turns(&app).len(), 7);
        assert_eq!(
            app.desk.foot(),
            Some(before),
            "nor does it from under an answer"
        );
    }

    #[test]
    fn what_a_routine_asked_is_answered_into_its_session_once_left() {
        let (dir, mut app) = written();
        app.session();
        act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
        let doc = app.desk.doc().unwrap();
        app.leave(false);
        app.go(View::Library);
        app.step([]);
        let report = ran(&app, doc, b"monday");
        act(&mut app, report);
        let content = app.ports.load(doc).unwrap().doc;
        assert_eq!(content.kids(GlyphID::ROOT).len(), 2);
        let left = app.shelf.filed(doc).unwrap().last;
        let left = left.unwrap();
        assert_eq!((left.page, left.origin.y), (Some(0), Sp(0)));
        assert_eq!(awaits(&app, &dir), "");
        let report = ran(&app, doc, b"tuesday");
        let Report::News(News::Answered(asked, _)) = report else {
            panic!("an answer");
        };
        let failed = JobState::Failed("The server knows of none.".into());
        act(
            &mut app,
            Report::News(News::Answered(asked, failed)),
        );
        assert_eq!(awaits(&app, &dir), "", "there is none to come");
        app.open(doc.into());
        assert_eq!(
            app.desk.sheet.last().page,
            Some(0),
            "it opens at the answer"
        );
    }

    #[test]
    fn a_job_is_switched_off_and_deleted_and_leads_to_its_session() {
        let (_dir, mut app) = written();
        app.session();
        act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
        let doc = app.desk.doc().unwrap();
        let (reports, _heard) = channel();
        let device = DeviceID::new([4; 16]);
        let idle = Ports::new(channel().0, channel().0, channel().0);
        app.ports =
            mem::replace(&mut app.ports, idle).reporting(reports, device);
        let job = Routine {
            on: Some(device),
            session: doc,
            ..daily()
        };
        app.settings
            .profile
            .put(Piece::Routine(1, Some(job)));
        app.go(View::Settings);
        app.frame(Vec::new());
        tap(&mut app, sidebar::Id::Group(Group::Agent));
        let on = |app: &App| app.settings.profile.routines[0].on;
        let versions = app.ports.past().len();
        tap(&mut app, panes::Id::Runs(1, false));
        assert_eq!(on(&app), None);
        assert_eq!(
            app.ports.past().len(),
            versions + 1,
            "for the server to hear at once"
        );
        tap(&mut app, panes::Id::Runs(1, true));
        assert_eq!(on(&app), Some(device));
        app.ports.flush();
        tap(&mut app, panes::Id::Bin(1));
        assert_eq!(app.settings.profile.routines, [], "at once");
        assert!(!shows(&app, panes::Id::Runs(1, true)));
        tap(&mut app, panes::Id::Undo);
        assert_eq!(on(&app), Some(device), "back, and on");
        tap(&mut app, panes::Id::Job(1));
        assert!(
            shows(&app, panes::Id::Runs(1, true)),
            "of its own"
        );
        assert!(!shows(&app, panes::Id::Job(1)), "not in the list");
        tap(&mut app, panes::Id::Whole);
        tap(&mut app, panes::Id::Job(1));
        tap(&mut app, panes::Id::Session(1));
        assert_eq!(
            (app.view, app.desk.doc()),
            (View::Note, Some(doc))
        );
        app.go(View::Settings);
        app.frame(Vec::new());
        let versions = app.ports.past().len();
        tap(&mut app, panes::Id::Bin(1));
        assert_eq!(app.settings.profile.routines, []);
        assert_eq!(app.ports.past().len(), versions + 1);
        assert!(!shows(&app, panes::Id::Whole), "nothing to leave");
        assert!(shows(&app, panes::Id::Undo));
        tap(&mut app, sidebar::Id::Group(Group::Input));
        tap(&mut app, sidebar::Id::Group(Group::Agent));
        assert!(!shows(&app, panes::Id::Undo), "until it is left");
    }

    #[test]
    fn words_of_an_answer_lead_to_a_document_and_back() {
        let (_dir, mut app, note) = answered();
        let session = app.desk.doc();
        tap(&mut app, desk::Id::Lead(Goal::Doc(note)));
        assert_eq!(app.desk.doc(), Some(note));
        tap(&mut app, desk::Id::Return);
        assert_eq!(app.desk.doc(), session);
    }

    #[test]
    fn words_a_past_version_does_not_say_lead_nowhere() {
        let (_dir, mut app, note, done) = asked();
        let session = app.desk.doc().unwrap();
        let before = app
            .ports
            .load(session)
            .unwrap()
            .doc;
        act(&mut app, done);
        assert!(shows(&app, desk::Id::Lead(Goal::Doc(note))));
        let past = (Hash::of(b"before the answer"), before);
        app.desk
            .recall(Some(past), app.size);
        app.scene = app.view();
        assert!(
            !shows(&app, desk::Id::Lead(Goal::Doc(note))),
            "no answer is there"
        );
    }

    #[test]
    fn a_document_an_answer_names_opens_once_the_tablet_has_it() {
        let (_dir, mut app, note) = answered();
        let session = app.desk.doc();
        let meta = app.shelf.filed(note).unwrap();
        app.shelf = Shelf::new(Vec::new());
        tap(&mut app, desk::Id::Lead(Goal::Doc(note)));
        assert_eq!(app.desk.doc(), session, "it is not here yet");
        assert!(shows(&app, awaited::Id::Stop));
        let news = theirs(&app, note, meta);
        act(&mut app, news);
        assert_eq!(app.desk.doc(), Some(note));
        assert!(!shows(&app, awaited::Id::Stop));
        assert!(shows(&app, desk::Id::Return), "the way back");
    }

    #[test]
    fn a_question_sent_is_answered_into_its_session_once_left() {
        let (dir, mut app) = stored();
        app.session();
        act(&mut app, Report::News(News::Link(Reach::Up)));
        act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
        tap(&mut app, panels::Id::Tool(Tool::Cutoff));
        let across = drawn(Width::Medium, &[(150, 900), (1440, 905)]);
        act(&mut app, Report::Pen(Pen::Stroke(2, across)));
        let doc = app.desk.doc().unwrap();
        app.ports.load(doc).unwrap();
        let listed = fs::read_to_string(dir.path().join("asking")).unwrap();
        let words: Vec<&str> = listed.trim().split(' ').collect();
        assert_eq!(words.len(), 4, "one question awaits: {listed}");
        let asked = Asked::parse(listed.trim()).unwrap();
        assert_eq!(asked.doc, doc);
        assert_eq!(words[0], doc.to_string());
        app.leave(false);
        app.go(View::Library);
        app.step([]);
        let filed = app.shelf.filed(doc).unwrap();
        assert_eq!(
            filed.last.unwrap().page,
            Some(0),
            "at the question"
        );
        assert!(!filed.news, "nothing to see yet");
        let waiting = app
            .shelf
            .preview(doc)
            .expect("the tile, waiting");
        let answer = saying("Yes.");
        let answered =
            Report::News(News::Answered(asked, JobState::Done(answer)));
        let damage = app.report(answered);
        assert!(
            damage.is_none(),
            "only its tile, which the diff finds"
        );
        app.step([]);
        let content = app.ports.load(doc).unwrap().doc;
        let turns = content.kids(GlyphID::ROOT);
        assert_eq!(turns.len(), 3, "the turn, its answer, a new turn");
        let filed = app.shelf.filed(doc).unwrap();
        assert!(filed.news, "an answer to see");
        let left = filed.last.unwrap();
        assert_eq!(left.page, Some(1), "it opens at the answer");
        assert_eq!(left.origin.y, Sp(0));
        assert!(matches!(
            content.turn(asked.turn),
            Some(Turn::Ask(Stage::Answered { .. }))
        ));
        let listed = fs::read_to_string(dir.path().join("asking")).unwrap();
        assert!(
            listed.trim().is_empty(),
            "nothing awaits: {listed}"
        );
        let answered = app
            .shelf
            .preview(doc)
            .expect("the tile, answered");
        assert_ne!(answered, waiting, "drawn again");
        app.load(doc);
        app.go(View::Library);
        let filed = app.shelf.filed(doc).unwrap();
        assert!(!filed.news, "seen");
    }

    #[test]
    fn an_answer_not_seen_is_kept_as_news_until_its_session_is_opened() {
        let news = |seen: bool| {
            let (mut dir, mut app, _, done) = asked();
            let session = app.desk.doc().unwrap();
            app.go(View::Library);
            act(&mut app, done);
            if seen {
                app.load(session);
            }
            drop(app);
            let listed = dir.kept().catalog();
            let of = |(doc, _): &&(DocID, Meta)| *doc == session;
            listed
                .iter()
                .find(of)
                .unwrap()
                .1
                .news
        };
        assert!(news(false));
        assert!(!news(true));
    }

    #[test]
    fn undo_lets_go_of_what_is_chosen() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
        act(&mut app, Report::Pen(Pen::Stroke(2, line(600))));
        lasso(&mut app, 3);
        assert!(shows(&app, Act::Delete));
        tap(&mut app, panels::Id::Undo);
        assert_eq!(app.desk.len(), 1, "undo takes the second stroke");
        assert!(
            !shows(&app, Act::Delete),
            "nothing stays chosen that undo took"
        );
    }

    #[test]
    fn a_selection_on_a_past_version_never_deletes_from_the_working_copy() {
        let (_dir, mut app) = stored();
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
        mint(&mut app);
        act(&mut app, Report::Pen(Pen::Stroke(2, line(900))));
        tap(&mut app, panels::Id::Version);
        tap(&mut app, versions::Id::Version(0));
        tap(&mut app, versions::Id::Close);
        lasso(&mut app, 3);
        assert!(shows(&app, Act::Copy));
        tap(&mut app, panels::Id::Version);
        let over = shows(&app, Act::Copy);
        tap(&mut app, versions::Id::Working);
        tap(&mut app, versions::Id::Close);
        if let Some(at) = find(&app, Id::from(Act::Delete)) {
            act(&mut app, Report::Pen(Pen::Tap(at)));
        }
        let len = app.desk.len();
        assert_eq!(
            len, 2,
            "what was chosen on 0.1.0 stays in the working copy"
        );
        assert!(!over, "the menu never answers over a card");
    }

    #[test]
    fn a_tap_between_keys_keeps_the_versions_card_and_its_message() {
        let (_dir, mut app) = written();
        tap(&mut app, panels::Id::Version);
        tap(&mut app, versions::Id::Message);
        tap(&mut app, versions::Id::Key(Key::Char('d')));
        let q = Id::from(versions::Id::Key(Key::Char('q')));
        let gap = Point::new(176, find(&app, q).unwrap().y);
        act(&mut app, Report::Pen(Pen::Tap(gap)));
        let open = shows(&app, versions::Id::Working);
        let typing = shows(&app, q);
        tap(&mut app, versions::Id::Bump(Bump::Minor));
        let doc = app.desk.doc().unwrap();
        tap(&mut app, versions::Id::Close);
        act(&mut app, swiped(Side::Left));
        let mints = app.shelf.filed(doc).unwrap().mints;
        assert!(
            open && typing,
            "a tap between two keys does nothing"
        );
        assert_eq!(mints[0].message, "d");
    }

    #[test]
    fn choosing_a_version_puts_the_keyboard_away() {
        let (_dir, mut app) = written();
        mint(&mut app);
        act(&mut app, Report::Pen(Pen::Stroke(2, stroke())));
        tap(&mut app, panels::Id::Version);
        tap(&mut app, versions::Id::Message);
        tap(&mut app, versions::Id::Version(0));
        let q = Id::from(versions::Id::Key(Key::Char('q')));
        let keys = shows(&app, q);
        assert!(!keys, "no keyboard types into a field not shown");
    }

    #[test]
    fn a_version_holds_the_content_its_digest_names() {
        let (_dir, mut app) = stored();
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Pen(Pen::Stroke(1, line(500))));
        tap(&mut app, panels::Id::Version);
        act(&mut app, Report::Pen(Pen::Stroke(2, line(900))));
        tap(&mut app, versions::Id::Bump(Bump::Minor));
        let doc = app.desk.doc().unwrap();
        tap(&mut app, versions::Id::Close);
        act(&mut app, swiped(Side::Left));
        let mint = app.shelf.filed(doc).unwrap().mints[0].clone();
        let version = app
            .ports
            .version(mint.head)
            .unwrap();
        assert_eq!(mint.print, digest(&version, GlyphID::ROOT));
    }

    #[test]
    fn a_fork_the_store_refuses_files_nothing() {
        let (dir, mut app) = written();
        let note = app.desk.doc().unwrap();
        tap(&mut app, panels::Id::Version);
        app.ports.flush();
        let docs = dir.path().join("docs");
        fs::set_permissions(&docs, Permissions::from_mode(0o555)).unwrap();
        tap(&mut app, versions::Id::Fork);
        let shelved = app.shelf.shown();
        let still = app.desk.doc();
        fs::set_permissions(&docs, Permissions::from_mode(0o755)).unwrap();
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
        act(&mut app, Report::Pen(Pen::Tap(about)));
        let close = Id::from(about::Id::Close);
        assert!(shows(&app, close), "the About card is up");
        let up = Event::Drag {
            from: Point::new(800, 1500),
            to: Point::new(800, 700),
        };
        act(&mut app, up.into());
        assert!(shows(&app, close), "the card stays");
        let shut = find(&app, close).unwrap();
        act(&mut app, Report::Pen(Pen::Tap(shut)));
        assert_eq!(find(&app, doc(0)), Some(at), "the grid stays");
    }

    #[test]
    fn a_second_tap_on_a_bump_button_shows_no_past_version() {
        let (_dir, mut app) = stored();
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        (1..=3).for_each(|n| {
            act(&mut app, Report::Pen(Pen::Stroke(n, stroke())));
            tap(&mut app, panels::Id::Version);
            tap(&mut app, versions::Id::Bump(Bump::Minor));
            tap(&mut app, versions::Id::Close);
        });
        act(&mut app, Report::Pen(Pen::Stroke(4, stroke())));
        tap(&mut app, panels::Id::Version);
        let at = tap(&mut app, versions::Id::Bump(Bump::Minor));
        act(&mut app, Report::Pen(Pen::Tap(at)));
        tap(&mut app, versions::Id::Close);
        let writable = shows(&app, panels::Id::Undo);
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

    #[test]
    fn a_panel_slid_along_takes_as_many_items_as_it_may() {
        let (mut app, _rx, _tasks) = note();
        held(&mut app, UNDO);
        let from = find(&app, panels::Id::Grip(Edge::Top)).unwrap();
        let to = Point::new(from.x - 200, from.y);
        act(&mut app, Event::Press(from).into());
        act(&mut app, Event::Dragging { from, to }.into());
        act(&mut app, Event::Drag { from, to }.into());
        let place = panels::Id::Place(Edge::Top, 0);
        (0..LONGEST).for_each(|_| {
            tap(&mut app, editor::Id::Item(Item::Rule));
            tap(&mut app, place);
        });
        let most = app
            .settings
            .panels(None, Root::Canvas)
            .iter()
            .map(|panel| panel.items.len())
            .max();
        assert_eq!(most, Some(LONGEST));
    }

    #[test]
    fn the_first_exit_shows_unsaved_writing_and_the_second_leaves() {
        let dir = tempdir().unwrap();
        let (telling, heard) = channel();
        let store = Store::open(dir.path())
            .unwrap()
            .telling(telling);
        let (tasks, inbox) = channel();
        let keeper = thread::spawn(move || store.run(inbox));
        let (tx, _rx) = channel();
        let closing = tasks.clone();
        let mut app = App::new(
            Ports::new(tx, tasks, channel().0),
            (1620, 2160),
            Vec::new(),
            Profile::default(),
        );
        app.frame(vec![(app.area(), Class::Page)]);
        act(&mut app, swiped(Side::Right));
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        app.ports.flush();
        let doc = app.desk.doc().unwrap();
        let docs = dir.path().join("docs");
        let folder = fs::read_dir(&docs)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let folders = [
            folder.clone(),
            folder.join("journal"),
            dir.path().join("objects"),
        ];
        let mode = |m| {
            folders
                .iter()
                .filter(|f| f.exists())
                .for_each(|f| {
                    fs::set_permissions(f, Permissions::from_mode(m)).unwrap();
                })
        };
        app.desk
            .sheet
            .checkpoint(&app.ports);
        app.ports.flush();
        mode(0o555);
        act(&mut app, Report::Pen(Pen::Stroke(2, line(700))));
        app.ports.flush();
        let told: Vec<Report> = heard.try_iter().collect();
        told.into_iter()
            .for_each(|report| act(&mut app, report));
        app.ports.flush();
        act(&mut app, swiped(Side::Left));
        assert!(app.view == View::Library);
        app.after = Some(After::Shutdown);
        assert!(app.stays(), "the first time");
        assert_eq!((app.after, app.desk.doc()), (None, Some(doc)));
        assert!(app.view == View::Note);
        assert_eq!(app.desk.len(), 2, "whole");
        app.after = Some(After::Shutdown);
        assert!(!app.stays(), "the second");
        mode(0o755);
        app.desk
            .sheet
            .checkpoint(&app.ports);
        app.ports.flush();
        heard
            .try_iter()
            .for_each(|report| act(&mut app, report));
        app.after = Some(After::Return);
        assert!(!app.stays(), "once saved");
        drop(app);
        closing.send(Task::Close).unwrap();
        keeper.join().unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert!(store.catalog().len() == 1);
    }

    /// Chooses the first document of `app`'s library, by holding it.
    fn chosen(app: &mut App) -> (DocID, Meta) {
        let doc = app.shelf.docs()[0];
        let at = find(app, grid::Id::Doc(doc)).unwrap();
        act(app, Event::Press(at).into());
        act(app, Event::Fingers(0).into());
        (doc, app.shelf.filed(doc).unwrap())
    }

    #[test]
    fn a_choice_ends_with_the_last_document_of_it_deleted_elsewhere() {
        let mut app = shelved(3);
        let (doc, _) = chosen(&mut app);
        tap(&mut app, select::Id::About);
        act(&mut app, Report::News(News::Gone(doc)));
        assert!(!app.shelf.selecting(), "nothing is chosen");
        assert!(!shows(&app, about::Id::Card));
        let (from, to) = (Point::new(1200, 1000), Point::new(400, 1010));
        act(&mut app, Event::Drag { from, to }.into());
        assert!(shows(&app, shelf::Id::Add), "the library turns");
    }

    #[test]
    fn news_of_a_document_just_deleted_does_not_bring_it_back() {
        let (_dir, tasks) = Stocked::new();
        let mut app = listed(3, tasks);
        let (doc, meta) = chosen(&mut app);
        tap(&mut app, select::Id::Delete);
        let newer = Meta {
            title: "Filled in".into(),
            ..meta
        };
        let news = theirs(&app, doc, newer);
        act(&mut app, news);
        assert!(!shows(&app, grid::Id::Doc(doc)));
        tap(&mut app, select::Id::Undo);
        let back = app.shelf.filed(doc).unwrap();
        assert_eq!(
            back.title, "Filled in",
            "undone, it is as it has become"
        );
    }

    #[test]
    fn undo_takes_back_what_done_did_and_nothing_that_came_since() {
        let (_dir, tasks) = Stocked::new();
        let mut app = listed(3, tasks);
        let (doc, meta) = chosen(&mut app);
        tap(&mut app, select::Id::Toggle(Action::Lock));
        tap(&mut app, select::Id::Done);
        let newer = Meta {
            title: "Filled in".into(),
            locked: true,
            ..meta
        };
        let news = theirs(&app, doc, newer);
        act(&mut app, news);
        tap(&mut app, select::Id::Undo);
        let now = app.shelf.filed(doc).unwrap();
        assert_eq!((&*now.title, now.locked), ("Filled in", false));
    }

    #[test]
    fn a_title_only_looked_at_is_not_given_again() {
        let (_dir, tasks) = Stocked::new();
        let mut app = listed(3, tasks);
        let (doc, meta) = chosen(&mut app);
        tap(&mut app, select::Id::About);
        tap(&mut app, about::Id::Title);
        let newer = Meta {
            title: "Filled in".into(),
            ..meta
        };
        let news = theirs(&app, doc, newer);
        act(&mut app, news);
        tap(&mut app, about::Id::Close);
        let now = app.shelf.filed(doc).unwrap();
        assert_eq!(now.title, "Filled in");
    }

    #[test]
    fn an_answer_does_not_move_the_page_under_a_finger() {
        let (_dir, mut app, _, done) = asked();
        let before = app.told.0.view;
        let (from, to) = (Point::new(800, 900), Point::new(800, 1500));
        act(&mut app, Event::Fingers(1).into());
        act(&mut app, Event::Dragging { from, to }.into());
        act(&mut app, done);
        app.due();
        assert_eq!(app.told.0.view, before);
        assert_eq!(app.late.len(), 1, "it waits");
        act(&mut app, Event::Drag { from, to }.into());
        app.due();
        assert!(app.late.is_empty(), "until the finger is lifted");
    }

    #[test]
    fn a_session_named_as_it_is_answered_still_says_it_was_answered() {
        let (_dir, mut app, _, done) = asked();
        let doc = app.desk.doc().unwrap();
        act(&mut app, swiped(Side::Left));
        let named = Meta {
            title: "Rivers".into(),
            ..app.shelf.filed(doc).unwrap()
        };
        let news = theirs(&app, doc, named);
        act(&mut app, done);
        act(&mut app, news);
        let entry = app.shelf.filed(doc).unwrap();
        assert_eq!((&*entry.title, entry.news), ("Rivers", true));
    }

    #[test]
    fn a_panel_in_hand_is_let_go_of_as_another_document_shows() {
        let (_dir, mut app, note) = answered();
        let meta = app.shelf.filed(note).unwrap();
        app.shelf = Shelf::new(Vec::new());
        tap(&mut app, desk::Id::Lead(Goal::Doc(note)));
        let from = find(&app, panels::Id::Tool(Tool::Highlighter)).unwrap();
        act(&mut app, Event::Press(from).into());
        let news = theirs(&app, note, meta);
        act(&mut app, news);
        assert_ne!(app.desk.doc(), Some(note), "not under a finger");
        clock::pass(HAND);
        app.due();
        assert_eq!(
            app.desk.doc(),
            Some(note),
            "but under a resting one"
        );
        act(&mut app, Event::Fingers(0).into());
        assert!(!arranging(&app));
    }

    #[test]
    fn a_preset_chosen_for_a_new_note_lasts_through_settings() {
        let (mut app, _rx, _tasks) = note();
        held(&mut app, UNDO);
        tap(&mut app, editor::Id::New);
        tap(&mut app, editor::Id::Close);
        let worn = app.worn;
        assert!(worn.is_some());
        app.go(View::Settings);
        app.go(View::Note);
        assert_eq!(app.worn, worn);
        app.blank();
        assert_eq!(app.worn, None, "it is not the next one's");
    }

    #[test]
    fn the_exit_shows_every_note_that_is_not_saved_once() {
        let (_dir, mut app) = written();
        let one = app.desk.doc().unwrap();
        act(&mut app, swiped(Side::Left));
        act(&mut app, swiped(Side::Right));
        tap(&mut app, picker::Id::Blank(Band::Note));
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        let two = app.desk.doc().unwrap();
        assert!(
            app.shelf.filed(two).is_none(),
            "new, and on the desk"
        );
        app.go(View::Settings);
        let why = || Some("the device is full".to_owned());
        act(&mut app, Report::News(News::Saving(one, why())));
        act(&mut app, Report::News(News::Saving(two, why())));
        let mut seen: Vec<DocID> = iter::from_fn(|| {
            app.stays()
                .then(|| app.desk.doc().unwrap())
        })
        .collect();
        seen.sort();
        let mut both = vec![one, two];
        both.sort();
        assert_eq!(seen, both);
        act(&mut app, Report::News(News::Saving(one, None)));
        assert!(!app.stays());
        act(&mut app, Report::News(News::Saving(one, why())));
        assert!(app.stays(), "a failure since is shown, too");
    }

    #[test]
    fn a_document_deleted_elsewhere_is_no_longer_the_one_before() {
        let (_dir, mut app) = written();
        let one = app.desk.doc().unwrap();
        act(&mut app, swiped(Side::Left));
        act(&mut app, swiped(Side::Right));
        tap(&mut app, picker::Id::Blank(Band::Note));
        act(&mut app, Report::Pen(Pen::Stroke(1, stroke())));
        assert!(shows(&app, panels::Id::Back));
        app.ports.delete(one);
        act(&mut app, Report::News(News::Gone(one)));
        let back = app
            .scene
            .find(Id::from(panels::Id::Back));
        assert!(back.is_none(), "it would lead nowhere");
    }

    #[test]
    fn only_what_is_on_the_desk_is_open() {
        let (_dir, mut app, done) = {
            let (dir, app, _, done) = asked();
            (dir, app, done)
        };
        let doc = app.desk.doc().unwrap();
        let fate = |app: &App| {
            app.ports
                .fate(doc)
                .expect("a store")
        };
        assert_eq!(fate(&app), Fate::Open);
        app.go(View::Settings);
        assert!(app.open(doc.into()).is_some());
        assert_eq!(app.view, View::Note);
        assert_eq!(
            fate(&app),
            Fate::Open,
            "shown again, it is still open"
        );
        app.go(View::Library);
        act(&mut app, done);
        assert_ne!(fate(&app), Fate::Open, "answered while closed");
        app.develop();
        assert_ne!(fate(&app), Fate::Open, "its preview drawn");
    }

    /// A bubble's control is a hole in what the pen writes on, so the app
    /// draws what is written over one.
    #[test]
    fn ink_over_a_bubbles_control_shows_once_the_pen_lifts() {
        let says = |n| vec![Value::Own(0, n)];
        let (_dir, mut app, _, bubble) = bubbled(|_| {
            vec![control(
                applet::Look::Choice,
                vec![says(0), says(1)],
            )]
        });
        let state = desk::Id::State(bubble, (0, 1));
        let over = find(&app, state).unwrap();
        let ends = [(over.x, over.y + 900), (over.x, over.y - 60)];
        let line = inked(app.desk.seen(), Width::Medium, &ends);
        let (area, _) = app
            .report(Report::Pen(Pen::Stroke(2, line)))
            .unwrap();
        assert!(area.contains(over));
        let pads = app.scene.pads();
        assert!(
            pads.iter()
                .any(|pad| pad.contains(over)),
            "the eraser takes it from there too"
        );
    }

    #[test]
    fn a_shape_no_page_takes_leaves_the_screen_with_the_stroke() {
        let (_dir, mut app, note) = answered();
        let Point { x, y } =
            find(&app, desk::Id::Lead(Goal::Doc(note))).unwrap();
        let view = app.desk.seen();
        let to = |end| inked(view, Width::Medium, &[(x, y), end]);
        let snap = Report::Pen(Pen::Snap {
            shape: to((x + 200, y + 300)),
            wet: to((x + 200, y)),
            seq: 2,
        });
        let (area, _) = app.report(snap).unwrap();
        assert!(area.contains(Point::new(x + 199, y + 299)));
    }

    #[test]
    fn the_pen_taps_wherever_there_is_no_note() {
        let mut app = shelved(3);
        assert!(
            app.scene
                .holes()
                .contains(&app.area())
        );
        tap(&mut app, shelf::Id::Screen(0));
        assert!(
            app.scene
                .holes()
                .contains(&app.area()),
            "in search"
        );
    }
}
