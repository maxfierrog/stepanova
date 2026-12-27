//! # Division Module
//!
//! How the pages of a space are divided and would be, side by side: each page
//! that changes as it is and as a tap has it, small and with its number below,
//! one that is divided another way with the screen sideways both ways, if both
//! change. A page there is not yet, or no more, stands by itself.

use stepanova_core::shelves::Page;
use stepanova_core::shelves::Shelves;

use crate::bubble::laid::FINE;
use crate::bubble::laid::LINE;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::object::Object;
use crate::bubble::object::size;
use crate::scene::Align;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;

/* CONSTANTS */

/// All sizes are in ems.
///
/// How large pages are drawn, next to those of the library itself.
const SMALL: f32 = 0.72;
/// The gap between what a page is and would be, between two pages, and between
/// a page and its number.
const CLOSE: f32 = 0.8;
const APART: f32 = 2.4;
const UNDER: f32 = 0.3;

/* STRUCTURES */

/// Page `number` before and after, with the screen `aslant` or not.
struct Change<'a> {
    sides: [Option<&'a Shelves>; 2],
    number: usize,
    aslant: bool,
}

/* IMPLEMENTATIONS */

impl Object {
    /// The pages that are not the same in the first and the second of `ways`,
    /// each way standing out as is said beside it, or left out if nothing is,
    /// in lines of as many as a room `room` wide has, `em` pixels to the em;
    /// and where the middle of each drawn in the first line is.
    pub fn divided(
        ways: [(&[Page], Option<Lit>); 2],
        (room, em): (f32, f32),
    ) -> (Object, Vec<f32>) {
        let [was, is] = ways.map(|(pages, _)| pages);
        let lits = ways.map(|(_, lit)| lit);
        let line = LINE * FINE * em;
        changes(was, is)
            .iter()
            .filter_map(|change| change.drawn(lits, (room, em)))
            .fold(
                ((Object::default(), Vec::new()), (0.0, 0.0)),
                |((mut all, mut middles), (x, top)), (own, own_middles)| {
                    let (x, top) = match x + own.wide <= room + 1.0 {
                        true => (x, top),
                        false => (0.0, all.laid.height + line / 2.0),
                    };
                    all.wide = all.wide.max(x + own.wide);
                    all.laid.height = all
                        .laid
                        .height
                        .max(top + own.laid.height);
                    let next = x + own.wide + APART * em;
                    all.laid.add(own.laid, (x, top));
                    if top == 0.0 {
                        middles.extend(own_middles.iter().map(|at| x + at));
                    }
                    ((all, middles), (next, top))
                },
            )
            .0
    }
}

impl Change<'_> {
    /// It, and where the middle of each side drawn is, or nothing if none is
    /// to be seen.
    fn drawn(
        &self,
        lits: [Option<Lit>; 2],
        (room, em): (f32, f32),
    ) -> Option<(Object, Vec<f32>)> {
        let sides: Vec<(&Shelves, Lit)> = self
            .sides
            .into_iter()
            .zip(lits)
            .filter_map(|(side, lit)| side.zip(lit))
            .collect();
        let count = sides.len().checked_sub(1)? as f32;
        let (wide, tall) = size(self.aslant);
        let whole = SMALL * wide * (count + 1.0) + CLOSE * count;
        let scale = (room / (whole * em)).min(1.0) * em;
        let (wide, tall) = (SMALL * wide * scale, SMALL * tall * scale);
        let mut object = Object::sized(whole * scale, tall);
        let middles = sides
            .into_iter()
            .zip(0..)
            .map(|((shelves, lit), n)| {
                let x = n as f32 * (wide + CLOSE * scale);
                let frame = (x, 0.0, wide, tall);
                object.leaf(shelves, frame, (lit, SMALL * scale));
                x + wide / 2.0
            })
            .collect();
        let kind = Type::new(FINE * em, REGULAR);
        let hand = (kind, TEXT_SECONDARY, Align::Center);
        let foot = tall + UNDER * em;
        let frame = (0.0, foot, object.wide, LINE * kind.size);
        let says = format!("Page {}", self.number);
        object
            .laid
            .line(&says, hand, frame);
        object.laid.height = foot + frame.3;
        Some((object, middles))
    }
}

/// What is not the same in the pages `was` and `is`: of pages only in another
/// order, all of them as they are after.
fn changes<'a>(was: &'a [Page], is: &'a [Page]) -> Vec<Change<'a>> {
    let (old, new) = (only(was, is), only(is, was));
    let new = match (old.len(), new.len()) {
        (0, 0) => is.iter().zip(1..).collect(),
        _ => new,
    };
    (0..old.len().max(new.len()))
        .flat_map(|n| {
            let pair = [old.get(n), new.get(n)];
            let number = pair[1].or(pair[0]);
            let number = number.map_or(0, |(_, number)| *number);
            [false, true].map(|aslant| Change {
                sides: pair.map(|side| side?.0.own(aslant)),
                number,
                aslant,
            })
        })
        .filter(|change| change.sides[0] != change.sides[1])
        .collect()
}

/// Those of `pages` that are not among `others`, each with its number.
fn only<'a>(pages: &'a [Page], others: &[Page]) -> Vec<(&'a Page, usize)> {
    let mut left: Vec<&Page> = others.iter().collect();
    pages
        .iter()
        .zip(1..)
        .filter(|(page, _)| {
            let known = left
                .iter()
                .position(|other| other == page);
            known
                .map(|at| left.remove(at))
                .is_none()
        })
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::shelves::Section;

    fn named(title: &str) -> Shelves {
        Shelves::Section(Section {
            title: title.into(),
            ..Section::default()
        })
    }

    #[test]
    fn only_the_pages_that_change_are_seen_as_they_were_and_would_be() {
        let [one, two, three, four] =
            ["One", "Two", "Three", "Four"].map(named);
        let was = [
            Page::Upright(one.clone()),
            Page::Upright(two.clone()),
        ];
        let is = [
            Page::Upright(one.clone()),
            Page::Each(three.clone(), four),
            Page::Upright(three),
        ];
        let told: Vec<(usize, [bool; 2], bool)> = changes(&was, &is)
            .iter()
            .map(|change| {
                let there = change
                    .sides
                    .map(|side| side.is_some());
                (change.number, there, change.aslant)
            })
            .collect();
        assert_eq!(
            told,
            [
                (2, [true, true], false),
                (2, [false, true], true),
                (3, [false, true], false)
            ]
        );
        let turned = [was[1].clone(), was[0].clone()];
        assert_eq!(
            changes(&was, &turned).len(),
            2,
            "in another order"
        );
        [14.0, 54.0]
            .into_iter()
            .for_each(|room| {
                let ways = [
                    (&was[..], Some(Lit::Is)),
                    (&is[..], Some(Lit::Ghost)),
                ];
                let (drawn, _) = Object::divided(ways, (room * 20.0, 20.0));
                assert!(drawn.laid.reach() <= room * 20.0 + 1.0);
                assert_eq!(drawn.wide, drawn.laid.reach().max(drawn.wide));
            });
    }
}
