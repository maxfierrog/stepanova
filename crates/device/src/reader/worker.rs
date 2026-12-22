//! # Worker Module
//!
//! The page renderer's own thread, so rendering a PDF page never holds up
//! the app. It is asked for pages of one file at one scale; while it works,
//! requests pile up, and it then renders only those for the file and zoom
//! asked for last, and of those only the latest for each page, dropping the
//! rest as stale. Each page goes back to the app as it is done.

use stepanova_core::hash::Hash;

use std::collections::HashSet;
use std::iter;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use crate::reader::pdf::Bitmap;
use crate::reader::pdf::Book;
use crate::reader::pdf::Bytes;
use crate::reader::pdf::Press;

/* CONSTANTS */

const IDLE: Duration = Duration::from_secs(300);

/* API STRUCTURES */

/// A page to render: the window `(x, y, w, h)` of page `page` of the file
/// `media`, whose bytes are `bytes`, at `scale` pixels per point and moved
/// by `shift`, a fraction of a pixel, for a view at `zoom`.
pub(crate) struct Job {
    pub(crate) window: (i32, i32, i32, i32),
    pub(crate) shift: (f32, f32),
    pub(crate) bytes: Arc<Bytes>,
    pub(crate) media: Hash,
    pub(crate) scale: f32,
    pub(crate) page: usize,
    pub(crate) zoom: u32,
}

/// A rendered page, for the job of the same file, page, and zoom.
pub(crate) struct Done {
    pub(crate) raster: Bitmap,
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

/// The jobs `waiting` and the `newer` ones, merged as [`latest`] does, with
/// the pages the newer ones ask for first: they are what is on screen now.
fn merge(waiting: Vec<Job>, newer: Vec<Job>) -> Vec<Job> {
    let now: HashSet<usize> = newer
        .iter()
        .map(|job| job.page)
        .collect();
    let mut jobs = latest(
        waiting
            .into_iter()
            .chain(newer)
            .collect(),
    );
    jobs.sort_by_key(|job| !now.contains(&job.page));
    jobs
}

/// Of `jobs`, in the order asked, those for the file and zoom asked for
/// last, and of those only the latest for each page.
fn latest(mut jobs: Vec<Job>) -> Vec<Job> {
    let Some(last) = jobs.last() else {
        return jobs;
    };
    let (media, zoom) = (last.media, last.zoom);
    jobs.retain(|job| job.media == media && job.zoom == zoom);
    let mut pages = HashSet::new();
    jobs.reverse();
    jobs.retain(|job| pages.insert(job.page));
    jobs.reverse();
    jobs
}

fn work<R: From<Done>>(queue: &Receiver<Job>, reply: &Sender<R>) {
    let mut waiting = next(queue);
    while let Some(jobs) = waiting.take() {
        let Some(first) = jobs.first() else {
            waiting = next(queue);
            continue;
        };
        let bytes = Arc::clone(&first.bytes);
        waiting = match Book::open(bytes, first.media) {
            Some(book) => serve(&book, jobs, queue, reply),
            None => next(queue),
        };
    }
}

/// The jobs waiting once one arrives, of them only the latest, or none if
/// the app is gone.
fn next(queue: &Receiver<Job>) -> Option<Vec<Job>> {
    let first = queue.recv().ok()?;
    Some(latest(
        iter::once(first)
            .chain(queue.try_iter())
            .collect(),
    ))
}

/// Renders `jobs`, and those that follow for the same file, with one press,
/// one at a time, taking in newer requests after each so stale ones are
/// dropped, until jobs for another file arrive, which it returns, none
/// arrive for a while, when it lets the file and its press go, or the app
/// is gone.
fn serve<R: From<Done>>(
    book: &Book,
    mut jobs: Vec<Job>,
    queue: &Receiver<Job>,
    reply: &Sender<R>,
) -> Option<Vec<Job>> {
    let press = book.press();
    let media = book.media();
    loop {
        if jobs.is_empty() {
            jobs = wait(queue)?;
        }
        match jobs.first() {
            Some(job) if job.media == media => {},
            _ => return Some(jobs),
        }
        render(&press, jobs.remove(0), reply)?;
        jobs = merge(jobs, queue.try_iter().collect());
    }
}

/// The jobs waiting once one arrives, of them only the latest; none after
/// a while with none; nothing if the app is gone.
fn wait(queue: &Receiver<Job>) -> Option<Vec<Job>> {
    match queue.recv_timeout(IDLE) {
        Ok(first) => Some(latest(
            iter::once(first)
                .chain(queue.try_iter())
                .collect(),
        )),
        Err(RecvTimeoutError::Timeout) => Some(Vec::new()),
        Err(RecvTimeoutError::Disconnected) => None,
    }
}

/// Renders `job` with `press` and sends it back; nothing if the app is
/// gone.
fn render<R: From<Done>>(
    press: &Press,
    job: Job,
    reply: &Sender<R>,
) -> Option<()> {
    match job.done(press) {
        Some(done) => reply.send(done.into()).ok(),
        None => Some(()),
    }
}

impl Job {
    /// What it asks for, rendered with `press`, if it can be.
    pub(crate) fn done(&self, press: &Press) -> Option<Done> {
        let raster =
            press.render(self.page, self.scale, self.window, self.shift)?;
        Some(Done {
            media: self.media,
            page: self.page,
            zoom: self.zoom,
            raster,
        })
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn job(page: usize, zoom: u32, y: i32) -> Job {
        Job {
            bytes: Bytes::new(Vec::new()),
            media: Hash::of(b"pdf"),
            window: (0, y, 10, 10),
            shift: (0.0, 0.0),
            scale: 1.0,
            page,
            zoom,
        }
    }

    #[test]
    fn only_the_latest_job_for_each_page_at_the_last_zoom_is_kept() {
        let jobs = vec![
            job(0, 70, 0),
            job(1, 70, 0),
            job(5, 50, 0),
            job(0, 70, 9),
        ];
        let kept: Vec<(usize, i32)> = latest(jobs)
            .iter()
            .map(|job| (job.page, job.window.1))
            .collect();
        assert_eq!(kept, [(1, 0), (0, 9)]);
    }

    #[test]
    fn the_pages_asked_for_last_are_rendered_first() {
        let waiting = vec![job(3, 70, 0), job(4, 70, 0), job(5, 70, 0)];
        let newer = vec![job(9, 70, 0), job(4, 70, 5), job(8, 70, 0)];
        let order: Vec<usize> = merge(waiting, newer)
            .iter()
            .map(|job| job.page)
            .collect();
        assert_eq!(order, [9, 4, 8, 3, 5], "in the order asked");
    }
}
