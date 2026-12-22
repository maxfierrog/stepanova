//! # Panels Module
//!
//! A note's chrome and the instruments it holds. The markup panel, docked to
//! the left edge, holds the pen, highlighter, and eraser; tapping the pen
//! while it is held opens its parameters (width and colour) after a subtle
//! separator, and only tapping it again closes them. The edit panel, docked
//! to the top short of the status corner, holds undo and redo, then the
//! version item, which opens the Versions overlay. While a past version is
//! on view, the instruments, undo and redo are greyed and the version item
//! is filled. Tapping a
//! panel's grip hides it, leaving a small grip that shows the instrument in
//! hand; tapping that shows the panel again. A PDF also has the reading
//! panel, docked to the right edge: first, previous, the page item (the
//! current page over the count), next, and last, then the outline. An AI
//! session has the agent panel there instead: the cutoff, an instrument
//! whose parameters, the model tier and the effort, open as the pen's do,
//! and the prompt, a control that sends the question above a fresh cutoff
//! (play) or takes back one waiting for its answer (pause), greyed when
//! there is neither. Out of reach of the server the cutoff and play are
//! greyed, but pause is not: a question taken back offline is taken back
//! on the server once it is in reach.

use stepanova_core::hash::Hash as Digest;
use stepanova_core::profile::Hand;
use stepanova_core::session::Effort;
use stepanova_core::session::Params;
use stepanova_core::session::Tier;

use std::hash::Hash;

use crate::canvas::buffer::Buffer;
use crate::canvas::buffer::Entry;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::ink::Color;
use crate::ui::ink::Mark;
use crate::ui::ink::Nib;
use crate::ui::ink::Width;
use crate::ui::layout::Axis;
use crate::ui::layout::Stack;
use crate::ui::scene::Scene;
use crate::ui::widget;
use crate::ui::widget::Edge;
use crate::ui::widget::Mode;

/* CONSTANTS */

const COLORS: [Color; 5] = [
    Color::Black,
    Color::Grey,
    Color::Blue,
    Color::Red,
    Color::Green,
];
const WIDTHS: [Width; 3] = [Width::Thin, Width::Medium, Width::Thick];
/// The highlighter's colours.
const TINTS: [Color; 4] = [
    Color::Yellow,
    Color::Green,
    Color::Pink,
    Color::Grey,
];
const TOOLS: [Tool; 4] = [
    Tool::Pen,
    Tool::Highlighter,
    Tool::Eraser,
    Tool::Paste,
];
const RULE: (f32, f32) = (58.0, 12.0);
const PAGE: f32 = 72.0;
const CORNER: i32 = 102;
const OUTLINE: i32 = 2;
const TAB: i32 = 40;

/* ENUMERATIONS */

/// The widgets of a note's panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A buffer entry, by its place, newest first.
    Entry(usize),
    Width(Width),
    Color(Color),
    /// A highlighter colour.
    Tint(Color),
    Panel(Bar),
    Tool(Tool),
    Grip(Bar),
    Paging(Paging),
    Effort(Effort),
    Tier(Tier),
    /// The prompt item.
    Prompt,
    /// The outline item.
    Contents,
    /// The version item.
    Version,
    Undo,
    Redo,
    /// The page item.
    Page,
}

/// What may be done to the note on view, or why nothing may.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    /// A past version is on view, read-only: the one this checkpoint holds.
    Past(Digest),
    /// The note is locked.
    Locked,
    /// No note is on the desk.
    Closed,
    /// The note may be written.
    Write,
}

/// The panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Bar {
    Reading,
    Markup,
    Agent,
    Edit,
}

/// Where a paging item goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Paging {
    Previous,
    First,
    Next,
    Last,
}

/// The instruments of the markup panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Tool {
    Highlighter,
    /// Selects what a drawn loop encloses.
    Lasso,
    Eraser,
    /// Selects what a drawn rectangle encloses.
    Rect,
    /// Places the newest copy or link where the pen touches, then gives
    /// the pen back to the instrument held before.
    Paste,
    /// Draws a session's cutoff across its open turn.
    Cutoff,
    #[default]
    Pen,
}

/// What the prompt item does in a session, as its glyph shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Prompt {
    /// Takes back the question waiting for its answer.
    Cancel,
    /// Sends the question above the fresh cutoff.
    Send,
    /// Nothing: there is neither, or the agent cannot be used.
    Idle,
}

/* API STRUCTURES */

/// What the agent panel offers, in a session: whether the cutoff cuts, and
/// what the prompt does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Agent {
    /// What the prompt does.
    pub(crate) prompt: Prompt,
    /// Whether the cutoff cuts.
    pub(crate) cuts: bool,
}

/* STRUCTURES */

/// One place in a panel.
#[derive(Clone, Copy, Debug)]
enum Slot<'a> {
    Entry(usize, &'a Entry, bool),
    Width(Width),
    Color(Color),
    Tint(Color),
    Tool(Tool),
    Paging(Paging),
    Prompt(Prompt),
    Effort(Effort),
    Tier(Tier),
    Contents,
    Version,
    Page,
    Grip,
    Rule,
    Undo,
    Redo,
}

/* API STRUCTURES */

/// The instruments, their settings, and what the panels show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Kit {
    pub(crate) panels: Panels,
    pub(crate) marker: Color,
    pub(crate) before: Tool,
    pub(crate) held: Tool,
    pub(crate) cut: Params,
    pub(crate) hand: Hand,
    pub(crate) pen: Pen,
}

/// What the panels show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Panels {
    pub(crate) reading: bool,
    pub(crate) params: bool,
    pub(crate) markup: bool,
    pub(crate) agent: bool,
    pub(crate) edit: bool,
    pub(crate) cut: bool,
}

/// The pen's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pen {
    pub(crate) width: Width,
    pub(crate) color: Color,
}

/* IMPLEMENTATIONS */

impl Default for Kit {
    fn default() -> Self {
        Self {
            panels: Panels::default(),
            marker: Color::Yellow,
            before: Tool::default(),
            held: Tool::default(),
            cut: Params::default(),
            hand: Hand::default(),
            pen: Pen::default(),
        }
    }
}

impl Default for Panels {
    fn default() -> Self {
        Self {
            reading: true,
            params: false,
            markup: true,
            agent: true,
            edit: true,
            cut: false,
        }
    }
}

impl Access {
    /// Whether the note may be written.
    pub(crate) fn writable(self) -> bool {
        self == Access::Write
    }
}

impl Kit {
    /// Puts the cutoff down for the pen unless it can cut: only in a
    /// session that may be sent, with the server in reach.
    pub(crate) fn suit(&mut self, cuts: bool) {
        if self.held == Tool::Cutoff && !cuts {
            self.held = Tool::Pen;
        }
    }

    /// What the pen does with the held instrument.
    pub(crate) fn nib(&self) -> Nib {
        match self.held {
            Tool::Pen => Nib::Mark(Mark::ink(self.pen.width, self.pen.color)),
            Tool::Lasso | Tool::Rect | Tool::Paste => {
                Nib::Mark(Mark::ink(Width::Thin, Color::Black))
            },
            Tool::Cutoff => Nib::Mark(Mark::ink(Width::Medium, Color::Black)),
            Tool::Highlighter => Nib::Mark(Mark::highlight(self.marker)),
            Tool::Eraser => Nib::Erase,
        }
    }

    /// Applies a tap on a panel widget. Returns the new nib if the pen now
    /// does something else.
    pub(crate) fn tap(&mut self, id: Id) -> Option<Nib> {
        match id {
            Id::Tool(tool) if tool == self.held => {
                let options = matches!(tool, Tool::Pen | Tool::Highlighter);
                self.panels.params ^= options;
                self.panels.cut ^= tool == Tool::Cutoff;
                None
            },
            Id::Tool(tool) => {
                self.before = self.held;
                self.held = tool;
                Some(self.nib())
            },
            Id::Width(width) => {
                self.pen.width = width;
                self.armed()
            },
            Id::Color(color) => {
                self.pen.color = color;
                self.armed()
            },
            Id::Tint(color) => {
                self.marker = color;
                (self.held == Tool::Highlighter).then(|| self.nib())
            },
            Id::Grip(Bar::Markup) => {
                self.panels.markup ^= true;
                None
            },
            Id::Grip(Bar::Edit) => {
                self.panels.edit ^= true;
                None
            },
            Id::Grip(Bar::Reading) => {
                self.panels.reading ^= true;
                None
            },
            Id::Grip(Bar::Agent) => {
                self.panels.agent ^= true;
                None
            },
            Id::Effort(effort) => {
                self.cut.effort = effort;
                None
            },
            Id::Tier(tier) => {
                self.cut.tier = tier;
                None
            },
            Id::Panel(_) | Id::Undo | Id::Redo | Id::Version => None,
            Id::Prompt => None,
            Id::Paging(_) | Id::Page | Id::Contents | Id::Entry(_) => None,
        }
    }
}

/// Adds the panels of a note on a `size` screen; a PDF at page `current`
/// of `total` also gets the reading panel, and a session, whose prompt
/// item does `prompt`, the agent panel.
pub(crate) fn view<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    kit: &Kit,
    (pages, buffer): (Option<(usize, usize)>, &Buffer),
    (access, agent): (Access, Option<Agent>),
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let past = matches!(access, Access::Past(_));
    markup(scene, size, kit, buffer, past);
    edit(scene, size, kit, past);
    if let Some(pages) = pages {
        reading(scene, size, kit, pages);
    }
    if let Some(offered) = agent {
        self::agent(scene, size, kit, offered, past);
    }
}

/* Utilities for view */

/// The edge a panel the design docks to `edge` docks to, for the hand
/// `kit` writes with: the other side for a left hand.
fn side(kit: &Kit, edge: Edge) -> Edge {
    match (kit.hand, edge) {
        (Hand::Left, Edge::Left) => Edge::Right,
        (Hand::Left, Edge::Right) => Edge::Left,
        (_, edge) => edge,
    }
}

/// Where a panel `w` wide, docked to `edge`, starts across a screen
/// `width` wide.
fn across(edge: Edge, w: i32, width: i32) -> i32 {
    match edge {
        Edge::Left => -OUTLINE,
        Edge::Right | Edge::Top => width - w + OUTLINE,
    }
}

/// The tab of a closed panel docked to `edge`, at `y`, on a screen
/// `width` wide.
fn tab(edge: Edge, y: i32, width: i32) -> Area {
    let x = match edge {
        Edge::Left => -OUTLINE,
        Edge::Right | Edge::Top => width - TAB,
    };
    Area::sized(x, y, TAB + OUTLINE, TAB)
}

impl Kit {
    fn armed(&self) -> Option<Nib> {
        (self.held == Tool::Pen).then(|| self.nib())
    }
}

impl Tool {
    fn icon(self) -> Icon {
        match self {
            Tool::Highlighter => Icon::Highlighter,
            Tool::Eraser => Icon::Eraser,
            Tool::Lasso => Icon::Lasso,
            Tool::Rect => Icon::Rect,
            Tool::Paste => Icon::Paste,
            Tool::Cutoff => Icon::Cutoff,
            Tool::Pen => Icon::Pen,
        }
    }
}

impl Prompt {
    fn icon(self) -> Icon {
        match self {
            Prompt::Send | Prompt::Idle => Icon::Prompt,
            Prompt::Cancel => Icon::Pending,
        }
    }
}

impl Tool {
    /// Whether the instrument selects rather than marks: it works on any
    /// note, even one that cannot change.
    pub(crate) fn selects(self) -> bool {
        matches!(self, Tool::Lasso | Tool::Rect)
    }

    /// Whether the instrument places something rather than marks.
    pub(crate) fn places(self) -> bool {
        self == Tool::Paste
    }
}

impl Width {
    fn icon(self) -> Icon {
        match self {
            Width::Medium => Icon::Wave(4),
            Width::Thick => Icon::Wave(7),
            Width::Thin => Icon::Wave(2),
        }
    }
}

impl Paging {
    fn icon(self) -> Icon {
        match self {
            Paging::Previous => Icon::Previous,
            Paging::First => Icon::First,
            Paging::Next => Icon::Next,
            Paging::Last => Icon::Last,
        }
    }
}

impl Slot<'_> {
    fn size(self, axis: Axis) -> (f32, f32) {
        match self {
            Slot::Grip => widget::grip_size(axis),
            Slot::Page => (widget::ITEM, PAGE),
            Slot::Rule => RULE,
            _ => (widget::ITEM, widget::ITEM),
        }
    }
}

fn reading<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    kit: &Kit,
    pages: (usize, usize),
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let slots = [
        Slot::Grip,
        Slot::Paging(Paging::First),
        Slot::Paging(Paging::Previous),
        Slot::Page,
        Slot::Paging(Paging::Next),
        Slot::Paging(Paging::Last),
        Slot::Rule,
        Slot::Contents,
    ];
    let stack = stack(Axis::Vertical, slots.into_iter());
    let (w, h) = stack.size;
    let grip = Id::Grip(Bar::Reading).into();
    let edge = side(kit, Edge::Right);
    if !kit.panels.reading {
        let y = (size.1 - h) / 2;
        widget::tab(scene, grip, tab(edge, y, size.0), edge, None);
        return;
    }
    let (x, y) = (across(edge, w, size.0), (size.1 - h) / 2);
    let frame = Area::sized(x, y, w, h);
    widget::panel(scene, Id::Panel(Bar::Reading).into(), frame, edge);
    slots
        .iter()
        .zip(stack.at(x, y).items)
        .for_each(|(slot, area)| match slot {
            Slot::Paging(turn) => {
                let id = Id::Paging(*turn).into();
                widget::item(scene, id, area, turn.icon(), Mode::Button);
            },
            Slot::Page => {
                let (current, total) = pages;
                widget::paging(scene, Id::Page.into(), area, current, total);
            },
            Slot::Contents => {
                let id = Id::Contents.into();
                widget::item(scene, id, area, Icon::Contents, Mode::Button);
            },
            Slot::Rule => {
                let id = Id::Panel(Bar::Reading).into();
                widget::rule(scene, id, area);
            },
            _ => widget::grip(scene, grip, area, Axis::Vertical),
        });
}

fn agent<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    kit: &Kit,
    agent: Agent,
    past: bool,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let tools = [
        Slot::Grip,
        Slot::Tool(Tool::Cutoff),
        Slot::Prompt(agent.prompt),
    ];
    let params = [Slot::Rule]
        .into_iter()
        .chain(Tier::ALL.map(Slot::Tier))
        .chain([Slot::Rule])
        .chain(Effort::ALL.map(Slot::Effort))
        .filter(|_| kit.panels.cut && !past);
    let slots: Vec<Slot> = tools
        .into_iter()
        .chain(params)
        .collect();
    let closed = stack(Axis::Vertical, tools.into_iter());
    let stack = stack(Axis::Vertical, slots.iter().copied());
    let (w, h) = stack.size;
    let grip = Id::Grip(Bar::Agent).into();
    let edge = side(kit, Edge::Right);
    if !kit.panels.agent {
        let y = (size.1 - closed.size.1) / 2;
        let icon = (kit.held == Tool::Cutoff).then_some(Icon::Cutoff);
        widget::tab(scene, grip, tab(edge, y, size.0), edge, icon);
        return;
    }
    let (x, y) = (across(edge, w, size.0), (size.1 - h) / 2);
    let frame = Area::sized(x, y, w, h);
    let panel = Id::Panel(Bar::Agent).into();
    widget::panel(scene, panel, frame, edge);
    let stack = stack.at(x, y);
    slots
        .iter()
        .zip(stack.items)
        .for_each(|(slot, area)| {
            let prompt = matches!(slot, Slot::Prompt(_));
            let greyed = past || (!agent.cuts && !prompt);
            place(scene, *slot, area, kit, Bar::Agent, greyed)
        });
}

fn markup<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    kit: &Kit,
    buffer: &Buffer,
    past: bool,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let tools = [Slot::Grip]
        .into_iter()
        .chain(TOOLS.map(Slot::Tool));
    let closed = stack(Axis::Vertical, tools.clone());
    let edge = side(kit, Edge::Left);
    if !kit.panels.markup {
        let y = (size.1 - closed.size.1) / 2;
        let frame = tab(edge, y, size.0);
        let icon = Some(kit.held.icon());
        let grip = Id::Grip(Bar::Markup).into();
        widget::tab(scene, grip, frame, edge, icon);
        return;
    }
    let options: Vec<Slot> = match kit.held {
        Tool::Highlighter => TINTS.map(Slot::Tint).to_vec(),
        _ => WIDTHS
            .map(Slot::Width)
            .into_iter()
            .chain([Slot::Rule])
            .chain(COLORS.map(Slot::Color))
            .collect(),
    };
    let params = [Slot::Rule]
        .into_iter()
        .chain(options)
        .filter(|_| kit.panels.params && !past);
    let entries = buffer.entries();
    let chosen = buffer.chosen().map(|(n, _)| n);
    let pasting = kit.held.places() && !past && !entries.is_empty();
    let buffer = [Slot::Rule]
        .into_iter()
        .chain(
            entries
                .iter()
                .enumerate()
                .map(|(n, e)| Slot::Entry(n, e, chosen == Some(n))),
        )
        .filter(|_| pasting);
    let slots: Vec<Slot> = tools
        .chain(params)
        .chain(buffer)
        .collect();
    let stack = stack(Axis::Vertical, slots.iter().copied());
    let (w, h) = stack.size;
    let (x, y) = (across(edge, w, size.0), (size.1 - h) / 2);
    let frame = Area::sized(x, y, w, h);
    let panel = Id::Panel(Bar::Markup).into();
    widget::panel(scene, panel, frame, edge);
    let stack = stack.at(x, y);
    slots
        .iter()
        .zip(stack.items)
        .for_each(|(slot, area)| {
            place(scene, *slot, area, kit, Bar::Markup, past)
        });
}

fn edit<I>(scene: &mut Scene<I>, size: (i32, i32), kit: &Kit, past: bool)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let slots = [
        Slot::Grip,
        Slot::Undo,
        Slot::Redo,
        Slot::Tool(Tool::Lasso),
        Slot::Tool(Tool::Rect),
        Slot::Version,
    ];
    let stack = stack(Axis::Horizontal, slots.into_iter());
    let (w, h) = stack.size;
    let x = match kit.hand {
        Hand::Right => size.0 - CORNER - w,
        Hand::Left => CORNER,
    };
    let y = -OUTLINE;
    if !kit.panels.edit {
        let frame = Area::sized(x, y, TAB, TAB + OUTLINE);
        widget::tab(
            scene,
            Id::Grip(Bar::Edit).into(),
            frame,
            Edge::Top,
            None,
        );
        return;
    }
    let frame = Area::sized(x, y, w, h);
    widget::panel(
        scene,
        Id::Panel(Bar::Edit).into(),
        frame,
        Edge::Top,
    );
    let stack = stack.at(x, y);
    slots
        .iter()
        .zip(stack.items)
        .for_each(|(slot, area)| {
            place(scene, *slot, area, kit, Bar::Edit, past)
        });
}

/// Adds `slot` in `area` of panel `bar`, greyed where a past version on
/// view, if `past`, allows nothing.
fn place<I>(
    scene: &mut Scene<I>,
    slot: Slot<'_>,
    area: Area,
    kit: &Kit,
    bar: Bar,
    past: bool,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let live = |mode| if past { Mode::Greyed } else { mode };
    let axis = match bar {
        Bar::Reading | Bar::Markup | Bar::Agent => Axis::Vertical,
        Bar::Edit => Axis::Horizontal,
    };
    match slot {
        Slot::Tool(tool) => {
            let held = Mode::Toggle(tool == kit.held);
            let held = if tool.selects() { held } else { live(held) };
            let id = Id::Tool(tool).into();
            widget::item(scene, id, area, tool.icon(), held);
        },
        Slot::Width(width) => {
            let chosen = width == kit.pen.width;
            widget::option(
                scene,
                Id::Width(width).into(),
                area,
                width.icon(),
                chosen,
            );
        },
        Slot::Color(color) => {
            let chosen = color == kit.pen.color;
            widget::swatch(
                scene,
                Id::Color(color).into(),
                area,
                color.rgb(),
                chosen,
            );
        },
        Slot::Tint(color) => {
            let chosen = color == kit.marker;
            widget::swatch(
                scene,
                Id::Tint(color).into(),
                area,
                color.tint(),
                chosen,
            );
        },
        Slot::Undo => {
            let mode = live(Mode::Button);
            widget::item(scene, Id::Undo.into(), area, Icon::Undo, mode)
        },
        Slot::Redo => {
            let mode = live(Mode::Button);
            widget::item(scene, Id::Redo.into(), area, Icon::Redo, mode)
        },
        Slot::Version => {
            let icon = if past { Icon::Past } else { Icon::Version };
            let id = Id::Version.into();
            widget::item(scene, id, area, icon, Mode::Button)
        },
        Slot::Prompt(prompt) => {
            let mode = match prompt {
                Prompt::Send | Prompt::Cancel => live(Mode::Button),
                Prompt::Idle => Mode::Greyed,
            };
            let id = Id::Prompt.into();
            widget::item(scene, id, area, prompt.icon(), mode)
        },
        Slot::Effort(effort) => {
            let chosen = effort == kit.cut.effort;
            let icon = Icon::Effort(level(&Effort::ALL, effort));
            let id = Id::Effort(effort).into();
            widget::option(scene, id, area, icon, chosen);
        },
        Slot::Tier(tier) => {
            let chosen = tier == kit.cut.tier;
            let icon = Icon::Tier(level(&Tier::ALL, tier));
            widget::option(scene, Id::Tier(tier).into(), area, icon, chosen);
        },
        Slot::Grip => widget::grip(scene, Id::Grip(bar).into(), area, axis),
        Slot::Rule => widget::rule(scene, Id::Panel(bar).into(), area),
        Slot::Entry(n, entry, chosen) => {
            let id = Id::Entry(n).into();
            let mini = (entry.mini.as_ref(), entry.linked());
            widget::entry(scene, id, area, mini, chosen);
        },
        Slot::Paging(_) | Slot::Page | Slot::Contents => {},
    }
}

/// Where `item` stands in `all`, counting from one: the level its icon
/// shows.
fn level<T: PartialEq>(all: &[T], item: T) -> u8 {
    all.iter()
        .position(|x| *x == item)
        .map_or(1, |n| n as u8 + 1)
}

fn stack<'a>(axis: Axis, slots: impl Iterator<Item = Slot<'a>>) -> Stack {
    let sizes: Vec<(f32, f32)> = slots
        .map(|slot| slot.size(axis))
        .collect();
    Stack::new(axis, widget::PAD, widget::GAP, &sizes)
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::ui::ink;

    use stepanova_core::capture;
    use stepanova_core::edit::Edit;
    use stepanova_core::geom;
    use stepanova_core::geom::Sp;
    use stepanova_core::glyph::Body;
    use stepanova_core::glyph::Brush;
    use stepanova_core::glyph::Doc;
    use stepanova_core::glyph::GlyphID;
    use stepanova_core::glyph::Paint;
    use stepanova_core::glyph::Spot;
    use stepanova_core::glyph::Stroke;
    use stepanova_core::glyph::Tree;
    use stepanova_core::hash::DocID;
    use stepanova_core::portal::Stamped;
    use stepanova_core::version::Semver;
    use stepanova_core::version::Stamp;

    use crate::ui::geom::Point;

    fn session(kit: &Kit, prompt: Prompt) -> Scene<Id> {
        offered(kit, Agent { prompt, cuts: true })
    }

    /// The scene of a session whose agent panel offers `agent`.
    fn offered(kit: &Kit, agent: Agent) -> Scene<Id> {
        let mut scene = Scene::new();
        view(
            &mut scene,
            (1620, 2160),
            kit,
            (None, &Buffer::default()),
            (Access::Write, Some(agent)),
        );
        scene
    }

    #[test]
    fn a_left_hand_puts_the_panels_across() {
        let kit = Kit {
            hand: Hand::Left,
            ..Kit::default()
        };
        let shown = session(&kit, Prompt::Send);
        let left = |id: Id| shown.find(id).map(|at| at.x < 810);
        assert_eq!(
            left(Id::Tool(Tool::Cutoff)),
            Some(true),
            "agent left"
        );
        assert_eq!(
            left(Id::Tool(Tool::Pen)),
            Some(false),
            "markup right"
        );
        assert_eq!(left(Id::Undo), Some(true), "edit, top left");
        let right = session(&Kit::default(), Prompt::Send);
        let cutoff = right.find(Id::Tool(Tool::Cutoff));
        assert!(cutoff.is_some_and(|at| at.x > 810), "as designed");
    }

    #[test]
    fn a_session_has_the_agent_panel_on_the_right_as_designed() {
        let mut kit = Kit::default();
        let cutoff = Point::new(1584, 1064);
        let prompt = Point::new(1584, 1126);
        let shown = session(&kit, Prompt::Idle);
        assert_eq!(shown.hit(cutoff), Some(Id::Tool(Tool::Cutoff)));
        let idle = shown.hit(prompt);
        assert_eq!(idle, Some(Id::Panel(Bar::Agent)), "greyed, inert");
        let ready = session(&kit, Prompt::Send).hit(prompt);
        assert_eq!(ready, Some(Id::Prompt));
        let offline = offered(
            &kit,
            Agent {
                prompt: Prompt::Cancel,
                cuts: false,
            },
        );
        assert_eq!(
            offline.hit(prompt),
            Some(Id::Prompt),
            "pause, offline"
        );
        let inert = offline.hit(cutoff);
        assert_eq!(
            inert,
            Some(Id::Panel(Bar::Agent)),
            "but no cutoff"
        );
        assert_eq!(
            shown.hit(Point::new(1584, 1018)),
            Some(Id::Grip(Bar::Agent))
        );
        assert_eq!(
            shown.hit(Point::new(1584, 1170)),
            None,
            "162 tall"
        );
        assert_eq!(scene(&kit).hit(cutoff), None, "a note has none");
        kit.tap(Id::Tool(Tool::Cutoff));
        assert_eq!(kit.held, Tool::Cutoff);
        kit.tap(Id::Tool(Tool::Cutoff));
        assert!(kit.panels.cut, "its parameters open");
        let shown = session(&kit, Prompt::Send);
        let strongest = Point::new(1584, 1126);
        let high = Point::new(1584, 1328);
        assert_eq!(
            shown.hit(strongest),
            Some(Id::Tier(Tier::Strongest))
        );
        assert_eq!(shown.hit(high), Some(Id::Effort(Effort::High)));
        kit.tap(Id::Tier(Tier::Strongest));
        kit.tap(Id::Effort(Effort::High));
        assert_eq!(kit.cut.tier, Tier::Strongest);
        assert_eq!(kit.cut.effort, Effort::High);
    }

    fn scene(kit: &Kit) -> Scene<Id> {
        let mut scene = Scene::new();
        view(
            &mut scene,
            (1620, 2160),
            kit,
            (None, &Buffer::default()),
            (Access::Write, None),
        );
        scene
    }

    #[test]
    fn panels_sit_where_figma_puts_them() {
        let scene = scene(&Kit::default());
        let pen = scene.hit(Point::new(33, 1002));
        assert_eq!(pen, Some(Id::Tool(Tool::Pen)));
        let eraser = scene.hit(Point::new(33, 1126));
        let paste = scene.hit(Point::new(33, 1188));
        assert_eq!(paste, Some(Id::Tool(Tool::Paste)));
        assert_eq!(eraser, Some(Id::Tool(Tool::Eraser)));
        assert_eq!(scene.hit(Point::new(1235, 33)), Some(Id::Undo));
        assert_eq!(scene.hit(Point::new(1297, 33)), Some(Id::Redo));
        let lasso = scene.hit(Point::new(1359, 33));
        assert_eq!(lasso, Some(Id::Tool(Tool::Lasso)));
        let rect = scene.hit(Point::new(1421, 33));
        assert_eq!(rect, Some(Id::Tool(Tool::Rect)));
        assert_eq!(scene.hit(Point::new(1483, 33)), Some(Id::Version));
        let grip = scene.hit(Point::new(33, 954));
        assert_eq!(grip, Some(Id::Grip(Bar::Markup)));
        assert_eq!(scene.hit(Point::new(800, 1000)), None);
    }

    #[test]
    fn tapping_the_held_pen_toggles_its_parameters() {
        let mut kit = Kit::default();
        assert_eq!(kit.tap(Id::Tool(Tool::Pen)), None);
        assert!(kit.panels.params);
        let scene = scene(&kit);
        let thick = scene.hit(Point::new(33, 1126));
        assert_eq!(thick, Some(Id::Width(Width::Thick)));
        let nib = kit.tap(Id::Color(Color::Red));
        let mark = Mark::ink(Width::Medium, Color::Red);
        assert_eq!(nib, Some(Nib::Mark(mark)));
        assert!(
            kit.tap(Id::Tool(Tool::Eraser))
                .is_some()
        );
        assert!(kit.panels.params);
        assert_eq!(kit.tap(Id::Width(Width::Thin)), None);
        kit.tap(Id::Tool(Tool::Pen));
        kit.tap(Id::Tool(Tool::Pen));
        assert!(!kit.panels.params);
    }

    #[test]
    fn the_highlighter_has_colours_of_its_own() {
        let mut kit = Kit::default();
        let nib = kit.tap(Id::Tool(Tool::Highlighter));
        let yellow = Mark::highlight(Color::Yellow);
        assert_eq!(nib, Some(Nib::Mark(yellow)), "yellow at first");
        kit.tap(Id::Tool(Tool::Highlighter));
        assert!(
            kit.panels.params,
            "tapped again, its colours show"
        );
        let pink = scene(&kit)
            .find(Id::Tint(Color::Pink))
            .is_some();
        assert!(pink, "its own swatches");
        let nib = kit.tap(Id::Tint(Color::Pink));
        let mark = Mark::highlight(Color::Pink);
        assert_eq!(nib, Some(Nib::Mark(mark)));
        assert_eq!(kit.pen.color, Color::Black, "the pen's stays");
        let paint = Mark::highlight(Color::Pink).paint;
        assert_eq!(ink::rgb(paint), Color::Pink.tint(), "dries pink");
    }

    #[test]
    fn grips_hide_panels_behind_a_tab() {
        let mut kit = Kit::default();
        kit.tap(Id::Grip(Bar::Markup));
        kit.tap(Id::Grip(Bar::Edit));
        let scene = scene(&kit);
        assert_eq!(scene.hit(Point::new(33, 1002)), None);
        let tab = scene.hit(Point::new(15, 954));
        assert_eq!(tab, Some(Id::Grip(Bar::Markup)));
        assert_eq!(
            scene.hit(Point::new(1184, 15)),
            Some(Id::Grip(Bar::Edit))
        );
        assert_eq!(scene.hit(Point::new(1421, 33)), None);
    }

    /// A copy of a short stroke drawn `x` sp from the origin.
    fn copied(x: i64) -> Tree {
        let spot = |x: i64| Spot {
            at: geom::Point::new(Sp(x), Sp(100)),
            pressure: 100,
        };
        let brush = Brush {
            version: 1,
            min: Sp(10_000),
            max: Sp(40_000),
        };
        let paint = Paint { tone: 0, color: 0 };
        let stroke = Stroke::new(brush, paint, &[spot(x), spot(x + 9_000)]);
        let mut doc = Doc::new(Body::Canvas);
        let tree = Tree::leaf(GlyphID(1), Body::Stroke(stroke.unwrap()));
        let parent = GlyphID::ROOT;
        doc.apply(&Edit::Insert {
            at: 0,
            parent,
            tree,
        })
        .unwrap();
        let shape = geom::Shape::Rect(geom::Rect {
            min: geom::Point::new(Sp(x - 100), Sp(0)),
            max: geom::Point::new(Sp(x + 10_000), Sp(200)),
        });
        let source = capture::Source {
            version: Stamped {
                number: Semver::default(),
                head: Digest::of(b"head"),
            },
            doc: DocID::new([1; 16]),
            cite: "Note".into(),
            when: Stamp(0),
        };
        let taken = (&shape, &[GlyphID(1)][..]);
        capture::capture(&doc, (parent, None), taken, &source, false).unwrap()
    }

    #[test]
    #[ignore = "R-7: the open markup panel is centred again as it grows"]
    fn the_held_pen_stays_under_the_finger_when_its_parameters_open() {
        let mut kit = Kit::default();
        let at = Point::new(33, 1002);
        assert_eq!(scene(&kit).hit(at), Some(Id::Tool(Tool::Pen)));
        kit.tap(Id::Tool(Tool::Pen));
        assert!(kit.panels.params);
        assert_eq!(
            scene(&kit).hit(at),
            Some(Id::Tool(Tool::Pen)),
            "a second tap where the pen was closes its parameters"
        );
    }

    #[test]
    #[ignore = "R-7: the open markup panel is centred again as it grows"]
    fn paste_stays_under_the_finger_when_the_buffer_opens() {
        let mut buffer = Buffer::default();
        (0..6).for_each(|n| buffer.take(copied(100_000 * n), None));
        let mut kit = Kit::default();
        let at = Point::new(33, 1188);
        let draw = |kit: &Kit| {
            let mut scene = Scene::new();
            view(
                &mut scene,
                (1620, 2160),
                kit,
                (None, &buffer),
                (Access::Write, None),
            );
            scene
        };
        assert_eq!(draw(&kit).hit(at), Some(Id::Tool(Tool::Paste)));
        kit.tap(Id::Tool(Tool::Paste));
        assert_eq!(
            draw(&kit).hit(at),
            Some(Id::Tool(Tool::Paste)),
            "a second tap where Paste was chooses no entry"
        );
    }
}
