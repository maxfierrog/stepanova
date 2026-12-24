//! # Small Module
//!
//! What a control of an interactive bubble changes, drawn small, where a look
//! tells more than words: pages of the library as they are divided, and
//! panels by the icons on them. Drawn are those from which to which it
//! changes them, those that are there now darker; or, of one of many ways to
//! choose from, only that. Sizes are in ems of the bubble's text.

use stepanova_core::applet::Told;
use stepanova_core::panels::RULE;
use stepanova_core::profile::Docked;
use stepanova_core::shelves::Page;
use stepanova_core::shelves::SCREEN;
use stepanova_core::shelves::Section;
use stepanova_core::shelves::Shelves;

use crate::canvas::applet::BETWEEN;
use crate::canvas::applet::CORNER;
use crate::canvas::applet::FINE;
use crate::canvas::applet::Frame;
use crate::canvas::applet::LINE;
use crate::canvas::applet::REGULAR;
use crate::canvas::applet::TO;
use crate::canvas::applet::beside;
use crate::canvas::applet::inner;
use crate::canvas::applet::weight;
use crate::canvas::panels::Item;
use crate::ui::scene::Align;
use crate::ui::scene::Look;
use crate::ui::token::LINE_DEFAULT;
use crate::ui::token::LINE_STRONG;
use crate::ui::token::LINE_SUBTLE;
use crate::ui::token::STROKE_DEFAULT;
use crate::ui::token::TEXT_PRIMARY;
use crate::ui::token::TEXT_SECONDARY;
use crate::ui::token::Type;

/* CONSTANTS */

/// How wide a page is, and the gap to the next.
const LEAF: f32 = 8.4;
const APART: f32 = 0.9;
/// The gap between the outline of a page, or a part of one, and what it
/// shows, and the size of its words.
const EDGE: f32 = 0.45;
const TINY: f32 = 0.62;
/// About how wide a document is as a thumbnail, the gaps around one, and how
/// far down the next row is.
const THUMB: f32 = 1.2;
const NEXT: f32 = 0.42;
const DOWN: f32 = 0.62;
/// How small pages may become to fit.
const LEAST: f32 = 0.6;
/// How tall a panel is, how much of it each item takes, and a separator, and
/// how large an icon is.
const STRIP: f32 = 2.1;
const CELL: f32 = 1.9;
const THIN: f32 = 0.7;
const ICON: f32 = 1.25;
/// How wide what stands between what is and what is to be is.
const ARROW: f32 = 1.0;

/* TYPE ALIASES */

/// A page to draw: how it is divided, whether it is so with the screen
/// sideways, and whether it is there now.
type Leaf<'a> = (&'a Shelves, bool, bool);

/// A panel to draw, and whether it is there now; or what stands between the
/// panels there were and those to be.
type Strip<'a> = Option<(&'a Docked, bool)>;

/* STRUCTURES */

/// A drawing, from its left top corner.
#[derive(Debug, Default)]
pub(super) struct Small {
    pub(super) looks: Vec<(Look, Frame)>,
    pub(super) height: f32,
}

/* IMPLEMENTATIONS */

impl Small {
    /// Draws `leaf` in `frame`, `em` pixels to the em.
    fn leaf(&mut self, (shelves, _, now): Leaf<'_>, frame: Frame, em: f32) {
        let ring = Look::ring(line(now), STROKE_DEFAULT, CORNER * em);
        self.looks.push((ring, frame));
        self.shelves(shelves, frame, (now, em));
    }

    /// Draws a part of a page, which is there `now` or not.
    fn shelves(
        &mut self,
        shelves: &Shelves,
        frame: Frame,
        (now, em): (bool, f32),
    ) {
        let (x, y, wide, tall) = frame;
        let split = match shelves {
            Shelves::Section(section) => {
                return self.section(
                    section,
                    inner(frame, EDGE * em),
                    (now, em),
                );
            },
            Shelves::Split(split) => split,
        };
        let share = f32::from(split.share) / 1_000.0;
        let (first, rule, second) = match split.below {
            true => {
                let own = tall * share;
                (
                    (x, y, wide, own),
                    (x, y + own, wide, STROKE_DEFAULT),
                    (x, y + own, wide, tall - own),
                )
            },
            false => {
                let own = wide * share;
                (
                    (x, y, own, tall),
                    (x + own, y, STROKE_DEFAULT, tall),
                    (x + own, y, wide - own, tall),
                )
            },
        };
        self.looks
            .push((Look::fill(line(now), 0.0), rule));
        self.shelves(&split.first, first, (now, em));
        self.shelves(&split.second, second, (now, em));
    }

    /// Draws a section: its title, and below that as many documents as it has
    /// room for, as rows or as thumbnails.
    fn section(
        &mut self,
        section: &Section,
        (x, y, wide, tall): Frame,
        (now, em): (bool, f32),
    ) {
        let head = LINE * TINY * em;
        let kind = Type::new(TINY * em, weight(now));
        let title = Look::label(&section.title, kind, tone(now), Align::Start);
        self.looks
            .push((title, (x, y, wide, head)));
        let gap = NEXT * em;
        let top = y + head + gap;
        let fit = |room: f32, own: f32| ((room + gap) / (own + gap)).max(0.0);
        let across = match section.rows {
            true => 1.0,
            false => fit(wide, THUMB * em)
                .round()
                .max(1.0),
        };
        let own = (wide + gap) / across - gap;
        let down = match section.rows {
            true => DOWN * em - gap,
            false => own * SCREEN.1 as f32 / SCREEN.0 as f32,
        };
        let rows = fit(y + tall - top, down) as usize;
        let (step, across) = (own + gap, across as usize);
        let places = (0..rows)
            .map(|row| top + row as f32 * (down + gap))
            .flat_map(|y| (0..across).map(move |n| (x + n as f32 * step, y)));
        let looks = places.map(|(left, top)| match section.rows {
            true => (
                Look::fill(LINE_SUBTLE, 0.0),
                (left, top, own, STROKE_DEFAULT),
            ),
            false => (
                Look::ring(LINE_SUBTLE, 1.0, 0.0),
                (left, top, own, down),
            ),
        });
        self.looks.extend(looks);
    }

    /// Draws `panel`, there `now` or not, in `frame`, lying down: its items
    /// by their icons, and the page item, which has none, as a number.
    fn strip(&mut self, (panel, now): (&Docked, bool), frame: Frame, em: f32) {
        let ring = Look::ring(line(now), STROKE_DEFAULT, CORNER * em);
        self.looks.push((ring, frame));
        let (x, y, _, tall) = frame;
        let left = x + (CELL - ICON) / 4.0 * em;
        let looks = panel
            .items
            .iter()
            .scan(left, |left, code| {
                let own = cell(*code) * em;
                let at = (*left, y, own, tall);
                *left += own;
                Some((*code, at))
            })
            .filter_map(|(code, at)| {
                let (x, y, own, tall) = at;
                let size = ICON * em;
                let square = |side: f32| {
                    let (over, above) =
                        ((own - side) / 2.0, (tall - side) / 2.0);
                    (x + over, y + above, side, side)
                };
                let kind = Type::new(FINE * em, weight(now));
                let color = tone(now);
                let rule = Look::fill(LINE_SUBTLE, 0.0);
                let long = (x + own / 2.0, y, STROKE_DEFAULT, tall);
                Some(match Item::of(code)?.icon() {
                    Some(icon) => (Look::Icon { icon, color }, square(size)),
                    None if code == RULE => (rule, inner_tall(long, 0.45 * em)),
                    None => (Look::label("1", kind, color, Align::Center), at),
                })
            })
            .collect::<Vec<(Look, Frame)>>();
        self.looks.extend(looks);
    }

    /// Draws what stands between what was and what is to be: that nothing
    /// is, if `lost` says so.
    fn arrow(&mut self, lost: Option<&str>, frame: Frame, em: f32) {
        let to = format!("{TO} {}", lost.unwrap_or_default());
        let kind = Type::new(FINE * em, REGULAR);
        let to = Look::label(to.trim_end(), kind, TEXT_SECONDARY, Align::Start);
        self.looks.push((to, frame));
    }
}

/// What `told` is of, drawn small in a room `wide` pixels wide, `em` to the
/// em: nothing if that is not something to look at, was changed since, or
/// needs more room.
pub(super) fn small(told: &Told, (wide, em): (f32, f32)) -> Option<Small> {
    let now = told.now?;
    match (&told.pages[..], &told.panels[..]) {
        ([], []) => None,
        ([], panels) => strips(panels, (now, told.lost), (wide, em)),
        (pages, _) => leaves(pages, (now, told.lost), (wide, em)),
    }
}

/// The states to draw, each with whether it is so `now`: both of two, or of
/// more that one.
fn drawn<T>(states: &[Vec<T>], now: usize) -> (&[T], &[T]) {
    match states {
        [was, is] => (was, is),
        states => (
            &[],
            states
                .get(now)
                .map_or(&[], Vec::as_slice),
        ),
    }
}

/// The pages of the library that each of `states` shows, small.
fn leaves(
    states: &[Vec<Page>],
    (now, lost): (usize, &str),
    (wide, em): (f32, f32),
) -> Option<Small> {
    let (was, is) = drawn(states, now);
    let last = states.len() != 2 || now == 1;
    let (was, is) = (each(was, !last), each(is, last));
    let ends = !was.is_empty();
    let all = was.len() + is.len();
    let gaps = all.saturating_sub(1) as f32 * APART;
    let arrow = if ends { ARROW + APART } else { 0.0 };
    let whole: f32 = was
        .iter()
        .chain(&is)
        .map(|leaf| size(leaf.1).0)
        .sum();
    let scale = (wide / em - gaps - arrow) / whole;
    if all == 0 || scale < LEAST {
        return None;
    }
    let own = em * scale.min(1.0);
    let tall = was
        .iter()
        .chain(&is)
        .map(|leaf| size(leaf.1).1 * own)
        .fold(0.0, f32::max);
    let mut small = Small {
        height: tall,
        ..Small::default()
    };
    let draw = |small: &mut Small, x: f32, leaf: &Leaf<'_>| {
        let (across, down) = size(leaf.1);
        small.leaf(*leaf, (x, 0.0, across * own, down * own), own);
        x + across * own + APART * em
    };
    let next = was
        .iter()
        .fold(0.0, |x, leaf| draw(&mut small, x, leaf));
    let from = if ends { next + (ARROW + APART) * em } else { next };
    if ends {
        let gone = is.is_empty().then_some(lost);
        small.arrow(
            gone,
            (next, 0.0, (wide - next).max(0.0), tall),
            em,
        );
    }
    is.iter()
        .fold(from, |x, leaf| draw(&mut small, x, leaf));
    Some(small)
}

/// The panels that each of `states` has, by their icons, on as many lines as
/// they take.
fn strips(
    states: &[Vec<Docked>],
    (now, lost): (usize, &str),
    (wide, em): (f32, f32),
) -> Option<Small> {
    let (was, is) = drawn(states, now);
    let last = states.len() != 2 || now == 1;
    let ends = (!was.is_empty()).then_some(None);
    let all: Vec<Strip<'_>> = was
        .iter()
        .map(|panel| Some((panel, !last)))
        .chain(ends)
        .chain(
            is.iter()
                .map(|panel| Some((panel, last))),
        )
        .collect();
    let gone = is.is_empty().then_some(lost);
    let wides = all
        .iter()
        .map(|strip| match strip {
            Some((panel, _)) => long(panel) * em,
            None if gone.is_some() => STRIP * 4.0 * em,
            None => ARROW * em,
        });
    let room = (0.0, 0.0, wide);
    let (frames, height) = beside(wides, (STRIP * em, BETWEEN * em), room);
    let mut small = Small {
        height,
        ..Small::default()
    };
    all.iter()
        .zip(frames)
        .for_each(|(strip, frame)| match strip {
            Some(strip) => small.strip(*strip, frame, em),
            None => small.arrow(gone, frame, em),
        });
    (!all.is_empty()).then_some(small)
}

/// `pages` to draw, there `now` or not: one divided another way with the
/// screen sideways both ways.
fn each(pages: &[Page], now: bool) -> Vec<Leaf<'_>> {
    pages
        .iter()
        .flat_map(|page| {
            [false, true]
                .into_iter()
                .filter_map(move |aslant| {
                    Some((page.own(aslant)?, aslant, now))
                })
        })
        .collect()
}

/// How wide and how tall a page is, with the screen sideways or not.
fn size(aslant: bool) -> (f32, f32) {
    let tall = LEAF * SCREEN.1 as f32 / SCREEN.0 as f32;
    match aslant {
        false => (LEAF, tall),
        true => (tall, LEAF),
    }
}

/// How long `panel` is.
fn long(panel: &Docked) -> f32 {
    let items: f32 = panel
        .items
        .iter()
        .map(|code| cell(*code))
        .sum();
    items + (CELL - ICON) / 2.0
}

/// How much of a panel item `code` takes.
fn cell(code: u16) -> f32 {
    match Item::of(code) {
        Some(_) if code == RULE => THIN,
        Some(_) => CELL,
        None => 0.0,
    }
}

/// The colours of lines, and of words and icons, of what is there `now`, or
/// not.
fn line(now: bool) -> u8 {
    if now { LINE_STRONG } else { LINE_DEFAULT }
}

fn tone(now: bool) -> u8 {
    if now { TEXT_PRIMARY } else { TEXT_SECONDARY }
}

/// `frame`, `by` shorter at both ends.
fn inner_tall((x, y, wide, tall): Frame, by: f32) -> Frame {
    (x, y + by, wide, tall - 2.0 * by)
}
