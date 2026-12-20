//! # Worker Module
//!
//! The page renderer's own thread, so rendering a PDF page never holds up
//! the app. It is asked for pages of one file at one scale; while it works,
//! requests pile up, and it then renders only those for the file and zoom
//! asked for last, oldest first, dropping the rest as stale. Each page goes
//! back to the app as it is done.

use stepanova_core::hash::Hash;

use std::iter;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;

use crate::reader::pdf::Book;
use crate::reader::pdf::Raster;

/* API STRUCTURES */

/// A page to render: the window `(x, y, w, h)` of page `page` of the file
/// `media`, whose bytes are `bytes`, at `scale` pixels per point, for a view
/// at `zoom`.
pub(crate) struct Job {
    pub(crate) window: (i32, i32, i32, i32),
    pub(crate) bytes: Arc<Vec<u8>>,
    pub(crate) media: Hash,
    pub(crate) scale: f32,
    pub(crate) page: usize,
    pub(crate) zoom: u32,
}

/// A rendered page, for the job of the same file, page, and zoom.
pub(crate) struct Done {
    pub(crate) raster: Raster,
    pub(crate) media: Hash,
    pub(crate) page: usize,
    pub(crate) zoom: u32,
}

/* IMPLEMENTATIONS */

/// Starts the worker, which answers on `reply`, and returns where to send
/// it jobs.
pub(crate) fn spawn<R>(reply: Sender<R>) -> Sender<Job>
where
    R: From<Done> + Send + 'static,
{
    let (jobs, queue) = channel();
    thread::spawn(move || work(&queue, &reply));
    jobs
}

/* Utilities for spawn */

fn work<R: From<Done>>(queue: &Receiver<Job>, reply: &Sender<R>) {
    let mut open: Option<(Hash, Book)> = None;
    while let Ok(first) = queue.recv() {
        let mut jobs: Vec<Job> = iter::once(first)
            .chain(queue.try_iter())
            .collect();
        let Some(last) = jobs.last() else {
            continue;
        };
        let (media, zoom) = (last.media, last.zoom);
        jobs.retain(|job| job.media == media && job.zoom == zoom);
        jobs.reverse();
        jobs.dedup_by_key(|job| job.page);
        jobs.reverse();
        let ready = open
            .as_ref()
            .is_some_and(|(m, _)| *m == media);
        if !ready {
            let bytes = Arc::clone(&jobs[0].bytes);
            open = Book::open(bytes, media).map(|book| (media, book));
        }
        let Some((_, book)) = &open else {
            continue;
        };
        let gone = jobs.into_iter().any(|job| {
            let raster = book.render(job.page, job.scale, job.window);
            let Some(raster) = raster else {
                return false;
            };
            let done = Done {
                page: job.page,
                zoom: job.zoom,
                raster,
                media,
            };
            reply.send(done.into()).is_err()
        });
        if gone {
            return;
        }
    }
}
