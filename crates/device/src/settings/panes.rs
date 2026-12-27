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

use derive_more::From;
use stepanova_core::VERSION;
use stepanova_core::config::Part;
use stepanova_core::config::Piece;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::meta::Home;
use stepanova_core::meta::Root;
use stepanova_core::profile::Docked;
use stepanova_core::profile::Lamp;
use stepanova_core::profile::Preset;
use stepanova_core::profile::Profile;
use stepanova_core::profile::STEPS;
use stepanova_core::routine::Routine;
use stepanova_core::routine::city;
use stepanova_core::spaces::HOME;
use stepanova_core::wire::AgentState;
use stepanova_core::wire::Erased;
use stepanova_ui::geom::Area;
use stepanova_ui::geom::Facing;
use stepanova_ui::icon::Icon;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::DISPLAY;
use stepanova_ui::token::FILL_EMPTY;
use stepanova_ui::token::FILL_INVERSE;
use stepanova_ui::token::FILL_LEVEL;
use stepanova_ui::token::HEADING;
use stepanova_ui::token::LINE_STRONG;
use stepanova_ui::token::PAPER;
use stepanova_ui::token::RADIUS_L;
use stepanova_ui::token::RADIUS_S;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::STROKE_CHOSEN;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::TITLE;
use stepanova_ui::token::Type;
use stepanova_ui::widget;

use std::hash::Hash;
use std::net::Ipv4Addr;
use std::time::Duration;

use crate::canvas::panels;
use crate::canvas::panels::Panel;
use crate::os::battery;
use crate::os::battery::Charge;
use crate::os::device;
use crate::os::device::Disk;
use crate::os::network::Link;
use crate::os::wifi::Errand;
use crate::overlay::editor::Listed;
use crate::overlay::editor::Rearrangement;
use crate::overlay::editor::Wardrobe;
use crate::overlay::quick;
use crate::overlay::quick::Facts;
use crate::pair::Door;
use crate::settings::agent;
use crate::settings::agent::Period;
use crate::settings::attic;
use crate::settings::attic::Attic;
use crate::settings::history;
use crate::settings::history::History;
use crate::settings::jobs::Job;
use crate::settings::jobs::Spot;
use crate::settings::libraries;
use crate::settings::libraries::Here;
use crate::settings::libraries::Rack;
use crate::settings::pairing::Steps;
use crate::settings::server;
use crate::settings::server::Server;
use crate::settings::server::Shown;
use crate::settings::sidebar;
use crate::settings::sidebar::Group;
use crate::settings::wifi;
use crate::settings::wifi::Wifi;
use crate::store::docs::Footprint;

/* CONSTANTS */

const COMMIT: &str = env!("STEPANOVA_COMMIT");
const LICENCE: &str = "AGPL-3.0";
const MARGIN: i32 = 80;
pub(super) const LEFT: i32 = 520;
const TOP: i32 = 60;
const GAP: i32 = 8;
/// The height of a row of choices.
pub(super) const CHOICES: i32 = 97;
/// How wide a tick is.
const TICK: i32 = 40;
/// How far apart what a legend names is.
const APART: i32 = 48;
/// Where the choice of what Storage shows is, beside its title.
const SIDES: i32 = 74;
/// The height of a row of a list, two lines tall: a document to unload, a
/// scheduled job, a version.
pub(super) const ROW: i32 = 108;
/* ENUMERATIONS */

/// The widgets of Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, From)]
pub(crate) enum Id {
    #[from]
    Sidebar(sidebar::Id),
    #[from]
    History(history::Id),
    #[from]
    Server(server::Id),
    #[from]
    Wifi(wifi::Id),
    #[from]
    Rack(libraries::Id),
    #[from]
    Attic(attic::Id),
    /// A part of the light row, as in quick settings.
    Light(quick::Id),
    /// What a setting may be, by its place among the choices of its part.
    Set(Part, u8),
    /// A choice of whether the time zone follows where the tablet is.
    Roams(bool),
    /// A choice of whether the tablet asks for a passcode on waking.
    Guard(bool),
    /// Another passcode in place of the one there is.
    Recode,
    /// A choice of how far back what was spent is counted.
    Period(Period),
    /// A page of the scheduled jobs.
    Jobs(usize),
    /// A page of what the scheduled job shown asks.
    Asks(usize),
    /// Shows a scheduled job by itself.
    Job(u16),
    /// Opens the session of a scheduled job.
    Session(u16),
    /// A choice of whether a scheduled job runs, for this tablet.
    Runs(u16, bool),
    /// Deletes a scheduled job.
    Bin(u16),
    /// Has the scheduled job deleted last come back.
    Undo,
    /// Unloads a document.
    Unload(DocID),
    /// Has a document unloaded come back.
    Recall(DocID),
    /// Leaves a scheduled job, back to all of the pane.
    Whole,
    Shutdown,
    Restart,
    /// Everything that only informs.
    Pane,
}

/// What a pane, left or tapped, asks of the app.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Wish {
    /// To let go of what the server holds for good.
    Erase(Vec<Erased>),
    /// Something of the network service.
    Ask(Errand),
    /// To turn the radio on, or off.
    Radio(bool),
}

/* API STRUCTURES */

/// What Settings shows and remembers: with what answers questions on the
/// server, once it has told.
pub(crate) struct Settings {
    pub(crate) footprint: Option<Footprint>,
    /// What Storage suggests to unload, with the bytes that would free.
    pub(crate) spare: Vec<(DocID, u64)>,
    pub(crate) server: Server,
    pub(crate) agent: Option<AgentState>,
    pub(crate) profile: Profile,
    pub(crate) history: History,
    /// What Storage shows of the server.
    pub(crate) attic: Attic,
    pub(crate) wifi: Wifi,
    pub(crate) rack: Rack,
    pub(crate) period: Period,
    /// Where the person is among the scheduled jobs.
    pub(crate) spot: Spot,
    system: System,
    pub(crate) group: Group,
}

/// A document Storage suggests to unload: what it is, and the bytes that
/// would free.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Idle {
    pub(crate) title: String,
    pub(crate) facts: String,
    pub(crate) home: Home,
    pub(crate) freed: u64,
    pub(crate) doc: DocID,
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
            history: History::default(),
            attic: Attic::default(),
            wifi: Wifi::default(),
            rack: Rack::default(),
            system: System::default(),
            period: Period::default(),
            footprint: None,
            spare: Vec::new(),
            spot: Spot::default(),
            group: Group::Display,
            agent: None,
            profile: Self::known(profile),
        }
    }

    /// `profile`, its arrangements brought up to the panel items this build
    /// has.
    pub(crate) fn known(mut profile: Profile) -> Profile {
        let knew = profile.knows;
        profile
            .layouts
            .iter_mut()
            .for_each(|layout| {
                let kept = layout.panels.iter();
                let panels = kept
                    .filter_map(Panel::kept)
                    .collect();
                layout.panels = panels::caught(panels, layout.root, knew)
                    .iter()
                    .map(Panel::docked)
                    .collect();
            });
        profile.knows = knew.max(panels::NEWEST);
        profile
    }

    /// The steps that pair as `door` says, asked for in `library`, while they
    /// are there.
    pub(crate) fn steps(
        &mut self,
        door: Door,
        library: DeviceID,
    ) -> Option<&mut Steps> {
        if door == Door::New {
            return self.rack.steps.as_mut();
        }
        match self.rack.lists(library) {
            false => Some(&mut self.server.steps),
            true => self
                .rack
                .chosen()
                .filter(|(id, _)| *id == library)
                .map(|(_, server)| &mut server.steps),
        }
    }

    /// The network the tablet is on, or Wi-Fi itself, and how it stands, in
    /// two lines, given `facts`.
    pub(crate) fn told(&self, facts: &Facts) -> (String, &'static str) {
        self.wifi
            .told(facts.link, facts.seeks)
    }

    /// Reads the tablet's facts afresh, as Settings opens.
    pub(crate) fn open(&mut self) {
        self.system = System::read();
    }

    /// Leaves the pane shown: what was being typed in it, or asked, is
    /// dropped. Returns what that asks for, if anything.
    pub(crate) fn leave(&mut self) -> Option<Wish> {
        self.spot.gone = None;
        match self.group {
            Group::Storage => {
                let gone = self.attic.leave();
                return (!gone.is_empty()).then_some(Wish::Erase(gone));
            },
            Group::Network => return self.wifi.leave(),
            Group::Library => {
                self.server.leave();
                self.rack.leave();
            },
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
        self.spot.shown = None;
        self.group = group;
        wish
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

    /// The preset `doc` wears, if not what all of its kind share, as when
    /// the preset is gone.
    pub(crate) fn worn(&self, doc: DocID) -> Option<u16> {
        let worn = *self.profile.uses.get(&doc)?;
        self.has(worn).then_some(worn)
    }

    /// Whether there is a preset `id`.
    pub(crate) fn has(&self, id: u16) -> bool {
        self.profile.preset(id).is_some()
    }

    /// Has `doc` wear preset `worn`, or what all of its kind share; whether
    /// that is news.
    pub(crate) fn dress(&mut self, doc: DocID, worn: Option<u16>) -> bool {
        if self.worn(doc) == worn {
            return false;
        }
        match worn {
            Some(id) => self.profile.uses.insert(doc, id),
            None => self.profile.uses.remove(&doc),
        };
        true
    }

    /// Makes `change` to what a document of kind `root` that wears `worn`
    /// wears, and returns what it wears then.
    pub(crate) fn arrange(
        &mut self,
        worn: Option<u16>,
        root: Root,
        change: Rearrangement,
    ) -> Option<u16> {
        let docked = |panels: Vec<Panel>| {
            panels
                .iter()
                .map(Panel::docked)
                .collect::<Vec<Docked>>()
        };
        let profile = &mut self.profile;
        let preset = worn
            .and_then(|id| profile.preset(id))
            .cloned();
        let piece = match (change, preset) {
            (Rearrangement::Wear(worn), _) => return worn,
            (Rearrangement::New(panels), _) => {
                return made(profile, docked(panels));
            },
            (Rearrangement::Name(_), None) => return None,
            (Rearrangement::Keep(panels), None) => {
                Piece::Layout(root, Some(docked(panels)))
            },
            (Rearrangement::Drop, None) => Piece::Layout(root, None),
            (Rearrangement::Keep(panels), Some(preset)) => {
                let panels = docked(panels);
                Piece::Preset(preset.id, Some(Preset { panels, ..preset }))
            },
            (Rearrangement::Name(name), Some(preset)) => {
                Piece::Preset(preset.id, Some(Preset { name, ..preset }))
            },
            (Rearrangement::Drop, Some(preset)) => {
                profile
                    .uses
                    .retain(|_, used| *used != preset.id);
                Piece::Preset(preset.id, None)
            },
        };
        let wears = match &piece {
            Piece::Preset(id, Some(_)) => Some(*id),
            _ => None,
        };
        profile.put(piece);
        wears
    }

    /// The panels of a document of kind `root` that wears `worn`: its
    /// preset's, with what only its kind needs added if it has none, or
    /// what all of its kind share, or, if this build can read neither, what
    /// they have at first.
    pub(crate) fn panels(&self, worn: Option<u16>, root: Root) -> Vec<Panel> {
        let kept = |panels: &[Docked]| -> Option<Vec<Panel>> {
            let kept: Vec<Panel> = panels
                .iter()
                .filter_map(Panel::kept)
                .collect();
            (!kept.is_empty()).then_some(kept)
        };
        let preset = worn
            .and_then(|id| self.profile.preset(id))
            .and_then(|preset| kept(&preset.panels))
            .map(|panels| panels::completed(panels, root));
        let shared = self
            .profile
            .panels(root)
            .and_then(kept);
        preset
            .or(shared)
            .unwrap_or_else(|| panels::arranged(root))
    }

    /// Forgets what the documents `gone` wore; whether any wore a preset.
    pub(crate) fn undress(&mut self, gone: &[DocID]) -> bool {
        let before = self.profile.uses.len();
        self.profile
            .uses
            .retain(|doc, _| !gone.contains(doc));
        self.profile.uses.len() < before
    }

    /// The way the screen is locked to, if it is.
    pub(crate) fn locked(&self) -> Option<Facing> {
        let turns = self.profile.settings.locked?;
        Facing::ALL
            .get(usize::from(turns))
            .copied()
    }

    /// How long the tablet may be left alone before it sleeps, unless it
    /// never does.
    pub(crate) fn idles(&self) -> Option<Duration> {
        let minutes = u64::from(self.profile.settings.idle);
        (minutes > 0).then(|| Duration::from_secs(60 * minutes))
    }

    /// The scheduled jobs, as the tablet `device` lists them, `name` telling
    /// what each session in the library is called, with the one deleted last
    /// in its place.
    pub(crate) fn jobs(
        &self,
        device: Option<DeviceID>,
        name: impl Fn(DocID) -> Option<String>,
    ) -> Vec<Job> {
        let on = (device, self.profile.settings.clock);
        let mut all: Vec<&Routine> = self
            .profile
            .routines
            .iter()
            .chain(self.spot.gone.as_ref())
            .collect();
        all.sort_by_key(|routine| routine.id);
        all.dedup_by_key(|routine| routine.id);
        all.into_iter()
            .map(|routine| {
                let gone = self
                    .profile
                    .routine(routine.id)
                    .is_none();
                Job::new(routine, on, name(routine.session)).left(gone)
            })
            .collect()
    }

    /// Has scheduled job `id` run for the tablet `on`, or for none.
    pub(crate) fn run(&mut self, id: u16, on: Option<DeviceID>) {
        self.profile
            .routines
            .iter_mut()
            .filter(|routine| routine.id == id)
            .for_each(|routine| routine.on = on);
    }

    /// Adds Settings on a `size` screen, listing the scheduled `jobs`, and
    /// what may be unloaded as `idle`.
    pub(crate) fn view(
        &self,
        scene: &mut Scene<Id>,
        size: (i32, i32),
        (facts, jobs, idle): (&Facts, &[Job], &[Idle]),
    ) {
        scene.nest(|scene| sidebar::view(scene, size, self.group));
        let right = size.0 - MARGIN;
        let pane = Id::Pane;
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
            Group::Library => self.library(scene, (y, right), size),
            Group::Power => {
                let of = (&self.system, &self.profile);
                power(scene, (y, right), facts, of);
            },
            Group::Input => {
                setting(scene, (y, right), &self.profile, Part::Hand);
            },
            Group::Agent => {
                let told = (self.agent.as_ref(), self.period);
                let room = ((y, size.1 - MARGIN / 2), right);
                let jobs = (jobs, &self.spot);
                agent::view(scene, room, &self.profile, told, jobs);
            },
            Group::Security => security(scene, (y, right), facts.guarded),
            Group::Storage => {
                let floor = size.1 - MARGIN;
                scene.nest(|scene| {
                    self.attic
                        .sides(scene, (right, SIDES));
                    if self.attic.shows() {
                        self.attic
                            .view(scene, ((y, floor), right));
                    }
                });
                if !self.attic.shows() {
                    storage(scene, y, right, self.footprint);
                    unloads(scene, (y + 205, size.1), right, idle);
                }
            },
            Group::Network => {
                let link = (facts.link, facts.seeks);
                scene.nest(|scene| {
                    self.wifi
                        .view(scene, (y, right), size, link);
                });
                if !self.wifi.types() {
                    let y = size.1 - wifi::FOOT;
                    network(scene, (y, right), &self.system, facts.link);
                }
            },
            Group::History => scene.nest(|scene| {
                self.history
                    .view(scene, (y, right), size, &self.profile);
            }),
            Group::About => {
                about(scene, (y, right), &self.system, facts.link);
            },
        }
    }
}

/* Utilities for Settings */

impl Settings {
    /// Library, from `y` down to `right` on a `size` screen: the libraries,
    /// and under them what the one chosen is called and what it is backed up
    /// to; or the steps to a new one, if that is asked for.
    fn library(
        &self,
        scene: &mut Scene<Id>,
        (y, right): (i32, i32),
        size: (i32, i32),
    ) {
        let mut fresh = false;
        scene.nest(|scene| fresh = self.rack.fresh(scene, (y, right)));
        if !fresh {
            let clock = self.profile.settings.clock;
            let name = self.profile.spaces.name(HOME);
            let name = self.rack.called(name);
            let stands = self.server.stands(clock);
            let here = Here {
                stands: &stands,
                clock,
                name,
            };
            let (name, server, goes) = match self.rack.shown() {
                Some((library, server)) => {
                    (&*library.name, server, library.goes())
                },
                None => (name, &self.server, false),
            };
            let shown = Shown { name, clock, goes };
            let mut end = y;
            scene.nest(|scene| {
                self.rack
                    .adds(scene, (TOP + 26, right));
                end = self
                    .rack
                    .view(scene, (y, right), here);
            });
            let y = rule(scene, Id::Pane, (end + 24, right)) + 20;
            scene.nest(|scene| {
                server.view(scene, (y, right), size, shown);
            });
            scene.nest(|scene| server.keys(scene, size));
        }
        scene.nest(|scene| self.rack.keys(scene, size));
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

    /// The tablet's address over Wi-Fi, if `link` is up.
    fn air(&self, link: Link) -> Option<String> {
        let address = self.address?.to_string();
        (link == Link::Online).then_some(address)
    }
}

/* Utilities for view */

/// Display: the light row, the clock, and what documents show.
fn display(
    scene: &mut Scene<Id>,
    (y, right): (i32, i32),
    facts: &Facts,
    profile: &Profile,
) {
    let pane = Id::Pane;
    label(scene, pane, y, 92, "Light");
    light(scene, (right - 532, y + 16), facts.lamp);
    let y = rule(scene, Id::Pane, (y + 92 + GAP, right)) + GAP;
    let y = setting(scene, (y, right), profile, Part::Clock);
    label(scene, pane, y, CHOICES, "Time zone");
    let city = city(&profile.zone);
    let at = Area::sized(LEFT + 200, y + (CHOICES - 36) / 2, 420, 36);
    widget::text(scene, pane, at, &city, BODY, TEXT_SECONDARY);
    let roams = profile.settings.roams;
    let options = [
        (Id::Roams(true), "Automatic", roams),
        (Id::Roams(false), "Fixed", !roams),
    ];
    widget::choices(scene, (right, y + 16), &options);
    let y = rule(scene, pane, (y + CHOICES + GAP, right)) + GAP;
    let y = setting(scene, (y, right), profile, Part::Thumbs);
    setting(scene, (y, right), profile, Part::Open);
}

/// Security: whether the tablet asks for a passcode on waking, and the way
/// to another.
fn security(scene: &mut Scene<Id>, (y, right): (i32, i32), guarded: bool) {
    let pane = Id::Pane;
    label(scene, pane, y, CHOICES, "Passcode on waking");
    let options = [
        (Id::Guard(true), "On", guarded),
        (Id::Guard(false), "Off", !guarded),
    ];
    widget::choices(scene, (right, y + 16), &options);
    if guarded {
        let (x, y) = (right - widget::breadth("Change"), y + CHOICES);
        label(scene, pane, y, CHOICES, "Passcode");
        widget::button(scene, Id::Recode, (x, y + 16), "Change");
    }
}

/// The row of the setting `part` at `y`: its name, and what it may be up to
/// `right`, with what `profile` says chosen. Returns where the row ends.
pub(super) fn setting(
    scene: &mut Scene<Id>,
    (y, right): (i32, i32),
    profile: &Profile,
    part: Part,
) -> i32 {
    label(scene, Id::Pane, y, CHOICES, part.name());
    let is = profile.piece(part);
    let choices: Vec<(Id, String, bool)> = part
        .choices()
        .iter()
        .zip(0..)
        .map(|(may, n)| (Id::Set(part, n), may.told(), *may == is))
        .collect();
    let choices: Vec<(Id, &str, bool)> = choices
        .iter()
        .map(|(id, name, on)| (*id, name.as_str(), *on))
        .collect();
    widget::choices(scene, (right, y + 16), &choices);
    y + CHOICES
}

/// Storage, as in the design (6i): the disk's used space of its size, then
/// a bar across the disk with what the documents take of it, and all else,
/// and its legend.
fn storage(
    scene: &mut Scene<Id>,
    y: i32,
    right: i32,
    footprint: Option<Footprint>,
) {
    let Some(Footprint {
        documents,
        disk: space,
    }) = footprint
    else {
        return;
    };
    let rest = space
        .used
        .saturating_sub(documents);
    let parts = [
        ("Documents", documents, FILL_LEVEL),
        ("Other", rest, FILL_EMPTY),
    ];
    disk(scene, Id::Pane, (y, right), space, &parts);
}

/// The disk `space` from `y` down, up to `right`, as widget `pane`: its used
/// space of its size, then a bar across it with what each of `parts` takes,
/// and their legend. Returns where it ends.
pub(super) fn disk<I>(
    scene: &mut Scene<I>,
    pane: I,
    (y, right): (i32, i32),
    space: Disk,
    parts: &[(&str, u64, u8)],
) -> i32
where
    I: Copy + Eq + Hash,
{
    let used = device::volume(space.used);
    let width = widget::measure(&used, DISPLAY);
    let at = Area::sized(LEFT, y + 8, width, 68);
    widget::text(scene, pane, at, &used, DISPLAY, TEXT_PRIMARY);
    let of = format!("of {}", device::volume(space.size));
    let at = Area::sized(LEFT + width + 16, y + 33, 400, 36);
    widget::text(scene, pane, at, &of, BODY, TEXT_SECONDARY);
    let whole = u64::try_from(right - LEFT).unwrap_or(0);
    let levels: Vec<(i32, u8)> = parts
        .iter()
        .scan(0, |sum, (_, bytes, fill)| {
            *sum += bytes;
            let reach = whole * *sum / space.size.max(1);
            Some((reach as i32, *fill))
        })
        .collect();
    let bar = (LEFT, y + 92, right - LEFT);
    widget::meter(scene, pane, bar, &levels);
    let told: Vec<String> = parts
        .iter()
        .map(|(_, bytes, _)| device::volume(*bytes))
        .collect();
    let wide: i32 = parts
        .iter()
        .zip(&told)
        .map(|((name, ..), taken)| {
            let [name, taken] =
                [name, taken.as_str()].map(|s| widget::measure(s, SMALL));
            32 + name + 12 + taken
        })
        .sum();
    let gaps = (parts.len() as i32 - 1).max(1);
    let gap = APART.min((right - LEFT - wide) / gaps);
    let parts = parts.iter().zip(&told);
    parts.fold(LEFT, |x, ((name, _, fill), taken)| {
        let swatch = Area::sized(x, y + 143, 20, 20);
        scene.push(pane, swatch, Look::fill(*fill, 5.0));
        let (at, wide) = (x + 32, widget::measure(name, SMALL));
        let area = Area::sized(at, y + 138, wide, 31);
        widget::text(scene, pane, area, name, SMALL, TEXT_PRIMARY);
        let (at, wide) = (at + wide + 12, widget::measure(taken, SMALL));
        let area = Area::sized(at, y + 138, wide, 31);
        widget::text(scene, pane, area, taken, SMALL, TEXT_SECONDARY);
        at + wide + gap
    });
    y + 205
}

/// The documents Storage suggests to unload, `idle`, best first, as many as
/// fit from `y.0` down to `y.1`: each with the bytes that would free, and a
/// tick to take off for it, or to put back to have it come back.
fn unloads(scene: &mut Scene<Id>, y: (i32, i32), right: i32, idle: &[Idle]) {
    if idle.is_empty() {
        return;
    }
    let pane = Id::Pane;
    let mut top = rule(scene, pane, (y.0, right));
    let heading = Area::sized(LEFT, top + 8, right - LEFT, 41);
    let name = "On this tablet";
    widget::text(scene, pane, heading, name, HEADING, TEXT_PRIMARY);
    top += 64;
    let fits = (y.1 - MARGIN - top) / ROW;
    idle.iter()
        .take(fits.max(0) as usize)
        .zip(0..)
        .for_each(|(idle, n)| {
            row(scene, (top + n * ROW, right), idle);
        });
}

/// The row of `idle`, at `y`, up to `right`: what it is, the room it takes on
/// the tablet, and a tick while it is there, or is to come back. All of it
/// answers taps.
fn row(scene: &mut Scene<Id>, (y, right): (i32, i32), idle: &Idle) {
    let id = match idle.home {
        Home::Wanted | Home::Device => Id::Unload(idle.doc),
        Home::Server => Id::Recall(idle.doc),
    };
    let area = Area::sized(LEFT, y, right - LEFT, ROW);
    let x = right - TICK;
    let tick = Area::sized(x, y + (ROW - TICK) / 2, TICK, TICK);
    widget::checkbox(scene, id, tick, idle.home != Home::Server);
    let freed = device::volume(idle.freed);
    let taken = widget::measure(&freed, BODY_STRONG);
    let end = x - 28 - taken;
    let at = Area::sized(end, y + (ROW - 36) / 2, taken, 36);
    let color = match idle.home {
        Home::Server | Home::Wanted => TEXT_SECONDARY,
        Home::Device => TEXT_PRIMARY,
    };
    widget::text(scene, id, at, &freed, BODY_STRONG, color);
    let facts = match idle.home {
        Home::Wanted => "Coming back",
        Home::Server | Home::Device => &idle.facts,
    };
    let at = Area::sized(LEFT, y, end - 32 - LEFT, ROW);
    lines(scene, id, at, (&idle.title, facts));
    underline(scene, id, area);
    scene.target(id, area);
}

/// Power: the battery as a filled glyph with its charge and health, then
/// Restart and Power off.
fn power(
    scene: &mut Scene<Id>,
    (y, right): (i32, i32),
    facts: &Facts,
    (system, profile): (&System, &Profile),
) {
    let pane = Id::Pane;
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
    let at = Area::sized(LEFT + 182, y + 84, 600, 36);
    widget::text(
        scene,
        pane,
        at,
        &state.unwrap_or_default(),
        BODY,
        TEXT_SECONDARY,
    );
    let y = rule(scene, pane, (y + 140 + GAP, right)) + GAP;
    let y = match system.health {
        Some(health) => {
            label(scene, pane, y, 88, "Battery health");
            end(
                scene,
                pane,
                (right, y + 26),
                &format!("{health}%"),
                BODY,
            );
            y + 88
        },
        None => y,
    };
    let y = setting(scene, (y, right), profile, Part::Idle);
    let y = rule(scene, pane, (y + GAP, right)) + GAP + 16;
    let restart = Id::Restart;
    let width = widget::pill(
        scene,
        restart,
        (LEFT, y),
        Icon::Restart,
        "Restart",
    );
    let off = Id::Shutdown;
    let at = (LEFT + width + 16, y);
    widget::pill(scene, off, at, Icon::Shutdown, "Power off");
}

/// About: the version and commit, facts about the tablet, and the licence.
fn about(
    scene: &mut Scene<Id>,
    (y, right): (i32, i32),
    system: &System,
    link: Link,
) {
    let pane = Id::Pane;
    let name = format!("Stepanova {VERSION}");
    let at = Area::sized(LEFT, y, 600, 53);
    widget::text(scene, pane, at, &name, TITLE, TEXT_PRIMARY);
    let at = Area::sized(LEFT, y + 61, 600, 36);
    widget::text(scene, pane, at, COMMIT, BODY, TEXT_SECONDARY);
    let ssh = if system.ssh { "On" } else { "Off" };
    let facts = [
        ("reMarkable", system.release.clone()),
        ("Device", system.model.map(str::to_owned)),
        ("Address", system.air(link)),
        ("SSH", Some(ssh.to_owned())),
    ];
    let below = listing(scene, pane, (y + 113 + GAP + 12, right), &facts);
    let y = rule(scene, Id::Pane, (below + GAP, right)) + GAP;
    label(scene, pane, y, 88, "Licences");
    end(scene, pane, (right, y + 26), LICENCE, BODY);
}

/// The rest of Network: the Wi-Fi and USB addresses, and whether SSH is
/// served.
fn network(
    scene: &mut Scene<Id>,
    (y, right): (i32, i32),
    system: &System,
    link: Link,
) {
    let pane = Id::Pane;
    let ssh = if system.ssh { "On" } else { "Off" };
    let facts = [
        ("Wi-Fi", system.air(link)),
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
/// no value left out, the values ending at `right`, as widget `id`. Returns
/// where they end.
pub(super) fn listing<I>(
    scene: &mut Scene<I>,
    id: I,
    (top, right): (i32, i32),
    facts: &[(&str, Option<String>)],
) -> i32
where
    I: Copy + Eq + Hash,
{
    let rows = (0..).map(|n| top + 48 * n);
    let shown = facts
        .iter()
        .filter_map(|(name, value)| Some((name, value.as_ref()?)));
    shown
        .zip(rows)
        .fold(top, |_, ((name, value), y)| {
            let at = Area::sized(LEFT, y, 240, 36);
            widget::text(scene, id, at, name, BODY, TEXT_SECONDARY);
            let at = Area::sized(LEFT + 240, y, right - LEFT - 240, 36);
            widget::text(scene, id, at, value, BODY, TEXT_PRIMARY);
            y + 48
        })
}

/// The heading `name` of a part of a pane, from `y` down, as widget `id`, with
/// the button that `does` the likeliest thing there, if any, ending at
/// `right`. Returns where what follows starts.
pub(super) fn section<I>(
    scene: &mut Scene<I>,
    (id, does): (I, Option<(I, &str)>),
    (y, right): (i32, i32),
    name: &str,
) -> i32
where
    I: Copy + Eq + Hash,
{
    let at = Area::sized(LEFT, y + 15, 500, 41);
    widget::text(scene, id, at, name, HEADING, TEXT_PRIMARY);
    if let Some((id, says)) = does {
        let x = right - widget::breadth(says);
        widget::button(scene, id, (x, y), says);
    }
    y + widget::BUTTON + 20
}

/// The light row as in quick settings, its top right at `at` plus its
/// width: the lamp switch, ten equal steps, and boost.
fn light(scene: &mut Scene<Id>, at: (i32, i32), lamp: Lamp) {
    let id = |part| Id::Light(part);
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
pub(super) fn label<I>(
    scene: &mut Scene<I>,
    id: I,
    y: i32,
    height: i32,
    name: &str,
) where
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

/// The two lines of a list's row in `area`, as widget `id`, `strong` over
/// `small`.
pub(super) fn lines<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    (strong, small): (&str, &str),
) where
    I: Copy + Eq + Hash,
{
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let (wide, _) = area.size();
    let at = Area::sized(x, y + 18, wide, 36);
    widget::text(scene, id, at, strong, BODY_STRONG, TEXT_PRIMARY);
    let at = Area::sized(x, y + 58, wide, 32);
    widget::text(scene, id, at, small, SMALL, TEXT_SECONDARY);
}

/// The rule at the foot of a list's row in `area`.
pub(super) fn underline<I>(scene: &mut Scene<I>, id: I, area: Area)
where
    I: Copy + Eq + Hash,
{
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let line = Area::sized(x, y + ROW - 1, area.size().0, 2);
    widget::divider(scene, id, line);
}

/// `text` in grey, ending at `right`, its line from `y` down.
pub(super) fn end<I>(
    scene: &mut Scene<I>,
    id: I,
    (right, y): (i32, i32),
    text: &str,
    kind: Type,
) where
    I: Copy + Eq + Hash,
{
    let look = Look::label(text, kind, TEXT_SECONDARY, Align::End);
    scene.push(id, Area::sized(right - 500, y, 500, 36), look);
}

/// Adds a preset of `panels` to those of `profile`, under the first name
/// "Preset N" no other has; its id, if there is one left.
fn made(profile: &mut Profile, panels: Vec<Docked>) -> Option<u16> {
    let id = profile.vacant()?;
    let name = (1..)
        .map(|n| format!("Preset {n}"))
        .find(|name| {
            profile
                .presets
                .iter()
                .all(|preset| preset.name != *name)
        })?;
    let preset = Preset { panels, name, id };
    profile.put(Piece::Preset(id, Some(preset)));
    Some(id)
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::settings::pairing;

    use stepanova_core::profile::Clock;
    use stepanova_core::session::Tier;
    use stepanova_core::wire::Reach;
    use stepanova_core::wire::Spent;
    use stepanova_core::wire::TierCost;

    use crate::os::clock::Now;
    use crate::os::device::Disk;
    use stepanova_core::pack::daily;
    use stepanova_core::session::Effort;
    use stepanova_core::session::Params;
    use stepanova_ui::geom::Point;

    fn facts() -> Facts {
        Facts {
            pen: None,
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

    /// What answers on a server, and has cost something this month.
    fn costing() -> AgentState {
        let cost = |tier| TierCost {
            allowed: Some(tier != Tier::Strongest),
            price: Some((2_000_000, 10_000_000)),
            month: Spent {
                micros: 620_000,
                tokens: 90_000,
            },
            model: "claude-sonnet-5-5".into(),
            name: "Sonnet 5.5".into(),
            today: Spent::default(),
            up: true,
            tier,
        };
        AgentState {
            powers: vec!["reads your library".into(), "runs code".into()],
            program: "Claude Code 2.1.354".into(),
            tiers: Tier::ALL.map(cost).to_vec(),
            priced: "2026-12-22".into(),
            daily: Some(400_000),
            reach: Reach::Confined,
        }
    }

    #[test]
    fn keyboard_gaps_do_not_exit() {
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Library);
        settings
            .server
            .tap(pairing::Id::Address(1).into());
        let mut scene: Scene<Id> = Scene::new();
        settings.view(&mut scene, (1620, 2160), (&facts(), &[], &[]));
        let exit = Some(Id::Sidebar(sidebar::Id::Exit));
        let hit = |x, y| scene.hit(Point::new(x, y));
        assert_ne!(hit(100, 2018), exit, "between the period and 123");
        assert_ne!(hit(256, 2040), exit, "between 123 and the colon");
    }

    #[test]
    fn display_holds_the_light_row_and_the_clock() {
        let settings = Settings::new(Profile::default());
        let mut scene: Scene<Id> = Scene::new();
        settings.view(&mut scene, (1620, 2160), (&facts(), &[], &[]));
        let hit = |x, y| scene.hit(Point::new(x, y));
        let part = |id| Some(Id::Light(id));
        assert_eq!(hit(1038, 199), part(quick::Id::Lamp));
        assert_eq!(hit(1094, 199), part(quick::Id::Step(1)));
        assert_eq!(hit(1510, 199), part(quick::Id::Boost));
        let stays = Some(Id::Roams(false));
        assert_eq!(hit(1500, 432), stays);
        let half = Some(Id::Set(Part::Clock, 1));
        assert_eq!(hit(1500, 335), half);
    }

    #[test]
    fn the_address_over_wifi_shows_only_while_it_is_connected() {
        let mut settings = Settings::new(Profile::default());
        settings.system.address = Some(Ipv4Addr::new(192, 0, 2, 7));
        let shown = |settings: &Settings, link| {
            let mut scene: Scene<Id> = Scene::new();
            let facts = Facts { link, ..facts() };
            settings.view(&mut scene, (1620, 2160), (&facts, &[], &[]));
            scene.nodes().iter().any(|node| {
                let Look::Label { text, .. } = &node.look else {
                    return false;
                };
                text == "192.0.2.7"
            })
        };
        [Group::Network, Group::About]
            .into_iter()
            .for_each(|group| {
                settings.choose(group);
                assert!(shown(&settings, Link::Online));
                assert!(!shown(&settings, Link::Airplane));
                assert!(!shown(&settings, Link::Offline));
            });
    }

    #[test]
    fn power_offers_restart_and_power_off() {
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Power);
        let mut scene: Scene<Id> = Scene::new();
        settings.view(&mut scene, (1620, 2160), (&facts(), &[], &[]));
        let find = |id| scene.find(id).is_some();
        assert!(find(Id::Restart) && find(Id::Shutdown));
        assert!(find(Id::Set(Part::Idle, 1)) && find(Id::Set(Part::Idle, 3)));
        assert_eq!(settings.idles(), Some(Duration::from_secs(1200)));
        settings.profile.settings.idle = 0;
        assert_eq!(settings.idles(), None, "never");
    }

    #[test]
    fn storage_shows_the_disk_once_measured() {
        assert_eq!(device::volume(781_200_000_000), "781 GB");
        assert_eq!(device::volume(46_300_000_000), "46.3 GB");
        assert_eq!(device::volume(340_000_000), "340 MB");
        assert_eq!(device::volume(12_500), "12 kB");
        assert_eq!(device::volume(900), "900 B");
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Storage);
        let drawn = |settings: &Settings| {
            let mut scene: Scene<Id> = Scene::new();
            settings.view(&mut scene, (1620, 2160), (&facts(), &[], &[]));
            scene.nodes().len()
        };
        let bare = drawn(&settings);
        let disk = Disk {
            size: 46_300_000_000,
            used: 8_400_000_000,
        };
        let documents = 6_100_000_000;
        settings.footprint = Some(Footprint { documents, disk });
        assert!(
            drawn(&settings) > bare,
            "the disk, its bar and legend"
        );
    }

    #[test]
    fn storage_lists_what_to_unload_as_far_as_it_fits() {
        let size = (1620, 2160);
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Storage);
        let idle = |n: u8| Idle {
            facts: "PDF, 300 pages, opened 2 Dec 2026".into(),
            title: format!("Book {n}"),
            doc: DocID::new([n; 16]),
            home: Home::Device,
            freed: 14_000_000,
        };
        let mut idle: Vec<Idle> = (0..40).map(idle).collect();
        let shown = |idle: &[Idle], id: Id| {
            let mut scene: Scene<Id> = Scene::new();
            settings.view(&mut scene, size, (&facts(), &[], idle));
            scene.find(id)
        };
        let doc = DocID::new([0; 16]);
        assert!(shown(&idle, Id::Unload(doc)).is_some());
        let fit = (0..40)
            .filter_map(|n| {
                let doc = DocID::new([n; 16]);
                shown(&idle, Id::Unload(doc))
            })
            .inspect(|at| assert!(at.y < size.1 - 80, "{at:?}"))
            .count();
        assert!((8..40).contains(&fit), "{fit}");
        idle[0].home = Home::Server;
        assert!(shown(&idle, Id::Unload(doc)).is_none());
        assert!(shown(&idle, Id::Recall(doc)).is_some());
    }

    #[test]
    fn the_agent_pane_shows_models_and_spending_once_the_server_tells() {
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Agent);
        let drawn = |settings: &Settings, size: (i32, i32)| {
            let mut scene: Scene<Id> = Scene::new();
            settings.view(&mut scene, size, (&facts(), &[], &[]));
            let nodes = scene.nodes();
            let foot = nodes
                .iter()
                .filter(|node| !matches!(node.id, Id::Sidebar(_)))
                .filter_map(|node| node.area.bounds())
                .map(|(.., foot)| foot)
                .max();
            let words: Vec<String> = nodes
                .iter()
                .filter_map(|node| match &node.look {
                    Look::Label { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect();
            (words, foot.unwrap())
        };
        let has = |words: &[String], what: &str| {
            words
                .iter()
                .any(|word| word.contains(what))
        };
        let (bare, _) = drawn(&settings, (1620, 2160));
        assert!(
            has(&bare, "Balanced") && !has(&bare, "$"),
            "{bare:?}"
        );
        settings.agent = Some(costing());
        let (told, _) = drawn(&settings, (1620, 2160));
        let shown = [
            "Sonnet 5.5",
            "$2 in",
            "$10 out",
            "Not on this key",
            "$1.86",
            "0 of 0.4 M tokens",
            "Claude Code 2.1.354",
        ];
        shown
            .iter()
            .for_each(|what| assert!(has(&told, what), "{what}: {told:?}"));
        let (_, foot) = drawn(&settings, (2160, 1620));
        assert!(foot < 1620, "all of it shows sideways: {foot}");
        settings.period = Period::Today;
        let (told, _) = drawn(&settings, (1620, 2160));
        assert!(has(&told, "$0.00") && !has(&told, "$1.86"));
        assert!(!has(&told, "$0.62"), "nothing today");
        let costs = settings.agent.as_mut().unwrap();
        costs.tiers[0].month = Spent::default();
        let (told, _) = drawn(&settings, (1620, 2160));
        let rows = |words: &[String]| {
            words
                .iter()
                .filter(|word| *word == "$0.00")
                .count()
        };
        assert_eq!(rows(&told), 3, "all, and two of three: {told:?}");
    }

    #[test]
    fn the_agent_pane_lists_every_job_a_page_at_a_time() {
        let mine = Some(DeviceID::new([1; 16]));
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Agent);
        settings.agent = Some(costing());
        settings.profile.routines = (1..=9)
            .map(|id| Routine {
                on: mine.filter(|_| id % 2 == 1),
                session: DocID::new([id; 16]),
                title: format!("Job {id}"),
                id: id.into(),
                ..daily()
            })
            .collect();
        let name =
            |doc| (doc != DocID::new([2; 16])).then(|| "Rivers".to_owned());
        let jobs = settings.jobs(mine, name);
        let on = settings.jobs(None, name);
        assert_ne!(on, jobs, "on for this tablet alone");
        let mut bare: Scene<Id> = Scene::new();
        settings.view(&mut bare, (1620, 2160), (&facts(), &[], &[]));
        let spent = bare.find(Id::Period(Period::Month));
        let spent = spent.unwrap().y;
        [(1620, 2160), (2160, 1620)]
            .into_iter()
            .for_each(|size| {
                let mut seen: Vec<u16> = Vec::new();
                let mut pages = 0;
                loop {
                    let mut scene: Scene<Id> = Scene::new();
                    settings.view(&mut scene, size, (&facts(), &jobs, &[]));
                    let foot = scene
                        .nodes()
                        .iter()
                        .filter(|node| !matches!(node.id, Id::Sidebar(_)))
                        .filter_map(|node| node.area.bounds())
                        .map(|(.., foot)| foot)
                        .max();
                    assert!(foot.unwrap() < size.1 - 20, "{size:?}: {foot:?}");
                    let shown = |id| scene.find(id).is_some();
                    seen.extend((1..=9).filter(|id| {
                        shown(Id::Runs(*id, true))
                            && shown(Id::Runs(*id, false))
                    }));
                    let top = |id| scene.find(id).unwrap().y;
                    let cost = top(Id::Period(Period::Month));
                    assert_eq!(cost, spent, "spending stays on top");
                    assert!(cost < top(Id::Set(Part::Tier, 0)));
                    pages += 1;
                    if !shown(Id::Jobs(pages)) {
                        break;
                    }
                    settings.spot.page = pages;
                }
                settings.spot.page = 0;
                assert_eq!(seen, Vec::from_iter(1..=9), "{size:?}");
                assert!(pages > 1);
            });
    }

    #[test]
    fn a_job_by_itself_shows_all_it_asks_and_how() {
        let mine = Some(DeviceID::new([1; 16]));
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Agent);
        settings.agent = Some(costing());
        let lines: Vec<String> = (0..90)
            .map(|n| format!("Line {n} of what it asks."))
            .collect();
        settings.profile.routines = vec![Routine {
            params: Params {
                effort: Effort::High,
                tier: Tier::Strongest,
            },
            words: lines.join("\n\n"),
            title: "Rivers".into(),
            on: mine,
            ..daily()
        }];
        let jobs = settings.jobs(mine, |_| Some("On rivers".to_owned()));
        let lost = settings.jobs(mine, |_| None);
        [(1620, 2160), (2160, 1620)]
            .into_iter()
            .for_each(|size| {
                settings.spot.shown = Some((1, 0));
                let mut told: Vec<String> = Vec::new();
                loop {
                    let mut scene: Scene<Id> = Scene::new();
                    settings.view(&mut scene, size, (&facts(), &jobs, &[]));
                    let feet = scene
                        .nodes()
                        .iter()
                        .filter(|node| !matches!(node.id, Id::Sidebar(_)))
                        .filter_map(|node| Some(node.area.bounds()?.3));
                    assert!(feet.max().unwrap() < size.1 - 20, "{size:?}");
                    told.extend(
                        scene
                            .nodes()
                            .iter()
                            .filter_map(|node| match &node.look {
                                Look::Label { text, .. } => {
                                    Some(text.to_string())
                                },
                                _ => None,
                            }),
                    );
                    let page = settings.spot.shown.unwrap().1 + 1;
                    if scene
                        .find(Id::Asks(page))
                        .is_none()
                    {
                        break;
                    }
                    settings.spot.shown = Some((1, page));
                }
                let all = lines
                    .iter()
                    .all(|line| told.contains(line));
                assert!(all, "{size:?}: {told:?}");
                [
                    "Rivers",
                    "Every day at 07:00",
                    "Strongest",
                    "High",
                ]
                .into_iter()
                .for_each(|is| {
                    let has = told.iter().any(|word| word == is);
                    assert!(has, "{is}: {told:?}");
                });
            });
        let leads = |jobs: &[Job]| {
            let mut scene: Scene<Id> = Scene::new();
            settings.view(&mut scene, (1620, 2160), (&facts(), jobs, &[]));
            [
                Id::Session(1),
                Id::Whole,
                Id::Runs(1, false),
                Id::Bin(1),
            ]
            .map(|id| scene.find(id).is_some())
        };
        assert_eq!(leads(&jobs), [true; 4]);
        assert_eq!(leads(&lost), [false, true, true, true]);
        assert_eq!(
            leads(&[]),
            [false; 4],
            "it is gone: the whole pane"
        );
    }

    #[test]
    fn agent_chooses_what_new_questions_start_with() {
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Agent);
        let shows = |settings: &Settings, id: Id| {
            let mut scene: Scene<Id> = Scene::new();
            settings.view(&mut scene, (1620, 2160), (&facts(), &[], &[]));
            scene
                .nodes()
                .iter()
                .any(|node| node.id == id)
        };
        assert!(shows(&settings, Id::Set(Part::Tier, 2)));
        assert!(shows(&settings, Id::Set(Part::Effort, 2)));
    }
}
