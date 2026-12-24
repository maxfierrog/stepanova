//! # Editor Module
//!
//! Where the person arranges the panels, opened by holding one. The note is
//! blanked and no instrument shows as in hand. On the left of a card are
//! the arrangements it can wear: the one all documents of its kind share,
//! and the presets the person made, each with how many documents use it.
//! On the right are the name of the one it wears, which a tap on a
//! preset's renames, and every item there is, by purpose, those in use
//! ringed. Tapping an item, there or in a panel, takes it in hand, and the
//! panels show where it can go; tapping one of those puts it there, and
//! tapping an item in use again, in the card, removes it. What changes is
//! kept at once, for every document that wears the arrangement; "Revert"
//! takes it back to how it was when the editor opened on it.

use std::hash::Hash;

use stepanova_core::meta::Root;
use stepanova_core::panels::LONGEST;
use stepanova_ui::geom::Area;
use stepanova_ui::icon::Icon;
use stepanova_ui::keyboard::Key;
use stepanova_ui::keyboard::Typed;
use stepanova_ui::keyboard::Typing;
use stepanova_ui::scene::Align;
use stepanova_ui::scene::Look;
use stepanova_ui::scene::Scene;
use stepanova_ui::token::BODY;
use stepanova_ui::token::BODY_STRONG;
use stepanova_ui::token::CAPTION;
use stepanova_ui::token::CAPTION_STRONG;
use stepanova_ui::token::FILL_INVERSE;
use stepanova_ui::token::LINE_DEFAULT;
use stepanova_ui::token::LINE_SUBTLE;
use stepanova_ui::token::RADIUS_S;
use stepanova_ui::token::SMALL;
use stepanova_ui::token::STROKE_DEFAULT;
use stepanova_ui::token::TEXT_PRIMARY;
use stepanova_ui::token::TEXT_SECONDARY;
use stepanova_ui::token::TITLE;
use stepanova_ui::token::Type;
use stepanova_ui::widget;
use stepanova_ui::widget::Edge;
use stepanova_ui::widget::Mode;

use crate::canvas::panels;
use crate::canvas::panels::Editing;
use crate::canvas::panels::Item;
use crate::canvas::panels::Paging;
use crate::canvas::panels::Panel;
use crate::canvas::panels::Tool;

/* CONSTANTS */

/// How wide the card is.
const WIDE: i32 = 1246;
/// The width of the arrangements' column.
const LIST: i32 = 380;
/// The height of an arrangement's row.
const ROW: i32 = 72;
/// Where the rows start down the card.
const ROWS: i32 = 91;
/// The most presets there may be: as many as the column shows.
const MOST: usize = 9;
/// How far the content of the arrangements' column is set in.
const INSET: i32 = 40;
/// How far above the card's foot the button at the foot of that column is.
const FOOT: i32 = 111;
/// How far the items' column is set in from the divider.
const MARGIN: i32 = 48;
/// Where the items start down the card.
const LIBRARY: i32 = 138;
/// The width of a group's label.
const LABEL: i32 = 170;
/// An item's tile: its size, and the step from one to the next across.
const TILE: (i32, i32, i32) = (146, 117, 150);
/// The height of a line of an item's name, and how many it may take.
const LINE: i32 = 27;
const LINES: usize = 2;
/// Tiles in a row.
const ACROSS: usize = 4;
/// The space between groups.
const GROUP: i32 = 24;
/// The items, by purpose.
const GROUPS: [(&str, &[Item]); 5] = [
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
            Item::Type,
        ],
    ),
    ("Documents", &[Item::Back, Item::Recent]),
];

/* ENUMERATIONS */

/// The widgets of the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// The arrangement all documents of the kind share, or a preset.
    Wear(Option<u16>),
    /// An item in the card.
    Item(Item),
    Key(Key),
    /// The name of the preset worn.
    Name,
    Revert,
    Close,
    /// Deletes the preset worn, or makes the shared arrangement as it
    /// first was.
    Drop,
    New,
    /// Everything outside the card and the panels.
    Outside,
    /// The card itself.
    Card,
}

/// A change to the arrangements, for the note on view to wear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Rearrangement {
    /// Arrange the one it wears so.
    Keep(Vec<Panel>),
    /// Wear a new preset arranged so.
    New(Vec<Panel>),
    /// Wear this preset, or what all documents of its kind share.
    Wear(Option<u16>),
    /// Call the preset it wears this.
    Name(String),
    /// Delete the preset it wears, or make what its kind shares as it
    /// first was.
    Drop,
}

/// What a tap on the editor comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Upshot {
    Change(Rearrangement),
    /// Leave the editor.
    Close,
    /// Only draw it again.
    Drawn,
}

/* API STRUCTURES */

/// The arrangements a note can wear, and the one it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wardrobe {
    pub(crate) presets: Vec<Listed>,
    pub(crate) worn: Option<u16>,
    pub(crate) root: Root,
}

/// A preset as the editor lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) name: String,
    pub(crate) uses: usize,
    pub(crate) id: u16,
}

/// The editor's state: what there is to wear, the panels as arranged now
/// and as they were `before`, the item in hand, and the name being typed.
#[derive(Clone, Debug)]
pub(crate) struct Editor {
    wardrobe: Wardrobe,
    before: Vec<Panel>,
    panels: Vec<Panel>,
    hand: Option<Taken>,
    typing: Typing,
    name: String,
}

/* STRUCTURES */

/// An item in hand, and the place it has in the panels, if it has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Taken {
    from: Option<(Edge, usize)>,
    item: Item,
}

/* IMPLEMENTATIONS */

impl Editor {
    /// The editor of `panels`, as the note on view wears them.
    pub(crate) fn new(wardrobe: Wardrobe, panels: Vec<Panel>) -> Self {
        Self {
            before: panels.clone(),
            typing: Typing::default(),
            name: String::new(),
            hand: None,
            wardrobe,
            panels,
        }
    }

    /// Shows `wardrobe` and `panels` once a change is kept; if the note
    /// now wears another arrangement, this is what "Revert" goes back to.
    /// What is in hand is let go of if the panels changed under it.
    pub(crate) fn kept(&mut self, wardrobe: Wardrobe, panels: Vec<Panel>) {
        if wardrobe.worn != self.wardrobe.worn {
            self.before = panels.clone();
        }
        if wardrobe.worn != self.wardrobe.worn || panels != self.panels {
            self.hand = None;
        }
        self.wardrobe = wardrobe;
        self.panels = panels;
    }

    /// How the panels are to look.
    pub(crate) fn editing(&self) -> Editing {
        Editing {
            from: self
                .hand
                .and_then(|taken| taken.from),
            placing: self.hand.is_some(),
        }
    }

    /// Applies a tap on widget `id`. A tap off the keyboard while a name
    /// is typed keeps the name, and does no more.
    pub(crate) fn tap(&mut self, id: Id) -> Upshot {
        if self.typing.up() && !matches!(id, Id::Key(_)) {
            self.typing.rest();
            return self.named();
        }
        match id {
            Id::Key(key) => match self
                .typing
                .press(key, &mut self.name)
            {
                Typed::Changed | Typed::Nothing => Upshot::Drawn,
                Typed::Done => self.named(),
            },
            Id::New => Upshot::Change(Rearrangement::New(self.panels.clone())),
            Id::Revert => {
                self.hand = None;
                Upshot::Change(Rearrangement::Keep(self.before.clone()))
            },
            Id::Wear(worn) => Upshot::Change(Rearrangement::Wear(worn)),
            Id::Drop => Upshot::Change(Rearrangement::Drop),
            Id::Item(item) => self.pick(item),
            Id::Name => {
                self.name = self.title();
                self.typing.focus();
                Upshot::Drawn
            },
            Id::Close => Upshot::Close,
            Id::Outside | Id::Card => Upshot::Drawn,
        }
    }

    /// Applies a tap on panel widget `id`: an item there is taken in hand,
    /// or put down if it is, and one in hand goes to the place tapped.
    pub(crate) fn touch(&mut self, id: panels::Id) -> Upshot {
        let (place, item) = match id {
            panels::Id::Place(edge, at) => return self.put(edge, at),
            panels::Id::Item(edge, at) => ((edge, at), self.item(edge, at)),
            _ => return Upshot::Drawn,
        };
        let taken = item.map(|item| Taken {
            from: Some(place),
            item,
        });
        self.hand = taken.filter(|_| self.hand != taken);
        Upshot::Drawn
    }

    /// Adds the card on a `size` screen.
    pub(crate) fn view(&self, scene: &mut Scene<Id>, size: (i32, i32)) {
        let floor = self.typing.bottom(size, size.1);
        let tall = tall();
        let y = ((size.1 - tall) / 2).min(floor - tall - 24);
        let x = (size.0 - WIDE) / 2;
        let card = Area::sized(x, y, WIDE, tall);
        widget::card(scene, Id::Card, card);
        self.list(scene, (x, y));
        let divider = Area::sized(x + LIST, y, 2, tall);
        widget::divider(scene, Id::Card, divider);
        self.header(scene, (x + LIST + 2, y));
        self.library(scene, (x + LIST + 2 + MARGIN, y + LIBRARY));
        self.typing
            .view(scene, size, "Done", Id::Key);
    }
}

/* Utilities for Editor */

impl Editor {
    /// The item at place `at` of the panel on `edge`.
    fn item(&self, edge: Edge, at: usize) -> Option<Item> {
        self.panels
            .iter()
            .find(|panel| panel.edge == edge)?
            .items
            .get(at)
            .copied()
    }

    /// Where `item` first is in the panels.
    fn place(&self, item: Item) -> Option<(Edge, usize)> {
        self.panels
            .iter()
            .find_map(|panel| {
                let at = panel
                    .items
                    .iter()
                    .position(|there| *there == item)?;
                Some((panel.edge, at))
            })
    }

    /// Takes `item` in hand from the card, as it is in the panels if it is
    /// there; or, if it is in hand, removes it from them or puts it down.
    /// A separator from the card is always one more.
    fn pick(&mut self, item: Item) -> Upshot {
        let from = self
            .place(item)
            .filter(|_| item != Item::Rule);
        match self
            .hand
            .filter(|taken| taken.item == item)
        {
            Some(Taken {
                from: Some(from), ..
            }) => {
                self.hand = None;
                self.remove(from);
                self.changed()
            },
            Some(_) => {
                self.hand = None;
                Upshot::Drawn
            },
            None => {
                self.hand = Some(Taken { from, item });
                Upshot::Drawn
            },
        }
    }

    /// Puts the item in hand before the one at place `at` of the panel on
    /// `edge`, out of where it was, unless that panel is full.
    fn put(&mut self, edge: Edge, at: usize) -> Upshot {
        let Some(taken) = self.hand.take() else {
            return Upshot::Drawn;
        };
        let long = self
            .panels
            .iter()
            .find(|panel| panel.edge == edge)
            .map(|panel| panel.items.len());
        let along = taken
            .from
            .filter(|(from, _)| *from == edge);
        if long.unwrap_or(0) >= LONGEST && along.is_none() {
            return Upshot::Drawn;
        }
        if long.is_none() {
            self.panels
                .push(Panel::new(Vec::new(), edge));
        }
        taken
            .from
            .into_iter()
            .for_each(|from| self.remove(from));
        let at = at - usize::from(along.is_some_and(|(_, was)| was < at));
        self.panels
            .iter_mut()
            .filter(|panel| panel.edge == edge)
            .for_each(|panel| panel.items.insert(at, taken.item));
        self.changed()
    }

    /// Removes the item at `at` of the panel on `edge`.
    fn remove(&mut self, (edge, at): (Edge, usize)) {
        self.panels
            .iter_mut()
            .filter(|panel| panel.edge == edge && at < panel.items.len())
            .for_each(|panel| {
                panel.items.remove(at);
            });
    }

    /// Keeps the panels as they now are, without those left empty, but for
    /// one if all are: something is left to hold.
    fn changed(&mut self) -> Upshot {
        let some = self
            .panels
            .iter()
            .any(|panel| !panel.items.is_empty());
        let mut first = !some;
        self.panels.retain(|panel| {
            let stays = !panel.items.is_empty() || first;
            first = false;
            stays
        });
        Upshot::Change(Rearrangement::Keep(self.panels.clone()))
    }

    /// Keeps the name typed, if there is one.
    fn named(&self) -> Upshot {
        match self.name.trim() {
            "" => Upshot::Drawn,
            name => Upshot::Change(Rearrangement::Name(name.to_owned())),
        }
    }

    /// What the arrangement worn is called.
    fn title(&self) -> String {
        let Wardrobe {
            presets,
            worn,
            root,
        } = &self.wardrobe;
        presets
            .iter()
            .find(|preset| Some(preset.id) == *worn)
            .map_or_else(|| shared(*root).to_owned(), |p| p.name.clone())
    }

    /// The arrangements' column, from the card's corner.
    fn list(&self, scene: &mut Scene<Id>, (x, y): (i32, i32)) {
        let Wardrobe {
            presets,
            worn,
            root,
        } = &self.wardrobe;
        let heading = Area::sized(x + INSET, y + 40, LIST - 2 * INSET, 31);
        let look = words("Arrangements", SMALL, TEXT_SECONDARY);
        scene.push(Id::Card, heading, look);
        let all = (None, shared(*root), String::new());
        let made = presets.iter().map(|preset| {
            (
                Some(preset.id),
                preset.name.as_str(),
                preset.uses.to_string(),
            )
        });
        let below = [all].into_iter().chain(made).fold(
            y + ROWS,
            |top, (id, name, uses)| {
                let on = id == *worn;
                self::row(scene, (id, on), (name, &uses), (x, top));
                top + ROW
            },
        );
        if presets.len() < MOST {
            let area = Area::sized(x + 53, below + 18, 253, 36);
            let look = words("New preset", BODY, TEXT_SECONDARY);
            scene.push(Id::New, area, look);
            let icon = Look::Icon {
                icon: Icon::Plus,
                color: TEXT_SECONDARY,
            };
            let plus = Area::sized(x + 13, below + 20, 32, 32);
            scene.push(Id::New, plus, icon);
            let row = Area::sized(x, below, LIST, ROW);
            scene.target(Id::New, row);
        }
        let drop = match worn {
            Some(_) => "Delete preset",
            None => "Reset",
        };
        widget::button(
            scene,
            Id::Drop,
            (x + INSET, y + tall() - FOOT),
            drop,
        );
    }

    /// The name of the arrangement worn, and what can be done to it, from
    /// the column's corner.
    fn header(&self, scene: &mut Scene<Id>, (x, y): (i32, i32)) {
        let side = widget::ITEM as i32;
        let right = x + WIDE - LIST - 2 - 24;
        let area = Area::sized(x + MARGIN, y + 40, 600, 58);
        let typing = self.typing.up();
        let title = match typing {
            true => self.name.clone(),
            false => self.title(),
        };
        let id = Id::Name;
        let hint = "Name it";
        widget::line(scene, id, area, (&title, hint), TITLE, typing);
        if self.wardrobe.worn.is_some() {
            let under = Area::sized(x + MARGIN, y + 100, 600, 2);
            scene.push(id, under, Look::fill(LINE_SUBTLE, 0.0));
            scene.target(id, area);
        }
        [
            (Id::Close, Icon::Close),
            (Id::Revert, Icon::Revert),
        ]
        .into_iter()
        .zip(1..)
        .for_each(|((id, icon), n)| {
            let area = Area::sized(right - n * side, y + 40, side, side);
            let mode = match id == Id::Revert && self.panels == self.before {
                true => Mode::Greyed,
                false => Mode::Button,
            };
            widget::item(scene, id, area, icon, mode);
        });
    }

    /// Every item, from `(x, y)`: each group's label, then its tiles.
    fn library(&self, scene: &mut Scene<Id>, (x, y): (i32, i32)) {
        GROUPS
            .iter()
            .fold(y, |top, (name, items)| {
                let label = Area::sized(x, top + 24, LABEL, 27);
                let look = words(name, SMALL, TEXT_SECONDARY);
                scene.push(Id::Card, label, look);
                items
                    .iter()
                    .zip(0..)
                    .for_each(|(item, n)| {
                        let across = (n % ACROSS) as i32 * TILE.2;
                        let down = (n / ACROSS) as i32 * step(items);
                        let at = (x + LABEL + across, top + down);
                        self.tile(scene, *item, at);
                    });
                top + deep(items) + GROUP
            });
    }

    /// The tile of `item`, from `(x, y)`: its cell, ringed while in use
    /// and filled while in hand, over its name, or over what tapping it
    /// again does if it is both.
    fn tile(&self, scene: &mut Scene<Id>, item: Item, (x, y): (i32, i32)) {
        let id = Id::Item(item);
        let side = widget::ITEM as i32;
        let cell = Area::sized(x + (TILE.0 - side) / 2, y + 12, side, side);
        let taken = self
            .hand
            .filter(|taken| taken.item == item);
        if self.place(item).is_some() {
            let ring = Look::ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_S);
            scene.push(id, cell, ring);
        }
        panels::tile(scene, id, cell, item, taken.is_some());
        let (name, kind) = match taken.and_then(|taken| taken.from) {
            Some(_) => ("Remove", CAPTION_STRONG),
            None => (item.name(), CAPTION),
        };
        named(name, kind)
            .iter()
            .zip(0..)
            .for_each(|(line, n)| {
                let at = Area::sized(x, y + 78 + n * LINE, TILE.0, LINE);
                let look = Look::label(line, kind, TEXT_PRIMARY, Align::Center);
                scene.push(id, at, look);
            });
        scene.target(id, Area::sized(x, y, TILE.0, TILE.1));
    }
}

/// How tall the card is: as its items take.
fn tall() -> i32 {
    let groups = GROUPS.map(|(_, items)| deep(items) + GROUP);
    LIBRARY + groups.into_iter().sum::<i32>()
}

/// How far down the tiles of `items`, a group, go.
fn deep(items: &[Item]) -> i32 {
    items.len().div_ceil(ACROSS) as i32 * step(items)
}

/// The step from a row of the tiles of `items`, a group, to the next: as
/// the longest of their names takes.
fn step(items: &[Item]) -> i32 {
    let lines = items
        .iter()
        .map(|item| named(item.name(), CAPTION).len())
        .max()
        .unwrap_or(1);
    TILE.1 + (lines as i32 - 1) * LINE
}

/// The lines `name`, in `kind`, takes under a tile.
fn named(name: &str, kind: Type) -> Vec<String> {
    widget::wrap(name, kind, TILE.0, LINES)
}

/// The row of an arrangement, from `(x, top)`: its name, how many
/// documents `uses` it, and a bar if it is the one worn.
fn row(
    scene: &mut Scene<Id>,
    (id, worn): (Option<u16>, bool),
    (name, uses): (&str, &str),
    (x, top): (i32, i32),
) {
    let id = Id::Wear(id);
    if worn {
        let bar = Area::sized(x, top + 16, 5, 40);
        scene.push(id, bar, Look::fill(FILL_INVERSE, 2.0));
    }
    let kind = if worn { BODY_STRONG } else { BODY };
    let area = Area::sized(x + 53, top + 18, 253, 36);
    scene.push(id, area, words(name, kind, TEXT_PRIMARY));
    let look = Look::label(uses, SMALL, TEXT_SECONDARY, Align::End);
    scene.push(id, Area::sized(x + 306, top + 21, 42, 29), look);
    scene.target(id, Area::sized(x, top, LIST, ROW));
}

/// `text` from the left of where it goes.
fn words(text: &str, kind: Type, color: u8) -> Look {
    Look::label(text, kind, color, Align::Start)
}

/// What the arrangement all documents of kind `root` share is called.
fn shared(root: Root) -> &'static str {
    match root {
        Root::Session => "All AIS",
        Root::Canvas => "All notes",
        Root::Epub => "All EPUBs",
        Root::Pdf => "All PDFs",
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const LASSO: Item = Item::Tool(Tool::Lasso);
    const PEN: Item = Item::Tool(Tool::Pen);

    fn editor(worn: Option<u16>) -> Editor {
        let wardrobe = Wardrobe {
            root: Root::Canvas,
            presets: Vec::new(),
            worn,
        };
        Editor::new(wardrobe, panels::arranged(Root::Canvas))
    }

    /// The items on `edge`, as the editor has them.
    fn on(editor: &Editor, edge: Edge) -> Vec<Item> {
        editor
            .panels
            .iter()
            .filter(|panel| panel.edge == edge)
            .flat_map(|panel| panel.items.clone())
            .collect()
    }

    fn put(editor: &mut Editor, edge: Edge, at: usize) {
        let upshot = editor.touch(panels::Id::Place(edge, at));
        assert!(matches!(upshot, Upshot::Change(_)), "{upshot:?}");
    }

    #[test]
    fn panels_docked_with_an_item_in_hand_let_go_of_it() {
        let mut editor = editor(None);
        editor.touch(panels::Id::Item(Edge::Left, 0));
        assert!(editor.hand.is_some());
        let mut panels = editor.panels.clone();
        let left = panels
            .iter()
            .position(|panel| panel.edge == Edge::Left)
            .unwrap();
        let moved = panels.remove(left);
        panels[0].items.extend(moved.items);
        let wardrobe = editor.wardrobe.clone();
        editor.kept(wardrobe, panels);
        assert!(editor.hand.is_none(), "it is where it was put");
    }

    #[test]
    fn an_item_goes_where_it_is_put_and_from_where_it_was() {
        let mut editor = editor(None);
        editor.tap(Id::Item(LASSO));
        put(&mut editor, Edge::Left, 1);
        assert_eq!(on(&editor, Edge::Left)[1], LASSO);
        assert!(!on(&editor, Edge::Top).contains(&LASSO));
        editor.touch(panels::Id::Item(Edge::Left, 0));
        put(&mut editor, Edge::Left, 3);
        let left = on(&editor, Edge::Left);
        assert_eq!(left.len(), 5);
        assert_eq!(left[2], PEN, "before what was fourth: {left:?}");
        editor.touch(panels::Id::Item(Edge::Left, 0));
        put(&mut editor, Edge::Right, 0);
        assert_eq!(
            on(&editor, Edge::Right),
            [LASSO],
            "a panel of its own"
        );
    }

    #[test]
    fn an_item_in_use_is_removed_from_the_card_and_put_down_in_its_panel() {
        let mut editor = editor(None);
        editor.touch(panels::Id::Item(Edge::Left, 0));
        assert!(editor.editing().placing);
        editor.touch(panels::Id::Item(Edge::Left, 0));
        assert!(!editor.editing().placing, "put down");
        editor.tap(Id::Item(PEN));
        editor.tap(Id::Item(PEN));
        assert!(!on(&editor, Edge::Left).contains(&PEN), "removed");
    }

    #[test]
    fn separators_are_many_and_each_can_go() {
        let mut editor = editor(None);
        [1, 3].into_iter().for_each(|at| {
            editor.tap(Id::Item(Item::Rule));
            put(&mut editor, Edge::Left, at);
        });
        let rules = |editor: &Editor| {
            let left = on(editor, Edge::Left);
            left.into_iter()
                .filter(|i| *i == Item::Rule)
                .count()
        };
        assert_eq!(rules(&editor), 2);
        editor.touch(panels::Id::Item(Edge::Left, 3));
        editor.tap(Id::Item(Item::Rule));
        assert_eq!(rules(&editor), 1);
        assert_eq!(
            on(&editor, Edge::Left)[1],
            Item::Rule,
            "the other"
        );
    }

    #[test]
    fn the_last_panel_stays_and_a_full_one_takes_no_more() {
        let mut editor = editor(None);
        let panel = |edge, n| Panel::new(vec![Item::Undo; n], edge);
        editor.panels = vec![panel(Edge::Top, 1)];
        editor.touch(panels::Id::Item(Edge::Top, 0));
        editor.tap(Id::Item(Item::Undo));
        assert_eq!(editor.panels, [panel(Edge::Top, 0)], "to hold");
        editor.panels = vec![panel(Edge::Top, LONGEST)];
        editor.tap(Id::Item(PEN));
        let upshot = editor.touch(panels::Id::Place(Edge::Top, 0));
        assert_eq!(upshot, Upshot::Drawn, "it would leave the screen");
    }

    #[test]
    fn revert_goes_back_to_what_the_note_wore_when_it_put_it_on() {
        let mut editor = editor(None);
        let first = editor.panels.to_vec();
        editor.tap(Id::Item(PEN));
        editor.tap(Id::Item(PEN));
        let back = Upshot::Change(Rearrangement::Keep(first));
        assert_eq!(editor.tap(Id::Revert), back);
        let wardrobe = Wardrobe {
            worn: Some(4),
            ..editor.wardrobe.clone()
        };
        editor.kept(wardrobe, Vec::new());
        let back = Upshot::Change(Rearrangement::Keep(Vec::new()));
        assert_eq!(editor.tap(Id::Revert), back, "another's own");
    }

    #[test]
    fn all_there_is_to_put_on_a_panel_fits_the_card() {
        let editor = editor(None);
        [(1620, 2160), (2160, 1620)]
            .into_iter()
            .for_each(|size| {
                let mut scene: Scene<Id> = Scene::new();
                editor.view(&mut scene, size);
                let nodes = scene.nodes();
                let card = nodes[0].area;
                nodes.iter().for_each(|node| {
                    assert_eq!(node.area.clip(card), node.area, "{node:?}");
                    if let Look::Label { text, kind, .. } = &node.look {
                        let (x0, _, x1, _) = node.area.bounds().unwrap();
                        let wide = widget::measure(text, *kind);
                        assert!(wide <= x1 - x0 + 1, "{text}: {wide}");
                    }
                });
            });
    }

    #[test]
    fn a_tap_off_the_keyboard_keeps_the_name_typed() {
        let mut editor = editor(Some(4));
        editor.tap(Id::Name);
        editor.name.clear();
        editor.tap(Id::Key(Key::Char('m')));
        let named = Rearrangement::Name("m".into());
        assert_eq!(editor.tap(Id::Close), Upshot::Change(named));
        assert_eq!(editor.tap(Id::Close), Upshot::Close);
    }
}
