//! # Ports Module
//!
//! The lines between the threads, and what travels on them: what the app
//! hears ([`Report`]), what reaches the screen ([`Input`], including the
//! app's [`Cmd`]s), tasks to the store thread, and pages to render to the
//! page worker. The app's lines out are its [`Ports`]. The product areas
//! act through them, so they never hold the channels themselves. Once a task
//! cannot reach the store, the app counts as broken and stops, rather than
//! writing into the void.

use anyhow::Context;
use anyhow::Error;
use derive_more::From;
use memmap2::Mmap;
use stepanova_core::applet::Value;
use stepanova_core::edit::Edit;
use stepanova_core::entry::Fact;
use stepanova_core::geom;
use stepanova_core::glyph::Doc;
use stepanova_core::glyph::Stroke;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::link::Link;
use stepanova_core::meta::Change;
use stepanova_core::meta::Meta;
use stepanova_core::meta::Root;
use stepanova_core::path::Path;
use stepanova_core::portal::Buffer;
use stepanova_core::portal::Origin;
use stepanova_core::profile::Profile;
use stepanova_core::session::Asked;
use stepanova_core::version::Line;
use stepanova_core::version::Mint;
use stepanova_core::wire::ERASES;
use stepanova_core::wire::Erased;
use stepanova_core::wire::Hello;
use stepanova_core::wire::JobState;
use stepanova_core::wire::NOT_PAIRED;
use stepanova_core::wire::PROTOCOL;
use stepanova_core::wire::Request;
use stepanova_core::wire::Response;
use stepanova_pdf::book::Book;
use stepanova_pdf::book::Bytes;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::Facing;
use stepanova_ui::geom::Point;
use stepanova_ui::ink::Nib;
use stepanova_ui::paint::Class;
use stepanova_ui::paint::Strip;
use stepanova_ui::scene::Picture;
use stepanova_ui::viewport::Viewport;

use stepanova_ui::book::edition::Edition;
use stepanova_ui::book::edition::Spec;
use stepanova_ui::book::tome::Tome;
use tiny_skia::Pixmap;

use std::cell::Cell;
use std::collections::HashMap;
use std::panic;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use crate::canvas::preview::jacket;
use crate::canvas::trail::Trace;
use crate::library::content::Sought;
use crate::os::deep::deep;
use crate::os::input::Event;
use crate::os::input::Sample;
use crate::os::log::say;
use crate::os::net::Remote;
use crate::os::sleep;
use crate::os::takeover;
use crate::os::wifi;
use crate::os::wifi::Air;
use crate::os::wifi::Errand;
use crate::os::wifi::Refusal;
use crate::os::zone;
use crate::overlay::editor::Rearrangement;
use crate::pair::Ask;
use crate::pair::Door;
use crate::pair::Paired;
use crate::reader::volume::Said;
use crate::reader::volume::Source;
use crate::reader::worker::Done;
use crate::reader::worker::Job;
use crate::store::backup::Bond;
use crate::store::docs;
use crate::store::docs::Footprint;
use crate::store::docs::Reply;
use crate::store::docs::Task;
use crate::store::docs::tell;
#[cfg(test)]
use crate::store::elsewhere::Fate;
use crate::store::history::Past;
use crate::store::libraries::Libraries;
use crate::store::libraries::Library;
use crate::store::libraries::Stood;
use crate::store::passcode::Passcode;
use crate::store::stops::Stops;
use crate::sync;
use crate::sync::Backup;
use crate::sync::Command;

pub(crate) use crate::store::docs::Loaded;
pub(crate) use crate::store::docs::Minting;
pub(crate) use crate::store::docs::Written;

/* CONSTANTS */

const PATIENCE: Duration = Duration::from_secs(10);
/// How long the preview of a document may take to draw: far longer than any
/// takes that was not made to take for ever.
const DRAWN: Duration = Duration::from_secs(60);
/// What a question asked aside says when its thread failed.
const FAILED: &str = "The device failed to ask.";

/* TYPE ALIASES */

/// How a document coming back from the server went: well; or why it did not
/// come, and whether it is tried again.
pub(crate) type Landed = Result<(), (String, bool)>;

/* ENUMERATIONS */

/// What the app hears from the other threads. Only news waits until nothing
/// touches the page; only what the person does wakes the tablet, or opens it.
#[derive(From)]
pub(crate) enum Report {
    /// What came of itself.
    #[from(News, Done, Arc<Edition>)]
    News(News),
    /// Something from the touchscreen or the buttons.
    #[from]
    Input(Event),
    /// What the pen did.
    #[from]
    Pen(Pen),
    /// The screen has stopped.
    Quit,
}

/// What the pen did, as the screen has it.
pub(crate) enum Pen {
    /// A finished stroke, numbered by the screen.
    Stroke(u32, Stroke),
    /// The shape a stroke was meant as, the pen having rested at its end,
    /// numbered by the screen, and the stroke as it was drawn, still wet.
    Snap {
        shape: Stroke,
        wet: Stroke,
        seq: u32,
    },
    /// The pen came down on the page as this showed it: what it writes,
    /// erases or puts there until it lifts is told next.
    Down(Leaf),
    /// The eraser touched the panel here, as this showed the page there.
    Erase(Point, Viewport),
    /// The eraser left the page.
    Erased,
    /// The pen, down to put something on the page, is here, a place on it
    /// too.
    Place(geom::Point),
    /// It lifted, where it last was.
    Placed,
    /// The pen tapped chrome here.
    Tap(Point),
}

/// What comes of itself: from the store, the sync thread, the page worker,
/// and those that ask aside.
#[derive(From)]
pub(crate) enum News {
    /// The page worker rendered a page.
    #[from]
    Rendered(Done),
    /// An EPUB was set.
    #[from]
    Set(Arc<Edition>),
    /// The server restored a document, or changed its entry, which was this
    /// then, without what the app changed since.
    Filed(DocID, Box<Meta>),
    /// A document deleted elsewhere is gone from the tablet too.
    Gone(DocID),
    /// How many bytes of a document that is coming back are here, and of how
    /// many.
    Coming(DocID, (u64, u64)),
    /// A document came back from the server, or it did not.
    Landed(DocID, Landed),
    /// The agent is done with a question: where its job ended.
    Answered(Asked, JobState),
    /// Whether a question waits for the version it was sent from to reach
    /// the server.
    Backing(Asked, bool),
    /// How many seconds ago the server took a question, and the step it is on.
    Doing(Asked, (u64, String)),
    /// Whether the server can be reached, and if not, why.
    Link(Reach),
    /// A pass over the server ended well: everything asked of it is done.
    /// With the fingerprint of the certificate it is trusted by, over TLS,
    /// and what it said of itself.
    Synced(Option<Hash>, Box<Hello>),
    /// The device has done what it can to sync for now, but something waits:
    /// for an open note to be closed, or for what was changed meanwhile.
    Rested,
    /// A pass over the server left something behind, to be tried again:
    /// the first document it could not back up, if that is what it was, and
    /// why.
    Stuck(Option<DocID>, String),
    /// Where a document's book says what was looked for in it, in order.
    Found(DocID, String, Vec<Said>),
    /// What the server answered a query, or why it answered nothing.
    Queried(Query, Result<Response, String>),
    /// What pairing came to, as it was asked for, or why to nothing.
    Paired(Door, DeviceID, Result<Paired, String>),
    /// The time zone the tablet is in, by name, if it could be told.
    Zoned(Option<String>),
    /// The Wi-Fi networks in reach, if they could be looked for, and, if
    /// one was to be joined, the number of that join and what came of it.
    Wifi(Option<Air>, Option<(u32, Result<(), Refusal>)>),
    /// A version was made of how the tablet is set.
    Versioned,
    /// The store has read every version there is, and can tell what each
    /// document takes.
    Read,
    /// The screen shows the first page.
    Shown,
    /// Older versions of how the tablet was set, from the one with a name
    /// on, as the server holds them, or why there are none.
    Older(Hash, Result<Vec<Past>, String>),
    /// A document cannot be saved, and why; or can again (none).
    Saving(DocID, Option<String>),
}

/// A question for the server that the person waits on: asked apart from
/// backing up, on a thread of its own, at once, and never again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Query {
    /// Search the content of documents.
    Search(Sought),
    /// What answers questions, and what it has cost.
    Agent,
    /// What it holds beside the library.
    Holdings,
    /// To have a document deleted back, as it was.
    Restore(Erased),
}

/// Whether the server can be reached, and if not, why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// It answers, but not as one this build can talk to: why.
    Unheard(String),
    /// It answers, but takes nothing from this device: why, as it said.
    Refused(String),
    /// The network the tablet is on wants a sign-in before it lets anything
    /// through.
    Gated,
    /// It does not answer.
    Down,
    /// It said hello as one this build can talk to, and has not refused
    /// the device since.
    Up,
}

/// What reaches the screen: a pen sample or a command from the app.
#[derive(From)]
pub(crate) enum Input {
    Pen(Sample),
    Cmd(Cmd),
}

/// What the app asks of the screen.
pub(crate) enum Cmd {
    /// Strips to present, and where the pen taps once they show, in paint
    /// order, round and on the page it then finds: on `pads`, controls of
    /// the page itself, its eraser erases.
    Frame {
        strips: Vec<Strip>,
        holes: Vec<Area>,
        pads: Vec<Area>,
        leaf: Leaf,
    },
    /// What the pen does from its next contact on.
    Nib(Nib),
    /// The app holds stroke `seq`: every later strip includes it.
    Retire(u32),
    /// How the screen is turned on the panel from now on: the whole of it is
    /// drawn next.
    Turn(Facing),
    /// An outline drawn over the panel while fingers move, of where what
    /// they move will land.
    Outline(Outline),
    /// Refreshes the whole panel with a flash, clearing ghosts.
    Clean,
    /// Tells the app that it came this far ([`News::Shown`]).
    Tell,
    /// Ends the loop.
    Quit,
}

/// What is outlined on the panel, which how it is drawn tells apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cue {
    /// What will fill the screen: its corners alone, as in a viewfinder.
    Closer,
    /// What will be there: a dashed line round it.
    Sheet,
    /// A page that will fill the screen exactly: a whole, bold line.
    Whole,
}

/// What becomes of the outline over the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outline {
    /// It is drawn round each of these, in place of the one before.
    Round(Vec<Area>, Cue),
    /// It goes, and what it covers shows again.
    Clear,
    /// It goes with the whole frame that follows.
    Drop,
}

/// What an area asks of the app after a tap on it.
pub(crate) enum Outcome {
    /// Go to this location, filing this entry for its document first if it
    /// is new.
    Open(Location, Option<Box<Meta>>),
    /// Go to this document, which an answer calls so: the tablet may not
    /// have heard of it yet.
    Cited(DocID, String),
    /// Go back to where a portal's content came from: the version taken,
    /// at the region taken, even if its document is gone.
    Back(Box<Origin>),
    /// Go back to where a link was followed from, as it was seen.
    Return(Box<Trace>),
    /// Repaint this, if anything.
    Drawn(Option<(Area, Class)>),
    /// Have things be as these say, which are not of the open note.
    Change(Vec<Value>),
    /// Keep this change to the presets, then repaint.
    Arrange(Rearrangement),
    /// Go to this space of the library.
    Enter(u16),
    /// Keep how the library is divided now, then repaint this, if anything.
    Shelve(Option<(Area, Class)>),
}

/// Where words on view lead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Goal {
    /// To a place in the book they are in.
    Place(u32),
    /// To a document.
    Doc(DocID),
}

/* API STRUCTURES */

/// Where the reader can be: what of which document to bring into view, and
/// the version of it on view, if not the working copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Location {
    pub(crate) version: Option<Hash>,
    pub(crate) path: Path,
}

/// A link held in another document, or in this one, to the document on
/// view: the document holding it, that document's title and kind, and the
/// link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Arrival {
    pub(crate) title: String,
    pub(crate) link: Link,
    pub(crate) from: DocID,
    pub(crate) root: Root,
}

/// A document opened lately: how it looks, small, if it was drawn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Visit {
    pub(crate) mini: Option<Picture>,
    pub(crate) doc: DocID,
}

/// The page a frame shows: its number, another each time a document is
/// shown, and where it is seen from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Leaf {
    pub(crate) view: Viewport,
    pub(crate) number: u32,
}

/// The app's channels to the screen and the store.
pub(crate) struct Ports {
    reports: Option<(Sender<Report>, DeviceID)>,
    libraries: Option<Arc<Libraries>>,
    backup: Option<Backup>,
    mark: Option<(Stops, Sender<Option<DocID>>)>,
    screen: Sender<Input>,
    broken: Cell<bool>,
    store: Sender<Task>,
    jobs: Sender<Job>,
}

/* IMPLEMENTATIONS */

impl Query {
    /// The oldest protocol that has it.
    fn needs(&self) -> u16 {
        match self {
            Query::Holdings => ERASES,
            _ => PROTOCOL.0,
        }
    }

    /// The answer to the query of the server at `remote`.
    pub(crate) fn put(&self, remote: &Remote) -> Result<Response, Error> {
        match self {
            Query::Search(sought) => sync::find(remote, sought),
            Query::Agent => remote.ask(Request::Agent),
            Query::Holdings => remote.ask(Request::Holdings),
            Query::Restore(gone) => remote.ask(Request::Move {
                line: Line::Content(gone.doc),
                to: Some(gone.head),
                from: None,
            }),
        }
    }
}

impl From<&Origin> for Location {
    /// Where `origin` leads: where its path does, in the version it names.
    fn from(origin: &Origin) -> Self {
        Self {
            version: Some(origin.version.head),
            path: origin.path.clone(),
        }
    }
}

impl From<Path> for Location {
    /// Where `path` leads, in the working copy.
    fn from(path: Path) -> Self {
        Self {
            version: None,
            path,
        }
    }
}

impl From<DocID> for Location {
    fn from(doc: DocID) -> Self {
        Path::from(doc).into()
    }
}

impl Ports {
    /// Lines to `screen`, `store`, and the page worker's `jobs`.
    pub(crate) fn new(
        screen: Sender<Input>,
        store: Sender<Task>,
        jobs: Sender<Job>,
    ) -> Self {
        Self {
            broken: Cell::new(false),
            libraries: None,
            reports: None,
            backup: None,
            mark: None,
            screen,
            store,
            jobs,
        }
    }

    /// Asks the page worker to render `job`.
    pub(crate) fn render(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Has `tome` set for `spec`, on a thread of its own. The app hears of
    /// it once it is ([`News::Set`]), unless something else is wanted of
    /// the book by then. Its preview is drawn there too, to be there when
    /// the book is left.
    pub(crate) fn set(&self, tome: &Arc<Tome>, spec: Spec) {
        let tome = Arc::clone(tome);
        self.aside(move |tell, _| {
            if let Some(edition) = tome.set(spec) {
                tell(Arc::new(edition).into());
            }
            jacket(&tome);
        });
    }

    /// Tells the screen `cmd`.
    pub(crate) fn show(&self, cmd: Cmd) {
        let _ = self.screen.send(cmd.into());
    }

    /// Journals `edit` as record `seq` of `doc`.
    pub(crate) fn journal(&self, doc: DocID, seq: u64, edit: Edit) {
        self.keep(Task::Journal { edit, doc, seq });
    }

    /// Writes a new note `doc` holding `content`, filed as `meta`.
    pub(crate) fn create(&self, doc: DocID, meta: Meta, content: &Doc) {
        let written = Written::of(content, 0);
        self.keep(Task::Create { written, meta, doc });
    }

    /// Checkpoints `doc` as `content` stands at journal record `seq`.
    pub(crate) fn checkpoint(&self, doc: DocID, content: &Doc, seq: u64) {
        let written = Written::of(content, seq);
        self.keep(Task::Checkpoint { written, doc });
        self.back(Command::Sync);
    }

    /// Writes down that things are to be as `values` say, for the store to
    /// have them so even if the tablet stops before all of them are; or,
    /// with none, that they are.
    pub(crate) fn promise(&self, values: Vec<Value>) {
        self.keep(Task::Promise(values));
    }

    /// Has the store list what a routine asked of `doc` under `ticket` no
    /// more, once its answer is saved there.
    pub(crate) fn taken(&self, doc: DocID, ticket: Hash) {
        self.keep(Task::Taken(doc, ticket));
    }

    /// The catalog entry of `doc` with all that was changed of it so far, if
    /// it has one.
    pub(crate) fn entry(&self, doc: DocID) -> Option<Meta> {
        self.ask(|reply| {
            Task::Sync(Box::new(move |store| {
                let _ = reply.send(store.entry(doc));
                Ok(())
            }))
        })
    }

    /// Changes the catalog entry of `doc` as `changes` say.
    pub(crate) fn change(&self, doc: DocID, changes: Vec<Change>) {
        let shared = changes.iter().any(|change| {
            !matches!(
                change,
                Change::Opened(_)
                    | Change::Count(_)
                    | Change::Links(_)
                    | Change::News(_)
                    | Change::Fact(Fact::Last(_))
            )
        });
        self.keep(Task::Entry { doc, changes });
        if shared {
            self.back(Command::Sync);
        }
    }

    /// Backs up what changed, and takes in what changed on the server, now.
    pub(crate) fn sync(&self) {
        self.back(Command::Sync);
    }

    /// Takes back what the store lists to take back.
    pub(crate) fn retract(&self) {
        self.back(Command::Look);
    }

    /// How much the server has yet to take, if the store could tell: the
    /// documents it lacks something of, those deleted, and how the tablet is
    /// set.
    pub(crate) fn waiting(&self) -> Option<usize> {
        self.ask(tell(|store| Ok(store.owed().len())))
    }

    /// Whether the library is of no server, so that all of it has to be
    /// here.
    pub(crate) fn alone(&self) -> bool {
        self.backup
            .as_ref()
            .is_some_and(Backup::stopped)
    }

    /// Those of `docs`, or of all documents, that may be unloaded, if the
    /// store could tell, and the bytes each would free: it can tell those
    /// once it has read all there is, as [`News::Read`] says.
    pub(crate) fn spare(
        &self,
        docs: Option<Vec<DocID>>,
    ) -> Option<HashMap<DocID, Option<u64>>> {
        if self.alone() {
            return Some(HashMap::new());
        }
        self.ask(|reply| Task::Spare { reply, docs })
            .map(HashMap::from_iter)
    }

    /// Has the content of `docs` go once the server is seen to hold all of
    /// it, each keeping what comes with it as its preview. Returns which do:
    /// of the others it may have yet to take some.
    pub(crate) fn unload(
        &self,
        docs: Vec<(DocID, Option<Vec<u8>>)>,
    ) -> Vec<DocID> {
        let gone = self
            .ask(|reply| Task::Unload { reply, docs })
            .unwrap_or_default();
        if !gone.is_empty() {
            self.back(Command::Look);
        }
        gone
    }

    /// Has `doc`, whose content is on the server alone, come back once that
    /// is in reach, if `wanted`, or stay there.
    pub(crate) fn want(&self, doc: DocID, wanted: bool) {
        self.keep(Task::Want { doc, wanted });
        self.back(Command::Look);
    }

    /// Has the server let go of `gone` for good, once that is in reach.
    pub(crate) fn erase(&self, gone: Vec<Erased>) {
        if !gone.is_empty() {
            self.keep(Task::Tell(Box::new(move |store| {
                store.purge(gone)
            })));
            self.back(Command::Look);
        }
    }

    /// What the server has yet to hear goes for good.
    pub(crate) fn erasing(&self) -> Vec<Erased> {
        self.ask(tell(|store| store.erasing()))
            .unwrap_or_default()
    }

    /// The preview kept of `doc`, whose content is on the server alone.
    pub(crate) fn cover(&self, doc: DocID) -> Option<Picture> {
        let png = self.ask(tell(move |store| store.cover(doc)))?;
        Pixmap::decode_png(&png)
            .ok()
            .map(Picture::new)
    }

    /// Deletes `doc` for good.
    pub(crate) fn delete(&self, doc: DocID) {
        self.keep(Task::Delete { doc });
        self.back(Command::Sync);
    }

    /// Keeps `profile` as the device's.
    pub(crate) fn profile(&self, profile: Profile) {
        self.keep(Task::Profile(profile));
    }

    /// Makes a version of how the tablet is set, if it changed since the
    /// latest, and backs it up with all else, now.
    pub(crate) fn snapshot(&self) {
        self.keep(Task::Snapshot);
        self.back(Command::Sync);
    }

    /// The versions of how the tablet was set that it holds, latest first.
    pub(crate) fn past(&self) -> Vec<Past> {
        self.ask(tell(|store| store.past()))
            .unwrap_or_default()
    }

    /// Asks the server for the versions of how the tablet was set from
    /// version `from` on, off the app's thread, which hears them, or why
    /// there are none ([`News::Older`]).
    pub(crate) fn older(&self, from: Hash) {
        let remote = self.remote();
        self.aside(move |tell, device| {
            let ask = |remote: &Remote| sync::older(remote, device, from);
            let to = (device, PROTOCOL.0);
            let told = tried(|| sync::aside(&remote?, to, ask));
            tell(News::Older(from, told));
        });
    }

    /// Keeps `buffer` as the selection buffer.
    pub(crate) fn buffer(&self, buffer: Buffer) {
        self.keep(Task::Buffer(buffer));
    }

    /// The same ports, backing up as if a sync thread ran and heard on
    /// `commands`.
    #[cfg(test)]
    pub(crate) fn syncing(self, commands: Sender<Command>) -> Self {
        let backup = Backup::sending(commands, self.store.clone());
        Self {
            backup: Some(backup),
            ..self
        }
    }

    /// The same ports, telling the app through `reports` what happens off
    /// its thread, for the device `device`, and able to back it up.
    pub(crate) fn reporting(
        self,
        reports: Sender<Report>,
        device: DeviceID,
    ) -> Self {
        let store = self.store.clone();
        let backup = Backup::new(store, reports.clone(), device);
        Self {
            reports: Some((reports, device)),
            backup: Some(backup),
            ..self
        }
    }

    /// The same ports, in one of `libraries`.
    pub(crate) fn within(self, libraries: Arc<Libraries>) -> Self {
        Self {
            libraries: Some(libraries),
            ..self
        }
    }

    /// The device they are of, once it is told.
    pub(crate) fn device(&self) -> Option<DeviceID> {
        self.reports
            .as_ref()
            .map(|(_, device)| *device)
    }

    /// Asks the server the device is paired with `query`, off the app's
    /// thread, apart from backing up. The app hears the answer, or why there
    /// is none ([`News::Queried`]).
    pub(crate) fn query(&self, query: Query) {
        let remote = self.remote();
        self.aside(move |tell, device| {
            let to = (device, query.needs());
            let ask = |remote: &Remote| query.put(remote);
            let answer = tried(|| sync::aside(&remote?, to, ask));
            tell(News::Queried(query, answer));
        });
    }

    /// Pairs as `ask` says, `library` being the one it is asked for in, or
    /// the one Stepanova is inside, off the app's thread, which hears what came
    /// of it ([`News::Paired`]).
    pub(crate) fn join(&self, ask: Ask, library: Option<DeviceID>) {
        let Some(libraries) = self.libraries.clone() else {
            return;
        };
        self.aside(move |tell, inside| {
            let library = library.unwrap_or(inside);
            let paired = tried(|| ask.put(&libraries, library));
            tell(News::Paired(ask.door, library, paired));
        });
    }

    /// Looks for `words` in the book of `doc`, opened from `source`, off the
    /// app's thread, which hears where they are said ([`News::Found`]).
    pub(crate) fn find(&self, doc: DocID, source: Source, words: String) {
        self.aside(move |tell, _| {
            let book = || {
                Ok(source
                    .open()
                    .map(|book| book.says(&words)))
            };
            let places = tried(book)
                .ok()
                .flatten()
                .unwrap_or_default();
            tell(News::Found(doc, words, places));
        });
    }

    /// Puts the tablet to sleep for as long as `asleep` holds, once what is
    /// being backed up is: the app hears once it wakes ([`Event::Wake`]).
    pub(crate) fn sleep(&self, asleep: Arc<AtomicBool>) {
        let busy = self
            .backup
            .as_ref()
            .map(Backup::busy)
            .unwrap_or_default();
        if let Some((reports, _)) = self.reports.clone() {
            sleep::begin(asleep, busy, reports);
        }
    }

    /// Runs `errand` with the network service, and looks for the networks in
    /// reach, off the app's thread, which hears first what came of it and
    /// which network the tablet is on, and seconds later what is in reach
    /// ([`News::Wifi`]).
    pub(crate) fn wifi(&self, errand: Errand) {
        self.aside(move |tell, _| {
            let told = |e: &Error| say!("wifi: {e:#}");
            let joined = match errand {
                Errand::Join(bid) => Some((bid.number, wifi::join(&bid))),
                Errand::Forget(name) => {
                    let _ = wifi::forget(&name).inspect_err(told);
                    None
                },
                Errand::Look => None,
            };
            let glance = wifi::glance()
                .inspect_err(told)
                .ok();
            tell(News::Wifi(glance, joined));
            let air = wifi::look().inspect_err(told).ok();
            tell(News::Wifi(air, None));
        });
    }

    /// Has the network service forget `name` as the app ends, which waits
    /// for it.
    pub(crate) fn forget(&self, name: &str) {
        let _ = wifi::forget(name).inspect_err(|e| say!("wifi: {e:#}"));
    }

    /// Finds out which time zone the tablet is in, off the app's thread,
    /// which hears it ([`News::Zoned`]).
    pub(crate) fn locate(&self) {
        self.aside(|tell, _| {
            let zone = zone::locate()
                .inspect_err(|e| say!("zone: {e:#}"))
                .ok();
            tell(News::Zoned(zone));
        });
    }

    /// Backs up to the server `bond` names, if the device is paired with it,
    /// through a sync thread in place of any before.
    pub(crate) fn connect(&mut self, bond: &Bond) {
        if let Some(backup) = &mut self.backup {
            backup.start(bond);
        }
    }

    /// The libraries the tablet holds.
    pub(crate) fn libraries(&self) -> Vec<Library> {
        self.libraries
            .as_ref()
            .zip(self.device())
            .map(|(libraries, inside)| libraries.list(inside))
            .unwrap_or_default()
    }

    /// Removes `library`, which Stepanova is not inside, from the tablet.
    pub(crate) fn remove(&self, library: DeviceID) {
        self.manage(|libraries, _| libraries.remove(library));
        self.sweep();
    }

    /// Has the files of the libraries removed be deleted, off the app's
    /// thread.
    pub(crate) fn sweep(&self) {
        let Some(libraries) = self.libraries.clone() else {
            return;
        };
        thread::spawn(move || {
            if let Err(e) = libraries.swept() {
                say!("libraries: {e:#}");
            }
        });
    }

    /// Records that the library they are of is the one Stepanova is inside.
    pub(crate) fn arrive(&self) {
        self.manage(Libraries::arrive);
    }

    /// Has `library`, which Stepanova is not inside, be set as `work` makes of
    /// how it is set.
    pub(crate) fn dress(
        &self,
        library: DeviceID,
        work: impl FnOnce(&mut Profile),
    ) {
        self.manage(|libraries, _| libraries.change(library, work));
    }

    /// Has `library`, which Stepanova is not inside, be backed up to the
    /// server `bond` names.
    pub(crate) fn bind(&self, library: DeviceID, bond: &Bond) {
        self.manage(|libraries, _| libraries.bind(library, bond));
    }

    /// Records how `library` stands, or the one they are of.
    pub(crate) fn stand(&self, library: Option<DeviceID>, stood: &Stood) {
        self.manage(|libraries, inside| {
            libraries.stand(library.unwrap_or(inside), stood)
        });
    }

    /// Records how the library they are of stands, and how much its server
    /// has yet to take, as Stepanova leaves it, and stops backing it up.
    pub(crate) fn part(&mut self, stood: &Stood) {
        let waits = self.waiting().unwrap_or_default();
        self.manage(|libraries, inside| libraries.part(inside, waits, stood));
        if let Some(backup) = &mut self.backup {
            backup.stop();
        }
    }

    /// Has the tablet ask for `code` from now on, or for none: whether that
    /// could be kept.
    pub(crate) fn guard(&self, code: Option<Passcode>) -> bool {
        self.manage(|libraries, _| {
            libraries
                .guard(code)
                .context("The passcode is not kept")
        })
    }

    /// Backs up to the server `bond` names from now on, as
    /// [`Ports::connect`] does, the store keeping that it does.
    pub(crate) fn pair(&mut self, bond: &Bond) {
        self.keep(Task::Pair(bond.clone()));
        self.connect(bond);
    }

    /// Stops backing up, the store forgetting the token the server gave.
    pub(crate) fn unpair(&mut self) {
        self.keep(Task::Unpair);
        if let Some(backup) = &mut self.backup {
            backup.stop();
        }
    }

    /// Sends the store `task`, counting the app as broken if it is gone.
    fn keep(&self, task: Task) {
        if self.store.send(task).is_err() {
            self.lost();
        }
    }

    /// Opens `doc` as of every task asked for before: until it is shut, it
    /// does not change by itself.
    pub(crate) fn load(&self, doc: DocID) -> Option<Loaded> {
        self.read(doc, true)
    }

    /// Loads `doc` only to look at it, as [`Ports::load`] does: it is open
    /// after as it was before.
    pub(crate) fn look(&self, doc: DocID) -> Option<Loaded> {
        self.read(doc, false)
    }

    fn read(&self, doc: DocID, opens: bool) -> Option<Loaded> {
        let loaded = self.ask(|reply| Task::Load { reply, opens, doc });
        if loaded.is_none() {
            self.back(Command::Look);
        }
        loaded
    }

    /// Hands the store `task`.
    #[cfg(test)]
    pub(crate) fn hand(&self, task: Task) {
        self.keep(task);
    }

    /// What comes of `doc` if it is taken as deleted elsewhere, which it
    /// then is.
    #[cfg(test)]
    pub(crate) fn fate(&self, doc: DocID) -> Option<Fate> {
        self.ask(|reply| {
            Task::Tell(Box::new(move |store| reply.send(store.cede(doc))))
        })
    }

    /// Tells the store `doc` is closed: from then on it may change, as it
    /// did elsewhere.
    pub(crate) fn shut(&self, doc: DocID) {
        self.keep(Task::Shut(doc));
    }

    /// What the store takes of its disk, if it can tell.
    pub(crate) fn footprint(&self) -> Option<Footprint> {
        self.ask(Task::Footprint)
    }

    /// Stores `bytes` as a file, kept until the next hold; its hash, or
    /// nothing if it could not be written.
    pub(crate) fn put(&self, bytes: Vec<u8>) -> Option<Hash> {
        self.ask(|reply| Task::Put { reply, bytes })
    }

    /// The stored file `media`, such as a PDF.
    pub(crate) fn media(&self, media: Hash) -> Option<Mmap> {
        self.ask(tell(move |store| store.media(media)))
    }

    /// Checkpoints `doc` as `content` stands at journal record `seq`, and
    /// backs it up, as [`Ports::checkpoint`] does; the checkpoint, or
    /// nothing if it could not be written.
    pub(crate) fn stamp(
        &self,
        doc: DocID,
        content: &Doc,
        seq: u64,
    ) -> Option<Hash> {
        let written = Written::of(content, seq);
        let head = self.ask(|reply| Task::Stamp {
            written,
            reply,
            doc,
        })?;
        self.back(Command::Sync);
        Some(head)
    }

    /// Mints `doc` as `minting` has it; its versions after, or nothing if
    /// the version could not be written.
    pub(crate) fn mint(
        &self,
        doc: DocID,
        minting: Minting,
    ) -> Option<Vec<Mint>> {
        let mints = self.ask(|reply| Task::Mint {
            minting,
            reply,
            doc,
        })?;
        self.back(Command::Sync);
        Some(mints)
    }

    /// Writes a new document `doc` holding `content`, filed as `meta`;
    /// nothing if it could not be written.
    pub(crate) fn fork(
        &self,
        doc: DocID,
        meta: Meta,
        content: &Doc,
    ) -> Option<()> {
        self.ask(|reply| Task::Fork {
            written: Written::of(content, 0),
            reply,
            meta,
            doc,
        })?;
        self.back(Command::Sync);
        Some(())
    }

    /// The document checkpoint `head` names.
    pub(crate) fn version(&self, head: Hash) -> Option<Doc> {
        self.ask(tell(move |store| store.version(head)))
    }

    /// The stored PDF `media`, opened, unless it is missing or unreadable.
    pub(crate) fn book(&self, media: Hash) -> Option<Book> {
        let bytes = Bytes::new(self.media(media)?);
        Book::open(bytes, media)
    }

    /// The stored EPUB `media`, opened, unless it is missing or unreadable.
    pub(crate) fn tome(&self, media: Hash) -> Option<Arc<Tome>> {
        let bytes = Bytes::new(self.media(media)?);
        Tome::open(bytes, media)
    }

    /// Waits until the store has made everything durable, or gives up after
    /// a while.
    pub(crate) fn flush(&self) {
        let (done, wait) = channel();
        if self
            .store
            .send(Task::Flush(done))
            .is_ok()
        {
            let _ = wait.recv_timeout(PATIENCE);
        }
    }

    /// Marks the preview of `doc` as begun, until it is
    /// [`Ports::covered`]. Whether it may be drawn: not once that stopped
    /// the app twice. The app writes the mark itself, before it draws.
    pub(crate) fn covering(&self, doc: DocID) -> bool {
        self.mark
            .as_ref()
            .is_none_or(|(mark, watch)| {
                mark.begun(doc) && watch.send(Some(doc)).is_ok()
            })
    }

    /// Takes the mark of `doc`, whose preview is drawn, down.
    pub(crate) fn covered(&self, doc: DocID) {
        if let Some((mark, watch)) = &self.mark {
            mark.ended(doc);
            let _ = watch.send(None);
        }
    }

    /// The ports, marking the previews being drawn in `mark`. One that has
    /// no end would hold the app for ever: it ends the process instead, as
    /// if it had twice, and is not drawn again.
    pub(crate) fn marking(mut self, mark: Stops) -> Self {
        let (watch, marks) = channel();
        let begun = mark.clone();
        thread::spawn(move || {
            if let Some(doc) = stuck(&marks, DRAWN) {
                begun.begun(doc);
                takeover::end("a preview has no end");
            }
        });
        self.mark = Some((mark, watch));
        self
    }

    /// Whether the store can no longer be reached.
    pub(crate) fn broken(&self) -> bool {
        self.broken.get()
    }
}

/* Utilities for Ports */

impl Ports {
    /// Does `work` off the app's thread, which hears each news it tells, as
    /// the device given. It may read books.
    fn aside(
        &self,
        work: impl FnOnce(&dyn Fn(News), DeviceID) + Send + 'static,
    ) {
        let Some((reports, device)) = self.reports.clone() else {
            return;
        };
        let tell = move |news: News| drop(reports.send(news.into()));
        if let Err(e) = deep(move || work(&tell, device)) {
            say!("nothing is asked aside: {e}");
        }
    }

    /// The server the device is paired with, or why there is none.
    fn remote(&self) -> Result<Remote, String> {
        self.backup
            .as_ref()
            .and_then(Backup::remote)
            .ok_or_else(|| NOT_PAIRED.to_owned())
    }

    /// Has `work` done with the libraries, given the one Stepanova is
    /// inside: whether it was.
    fn manage(
        &self,
        work: impl FnOnce(&Libraries, DeviceID) -> Result<(), Error>,
    ) -> bool {
        let Some((libraries, inside)) = self
            .libraries
            .as_ref()
            .zip(self.device())
        else {
            return false;
        };
        work(libraries, inside)
            .inspect_err(|e| say!("libraries: {e:#}"))
            .is_ok()
    }

    /// Asks the sync thread, if there is one, for `command`, once the store
    /// has done what it was asked before.
    fn back(&self, command: Command) {
        if let Some(backup) = &self.backup {
            backup.send(command);
        }
    }

    /// Asks the store for `task`, and waits a while for its answer: none if
    /// it has none, or the store is gone, which breaks the app.
    fn ask<T>(&self, task: impl FnOnce(Reply<T>) -> Task) -> Option<T> {
        docs::ask(&self.store, task).unwrap_or_else(|_| {
            self.lost();
            None
        })
    }

    /// Counts the app as broken once the store is gone.
    fn lost(&self) {
        if !self.broken.replace(true) {
            say!("the store stopped; quitting");
        }
    }
}

/// What `asked` comes to, or that the device failed to ask, should it panic.
fn tried<T>(asked: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    panic::catch_unwind(AssertUnwindSafe(asked))
        .unwrap_or_else(|_| Err(FAILED.to_owned()))
}

/// What `marks` says was begun, and was not ended in `time`; none if there is
/// nothing more to begin.
fn stuck(marks: &Receiver<Option<DocID>>, time: Duration) -> Option<DocID> {
    marks.iter().find_map(|begun| {
        let ended = marks.recv_timeout(time);
        begun.filter(|_| ended == Err(RecvTimeoutError::Timeout))
    })
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn only_a_preview_that_does_not_end_is_stuck() {
        let (watch, marks) = channel();
        let doc = Some(DocID::new([1; 16]));
        [doc, None, doc, None]
            .into_iter()
            .for_each(|begun| watch.send(begun).unwrap());
        let ends = thread::spawn(move || stuck(&marks, Duration::MAX));
        drop(watch);
        assert_eq!(ends.join().unwrap(), None);
        let (watch, marks) = channel();
        watch.send(doc).unwrap();
        assert_eq!(stuck(&marks, Duration::ZERO), doc);
    }

    #[test]
    fn whoever_asked_is_told_though_the_asking_fails() {
        let told = tried(|| -> Result<(), String> { panic!("as it asked") });
        assert_eq!(told, Err(FAILED.to_owned()));
    }
}
