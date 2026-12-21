//! # Ports Module
//!
//! The app thread's lines out: commands to the screen thread, tasks to the
//! store thread, and pages to render to the page worker. The product areas
//! act through them, so they never hold the channels themselves. Once a task
//! cannot reach the store, the app counts as broken and stops, rather than
//! writing into the void.

use stepanova_core::glyph::Doc;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::time::Duration;

use crate::os::log::say;
use crate::os::map::Map;
use crate::reader::pdf::Book;
use crate::reader::pdf::Bytes;
use crate::reader::worker::Job;
use crate::screen::Cmd;
use crate::screen::Input;
use crate::store::docs::Loaded;
use crate::store::docs::Task;

/* CONSTANTS */

const PATIENCE: Duration = Duration::from_secs(10);

/* API STRUCTURES */

/// The app's channels to the screen and the store.
pub(crate) struct Ports {
    mark: Option<PathBuf>,
    screen: Sender<Input>,
    store: Sender<Task>,
    jobs: Sender<Job>,
    broken: bool,
}

/* IMPLEMENTATIONS */

impl Ports {
    /// Lines to `screen`, `store`, and the page worker's `jobs`.
    pub(crate) fn new(
        screen: Sender<Input>,
        store: Sender<Task>,
        jobs: Sender<Job>,
    ) -> Self {
        Self {
            broken: false,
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

    /// Tells the screen `cmd`.
    pub(crate) fn show(&self, cmd: Cmd) {
        let _ = self.screen.send(cmd.into());
    }

    /// Asks the store for `task`.
    pub(crate) fn keep(&mut self, task: Task) {
        if self.store.send(task).is_err() && !self.broken {
            say(format_args!(
                "stepanova: the store stopped; quitting"
            ));
            self.broken = true;
        }
    }

    /// Loads `doc` as of every task asked for before.
    pub(crate) fn load(&self, doc: DocID) -> Option<Loaded> {
        self.ask(|reply| Task::Load { reply, doc })
    }

    /// The stored file `media`, such as a PDF.
    pub(crate) fn media(&self, media: Hash) -> Option<Map> {
        self.ask(|reply| Task::Media { reply, media })
    }

    /// The latest checkpoint of `doc`, as of every task asked for before.
    pub(crate) fn head(&self, doc: DocID) -> Option<Hash> {
        self.ask(|reply| Task::Head { reply, doc })
    }

    /// The document checkpoint `head` names.
    pub(crate) fn version(&self, head: Hash) -> Option<Doc> {
        self.ask(|reply| Task::Version { reply, head })
    }

    /// The stored PDF `media`, opened, unless it is missing or unreadable.
    pub(crate) fn book(&self, media: Hash) -> Option<Book> {
        let bytes = Bytes::new(self.media(media)?);
        Book::open(bytes, media)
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

    /// Marks `doc` as the document whose preview is being drawn, or clears
    /// the mark, in the file at `mark` if there is one. The app writes it
    /// itself, before drawing, so it is down whatever the drawing does to
    /// the process; it is a few bytes, and needs no sync to outlive one.
    pub(crate) fn covering(&self, doc: Option<DocID>) {
        let Some(mark) = &self.mark else {
            return;
        };
        let _ = match doc {
            Some(doc) => fs::write(mark, doc.to_string()),
            None => fs::remove_file(mark),
        };
    }

    /// The ports, marking previews being drawn in the file at `mark`.
    pub(crate) fn marking(mut self, mark: PathBuf) -> Self {
        self.mark = Some(mark);
        self
    }

    /// Whether the store can no longer be reached.
    pub(crate) fn broken(&self) -> bool {
        self.broken
    }
}
/* Utilities for Ports */

impl Ports {
    /// Sends the store the task `task` makes of a reply channel, and waits
    /// for the answer: none if the store is gone or has none.
    fn ask<T>(
        &self,
        task: impl FnOnce(Sender<Option<T>>) -> Task,
    ) -> Option<T> {
        let (reply, answer) = channel();
        self.store.send(task(reply)).ok()?;
        answer.recv().ok()?
    }
}
