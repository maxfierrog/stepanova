//! # Widget Module
//!
//! The design system's components, each a function named after its Figma
//! component that adds its nodes, tap targets, and holes to a scene. The
//! rules of the system live here: only an instrument in hand is filled, and
//! text only ever sits on paper.

use std::hash::Hash;
use std::iter;
use std::ops::Range;

use crate::geom::Area;
use crate::icon::Icon;
use crate::layout::Axis;
use crate::scene::Align;
use crate::scene::Look;
use crate::scene::Picture;
use crate::scene::Scene;
use crate::text::Line;
use crate::token::BODY;
use crate::token::BODY_STRONG;
use crate::token::CAPTION;
use crate::token::CAPTION_STRONG;
use crate::token::FILL_EMPTY;
use crate::token::FILL_INVERSE;
use crate::token::FILL_LEVEL;
use crate::token::ICON_DEFAULT;
use crate::token::ICON_INVERSE;
use crate::token::ICON_MUTED;
use crate::token::LINE_DEFAULT;
use crate::token::LINE_STRONG;
use crate::token::LINE_SUBTLE;
use crate::token::PAPER;
use crate::token::RADIUS_L;
use crate::token::RADIUS_M;
use crate::token::RADIUS_S;
use crate::token::SMALL;
use crate::token::SMALL_STRONG;
use crate::token::STROKE_CHOSEN;
use crate::token::STROKE_DEFAULT;
use crate::token::STROKE_THIN;
use crate::token::TEXT_DISABLED;
use crate::token::TEXT_INVERSE;
use crate::token::TEXT_PRIMARY;
use crate::token::TEXT_SECONDARY;
use crate::token::TITLE;
use crate::token::Type;

/* CONSTANTS */

/// The size of the status indicator, the same whatever it shows, so that
/// what keeps clear of it need not know.
pub const STATUS: (i32, i32) = (108, 42);
/// How far it is from the screen's right and top edges.
pub const INSET: (i32, i32) = (12, 10);

/// The size of a buffer entry's miniature.
pub const MINI: (i32, i32) = (42, 36);
/// The picture of a recent document, a page of the screen's shape.
pub const COVER: (i32, i32) = (41, 54);

/// The size of a link's tab without a count.
pub const LINK: (i32, i32) = (54, 46);

/// The space between a link tab's arrow and its count.
const LINK_GAP: i32 = 8;

/// The room a typed line keeps after its text for the caret.
const CARET: i32 = 8;

/// The length of a corner bracket's arm.
const ARM: i32 = 30;

/// The thickness of a corner bracket.
const BRACKET: i32 = 2;

/// The side of a tool item.
pub const ITEM: f32 = 58.0;

/// A panel's padding: the layout's four pixels plus the outline's two.
pub const PAD: f32 = 6.0;

/// The space between a panel's items.
pub const GAP: f32 = 4.0;

/// The size of a document thumbnail, caption included: two go side by side,
/// a margin apart, in half an upright screen.
pub const THUMB: (i32, i32) = (314, 576);

/// The size of a thumbnail's preview.
pub const PREVIEW: (i32, i32) = (314, 419);

/// The side of an icon's backing on a preview.
pub const BADGE: i32 = 48;

/// The side of a pager's arrow.
const ARROW: i32 = 34;

/// The side of a close button.
pub const CLOSE: i32 = 56;

/// The height of a button.
pub const BUTTON: i32 = 71;

/// The room a button keeps around its label, both sides together.
const MARGIN: i32 = 50;

/// The height of a choice chip.
pub const CHIP: i32 = 64;

/// How far apart choice chips are.
pub const APART: i32 = 12;

/// The height of a pill.
pub const PILL: i32 = 72;

/// The size of the exit button.
pub const EXIT: (i32, i32) = (340, 80);

/// The height of a bar at the foot of the screen over a page, and how far it
/// is from there: under the last line of a book.
pub const BAR: (i32, i32) = (80, 14);

/// The side of a light or boost switch.
pub const SWITCH: i32 = 60;

const LEVEL: Type = Type::new(20.0, 600.0);
const FLOAT_FOOT: i32 = 20;
const KNOCKOUT: i32 = 14;
const FLOAT_PAD: i32 = 18;
const GRIP: (f32, f32) = (58.0, 26.0);
const OUTLINE: f32 = 2.5;
const CORNER: f32 = 12.0;
const BELOW: i32 = PREVIEW.1 + 16;
/// The fewest letters a name is cut to.
const FEWEST: usize = 3;
const REACH: i32 = 12;
/// How tall a meter is.
const METER: i32 = 30;
/// How far round a grip a finger still takes hold of it.
const ROUND: i32 = 14;
const GLYPH: i32 = 32;
const SPILL: i32 = 6;
const DOT: i32 = 4;

/* ENUMERATIONS */

/// One place in a floater.
#[derive(Clone, Debug)]
pub enum Slot<I> {
    /// A word.
    Word {
        /// What it reads.
        text: String,
        /// The type of that.
        kind: Type,
        /// How it stands.
        mode: Mode,
        /// The widget.
        id: I,
    },
    /// A thin vertical separator.
    Rule,
}

/// How a control behaves: a word in a floater, or a tool item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// A toggle, filled while on.
    Toggle(bool),
    /// A word that answers taps.
    Button,
    /// A toggle that cannot change now.
    Greyed,
    /// A word that only informs.
    Label,
}

/// The screen edge a panel is docked to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    /// The right edge.
    Right,
    /// The left edge.
    Left,
    /// The top edge.
    Top,
}

/* IMPLEMENTATIONS */

impl Edge {
    /// The bit standing for the panel on this edge among those shut.
    pub fn bit(self) -> u8 {
        match self {
            Edge::Right => 1,
            Edge::Left => 2,
            Edge::Top => 4,
        }
    }

    /// The way a panel on this edge runs.
    pub fn axis(self) -> Axis {
        match self {
            Edge::Left | Edge::Right => Axis::Vertical,
            Edge::Top => Axis::Horizontal,
        }
    }
}

/// The size of a panel grip on a panel running along `axis`.
pub fn grip_size(axis: Axis) -> (f32, f32) {
    match axis {
        Axis::Horizontal => (GRIP.1, GRIP.0),
        Axis::Vertical => GRIP,
    }
}

/// Panel: the white frame tool items dock in, outlined on every side but
/// the screen edge it is docked to. The whole frame is chrome.
pub fn panel<I>(scene: &mut Scene<I>, id: I, frame: Area, edge: Edge)
where
    I: Copy + Eq + Hash,
{
    let back = backed(frame, edge);
    let ring = Look::ring(LINE_STRONG, STROKE_DEFAULT, CORNER);
    let fill = Look::fill(PAPER, CORNER);
    scene.push(id, back, fill);
    scene.push(id, back, ring);
    scene.target(id, frame);
    scene.hole(frame);
}

/// The place of a panel while panels are moved: its edges dashed, and
/// nothing in it.
pub fn place<I>(scene: &mut Scene<I>, id: I, frame: Area, edge: Edge)
where
    I: Copy + Eq + Hash,
{
    let dashes = Look::Dashes {
        width: STROKE_CHOSEN,
        color: LINE_STRONG,
        radius: CORNER,
    };
    scene.push(id, backed(frame, edge), dashes);
}

/// The panel of `frame` with its corners at `edge` past the screen's.
fn backed(frame: Area, edge: Edge) -> Area {
    let (x0, y0, x1, y1) = frame.bounds().unwrap_or_default();
    match edge {
        Edge::Right => Area::new(x0, y0, x1 + REACH, y1),
        Edge::Left => Area::new(x0 - REACH, y0, x1, y1),
        Edge::Top => Area::new(x0, y0 - REACH, x1, y1),
    }
}

/// Panel grip: the two rows of dots at the head of a panel running along
/// `axis`. It is small, so it answers fingers a little way round it too.
pub fn grip<I>(scene: &mut Scene<I>, id: I, area: Area, axis: Axis)
where
    I: Copy + Eq + Hash,
{
    let (x0, y0, _, _) = area.bounds().unwrap_or_default();
    (0..5)
        .flat_map(|i| (0..2).map(move |j| (i, j)))
        .map(|(i, j)| (10.0 + 9.5 * i as f32, 6.0 + 7.0 * j as f32))
        .map(|(a, b)| match axis {
            Axis::Horizontal => (b, a),
            Axis::Vertical => (a, b),
        })
        .map(|(cx, cy)| {
            let x = x0 + (cx - 2.0f32).round() as i32;
            let y = y0 + (cy - 2.0f32).round() as i32;
            Area::sized(x, y, DOT, DOT)
        })
        .for_each(|dot| scene.push(id, dot, Look::Disc { color: ICON_MUTED }));
    scene.target(id, area.grow(ROUND));
}

/// Tool item: an icon on a tile, filled only while its instrument is held
/// (a toggle that is on). A greyed item answers no taps.
pub fn item<I>(scene: &mut Scene<I>, id: I, area: Area, icon: Icon, mode: Mode)
where
    I: Copy + Eq + Hash,
{
    let held = mode == Mode::Toggle(true);
    if held {
        let tile = Look::fill(FILL_INVERSE, RADIUS_S);
        scene.push(id, area, tile);
    }
    let color = match mode {
        Mode::Toggle(true) => ICON_INVERSE,
        Mode::Greyed => TEXT_DISABLED,
        _ => ICON_DEFAULT,
    };
    let inset = (ITEM as i32 - GLYPH) / 2;
    scene.push(id, area.grow(-inset), Look::Icon { icon, color });
    if mode != Mode::Greyed {
        scene.target(id, area);
    }
}

/// Adds a modal card at `area` on a `size` screen, answering taps as
/// `card`: the screen beneath takes no ink, and a tap anywhere outside the
/// card answers as `outside`.
pub fn modal<I>(
    scene: &mut Scene<I>,
    size: (i32, i32),
    (outside, id): (I, I),
    area: Area,
) where
    I: Copy + Eq + Hash,
{
    let screen = Area::sized(0, 0, size.0, size.1);
    scene.hole(screen);
    scene.target(outside, screen);
    card(scene, id, area);
}

/// The header of card `id`: `title` over `name` from `at`, and the close
/// button `close` ending at `right`.
pub fn header<I>(
    scene: &mut Scene<I>,
    (id, close_id): (I, I),
    at: (i32, i32),
    right: i32,
    words: (&str, &str),
) where
    I: Copy + Eq + Hash,
{
    let (x, y) = at;
    let (title, name) = words;
    let wide = right - x - 2 * CLOSE;
    let label =
        |text: &str, kind, color| Look::label(text, kind, color, Align::Start);
    let heading = Area::sized(x, y, wide, 53);
    scene.push(id, heading, label(title, TITLE, TEXT_PRIMARY));
    let below = Area::sized(x, y + 61, wide, 31);
    scene.push(id, below, label(name, SMALL, TEXT_SECONDARY));
    close(scene, close_id, (right - CLOSE, y));
}

/// A floating card: paper ringed in a strong line, with a thin white margin
/// that stops whatever is beneath short of its border, since there are no
/// shadows. It answers taps on itself as `id`, so they never fall through.
pub fn card<I>(scene: &mut Scene<I>, id: I, area: Area)
where
    I: Copy + Eq + Hash,
{
    let knockout = Look::fill(PAPER, RADIUS_L + KNOCKOUT as f32);
    let ring = Look::ring(LINE_STRONG, STROKE_DEFAULT, RADIUS_L);
    scene.push(id, area.grow(KNOCKOUT), knockout);
    scene.push(id, area, ring);
    scene.target(id, area);
}

/// Where the status indicator is on a screen `width` wide.
pub fn corner(width: i32) -> Area {
    let x = width - INSET.0 - STATUS.0;
    Area::sized(x, INSET.1, STATUS.0, STATUS.1)
}

/// Status indicator, at the top right of a screen `width` wide: the
/// network's `icon`, and the battery's outline with the charge as a bare
/// number, if it is known. It opens quick settings, so it is chrome on
/// every screen, and answers fingers up to the corner and a little below.
pub fn status<I>(
    scene: &mut Scene<I>,
    id: I,
    width: i32,
    (icon, level): (Icon, Option<u8>),
) where
    I: Copy + Eq + Hash,
{
    let (x, y) = (width - INSET.0 - STATUS.0, INSET.1);
    let area = corner(width);
    let link = Look::Icon {
        color: TEXT_PRIMARY,
        icon,
    };
    let outline = Area::sized(x + 52, y + 8, 44, 26);
    let ring = Look::ring(LINE_STRONG, STROKE_THIN, RADIUS_S);
    let nub = Look::fill(FILL_LEVEL, 1.5);
    scene.push(id, area, Look::fill(PAPER, RADIUS_M));
    scene.push(id, Area::sized(x + 8, y + 5, 32, 32), link);
    scene.push(id, outline, ring);
    if let Some(level) = level {
        let level = level.to_string();
        let label = Look::label(&level, LEVEL, TEXT_PRIMARY, Align::Center);
        scene.push(id, outline, label);
    }
    scene.push(id, Area::sized(x + 97, y + 17, 3, 8), nub);
    scene.target(id, Area::new(x - 8, 0, width, y + STATUS.1 + 14));
    scene.hole(area);
}

/// A line of text in `kind` and grey `color`, starting at the left of
/// `area`.
pub fn text<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    text: &str,
    kind: Type,
    color: u8,
) where
    I: Copy + Eq + Hash,
{
    let look = Look::label(text, kind, color, Align::Start);
    scene.push(id, area, look);
}

/// A line being typed into `area`, as `kind`: its text, or `hint` in grey
/// while it is empty, with the caret after the text while `caret`.
pub fn line<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    (text, hint): (&str, &str),
    kind: Type,
    caret: bool,
) where
    I: Copy + Eq + Hash,
{
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let (_, h) = area.size();
    let (words, color) = match text.is_empty() {
        true => (hint, TEXT_SECONDARY),
        false => (text, TEXT_PRIMARY),
    };
    let start = if text.is_empty() && caret { x + 16 } else { x };
    let room = area.size().0 - (start - x);
    let words = match caret && !text.is_empty() {
        true => tail(words, kind, room - CARET),
        false => words.to_owned(),
    };
    let words_area = Area::sized(start, y, room, h);
    self::text(scene, id, words_area, &words, kind, color);
    if caret {
        let shown = if text.is_empty() { "" } else { &words };
        let after = x + measure(shown, kind) + 4;
        let bar = Look::fill(FILL_INVERSE, 0.0);
        let tall = (kind.size * 1.3) as i32;
        scene.push(
            id,
            Area::sized(after, y + (h - tall) / 2, 3, tall),
            bar,
        );
    }
}

/// A search box at `area`, as widget `id`: a magnifier, then the room for
/// what is typed, which it returns, up to the cross that empties it, as
/// `clear`, which shows if there is something to.
pub fn search<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    clear: Option<I>,
) -> Area
where
    I: Copy + Eq + Hash,
{
    let (x, y, right, _) = area.bounds().unwrap_or_default();
    let middle = y + area.size().1 / 2;
    let icon = |icon| Look::Icon {
        color: ICON_DEFAULT,
        icon,
    };
    scene.push(id, area, Look::fill(PAPER, RADIUS_L));
    scene.push(
        id,
        area,
        ring(LINE_STRONG, STROKE_DEFAULT, RADIUS_L),
    );
    scene.target(id, area);
    let glass = Area::sized(x + 28, middle - 19, 38, 38);
    scene.push(id, glass, icon(Icon::Search));
    if let Some(clear) = clear {
        let cross = Area::sized(right - 59, middle - 20, 40, 40);
        scene.push(clear, cross, icon(Icon::Close));
        scene.target(clear, cross.grow(12));
    }
    Area::sized(x + 82, middle - 21, right - 161 - x, 42)
}

/// Adds a field filling `area` as widget `id`: the text in it, in `kind`, or its
/// hint while there is none, in a box, whose edge is black while it is `on`,
/// being typed into, with the caret after the text.
pub fn field<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    words: (&str, &str),
    (kind, on): (Type, bool),
) where
    I: Copy + Eq + Hash,
{
    let (color, wide) = match on {
        true => (LINE_STRONG, STROKE_CHOSEN),
        false => (LINE_DEFAULT, STROKE_DEFAULT),
    };
    scene.push(id, area, Look::fill(PAPER, RADIUS_M));
    scene.push(id, area, ring(color, wide, RADIUS_M));
    let (x, y, right, end) = area.bounds().unwrap_or_default();
    let tall = (kind.size * 1.2) as i32;
    let top = y + (end - y - tall) / 2;
    let at = Area::new(x + 20, top, right - 20, top + tall);
    line(scene, id, at, words, kind, on);
    scene.target(id, area);
}

/// A box: paper with rounded corners, ringed in grey `color`, as fields,
/// chips and buttons are.
pub fn boxed<I>(scene: &mut Scene<I>, id: I, area: Area, color: u8)
where
    I: Copy + Eq + Hash,
{
    let fill = Look::fill(PAPER, RADIUS_M);
    scene.push(id, area, fill);
    scene.push(id, area, ring(color, STROKE_DEFAULT, RADIUS_M));
}

/// Document thumbnail: the preview in an outlined frame, then the title, on
/// two lines at most, what is `told` of it, and the lines `under` that. `at`
/// is its top left pixel; all of it answers taps.
pub fn thumbnail<I>(
    scene: &mut Scene<I>,
    id: I,
    at: (i32, i32),
    preview: Option<Picture>,
    words: (&str, Option<&str>, &[String]),
) where
    I: Copy + Eq + Hash,
{
    let frame = Area::sized(at.0, at.1, PREVIEW.0, PREVIEW.1);
    sheet(scene, id, frame, preview);
    caption(scene, id, at, words);
    scene.target(id, Area::sized(at.0, at.1, THUMB.0, THUMB.1));
}

/// A page in `frame`: `picture`, or blank without one.
pub fn sheet<I>(
    scene: &mut Scene<I>,
    id: I,
    frame: Area,
    picture: Option<Picture>,
) where
    I: Copy + Eq + Hash,
{
    page(scene, id, frame);
    if let Some(picture) = picture {
        scene.push(id, frame, Look::Image(picture));
        scene.push(
            id,
            frame,
            ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_M),
        );
    }
}

/// What is written under a thumbnail at `at`: a title on two lines at most,
/// what is `told` of it, and the lines `under` that.
pub fn caption<I>(
    scene: &mut Scene<I>,
    id: I,
    at: (i32, i32),
    (title, told, under): (&str, Option<&str>, &[String]),
) where
    I: Copy + Eq + Hash,
{
    let titled = wrap(title, BODY_STRONG, PREVIEW.0, 2);
    titled
        .iter()
        .zip(0..)
        .for_each(|(line, n)| {
            let y = at.1 + BELOW + 34 * n;
            let head = Area::sized(at.0, y, PREVIEW.0, 36);
            text(scene, id, head, line, BODY_STRONG, TEXT_PRIMARY);
        });
    let told = told.map(|line| (line, SMALL_STRONG, TEXT_PRIMARY));
    let under = under
        .iter()
        .map(|line| (line.as_str(), SMALL, TEXT_SECONDARY));
    told.into_iter()
        .chain(under)
        .zip(titled.len().max(1) as i32..)
        .for_each(|((line, kind, color), n)| {
            let y = at.1 + BELOW + 6 + 34 * n;
            let area = Area::sized(at.0, y, PREVIEW.0, 31);
            scene.push(
                id,
                area,
                Look::label(line, kind, color, Align::Start),
            );
        });
}

/// Picker tile: a blank page with a plus, and its label under it.
pub fn tile<I>(scene: &mut Scene<I>, id: I, at: (i32, i32), label: &str)
where
    I: Copy + Eq + Hash,
{
    let frame = Area::sized(at.0, at.1, PREVIEW.0, PREVIEW.1);
    page(scene, id, frame);
    let plus = Look::fill(ICON_MUTED, 1.0);
    let (x, y) = (at.0 + PREVIEW.0 / 2, at.1 + PREVIEW.1 / 2);
    [
        Area::sized(x - 18, y - 1, 36, 2),
        Area::sized(x - 1, y - 18, 2, 36),
    ]
    .into_iter()
    .for_each(|bar| scene.push(id, bar, plus.clone()));
    let caption = Area::sized(at.0, at.1 + BELOW, PREVIEW.0, 36);
    text(
        scene,
        id,
        caption,
        label,
        BODY_STRONG,
        TEXT_PRIMARY,
    );
    scene.target(id, Area::sized(at.0, at.1, PREVIEW.0, BELOW + 36));
}

/// Adds the pager for page `page` of `pages`, if there are more than one,
/// centred on `at`, the top of its row: the way back, "page / pages", the
/// way on, each greyed at its end. The words are widget `id`, and the way
/// to a page is widget `turn` of it.
pub fn pager<I>(
    scene: &mut Scene<I>,
    (id, turn): (I, impl Fn(usize) -> I),
    (x, top): (i32, i32),
    (page, pages): (usize, usize),
) where
    I: Copy + Eq + Hash,
{
    if pages < 2 {
        return;
    }
    let label = format!("{} / {pages}", page + 1);
    let (wide, y) = (measure(&label, CAPTION), top + 16);
    let words = Area::sized(x - wide / 2, y, wide, ARROW);
    let look = Look::label(&label, CAPTION, TEXT_PRIMARY, Align::Start);
    scene.push(id, words, look);
    [
        (
            turn(page.saturating_sub(1)),
            Icon::Left,
            x - wide / 2 - 40 - ARROW,
            page > 0,
        ),
        (
            turn(page + 1),
            Icon::Right,
            x + wide / 2 + 40,
            page + 1 < pages,
        ),
    ]
    .into_iter()
    .for_each(|(id, icon, x, live)| {
        let area = Area::sized(x, y, ARROW, ARROW);
        let color = if live { ICON_DEFAULT } else { ICON_MUTED };
        scene.push(id, area, Look::Icon { color, icon });
        if live {
            scene.target(id, area.grow(12));
            scene.run(id);
        }
    });
}

/// Close button: a cross in a square that answers taps.
pub fn close<I>(scene: &mut Scene<I>, id: I, at: (i32, i32))
where
    I: Copy + Eq + Hash,
{
    let area = Area::sized(at.0, at.1, CLOSE, CLOSE);
    let icon = Look::Icon {
        color: ICON_DEFAULT,
        icon: Icon::Close,
    };
    scene.push(id, area, icon);
    scene.target(id, area);
}

/// The library's empty state: a faint page over "No documents", centred on
/// a `size` screen.
pub fn empty<I>(scene: &mut Scene<I>, id: I, room: Area)
where
    I: Copy + Eq + Hash,
{
    let (left, top, _, _) = room.bounds().unwrap_or_default();
    let (wide, tall) = room.size();
    let (x, y) = (left + (wide - 96) / 2, top + (tall - 192) / 2);
    let outline = ring(LINE_DEFAULT, OUTLINE, RADIUS_M);
    scene.push(id, Area::sized(x, y, 96, 128), outline);
    let look = Look::label(
        "No documents",
        BODY,
        TEXT_SECONDARY,
        Align::Center,
    );
    let x = left + (wide - 208) / 2;
    scene.push(id, Area::sized(x, y + 156, 208, 36), look);
}

/// Swipe hint: the edge of a page peeking in from the right of a `size`
/// screen, with a chevron pointing the way it comes in.
pub fn peek<I>(scene: &mut Scene<I>, id: I, size: (i32, i32))
where
    I: Copy + Eq + Hash,
{
    let y = (size.1 - 400) / 2;
    let page = Area::sized(size.0 - 56, y, 300, 400);
    let fill = Look::fill(PAPER, RADIUS_L);
    scene.push(id, page, fill);
    scene.push(id, page, ring(LINE_SUBTLE, OUTLINE, RADIUS_L));
    let chevron = Area::sized(size.0 - 110, (size.1 - 56) / 2, 28, 56);
    let icon = Look::Icon {
        icon: Icon::Chevron,
        color: LINE_SUBTLE,
    };
    scene.push(id, chevron, icon);
}

/// A parameter option: an icon on a tile, ringed while it is chosen.
pub fn option<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    icon: Icon,
    chosen: bool,
) where
    I: Copy + Eq + Hash,
{
    if chosen {
        let fill = Look::fill(PAPER, RADIUS_S);
        scene.push(id, area, fill);
        scene.push(
            id,
            area,
            ring(LINE_STRONG, STROKE_CHOSEN, RADIUS_S),
        );
    }
    let icon = Look::Icon {
        color: ICON_DEFAULT,
        icon,
    };
    scene.push(id, area.grow(-12), icon);
    scene.target(id, area);
}

/// A colour option: a disc of the colour, ringed while it is chosen.
pub fn swatch<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    rgb: u32,
    chosen: bool,
) where
    I: Copy + Eq + Hash,
{
    scene.push(id, area.grow(-18), Look::Swatch { rgb });
    if chosen {
        let circle = ring(ICON_DEFAULT, STROKE_CHOSEN, 15.0);
        scene.push(id, area.grow(-14), circle);
    }
    scene.target(id, area);
}

/// Settings group: an icon and a one-word name in the Settings column,
/// marked by a bar while chosen. All of `area`, a 76 px row, answers taps.
pub fn group<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    icon: Icon,
    name: &str,
    chosen: bool,
) where
    I: Copy + Eq + Hash,
{
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    if chosen {
        let bar = Look::fill(FILL_INVERSE, 0.0);
        scene.push(id, Area::sized(x, y + 16, 5, 44), bar);
    }
    let look = Look::Icon {
        color: ICON_DEFAULT,
        icon,
    };
    scene.push(id, Area::sized(x + 65, y + 22, 32, 32), look);
    let look = Look::Label {
        kind: if chosen { BODY_STRONG } else { BODY },
        text: name.to_owned(),
        color: TEXT_PRIMARY,
        align: Align::Start,
    };
    scene.push(id, Area::sized(x + 121, y + 20, 300, 36), look);
    scene.target(id, area);
}

/// Choice chips: options in a row that ends at the top right corner `end`,
/// twelve pixels apart, the chosen one ringed and set in medium.
pub fn choices<I>(
    scene: &mut Scene<I>,
    end: (i32, i32),
    options: &[(I, &str, bool)],
) where
    I: Copy + Eq + Hash,
{
    let kind = |chosen| if chosen { BODY_STRONG } else { BODY };
    let widths: Vec<i32> = options
        .iter()
        .map(|(_, label, chosen)| measure(label, kind(*chosen)) + 52)
        .collect();
    let total = widths.iter().sum::<i32>() + APART * (widths.len() as i32 - 1);
    let starts = widths
        .iter()
        .scan(end.0 - total, |x, width| {
            let start = *x;
            *x += width + APART;
            Some(start)
        });
    options
        .iter()
        .zip(starts.zip(&widths))
        .for_each(|(&(id, label, chosen), (x, width))| {
            let area = Area::sized(x, end.1, *width, CHIP);
            chip(scene, id, area, (label, chosen));
        });
}

/// A choice chip filling `area`, ringed and set in medium if it is chosen.
pub fn chip<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    (label, chosen): (&str, bool),
) where
    I: Copy + Eq + Hash,
{
    let (kind, color, stroke) = match chosen {
        true => (BODY_STRONG, LINE_STRONG, STROKE_CHOSEN),
        false => (BODY, LINE_DEFAULT, STROKE_DEFAULT),
    };
    page_fill(scene, id, area, RADIUS_M);
    scene.push(id, area, ring(color, stroke, RADIUS_M));
    let (wide, tall) = area.size();
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let words = Area::sized(x + 20, y, wide - 40, tall);
    let look = Look::label(label, kind, TEXT_PRIMARY, Align::Center);
    scene.push(id, words, look);
    scene.target(id, area);
}

/// What is `widths` wide in rows, each as much of it as `wide` holds with
/// the room between chips: the numbers of each row's.
pub fn flow(widths: &[i32], wide: i32) -> Vec<Range<usize>> {
    let mut rows: Vec<Range<usize>> = Vec::new();
    let mut used = 0;
    widths
        .iter()
        .enumerate()
        .for_each(|(n, width)| match rows.last_mut() {
            Some(row) if used + APART + width <= wide => {
                used += APART + width;
                row.end = n + 1;
            },
            _ => {
                used = *width;
                rows.push(n..n + 1);
            },
        });
    rows
}

/// Pill: an outlined button with an icon and a word, its top left at `at`.
/// Returns its width.
pub fn pill<I>(
    scene: &mut Scene<I>,
    id: I,
    at: (i32, i32),
    icon: Icon,
    label: &str,
) -> i32
where
    I: Copy + Eq + Hash,
{
    let width = measure(label, BODY) + 86;
    let area = Area::sized(at.0, at.1, width, PILL);
    page_fill(scene, id, area, RADIUS_M);
    scene.push(
        id,
        area,
        ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_M),
    );
    let look = Look::Icon {
        color: ICON_DEFAULT,
        icon,
    };
    scene.push(
        id,
        Area::sized(at.0 + 18, at.1 + 21, 30, 30),
        look,
    );
    let text = Area::sized(at.0 + 60, at.1 + 18, width - 60, 36);
    label_at(scene, id, text, label, TEXT_PRIMARY);
    scene.target(id, area);
    width
}

/// Exit button: Exit to reMarkable, strongly outlined, its top left at
/// `at`.
pub fn exit<I>(scene: &mut Scene<I>, id: I, at: (i32, i32))
where
    I: Copy + Eq + Hash,
{
    let area = Area::sized(at.0, at.1, EXIT.0, EXIT.1);
    let label = "Exit to reMarkable";
    page_fill(scene, id, area, RADIUS_M);
    scene.push(
        id,
        area,
        ring(LINE_STRONG, STROKE_DEFAULT, RADIUS_M),
    );
    let inner = 30 + 16 + measure(label, BODY);
    let x = at.0 + (EXIT.0 - inner) / 2;
    let look = Look::Icon {
        color: ICON_DEFAULT,
        icon: Icon::Exit,
    };
    scene.push(id, Area::sized(x, at.1 + 25, 30, 30), look);
    let text = Area::sized(x + 46, at.1 + 22, inner - 46, 36);
    label_at(scene, id, text, label, TEXT_PRIMARY);
    scene.target(id, area);
}

/// Light switch or boost switch: a 60 px square with a lamp, filled while
/// on, showing the first of `icons` when on and the second when off.
pub fn switch<I>(
    scene: &mut Scene<I>,
    id: I,
    at: (i32, i32),
    on: bool,
    icons: (Icon, Icon),
) where
    I: Copy + Eq + Hash,
{
    let area = Area::sized(at.0, at.1, SWITCH, SWITCH);
    let (icon, color) = match on {
        true => (icons.0, ICON_INVERSE),
        false => (icons.1, ICON_DEFAULT),
    };
    match on {
        true => {
            let fill = Look::fill(FILL_INVERSE, RADIUS_L);
            scene.push(id, area, fill);
        },
        false => {
            page_fill(scene, id, area, RADIUS_L);
            let look = ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_L);
            scene.push(id, area, look);
        },
    }
    scene.push(id, area.grow(-10), Look::Icon { icon, color });
    scene.target(id, area);
}

/// A button filling `area` that says `label` on black: it does what the tap
/// before asked for.
pub fn firm<I>(scene: &mut Scene<I>, id: I, area: Area, label: &str)
where
    I: Copy + Eq + Hash,
{
    word(scene, id, area, label, BODY, Mode::Toggle(true));
}

/// Status dot: 16 pixels, its top left at `at`, filled while `on` (in
/// reach, up) and a ring while not.
pub fn dot<I>(scene: &mut Scene<I>, id: I, at: (i32, i32), on: bool)
where
    I: Copy + Eq + Hash,
{
    let look = match on {
        true => Look::fill(FILL_INVERSE, 8.0),
        false => Look::ring(LINE_STRONG, STROKE_DEFAULT, 8.0),
    };
    scene.push(id, Area::sized(at.0, at.1, 16, 16), look);
}

/// A meter from the top left corner `x`, `y`, `wide` across, filled as far as
/// the first of `levels` reaches, in its shade: what fills it keeps to its
/// round ends, and is a dot at the least. What it is a part of comes after,
/// each reaching as far as it says, if that is any further.
pub fn meter<I>(
    scene: &mut Scene<I>,
    id: I,
    (x, y, wide): (i32, i32, i32),
    levels: &[(i32, u8)],
) where
    I: Copy + Eq + Hash,
{
    let round = METER as f32 / 2.0;
    let mut reached = 0;
    let shown: Vec<(i32, u8)> = levels
        .iter()
        .map(|(reach, shade)| ((*reach).clamp(METER, wide), *shade))
        .filter(|(reach, _)| {
            let further = *reach > reached;
            reached = reached.max(*reach);
            further
        })
        .collect();
    shown
        .into_iter()
        .rev()
        .for_each(|(reach, shade)| {
            let area = Area::sized(x, y, reach, METER);
            scene.push(id, area, Look::fill(shade, round));
        });
    let whole = Area::sized(x, y, wide, METER);
    scene.push(
        id,
        whole,
        Look::ring(LINE_STRONG, STROKE_DEFAULT, round),
    );
}

/// How far something is, `done` of `all`: a thin line along `area`, dark as
/// far as it is done.
pub fn gauge<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    (done, all): (u64, u64),
) where
    I: Copy + Eq + Hash,
{
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let (wide, tall) = area.size();
    let round = tall as f32 / 2.0;
    let part = done.min(all) as f32 / all.max(1) as f32;
    let far = ((wide as f32 * part) as i32).max(tall);
    scene.push(id, area, Look::fill(FILL_EMPTY, round));
    let done = Area::sized(x, y, far, tall);
    scene.push(id, done, Look::fill(FILL_INVERSE, round));
}

/// Radio row: across `row`, 60 pixels tall, a circle `indent` in, filled
/// if `chosen`, `name` beside it, and `kind` at the right. The whole row
/// answers taps.
pub fn radio<I>(
    scene: &mut Scene<I>,
    id: I,
    (row, indent): (Area, i32),
    (name, kind, chosen): (&str, &str, bool),
) where
    I: Copy + Eq + Hash,
{
    let (left, y, right, _) = row.bounds().unwrap_or_default();
    let x = left + indent;
    let circle = Area::sized(x, y + 12, 36, 36);
    scene.push(
        id,
        circle,
        Look::ring(LINE_STRONG, STROKE_DEFAULT, 18.0),
    );
    if chosen {
        let dot = Look::fill(FILL_INVERSE, 9.0);
        scene.push(id, Area::sized(x + 9, y + 21, 18, 18), dot);
    }
    let taken = if kind.is_empty() { 60 } else { 160 };
    let at = Area::sized(x + 60, y + 12, right - x - taken, 36);
    text(scene, id, at, name, BODY, TEXT_PRIMARY);
    let look = Look::label(kind, CAPTION, TEXT_SECONDARY, Align::End);
    scene.push(
        id,
        Area::sized(right - 100, y + 14, 100, 31),
        look,
    );
    scene.target(id, row);
}

/// Button: outlined, reading `label`, its top left at `at`. Returns its
/// width.
pub fn button<I>(
    scene: &mut Scene<I>,
    id: I,
    at: (i32, i32),
    label: &str,
) -> i32
where
    I: Copy + Eq + Hash,
{
    let width = breadth(label);
    let area = Area::sized(at.0, at.1, width, BUTTON);
    boxed(scene, id, area, LINE_STRONG);
    let look = Look::label(label, BODY, TEXT_PRIMARY, Align::Center);
    scene.push(id, area, look);
    scene.target(id, area);
    width
}

/// Button that shows `icon` and no word, `side` across and tall as the ones
/// beside it are, ringed in `color` as they are, its top left at `at`.
pub fn stud<I>(
    scene: &mut Scene<I>,
    id: I,
    at: (i32, i32),
    (side, color): (i32, u8),
    icon: Icon,
) where
    I: Copy + Eq + Hash,
{
    let area = Area::sized(at.0, at.1, side, side);
    boxed(scene, id, area, color);
    let look = Look::Icon {
        color: ICON_DEFAULT,
        icon,
    };
    scene.push(id, area.grow((GLYPH - side) / 2), look);
    scene.target(id, area);
}

/// The width of a button reading `label`.
pub fn breadth(label: &str) -> i32 {
    measure(label, BODY) + MARGIN
}

/// A thin subtle line filling `area`, between groups of rows or columns.
pub fn divider<I>(scene: &mut Scene<I>, id: I, area: Area)
where
    I: Copy + Eq + Hash,
{
    let line = Look::fill(LINE_SUBTLE, 0.0);
    scene.push(id, area, line);
}

/// The subtle separator between a panel's items, across the panel: standing
/// where `area` does, in a horizontal one.
pub fn rule<I>(scene: &mut Scene<I>, id: I, area: Area)
where
    I: Copy + Eq + Hash,
{
    let (x0, y0, x1, y1) = area.bounds().unwrap_or_default();
    let line = match y1 - y0 > x1 - x0 {
        true => Area::sized(x0 + 5, y0 + 10, 2, 38),
        false => Area::sized(x0 + 10, y0 + 5, 38, 2),
    };
    scene.push(id, line, Look::fill(LINE_SUBTLE, 0.0));
}

/// A hidden panel's grip: a small square peeking from the edge it is docked
/// to, showing the instrument in hand if there is one, else a few dots. The
/// visible square is 40 px; `frame` includes the outline's two pixels beyond
/// the edge.
pub fn tab<I>(
    scene: &mut Scene<I>,
    id: I,
    frame: Area,
    edge: Edge,
    held: Option<Icon>,
) where
    I: Copy + Eq + Hash,
{
    let (x0, y0, x1, y1) = frame.bounds().unwrap_or_default();
    let (back, origin) = match edge {
        Edge::Right => (Area::new(x0, y0, x1 + REACH, y1), (x0, y0)),
        Edge::Left => (Area::new(x0 - REACH, y0, x1, y1), (x0 + 2, y0)),
        Edge::Top => (Area::new(x0, y0 - REACH, x1, y1), (x0, y0 + 2)),
    };
    let fill = Look::fill(PAPER, RADIUS_M);
    scene.push(id, back, fill);
    scene.push(
        id,
        back,
        ring(LINE_STRONG, STROKE_DEFAULT, RADIUS_M),
    );
    match held {
        Some(icon) => {
            let area = Area::sized(origin.0 + 6, origin.1 + 6, 28, 28);
            let look = Look::Icon {
                color: ICON_DEFAULT,
                icon,
            };
            scene.push(id, area, look);
        },
        None => [(14, 14), (23, 14), (14, 23), (23, 23)]
            .into_iter()
            .map(|(dx, dy)| Area::sized(origin.0 + dx, origin.1 + dy, DOT, DOT))
            .for_each(|dot| {
                scene.push(id, dot, Look::Disc { color: ICON_MUTED })
            }),
    }
    scene.target(id, frame);
    scene.hole(frame);
}

/// Page item: the current page over a short rule and the page count, in a
/// tool item's width; numbers too wide for it spill a little into the
/// panel's padding rather than be cut, which holds four digits. Dashes
/// while there are no pages yet.
pub fn paging<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    current: usize,
    total: usize,
) where
    I: Copy + Eq + Hash,
{
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let (x, width) = (x - SPILL, ITEM as i32 + 2 * SPILL);
    let said = |n: usize| match total {
        0 => "–".to_owned(),
        _ => n.to_string(),
    };
    let number = Look::label(
        &said(current),
        SMALL_STRONG,
        TEXT_PRIMARY,
        Align::Center,
    );
    scene.push(id, Area::sized(x, y + 8, width, 31), number);
    let rule = Look::fill(LINE_SUBTLE, 0.0);
    scene.push(
        id,
        Area::sized(x + SPILL + 16, y + 40, 26, 2),
        rule,
    );
    let count = Look::label(
        &said(total),
        CAPTION,
        TEXT_SECONDARY,
        Align::Center,
    );
    scene.push(id, Area::sized(x, y + 44, width, 27), count);
    scene.target(id, area);
}

/// Checkbox: a box, filled with a tick while on.
pub fn checkbox<I>(scene: &mut Scene<I>, id: I, area: Area, on: bool)
where
    I: Copy + Eq + Hash,
{
    let fill = Look::Fill {
        color: if on { FILL_INVERSE } else { PAPER },
        radius: RADIUS_S,
    };
    scene.push(id, area, fill);
    scene.push(
        id,
        area,
        ring(LINE_STRONG, STROKE_CHOSEN, RADIUS_S),
    );
    if on {
        let tick = Look::Icon {
            color: ICON_INVERSE,
            icon: Icon::Check,
        };
        scene.push(id, area, tick);
    }
}

/// An icon on a thumbnail, its top left at `at`, on paper of its own.
pub fn badge<I>(scene: &mut Scene<I>, id: I, at: (i32, i32), icon: Icon)
where
    I: Copy + Eq + Hash,
{
    let fill = Look::fill(PAPER, RADIUS_M);
    scene.push(id, Area::sized(at.0, at.1, BADGE, BADGE), fill);
    let look = Look::Icon {
        color: ICON_DEFAULT,
        icon,
    };
    scene.push(id, Area::sized(at.0 + 8, at.1 + 8, 32, 32), look);
}

/// The room a link's tab takes, its top right at `at`, showing `count` if
/// there is one.
pub fn linked(at: (i32, i32), count: Option<usize>) -> Area {
    let wide = count.map_or(0, |n| {
        measure(&n.to_string(), CAPTION_STRONG) + LINK_GAP
    });
    Area::sized(at.0 - LINK.0 - wide, at.1, LINK.0 + wide, LINK.1)
}

/// A link's tab: `icon` on a small rounded square of paper, outlined, in
/// `area`, the room [`linked`] says it takes, followed by `count` if there is
/// one.
pub fn link<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    icon: Icon,
    count: Option<usize>,
) where
    I: Copy + Eq + Hash,
{
    let (x, y, right, _) = area.bounds().unwrap_or_default();
    scene.push(id, area, Look::fill(PAPER, RADIUS_M));
    scene.push(
        id,
        area,
        ring(LINE_STRONG, STROKE_DEFAULT, RADIUS_M),
    );
    let look = Look::Icon {
        color: ICON_DEFAULT,
        icon,
    };
    scene.push(id, Area::sized(x + 14, y + 10, 26, 26), look);
    if let Some(count) = count {
        let text = count.to_string();
        let from = x + 14 + 26 + LINK_GAP;
        let label = Area::sized(from, y, right - from, LINK.1);
        let look =
            Look::label(&text, CAPTION_STRONG, TEXT_PRIMARY, Align::Start);
        scene.push(id, label, look);
    }
    scene.target(id, area);
    scene.hole(area);
}

/// Corner brackets around `area`: an arm along each side from each
/// corner.
pub fn brackets<I>(scene: &mut Scene<I>, id: I, area: Area)
where
    I: Copy + Eq + Hash,
{
    let Some((x0, y0, x1, y1)) = area.bounds() else {
        return;
    };
    let (arm, w) = (ARM, BRACKET);
    [
        Area::sized(x0, y0, arm, w),
        Area::sized(x0, y0, w, arm),
        Area::sized(x1 - arm, y0, arm, w),
        Area::sized(x1 - w, y0, w, arm),
        Area::sized(x1 - arm, y1 - w, arm, w),
        Area::sized(x1 - w, y1 - arm, w, arm),
        Area::sized(x0, y1 - w, arm, w),
        Area::sized(x0, y1 - arm, w, arm),
    ]
    .into_iter()
    .for_each(|bar| scene.push(id, bar, Look::fill(LINE_STRONG, 0.0)));
}

/// A buffer entry in a tool panel: its miniature `mini`, marked if it is
/// `linked`, outlined if `chosen`.
pub fn entry<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    (mini, linked): (Option<&Picture>, bool),
    chosen: bool,
) where
    I: Copy + Eq + Hash,
{
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    if chosen {
        scene.push(id, area, Look::fill(PAPER, RADIUS_S));
        scene.push(
            id,
            area,
            ring(LINE_STRONG, STROKE_CHOSEN, RADIUS_S),
        );
    }
    if let Some(mini) = mini {
        let at = Area::sized(x + 4, y + 17, MINI.0, MINI.1);
        scene.push(id, at, Look::Image(mini.clone()));
    }
    if linked {
        let look = Look::Icon {
            color: ICON_DEFAULT,
            icon: Icon::Linked,
        };
        scene.push(id, Area::sized(x + 39, y + 5, 15, 15), look);
    }
    scene.target(id, area);
}

/// A recent document in a tool panel: its page `mini`, or a blank one.
pub fn cover<I>(scene: &mut Scene<I>, id: I, area: Area, mini: Option<&Picture>)
where
    I: Copy + Eq + Hash,
{
    let (x, y, _, _) = area.bounds().unwrap_or_default();
    let left = (ITEM as i32 - COVER.0) / 2;
    let page = Area::sized(x + left, y + 2, COVER.0, COVER.1);
    if let Some(mini) = mini {
        scene.push(id, page, Look::Image(mini.clone()));
    }
    scene.push(id, page, ring(LINE_STRONG, 1.0, 0.0));
    scene.target(id, area);
}

/// The end of `text` that fits in `room` pixels in `kind`, after an
/// ellipsis if it is cut, so the end of a line being typed stays in view.
fn tail(text: &str, kind: Type, room: i32) -> String {
    if measure(text, kind) <= room {
        return text.to_owned();
    }
    let starts: Vec<usize> = text
        .char_indices()
        .map(|(at, _)| at)
        .collect();
    let cut = |at: usize| format!("…{}", &text[at..]);
    let first = starts.partition_point(|at| measure(&cut(*at), kind) > room);
    starts
        .get(first)
        .map_or_else(|| "…".to_owned(), |at| cut(*at))
}

/// `text` broken at spaces into lines no wider than `width` in `kind`, at
/// most `most` of them: the last ends with an ellipsis if text is left
/// over, and a word wider than a line is left to the painter to cut.
pub fn wrap(text: &str, kind: Type, width: i32, most: usize) -> Vec<String> {
    let lines = text.split_whitespace().fold(
        Vec::new(),
        |mut lines: Vec<String>, word| {
            let joined = lines
                .last()
                .map(|line| format!("{line} {word}"))
                .filter(|joined| measure(joined, kind) <= width);
            match (joined, lines.last_mut()) {
                (Some(joined), Some(line)) => *line = joined,
                _ => lines.push(word.to_owned()),
            }
            lines
        },
    );
    let over = lines.len() > most;
    let mut kept: Vec<String> = lines
        .into_iter()
        .take(most)
        .collect();
    if let Some(last) = kept.last_mut().filter(|_| over) {
        let ended = last
            .rmatch_indices(' ')
            .map(|(at, _)| at);
        let ended = iter::once(last.len())
            .chain(ended)
            .map(|at| format!("{}…", &last[..at]))
            .find(|line| measure(line, kind) <= width);
        *last = ended.unwrap_or_else(|| format!("{last}…"));
    }
    kept
}

/// The least width `text` in `kind` can be broken in without more lines than
/// it takes in `width`, so that they are about as long as one another.
pub fn even(text: &str, kind: Type, width: i32) -> i32 {
    let count = |width: i32| wrap(text, kind, width, usize::MAX).len();
    let lines = count(width);
    let least = text
        .split_whitespace()
        .map(|word| measure(word, kind))
        .fold(0, i32::max);
    let (_, width) =
        (0..i32::BITS).fold((least - 1, width), |(low, high), _| {
            let middle = low + (high - low) / 2;
            match middle <= low || count(middle) > lines {
                true => (middle, high),
                false => (low, middle),
            }
        });
    width
}

/// The first `most` characters of `text`, and an ellipsis if there are more.
pub fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

/// `text` in `kind`, no wider than `most`: cut, if it takes that, or nothing,
/// if too little would be left of it to tell it by.
pub fn fitted(text: &str, kind: Type, most: i32) -> Option<String> {
    let fits = |text: &str| measure(text, kind) <= most;
    if fits(text) {
        return Some(text.to_owned());
    }
    let lengths: Vec<usize> = (FEWEST..text.chars().count()).collect();
    let fit = lengths.partition_point(|length| fits(&cut(text, *length)));
    let length = lengths[..fit].last()?;
    Some(cut(text, *length))
}

/// The width `text` takes in `kind`, in whole pixels.
pub fn measure(text: &str, kind: Type) -> i32 {
    Line::measure(kind.face, text, kind.size, kind.weight).ceil() as i32
}

/// Floater: words and separators in a card at the bottom centre of a `size`
/// screen, `height` pixels tall. A word filled while on is an active toggle;
/// a word that is not live is greyed and answers no taps. Returns where it is.
pub fn floater<I>(
    scene: &mut Scene<I>,
    id: I,
    size: (i32, i32),
    height: i32,
    slots: &[Slot<I>],
) -> Area
where
    I: Copy + Eq + Hash,
{
    let width = wide(slots);
    let at = ((size.0 - width) / 2, size.1 - FLOAT_FOOT - height);
    bar(scene, id, at, height, slots);
    Area::sized(at.0, at.1, width, height)
}

/// How wide a floater or bar of `slots` is.
pub fn wide<I>(slots: &[Slot<I>]) -> i32 {
    let widths: i32 = slots
        .iter()
        .map(|slot| match slot {
            Slot::Word { text, kind, .. } => measure(text, *kind) + 40,
            Slot::Rule => 2,
        })
        .sum();
    widths + 12 * (slots.len() as i32 - 1) + 2 * FLOAT_PAD
}

/// A floater's card with its top left corner at `at`, as a menu by what it
/// acts on.
pub fn bar<I>(
    scene: &mut Scene<I>,
    id: I,
    at: (i32, i32),
    height: i32,
    slots: &[Slot<I>],
) where
    I: Copy + Eq + Hash,
{
    raft(
        scene,
        id,
        Area::sized(at.0, at.1, wide(slots), height),
    );
    row(scene, id, at, height, slots);
}

/// The card of a floater or a bar at `area`, over the page: no ink goes
/// under it.
pub fn raft<I>(scene: &mut Scene<I>, id: I, area: Area)
where
    I: Copy + Eq + Hash,
{
    scene.push(id, area, Look::fill(PAPER, RADIUS_L));
    scene.push(
        id,
        area,
        ring(LINE_STRONG, STROKE_DEFAULT, RADIUS_L),
    );
    scene.target(id, area);
    scene.hole(area);
}

/// The slots of a bar, laid along a row `height` tall from `at`, as
/// [`bar`] lays them on its card.
pub fn row<I>(
    scene: &mut Scene<I>,
    id: I,
    (x, y): (i32, i32),
    height: i32,
    slots: &[Slot<I>],
) where
    I: Copy + Eq + Hash,
{
    let widths: Vec<i32> = slots
        .iter()
        .map(|slot| match slot {
            Slot::Word { text, kind, .. } => measure(text, *kind) + 40,
            Slot::Rule => 2,
        })
        .collect();
    let mut left = x + FLOAT_PAD;
    slots
        .iter()
        .zip(widths)
        .for_each(|(slot, w)| {
            let mid = y + height / 2;
            match slot {
                Slot::Rule => {
                    let rule = Look::fill(LINE_SUBTLE, 0.0);
                    scene.push(id, Area::sized(left, mid - 18, 2, 36), rule);
                },
                Slot::Word {
                    id,
                    text,
                    kind,
                    mode,
                } => {
                    let area = Area::sized(left, mid - 30, w, 60);
                    word(scene, *id, area, text, *kind, *mode);
                },
            }
            left += w + 12;
        });
}

/* Utilities for widgets */

fn word<I>(
    scene: &mut Scene<I>,
    id: I,
    area: Area,
    text: &str,
    kind: Type,
    mode: Mode,
) where
    I: Copy + Eq + Hash,
{
    let on = mode == Mode::Toggle(true);
    if on {
        let fill = Look::fill(FILL_INVERSE, RADIUS_M);
        scene.push(id, area, fill);
    }
    let color = match mode {
        Mode::Toggle(true) => TEXT_INVERSE,
        Mode::Greyed => TEXT_DISABLED,
        _ => TEXT_PRIMARY,
    };
    let look = Look::Label {
        kind: if on { Type::new(kind.size, 500.0) } else { kind },
        text: text.to_owned(),
        align: Align::Center,
        color,
    };
    scene.push(id, area, look);
    if matches!(mode, Mode::Toggle(_) | Mode::Button) {
        scene.target(id, area);
    }
}

fn page<I>(scene: &mut Scene<I>, id: I, frame: Area)
where
    I: Copy + Eq + Hash,
{
    let fill = Look::fill(PAPER, RADIUS_M);
    scene.push(id, frame, fill);
    scene.push(
        id,
        frame,
        ring(LINE_DEFAULT, STROKE_DEFAULT, RADIUS_M),
    );
}

fn page_fill<I>(scene: &mut Scene<I>, id: I, area: Area, radius: f32)
where
    I: Copy + Eq + Hash,
{
    let fill = Look::fill(PAPER, radius);
    scene.push(id, area, fill);
}

fn label_at<I>(scene: &mut Scene<I>, id: I, area: Area, text: &str, color: u8)
where
    I: Copy + Eq + Hash,
{
    let look = Look::label(text, BODY, color, Align::Start);
    scene.push(id, area, look);
}

fn ring(color: u8, width: f32, radius: f32) -> Look {
    Look::ring(color, width, radius)
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::scene::Node;

    #[test]
    fn a_meter_shows_what_its_level_is_a_part_of() {
        let drawn = |(filled, behind)| {
            let mut scene: Scene<u8> = Scene::new();
            let levels = [(filled, FILL_LEVEL), (behind, FILL_EMPTY)];
            meter(&mut scene, 0, (0, 0, 1000), &levels);
            let wide = |node: &Node<u8>| node.area.size().0;
            scene
                .nodes()
                .iter()
                .map(wide)
                .collect::<Vec<i32>>()
        };
        assert_eq!(
            drawn((1, 910)),
            [910, METER, 1000],
            "the part above"
        );
        assert_eq!(drawn((300, 0)), [300, 1000], "a part of nothing");
        assert_eq!(drawn((300, 300)), [300, 1000], "nothing above");
    }

    #[test]
    fn a_reason_wraps_at_spaces_to_the_lines_it_may_take() {
        let why = "The server's key is not the one paired with; pair again \
                   if it changed.";
        let two = wrap(why, BODY, 900, 2);
        assert_eq!(two.len(), 2, "{two:?}");
        assert_eq!(two.join(" "), why, "nothing lost");
        assert!(
            two.iter()
                .all(|line| measure(line, BODY) <= 900)
        );
        let one = wrap(why, BODY, 900, 1);
        assert!(one[0].ends_with('…'), "{one:?}");
        let over = |width: &i32| {
            let line = &wrap(why, BODY, *width, 1)[0];
            measure(line, BODY) > *width
        };
        assert_eq!(
            (200..900).find(over),
            None,
            "the ellipsis has room"
        );
        assert_eq!(wrap("Online", BODY, 900, 2), ["Online"]);
    }

    use crate::geom::Point;

    #[test]
    fn lines_can_be_broken_as_long_as_one_another() {
        let when = "Every day at 08:00 and 19:00";
        let room = measure("Every day at 08:00 and", BODY) + 4;
        let own = even(when, BODY, room);
        let lines = wrap(when, BODY, own, 9);
        assert_eq!(lines, ["Every day at", "08:00 and 19:00"]);
        let whole = measure(when, BODY);
        assert_eq!(even(when, BODY, 2 * whole), whole, "one line");
        assert_eq!(
            even("Wednesdays", BODY, 5),
            5,
            "no narrower than told"
        );
    }

    #[test]
    fn a_separator_goes_across_its_panel() {
        let mut scene = Scene::new();
        rule(&mut scene, 1, Area::sized(0, 0, 12, 58));
        rule(&mut scene, 1, Area::sized(0, 0, 58, 12));
        let [stands, lies] = [0, 1].map(|n| scene.nodes()[n].area);
        assert_eq!(stands, Area::sized(5, 10, 2, 38));
        assert_eq!(lies, Area::sized(10, 5, 38, 2));
    }

    #[test]
    fn a_long_title_takes_two_lines_and_all_stays_in_its_place() {
        let lines = |title: &str| -> Vec<(String, i32)> {
            let mut scene = Scene::new();
            let under = ["Ann Lee".to_owned(), "1895".to_owned()];
            thumbnail(&mut scene, 1, (0, 0), None, (title, None, &under));
            let lines = scene.nodes().iter();
            lines
                .filter_map(|node| match &node.look {
                    Look::Label { text, .. } => Some((text.clone(), node.area)),
                    _ => None,
                })
                .map(|(text, area)| (text, area.bounds().unwrap().3))
                .collect()
        };
        assert_eq!(lines("Rivers").len(), 3);
        let title = "How a power bends a line";
        let long = lines(title);
        let [first, second, .., last] = &long[..] else {
            panic!("it has four lines");
        };
        assert_eq!(format!("{} {}", first.0, second.0), title);
        assert!(last.0 == "1895" && last.1 < THUMB.1, "{last:?}");
    }

    #[test]
    fn held_items_are_filled_and_tappable_to_their_edge() {
        let area = Area::sized(0, 0, 58, 58);
        let mut scene = Scene::new();
        item(&mut scene, 7, area, Icon::Pen, Mode::Toggle(true));
        let filled = Look::fill(FILL_INVERSE, RADIUS_S);
        assert_eq!(scene.nodes()[0].look, filled);
        assert_eq!(scene.nodes()[1].area, Area::sized(13, 13, 32, 32));
        assert_eq!(scene.hit(Point::new(1, 1)), Some(7));
    }
}
