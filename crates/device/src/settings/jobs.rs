//! # Jobs Module
//!
//! The scheduled jobs the Agent pane lists: what the agent is asked at set
//! times, each with when, and the AI session its answers go to, which a tap
//! opens; whether it is on for this tablet; and a bin, whose second tap does
//! away with it. They are made and changed in sessions.

use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::profile::Clock;
use stepanova_core::routine::Routine;

use crate::settings::panes::Id;
use crate::settings::panes::LEFT;
use crate::settings::panes::label;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::list;
use crate::ui::scene::Scene;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::SMALL;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::widget;
use crate::ui::widget::Mode;

/* CONSTANTS */

/// The height of the heading, and of the row of a job.
const HEAD: i32 = 97;
const ROW: i32 = 108;
/// How far left of the pane's edge the middle of the pager is.
const PAGER: i32 = 110;
/// The room the chips that turn a job on and off take, with the bin beside
/// them; and of that, what the bin takes.
const CHIPS: i32 = 340;
const BIN: i32 = 78;
/// How wide the button is that does away with a job, there while the job's
/// bin was tapped.
const DROP: i32 = 156;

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

/// Where the person is among the scheduled jobs: the page shown, and the job
/// whose bin they tapped last, if they tapped nothing since.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Spot {
    pub(crate) going: Option<u16>,
    pub(crate) page: usize,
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

/// Adds `jobs` from `y` down to `floor`, up to `right`: the page the person
/// is on, at `spot`, or the last, if they do not all fit.
pub(super) fn view(
    scene: &mut Scene<Id>,
    ((y, floor), right): ((i32, i32), i32),
    jobs: &[Job],
    spot: Spot,
) {
    let pane = Id::Pane;
    label(scene, pane, y, HEAD, "Scheduled jobs");
    let fits = fits(jobs.len(), floor - y);
    let (shown, at) = list::page(jobs, fits, spot.page);
    widget::pager(scene, (pane, Id::Jobs), (right - PAGER, y), at);
    shown
        .iter()
        .zip(0..)
        .for_each(|(job, n)| {
            let going = spot.going == Some(job.id);
            row(scene, (y + HEAD + n * ROW, right), job, going);
        });
}

/// The row of `job` at `y`, up to `right`, asking whether to do away with it
/// if it is `going`.
fn row(scene: &mut Scene<Id>, (y, right): (i32, i32), job: &Job, going: bool) {
    let id = Id::Job(job.id);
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
    let bin = Id::Bin(job.id);
    let y = y + (ROW - widget::CHIP) / 2;
    if going {
        let area = Area::sized(right - DROP, y, DROP, widget::CHIP);
        return widget::firm(scene, bin, area, "Delete");
    }
    let side = widget::ITEM as i32;
    let area = Area::sized(right - side, y + 3, side, side);
    widget::item(scene, bin, area, Icon::Bin, Mode::Button);
    let runs = |on: bool| Id::Runs(job.id, on);
    let options = [
        (runs(true), "On", job.on),
        (runs(false), "Off", !job.on),
    ];
    widget::choices(scene, (right - BIN, y), &options);
}
