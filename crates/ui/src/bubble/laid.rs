//! # Laid Module
//!
//! What an interactive bubble shows, laid out: texts and shapes, each where
//! it is. Everything in a bubble is made of these, sized in ems of its text.
//! What holds stands out, by its outline, its words and its icons alike; what
//! does not is grey, and dashed if there is no such thing. Only what can be
//! tapped has the round outline of a button.

use stepanova_core::richtext::Block;

use std::hash::Hash;

use crate::bubble::applet::Choice;
use crate::bubble::fold::Peek;
use crate::flow::Flow;
use crate::flow::flow;
use crate::geom::Area;
use crate::scene::Align;
use crate::scene::Look;
use crate::scene::Scene;
use crate::token::LINE_DEFAULT;
use crate::token::LINE_STRONG;
use crate::token::STROKE_CHOSEN;
use crate::token::STROKE_DEFAULT;
use crate::token::TEXT_PRIMARY;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;
use crate::widget::measure;
use crate::widget::wrap;

/* CONSTANTS */

/// How tall a line of words is, next to them.
pub const LINE: f32 = 1.45;
/// The size of small words.
pub const FINE: f32 = 0.9;
/// How round corners are.
pub const CORNER: f32 = 0.4;
/// The weight of most words.
pub const REGULAR: f32 = 400.0;
/// The weight of words that stand out.
pub const STRONG: f32 = 500.0;
/// How many pixels too wide a line may be, for how numbers are rounded.
const SLACK: f32 = 1.0;

/* TYPE ALIASES */

/// A part of the layout: its left and top, and its size.
pub type Frame = (f32, f32, f32, f32);

/// Room to set something in: its left and top, and how wide it is.
pub type Room = (f32, f32, f32);

/// A part of a bubble as it stands: the room its ink takes, and what it is.
pub type Piece = (Frame, String);

/// How words are set: their type, their grey, and the side they keep to.
pub type Hand = (Type, u8, Align);

/* ENUMERATIONS */

/// Whether something is so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lit {
    /// There is no such thing.
    Ghost,
    /// It would be, or was.
    Not,
    /// It is.
    Is,
}

/// Something a bubble shows.
#[derive(Debug)]
pub enum Item {
    /// Text laid out, what it says, and where its top left corner is.
    Text(Flow, String, (f32, f32)),
    /// A shape or a line of words.
    Look(Look, Frame),
}

/* API STRUCTURES */

/// An interactive bubble laid out, or a part of one: what it shows, where a
/// tap chooses which state or only looks at something else, and how tall it is.
#[derive(Debug, Default)]
pub struct Laid {
    /// Where a tap chooses which state.
    pub spots: Vec<(Frame, Choice)>,
    /// Where a tap shows what of which space.
    pub peeks: Vec<(Frame, Peek)>,
    /// Its parts, from the first on, for whoever measures them.
    pub pieces: Vec<Piece>,
    /// What it shows.
    pub items: Vec<Item>,
    /// How tall it is.
    pub height: f32,
}

/* IMPLEMENTATIONS */

impl Lit {
    /// That it is, or not.
    pub fn is(is: bool) -> Lit {
        if is { Lit::Is } else { Lit::Not }
    }

    /// The grey of its lines.
    pub fn line(self) -> u8 {
        match self {
            Lit::Ghost | Lit::Not => LINE_DEFAULT,
            Lit::Is => LINE_STRONG,
        }
    }

    /// The grey of its words and icons.
    pub fn tone(self) -> u8 {
        match self {
            Lit::Ghost | Lit::Not => TEXT_SECONDARY,
            Lit::Is => TEXT_PRIMARY,
        }
    }

    /// The type of its words, `size` pixels.
    pub fn kind(self, size: f32) -> Type {
        match self {
            Lit::Ghost | Lit::Not => Type::new(size, REGULAR),
            Lit::Is => Type::new(size, STRONG),
        }
    }

    /// Its words, `size` pixels, kept to `align`.
    pub fn hand(self, size: f32, align: Align) -> Hand {
        (self.kind(size), self.tone(), align)
    }

    /// The fine line around what belongs together: with square corners and
    /// never heavy, so that it is not taken for something to tap.
    pub fn frame(self) -> Look {
        match self {
            Lit::Ghost => self.edge(0.0),
            Lit::Not | Lit::Is => Look::ring(self.line(), STROKE_DEFAULT, 0.0),
        }
    }

    /// Its outline, with corners of `radius`.
    pub fn edge(self, radius: f32) -> Look {
        match self {
            Lit::Ghost => Look::Dashes {
                width: STROKE_DEFAULT,
                color: LINE_DEFAULT,
                radius,
            },
            Lit::Not => Look::ring(LINE_DEFAULT, STROKE_DEFAULT, radius),
            Lit::Is => Look::ring(LINE_STRONG, STROKE_CHOSEN, radius),
        }
    }
}

impl Item {
    /// Where it begins and ends, from left to right: of a line of words,
    /// where these do, and not its room.
    fn ends(&self) -> (f32, f32) {
        let (look, (x, _, wide, _)) = match self {
            Item::Text(flow, _, (x, _)) => {
                return (x + flow.start(), x + flow.reach());
            },
            Item::Look(look, frame) => (look, *frame),
        };
        let Look::Label {
            align, text, kind, ..
        } = look
        else {
            return (x, x + wide);
        };
        let rest = (wide - span(text, *kind)).max(0.0);
        match align {
            Align::Center => (x + rest / 2.0, x + wide - rest / 2.0),
            Align::Start => (x, x + wide - rest),
            Align::End => (x + rest, x + wide),
        }
    }
}

impl Laid {
    /// Its texts: each laid out, what it says, and where it begins.
    pub fn texts(&self) -> impl Iterator<Item = (&Flow, &str, (f32, f32))> {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Text(flow, plain, at) => Some((flow, &**plain, *at)),
                Item::Look(..) => None,
            })
    }

    /// How far from the left the first of it stands.
    pub fn start(&self) -> f32 {
        self.items
            .iter()
            .map(|item| item.ends().0)
            .fold(f32::MAX, f32::min)
    }

    /// How far to the right anything in it goes.
    pub fn reach(&self) -> f32 {
        self.items
            .iter()
            .map(|item| item.ends().1)
            .fold(0.0, f32::max)
    }

    /// Whether a drawn edge, and not words, lies along `y`.
    pub fn boxed(&self, y: f32) -> bool {
        self.items
            .iter()
            .any(|item| match item {
                Item::Look(
                    Look::Ring { .. } | Look::Dashes { .. } | Look::Fill { .. },
                    frame,
                ) => {
                    (frame.1 - y).abs() < 1.0
                        || (frame.1 + frame.3 - y).abs() < 1.0
                },
                Item::Look(..) | Item::Text(..) => false,
            })
    }

    /// Adds `look` in `frame`.
    pub fn put(&mut self, look: Look, frame: Frame) {
        self.items
            .push(Item::Look(look, frame));
    }

    /// Adds a line of `words`, in the middle of `frame`'s height.
    pub fn line(
        &mut self,
        words: &str,
        (kind, tone, align): Hand,
        frame: Frame,
    ) {
        self.put(Look::label(words, kind, tone, align), frame);
    }

    /// Adds `words` on as many lines as they take, up to `most`: their foot.
    pub fn say(
        &mut self,
        words: &str,
        (hand, most): (Hand, usize),
        room: Room,
    ) -> f32 {
        self.write(words, (hand, most, LINE), room)
    }

    /// The same, each line `line` times as tall as the words are large.
    pub fn write(
        &mut self,
        words: &str,
        (hand, most, line): (Hand, usize, f32),
        (x, y, wide): Room,
    ) -> f32 {
        let tall = line * hand.0.size;
        let lines = wrap(words, hand.0, wide as i32, most);
        (0..)
            .zip(&lines)
            .for_each(|(n, line)| {
                self.line(line, hand, (x, y + n as f32 * tall, wide, tall));
            });
        y + lines.len() as f32 * tall
    }

    /// Adds `blocks` as the text of an answer, `em` pixels to the em: its
    /// foot.
    pub fn text(
        &mut self,
        blocks: &[Block],
        (lit, em): (Lit, f32),
        (x, y, wide): Room,
    ) -> f32 {
        let mut flow = flow(blocks, wide, em);
        if lit != Lit::Is {
            flow.pale(lit.tone());
        }
        let foot = y + flow.height;
        let plain = blocks
            .iter()
            .map(Block::plain)
            .collect();
        self.items
            .push(Item::Text(flow, plain, (x, y)));
        foot
    }

    /// Adds its shapes and its lines of words to `scene` as widget `id`, from
    /// (`x`, `y`) on.
    pub fn show<I>(&self, scene: &mut Scene<I>, id: I, (x, y): (i32, i32))
    where
        I: Copy + Eq + Hash,
    {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Look(look, frame) => Some((look, frame)),
                Item::Text(..) => None,
            })
            .for_each(|(look, frame)| {
                let area = Area::sized(
                    x + frame.0.round() as i32,
                    y + frame.1.round() as i32,
                    frame.2.round() as i32,
                    frame.3.round() as i32,
                );
                scene.push(id, area, look.clone());
            });
    }

    /// Has all of it no darker than `grey`.
    pub fn pale(&mut self, grey: u8) {
        self.items
            .iter_mut()
            .for_each(|item| match item {
                Item::Text(flow, ..) => flow.pale(grey),
                Item::Look(look, _) => look.pale(grey),
            });
    }

    /// Adds all of `laid`, moved `right` and `down`.
    pub fn add(&mut self, laid: Laid, (right, down): (f32, f32)) {
        let moved =
            |(x, y, wide, tall): Frame| (x + right, y + down, wide, tall);
        let items = laid
            .items
            .into_iter()
            .map(|item| match item {
                Item::Text(flow, plain, (x, y)) => {
                    Item::Text(flow, plain, (x + right, y + down))
                },
                Item::Look(look, frame) => Item::Look(look, moved(frame)),
            });
        self.items.extend(items);
        let spots = laid
            .spots
            .into_iter()
            .map(|(frame, choice)| (moved(frame), choice));
        self.spots.extend(spots);
        let peeks = laid
            .peeks
            .into_iter()
            .map(|(frame, peek)| (moved(frame), peek));
        self.peeks.extend(peeks);
        let pieces = laid
            .pieces
            .into_iter()
            .map(|(frame, name)| (moved(frame), name));
        self.pieces.extend(pieces);
    }

    /// Adds `laid`, all of which is the part called `name`, in the same way.
    pub fn piece(&mut self, laid: Laid, name: String, at: (f32, f32)) {
        let from = laid.start();
        let wide = (laid.reach() - from).max(0.0);
        let frame = (at.0 + from, at.1, wide, laid.height);
        if !laid.items.is_empty() {
            self.pieces.push((frame, name));
        }
        self.add(laid, at);
    }
}

/// Where boxes as wide as `wides` say stand beside one another in the room
/// there is, `tall` and `gap` apart, on as many lines as they take, and where
/// the last line ends. None is wider than the room.
pub fn beside(
    wides: impl Iterator<Item = f32>,
    (tall, gap): (f32, f32),
    (x, y, wide): Room,
) -> (Vec<Frame>, f32) {
    let next = |at: &mut (f32, f32), own: f32| {
        let own = own.min(wide);
        if at.0 > x && at.0 + own > x + wide + SLACK {
            *at = (x, at.1 + tall + gap);
        }
        let frame = (at.0, at.1, own, tall);
        at.0 += own + gap;
        Some(frame)
    };
    let frames: Vec<Frame> = wides.scan((x, y), next).collect();
    let top = frames
        .last()
        .map_or(y, |frame| frame.1);
    (frames, top + tall)
}

/// How wide `text` is in `kind`.
pub fn span(text: &str, kind: Type) -> f32 {
    measure(text, kind) as f32
}

/// `frame`, `by` smaller on every side.
pub fn inner((x, y, wide, tall): Frame, by: f32) -> Frame {
    (x + by, y + by, wide - 2.0 * by, tall - 2.0 * by)
}
