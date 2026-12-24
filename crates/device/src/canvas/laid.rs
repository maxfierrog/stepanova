//! # Laid Module
//!
//! What an interactive bubble shows, laid out: texts and shapes, each where
//! it is. Everything in a bubble is made of these, sized in ems of its text.
//! What holds stands out, by its outline, its words and its icons alike; what
//! does not is grey, and dashed if there is no such thing.

use stepanova_core::richtext::Block;

use crate::canvas::applet::Choice;
use crate::ui::flow::Flow;
use crate::ui::flow::Mark;
use crate::ui::flow::flow;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::STROKE_CHOSEN;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::Type;
use crate::ui::widget::measure;
use crate::ui::widget::wrap;

/* CONSTANTS */

/// How tall a line of words is, and the size of small ones.
pub(super) const LINE: f32 = 1.45;
pub(super) const FINE: f32 = 0.9;
/// How round corners are.
pub(super) const CORNER: f32 = 0.4;
/// The weights of words, and of those that stand out.
pub(super) const REGULAR: f32 = 400.0;
pub(super) const STRONG: f32 = 500.0;
/// How many pixels too wide a line may be, for how numbers are rounded.
const SLACK: f32 = 1.0;

/* TYPE ALIASES */

/// A part of the layout: its left and top, and its size.
pub(super) type Frame = (f32, f32, f32, f32);

/// Room to set something in: its left and top, and how wide it is.
pub(super) type Room = (f32, f32, f32);

/// How words are set: their type, their grey, and the side they keep to.
pub(super) type Hand = (Type, u8, Align);

/* ENUMERATIONS */

/// Whether something is so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lit {
    /// There is no such thing.
    Ghost,
    /// It would be, or was.
    Not,
    /// It is.
    Is,
}

/// Something a bubble shows.
#[derive(Debug)]
pub(super) enum Item {
    /// Text laid out, what it says, and where its top left corner is.
    Text(Flow, String, (f32, f32)),
    /// A shape or a line of words.
    Look(Look, Frame),
}

/* API STRUCTURES */

/// An interactive bubble laid out, or a part of one: what it shows, where a
/// tap chooses which state, and how tall it is.
#[derive(Debug, Default)]
pub(super) struct Laid {
    pub(super) spots: Vec<(Frame, Choice)>,
    pub(super) items: Vec<Item>,
    pub(super) height: f32,
}

/* IMPLEMENTATIONS */

impl Lit {
    /// That it is, or not.
    pub(super) fn is(is: bool) -> Lit {
        if is { Lit::Is } else { Lit::Not }
    }

    /// The grey of its lines.
    pub(super) fn line(self) -> u8 {
        match self {
            Lit::Ghost | Lit::Not => LINE_DEFAULT,
            Lit::Is => LINE_STRONG,
        }
    }

    /// The grey of its words and icons.
    pub(super) fn tone(self) -> u8 {
        match self {
            Lit::Ghost | Lit::Not => TEXT_SECONDARY,
            Lit::Is => TEXT_PRIMARY,
        }
    }

    /// The type of its words, `size` pixels.
    pub(super) fn kind(self, size: f32) -> Type {
        match self {
            Lit::Ghost | Lit::Not => Type::new(size, REGULAR),
            Lit::Is => Type::new(size, STRONG),
        }
    }

    /// Its words, `size` pixels, kept to `align`.
    pub(super) fn hand(self, size: f32, align: Align) -> Hand {
        (self.kind(size), self.tone(), align)
    }

    /// Its outline, with corners of `radius`.
    pub(super) fn edge(self, radius: f32) -> Look {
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
            Item::Text(flow, _, (x, _)) => return (*x, x + flow.reach()),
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
    pub(super) fn texts(
        &self,
    ) -> impl Iterator<Item = (&Flow, &str, (f32, f32))> {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Text(flow, plain, at) => Some((flow, &**plain, *at)),
                Item::Look(..) => None,
            })
    }

    /// How far from the left the first of it stands.
    pub(super) fn start(&self) -> f32 {
        self.items
            .iter()
            .map(|item| item.ends().0)
            .fold(f32::MAX, f32::min)
    }

    /// How far to the right anything in it goes.
    pub(super) fn reach(&self) -> f32 {
        self.items
            .iter()
            .map(|item| item.ends().1)
            .fold(0.0, f32::max)
    }

    /// Whether a drawn edge, and not words, lies along `y`.
    pub(super) fn boxed(&self, y: f32) -> bool {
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
    pub(super) fn put(&mut self, look: Look, frame: Frame) {
        self.items
            .push(Item::Look(look, frame));
    }

    /// Adds a line of `words`, in the middle of `frame`'s height.
    pub(super) fn line(
        &mut self,
        words: &str,
        (kind, tone, align): Hand,
        frame: Frame,
    ) {
        self.put(Look::label(words, kind, tone, align), frame);
    }

    /// Adds `words` on as many lines as they take, up to `most`: their foot.
    pub(super) fn say(
        &mut self,
        words: &str,
        (hand, most): (Hand, usize),
        (x, y, wide): Room,
    ) -> f32 {
        let tall = LINE * hand.0.size;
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
    pub(super) fn text(
        &mut self,
        blocks: &[Block],
        (lit, em): (Lit, f32),
        (x, y, wide): Room,
    ) -> f32 {
        let mut flow = flow(blocks, wide, em);
        if lit != Lit::Is {
            flow.marks
                .iter_mut()
                .for_each(|mark| match mark {
                    Mark::Text { tone, .. } => *tone = (*tone).max(lit.tone()),
                    Mark::Bar { .. } | Mark::Figure { .. } => {},
                });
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

    /// Adds all of `laid`, moved `right` and `down`.
    pub(super) fn add(&mut self, laid: Laid, (right, down): (f32, f32)) {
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
    }
}

/// Where boxes as wide as `wides` say stand beside one another in the room
/// there is, `tall` and `gap` apart, on as many lines as they take, and where
/// the last line ends. None is wider than the room.
pub(super) fn beside(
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
pub(super) fn span(text: &str, kind: Type) -> f32 {
    measure(text, kind) as f32
}

/// `frame`, `by` smaller on every side.
pub(super) fn inner((x, y, wide, tall): Frame, by: f32) -> Frame {
    (x + by, y + by, wide - 2.0 * by, tall - 2.0 * by)
}
