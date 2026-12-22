//! # Panes Module
//!
//! Settings: the column of groups, and on the right the chosen group's title
//! and its rows; a swipe in from the right edge leaves it. A row is a label on
//! the left and its control on the right; groups of rows are separated by thin
//! rules; read-only facts are plain text, and changes apply at once. Only rows
//! that work are shown, so a group whose features are still to come shows its
//! title alone, the Agent pane shows the server's tiers and their usage only
//! once the server has told them, and Storage shows the disk only once the
//! store has measured it.

use stepanova_core::VERSION;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Root;
use stepanova_core::profile::Clock;
use stepanova_core::profile::Docked;
use stepanova_core::profile::Hand;
use stepanova_core::profile::Lamp;
use stepanova_core::profile::Layout;
use stepanova_core::profile::Open;
use stepanova_core::profile::Preset;
use stepanova_core::profile::Profile;
use stepanova_core::profile::STEPS;
use stepanova_core::session::Effort;
use stepanova_core::session::Params;
use stepanova_core::session::Tier;
use stepanova_core::shelves::Page;
use stepanova_core::wire::TierState;

use std::hash::Hash;
use std::net::Ipv4Addr;
use std::time::Duration;

use crate::canvas::panels;
use crate::canvas::panels::Panel;
use crate::os::battery;
use crate::os::battery::Charge;
use crate::os::clock;
use crate::os::device;
use crate::overlay::editor::Listed;
use crate::overlay::editor::Rearrangement;
use crate::overlay::editor::Wardrobe;
use crate::overlay::quick;
use crate::overlay::quick::Facts;
use crate::settings::server;
use crate::settings::server::Server;
use crate::settings::sidebar;
use crate::settings::sidebar::Group;
use crate::settings::wifi;
use crate::settings::wifi::Wifi;
use crate::settings::wifi::Wish;
use crate::store::docs::Footprint;
use crate::ui::geom::Area;
use crate::ui::geom::Facing;
use crate::ui::icon::Icon;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::CAPTION;
use crate::ui::token::DISPLAY;
use crate::ui::token::FILL_EMPTY;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::FILL_LEVEL;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::RADIUS_S;
use crate::ui::token::SMALL;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::widget;

/* CONSTANTS */

const COMMIT: &str = env!("STEPANOVA_COMMIT");
const LICENCE: &str = "AGPL-3.0";
const MARGIN: i32 = 80;
pub(super) const LEFT: i32 = 520;
const TOP: i32 = 60;
const GAP: i32 = 8;
/// The width of a usage bar at its fullest.
const TRACK: i32 = 600;

/// How long the tablet may be left alone, in minutes, before it sleeps.
const IDLE: [(u16, &str); 4] = [
    (5, "5 min"),
    (20, "20 min"),
    (60, "1 h"),
    (0, "Never"),
];
/// What the passcode does and does not do.
const SECURITY: [&str; 3] = [
    "It guards the screen. Whoever can sign in to the tablet over SSH can",
    "read the notes, and remove a passcode forgotten: delete the file",
    "/home/root/.local/share/stepanova/passcode.",
];

/* ENUMERATIONS */

/// How far back the Agent pane counts usage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Period {
    /// Today.
    Today,
    /// The last seven days, today among them.
    #[default]
    Week,
    /// This month.
    Month,
}

/// The widgets of the panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A part of the light row, as in quick settings.
    Light(quick::Id),
    /// A choice of how the clock counts hours.
    Clock(Clock),
    /// A choice of whether the time zone follows where the tablet is.
    Roams(bool),
    /// A choice of whether the tablet asks for a passcode on waking.
    Guard(bool),
    /// Another passcode in place of the one there is.
    Recode,
    /// A choice of what library thumbnails show.
    Thumbs(Open),
    /// A choice of where documents open.
    Open(Open),
    /// A choice of the hand the person writes with.
    Hand(Hand),
    /// A choice of the model tier new questions start with.
    Tier(Tier),
    /// A choice of the effort new questions start with.
    Effort(Effort),
    /// A choice of how far back usage is counted.
    Period(Period),
    /// A choice of how many minutes left alone the tablet sleeps after.
    Idle(u16),
    Shutdown,
    Restart,
    /// Everything that only informs.
    Pane,
}

/* API STRUCTURES */

/// What Settings shows and remembers: with the server's tiers, the day
/// their usage was asked from, and the day it was counted from.
pub(crate) struct Settings {
    footprint: Option<Footprint>,
    server: Server,
    tiers: Vec<TierState>,
    profile: Profile,
    wifi: Wifi,
    period: Period,
    counted: u64,
    system: System,
    group: Group,
    since: u64,
}

/* STRUCTURES */

/// Facts about the tablet, read when Settings opens.
#[derive(Default)]
struct System {
    address: Option<Ipv4Addr>,
    usb: Option<Ipv4Addr>,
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
            server: Server::new(None),
            wifi: Wifi::default(),
            system: System::default(),
            period: Period::default(),
            footprint: None,
            group: Group::Display,
            tiers: Vec::new(),
            counted: 0,
            since: 0,
            profile,
        }
    }

    /// Whether the shown pane counts what waits to be sent: Server does.
    pub(crate) fn counting(&self) -> bool {
        self.group == Group::Server
    }

    /// Whether the shown pane needs the store's footprint: Storage does.
    pub(crate) fn measuring(&self) -> bool {
        self.group == Group::Storage
    }

    /// Whether the shown pane lists the Wi-Fi networks in reach: Network
    /// does.
    pub(crate) fn airing(&self) -> bool {
        self.group == Group::Network
    }

    /// The Wi-Fi part of the Network pane.
    pub(crate) fn wifi(&mut self) -> &mut Wifi {
        &mut self.wifi
    }

    /// The network the tablet is on, or Wi-Fi itself, and how it stands, in
    /// two lines, given `facts`.
    pub(crate) fn told(&self, facts: &Facts) -> (String, &'static str) {
        self.wifi
            .told(facts.link, facts.seeks)
    }

    /// Takes what the store takes of its disk, if it could tell.
    pub(crate) fn measured(&mut self, footprint: Option<Footprint>) {
        self.footprint = footprint;
    }

    /// Counts usage over `period`.
    pub(crate) fn over(&mut self, period: Period) {
        self.period = period;
    }

    /// The first day the shown pane needs usage counted from, if it shows
    /// usage: the Agent pane, from the start of its period.
    pub(crate) fn asking(&mut self) -> Option<u64> {
        let agent = self.group == Group::Agent;
        agent.then(|| {
            self.since = self.period.since(clock::today());
            self.since
        })
    }

    /// Takes what each tier is, and what it cost from day `since` on, if
    /// the pane still asks from that day; its usage is shown until the pane
    /// asks from another.
    pub(crate) fn tiers(&mut self, since: u64, tiers: Vec<TierState>) {
        if since == self.since {
            self.counted = since;
            self.tiers = tiers;
        }
    }

    /// Reads the tablet's facts afresh, as Settings opens.
    pub(crate) fn open(&mut self) {
        self.system = System::read();
    }

    /// Leaves the pane shown: what was being typed in it is dropped. Returns
    /// what that asks for, if anything.
    pub(crate) fn leave(&mut self) -> Option<Wish> {
        match self.group {
            Group::Network => return self.wifi.leave(),
            Group::Server => self.server.leave(),
            _ => {},
        }
        None
    }

    /// Shows `group`, leaving the pane that showed.
    pub(crate) fn choose(&mut self, group: Group) -> Option<Wish> {
        let left = group != self.group;
        let wish = left
            .then(|| self.leave())
            .flatten();
        self.group = group;
        wish
    }

    /// The Server pane, as `server` has it.
    pub(crate) fn serving(&mut self, server: Server) {
        self.server = server;
    }

    /// The Server pane.
    pub(crate) fn server(&mut self) -> &mut Server {
        &mut self.server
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

    /// What a document of kind `root` that wears `worn` can wear.
    pub(crate) fn wardrobe(&self, worn: Option<u16>, root: Root) -> Wardrobe {
        let uses = |id: u16| {
            let used = self.profile.uses.values();
            used.filter(|used| **used == id)
                .count()
        };
        let presets = self
            .profile
            .presets
            .iter()
            .map(|preset| Listed {
                name: preset.name.clone(),
                uses: uses(preset.id),
                id: preset.id,
            })
            .collect();
        Wardrobe {
            presets,
            worn,
            root,
        }
    }

    /// The preset `doc` wears, if not what all of its kind share.
    pub(crate) fn worn(&self, doc: DocID) -> Option<u16> {
        self.profile
            .uses
            .get(&doc)
            .copied()
    }

    /// Has `doc` wear preset `worn`, or what all of its kind share, and
    /// returns the profile to keep, unless it does already.
    pub(crate) fn dress(
        &mut self,
        doc: DocID,
        worn: Option<u16>,
    ) -> Option<Profile> {
        let uses = &mut self.profile.uses;
        let before = match worn {
            Some(id) => uses.insert(doc, id),
            None => uses.remove(&doc),
        };
        (before != worn).then(|| self.profile.clone())
    }

    /// Makes `change` to what a document of kind `root` that wears `worn`
    /// wears, and returns what it wears then, and the profile to keep.
    pub(crate) fn arrange(
        &mut self,
        worn: Option<u16>,
        root: Root,
        change: Rearrangement,
    ) -> (Option<u16>, Profile) {
        let docked = |panels: Vec<Panel>| {
            panels
                .iter()
                .map(Panel::docked)
                .collect::<Vec<Docked>>()
        };
        let Profile {
            presets,
            layouts,
            uses,
            ..
        } = &mut self.profile;
        let mut preset = presets
            .iter_mut()
            .find(|preset| Some(preset.id) == worn);
        let worn = match (change, &mut preset) {
            (Rearrangement::Wear(worn), _) => worn,
            (Rearrangement::New(panels), _) => {
                let panels = docked(panels);
                made(presets, panels)
            },
            (Rearrangement::Keep(panels), Some(preset)) => {
                preset.panels = docked(panels);
                worn
            },
            (Rearrangement::Keep(panels), None) => {
                layouts.retain(|layout| layout.root != root);
                let panels = docked(panels);
                layouts.push(Layout { panels, root });
                None
            },
            (Rearrangement::Name(name), Some(preset)) => {
                preset.name = name;
                worn
            },
            (Rearrangement::Drop, None) => {
                layouts.retain(|layout| layout.root != root);
                None
            },
            (Rearrangement::Drop, Some(_)) => {
                presets.retain(|preset| Some(preset.id) != worn);
                uses.retain(|_, used| Some(*used) != worn);
                None
            },
            (Rearrangement::Name(_), None) => None,
        };
        (worn, self.profile.clone())
    }

    /// The panels of a document of kind `root` that wears `worn`: its
    /// preset's, with what only its kind needs added if it has none, or
    /// what all of its kind share, or, if this build can read neither, what
    /// they have at first.
    pub(crate) fn panels(&self, worn: Option<u16>, root: Root) -> Vec<Panel> {
        let kept = |panels: &Vec<Docked>| -> Option<Vec<Panel>> {
            let kept: Vec<Panel> = panels
                .iter()
                .filter_map(Panel::kept)
                .collect();
            (!kept.is_empty()).then_some(kept)
        };
        let Profile {
            presets, layouts, ..
        } = &self.profile;
        let preset = presets
            .iter()
            .find(|preset| Some(preset.id) == worn)
            .and_then(|preset| kept(&preset.panels))
            .map(|panels| panels::completed(panels, root));
        let shared = layouts
            .iter()
            .find(|layout| layout.root == root)
            .and_then(|layout| kept(&layout.panels));
        preset
            .or(shared)
            .unwrap_or_else(|| panels::arranged(root))
    }

    /// Forgets what the documents `gone` wore, and returns the profile to
    /// keep if any wore a preset.
    pub(crate) fn undress(&mut self, gone: &[DocID]) -> Option<Profile> {
        let before = self.profile.uses.len();
        self.profile
            .uses
            .retain(|doc, _| !gone.contains(doc));
        let fewer = self.profile.uses.len() < before;
        fewer.then(|| self.profile.clone())
    }

    /// The hand the person writes with.
    pub(crate) fn hand(&self) -> Hand {
        self.profile.settings.hand
    }

    /// Takes `hand` as the one the person writes with, and returns the
    /// profile to keep.
    pub(crate) fn write(&mut self, hand: Hand) -> Profile {
        self.profile.settings.hand = hand;
        self.profile.clone()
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

    /// The front light, as the person set it.
    pub(crate) fn lamp(&self) -> Lamp {
        self.profile.settings.lamp
    }

    /// Takes `lamp` as how the person set the front light, and returns the
    /// profile to keep.
    pub(crate) fn light(&mut self, lamp: Lamp) -> Profile {
        self.profile.settings.lamp = lamp;
        self.profile.clone()
    }

    /// The way the screen is locked to, if it is.
    pub(crate) fn locked(&self) -> Option<Facing> {
        let turns = self.profile.settings.locked?;
        Facing::ALL
            .get(usize::from(turns))
            .copied()
    }

    /// Locks the screen the way `turn` has it, or has it follow the way the
    /// tablet is held, and returns the profile to keep.
    pub(crate) fn lock(&mut self, turn: Option<Facing>) -> Profile {
        self.profile.settings.locked = turn.map(|turn| turn as u8);
        self.profile.clone()
    }

    /// Takes `pages` as the library's, as the person divided them, and
    /// returns the profile to keep.
    pub(crate) fn shelve(&mut self, pages: Vec<Page>) -> Profile {
        self.profile.pages = pages;
        self.profile.clone()
    }

    /// How long the tablet may be left alone before it sleeps, unless it
    /// never does.
    pub(crate) fn idles(&self) -> Option<Duration> {
        let minutes = u64::from(self.profile.settings.idle);
        (minutes > 0).then(|| Duration::from_secs(60 * minutes))
    }

    /// Takes how many minutes the tablet may be left alone before it
    /// sleeps, 0 for always, and returns the profile to keep.
    pub(crate) fn idle(&mut self, minutes: u16) -> Profile {
        self.profile.settings.idle = minutes;
        self.profile.clone()
    }

    /// Whether the time zone follows where the tablet is.
    pub(crate) fn roams(&self) -> bool {
        self.profile.settings.roams
    }

    /// Has the time zone follow where the tablet is, or stay as it is, and
    /// returns the profile to keep.
    pub(crate) fn roam(&mut self, roams: bool) -> Profile {
        self.profile.settings.roams = roams;
        self.profile.clone()
    }

    /// Takes `zone` as the time zone the tablet is in, and returns the
    /// profile to keep, if that is news.
    pub(crate) fn zoned(&mut self, zone: String) -> Option<Profile> {
        if self.profile.zone == zone {
            return None;
        }
        self.profile.zone = zone;
        Some(self.profile.clone())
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
        I: Copy
            + Eq
            + Hash
            + From<Id>
            + From<sidebar::Id>
            + From<server::Id>
            + From<wifi::Id>,
    {
        sidebar::view(scene, size, self.group);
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
            Group::Display => {
                display(scene, (y, right), facts, &self.profile);
            },
            Group::Library => {
                let choices = (self.thumbs(), self.opens());
                library(scene, y, right, choices);
            },
            Group::Power => {
                let idle = self.profile.settings.idle;
                power(scene, (y, right), facts, (&self.system, idle));
            },
            Group::Input => input(scene, y, right, self.hand()),
            Group::Agent => agent(scene, y, right, self),
            Group::Security => security(scene, (y, right), facts.guarded),
            Group::Storage => storage(scene, y, right, self.footprint),
            Group::Network => {
                let link = (facts.link, facts.seeks);
                self.wifi
                    .view(scene, (y, right), size, link);
                if !self.wifi.types() {
                    let y = size.1 - wifi::FOOT;
                    network(scene, (y, right), &self.system);
                }
            },
            Group::About => about(scene, y, right, &self.system),
            Group::Server => self
                .server
                .view(scene, (y, right), size),
        }
    }
}

impl Period {
    /// The first day it counts, from `today`, both in days since 1970 (UTC),
    /// as the server counts usage.
    fn since(self, today: u64) -> u64 {
        match self {
            Period::Month => today - u64::from(clock::date(today) - 1),
            Period::Week => today.saturating_sub(6),
            Period::Today => today,
        }
    }
}

impl System {
    fn read() -> Self {
        Self {
            release: device::release(),
            address: device::address(),
            usb: device::usb(),
            health: battery::health(),
            model: device::model(),
            ssh: device::ssh(),
        }
    }
}

/* Utilities for view */

/// Display: the light row, then the clock.
fn display<I>(
    scene: &mut Scene<I>,
    (y, right): (i32, i32),
    facts: &Facts,
    profile: &Profile,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    label(scene, pane, y, 92, "Light");
    light(scene, (right - 532, y + 16), facts.lamp);
    let y = rule(scene, Id::Pane.into(), (y + 92 + GAP, right)) + GAP;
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
    let y = y + 97;
    label(scene, pane, y, 97, "Time zone");
    let city = profile
        .zone
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .replace('_', " ");
    let at = Area::sized(LEFT + 200, y + (97 - 36) / 2, 420, 36);
    widget::text(scene, pane, at, &city, BODY, TEXT_SECONDARY);
    let roams = profile.settings.roams;
    let options = [
        (Id::Roams(true).into(), "Automatic", roams),
        (Id::Roams(false).into(), "Fixed", !roams),
    ];
    widget::choices(scene, (right, y + 16), &options);
}

/// Security: whether the tablet asks for a passcode on waking, the way to
/// another, and what it does not do.
fn security<I>(scene: &mut Scene<I>, (y, right): (i32, i32), guarded: bool)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    label(scene, pane, y, 97, "Passcode on waking");
    let options = [
        (Id::Guard(true).into(), "On", guarded),
        (Id::Guard(false).into(), "Off", !guarded),
    ];
    widget::choices(scene, (right, y + 16), &options);
    let y = y + 97;
    if guarded {
        let x = right - widget::breadth("Change");
        label(scene, pane, y, 97, "Passcode");
        widget::button(scene, Id::Recode.into(), (x, y + 16), "Change");
    }
    let y = rule(
        scene,
        pane,
        (y + if guarded { 97 } else { 0 }, right),
    );
    SECURITY
        .iter()
        .zip(0..)
        .for_each(|(line, n)| {
            let at = Area::sized(LEFT, y + 24 + 38 * n, right - LEFT, 31);
            widget::text(scene, pane, at, line, CAPTION, TEXT_SECONDARY);
        });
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
/// start with; then, once the server has told them, its tiers, each with
/// a dot filled while it answers, and their usage over a chosen period.
fn agent<I>(scene: &mut Scene<I>, y: i32, right: i32, settings: &Settings)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let asks = settings.asks();
    let tiers = Tier::ALL.map(|tier| {
        let chosen = tier == asks.tier;
        (Id::Tier(tier).into(), tier.name(), chosen)
    });
    label(scene, pane, y, 97, "Tier");
    widget::choices(scene, (right, y + 16), &tiers);
    let efforts = Effort::ALL.map(|effort| {
        let chosen = effort == asks.effort;
        (Id::Effort(effort).into(), effort.name(), chosen)
    });
    label(scene, pane, y + 105, 97, "Effort");
    widget::choices(scene, (right, y + 121), &efforts);
    if settings.tiers.is_empty() {
        return;
    }
    let top = rule(scene, Id::Pane.into(), (y + 202 + GAP, right)) + GAP;
    let rows = (0..).map(|n| top + 68 * n);
    settings
        .tiers
        .iter()
        .zip(rows)
        .for_each(|(tier, y)| {
            widget::dot(scene, pane, (LEFT, y + 26), tier.up);
            let at = Area::sized(LEFT + 32, y + 16, 400, 36);
            let name = tier.tier.name();
            widget::text(scene, pane, at, name, BODY, TEXT_PRIMARY);
            let model = &tier.model;
            let look = Look::label(model, BODY, TEXT_SECONDARY, Align::End);
            scene.push(
                pane,
                Area::sized(right - 500, y + 16, 500, 36),
                look,
            );
        });
    let count = settings.tiers.len() as i32;
    let y = rule(
        scene,
        Id::Pane.into(),
        (top + 68 * count + GAP, right),
    ) + GAP;
    let periods = [
        (Period::Today, "Today"),
        (Period::Week, "7 days"),
        (Period::Month, "Month"),
    ]
    .map(|(period, name)| {
        let chosen = period == settings.period;
        (Id::Period(period).into(), name, chosen)
    });
    label(scene, pane, y, 97, "Usage");
    widget::choices(scene, (right, y + 16), &periods);
    if settings.counted == settings.since {
        usage(scene, y + 97 + GAP + 12, &settings.tiers);
    }
}

/// A bar for each of `tiers` from `y` down, as long as its usage is to
/// the most any of them used, with the tokens after it.
fn usage<I>(scene: &mut Scene<I>, y: i32, tiers: &[TierState])
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let most = tiers
        .iter()
        .map(|tier| tier.tokens)
        .max()
        .unwrap_or(0)
        .max(1);
    let rows = (0..).map(|n| y + 52 * n);
    tiers
        .iter()
        .zip(rows)
        .for_each(|(tier, y)| {
            let at = Area::sized(LEFT, y, 200, 36);
            let name = tier.tier.name();
            widget::text(scene, pane, at, name, BODY, TEXT_PRIMARY);
            let track = Area::sized(LEFT + 224, y + 7, TRACK, 22);
            scene.push(pane, track, Look::fill(FILL_EMPTY, 11.0));
            let width = (TRACK as u64 * tier.tokens / most) as i32;
            if tier.tokens > 0 {
                let bar = Area::sized(LEFT + 224, y + 7, width.max(22), 22);
                scene.push(pane, bar, Look::fill(FILL_LEVEL, 11.0));
            }
            let at = Area::sized(LEFT + 848, y, 200, 36);
            let tokens = &amount(tier.tokens);
            widget::text(scene, pane, at, tokens, BODY, TEXT_SECONDARY);
        });
}

/// Storage, as in the design (6i): the disk's used space of its size, then
/// a bar across the disk with what the documents take, and its legend.
fn storage<I>(
    scene: &mut Scene<I>,
    y: i32,
    right: i32,
    footprint: Option<Footprint>,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let Some(Footprint { documents, disk }) = footprint else {
        return;
    };
    let pane = Id::Pane.into();
    let used = volume(disk.used);
    let width = widget::measure(&used, DISPLAY);
    let at = Area::sized(LEFT, y + 8, width, 68);
    widget::text(scene, pane, at, &used, DISPLAY, TEXT_PRIMARY);
    let of = format!("of {}", volume(disk.size));
    let at = Area::sized(LEFT + width + 16, y + 33, 400, 36);
    widget::text(scene, pane, at, &of, BODY, TEXT_SECONDARY);
    let whole = u64::try_from(right - LEFT).unwrap_or(0);
    let filled = (whole * documents / disk.size.max(1)) as i32;
    widget::meter(scene, pane, (LEFT, y + 92, right - LEFT), filled);
    let swatch = Area::sized(LEFT, y + 143, 20, 20);
    scene.push(pane, swatch, Look::fill(FILL_LEVEL, 5.0));
    let name = "Documents";
    let at = Area::sized(LEFT + 32, y + 138, 300, 31);
    widget::text(scene, pane, at, name, SMALL, TEXT_PRIMARY);
    let x = LEFT + 44 + widget::measure(name, SMALL);
    let at = Area::sized(x, y + 138, 300, 31);
    let taken = &volume(documents);
    widget::text(scene, pane, at, taken, SMALL, TEXT_SECONDARY);
}

/// `bytes` as Storage labels them: "8.4 GB", "340 MB", "12 kB", or "900 B".
fn volume(bytes: u64) -> String {
    match bytes {
        1_000_000_000.. => format!("{:.1} GB", bytes as f64 / 1e9),
        1_000_000.. => format!("{} MB", bytes / 1_000_000),
        1_000.. => format!("{} kB", bytes / 1_000),
        _ => format!("{bytes} B"),
    }
}

/// `tokens` as the usage bars label them: "1.2 M", "40 k", or "900".
fn amount(tokens: u64) -> String {
    match tokens {
        100_000.. => format!("{:.1} M", tokens as f64 / 1e6),
        1_000.. => format!("{} k", tokens / 1_000),
        _ => tokens.to_string(),
    }
}

/// A row choosing the first page or the last screen, at row `at.0` with
/// its chips ending at `at.1`.
/// The Input pane: the hand the person writes with, from `y` down to
/// `right`; panels and menus keep to the other side.
fn input<I>(scene: &mut Scene<I>, y: i32, right: i32, hand: Hand)
where
    I: Copy + Eq + Hash + From<Id>,
{
    label(scene, Id::Pane.into(), y, 97, "Hand");
    let options = [
        (
            Id::Hand(Hand::Right).into(),
            "Right",
            hand == Hand::Right,
        ),
        (
            Id::Hand(Hand::Left).into(),
            "Left",
            hand == Hand::Left,
        ),
    ];
    widget::choices(scene, (right, y + 16), &options);
}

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
    (y, right): (i32, i32),
    facts: &Facts,
    (system, idle): (&System, u16),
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
    let y = rule(scene, pane, (y + 140 + GAP, right)) + GAP;
    label(scene, pane, y, 97, "Sleep when left alone");
    let options = IDLE.map(|(minutes, name)| {
        (Id::Idle(minutes).into(), name, minutes == idle)
    });
    widget::choices(scene, (right, y + 16), &options);
    let y = rule(scene, pane, (y + 97 + GAP, right)) + GAP + 16;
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
    let facts = [
        ("reMarkable", system.release.clone()),
        ("Device", system.model.map(str::to_owned)),
        (
            "Address",
            system
                .address
                .map(|a| a.to_string()),
        ),
        ("SSH", Some(ssh.to_owned())),
    ];
    let end = listing(scene, (y + 113 + GAP + 12, right), &facts);
    let y = rule(scene, Id::Pane.into(), (end + GAP, right)) + GAP;
    label(scene, pane, y, 88, "Licences");
    let look = Look::label(LICENCE, BODY, TEXT_SECONDARY, Align::End);
    scene.push(
        pane,
        Area::sized(right - 400, y + 26, 400, 36),
        look,
    );
}

/// The rest of Network: the Wi-Fi and USB addresses, and whether SSH is
/// served.
fn network<I>(scene: &mut Scene<I>, (y, right): (i32, i32), system: &System)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let ssh = if system.ssh { "On" } else { "Off" };
    let facts = [
        (
            "Wi-Fi",
            system
                .address
                .map(|a| a.to_string()),
        ),
        ("USB", system.usb.map(|a| a.to_string())),
        ("SSH", Some(ssh.to_owned())),
    ];
    widget::divider(scene, pane, Area::sized(LEFT, y, right - LEFT, 2));
    let shown = facts
        .into_iter()
        .filter_map(|(name, value)| Some((name, value?)));
    shown
        .zip(0..)
        .for_each(|((name, value), n)| {
            let (x, y) = (LEFT + 360 * n, y + 36);
            let at = Area::sized(x, y, 80, 36);
            widget::text(scene, pane, at, name, BODY, TEXT_SECONDARY);
            let at = Area::sized(x + 90, y, 260, 36);
            widget::text(scene, pane, at, &value, BODY, TEXT_PRIMARY);
        });
}

/// Rows from `top`, each a fact's name in grey and its value, those with
/// no value left out, the values ending at `right`. Returns where they end.
fn listing<I>(
    scene: &mut Scene<I>,
    (top, right): (i32, i32),
    facts: &[(&str, Option<String>)],
) -> i32
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let rows = (0..).map(|n| top + 48 * n);
    let shown = facts
        .iter()
        .filter_map(|(name, value)| Some((name, value.as_ref()?)));
    shown
        .zip(rows)
        .fold(top, |_, ((name, value), y)| {
            let at = Area::sized(LEFT, y, 240, 36);
            widget::text(scene, pane, at, name, BODY, TEXT_SECONDARY);
            let at = Area::sized(LEFT + 240, y, right - LEFT - 240, 36);
            widget::text(scene, pane, at, value, BODY, TEXT_PRIMARY);
            y + 48
        })
}

/// The light row as in quick settings, its top right at `at` plus its
/// width: the lamp switch, ten equal steps, and boost.
fn light<I>(scene: &mut Scene<I>, at: (i32, i32), lamp: Lamp)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let id = |part| Id::Light(part).into();
    let lamps = (Icon::LampOn, Icon::LampOff);
    widget::switch(
        scene,
        id(quick::Id::Lamp),
        at,
        lamp.shines(),
        lamps,
    );
    (1..=STEPS).for_each(|step| {
        let x = at.0 + 72 + 40 * i32::from(step - 1);
        let area = Area::sized(x, at.1 + 10, 28, 40);
        let color = match lamp.lights(step) {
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

/// A rule across a pane at `y`, up to `right`, as widget `id`; where what
/// follows starts.
pub(super) fn rule<I>(
    scene: &mut Scene<I>,
    id: I,
    (y, right): (i32, i32),
) -> i32
where
    I: Copy + Eq + Hash,
{
    let area = Area::sized(LEFT, y + 24, right - LEFT, 2);
    widget::divider(scene, id, area);
    y + 50
}

/// Adds a preset of `panels` to `presets`, under the first id and the
/// first name "Preset N" no other has; its id, if there is one left.
fn made(presets: &mut Vec<Preset>, panels: Vec<Docked>) -> Option<u16> {
    let id = (1..=u16::MAX).find(|id| {
        presets
            .iter()
            .all(|preset| preset.id != *id)
    })?;
    let name = (1..)
        .map(|n| format!("Preset {n}"))
        .find(|name| {
            presets
                .iter()
                .all(|preset| preset.name != *name)
        })?;
    presets.push(Preset { panels, name, id });
    Some(id)
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::app::Id as Both;

    use crate::os::clock::Now;
    use crate::os::device::Disk;
    use crate::os::network::Link;
    use crate::ui::geom::Point;

    fn facts() -> Facts {
        Facts {
            charge: Some(Charge::Charging),
            lamp: Lamp::default(),
            guarded: false,
            locked: false,
            clock: Clock::Full,
            now: Now::default(),
            battery: Some(82),
            link: Link::Offline,
            seeks: false,
        }
    }

    #[test]
    fn keyboard_gaps_do_not_exit() {
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Server);
        settings
            .server()
            .tap(server::Id::Address(1));
        let mut scene: Scene<Both> = Scene::new();
        settings.view(&mut scene, (1620, 2160), &facts());
        let exit = Some(Both::Sidebar(sidebar::Id::Exit));
        let hit = |x, y| scene.hit(Point::new(x, y));
        assert_ne!(hit(100, 2018), exit, "between the period and 123");
        assert_ne!(hit(256, 2040), exit, "between 123 and the colon");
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
        let stays = Some(Both::Pane(Id::Roams(false)));
        assert_eq!(hit(1500, 432), stays);
        let half = Some(Both::Pane(Id::Clock(Clock::Half)));
        assert_eq!(hit(1500, 335), half);
    }

    #[test]
    fn power_offers_restart_and_power_off() {
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Power);
        let mut scene: Scene<Both> = Scene::new();
        settings.view(&mut scene, (1620, 2160), &facts());
        let find = |id| {
            scene
                .find(Both::Pane(id))
                .is_some()
        };
        assert!(find(Id::Restart) && find(Id::Shutdown));
        assert!(find(Id::Idle(20)) && find(Id::Idle(0)));
        assert_eq!(settings.idles(), Some(Duration::from_secs(1200)));
        settings.idle(0);
        assert_eq!(settings.idles(), None, "never");
    }

    #[test]
    fn storage_shows_the_disk_once_measured() {
        assert_eq!(volume(46_300_000_000), "46.3 GB");
        assert_eq!(volume(340_000_000), "340 MB");
        assert_eq!(volume(12_500), "12 kB");
        assert_eq!(volume(900), "900 B");
        let mut settings = Settings::new(Profile::default());
        assert!(
            !settings.measuring(),
            "Display needs no footprint"
        );
        settings.choose(Group::Storage);
        assert!(settings.measuring());
        let drawn = |settings: &Settings| {
            let mut scene: Scene<Both> = Scene::new();
            settings.view(&mut scene, (1620, 2160), &facts());
            scene.nodes().len()
        };
        let bare = drawn(&settings);
        let disk = Disk {
            size: 46_300_000_000,
            used: 8_400_000_000,
        };
        let documents = 6_100_000_000;
        settings.measured(Some(Footprint { documents, disk }));
        assert!(
            drawn(&settings) > bare,
            "the disk, its bar and legend"
        );
    }

    #[test]
    fn usage_counts_from_the_start_of_its_period() {
        assert_eq!(Period::Today.since(20_000), 20_000);
        assert_eq!(Period::Week.since(20_000), 19_994);
        assert_eq!(Period::Month.since(20_000), 19_997, "1 Oct 2024");
        assert_eq!(Period::Month.since(20_454), 20_454, "1 Jan 2026");
        assert_eq!(amount(1_234_567), "1.2 M");
        assert_eq!(amount(400_000), "0.4 M");
        assert_eq!(amount(40_500), "40 k");
        assert_eq!(amount(900), "900");
    }

    #[test]
    fn the_agent_pane_shows_tiers_and_usage_once_the_server_tells() {
        let mut settings = Settings::new(Profile::default());
        assert_eq!(settings.asking(), None, "Display counts no usage");
        settings.choose(Group::Agent);
        let since = settings.asking().unwrap();
        let drawn = |settings: &Settings| {
            let mut scene: Scene<Both> = Scene::new();
            settings.view(&mut scene, (1620, 2160), &facts());
            let month = Both::Pane(Id::Period(Period::Month));
            let nodes = scene.nodes();
            (
                nodes
                    .iter()
                    .any(|node| node.id == month),
                nodes.len(),
            )
        };
        let (periods, bare) = drawn(&settings);
        assert!(!periods, "nothing told yet");
        let tiers: Vec<TierState> = Tier::ALL
            .into_iter()
            .map(|tier| TierState {
                model: format!("model-{}", tier.name()),
                tokens: 1000 * tier.byte(),
                up: tier != Tier::Fast,
                tier,
            })
            .collect();
        settings.tiers(since - 1, tiers.clone());
        assert_eq!(
            drawn(&settings),
            (false, bare),
            "another period's"
        );
        settings.tiers(since, tiers.clone());
        let (periods, counted) = drawn(&settings);
        assert!(
            periods && counted > bare,
            "the tiers, chips and bars"
        );
        settings.tiers(since + 1, Vec::new());
        assert_eq!(drawn(&settings), (true, counted), "kept");
        settings.over(Period::Today);
        assert_eq!(settings.asking(), Some(since + 6));
        let (_, waiting) = drawn(&settings);
        assert!(waiting < counted, "no bars until told");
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
