//! # Map Module
//!
//! The spaces of a library as an interactive bubble shows them: each a small
//! card with its name, how many documents are in it, and the titles of a few
//! of those that go there, below the one it is in and joined to it by a line.
//! The pages of a space divided otherwise are drawn below its name, so that
//! all a tap changes is on the one map. Of two ways things can be it is one
//! map, too: what there is stands out, and what there is not is dashed, before
//! the tap and after it. Of a large library only what changes shows, with what
//! that is in. More than a few documents, or the pages of more than one space,
//! would hide the map: how many go to a space is marked on it, then, and the
//! one looked into is beside the map.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::slice;

use stepanova_core::applet::Told;
use stepanova_core::hash::DocID;
use stepanova_core::shelves::Page;
use stepanova_core::spaces::HOME;
use stepanova_core::spaces::Spaces;

use crate::bubble::branch;
use crate::bubble::branch::Branches;
use crate::bubble::branch::TALL;
use crate::bubble::exhibit::others;
use crate::bubble::fold::Load;
use crate::bubble::fold::Peek;
use crate::bubble::fold::ROW;
use crate::bubble::fold::Side;
use crate::bubble::laid::FINE;
use crate::bubble::laid::LINE;
use crate::bubble::laid::Lit;
use crate::bubble::laid::REGULAR;
use crate::bubble::laid::span;
use crate::bubble::object::Kit;
use crate::bubble::object::Object;
use crate::scene::Align;
use crate::token::TEXT_SECONDARY;
use crate::token::Type;

/* CONSTANTS */

/// All sizes are in ems.
///
/// How far a space is from what is above it.
const APART: f32 = ROW - TALL;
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
/// How wide what goes into a space is at least and at most, beside the map,
/// and the gap to it there and below the map.
const WIDE: (f32, f32) = (15.0, 26.0);
const BESIDE: f32 = 2.4;
const BELOW: f32 = 1.2;

/* TYPE ALIASES */

/// A title, and whether what it names is there.
type Titled<'a> = (&'a str, Lit);

/// A title, and where what it names comes from or goes to, if that is said.
type Passage<'a> = (&'a str, Option<String>);

/* STRUCTURES */

/// What there is to draw: `ways` are all the ways things can be, `now` the one
/// they are in, `drawn` those on the map, and `moving` the documents known, by
/// title, that are not in the same space in all of them. All of it stands out
/// as `lit` does, if that says how; `peek` is what of a space is looked at, if
/// a tap can look at another.
struct Map<'a> {
    titles: &'a BTreeMap<DocID, String>,
    moving: Vec<(&'a str, DocID)>,
    divided: BTreeSet<u16>,
    seated: BTreeSet<u16>,
    ways: Vec<&'a Spaces>,
    drawn: &'a [usize],
    now: Option<usize>,
    peek: Option<Peek>,
    lit: Option<Lit>,
}

/// A space on the map, `depth` spaces from home, as it is in the ways `of`.
/// One that a tap moves is on it twice, and `ends` where it is moved to.
struct Row<'a> {
    titles: Vec<Titled<'a>>,
    pages: Option<(Vec<Page>, Lit)>,
    count: usize,
    depth: usize,
    name: &'a str,
    ends: bool,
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
            peek: kit.peek,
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
        let ends = self
            .drawn
            .last()
            .is_none_or(|end| {
                of.contains(end) || self.ways[*end].get(id).is_none()
            });
        let last = self.ways[last];
        let there = last.get(id).is_some();
        Row {
            pages: (divided && there).then(|| self.pages(id, &of)),
            titles: self.titled(id, &of),
            count: count.unwrap_or_default(),
            name: way.name(id),
            lit: self.lit(&of),
            depth,
            ends,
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

    /// Those of the documents that move which are in the space `id` in `way`.
    fn found(&self, id: u16, way: usize) -> Vec<(&'a str, DocID)> {
        self.moving
            .iter()
            .filter(|(_, doc)| self.ways[way].at(doc) == id)
            .copied()
            .collect()
    }

    /// Those that come to the space `id` in `way`, each with where it was, if
    /// that was in another.
    fn come(&self, id: u16, way: usize) -> Vec<Passage<'a>> {
        let was = match self.ways[..] {
            [was, _] => Some(was),
            _ => None,
        };
        let from = |doc: &DocID| {
            let was = was?;
            let at = was.at(doc);
            (at != HOME).then(|| format!("from {}", was.name(at)))
        };
        self.found(id, way)
            .into_iter()
            .filter(|_| was.is_some() || id != HOME)
            .map(|(title, doc)| (title, from(&doc)))
            .collect()
    }

    /// Those that leave the space `id`, each with where it goes: `all`, or
    /// only those that do not stay within it.
    fn gone(&self, id: u16, all: bool) -> Vec<Passage<'a>> {
        let [_, is] = self.ways[..] else {
            return Vec::new();
        };
        let to = |doc: &DocID| {
            let at = is.at(doc);
            let stays = !all && is.path(at).contains(&id);
            (!stays).then(|| format!("to {}", is.name(at)))
        };
        self.found(id, 0)
            .into_iter()
            .filter_map(|(title, doc)| Some((title, Some(to(&doc)?))))
            .collect()
    }

    /// What a tap brings to the space of `row` and takes from it, or only what
    /// it takes, if the first of two ways is all that is drawn; nothing if
    /// that is nothing.
    fn load(&self, row: &Row<'a>) -> Option<Load<'a>> {
        let way = self.drawn.last().copied()?;
        let before = way == 0 && self.ways.len() == 2;
        let come = match before {
            false => self.come(row.id, way),
            true => Vec::new(),
        };
        let gone = self.gone(row.id, before);
        let pages = row
            .pages
            .as_ref()
            .map(|(pages, _)| pages.clone());
        let count = gone.len();
        let titles = [come, gone].concat();
        (!titles.is_empty() || pages.is_some()).then(|| Load {
            lit: self.lit(&[way]),
            gone: count,
            name: row.name,
            id: row.id,
            titles,
            pages,
        })
    }

    /// What a tap brings to each of the spaces of `rows`, if that is more
    /// than the map has room for.
    fn folded(&self, rows: &[Row<'a>]) -> Vec<Load<'a>> {
        let divided = self
            .divided
            .iter()
            .filter(|id| **id != HOME)
            .count();
        let many = self.moving.len() > FEW || divided > 1;
        rows.iter()
            .filter(|row| many && row.ends && self.peek.is_some())
            .filter_map(|row| self.load(row))
            .collect()
    }

    /// How many documents are in each space in the last of the ways drawn.
    fn held(&self) -> BTreeMap<u16, usize> {
        let docs = self.titles.keys().copied();
        self.drawn
            .last()
            .map(|way| self.ways[*way].counts(docs))
            .unwrap_or_default()
    }

    /// All of it, `em` pixels to the em, in a room `room` wide.
    fn object(&self, (room, em): (f32, f32)) -> Object {
        let (rows, left) = self.few(self.rows(HOME, self.drawn.to_vec(), 0));
        let loads = self.folded(&rows);
        if !loads.is_empty() {
            return self.split((&rows, left), &loads, (room, em));
        }
        let most = match (self.moving.len(), rows.len()) {
            (0..=FEW, _) => FEW,
            (_, 0..=SPACES) => TITLES.0,
            _ => TITLES.1,
        };
        let mut object = Object::sized(0.0, 0.0);
        let mut branches = Branches::new(em);
        rows.iter().for_each(|row| {
            let gap = if row.id == HOME { 0.0 } else { APART * em };
            let y = object.laid.height + gap;
            let place = (row.id, (row.depth, y));
            let x = branches.add(&mut object.laid, place, row.lit);
            object.told(row, (x, y, room), (most, em));
        });
        object.rest(left, (room, em));
        object.wide = object.laid.reach().min(room);
        object
    }

    /// The same, but with how much of `loads` goes to a space marked on it,
    /// next to how many documents it has with them, and what goes to the one
    /// looked into branching off its mark, or, if there is no room beside the
    /// map, off the space itself, once more below it.
    fn split(
        &self,
        (rows, left): (&[Row<'a>], usize),
        loads: &[Load],
        (room, em): (f32, f32),
    ) -> Object {
        let Peek { space, leaf } = self.peek.unwrap_or_default();
        let known = loads
            .iter()
            .position(|load| load.id == space);
        let at = known.unwrap_or_default();
        let held = self.held();
        let mut object = Object::sized(0.0, 0.0);
        let mut branches = Branches::new(em);
        let mut from = ((0.0, 0.0), 0);
        rows.iter()
            .enumerate()
            .for_each(|(n, row)| {
                let y = n as f32 * ROW * em;
                let count = held
                    .get(&row.id)
                    .filter(|_| row.ends)
                    .copied()
                    .unwrap_or_default();
                let place = (row.id, (row.depth, y));
                let x = branches.add(&mut object.laid, place, row.lit);
                let load = loads
                    .iter()
                    .find(|load| row.ends && load.id == row.id);
                let side = load.map_or(0.0, |load| load.wide(em) + COUNT * em);
                let foot = object.name((row, count), (x, y, room - side), em)
                    + COUNT * em;
                let tall = TALL * em;
                object.laid.height = y + tall;
                let Some(load) = load else {
                    return;
                };
                let seen = load.id == loads[at].id;
                load.mark(&mut object.laid, (foot, y, tall), (seen, em));
                let end = foot + load.wide(em);
                let near = APART / 2.0 * em;
                let left = x - TALL * em;
                let frame = (left, y - near, end - left, tall + 2.0 * near);
                let peek = (!seen).then_some((frame, load.peek(0)));
                object.laid.peeks.extend(peek);
                if seen {
                    from = ((end, y + tall / 2.0), n);
                }
            });
        object.rest(left, (room, em));
        let across = object.laid.reach();
        let free = room - across - BESIDE * em;
        let beside = free >= WIDE.0 * em;
        let wide = if beside { free } else { room }.min(WIDE.1 * em);
        let below = object.laid.height + BELOW * em;
        let side = match beside {
            true => Side::new(loads, rows.len(), (wide, em)),
            false => Side::new(loads, 0, (wide - branch::foot(em).0, em)),
        };
        let last = side.leaves(at) - 1;
        let leaf = known.map_or(0, |_| last.min(leaf.into()));
        let (place, foot) = match beside {
            true => (((across + BESIDE * em, 0.0), from), side.tall()),
            false => {
                let from = object.again(&loads[at], (below, wide), em);
                let top = below + ROW * em;
                (((from.0, top), (from, 0)), top + side.tall())
            },
        };
        side.show(&mut object.laid, (at, leaf), place);
        object.laid.height = object.laid.height.max(foot);
        object.wide = match beside {
            true => across + BESIDE * em + wide,
            false => across.max(wide),
        };
        object
    }
}

/* Utilities for Object */

impl Object {
    /// Adds what the space `row` is of is called, from `left` and `y` on, in a
    /// room `room` wide, and that `count` documents are in it: where that ends.
    fn name(
        &mut self,
        (row, count): (&Row, usize),
        (left, y, room): (f32, f32, f32),
        em: f32,
    ) -> f32 {
        let count = match (row.id, count) {
            (HOME, _) | (_, 0) => String::new(),
            (_, count) => count.to_string(),
        };
        let kind = Type::new(FINE * em, REGULAR);
        let side = span(&count, kind) + 2.0;
        let free = room - left - side - COUNT * em;
        let hand = row.lit.hand(em, Align::Start);
        let wide = (span(row.name, hand.0) + 2.0).min(free);
        let top = y + (TALL - LINE) / 2.0 * em;
        self.laid
            .say(row.name, (hand, 1), (left, top, wide));
        let at = (left + wide + COUNT * em, top, side, LINE * em);
        let grey = (kind, TEXT_SECONDARY, Align::Start);
        self.laid.line(&count, grey, at);
        match count.is_empty() {
            false => at.0 + side,
            true => left + wide,
        }
    }

    /// What there is to tell of the space `row` is of, from `left` and `y` on,
    /// up to `most` titles of it, in a room `room` wide.
    fn told(
        &mut self,
        row: &Row,
        (left, y, room): (f32, f32, f32),
        (most, em): (usize, f32),
    ) {
        self.name((row, row.count), (left, y, room), em);
        let kind = Type::new(FINE * em, REGULAR);
        self.laid.height = y + TALL * em;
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

    /// Adds the space of `load` once more, `y` pixels down, in a room `wide`
    /// pixels wide: where a line goes down from it.
    fn again(
        &mut self,
        load: &Load,
        (y, wide): (f32, f32),
        em: f32,
    ) -> (f32, f32) {
        let place = (load.id, (0, y));
        let x = Branches::new(em).add(&mut self.laid, place, load.lit);
        let hand = load.lit.hand(em, Align::Start);
        let top = y + (TALL - LINE) / 2.0 * em;
        self.laid
            .say(load.name, (hand, 1), (x, top, wide - x));
        let (right, down) = branch::foot(em);
        (right, y + down)
    }

    /// Says that `left` spaces more do not show, if any do not.
    fn rest(&mut self, left: usize, (room, em): (f32, f32)) {
        if left > 0 {
            let foot = self.laid.height + ROW * em;
            let x = branch::name(1, em);
            let y = foot - (TALL + LINE * FINE) / 2.0 * em;
            self.small(&others(left), (x, y, room - x), em);
            self.laid.height = foot;
        }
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
    use crate::scene::Look;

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

    /// The map of `told`, documents 1 to 12 being known: of one state of it,
    /// or of both, and what of a space is looked at, if a tap looks at more.
    fn drawn(told: &Told, state: Option<usize>, peek: Option<Peek>) -> Object {
        within(ROOM, told, (state, peek))
    }

    /// The same in a room `room` wide.
    fn within(
        room: f32,
        told: &Told,
        (state, peek): (Option<usize>, Option<Peek>),
    ) -> Object {
        let titles = (1..=12)
            .map(|n| (doc(n), format!("Doc {n}")))
            .collect();
        let kit = Kit {
            clock: Clock::Full,
            hand: Hand::Right,
            peek,
            titles: &titles,
            notes: None,
            em: EM,
        };
        let object = match state {
            Some(n) => super::state(told, n, (Lit::Is, room, kit)),
            None => both(told, (room, kit)),
        };
        let object = object.unwrap();
        assert!(object.wide <= room && object.laid.reach() <= room + 1.0);
        object
    }

    /// The words on the map of `told` where nothing on it is tapped, each with
    /// its grey.
    fn read(told: &Told, state: Option<usize>) -> Vec<(String, u8)> {
        words(drawn(told, state, None))
    }

    fn words(object: Object) -> Vec<(String, u8)> {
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

    #[test]
    fn more_documents_than_a_map_holds_are_looked_at_a_space_at_a_time() {
        let mut was = Spaces::default();
        was.seat(1, "Math", HOME);
        was.seat(3, "Sets", 1);
        was.seat(4, "Tides", HOME);
        was.file(doc(12), 1);
        was.file(doc(1), 4);
        let mut is = was.clone();
        is.seat(5, "Water", HOME);
        (1..=10).for_each(|n| is.file(doc(n), 5));
        is.file(doc(12), 3);
        let told = told([&was, &is], 0);
        let look = |state, (space, leaf)| {
            let shown = drawn(&told, state, Some(Peek { space, leaf }));
            let tall = shown.laid.height;
            let peeks: Vec<(u16, u16)> = shown
                .laid
                .peeks
                .iter()
                .map(|(_, peek)| (peek.space, peek.leaf))
                .collect();
            (joined(words(shown)), peeks, tall)
        };
        let map = "Home Math 1 Sets 1 +1 Tides \u{2212}1 Water 10 +10";
        let (first, peeks, tall) = look(None, (0, 0));
        assert_eq!(first, format!("{map} Sets Doc 12 from Math"));
        assert_eq!(peeks, [(4, 0), (5, 0)], "the others");
        let (left, ..) = look(None, (4, 0));
        assert_eq!(left, format!("{map} Tides Doc 1 to Water"));
        let (next, peeks, same) = look(None, (5, 0));
        let titles = "Doc 1 from Tides Doc 10 Doc 2 Doc 3 Doc 4 Doc 5 Doc 6";
        assert_eq!(next, format!("{map} Water {titles} 1 / 2"));
        assert_eq!(
            (peeks, same),
            (vec![(3, 0), (4, 0), (5, 1)], tall)
        );
        let (last, peeks, same) = look(None, (5, 9));
        assert_eq!(
            last,
            format!("{map} Water Doc 7 Doc 8 Doc 9 2 / 2")
        );
        assert_eq!(
            (peeks, same),
            (vec![(3, 0), (4, 0), (5, 0)], tall)
        );
        let (before, ..) = look(Some(0), (1, 0));
        assert_eq!(
            before,
            "Home \u{2212}9 Math 1 \u{2212}1 Sets Tides 1 \u{2212}1 \
             Math Doc 12 to Sets"
        );
    }

    #[test]
    fn what_goes_into_a_space_is_on_the_rows_of_the_map_around_it() {
        let mut was = Spaces::default();
        (1..=9).for_each(|n| was.seat(n, &format!("Space {n}"), HOME));
        let mut is = was.clone();
        (1..=3).for_each(|n| is.file(doc(n), 5));
        (4..=12).for_each(|n| is.file(doc(n), 9));
        let told = told([&was, &is], 0);
        let tops = |space, leaf| {
            let peek = Some(Peek { space, leaf });
            let shown = within(1300.0, &told, (None, peek));
            let items = shown.laid.items.into_iter();
            let tops: BTreeMap<String, i32> = items
                .filter_map(|item| match item {
                    Item::Look(Look::Label { text, .. }, (_, y, _, tall)) => {
                        Some((text.to_string(), (y + tall / 2.0) as i32))
                    },
                    _ => None,
                })
                .collect();
            (tops, shown.laid.height as i32)
        };
        let same = |tops: &BTreeMap<String, i32>, pairs: [[&str; 2]; 2]| {
            pairs
                .into_iter()
                .for_each(|[title, space]| {
                    let apart = (tops[title] - tops[space]).abs();
                    assert!(apart <= 2, "{title} is beside {space}: {tops:?}");
                });
        };
        let (five, tall) = tops(5, 0);
        same(
            &five,
            [["Doc 1", "Space 4"], ["Doc 3", "Space 6"]],
        );
        let (nine, still) = tops(9, 0);
        same(
            &nine,
            [["Doc 10", "Space 1"], ["Doc 9", "Space 9"]],
        );
        assert_eq!(tall, still, "nothing moves");
        assert!(
            !nine.contains_key("1 / 1"),
            "all of them have room"
        );
    }

    #[test]
    fn what_goes_into_a_space_that_is_moved_is_told_where_it_ends() {
        let mut was = Spaces::default();
        was.seat(1, "Water", HOME);
        was.seat(2, "Tides", HOME);
        let mut is = was.clone();
        is.seat(2, "Tides", 1);
        (1..=5).for_each(|n| is.file(doc(n), 2));
        let shown = drawn(&told([&was, &is], 0), None, Some(Peek::default()));
        let words = joined(words(shown));
        let titles = "Doc 1 Doc 2 Doc 3 Doc 4 Doc 5";
        assert_eq!(
            words,
            format!("Home Tides Water 5 Tides 5 +5 Tides {titles}")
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

        /// Of documents that go anywhere, however many, each can be looked at
        /// from the map that shows first.
        #[test]
        fn all_that_moves_can_be_looked_at(was in spaces(), is in spaces()) {
            let moving = Spaces::moving(&[&was, &is]);
            prop_assume!(moving.len() > FEW);
            let told = told([&was, &is], 0);
            let mut next = vec![Peek::default()];
            let mut seen = BTreeSet::from([Peek::default()]);
            let mut said = String::new();
            while let Some(peek) = next.pop() {
                let shown = drawn(&told, None, Some(peek));
                next.extend(
                    shown
                        .laid
                        .peeks
                        .iter()
                        .map(|(_, peek)| *peek)
                        .filter(|peek| seen.insert(*peek)),
                );
                said += &joined(words(shown));
            }
            let missing = moving
                .into_iter()
                .filter_map(|id| (1..10).find(|n| doc(*n) == id))
                .find(|n| !said.contains(&format!("Doc {n}")));
            prop_assert_eq!(missing, None);
        }
    }
}
