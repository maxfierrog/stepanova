//! # Jobs Module
//!
//! The scheduled jobs the Agent pane lists: what the agent is asked at set
//! times, each with when, and the AI session its answers go to; whether it is
//! on for this tablet; and a bin, whose second tap does away with it. A tap
//! shows one by itself, with all it asks and how, and leads to its session.
//! They are made and changed in sessions.

use stepanova_core::config::Part;
use stepanova_core::config::Piece;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::profile::Clock;
use stepanova_core::routine::Routine;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::list;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::widget;

use crate::settings::agent::fact;
use crate::settings::panes::CHOICES;
use crate::settings::panes::Id;
use crate::settings::panes::LEFT;
use crate::settings::panes::ROW;
use crate::settings::panes::label;
use crate::settings::panes::lines;
use crate::settings::panes::rule;

/* CONSTANTS */

/// The height of the heading.
const HEAD: i32 = 97;
/// How far left of the pane's edge the middle of the pager is.
const PAGER: i32 = 110;
/// The room the chips that turn a job on and off take, with the bin beside
/// them; and of that, what the bin takes.
const CHIPS: i32 = 350;
const BIN: i32 = widget::CHIP + 24;
/// How tall a line of a job shown by itself is, how many say when it runs at
/// most, how wide what a row says is at most, and how tall its foot is.
const LINE: i32 = 42;
const WHEN: usize = 4;
const VALUE: i32 = 500;
const FOOT: i32 = widget::BUTTON + 48;

/* API STRUCTURES */

/// A scheduled job as the Agent pane lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Job {
    /// What it asks.
    words: String,
    title: String,
    when: String,
    /// What the session its answers go to is called.
    name: String,
    /// That session, if the library has it.
    session: Option<DocID>,
    /// The model it asks, and how hard that thinks, as Settings has them.
    asks: [Piece; 2],
    on: bool,
    /// Whether it is deleted, unless that is undone.
    gone: bool,
    pub(super) id: u16,
}

/// Where the person is among the scheduled jobs: the one shown by itself, if
/// one is, with the page of what it asks; the job deleted last, which can be
/// undone until the pane is left; and the page of the list.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Spot {
    pub(crate) shown: Option<(u16, usize)>,
    pub(crate) gone: Option<Routine>,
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
        let asks = routine.params;
        Self {
            session: name
                .is_some()
                .then_some(routine.session),
            name: name.unwrap_or_else(|| "AIS deleted".into()),
            asks: [Piece::Tier(asks.tier), Piece::Effort(asks.effort)],
            on: routine.on.is_some() && routine.on == device,
            title: routine.title.clone(),
            words: routine.words.clone(),
            when: routine.when(clock),
            id: routine.id,
            gone: false,
        }
    }

    /// The same, `gone` if it is deleted unless that is undone.
    pub(super) fn left(self, gone: bool) -> Self {
        Self { gone, ..self }
    }

    /// Adds it by itself from `y` down to `floor`, up to `right`: when it
    /// runs, how it asks, and page `page` of what; and under that the ways to
    /// the rest of the pane, and to its session.
    pub(super) fn view(
        &self,
        scene: &mut Scene<Id>,
        ((y, floor), right): ((i32, i32), i32),
        page: usize,
    ) {
        let pane = Id::Pane;
        let room = right - LEFT;
        let title = Area::sized(LEFT, y + 15, room - CHIPS, 41);
        widget::text(
            scene,
            pane,
            title,
            &self.title,
            HEADING,
            TEXT_PRIMARY,
        );
        self.chips(scene, (y, right));
        let when = widget::wrap(&self.when, BODY, room, WHEN);
        let y = write(scene, y + widget::BUTTON, &when, TEXT_SECONDARY);
        let y = rule(scene, pane, (y, right));
        let name = widget::wrap(&self.name, BODY, VALUE, 1).concat();
        let y = [
            (Part::Tier.name(), self.asks[0].told()),
            (Part::Effort.name(), self.asks[1].told()),
            ("Answers go to", name),
        ]
        .into_iter()
        .fold(y, |y, (name, value)| {
            fact(scene, (y, right), name, &value);
            y + CHOICES
        });
        let y = rule(scene, pane, (y, right)) + 16;
        let foot = floor - FOOT;
        let lines: Vec<String> = self
            .words
            .lines()
            .flat_map(|line| match line.trim() {
                "" => vec![String::new()],
                line => widget::wrap(line, BODY, room, usize::MAX),
            })
            .collect();
        let fits = usize::try_from((foot - y) / LINE).unwrap_or(0);
        let (shown, at) = list::page(&lines, fits, page);
        write(scene, y, shown, TEXT_PRIMARY);
        let foot = foot + 24;
        let whole = widget::button(scene, Id::Whole, (LEFT, foot), "All jobs");
        if self.session.is_some() {
            let at = (LEFT + whole + 16, foot);
            widget::button(scene, Id::Session(self.id), at, "Open AIS");
        }
        widget::pager(scene, (pane, Id::Asks), (right - PAGER, foot), at);
    }

    /// Adds its chips in the row at `y`, up to `right`: whether it is on, and
    /// the bin.
    fn chips(&self, scene: &mut Scene<Id>, (y, right): (i32, i32)) {
        let bin = Id::Bin(self.id);
        let (at, look) = (
            (right - widget::CHIP, y),
            (widget::CHIP, LINE_DEFAULT),
        );
        widget::stud(scene, bin, at, look, Icon::Bin);
        let runs = |on: bool| Id::Runs(self.id, on);
        let options = [
            (runs(true), "On", self.on),
            (runs(false), "Off", !self.on),
        ];
        widget::choices(scene, (right - BIN, y), &options);
    }
}

/// Writes `lines` in grey `tone` from `y` down. Returns where they end.
fn write(scene: &mut Scene<Id>, y: i32, lines: &[String], tone: u8) -> i32 {
    lines.iter().fold(y, |y, line| {
        let look = Look::label(line, BODY, tone, Align::Start);
        let wide = widget::measure(line, BODY) + 2;
        scene.push(Id::Pane, Area::sized(LEFT, y, wide, 36), look);
        y + LINE
    })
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
/// is on, `page`, or the last, if they do not all fit.
pub(super) fn view(
    scene: &mut Scene<Id>,
    ((y, floor), right): ((i32, i32), i32),
    jobs: &[Job],
    page: usize,
) {
    let pane = Id::Pane;
    label(scene, pane, y, HEAD, "Scheduled jobs");
    let fits = fits(jobs.len(), floor - y);
    let (shown, at) = list::page(jobs, fits, page);
    widget::pager(scene, (pane, Id::Jobs), (right - PAGER, y), at);
    shown
        .iter()
        .zip(0..)
        .for_each(|(job, n)| {
            row(scene, (y + HEAD + n * ROW, right), job);
        });
}

/// The row of `job` at `y`, up to `right`: once it is deleted, that, and what
/// undoes it.
fn row(scene: &mut Scene<Id>, (y, right): (i32, i32), job: &Job) {
    let id = Id::Job(job.id);
    let room = right - LEFT - CHIPS;
    let area = Area::sized(LEFT, y, room, ROW);
    if job.gone {
        lines(scene, Id::Pane, area, (&job.title, "Deleted"));
        let at = (
            right - widget::breadth("Undo"),
            y + (ROW - widget::BUTTON) / 2,
        );
        widget::button(scene, Id::Undo, at, "Undo");
        return;
    }
    let told = format!("{}, {}", job.when, job.name);
    lines(scene, id, area, (&job.title, &told));
    scene.target(id, area);
    job.chips(scene, (y + (ROW - widget::CHIP) / 2, right));
}
