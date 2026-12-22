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
use stepanova_core::profile::Docked;
use stepanova_core::profile::Hand;
use stepanova_core::session::Effort;
use stepanova_core::session::Params;
use stepanova_core::session::Tier;

use std::hash::Hash;

use crate::canvas::buffer::Buffer;
use crate::canvas::buffer::Entry;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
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
    Panel(Edge),
    Tool(Tool),
    Grip(Edge),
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
    /// Where the tool in hand goes while presets are edited: before the
    /// item at this place of the panel on this edge.
    Place(Edge, usize),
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

/// What a panel holds, one place each, as it is arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Item {
    Paging(Paging),
    Tool(Tool),
    /// The outline item.
    Contents,
    /// The version item.
    Version,
    /// The prompt item.
    Prompt,
    Undo,
    Redo,
    /// The page item: the page on view, of how many.
    Page,
    /// A separator between groups of items.
    Rule,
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
    Page(usize, usize),
    Plus(Edge, usize),
    Contents,
    Version,
    Grip,
    Rule,
    Undo,
    Redo,
}

/// What the panels show of the note on view: its buffer, its page and
/// count if a book, its agent if a session, and whether it is past.
struct State<'a> {
    pages: Option<(usize, usize)>,
    editing: Option<bool>,
    agent: Option<Agent>,
    buffer: &'a Buffer,
    past: bool,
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

/// What the panels show: which are shut to their tabs, and whether the
/// parameters of the pen or highlighter, and of the cutoff, are open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Panels {
    pub(crate) params: bool,
    pub(crate) cut: bool,
    shut: u8,
}

/// A panel as it is arranged: its items in order, and the edge the
/// design docks it to for a right hand, which also names it: an edge has
/// one panel at most.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Panel {
    pub(crate) items: Vec<Item>,
    pub(crate) edge: Edge,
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
                Nib::Trace(Mark::ink(Width::Thin, Color::Black))
            },
            Tool::Cutoff => Nib::Trace(Mark::ink(Width::Medium, Color::Black)),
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
            Id::Grip(edge) => {
                self.panels.shut ^= bit(edge);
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
            Id::Place(..) => None,
            Id::Prompt => None,
            Id::Paging(_) | Id::Page | Id::Contents | Id::Entry(_) => None,
        }
    }
}

/// Adds the panels of a note on a `size` screen, as its kind arranges
/// them: a PDF at page `current` of `total` also gets the reading panel,
/// and a session, whose prompt item does `prompt`, the agent panel.
/// While presets are edited, `editing` says whether a tool is in hand
/// to place: no instrument shows as held, every panel is open, and where
/// the tool can go shows.
pub(crate) fn view<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    (kit, panels, editing): (&Kit, &[Panel], Option<bool>),
    (pages, buffer): (Option<(usize, usize)>, &Buffer),
    (access, agent): (Access, Option<Agent>),
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let past = matches!(access, Access::Past(_));
    let state = State {
        editing,
        buffer,
        pages,
        agent,
        past,
    };
    panels
        .iter()
        .for_each(|panel| draw(scene, size, kit, panel, &state));
    if editing == Some(true) {
        [Edge::Left, Edge::Right, Edge::Top]
            .into_iter()
            .filter(|edge| {
                panels
                    .iter()
                    .all(|panel| panel.edge != *edge)
            })
            .for_each(|edge| bare(scene, size, kit, edge));
    }
}

/// Where the tool in hand can start a panel on `edge`, which has none: a
/// lone place, docked as a panel there would be.
fn bare<I>(scene: &mut Scene<I>, size: (i32, i32), kit: &Kit, edge: Edge)
where
    I: Copy + Eq + Hash + From<Id>,
{
    let axis = match edge {
        Edge::Left | Edge::Right => Axis::Vertical,
        Edge::Top => Axis::Horizontal,
    };
    let slot = Slot::Plus(edge, 0);
    let stack = stack(axis, [slot].into_iter());
    let (w, h) = stack.size;
    let shown = match edge {
        Edge::Top => Edge::Top,
        edge => side(kit, edge),
    };
    let (x, y) = match shown {
        Edge::Top => ((size.0 - w) / 2, -OUTLINE),
        edge => (across(edge, w, size.0), (size.1 - h) / 2),
    };
    let id = Id::Place(edge, 0).into();
    widget::panel(scene, id, Area::sized(x, y, w, h), shown);
    let area = stack.at(x, y).items[0];
    widget::item(scene, id, area, Icon::Plus, Mode::Button);
}

/// The panels a document has by default, by its kind: a note's markup
/// and edit panels, and a book's reading panel or a session's agent panel
/// beside them.
pub(crate) fn arranged(book: bool, session: bool) -> Vec<Panel> {
    let markup = Panel {
        items: TOOLS.map(Item::Tool).to_vec(),
        edge: Edge::Left,
    };
    let edit = Panel {
        items: vec![
            Item::Undo,
            Item::Redo,
            Item::Tool(Tool::Lasso),
            Item::Tool(Tool::Rect),
            Item::Version,
        ],
        edge: Edge::Top,
    };
    let reading = Panel {
        items: vec![
            Item::Paging(Paging::First),
            Item::Paging(Paging::Previous),
            Item::Page,
            Item::Paging(Paging::Next),
            Item::Paging(Paging::Last),
            Item::Rule,
            Item::Contents,
        ],
        edge: Edge::Right,
    };
    let agent = Panel {
        items: vec![Item::Tool(Tool::Cutoff), Item::Prompt],
        edge: Edge::Right,
    };
    [
        Some(markup),
        Some(edit),
        book.then_some(reading),
        session.then_some(agent),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// `panels` with the one on `from` docked to the edge nearest `to` on a
/// `size` screen instead, for the hand `kit` writes with (never the
/// bottom): merged into the end of the panel already there, if any.
/// None if it stays where it is.
pub(crate) fn docked(
    panels: &[Panel],
    kit: &Kit,
    (from, to): (Edge, Point),
    size: (i32, i32),
) -> Option<Vec<Panel>> {
    let near = [
        (Edge::Left, to.x),
        (Edge::Right, size.0 - to.x),
        (Edge::Top, to.y),
    ];
    let (shown, _) = near
        .into_iter()
        .min_by_key(|(_, gap)| *gap)?;
    let edge = match shown {
        Edge::Top => Edge::Top,
        edge => side(kit, edge),
    };
    let moving = panels
        .iter()
        .find(|panel| panel.edge == from)?;
    if edge == from {
        return None;
    }
    let mut rest: Vec<Panel> = panels
        .iter()
        .filter(|panel| panel.edge != from)
        .cloned()
        .collect();
    match rest
        .iter_mut()
        .find(|panel| panel.edge == edge)
    {
        Some(there) => there
            .items
            .extend(moving.items.iter().copied()),
        None => rest.push(Panel {
            items: moving.items.clone(),
            edge,
        }),
    }
    Some(rest)
}

/* Utilities for view */

/// Adds `panel` on a `size` screen: open, its grip first and the
/// parameters of the instrument in hand it holds last, or shut to a tab.
fn draw<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    kit: &Kit,
    panel: &Panel,
    state: &State<'_>,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let axis = match panel.edge {
        Edge::Left | Edge::Right => Axis::Vertical,
        Edge::Top => Axis::Horizontal,
    };
    let editing = state.editing.is_some();
    let shown: Vec<Item> = panel
        .items
        .iter()
        .copied()
        .filter(|item| editing || item.fits(state))
        .collect();
    let plus =
        |n| (state.editing == Some(true)).then_some(Slot::Plus(panel.edge, n));
    let items: Vec<Slot> = [Slot::Grip]
        .into_iter()
        .chain(
            shown
                .iter()
                .enumerate()
                .flat_map(|(n, item)| {
                    plus(n)
                        .into_iter()
                        .chain([item.slot(state)])
                }),
        )
        .chain(plus(shown.len()))
        .collect();
    let closed = stack(axis, items.iter().copied());
    let slots: Vec<Slot> = items
        .iter()
        .copied()
        .chain(extension(panel, kit, state))
        .collect();
    let stack = stack(axis, slots.iter().copied());
    let edge = match panel.edge {
        Edge::Top => Edge::Top,
        edge => side(kit, edge),
    };
    let (w, h) = stack.size;
    let grip = Id::Grip(panel.edge).into();
    if kit.panels.shut(panel.edge) && !editing {
        let holds = panel
            .items
            .contains(&Item::Tool(kit.held));
        let icon = holds.then(|| kit.held.icon());
        let frame = match edge {
            Edge::Top => {
                Area::sized(top(kit, w, size.0), -OUTLINE, TAB, TAB + OUTLINE)
            },
            edge => tab(edge, (size.1 - closed.size.1) / 2, size.0),
        };
        widget::tab(scene, grip, frame, edge, icon);
        return;
    }
    let (x, y) = match edge {
        Edge::Top => (top(kit, w, size.0), -OUTLINE),
        edge => (across(edge, w, size.0), (size.1 - h) / 2),
    };
    let frame = Area::sized(x, y, w, h);
    widget::panel(scene, Id::Panel(panel.edge).into(), frame, edge);
    slots
        .iter()
        .zip(stack.at(x, y).items)
        .for_each(|(slot, area)| {
            place(scene, *slot, area, kit, (panel.edge, axis), state)
        });
}

/// The parameters of the instrument in hand, if `panel` holds it and they
/// are open: the pen's widths and colours, the highlighter's colours, the
/// buffer to paste from, or, while the cutoff's are open, the tiers and
/// efforts to ask with; after a rule.
fn extension<'a>(panel: &Panel, kit: &Kit, state: &State<'a>) -> Vec<Slot<'a>> {
    let holds = |tool| {
        panel
            .items
            .contains(&Item::Tool(tool))
    };
    let held = holds(kit.held).then_some(kit.held);
    let entries = state.buffer.entries();
    let chosen = state
        .buffer
        .chosen()
        .map(|(n, _)| n);
    let options: Vec<Slot> = match held {
        Some(Tool::Pen) if kit.panels.params => WIDTHS
            .map(Slot::Width)
            .into_iter()
            .chain([Slot::Rule])
            .chain(COLORS.map(Slot::Color))
            .collect(),
        Some(Tool::Highlighter) if kit.panels.params => {
            TINTS.map(Slot::Tint).to_vec()
        },
        Some(tool) if tool.places() => entries
            .iter()
            .enumerate()
            .map(|(n, e)| Slot::Entry(n, e, chosen == Some(n)))
            .collect(),
        _ if holds(Tool::Cutoff) && kit.panels.cut => Tier::ALL
            .map(Slot::Tier)
            .into_iter()
            .chain([Slot::Rule])
            .chain(Effort::ALL.map(Slot::Effort))
            .collect(),
        _ => Vec::new(),
    };
    let shown = !state.past && state.editing.is_none() && !options.is_empty();
    [Slot::Rule]
        .into_iter()
        .chain(options)
        .filter(|_| shown)
        .collect()
}

/// Where a panel `w` wide docked to the top starts across a screen
/// `width` wide: clear of the status corner, on the side of the hand.
fn top(kit: &Kit, w: i32, width: i32) -> i32 {
    match kit.hand {
        Hand::Right => width - CORNER - w,
        Hand::Left => CORNER,
    }
}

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

impl Panels {
    /// Whether the panel on `edge` is shut to its tab.
    pub(crate) fn shut(&self, edge: Edge) -> bool {
        self.shut & bit(edge) != 0
    }
}

/// The bit standing for the panel on `edge` among those shut.
fn bit(edge: Edge) -> u8 {
    match edge {
        Edge::Right => 1,
        Edge::Left => 2,
        Edge::Top => 4,
    }
}

impl Panel {
    /// The panel `docked` keeps, if it names an edge: its items this
    /// build does not know left out.
    pub(crate) fn kept(docked: &Docked) -> Option<Self> {
        let edge = match docked.edge {
            0 => Edge::Left,
            1 => Edge::Right,
            2 => Edge::Top,
            _ => return None,
        };
        let items = docked
            .items
            .iter()
            .filter_map(|code| Item::of(*code))
            .collect();
        Some(Self { items, edge })
    }

    /// The panel as a preset keeps it.
    pub(crate) fn docked(&self) -> Docked {
        let edge = match self.edge {
            Edge::Left => 0,
            Edge::Right => 1,
            Edge::Top => 2,
        };
        let items = self
            .items
            .iter()
            .map(|item| item.code())
            .collect();
        Docked { items, edge }
    }
}

impl Item {
    /// Every item, in the order of their codes.
    const ALL: [Item; 18] = [
        Item::Tool(Tool::Pen),
        Item::Tool(Tool::Highlighter),
        Item::Tool(Tool::Eraser),
        Item::Tool(Tool::Paste),
        Item::Tool(Tool::Lasso),
        Item::Tool(Tool::Rect),
        Item::Tool(Tool::Cutoff),
        Item::Undo,
        Item::Redo,
        Item::Version,
        Item::Prompt,
        Item::Contents,
        Item::Page,
        Item::Rule,
        Item::Paging(Paging::First),
        Item::Paging(Paging::Previous),
        Item::Paging(Paging::Next),
        Item::Paging(Paging::Last),
    ];

    /// The item's code in a kept preset, from 1.
    fn code(self) -> u16 {
        let at = Self::ALL
            .iter()
            .position(|item| *item == self)
            .unwrap_or_default();
        at as u16 + 1
    }

    /// The item `code` stands for, if this build knows it.
    fn of(code: u16) -> Option<Self> {
        let at = usize::from(code).checked_sub(1)?;
        Self::ALL.get(at).copied()
    }

    /// What the item is called, as the preset editor lists it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Item::Tool(Tool::Highlighter) => "Highlighter",
            Item::Paging(Paging::Previous) => "Previous",
            Item::Tool(Tool::Cutoff) => "Cutoff",
            Item::Tool(Tool::Eraser) => "Eraser",
            Item::Tool(Tool::Lasso) => "Lasso",
            Item::Tool(Tool::Rect) => "Rectangle",
            Item::Tool(Tool::Paste) => "Paste",
            Item::Paging(Paging::First) => "First",
            Item::Paging(Paging::Next) => "Next",
            Item::Paging(Paging::Last) => "Last",
            Item::Tool(Tool::Pen) => "Pen",
            Item::Contents => "Outline",
            Item::Version => "Versions",
            Item::Rule => "Separator",
            Item::Prompt => "Send",
            Item::Undo => "Undo",
            Item::Redo => "Redo",
            Item::Page => "Page",
        }
    }

    /// The item's icon, if it has one: the page item shows numbers, and a
    /// separator a line.
    pub(crate) fn icon(self) -> Option<Icon> {
        match self {
            Item::Paging(turn) => Some(turn.icon()),
            Item::Tool(tool) => Some(tool.icon()),
            Item::Contents => Some(Icon::Contents),
            Item::Version => Some(Icon::Version),
            Item::Prompt => Some(Icon::Prompt),
            Item::Undo => Some(Icon::Undo),
            Item::Redo => Some(Icon::Redo),
            Item::Page | Item::Rule => None,
        }
    }

    /// The item a tap on panel widget `id` lands on, if it is one.
    pub(crate) fn tapped(id: Id) -> Option<Self> {
        match id {
            Id::Paging(turn) => Some(Item::Paging(turn)),
            Id::Tool(tool) => Some(Item::Tool(tool)),
            Id::Contents => Some(Item::Contents),
            Id::Version => Some(Item::Version),
            Id::Prompt => Some(Item::Prompt),
            Id::Undo => Some(Item::Undo),
            Id::Redo => Some(Item::Redo),
            Id::Page => Some(Item::Page),
            _ => None,
        }
    }

    /// Whether a document as `state` has it can use the item: paging and
    /// the outline only in a book, the cutoff and prompt only in a
    /// session.
    fn fits(self, state: &State<'_>) -> bool {
        match self {
            Item::Paging(_) | Item::Page | Item::Contents => {
                state.pages.is_some()
            },
            Item::Tool(Tool::Cutoff) | Item::Prompt => state.agent.is_some(),
            _ => true,
        }
    }

    /// The place this item takes in a panel, as `state` shows it.
    fn slot<'a>(self, state: &State<'a>) -> Slot<'a> {
        let prompt = state
            .agent
            .map_or(Prompt::Idle, |a| a.prompt);
        let (current, total) = state.pages.unwrap_or((0, 0));
        match self {
            Item::Paging(turn) => Slot::Paging(turn),
            Item::Page => Slot::Page(current, total),
            Item::Prompt => Slot::Prompt(prompt),
            Item::Tool(tool) => Slot::Tool(tool),
            Item::Contents => Slot::Contents,
            Item::Version => Slot::Version,
            Item::Undo => Slot::Undo,
            Item::Redo => Slot::Redo,
            Item::Rule => Slot::Rule,
        }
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
        match (self, axis) {
            (Slot::Rule, Axis::Horizontal) => (RULE.1, RULE.0),
            (Slot::Page(..), _) => (widget::ITEM, PAGE),
            (Slot::Grip, _) => widget::grip_size(axis),
            (Slot::Rule, _) => RULE,
            _ => (widget::ITEM, widget::ITEM),
        }
    }
}

/// Adds `slot` in `area` of panel `bar`, running along `axis`, as
/// `state` has it: what changes the note greyed while a past version is on
/// view, and the cutoff while it cannot cut.
fn place<I>(
    scene: &mut Scene<I>,
    slot: Slot<'_>,
    area: Area,
    kit: &Kit,
    (bar, axis): (Edge, Axis),
    state: &State<'_>,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let cuts = state
        .agent
        .is_some_and(|agent| agent.cuts);
    let past = state.past;
    let live = |mode| if past { Mode::Greyed } else { mode };
    match slot {
        Slot::Tool(tool) => {
            let held =
                Mode::Toggle(tool == kit.held && state.editing.is_none());
            let held = match tool {
                Tool::Lasso | Tool::Rect => held,
                Tool::Cutoff if !cuts => Mode::Greyed,
                _ => live(held),
            };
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
        Slot::Paging(turn) => {
            let id = Id::Paging(turn).into();
            widget::item(scene, id, area, turn.icon(), Mode::Button);
        },
        Slot::Page(current, total) => {
            widget::paging(scene, Id::Page.into(), area, current, total);
        },
        Slot::Contents => {
            let id = Id::Contents.into();
            widget::item(scene, id, area, Icon::Contents, Mode::Button);
        },
        Slot::Plus(edge, n) => {
            let id = Id::Place(edge, n).into();
            widget::item(scene, id, area, Icon::Plus, Mode::Button);
        },
        Slot::Grip => widget::grip(scene, Id::Grip(bar).into(), area, axis),
        Slot::Rule => widget::rule(scene, Id::Panel(bar).into(), area),
        Slot::Entry(n, entry, chosen) => {
            let id = Id::Entry(n).into();
            let mini = (entry.mini.as_ref(), entry.linked());
            widget::entry(scene, id, area, mini, chosen);
        },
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

    fn session(kit: &Kit, prompt: Prompt) -> Scene<Id> {
        offered(kit, Agent { prompt, cuts: true })
    }

    /// The scene of a session whose agent panel offers `agent`.
    fn offered(kit: &Kit, agent: Agent) -> Scene<Id> {
        let mut scene = Scene::new();
        view(
            &mut scene,
            (1620, 2160),
            (kit, &arranged(false, true), None),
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
        assert_eq!(
            idle,
            Some(Id::Panel(Edge::Right)),
            "greyed, inert"
        );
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
            Some(Id::Panel(Edge::Right)),
            "but no cutoff"
        );
        assert_eq!(
            shown.hit(Point::new(1584, 1018)),
            Some(Id::Grip(Edge::Right))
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
            (kit, &arranged(false, false), None),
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
        assert_eq!(grip, Some(Id::Grip(Edge::Left)));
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
    fn a_panel_dragged_to_an_edge_docks_there_or_merges() {
        let kit = Kit::default();
        let note = arranged(false, false);
        let size = (1620, 2160);
        let top = Point::new(400, 30);
        let merged = docked(&note, &kit, (Edge::Left, top), size).unwrap();
        assert_eq!(merged.len(), 1, "one panel: {merged:?}");
        let items = &merged[0].items;
        assert_eq!(merged[0].edge, Edge::Top);
        assert_eq!(
            items.len(),
            9,
            "the markup panel's tools at the end"
        );
        assert_eq!(items[5], Item::Tool(Tool::Pen));
        let right = Point::new(1600, 1000);
        let moved = docked(&note, &kit, (Edge::Left, right), size).unwrap();
        let edges: Vec<Edge> = moved
            .iter()
            .map(|panel| panel.edge)
            .collect();
        assert_eq!(edges, [Edge::Top, Edge::Right], "{moved:?}");
        let left = Point::new(20, 1000);
        assert_eq!(
            docked(&note, &kit, (Edge::Left, left), size),
            None
        );
        let lefty = Kit {
            hand: Hand::Left,
            ..Kit::default()
        };
        let across = docked(&note, &lefty, (Edge::Left, left), size).unwrap();
        let edges: Vec<Edge> = across
            .iter()
            .map(|panel| panel.edge)
            .collect();
        assert_eq!(
            edges,
            [Edge::Top, Edge::Right],
            "shown left for a left hand"
        );
    }

    #[test]
    fn grips_hide_panels_behind_a_tab() {
        let mut kit = Kit::default();
        kit.tap(Id::Grip(Edge::Left));
        kit.tap(Id::Grip(Edge::Top));
        let scene = scene(&kit);
        assert_eq!(scene.hit(Point::new(33, 1002)), None);
        let tab = scene.hit(Point::new(15, 954));
        assert_eq!(tab, Some(Id::Grip(Edge::Left)));
        assert_eq!(
            scene.hit(Point::new(1184, 15)),
            Some(Id::Grip(Edge::Top))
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
                (kit, &arranged(false, false), None),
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
