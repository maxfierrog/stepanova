//! # Jobs Module
//!
//! The scheduled jobs the Agent pane lists: what the agent is asked at set
//! times, each with when, and the AI session its answers go to, which a tap
//! opens; and whether it is on for this tablet. They are made and changed in
//! sessions.

use std::hash::Hash;

use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::profile::Clock;
use stepanova_core::routine::Routine;

use crate::settings::panes::Id;
use crate::settings::panes::LEFT;
use crate::settings::panes::label;
use crate::ui::geom::Area;
use crate::ui::scene::Scene;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::SMALL;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::widget;

/* CONSTANTS */

/// The height of the heading, and of the row of a job.
const HEAD: i32 = 97;
const ROW: i32 = 108;
/// How far left of the pane's edge the middle of the pager is.
const PAGER: i32 = 110;
/// The room the chips that turn a job on and off take.
const CHIPS: i32 = 260;

/* API STRUCTURES */

/// A scheduled job as the Agent pane lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Job {
    title: String,
    facts: String,
    /// The session its answers go to, if the library has it.
    session: Option<DocID>,
    on: bool,
    id: u16,
}

/* IMPLEMENTATIONS */

impl Job {
    /// `routine` as a tablet, `device`, that tells the time by `clock` lists
    /// it, its session being called `name`, if there is one.
    pub(crate) fn new(
        routine: &Routine,
        (device, clock): (Option<DeviceID>, Clock),
        name: Option<String>,
    ) -> Self {
        let when = routine.when(clock);
        let there = name.is_some();
        let name = name.unwrap_or_else(|| "AIS deleted".into());
        Self {
            session: there.then_some(routine.session),
            facts: format!("{when} \u{b7} {name}"),
            title: routine.title.clone(),
            on: routine.on.is_some() && routine.on == device,
            id: routine.id,
        }
    }
}

/// How many of `jobs` jobs a page has where there are `room` pixels: one at
/// the least.
fn fits(jobs: usize, room: i32) -> usize {
    let rows = usize::try_from((room - HEAD) / ROW).unwrap_or(0);
    rows.clamp(1, jobs.max(1))
}

/// How tall the list of `jobs` jobs is, all of them on one page.
pub(super) fn tall(jobs: usize) -> i32 {
    HEAD + jobs as i32 * ROW
}

/// Adds `jobs` from `y` down to `floor`, up to `right`: page `page` of them,
/// or the last, if they do not all fit. Returns where they end.
pub(super) fn view<I>(
    scene: &mut Scene<I>,
    ((y, floor), right): ((i32, i32), i32),
    jobs: &[Job],
    page: usize,
) -> i32
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    label(scene, pane, y, HEAD, "Scheduled jobs");
    let fits = fits(jobs.len(), floor - y);
    let pages = jobs.len().div_ceil(fits);
    let page = page.min(pages - 1);
    if pages > 1 {
        let ways = [page.saturating_sub(1), page + 1].map(Id::Jobs);
        let ids = (pane, ways.map(I::from));
        widget::pager(scene, ids, (right - PAGER, y), (page, pages));
    }
    jobs.iter()
        .skip(page * fits)
        .take(fits)
        .zip(0..)
        .for_each(|(job, n)| {
            row(scene, (y + HEAD + n * ROW, right), job);
        });
    y + tall(fits)
}

/// The row of `job` at `y`, up to `right`.
fn row<I>(scene: &mut Scene<I>, (y, right): (i32, i32), job: &Job)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = Id::Job(job.id).into();
    let room = right - LEFT - CHIPS;
    let title = Area::sized(LEFT, y + 18, room, 36);
    widget::text(
        scene,
        id,
        title,
        &job.title,
        BODY_STRONG,
        TEXT_PRIMARY,
    );
    let facts = Area::sized(LEFT, y + 59, room, 31);
    widget::text(
        scene,
        id,
        facts,
        &job.facts,
        SMALL,
        TEXT_SECONDARY,
    );
    if job.session.is_some() {
        scene.target(id, Area::sized(LEFT, y, room, ROW));
    }
    let runs = |on: bool| Id::Runs(job.id, on).into();
    let options = [
        (runs(true), "On", job.on),
        (runs(false), "Off", !job.on),
    ];
    widget::choices(scene, (right, y + 22), &options);
}
