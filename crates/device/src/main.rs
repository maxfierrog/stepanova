//! # Device Client
//!
//! Entry point of the Stepanova client for the reMarkable Paper Pro. It takes
//! over the panel, runs the screen loop on the main thread (where the vendor
//! engine lives), the app on its own thread, and one reader thread per input
//! device. The pen's samples go straight to the screen, so ink never waits for
//! the app, and the store writes on its own thread, so the app never waits
//! for the disk.

mod app;
mod import;
mod ports;
mod screen;
mod canvas {
    pub(crate) mod buffer;
    pub(crate) mod desk;
    pub(crate) mod layout;
    pub(crate) mod note;
    pub(crate) mod pages;
    pub(crate) mod paper;
    pub(crate) mod panels;
    pub(crate) mod preview;
    pub(crate) mod reading;
    pub(crate) mod selection;
    pub(crate) mod session;
    pub(crate) mod sheet;
}
mod library {
    pub(crate) mod about;
    pub(crate) mod catalog;
    pub(crate) mod content;
    pub(crate) mod grid;
    pub(crate) mod picker;
    pub(crate) mod query;
    pub(crate) mod search;
    pub(crate) mod select;
    pub(crate) mod shelf;
}
mod os {
    pub(crate) mod battery;
    pub(crate) mod clock;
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
    pub(crate) mod takeover;
    mod vendor;
}
mod overlay {
    pub(crate) mod destinations;
    pub(crate) mod outline;
    pub(crate) mod versions;
    pub(crate) mod quick;
}
mod reader {
    pub(crate) mod outline;
    pub(crate) mod pdf;
    pub(crate) mod text;
    pub(crate) mod worker;
}
mod settings {
    pub(crate) mod panes;
    pub(crate) mod server;
    pub(crate) mod sidebar;
}
mod sync;
mod store {
    pub(crate) mod asks;
    pub(crate) mod backup;
    pub(crate) mod docs;
    mod gc;
    pub(crate) mod journal;
}
mod ui {
    pub(crate) mod flow;
    pub(crate) mod geom;
    pub(crate) mod icon;
    pub(crate) mod ink;
    pub(crate) mod keyboard;
    pub(crate) mod layout;
    pub(crate) mod paint;
    pub(crate) mod pixels;
    pub(crate) mod scene;
    pub(crate) mod text;
    pub(crate) mod token;
    pub(crate) mod viewport;
    pub(crate) mod widget;
}

use anyhow::Result;
use stepanova_core::VERSION;

use std::env;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use app::After;
use app::App;
use os::display::Display;
use os::input::listen;
use os::log::say;
use os::net::Remote;
use os::power;
use os::takeover;
use os::takeover::Takeover;
use ports::Cmd;
use ports::Input;
use ports::Ports;
use ports::Report;
use reader::worker;
use screen::Screen;
use settings::server::Server;
use store::docs::Store;
use store::docs::Task;
use sync::Command;
use sync::Mirror;
use ui::geom::PANEL;

/* CONSTANTS */

const STORE: &str = "/home/root/.local/share/stepanova";
const ESCAPE: Duration = Duration::from_secs(15);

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
    if args.get(1).map(String::as_str) == Some("import") {
        return import::run(Path::new(STORE), &args[2..]);
    }
    say(format_args!("stepanova {VERSION}"));
    let store = Store::open(Path::new(STORE))?;
    let catalog = store.catalog();
    let profile = store.profile();
    let buffer = store.buffer();
    let coverless = store.coverless();
    let mark = store.mark();
    let server = store.server();
    let token = store.token();
    let device = store.device();
    let cursor = store.cursor();
    let pending = store.pending();
    let takeover = Takeover::begin()?;
    let display = Display::open()?;
    let size = (display.width(), display.height());
    if size != PANEL {
        say(format_args!(
            "stepanova: a {size:?} panel; images assume {PANEL:?}"
        ));
    }
    let (inputs, arrivals) = channel();
    let (reports, inbox) = channel();
    let (tasks, queue) = channel();
    listen(size.0, size.1, inputs.clone(), reports.clone())?;
    let keeper = thread::spawn(move || store.run(queue));
    let jobs = worker::spawn(reports.clone());
    let farewell = Farewell(inputs.clone());
    let pushes = catalog
        .iter()
        .map(|(doc, _)| Command::Push(*doc));
    let deletes = pending
        .into_iter()
        .map(Command::Delete);
    let first: Vec<Command> = pushes.chain(deletes).collect();
    let set = server.clone();
    let carried = token.clone();
    let backup = server.map(|address| {
        let remote = Remote::new(&address).carrying(token);
        Mirror::new(remote, tasks.clone(), reports.clone(), device)
            .spawn(first, cursor)
    });
    let closing = tasks.clone();
    let ports = Ports::new(inputs, tasks, jobs)
        .reporting(reports.clone(), device)
        .marking(mark)
        .syncing(backup);
    let app = thread::spawn(move || {
        let _farewell = farewell;
        App::new(ports, size, catalog, profile)
            .serving(Server::new(set, carried))
            .spare(coverless)
            .keeping(buffer)
            .run(inbox)
    });
    let screen = Screen::new(display, reports.clone());
    say(format_args!("stepanova: ready"));
    screen.run(&takeover, arrivals);
    takeover::bound(ESCAPE);
    let _ = reports.send(Report::Quit);
    let (after, strokes) = app
        .join()
        .unwrap_or((After::Return, 0));
    say(format_args!("stepanova: {strokes} strokes"));
    let _ = closing.send(Task::Close);
    let _ = keeper.join();
    drop(takeover);
    match after {
        After::Restart => power::restart()?,
        After::Shutdown => power::shutdown()?,
        After::Return => {},
    }
    Ok(())
}
