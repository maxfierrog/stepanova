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

use stepanova_core::glyph::Stroke;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Meta;
use stepanova_core::profile::Open;
use stepanova_core::profile::Profile;

use std::collections::HashSet;
use std::iter;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;
use std::time::Instant;

use crate::canvas::desk::Desk;
use crate::canvas::desk::Revised;
use crate::canvas::panels;
use crate::library::about;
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
use crate::overlay::outline;
use crate::overlay::quick;
use crate::overlay::quick::Facts;
use crate::overlay::quick::Lamp;
use crate::overlay::versions;
use crate::ports::Ports;
use crate::reader::pdf;
use crate::reader::worker::Done;
use crate::screen::Cmd;
use crate::settings::panes;
use crate::settings::panes::Settings;
use crate::settings::sidebar;
use crate::store::docs::Task;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
use crate::ui::paint;
use crate::ui::paint::Class;
use crate::ui::paint::Strip;
use crate::ui::scene::Scene;
use crate::ui::widget;

/* CONSTANTS */

const TICK: Duration = Duration::from_secs(60);
const MARGIN: (i32, i32) = (12, 10);
const FINGERS: usize = 5;

/* TYPE ALIASES */

type Damage = Option<(Area, Class)>;

/* ENUMERATIONS */

/// What the app hears about, from the screen and the input readers.
pub(crate) enum Report {
    /// A finished stroke, numbered by the screen.
    Stroke(u32, Stroke),
    /// Something from the touchscreen or the buttons.
    Input(Event),
    /// The eraser touched the page here.
    Erase(Point),
    /// The eraser left the page.
    Erased,
    /// The pen tapped chrome here.
    Tap(Point),
    /// The page worker rendered a page.
    Rendered(Done),
    /// The screen has stopped.
    Quit,
}

/// The widgets of every screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Id {
    Versions(versions::Id),
    Sidebar(sidebar::Id),
    Outline(outline::Id),
    Search(search::Id),
    Shelf(shelf::Id),
    About(about::Id),
    Select(select::Id),
    Picker(picker::Id),
    Quick(quick::Id),
    Canvas(panels::Id),
    Pane(panes::Id),
    Grid(grid::Id),
    Status,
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
    after: Option<After>,
    readings: Readings,
    settings: Settings,
    scene: Scene<Id>,
    size: (i32, i32),
    ports: Ports,
    shelf: Shelf,
    quick: bool,
    under: View,
    lamp: Lamp,
    view: View,
    desk: Desk,
}

/// The device facts the interface shows, as last read.
struct Readings {
    charge: Option<Charge>,
    battery: Option<u8>,
    taken: Instant,
    wifi: bool,
    now: Now,
}

/* IMPLEMENTATIONS */

impl From<Event> for Report {
    fn from(event: Event) -> Self {
        Report::Input(event)
    }
}

impl From<Done> for Report {
    fn from(done: Done) -> Self {
        Report::Rendered(done)
    }
}

impl From<panels::Id> for Id {
    fn from(id: panels::Id) -> Self {
        Id::Canvas(id)
    }
}

impl From<grid::Id> for Id {
    fn from(id: grid::Id) -> Self {
        Id::Grid(id)
    }
}

impl From<select::Id> for Id {
    fn from(id: select::Id) -> Self {
        Id::Select(id)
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

impl From<outline::Id> for Id {
    fn from(id: outline::Id) -> Self {
        Id::Outline(id)
    }
}

impl From<versions::Id> for Id {
    fn from(id: versions::Id) -> Self {
        Id::Versions(id)
    }
}

impl From<search::Id> for Id {
    fn from(id: search::Id) -> Self {
        Id::Search(id)
    }
}

impl From<shelf::Id> for Id {
    fn from(id: shelf::Id) -> Self {
        Id::Shelf(id)
    }
}

impl From<about::Id> for Id {
    fn from(id: about::Id) -> Self {
        Id::About(id)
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

    /// The library of `catalog` on a `size` panel, reaching the screen, the
    /// store, and the page worker through `ports`, with the device as
    /// `profile` left it.
    pub(crate) fn new(
        ports: Ports,
        size: (i32, i32),
        catalog: Vec<(DocID, Meta)>,
        profile: Profile,
    ) -> Self {
        Self {
            ports,
            lamp: Lamp::at(light::level()),
            settings: Settings::new(profile),
            shelf: Shelf::new(catalog),
            readings: Readings::take(),
            under: View::Library,
            scene: Scene::new(),
            view: View::Library,
            desk: Desk::new(),
            quick: false,
            after: None,
            size,
        }
    }

    /// Paints the first frame, then handles reports until an exit gesture or
    /// Settings ends the app. Leaves the store durable and tells the screen
    /// to quit. Returns what should happen next, and how many strokes the
    /// open note held.
    pub(crate) fn run(mut self, reports: Receiver<Report>) -> (After, usize) {
        self.desk.arm(&self.ports);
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
            let stop = batch.iter().position(exit);
            let damage = batch
                .into_iter()
                .take(stop.unwrap_or(usize::MAX))
                .filter_map(|r| self.report(r))
                .collect();
            self.desk.save(&mut self.ports);
            self.frame(damage);
            self.due();
            if stop.is_some() {
                self.after
                    .get_or_insert(After::Return);
            }
            if self.after.is_some() {
                break;
            }
        }
        self.shelf.forget(&mut self.ports);
        self.leave(None);
        self.ports.flush();
        self.ports.show(Cmd::Quit);
        let after = self.after.unwrap_or(After::Return);
        (after, self.desk.len())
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
        let poll = self.readings.taken + TICK;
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
        let stale = self.readings.taken.elapsed() >= TICK;
        let turned = self.quick && clock::now() != self.readings.now;
        if stale || turned {
            self.readings = Readings::take();
            self.frame(Vec::new());
        }
        self.desk.idle(&mut self.ports);
    }

    fn report(&mut self, report: Report) -> Damage {
        if self.shelf.undoable() && self.moves(&report) {
            self.shelf.forget(&mut self.ports);
        }
        match report {
            Report::Stroke(seq, stroke) => Some(self.desk.retire(
                seq,
                stroke,
                &self.ports,
            )),
            Report::Input(Event::Tap(at)) | Report::Tap(at) => self.tap(at),
            Report::Input(Event::Pinch { from, to }) => self.pinch(from, to),
            Report::Input(Event::Drag { from, to }) => self.drag(from, to),
            Report::Input(Event::Swipe(side)) => self.swipe(side),
            Report::Input(Event::Press(at)) => self.press(at),
            Report::Erase(at) => Some(self.desk.erase(at)),
            Report::Erased => {
                self.desk.lift();
                None
            },
            Report::Rendered(done) => {
                let shown = self.desk.accept(done);
                shown.filter(|_| self.view == View::Note)
            },
            Report::Input(_) | Report::Quit => None,
        }
    }

    fn tap(&mut self, at: Point) -> Damage {
        match self.hit(at)? {
            Id::Grid(grid::Id::Doc(doc)) if self.shelf.selecting() => {
                self.shelf.pick(doc);
                None
            },
            Id::Select(id) => {
                self.shelf
                    .choose(id, &mut self.ports);
                None
            },
            Id::Status => {
                self.quick ^= true;
                self.readings = Readings::take();
                None
            },
            Id::Sidebar(sidebar::Id::Group(group)) => {
                self.settings.choose(group);
                None
            },
            Id::Sidebar(sidebar::Id::Exit) => self.end(After::Return),
            Id::About(about::Id::Close | about::Id::Outside) => {
                self.shelf.close();
                None
            },
            Id::Shelf(shelf::Id::Screen(n)) => self.show(n),
            Id::Picker(picker::Id::Close) => self.go(self.under),
            Id::Search(id) => self.seek(id),
            Id::Versions(id) => self.revise(id),
            Id::Canvas(panels::Id::Version) => {
                self.desk.versions(&mut self.ports);
                None
            },
            Id::Pane(id) => self.adjust(id),
            Id::Picker(picker::Id::Blank) => self.blank(),
            Id::Canvas(id) => self
                .desk
                .tap(id, &self.ports, self.size),
            Id::Outline(id) => self
                .desk
                .choose(id, &self.ports, self.size),
            Id::Grid(grid::Id::Doc(doc)) => self.open(doc),
            Id::Quick(id) => self.settle(id),
            _ => None,
        }
    }

    fn press(&mut self, at: Point) -> Damage {
        match self.hit(at) {
            Some(Id::Grid(grid::Id::Doc(doc))) if !self.shelf.selecting() => {
                self.shelf.press(doc);
                None
            },
            _ => self.tap(at),
        }
    }

    fn swipe(&mut self, side: Side) -> Damage {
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

    /// A drag scrolls the library by whole rows: at least one, more for a
    /// longer drag, against the finger's direction.
    fn drag(&mut self, from: Point, to: Point) -> Damage {
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        if self.view != View::Library {
            return None;
        }
        if dy.abs() <= dx.abs() {
            let moved = self.shelf.turn(dx < 0);
            return self.turned(moved);
        }
        let moved = self.shelf.scroll(dy, self.size);
        moved.then(|| (self.area(), Class::Page))
    }

    /// The whole screen, redrawn as a page, if the library `moved` to
    /// another screen.
    fn turned(&mut self, moved: bool) -> Damage {
        if moved {
            self.shelf.forget(&mut self.ports);
        }
        moved.then(|| (self.area(), Class::Page))
    }

    fn show(&mut self, n: usize) -> Damage {
        let moved = self.shelf.show(n);
        self.turned(moved)
    }

    fn revise(&mut self, id: versions::Id) -> Damage {
        match self
            .desk
            .revise(id, &mut self.ports, self.size)
        {
            Revised::Forked(doc, meta) => {
                self.shelf.file(doc, meta, None);
                self.open(doc)
            },
            Revised::Drawn(damage) => damage,
        }
    }

    fn seek(&mut self, id: search::Id) -> Damage {
        let doc = self.shelf.seek(id)?;
        self.open(doc)
    }

    fn pinch(&mut self, from: [Point; 2], to: [Point; 2]) -> Damage {
        let note = self.view == View::Note;
        let moved = note
            && self
                .desk
                .pinch(from, to, &self.ports);
        moved.then(|| (self.area(), Class::Page))
    }

    fn adjust(&mut self, id: panes::Id) -> Damage {
        match id {
            panes::Id::Light(part) => {
                self.lamp.tap(part);
                light::set(self.lamp.level());
            },
            panes::Id::Shutdown => self.after = Some(After::Shutdown),
            panes::Id::Restart => self.after = Some(After::Restart),
            panes::Id::Clock(clock) => {
                let profile = self.settings.count(clock);
                self.ports
                    .keep(Task::Profile(profile));
            },
            panes::Id::Thumbs(thumbs) => {
                let profile = self.settings.show(thumbs);
                self.ports
                    .keep(Task::Profile(profile));
                self.shelf.redraw();
            },
            panes::Id::Open(open) => {
                let profile = self.settings.start(open);
                self.ports
                    .keep(Task::Profile(profile));
            },
            panes::Id::Close => return self.go(View::Library),
            panes::Id::Pane => {},
        }
        None
    }

    fn end(&mut self, after: After) -> Damage {
        self.after = Some(after);
        None
    }

    fn settle(&mut self, id: quick::Id) -> Damage {
        match id {
            quick::Id::Tile(quick::Tile::Settings) => {
                self.quick = false;
                return self.go(View::Settings);
            },
            quick::Id::Step(_) | quick::Id::Boost | quick::Id::Lamp => {
                self.lamp.tap(id);
                light::set(self.lamp.level());
            },
            quick::Id::Tile(quick::Tile::Refresh) => {
                self.quick = false;
                self.frame(Vec::new());
                self.ports.show(Cmd::Clean);
            },
            quick::Id::Tile(_) | quick::Id::Card => {},
            quick::Id::Outside => self.quick = false,
        }
        None
    }

    /// What a tap at `at` lands on, as things stand after the reports
    /// before it in the batch, not as the last frame showed them.
    fn hit(&self, at: Point) -> Option<Id> {
        self.view().hit(at)
    }

    fn moves(&self, report: &Report) -> bool {
        let floater = [select::Id::Undo, select::Id::Bar].map(Id::Select);
        match report {
            Report::Input(Event::Tap(at) | Event::Press(at))
            | Report::Tap(at) => !self
                .hit(*at)
                .is_some_and(|id| floater.contains(&id)),
            Report::Input(
                Event::Fingers(_)
                | Event::Power
                | Event::Drag { .. }
                | Event::Pinch { .. },
            ) => false,
            Report::Rendered(_) | Report::Quit => false,
            _ => true,
        }
    }
}

impl Readings {
    fn take() -> Self {
        Self {
            battery: battery::level(),
            charge: battery::charge(),
            taken: Instant::now(),
            wifi: network::wifi(),
            now: clock::now(),
        }
    }
}

/* Utilities for App: navigation */

impl App {
    fn go(&mut self, view: View) -> Damage {
        if matches!(view, View::Library | View::Settings) {
            self.leave(Some(self.settings.thumbs()));
        }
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
            },
            View::Note => self.desk.show(&self.ports),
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

    fn open(&mut self, doc: DocID) -> Damage {
        self.shelf.entry(doc)?;
        let loaded = self.ports.load(doc)?;
        let book = match pdf::media(&loaded.doc) {
            Some(media) => Some(self.ports.book(media)?),
            None => None,
        };
        self.leave(Some(self.settings.thumbs()));
        let meta = self.shelf.entry(doc)?;
        let (width, open) = (self.size.0, self.settings.opens());
        let meta = self
            .desk
            .open(doc, meta, loaded, book, width, open);
        self.shelf
            .file(doc, meta.clone(), None);
        self.ports
            .keep(Task::Meta { meta, doc });
        self.go(View::Note)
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
            .leave(&mut self.ports, self.size, thumbs);
        self.ports.covering(None);
        if let Some((doc, meta, picture)) = left {
            self.shelf
                .file(doc, meta.clone(), picture);
            self.ports
                .keep(Task::Meta { meta, doc });
        }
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
        let status = self.view != View::Settings;
        if let (true, Some(level)) = (status, self.readings.battery) {
            let (w, h) = widget::STATUS;
            let x = size.0 - MARGIN.0 - w;
            let area = Area::sized(x, MARGIN.1, w, h);
            widget::status(&mut scene, Id::Status, area, level);
        }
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
            wifi: self.readings.wifi,
            now: self.readings.now,
            lamp: self.lamp,
        }
    }

    fn strip(&self, area: Area, class: Class) -> Strip {
        let mut strip = Strip::new(area, class);
        if self.view == View::Note {
            self.desk
                .paint(&mut strip.pixels());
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
        Report::Input(Event::Power) | Report::Quit => true,
        _ => false,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::glyph::Arrange;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::Pdf;
    use stepanova_core::hash::Hash;

    use crate::reader::pdf::Book;
    use crate::reader::pdf::Bytes;
    use crate::reader::pdf::test::letter;
    use crate::reader::worker::Job;
    use crate::store::docs::Loaded;

    use stepanova_core::codec::Ext;

    use stepanova_core::version::Stamp;

    use crate::store::docs;
    use crate::store::docs::Store;

    use crate::screen::Input;

    use crate::canvas::desk::test::commands;

    use std::env;
    use std::fs;
    use std::path::PathBuf;
    use std::process;
    use std::sync::Arc;
    use std::sync::mpsc::channel;
    use std::thread;

    use stepanova_core::version::Bump;

    use crate::canvas::ink::Color;
    use crate::canvas::ink::Ink;
    use crate::canvas::ink::Mark;
    use crate::canvas::ink::Nib;
    use crate::canvas::ink::Width;
    use crate::canvas::viewport::Viewport;
    use crate::ui::keyboard::Key;

    const THUMB: Point = Point { x: 200, y: 300 };
    const BLANK: Point = Point { x: 200, y: 500 };
    const UNDO: Point = Point { x: 1359, y: 33 };
    const PEN: Point = Point { x: 33, y: 1033 };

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
        let damage = app.report(report);
        app.desk.save(&mut app.ports);
        app.frame(damage.into_iter().collect());
    }

    fn note() -> (App, Receiver<Input>, Receiver<Task>) {
        let (mut app, rx, tasks) = app();
        act(&mut app, Event::Swipe(Side::Right).into());
        act(&mut app, Report::Tap(BLANK));
        while rx.try_recv().is_ok() {}
        (app, rx, tasks)
    }

    fn library() -> (App, Receiver<Task>) {
        let (mut app, _rx, tasks) = note();
        act(&mut app, Report::Stroke(1, stroke()));
        act(&mut app, Event::Swipe(Side::Left).into());
        while tasks.try_recv().is_ok() {}
        (app, tasks)
    }

    #[test]
    fn a_held_touch_on_a_control_acts_as_a_tap() {
        let (mut app, _rx, _tasks) = app();
        act(&mut app, Event::Swipe(Side::Right).into());
        assert_eq!(app.view, View::Picker);
        act(&mut app, Event::Press(BLANK).into());
        assert_eq!(app.view, View::Note, "a held Blank opens a note");
        act(&mut app, Report::Stroke(1, stroke()));
        act(&mut app, Event::Press(UNDO).into());
        assert_eq!(app.desk.len(), 0, "a held Undo undoes");
    }

    #[test]
    fn a_blank_note_comes_from_the_picker() {
        let (mut app, _rx, _tasks) = app();
        assert_eq!(app.view, View::Library);
        act(&mut app, Event::Swipe(Side::Right).into());
        assert_eq!(app.view, View::Picker);
        act(&mut app, Report::Tap(BLANK));
        assert_eq!(app.view, View::Note);
        assert_eq!(app.desk.len(), 0);
    }

    #[test]
    fn an_untouched_note_never_reaches_the_library() {
        let (mut app, _rx, tasks) = note();
        act(&mut app, Event::Swipe(Side::Left).into());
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
        app.shelf
            .choose(hide, &mut app.ports);
        app.shelf
            .choose(select::Id::Done, &mut app.ports);
        act(&mut app, Event::Swipe(Side::Right).into());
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
        act(&mut app, Event::Swipe(Side::Right).into());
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
        assert_eq!(app.view, View::Library);
        assert!(app.shelf.shown() == 1);
    }

    #[test]
    fn leaving_a_note_through_the_picker_and_settings_files_it() {
        let (mut app, _rx, _tasks) = note();
        act(&mut app, Report::Stroke(1, stroke()));
        act(&mut app, Event::Swipe(Side::Right).into());
        assert_eq!(app.view, View::Picker);
        act(&mut app, Report::Tap(Point::new(1575, 31)));
        act(&mut app, Report::Tap(Point::new(1000, 1280)));
        assert_eq!(app.view, View::Settings);
        assert_eq!(app.shelf.shown(), 1);
    }

    /// The library of `count` notes, "Note 0" opened last, framed once.
    fn shelved(count: u8) -> App {
        let now = docs::now();
        let catalog: Vec<(DocID, Meta)> = (0..count)
            .map(|n| {
                let meta = Meta {
                    opened: Stamp(now.0 - i64::from(n)),
                    title: format!("Note {n}"),
                    ext: Ext::default(),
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

    /// A point that taps `id` on the screen, if one does.
    fn spot(app: &App, id: Id) -> Option<Point> {
        let (w, h) = app.size;
        (0..h)
            .step_by(8)
            .flat_map(|y| {
                (0..w)
                    .step_by(8)
                    .map(move |x| Point::new(x, y))
            })
            .find(|p| app.scene.hit(*p) == Some(id))
    }

    #[test]
    fn versions_mint_show_past_ones_read_only_and_fork_them() {
        let (mut app, dir) = stored("versions");
        act(&mut app, Event::Swipe(Side::Right).into());
        act(&mut app, Event::Tap(BLANK).into());
        act(&mut app, Report::Stroke(1, stroke()));
        let note = app.desk.doc().unwrap();
        let tap = |app: &mut App, id: Id| {
            let at = spot(app, id).unwrap_or_else(|| panic!("{id:?}"));
            act(app, Report::Tap(at));
        };
        let version = |id| Id::Versions(id);
        tap(&mut app, Id::Canvas(panels::Id::Version));
        assert!(spot(&app, version(versions::Id::Working)).is_some());
        tap(&mut app, version(versions::Id::Bump(Bump::Minor)));
        assert!(
            spot(&app, version(versions::Id::Working)).is_none(),
            "nothing changed since 0.1.0"
        );
        tap(&mut app, version(versions::Id::Close));
        act(&mut app, Report::Stroke(2, stroke()));
        tap(&mut app, Id::Canvas(panels::Id::Undo));
        tap(&mut app, Id::Canvas(panels::Id::Version));
        assert!(
            spot(&app, version(versions::Id::Working)).is_none(),
            "an edit undone changes nothing"
        );
        tap(&mut app, version(versions::Id::Close));
        act(&mut app, Report::Stroke(3, stroke()));
        assert_eq!(app.desk.len(), 2);
        tap(&mut app, Id::Canvas(panels::Id::Version));
        tap(&mut app, version(versions::Id::Version(0)));
        tap(&mut app, version(versions::Id::Close));
        act(&mut app, Report::Stroke(4, stroke()));
        assert_eq!(app.desk.len(), 2, "a past version takes no ink");
        assert!(spot(&app, Id::Canvas(panels::Id::Undo)).is_none());
        tap(&mut app, Id::Canvas(panels::Id::Version));
        tap(&mut app, version(versions::Id::Fork));
        let fork = app.desk.doc().unwrap();
        assert_ne!(fork, note);
        assert_eq!(app.desk.len(), 1, "the fork holds version 0.1.0");
        let entry = app.shelf.entry(note).unwrap();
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
            let at = spot(app, id).unwrap_or_else(|| panic!("{id:?}"));
            let report = match held {
                true => Event::Press(at).into(),
                false => Report::Tap(at),
            };
            act(app, report);
        };
        let first = Id::Grid(grid::Id::Doc(DocID::new([0; 16])));
        tap(&mut app, first, true);
        let hide = select::Id::Toggle(select::Action::Hide);
        tap(&mut app, Id::Select(hide), false);
        tap(&mut app, Id::Select(select::Id::Done), false);
        assert!(app.shelf.undoable());
        let right = Event::Drag {
            from: Point::new(400, 1000),
            to: Point::new(1200, 1080),
        };
        act(&mut app, right.into());
        assert!(!app.shelf.undoable(), "Undo is let go");
        let undo = Id::Select(select::Id::Undo);
        assert!(
            spot(&app, undo).is_none(),
            "and nothing covers the keys"
        );
        let left = Event::Drag {
            from: Point::new(1200, 1000),
            to: Point::new(400, 1080),
        };
        act(&mut app, left.into());
        let second = Id::Grid(grid::Id::Doc(DocID::new([1; 16])));
        assert!(spot(&app, second).is_some(), "back on the grid");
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
        let key = |c| Id::Search(search::Id::Key(Key::Char(c)));
        assert!(
            spot(&app, key('q')).is_some(),
            "the keyboard rises"
        );
        let typed = |app: &mut App, text: &str| {
            text.chars().for_each(|c| {
                let at = spot(app, key(c)).unwrap();
                act(app, Report::Tap(at));
            });
        };
        let row = |app: &App, n| {
            let found = search::Id::Result(DocID::new([n; 16]));
            spot(app, Id::Search(found)).map(|p| p.y)
        };
        typed(&mut app, "nite");
        assert!(
            row(&app, 0) < row(&app, 1),
            "a typo still finds them"
        );
        typed(&mut app, "zz");
        assert!(row(&app, 0).is_none(), "nothing matches nitezz");
        let done = Id::Search(search::Id::Key(Key::Action));
        let at = spot(&app, done).unwrap();
        act(&mut app, Report::Tap(at));
        let one = spot(&app, Id::Shelf(shelf::Id::Screen(1))).unwrap();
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
        let doc = |n| Some(Id::Grid(grid::Id::Doc(DocID::new([n; 16]))));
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
        let (mut app, _rx, _tasks) = app();
        act(&mut app, Event::Swipe(Side::Right).into());
        assert_eq!(app.view, View::Picker);
        let close = app
            .scene
            .nodes()
            .iter()
            .find(|node| node.id == Id::Picker(picker::Id::Close))
            .and_then(|node| node.area.bounds())
            .map(|(x, y, _, _)| Point::new(x + 20, y + 20))
            .unwrap();
        app.report(Report::Tap(close));
        app.report(Report::Tap(BLANK));
        assert_eq!(
            app.view,
            View::Library,
            "the second tap hit the library"
        );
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
        let loaded = Loaded { doc, seq: 0 };
        let id = DocID::new([5; 16]);
        app.desk
            .open(id, meta, loaded, Some(book), 1620, Open::First);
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
            .choose(delete, &mut app.ports);
        app.shelf
            .choose(select::Id::Done, &mut app.ports);
        let (from, to) = (Point::new(800, 1500), Point::new(800, 700));
        act(&mut app, Event::Drag { from, to }.into());
        let pill = app
            .scene
            .nodes()
            .iter()
            .find(|node| node.id == Id::Select(select::Id::Undo))
            .and_then(|node| node.area.bounds())
            .map(|(x, y, _, _)| Point::new(x + 10, y + 10))
            .unwrap();
        let bar = app
            .scene
            .nodes()
            .iter()
            .find(|node| node.id == Id::Select(select::Id::Bar))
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
    fn deleting_happens_once_the_next_gesture_lets_go_of_undo() {
        let (mut app, tasks) = library();
        act(&mut app, Event::Press(THUMB).into());
        let delete = select::Id::Toggle(select::Action::Delete);
        app.shelf
            .choose(delete, &mut app.ports);
        app.shelf
            .choose(select::Id::Done, &mut app.ports);
        assert!(tasks.try_recv().is_err());
        act(&mut app, Event::Swipe(Side::Right).into());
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
        let mark = Mark::highlight();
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
                    Task::Meta { .. } => "meta",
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
            .send(Event::Power.into())
            .unwrap();
        assert_eq!(app.run(inbox), (After::Return, 1));
        let kept = ["create", "journal", "checkpoint", "meta", "flush"];
        assert_eq!(keeper.join().unwrap(), kept);
    }

    #[test]
    fn five_fingers_or_power_exit() {
        assert!(exit(&Report::Input(Event::Fingers(5))));
        assert!(exit(&Report::Input(Event::Power)));
        assert!(exit(&Report::Quit));
        assert!(!exit(&Report::Input(Event::Fingers(2))));
    }
}
