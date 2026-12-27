//! # Tour Module
//!
//! Stepanova goes from one library to the next while the screen, and what
//! reads the pen and the fingers, go on as they are. In each it has an app, a
//! store and a page worker of its own, which end before the next begin, and
//! what those of the last still tell reaches nobody: two libraries can hold
//! the same documents. What is tapped in between is meant for neither.

use anyhow::Result;
use stepanova_ui::geom::Facing;
use stepanova_ui::ink::Nib;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::app::After;
use crate::app::App;
use crate::os::clock;
use crate::os::input::Event;
use crate::os::log::say;
use crate::os::takeover;
use crate::ports::Cmd;
use crate::ports::Input;
use crate::ports::Ports;
use crate::ports::Report;
use crate::reader::worker;
use crate::settings::server::Server;
use crate::store::docs::Store;
use crate::store::docs::Task;
use crate::store::libraries::Libraries;

/* CONSTANTS */

/// How long a store may take to end.
const ESCAPE: Duration = Duration::from_secs(15);
/// What new documents of the server leave free of the disk.
const ROOM: u64 = 1 << 30;

/* API STRUCTURES */

/// What stays as Stepanova goes from library to library: what it hears of the
/// tablet and the screen, the line to the screen, its size, and the libraries.
pub(crate) struct Tour {
    libraries: Arc<Libraries>,
    inbox: Receiver<Report>,
    screen: Sender<Input>,
    size: (i32, i32),
    line: Line,
}

/* STRUCTURES */

/// Where what the tablet and the screen tell goes: to the app of the library
/// Stepanova is inside.
#[derive(Clone)]
struct Line(Arc<Mutex<End>>);

/// The app's end of it, and the way the tablet was last told to be held.
struct End {
    app: Sender<Report>,
    held: Facing,
}

/// The thread of a store, which has all that was asked of it durable, and
/// ends, as this goes, however the app ended.
struct Keeper {
    thread: Option<JoinHandle<()>>,
    tasks: Sender<Task>,
}

/* IMPLEMENTATIONS */

impl Drop for Keeper {
    fn drop(&mut self) {
        let _late = takeover::within(ESCAPE);
        let _ = self.tasks.send(Task::Close);
        let _ = self
            .thread
            .take()
            .map(JoinHandle::join);
    }
}

impl Tour {
    /// A tour of `libraries` on a `size` panel, which `screen` reaches, told
    /// of the tablet and the screen through `heard`.
    pub(crate) fn new(
        libraries: Arc<Libraries>,
        screen: Sender<Input>,
        size: (i32, i32),
        heard: Receiver<Report>,
    ) -> Self {
        let (app, inbox) = channel();
        let held = Facing::Up;
        let line = Line(Arc::new(Mutex::new(End { app, held })));
        let to = line.clone();
        thread::spawn(move || {
            heard
                .iter()
                .for_each(|report| to.tell(report));
        });
        Self {
            libraries,
            screen,
            inbox,
            line,
            size,
        }
    }

    /// Is in the library of `store`, then in each that is stepped into, until
    /// Stepanova ends or none can be. What should happen next, and how many
    /// strokes the note open at the end held.
    pub(crate) fn run(mut self, store: Store) -> Result<(After, usize)> {
        let mut end = self.stay(store, false)?;
        while let (After::Step(library), _) = end {
            say!("stepping into {library}");
            self.inbox = self.line.turn(&self.inbox);
            let store = self
                .libraries
                .store(Some(library))?;
            end = self.stay(store, true)?;
        }
        Ok(end)
    }
}

/* Utilities for Tour */

impl Tour {
    /// Has an app in the library of `store` until it ends: one that asks for no
    /// passcode if it is `open`.
    fn stay(&self, store: Store, open: bool) -> Result<(After, usize)> {
        let device = store.device();
        let catalog = store.catalog();
        let kept = store.profile()?;
        let profile = self
            .libraries
            .dressed(kept.clone(), device);
        clock::settle(&profile.zone);
        let buffer = store.buffer()?;
        let covering = store.covering();
        let bond = store.bond()?;
        let passcode = self.libraries.passcode()?;
        let (reports, held) = self.line.end();
        let (tasks, queue) = channel();
        if profile != kept {
            let _ = tasks.send(Task::Profile(profile.clone()));
        }
        let mut store = store
            .telling(reports.clone())
            .sparing(ROOM);
        store.resettled();
        let _keeper = Keeper {
            thread: Some(thread::spawn(move || store.run(queue))),
            tasks: tasks.clone(),
        };
        let jobs = worker::spawn(reports.clone());
        let mut ports = Ports::new(self.screen.clone(), tasks, jobs)
            .reporting(reports.clone(), device)
            .within(Arc::clone(&self.libraries))
            .marking(covering);
        if let Some(bond) = &bond {
            ports.connect(bond);
        }
        [Cmd::Turn(Facing::Up), Cmd::Nib(Nib::Rest)]
            .into_iter()
            .for_each(|cmd| ports.show(cmd));
        let stood = self.libraries.stood(device);
        let app = App::new(ports, self.size, catalog, profile)
            .guarded(passcode, open)
            .resuming(Server::new(bond).since(&stood), buffer)
            .held(held);
        let waited: Vec<Report> = self.inbox.try_iter().collect();
        waited
            .into_iter()
            .filter(|report| matches!(report, Report::News(_)) || lasts(report))
            .for_each(|report| drop(reports.send(report)));
        Ok(app.run(&self.inbox))
    }
}

/* Utilities for Line */

impl Line {
    /// Tells the app `report`, and keeps how the tablet is held.
    fn tell(&self, report: Report) {
        let mut end = self.locked();
        if let Report::Input(Event::Turn(held)) = &report {
            end.held = *held;
        }
        let _ = end.app.send(report);
    }

    /// Has an app to come hear all from now on, on the inbox returned, and of
    /// what the `last` was sent and did not hear, what is of the tablet.
    fn turn(&self, last: &Receiver<Report>) -> Receiver<Report> {
        let (app, inbox) = channel();
        let mut end = self.locked();
        last.try_iter()
            .filter(lasts)
            .for_each(|report| drop(app.send(report)));
        end.app = app;
        inbox
    }

    /// What tells the app, and how the tablet is held.
    fn end(&self) -> (Sender<Report>, Facing) {
        let end = self.locked();
        (end.app.clone(), end.held)
    }

    fn locked(&self) -> MutexGuard<'_, End> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Whether `report` is as true in one library as in another: what is done to
/// the tablet, not to what it shows.
fn lasts(report: &Report) -> bool {
    matches!(
        report,
        Report::Quit
            | Report::Input(
                Event::Power | Event::Leave | Event::Cover(_) | Event::Turn(_)
            )
    )
}
