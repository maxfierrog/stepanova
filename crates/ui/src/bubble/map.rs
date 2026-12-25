//! # Map Module
//!
//! The spaces of a library as an interactive bubble shows them: each a small
//! card with its name, how many documents are in it, and the titles of a few
//! of those that go there, below the one it is in and joined to it by a line.
//! The pages of a space divided otherwise are drawn below its name, so that
//! all a tap changes is on the one map. Of two ways things can be it is one
//! map, too: what there is stands out, and what there is not is dashed, before
//! the tap and after it. Of a large library only what changes shows, with what
//! that is in.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::slice;

use stepanova_core::applet::Told;
use stepanova_core::hash::DocID;
use stepanova_core::shelves::Page;
use stepanova_core::spaces::HOME;
use stepanova_core::spaces::Spaces;

use crate::bubble::exhibit::others;
use crate::bubble::laid::FINE;
use crate::bubble::laid::Frame;
use crate::bubble::laid::LINE;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::laid::span;
use crate::bubble::object::Kit;
use crate::bubble::object::Object;
use crate::scene::Align;
use crate::scene::Look;
use crate::token::LINE_DEFAULT;
use crate::token::STROKE_DEFAULT;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;

/* CONSTANTS */

/// All sizes are in ems.
///
/// The card of a space, across and down, and the gap to its name.
const CARD: (f32, f32) = (1.2, 1.55);
const BESIDE: f32 = 0.6;
/// The gap between a card and the documents in it, and how many it shows.
const EDGE: f32 = 0.2;
const HELD: usize = 4;
/// How far a space is to the right of the one it is in, and how far from what
/// is above it.
const STEP: f32 = 2.2;
const APART: f32 = 0.7;
/// The gap from a name to how many documents there are, and to the pages.
const COUNT: f32 = 0.5;
const UNDER: f32 = 0.4;
/// How large pages are drawn, next to those of the library itself.
const SMALL: f32 = 0.72;
/// How many spaces show at most, but for those a tap changes.
const MOST: usize = 10;
/// Up to how many documents in all have their titles shown, and else how many
/// in each space, of few spaces and of more.
const FEW: usize = 4;
const TITLES: (usize, usize) = (2, 1);
const SPACES: usize = 6;

/* TYPE ALIASES */

/// A title, and whether what it names is there.
type Titled<'a> = (&'a str, Lit);

/* STRUCTURES */

/// What there is to draw: `ways` are all the ways things can be, `now` the one
/// they are in, `drawn` those on the map, and `moving` the documents known, by
/// title, that are not in the same space in all of them. All of it stands out
/// as `lit` does, if that says how.
struct Map<'a> {
    titles: &'a BTreeMap<DocID, String>,
    moving: Vec<(&'a str, DocID)>,
    divided: BTreeSet<u16>,
    seated: BTreeSet<u16>,
    ways: Vec<&'a Spaces>,
    drawn: &'a [usize],
    now: Option<usize>,
    lit: Option<Lit>,
}

/// A space on the map, `depth` spaces from home, as it is in the ways `of`.
struct Row<'a> {
    titles: Vec<Titled<'a>>,
    pages: Option<(Vec<Page>, Lit)>,
    count: usize,
    depth: usize,
    name: &'a str,
    id: u16,
    lit: Lit,
}

/* IMPLEMENTATIONS */

/// State `n` of the spaces `told` is of in a room `room` wide, standing out as
/// `lit` does, or nothing if it is of something else.
pub fn state(
    told: &Told,
    n: usize,
    (lit, room, kit): (Lit, f32, Kit),
) -> Option<Object> {
    let map = Map {
        lit: Some(lit),
        ..Map::new(told, slice::from_ref(&n), kit)?
    };
    Some(map.object((room, kit.em)))
}

/// Both states of the spaces `told` is of, as one, or nothing if it is of
/// something else, or of more ways than two.
pub fn both(told: &Told, (room, kit): (f32, Kit)) -> Option<Object> {
    let map = Map::new(told, &[0, 1], kit)?;
    (map.ways.len() == 2).then(|| map.object((room, kit.em)))
}

impl<'a> Map<'a> {
    fn new(told: &'a Told, drawn: &'a [usize], kit: Kit<'a>) -> Option<Self> {
        let ways = told.spaces()?;
        let mut moving: Vec<(&str, DocID)> = Spaces::moving(&ways)
            .into_iter()
            .filter_map(|doc| Some((&**kit.titles.get(&doc)?, doc)))
            .collect();
        moving.sort_by_key(|(title, _)| title.to_lowercase());
        Some(Map {
            divided: Spaces::divided(&ways),
            seated: Spaces::seated(&ways),
            titles: kit.titles,
            now: told.now,
            lit: None,
            moving,
            drawn,
            ways,
        })
    }

    /// How what is so in the ways `of` stands out.
    fn lit(&self, of: &[usize]) -> Lit {
        let is = self
            .now
            .is_some_and(|now| of.contains(&now));
        self.lit
            .unwrap_or(if is { Lit::Is } else { Lit::Ghost })
    }

    /// The space `id` in the ways `of`, `depth` deep, and all within it.
    fn rows(&self, id: u16, of: Vec<usize>, depth: usize) -> Vec<Row<'a>> {
        let mut seats: Vec<(&str, u16, Vec<usize>)> = Vec::new();
        of.iter()
            .flat_map(|way| {
                self.ways[*way]
                    .within(id)
                    .into_iter()
                    .map(move |space| (*way, space))
            })
            .for_each(|(way, space)| {
                let known = seats
                    .iter_mut()
                    .find(|(name, id, _)| {
                        *id == space.id && *name == space.name
                    });
                match known {
                    Some((_, _, of)) => of.push(way),
                    None => seats.push((&space.name, space.id, vec![way])),
                }
            });
        seats.sort_by_key(|(name, ..)| name.to_lowercase());
        let within = seats
            .into_iter()
            .flat_map(|(_, id, of)| self.rows(id, of, depth + 1));
        [self.row(id, of.clone(), depth)]
            .into_iter()
            .chain(within)
            .collect()
    }

    fn row(&self, id: u16, of: Vec<usize>, depth: usize) -> Row<'a> {
        let is = self
            .now
            .filter(|now| of.contains(now));
        let last = of
            .last()
            .copied()
            .unwrap_or_default();
        let way = self.ways[is.unwrap_or(last)];
        let docs = self.titles.keys().copied();
        let count = way.counts(docs).get(&id).copied();
        let divided = self.divided.contains(&id) && id != HOME;
        let last = self.ways[last];
        let there = last.get(id).is_some();
        Row {
            pages: (divided && there).then(|| self.pages(id, &of)),
            titles: self.titled(id, &of),
            count: count.unwrap_or_default(),
            name: way.name(id),
            lit: self.lit(&of),
            depth,
            id,
        }
    }

    /// The pages of the space `id` in the last of the ways `of`.
    fn pages(&self, id: u16, of: &[usize]) -> (Vec<Page>, Lit) {
        let last = of
            .last()
            .copied()
            .unwrap_or_default();
        let pages = match self.ways[last].pages(id) {
            [] => vec![Page::default()],
            pages => pages.to_vec(),
        };
        (pages, self.lit(&[last]))
    }

    /// Those of the documents that move which are in the space `id` in the
    /// ways `of`: in the library itself, which shows all of them, only those
    /// that end there.
    fn titled(&self, id: u16, of: &[usize]) -> Vec<Titled<'a>> {
        let ends = |way: &&usize| id != HOME || self.drawn.last() == Some(*way);
        self.moving
            .iter()
            .filter_map(|(title, doc)| {
                let of: Vec<usize> = of
                    .iter()
                    .filter(ends)
                    .copied()
                    .filter(|way| self.ways[*way].at(doc) == id)
                    .collect();
                (!of.is_empty()).then(|| (*title, self.lit(&of)))
            })
            .collect()
    }

    /// Whether anything of `row` is otherwise in another way.
    fn changes(&self, row: &Row) -> bool {
        self.seated.contains(&row.id)
            || row.pages.is_some()
            || !row.titles.is_empty()
    }

    /// Those of `rows` that show, and how many do not: of many only what a tap
    /// changes, and what that is in.
    fn few(&self, rows: Vec<Row<'a>>) -> (Vec<Row<'a>>, usize) {
        let count = rows.len();
        if count <= MOST {
            return (rows, 0);
        }
        let mut kept: Vec<Row> = rows
            .into_iter()
            .rev()
            .scan(0, |within, row| {
                let keeps = self.changes(&row) || row.depth < *within;
                if keeps {
                    *within = row.depth;
                }
                Some(keeps.then_some(row))
            })
            .flatten()
            .collect();
        kept.reverse();
        let left = count - kept.len();
        (kept, left)
    }

    /// All of it, `em` pixels to the em, in a room `room` wide.
    fn object(&self, (room, em): (f32, f32)) -> Object {
        let (rows, left) = self.few(self.rows(HOME, self.drawn.to_vec(), 0));
        let most = match (self.moving.len(), rows.len()) {
            (0..=FEW, _) => FEW,
            (_, 0..=SPACES) => TITLES.0,
            _ => TITLES.1,
        };
        let mut object = Object::sized(0.0, 0.0);
        let mut ends: Vec<(f32, f32)> = Vec::new();
        rows.iter().for_each(|row| {
            let x = row.depth as f32 * STEP * em;
            let gap = if ends.is_empty() { 0.0 } else { APART * em };
            let y = object.laid.height + gap;
            let (wide, tall) = (CARD.0 * em, CARD.1 * em);
            ends.truncate(row.depth);
            if let Some((across, down)) = ends.last().copied() {
                object.join((across, down), (x, y + tall / 2.0));
            }
            ends.push((x + wide / 2.0, y + tall));
            object.card((x, y, wide, tall), row);
            object.told(row, (x, y, room), (most, em));
        });
        if left > 0 {
            let y = object.laid.height + APART * em;
            object.small(&others(left), (0.0, y, room), em);
        }
        object.wide = object.laid.reach().min(room);
        object
    }
}

/* Utilities for Object */

impl Object {
    /// The line from a space whose card ends at `from` down to one whose card
    /// begins at `to`.
    fn join(&mut self, from: (f32, f32), to: (f32, f32)) {
        let line = Look::fill(LINE_DEFAULT, 0.0);
        let down = (from.0, from.1, STROKE_DEFAULT, to.1 - from.1);
        let across = (from.0, to.1, to.0 - from.0, STROKE_DEFAULT);
        self.laid.put(line.clone(), down);
        self.laid.put(line, across);
    }

    /// The card of the space `row` is of in `frame`, with some of the
    /// documents in it.
    fn card(&mut self, frame: Frame, row: &Row) {
        let (x, y, wide, tall) = frame;
        self.laid
            .put(row.lit.frame(), frame);
        let edge = EDGE / CARD.0 * wide;
        let own = (
            (wide - 3.0 * edge) / 2.0,
            (tall - 3.0 * edge) / 2.0,
        );
        (0..row.count.min(HELD))
            .map(|n| ((n % 2) as f32, (n / 2) as f32))
            .for_each(|(across, down)| {
                let left = x + edge + across * (own.0 + edge);
                let top = y + edge + down * (own.1 + edge);
                let look = Look::fill(LINE_DEFAULT, 0.0);
                self.laid
                    .put(look, (left, top, own.0, own.1));
            });
    }

    /// What there is to tell of the space `row` is of, whose card is at `x` and
    /// `y`, up to `most` titles of it, in a room `room` wide.
    fn told(
        &mut self,
        row: &Row,
        (x, y, room): (f32, f32, f32),
        (most, em): (usize, f32),
    ) {
        let left = x + (CARD.0 + BESIDE) * em;
        let count = match (row.id, row.count) {
            (HOME, _) | (_, 0) => String::new(),
            (_, count) => count.to_string(),
        };
        let kind = Type::new(FINE * em, REGULAR);
        let side = span(&count, kind) + 2.0;
        let free = room - left - side - COUNT * em;
        let hand = row.lit.hand(em, Align::Start);
        let wide = (span(row.name, hand.0) + 2.0).min(free);
        let top = y + (CARD.1 - LINE) / 2.0 * em;
        self.laid
            .say(row.name, (hand, 1), (left, top, wide));
        let at = (left + wide + COUNT * em, top, side, LINE * em);
        let grey = (kind, TEXT_SECONDARY, Align::Start);
        self.laid.line(&count, grey, at);
        self.laid.height = y + CARD.1 * em;
        let shown = match row.titles.len() {
            count if count <= most.max(1) => count,
            _ => most,
        };
        row.titles[..shown]
            .iter()
            .for_each(|(title, lit)| {
                let hand = (kind, lit.tone(), Align::Start);
                let foot = self.laid.height;
                self.laid.height =
                    self.laid
                        .say(title, (hand, 1), (left, foot, room - left));
            });
        if shown < row.titles.len() {
            let foot = self.laid.height;
            let more = others(row.titles.len() - shown);
            self.small(&more, (left, foot, room - left), em);
        }
        let Some((pages, lit)) = &row.pages else {
            return;
        };
        let foot = self.laid.height + UNDER * em;
        let pages = Object::pages(pages, *lit, (room - left, SMALL * em));
        self.laid.height = foot + pages.laid.height;
        self.laid
            .add(pages.laid, (left, foot));
    }

    /// Adds a line of `words` that only say more.
    fn small(&mut self, words: &str, room: (f32, f32, f32), em: f32) {
        let kind = Type::new(FINE * em, REGULAR);
        let hand = (kind, TEXT_SECONDARY, Align::Start);
        self.laid.height = self
            .laid
            .say(words, (hand, 1), room);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    use proptest::prelude::*;

    use stepanova_core::applet::Control;
    use stepanova_core::applet::Look as Shown;
    use stepanova_core::applet::State;
    use stepanova_core::applet::Value;
    use stepanova_core::config::Piece;
    use stepanova_core::profile::Clock;
    use stepanova_core::profile::Hand;

    use crate::bubble::laid::Item;

    const ROOM: f32 = 700.0;
    const EM: f32 = 30.0;

    fn doc(n: u8) -> DocID {
        DocID::new([n; 16])
    }

    /// What a control is of that takes the spaces the first of `ways` says to
    /// those the second does, they being as state `now` has them.
    fn told(ways: [&Spaces; 2], now: usize) -> Told {
        let value = |way: &Spaces| Value::Config(Piece::Spaces(way.clone()));
        let control = Control {
            states: ways
                .map(|way| State {
                    label: String::new(),
                    says: vec![value(way)],
                })
                .into(),
            label: String::new(),
            look: Shown::Button,
        };
        control
            .told(&|_| Some(value(ways[now])))
            .remove(0)
    }

    /// The words on the map of `told`, documents 1 to 9 being known, each with
    /// its grey: of one state of it, or of both.
    fn read(told: &Told, state: Option<usize>) -> Vec<(String, u8)> {
        let titles = (1..10)
            .map(|n| (doc(n), format!("Doc {n}")))
            .collect();
        let kit = Kit {
            clock: Clock::Full,
            hand: Hand::Right,
            titles: &titles,
            notes: None,
            em: EM,
        };
        let object = match state {
            Some(n) => super::state(told, n, (Lit::Is, ROOM, kit)),
            None => both(told, (ROOM, kit)),
        };
        let object = object.unwrap();
        assert!(object.wide <= ROOM && object.laid.reach() <= ROOM + 1.0);
        object
            .laid
            .items
            .into_iter()
            .filter_map(|item| match item {
                Item::Look(Look::Label { text, color, .. }, _) => {
                    Some((text.to_string(), color))
                },
                _ => None,
            })
            .filter(|(text, _)| !text.is_empty())
            .collect()
    }

    fn joined(words: Vec<(String, u8)>) -> String {
        let words: Vec<String> = words
            .into_iter()
            .map(|(word, _)| word)
            .collect();
        words.join(" ")
    }

    #[test]
    fn what_a_tap_makes_is_on_the_map_before_it_and_stands_out_after_it() {
        let was = Spaces::default();
        let mut is = was.clone();
        is.seat(2, "Water", HOME);
        is.seat(4, "Still", 2);
        is.file(doc(1), 4);
        let grey = |now: usize| {
            let words = read(&told([&was, &is], now), None);
            assert_eq!(
                joined(words.clone()),
                "Home Water 1 Still 1 Doc 1"
            );
            [0, 1, 3, 5].map(|n| words[n].1 == TEXT_SECONDARY)
        };
        assert_eq!(grey(0), [false, true, true, true]);
        assert_eq!(grey(1), [false; 4]);
        let ways = told([&was, &is], 0);
        assert_eq!(joined(read(&ways, Some(0))), "Home Doc 1");
    }

    #[test]
    fn of_a_large_library_only_what_changes_shows_and_what_that_is_in() {
        let mut was = Spaces::default();
        (1..=20).for_each(|n| was.seat(n, &format!("Space {n}"), HOME));
        was.seat(21, "Deep", 7);
        was.seat(22, "Deeper", 21);
        let mut is = was.clone();
        (1..=9).for_each(|n| is.file(doc(n), 22));
        let words = joined(read(&told([&was, &is], 0), None));
        assert_eq!(
            words,
            "Home Space 7 Deep Deeper Doc 1 Doc 2 and 7 more and 19 more"
        );
    }

    fn spaces() -> impl Strategy<Value = Spaces> {
        let seats = prop::collection::vec((1..9u16, "[a-z]{1,40}", 0..9u16), 9);
        let filed = prop::collection::vec((1..10u8, 0..9u16), 9);
        (seats, filed, 0..9u16).prop_map(|(seats, filed, gone)| {
            let mut spaces = Spaces::default();
            seats
                .into_iter()
                .for_each(|(id, name, within)| spaces.seat(id, &name, within));
            filed
                .into_iter()
                .for_each(|(n, id)| spaces.file(doc(n), id));
            spaces.remove(gone);
            spaces.tidy()
        })
    }

    proptest! {
        /// Whatever they are, all that changes is on the map of both states,
        /// and none of it reaches out of its room.
        #[test]
        fn all_that_changes_is_on_the_map(was in spaces(), is in spaces()) {
            prop_assume!(was != is);
            let told = told([&was, &is], 0);
            [0, 1].into_iter().for_each(|n| {
                read(&told, Some(n));
            });
            let words = joined(read(&told, None));
            let missing = Spaces::seated(&[&was, &is])
                .into_iter()
                .filter_map(|id| Some(is.get(id)?.name.clone()))
                .find(|name| name.len() < 9 && !words.contains(name));
            prop_assert_eq!(missing, None);
        }
    }
}
