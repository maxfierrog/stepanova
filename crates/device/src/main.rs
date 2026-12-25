//! # Device Client
//!
//! Entry point of the Stepanova client for the reMarkable Paper Pro. It takes
//! over the panel, runs the screen loop on the main thread (where the vendor
//! engine lives), the app on its own thread, and one reader thread per input
//! device. The pen's samples go straight to the screen, so ink never waits for
//! the app, and the store writes on its own thread, so the app never waits
//! for the disk.

#![deny(unsafe_code)]

mod app;
mod import;
mod ports;
mod screen;
mod canvas {
    pub(crate) mod buffer;
    pub(crate) mod desk;
    pub(crate) mod finding;
    pub(crate) mod focus;
    pub(crate) mod layout;
    pub(crate) mod note;
    pub(crate) mod pages;
    pub(crate) mod panels;
    pub(crate) mod paper;
    mod passage;
    mod pick;
    mod place;
    pub(crate) mod preview;
    mod quote;
    pub(crate) mod reading;
    mod rub;
    pub(crate) mod selection;
    pub(crate) mod session;
    pub(crate) mod sheet;
    mod tabs;
    pub(crate) mod trail;
}
mod library {
    pub(crate) mod about;
    pub(crate) mod arrange;
    pub(crate) mod catalog;
    pub(crate) mod content;
    pub(crate) mod foot;
    pub(crate) mod grid;
    pub(crate) mod here;
    pub(crate) mod naming;
    pub(crate) mod pages;
    pub(crate) mod picker;
    pub(crate) mod plots;
    pub(crate) mod query;
    pub(crate) mod search;
    pub(crate) mod select;
    pub(crate) mod shelf;
    pub(crate) mod space;
    pub(crate) mod tags;
    pub(crate) mod tree;
}
#[allow(unsafe_code)]
mod os {
    pub(crate) mod back;
    pub(crate) mod battery;
    pub(crate) mod clock;
    pub(crate) mod deep;
    pub(crate) mod device;
    pub(crate) mod display;
    pub(crate) mod input;
    pub(crate) mod light;
    pub(crate) mod log;
    pub(crate) mod map;
    pub(crate) mod net;
    pub(crate) mod network;
    pub(crate) mod power;
    pub(crate) mod random;
    pub(crate) mod rotation;
    pub(crate) mod sleep;
    pub(crate) mod sysfs;
    pub(crate) mod takeover;
    mod vendor;
    pub(crate) mod wifi;
    pub(crate) mod zone;
}
mod overlay {
    pub(crate) mod destinations;
    pub(crate) mod editor;
    pub(crate) mod finder;
    pub(crate) mod outline;
    pub(crate) mod versions;
    pub(crate) mod quick;
    pub(crate) mod asleep;
    pub(crate) mod awaited;
    pub(crate) mod lock;
    pub(crate) mod typography;
}
mod reader {
    mod breaks;
    mod compose;
    pub(crate) mod edition;
    pub(crate) mod setting;
    pub(crate) mod tome;
    pub(crate) mod volume;
    pub(crate) mod worker;
}
mod settings {
    pub(crate) mod agent;
    pub(crate) mod history;
    pub(crate) mod jobs;
    pub(crate) mod libraries;
    pub(crate) mod pairing;
    pub(crate) mod panes;
    pub(crate) mod server;
    pub(crate) mod sidebar;
    pub(crate) mod wifi;
}
mod pair;
mod sync;
mod store {
    pub(crate) mod asks;
    pub(crate) mod away;
    pub(crate) mod backup;
    pub(crate) mod docs;
    pub(crate) mod elsewhere;
    pub(crate) mod entries;
    pub(crate) mod passcode;
    mod gc;
    pub(crate) mod history;
    pub(crate) mod journal;
    pub(crate) mod libraries;
    pub(crate) mod mend;
    mod room;
    mod worn;
}

use anyhow::Context;
use anyhow::Result;
use stepanova_core::VERSION;
use stepanova_core::hash::DeviceID;
use stepanova_ui::geom::PANEL;

use std::env;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use app::After;
use app::App;
use os::back;
use os::back::WAIT;
use os::clock;
use os::deep::deep;
use os::display::Display;
use os::input;
use os::input::Event;
use os::input::listen;
use os::log::say;
use os::power;
use os::rotation;
use os::takeover;
use os::takeover::STEP;
use os::takeover::Takeover;
use ports::Cmd;
use ports::Input;
use ports::Ports;
use ports::Report;
use reader::worker;
use screen::Screen;
use settings::server::Server;
use store::docs::Task;
use store::libraries::Libraries;

/* CONSTANTS */

/// What the program is told, to file books.
const IMPORT: &str = "import";
const STORE: &str = "/home/root/.local/share/stepanova";
const ESCAPE: Duration = Duration::from_secs(15);
/// What new documents of the server leave free of the disk.
const ROOM: u64 = 1 << 30;

/* STRUCTURES */

/// Tells the screen to quit when dropped, so the screen stops however the
/// app thread ends, a panic included; the pen reader alone keeps the
/// screen's channel open.
struct Farewell(Sender<Input>);

/* IMPLEMENTATIONS */

impl Drop for Farewell {
    fn drop(&mut self) {
        let _ = self.0.send(Cmd::Quit.into());
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    let words: Vec<&str> = args
        .iter()
        .skip(1)
        .map(String::as_str)
        .collect();
    match words[..] {
        [IMPORT, ..] => import::run(Path::new(STORE), &args[2..]),
        [STEP, library, pipe] => {
            let library = DeviceID::parse(library)
                .with_context(|| format!("{library} names no library."))?;
            run(Some((library, Takeover::resume(pipe.parse()?)?)))
        },
        [WAIT] => back::wait(PANEL),
        _ => run(None),
    }
}

/// Runs Stepanova in the library last inside; or, once `stepped`, in that
/// one, going on with the takeover there is, and unlocked as it was.
fn run(stepped: Option<(DeviceID, Takeover)>) -> Result<()> {
    say!("{VERSION}");
    let (library, takeover) = stepped.unzip();
    let libraries = Arc::new(Libraries::open(Path::new(STORE))?);
    let store = libraries.store(library)?;
    let device = store.device();
    let catalog = store.catalog();
    let kept = store.profile()?;
    let profile = libraries.dressed(kept.clone(), device);
    clock::settle(&profile.zone);
    let buffer = store.buffer()?;
    let coverless = store.coverless();
    let mark = store.mark();
    let bond = store.bond()?;
    let passcode = libraries.passcode()?;
    let open = takeover.is_some();
    let takeover = takeover.map_or_else(Takeover::begin, Ok)?;
    let display = Display::open()?;
    let size = (display.width(), display.height());
    if size != PANEL {
        say!("a {size:?} panel; images assume {PANEL:?}");
    }
    let (inputs, arrivals) = channel();
    let (reports, inbox) = channel();
    let (tasks, queue) = channel();
    listen(size.0, size.1, inputs.clone(), reports.clone())?;
    rotation::listen(reports.clone());
    if open && input::shut() {
        reports.send(Event::Cover(true).into())?;
    }
    if profile != kept {
        let _ = tasks.send(Task::Profile(profile.clone()));
    }
    let store = store
        .telling(reports.clone())
        .sparing(ROOM);
    let keeper = thread::spawn(move || store.run(queue));
    let jobs = worker::spawn(reports.clone());
    let farewell = Farewell(inputs.clone());
    let closing = tasks.clone();
    let mut ports = Ports::new(inputs, tasks, jobs)
        .reporting(reports.clone(), device)
        .within(Arc::clone(&libraries))
        .marking(mark);
    if let Some(bond) = &bond {
        ports.connect(bond);
    }
    let app = deep(move || {
        let _farewell = farewell;
        App::new(ports, size, catalog, profile)
            .guarded(passcode, open)
            .resuming(Server::new(bond), coverless, buffer)
            .run(inbox)
    })?;
    let screen = Screen::new(display, reports.clone());
    say!("ready");
    screen.run(&takeover, arrivals);
    takeover::bound(ESCAPE);
    let _ = reports.send(Report::Quit);
    let (after, strokes) = app
        .join()
        .unwrap_or((After::Return, 0));
    say!("{strokes} strokes");
    let _ = closing.send(Task::Close);
    let _ = keeper.join();
    drop(libraries);
    if let After::Step(library) = after
        && !takeover.stopping()
    {
        say!("stepping into {library}");
        say!("it cannot: {}", takeover.step(library));
    }
    drop(takeover);
    match after {
        After::Restart => power::systemctl("reboot")?,
        After::Shutdown => power::systemctl("poweroff")?,
        After::Return | After::Step(_) => {},
    }
    Ok(())
}
