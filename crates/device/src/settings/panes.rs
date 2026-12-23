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
use stepanova_core::meta::Home;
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
use stepanova_core::profile::Size;
use stepanova_core::session::Effort;
use stepanova_core::session::Tier;
use stepanova_core::wire::AgentState;
use stepanova_core::wire::Spent;
use stepanova_core::wire::TierCost;

use std::hash::Hash;
use std::net::Ipv4Addr;
use std::time::Duration;

use crate::canvas::panels;
use crate::canvas::panels::Panel;
use crate::canvas::session::sample;
use crate::os::battery;
use crate::os::battery::Charge;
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
use crate::ui::flow::Mark;
use crate::ui::geom::Area;
use crate::ui::geom::Facing;
use crate::ui::icon::Icon;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::CAPTION;
use crate::ui::token::DISPLAY;
use crate::ui::token::FILL_EMPTY;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::FILL_LEVEL;
use crate::ui::token::HEADING;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_L;
use crate::ui::token::RADIUS_M;
use crate::ui::token::RADIUS_S;
use crate::ui::token::SMALL;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::token::Type;
use crate::ui::widget;

/* CONSTANTS */

const COMMIT: &str = env!("STEPANOVA_COMMIT");
const LICENCE: &str = "AGPL-3.0";
const MARGIN: i32 = 80;
pub(super) const LEFT: i32 = 520;
const TOP: i32 = 60;
const GAP: i32 = 8;
/// The words that show how large each size of answers is.
const SAMPLE: &str = "Answers are set like this, line under line.";
/// How high the cards that show the sizes of answers are, and those that
/// show the models; how far apart they are, and how far in what they hold.
const CARD: i32 = 232;
const MODEL: i32 = 160;
const BESIDE: i32 = 16;
const WITHIN: i32 = 24;
/// The width of a usage bar at its fullest.
const TRACK: i32 = 600;

/// How long the tablet may be left alone, in minutes, before it sleeps.
const IDLE: [(u16, &str); 4] = [
    (5, "5 min"),
    (20, "20 min"),
    (60, "1 h"),
    (0, "Never"),
];
/// The height of a row of a document to unload.
const ROW: i32 = 108;
/// What unloading does and does not do.
const UNLOADING: [&str; 2] = [
    "Big documents left unopened, which the server holds. They stay in the",
    "library, and come back when you open them with the server in reach.",
];
/// What the passcode does and does not do.
const SECURITY: [&str; 3] = [
    "It guards the screen. Whoever can sign in to the tablet over SSH can",
    "read the notes, and remove a passcode forgotten: delete the file",
    "/home/root/.local/share/stepanova/passcode.",
];

/* ENUMERATIONS */

/// How far back the Agent pane counts what was spent, in days of the
/// server's (UTC).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Period {
    /// Today.
    Today,
    /// This month.
    #[default]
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
    /// A choice of how large the text of answers is.
    Letter(Size),
    /// A choice of how far back what was spent is counted.
    Period(Period),
    /// A choice of how many minutes left alone the tablet sleeps after.
    Idle(u16),
    /// Unloads a document.
    Unload(DocID),
    /// Has a document unloaded come back.
    Recall(DocID),
    Shutdown,
    Restart,
    /// Everything that only informs.
    Pane,
}

/* API STRUCTURES */

/// What Settings shows and remembers: with what answers questions on the
/// server, once it has told.
pub(crate) struct Settings {
    pub(crate) footprint: Option<Footprint>,
    pub(crate) idle: Vec<Idle>,
    pub(crate) server: Server,
    pub(crate) agent: Option<AgentState>,
    pub(crate) profile: Profile,
    pub(crate) wifi: Wifi,
    pub(crate) period: Period,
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
    /// Takes the content of `doc`, if it is among those suggested to be
    /// unloaded, as being at `home`.
    pub(crate) fn house(&mut self, doc: DocID, home: Home) {
        self.idle
            .iter_mut()
            .filter(|idle| idle.doc == doc)
            .for_each(|idle| idle.home = home);
    }

    /// Settings on Display, as `profile` has them, its arrangements brought
    /// up to the panel items this build has.
    pub(crate) fn new(mut profile: Profile) -> Self {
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
        Self {
            server: Server::new(None),
            wifi: Wifi::default(),
            system: System::default(),
            period: Period::default(),
            footprint: None,
            idle: Vec::new(),
            group: Group::Display,
            agent: None,
            profile,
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

    /// Has `doc` wear preset `worn`, or what all of its kind share; whether
    /// that is news.
    pub(crate) fn dress(&mut self, doc: DocID, worn: Option<u16>) -> bool {
        let uses = &mut self.profile.uses;
        let before = match worn {
            Some(id) => uses.insert(doc, id),
            None => uses.remove(&doc),
        };
        before != worn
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
        let Profile {
            presets,
            layouts,
            uses,
            ..
        } = &mut self.profile;
        let mut preset = presets
            .iter_mut()
            .find(|preset| Some(preset.id) == worn);
        match (change, &mut preset) {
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
        }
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
                let chosen = &self.profile.settings;
                let choices = (chosen.thumbs, chosen.open);
                library(scene, y, right, choices);
            },
            Group::Power => {
                let idle = self.profile.settings.idle;
                power(scene, (y, right), facts, (&self.system, idle));
            },
            Group::Input => input(scene, y, right, self.profile.settings.hand),
            Group::Agent => agent(scene, y, right, self),
            Group::Security => security(scene, (y, right), facts.guarded),
            Group::Storage => {
                storage(scene, y, right, self.footprint);
                idle(scene, (y + 205, size.1), right, &self.idle);
            },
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
    /// What `tier` cost in it.
    fn of(self, tier: &TierCost) -> Spent {
        match self {
            Period::Month => tier.month,
            Period::Today => tier.today,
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

/// Agent: the model and the effort new questions start with, and how large
/// the text of answers is; then, once the server has told, what was spent,
/// and what answers there.
fn agent<I>(scene: &mut Scene<I>, y: i32, right: i32, settings: &Settings)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let asks = settings.profile.settings.asks;
    let costs = settings
        .agent
        .as_ref()
        .map_or(&[][..], |agent| &agent.tiers[..]);
    let y = models(scene, (y, right), asks.tier, costs);
    let efforts = Effort::ALL.map(|effort| {
        let chosen = effort == asks.effort;
        (Id::Effort(effort).into(), effort.name(), chosen)
    });
    label(scene, pane, y, 97, "Effort");
    widget::choices(scene, (right, y + 16), &efforts);
    let answers = settings.profile.settings.answers;
    let y = letters(scene, (y + 97, right), answers);
    let Some(agent) = &settings.agent else {
        return;
    };
    let y = rule(scene, pane, (y + GAP, right));
    let y = spent(scene, (y, right), agent, settings.period);
    let y = rule(scene, pane, (y + GAP, right));
    label(scene, pane, y, 97, "Answered by");
    let look = Look::label(&agent.program, BODY, TEXT_SECONDARY, Align::End);
    scene.push(
        pane,
        Area::sized(right - 700, y + 30, 700, 36),
        look,
    );
    let priced = format!(
        "Prices are for a million tokens, as of {}. The bill may differ.",
        agent.priced
    );
    let wide = right - LEFT;
    let powers = format!("It {}.", agent.powers.join("; it "));
    widget::wrap(&powers, CAPTION, wide, 3)
        .into_iter()
        .chain([priced])
        .zip(0..)
        .for_each(|(line, n)| {
            let at = Area::sized(LEFT, y + 90 + 34 * n, wide, 27);
            widget::text(scene, pane, at, &line, CAPTION, TEXT_SECONDARY);
        });
}

/// The models a question may be put to, from `y` down: a card for each
/// tier, the `chosen` one ringed, with the model it is, and what that costs
/// or why it does not answer, as `costs` has it. Returns where they end.
fn models<I>(
    scene: &mut Scene<I>,
    (y, right): (i32, i32),
    chosen: Tier,
    costs: &[TierCost],
) -> i32
where
    I: Copy + Eq + Hash + From<Id>,
{
    label(scene, Id::Pane.into(), y, 60, "Model");
    let known = !costs.is_empty();
    let tall = if known { MODEL } else { 84 };
    let ids = Tier::ALL.map(|tier| (Id::Tier(tier), tier == chosen));
    let cards = cards(scene, (y + 72, right), tall, ids);
    Tier::ALL
        .into_iter()
        .zip(cards)
        .for_each(|(tier, (id, area, kind))| {
            let cost = costs
                .iter()
                .find(|cost| cost.tier == tier);
            let (name, says) = cost.map_or(("", String::new()), told);
            let lines = [
                (24, 36, tier.name(), kind, TEXT_PRIMARY),
                (66, 36, name, BODY, TEXT_PRIMARY),
                (112, 27, &says, CAPTION, TEXT_SECONDARY),
            ];
            let (x, top, _, _) = area.bounds().unwrap_or_default();
            let wide = area.size().0 - 2 * WITHIN;
            lines
                .into_iter()
                .filter(|(_, _, text, ..)| !text.is_empty())
                .for_each(|(dy, tall, text, kind, color)| {
                    let at = Area::sized(x + WITHIN, top + dy, wide, tall);
                    widget::text(scene, id, at, text, kind, color);
                });
        });
    y + 72 + tall
}

/// The model of a tier that is as `cost` has it, and what a million tokens
/// of it cost, read and written, or why it does not answer.
fn told(cost: &TierCost) -> (&str, String) {
    let says = match (cost.allowed, cost.up, cost.price) {
        (Some(false), ..) => "Not on this key".to_owned(),
        (_, false, _) => "Failed last time".to_owned(),
        (_, _, Some((read, written))) => {
            format!("{} in, {} out", price(read), price(written))
        },
        (_, _, None) => String::new(),
    };
    (&cost.name, says)
}

/// Three cards across from `y` down to `right`, `tall`, each a widget, the
/// chosen one ringed strongly: each widget, where its card is, and how to
/// set its name.
fn cards<I>(
    scene: &mut Scene<I>,
    (y, right): (i32, i32),
    tall: i32,
    ids: [(Id, bool); 3],
) -> Vec<(I, Area, Type)>
where
    I: Copy + Eq + Hash + From<Id>,
{
    let wide = (right - LEFT - 2 * BESIDE) / 3;
    ids.into_iter()
        .zip(0..)
        .map(|((id, chosen), n)| {
            let x = LEFT + n * (wide + BESIDE);
            let (id, area) = (id.into(), Area::sized(x, y, wide, tall));
            let (color, width, kind) = match chosen {
                true => (LINE_STRONG, STROKE_CHOSEN, BODY_STRONG),
                false => (LINE_DEFAULT, STROKE_DEFAULT, BODY),
            };
            scene.push(id, area, Look::ring(color, width, RADIUS_M));
            scene.target(id, area);
            (id, area, kind)
        })
        .collect()
}

/// How large the text of answers is, from `y` down: a card for each size,
/// with words of that size as an answer shows them, the `chosen` one ringed.
/// Returns where they end.
fn letters<I>(scene: &mut Scene<I>, (y, right): (i32, i32), chosen: Size) -> i32
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    label(scene, pane, y, 60, "Text of answers");
    let sizes = [
        (Size::Small, "Small"),
        (Size::Medium, "Medium"),
        (Size::Large, "Large"),
    ];
    let top = y + 72;
    let ids = sizes.map(|(size, _)| (Id::Letter(size), size == chosen));
    let cards = cards(scene, (top, right), CARD, ids);
    sizes
        .into_iter()
        .zip(cards)
        .for_each(|((size, name), (id, area, kind))| {
            let (x, _, _, _) = area.bounds().unwrap_or_default();
            let wide = area.size().0;
            let marks = sample(SAMPLE, size, wide - 2 * WITHIN).marks;
            marks.into_iter().for_each(|mark| {
                words(scene, id, (x + WITHIN, top + WITHIN), mark)
            });
            let foot = Area::sized(x, top + CARD - 56, wide, 36);
            let look = Look::label(name, kind, TEXT_PRIMARY, Align::Center);
            scene.push(id, foot, look);
        });
    top + CARD
}

/// Draws `mark`, if it is of text, from the corner `x`, `y` of its text.
fn words<I>(scene: &mut Scene<I>, id: I, (x, y): (i32, i32), mark: Mark)
where
    I: Copy + Eq + Hash,
{
    let Mark::Text { path, at, .. } = mark else {
        return;
    };
    let bounds = path.bounds();
    let at = Area::sized(
        x + at.0.round() as i32,
        y + at.1.round() as i32,
        bounds.width().ceil() as i32 + 1,
        bounds.height().ceil() as i32 + 1,
    );
    let look = Look::Path {
        color: TEXT_PRIMARY,
        scale: 1.0,
        path,
    };
    scene.push(id, at, look);
}

/// What `agent` has cost in `period`, from `y` down: all of it, then a bar
/// for each tier, as long as what it cost is to the most any did; and, if
/// the server has a limit for each day, how much of it is used. Returns
/// where it ends.
fn spent<I>(
    scene: &mut Scene<I>,
    (y, right): (i32, i32),
    agent: &AgentState,
    period: Period,
) -> i32
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let periods = [
        (Period::Today, "Today"),
        (Period::Month, "This month"),
    ]
    .map(|(each, name)| (Id::Period(each).into(), name, each == period));
    let tokens = |of: Period| -> u64 {
        agent
            .tiers
            .iter()
            .map(|tier| of.of(tier).tokens)
            .sum()
    };
    let costs = agent
        .tiers
        .iter()
        .map(|tier| (tier.tier.name(), period.of(tier).micros));
    let whole: u64 = costs
        .clone()
        .map(|(_, micros)| micros)
        .sum();
    let all = dollars(whole);
    let width = widget::measure(&all, DISPLAY);
    let at = Area::sized(LEFT, y + 16, width, 68);
    widget::text(scene, pane, at, &all, DISPLAY, TEXT_PRIMARY);
    let of = format!("{} tokens", amount(tokens(period)));
    let at = Area::sized(LEFT + width + 16, y + 41, 300, 36);
    widget::text(scene, pane, at, &of, BODY, TEXT_SECONDARY);
    widget::choices(scene, (right, y + 16), &periods);
    let most = costs
        .clone()
        .map(|(_, micros)| micros)
        .max()
        .unwrap_or_default()
        .max(1);
    let rows = (0..).map(|n| y + 112 + 52 * n);
    costs
        .zip(rows)
        .for_each(|((name, micros), y)| {
            let at = Area::sized(LEFT, y, 200, 36);
            widget::text(scene, pane, at, name, BODY, TEXT_PRIMARY);
            let track = Area::sized(LEFT + 224, y + 7, TRACK, 22);
            scene.push(pane, track, Look::fill(FILL_EMPTY, 11.0));
            let width = (TRACK as u64 * micros / most) as i32;
            if micros > 0 {
                let bar = Area::sized(LEFT + 224, y + 7, width.max(22), 22);
                scene.push(pane, bar, Look::fill(FILL_LEVEL, 11.0));
            }
            let at = Area::sized(right - 172, y, 172, 36);
            let look =
                Look::label(&dollars(micros), BODY, TEXT_SECONDARY, Align::End);
            scene.push(pane, at, look);
        });
    let y = y + 112 + 52 * agent.tiers.len() as i32;
    let Some(daily) = agent.daily else {
        return y;
    };
    let today = tokens(Period::Today);
    label(scene, pane, y, 76, "Daily limit");
    let says = format!(
        "{} of {} tokens today",
        amount(today),
        amount(daily)
    );
    let look = Look::label(&says, BODY, TEXT_SECONDARY, Align::End);
    scene.push(
        pane,
        Area::sized(right - 700, y + 20, 700, 36),
        look,
    );
    y + 76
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
    let used = device::volume(disk.used);
    let width = widget::measure(&used, DISPLAY);
    let at = Area::sized(LEFT, y + 8, width, 68);
    widget::text(scene, pane, at, &used, DISPLAY, TEXT_PRIMARY);
    let of = format!("of {}", device::volume(disk.size));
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
    let taken = &device::volume(documents);
    widget::text(scene, pane, at, taken, SMALL, TEXT_SECONDARY);
}

/// The documents Storage suggests to unload, `idle`, best first, as many as
/// fit from `y.0` down to `y.1`: each with the bytes that would free, and a
/// button to do it, or to have it come back once done.
fn idle<I>(scene: &mut Scene<I>, y: (i32, i32), right: i32, idle: &[Idle])
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let mut top = rule(scene, pane, (y.0, right));
    let heading = Area::sized(LEFT, top + 8, right - LEFT, 41);
    let name = "Unload to make room";
    widget::text(scene, pane, heading, name, HEADING, TEXT_PRIMARY);
    top += 58;
    UNLOADING.iter().for_each(|line| {
        let at = Area::sized(LEFT, top, right - LEFT, 32);
        widget::text(scene, pane, at, line, SMALL, TEXT_SECONDARY);
        top += 36;
    });
    top += 12;
    if idle.is_empty() {
        let at = Area::sized(LEFT, top + 12, right - LEFT, 36);
        let none = "Nothing here is both big and on the server.";
        widget::text(scene, pane, at, none, BODY, TEXT_PRIMARY);
    }
    let fits = (y.1 - MARGIN - top) / ROW;
    idle.iter()
        .take(fits.max(0) as usize)
        .zip(0..)
        .for_each(|(idle, n)| {
            row(scene, (top + n * ROW, right), idle);
        });
}

/// The row of `idle`, at `y`, up to `right`.
fn row<I>(scene: &mut Scene<I>, (y, right): (i32, i32), idle: &Idle)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let pane = Id::Pane.into();
    let (id, name) = match idle.home {
        Home::Wanted => (Id::Unload(idle.doc), "Coming back"),
        Home::Device => (Id::Unload(idle.doc), "Unload"),
        Home::Server => (Id::Recall(idle.doc), "Get back"),
    };
    let wide = widget::breadth("Coming back");
    let edge = right - wide;
    let middle = y + (ROW - widget::BUTTON) / 2;
    let button = Area::sized(edge, middle, wide, widget::BUTTON);
    widget::boxed(scene, id.into(), button, LINE_STRONG);
    let look = Look::label(name, BODY, TEXT_PRIMARY, Align::Center);
    scene.push(id.into(), button, look);
    scene.target(id.into(), button);
    let freed = device::volume(idle.freed);
    let taken = widget::measure(&freed, BODY_STRONG);
    let at = Area::sized(edge - 28 - taken, y + (ROW - 36) / 2, taken, 36);
    let color = match idle.home {
        Home::Server | Home::Wanted => TEXT_SECONDARY,
        Home::Device => TEXT_PRIMARY,
    };
    widget::text(scene, pane, at, &freed, BODY_STRONG, color);
    let room = edge - 28 - taken - 32 - LEFT;
    let title = Area::sized(LEFT, y + 18, room, 36);
    widget::text(
        scene,
        pane,
        title,
        &idle.title,
        BODY_STRONG,
        TEXT_PRIMARY,
    );
    let facts = Area::sized(LEFT, y + 58, room, 32);
    widget::text(
        scene,
        pane,
        facts,
        &idle.facts,
        SMALL,
        TEXT_SECONDARY,
    );
    let line = Area::sized(LEFT, y + ROW - 1, right - LEFT, 2);
    widget::divider(scene, pane, line);
}

/// `tokens` as the usage bars label them: "1.2 M", "40 k", or "900".
fn amount(tokens: u64) -> String {
    match tokens {
        100_000.. => format!("{:.1} M", tokens as f64 / 1e6),
        1_000.. => format!("{} k", tokens / 1_000),
        _ => tokens.to_string(),
    }
}

/// `micros`, in millionths of a dollar, as what was spent: to the cent, but
/// never as nothing if it is something.
fn dollars(micros: u64) -> String {
    match micros {
        1..10_000 => "< $0.01".to_owned(),
        _ => format!("${:.2}", micros as f64 / 1e6),
    }
}

/// `micros`, in millionths of a dollar, as a price: whole dollars without
/// cents.
fn price(micros: u64) -> String {
    match micros % 1_000_000 {
        0 => format!("${}", micros / 1_000_000),
        _ => dollars(micros),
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

    use stepanova_core::wire::Reach;

    use crate::app::Id as Both;

    use crate::os::clock::Now;
    use crate::os::device::Disk;
    use crate::os::network::Link;
    use crate::ui::geom::Point;

    fn facts() -> Facts {
        Facts {
            server: "Connected",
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

    #[test]
    fn keyboard_gaps_do_not_exit() {
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Server);
        settings
            .server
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
        settings.profile.settings.idle = 0;
        assert_eq!(settings.idles(), None, "never");
    }

    #[test]
    fn storage_shows_the_disk_once_measured() {
        assert_eq!(device::volume(46_300_000_000), "46.3 GB");
        assert_eq!(device::volume(340_000_000), "340 MB");
        assert_eq!(device::volume(12_500), "12 kB");
        assert_eq!(device::volume(900), "900 B");
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Storage);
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
            facts: "PDF · 300 pages · Opened 2 Dec 2026".into(),
            title: format!("Book {n}"),
            doc: DocID::new([n; 16]),
            home: Home::Device,
            freed: 14_000_000,
        };
        settings.idle = (0..40).map(idle).collect();
        let shown = |settings: &Settings, id: Id| {
            let mut scene: Scene<Both> = Scene::new();
            settings.view(&mut scene, size, &facts());
            scene.find(id.into())
        };
        let doc = DocID::new([0; 16]);
        assert!(shown(&settings, Id::Unload(doc)).is_some());
        let fit = (0..40)
            .filter_map(|n| {
                let doc = DocID::new([n; 16]);
                shown(&settings, Id::Unload(doc))
            })
            .inspect(|at| assert!(at.y < size.1 - 80, "{at:?}"))
            .count();
        assert!((8..40).contains(&fit), "{fit}");
        settings.house(doc, Home::Server);
        assert!(shown(&settings, Id::Unload(doc)).is_none());
        assert!(shown(&settings, Id::Recall(doc)).is_some());
    }

    #[test]
    fn tokens_and_dollars_are_told_in_short() {
        assert_eq!(dollars(0), "$0.00");
        assert_eq!(dollars(4_000), "< $0.01");
        assert_eq!(dollars(1_236_000), "$1.24");
        assert_eq!(price(4_000_000), "$4");
        assert_eq!(price(100_000), "$0.10");
        assert_eq!(amount(1_234_567), "1.2 M");
        assert_eq!(amount(400_000), "0.4 M");
        assert_eq!(amount(40_500), "40 k");
        assert_eq!(amount(900), "900");
    }

    #[test]
    fn the_agent_pane_shows_models_and_spending_once_the_server_tells() {
        let mut settings = Settings::new(Profile::default());
        settings.choose(Group::Agent);
        let drawn = |settings: &Settings, size: (i32, i32)| {
            let mut scene: Scene<Both> = Scene::new();
            settings.view(&mut scene, size, &facts());
            let nodes = scene.nodes();
            let foot = nodes
                .iter()
                .filter(|node| matches!(node.id, Both::Pane(_)))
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
            has(&bare, "balanced") && !has(&bare, "$"),
            "{bare:?}"
        );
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
        settings.agent = Some(AgentState {
            powers: vec!["reads your library".into(), "runs code".into()],
            program: "Claude Code 2.1.354".into(),
            tiers: Tier::ALL.map(cost).to_vec(),
            priced: "2026-12-22".into(),
            daily: Some(400_000),
            reach: Reach::Confined,
        });
        let (told, _) = drawn(&settings, (1620, 2160));
        let shown = [
            "Sonnet 5.5",
            "$2 in, $10 out",
            "Not on this key",
            "$1.86",
            "0 of 0.4 M tokens today",
            "Claude Code 2.1.354",
            "It reads your library; it runs code.",
        ];
        shown
            .iter()
            .for_each(|what| assert!(has(&told, what), "{what}: {told:?}"));
        settings.period = Period::Today;
        let (told, foot) = drawn(&settings, (2160, 1620));
        assert!(has(&told, "$0.00") && !has(&told, "$1.86"));
        assert!(foot < 1620, "all of it shows sideways: {foot}");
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
    }
}
