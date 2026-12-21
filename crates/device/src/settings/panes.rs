//! # Panes Module
//!
//! Settings: the column of groups, and on the right the chosen group's
//! title, its rows, and the close button. A row is a label on the left and
//! its control on the right; groups of rows are separated by thin rules;
//! read-only facts are plain text, and changes apply at once. Only rows that
//! work are shown, so a group whose features are still to come shows its
//! title alone.

use stepanova_core::VERSION;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Open;
use stepanova_core::profile::Profile;
use stepanova_core::session::Effort;
use stepanova_core::session::Params;
use stepanova_core::session::Tier;

use std::hash::Hash;
use std::net::Ipv4Addr;

use crate::os::battery;
use crate::os::battery::Charge;
use crate::os::device;
use crate::overlay::quick;
use crate::overlay::quick::Facts;
use crate::overlay::quick::Lamp;
use crate::settings::sidebar;
use crate::settings::sidebar::Group;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::DISPLAY;
use crate::ui::token::FILL_EMPTY;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::FILL_LEVEL;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::RADIUS_S;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::widget;

/* CONSTANTS */

const COMMIT: &str = env!("STEPANOVA_COMMIT");
const LICENCE: &str = "AGPL-3.0";
const MARGIN: i32 = 80;
const LEFT: i32 = 520;
const TOP: i32 = 60;
const GAP: i32 = 8;

/* ENUMERATIONS */

/// The widgets of the panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A part of the light row, as in quick settings.
    Light(quick::Id),
    /// A choice of how the clock counts hours.
    Clock(Clock),
    /// A choice of what library thumbnails show.
    Thumbs(Open),
    /// A choice of where documents open.
    Open(Open),
    /// A choice of the model tier new questions start with.
    Tier(Tier),
    /// A choice of the effort new questions start with.
    Effort(Effort),
    Shutdown,
    Restart,
    Close,
    /// Everything that only informs.
    Pane,
}

/* API STRUCTURES */

/// What Settings shows and remembers.
pub(crate) struct Settings {
    profile: Profile,
    system: System,
    group: Group,
}

/* STRUCTURES */

/// Facts about the tablet, read when Settings opens.
#[derive(Default)]
struct System {
    address: Option<Ipv4Addr>,
    model: Option<&'static str>,
    release: Option<String>,
    health: Option<u8>,
    ssh: bool,
}

/* IMPLEMENTATIONS */

impl Settings {
    /// Settings on Display, as `profile` has them.
    pub(crate) fn new(profile: Profile) -> Self {
        Self {
            system: System::default(),
            group: Group::Display,
            profile,
        }
    }

    /// Reads the tablet's facts afresh, as Settings opens.
    pub(crate) fn open(&mut self) {
        self.system = System::read();
    }

    /// Shows `group`.
    pub(crate) fn choose(&mut self, group: Group) {
        self.group = group;
    }

    /// How the clock counts hours.
    pub(crate) fn clock(&self) -> Clock {
        self.profile.settings.clock
    }

    /// What library thumbnails show.
    pub(crate) fn thumbs(&self) -> Open {
        self.profile.settings.thumbs
    }

    /// Where documents open.
    pub(crate) fn opens(&self) -> Open {
        self.profile.settings.open
    }

    /// Makes thumbnails show `thumbs`, and returns the profile to keep.
    pub(crate) fn show(&mut self, thumbs: Open) -> Profile {
        self.profile.settings.thumbs = thumbs;
        self.profile.clone()
    }

    /// Makes documents open at `open`, and returns the profile to keep.
    pub(crate) fn start(&mut self, open: Open) -> Profile {
        self.profile.settings.open = open;
        self.profile.clone()
    }

    /// The model parameters new questions start with.
    pub(crate) fn asks(&self) -> Params {
        self.profile.settings.asks
    }

    /// Starts new questions with `asks`, and returns the profile to keep.
    pub(crate) fn ask(&mut self, asks: Params) -> Profile {
        self.profile.settings.asks = asks;
        self.profile.clone()
    }

    /// Counts the clock's hours as `clock`, and returns the profile to keep.
    pub(crate) fn count(&mut self, clock: Clock) -> Profile {
        self.profile.settings.clock = clock;
        self.profile.clone()
    }

    /// Adds Settings on a `size` screen.
    pub(crate) fn view<I>(
        &self,
        scene: &mut Scene<I>,
        size: (i32, i32),
        facts: &Facts,
    ) where
        I: Copy + Eq + Hash + From<Id> + From<sidebar::Id>,
    {
        sidebar::view(scene, size, self.group, facts);
        let close = (size.0 - MARGIN - widget::CLOSE + 40, TOP - 4);
        widget::close(scene, Id::Close.into(), close);
        let right = size.0 - MARGIN;
        let pane = Id::Pane.into();
        let title = Area::sized(LEFT, TOP, right - LEFT - 100, 53);
        widget::text(
            scene,
            pane,
            title,
            self.group.name(),
            TITLE,
            TEXT_PRIMARY,
        );
        let y = TOP + 85 + GAP;
        match self.group {
            Group::Display => display(scene, y, right, facts),
            Group::Library => {
                let choices = (self.thumbs(), self.opens());
                library(scene, y, right, choices);
            },
            Group::Power => power(scene, y, right, facts, &self.system),
            Group::Agent => agent(scene, y, right, self.asks()),
            Group::About => about(scene, y, right, &self.system),
            _ => {},
        }
    }
}

impl System {
    fn read() -> Self {
        Self {
            release: device::release(),
            address: device::address(),
            health: battery::health(),
            model: device::model(),
            ssh: device::ssh(),
        }
    }
}

/* Utilities for view */

/// Display: the light row, then the clock.
fn display<I>(scene: &mut Scene<I>, y: i32, right: i32, facts: &Facts)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    label(scene, pane, y, 92, "Light");
    light(scene, (right - 532, y + 16), facts.lamp);
    let y = rule(scene, y + 92 + GAP, right);
    label(scene, pane, y, 97, "Clock");
    let clock = facts.clock;
    let options = [
        (
            Id::Clock(Clock::Full).into(),
            "24 h",
            clock == Clock::Full,
        ),
        (
            Id::Clock(Clock::Half).into(),
            "12 h",
            clock == Clock::Half,
        ),
    ];
    widget::choices(scene, (right, y + 16), &options);
}

/// Library: what thumbnails show, and where documents open.
fn library<I>(scene: &mut Scene<I>, y: i32, right: i32, choices: (Open, Open))
where
    I: Copy + Eq + Hash + From<Id>,
{
    pick(
        scene,
        (y, right),
        "Thumbnails",
        Id::Thumbs,
        choices.0,
    );
    pick(
        scene,
        (y + 97, right),
        "Open at",
        Id::Open,
        choices.1,
    );
}

/// Agent, as in the design (6f): the tier and the effort new questions
/// start with.
fn agent<I>(scene: &mut Scene<I>, y: i32, right: i32, asks: Params)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let tiers = [
        (Tier::Fast, "Fast"),
        (Tier::Balanced, "Balanced"),
        (Tier::Strongest, "Strongest"),
    ]
    .map(|(tier, name)| (Id::Tier(tier).into(), name, tier == asks.tier));
    label(scene, Id::Pane.into(), y, 97, "Tier");
    widget::choices(scene, (right, y + 16), &tiers);
    let efforts = [
        (Effort::Low, "Low"),
        (Effort::Medium, "Medium"),
        (Effort::High, "High"),
    ]
    .map(|(effort, name)| {
        (
            Id::Effort(effort).into(),
            name,
            effort == asks.effort,
        )
    });
    label(scene, Id::Pane.into(), y + 105, 97, "Effort");
    widget::choices(scene, (right, y + 121), &efforts);
}

/// A row choosing the first page or the last screen, at row `at.0` with
/// its chips ending at `at.1`.
fn pick<I>(
    scene: &mut Scene<I>,
    at: (i32, i32),
    name: &str,
    id: impl Fn(Open) -> Id,
    chosen: Open,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let (y, right) = at;
    label(scene, Id::Pane.into(), y, 97, name);
    let options = [
        (
            id(Open::First).into(),
            "First page",
            chosen == Open::First,
        ),
        (
            id(Open::Last).into(),
            "Last screen",
            chosen == Open::Last,
        ),
    ];
    widget::choices(scene, (right, y + 16), &options);
}

/// Power: the battery as a filled glyph with its charge and health, then
/// Restart and Power off.
fn power<I>(
    scene: &mut Scene<I>,
    y: i32,
    right: i32,
    facts: &Facts,
    system: &System,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let level = facts.battery.unwrap_or(0);
    let glyph = Area::sized(LEFT, y + 31, 150, 70);
    let paper = Look::fill(PAPER, RADIUS_L);
    scene.push(pane, glyph, paper);
    let ring = Look::ring(LINE_STRONG, STROKE_CHOSEN, RADIUS_L);
    scene.push(pane, glyph, ring);
    let width = (132 * i32::from(level) / 100).max(1);
    let fill = |color| Look::fill(color, RADIUS_S);
    let charge = Area::sized(LEFT + 9, y + 40, width, 52);
    scene.push(pane, charge, fill(FILL_LEVEL));
    let nub = Area::sized(LEFT + 151, y + 53, 8, 26);
    scene.push(pane, nub, fill(FILL_INVERSE));
    let percent = facts
        .battery
        .map_or(String::new(), |l| format!("{l}%"));
    let at = Area::sized(LEFT + 182, y + 12, 400, 68);
    widget::text(scene, pane, at, &percent, DISPLAY, TEXT_PRIMARY);
    let state = match facts.charge {
        Some(Charge::Charging) => Some("Charging".to_owned()),
        Some(Charge::Full) => Some("Charged".to_owned()),
        _ => None,
    };
    let health = system
        .health
        .map(|h| format!("health {h}%"));
    let status: Vec<String> = [state, health]
        .into_iter()
        .flatten()
        .collect();
    let at = Area::sized(LEFT + 182, y + 84, 600, 36);
    widget::text(
        scene,
        pane,
        at,
        &status.join(" · "),
        BODY,
        TEXT_SECONDARY,
    );
    let y = rule(scene, y + 140 + GAP, right) + 16;
    let restart = Id::Restart.into();
    let width = widget::pill(
        scene,
        restart,
        (LEFT, y),
        Icon::Restart,
        "Restart",
    );
    let off = Id::Shutdown.into();
    let at = (LEFT + width + 16, y);
    widget::pill(scene, off, at, Icon::Shutdown, "Power off");
}

/// About: the version and commit, facts about the tablet, and the licence.
fn about<I>(scene: &mut Scene<I>, y: i32, right: i32, system: &System)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let name = format!("Stepanova {VERSION}");
    let at = Area::sized(LEFT, y, 600, 53);
    widget::text(scene, pane, at, &name, TITLE, TEXT_PRIMARY);
    let at = Area::sized(LEFT, y + 61, 600, 36);
    widget::text(scene, pane, at, COMMIT, BODY, TEXT_SECONDARY);
    let ssh = if system.ssh { "On" } else { "Off" };
    let facts: Vec<(&str, String)> = [
        ("reMarkable", system.release.clone()),
        ("Device", system.model.map(str::to_owned)),
        (
            "Address",
            system
                .address
                .map(|a| a.to_string()),
        ),
        ("SSH", Some(ssh.to_owned())),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name, value?)))
    .collect();
    let top = y + 113 + GAP + 12;
    facts
        .iter()
        .zip((0..).map(|n| top + 48 * n))
        .for_each(|((name, value), y)| {
            let at = Area::sized(LEFT, y, 240, 36);
            widget::text(scene, pane, at, name, BODY, TEXT_SECONDARY);
            let at = Area::sized(LEFT + 240, y, right - LEFT - 240, 36);
            widget::text(scene, pane, at, value, BODY, TEXT_PRIMARY);
        });
    let rows = facts.len() as i32;
    let y = rule(scene, top + 48 * rows + GAP, right);
    label(scene, pane, y, 88, "Licences");
    let look = Look::label(LICENCE, BODY, TEXT_SECONDARY, Align::End);
    scene.push(
        pane,
        Area::sized(right - 400, y + 26, 400, 36),
        look,
    );
}

/// The light row as in quick settings, its top right at `at` plus its
/// width: the lamp switch, ten equal steps, and boost.
fn light<I>(scene: &mut Scene<I>, at: (i32, i32), lamp: Lamp)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = |part| Id::Light(part).into();
    let lamps = (Icon::LampOn, Icon::LampOff);
    widget::switch(scene, id(quick::Id::Lamp), at, lamp.on, lamps);
    (1..=quick::STEPS).for_each(|step| {
        let x = at.0 + 72 + 40 * i32::from(step - 1);
        let area = Area::sized(x, at.1 + 10, 28, 40);
        let color = match lamp.on && step <= lamp.step {
            true => FILL_LEVEL,
            false => FILL_EMPTY,
        };
        let look = Look::fill(color, RADIUS_S);
        let step = id(quick::Id::Step(step));
        scene.push(step, area, look);
        scene.target(step, area.grow(6));
    });
    let boosts = (Icon::BoostOn, Icon::Boost);
    let boost = (at.0 + 472, at.1);
    widget::switch(
        scene,
        id(quick::Id::Boost),
        boost,
        lamp.boost,
        boosts,
    );
}

/// A row's label, centred in a row `height` pixels tall at `y`.
fn label<I>(scene: &mut Scene<I>, id: I, y: i32, height: i32, name: &str)
where
    I: Copy + Eq + Hash,
{
    let at = Area::sized(LEFT, y + (height - 36) / 2, 500, 36);
    widget::text(scene, id, at, name, BODY, TEXT_PRIMARY);
}

/// A rule between groups of rows at `y`; returns where the next row starts.
fn rule<I>(scene: &mut Scene<I>, y: i32, right: i32) -> i32
where
    I: Copy + Eq + Hash + From<Id>,
{
    let area = Area::sized(LEFT, y + 24, right - LEFT, 2);
    widget::divider(scene, Id::Pane.into(), area);
    y + 50 + GAP
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::os::clock::Now;
    use crate::ui::geom::Point;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    enum Both {
        Side(sidebar::Id),
        Pane(Id),
    }

    impl From<sidebar::Id> for Both {
        fn from(id: sidebar::Id) -> Self {
            Both::Side(id)
        }
    }

    impl From<Id> for Both {
        fn from(id: Id) -> Self {
            Both::Pane(id)
        }
    }

    fn facts() -> Facts {
        Facts {
            charge: Some(Charge::Charging),
            lamp: Lamp::at(Some(0.48)),
            clock: Clock::Full,
            now: Now::default(),
            battery: Some(82),
            wifi: false,
        }
    }

    #[test]
    fn display_holds_the_light_row_and_the_clock() {
        let settings = Settings::new(Profile::default());
        let mut scene: Scene<Both> = Scene::new();
        settings.view(&mut scene, (1620, 2160), &facts());
        let hit = |x, y| scene.hit(Point::new(x, y));
        let part = |id| Some(Both::Pane(Id::Light(id)));
        assert_eq!(hit(1038, 199), part(quick::Id::Lamp));
        assert_eq!(hit(1094, 199), part(quick::Id::Step(1)));
        assert_eq!(hit(1510, 199), part(quick::Id::Boost));
        assert_eq!(hit(1552, 84), Some(Both::Pane(Id::Close)));
        let half = Some(Both::Pane(Id::Clock(Clock::Half)));
        assert_eq!(hit(1500, 335), half);
    }

    #[test]
    fn power_offers_restart_and_power_off() {
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Power);
        let mut scene: Scene<Both> = Scene::new();
        settings.view(&mut scene, (1620, 2160), &facts());
        let hit = |x, y| scene.hit(Point::new(x, y));
        assert_eq!(hit(560, 395), Some(Both::Pane(Id::Restart)));
        assert_eq!(hit(800, 395), Some(Both::Pane(Id::Shutdown)));
    }

    #[test]
    fn agent_chooses_what_new_questions_start_with() {
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Agent);
        let shows = |settings: &Settings, id: Id| {
            let mut scene: Scene<Both> = Scene::new();
            settings.view(&mut scene, (1620, 2160), &facts());
            scene
                .nodes()
                .iter()
                .any(|node| node.id == Both::Pane(id))
        };
        assert!(shows(&settings, Id::Tier(Tier::Strongest)));
        assert!(shows(&settings, Id::Effort(Effort::High)));
        let asks = Params {
            effort: Effort::High,
            tier: Tier::Strongest,
        };
        let kept = settings.ask(asks);
        assert_eq!(kept.settings.asks, asks, "kept in the profile");
        assert_eq!(settings.asks(), asks);
    }
}
