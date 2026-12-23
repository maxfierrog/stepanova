//! # Panels Module
//!
//! A note's chrome and the instruments it holds. The markup panel, docked to
//! the left edge, holds the pen, highlighter, and eraser; tapping the pen
//! while it is held opens its parameters (width and colour) after a subtle
//! separator, and only tapping it again closes them. The edit panel, docked
//! to the top short of the status corner, holds the way back to the document
//! read before this one, undo and redo, the selections, and the version
//! item, which opens the Versions overlay. While a past version is on view,
//! the instruments, undo and redo are greyed and the version item is filled.
//! Tapping a panel's grip hides it, leaving a small grip that shows the
//! instrument in hand; tapping that shows the panel again. A PDF also has
//! the reading panel, docked to the right edge: first, previous, the page
//! item (the current page over the count), next, and last, then the outline.
//! An AI session has the agent panel there instead: the cutoff, an
//! instrument whose parameters, the model tier and the effort, open as the
//! pen's do, and the prompt, a control that sends the question (play) or
//! takes back one waiting for its answer (pause), greyed when there is
//! neither; then the same paging, by its turns. Out of reach of the server
//! the cutoff and play are greyed, but pause is not: a question taken back
//! offline is taken back on the server once it is in reach. No panel has the
//! recent documents until the person adds them: they open as the buffer
//! does, one small picture each, and a tap goes there.

use stepanova_core::hash::Hash as Digest;
use stepanova_core::meta::Root;
use stepanova_core::profile::Docked;
use stepanova_core::profile::Hand;
use stepanova_core::session::Effort;
use stepanova_core::session::Params;
use stepanova_core::session::Tier;

use std::hash::Hash;

use crate::canvas::buffer::Buffer;
use crate::canvas::buffer::Entry;
use crate::ports::Visit;
use crate::ui::geom::Area;
use crate::ui::geom::Point;
use crate::ui::icon::Icon;
use crate::ui::ink::Mark;
use crate::ui::ink::Nib;
use crate::ui::ink::Width;
use crate::ui::layout::Axis;
use crate::ui::layout::Stack;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_S;
use crate::ui::widget;
use crate::ui::widget::Edge;
use crate::ui::widget::INSET;
use crate::ui::widget::Mode;
use crate::ui::widget::STATUS;
use stepanova_core::color::Color;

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
/// Whether an instrument is free, or not: see [`Id::Free`].
const MODES: [bool; 2] = [false, true];
const TOOLS: [Tool; 4] = [
    Tool::Pen,
    Tool::Highlighter,
    Tool::Eraser,
    Tool::Paste,
];
/// The items that go through the pages of a book, or the turns of a session.
const PAGING: [Item; 5] = [
    Item::Paging(Paging::First),
    Item::Paging(Paging::Previous),
    Item::Page,
    Item::Paging(Paging::Next),
    Item::Paging(Paging::Last),
];
/// The items that ask a session's questions.
const AGENT: [Item; 2] = [Item::Tool(Tool::Cutoff), Item::Prompt];
/// The code of the newest item there was when arrangements did not say yet
/// which they knew.
const UNSAID: u16 = 18;
/// The code of the newest item there is.
pub(crate) const NEWEST: u16 = 21;
/// What stands between an instrument and its parameters.
const RULE: Slot<'static> = Slot::Item(Item::Rule);
const THIN: f32 = 12.0;
const PAGE: f32 = 72.0;
/// The most items a panel may have, so that it stays on the screen,
/// however that is turned, and off the status indicator, with a tool's
/// parameters open, or a place between every two items.
pub(crate) const LONGEST: usize = 11;
/// How far the top panel keeps from the corner beside it: clear of the
/// status indicator, on whichever side that is.
const CORNER: i32 = STATUS.0 + 2 * INSET.0 + 14;
const OUTLINE: i32 = 2;
/// The least a panel on a side keeps from the top and the bottom.
const CLEAR: i32 = 8;
/// The least one on the right keeps from the top, where the status
/// indicator is, and one at the top from the sides, where other panels
/// are.
const UNDER: i32 = STATUS.1 + INSET.1 + 14 + CLEAR;
const BESIDE: i32 = 96;
/// How near where the design puts it a panel let go of goes back there.
const HOME: i32 = 24;
/// How finely a panel's place along its edge is kept.
const PARTS: i32 = 1000;
const TAB: i32 = 40;

/* ENUMERATIONS */

/// The widgets of a note's panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// A buffer entry, by its place, newest first.
    Entry(usize),
    /// How wide the instrument in hand marks, or erases.
    Width(Width),
    Color(Color),
    /// A highlighter colour.
    Tint(Color),
    /// Whether the highlighter keeps to where it is drawn, rather than to
    /// the text it is drawn across, or the eraser to where it goes, rather
    /// than taking all it touches, or what is pasted takes the size drawn
    /// for it, rather than its own.
    Free(bool),
    Panel(Edge),
    Tool(Tool),
    Grip(Edge),
    Paging(Paging),
    Effort(Effort),
    Tier(Tier),
    /// The prompt item.
    Prompt,
    /// One of the recent documents, latest first.
    Visit(usize),
    /// The outline item.
    Contents,
    /// The version item.
    Version,
    /// The recent documents item.
    Recent,
    Undo,
    Redo,
    /// The page item.
    Page,
    /// The previous document item.
    Back,
    /// The typography item.
    Type,
    /// While the panels are edited, the item at this place of the panel on
    /// this edge.
    Item(Edge, usize),
    /// Where the item in hand goes: before the item at this place of the
    /// panel on this edge.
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
    /// The documents opened last, to go to one.
    Recent,
    Undo,
    Redo,
    /// The page item: the page, or turn, on view, of how many.
    Page,
    /// The way back to the document read before this one.
    Back,
    /// The typography item: how an EPUB is set.
    Type,
    /// A separator between groups of items.
    Rule,
}

/// What the prompt item does in a session, as its glyph shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Prompt {
    /// Takes back the question waiting for its answer.
    Cancel,
    /// Sends the question.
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

/// One place in a panel: an item, or what the grip, the parameters of the
/// instrument in hand and the editing of the panels add to them.
#[derive(Clone, Copy, Debug)]
enum Slot<'a> {
    Entry(usize, &'a Entry, bool),
    Visit(usize, &'a Visit),
    Width(Width),
    Color(Color),
    Tint(Color),
    Free(bool),
    Item(Item),
    /// An item while the panels are edited, and its place.
    Held(Item, usize),
    Effort(Effort),
    Tier(Tier),
    /// Where the item in hand goes, by the place it takes.
    Plus(usize),
    Grip,
}

/// What the panels show of the note on view: its kind, its page, or turn, and
/// their count, if it has them, its agent if a session, the buffer, the
/// documents opened before it, whether there is one to go back to, and
/// whether it is past.
#[derive(Clone, Copy)]
pub(crate) struct State<'a> {
    pub(crate) pages: Option<(usize, usize)>,
    pub(crate) editing: Option<Editing>,
    pub(crate) agent: Option<Agent>,
    pub(crate) recent: &'a [Visit],
    pub(crate) buffer: &'a Buffer,
    pub(crate) past: bool,
    pub(crate) root: Root,
    pub(crate) back: bool,
}

/// How the panels look while they are edited: whether an item is in hand,
/// to be placed, and which of theirs it is, if one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Editing {
    pub(crate) from: Option<(Edge, usize)>,
    pub(crate) placing: bool,
}

/// Where along the edge it is seen on a panel can be, shut to its items: it
/// is `long`, starts no nearer the top or the left than `first`, ends by
/// `end`, and starts at `home` until it is moved.
#[derive(Clone, Copy)]
struct Track {
    first: i32,
    long: i32,
    home: i32,
    end: i32,
}

/// A panel laid out on the screen: what it shows and where, its frame, and
/// the edge it is seen on.
struct Laid<'a> {
    slots: Vec<Slot<'a>>,
    stack: Stack,
    frame: Area,
    edge: Edge,
}

/* API STRUCTURES */

/// The instruments, their settings, and what the panels show; and, while an
/// EPUB is read, on which there is no writing, the one that was in hand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Kit {
    pub(crate) panels: Panels,
    pub(crate) marker: Marker,
    pub(crate) rubber: Rubber,
    pub(crate) rested: Option<Tool>,
    pub(crate) before: Tool,
    pub(crate) held: Tool,
    pub(crate) cut: Params,
    pub(crate) hand: Hand,
    pub(crate) pen: Pen,
    /// Whether what is pasted takes the size of a box drawn for it, rather
    /// than its own.
    pub(crate) sizes: bool,
}

/// What the panels show: which are shut to their tabs, and whether the
/// parameters of the pen or highlighter, and of the cutoff, are open, and
/// the recent documents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Panels {
    pub(crate) params: bool,
    pub(crate) recent: bool,
    pub(crate) cut: bool,
    shut: u8,
}

/// A panel as it is arranged: its items in order, how far along its edge
/// the person put it, in thousandths of the room it has there, if they did,
/// and the edge the design docks it to for a right hand, which also names
/// it: an edge has one panel at most.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Panel {
    pub(crate) items: Vec<Item>,
    pub(crate) place: Option<u16>,
    pub(crate) edge: Edge,
}

/// The highlighter's settings; `free`, it never keeps to text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Marker {
    pub(crate) width: Width,
    pub(crate) color: Color,
    pub(crate) free: bool,
}

/// The eraser's settings; `free`, it takes only what it goes over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rubber {
    pub(crate) width: Width,
    pub(crate) free: bool,
}

/// The pen's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pen {
    pub(crate) width: Width,
    pub(crate) color: Color,
}

/* IMPLEMENTATIONS */

impl Default for Marker {
    fn default() -> Self {
        Self {
            width: Width::Medium,
            color: Color::Yellow,
            free: false,
        }
    }
}

impl Rubber {
    /// How far round the pen it erases, in pixels.
    pub(crate) fn reach(&self) -> i32 {
        match self.width {
            Width::Medium => 22,
            Width::Thick => 48,
            Width::Thin => 9,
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

    /// Puts the highlighter in hand for an instrument that is of no use on
    /// a document of kind `root`, and that one back on the next it is of use
    /// on, unless another was taken since.
    pub(crate) fn rest(&mut self, root: Root) {
        let useful = |tool: Tool| Item::Tool(tool).suits(root);
        match self.rested {
            None if !useful(self.held) => {
                self.rested = Some(self.held);
                self.held = Tool::Highlighter;
            },
            Some(tool) if useful(tool) => {
                self.rested = None;
                if self.held == Tool::Highlighter {
                    self.held = tool;
                }
            },
            _ => {},
        }
    }

    /// What the pen does with the held instrument.
    pub(crate) fn nib(&self) -> Nib {
        match self.held {
            Tool::Pen => Nib::Mark(Mark::ink(self.pen.width, self.pen.color)),
            Tool::Lasso | Tool::Rect | Tool::Cutoff => {
                Nib::Trace(Mark::trace())
            },
            Tool::Paste => Nib::Place,
            Tool::Highlighter => {
                let Marker { width, color, .. } = self.marker;
                Nib::Mark(Mark::highlight(width, color))
            },
            Tool::Eraser => Nib::Erase,
        }
    }

    /// Applies a tap on a panel widget. Returns the new nib if the pen now
    /// does something else.
    pub(crate) fn tap(&mut self, id: Id) -> Option<Nib> {
        self.panels.recent = id == Id::Recent && !self.panels.recent;
        match id {
            Id::Tool(tool) if tool == self.held => {
                let options = matches!(
                    tool,
                    Tool::Highlighter | Tool::Eraser | Tool::Paste | Tool::Pen
                );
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
                match self.held {
                    Tool::Highlighter => self.marker.width = width,
                    Tool::Eraser => self.rubber.width = width,
                    _ => self.pen.width = width,
                }
                self.armed()
            },
            Id::Free(free) => {
                match self.held {
                    Tool::Eraser => self.rubber.free = free,
                    Tool::Paste => self.sizes = free,
                    _ => self.marker.free = free,
                }
                None
            },
            Id::Color(color) => {
                self.pen.color = color;
                self.armed()
            },
            Id::Tint(color) => {
                self.marker.color = color;
                (self.held == Tool::Highlighter).then(|| self.nib())
            },
            Id::Grip(edge) => {
                self.panels.shut ^= edge.bit();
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
            Id::Type => None,
            Id::Item(..) | Id::Place(..) => None,
            Id::Back | Id::Recent | Id::Visit(_) => None,
            Id::Prompt => None,
            Id::Paging(_) | Id::Page | Id::Contents | Id::Entry(_) => None,
        }
    }
}

/// Adds `panels` on a `size` screen, with what `state` says of the note.
/// While they are edited, no instrument shows as held, every panel is open
/// with every item it has, and once an item is in hand, so is every place
/// it can go, on each edge.
pub(crate) fn view<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    (kit, panels): (&Kit, &[Panel]),
    state: &State<'_>,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    panels
        .iter()
        .for_each(|panel| draw(scene, size, kit, panel, state));
    let placing = state
        .editing
        .is_some_and(|editing| editing.placing);
    [Edge::Left, Edge::Right, Edge::Top]
        .into_iter()
        .filter(|edge| {
            placing
                && panels
                    .iter()
                    .all(|p| p.edge != *edge)
        })
        .for_each(|edge| {
            draw(
                scene,
                size,
                kit,
                &Panel::new(Vec::new(), edge),
                state,
            );
        });
}

/// Where the panel on `edge` of `panels` shows, open, on a `size` screen.
pub(crate) fn frame(
    size: (i32, i32),
    (kit, panels): (&Kit, &[Panel]),
    state: &State<'_>,
    edge: Edge,
) -> Option<Area> {
    let panel = panels
        .iter()
        .find(|panel| panel.edge == edge)?;
    Some(laid(size, kit, panel, state).frame)
}

/// The panels documents of kind `root` have until the person arranges them
/// otherwise: a note's markup and edit panels, and a book's reading panel
/// or a session's agent panel beside them.
pub(crate) fn arranged(root: Root) -> Vec<Panel> {
    let tools = TOOLS.map(Item::Tool).into_iter();
    let markup = tools.filter(|item| item.suits(root));
    let markup = Panel::new(markup.collect(), Edge::Left);
    let edit = vec![
        Item::Back,
        Item::Rule,
        Item::Undo,
        Item::Redo,
        Item::Tool(Tool::Lasso),
        Item::Tool(Tool::Rect),
        Item::Version,
    ];
    completed(vec![markup, Panel::new(edit, Edge::Top)], root)
}

/// `panels`, arranged for documents of any kind, with what those of kind
/// `root` need of their own added on the right, each group of it they have
/// none of: a session is never without its cutoff and prompt, nor its
/// paging, nor a book its paging and outline, nor an EPUB its typography.
pub(crate) fn completed(panels: Vec<Panel>, root: Root) -> Vec<Panel> {
    let turns = PAGING.to_vec();
    let own = match root {
        Root::Epub | Root::Pdf => {
            vec![[&PAGING[..], &[Item::Rule, Item::Contents]].concat()]
        },
        Root::Session => vec![AGENT.to_vec(), turns],
        Root::Canvas => Vec::new(),
    };
    let mut panels = own
        .into_iter()
        .fold(panels, |mut panels, group| {
            let has = |panel: &Panel| {
                panel
                    .items
                    .iter()
                    .any(|item| *item != Item::Rule && group.contains(item))
            };
            if !panels.iter().any(has) {
                join(&mut panels, Panel::new(group, Edge::Right));
            }
            panels
        });
    if root == Root::Epub {
        typeset(&mut panels);
    }
    panels
}

/// `panels`, which the person arranged for documents of kind `root` when
/// the newest item there was had code `knew`, 0 if they do not say, with
/// what documents of that kind have come to have since: at the start of the
/// panel where it is by default, or of whichever has room for it.
pub(crate) fn caught(panels: Vec<Panel>, root: Root, knew: u16) -> Vec<Panel> {
    if knew >= NEWEST {
        return panels;
    }
    let mut panels = match (knew, root) {
        (0, Root::Session) => completed(panels, root),
        _ => panels,
    };
    let news = arranged(root)
        .into_iter()
        .flat_map(|panel| {
            let edge = panel.edge;
            panel
                .items
                .into_iter()
                .map(move |item| (item, edge))
        })
        .filter(|(item, _)| item.code() > knew.max(UNSAID));
    news.for_each(|(item, edge)| {
        let held = panels
            .iter()
            .any(|panel| panel.items.contains(&item));
        let roomy = |panel: &&mut Panel| panel.items.len() + 2 <= LONGEST;
        let there = panels
            .iter_mut()
            .filter(roomy)
            .min_by_key(|panel| panel.edge != edge);
        if let Some(panel) = there.filter(|_| !held) {
            panel
                .items
                .splice(0..0, [item, Item::Rule]);
        }
    });
    panels
}

/// Adds the typography item to `panels`, unless they have it: after the
/// outline, or else at the end of the first with room for it.
fn typeset(panels: &mut [Panel]) {
    let has = panels
        .iter()
        .any(|panel| panel.items.contains(&Item::Type));
    let place = |panel: &Panel| {
        let after = panel
            .items
            .iter()
            .position(|item| *item == Item::Contents);
        after.map(|n| n + 1)
    };
    let roomy = |panel: &&mut Panel| panel.items.len() < LONGEST;
    let panel = panels
        .iter_mut()
        .filter(roomy)
        .min_by_key(|panel| place(panel).is_none());
    if let (false, Some(panel)) = (has, panel) {
        let at = place(panel).unwrap_or(panel.items.len());
        panel.items.insert(at, Item::Type);
    }
}

/// The edge a panel on `from` goes to when it is let go of at `to` on a
/// `size` screen, as the design names it, for the hand `kit` writes with:
/// its own while the finger keeps along it, up to the corners, and
/// otherwise the nearest, never the bottom.
pub(crate) fn nearest(
    kit: &Kit,
    from: Edge,
    to: Point,
    size: (i32, i32),
) -> Edge {
    let gaps = [
        (to.x, Edge::Left),
        (size.0 - to.x, Edge::Right),
        (to.y, Edge::Top),
    ]
    .map(|(gap, shown)| (gap, side(kit, shown)));
    let along = gaps
        .iter()
        .any(|(gap, edge)| *edge == from && *gap < BESIDE);
    match along {
        true => from,
        false => gaps
            .into_iter()
            .min_by_key(|(gap, _)| *gap)
            .map_or(from, |(_, edge)| edge),
    }
}

/// `panels`, as they show on a `size` screen, with the one on `from` where
/// a finger that took hold of it at `start` let go of it at `to`: as far
/// along its edge as it was dragged, or, if another is nearer, docked there,
/// at the end of the panel on it, if any. None if it is there already, or
/// that panel would run off the screen.
pub(crate) fn docked(
    size: (i32, i32),
    (kit, panels): (&Kit, &[Panel]),
    state: &State<'_>,
    from: Edge,
    (start, to): (Point, Point),
) -> Option<Vec<Panel>> {
    let edge = nearest(kit, from, to, size);
    let (moving, mut rest): (Vec<Panel>, Vec<Panel>) = panels
        .iter()
        .cloned()
        .partition(|panel| panel.edge == from);
    let was = moving.into_iter().next()?;
    let moved = Panel {
        edge,
        ..was.clone()
    };
    let track = Track::of(size, kit, &moved, state);
    let along = |p: Point| match edge.axis() {
        Axis::Horizontal => p.x,
        Axis::Vertical => p.y,
    };
    let at = match edge == from {
        true => track.start(was.place) + along(to) - along(start),
        false => along(to) - track.long / 2,
    };
    let place = track.place(at);
    let still = edge == from && place == was.place;
    let long = moved.items.len();
    let fits = rest
        .iter()
        .filter(|panel| panel.edge == edge)
        .all(|panel| panel.items.len() + long <= LONGEST);
    merge(&mut rest, Panel { place, ..moved });
    (!still && fits).then_some(rest)
}

/// Adds `panel` to `panels`, its items at the end of the panel on its
/// edge, if there is one.
fn merge(panels: &mut Vec<Panel>, panel: Panel) {
    let there = panels
        .iter_mut()
        .find(|there| there.edge == panel.edge);
    match there {
        Some(there) => there.items.extend(panel.items),
        None => panels.push(panel),
    }
}

/// As [`merge`], the added items apart from those there.
fn join(panels: &mut Vec<Panel>, mut panel: Panel) {
    let shared = panels
        .iter()
        .any(|there| there.edge == panel.edge);
    if shared {
        panel.items.insert(0, Item::Rule);
    }
    merge(panels, panel);
}

/* Utilities for view */

/// Adds `panel` on a `size` screen: open, or shut to a tab that shows the
/// instrument in hand if it holds it.
fn draw<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    kit: &Kit,
    panel: &Panel,
    state: &State<'_>,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    let Laid {
        slots,
        stack,
        frame,
        edge,
    } = laid(size, kit, panel, state);
    if kit.panels.shut(panel.edge) && state.editing.is_none() {
        let held = Item::Tool(kit.held);
        let icon = panel
            .items
            .contains(&held)
            .then(|| kit.held.icon());
        let id = Id::Grip(panel.edge).into();
        widget::tab(scene, id, tab(edge, frame, size.0), edge, icon);
        return;
    }
    widget::panel(scene, Id::Panel(panel.edge).into(), frame, edge);
    slots
        .iter()
        .zip(stack.items)
        .for_each(|(slot, area)| {
            place(scene, *slot, area, kit, panel.edge, state)
        });
}

/// Lays `panel` out on a `size` screen, open: its grip, its items the note
/// can use, and the parameters of the instrument in hand; or, while it is
/// edited, every item, between the places the one in hand can go. Opening
/// the parameters moves no item from under the finger, unless the panel
/// would leave the screen: they follow the items, or come before them if
/// there is too little room after them and more before.
fn laid<'a>(
    size: (i32, i32),
    kit: &Kit,
    panel: &Panel,
    state: &State<'a>,
) -> Laid<'a> {
    let edge = side(kit, panel.edge);
    let axis = panel.edge.axis();
    let mut slots = vec![Slot::Grip];
    slots.extend(listed(panel, state));
    let mut options = match state.editing {
        None => extension(panel, kit, state),
        Some(_) => Vec::new(),
    };
    let track = Track::of(size, kit, panel, state);
    let start = track.start(panel.place);
    let added = lengths(&options, axis);
    let (before, after) = (
        start - track.first,
        track.end - start - track.long,
    );
    let ahead = !options.is_empty() && added > after && before > after;
    let start = match ahead {
        false => {
            slots.extend(options);
            start
        },
        true => {
            options.rotate_left(1);
            slots.splice(1..1, options);
            start - added
        },
    };
    let stack = Stack::new(
        axis,
        widget::PAD,
        widget::GAP,
        &sizes(&slots, axis),
    );
    let (w, h) = stack.size;
    let at = |long| {
        start
            .max(track.first)
            .min(track.end - long)
    };
    let (x, y) = match edge {
        Edge::Right => (size.0 - w + OUTLINE, at(h)),
        Edge::Left => (-OUTLINE, at(h)),
        Edge::Top => (at(w), -OUTLINE),
    };
    Laid {
        frame: Area::sized(x, y, w, h),
        stack: stack.at(x, y),
        slots,
        edge,
    }
}

/// How large `slots` are in a panel that runs along `axis`.
fn sizes(slots: &[Slot], axis: Axis) -> Vec<(f32, f32)> {
    slots
        .iter()
        .map(|slot| slot.size(axis))
        .collect()
}

/// How much longer `slots` make a panel that runs along `axis`.
fn lengths(slots: &[Slot], axis: Axis) -> i32 {
    let long: f32 = sizes(slots, axis)
        .into_iter()
        .map(|(w, h)| match axis {
            Axis::Horizontal => w + widget::GAP,
            Axis::Vertical => h + widget::GAP,
        })
        .sum();
    long.round() as i32
}

/// The items `panel` shows: those the note can use; or, while the panels
/// are edited, every one, between the places the one in hand can go.
fn listed<'a>(panel: &Panel, state: &State<'_>) -> Vec<Slot<'a>> {
    let items = panel.items.iter().copied();
    let Some(editing) = state.editing else {
        return items
            .filter(|item| item.fits(state))
            .map(Slot::Item)
            .collect();
    };
    let plus = |n| {
        editing
            .placing
            .then_some(Slot::Plus(n))
    };
    items
        .zip(0..)
        .flat_map(|(item, n)| [plus(n), Some(Slot::Held(item, n))])
        .chain([plus(panel.items.len())])
        .flatten()
        .collect()
}

/// The parameters of the instrument in hand, if `panel` holds it and they
/// are open: the pen's widths and colours, the highlighter's widths, modes
/// (but on an EPUB, where it always keeps to text) and colours, the eraser's
/// widths and modes, the buffer to paste from, or, while the cutoff's are
/// open, the tiers and efforts to ask with; after a rule. The recent
/// documents, if they are open, come instead.
fn extension<'a>(panel: &Panel, kit: &Kit, state: &State<'a>) -> Vec<Slot<'a>> {
    if kit.panels.recent && panel.items.contains(&Item::Recent) {
        let visits = state.recent.iter().enumerate();
        return [RULE]
            .into_iter()
            .chain(visits.map(|(n, visit)| Slot::Visit(n, visit)))
            .collect();
    }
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
    let modes = match state.root {
        Root::Epub => &[][..],
        _ => &[Slot::Free(false), Slot::Free(true), RULE],
    };
    let options: Vec<Slot> = match held {
        Some(Tool::Pen) if kit.panels.params => WIDTHS
            .map(Slot::Width)
            .into_iter()
            .chain([RULE])
            .chain(COLORS.map(Slot::Color))
            .collect(),
        Some(Tool::Highlighter) if kit.panels.params => WIDTHS
            .map(Slot::Width)
            .into_iter()
            .chain([RULE])
            .chain(modes.iter().copied())
            .chain(TINTS.map(Slot::Tint))
            .collect(),
        Some(Tool::Eraser) if kit.panels.params => WIDTHS
            .map(Slot::Width)
            .into_iter()
            .chain([RULE])
            .chain(MODES.map(Slot::Free))
            .collect(),
        Some(tool) if tool.places() => {
            let modes = MODES.map(Slot::Free);
            let shown = kit.panels.params && !entries.is_empty();
            modes
                .into_iter()
                .chain([RULE])
                .filter(|_| shown)
                .chain(
                    entries
                        .iter()
                        .enumerate()
                        .map(|(n, e)| Slot::Entry(n, e, chosen == Some(n))),
                )
                .collect()
        },
        _ if holds(Tool::Cutoff) && kit.panels.cut => Tier::ALL
            .map(Slot::Tier)
            .into_iter()
            .chain([RULE])
            .chain(Effort::ALL.map(Slot::Effort))
            .collect(),
        _ => Vec::new(),
    };
    let shown = !state.past && !options.is_empty();
    [RULE]
        .into_iter()
        .chain(options)
        .filter(|_| shown)
        .collect()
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

/// The tab of a panel docked to `edge`, whose frame open is `frame`, on a
/// screen `width` wide.
fn tab(edge: Edge, frame: Area, width: i32) -> Area {
    let (x, y, ..) = frame.bounds().unwrap_or_default();
    match edge {
        Edge::Left => Area::sized(-OUTLINE, y, TAB + OUTLINE, TAB),
        Edge::Right => Area::sized(width - TAB, y, TAB + OUTLINE, TAB),
        Edge::Top => Area::sized(x, -OUTLINE, TAB, TAB + OUTLINE),
    }
}

impl Kit {
    /// The nib, if what is in hand marks: its settings are the nib's.
    fn armed(&self) -> Option<Nib> {
        let marks = matches!(self.held, Tool::Highlighter | Tool::Pen);
        marks.then(|| self.nib())
    }
}

impl Panels {
    /// Whether the panel on `edge` is shut to its tab.
    pub(crate) fn shut(&self, edge: Edge) -> bool {
        self.shut & edge.bit() != 0
    }

    /// Opens the panels on `edges`.
    pub(crate) fn open(&mut self, edges: [Edge; 2]) {
        edges
            .into_iter()
            .for_each(|edge| self.shut &= !edge.bit());
    }
}

impl Edge {
    /// The bit standing for the panel on this edge among those shut.
    fn bit(self) -> u8 {
        match self {
            Edge::Right => 1,
            Edge::Left => 2,
            Edge::Top => 4,
        }
    }

    /// The way a panel on this edge runs.
    fn axis(self) -> Axis {
        match self {
            Edge::Left | Edge::Right => Axis::Vertical,
            Edge::Top => Axis::Horizontal,
        }
    }
}

impl Track {
    /// Where `panel` can be along its edge on a `size` screen: from corner
    /// to corner, clear of the status indicator and of the panels on other
    /// edges. The design puts one on a side in its middle, and one at the
    /// top by the corner on the side of the writing hand.
    fn of(
        size: (i32, i32),
        kit: &Kit,
        panel: &Panel,
        state: &State<'_>,
    ) -> Self {
        let axis = panel.edge.axis();
        let mut slots = vec![Slot::Grip];
        slots.extend(listed(panel, state));
        let (w, h) = Stack::new(
            axis,
            widget::PAD,
            widget::GAP,
            &sizes(&slots, axis),
        )
        .size;
        let (long, first, end) = match side(kit, panel.edge) {
            Edge::Right => (h, UNDER, size.1 - CLEAR),
            Edge::Left => (h, CLEAR, size.1 - CLEAR),
            Edge::Top => (w, BESIDE, size.0 - CORNER),
        };
        let home = match (axis, kit.hand) {
            (Axis::Horizontal, Hand::Right) => end - long,
            (Axis::Horizontal, Hand::Left) => CORNER,
            (Axis::Vertical, _) => (size.1 - long) / 2,
        };
        Self {
            first,
            long,
            home,
            end,
        }
    }

    /// How far the panel can move.
    fn room(&self) -> i32 {
        (self.end - self.first - self.long).max(1)
    }

    /// Where a panel at `place` starts.
    fn start(&self, place: Option<u16>) -> i32 {
        place.map_or(self.home, |place| {
            let parts = i32::from(place).min(PARTS);
            self.first + (self.room() * parts + PARTS / 2) / PARTS
        })
    }

    /// The place of a panel let go of where it would start at `at`: none if
    /// that is about where the design puts it.
    fn place(&self, at: i32) -> Option<u16> {
        let along = (at - self.first).clamp(0, self.room());
        let home = (self.first + along - self.home).abs() < HOME;
        (!home).then_some((along * PARTS / self.room()) as u16)
    }
}

impl Panel {
    /// A panel of `items` where the design puts it on `edge`.
    pub(crate) fn new(items: Vec<Item>, edge: Edge) -> Self {
        Self {
            place: None,
            items,
            edge,
        }
    }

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
        Some(Self {
            place: docked.place,
            items,
            edge,
        })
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
        Docked {
            place: self.place,
            items,
            edge,
        }
    }
}

impl Item {
    /// Every item.
    const ALL: [Item; 21] = [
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
        Item::Back,
        Item::Recent,
        Item::Type,
    ];

    /// The item's code in a kept preset, which never changes, and is never
    /// another's.
    fn code(self) -> u16 {
        match self {
            Item::Tool(Tool::Highlighter) => 2,
            Item::Paging(Paging::Previous) => 16,
            Item::Tool(Tool::Eraser) => 3,
            Item::Tool(Tool::Cutoff) => 7,
            Item::Paging(Paging::First) => 15,
            Item::Paging(Paging::Next) => 17,
            Item::Paging(Paging::Last) => 18,
            Item::Tool(Tool::Paste) => 4,
            Item::Tool(Tool::Lasso) => 5,
            Item::Tool(Tool::Rect) => 6,
            Item::Tool(Tool::Pen) => 1,
            Item::Contents => 12,
            Item::Version => 10,
            Item::Prompt => 11,
            Item::Recent => 20,
            Item::Undo => 8,
            Item::Redo => 9,
            Item::Page => 13,
            Item::Type => 21,
            Item::Rule => 14,
            Item::Back => 19,
        }
    }

    /// The item `code` stands for, if this build knows it.
    fn of(code: u16) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|item| item.code() == code)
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
            Item::Type => "Typography",
            Item::Contents => "Outline",
            Item::Recent => "Recent documents",
            Item::Back => "Previous document",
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
            Item::Recent => Some(Icon::Pile),
            Item::Back => Some(Icon::Back),
            Item::Undo => Some(Icon::Undo),
            Item::Redo => Some(Icon::Redo),
            Item::Type => Some(Icon::Type),
            Item::Page | Item::Rule => None,
        }
    }

    /// Whether a document of kind `root` can use the item: paging needs
    /// pages or turns, the outline a book's pages, how it is set an EPUB's,
    /// the cutoff and the prompt a session, and the pen and what is pasted go
    /// on anything but an EPUB.
    fn suits(self, root: Root) -> bool {
        match self {
            Item::Tool(Tool::Cutoff) | Item::Prompt => root == Root::Session,
            Item::Tool(Tool::Paste | Tool::Pen) => root != Root::Epub,
            Item::Contents => matches!(root, Root::Epub | Root::Pdf),
            Item::Paging(_) | Item::Page => root != Root::Canvas,
            Item::Type => root == Root::Epub,
            _ => true,
        }
    }

    /// Whether the note on view can use the item.
    fn fits(self, state: &State<'_>) -> bool {
        self.suits(state.root)
    }

    /// What a tap on the item is, on a panel on `edge`.
    fn id(self, edge: Edge) -> Id {
        match self {
            Item::Paging(turn) => Id::Paging(turn),
            Item::Tool(tool) => Id::Tool(tool),
            Item::Contents => Id::Contents,
            Item::Version => Id::Version,
            Item::Rule => Id::Panel(edge),
            Item::Prompt => Id::Prompt,
            Item::Recent => Id::Recent,
            Item::Undo => Id::Undo,
            Item::Redo => Id::Redo,
            Item::Page => Id::Page,
            Item::Back => Id::Back,
            Item::Type => Id::Type,
        }
    }

    /// Whether the item can be used now, and is in hand: what changes the
    /// note cannot while a past version is on view, nor the cutoff while
    /// it cannot cut, nor the prompt with nothing to send or take back, nor
    /// the ways to other documents with none to go to.
    fn mode(self, kit: &Kit, state: &State<'_>) -> Mode {
        let agent = state.agent;
        let live = match self {
            Item::Tool(Tool::Lasso | Tool::Rect) => true,
            Item::Tool(Tool::Cutoff) => agent.is_some_and(|a| a.cuts),
            Item::Prompt => agent.is_some_and(|a| a.prompt != Prompt::Idle),
            Item::Recent => !state.recent.is_empty(),
            Item::Back => state.back,
            Item::Tool(_) | Item::Undo | Item::Redo => !state.past,
            _ => true,
        };
        match self {
            Item::Tool(Tool::Cutoff) | Item::Prompt if state.past => {
                Mode::Greyed
            },
            _ if !live => Mode::Greyed,
            Item::Recent => Mode::Toggle(kit.panels.recent),
            Item::Tool(tool) => Mode::Toggle(tool == kit.held),
            _ => Mode::Button,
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

impl Width {
    /// An eraser as wide.
    fn rubber(self) -> Icon {
        match self {
            Width::Medium => Icon::Round(1),
            Width::Thick => Icon::Round(2),
            Width::Thin => Icon::Round(0),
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
            (Slot::Item(Item::Rule), Axis::Horizontal) => (THIN, widget::ITEM),
            (Slot::Item(Item::Rule), _) => (widget::ITEM, THIN),
            (Slot::Item(Item::Page), _) => (widget::ITEM, PAGE),
            (Slot::Grip, _) => widget::grip_size(axis),
            _ => (widget::ITEM, widget::ITEM),
        }
    }
}

/// Adds `slot` in `area` of the panel on `edge`.
fn place<I>(
    scene: &mut Scene<I>,
    slot: Slot<'_>,
    area: Area,
    kit: &Kit,
    edge: Edge,
    state: &State<'_>,
) where
    I: Copy + Eq + Hash + From<Id>,
{
    match slot {
        Slot::Item(Item::Page) => {
            let (current, total) = state.pages.unwrap_or_default();
            widget::paging(scene, Id::Page.into(), area, current, total);
        },
        Slot::Item(Item::Rule) => {
            widget::rule(scene, Id::Panel(edge).into(), area);
        },
        Slot::Item(item) => {
            let icon = match (item, state.agent) {
                (Item::Version, _) if state.past => Icon::Past,
                (Item::Prompt, Some(agent)) => agent.prompt.icon(),
                _ => item.icon().unwrap_or(Icon::Plus),
            };
            let mode = item.mode(kit, state);
            widget::item(scene, item.id(edge).into(), area, icon, mode);
        },
        Slot::Held(item, n) => {
            let from = state
                .editing
                .and_then(|editing| editing.from);
            let id = Id::Item(edge, n).into();
            tile(scene, id, area, item, from == Some((edge, n)));
        },
        Slot::Plus(n) => {
            let id = Id::Place(edge, n).into();
            widget::item(scene, id, area, Icon::Plus, Mode::Button);
        },
        Slot::Width(width) => {
            let (now, icon) = match kit.held {
                Tool::Highlighter => (kit.marker.width, width.icon()),
                Tool::Eraser => (kit.rubber.width, width.rubber()),
                _ => (kit.pen.width, width.icon()),
            };
            let id = Id::Width(width).into();
            widget::option(scene, id, area, icon, width == now);
        },
        Slot::Free(free) => {
            let (now, icons) = match kit.held {
                Tool::Eraser => (kit.rubber.free, [Icon::Whole, Icon::Part]),
                Tool::Paste => (kit.sizes, [Icon::Natural, Icon::Fitted]),
                _ => (kit.marker.free, [Icon::Text, Icon::Free]),
            };
            let icon = icons[usize::from(free)];
            widget::option(
                scene,
                Id::Free(free).into(),
                area,
                icon,
                free == now,
            );
        },
        Slot::Color(color) => {
            let chosen = color == kit.pen.color;
            let id = Id::Color(color).into();
            widget::swatch(scene, id, area, color.rgb(), chosen);
        },
        Slot::Tint(color) => {
            let chosen = color == kit.marker.color;
            let id = Id::Tint(color).into();
            widget::swatch(scene, id, area, color.tint(), chosen);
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
        Slot::Visit(n, visit) => {
            let id = Id::Visit(n).into();
            widget::cover(scene, id, area, visit.mini.as_ref());
        },
        Slot::Entry(n, entry, chosen) => {
            let id = Id::Entry(n).into();
            let mini = (entry.mini.as_ref(), entry.linked());
            widget::entry(scene, id, area, mini, chosen);
        },
        Slot::Grip => {
            widget::grip(scene, Id::Grip(edge).into(), area, edge.axis());
        },
    }
}

/// Adds `item` in `cell` as it looks while the panels are edited, filled
/// while in hand: its icon, a page number, or a line for a separator.
pub(crate) fn tile<I>(
    scene: &mut Scene<I>,
    id: I,
    cell: Area,
    item: Item,
    held: bool,
) where
    I: Copy + Eq + Hash,
{
    if let Some(icon) = item.icon() {
        return widget::item(scene, id, cell, icon, Mode::Toggle(held));
    }
    let ink = if held { PAPER } else { LINE_STRONG };
    if held {
        scene.push(id, cell, Look::fill(FILL_INVERSE, RADIUS_S));
    }
    let (x0, y0, x1, y1) = cell.bounds().unwrap_or_default();
    let middle = (y0 + y1) / 2;
    match item {
        Item::Rule => {
            let line = Area::new(x0 + 14, middle - 1, x1 - 14, middle);
            scene.push(id, line, Look::fill(ink, 0.0));
        },
        _ => {
            let look = Look::label("12", BODY, ink, Align::Center);
            scene.push(id, cell.grow(-8), look);
        },
    }
    scene.target(id, cell);
}

/// Where `item` stands in `all`, counting from one: the level its icon
/// shows.
fn level<T: PartialEq>(all: &[T], item: T) -> u8 {
    all.iter()
        .position(|x| *x == item)
        .map_or(1, |n| n as u8 + 1)
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::canvas::buffer::test::taken;
    use std::collections::HashMap;
    use stepanova_core::hash::DocID;

    /// The panels of a document of kind `root`, as they are at first.
    fn drawn(
        kit: &Kit,
        root: Root,
        agent: Option<Agent>,
        buffer: &Buffer,
    ) -> Scene<Id> {
        let state = State {
            editing: None,
            pages: agent.map(|_| (1, 1)),
            past: false,
            recent: &[],
            back: false,
            buffer,
            agent,
            root,
        };
        let mut scene = Scene::new();
        view(
            &mut scene,
            (1620, 2160),
            (kit, &arranged(root)),
            &state,
        );
        scene
    }

    fn session(kit: &Kit, prompt: Prompt) -> Scene<Id> {
        offered(kit, Agent { prompt, cuts: true })
    }

    /// The scene of a session whose agent panel offers `agent`.
    fn offered(kit: &Kit, agent: Agent) -> Scene<Id> {
        drawn(
            kit,
            Root::Session,
            Some(agent),
            &Buffer::default(),
        )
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
    fn a_session_has_the_agent_panel_on_the_right() {
        let mut kit = Kit::default();
        let shown = session(&kit, Prompt::Send);
        let middle = |scene: &Scene<Id>, id| scene.find(id);
        let cutoff = middle(&shown, Id::Tool(Tool::Cutoff)).unwrap();
        let prompt = middle(&shown, Id::Prompt).unwrap();
        assert_eq!((cutoff.x, prompt.x), (1586, 1586), "as designed");
        assert_eq!(prompt.y - cutoff.y, 62);
        assert_eq!(shown.hit(cutoff), Some(Id::Tool(Tool::Cutoff)));
        assert_eq!(shown.hit(prompt), Some(Id::Prompt));
        let page = middle(&shown, Id::Page).unwrap();
        assert!(page.y > prompt.y, "its turns, under those");
        let inert = Some(Id::Panel(Edge::Right));
        let idle = session(&kit, Prompt::Idle);
        assert_eq!(idle.hit(prompt), inert, "greyed");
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
        assert_eq!(offline.hit(cutoff), inert, "but no cutoff");
        assert_eq!(scene(&kit).hit(cutoff), None, "a note has none");
        kit.tap(Id::Tool(Tool::Cutoff));
        assert_eq!(kit.held, Tool::Cutoff);
        kit.tap(Id::Tool(Tool::Cutoff));
        assert!(kit.panels.cut, "its parameters open");
        let shown = session(&kit, Prompt::Send);
        assert_eq!(
            shown.hit(cutoff),
            Some(Id::Tool(Tool::Cutoff)),
            "under the finger still"
        );
        let picks = [
            Id::Tier(Tier::Strongest),
            Id::Effort(Effort::High),
        ];
        picks.into_iter().for_each(|id| {
            let at = middle(&shown, id).unwrap();
            assert_eq!(shown.hit(at), Some(id));
            kit.tap(id);
        });
        assert_eq!(kit.cut.tier, Tier::Strongest);
        assert_eq!(kit.cut.effort, Effort::High);
    }

    fn scene(kit: &Kit) -> Scene<Id> {
        drawn(kit, Root::Canvas, None, &Buffer::default())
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
        assert_eq!(scene.hit(Point::new(1191, 33)), Some(Id::Undo));
        assert_eq!(scene.hit(Point::new(1253, 33)), Some(Id::Redo));
        let lasso = scene.hit(Point::new(1315, 33));
        assert_eq!(lasso, Some(Id::Tool(Tool::Lasso)));
        let rect = scene.hit(Point::new(1377, 33));
        assert_eq!(rect, Some(Id::Tool(Tool::Rect)));
        assert_eq!(scene.hit(Point::new(1439, 33)), Some(Id::Version));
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
        let thick = scene.hit(Point::new(33, 1390));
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
        assert_eq!(kit.rubber.width, Width::Thin);
        assert_eq!(kit.pen.width, Width::Medium, "the pen's stays");
        kit.tap(Id::Tool(Tool::Highlighter));
        let wide = kit.tap(Id::Width(Width::Thick));
        let mark = Mark::highlight(Width::Thick, Color::Yellow);
        assert_eq!(wide, Some(Nib::Mark(mark)));
        kit.tap(Id::Tool(Tool::Pen));
        kit.tap(Id::Tool(Tool::Pen));
        assert!(!kit.panels.params);
    }

    #[test]
    fn the_highlighter_has_colours_of_its_own() {
        let mut kit = Kit::default();
        let nib = kit.tap(Id::Tool(Tool::Highlighter));
        let yellow = Mark::highlight(Width::Medium, Color::Yellow);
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
        let mark = Mark::highlight(Width::Medium, Color::Pink);
        assert_eq!(nib, Some(Nib::Mark(mark)));
        assert_eq!(kit.pen.color, Color::Black, "the pen's stays");
        let paint = mark.paint;
        assert_eq!(paint.shown(), Color::Pink.tint(), "dries pink");
    }

    #[test]
    fn every_item_keeps_the_code_it_is_stored_as() {
        let codes = Item::ALL.map(Item::code);
        let pinned: Vec<u16> = (1..=NEWEST).collect();
        assert_eq!(
            codes.to_vec(),
            pinned,
            "as docs/format.md lists them"
        );
        let read = codes.map(Item::of);
        assert_eq!(read, Item::ALL.map(Some));
        assert_eq!(Item::of(NEWEST + 1), None);
    }

    const SIZE: (i32, i32) = (1620, 2160);
    const PEN: Item = Item::Tool(Tool::Pen);

    /// `panels` once the one on `from` is dragged from `start` to `to`.
    fn dragged(
        panels: &[Panel],
        from: Edge,
        (start, to): (Point, Point),
    ) -> Option<Vec<Panel>> {
        let buffer = Buffer::default();
        let kit = Kit::default();
        let state = shown(&buffer);
        docked(SIZE, (&kit, panels), &state, from, (start, to))
    }

    fn shown(buffer: &Buffer) -> State<'_> {
        State {
            pages: Some((1, 9)),
            recent: &[],
            back: true,
            editing: None,
            agent: None,
            root: Root::Pdf,
            past: false,
            buffer,
        }
    }

    /// Where the panel of `panels` on `edge` shows with `kit`.
    fn framed(kit: &Kit, panels: &[Panel], edge: Edge) -> Area {
        let buffer = Buffer::default();
        frame(SIZE, (kit, panels), &shown(&buffer), edge).unwrap()
    }

    #[test]
    fn a_panel_docks_at_an_edge_or_merges_if_both_fit() {
        let at = |edge| match edge {
            Edge::Left => Point::new(20, 1000),
            Edge::Right => Point::new(1600, 1000),
            Edge::Top => Point::new(800, 20),
        };
        let dock = |panels: &[Panel], from, to| {
            dragged(panels, from, (at(from), at(to)))
        };
        let note = arranged(Root::Canvas);
        let merged = dock(&note, Edge::Left, Edge::Top).unwrap();
        assert_eq!(merged.len(), 1, "one panel: {merged:?}");
        assert_eq!(merged[0].items.len(), LONGEST);
        assert_eq!(
            merged[0].items[7],
            Item::Tool(Tool::Pen),
            "at the end"
        );
        let moved = dock(&note, Edge::Left, Edge::Right).unwrap();
        assert_eq!(moved[1].edge, Edge::Right, "{moved:?}");
        assert_eq!(dock(&note, Edge::Left, Edge::Left), None, "there");
        let book = dock(&arranged(Root::Pdf), Edge::Left, Edge::Top);
        let full = dock(&book.unwrap(), Edge::Right, Edge::Top);
        assert_eq!(full, None, "it would run off the screen");
    }

    #[test]
    fn one_panel_too_long_leaves_the_others_free_to_move() {
        let short = |edge| Panel::new(vec![Item::Undo, Item::Redo], edge);
        let long = Panel::new(vec![Item::Undo; LONGEST + 1], Edge::Right);
        let panels = vec![short(Edge::Left), long];
        let (from, top) = (Point::new(20, 1000), Point::new(800, 20));
        let moved = dragged(&panels, Edge::Left, (from, top));
        assert_eq!(moved.map(|panels| panels.len()), Some(2));
        let beside = Point::new(1600, 1000);
        assert_eq!(dragged(&panels, Edge::Left, (from, beside)), None);
    }

    #[test]
    fn a_panel_goes_along_its_edge_as_far_as_it_is_dragged() {
        let kit = Kit::default();
        let book = arranged(Root::Pdf);
        let slid = |edge, (dx, dy)| {
            let start = framed(&kit, &book, edge)
                .bounds()
                .map(|(x, y, ..)| Point::new(x + 20, y + 20))
                .unwrap();
            let to = Point::new(start.x + dx, start.y + dy);
            let panels = dragged(&book, edge, (start, to))?;
            assert_eq!(panels.len(), 3, "none is merged");
            let (was, is) = (
                framed(&kit, &book, edge),
                framed(&kit, &panels, edge),
            );
            let ((x, y, ..), (nx, ny, ..)) =
                (was.bounds().unwrap(), is.bounds().unwrap());
            Some((nx - x, ny - y))
        };
        let near = |by: Option<(i32, i32)>, (dx, dy): (i32, i32)| {
            let (x, y) = by.unwrap();
            assert!(
                (x - dx).abs() < 3 && (y - dy).abs() < 3,
                "{x} {y}"
            );
        };
        near(slid(Edge::Left, (0, 300)), (0, 300));
        near(slid(Edge::Left, (30, -400)), (0, -400));
        near(slid(Edge::Right, (0, 200)), (0, 200));
        near(slid(Edge::Top, (-500, 0)), (-500, 0));
        assert_eq!(slid(Edge::Left, (0, 10)), None, "hardly moved");
        let far = |edge, by| {
            let start = framed(&kit, &book, edge)
                .bounds()
                .map(|(x, y, ..)| Point::new(x + 20, y + 20))
                .unwrap();
            let to = Point::new(start.x, start.y + by);
            let panels = dragged(&book, edge, (start, to)).unwrap();
            framed(&kit, &panels, edge)
                .bounds()
                .unwrap()
        };
        let (_, top, ..) = far(Edge::Left, -940);
        assert_eq!(top, CLEAR, "up to the corner");
        let (.., low) = far(Edge::Left, 1100);
        assert!(
            (low + 1 + CLEAR - 2160).abs() < 2,
            "or down: {low}"
        );
        let (_, top, ..) = far(Edge::Right, -830);
        assert_eq!(top, UNDER, "under the status indicator");
    }

    #[test]
    fn a_panel_dragged_back_is_where_the_design_puts_it() {
        let kit = Kit::default();
        let note = arranged(Root::Canvas);
        let at = |y| Point::new(20, y);
        let down = dragged(&note, Edge::Left, (at(1000), at(1500))).unwrap();
        assert!(
            down.iter()
                .any(|panel| panel.place.is_some())
        );
        let mut back =
            dragged(&down, Edge::Left, (at(1500), at(1010))).unwrap();
        back.sort_by_key(|panel| panel.edge.bit());
        let mut first = note.clone();
        first.sort_by_key(|panel| panel.edge.bit());
        assert_eq!(back, first);
        let kept: Vec<Panel> = down
            .iter()
            .filter_map(|panel| Panel::kept(&panel.docked()))
            .collect();
        assert_eq!(kept, down, "and is kept where it is put");
        let mut open = kit;
        open.tap(Id::Tool(Tool::Pen));
        let low = dragged(&note, Edge::Left, (at(1000), at(2100))).unwrap();
        let pen = |kit: &Kit| {
            let mut scene = Scene::new();
            let buffer = Buffer::default();
            view(&mut scene, SIZE, (kit, &low), &shown(&buffer));
            scene
                .find(Id::Tool(Tool::Pen))
                .unwrap()
        };
        let moved = pen(&kit).gap(pen(&open));
        assert!(moved < 2.0, "still under the finger: {moved}");
    }

    #[test]
    fn the_nearest_edge_is_the_designs_for_the_writing_hand() {
        let near = |hand, from, x, y| {
            let kit = Kit {
                hand,
                ..Kit::default()
            };
            nearest(&kit, from, Point::new(x, y), SIZE)
        };
        let (left, right) = (Hand::Left, Hand::Right);
        assert_eq!(near(right, Edge::Top, 20, 1000), Edge::Left);
        assert_eq!(
            near(left, Edge::Top, 20, 1000),
            Edge::Right,
            "mirrored"
        );
        assert_eq!(near(left, Edge::Right, 800, 30), Edge::Top);
        assert_eq!(
            near(right, Edge::Top, 900, 2150),
            Edge::Right,
            "no bottom"
        );
        assert_eq!(
            near(right, Edge::Left, 60, 20),
            Edge::Left,
            "along its own, into the corner"
        );
        assert_eq!(near(right, Edge::Left, 200, 20), Edge::Top);
    }

    #[test]
    fn a_preset_keeps_what_only_its_documents_kind_needs() {
        let note = arranged(Root::Canvas);
        let session = completed(note.clone(), Root::Session);
        assert_eq!(session, arranged(Root::Session), "sent questions");
        assert_eq!(completed(note.clone(), Root::Canvas), note);
        let chosen = vec![Item::Prompt, Item::Paging(Paging::Next)];
        let only = vec![Panel::new(chosen, Edge::Top)];
        assert_eq!(
            completed(only.clone(), Root::Session),
            only,
            "chosen"
        );
        let asks = vec![Panel::new(vec![Item::Prompt], Edge::Right)];
        let paged = completed(asks, Root::Session);
        let items = [&[Item::Prompt, Item::Rule], &PAGING[..]].concat();
        assert_eq!(
            paged,
            [Panel::new(items, Edge::Right)],
            "its turns"
        );
    }

    #[test]
    fn arrangements_kept_before_an_item_was_made_have_it_once() {
        let older = |root| -> Vec<Panel> {
            let without = |panel: Panel| {
                let items = panel.items.into_iter();
                let edge = panel.edge;
                match edge {
                    Edge::Top => Panel::new(items.skip(2).collect(), edge),
                    _ => Panel::new(items.collect(), edge),
                }
            };
            arranged(root)
                .into_iter()
                .map(without)
                .collect()
        };
        [Root::Canvas, Root::Pdf, Root::Session]
            .into_iter()
            .for_each(|root| {
                let now = caught(older(root), root, 0);
                assert_eq!(now, arranged(root), "{root:?}");
                let removed = caught(older(root), root, NEWEST);
                assert_eq!(removed, older(root), "taken away since");
            });
        let asks = vec![Panel::new(AGENT.to_vec(), Edge::Right)];
        let now = caught(asks, Root::Session, 0);
        let items = [&[Item::Back, Item::Rule], &AGENT[..]].concat();
        let items = [&items[..], &[Item::Rule], &PAGING[..]].concat();
        assert_eq!(
            now,
            [Panel::new(items, Edge::Right)],
            "no top panel"
        );
    }

    #[test]
    fn recent_documents_open_beside_their_item_and_close_after() {
        let mut kit = Kit::default();
        let recent = [1, 2].map(|n| Visit {
            doc: DocID::new([n; 16]),
            mini: None,
        });
        let buffer = Buffer::default();
        let panel = [Panel::new(
            vec![Item::Recent, Item::Back],
            Edge::Left,
        )];
        let draw = |kit: &Kit, recent: &[Visit]| {
            let state = State {
                back: !recent.is_empty(),
                recent,
                ..shown(&buffer)
            };
            let mut scene = Scene::new();
            view(&mut scene, SIZE, (kit, &panel), &state);
            scene
        };
        let idle = draw(&kit, &recent);
        let at = |scene: &Scene<Id>, id| scene.hit(scene.find(id)?);
        assert_eq!(at(&idle, Id::Recent), Some(Id::Recent));
        assert_eq!(at(&idle, Id::Back), Some(Id::Back));
        assert_eq!(idle.find(Id::Visit(0)), None, "shut");
        kit.tap(Id::Recent);
        let open = draw(&kit, &recent);
        assert_eq!(at(&open, Id::Visit(1)), Some(Id::Visit(1)));
        assert_eq!(kit.tap(Id::Tool(Tool::Pen)), None);
        assert_eq!(draw(&kit, &recent).find(Id::Visit(0)), None);
        let alone = draw(&kit, &[]);
        assert_ne!(
            at(&alone, Id::Back),
            Some(Id::Back),
            "none to go to"
        );
        assert!(
            !arranged(Root::Session)
                .iter()
                .any(|panel| panel.items.contains(&Item::Recent)),
            "only for those who add it"
        );
    }

    #[test]
    fn an_epub_has_its_typography_and_nothing_to_write_with() {
        let own = arranged(Root::Epub);
        let holds = |panels: &[Panel], item: Item| {
            panels
                .iter()
                .any(|panel| panel.items.contains(&item))
        };
        assert!(holds(&own, Item::Type) && !holds(&own, PEN));
        let book = arranged(Root::Pdf);
        assert!(!holds(&book, Item::Type), "a PDF is set already");
        assert_eq!(completed(own.clone(), Root::Epub), own);
        let worn = completed(book, Root::Epub);
        let reading = worn
            .iter()
            .find(|panel| panel.edge == Edge::Right)
            .unwrap();
        assert_eq!(
            reading.items.last(),
            Some(&Item::Type),
            "after the outline"
        );
        let buffer = Buffer::default();
        let scene = drawn(&Kit::default(), Root::Epub, None, &buffer);
        assert!(
            scene
                .find(Id::Tool(Tool::Highlighter))
                .is_some()
        );
        assert!(
            scene
                .find(Id::Tool(Tool::Pen))
                .is_none()
        );
        assert!(scene.find(Id::Type).is_some());
    }

    #[test]
    fn the_highlighter_stands_in_for_the_pen_while_an_epub_is_read() {
        let mut kit = Kit::default();
        kit.rest(Root::Epub);
        assert_eq!(kit.held, Tool::Highlighter);
        kit.rest(Root::Epub);
        kit.rest(Root::Canvas);
        assert_eq!(kit.held, Tool::Pen, "back in hand");
        kit.rest(Root::Epub);
        kit.tap(Id::Tool(Tool::Lasso));
        kit.rest(Root::Pdf);
        assert_eq!(kit.held, Tool::Lasso, "taken since");
        kit.rest(Root::Epub);
        assert_eq!(kit.held, Tool::Lasso, "of use there too");
    }

    #[test]
    fn every_item_of_a_panel_being_edited_can_be_taken() {
        let kit = Kit::default();
        let buffer = Buffer::default();
        let state = State {
            editing: Some(Editing {
                from: None,
                placing: true,
            }),
            buffer: &buffer,
            recent: &[],
            pages: None,
            agent: None,
            back: false,
            past: true,
            root: Root::Pdf,
        };
        let book = arranged(Root::Pdf);
        let mut scene = Scene::new();
        view(&mut scene, (1620, 2160), (&kit, &book), &state);
        book.iter().for_each(|panel| {
            (0..panel.items.len()).for_each(|n| {
                let id = Id::Item(panel.edge, n);
                assert!(scene.find(id).is_some(), "{id:?}");
            });
            let last = Id::Place(panel.edge, panel.items.len());
            assert!(scene.find(last).is_some(), "{last:?}");
        });
    }

    #[test]
    fn the_longest_panels_stay_on_the_screen() {
        let kit = Kit {
            panels: Panels {
                params: true,
                ..Panels::default()
            },
            ..Kit::default()
        };
        let buffer = Buffer::default();
        let held = [
            None,
            Some(Editing {
                from: None,
                placing: true,
            }),
        ];
        let sizes = [(1620, 2160), (2160, 1620)];
        [Edge::Top, Edge::Left, Edge::Right]
            .into_iter()
            .flat_map(|edge| sizes.map(|size| (edge, size)))
            .for_each(|(edge, size)| {
                let items = vec![Item::Tool(Tool::Pen); LONGEST];
                let panel = [Panel::new(items, edge)];
                held.into_iter()
                    .for_each(|editing| {
                        let state = State {
                            buffer: &buffer,
                            recent: &[],
                            pages: None,
                            agent: None,
                            back: false,
                            past: false,
                            root: Root::Canvas,
                            editing,
                        };
                        let frame = frame(size, (&kit, &panel), &state, edge);
                        let (x, y, ..) = frame.unwrap().bounds().unwrap();
                        assert!(
                            x >= -OUTLINE && y >= -OUTLINE,
                            "{edge:?} {x} {y}"
                        );
                        let status = Area::sized(
                            size.0 - INSET.0 - STATUS.0,
                            0,
                            STATUS.0 + INSET.0,
                            INSET.1 + STATUS.1,
                        );
                        let clear = !frame.unwrap().meets(status);
                        assert!(clear, "{edge:?} over the status");
                    });
            });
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
        let tab = scene
            .find(Id::Grip(Edge::Top))
            .unwrap();
        assert!(tab.y < 30, "at the very edge");
        assert_eq!(scene.hit(tab), Some(Id::Grip(Edge::Top)));
        assert_eq!(scene.hit(Point::new(1377, 33)), None);
    }

    #[test]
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
    fn paste_stays_under_the_finger_when_the_buffer_opens() {
        let mut buffer = Buffer::default();
        (0..6).for_each(|n| {
            buffer.take(taken(100_000 * n, false), &HashMap::new())
        });
        let mut kit = Kit::default();
        let at = Point::new(33, 1188);
        let draw = |kit: &Kit| drawn(kit, Root::Canvas, None, &buffer);
        assert_eq!(draw(&kit).hit(at), Some(Id::Tool(Tool::Paste)));
        kit.tap(Id::Tool(Tool::Paste));
        assert_eq!(
            draw(&kit).hit(at),
            Some(Id::Tool(Tool::Paste)),
            "a second tap where Paste was chooses no entry"
        );
    }
}
