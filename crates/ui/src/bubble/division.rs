//! # Division Module
//!
//! How the pages of a space are divided and would be, side by side: each page
//! that changes as it is and as a tap has it, small and with its name or its
//! number below, one that is divided another way with the screen sideways both
//! ways, if both change. A page there is not yet, or no more, stands by itself.

use stepanova_core::shelves::Page;
use stepanova_core::shelves::Shelves;

use crate::bubble::laid::FINE;
use crate::bubble::laid::LINE;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::laid::span;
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
/// a page and what it is called; and how much wider than a page that may be.
const CLOSE: f32 = 0.8;
const APART: f32 = 2.4;
const UNDER: f32 = 0.3;
const PAST: f32 = 1.8;

/* STRUCTURES */

/// A page before and after, with the screen `aslant` or not, and what it is
/// called: before, and after.
struct Change<'a> {
    sides: [Option<&'a Shelves>; 2],
    called: [Option<String>; 2],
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
        let (sides, mut said): (Vec<(&Shelves, Lit)>, Vec<&str>) = self
            .sides
            .into_iter()
            .zip(lits)
            .zip(&self.called)
            .filter_map(|((side, lit), name)| {
                Some((side.zip(lit)?, name.as_deref()?))
            })
            .unzip();
        said.dedup();
        let count = sides.len().checked_sub(1)? as f32;
        let (wide, tall) = size(self.aslant);
        let whole = SMALL * wide * (count + 1.0) + CLOSE * count;
        let scale = (room / (whole * em)).min(1.0) * em;
        let (wide, tall) = (SMALL * wide * scale, SMALL * tall * scale);
        let kind = Type::new(FINE * em, REGULAR);
        let own = whole * scale;
        let most = match &said[..] {
            [name] => (span(name, kind) + 1.0).min(own + PAST * em),
            _ => own,
        };
        let mut object = Object::sized(own.max(most).min(room), tall);
        let left = (object.wide - own) / 2.0;
        let middles = sides
            .into_iter()
            .zip(0..)
            .map(|((shelves, lit), n)| {
                let x = left + n as f32 * (wide + CLOSE * scale);
                let frame = (x, 0.0, wide, tall);
                object.leaf(shelves, frame, (lit, SMALL * scale));
                x + wide / 2.0
            })
            .collect();
        let hand = (kind, TEXT_SECONDARY, Align::Center);
        let foot = tall + UNDER * em;
        let each = object.wide / said.len() as f32;
        said.iter()
            .zip(0..)
            .for_each(|(name, n)| {
                let at = (n as f32 * each, foot, each);
                object
                    .laid
                    .say(name, (hand, 1), at);
            });
        object.laid.height = foot + LINE * kind.size;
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
            let [was, is] = pair.map(|side| side.map(|(page, _)| *page));
            let renamed = was
                .zip(is)
                .is_some_and(|(was, is)| was.division == is.division);
            let lain = is.is_some_and(|page| page.own(false).is_none());
            [false, true]
                .map(|aslant| Change {
                    called: pair.map(|side| {
                        side.map(|(page, number)| page.title(*number))
                    }),
                    sides: pair.map(|side| side?.0.own(aslant)),
                    aslant,
                })
                .into_iter()
                .filter(move |change| match renamed {
                    false => change.sides[0] != change.sides[1],
                    true => change.aslant == lain,
                })
        })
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

    use stepanova_core::shelves::Division;
    use stepanova_core::shelves::Section;

    use crate::bubble::laid::Item;
    use crate::scene::Look;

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
            Page::upright(one.clone()),
            Page::upright(two.clone()),
        ];
        let is = [
            Page::upright(one.clone()),
            Division::Each(three.clone(), four).into(),
            Page::upright(three),
        ];
        let told = |was: &[Page], is: &[Page]| -> Vec<_> {
            changes(was, is)
                .iter()
                .map(|change| {
                    let there = change
                        .sides
                        .map(|side| side.is_some());
                    let name = change.called[1].clone();
                    (name.unwrap(), there, change.aslant)
                })
                .collect()
        };
        assert_eq!(
            told(&was, &is),
            [
                ("Page 2".to_owned(), [true, true], false),
                ("Page 2".to_owned(), [false, true], true),
                ("Page 3".to_owned(), [false, true], false)
            ]
        );
        let named = is
            .clone()
            .map(|page| match page.own(true) {
                Some(_) => page.called("To read"),
                None => page,
            });
        assert_eq!(
            told(&is, &named),
            [("To read".to_owned(), [true, true], false)],
            "one only called something else, once"
        );
        let ways = [
            (&is[..], Some(Lit::Not)),
            (&named[..], Some(Lit::Ghost)),
        ];
        let (drawn, _) = Object::divided(ways, (1000.0, 20.0));
        let words: Vec<String> = drawn
            .laid
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Look(Look::Label { text, .. }, _) => {
                    Some(text.to_string())
                },
                _ => None,
            })
            .collect();
        assert!(words.ends_with(&["Page 2".into(), "To read".into()]));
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
