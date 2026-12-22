//! # Editor Module
//!
//! The preset editor, which a long press on a panel opens, as in the
//! design (2d, 2f). The note is blanked and no instrument shows as in
//! hand. A two-column card lists the presets, with how many documents use
//! each and a bar by the one this document uses, "New preset", and "Use
//! default"; beside them, the arrangement's name, the tools to delete,
//! revert, keep and close, and the tool library by purpose, the tools in
//! use shaded. Tapping a tool in the library, or one in a panel, takes it
//! in hand, and the panels show where it can go: tapping one of those
//! places it there, out of wherever it was. Edits to the default
//! arrangement are kept as a new preset, since the default is never
//! stored; a document whose preset is deleted goes back to the default.

use std::hash::Hash;

use crate::canvas::panels::Item;
use crate::canvas::panels::Paging;
use crate::canvas::panels::Panel;
use crate::canvas::panels::Tool;
use crate::ui::geom::Area;
use crate::ui::icon::Icon;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::scene::Scene;
use crate::ui::token::BODY;
use crate::ui::token::BODY_STRONG;
use crate::ui::token::CAPTION;
use crate::ui::token::FILL_INVERSE;
use crate::ui::token::GROUND;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::LINE_SUBTLE;
use crate::ui::token::PAPER;
use crate::ui::token::RADIUS_S;
use crate::ui::token::SMALL;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::TITLE;
use crate::ui::widget;
use crate::ui::widget::Edge;
use crate::ui::widget::Mode;

/* CONSTANTS */

/// The card's size.
const CARD: (i32, i32) = (1246, 1004);
/// The width of the presets' column.
const LIST: i32 = 380;
/// The height of a preset's row.
const ROW: i32 = 72;
/// Where the presets' rows start down the card.
const ROWS: i32 = 91;
/// How far the content of either column is set in.
const INSET: i32 = 40;
/// Where the "Use default" button sits down the card.
const DEFAULT: i32 = 901;
/// How far the arrangement's column is set in from the divider.
const MARGIN: i32 = 48;
/// Where the tool library starts down the card.
const LIBRARY: i32 = 138;
/// The width of a group's label.
const LABEL: i32 = 170;
/// A library tile's size, and the step from one to the next across.
const TILE: (i32, i32, i32) = (120, 117, 128);
/// Tiles in a row of the library.
const ACROSS: usize = 4;
/// The space between groups.
const GROUP: i32 = 24;
/// The header's tools, right to left from the card's edge.
const TOOLS: [(Id, Icon); 4] = [
    (Id::Close, Icon::Close),
    (Id::Save, Icon::Save),
    (Id::Revert, Icon::Revert),
    (Id::Trash, Icon::Trash),
];
/// The tool library, by purpose.
const GROUPS: [(&str, &[Item]); 4] = [
    (
        "Markup",
        &[
            Item::Tool(Tool::Pen),
            Item::Tool(Tool::Highlighter),
            Item::Tool(Tool::Eraser),
            Item::Tool(Tool::Paste),
        ],
    ),
    (
        "Edit",
        &[
            Item::Undo,
            Item::Redo,
            Item::Tool(Tool::Lasso),
            Item::Tool(Tool::Rect),
            Item::Version,
            Item::Rule,
        ],
    ),
    ("Agent", &[Item::Tool(Tool::Cutoff), Item::Prompt]),
    (
        "Reading",
        &[
            Item::Contents,
            Item::Page,
            Item::Paging(Paging::First),
            Item::Paging(Paging::Previous),
            Item::Paging(Paging::Next),
            Item::Paging(Paging::Last),
        ],
    ),
];

/* ENUMERATIONS */

/// The widgets of the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The preset with this id, in the list.
    Preset(u16),
    /// A tool in the library.
    Item(Item),
    /// "New preset".
    New,
    /// "Use default".
    Default,
    /// The header's tools.
    Revert,
    Trash,
    Close,
    Save,
    /// Everything outside the card and the panels.
    Outside,
    /// The card itself.
    Card,
}

/// What a change asks to keep in the profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Rearrangement {
    /// Keep these panels as the preset with this id, or as a new one, and
    /// have the document use it.
    Keep(Option<u16>, Vec<Panel>),
    /// Have the document use the preset with this id, or the default.
    Use(Option<u16>),
    /// Delete the preset with this id.
    Drop(u16),
}

/// What a tap on the editor comes to for the note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Upshot {
    /// Change what is kept.
    Change(Rearrangement),
    /// Leave the editor, keeping a change first, if any.
    Close(Option<Rearrangement>),
    /// Only draw it again.
    Drawn,
}

/* API STRUCTURES */

/// A preset as the editor lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) name: String,
    pub(crate) uses: usize,
    pub(crate) id: u16,
}

/// The editor's state: the presets listed, the one the document uses,
/// the panels as arranged and as kept, and the tool in hand to place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Editor {
    presets: Vec<Listed>,
    current: Option<u16>,
    chosen: Option<Item>,
    panels: Vec<Panel>,
    kept: Vec<Panel>,
}

/* IMPLEMENTATIONS */

impl Editor {
    /// The editor over `panels`, as the document arranges them, using
    /// preset `current` or the default, among `presets`.
    pub(crate) fn new(
        presets: Vec<Listed>,
        current: Option<u16>,
        panels: Vec<Panel>,
    ) -> Self {
        Self {
            kept: panels.clone(),
            chosen: None,
            presets,
            current,
            panels,
        }
    }

    /// The same editor after a change was kept: `presets` listed, the
    /// document using `current`, arranged as `panels`.
    pub(crate) fn kept(
        &mut self,
        presets: Vec<Listed>,
        current: Option<u16>,
        panels: Vec<Panel>,
    ) {
        self.kept = panels.clone();
        self.presets = presets;
        self.current = current;
        self.panels = panels;
        self.chosen = None;
    }

    /// The panels as arranged now.
    pub(crate) fn panels(&self) -> &[Panel] {
        &self.panels
    }

    /// The tool in hand to place, if any.
    pub(crate) fn chosen(&self) -> Option<Item> {
        self.chosen
    }

    /// Applies a tap on widget `id`.
    pub(crate) fn tap(&mut self, id: Id) -> Upshot {
        let changed = self.panels != self.kept;
        let keep = Rearrangement::Keep(self.current, self.panels.clone());
        match id {
            Id::Item(item) if self.chosen == Some(item) => self.choose(None),
            Id::Item(item) => self.choose(Some(item)),
            Id::Preset(id) => Upshot::Change(Rearrangement::Use(Some(id))),
            Id::New => {
                Upshot::Change(Rearrangement::Keep(None, self.panels.clone()))
            },
            Id::Default => Upshot::Change(Rearrangement::Use(None)),
            Id::Save if changed => Upshot::Change(keep),
            Id::Trash => match self.current {
                Some(id) => Upshot::Change(Rearrangement::Drop(id)),
                None => Upshot::Drawn,
            },
            Id::Revert => {
                self.panels = self.kept.clone();
                self.choose(None)
            },
            Id::Close => Upshot::Close(changed.then_some(keep)),
            Id::Save | Id::Outside | Id::Card => Upshot::Drawn,
        }
    }

    /// Places the tool in hand on the panel on `edge`, before its item
    /// at `at`, out of wherever it was; a panel is made on an edge that
    /// has none. A separator may stand in several places.
    pub(crate) fn place(&mut self, edge: Edge, at: usize) {
        let Some(item) = self.chosen.take() else {
            return;
        };
        if item != Item::Rule {
            self.remove(item);
        }
        let index = self
            .panels
            .iter()
            .position(|panel| panel.edge == edge);
        let index = index.unwrap_or_else(|| {
            let items = Vec::new();
            self.panels
                .push(Panel { items, edge });
            self.panels.len() - 1
        });
        let items = &mut self.panels[index].items;
        items.insert(at.min(items.len()), item);
    }

    /// Takes `item` out of the panels and in hand, to place elsewhere or
    /// leave out.
    pub(crate) fn lift(&mut self, item: Item) {
        self.remove(item);
        self.chosen = Some(item);
    }

    /// Adds the card on a `size` screen.
    pub(crate) fn view<I>(&self, scene: &mut Scene<I>, size: (i32, i32))
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        let (x, y) = ((size.0 - CARD.0) / 2, (size.1 - CARD.1) / 2);
        let card = Area::sized(x, y, CARD.0, CARD.1);
        widget::card(scene, Id::Card.into(), card);
        self.list(scene, (x, y));
        let divider = Area::sized(x + LIST, y, 2, CARD.1);
        scene.push(
            Id::Card.into(),
            divider,
            Look::fill(LINE_SUBTLE, 0.0),
        );
        self.header(scene, (x + LIST + 2, y));
        self.library(scene, (x + LIST + 2 + MARGIN, y + LIBRARY));
    }
}

/* Utilities for Editor */

impl Editor {
    fn choose(&mut self, item: Option<Item>) -> Upshot {
        self.chosen = item;
        Upshot::Drawn
    }

    fn remove(&mut self, item: Item) {
        let found = self
            .panels
            .iter_mut()
            .find_map(|panel| {
                let at = panel
                    .items
                    .iter()
                    .position(|i| *i == item)?;
                Some((panel, at))
            });
        if let Some((panel, at)) = found {
            panel.items.remove(at);
        }
    }

    fn used(&self, item: Item) -> bool {
        self.panels
            .iter()
            .any(|panel| panel.items.contains(&item))
    }

    /// The presets' column, from the card's corner `at`.
    fn list<I>(&self, scene: &mut Scene<I>, (x, y): (i32, i32))
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        let card = Id::Card.into();
        let heading = Area::sized(x + INSET, y + 40, LIST - 2 * INSET, 31);
        let label = |text: &str, kind, color| {
            Look::label(text, kind, color, Align::Start)
        };
        scene.push(
            card,
            heading,
            label("Presets", SMALL, TEXT_SECONDARY),
        );
        self.presets
            .iter()
            .zip(0..)
            .for_each(|(preset, n)| {
                let top = y + ROWS + n * ROW;
                self.row(scene, preset, (x, top));
            });
        let below = y + ROWS + ROW * self.presets.len() as i32;
        let new = Area::sized(x + INSET, below + 24, LIST - 2 * INSET, 36);
        let id = Id::New.into();
        scene.push(
            id,
            new,
            label("+  New preset", BODY, TEXT_SECONDARY),
        );
        scene.target(id, new.grow(12));
        let at = (x + INSET, y + DEFAULT);
        widget::button(scene, Id::Default.into(), at, "Use default");
    }

    /// The row of `preset`, from `(x, top)`.
    fn row<I>(
        &self,
        scene: &mut Scene<I>,
        preset: &Listed,
        (x, top): (i32, i32),
    ) where
        I: Copy + Eq + Hash + From<Id>,
    {
        let id = Id::Preset(preset.id).into();
        let current = self.current == Some(preset.id);
        if current {
            let bar = Area::sized(x, top + 16, 5, 40);
            scene.push(id, bar, Look::fill(FILL_INVERSE, 2.0));
        }
        let kind = if current { BODY_STRONG } else { BODY };
        let name = Area::sized(x + 53, top + 18, 253, 36);
        let look = Look::label(&preset.name, kind, TEXT_PRIMARY, Align::Start);
        scene.push(id, name, look);
        let count = Area::sized(x + 306, top + 21, 42, 29);
        let uses = preset.uses.to_string();
        let look = Look::label(&uses, SMALL, TEXT_SECONDARY, Align::End);
        scene.push(id, count, look);
        scene.target(id, Area::sized(x, top, LIST, ROW));
    }

    /// The arrangement's name and the header's tools, from the column's
    /// corner `at`.
    fn header<I>(&self, scene: &mut Scene<I>, (x, y): (i32, i32))
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        let name = self
            .current
            .and_then(|id| {
                self.presets
                    .iter()
                    .find(|p| p.id == id)
            })
            .map_or("Default", |preset| preset.name.as_str());
        let width = CARD.0 - LIST - 2 - 2 * MARGIN - 4 * widget::ITEM as i32;
        let title = Area::sized(x + MARGIN, y + 40, width, 58);
        let look = Look::label(name, TITLE, TEXT_PRIMARY, Align::Start);
        scene.push(Id::Card.into(), title, look);
        let right = x + CARD.0 - LIST - 2 - 24;
        let side = widget::ITEM as i32;
        TOOLS
            .iter()
            .zip(1..)
            .filter(|((id, _), _)| *id != Id::Trash || self.current.is_some())
            .for_each(|((id, icon), n)| {
                let area = Area::sized(right - n * side, y + 40, side, side);
                widget::item(scene, (*id).into(), area, *icon, Mode::Button);
            });
    }

    /// The tool library, from `(x, y)`: each group's label, then its
    /// tiles, four to a row.
    fn library<I>(&self, scene: &mut Scene<I>, (x, y): (i32, i32))
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        GROUPS
            .iter()
            .fold(y, |top, (name, items)| {
                let label = Area::sized(x, top + 24, LABEL, 27);
                let look =
                    Look::label(name, SMALL, TEXT_SECONDARY, Align::Start);
                scene.push(Id::Card.into(), label, look);
                items
                    .iter()
                    .zip(0..)
                    .for_each(|(item, n)| {
                        let across = (n % ACROSS) as i32 * TILE.2;
                        let down = (n / ACROSS) as i32 * TILE.1;
                        self.tile(
                            scene,
                            *item,
                            (x + LABEL + across, top + down),
                        );
                    });
                let rows = items.len().div_ceil(ACROSS) as i32;
                top + rows * TILE.1 + GROUP
            });
    }

    /// The tile of `item` in the library, from `(x, y)`: its cell, shaded
    /// while in use and filled while in hand, over its name.
    fn tile<I>(&self, scene: &mut Scene<I>, item: Item, (x, y): (i32, i32))
    where
        I: Copy + Eq + Hash + From<Id>,
    {
        let id = Id::Item(item).into();
        let side = widget::ITEM as i32;
        let cell = Area::sized(x + (TILE.0 - side) / 2, y + 12, side, side);
        let held = self.chosen == Some(item);
        if self.used(item) && !held {
            scene.push(id, cell, Look::fill(GROUND, RADIUS_S));
        }
        match item.icon() {
            Some(icon) => {
                widget::item(scene, id, cell, icon, Mode::Toggle(held))
            },
            None => mark(scene, id, cell, item, held),
        }
        let name = Area::sized(x, y + 78, TILE.0, 27);
        let look =
            Look::label(item.name(), CAPTION, TEXT_PRIMARY, Align::Center);
        scene.push(id, name, look);
        scene.target(id, Area::sized(x, y, TILE.0, TILE.1));
    }
}

/// The cell of an item with no icon: the page item's numbers, or a
/// separator's line; filled while in hand.
fn mark<I>(scene: &mut Scene<I>, id: I, cell: Area, item: Item, held: bool)
where
    I: Copy + Eq + Hash,
{
    let (ink, ground) = match held {
        true => (PAPER, Some(FILL_INVERSE)),
        false => (LINE_STRONG, None),
    };
    if let Some(ground) = ground {
        scene.push(id, cell, Look::fill(ground, RADIUS_S));
    }
    let (x0, y0, x1, y1) = cell.bounds().unwrap_or_default();
    match item {
        Item::Rule => {
            let line =
                Area::new(x0 + 14, (y0 + y1) / 2 - 1, x1 - 14, (y0 + y1) / 2);
            scene.push(id, line, Look::fill(ink, 0.0));
        },
        _ => {
            let look = Look::label("12", BODY, ink, Align::Center);
            scene.push(id, cell.grow(-8), look);
        },
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::canvas::panels;

    fn editor() -> Editor {
        Editor::new(Vec::new(), None, panels::arranged(false, false))
    }

    #[test]
    fn a_tool_placed_leaves_where_it_was_and_lands_where_tapped() {
        let mut editor = editor();
        let lasso = Item::Tool(Tool::Lasso);
        assert_eq!(editor.tap(Id::Item(lasso)), Upshot::Drawn);
        assert_eq!(editor.chosen(), Some(lasso));
        editor.place(Edge::Left, 1);
        let left = &editor.panels()[0];
        assert_eq!(left.items[1], lasso, "placed on the left");
        let top = &editor.panels()[1];
        assert!(
            !top.items.contains(&lasso),
            "and gone from the top"
        );
        assert_eq!(editor.chosen(), None);
    }

    #[test]
    fn a_tool_lifted_from_a_panel_can_be_placed_on_an_edge_without_one() {
        let mut editor = editor();
        let undo = Item::Undo;
        editor.lift(undo);
        editor.place(Edge::Right, 0);
        let right = editor
            .panels()
            .iter()
            .find(|panel| panel.edge == Edge::Right)
            .expect("a new panel on the right");
        assert_eq!(right.items, vec![undo]);
    }

    #[test]
    fn edits_are_kept_on_close_as_a_new_preset_from_the_default() {
        let mut editor = editor();
        assert_eq!(
            editor.tap(Id::Close),
            Upshot::Close(None),
            "nothing changed"
        );
        editor.lift(Item::Redo);
        let Upshot::Close(Some(Rearrangement::Keep(None, panels))) =
            editor.tap(Id::Close)
        else {
            panic!("kept as a new preset");
        };
        assert!(
            !panels[1]
                .items
                .contains(&Item::Redo)
        );
        editor.tap(Id::Revert);
        assert_eq!(
            editor.tap(Id::Close),
            Upshot::Close(None),
            "reverted"
        );
    }

    #[test]
    fn only_a_preset_can_be_deleted() {
        let mut editor = editor();
        assert_eq!(
            editor.tap(Id::Trash),
            Upshot::Drawn,
            "not the default"
        );
        let listed = vec![Listed {
            name: "Writing".into(),
            uses: 1,
            id: 4,
        }];
        editor.kept(listed, Some(4), panels::arranged(false, false));
        assert_eq!(
            editor.tap(Id::Trash),
            Upshot::Change(Rearrangement::Drop(4))
        );
    }
}
