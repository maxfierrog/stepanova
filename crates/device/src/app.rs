//! # App Module
//!
//! The app thread. It owns what is on screen (the library, the picker, or a
//! note) and the tool in hand, hears what the screen and the input readers
//! report, and answers with frames: strips for every area that changed,
//! found by comparing a fresh scene with the one on the panel and adding the
//! content the note says it touched. It never touches the panel itself.
//!
//! Every edit goes to the store's journal as it is made; a note is
//! checkpointed after a quiet minute, when it is left, and on exit. A new
//! note reaches the store only with its first edit.

use stepanova_core::glyph::Stroke;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Meta;
use stepanova_core::version::Stamp;
use time::OffsetDateTime;

use std::cmp::Reverse;
use std::collections::HashMap;
use std::iter;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::time::Duration;
use std::time::Instant;

use crate::canvas::ink::Nib;
use crate::canvas::ink::Shape;
use crate::canvas::note::Note;
use crate::canvas::panels;
use crate::canvas::panels::Kit;
use crate::library::grid;
use crate::library::grid::Card;
use crate::library::picker;
use crate::library::preview::preview;
use crate::library::select;
use crate::library::select::Selection;
use crate::os::battery;
use crate::os::battery::Charge;
use crate::os::clock;
use crate::os::input::Event;
use crate::os::input::Side;
use crate::os::light;
use crate::os::network;
use crate::overlay::quick;
use crate::overlay::quick::Facts;
use crate::overlay::quick::Lamp;
use crate::screen::Cmd;
use crate::store::docs;
use crate::store::docs::Loaded;
use crate::store::docs::Task;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
use crate::ui::paint;
use crate::ui::paint::Class;
use crate::ui::paint::Strip;
use crate::ui::scene::Picture;
use crate::ui::scene::Scene;
use crate::ui::widget;

/* CONSTANTS */

const QUIET: Duration = Duration::from_secs(60);
const TICK: Duration = Duration::from_secs(60);
const IDLE: Duration = Duration::from_secs(5);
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
    /// The pen tapped chrome here.
    Tap(Point),
    /// The screen has stopped.
    Quit,
}

/// The widgets of every screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Id {
    Select(select::Id),
    Picker(picker::Id),
    Quick(quick::Id),
    Canvas(panels::Id),
    Grid(grid::Id),
    Status,
}

/// What fills the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Library,
    Picker,
    Note,
}

/* API STRUCTURES */

/// The app's state.
pub(crate) struct App {
    previews: HashMap<DocID, Picture>,
    catalog: Vec<(DocID, Meta)>,
    select: Option<Selection>,
    undo: Option<Undo>,
    charge: Option<Charge>,
    battery: Option<u8>,
    screen: Sender<Cmd>,
    store: Sender<Task>,
    scene: Scene<Id>,
    checked: Instant,
    size: (i32, i32),
    broken: bool,
    entry: Entry,
    quick: bool,
    lamp: Lamp,
    under: View,
    view: View,
    note: Note,
    kit: Kit,
}

/* STRUCTURES */

/// What Undo restores after Done: the selection with its toggles, the
/// entries as they were, and the documents deleted only once Undo is gone.
struct Undo {
    before: Vec<(DocID, Meta)>,
    selection: Selection,
    deleted: Vec<DocID>,
    summary: String,
}

/// Where the open document stands in the store.
struct Entry {
    edited: Option<Instant>,
    doc: Option<DocID>,
    meta: Meta,
    saved: u64,
    seq: u64,
}

/* IMPLEMENTATIONS */

impl From<Event> for Report {
    fn from(event: Event) -> Self {
        Report::Input(event)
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

impl From<picker::Id> for Id {
    fn from(id: picker::Id) -> Self {
        Id::Picker(id)
    }
}

impl App {
    /// The library of `catalog` on a `size` panel, shown through `screen`
    /// and kept in `store`.
    pub(crate) fn new(
        screen: Sender<Cmd>,
        store: Sender<Task>,
        size: (i32, i32),
        catalog: Vec<(DocID, Meta)>,
    ) -> Self {
        Self {
            lamp: Lamp::at(light::level()),
            battery: battery::level(),
            charge: battery::charge(),
            previews: HashMap::new(),
            checked: Instant::now(),
            select: None,
            undo: None,
            entry: Entry::blank(),
            note: Note::default(),
            under: View::Library,
            scene: Scene::new(),
            view: View::Library,
            kit: Kit::default(),
            broken: false,
            quick: false,
            catalog,
            screen,
            store,
            size,
        }
    }

    /// Paints the first frame, then handles reports until an exit gesture.
    /// Leaves the store durable and tells the screen to quit. Returns how
    /// many strokes the open note held.
    pub(crate) fn run(mut self, reports: Receiver<Report>) -> usize {
        self.arm();
        self.refresh();
        self.frame(vec![(self.area(), Class::Page)]);
        while !self.broken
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
            self.frame(damage);
            self.save();
            if stop.is_some() {
                break;
            }
        }
        self.forget();
        self.leave();
        self.flush();
        let _ = self.screen.send(Cmd::Quit);
        self.note.len()
    }
}

/* Utilities for App: reports */

impl App {
    fn wait(&mut self, reports: &Receiver<Report>) -> Option<Report> {
        let mut next = reports.recv_timeout(IDLE);
        while let Err(RecvTimeoutError::Timeout) = next {
            self.idle();
            next = reports.recv_timeout(IDLE);
        }
        next.ok()
    }

    fn idle(&mut self) {
        if self.checked.elapsed() >= TICK {
            self.battery = battery::level();
            self.checked = Instant::now();
            self.frame(Vec::new());
        }
        if self
            .entry
            .edited
            .is_some_and(|t| t.elapsed() >= QUIET)
        {
            self.checkpoint();
        }
    }

    fn report(&mut self, report: Report) -> Damage {
        if self.undo.is_some() && self.moves(&report) {
            self.forget();
        }
        match report {
            Report::Input(Event::Tap(at)) | Report::Tap(at) => self.tap(at),
            Report::Input(Event::Press(at)) => self.press(at),
            Report::Erase(at) => Some((self.note.erase(at), Class::Mark)),
            Report::Stroke(seq, stroke) => self.retire(seq, stroke),
            Report::Input(Event::Pinch { from, to }) => self.pinch(from, to),
            Report::Input(Event::Swipe(side)) => self.swipe(side),
            Report::Input(_) | Report::Quit => None,
        }
    }

    fn retire(&mut self, seq: u32, stroke: Stroke) -> Damage {
        let refused = self.entry.meta.locked;
        let area = match refused {
            true => Shape::of(&stroke, &self.note.view()).bounds,
            false => self.note.add(stroke),
        };
        let _ = self.screen.send(Cmd::Retire(seq));
        Some((
            area,
            if refused { Class::Mark } else { Class::Ui },
        ))
    }

    fn tap(&mut self, at: Point) -> Damage {
        match self.scene.hit(at)? {
            Id::Canvas(panels::Id::Undo) => {
                Some((self.note.undo(), Class::Mark))
            },
            Id::Canvas(panels::Id::Redo) => {
                Some((self.note.redo(), Class::Mark))
            },
            Id::Picker(picker::Id::Close) => self.go(self.under),
            Id::Canvas(id) => {
                if self.kit.tap(id).is_some() {
                    self.arm();
                }
                None
            },
            Id::Select(id) => self.choose(id),
            Id::Picker(picker::Id::Blank) => self.blank(),
            Id::Quick(id) => self.settle(id),
            Id::Status => {
                self.quick ^= true;
                self.charge = battery::charge();
                None
            },
            Id::Grid(grid::Id::Doc(n)) if self.select.is_some() => self.pick(n),
            Id::Grid(grid::Id::Doc(n)) => self.open(n),
            _ => None,
        }
    }

    fn swipe(&mut self, side: Side) -> Damage {
        match (self.view, side) {
            (View::Library | View::Note, Side::Right) => {
                self.under = self.view;
                self.go(View::Picker)
            },
            (View::Picker, Side::Left) => self.go(self.under),
            (View::Note, Side::Left) => {
                self.leave();
                self.go(View::Library)
            },
            _ => None,
        }
    }

    fn pinch(&mut self, from: [Point; 2], to: [Point; 2]) -> Damage {
        if self.view != View::Note {
            return None;
        }
        let view = self.note.view().pinch(from, to);
        if view == self.note.view() {
            return None;
        }
        self.note.look(view);
        let _ = self
            .screen
            .send(Cmd::Viewport(view));
        Some((self.area(), Class::Page))
    }

    fn settle(&mut self, id: quick::Id) -> Damage {
        match id {
            quick::Id::Tile(quick::Tile::Refresh) => {
                self.quick = false;
                self.frame(Vec::new());
                let _ = self.screen.send(Cmd::Clean);
            },
            quick::Id::Outside => self.quick = false,
            quick::Id::Step(_) | quick::Id::Boost | quick::Id::Lamp => {
                self.lamp.tap(id);
                light::set(self.lamp.level());
            },
            quick::Id::Tile(_) | quick::Id::Card => {},
        }
        None
    }

    fn arm(&self) {
        let nib = match self.entry.meta.locked {
            true => Nib::Rest,
            false => self.kit.nib(),
        };
        let _ = self.screen.send(Cmd::Nib(nib));
    }
}

/* Utilities for App: multiselect */

impl App {
    fn press(&mut self, at: Point) -> Damage {
        let Some(Id::Grid(grid::Id::Doc(n))) = self.scene.hit(at) else {
            return None;
        };
        let (doc, _) = self.sorted().get(n).cloned()?;
        if self.select.is_none() {
            self.select = Some(Selection::new(doc, &self.catalog));
        }
        None
    }

    fn pick(&mut self, n: usize) -> Damage {
        let (doc, _) = self.sorted().get(n).cloned()?;
        let selection = self.select.as_mut()?;
        selection.flip(doc, &self.catalog);
        if selection.empty() {
            self.select = None;
        }
        None
    }

    fn choose(&mut self, id: select::Id) -> Damage {
        match id {
            select::Id::Toggle(action) => {
                if let Some(selection) = self.select.as_mut() {
                    selection.tap(action);
                }
            },
            select::Id::Done => self.apply(),
            select::Id::Undo => self.revert(),
            select::Id::Count | select::Id::Bar => {},
        }
        None
    }

    fn apply(&mut self) {
        let Some(selection) = self.select.take() else {
            return;
        };
        let batch = selection.batch();
        let chosen: Vec<DocID> = selection.docs().collect();
        let before: Vec<(DocID, Meta)> = self
            .catalog
            .iter()
            .filter(|(doc, _)| chosen.contains(doc))
            .cloned()
            .collect();
        let deleted = match batch.delete {
            true => chosen.clone(),
            false => Vec::new(),
        };
        self.catalog
            .retain(|(doc, _)| !deleted.contains(doc));
        let changed: Vec<(DocID, Meta)> = self
            .catalog
            .iter_mut()
            .filter(|(doc, _)| chosen.contains(doc))
            .map(|(doc, meta)| {
                meta.hidden = batch.hide.unwrap_or(meta.hidden);
                meta.locked = batch.lock.unwrap_or(meta.locked);
                (*doc, meta.clone())
            })
            .collect();
        changed
            .into_iter()
            .for_each(|(doc, meta)| self.keep(Task::Meta { meta, doc }));
        self.undo = Some(Undo {
            summary: batch.summary(chosen.len()),
            selection,
            deleted,
            before,
        });
    }

    fn revert(&mut self) {
        let Some(undo) = self.undo.take() else {
            return;
        };
        undo.before
            .into_iter()
            .for_each(|(doc, meta)| {
                self.catalog
                    .retain(|(d, _)| *d != doc);
                self.catalog
                    .push((doc, meta.clone()));
                if !undo.deleted.contains(&doc) {
                    self.keep(Task::Meta { meta, doc });
                }
            });
        self.select = Some(undo.selection);
    }

    fn forget(&mut self) {
        let Some(undo) = self.undo.take() else {
            return;
        };
        undo.deleted
            .into_iter()
            .for_each(|doc| {
                self.previews.remove(&doc);
                self.keep(Task::Delete { doc });
            });
    }

    fn moves(&self, report: &Report) -> bool {
        let undo = Some(Id::Select(select::Id::Undo));
        match report {
            Report::Input(Event::Tap(at)) | Report::Tap(at) => {
                self.scene.hit(*at) != undo
            },
            Report::Input(Event::Fingers(_) | Event::Power) => false,
            Report::Quit => false,
            _ => true,
        }
    }
}

/* Utilities for App: navigation */

impl App {
    fn go(&mut self, view: View) -> Damage {
        match view {
            View::Note => {
                let _ = self
                    .screen
                    .send(Cmd::Viewport(self.note.view()));
                self.arm();
            },
            View::Library => self.refresh(),
            View::Picker => {},
        }
        self.view = view;
        Some((self.area(), Class::Page))
    }

    fn blank(&mut self) -> Damage {
        self.leave();
        self.note = Note::default();
        self.entry = Entry::blank();
        self.go(View::Note)
    }

    fn open(&mut self, n: usize) -> Damage {
        let (doc, meta) = self.sorted().get(n).cloned()?;
        let loaded = self.load(doc)?;
        self.leave();
        let meta = Meta {
            opened: docs::now(),
            ..meta
        };
        self.entry = Entry {
            saved: loaded.seq,
            seq: loaded.seq,
            doc: Some(doc),
            edited: None,
            meta,
        };
        self.note = Note::open(loaded.doc);
        self.list();
        let meta = self.entry.meta.clone();
        self.keep(Task::Meta { meta, doc });
        self.go(View::Note)
    }

    fn leave(&mut self) {
        self.checkpoint();
        let Some(doc) = self.entry.doc else {
            return;
        };
        self.list();
        if let Some(picture) = preview(&self.note, self.size.0) {
            self.previews.insert(doc, picture);
        }
    }

    fn list(&mut self) {
        let Some(doc) = self.entry.doc else {
            return;
        };
        self.catalog
            .retain(|(d, _)| *d != doc);
        self.catalog
            .push((doc, self.entry.meta.clone()));
    }

    fn refresh(&mut self) {
        let missing: Vec<DocID> = self
            .catalog
            .iter()
            .map(|(doc, _)| *doc)
            .filter(|doc| !self.previews.contains_key(doc))
            .collect();
        missing
            .into_iter()
            .for_each(|doc| {
                let note = self
                    .load(doc)
                    .map(|l| Note::open(l.doc));
                let picture = note.and_then(|n| preview(&n, self.size.0));
                if let Some(picture) = picture {
                    self.previews.insert(doc, picture);
                }
            });
    }

    fn sorted(&self) -> Vec<(DocID, Meta)> {
        let mut sorted: Vec<(DocID, Meta)> = self
            .catalog
            .iter()
            .filter(|(_, meta)| !meta.hidden)
            .cloned()
            .collect();
        sorted.sort_by_key(|(_, meta)| Reverse(meta.opened));
        sorted
    }

    fn cards(&self) -> Vec<Card> {
        self.sorted()
            .into_iter()
            .map(|(doc, meta)| Card {
                date: format!("Created {}", day(meta.created)),
                chosen: self
                    .select
                    .as_ref()
                    .map(|s| s.has(doc)),
                preview: self.previews.get(&doc).cloned(),
                locked: meta.locked,
                title: meta.title,
            })
            .collect()
    }
}

/* Utilities for App: frames */

impl App {
    fn frame(&mut self, content: Vec<(Area, Class)>) {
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
        let _ = self
            .screen
            .send(Cmd::Frame { strips, holes });
    }

    fn view(&self) -> Scene<Id> {
        let mut scene = Scene::new();
        match self.view {
            View::Library => self.library(&mut scene),
            View::Note => panels::view(&mut scene, self.size, &self.kit),
            View::Picker => picker::view(&mut scene, self.size),
        }
        if let Some(level) = self.battery {
            let (w, h) = widget::STATUS;
            let x = self.size.0 - MARGIN.0 - w;
            let area = Area::sized(x, MARGIN.1, w, h);
            widget::status(&mut scene, Id::Status, area, level);
        }
        if self.quick {
            let facts = Facts {
                battery: self.battery,
                charge: self.charge,
                wifi: network::wifi(),
                now: clock::now(),
                lamp: self.lamp,
            };
            quick::view(&mut scene, self.size, &facts);
        }
        scene
    }

    fn library(&self, scene: &mut Scene<Id>) {
        grid::view(scene, self.size, &self.cards());
        if let Some(selection) = &self.select {
            select::bar(scene, self.size, selection);
        }
        if let Some(undo) = &self.undo {
            select::undo(scene, self.size, &undo.summary);
        }
    }

    fn strip(&self, area: Area, class: Class) -> Strip {
        let mut strip = Strip::new(area, class);
        if self.view == View::Note {
            self.note
                .paint(&mut strip.pixels());
        }
        strip.draw(&self.scene);
        strip
    }

    fn area(&self) -> Area {
        Area::sized(0, 0, self.size.0, self.size.1)
    }
}

/* Utilities for App: the store */

impl App {
    fn save(&mut self) {
        let edits = self.note.drain();
        if edits.is_empty() {
            return;
        }
        let doc = self.created();
        edits.into_iter().for_each(|edit| {
            self.entry.seq += 1;
            let seq = self.entry.seq;
            self.keep(Task::Journal { edit, doc, seq });
        });
        self.entry.edited = Some(Instant::now());
    }

    fn created(&mut self) -> DocID {
        if let Some(doc) = self.entry.doc {
            return doc;
        }
        let doc = docs::fresh();
        let meta = self.entry.meta.clone();
        self.keep(Task::Create { meta, doc });
        self.entry.doc = Some(doc);
        doc
    }

    fn checkpoint(&mut self) {
        self.save();
        let Some(doc) = self.entry.doc else {
            return;
        };
        if self.entry.seq == self.entry.saved {
            return;
        }
        self.keep(Task::Checkpoint {
            tree: self.note.doc().tree(),
            next: self.note.doc().next(),
            seq: self.entry.seq,
            doc,
        });
        self.entry.saved = self.entry.seq;
        self.entry.edited = None;
    }

    fn keep(&mut self, task: Task) {
        if self.store.send(task).is_err() && !self.broken {
            eprintln!("stepanova: the store stopped; quitting");
            self.broken = true;
        }
    }

    fn load(&self, doc: DocID) -> Option<Loaded> {
        let (reply, answer) = channel();
        self.store
            .send(Task::Load { reply, doc })
            .ok()?;
        answer.recv().ok()?
    }

    fn flush(&self) {
        let (done, wait) = channel();
        if self
            .store
            .send(Task::Flush(done))
            .is_ok()
        {
            let _ = wait.recv();
        }
    }
}

impl Entry {
    fn blank() -> Self {
        let now = docs::now();
        let meta = Meta {
            title: format!("Note, {}", day(now)),
            created: now,
            opened: now,
            hidden: false,
            locked: false,
        };
        Self {
            edited: None,
            doc: None,
            saved: 0,
            seq: 0,
            meta,
        }
    }
}

fn day(at: Stamp) -> String {
    let Ok(time) = OffsetDateTime::from_unix_timestamp(at.0 / 1000) else {
        return String::new();
    };
    let date = time.date();
    let month = date.month().to_string();
    let short = month.get(..3).unwrap_or(&month);
    format!("{} {short} {}", date.day(), date.year())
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

    use crate::canvas::ink::Color;
    use crate::canvas::ink::Ink;
    use crate::canvas::ink::Mark;
    use crate::canvas::ink::Width;
    use crate::canvas::viewport::Viewport;

    const BLANK: Point = Point { x: 200, y: 500 };
    const UNDO: Point = Point { x: 1421, y: 33 };
    const PEN: Point = Point { x: 33, y: 1033 };

    fn app() -> (App, Receiver<Cmd>, Receiver<Task>) {
        let (tx, rx) = channel();
        let (store, tasks) = channel();
        let mut app = App::new(tx, store, (1620, 2160), Vec::new());
        app.battery = Some(82);
        app.frame(vec![(app.area(), Class::Page)]);
        (app, rx, tasks)
    }

    fn stroke() -> Stroke {
        let mut ink = Ink::new(
            Mark::ink(Width::Medium, Color::Black),
            Viewport::default(),
        );
        ink.push(Point::new(500, 500), 100);
        ink.push(Point::new(700, 520), 100);
        ink.glyph().unwrap()
    }

    fn note() -> (App, Receiver<Cmd>, Receiver<Task>) {
        let (mut app, rx, tasks) = app();
        app.report(Report::Input(Event::Swipe(Side::Right)));
        app.frame(Vec::new());
        app.report(Report::Tap(BLANK));
        app.frame(Vec::new());
        while rx.try_recv().is_ok() {}
        (app, rx, tasks)
    }

    #[test]
    fn days_are_named_in_full() {
        assert_eq!(day(Stamp(1_797_724_800_000)), "20 Dec 2026");
    }

    #[test]
    fn a_blank_note_comes_from_the_picker() {
        let (mut app, _rx, _tasks) = app();
        assert_eq!(app.view, View::Library);
        app.report(Report::Input(Event::Swipe(Side::Right)));
        assert_eq!(app.view, View::Picker);
        app.frame(Vec::new());
        app.report(Report::Tap(BLANK));
        assert_eq!(app.view, View::Note);
        assert!(app.entry.doc.is_none());
    }

    #[test]
    fn an_untouched_note_is_never_created() {
        let (mut app, _rx, tasks) = note();
        app.report(Report::Input(Event::Swipe(Side::Left)));
        assert_eq!(app.view, View::Library);
        assert!(app.catalog.is_empty());
        assert!(tasks.try_recv().is_err());
    }

    #[test]
    fn a_note_reaches_the_store_and_the_library_with_its_first_edit() {
        let (mut app, _rx, tasks) = note();
        app.report(Report::Stroke(1, stroke()));
        app.save();
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Create { .. })
        ));
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Journal { seq: 1, .. })
        ));
        app.report(Report::Input(Event::Swipe(Side::Left)));
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Checkpoint { seq: 1, .. })
        ));
        assert_eq!(app.catalog.len(), 1);
        assert_eq!(app.cards()[0].title, app.entry.meta.title);
        assert!(app.cards()[0].preview.is_some());
    }

    #[test]
    fn leaving_journals_pending_edits_before_the_checkpoint() {
        let (mut app, _rx, tasks) = note();
        app.report(Report::Stroke(1, stroke()));
        app.report(Report::Input(Event::Swipe(Side::Left)));
        app.save();
        let sent: Vec<Task> = tasks.try_iter().collect();
        assert!(matches!(sent[0], Task::Create { .. }));
        assert!(matches!(sent[1], Task::Journal { seq: 1, .. }));
        assert!(matches!(sent[2], Task::Checkpoint { seq: 1, .. }));
        assert_eq!(sent.len(), 3);
        assert_eq!(app.catalog.len(), 1);
    }

    fn library() -> (App, Receiver<Task>) {
        let (mut app, _rx, tasks) = note();
        app.report(Report::Stroke(1, stroke()));
        app.report(Report::Input(Event::Swipe(Side::Left)));
        app.frame(Vec::new());
        while tasks.try_recv().is_ok() {}
        (app, tasks)
    }

    #[test]
    fn hiding_from_multiselect_can_be_undone() {
        let (mut app, tasks) = library();
        let thumb = Point::new(200, 300);
        app.report(Report::Input(Event::Press(thumb)));
        assert!(app.select.is_some());
        app.choose(select::Id::Toggle(select::Action::Hide));
        app.choose(select::Id::Done);
        assert!(app.cards().is_empty());
        let meta = tasks.try_recv();
        assert!(matches!(meta, Ok(Task::Meta { meta, .. }) if meta.hidden));
        app.choose(select::Id::Undo);
        assert_eq!(app.cards().len(), 1);
        assert!(app.select.is_some());
    }

    #[test]
    fn deleting_waits_until_undo_is_gone() {
        let (mut app, tasks) = library();
        app.report(Report::Input(Event::Press(Point::new(200, 300))));
        app.choose(select::Id::Toggle(select::Action::Delete));
        app.choose(select::Id::Done);
        app.frame(Vec::new());
        assert!(app.cards().is_empty());
        assert!(tasks.try_recv().is_err());
        app.report(Report::Input(Event::Swipe(Side::Right)));
        assert!(matches!(
            tasks.try_recv(),
            Ok(Task::Delete { .. })
        ));
    }

    #[test]
    fn a_locked_note_rests_the_pen_and_refuses_ink() {
        let (mut app, rx, _tasks) = note();
        app.entry.meta.locked = true;
        app.go(View::Note);
        let cmds: Vec<Cmd> = rx.try_iter().collect();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, Cmd::Nib(Nib::Rest)))
        );
        let wiped = app.report(Report::Stroke(7, stroke()));
        assert!(wiped.is_some_and(|(area, _)| !area.empty()));
        assert_eq!(app.note.len(), 0);
        assert!(matches!(rx.try_recv(), Ok(Cmd::Retire(7))));
    }

    #[test]
    fn tools_and_undo_work_in_a_note() {
        let (mut app, rx, _tasks) = note();
        let highlighter = Point::new(PEN.x, PEN.y + 62);
        let damage = app.report(Report::Tap(highlighter));
        app.frame(damage.into_iter().collect());
        let cmds: Vec<Cmd> = rx.try_iter().collect();
        let mark = Mark::highlight();
        assert!(matches!(cmds[0], Cmd::Nib(Nib::Mark(m)) if m == mark));
        app.report(Report::Stroke(1, stroke()));
        let undone = app.tap(UNDO);
        let inside =
            |(area, _): (Area, Class)| area.contains(Point::new(600, 510));
        assert!(undone.is_some_and(inside));
        assert_eq!(app.note.len(), 0);
    }

    #[test]
    fn an_exit_keeps_the_strokes_before_it_in_its_batch() {
        let (tx, _rx) = channel();
        let (store, tasks) = channel();
        drop(tasks);
        let app = App::new(tx, store, (1620, 2160), Vec::new());
        let (reports, inbox) = channel();
        reports
            .send(Report::Stroke(1, stroke()))
            .unwrap();
        reports
            .send(Report::Input(Event::Power))
            .unwrap();
        assert_eq!(app.run(inbox), 1);
    }

    #[test]
    fn five_fingers_or_power_exit() {
        assert!(exit(&Report::Input(Event::Fingers(5))));
        assert!(exit(&Report::Input(Event::Power)));
        assert!(exit(&Report::Quit));
        assert!(!exit(&Report::Input(Event::Fingers(2))));
    }
}
